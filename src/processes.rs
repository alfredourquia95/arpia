//! The processes section (PLAN.md P1.2.4, data source upgraded in
//! P1.3b): the guest's process table fed by the engine's persistent
//! `proc/watch` subscription ([`ProcFeed`]) — real deltas from the guest
//! daemon instead of a 3 s `sed` scrape — refreshed by an engine-thread
//! drainer that projects each new version into the panel's signals.
//! v1.1 adds the RAM column and per-row close (two-tap confirm, SIGTERM
//! via `proc/kill`); v1.2 adds the status line (active count + total
//! RAM) and rewrites the close button as ONE stable button — the
//! two-branch `when/otherwise` rebuild dropped the second tap. v1.3
//! (P1.4.4b) treats zombie rows (state `Z`) as dead: out of the active
//! count, name dimmed, and the ✕ replaced by `–` — a zombie ignores
//! every signal; only its parent can reap it. v1.4 (P1.4.4c) labels
//! rows by kind: Arpía's own process always shows (`… · app`, real RSS
//! injected by the feed with pid 0), daemon/uproot infra rows are dimmed
//! and drop the ✕ — only live guest rows that are not the guest init
//! (pid 1) are closable. v1.5 (P1.4.3) adds the guest RAM strip: the
//! daemon's `/proc/meminfo` reading (`GuestMemory`) under the counter,
//! with the used-percentage ring gauge and the available/total readout.
//! The table adapts to compact width (horizontal size class): narrower
//! columns, smaller gaps and the `Est` header.
//!
//! The feed starts once per process (the panel stays mounted (hidden)
//! across section switches) and repairs its connection forever; while it
//! reconnects, the last known rows stay visible under the error line.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use arpia_core::agent::GuestMemory;
use arpia_engine::services::env::work_dir;
use arpia_engine::services::proc_feed::{ProcFeed, ProcessRow, RowKind};
use nsh_base::{button, theme};
use nsh_core::prelude::*;

use crate::ui;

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
    let last_kill = signal(String::new());
    let loaded = signal(false);
    let version = signal(0_u64);
    // Memoria del guest (`/proc/meminfo` vía el agente, P1.4.3): el
    // drainer solo la escribe cuando cambia, así el medidor no se
    // re-ejecuta cada 500 ms con la misma lectura.
    let memory = signal(None::<GuestMemory>);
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
        last_kill.set(table.last_kill);
        loaded.set(table.loaded);
        if memory.get_untracked() != table.memory {
            memory.set(table.memory);
        }
        version.set(table.version);
    });

    // El % en uso y el tono del anillo leen la señal de memoria (bindings
    // para el medidor: reaccionan solos cuando llega una lectura nueva).
    let used_pct = move || {
        memory.with(|m| {
            m.map_or(0.0, |m| {
                if m.total_kb == 0 {
                    return 0.0;
                }
                let used = m.total_kb.saturating_sub(m.available_kb);
                (used as f64 / m.total_kb as f64 * 100.0) as f32
            })
        })
    };
    let memory_tone = move || {
        let pct = used_pct();
        if pct >= 90.0 {
            theme().destructive
        } else if pct >= 70.0 {
            theme().color("warning").unwrap_or(theme().muted)
        } else {
            theme().primary
        }
    };
    let compact = move || horizontal_size_class() == SizeClass::Compact;

    view()
        .flex_1()
        .flex_col()
        .bg(move || theme().background)
        .child(
            view()
                .flex_row()
                .items_center()
                .style_with(move |s| {
                    if compact() {
                        s.gap_1().px_2()
                    } else {
                        s.gap_3().px_3()
                    }
                })
                .py_2()
                .bg(move || theme().card)
                .child(
                    text("PID")
                        .style_with(move |s| {
                            if compact() {
                                s.w(px(40.0))
                            } else {
                                s.w(px(64.0))
                            }
                        })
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
                        .style_with(move |s| {
                            if compact() {
                                s.w(px(40.0))
                            } else {
                                s.w(px(56.0))
                            }
                        })
                        .text_size(px(12.0))
                        .font_family("monospace")
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    text("RAM")
                        .style_with(move |s| {
                            if compact() {
                                s.w(px(44.0))
                            } else {
                                s.w(px(64.0))
                            }
                        })
                        .text_size(px(12.0))
                        .font_family("monospace")
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    text(move || {
                        if compact() {
                            "Est".to_owned()
                        } else {
                            "Estado".to_owned()
                        }
                    })
                    .style_with(move |s| {
                        if compact() {
                            s.w(px(32.0))
                        } else {
                            s.w(px(48.0))
                        }
                    })
                    .text_size(px(12.0))
                    .font_family("monospace")
                    .text_color(move || theme().muted_foreground),
                )
                .child(
                    text("")
                        .style_with(move |s| {
                            if compact() {
                                s.w(px(32.0))
                            } else {
                                s.w(px(36.0))
                            }
                        })
                        .text_size(px(12.0))
                        .text_color(move || theme().muted_foreground),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .style_with(move |s| if compact() { s.px_2() } else { s.px_3() })
                .py_1()
                .bg(move || theme().card)
                .child(
                    // Contador vivo (pedido del usuario): cuántos procesos
                    // hay activos y la RAM total que consumen — al matar un
                    // proceso la fila desaparece Y este total baja, la forma
                    // de verificar que el kill quedó aplicado. Los zombies
                    // (estado `Z`, P1.4.4b) no cuentan como activos: ya no
                    // consumen nada, esperan a que su padre los reapiente.
                    text(move || {
                        let (count, ram_mb) = rows.with(|r| {
                            let kb: u64 = r.iter().filter_map(|p| p.mem_rss_kb).sum();
                            let active = r.iter().filter(|p| !p.is_dead()).count();
                            (active, kb / 1024)
                        });
                        format!("{count} procesos activos · {ram_mb} MB en RAM")
                    })
                    .text_size(px(12.0))
                    .font_family("monospace")
                    .text_color(move || theme().muted_foreground),
                ),
        )
        // P1.4.3: memoria del guest — anillo de % en uso + disponibles/total.
        .child(guest_memory_strip(memory, loaded, used_pct, memory_tone))
        .child(when(
            move || !last_kill.get().is_empty(),
            move || {
                // P1.4.4e: resultado del último kill siempre visible —
                // instrumentación para diagnosticar sin logs: estado
                // del ack (gone/killed/zombie/alive), error o latencia.
                text(move || last_kill.get())
                    .text_size(px(12.0))
                    .font_family("monospace")
                    .px_3()
                    .py_1()
                    .text_color(move || theme().muted_foreground)
            },
        ))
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
                        .style_with(move |s| {
                            if compact() {
                                s.gap_1().px_2()
                            } else {
                                s.gap_3().px_3()
                            }
                        })
                        .h(px(36.0))
                        .child(
                            text(move || {
                                row.with(|r| {
                                    r.as_ref().map(|r| {
                                        // pid 0 = fila propia inyectada
                                        // por el feed (P1.4.4c): no es un
                                        // pid de /proc, se marca con `–`.
                                        if r.pid == 0 {
                                            "–".to_owned()
                                        } else {
                                            r.pid.to_string()
                                        }
                                    })
                                })
                                .unwrap_or_default()
                            })
                            .style_with(move |s| {
                                if compact() {
                                    s.w(px(40.0))
                                } else {
                                    s.w(px(64.0))
                                }
                            })
                            .text_size(px(13.0))
                            .font_family("monospace")
                            .text_color(move || theme().foreground),
                        )
                        .child(
                            text(move || {
                                row.with(|r| {
                                    r.as_ref().map(|r| {
                                        // P1.4.4c: la propia Arpía se
                                        // etiqueta "· app" para
                                        // identificarse de un vistazo
                                        // (pedido del usuario: "un
                                        // proceso que diga arpia").
                                        if r.kind == RowKind::App {
                                            format!("{} · app", r.name)
                                        } else {
                                            r.name.clone()
                                        }
                                    })
                                })
                                .unwrap_or_default()
                            })
                            .flex_1()
                            .truncate()
                            .text_size(px(13.0))
                            // Muerto (Z) o infra (daemon/uproot): nombre
                            // atenuado. La app y los guests: normal.
                            .text_color(move || {
                                let muted = row.with(|r| {
                                    r.as_ref().is_some_and(|r| {
                                        r.is_dead()
                                            || r.kind == RowKind::Daemon
                                            || r.kind == RowKind::Uproot
                                    })
                                });
                                if muted {
                                    theme().muted_foreground
                                } else {
                                    theme().foreground
                                }
                            }),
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
                            .style_with(move |s| {
                                if compact() {
                                    s.w(px(40.0))
                                } else {
                                    s.w(px(56.0))
                                }
                            })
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
                            .style_with(move |s| {
                                if compact() {
                                    s.w(px(44.0))
                                } else {
                                    s.w(px(64.0))
                                }
                            })
                            .text_size(px(13.0))
                            .font_family("monospace")
                            .text_color(move || theme().muted_foreground),
                        )
                        .child(
                            text(move || {
                                row.with(|r| r.as_ref().map(|r| r.state.clone()))
                                    .unwrap_or_default()
                            })
                            .style_with(move |s| {
                                if compact() {
                                    s.w(px(32.0))
                                } else {
                                    s.w(px(48.0))
                                }
                            })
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

/// La tira de memoria del guest (P1.4.3): anillo de % en uso + el
/// disponible y el total de `/proc/meminfo`. Mientras el feed no trae
/// lectura dice la causa (esperando al agente / sin lectura) en vez de
/// mostrar un cero engañoso; el anillo y el texto salen de la misma
/// señal `memory`.
fn guest_memory_strip(
    memory: Signal<Option<GuestMemory>>,
    loaded: Signal<bool>,
    used_pct: impl Fn() -> f32 + Copy + 'static,
    tone: impl Fn() -> AdaptiveColor + Copy + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_3()
        .style_with(move |s| {
            if horizontal_size_class() == SizeClass::Compact {
                s.px_2()
            } else {
                s.px_3()
            }
        })
        .py_2()
        .bg(move || theme().card)
        .border_t_1()
        .border_color(move || theme().border)
        .child(ui::ring_gauge(used_pct, tone))
        .child(
            view()
                .flex_1()
                .flex_col()
                .gap_1()
                .child(
                    text("Memoria del guest")
                        .text_size(px(13.0))
                        .text_color(move || theme().foreground),
                )
                .child(
                    text(move || {
                        memory.with(|m| match m {
                            Some(m) => format!(
                                "{} disponibles de {}",
                                format_kb(m.available_kb),
                                format_kb(m.total_kb)
                            ),
                            None if loaded.get() => "Sin lectura de /proc/meminfo".to_owned(),
                            None => "Esperando al agente…".to_owned(),
                        })
                    })
                    .text_size(px(12.0))
                    .font_family("monospace")
                    .text_color(move || theme().muted_foreground),
                ),
        )
}

/// KiB del guest en MB (1 MB = 1024 KiB, como la columna RAM) o GB si
/// pasa de 1024 MB.
fn format_kb(kb: u64) -> String {
    let mib = kb as f64 / 1024.0;
    if mib >= 1024.0 {
        format!("{:.2} GB", mib / 1024.0)
    } else {
        format!("{mib:.0} MB")
    }
}

/// The row's close button (`proc/kill`, P1.3b). Two taps to confirm:
/// the first arms the row (destructive "?"), the second sends SIGTERM
/// through the feed; arming another row disarms this one. The daemon
/// refuses init and itself, and lost races (the process died first)
/// surface on the feed's error line.
///
/// Zombie rows (state `Z`, P1.4.4b), non-guest rows — Arpía itself
/// (`app`), the agent (`daemon`), uProot supervisors (`uproot`)
/// (P1.4.4c) — and the guest init (pid 1, P1.4.4d: el agente rechaza
/// matarlo, la "sesión de terminal") show `–` and do nothing: a zombie
/// ignores every signal (only its parent reaps it) and killing infra or
/// init would drop the app, the feed, or the session.
/// [`ProcessRow::closable`] is the single rule shared by glyph, color
/// and handler.
///
/// ONE stable button, never a `when/otherwise` pair: the two-branch
/// version rebuilt the element on every arm and the second tap did not
/// reach its handler (tablet evidence: the row stayed armed and alive).
/// Here the element is built once per row; only its look (color, glyph)
/// and the handler's behavior read `confirm` — the handler decides at
/// press time whether this tap arms or kills, so no rebuild can eat it.
fn close_button(
    feed: Arc<ProcFeed>,
    confirm: Signal<Option<u32>>,
    row: Memo<Option<ProcessRow>>,
) -> impl IntoElement {
    let closable = move || row.with(|r| r.as_ref().is_some_and(ProcessRow::closable));
    let pid_of = move || row.with(|r| r.as_ref().map(|r| r.pid));
    let armed = move || closable() && pid_of().is_some_and(|pid| confirm.get() == Some(pid));
    button()
        .h(px(28.0))
        .w(px(32.0))
        .rounded_md()
        .bg(move || {
            if armed() {
                theme().destructive
            } else {
                theme().muted
            }
        })
        .on_press({
            // Clone por press: el handler es Fn, el Arc se clona dentro.
            let feed = Arc::clone(&feed);
            move || {
                // Zombie, infra o la propia app: el botón ya muestra
                // `–`; el guard es la verdad double-check (la fila
                // puede cambiar entre el arm y el segundo tap).
                if !closable() {
                    return;
                }
                let Some(pid) = pid_of() else { return };
                if confirm.get() == Some(pid) {
                    feed.kill(i32::try_from(pid).unwrap_or(i32::MAX));
                    confirm.set(None);
                } else {
                    confirm.set(Some(pid));
                }
            }
        })
        .child(
            text(move || {
                if !closable() {
                    "–"
                } else if armed() {
                    "?"
                } else {
                    "✕"
                }
            })
            .text_size(px(13.0))
            .text_color(move || {
                if armed() {
                    theme().background
                } else {
                    theme().muted_foreground
                }
            })
            .into_element(),
        )
        .into_element()
}
