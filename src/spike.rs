//! The UI-side bridge for the environment spike (PLAN.md §10 P1-U.4).
//!
//! All logic lives in `arpia_engine::services::env::EnvService` (pure Rust,
//! no NSH). This module is only the crossing point: a versioned
//! `Mutex<Vec<String>>` log that a background thread writes into while the
//! engine-thread drainer in `App` polls it and projects it into signals —
//! the same producer/drainer shape qrush-ide's bridge proves on NSH 0.9.

use std::sync::Mutex;

use arpia_engine::services::env::EnvService;

/// The log both steps write to and the UI polls. Capped at 200 lines.
#[derive(Default)]
pub struct SpikeLog {
    inner: Mutex<LogState>,
}

#[derive(Default)]
struct LogState {
    version: u64,
    lines: Vec<String>,
}

impl SpikeLog {
    pub fn push(&self, line: impl Into<String>) {
        if let Ok(mut state) = self.inner.lock() {
            state.lines.push(line.into());
            if state.lines.len() > 200 {
                let drop = state.lines.len() - 200;
                state.lines.drain(0..drop);
            }
            state.version += 1;
        }
    }

    /// `(version, lines)`; an unchanged version lets the UI skip the update.
    pub fn poll(&self) -> (u64, Vec<String>) {
        match self.inner.lock() {
            Ok(state) => (state.version, state.lines.clone()),
            Err(_) => (0, Vec::new()),
        }
    }
}

/// Step 1 — on-demand Ubuntu Base + NSH CLI. Thin wrapper: the service does
/// the work, the log carries every line to the UI.
pub fn prepare(log: &SpikeLog) {
    let report = |line: String| log.push(line);
    EnvService::new(arpia_engine::services::env::work_dir()).prepare(&report);
}

/// Step 2 — the device proof (P1-U.4): glibc shell and `nsh init` inside
/// the guest. Same thin wrapper as [`prepare`].
pub fn probe(log: &SpikeLog) {
    let report = |line: String| log.push(line);
    EnvService::new(arpia_engine::services::env::work_dir()).probe(&report);
}
