//! `proc/kill` (P1.3b): entrega una señal a un proceso del guest con
//! kill(2) y **verifica el resultado** (P1.4.4). `ok: true` solo
//! significa "la señal se entregó": un zombie absorbe SIGTERM (kill(2)
//! devuelve 0) y un proceso parado bajo ptrace puede ignorarla. Antes
//! de señalar, el daemon lee el estado del objetivo; tras la entrega
//! observa `/proc/<pid>` y escala a SIGKILL si sigue vivo. El ack
//! reporta el destino final:
//!
//! - `gone` — murió con la señal pedida (un `Z` observado después es
//!   solo latencia de reapado del padre, no un zombie reportable).
//! - `killed` — hizo falta escalar a SIGKILL (la señal fue ignorada).
//! - `zombie` — ya era zombie ANTES de la señal: absorbe todo (hasta
//!   SIGKILL); solo el padre puede liberarlo. Dato clave para la UI:
//!   la fila puede persistir en `/proc` pero el proceso está muerto.
//! - `alive` — sobrevivió incluso a SIGKILL (parada de kernel/ptrace).
//!
//! Reglas de seguridad del objetivo (decisión de contrato):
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
//!
//! # Costo y riesgo residual
//!
//! El handler bloquea el loop del daemon hasta ~2×300 ms (presupuestos
//! de observación); la muerte típica se observa en la primera muestra
//! (~25 ms) y un zombie es inmediato (nunca muere). Riesgo conocido: un
//! pid reutilizado dentro de la ventana de observación haría que la
//! escalada señalara al nuevo dueño del pid — los presupuestos cortos
//! (300 ms) acotan la ventana; se documenta aquí y en PLAN §12.

use std::path::Path;
use std::time::{Duration, Instant};

use arpia_core::agent::{ServerMessage, error_codes};

use crate::procfs::read_state;

/// SIGTERM: la señal por defecto (cierre educado; el resto de la UI
/// puede pedir SIGKILL explícitamente más adelante).
const DEFAULT_SIG: i32 = 15;

/// SIGKILL: destino de la escalada cuando el objetivo ignora la señal.
const SIGKILL: i32 = 9;

/// Rango de señales válidas en Linux (1 = SIGHUP … 64 = SIGMAX+1-1).
const MIN_SIG: i32 = 1;
const MAX_SIG: i32 = 64;

/// Rootfs-proot: mismo rationale que [`crate::watch::PROC_DIR`] — el
/// /proc del guest es el real; fijo pero explícito.
const PROC_DIR: &str = "/proc";

/// Presupuesto de observación tras entregar la señal pedida.
const VERIFY_AFTER_SIG: Duration = Duration::from_millis(300);

/// Presupuesto de observación tras la escalada a SIGKILL.
const VERIFY_AFTER_KILL: Duration = Duration::from_millis(300);

/// Intervalo entre muestras de `/proc`.
const POLL_STEP: Duration = Duration::from_millis(25);

/// Estados finales reportados en el ack (`state` de `proc/kill_ack`).
const ST_GONE: &str = "gone";
const ST_KILLED: &str = "killed";
const ST_ZOMBIE: &str = "zombie";
const ST_ALIVE: &str = "alive";

/// Lo que `/proc/<pid>` mostró dentro del presupuesto de observación.
enum Observed {
    /// El pid desapareció de `/proc` (murió y fue reapienta).
    Gone,
    /// Estado `Z`: murió pero el padre aún no lo reapienta.
    Zombie,
    /// Sigue presente y no-zombie tras gastar el presupuesto.
    Alive,
}

/// Observa `/proc/<pid>` hasta `budget`: `Gone` en cuanto el pid
/// desaparece, `Zombie` en cuanto el estado es `Z`, `Alive` si el
/// presupuesto vence con el proceso vivo.
fn observe(pid: i32, budget: Duration) -> Observed {
    let deadline = Instant::now() + budget;
    loop {
        match read_state(Path::new(PROC_DIR), pid) {
            None => return Observed::Gone,
            Some('Z') => return Observed::Zombie,
            Some(_) => {
                if Instant::now() >= deadline {
                    return Observed::Alive;
                }
                std::thread::sleep(POLL_STEP);
            }
        }
    }
}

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
    // P1.4.4: estado ANTES de señalar. Distingue "ya era zombie"
    // (absorbe todo; ninguna señal lo libera — solo el padre puede
    // reapientarlo) de "estaba vivo y murió con la señal" (un `Z`
    // observado después es latencia de reapado, no zombie reportable).
    let was_zombie = matches!(read_state(Path::new(PROC_DIR), pid), Some('Z'));
    // SAFETY: kill(2) con pid validado y señal en rango; no hay punteros
    // ni estados que mantener. El único "daño" posible es señalar un
    // proceso ajeno, que es exactamente lo que el mensaje pide.
    let rc = unsafe { libc::kill(pid, sig) };
    if rc != 0 {
        return delivery_error(id, pid);
    }
    if was_zombie {
        // SIGKILL tampoco haría nada: el zombie ya murió; su entrada en
        // /proc vive hasta que el padre reapiente. Reportarlo como
        // `zombie` es el dato que el cliente necesita para tratar la
        // fila como muerta.
        return ack(id, pid, ST_ZOMBIE, None);
    }
    // P1.4.4: entregado ≠ muerto. Verificar y, si hace falta, escalar.
    // P1.4.5: la guardia es `sig != SIGKILL`, NO `sig < SIGKILL` —
    // SIGKILL vale 9 y SIGTERM 15, así que `15 < 9` es falsa y la
    // escalada nunca disparaba (medido en tablet: "alive en 313 ms" =
    // un solo presupuesto de 300 ms, el SIGKILL jamás se envió).
    match observe(pid, VERIFY_AFTER_SIG) {
        // Murió con la señal pedida (`Z` aquí = murió y el padre aún no
        // lo reapienta: misma muerte, distinto registro en /proc).
        Observed::Gone | Observed::Zombie => ack(id, pid, ST_GONE, None),
        Observed::Alive if sig != SIGKILL => {
            // El objetivo ignoró la señal (ptrace-stop, stopped o un
            // handler que la descarta): escalar a SIGKILL, que el
            // kernel no permite ignorar.
            let rc2 = unsafe { libc::kill(pid, SIGKILL) };
            if rc2 != 0 {
                // Carrera: murió entre media señal y la escalada (o
                // EPERM). El ack de entrega fallida lo cuenta; el watch
                // resolverá la fila en el próximo delta.
                return delivery_error(id, pid);
            }
            match observe(pid, VERIFY_AFTER_KILL) {
                Observed::Gone | Observed::Zombie => ack(id, pid, ST_KILLED, None),
                Observed::Alive => ack(
                    id,
                    pid,
                    ST_ALIVE,
                    Some("sigue vivo tras SIGKILL (parada de kernel o ptrace; reintentar)"),
                ),
            }
        }
        // `sig` ya era SIGKILL y el objetivo sigue vivo: parada de
        // kernel o ptrace hostil; no hay señal stronger en Linux.
        Observed::Alive => ack(
            id,
            pid,
            ST_ALIVE,
            Some("sigue vivo tras SIGKILL (parada de kernel o ptrace; reintentar)"),
        ),
    }
}

/// Ack de entrega exitosa (`ok: true`) con el estado final observado.
fn ack(id: Option<u64>, pid: i32, state: &'static str, error: Option<&str>) -> ServerMessage {
    ServerMessage::ProcKillAck {
        id,
        pid,
        ok: true,
        error: error.map(str::to_owned),
        state: Some(state.to_owned()),
    }
}

/// Ack de fallo de entrega: no es un error de protocolo sino el
/// resultado esperado de una carrera común (ESRCH: el proceso murió
/// justo antes). El errno se mapea a detalle legible para la UI.
fn delivery_error(id: Option<u64>, pid: i32) -> ServerMessage {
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
        state: None,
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
