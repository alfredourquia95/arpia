//! The app's state (PLAN.md P1.1.1): a `Copy` struct of signals.
//!
//! Features read the signals in their bindings; writers are the store's
//! methods — and only the bridge ([`crate::bridge`]) calls them. The root
//! provides the store with `provide_context`; feature bodies reach it with
//! `use_context::<AppStore>()`.

use arpia_engine::services::env::EnvState;
use nsh_base::theme;
use nsh_core::prelude::*;

/// El color del dot de estado para un estado del entorno (DESIGN.md §3
/// fila 6): `warning` mientras prepara, `success` listo, `destructive`
/// en error; `Checking` es neutro. Los tokens `success`/`warning` no
/// son campos del Theme: se leen por nombre (el patrón de `badge.rs`).
pub fn env_tone(state: &EnvState) -> AdaptiveColor {
    match state {
        EnvState::Checking => theme().muted_foreground,
        EnvState::Preparing { .. } => theme().color("warning").unwrap_or(theme().muted_foreground),
        EnvState::Ready => theme().color("success").unwrap_or(theme().muted_foreground),
        EnvState::Failed { .. } => theme().destructive,
    }
}

/// Arpía's signals: what the spike UI shows today, what the P1.2 views
/// (welcome + panel) will gate and read tomorrow. `Copy` so components
/// capture it into bindings for free.
#[derive(Clone, Copy)]
pub struct AppStore {
    /// The structured environment state (WelcomeView's "Iniciar" waits
    /// for [`EnvState::Ready`]).
    env: Signal<EnvState>,
    /// The latest environment log line (the status strip).
    status: Signal<SharedString>,
}

impl Default for AppStore {
    fn default() -> Self {
        Self::new()
    }
}

impl AppStore {
    /// The initial store: the environment is being checked. Call inside
    /// an engine component body — signals need the runtime.
    pub fn new() -> Self {
        Self {
            env: signal(EnvState::Checking),
            status: signal(SharedString::from("Comprobando el entorno…")),
        }
    }

    // — Readers: bindings call these in component bodies.

    /// The environment state signal.
    pub fn env(&self) -> Signal<EnvState> {
        self.env
    }

    /// The status strip signal.
    pub fn status(&self) -> Signal<SharedString> {
        self.status
    }

    // — Writers: the bridge (drainer) is the only caller; producers emit
    //   [`BridgeEvent`](crate::bridge::BridgeEvent), never signals.

    /// Sets the environment state.
    pub fn set_env(&self, state: EnvState) {
        self.env.set(state);
    }

    /// Projects one log line: the status strip shows the latest.
    pub fn push_line(&self, line: impl Into<SharedString>) {
        self.status.set(line.into());
    }
}
