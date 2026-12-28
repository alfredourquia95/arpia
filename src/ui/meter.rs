//! `meter` — los medidores de la app: la barra de progreso lineal
//! (prepare, frames descartados) y el anillo de uso (`ring_gauge`, P1.4.3:
//! memoria del guest). Ambos leen un binding 0–100; el relleno solo anima
//! transform / opacidad / trazo de canvas con `motion-base` y con reduced
//! motion salta al valor (DESIGN.md §1).

use nsh_base::theme;
use nsh_core::AccessibilityValue;
use nsh_core::canvas::{CanvasGradient, LineCap};
use nsh_core::prelude::*;

use crate::ui::motion_ms;

/// La barra de progreso del prepare (DESIGN.md §3 fila 5): determinada,
/// `scaleX` sobre la track (transform, no width), fill con gradiente de
/// `primary` sobre `muted`, ease-out `motion-base` entre actualizaciones.
/// Con reduced motion salta al valor (§1). `percent` es un binding (0–100).
pub fn progress_bar(percent: impl Fn() -> u8 + 'static) -> impl IntoElement {
    let fill = view()
        .w_full()
        .h_full()
        .rounded_full()
        .bg_linear_to_r()
        .gradient_from(move || theme().primary.map(|c| c.lighten(0.18)))
        .gradient_via(move || theme().primary)
        .gradient_to(move || theme().primary.map(|c| c.darken(0.12)))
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
        .h(px(6.0))
        .rounded_full()
        .bg(move || theme().muted)
        .child(fill)
}

/// El anillo de un medidor de uso (0–100 %, `percent` binding): un canvas
/// dibuja la pista y el arco con gradiente del tono (`tone` binding, p. ej.
/// `primary` → `warning` → `destructive` según presión), rematado en
/// `line_cap` redondo con un halo translúcido — el efecto de medidor
/// moderno sin sombras (el canvas de NSH no las necesita). El arco lo
/// anima un `AnimatedValue` (de −π/2 a −π/2 + 2π con `motion-base` ease-out) y el
/// número central es un binding: el valor nunca anima el texto (DESIGN.md
/// §4b fila 3). Con reduced motion el arco salta al valor. El elemento
/// entero es un `Progressbar` accesible con su rango 0–100.
pub fn ring_gauge(
    percent: impl Fn() -> f32 + Copy + 'static,
    tone: impl Fn() -> AdaptiveColor + Copy + 'static,
) -> impl IntoElement {
    /// El lado del medidor en pt y el grosor del arco.
    const SIZE: f32 = 64.0;
    const STROKE: f32 = 7.0;
    const RADIUS: f32 = 25.0;

    // El ángulo final del arco (radianes, desde arriba): un solo handle
    // animado que el canvas lee por frame (el resto de la geometría es
    // constante). Empieza en -π/2 (las 12 en punto).
    let start = -std::f32::consts::FRAC_PI_2;
    let end = animated_value(start);
    effect(move || {
        let target = start + percent().clamp(0.0, 100.0) / 100.0 * std::f32::consts::TAU;
        if reduce_motion() {
            end.set(target);
        } else {
            end.timing(target, motion_ms("motion-base", 200.0), Easing::EaseOut);
        }
    });

    let draw = canvas(move || {
        let base = color(tone());
        let gradient = CanvasGradient::linear(point(px(0.0), px(0.0)), point(px(SIZE), px(SIZE)))
            .add_color_stop(Percentage(0.0), base.lighten(0.18))
            .add_color_stop(Percentage(0.55), base)
            .add_color_stop(Percentage(1.0), base.darken(0.14));
        let track = color(theme().border);
        let center = SIZE / 2.0;
        let mut p = Painter::new()
            .begin_path()
            .arc(center, center, RADIUS, start, start + std::f32::consts::TAU)
            .line_width(STROKE)
            .line_cap(LineCap::Round)
            .stroke_color(track)
            .stroke();
        // Halo suave del tono bajo el arco + arco con gradiente.
        p = p
            .begin_path()
            .arc(center, center, RADIUS, start, &end)
            .line_width(STROKE + 5.0)
            .line_cap(LineCap::Round)
            .stroke_color(base.opacity(0.16))
            .stroke()
            .begin_path()
            .arc(center, center, RADIUS, start, &end)
            .line_width(STROKE)
            .line_cap(LineCap::Round)
            .stroke_style(gradient)
            .stroke();
        p
    })
    .w(px(SIZE))
    .h(px(SIZE));

    view()
        .w(px(SIZE))
        .h(px(SIZE))
        .child(draw)
        .child(
            view()
                .absolute()
                .inset_0()
                .flex_col()
                .items_center()
                .justify_center()
                .child(
                    text(move || format!("{:.0}%", percent().clamp(0.0, 100.0)))
                        .font_family("monospace")
                        .text_size(px(12.0))
                        .text_color(move || theme().foreground),
                ),
        )
        .accessible(true)
        .role(AccessibilityRole::Progressbar)
        .label(move || format!("Uso: {:.0} %", percent().clamp(0.0, 100.0)))
        .accessibility_value(move || {
            let v = percent().clamp(0.0, 100.0);
            Some(AccessibilityValue {
                min: Some(0.0),
                max: Some(100.0),
                now: Some(v),
                ..Default::default()
            })
        })
}
