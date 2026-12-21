//! The processes section (PLAN.md P1.2.4, data source upgraded in
//! P1.3b): the guest's process table fed by the engine's persistent
//! `proc/watch` subscription ([`ProcFeed`]) — real deltas from the guest
//! daemon instead of a 3 s `sed` scrape — refreshed by an engine-thread
//! drainer that projects each new version into the panel's signals.
//! v1.1 adds the RAM column and per-row close (two-tap confirm, SIGTERM
//! via `proc/kill`).
//!
//! The feed starts once per process (the panel stays mounted (hidden)
//! across section switches) and repairs its connection forever; while it
//! reconnects, the last known rows stay visible under the error line.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use arpia_engine::services::env::work_dir;
use arpia_engine::services::proc_feed::{ProcFeed, ProcessRow};
use nsh_base::{button, theme};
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
    let feed_drainer = Arc::clone(&feed);
    let rows = signal(Vec::<ProcessRow>::new());
    let error = signal(String::new());
    let loaded = signal(false);
    let version = signal(0_u64);
    // The pid whose close button is armed for a second tap (two-tap
    // confirm: a dense list makes one-tap kills too easy to fire).
    let confirm = signal(None::<u32>);

    // Engine-thread drainer: 500 ms, one signal write per feed version.
    set_interval(Duration::from_millis(500), move || {
        if feed_drainer.version() == version.get_untracked() {
            return;
        }
        let table = feed_drainer.table();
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
                    text("RAM")
                        .w(px(64.0))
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
                )
                .child(
                    text("")
                        .w(px(36.0))
                        .text_size(px(12.0))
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
                                row.with(|r| {
                                    r.as_ref()
                                        .and_then(|r| r.mem_rss_kb)
                                        .map(|kb| format!("{:>5.0}M", (kb / 1024).min(999_999)))
                                })
                                .unwrap_or_else(|| "    –".to_owned())
                            })
                            .w(px(64.0))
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
                        .child(close_button(Arc::clone(&feed), confirm, row))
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

/// The row's close button (`proc/kill`, P1.3b). Two taps to confirm:
/// the first arms the row (destructive "?"), the second sends SIGTERM
/// through the feed; arming another row disarms this one. The daemon
/// refuses init and itself, and lost races (the process died first)
/// surface on the feed's error line.
fn close_button(
    feed: Arc<ProcFeed>,
    confirm: Signal<Option<u32>>,
    row: Memo<Option<ProcessRow>>,
) -> impl IntoElement {
    let pid_of = move || row.with(|r| r.as_ref().map(|r| r.pid));
    when(
        move || pid_of().is_some_and(|pid| confirm.get() == Some(pid)),
        move || {
            let pid = pid_of().unwrap_or(0);
            button()
                .accessibility_label(format!("Cerrar proceso {pid} (confirmar)"))
                .h(px(28.0))
                .w(px(32.0))
                .rounded_md()
                .bg(move || theme().destructive)
                .on_press({
                    // Clone por press: la rama es Fn (se rehace en cada
                    // render), el Arc se clona dentro, no se mueve.
                    let feed = Arc::clone(&feed);
                    move || {
                        feed.kill(i32::try_from(pid).unwrap_or(i32::MAX));
                        confirm.set(None);
                    }
                })
                .child(
                    text("?")
                        .text_size(px(13.0))
                        .text_color(move || theme().background)
                        .into_element(),
                )
                .into_element()
        },
    )
    .otherwise(move || {
        let pid = pid_of().unwrap_or(0);
        button()
            .accessibility_label(format!("Cerrar proceso {pid}"))
            .h(px(28.0))
            .w(px(32.0))
            .rounded_md()
            .bg(move || theme().muted)
            .on_press(move || confirm.set(pid_of()))
            .child(
                text("✕")
                    .text_size(px(13.0))
                    .text_color(move || theme().muted_foreground)
                    .into_element(),
            )
            .into_element()
    })
}
