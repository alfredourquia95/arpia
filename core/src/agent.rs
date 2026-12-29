//! Protocolo `arpia-agent` v1 (PLAN.md §11.3): tipos de mensaje y framing
//! estilo LSP, compartidos por el cliente del motor (`arpia-engine`, rol
//! client) y el daemon dentro del guest (crate `arpia-agent`, rol guest).
//!
//! Codec puro sobre los traits [`std::io::Read`] / [`std::io::Write`]: aquí
//! no viven sockets, pipes ni IO concreta (core sigue sin IO); el motor
//! suministra el transporte y el daemon lo consume.
//!
//! Formato de cable: `Content-Length: <N>\r\n\r\n<JSON UTF-8 de N bytes>`,
//! un mensaje por frame. Las peticiones que esperan respuesta correlacionada
//! llevan un `id` numérico opcional; la respuesta lo devuelve tal cual
//! (`None` cuando quien llama no fijó id). El protocolo es tolerante a
//! adelante: campos desconocidos se ignoran al recibir (la versión se
//! negocia en `hello`, no con `deny_unknown_fields`).

use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Versión de protocolo que hablan ambas partes en `hello` / `hello_ack`.
pub const PROTOCOL_VERSION: u32 = 1;

/// Tope duro del payload de un frame (8 MiB): un stream corrupto u hostil
/// no debe hacer al lector asignar memoria sin límite.
pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

/// Tope de UNA línea de header (P1.5.2): el cap de 8 MiB solo cubría el
/// payload, y una línea sin `\n` hacía crecer `read_line` sin límite —un
/// client hostil con una línea de 100 MB asignaba 100 MB (OOM en la
/// tablet). Los headers del protocolo miden decenas de bytes; 8 KiB sobra.
const MAX_HEADER_LINE: usize = 8 * 1024;

/// Códigos de [`ServerMessage::Error`].
pub mod error_codes {
    /// La petición es válida pero esta build todavía no la implementa.
    pub const NOT_IMPLEMENTED: &str = "not_implemented";
    /// La petición es malformada o no está permitida en el estado actual.
    pub const INVALID_REQUEST: &str = "invalid_request";
    /// Una operación de filesystem o de procesos falló.
    pub const IO: &str = "io";
    /// Fallo interno inesperado del agente.
    pub const INTERNAL: &str = "internal";
    /// Desacuerdo de versión de protocolo en el `hello`.
    pub const VERSION_MISMATCH: &str = "version_mismatch";
}

/// Un proceso del guest tal como se observa desde `/proc` (PLAN.md §11.6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessInfo {
    /// Identificador del proceso.
    pub pid: i32,
    /// Nombre del ejecutable entre paréntesis de `/proc/<pid>/stat`.
    pub name: String,
    /// Estado del kernel: `R`, `S`, `D`, `Z`, `T`…
    pub state: char,
    /// Porcentaje de CPU desde la muestra anterior; `None` en el primer
    /// snapshot o cuando la suscripción pidió `include_cpu: false`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_pct: Option<f64>,
    /// Resident set size en KiB (`VmRSS` de `/proc/<pid>/status`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mem_rss_kb: Option<u64>,
    /// Proportional set size en KiB (`VmPSS` de smaps_rollup, kernel 4.14+);
    /// `None` cuando el kernel o el permisos no lo permiten.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mem_pss_kb: Option<u64>,
    /// PID del proceso padre (`ppid`, campo 4 de `/proc/<pid>/stat`).
    /// `None` con agentes previos que no lo mandan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ppid: Option<i32>,
    /// Línea de comando (`/proc/<pid>/cmdline`, NUL → espacios, tope 512
    /// bytes). Vacío/ausente en hilos del kernel. El agente lo cachea por
    /// pid+comm para no releer `/proc` en cada tick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cmdline: Option<String>,
}

/// Memoria del guest leída de `/proc/meminfo` (PLAN.md P1.4.3). En un
/// guest uProot `/proc` es el del kernel del dispositivo: es la memoria
/// que el guest puede usar de verdad, criterio «coincide con
/// `/proc/meminfo`». `swap_*` se añadió con el panel de recursos
/// (Fase A): 0 cuando el guest no tiene swap o un agente previo no lo
/// mandaba (`serde(default)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestMemory {
    /// `MemTotal` en KiB.
    pub total_kb: u64,
    /// `MemAvailable` en KiB (lo que el kernel estima disponible sin
    /// paginar).
    pub available_kb: u64,
    /// `SwapTotal` en KiB (`0` si no hay swap).
    #[serde(default)]
    pub swap_total_kb: u64,
    /// `SwapFree` en KiB (`0` si no hay swap).
    #[serde(default)]
    pub swap_free_kb: u64,
}

/// Métricas globales del guest leídas de `/proc` (panel de recursos,
/// Fase A): CPU total y por núcleo (delta de `/proc/stat`), load average
/// y frecuencia media (`/proc/cpuinfo`, con `/sys` como fallback).
/// Opcional en snapshot/delta para seguir hablando con agentes previos.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuestStats {
    /// % de CPU del guest en el intervalo desde la muestra anterior
    /// (0–100, todos los núcleos); `None` en la primera muestra.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_pct: Option<f64>,
    /// % por núcleo (0–100), mismo orden que `cpu0..cpuN`; vacío hasta
    /// tener la segunda muestra o si el contador de algún núcleo no da
    /// un delta válido.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub per_core_pct: Vec<f64>,
    /// Número de núcleos que reporta `/proc/stat` (`0` si no se pudo leer).
    #[serde(default)]
    pub core_count: u32,
    /// `[load1, load5, load15]` de `/proc/loadavg`; `None` si no se pudo
    /// leer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_avg: Option<[f64; 3]>,
    /// Frecuencia media actual en MHz (`cpuinfo`/cpufreq); `None` si no
    /// está disponible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_mhz: Option<f64>,
}

/// Mutaciones de filesystem que el daemon puede hacer en nombre de la UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FsOp {
    /// `chmod`: cambia modos POSIX.
    Chmod,
    /// `chown`: cambia dueño y grupo.
    Chown,
    /// `rename`: mueve o renombra una entrada.
    Rename,
    /// `delete`: borra un archivo o directorio (el daemon decide la política
    /// de seguridad, p. ej. sin borrado recursivo sobre el rootfs).
    Delete,
    /// `mkdir`: crea un directorio (con padres según `args`).
    Mkdir,
}

/// Estado semántico de una sesión PTY (vista Tasks/Procesos, PLAN.md §11.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    /// La sesión existe y no hay comando activo.
    Idle,
    /// Hay un comando activo en la sesión.
    Running,
    /// El comando terminó (el `pid_tree` ya no vive).
    Exited,
    /// El comando falló o la sesión murió inesperadamente.
    Failed,
}

/// Client → guest (PLAN.md §11.3). Discriminador en el campo `type`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ClientMessage {
    /// Handshake de conexión/sesión: identifica al cliente y la distro.
    #[serde(rename = "hello")]
    Hello {
        /// Id opcional: el daemon lo ecoa en [`ServerMessage::HelloAck`]
        /// (o en el `error` de version mismatch) para correlacionar el
        /// handshake por la misma ruta que el resto de peticiones
        /// (hueco de contrato 2, resuelto en P1.3b).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// Versión de protocolo del cliente; el daemon la compara con
        /// [`PROTOCOL_VERSION`] y responde `error` si no coincide.
        protocol_version: u32,
        /// Quién habla: `arpia-engine`, `arpia-cli`…
        client: String,
        /// [`CompatibilityKey`](arpia_core::store::CompatibilityKey) del
        /// rootfs (ej. `ubuntu-noble-arm64`). El daemon NO lo valida:
        /// anuncia el suyo en `hello_ack` y el motor compara con el
        /// manifest del store (decisión P1.3b: la validación vive en el
        /// cliente, que es quien conoce el manifest).
        compatibility_key: String,
    },
    /// Latencia/latido: el daemon responde [`ServerMessage::Pong`] con el
    /// mismo `ts`.
    #[serde(rename = "ping")]
    Ping {
        /// Id opcional para correlacionar la respuesta.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// Marca de tiempo del emisor en milisegundos epoch.
        ts: u64,
    },
    /// Suscripción a la tabla de procesos: el daemon emite
    /// [`ServerMessage::ProcSnapshot`] y luego [`ServerMessage::ProcDelta`]
    /// cada `interval_ms` (el daemon lo acota a un mínimo de 300 ms, regla
    /// de backpressure de PLAN.md §11.3).
    #[serde(rename = "proc/watch")]
    ProcWatch {
        /// Id opcional; snapshot y deltas lo devuelven para correlación.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// Intervalo pedido entre deltas, en milisegundos.
        interval_ms: u64,
        /// Incluir `cpu_pct` por proceso (costoso: exige dos muestras).
        #[serde(default)]
        include_cpu: bool,
        /// Incluir `mem_rss_kb`/`mem_pss_kb` por proceso.
        #[serde(default)]
        include_mem: bool,
    },
    /// Suscripción al progreso normalizado de apt/dpkg (P1.3c).
    #[serde(rename = "apt/subscribe_progress")]
    AptSubscribeProgress,
    /// Arranque de un servidor LSP dentro del guest (P1.3c).
    #[serde(rename = "lsp/start")]
    LspStart {
        /// Binario del servidor dentro del guest (ej. `rust-analyzer`).
        server: String,
        /// Raíz del proyecto LSP (ruta lógica o del guest).
        root: String,
        /// Args extra del servidor.
        #[serde(default)]
        args: Vec<String>,
    },
    /// Mensaje LSP hacia una sesión activa (payload JSON ya formado).
    #[serde(rename = "lsp/msg")]
    LspMsg {
        /// Sesión devuelta por `lsp/start`.
        session_id: u64,
        /// Payload LSP crudo (el framing se hace fuera del payload).
        payload: Value,
    },
    /// Parada de una sesión LSP (P1.3c).
    #[serde(rename = "lsp/stop")]
    LspStop {
        /// Sesión a terminar.
        session_id: u64,
    },
    /// Mutación sensible de filesystem ejecutada con semántica Linux real
    /// del guest (regla dura de PLAN.md §11.2).
    #[serde(rename = "fs/mutate")]
    FsMutate {
        /// Id opcional para correlacionar el ack.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// Operación a realizar.
        op: FsOp,
        /// Ruta del guest (lógica o absoluta dentro del rootfs).
        path: String,
        /// Argumentos de la operación (ej. modo para `chmod`, uid/gid para
        /// `chown`, destino para `rename`); [`Value::Null`] si no aplica.
        #[serde(default)]
        args: Value,
    },
    /// Comando one-shot con semántica Linux real y timeout opcional.
    #[serde(rename = "exec/one_shot")]
    ExecOneShot {
        /// Id opcional para correlacionar el resultado.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// Programa dentro del guest (ej. `cargo`).
        cmd: String,
        /// Args del programa.
        #[serde(default)]
        args: Vec<String>,
        /// cwd del guest; `None` deja el cwd del propio daemon.
        #[serde(default)]
        cwd: Option<String>,
        /// Variables extra de entorno (se suman al entorno del daemon).
        #[serde(default)]
        env: BTreeMap<String, String>,
        /// Timeout en ms; al vencer se mata al proceso y `code` refleja la
        /// señal. `None` = sin timeout.
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    /// Lista de sesiones PTY vivas del guest.
    #[serde(rename = "session/list")]
    SessionList,
    /// Mata una sesión PTY del guest por pid.
    #[serde(rename = "session/kill")]
    SessionKill {
        /// Pid de la sesión a terminar.
        pid: i32,
    },
    /// Señal a un proceso del guest (P1.3b: cerrar procesos desde la
    /// vista Procesos). El daemon valida el objetivo (rechaza `pid <= 0`,
    /// el pid 1 y al propio daemon) y responde [`ServerMessage::ProcKillAck`].
    #[serde(rename = "proc/kill")]
    ProcKill {
        /// Id opcional para correlacionar el ack.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// Pid del proceso a señalar.
        pid: i32,
        /// Señal Linux a enviar; `None` = SIGTERM (15).
        #[serde(default)]
        sig: Option<i32>,
    },
    /// Apagado ordenado: el daemon termina y el pipe da EOF.
    #[serde(rename = "shutdown")]
    Shutdown,
}

impl ClientMessage {
    /// El id de correlación de la petición, si la lleva (P1.3b: los
    /// errores generados en el dispatch —`not_implemented`, frames
    /// corruptos— lo ecoan para poder resolverse como respuesta).
    #[must_use]
    pub fn correlation_id(&self) -> Option<u64> {
        match self {
            Self::Hello { id, .. }
            | Self::Ping { id, .. }
            | Self::ProcWatch { id, .. }
            | Self::ProcKill { id, .. }
            | Self::FsMutate { id, .. }
            | Self::ExecOneShot { id, .. } => *id,
            Self::AptSubscribeProgress
            | Self::LspStart { .. }
            | Self::LspMsg { .. }
            | Self::LspStop { .. }
            | Self::SessionList
            | Self::SessionKill { .. }
            | Self::Shutdown => None,
        }
    }
}

/// Guest → client (PLAN.md §11.3). Discriminador en el campo `type`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ServerMessage {
    /// Respuesta al `hello`: identidad y capacidades del daemon.
    #[serde(rename = "hello_ack")]
    HelloAck {
        /// Id ecoado del `hello` (P1.3b: correlación del handshake).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// Versión del binario arpia-agent.
        agent_version: String,
        /// Pid del daemon dentro del guest.
        pid: u32,
        /// Identidad del rootfs (ej. `ubuntu-noble-arm64`); el motor lo
        /// compara con su propia expectativa al reconectar.
        rootfs_id: String,
        /// [`CompatibilityKey`](arpia_core::store::CompatibilityKey) que el
        /// daemon cree que sirve este rootfs.
        compatibility_key: String,
        /// Capacidades declaradas (ej. `proc`, `exec`, `fs-mutate`); las que
        /// el daemon aún no implementa se anuncian como `not_implemented` en
        /// su lugar, no se omiten en silencio.
        capabilities: Vec<String>,
    },
    /// Respuesta al `ping`: eco del `ts` (y del `id` si venía).
    #[serde(rename = "pong")]
    Pong {
        /// Id ecoado de la petición.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// Marca de tiempo ecoada de la petición.
        ts: u64,
    },
    /// Tabla completa de procesos (primera emisión de un `proc/watch`).
    #[serde(rename = "proc/snapshot")]
    ProcSnapshot {
        /// Id ecoado del `proc/watch`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// Momento de la muestra, ms epoch.
        ts: u64,
        /// Proceses vivos en la muestra.
        processes: Vec<ProcessInfo>,
        /// Memoria del guest (`/proc/meminfo`); `None` si el agente no
        /// pudo leerla (kernel sin `MemTotal`). Opcional para seguir
        /// hablando con agentes previos a P1.4.3.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        memory: Option<GuestMemory>,
        /// Métricas globales del guest (`/proc/stat`, `/proc/loadavg`,
        /// `cpuinfo`); `None` con agentes previos al panel de recursos.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stats: Option<GuestStats>,
    },
    /// Cambio de la tabla desde el último frame (nace/muere/cambia).
    #[serde(rename = "proc/delta")]
    ProcDelta {
        /// Id ecoado del `proc/watch`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// Momento del delta, ms epoch.
        ts: u64,
        /// Procesos nuevos o cambiados.
        upserts: Vec<ProcessInfo>,
        /// Pids que ya no viven.
        removals: Vec<i32>,
        /// Memoria del guest al momento del delta (`/proc/meminfo`).
        /// Opcional: los agentes previos a P1.4.3 no lo mandan.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        memory: Option<GuestMemory>,
        /// Métricas globales del guest al momento del delta. Opcional:
        /// los agentes previos al panel de recursos no lo mandan.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stats: Option<GuestStats>,
    },
    /// Progreso normalizado de apt/dpkg (P1.3c).
    #[serde(rename = "apt/progress")]
    AptProgress {
        /// Fase del progreso (ej. `updating`, `unpacking`, `configuring`).
        phase: String,
        /// Paquete al que pertenece el evento.
        package: String,
        /// Porcentaje 0–100 cuando la fase lo permite.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        percent: Option<f64>,
        /// Línea cruda de apt/dpkg para diagnóstico.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        raw: Option<String>,
    },
    /// Mensaje LSP saliente de una sesión (P1.3c).
    #[serde(rename = "lsp/msg")]
    LspMsg {
        /// Sesión a la que pertenece.
        session_id: u64,
        /// Payload LSP crudo.
        payload: Value,
    },
    /// Ack de un `fs/mutate`.
    #[serde(rename = "fs/mutate_ack")]
    FsMutateAck {
        /// Id ecoado de la petición.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// Operación que se ackeas.
        op: FsOp,
        /// Ruta de la petición.
        path: String,
        /// `true` cuando la mutación tuvo éxito.
        ok: bool,
        /// Descripción del fallo cuando `ok` es `false`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Ack de un `proc/kill`.
    #[serde(rename = "proc/kill_ack")]
    ProcKillAck {
        /// Id ecoado de la petición.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// Pid de la petición.
        pid: i32,
        /// `true` cuando la señal se entregó.
        ok: bool,
        /// Descripción del fallo cuando `ok` es `false` (ej. el proceso
        /// ya murió: ESRCH).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        /// Estado final observado por el daemon tras entregar la señal
        /// (P1.4.4): `gone` (murió con SIGTERM), `killed` (hizo falta
        /// SIGKILL), `zombie` (murió, el padre aún no lo reapienta) o
        /// `alive` (sigue vivo tras la escalada). `None` = no verificado
        /// (fallo de entrega o error de validación). Campo opcional con
        /// `serde(default)`: clientes viejos lo ignoran sin romperse.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<String>,
    },
    /// Resultado de un `exec/one_shot`.
    #[serde(rename = "exec/result")]
    ExecResult {
        /// Id ecoado de la petición.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// Exit code; `None` cuando el proceso murió por señal o timeout.
        code: Option<i32>,
        /// `true` cuando el daemon mató al proceso por vencer
        /// `timeout_ms` (P1.3b: distingue timeout de señal en el
        /// [`code`](Self::code) `None`).
        #[serde(default, skip_serializing_if = "is_false")]
        killed: bool,
        /// stdout capturado (topado por el agente a `MAX_CAPTURE` por
        /// stream, P1.5.3: antes `read_to_end` sin tope podía producir un
        /// frame mayor al cap de 8 MiB y matar el stream).
        stdout: String,
        /// stderr capturado (mismo tope que [`stdout`](Self::stdout)).
        stderr: String,
        /// Duración medida en el guest, en ms.
        duration_ms: u64,
        /// `Some(true)` cuando stdout superó el tope de captura del agente
        /// y quedó truncado (P1.5.3). Campo opcional con `serde(default)`:
        /// clientes viejos lo ignoran sin romperse.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stdout_truncated: Option<bool>,
        /// `Some(true)` cuando stderr superó el tope de captura del agente
        /// y quedó truncado (P1.5.3).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stderr_truncated: Option<bool>,
    },
    /// Cambio semántico del estado de una sesión PTY (push, sin id).
    #[serde(rename = "session/event")]
    SessionEvent {
        /// Sesión afectada.
        session_id: u64,
        /// Estado nuevo.
        state: SessionState,
        /// Comando activo cuando el estado es [`SessionState::Running`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        active_cmd: Option<String>,
        /// Árbol de pids de la sesión (shell + hijos).
        pid_tree: Vec<i32>,
    },
    /// Error genérico: código de [`error_codes`] + mensaje legible.
    #[serde(rename = "error")]
    Error {
        /// Id de la petición que originó el error, cuando se puede
        /// correlacionar (P1.3b: los errores entran a la ruta de
        /// correlación en vez de caer siempre al canal de eventos).
        /// `None` para errores sin petición (frame corrupto, error
        /// previo al `hello`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// Código_machine entre los de [`error_codes`].
        code: String,
        /// Mensaje legible para el registro y la UI.
        message: String,
    },
}

/// `skip_serializing_if` para el flag `killed` (el campo omitido en el
/// cable cuando es `false` mantiene los frames cortos).
fn is_false(value: &bool) -> bool {
    !*value
}

/// Por qué un frame no se pudo leer o escribir.
#[derive(Debug)]
pub enum FrameError {
    /// El bloque de headers no se pudo interpretar (falta
    /// `Content-Length`, valor malformado, separador ausente).
    Header(String),
    /// El `Content-Length` announced excede [`MAX_FRAME_BYTES`].
    TooLarge(usize),
    /// El stream terminó a mitad de un frame (el daemon murió o el pipe se
    /// cerró: para el cliente es la señal de respawn).
    UnexpectedEof,
    /// Serialización/deserialización JSON falló.
    Json(serde_json::Error),
    /// La IO subyacente falló.
    Io(io::Error),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Header(detail) => write!(f, "malformed frame header: {detail}"),
            Self::TooLarge(n) => write!(
                f,
                "frame payload of {n} bytes exceeds the {MAX_FRAME_BYTES} byte cap"
            ),
            Self::UnexpectedEof => write!(f, "stream ended mid-frame"),
            Self::Json(e) => write!(f, "frame payload is not valid protocol json: {e}"),
            Self::Io(e) => write!(f, "frame io failure: {e}"),
        }
    }
}

impl std::error::Error for FrameError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Json(e) => Some(e),
            Self::Io(e) => Some(e),
            Self::Header(_) | Self::TooLarge(_) | Self::UnexpectedEof => None,
        }
    }
}

impl From<io::Error> for FrameError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<serde_json::Error> for FrameError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

/// Escribe un mensaje como frame `Content-Length`framed.
///
/// Serializa primero y escribe al writer completo: un writer a medio
/// escribir no produce frames parciales visibles para el lector.
///
/// # Errors
/// Devuelve [`FrameError::Json`] si el mensaje no serializa y
/// [`FrameError::Io`] si el writer falla.
pub fn write_frame<W: Write>(w: &mut W, payload: &[u8]) -> Result<(), FrameError> {
    write!(w, "Content-Length: {}\r\n\r\n", payload.len())?;
    w.write_all(payload)?;
    w.flush()?;
    Ok(())
}

/// Lee un frame completo y devuelve su payload JSON.
///
/// Consume líneas de header hasta el separador en blanco (`\r\n`), exige
/// `Content-Length` y lee exactamente N bytes. Otros headers
/// (p. ej. `Content-Type`) se ignoran. Cada línea de header está acotada a
/// [`MAX_HEADER_LINE`](const.MAX_HEADER_LINE.html) (P1.5.2): una línea sin
/// `\n` no puede hacer crecer el lector sin límite.
///
/// # Errors
/// [`FrameError::Header`] si falta o es malformado el length,
/// [`FrameError::TooLarge`] si excede [`MAX_FRAME_BYTES`] —en ese caso el
/// stream YA quedó resincronizado (se consumieron el resto de los headers
/// y el payload anunciado en chunks acotados), P1.5.2—,
/// [`FrameError::UnexpectedEof`] si el stream termina antes del frame
/// completo, [`FrameError::Json`] si el payload no es JSON válido y
/// [`FrameError::Io`] si la lectura falla.
pub fn read_frame<R: Read + std::io::BufRead>(r: &mut R) -> Result<Value, FrameError> {
    let mut length: Option<usize> = None;
    let mut oversize: Option<usize> = None;
    loop {
        // Línea acotada (P1.5.2): se lee vía el buffer del `BufRead` con
        // `take(MAX_HEADER_LINE + 1)` —si la línea supera el tope se corta
        // ahí sin asignar lo hostil. Los bytes posteriores al `\n` quedan
        // en el buffer del `BufRead` para el siguiente frame (el iterador
        // `Bytes` lee de a un byte vía `read_buf`: lo no cedido nunca sale
        // del buffer interno de `R`).
        let mut line: Vec<u8> = Vec::new();
        let mut ended = false;
        for b in r.bytes().take(MAX_HEADER_LINE + 1) {
            let b = b.map_err(FrameError::Io)?;
            if b == b'\n' {
                ended = true;
                break;
            }
            line.push(b);
        }
        if !ended {
            return Err(if line.len() > MAX_HEADER_LINE {
                FrameError::Header(format!(
                    "header line exceeds the {MAX_HEADER_LINE} byte cap"
                ))
            } else {
                FrameError::UnexpectedEof
            });
        }
        if line.is_empty() || line == b"\r" {
            break;
        }
        let line = String::from_utf8_lossy(&line);
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| FrameError::Header(format!("no colon in header line {line:?}")))?;
        if name.eq_ignore_ascii_case("content-length") {
            let n: usize = value
                .trim()
                .parse()
                .map_err(|_| FrameError::Header(format!("bad Content-Length {value:?}")))?;
            if n > MAX_FRAME_BYTES {
                oversize = Some(n);
                break;
            }
            length = Some(n);
        }
    }
    if let Some(n) = oversize {
        // P1.5.2: resincronizar ANTES de reportar. El código viejo devolvía
        // `TooLarge` dejando en el stream el resto de los headers + el
        // separador + el payload, y el `skip_payload(n)` del agente caía
        // `n` bytes desde una posición equivocada (desfasado los headers
        // sobrantes y el `\r\n`): el siguiente frame se leía desalineado y
        // el daemon quedaba funcionalmente muerto. Ahora se consumen el
        // resto del bloque de headers y el payload anunciado en chunks
        // acotados, así el stream queda alineado con el frame siguiente.
        resync_after_oversize(r, n);
        return Err(FrameError::TooLarge(n));
    }
    let length =
        length.ok_or_else(|| FrameError::Header("missing Content-Length header".to_owned()))?;
    let mut buf = vec![0u8; length];
    r.read_exact(&mut buf).map_err(|e| match e.kind() {
        io::ErrorKind::UnexpectedEof => FrameError::UnexpectedEof,
        _ => FrameError::Io(e),
    })?;
    Ok(serde_json::from_slice(&buf)?)
}

/// Resincronización best-effort tras un `Content-Length` oversized: consume
/// el resto del bloque de headers (acotado: 8 KiB por línea y 64 KiB en
/// total —una cadena hostil de headers infinitos no puede sostener al
/// lector) y luego el payload anunciado en chunks acotados (nunca se
/// asigna el tamaño anunciado). Si el stream se acaba o el presupuesto se
/// agota, deja lo que sea y retorna: el próximo `read_frame` fallará y el
/// caller respawneará (el contrato de [`FrameError`] ya lo contempla).
fn resync_after_oversize<R: Read + std::io::BufRead>(r: &mut R, announced: usize) {
    const CHUNK: usize = 64 * 1024;
    const HEADER_BUDGET: usize = 64 * 1024;

    // Resto de headers hasta el separador en blanco (o hasta agotar el
    // presupuesto / el stream).
    let mut budget = HEADER_BUDGET;
    'headers: loop {
        let mut line: Vec<u8> = Vec::new();
        let mut ended = false;
        for b in r.bytes().take(MAX_HEADER_LINE + 1) {
            let Ok(b) = b else { break 'headers };
            if b == b'\n' {
                ended = true;
                break;
            }
            line.push(b);
            budget = budget.saturating_sub(1);
            if budget == 0 {
                break 'headers;
            }
        }
        // Separador en blanco (o línea vacía) = fin del bloque; sin
        // `\n` = EOF o tope de línea: el best-effort termina acá.
        if !ended || line.is_empty() || line == b"\r" {
            break;
        }
    }

    // Payload anunciado en chunks: nunca más de CHUNK en memoria.
    let mut buf = vec![0u8; CHUNK];
    let mut remaining = announced;
    while remaining > 0 {
        let take = CHUNK.min(remaining);
        match r.read(&mut buf[..take]) {
            Ok(0) | Err(_) => break,
            Ok(n) => remaining -= n,
        }
    }
}

/// Escribe un [`ClientMessage`] frameado. Ver [`write_frame`].
///
/// # Errors
/// Igual que [`write_frame`].
pub fn write_client_message<W: Write>(w: &mut W, msg: &ClientMessage) -> Result<(), FrameError> {
    write_frame(w, &serde_json::to_vec(msg)?)
}

/// Lee un [`ClientMessage`] de un frame. Ver [`read_frame`].
///
/// # Errors
/// Igual que [`read_frame`], más [`FrameError::Json`] si el payload no
/// encaja en [`ClientMessage`].
pub fn read_client_message<R: Read + std::io::BufRead>(
    r: &mut R,
) -> Result<ClientMessage, FrameError> {
    Ok(serde_json::from_value(read_frame(r)?)?)
}

/// Escribe un [`ServerMessage`] frameado. Ver [`write_frame`].
///
/// # Errors
/// Igual que [`write_frame`].
pub fn write_server_message<W: Write>(w: &mut W, msg: &ServerMessage) -> Result<(), FrameError> {
    write_frame(w, &serde_json::to_vec(msg)?)
}

/// Lee un [`ServerMessage`] de un frame. Ver [`read_frame`].
///
/// # Errors
/// Igual que [`read_frame`], más [`FrameError::Json`] si el payload no
/// encaja en [`ServerMessage`].
pub fn read_server_message<R: Read + std::io::BufRead>(
    r: &mut R,
) -> Result<ServerMessage, FrameError> {
    Ok(serde_json::from_value(read_frame(r)?)?)
}
