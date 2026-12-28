//! Sección Recursos: el monitor de rendimiento de NSH 0.11.1 (el monitor de
//! Android llegó en 0.11.0, #6847): FPS, refresco de pantalla, frames
//! descartados y memoria del proceso Arpía, leídos de `perf_stats()`.
//!
//! El monitor es un servicio de la plataforma: se enciende solo mientras
//! la sección está visible — el efecto lee la sección activa (efecto, no
//! cuerpo — guía de código) y llama `set_fps_enabled(true)` con
//! `FpsMode::Hidden` (en Android no hay panel flotante; el modo oculto
//! evita que en un host con panel NSH tape la UI); al salir o desmontar,
//! `cleanup` lo apaga. `perf_stats()` leído en un binding se suscribe: NSH
//! refresca la señal una vez por segundo y no hace falta timer ni hilo
//! propio. El badge y el estado vacío leen `fps_enabled()` — lo que la
//! plataforma reporta, no lo pedido.

use nsh_base::theme;
use nsh_core::prelude::*;

use crate::ui::{self, BadgeTone, IconName};

/// La sección Recursos: cabecera con estado del monitor + lecturas en
/// scroll. `active` dice si la sección está a la vista (señal de `panel`).
pub fn resources_panel(active: impl Fn() -> bool + Copy + 'static) -> impl IntoElement {
    effect(move || {
        if active() {
            set_fps_mode(FpsMode::Hidden);
            set_fps_enabled(true);
            cleanup(|| set_fps_enabled(false));
        }
    });

    view()
        .flex_1()
        .flex_col()
        .bg(move || theme().background)
        .child(header())
        .child(scroll().flex_1().child(body()))
}

/// Cabecera: icono + título + badge del monitor (nunca solo color: siempre
/// con label de texto — DESIGN.md §5).
fn header() -> impl IntoElement {
    let compact = move || horizontal_size_class() == SizeClass::Compact;
    view()
        .flex_col()
        .gap_1()
        .bg(move || theme().card)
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
                    text("Monitor de recursos")
                        .flex_1()
                        .text_size(px(14.0))
                        .text_color(move || theme().foreground),
                )
                .child(monitor_badge()),
        )
        .child(
            text("Medido por NSH: FPS, refresco, frames descartados y memoria de Arpía, cada segundo.")
                .text_size(px(12.0))
                .text_color(move || theme().muted_foreground),
        )
}

/// El estado del monitor según lo que reporta la plataforma: midiendo
/// (hay lectura), esperando la primera (encendido, sin `PerfStats` aún) o
/// no disponible (la plataforma lo ignoró).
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

/// El cuerpo: lecturas si las hay; si no, el estado vacío con su causa.
fn body() -> impl IntoElement {
    view()
        .flex_col()
        .gap_3()
        .w_full()
        // En tablet el contenido no se estira a lo ancho: columna corta
        // legible (en estrecho ocupa el 100 % disponible).
        .max_w(px(760.0))
        .p_3()
        .child(when(move || perf_stats().is_some(), readings).otherwise(empty_state))
        .child(
            text("FPS cuenta los frames en que la app cambió algo: en reposo lee bajo. Memoria = RSS del proceso.")
                .text_size(px(12.0))
                .text_color(move || theme().muted_foreground),
        )
}

/// Estado vacío con su causa: la primera lectura tarda ~1 s; si la
/// plataforma no soporta el monitor, no llega nunca.
fn empty_state() -> impl IntoElement {
    view().items_center().py_6().child(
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

/// Las cuatro lecturas de `PerfStats` en una card, con hairlines entre
/// filas. Cada valor es un binding que lee `perf_stats()`: se actualiza en
/// su sitio cada segundo (data tick sin motion — DESIGN.md §4b fila 3).
fn readings() -> impl IntoElement {
    ui::card(
        view()
            .flex_col()
            .child(metric_row("FPS", move || {
                perf_stats().map_or_else(|| "–".to_owned(), |s| format!("{:.0}", s.fps))
            }))
            .child(hairline())
            .child(metric_row("Refresco de pantalla", move || {
                perf_stats().map_or_else(
                    || "–".to_owned(),
                    |s| {
                        s.refresh_rate
                            .map_or_else(|| "–".to_owned(), |hz| format!("{hz:.0} Hz"))
                    },
                )
            }))
            .child(hairline())
            .child(dropped_metric())
            .child(hairline())
            .child(metric_row("Memoria de Arpía", move || {
                perf_stats().map_or_else(
                    || "–".to_owned(),
                    |s| s.memory.map_or_else(|| "–".to_owned(), format_memory),
                )
            })),
    )
}

/// Una fila label ↔ valor: label a la izquierda (toma el espacio), valor
/// numérico en monospace a la derecha (DESIGN.md §5 "Spacing": números
/// alineados con mono).
fn metric_row(label: &'static str, value: impl Fn() -> String + 'static) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_3()
        .py_2()
        .child(
            text(label)
                .flex_1()
                .text_size(px(13.0))
                .text_color(move || theme().foreground),
        )
        .child(
            text(value)
                .text_size(px(13.0))
                .font_family("monospace")
                .text_color(move || theme().foreground),
        )
}

/// Frames descartados: valor + medidor (la barra compartida de `ui`, 0–100
/// %, `scaleX` con `motion-base` entre lecturas; con reduced motion salta).
fn dropped_metric() -> impl IntoElement {
    view()
        .flex_col()
        .gap_2()
        .py_2()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .child(
                    text("Frames descartados")
                        .flex_1()
                        .text_size(px(13.0))
                        .text_color(move || theme().foreground),
                )
                .child(
                    text(move || {
                        perf_stats().map_or_else(
                            || "–".to_owned(),
                            |s| format!("{:.1} %", s.dropped.0 * 100.0),
                        )
                    })
                    .text_size(px(13.0))
                    .font_family("monospace")
                    .text_color(move || theme().foreground),
                ),
        )
        .child(ui::progress_bar(move || {
            perf_stats().map_or(0, |s| (s.dropped.0.clamp(0.0, 1.0) * 100.0).round() as u8)
        }))
}

/// El hairline entre filas (DESIGN.md §5: se dibuja una sola vez).
fn hairline() -> impl IntoElement {
    view().h(px(1.0)).bg(move || theme().border)
}

/// Los bytes del monitor en MB (convención de la app: 1 MB = 1024 KiB,
/// como la columna RAM de Procesos), y en GB si pasa de 1024 MB.
fn format_memory(bytes: u64) -> String {
    let mib = bytes as f64 / (1024.0 * 1024.0);
    if mib >= 1024.0 {
        format!("{:.2} GB", mib / 1024.0)
    } else {
        format!("{mib:.1} MB")
    }
}
