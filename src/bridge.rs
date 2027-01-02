//! The engine bridge (PLAN.md P1.1.2, the qrush-bridge pattern):
//! background threads produce [`BridgeEvent`]s on a bounded channel; the
//! drainer — a `set_interval` owned by the root component — coalesces
//! whatever arrived each tick and writes the [`AppStore`] signals. The
//! engine returns values; only the drainer writes signals, and nothing
//! heavy runs on the engine thread.
//!
//! The channel is `std::sync::mpsc::sync_channel` — bounded, like the
//! PLAN.md "tokio" wording intends, but tokio's `Receiver::try_recv`
//! needs `&mut` while `set_interval` takes a plain `Fn`; std's
//! `Receiver::try_recv(&self)` fits it with no dependencies (the shape
//! qrush's crossbeam channel had). A full channel drops events instead
//! of stalling producers: the env state coalesces to the latest and the
//! log lines are display-only.

use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::time::Duration;

use arpia_engine::services::env::EnvState;
use nsh_core::prelude::*;

use crate::store::AppStore;

/// What background threads tell the UI: the structured environment state
/// and log lines. Values, never signals — the drainer projects them.
#[derive(Debug)]
pub enum BridgeEvent {
    /// The structured environment state (WelcomeView's "Iniciar" gate).
    Env(EnvState),
    /// One log line (the status strip shows the latest).
    Line(String),
}

/// The current engine's sender. A per-engine `RwLock` on purpose (qrush's
/// lesson): a global `OnceLock` would keep the first engine's sender
/// forever — a second engine would publish into the void.
static EVENTS: RwLock<Option<SyncSender<BridgeEvent>>> = RwLock::new(None);

/// One bridge por proceso (P1.5.8, auditoría Qwen): un segundo `start`
/// creaba un canal huérfano y un drainer zombie —un `set_interval` de 500 ms
/// drenando un canal que nadie escribía, para siempre. El único caller es el
/// body del root (una vez por proceso); el guard hace el invariante
/// explícito y determinista: el primer `start` gana, los siguientes son
/// no-ops. Si algún día hay dos engines por proceso, este guard es el punto
/// a revisar (hoy no existe ese caso).
static STARTED: AtomicBool = AtomicBool::new(false);

/// Where background threads publish events; `None` before [`start`].
///
/// Un pánico previo con el lock tomado lo deja envenenado; el `Option` que
/// guarda es trivial y se recupera con su interior en vez de perder el canal.
pub fn event_sender() -> Option<SyncSender<BridgeEvent>> {
    match EVENTS.read() {
        Ok(guard) => guard.clone(),
        Err(poisoned) => {
            warn_poison_once();
            let guard = poisoned.into_inner();
            (*guard).clone()
        }
    }
}

fn warn_poison_once() {
    static LOGGED: AtomicBool = AtomicBool::new(false);
    if !LOGGED.swap(true, Ordering::Relaxed) {
        log::error!("bridge: RwLock EVENTS envenenado por un pánico previo; recuperando el canal");
    }
}

/// Emits one event. A full or disconnected channel, or a bridge not yet
/// started, drops it with a warning: the env state coalesces to the latest
/// and the PTY is not on this channel, so producers never block.
pub fn emit(event: BridgeEvent) {
    let Some(tx) = event_sender() else {
        log::warn!("bridge: evento descartado: el bridge no está iniciado");
        return;
    };
    match tx.try_send(event) {
        Ok(()) => {}
        Err(TrySendError::Full(_)) => {
            log::warn!("bridge: canal lleno; evento descartado");
        }
        Err(TrySendError::Disconnected(_)) => {
            log::warn!("bridge: canal desconectado; evento descartado");
        }
    }
}

/// Starts the bridge for one engine: installs a fresh sender and spawns
/// the drainer. The drainer's `set_interval` is owned by the calling
/// component — closing that component closes the drainer (PLAN.md P1.1.2
/// lifecycle), so call it from the root's body.
pub fn start(store: &AppStore) {
    if STARTED.swap(true, Ordering::SeqCst) {
        // Bridge ya en marcha: reutilizar el existente (ver `STARTED`).
        return;
    }
    let (tx, rx) = sync_channel::<BridgeEvent>(256);
    match EVENTS.write() {
        Ok(mut guard) => *guard = Some(tx),
        Err(poisoned) => {
            warn_poison_once();
            *poisoned.into_inner() = Some(tx);
        }
    }
    let store = *store;
    // 500 ms: el coalescing con `try_recv` agrupa lo que llegue entre ticks;
    // el arranque (Welcome/prepare) sigue necesitando este drainer.
    set_interval(Duration::from_millis(500), move || {
        // Coalesce the tick: the latest state and the latest line win,
        // one signal write per tick at most.
        let mut env = None;
        let mut line = None;
        while let Ok(event) = rx.try_recv() {
            match event {
                BridgeEvent::Env(state) => env = Some(state),
                BridgeEvent::Line(text) => line = Some(text),
            }
        }
        if let Some(state) = env {
            store.set_env(state);
        }
        if let Some(text) = line {
            store.push_line(text);
        }
    });
}
