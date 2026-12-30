//! `glass` — superficies planas del Panel de recursos (HUD instrumental)
//! y la paleta de series para sus medidores/gráficas.
//!
//! Todas las superficies son opacas y planas: fondo sólido con tokens
//! (`card`), borde hairline (`border`) y el radio único del theme. Nada de
//! blur, sombras, degradados ni opacidades apiladas. `glass_card` conserva
//! un highlight superior de 1 px (foreground al 8 %) como único acento de
//! profundidad; el resto es plano y estático (DESIGN.md §2).
//!
//! `surface` es la misma superficie plana para el bloque de procesos:
//! mismo fondo/borde/radio, sin padding para que las filas sean
//! full-bleed.

use nsh_base::theme;
use nsh_core::prelude::*;

/// El color de una serie `chart-1..chart-5` del theme (paleta fresca:
/// aqua, cielo, violeta, menta, coral). Si el theme no los trae, cae a
/// `primary` — nunca a un color hardcodeado.
pub fn chart_color(index: u8) -> AdaptiveColor {
    let name = match index {
        1 => "chart-1",
        2 => "chart-2",
        3 => "chart-3",
        4 => "chart-4",
        5 => "chart-5",
        _ => return theme().primary,
    };
    theme().color(name).unwrap_or(theme().primary)
}

/// La card plana del HUD: fondo sólido `card`, borde 1 px `border`, radio
/// del theme, padding y un highlight superior de 1 px. Estática: no anima
/// ni se eleva (DESIGN.md §2); el contenido sí es reactivo.
pub fn glass_card(children: impl IntoElement) -> impl IntoElement {
    view()
        .w_full()
        .flex_col()
        .rounded(move || theme().radius)
        .border(px(1.0))
        .border_color(move || theme().border)
        .bg(move || theme().card)
        .overflow_hidden()
        .child(specular_highlight())
        .child(view().flex_col().p_3().gap_3().child(children))
}

/// La barra superior del panel: fondo sólido `card` y hairline inferior
/// `border`; el llamador añade su padding. Mantiene el mismo lenguaje
/// plano que [`glass_card`] sin competir con las cards de datos.
pub fn glass_bar(children: impl IntoElement) -> impl IntoElement {
    view()
        .w_full()
        .flex_col()
        .bg(move || theme().card)
        .border_b_1()
        .border_color(move || theme().border)
        .child(children)
}

/// La superficie plana del bloque de procesos: `card` con borde `border`
/// y radio del theme. Sin padding: las filas de la tabla son full-bleed.
pub fn surface(children: impl IntoElement) -> impl IntoElement {
    view()
        .w_full()
        .flex_col()
        .rounded(move || theme().radius)
        .border(px(1.0))
        .border_color(move || theme().border)
        .bg(move || theme().card)
        .overflow_hidden()
        .child(children)
}

/// El highlight superior de 1 px que marca el filo de la card: foreground
/// al 8 %. Decorativo: no se anuncia.
fn specular_highlight() -> impl IntoElement {
    view()
        .h(px(1.0))
        .w_full()
        .bg(move || theme().foreground.opacity(0.08))
        .accessibility_elements_hidden(true)
}
