//! `status` — los componentes de estado compartidos (DESIGN.md §3 fila
//! 6 y §4 filas 5/12): el **dot** del entorno (respira mientras prepara)
//! y la **barra** de progreso del prepare. La WelcomeView y la tira del
//! panel los reusan: se definen una vez aquí, las pantallas no re-estilan.

use nsh_base::theme;
use nsh_core::prelude::*;

use crate::ui::motion_ms;

/// El dot de estado del entorno (DESIGN.md §3 fila 6): color de token
/// (`warning` preparando —**respirando**, pulso de opacidad `motion-slow`
/// ease-in-out—, `success` listo, `destructive` error); el cambio de
/// color es `motion-instant`. Con reduced motion el pulso descansa —el
/// color cambia igual y el estado sigue siendo comprensible (§1).
///
/// `tone` y `pulsing` son bindings (cierras que leen señales): el dot
/// los re-evalúa solo. El pulso es un estilo estático, así que el dot
/// que respira y el quieto son las dos ramas de la misma condición —
/// al voltear el estado el (diminuto) dot se rehace.
pub fn status_dot(
    tone: impl Fn() -> AdaptiveColor + Copy + 'static,
    pulsing: impl Fn() -> bool + Copy + 'static,
) -> impl IntoElement {
    let dot = move |animated: bool| {
        let v = view()
            .w(px(10.0))
            .h(px(10.0))
            .rounded_full()
            .bg(tone)
            .transition_colors()
            .duration(motion_ms("motion-instant", 120.0));
        if animated {
            v.animation(
                KeyframeAnimation::new(Keyframes::Pulse)
                    .duration(motion_ms("motion-slow", 300.0))
                    .easing([0.42, 0.0, 0.58, 1.0]),
            )
        } else {
            v
        }
    };
    when(move || pulsing() && !reduce_motion(), move || dot(true)).otherwise(move || dot(false))
}

/// La barra de progreso del prepare (DESIGN.md §3 fila 5): determinada,
/// `scaleX` sobre la track (transform, no width), fill `primary` sobre
/// `muted`, ease-out `motion-base` entre actualizaciones. Con reduced
/// motion salta al valor (§1). `percent` es un binding (0–100).
pub fn progress_bar(percent: impl Fn() -> u8 + 'static) -> impl IntoElement {
    let fill = view()
        .w_full()
        .h_full()
        .rounded_full()
        .bg(move || theme().primary)
        .origin_left()
        .scale_x(move || (percent() as f32 / 100.0).clamp(0.0, 1.0));
    // El transition vive en el fill: con reduced motion la barra salta
    // al valor (la binding sigue cambiándolo, sin animación).
    let fill = if reduce_motion() {
        fill
    } else {
        fill.transition_transform()
            .duration(motion_ms("motion-base", 200.0))
            .ease_out()
    };
    view()
        .w_full()
        .h(px(4.0))
        .rounded_full()
        .bg(move || theme().muted)
        .child(fill)
}
