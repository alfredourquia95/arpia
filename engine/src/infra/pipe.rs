//! Persistent pipes without a PTY (PLAN.md §11.2, decision D4/§11.8.1):
//! the transport for the `arpia-agent` daemon. A long guest command IS the
//! session — uProot 0.3.4 never touches the guest stdio (fds 0/1/2 are
//! inherited as-is, §11.8.1), so a `Stdio::piped()` child keeps a live
//! bidirectional channel for as long as the guest command runs.
//!
//! Process model (evidence in uProot `main.c`, §11.8.1): the spawned child
//! is the uProot **supervisor**; it forwards signals (SIGHUP/INT/QUIT/
//! USR1/USR2/TERM/WINCH) to the guest and lives while the guest command
//! does. Therefore:
//!
//! - The kill ladder is **SIGTERM to the supervisor first**
//!   ([`PipeSession::shutdown`]): the supervisor forwards it and exits, and
//!   `--kill-on-exit` (always added to the argv here) sweeps the guest
//!   tree. SIGKILL first would kill the supervisor without forwarding and
//!   leave the guest orphaned and alive (§11.8.1), so
//!   [`PipeSession::force_kill`] is an explicit last resort.
//! - There is no `PR_SET_PDEATHSIG`: if the app dies, the tree is orphaned
//!   with dead pipes; the guest agent must self-terminate on EOF/EPIPE and
//!   the engine respawns (P1.3b). This module only surfaces the death
//!   ([`PipeIn::Eof`]/[`PipeIn::Io`] + [`PipeSession::is_alive`]).
//!
//! `--anti-lmkd` and `--bg` are deliberately NOT added (decision D4:
//! postponed until measured on the tablet — the former sacrifices the
//! guest to the LMK, the latter adds SCHED_BATCH/nice latency unfit for an
//! RPC daemon).

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arpia_core::agent::{
    ClientMessage, FrameError, ServerMessage, read_server_message, write_client_message,
};
use arpia_core::error::{CoreError, CoreResult};
use arpia_core::path_resolver::WorkDirs;

use crate::infra::{agent_asset, container::UprootExecPort};

/// Depth of the inbound frame channel: bounded like the NSH bridge
/// (`src/bridge.rs`) so a stalled consumer applies backpressure to the
/// reader instead of growing without limit.
const CHANNEL_DEPTH: usize = 256;

/// How long [`PipeSession::shutdown`] waits for the supervisor to exit
/// after SIGTERM before giving up (the caller may then escalate to
/// [`PipeSession::force_kill`]).
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// Poll interval while waiting for the supervisor to exit.
const SHUTDOWN_POLL: Duration = Duration::from_millis(50);

/// One inbound item from the daemon: a protocol frame, or the terminal
/// event that ends the stream. The stream ends with exactly one terminal
/// event and never via panic.
#[derive(Debug)]
pub enum PipeIn {
    /// A `ServerMessage` frame read from the guest stdout.
    Frame(ServerMessage),
    /// The guest stdout reached EOF: the daemon exited (or the app died
    /// and the agent self-terminated on its dead pipe).
    Eof,
    /// The stream failed with an IO/framing error; carries the message.
    Io(String),
}

/// A persistent pipe session with the guest: the uProot supervisor child,
/// its stdin for [`ClientMessage`] frames, and a reader thread publishing
/// [`PipeIn`] items on a bounded channel.
///
/// The [`Child`] here is the uProot **supervisor**, not the daemon: signals
/// sent to it are forwarded to the guest (§11.8.1). The correct shutdown
/// path is [`PipeSession::shutdown`], not dropping the session.
pub struct PipeSession {
    stdin: Mutex<ChildStdin>,
    /// The retained supervisor child, for `try_wait`/reaping in the kill
    /// ladder.
    child: Mutex<Child>,
    /// Supervisor pid, captured at spawn for signaling.
    pid: u32,
    /// Set false by the reader thread when the stream ends (EOF/IO), and by
    /// the kill ladder.
    alive: Arc<AtomicBool>,
    /// Set true once the kill ladder reaped the child, so `Drop` does not
    /// signal a possibly-recycled pid.
    reaped: AtomicBool,
    /// The inbound channel, taken by the consumer ([`PipeSession::take_receiver`]).
    rx: Option<Receiver<PipeIn>>,
    /// Last stderr lines from the supervisor/guest (bounded, diagnostics only).
    /// The protocol lives on stdout, but a guest failure must not vanish.
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
}

impl PipeSession {
    /// Spawns the daemon through a [`DaemonSpawn`] transport with piped
    /// stdio and starts the reader thread. `program`/`args`/`cwd` are the
    /// guest command (the daemon, normally); for [`UprootExecPort`] the
    /// `--kill-on-exit` flag is always added so the supervisor sweeps the
    /// guest tree when the command exits (evidence: uProot `main.c:2786`,
    /// §11.8.1).
    ///
    /// # Errors
    /// [`CoreError::ContainerNotReady`] if the transport environment is not
    /// ready (rootfs missing for uProot), or [`CoreError::Io`] if the binary
    /// cannot be materialized, the process cannot be spawned, or the reader
    /// thread cannot start.
    pub fn spawn(
        exec: &impl DaemonSpawn,
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
    ) -> CoreResult<Self> {
        let bin = exec.ensure_binary()?;
        if !exec.is_ready() {
            return Err(CoreError::ContainerNotReady);
        }
        let argv = exec.daemon_argv(&bin, program, args, cwd);
        let mut command = Command::new(&argv[0]);
        command.args(&argv[1..]);
        command.stdin(Stdio::piped());
        command.stdout(Stdio::piped());
        command.stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|e| CoreError::Io(format!("cannot spawn daemon: {e}")))?;
        let pid = child.id();

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| CoreError::Io("spawned child without stdout".into()))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| CoreError::Io("spawned child without stdin".into()))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| CoreError::Io("spawned child without stderr".into()))?;

        let (tx, rx) = sync_channel::<PipeIn>(CHANNEL_DEPTH);
        let alive = Arc::new(AtomicBool::new(true));
        if let Err(err) = spawn_reader(stdout, tx, Arc::clone(&alive)) {
            // Without its reader the session is useless; do not leak it.
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
        // The guest stderr is not part of the protocol; drain it so a chatty
        // daemon cannot fill the pipe and block. Keep a bounded tail for
        // diagnostics (the P1.4.0 nested-proot abort was only visible there).
        let stderr_tail = Arc::new(Mutex::new(VecDeque::new()));
        spawn_stderr_drain(stderr, Arc::clone(&stderr_tail));

        Ok(Self {
            stdin: Mutex::new(stdin),
            child: Mutex::new(child),
            pid,
            alive,
            reaped: AtomicBool::new(false),
            rx: Some(rx),
            stderr_tail,
        })
    }

    /// Sends one [`ClientMessage`] frame to the daemon. The framing flushes.
    ///
    /// # Errors
    /// [`CoreError::Io`] when serialization or the write fails (a dead
    /// daemon shows up as EPIPE here).
    pub fn send(&self, msg: &ClientMessage) -> CoreResult<()> {
        let mut stdin = self
            .stdin
            .lock()
            .map_err(|_| CoreError::Io("pipe stdin lock poisoned".into()))?;
        write_client_message(&mut *stdin, msg).map_err(|e| CoreError::Io(e.to_string()))
    }

    /// Takes the inbound channel (single consumer: the protocol client's
    /// dispatcher thread). `None` if already taken.
    pub fn take_receiver(&mut self) -> Option<Receiver<PipeIn>> {
        self.rx.take()
    }

    /// Non-blocking poll of the inbound channel while it has not been taken.
    /// `Ok(None)` while empty; `Err(Disconnected)` once the stream ended and
    /// the reader dropped its sender (or the channel was taken). Prefer
    /// [`PipeSession::take_receiver`] when a consumer thread owns the stream.
    ///
    /// # Errors
    /// Propagates the channel's [`TryRecvError`].
    pub fn try_recv(&self) -> Result<Option<PipeIn>, TryRecvError> {
        match &self.rx {
            Some(rx) => rx.try_recv().map(Some),
            None => Err(TryRecvError::Disconnected),
        }
    }

    /// True while the reader thread reports the stream alive (and the kill
    /// ladder has not run). False means the daemon exited or the pipe broke.
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// The pid of the uProot supervisor child (not the guest daemon).
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Last stderr lines from the supervisor/guest (up to 40), for diagnosing
    /// why a daemon failed before speaking the protocol.
    pub fn stderr_tail(&self) -> Vec<String> {
        let tail = match self.stderr_tail.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        tail.iter().cloned().collect()
    }

    /// Ordered shutdown: SIGTERM to the supervisor (which forwards it to the
    /// guest and exits), then a bounded wait for the child to exit and be
    /// reaped. Returns `true` when the supervisor exited within
    /// [`SHUTDOWN_GRACE`]; on `false` the caller may escalate to
    /// [`PipeSession::force_kill`].
    ///
    /// Never SIGKILLs first: killing the supervisor without forwarding
    /// leaves the guest orphaned and alive (§11.8.1).
    pub fn shutdown(&self) -> bool {
        self.signal(libc::SIGTERM);
        self.alive.store(false, Ordering::SeqCst);
        let reaped = self.wait_reaped(SHUTDOWN_GRACE);
        self.reaped.store(reaped, Ordering::SeqCst);
        reaped
    }

    /// Last resort: SIGKILL to the supervisor. The supervisor dies without
    /// forwarding, so `--kill-on-exit` never runs and the guest tree may
    /// survive orphaned (§11.8.1/§11.8.6 — measure on the tablet). Use only
    /// when [`PipeSession::shutdown`] timed out or the session is wedged.
    pub fn force_kill(&self) {
        self.signal(libc::SIGKILL);
        self.alive.store(false, Ordering::SeqCst);
        // Best-effort reap; the process is dead, only the zombie is at stake.
        let reaped = self.wait_reaped(SHUTDOWN_GRACE);
        self.reaped.store(reaped, Ordering::SeqCst);
    }

    /// Sends one signal to the supervisor (the kill syscall does not block).
    fn signal(&self, sig: libc::c_int) {
        if self.reaped.load(Ordering::SeqCst) {
            return;
        }
        // Safety: `self.pid` is a live child pid captured at spawn; the
        // zombie is un-reaped until the kill ladder finishes, so the pid
        // cannot have been recycled. ESRCH (already gone) is ignored.
        unsafe {
            libc::kill(self.pid as libc::pid_t, sig);
        }
    }

    /// Polls `try_wait` until the child exits or `grace` elapses; reaps it
    /// on exit. A poisoned lock or an already-reaped child (`ECHILD`)
    /// counts as exited: there is nothing left to wait for.
    fn wait_reaped(&self, grace: Duration) -> bool {
        let deadline = Instant::now() + grace;
        loop {
            let exited = match self.child.lock() {
                Ok(mut child) => match child.try_wait() {
                    Ok(Some(_)) => true,
                    // Already reaped (ECHILD): nothing left to wait for.
                    Err(_) => true,
                    Ok(None) => false,
                },
                Err(_) => true,
            };
            if exited {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(SHUTDOWN_POLL);
        }
    }
}

impl Drop for PipeSession {
    /// Best-effort SIGTERM so an abandoned session does not leave the guest
    /// tree running: the kill syscall does not block, the supervisor
    /// forwards the signal, and `--kill-on-exit` sweeps the tree.
    ///
    /// This is NOT the shutdown path — [`PipeSession::shutdown`] is, because
    /// it waits for and reaps the supervisor instead of letting the child
    /// linger as a zombie until the app process dies.
    fn drop(&mut self) {
        self.signal(libc::SIGTERM);
    }
}

/// Reads `ServerMessage` frames from the guest stdout and publishes them on
/// the bounded channel. The stream ends with exactly one terminal event
/// ([`PipeIn::Eof`] or [`PipeIn::Io`]) and never panics: a frame that is
/// malformed mid-stream makes the stream unusable, so it ends it too.
///
/// A full channel blocks the reader on purpose: backpressure to the guest,
/// never a dropped frame — responses are correlated by id and must not
/// vanish.
fn spawn_reader(
    stdout: ChildStdout,
    tx: SyncSender<PipeIn>,
    alive: Arc<AtomicBool>,
) -> CoreResult<()> {
    std::thread::Builder::new()
        .name("arpia-pipe-reader".into())
        .spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                match read_server_message(&mut reader) {
                    Ok(msg) => {
                        if tx.send(PipeIn::Frame(msg)).is_err() {
                            break;
                        }
                    }
                    Err(FrameError::UnexpectedEof) => {
                        let _ = tx.send(PipeIn::Eof);
                        break;
                    }
                    Err(err) => {
                        let _ = tx.send(PipeIn::Io(err.to_string()));
                        break;
                    }
                }
            }
            alive.store(false, Ordering::SeqCst);
        })
        .map(|_| ())
        .map_err(|e| CoreError::Io(format!("pipe reader thread: {e}")))
}

/// Drains the guest stderr until EOF, keeping a bounded tail: the protocol
/// lives on stdout, and an undrained stderr pipe would eventually block the
/// daemon. The tail is diagnostic, never protocol state.
fn spawn_stderr_drain(stderr: ChildStderr, tail: Arc<Mutex<VecDeque<String>>>) {
    std::thread::Builder::new()
        .name("arpia-pipe-stderr".into())
        .spawn(move || {
            let mut reader = BufReader::new(stderr);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = line.trim_end().to_string();
                        if line.is_empty() {
                            continue;
                        }
                        let mut q = match tail.lock() {
                            Ok(guard) => guard,
                            Err(poisoned) => poisoned.into_inner(),
                        };
                        if q.len() >= 40 {
                            q.pop_front();
                        }
                        q.push_back(line);
                    }
                }
            }
        })
        .ok();
}

// ---------------------------------------------------------------------------
// Spawn seam (P1.4.2 fase 2): cómo se spawnea el proceso del daemon.
// ---------------------------------------------------------------------------

/// Cómo [`PipeSession`] spawnea el daemon de Arpía.
///
/// La app usa [`UprootExecPort`] (el daemon corre bajo uProot, con
/// `--kill-on-exit` para barrer el árbol del guest). Las herramientas
/// headless en máquinas donde un proot anidado no puede execuear el guest
/// (evidencia P1.4.0 en esta VM de dev) usan [`HostDirectExec`]: el mismo
/// binario static-pie, el mismo protocolo, los mismos frames — solo sin la
/// capa de ptrace. El seam son exactamente los tres métodos que
/// [`PipeSession::spawn`] necesita; nada más cambia.
pub trait DaemonSpawn {
    /// Materializa y ubica el binario del daemon, devolviendo su ruta en
    /// el host.
    fn ensure_binary(&self) -> CoreResult<PathBuf>;

    /// True cuando el entorno está listo para correr el daemon.
    fn is_ready(&self) -> bool;

    /// El argv completo para spawnear el daemon (wrapper uProot o directo).
    fn daemon_argv(
        &self,
        bin: &Path,
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
    ) -> Vec<String>;
}

impl DaemonSpawn for UprootExecPort {
    fn ensure_binary(&self) -> CoreResult<PathBuf> {
        UprootExecPort::ensure_binary(self)
    }

    fn is_ready(&self) -> bool {
        UprootExecPort::is_ready(self)
    }

    fn daemon_argv(
        &self,
        bin: &Path,
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
    ) -> Vec<String> {
        // El sweep `--kill-on-exit` sigue siendo del lado uProot (la escalera
        // de kill del pipe depende de él); host-direct no lo necesita.
        self.argv_with_extra(&["--kill-on-exit"], bin, program, args, cwd)
    }
}

/// Corre el binario del daemon DIRECTO en el host (sin uProot): para
/// `arpia-inspect watch`/`sim` en máquinas de dev donde un proot anidado no
/// puede execuear el guest (bloqueo estructural de P1.4.0). `program` (ruta
/// guest) y `cwd` se ignoran — el binario del host no toma argumentos ni
/// depende del cwd — y `--kill-on-exit` no hace falta porque la herramienta
/// es dueña del child y lo apaga con `Shutdown`/EOF.
pub struct HostDirectExec {
    store: PathBuf,
}

impl HostDirectExec {
    #[must_use]
    pub fn new(work_dir: impl Into<PathBuf>) -> Self {
        let dirs = WorkDirs::new(work_dir.into());
        Self {
            store: dirs.store(),
        }
    }

    /// El store donde vive/se materializa el binario del daemon.
    #[must_use]
    pub fn store(&self) -> &Path {
        &self.store
    }
}

impl DaemonSpawn for HostDirectExec {
    fn ensure_binary(&self) -> CoreResult<PathBuf> {
        agent_asset::ensure_agent_binary(&self.store)
    }

    fn is_ready(&self) -> bool {
        // Tras ensure_binary materializa el asset static-pie, el check
        // instalado es la misma puerta que usa diagnostics.
        agent_asset::agent_binary_installed(&self.store)
    }

    fn daemon_argv(
        &self,
        bin: &Path,
        _program: &str,
        args: &[String],
        _cwd: Option<&Path>,
    ) -> Vec<String> {
        let mut argv = vec![bin.display().to_string()];
        argv.extend(args.iter().cloned());
        argv
    }
}
