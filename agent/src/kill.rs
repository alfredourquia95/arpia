//! `proc/kill` (P1.3b): entrega una señal a un proceso del guest con
//! kill(2). Reglas de seguridad del objetivo (decisión de contrato):
//!
//! - `pid <= 0` → `invalid_request` (0 mataría al grupo del daemon;
//!   negativos no existen).
//! - `pid == 1` → `invalid_request`: el init del namespace de uProot es
//!   el supervisor de sesiones; matarlo tira el guest entero.
//! - `pid == propio` → `invalid_request`: el daemon se mataría a sí mismo
//!   (y con él la tabla de procesos que la UI está mirando).
//! - Señal fuera de `1..=64` → `invalid_request`.
//!
//! El fallo del syscall **no** es un `error` de protocolo: se reporta
//! como `proc/kill_ack { ok: false }` porque es el resultado esperado de
//! una carrera común (el proceso murió justo antes: ESRCH). El cliente
//! lo trata como feedback de UI, no como rotura del canal.

use arpia_core::agent::{ServerMessage, error_codes};

/// SIGTERM: la señal por defecto (cierre educado; el resto de la UI
/// puede pedir SIGKILL explícitamente más adelante).
const DEFAULT_SIG: i32 = 15;

/// Rango de señales válidas en Linux (1 = SIGHUP … 64 = SIGMAX+1-1).
const MIN_SIG: i32 = 1;
const MAX_SIG: i32 = 64;

/// Procesa un `proc/kill` y produce su ack (o el error de validación).
pub(crate) fn handle(id: Option<u64>, pid: i32, sig: Option<i32>) -> ServerMessage {
    let sig = sig.unwrap_or(DEFAULT_SIG);
    if pid <= 0 {
        return invalid(id, "pid inválido (debe ser > 0)");
    }
    if pid == 1 {
        return invalid(id, "no se puede matar el init del guest (pid 1)");
    }
    if pid == i32::try_from(std::process::id()).unwrap_or(i32::MIN) {
        return invalid(id, "no se puede matar al propio daemon");
    }
    if !(MIN_SIG..=MAX_SIG).contains(&sig) {
        return invalid(id, "señal fuera de rango (1..=64)");
    }
    // SAFETY: kill(2) con pid validado y señal en rango; no hay punteros
    // ni estados que mantener. El único "daño" posible es señalar un
    // proceso ajeno, que es exactamente lo que el mensaje pide.
    let rc = unsafe { libc::kill(pid, sig) };
    if rc == 0 {
        return ServerMessage::ProcKillAck {
            id,
            pid,
            ok: true,
            error: None,
        };
    }
    let errno = std::io::Error::last_os_error()
        .raw_os_error()
        .unwrap_or_default();
    let detail = match errno {
        libc::ESRCH => "el proceso ya no existe".to_owned(),
        libc::EPERM => "sin permiso para señalar ese proceso".to_owned(),
        libc::EINVAL => "señal inválida para este proceso".to_owned(),
        other => format!("fallo al señalar el proceso (errno {other})"),
    };
    ServerMessage::ProcKillAck {
        id,
        pid,
        ok: false,
        error: Some(detail),
    }
}

/// Error de validación de la petición (objetivo o señal imposibles).
fn invalid(id: Option<u64>, message: &str) -> ServerMessage {
    ServerMessage::Error {
        id,
        code: error_codes::INVALID_REQUEST.to_owned(),
        message: message.to_owned(),
    }
}
