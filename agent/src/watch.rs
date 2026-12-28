//! Hilo dedicado de `proc/watch`: emite el [`ServerMessage::ProcSnapshot`]
//! inicial y luego [`ServerMessage::ProcDelta`] cada `interval` (ya acotado a
//! ≥ 300 ms en el dispatch de [`crate::run`]) hasta que llegue otro `Watch`
//! (resetea el sampler y re-emite snapshot) o [`Cmd::Stop`].
//!
//! # Por qué hilo dedicado
//!
//! El loop principal lee stdin de forma bloqueante y no puede dormir entre
//! muestras sin dejar de responder `ping`/`exec`. El watch, en cambio, vive
//! aquí y solo **publica** por el canal del writer único
//! ([`crate::WriterCmd`]): nunca toca el writer directamente, así que no hay
//! contención con las respuestas del loop (ver doc del módulo raíz).
//!
//! # Parada
//!
//! `Cmd::Stop` se recibe por `recv_timeout` en cada ciclo: la parada es
//! inmediata (el join del scope no puede colgarse). Un `Watch` nuevo simplemente
//! resetea el [`Sampler`] y vuelve a emitir snapshot: la suscripción anterior
//! queda reemplazada sin hilos huérfanos.

use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError};

use arpia_core::agent::ServerMessage;

use crate::procfs::{Sampler, SystemSampler, read_meminfo};
use crate::{WriterCmd, now_ms};

/// Órdenes de control del hilo de watch.
pub(crate) enum Cmd {
    /// (Re)configura la suscripción: snapshot inmediato + deltas periódicos.
    Watch(Request),
    /// Parada ordenada del hilo (flush final lo hace el writer).
    Stop,
}

/// Parámetros de una suscripción `proc/watch` ya normalizados.
#[derive(Clone)]
pub(crate) struct Request {
    /// Id ecoado en snapshot y deltas.
    pub id: Option<u64>,
    /// Intervalo entre deltas, ya acotado a ≥ 300 ms por el dispatch.
    pub interval: std::time::Duration,
    /// Incluir `cpu_pct` por proceso.
    pub include_cpu: bool,
    /// Incluir `mem_rss_kb` por proceso.
    pub include_mem: bool,
}

/// Rootfs-proot: dentro del guest `/proc` es el pseudo-filesystem real del
/// guest; el path es fijo pero se pasa como parámetro para mantener el
/// muestreo genérico (y testeable con dirs falsos en el futuro).
const PROC_DIR: &str = "/proc";

/// Loop del hilo de watch hasta [`Cmd::Stop`] o la muerte del canal.
pub(crate) fn run(ctrl: Receiver<Cmd>, out: SyncSender<WriterCmd>) {
    let mut sampler = Sampler::default();
    let mut system = SystemSampler::default();
    let proc_dir = Path::new(PROC_DIR);

    // Suscripción activa: None = sin watch (solo se bloquea en ctrl).
    let mut active: Option<Request> = None;

    loop {
        let Some(req) = active.clone() else {
            // Sin suscripción: esperar orden (bloqueado, sin CPU).
            match ctrl.recv() {
                Ok(Cmd::Watch(req)) => active = Some(req),
                Ok(Cmd::Stop) | Err(_) => break,
            }
            continue;
        };

        // Snapshot inmediato de la (re)suscripción (nunca se pierde:
        // publish bloqueante, ver doc).
        let processes = sampler.snapshot(proc_dir, req.include_cpu, req.include_mem);
        let memory = read_meminfo(proc_dir);
        let stats = system.sample(proc_dir);
        if publish(
            &out,
            ServerMessage::ProcSnapshot {
                id: req.id,
                ts: now_ms(),
                processes,
                memory,
                stats: Some(stats),
            },
            false,
        ) {
            return;
        }

        // Ciclo de deltas hasta el próximo comando.
        loop {
            match ctrl.recv_timeout(req.interval) {
                Err(RecvTimeoutError::Timeout) => {
                    let delta = sampler.delta(proc_dir, req.include_cpu, req.include_mem);
                    let memory = read_meminfo(proc_dir);
                    let stats = system.sample(proc_dir);
                    if publish(
                        &out,
                        ServerMessage::ProcDelta {
                            id: req.id,
                            ts: now_ms(),
                            upserts: delta.upserts,
                            removals: delta.removals,
                            memory,
                            stats: Some(stats),
                        },
                        true,
                    ) {
                        return;
                    }
                }
                Ok(Cmd::Watch(next)) => {
                    // Reemplazo: reset + snapshot en la vuelta exterior.
                    active = Some(next);
                    break;
                }
                Ok(Cmd::Stop) | Err(_) => return,
            }
        }
    }
}

/// Publica `msg` en el canal del writer. Devuelve `true` si el canal murió
/// (writer/daemon yéndose): el watch termina sin pánico.
///
/// P1.5.1 (conflation): los deltas periódicos usan `try_send` —con la cola
/// llena ([`crate::WRITER_QUEUE_CAP`]) se **descartan**: el próximo tick
/// llega más fresco y la cola no crece sin límite si el client deja de
/// leer (OOM gradual en la tablet, auditoría Qwen). El snapshot es la
/// excepción: es el único mensaje que materializa la tabla en el UI, así
/// que usa `send` bloqueante (nunca se pierde; si el writer murió, el
/// `Err` termina el watch).
fn publish(out: &SyncSender<WriterCmd>, msg: ServerMessage, periodic: bool) -> bool {
    let cmd = WriterCmd::Msg(Box::new(msg));
    if !periodic {
        // Snapshot: bloqueante, nunca se pierde.
        return out.send(cmd).is_err();
    }
    match out.try_send(cmd) {
        Ok(()) => false,
        // Cola llena = delta conflado (el próximo tick gana); el patrón
        // cubre ambos variants de `WriterCmd` para ser exhaustivo.
        Err(TrySendError::Full(WriterCmd::Msg(_))) => false,
        Err(TrySendError::Full(WriterCmd::Stop)) | Err(TrySendError::Disconnected(_)) => true,
    }
}
