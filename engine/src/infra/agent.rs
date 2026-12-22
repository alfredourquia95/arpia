//! `arpia-agent` protocol client (PLAN.md §11.3): request/response
//! correlation over a [`PipeSession`], push fan-out on a bounded event
//! channel, and the `hello`/`hello_ack` handshake.
//!
//! Threading model (same house style as `infra::pty` and the NSH bridge —
//! std channels, no tokio on this path):
//!
//! - A dispatcher thread owns the [`PipeSession`] receiver: frames whose id
//!   matches a pending request resolve it; everything else (pushes such as
//!   `proc/delta`, `session/event`, `apt/progress`, `lsp/msg`) goes to the
//!   client event channel with the bridge's try-send-and-drop-when-full
//!   policy, so nothing blocks the engine thread.
//! - Requests (`ping`, `proc/watch`, `fs/mutate`, `exec/one_shot`) carry an
//!   `AtomicU64` id and wait on a dedicated one-slot channel with a bounded
//!   timeout.
//!
//! Death detection: the guest agent self-terminates on EOF/EPIPE (there is
//! no `PR_SET_PDEATHSIG`, §11.8.1), so the dispatcher ends the stream with
//! an [`AgentEvent::Died`] and wakes every pending waiter with
//! [`AgentError::Dead`]; [`AgentClient::is_alive`] then reports `false`.
//! The persistent connection with respawn and backoff lives in
//! [`crate::services::proc_feed`] (P1.3b): it observes the death and calls
//! [`AgentClient::connect`] again.
//!
//! Errors: a dedicated [`AgentError`] instead of [`arpia_core::error::CoreError`],
//! because the protocol needs variants core does not have (handshake
//! mismatch, request timeout, dead stream) and core must stay free of
//! engine-level protocol concerns. Transport-level failures still surface
//! as [`AgentError::Transport`] with the underlying `CoreError` message.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use arpia_core::agent::{ClientMessage, FsOp, PROTOCOL_VERSION, ProcessInfo, ServerMessage};

use crate::infra::pipe::{DaemonSpawn, PipeIn, PipeSession};

/// Depth of the client event channel: bounded like the NSH bridge
/// (`src/bridge.rs`) — a slow consumer drops pushes instead of stalling
/// the dispatcher (the engine coalesces before the UI anyway).
const EVENT_CHANNEL_DEPTH: usize = 256;

/// Default handshake budget: how long `connect` waits for `hello_ack`.
pub const DEFAULT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Default budget for one correlated request/response round trip. Keep it
/// above the `timeout_ms` you pass to [`AgentClient::exec_one_shot`].
pub const DEFAULT_RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);

/// Who we are in `hello` (PLAN.md §11.3).
const CLIENT_NAME: &str = "arpia-engine";

/// Connection settings for [`AgentClient::connect`].
#[derive(Debug, Clone)]
pub struct AgentConfig {
    /// Guest path of the daemon binary (e.g. `/opt/arpia/bin/arpia-agent`).
    /// Passed through, never hardcoded here.
    pub daemon_program: String,
    /// Extra args for the daemon.
    pub daemon_args: Vec<String>,
    /// Guest cwd for the daemon; `None` leaves the daemon's own cwd.
    pub cwd: Option<std::path::PathBuf>,
    /// [`CompatibilityKey`](arpia_core::store::CompatibilityKey) of the
    /// rootfs being served; `hello_ack` must echo it back.
    pub compatibility_key: String,
    /// When `Some`, `hello_ack.rootfs_id` must match it (reconnect
    /// identity check, §11.3).
    pub expected_rootfs_id: Option<String>,
    /// How long the handshake waits for `hello_ack`.
    pub handshake_timeout: Duration,
    /// How long a correlated request waits for its response.
    pub response_timeout: Duration,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            daemon_program: String::new(),
            daemon_args: Vec::new(),
            cwd: None,
            compatibility_key: String::new(),
            expected_rootfs_id: None,
            handshake_timeout: DEFAULT_HANDSHAKE_TIMEOUT,
            response_timeout: DEFAULT_RESPONSE_TIMEOUT,
        }
    }
}

/// Why a protocol operation failed. Dedicated to this module: `CoreError`
/// has no handshake/timeout/dead-stream variants and core stays protocol-
/// transport agnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentError {
    /// Process/transport failure (spawn, write to the pipe, channel).
    Transport(String),
    /// The `hello`/`hello_ack` handshake failed, timed out or mismatched.
    Handshake(String),
    /// No correlated response arrived within the configured timeout.
    Timeout,
    /// The agent stream ended (EOF/IO): the client is dead. The
    /// persistent feed ([`crate::services::proc_feed`]) respawns with
    /// backoff; for an ephemeral client, reconnect via
    /// [`AgentClient::connect`].
    Dead,
}

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Transport(e) => write!(f, "agent transport: {}", e),
            Self::Handshake(e) => write!(f, "agent handshake: {}", e),
            Self::Timeout => write!(f, "agent request timed out"),
            Self::Dead => write!(f, "agent stream is dead"),
        }
    }
}

impl std::error::Error for AgentError {}

/// One item on the client event channel: a server push, or the terminal
/// death notification.
#[derive(Debug)]
pub enum AgentEvent {
    /// A push without request correlation (`proc/delta`, `session/event`,
    /// `apt/progress`, `lsp/msg`, …).
    Push(ServerMessage),
    /// The agent stream ended; carries the reason. The client is dead:
    /// `is_alive()` is `false` and pending waiters got [`AgentError::Dead`].
    /// Respawn (P1.3b) reconnects here.
    Died(String),
}

/// What `hello_ack` told us about the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AgentIdentity {
    agent_version: String,
    pid: u32,
    rootfs_id: String,
    compatibility_key: String,
    capabilities: Vec<String>,
}

/// Outcome of an `exec/one_shot` (the `exec/result` frame, unpacked).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecOutcome {
    /// Exit code; `None` when the process died by signal or timeout.
    pub code: Option<i32>,
    /// `true` when the daemon killed the process because `timeout_ms`
    /// elapsed (P1.3b: distinguishes timeout from a plain signal).
    pub killed: bool,
    /// Captured stdout.
    pub stdout: String,
    /// Captured stderr.
    pub stderr: String,
    /// Duration measured in the guest, in ms.
    pub duration_ms: u64,
}

/// Outcome of an `fs/mutate` (the `fs/mutate_ack` frame, unpacked).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsOutcome {
    /// `true` when the mutation succeeded.
    pub ok: bool,
    /// Failure description when `ok` is `false`.
    pub error: Option<String>,
}

/// Outcome of a `proc/kill` (the `proc/kill_ack` frame, unpacked).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KillOutcome {
    /// `true` when the signal was delivered.
    pub ok: bool,
    /// Failure description when `ok` is `false` (e.g. the process died
    /// just before: ESRCH).
    pub error: Option<String>,
    /// Final state observed by the daemon after delivery (P1.4.4):
    /// `gone`, `killed`, `zombie` or `alive`; `None` when unverified
    /// (delivery failed or validation error).
    pub state: Option<String>,
}

/// A connected `arpia-agent`: owns the [`PipeSession`], the request
/// correlation map and the dispatcher thread. Every method is callable
/// from any thread (`&self`); the event channel has a single consumer
/// ([`AgentClient::events`]).
pub struct AgentClient {
    session: PipeSession,
    next_id: AtomicU64,
    pending: Arc<Mutex<HashMap<u64, SyncSender<ServerMessage>>>>,
    events: Mutex<Option<Receiver<AgentEvent>>>,
    response_timeout: Duration,
    identity: AgentIdentity,
}

impl AgentClient {
    /// Spawns the daemon through a [`DaemonSpawn`] transport ([`PipeSession`]),
    /// performs the `hello`/`hello_ack` handshake and starts the dispatcher
    /// thread. La app pasa [`UprootExecPort`](crate::infra::container::UprootExecPort);
    /// las herramientas headless pueden pasar
    /// [`HostDirectExec`](crate::infra::pipe::HostDirectExec).
    ///
    /// On any handshake failure the session is shut down (SIGTERM ladder)
    /// and force-killed if needed before returning the error.
    ///
    /// # Errors
    /// [`AgentError::Transport`] for spawn/write failures,
    /// [`AgentError::Handshake`] for a missing, mismatched or timed-out
    /// `hello_ack`.
    pub fn connect<S: DaemonSpawn>(exec: &S, config: &AgentConfig) -> Result<Self, AgentError> {
        let mut session = PipeSession::spawn(
            exec,
            &config.daemon_program,
            &config.daemon_args,
            config.cwd.as_deref(),
        )
        .map_err(|e| AgentError::Transport(e.to_string()))?;
        let mut rx = session
            .take_receiver()
            .ok_or_else(|| AgentError::Transport("inbound channel missing".to_owned()))?;

        // Id fijo del handshake: el `next_id` del cliente arranca en 1, así
        // que 0 nunca colisiona con una petición correlacionada (P1.3b: el
        // hello viaja por la ruta de correlación).
        const HANDSHAKE_ID: u64 = 0;
        let hello = ClientMessage::Hello {
            id: Some(HANDSHAKE_ID),
            protocol_version: PROTOCOL_VERSION,
            client: CLIENT_NAME.to_owned(),
            compatibility_key: config.compatibility_key.clone(),
        };
        let identity = match Self::handshake(&session, &mut rx, hello, HANDSHAKE_ID, config) {
            Ok(identity) => identity,
            Err(err) => {
                Self::dispose(session);
                return Err(err);
            }
        };
        if let Some(expected) = &config.expected_rootfs_id
            && *expected != identity.rootfs_id
        {
            Self::dispose(session);
            return Err(AgentError::Handshake(format!(
                "rootfs_id mismatch: expected {}, got {}",
                expected, identity.rootfs_id
            )));
        }
        if identity.compatibility_key != config.compatibility_key {
            Self::dispose(session);
            return Err(AgentError::Handshake(format!(
                "compatibility_key mismatch: expected {}, got {}",
                config.compatibility_key, identity.compatibility_key
            )));
        }

        let pending = Arc::new(Mutex::new(HashMap::new()));
        let (events_tx, events_rx) = sync_channel::<AgentEvent>(EVENT_CHANNEL_DEPTH);
        spawn_dispatcher(rx, Arc::clone(&pending), events_tx)
            .map_err(|e| AgentError::Transport(e.to_string()))?;

        Ok(Self {
            session,
            next_id: AtomicU64::new(1),
            pending,
            events: Mutex::new(Some(events_rx)),
            response_timeout: config.response_timeout,
            identity,
        })
    }

    /// Sends `hello` and waits for the `hello_ack` echoing the handshake
    /// id (P1.3b: the handshake rides the correlation route — an `error`
    /// echoing the id surfaces its message; a version-mismatch `error`
    /// without id is also accepted during the handshake for robustness
    /// against older daemons).
    fn handshake(
        session: &PipeSession,
        rx: &mut Receiver<PipeIn>,
        hello: ClientMessage,
        id: u64,
        config: &AgentConfig,
    ) -> Result<AgentIdentity, AgentError> {
        session
            .send(&hello)
            .map_err(|e| AgentError::Transport(e.to_string()))?;
        let ack = loop {
            match rx.recv_timeout(config.handshake_timeout) {
                Ok(PipeIn::Frame(ServerMessage::HelloAck {
                    id: ack_id,
                    agent_version,
                    pid,
                    rootfs_id,
                    compatibility_key,
                    capabilities,
                })) => {
                    // Tolerante: un daemon viejo no ecoa el id.
                    if ack_id.is_some_and(|echoed| echoed != id) {
                        continue;
                    }
                    break AgentIdentity {
                        agent_version,
                        pid,
                        rootfs_id,
                        compatibility_key,
                        capabilities,
                    };
                }
                // The daemon answers a version mismatch with `error`
                // (version_mismatch); surface its message.
                Ok(PipeIn::Frame(ServerMessage::Error {
                    id: err_id,
                    code,
                    message,
                })) => {
                    if err_id.is_some_and(|echoed| echoed != id) {
                        continue;
                    }
                    return Err(AgentError::Handshake(format!("{code}: {message}")));
                }
                // Unsolicited frame before the ack: ignore and keep waiting.
                Ok(PipeIn::Frame(_)) => continue,
                Ok(PipeIn::Eof) => {
                    return Err(AgentError::Handshake(
                        "stream ended before hello_ack".to_owned(),
                    ));
                }
                Ok(PipeIn::Io(e)) => {
                    return Err(AgentError::Handshake(format!(
                        "stream failed before hello_ack: {e}"
                    )));
                }
                Err(RecvTimeoutError::Timeout) => {
                    return Err(AgentError::Handshake(format!(
                        "hello_ack not received within {:?}",
                        config.handshake_timeout
                    )));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(AgentError::Handshake(
                        "frame channel closed before hello_ack".to_owned(),
                    ));
                }
            }
        };
        Ok(ack)
    }

    /// SIGTERM ladder on a session that will not be used (failed handshake
    /// or spawn aftermath): graceful first, SIGKILL only as last resort.
    fn dispose(session: PipeSession) {
        if !session.shutdown() {
            session.force_kill();
        }
    }

    /// Next correlation id.
    fn alloc_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::SeqCst)
    }

    /// Sends an id-carrying request and waits for the frame echoing the id.
    /// The waiter is registered before the send, so a fast response is
    /// never missed; on timeout the slot is removed.
    fn request(&self, msg: ClientMessage, id: u64) -> Result<ServerMessage, AgentError> {
        let (tx, rx) = sync_channel::<ServerMessage>(1);
        {
            let mut pending = self
                .pending
                .lock()
                .map_err(|_| AgentError::Transport("pending map lock poisoned".to_owned()))?;
            pending.insert(id, tx);
        }
        if let Err(err) = self.session.send(&msg) {
            self.forget(id);
            return Err(AgentError::Transport(err.to_string()));
        }
        match rx.recv_timeout(self.response_timeout) {
            Ok(response) => Ok(response),
            Err(RecvTimeoutError::Timeout) => {
                self.forget(id);
                Err(AgentError::Timeout)
            }
            Err(RecvTimeoutError::Disconnected) => Err(AgentError::Dead),
        }
    }

    /// Drops a pending slot (timeout or send failure).
    fn forget(&self, id: u64) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.remove(&id);
        }
    }

    /// Latency round trip: the daemon answers `pong` echoing `ts`.
    ///
    /// # Errors
    /// [`AgentError`] as in [`AgentClient::request`].
    pub fn ping(&self) -> Result<u64, AgentError> {
        let id = self.alloc_id();
        let ts = now_ms();
        match self.request(ClientMessage::Ping { id: Some(id), ts }, id)? {
            ServerMessage::Pong { ts, .. } => Ok(ts),
            other => Err(AgentError::Transport(format!(
                "unexpected response to ping: {other:?}"
            ))),
        }
    }

    /// Subscribes to the guest process table: waits for the initial
    /// `proc/snapshot` and returns it. Subsequent `proc/delta` frames
    /// arrive on the event channel ([`AgentClient::events`]).
    ///
    /// # Errors
    /// [`AgentError`] as in [`AgentClient::request`].
    pub fn proc_watch(
        &self,
        interval_ms: u64,
        include_cpu: bool,
        include_mem: bool,
    ) -> Result<Vec<ProcessInfo>, AgentError> {
        let id = self.alloc_id();
        match self.request(
            ClientMessage::ProcWatch {
                id: Some(id),
                interval_ms,
                include_cpu,
                include_mem,
            },
            id,
        )? {
            ServerMessage::ProcSnapshot { processes, .. } => Ok(processes),
            other => Err(AgentError::Transport(format!(
                "unexpected response to proc/watch: {other:?}"
            ))),
        }
    }

    /// Runs a one-shot command in the guest with real Linux semantics and
    /// waits for its `exec/result`.
    ///
    /// # Errors
    /// [`AgentError`] as in [`AgentClient::request`].
    pub fn exec_one_shot(
        &self,
        cmd: &str,
        args: &[String],
        cwd: Option<&str>,
        env: &std::collections::BTreeMap<String, String>,
        timeout_ms: Option<u64>,
    ) -> Result<ExecOutcome, AgentError> {
        let id = self.alloc_id();
        match self.request(
            ClientMessage::ExecOneShot {
                id: Some(id),
                cmd: cmd.to_owned(),
                args: args.to_vec(),
                cwd: cwd.map(str::to_owned),
                env: env.clone(),
                timeout_ms,
            },
            id,
        )? {
            ServerMessage::ExecResult {
                code,
                killed,
                stdout,
                stderr,
                duration_ms,
                ..
            } => Ok(ExecOutcome {
                code,
                killed,
                stdout,
                stderr,
                duration_ms,
            }),
            other => Err(AgentError::Transport(format!(
                "unexpected response to exec/one_shot: {other:?}"
            ))),
        }
    }

    /// Sensitive filesystem mutation in the guest (chmod/chown/rename/
    /// delete/mkdir) and waits for its ack.
    ///
    /// # Errors
    /// [`AgentError`] as in [`AgentClient::request`].
    pub fn fs_mutate(&self, op: FsOp, path: &str, args: &Value) -> Result<FsOutcome, AgentError> {
        let id = self.alloc_id();
        match self.request(
            ClientMessage::FsMutate {
                id: Some(id),
                op,
                path: path.to_owned(),
                args: args.clone(),
            },
            id,
        )? {
            ServerMessage::FsMutateAck { ok, error, .. } => Ok(FsOutcome { ok, error }),
            other => Err(AgentError::Transport(format!(
                "unexpected response to fs/mutate: {other:?}"
            ))),
        }
    }

    /// Sends a signal to a guest process (`proc/kill`, P1.3b: the
    /// Processes view's close button) and waits for its ack.
    ///
    /// # Errors
    /// [`AgentError`] as in [`AgentClient::request`]. A refused kill
    /// (ESRCH, EPERM, protected target) is **not** an error here: it
    /// arrives as `Ok(KillOutcome { ok: false, .. })`.
    pub fn proc_kill(&self, pid: i32, sig: Option<i32>) -> Result<KillOutcome, AgentError> {
        let id = self.alloc_id();
        match self.request(
            ClientMessage::ProcKill {
                id: Some(id),
                pid,
                sig,
            },
            id,
        )? {
            ServerMessage::ProcKillAck {
                ok, error, state, ..
            } => Ok(KillOutcome { ok, error, state }),
            other => Err(AgentError::Transport(format!(
                "unexpected response to proc/kill: {other:?}"
            ))),
        }
    }

    /// Takes the event channel (single consumer). `None` if already taken.
    /// Items: [`AgentEvent::Push`] for uncorrelated server frames and one
    /// terminal [`AgentEvent::Died`]. A full channel drops pushes (bridge
    /// pattern) — never blocks the dispatcher.
    pub fn events(&self) -> Option<Receiver<AgentEvent>> {
        self.events.lock().ok()?.take()
    }

    /// True while the pipe stream is alive. False after the daemon exits,
    /// the pipe breaks (EOF/EPIPE — the agent self-terminates then, §11.8.1)
    /// or an ordered [`AgentClient::shutdown`].
    pub fn is_alive(&self) -> bool {
        self.session.is_alive()
    }

    /// Version string of the connected daemon binary.
    pub fn agent_version(&self) -> &str {
        &self.identity.agent_version
    }

    /// Pid of the daemon inside the guest (from `hello_ack`).
    pub fn agent_pid(&self) -> u32 {
        self.identity.pid
    }

    /// Rootfs identity reported by the daemon.
    pub fn rootfs_id(&self) -> &str {
        &self.identity.rootfs_id
    }

    /// Capabilities declared by the daemon in `hello_ack`.
    pub fn capabilities(&self) -> &[String] {
        &self.identity.capabilities
    }

    /// Pid of the uProot supervisor host-side (the signals target).
    pub fn supervisor_pid(&self) -> u32 {
        self.session.pid()
    }

    /// Ordered shutdown: asks the daemon to exit (`shutdown` message, the
    /// pipe then gives EOF), then runs the SIGTERM ladder on the supervisor.
    /// Returns `true` when the supervisor exited gracefully; on `false` it
    /// was force-killed as last resort (which may orphan the guest tree,
    /// §11.8.1).
    pub fn shutdown(&self) -> bool {
        let _ = self.session.send(&ClientMessage::Shutdown);
        if self.session.shutdown() {
            return true;
        }
        self.session.force_kill();
        false
    }
}

/// Milliseconds since the UNIX epoch (best effort: 0 before the epoch).
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Extracts the correlation id of a server frame, when it carries one.
/// `ProcDelta` is deliberately absent (P1.3b contract fix): deltas always
/// ride the event channel as pushes — they carry the watch id for
/// traceability but must never resolve a pending request, or a slow
/// snapshot could be "answered" by a delta.
fn response_id(msg: &ServerMessage) -> Option<u64> {
    match msg {
        ServerMessage::Pong { id, .. }
        | ServerMessage::ProcSnapshot { id, .. }
        | ServerMessage::Error { id, .. }
        | ServerMessage::FsMutateAck { id, .. }
        | ServerMessage::ProcKillAck { id, .. }
        | ServerMessage::ExecResult { id, .. } => *id,
        _ => None,
    }
}

/// Demuxes the pipe stream: id-matched frames resolve their pending
/// request; everything else goes to the event channel. On the terminal
/// event it wakes every waiter (dropping the senders makes them see
/// [`RecvTimeoutError::Disconnected`]) and emits [`AgentEvent::Died`].
fn spawn_dispatcher(
    rx: Receiver<PipeIn>,
    pending: Arc<Mutex<HashMap<u64, SyncSender<ServerMessage>>>>,
    events: SyncSender<AgentEvent>,
) -> Result<(), std::io::Error> {
    std::thread::Builder::new()
        .name("arpia-agent-dispatch".into())
        .spawn(move || {
            let mut died = "the frame channel closed".to_owned();
            loop {
                match rx.recv() {
                    Ok(PipeIn::Frame(msg)) => {
                        if let Some(id) = response_id(&msg) {
                            let waiter = pending.lock().ok().and_then(|mut map| map.remove(&id));
                            if let Some(tx) = waiter {
                                // The waiter may have timed out meanwhile;
                                // a failed send just drops the frame.
                                let _ = tx.send(msg);
                                continue;
                            }
                        }
                        // Push (or a proc/delta after its snapshot
                        // resolved): event channel, dropped when full.
                        let _ = events.try_send(AgentEvent::Push(msg));
                    }
                    Ok(PipeIn::Eof) => {
                        died = "the agent exited (eof)".to_owned();
                        break;
                    }
                    Ok(PipeIn::Io(reason)) => {
                        died = reason;
                        break;
                    }
                    Err(_) => break,
                }
            }
            if let Ok(mut map) = pending.lock() {
                map.clear();
            }
            let _ = events.try_send(AgentEvent::Died(died));
        })
        .map(|_| ())
        .map_err(|e| std::io::Error::other(format!("agent dispatcher thread: {e}")))
}
