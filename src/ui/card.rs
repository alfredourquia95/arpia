//! `card` — la superficie de Arpía (PLAN.md P1.0.2). Un look desde
//! tokens: fondo `card`, hairline de `border`, el radio único de la app y
//! su padding. Las cards **no se elevan ni redimensionan en hover**
//! (DESIGN.md §2) —por eso aquí no hay capas de feedback.

use nsh_base::theme;
use nsh_core::prelude::*;

/// La card con `children` dentro: fondo `card`, borde hairline, radio del
/// theme y padding `p_4`. El espaciado exterior lo pone el gap del padre
/// (DESIGN.md §5: "padding del componente, gap del padre").
pub fn card(children: impl IntoElement) -> impl IntoElement {
    view()
        .bg(move || theme().card)
        .border(px(1.0))
        .border_color(move || theme().border)
        .rounded(move || theme().radius)
        .p_4()
        .child(children)
}
