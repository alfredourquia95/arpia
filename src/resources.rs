//! Sección «Panel de recursos»: la vista única que centraliza los recursos
//! y los procesos en una sola sección (aprobado por el socio; reemplaza al
//! monitor suelto y a la sección Procesos).
//!
//! **Fase A (esta):**
//! - **Resumen glass** (cards translúcidas con `ui::glass_card`, lavado de
//!   color fresco de fondo):
//!   - **CPU del guest**: anillo (`ui::ring_gauge_sized`) con el % global
//!     del delta de `/proc/stat`, frecuencia media y load average.
//!   - **Memoria del guest**: anillo con usada/total, disponible y swap
//!     (`/proc/meminfo`), medidor con gradiente.
//!   - **Interfaz (NSH 0.11.1)**: FPS, refresco, frames descartados (con
//!     medidor) y RSS de Arpía, vía `perf_stats()`.
//!   - **Núcleos**: una barra con gradiente por núcleo (`per_core_pct`).
//! - **Procesos**: el bloque completo (`processes::processes_block`) con
//!   filtro por clase, orden CPU/RAM/Nombre, agregados por clase y barras
//!   con degradado por fila.
//!
//! **Reactividad y adaptación:** los binds leen las señales del feed
//! (deltas cada 500 ms) y `perf_stats()` (1 s de NSH); el layout switcha
//! entre 2 columnas (Regular) y 1 columna (Compact) seguidas por
//! `horizontal_size_class()`; el anillo anima con `motion-base` y salta
//! con reduced motion (dentro de `ui::meter`).
//!
//! **Ciclo de vida:** el feed de procesos se mantiene mientras el panel
//! está montado (aunque la sección esté oculta, igual que antes con
//! Procesos); el monitor de FPS de NSH se enciende **solo** con la sección
//! visible (`active`), igual que en P1.4.3. En la Fase B se añadirá la
//! gráfica multi-serie de CPU con leyenda/eje y el muestreo se limitará a
//! ≤ 2 s con `FpsMode::StatusBar`.

use arpia_core::agent::GuestMemory;
use nsh_base::theme;
use nsh_core::prelude::*;

use crate::processes::{self, FeedState};
use crate::ui::{self, BadgeTone, IconName};

/// El Panel de recursos: cabecera glass + resumen (CPU, memoria, interfaz,
/// núcleos) + bloque de procesos, todo dentro de un único scroll.
/// `active` dice si la sección está a la vista (señal de `panel`).
pub fn resources_panel(active: impl Fn() -> bool + Copy + 'static) -> impl IntoElement {
    effect(move || {
        if active() {
            set_fps_mode(FpsMode::Hidden);
            set_fps_enabled(true);
            cleanup(|| set_fps_enabled(false));
        }
    });

    let state = processes::start_feed();
    let compact = move || horizontal_size_class() == SizeClass::Compact;

    view()
        .flex_1()
        .flex_col()
        .bg_linear_to_br()
        .gradient_from(move || theme().background)
        .gradient_via(move || theme().background)
        .gradient_to(move || ui::chart_color(1).opacity(0.10))
        .child(header(state))
        .child(
            scroll().flex_1().child(
                view().w_full().flex_row().justify_center().child(
                    view()
                        .flex_col()
                        .gap_3()
                        .w_full()
                        .max_w(px(1200.0))
                        .style_with(move |s| if compact() { s.px_2() } else { s.px_3() })
                        .py_3()
                        .child(summary_grid(state))
                        .child(processes::processes_block(state)),
                ),
            ),
        )
}

/// Cabecera glass con icono, título, badge del feed y la línea de
/// contexto (qué se mide y cada cuánto).
fn header(state: FeedState) -> impl IntoElement {
    let compact = move || horizontal_size_class() == SizeClass::Compact;
    ui::glass_bar(
        view()
            .flex_col()
            .gap_1()
            .style_with(move |s| {
                if compact() {
                    s.px_2()
                } else {
                    s.px_3()
                }
            })
            .py_2()
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        view()
                            .text_color(move || theme().foreground)
                            .child(ui::icon(IconName::Activity, 18.0)),
                    )
                    .child(
                        text("Panel de recursos")
                            .flex_1()
                            .text_size(px(16.0))
                            .text_color(move || theme().foreground),
                    )
                    .child(feed_badge(state)),
            )
            .child(
                text("Procesos y recursos del guest y de la interfaz: CPU, núcleos, RAM, swap, carga, FPS y memoria de Arpía, cada 0.5 s.")
                    .text_size(px(12.0))
                    .text_color(move || theme().muted_foreground),
            ),
    )
}

/// El estado del feed del guest: en vivo (primer snapshot), esperando o
/// reconectando. Siempre texto + color (DESIGN.md §5).
fn feed_badge(state: FeedState) -> impl IntoElement {
    when(
        move || !state.error.get().is_empty(),
        move || ui::badge(BadgeTone::Warning, "reconectando"),
    )
    .otherwise(move || {
        when(
            move || state.loaded.get(),
            || ui::badge(BadgeTone::Success, "en vivo"),
        )
        .otherwise(|| ui::badge(BadgeTone::Muted, "esperando"))
    })
}

/// El resumen en dos filas: Regular = 2 columnas (CPU|Memoria y
/// Interfaz|Núcleos); Compact = 1 columna. Cada slot es `flex_1` en fila
/// y `w_full` en columna para que las cards se estiren parejas.
fn summary_grid(state: FeedState) -> impl IntoElement {
    let compact = move || horizontal_size_class() == SizeClass::Compact;
    let no_compact = move || !compact();
    view()
        .flex_col()
        .gap_3()
        .w_full()
        .child(
            view()
                .style_when(compact, |s| s.flex_col())
                .style_when(no_compact, |s| s.flex_row())
                .gap_3()
                .w_full()
                .child(card_slot(compact, cpu_card(state)))
                .child(card_slot(compact, memory_card(state))),
        )
        .child(
            view()
                .style_when(compact, |s| s.flex_col())
                .style_when(no_compact, |s| s.flex_row())
                .gap_3()
                .w_full()
                .child(card_slot(compact, interface_card()))
                .child(card_slot(compact, cores_card(state))),
        )
}

fn card_slot(
    compact: impl Fn() -> bool + Copy + 'static,
    child: impl IntoElement,
) -> impl IntoElement {
    view()
        .style_with(move |s| if compact() { s.w_full() } else { s.flex_1() })
        .child(child)
}

/// Título de card: label 14 pt a la izquierda y un trailing opcional
/// (badge o lectura corta) a la derecha. `view()` como trailing = nada.
fn card_title(title: &'static str, trailing: impl IntoElement) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(
            text(title)
                .flex_1()
                .text_size(px(14.0))
                .text_color(move || theme().foreground),
        )
        .child(trailing)
}

/// El tono de presión para CPU/RAM/núcleos: normal (color de serie),
/// warning ≥ 65 %, destructivo ≥ 85 %. El porcentaje siempre va como
/// número al lado: el color es refuerzo, no la única lectura.
fn pressure_tone(pct: f32, normal: AdaptiveColor) -> AdaptiveColor {
    if pct >= 85.0 {
        theme().destructive
    } else if pct >= 65.0 {
        theme().color("warning").unwrap_or(theme().destructive)
    } else {
        normal
    }
}

/// Estado vacío de una card del guest: distingue «aún no llegó el
/// agente» de «llegó, pero no hay esa lectura en `/proc`».
fn guest_empty(state: FeedState, missing: &'static str) -> impl IntoElement {
    view().items_center().py_4().child(
        text(move || {
            if state.loaded.get() {
                missing
            } else {
                "Esperando al agente…"
            }
        })
        .text_size(px(13.0))
        .text_color(move || theme().muted_foreground),
    )
}

fn cpu_card(state: FeedState) -> impl IntoElement {
    let stats = state.stats;
    let cpu_pct = move || stats.with(|s| s.as_ref().and_then(|s| s.cpu_pct).unwrap_or(0.0) as f32);
    let tone = move || pressure_tone(cpu_pct(), ui::chart_color(1));
    let mhz_text = move || {
        stats.with(|s| {
            s.as_ref()
                .and_then(|s| s.cpu_mhz)
                .map_or_else(|| "–".to_owned(), |mhz| format!("{:.2} GHz", mhz / 1000.0))
        })
    };
    let load_text = move || {
        stats.with(|s| {
            s.as_ref().and_then(|s| s.load_avg).map_or_else(
                || "Carga –".to_owned(),
                |l| format!("Carga {:.2} · {:.2} · {:.2}", l[0], l[1], l[2]),
            )
        })
    };
    let cores_trailing = move || {
        stats.with(|s| {
            s.as_ref()
                .map_or_else(|| "–".to_owned(), |s| format!("{} núcleos", s.core_count))
        })
    };
    let waiting = move || stats.with(|s| s.as_ref().is_some_and(|s| s.cpu_pct.is_none()));
    ui::glass_card(
        view()
            .flex_col()
            .gap_3()
            .child(card_title(
                "CPU del guest",
                text(cores_trailing)
                    .text_size(px(12.0))
                    .font_family("monospace")
                    .text_color(move || theme().muted_foreground),
            ))
            .child(
                when(
                    move || stats.with(|s| s.is_some()),
                    move || {
                        view()
                            .flex_row()
                            .items_center()
                            .gap_4()
                            .child(ui::ring_gauge_sized(cpu_pct, tone, 92.0))
                            .child(
                                view()
                                    .flex_col()
                                    .gap_1()
                                    .flex_1()
                                    .child(
                                        text("Frecuencia")
                                            .text_size(px(12.0))
                                            .font_family("monospace")
                                            .text_color(move || theme().muted_foreground),
                                    )
                                    .child(
                                        text(mhz_text)
                                            .text_size(px(18.0))
                                            .font_family("monospace")
                                            .text_color(move || theme().foreground),
                                    )
                                    .child(
                                        text(load_text)
                                            .text_size(px(12.0))
                                            .font_family("monospace")
                                            .text_color(move || theme().muted_foreground),
                                    )
                                    .child(when(waiting, || {
                                        text("Tomando la segunda muestra de /proc/stat…")
                                            .text_size(px(12.0))
                                            .text_color(move || theme().muted_foreground)
                                    })),
                            )
                    },
                )
                .otherwise(move || guest_empty(state, "Sin lectura de /proc/stat del guest.")),
            ),
    )
}

fn mem_used_pct(m: GuestMemory) -> f32 {
    if m.total_kb == 0 {
        0.0
    } else {
        (m.total_kb.saturating_sub(m.available_kb) as f64 / m.total_kb as f64 * 100.0) as f32
    }
}

fn memory_card(state: FeedState) -> impl IntoElement {
    let memory = state.memory;
    let used_pct = move || memory.with(|m| m.map_or(0.0, mem_used_pct));
    let tone = move || pressure_tone(used_pct(), ui::chart_color(2));
    let used_text = move || {
        memory.with(|m| {
            m.map_or_else(
                || "–".to_owned(),
                |m| ui::format_kb(m.total_kb.saturating_sub(m.available_kb)),
            )
        })
    };
    let total_text =
        move || memory.with(|m| m.map_or_else(|| "–".to_owned(), |m| ui::format_kb(m.total_kb)));
    let available_text = move || {
        memory.with(|m| {
            m.map_or_else(
                || "–".to_owned(),
                |m| format!("{} disponibles", ui::format_kb(m.available_kb)),
            )
        })
    };
    let swap_text = move || {
        memory.with(|m| {
            m.and_then(|m| {
                (m.swap_total_kb > 0).then(|| {
                    let used = m.swap_total_kb.saturating_sub(m.swap_free_kb);
                    format!(
                        "Swap {} usados de {}",
                        ui::format_kb(used),
                        ui::format_kb(m.swap_total_kb)
                    )
                })
            })
            .unwrap_or_else(|| "Swap no configurado".to_owned())
        })
    };
    ui::glass_card(
        view()
            .flex_col()
            .gap_3()
            .child(card_title("Memoria del guest", view()))
            .child(
                when(
                    move || memory.with(|m| m.is_some()),
                    move || {
                        view()
                            .flex_col()
                            .gap_3()
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_4()
                                    .child(ui::ring_gauge_sized(used_pct, tone, 92.0))
                                    .child(
                                        view()
                                            .flex_col()
                                            .gap_1()
                                            .flex_1()
                                            .child(
                                                text("Usada / total")
                                                    .text_size(px(12.0))
                                                    .font_family("monospace")
                                                    .text_color(move || theme().muted_foreground),
                                            )
                                            .child(
                                                text(move || {
                                                    format!("{} / {}", used_text(), total_text())
                                                })
                                                .text_size(px(18.0))
                                                .font_family("monospace")
                                                .text_color(move || theme().foreground),
                                            )
                                            .child(
                                                text(available_text)
                                                    .text_size(px(12.0))
                                                    .font_family("monospace")
                                                    .text_color(move || theme().muted_foreground),
                                            )
                                            .child(
                                                text(swap_text)
                                                    .text_size(px(12.0))
                                                    .font_family("monospace")
                                                    .text_color(move || theme().muted_foreground),
                                            ),
                                    ),
                            )
                            .child(ui::meter_bar(used_pct, tone, 8.0))
                    },
                )
                .otherwise(move || guest_empty(state, "Sin lectura de /proc/meminfo del guest.")),
            ),
    )
}

fn monitor_badge() -> impl IntoElement {
    when(
        move || perf_stats().is_some(),
        || ui::badge(BadgeTone::Success, "midiendo"),
    )
    .otherwise(|| {
        when(fps_enabled, || {
            ui::badge(BadgeTone::Warning, "esperando lectura")
        })
        .otherwise(|| ui::badge(BadgeTone::Muted, "no disponible"))
    })
}

fn interface_card() -> impl IntoElement {
    ui::glass_card(
        view()
            .flex_col()
            .gap_3()
            .child(card_title("Interfaz (NSH)", monitor_badge()))
            .child(when(move || perf_stats().is_some(), interface_body).otherwise(interface_empty)),
    )
}

fn interface_empty() -> impl IntoElement {
    view().items_center().py_4().child(
        text(move || {
            if fps_enabled() {
                "Esperando la primera lectura del monitor de NSH… (~1 s)"
            } else {
                "El monitor de rendimiento de NSH no está disponible en este dispositivo."
            }
        })
        .text_size(px(13.0))
        .text_color(move || theme().muted_foreground),
    )
}

fn interface_body() -> impl IntoElement {
    let dropped = move || perf_stats().map_or(0.0, |s| s.dropped.0 * 100.0);
    let tone = move || {
        let value = dropped();
        if value >= 10.0 {
            theme().destructive
        } else if value >= 2.0 {
            theme().color("warning").unwrap_or(theme().destructive)
        } else {
            ui::chart_color(3)
        }
    };
    view()
        .flex_col()
        .gap_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .child(
                    text(move || {
                        perf_stats().map_or_else(|| "–".to_owned(), |s| format!("{:.0}", s.fps))
                    })
                    .text_size(px(32.0))
                    .font_family("monospace")
                    .text_color(move || theme().foreground),
                )
                .child(
                    view()
                        .flex_col()
                        .gap_1()
                        .child(
                            text("FPS")
                                .text_size(px(12.0))
                                .font_family("monospace")
                                .text_color(move || theme().muted_foreground),
                        )
                        .child(
                            text(move || {
                                perf_stats().map_or_else(
                                    || "Refresco –".to_owned(),
                                    |s| {
                                        s.refresh_rate.map_or_else(
                                            || "Refresco –".to_owned(),
                                            |hz| format!("Refresco {:.0} Hz", hz),
                                        )
                                    },
                                )
                            })
                            .text_size(px(12.0))
                            .font_family("monospace")
                            .text_color(move || theme().muted_foreground),
                        ),
                ),
        )
        .child(
            view()
                .flex_col()
                .gap_1()
                .child(
                    text(move || format!("Frames descartados {:.1} %", dropped()))
                        .text_size(px(12.0))
                        .font_family("monospace")
                        .text_color(move || theme().muted_foreground),
                )
                .child(ui::meter_bar(dropped, tone, 6.0)),
        )
        .child(
            text(move || {
                perf_stats().map_or_else(
                    || "Memoria de Arpía (RSS): –".to_owned(),
                    |s| {
                        s.memory.map_or_else(
                            || "Memoria de Arpía (RSS): –".to_owned(),
                            |bytes| format!("Memoria de Arpía (RSS): {}", ui::format_bytes(bytes)),
                        )
                    },
                )
            })
            .text_size(px(12.0))
            .font_family("monospace")
            .text_color(move || theme().muted_foreground),
        )
        .child(
            text(
                "FPS cuenta frames con cambios: en reposo lee bajo. La memoria es RSS del proceso.",
            )
            .text_size(px(12.0))
            .text_color(move || theme().muted_foreground),
        )
}

fn cores_card(state: FeedState) -> impl IntoElement {
    let stats = state.stats;
    let trailing = move || {
        stats.with(|s| {
            s.as_ref()
                .map_or_else(|| "–".to_owned(), |s| format!("{} núcleos", s.core_count))
        })
    };
    let body = when(
        move || stats.with(|s| s.as_ref().is_some_and(|s| s.core_count > 0)),
        move || cores_body(state),
    )
    .otherwise(move || guest_empty(state, "Sin lectura de núcleos en /proc/stat."));
    ui::glass_card(
        view()
            .flex_col()
            .gap_3()
            .child(card_title(
                "Núcleos",
                text(trailing)
                    .text_size(px(12.0))
                    .font_family("monospace")
                    .text_color(move || theme().muted_foreground),
            ))
            .child(body),
    )
}

fn cores_body(state: FeedState) -> impl IntoElement {
    let stats = state.stats;
    let waiting = when(
        move || stats.with(|s| s.as_ref().is_some_and(|s| s.per_core_pct.is_empty())),
        || {
            text("Midiendo el primer intervalo de CPU…")
                .text_size(px(12.0))
                .text_color(move || theme().muted_foreground)
        },
    );
    let bars = list(
        move || stats.with(|s| s.as_ref().map_or(0, |s| s.per_core_pct.len())),
        move |at| {
            let idx = at.index();
            let pct = computed(move || {
                stats.with(|s| {
                    s.as_ref()
                        .and_then(|s| s.per_core_pct.get(idx))
                        .copied()
                        .unwrap_or(0.0) as f32
                })
            });
            core_row(idx, pct)
        },
    )
    .keys(move || {
        (0..stats.with(|s| s.as_ref().map_or(0, |s| s.per_core_pct.len()))).collect::<Vec<_>>()
    })
    .estimated_item_size(px(24.0))
    .viewport(ListViewport::Parent)
    .separator(|| view().h(px(1.0)).bg(move || theme().border.opacity(0.5)));
    view().flex_col().gap_2().child(waiting).child(bars)
}

fn core_row(idx: usize, pct: Memo<f32>) -> impl IntoElement {
    let tone = move || pressure_tone(pct.get(), ui::chart_color(1));
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .py_1()
        .child(
            text(format!("c{idx}"))
                .w(px(28.0))
                .text_size(px(12.0))
                .font_family("monospace")
                .text_color(move || theme().muted_foreground),
        )
        .child(
            view()
                .flex_1()
                .child(ui::meter_bar(move || pct.get(), tone, 6.0)),
        )
        .child(
            text(move || format!("{:.0}%", pct.get()))
                .w(px(40.0))
                .text_right()
                .text_size(px(12.0))
                .font_family("monospace")
                .text_color(move || theme().muted_foreground),
        )
}
