//! The UI-side crossing for the environment steps (PLAN.md §10 P1-U.4,
//! P1.1): all logic lives in `arpia_engine::services::env::EnvService`
//! (pure Rust, no NSH). This module spawns the background threads and
//! emits [`BridgeEvent`]s — the structured state and the log lines — on
//! the bridge's channel; producers never touch signals.

use std::sync::atomic::{AtomicBool, Ordering};

use arpia_engine::services::env::{EnvService, EnvState};

use crate::bridge::{self, BridgeEvent};

/// One prepare at a time (P1-T.9): a second click (or the boot run while
/// the user already pressed) reports instead of racing the same files.
static PREPARE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

/// Runs [`prepare`] on a background thread unless one is already running.
/// Returns whether this call started it. The flag clears when the run
/// ends —éxito, error o **pánico** (guard RAII, P1.5.8)— y la run reporta
/// ambos resultados por el bridge.
pub fn spawn_prepare() -> bool {
    if PREPARE_IN_FLIGHT.swap(true, Ordering::SeqCst) {
        bridge::emit(BridgeEvent::Line("preparación ya en curso…".to_string()));
        return false;
    }
    std::thread::spawn(|| {
        // P1.5.8: el `store(false)` manual después de `prepare()` dejaba el
        // flag en `true` para siempre si `prepare()` paniqueaba (el hilo
        // muere antes de la línea) —todos los clicks siguientes reportaban
        // "preparación ya en curso" hasta reiniciar la app (auditoría
        // Qwen). El guard limpia en `Drop`, que corre con el unwind del
        // pánico incluido.
        let _guard = PrepareGuard;
        prepare();
    });
    true
}

/// Limpia [`PREPARE_IN_FLIGHT`] al salir del hilo, incluso en pánico
/// (P1.5.8): `Drop` corre con el unwind, así el flag nunca queda pegado.
struct PrepareGuard;

impl Drop for PrepareGuard {
    fn drop(&mut self) {
        PREPARE_IN_FLIGHT.store(false, Ordering::SeqCst);
    }
}

/// Runs [`probe`] on a background thread (the probe stays manual: it
/// recreates `spike-app` every run).
pub fn spawn_probe() {
    std::thread::spawn(probe);
}

/// Step 1 — on-demand Ubuntu Base + NSH CLI. Thin wrapper: the service
/// does the work; every line and every structured state crosses the
/// bridge, which projects them into the store.
pub fn prepare() {
    let report = |line: String| bridge::emit(BridgeEvent::Line(line));
    let on_state = |state: EnvState| bridge::emit(BridgeEvent::Env(state));
    EnvService::new(arpia_engine::services::env::work_dir()).prepare_structured(&report, &on_state);
}

/// Step 2 — the device proof (P1-U.4): glibc shell and `nsh init` inside
/// the guest. Needs [`prepare`] first; the lines cross the bridge.
pub fn probe() {
    let report = |line: String| bridge::emit(BridgeEvent::Line(line));
    EnvService::new(arpia_engine::services::env::work_dir()).probe(&report);
}
