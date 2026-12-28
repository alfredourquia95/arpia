//! Daemon guest `arpia-agent` (P1.3a): esqueleto funcional que habla el
//! protocolo [`arpia_core::agent`] por stdin/stdout con pipes (sin PTY), con
//! el motor Android como client.
//!
//! # Arquitectura (rust-skills `proj-lib-main-split`)
//!
//! Toda la lógica vive aquí, genérica sobre IO ([`run`] sobre
//! `Read + BufRead` / `Write`); el binario es un entry point delgado.
//!
//! # Concurrencia: hilo escritor + canal de comandos
//!
//! Decisión (tarea P1.3a): en vez de un `Mutex<W>` compartido, existe **un
//! único hilo escritor** dueño de [`Write`] que consume un canal
//! [`mpsc::channel`] de [`WriterCmd`]. El loop principal (dueño de `input`) y
//! el hilo de `proc/watch` solo **envían** [`ServerMessage`] por el canal;
//! nadie más toca el writer.
//!
//! Motivos:
//! - El loop principal **nunca puede bloquearse indefinidamente** por el
//!   watch: si el client deja de leer, el writer se bloquea en `write_all`,
//!   pero desde P1.5.1 el canal es **acotado** ([`WRITER_QUEUE_CAP`]) y el
//!   watch **conflaciona**: con la cola llena los deltas periódicos se
//!   descartan (el próximo tick llega más fresco), así la cola no crece sin
//!   límite —un client que deja de leer (pero mantiene stdin abierto)
//!   acumulaba deltas cada ≥300 ms para siempre: OOM gradual en la tablet
//!   (auditoría Qwen, P1.4.6). El trade-off honesto: las respuestas
//!   (pong, acks, snapshots, resultados de exec) usan `send` bloqueante —
//!   nunca se pierden, pero si el client deja de leer de verdad pueden
//!   bloquear al emisor; cuando el pipe muere (EPIPE) el writer corta el
//!   lazo y todo se desenreda limpio (§11.8.1).
//! - Con un `Mutex<W>` compartido, un watch bloqueado en un pipe lleno
//!   retendría el mutex y congelaría al loop principal: exactamente lo que la
//!   regla de backpressure de PLAN.md §11.3 (deltas acotados a ≥ 300 ms, solo
//!   con la vista visible) no puede permitir.
//! - Un único escritor serializa los frames: nunca se intercalan parciales de
//!   dos mensajes, así que la correlación por `id` del client llega limpia.
//!
//! # Ciclo de vida y EOF (evidencia §11.8.1)
//!
//! uProot 0.3.4 **no** aplica `PR_SET_PDEATHSIG`: si la app Android muere, el
//! agente queda huérfano con pipes muertos. Por eso el daemon **se
//! auto-termina en EOF/EPIPE**: un [`FrameError::UnexpectedEof`] o
//! [`FrameError::Io`] al leer termina [`run`] limpio (exit 0) y el motor
//! respawneará; un EPIPE al escribir corta al writer sin pánico.
//!
//! SIGTERM: en el esqueleto se acepta la disposición por defecto (el proceso
//! termina). El shutdown graceful (flush + matar hijos de `exec/one_shot`) es
//! milestone posterior; ver [`exec`] y la doc de [`run`].
//!
//! # Logging
//!
//! stdout **es** el protocolo: cero stdoutlogueo desde la lib. Los únicos
//! diagnostics son `eprintln!` mínimos del binario ante errores fatales
//! (stderr no viaja por el pipe de protocolo).
//!
//! # Capacidades anunciadas
//!
//! [`CAPABILITIES`] lista solo lo realmente implementado en este esqueleto
//! (`hello`, `ping`, `proc`, `exec`). Las superficies que llegan en P1.3b/c
//! (`fs-mutate`, sesiones, LSP, progreso apt) **no** se omiten en silencio:
//! mientras tanto responden `error { code: not_implemented }` (dispatch de
//! [`run`]) y se anunciarán en `hello_ack` cuando existan, conforme a la
//! política de capacidades de [`arpia_core::agent`].

use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use arpia_core::agent::{
    ClientMessage, FrameError, PROTOCOL_VERSION, ServerMessage, error_codes, read_client_message,
    write_server_message,
};

mod exec;
mod identity;
mod kill;
mod procfs;
mod watch;

/// Intervalo mínimo entre deltas de `proc/watch` (ms), regla de backpressure
/// de PLAN.md §11.3: el daemon **acota** cualquier `interval_ms` pedido a este
/// suelo (la UI solo pide deltas con la vista Tasks/Procesos visible y el
/// bridge del motor ya coalescea a 150 ms).
const MIN_INTERVAL_MS: u64 = 300;

/// Cota del canal del writer (P1.5.1): con un canal **ilimitado**, un client
/// que deja de leer (pero mantiene stdin abierto) acumulaba deltas del watch
/// cada ≥300 ms sin tope — OOM gradual en la tablet (auditoría Qwen,
/// P1.4.6). Acotado: las respuestas y el snapshot usan `send` bloqueante
/// (nunca se pierden); los deltas periódicos conflacionan —con la cola
/// llena se descartan y el próximo tick llega más fresco (ver
/// [`watch::publish`]). 256 mensajes ≈ colas de ~2.5 MB con deltas grandes:
/// acotado y de sobra para el loop principal + un watch.
const WRITER_QUEUE_CAP: usize = 256;

/// Capacidades que este build anuncia en `hello_ack`: solo lo realmente
/// implementado. `fs-mutate` llega con el explorador (P1.3b, regla dura
/// §11.2), el supervisor de sesiones PTY también en P1.3b, y el
/// multiplexado LSP + progreso apt normalizado en P1.3c.
const CAPABILITIES: [&str; 4] = ["hello", "ping", "proc", "exec"];

/// Comandos hacia el hilo escritor único (ver doc del módulo). El sentinel
/// [`WriterCmd::Stop`] existe porque los hilos detached de `exec` clonan el
/// [`SyncSender`]: sus clones mantienen vivo al [`Receiver`] incluso después de
/// que [`run`] regrese, así que el writer no puede depender solo del cierre
/// del canal para saber que debe flush-ear y morir.
pub(crate) enum WriterCmd {
    /// Un mensaje de protocolo listo para serializar y framear.
    Msg(Box<ServerMessage>),
    /// Orden de parada: flush final y salida del hilo escritor.
    Stop,
}

/// Corre el loop principal del daemon hasta `shutdown`, EOF o error de IO.
///
/// Genericidad: `input` necesita buffering (el binario usa `StdinLock`, que
/// ya es `BufRead`; un par de bytes de buffer cambia el costo de un syscall
/// por frame) y `output` cualquier [`Write`] con `Send` (el binario usa
/// `BufWriter<Stdout>`; `Send` porque el writer único vive en su hilo
/// scoped, y `StdoutLock` no lo sería). El framing de
/// [`arpia_core::agent::write_frame`] ya hace flush por frame —verificado en
/// su fuente—, así que el `BufWriter` del binario es una red de seguridad
/// redundante pero barata, documentada en `main.rs`.
///
/// # Errores
///
/// Siempre `Ok`: todo cierre esperado (`shutdown`, EOF, EPIPE, stdin roto) es
/// una salida limpia por diseño —la regla §11.8.1 pide auto-terminación sin
/// ruido para que el motor respawnie—, y el writer ya traduce los fallos de
/// stdout a cierre de lazo. Un `Err` aquí quedaría reservado a fallos
/// irrecuperables futuros.
///
/// # Cancelación y frames corruptos
///
/// - `shutdown` → flush y retorno limpio (exit 0).
/// - EOF en stdin → retorno limpio (§11.8.1, ver doc del módulo).
/// - `TooLarge` → desde P1.5.2 el núcleo ya resincroniza: `read_frame`
///   consume el resto del bloque de headers y el payload anunciado en
///   chunks acotados (nunca se asigna el tamaño hostil), así que el stream
///   queda alineado con el frame siguiente y el daemon sigue vivo.
/// - `Header`/`Json` → se responde `error { invalid_request }` y se
///   **continúa vivos**: un frame corrupto no derriba el daemon mientras el
///   stream siga vivo. Con `Header` la posición exacta de resincronización
///   es desconocible; un client bien portado no dispara ese camino.
///
/// # Hijos de `exec` al terminar
///
/// Los workers de `exec/one_shot` son detached: si el daemon termina (o
/// muere) con un one-shot vivo, el hijo puede quedar huérfano en el guest.
/// Matarlos en el shutdown es milestone posterior (junto con el handler de
/// SIGTERM); el timeout por petición sí mata y rejoen (`exec`).
pub fn run<R, W>(input: &mut R, output: &mut W) -> io::Result<()>
where
    R: Read + BufRead,
    W: Write + Send,
{
    let (msg_tx, msg_rx) = sync_channel::<WriterCmd>(WRITER_QUEUE_CAP);
    let (ctrl_tx, ctrl_rx) = mpsc::channel::<watch::Cmd>();
    let ident = identity::detect(Path::new("/etc/os-release"));

    thread::scope(|scope| {
        scope.spawn(move || writer_loop(output, msg_rx));
        // Clone explícito ANTES del closure `move`: el watch necesita su
        // propio `Sender` para publicar snapshots/deltas.
        let watch_tx = msg_tx.clone();
        scope.spawn(move || watch::run(ctrl_rx, watch_tx));

        'main: loop {
            match read_client_message(input) {
                Ok(ClientMessage::Hello {
                    id,
                    protocol_version,
                    ..
                }) => {
                    if protocol_version != PROTOCOL_VERSION {
                        send(
                            &msg_tx,
                            ServerMessage::Error {
                                id,
                                code: error_codes::VERSION_MISMATCH.to_owned(),
                                message: format!(
                                    "el daemon habla el protocolo v{PROTOCOL_VERSION}; el cliente se identificó con v{protocol_version}"
                                ),
                            },
                        );
                    } else {
                        send(
                            &msg_tx,
                            ServerMessage::HelloAck {
                                id,
                                agent_version: env!("CARGO_PKG_VERSION").to_owned(),
                                pid: std::process::id(),
                                rootfs_id: ident.rootfs_id.clone(),
                                compatibility_key: ident.compatibility_key.clone(),
                                capabilities: CAPABILITIES.map(String::from).to_vec(),
                            },
                        );
                    }
                }
                Ok(ClientMessage::Ping { id, ts }) => {
                    send(&msg_tx, ServerMessage::Pong { id, ts });
                }
                Ok(ClientMessage::ProcWatch {
                    id,
                    interval_ms,
                    include_cpu,
                    include_mem,
                }) => {
                    // El watch vive en su hilo dedicado (ver doc del módulo):
                    // reemplazar la suscripción es reenviar un `Watch` nuevo
                    // por el canal de control; el hilo resetea su sampler y
                    // vuelve a emitir snapshot. El acotado a ≥ 300 ms vive
                    // aquí (frontera del protocolo), no dentro del hilo.
                    let _ = ctrl_tx.send(watch::Cmd::Watch(watch::Request {
                        id,
                        interval: Duration::from_millis(interval_ms.max(MIN_INTERVAL_MS)),
                        include_cpu,
                        include_mem,
                    }));
                }
                Ok(ClientMessage::ProcKill { id, pid, sig }) => {
                    // kill(2) con validación de objetivo (init, propio,
                    // rango de señal) + verificación del resultado y
                    // escalada a SIGKILL (P1.4.4, ver `kill`). Síncrono
                    // en el loop principal (sin hilo propio): desde
                    // P1.4.4 puede bloquear hasta ~600 ms (observación
                    // de /proc + escalada); los frames del watch se
                    // coleccionan en el canal mientras tanto, aceptado.
                    send(&msg_tx, kill::handle(id, pid, sig));
                }
                Ok(ClientMessage::ExecOneShot {
                    id,
                    cmd,
                    args,
                    cwd,
                    env,
                    timeout_ms,
                }) => {
                    exec::spawn(
                        &msg_tx,
                        exec::Request {
                            id,
                            cmd,
                            args,
                            cwd,
                            env,
                            timeout_ms,
                        },
                    );
                }
                Ok(ClientMessage::Shutdown) => break 'main,
                Ok(other) => {
                    // Superficies de P1.3b/c: `not_implemented` en vez de
                    // omitirse en silencio (política de capacidades, doc del
                    // módulo). El `id` de la petición se ecoa para que el
                    // cliente correlacione el error con su waiter.
                    let _ = msg_tx.send(WriterCmd::Msg(Box::new(not_implemented(&other))));
                }
                Err(err) => {
                    match &err {
                        // EOF / IO: el peer murió o el pipe se rompió (§11.8.1
                        // no hay PDEATHSIG): auto-terminación limpia.
                        FrameError::UnexpectedEof | FrameError::Io(_) => break 'main,
                        // Frame gigante: el núcleo ya resincronizó el stream
                        // (P1.5.2 — consumió el resto de los headers y el
                        // payload anunciado en chunks acotados); solo
                        // responder y seguir vivos, alineados.
                        FrameError::TooLarge(_) => {}
                        // Header/Json: responder y continuar.
                        FrameError::Header(_) | FrameError::Json(_) => {}
                    }
                    // Sin id: el frame era ilegible, no hay petición que
                    // correlacionar.
                    send(
                        &msg_tx,
                        ServerMessage::Error {
                            id: None,
                            code: error_codes::INVALID_REQUEST.to_owned(),
                            message: err.to_string(),
                        },
                    );
                }
            }
        }

        // Parada ordenada ANTES de que el scope haga join (si se enviara
        // después, el join esperaría a un watch que nunca recibe su Stop:
        // deadlock). El canal conserva el orden: las respuestas ya encoladas
        // (pong, ack, snapshots) se escriben primero.
        let _ = ctrl_tx.send(watch::Cmd::Stop);
        let _ = msg_tx.send(WriterCmd::Stop);
        // Todo cierre esperado (shutdown, EOF, EPIPE, stdin roto) es limpio:
        // la regla §11.8.1 pide auto-terminación sin ruido para que el motor
        // respawnie.
        Ok(())
    })
}

/// Envía `msg` al writer ignorando la desconexión (writer muerto = el client
/// se fue; el loop principal verá su EOF/EPIPE y saldrá). P1.5.1: el canal
/// es acotado ([`WRITER_QUEUE_CAP`]) —con la cola llena, `send` bloquea
/// hasta que haya espacio (o hasta que el writer muera y devuelva `Err`):
/// backpressure honesta para respuestas que no se pueden perder. La
/// conflation de los deltas periódicos vive en [`watch::publish`].
fn send(tx: &SyncSender<WriterCmd>, msg: ServerMessage) {
    let _ = tx.send(WriterCmd::Msg(Box::new(msg)));
}

/// Error `not_implemented` con el milestone que trae cada superficie diferida.
fn not_implemented(msg: &ClientMessage) -> ServerMessage {
    let (feature, milestone) = match msg {
        ClientMessage::FsMutate { .. } => (
            "fs/mutate",
            "P1.3b (mutaciones sensibles vía daemon, §11.2)",
        ),
        ClientMessage::SessionList | ClientMessage::SessionKill { .. } => {
            ("session/*", "P1.3b (supervisor de sesiones PTY)")
        }
        ClientMessage::LspStart { .. }
        | ClientMessage::LspMsg { .. }
        | ClientMessage::LspStop { .. } => ("lsp/*", "P1.3c (multiplexado LSP)"),
        ClientMessage::AptSubscribeProgress => (
            "apt/subscribe_progress",
            "P1.3c (progreso apt/dpkg normalizado)",
        ),
        _ => ("petición", "milestone no mapeado"),
    };
    ServerMessage::Error {
        id: msg.correlation_id(),
        code: error_codes::NOT_IMPLEMENTED.to_owned(),
        message: format!(
            "{feature} no está implementado en el esqueleto P1.3a; llega en {milestone}"
        ),
    }
}

/// Loop del hilo escritor único: serializa+framea cada [`ServerMessage`] y
/// muere en [`WriterCmd::Stop`] o cuando el canal se cierra.
fn writer_loop<W: Write>(mut output: W, commands: Receiver<WriterCmd>) {
    for command in commands {
        match command {
            WriterCmd::Msg(msg) => {
                if write_server_message(&mut output, &msg).is_err() {
                    // EPIPE u otro fallo de escritura: el client se fue; se
                    // corta el lazo sin pánico (el loop principal verá su
                    // propio EOF/EPIPE y terminará limpio).
                    break;
                }
            }
            WriterCmd::Stop => break,
        }
    }
    let _ = output.flush();
}

/// ms epoch actuales ("monotónico-ish" como pide el protocolo: es el sello de
/// pared del frame; los deltas de CPU usan `Instant` monotónico, ver
/// [`procfs`]).
pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
