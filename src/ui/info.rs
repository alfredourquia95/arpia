//! `info` — popover explicativo reutilizable del Panel de recursos
//! (Fase B). En tablet no hay hover: **pulsar** una card abre este
//! popover con qué mide, de dónde sale y qué limitación tiene.
//!
//! Solo presentación NSH: los textos los escribe quien llama; aquí no
//! hay lógica de dominio ni de red. El popup usa tokens (`popover`,
//! `popover-foreground`, `border`) y el trigger conserva su rol/label
//! accesible.

use nsh_base::{popover, theme};
use nsh_core::prelude::*;

/// Contenido vacío para [`info_popover`] cuando no hay acción extra.
pub fn no_extra() -> impl IntoElement {
    view().h(px(0.0))
}

fn info_section(label: &'static str, body: &'static str, strong: bool) -> impl IntoElement {
    view()
        .flex_col()
        .gap_1()
        .child(
            text(label)
                .text_size(px(12.0))
                .font_family("monospace")
                .text_color(move || theme().muted_foreground),
        )
        .child(
            text(body)
                .text_size(px(if strong { 13.0 } else { 12.0 }))
                .text_color(move || {
                    if strong {
                        theme().popover_foreground
                    } else {
                        theme().muted_foreground
                    }
                }),
        )
}

/// Popover de explicación para una card: `trigger` es lo que se pulsa
/// (la card completa o un icono); `extra` es una acción opcional (p. ej.
/// el botón «Comprobar ahora» de la card de red).
pub fn info_popover(
    title: &'static str,
    measures: &'static str,
    source: &'static str,
    caveats: &'static str,
    trigger: impl IntoElement,
    extra: impl IntoElement,
) -> impl IntoElement {
    let body = view()
        .flex_col()
        .gap_3()
        .w(px(300.0))
        .child(
            text(title)
                .text_size(px(15.0))
                .text_color(move || theme().popover_foreground),
        )
        .child(info_section("Qué mide", measures, true))
        .child(info_section("Fuente", source, false))
        .child(info_section("A tener en cuenta", caveats, false))
        .child(extra);
    popover()
        .placement(Placement::Bottom)
        .popup_style(|s| {
            s.rounded(px(12.0))
                .border(px(1.0))
                .border_color(move || theme().border)
                .bg(move || theme().popover)
                .p_3()
                .shadow_lg()
                .max_w(px(320.0))
        })
        .trigger(trigger)
        .child(body)
}
