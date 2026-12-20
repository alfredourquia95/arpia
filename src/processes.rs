//! The processes section (PLAN.md P1.2.4): the guest's process list,
//! read from `/proc` over exec (Ubuntu Base ships no procps; v1 installs
//! nothing), refreshed periodically, read-only v1 (killing processes
//! comes later).
//!
//! Same producer/drainer shape as [`crate::terminal`]: one background
//! thread lists every 3 s (a blocking exec never runs on the engine
//! thread) and an engine-thread drainer projects each new version into
//! the panel's signals. The thread starts once per process — the panel
//! stays mounted (hidden) across section switches, and the feed outlives
//! it either way.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use arpia_engine::services::env::work_dir;
use arpia_engine::services::process::{ProcessRow, ProcessService};
use nsh_base::theme;
use nsh_core::prelude::*;

/// The shared feed: one listing at a time, every 3 s.
struct Feed {
    /// The latest listing (versioned so the drainer can skip no-ops).
    state: Mutex<FeedState>,
    /// A slow guest skips a tick instead of piling threads up.
    running: AtomicBool,
}

#[derive(Default)]
struct FeedState {
    /// Bumped on every successful listing; the drainer compares.
    version: u64,
    rows: Vec<ProcessRow>,
    /// The last failure's message (empty when the listing works).
    error: String,
    /// True once the first listing succeeded — ends the loading state.
    loaded: bool,
}

static FEED: OnceLock<Arc<Feed>> = OnceLock::new();

/// The feed, started on first call: a background thread polls the guest
/// until the app exits. Before the environment is ready the listing
/// fails (the guest isn't there yet) and the panel shows the message —
/// the next tick retries on its own.
fn feed() -> Arc<Feed> {
    FEED.get_or_init(|| {
        let feed = Arc::new(Feed {
            state: Mutex::new(FeedState::default()),
            running: AtomicBool::new(false),
        });
        let bg = Arc::clone(&feed);
        std::thread::spawn(move || {
            loop {
                if !bg.running.swap(true, Ordering::SeqCst) {
                    let result = ProcessService::new(&work_dir()).list();
                    let mut state = bg.state.lock().expect("feed state");
                    match result {
                        Ok(rows) => {
                            state.rows = rows;
                            state.error = String::new();
                            state.loaded = true;
                            state.version += 1;
                        }
                        Err(error) => state.error = error.to_string(),
                    }
                    bg.running.store(false, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_secs(3));
            }
        });
        feed
    })
    .clone()
}

/// The processes screen: a header with the lanes (PID | name | state),
/// the error line when the guest isn't ready, and the virtualized list.
/// The feed refreshes itself every 3 s — v1 has no manual refresh (a
/// button that only repeats what the timer already does would be a
/// handler that does nothing, DESIGN.md §2). Fixed lanes keep the
/// numbers aligned (DESIGN.md §5 "Spacing"); the PID column is
/// monospace (tabular numbers).
pub fn processes_panel() -> impl IntoElement {
    let feed = feed();
    let rows = signal(Vec::<ProcessRow>::new());
    let error = signal(String::new());
    let loaded = signal(false);
    let version = signal(0_u64);

    // Engine-thread drainer: 500 ms, one signal write per feed version.
    set_interval(Duration::from_millis(500), move || {
        let state = feed.state.lock().expect("feed state");
        if state.version == version.get_untracked() && state.error == error.get_untracked() {
            return;
        }
        rows.set(state.rows.clone());
        error.set(state.error.clone());
        loaded.set(state.loaded);
        version.set(state.version);
    });

    view()
        .flex_1()
        .flex_col()
        .bg(move || theme().background)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .bg(move || theme().card)
                .child(
                    text("PID")
                        .w(px(64.0))
                        .text_size(px(12.0))
                        .font_family("monospace")
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    text("Nombre")
                        .flex_1()
                        .text_size(px(12.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    text("Estado")
                        .w(px(48.0))
                        .text_size(px(12.0))
                        .font_family("monospace")
                        .text_color(move || theme().muted_foreground),
                ),
        )
        .child(when(
            move || !error.get().is_empty(),
            move || {
                text(move || error.get())
                    .text_size(px(12.0))
                    .px_3()
                    .py_2()
                    .text_color(move || theme().destructive)
            },
        ))
        .child(when(
            move || !loaded.get() && error.get().is_empty(),
            || {
                text("Cargando procesos…")
                    .text_size(px(13.0))
                    .p_3()
                    .text_color(move || theme().muted_foreground)
            },
        ))
        .child(
            list(
                move || rows.with(Vec::len),
                move |at| {
                    // The row's process, memoized so the bindings below
                    // run only when it changes.
                    let row = computed(move || rows.with(|r| r.get(at.index()).cloned()));
                    view()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .px_3()
                        .h(px(36.0))
                        .child(
                            text(move || {
                                row.with(|r| r.as_ref().map(|r| r.pid.to_string()))
                                    .unwrap_or_default()
                            })
                            .w(px(64.0))
                            .text_size(px(13.0))
                            .font_family("monospace")
                            .text_color(move || theme().foreground),
                        )
                        .child(
                            text(move || {
                                row.with(|r| r.as_ref().map(|r| r.name.clone()))
                                    .unwrap_or_default()
                            })
                            .flex_1()
                            .text_size(px(13.0))
                            .text_color(move || theme().foreground),
                        )
                        .child(
                            text(move || {
                                row.with(|r| r.as_ref().map(|r| r.state.clone()))
                                    .unwrap_or_default()
                            })
                            .w(px(48.0))
                            .text_size(px(13.0))
                            .font_family("monospace")
                            .text_color(move || theme().muted_foreground),
                        )
                },
            )
            .keys(move || rows.with(|r| r.iter().map(|row| row.pid).collect::<Vec<_>>()))
            .estimated_item_size(px(36.0))
            .separator(|| view().h(px(1.0)).bg(move || theme().border))
            .empty(
                text("Sin procesos que listar")
                    .text_size(px(13.0))
                    .p_3()
                    .text_color(move || theme().muted_foreground),
            )
            .flex_1(),
        )
}
