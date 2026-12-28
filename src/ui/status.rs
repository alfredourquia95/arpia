//! `status` — el componente de estado compartido (DESIGN.md §3 fila 6 y
//! §4 filas 5/12): el **dot** del entorno (respira mientras prepara). El
//! medidor de progreso vive en [`crate::ui::meter`]; la WelcomeView y la
//! tira del panel reusan ambos: se definen una vez aquí, las pantallas no
//! re-estilan.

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
