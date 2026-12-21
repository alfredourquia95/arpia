//! The processes section (PLAN.md P1.2.4, data source upgraded in
//! P1.3b): the guest's process table fed by the engine's persistent
//! `proc/watch` subscription ([`ProcFeed`]) — real deltas from the guest
//! daemon instead of a 3 s `sed` scrape — refreshed by an engine-thread
//! drainer that projects each new version into the panel's signals.
//! Read-only v1 (killing processes comes later).
//!
//! The feed starts once per process (the panel stays mounted (hidden)
//! across section switches) and repairs its connection forever; while it
//! reconnects, the last known rows stay visible under the error line.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use arpia_engine::services::env::work_dir;
use arpia_engine::services::proc_feed::{ProcFeed, ProcessRow};
use nsh_base::theme;
use nsh_core::prelude::*;

/// The shared feed: one persistent connection, deltas at 500 ms,
/// respawn with backoff inside the engine.
static FEED: OnceLock<Arc<ProcFeed>> = OnceLock::new();

/// The feed, started on first call: the engine thread owns the daemon
/// connection until the app exits. Before the environment is ready the
/// feed reports the missing prerequisite (the boot-run prepare fixes it)
/// and the panel shows the message.
fn feed() -> Arc<ProcFeed> {
    FEED.get_or_init(|| ProcFeed::start(&work_dir())).clone()
}

/// The processes screen: a header with the lanes (PID | name | CPU% |
/// state), the error line when the feed isn't healthy, and the
/// virtualized list. The feed pushes deltas itself — v1 has no manual
/// refresh (a button that only repeats what the subscription already
/// does would be a handler that does nothing, DESIGN.md §2). Fixed lanes
/// keep the numbers aligned (DESIGN.md §5 "Spacing"); the PID column is
/// monospace (tabular numbers).
pub fn processes_panel() -> impl IntoElement {
    let feed = feed();
    let rows = signal(Vec::<ProcessRow>::new());
    let error = signal(String::new());
    let loaded = signal(false);
    let version = signal(0_u64);

    // Engine-thread drainer: 500 ms, one signal write per feed version.
    set_interval(Duration::from_millis(500), move || {
        if feed.version() == version.get_untracked() {
            return;
        }
        let table = feed.table();
        rows.set(table.rows);
        error.set(table.error);
        loaded.set(table.loaded);
        version.set(table.version);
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
                    text("CPU")
                        .w(px(56.0))
                        .text_size(px(12.0))
                        .font_family("monospace")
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
                                row.with(|r| {
                                    r.as_ref().and_then(|r| r.cpu_pct).map(|cpu| {
                                        // One decimal, capped display: 100.0
                                        // is one core (the daemon measures
                                        // relative to one core).
                                        format!("{:>4.1}%", cpu.min(999.9))
                                    })
                                })
                                .unwrap_or_else(|| "   –".to_owned())
                            })
                            .w(px(56.0))
                            .text_size(px(13.0))
                            .font_family("monospace")
                            .text_color(move || theme().muted_foreground),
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
