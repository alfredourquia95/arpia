//! `switch` — interruptor de ajuste de Arpía sobre el `Switch` de
//! `nsh_base`. El comportamiento (press, teclado, rol Switch, estado
//! accesible) es de la base; el look plano (track + thumb sin sombra ni
//! animación) sale de tokens.

use nsh_base::{switch as base_switch, theme};
use nsh_core::prelude::*;

/// Interruptor con etiqueta dinámica. `checked` y `label` son bindings;
/// `on_change` recibe el valor contrario solicitado.
pub fn switch(
    checked: impl Fn() -> bool + 'static,
    on_change: impl Fn(bool) + 'static,
    accessibility_label: &'static str,
    label: impl Fn() -> String + 'static,
) -> impl IntoElement {
    base_switch()
        .checked(checked)
        .on_change(move |next: &bool| on_change(*next))
        .accessibility_label(accessibility_label)
        .hit_slop(EdgeInsets::all(px(8.0)))
        .flex_row()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .track_style(|s| {
            s.w(px(42.0))
                .h(px(24.0))
                .p(px(3.0))
                .rounded(px(12.0))
                .border(px(1.0))
                .border_color(move || theme().border)
                .bg(move || theme().muted)
                .checked(|s| {
                    s.bg(move || theme().primary)
                        .border_color(move || theme().primary)
                })
        })
        .thumb_style(|s| {
            s.w(px(16.0))
                .h(px(16.0))
                .rounded(px(8.0))
                .bg(move || theme().card)
                .checked(|s| s.translate_x(px(18.0)))
        })
        .child(
            text(label)
                .text_size(px(12.0))
                .text_color(move || theme().foreground),
        )
}
