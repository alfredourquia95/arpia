//! `status` — el componente de estado compartido (DESIGN.md §3 fila 6 y
//! §4 filas 5/12): el **dot** del entorno. El medidor de progreso vive en
//! [`crate::ui::meter`]; la WelcomeView y la tira del panel reusan ambos:
//! se definen una vez aquí, las pantallas no re-estilan.

use nsh_core::prelude::*;

use crate::ui::motion_ms;

/// El dot de estado del entorno: color de token (`warning` preparando,
/// `success` listo, `destructive` error) con un cambio de color de
/// `motion-instant`. Sin animación infinita: el estado se lee por color y
/// texto, no por un pulso a 60 Hz.
///
/// `tone` es un binding; `pulsing` se conserva en la firma para no tocar
/// a los llamadores, pero ya no anima.
pub fn status_dot(
    tone: impl Fn() -> AdaptiveColor + Copy + 'static,
    _pulsing: impl Fn() -> bool + Copy + 'static,
) -> impl IntoElement {
    view()
        .w(px(10.0))
        .h(px(10.0))
        .rounded_full()
        .bg(tone)
        .transition_colors()
        .duration(motion_ms("motion-instant", 120.0))
}
