//! `exec/one_shot`: comandos del guest con semántica Linux real, captura de
//! stdout/stderr y timeout opcional (PLAN.md §11.2, plano de control).
//!
//! # Concurrencia
//!
//! Cada petición corre en un hilo **detached**: el loop principal debe
//! seguir respondiendo `ping` y `proc/watch` mientras un `cargo build` de
//! cinco minutos termina. El hilo publica el [`ServerMessage::ExecResult`]
//! por el canal del writer único ([`crate::WriterCmd`]); si el daemon ya se
//! fue, el `send` falla y el hilo termina sin pánico.
//!
//! stdout/stderr se drenan en dos hilos hijos para que un pipe lleno nunca
//! deadlockee al proceso hijo (clásico de `wait` con pipes grandes). La
//! captura está topada a [`MAX_CAPTURE`] por stream (P1.5.3): un `cat` de
//! un log grande ya no produce un frame mayor al cap de 8 MiB del núcleo
//! (mataba el stream y obligaba a respawnear el daemon); la truncación se
//! reporta en el resultado.
//!
//! # Timeout
//!
//! Con `timeout_ms` el worker sondea `try_wait` cada 20 ms; al vencer mata
//! el **grupo de procesos** (`kill(-pgid, SIGKILL)` — el child se
//! spawnnea con `process_group(0)`, así que pgid == pid) y rejoen
//! explícito. P1.4.6: antes solo se mataba al hijo directo y los nietos
//! heredaban los pipes — `read_to_end` bloqueaba hasta EOF y el
//! `ExecResult` llegaba tarde (medido: timeout 800 ms → resultado a los
//! 8080 ms con `sh -c 'sleep 8 & wait'`); en `env.rs` eso cuelga la
//! preparación del entorno entera. Reporta `code: None` con
//! `killed: true` —la convención del protocolo es que `None` significa
//! "murió por señal o timeout" y `killed` lo distingue. Limitación
//! conocida: un nieto que haga `setsid` escapa al grupo y podría sostener
//! los pipes; el join de drains con deadline (salida parcial) queda en el
//! backlog P1.4.9. Se elige sondeo en vez de `recv_timeout` de un hilo
//! waiter porque el waiter quedaría **dueño del `Child`** y este hilo no
//! podría matarlo.
//!
//! # Limitación conocida del esqueleto (milestone posterior)
//!
//! El shutdown graceful que **mata a los hijos vivos de exec** (y el handler
//! de SIGTERM) no está implementado: al terminar el daemon con un one-shot
//! vivo, el hijo puede quedar huérfano en el guest. En la práctica el árbol
//! `uProot --kill-on-exit` lo barre cuando el supervisor muere (§11.8.1), pero
//! el daemon solo no lo garantiza todavía.

use std::collections::BTreeMap;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use arpia_core::agent::{ServerMessage, error_codes};

use crate::WriterCmd;

/// Tope de captura por stream (P1.5.3): `read_to_end` sin tope hacía que un
/// `cat` de un log grande produjera un frame mayor al cap de 8 MiB del
/// núcleo —el reader lo rechazaba (`TooLarge`), el stream moría y el motor
/// respanicneaba el daemon (auditoría Qwen, P1.4.6). 512 KiB por stream: el
/// peor caso de escapeo JSON (`\uXXXX` = 6 bytes por carácter de control,
/// ~12.5 % de bytes aleatorios) mantiene el frame bajo el cap (~3.5 MiB con
/// los dos streams + overhead). La truncación se reporta con
/// `stdout_truncated`/`stderr_truncated` (el child NO se bloquea: más allá
/// del tope los bytes se leen y se descartan). Un corte en medio de un
/// carácter UTF-8 multi-byte se reemplaza con U+FFFD (`from_utf8_lossy`).
const MAX_CAPTURE: usize = 512 * 1024;

/// Parámetros de un `exec/one_shot` ya desacoplados del mensaje.
pub(crate) struct Request {
    /// Id ecoado en el resultado.
    pub id: Option<u64>,
    /// Programa dentro del guest (ej. `cargo`).
    pub cmd: String,
    /// Args del programa.
    pub args: Vec<String>,
    /// cwd del guest; `None` deja el cwd del propio daemon.
    pub cwd: Option<String>,
    /// Variables extra de entorno (se suman al entorno del daemon).
    pub env: BTreeMap<String, String>,
    /// Timeout en ms; al vencer se mata al proceso y `code` refleja la
    /// señal/timeout (`None`).
    pub timeout_ms: Option<u64>,
}

/// Lanza el worker detached de un `exec/one_shot`. Nunca falla visiblemente:
/// un spawn imposible se reporta como [`ServerMessage::Error`] de IO.
pub(crate) fn spawn(out: &SyncSender<WriterCmd>, req: Request) {
    let out_for_closure = out.clone();
    // El id se copia antes de mover `req` al closure: la ruta de error del
    // spawn lo necesita para correlacionar.
    let err_id = req.id;
    let handle = std::thread::Builder::new()
        .name("exec".to_owned())
        .spawn(move || run(&out_for_closure, req));
    if handle.is_err() {
        // El hilo no pudo crearse (agotamiento de recursos del guest):
        // reportar como error de IO en vez de dejar un resultado silencioso.
        let _ = out.send(WriterCmd::Msg(Box::new(ServerMessage::Error {
            id: err_id,
            code: error_codes::IO.to_owned(),
            message: "no se pudo crear el hilo de exec".to_owned(),
        })));
    }
}

/// Worker de un one-shot: corre el comando, drena pipes, aplica timeout y
/// publica el [`ServerMessage::ExecResult`] (o un error de spawn).
fn run(out: &SyncSender<WriterCmd>, req: Request) {
    let started = Instant::now();
    let mut command = Command::new(&req.cmd);
    command.args(&req.args);
    if let Some(cwd) = &req.cwd {
        command.current_dir(cwd);
    }
    for (key, value) in &req.env {
        command.env(key, value);
    }
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    // P1.4.6: grupo de procesos propio — al vencer el timeout se mata el
    // árbol completo (`kill(-pgid)`); los nietos que heredan los pipes ya
    // no sostienen `read_to_end` para siempre (hang medido: 8080 ms con
    // timeout de 800 ms). pgid == pid del child.
    command.process_group(0);

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            // Spawn imposible (binario inexistente, permisos…): el contrato
            // pide `ExecResult`, pero sin child no hay stdout/code que
            // reportar; `Error { io }` es la señal honesta para la UI.
            let _ = out.send(WriterCmd::Msg(Box::new(ServerMessage::Error {
                id: req.id,
                code: error_codes::IO.to_owned(),
                message: format!("no se pudo spawn {:?}: {err}", req.cmd),
            })));
            return;
        }
    };

    // Drenar pipes en hilos hijos: un pipe de 64 KiB lleno con el child
    // esperando escribir deadlockearía un `wait` secuencial.
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_rx = drain(stdout_pipe);
    let stderr_rx = drain(stderr_pipe);

    // Espera con o sin timeout. Con timeout se sondea `try_wait` en vez de
    // bloquear en `wait` de un hilo waiter: el waiter quedaría dueño del
    // `Child` y este hilo no podría hacer `kill()` al vencer (no hay API std
    // para matar por pid sin `libc`). El sondeo de 20 ms da la misma
    // garantía: al vencer, `kill()` + `wait()` explícitos (rejoen: nunca
    // quedan zombis ni hijos colgando del timeout), `code: None` y
    // `killed: true`.
    let (status, killed) = match req.timeout_ms {
        None => (child.wait().ok(), false),
        Some(timeout_ms) => wait_with_timeout(&mut child, timeout_ms),
    };

    let (stdout, stdout_truncated) = join_reader(stdout_rx);
    let (stderr, stderr_truncated) = join_reader(stderr_rx);
    let duration_ms = started.elapsed().as_millis() as u64;
    let code = status.and_then(|status| status.code());

    let _ = out.send(WriterCmd::Msg(Box::new(ServerMessage::ExecResult {
        id: req.id,
        code,
        killed,
        stdout,
        stderr,
        duration_ms,
        // P1.5.3: el flag solo viaja cuando hubo truncación (None = no).
        stdout_truncated: stdout_truncated.then_some(true),
        stderr_truncated: stderr_truncated.then_some(true),
    })));
}

/// Sondeo `try_wait` con suelo de timeout: al vencer, `kill(-pgid,
/// SIGKILL)` sobre el grupo propio (el child se spawnneó con
/// `process_group(0)`) + `kill()` + `wait()` explícitos del hijo directo
/// (reajo: nunca zombis colgando). Matar solo al hijo directo dejaba a
/// los nietos sosteniendo los pipes — `join_reader` bloqueaba hasta EOF
/// y el `ExecResult` llegaba tarde o nunca (medido en P1.4.6). Devuelve
/// `(None, true)` en timeout; `(Some(status), false)` en términos
/// normales. Un error de wait impráctico se reporta como término sin
/// exit-code.
fn wait_with_timeout(child: &mut Child, timeout_ms: u64) -> (Option<ExitStatus>, bool) {
    const POLL: Duration = Duration::from_millis(20);
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return (Some(status), false),
            Ok(None) => {
                if Instant::now() >= deadline {
                    // SAFETY: el child se spawnneó con process_group(0),
                    // así que pgid == child.id(); kill(-pgid) señala SOLO
                    // ese grupo (nunca el propio). ESRCH (todo murió ya)
                    // se ignora; la interfaz es la POSIX documentada.
                    unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
                    let _ = child.kill();
                    let _ = child.wait(); // rejoen explícito
                    return (None, true);
                }
                std::thread::sleep(POLL);
            }
            // Error de wait (impráctico en Linux): tratar como término.
            Err(_) => return (None, false),
        }
    }
}

/// Hilo que drena un pipe a un canal de un solo uso con tope de captura
/// ([`MAX_CAPTURE`], P1.5.3): más allá del tope los bytes se LEEN y se
/// descartan (el child nunca se bloquea en un pipe lleno) y se marca
/// `truncated`. El handle se joined al final para no perder la salida
/// cuando el child murió normalmente.
fn drain<R: Read + Send + 'static>(pipe: Option<R>) -> std::thread::JoinHandle<(Vec<u8>, bool)> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut truncated = false;
        if let Some(mut pipe) = pipe {
            // Un error de lectura a mitad de drenaje entrega lo ya capturado.
            let mut chunk = [0u8; 8192];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        if buf.len() < MAX_CAPTURE {
                            let room = MAX_CAPTURE - buf.len();
                            let take = n.min(room);
                            buf.extend_from_slice(&chunk[..take]);
                            if take < n {
                                truncated = true;
                            }
                        } else {
                            truncated = true;
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
        (buf, truncated)
    })
}

/// Join del drainer tolerante a pánico: salida vacía es mejor que tumbar el
/// worker de exec. Devuelve `(texto, truncado)`.
fn join_reader(handle: std::thread::JoinHandle<(Vec<u8>, bool)>) -> (String, bool) {
    handle
        .join()
        .map(|(bytes, truncated)| (String::from_utf8_lossy(&bytes).into_owned(), truncated))
        .unwrap_or_default()
}
