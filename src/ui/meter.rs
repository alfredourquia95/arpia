//! `meter` — los medidores de la app: la barra de progreso lineal
//! (`progress_bar`: prepare, frames descartados), la barra de métrica
//! segmentada por serie (`meter_bar`: CPU/RAM por proceso y por núcleo) y
//! la lectura de uso (`ring_gauge`, memoria/CPU). Todos leen un binding
//! 0–100 y son estáticos: sin animación, transiciones, canvas ni halos
//! (HUD instrumental plano).

use nsh_base::theme;
use nsh_core::AccessibilityValue;
use nsh_core::prelude::*;

/// Segmentos de una barra de métrica y separación entre ellos, en pt.
const METER_SEGMENTS: usize = 20;
const METER_GAP: f32 = 2.0;

/// La barra de progreso del prepare (DESIGN.md §3 fila 5): determinada y
/// plana, segmentada en 20 tramos. `percent` es un binding (0–100); se
/// mantiene la firma para sus llamadores.
pub fn progress_bar(percent: impl Fn() -> u8 + 'static) -> impl IntoElement {
    meter_bar(move || percent() as f32, || theme().primary, 6.0)
}

/// Una barra de métrica 0–100 segmentada y discreta: 20 segmentos con
/// gap de 2 px; los inactivos usan `muted` y solo los activos toman el
/// tono de la serie (`tone` binding). Sin animación ni transiciones.
/// `height` en pt (6 para progreso, 6–8 para filas). El valor numérico se
/// muestra al lado como texto: la barra es el apoyo visual, no la única
/// lectura.
pub fn meter_bar(
    percent: impl Fn() -> f32 + 'static,
    tone: impl Fn() -> AdaptiveColor + Copy + 'static,
    height: f32,
) -> impl IntoElement {
    let active = signal(0usize);
    effect(move || {
        let pct = percent().clamp(0.0, 100.0);
        let count = if pct <= 0.0 {
            0
        } else {
            ((pct / 100.0) * METER_SEGMENTS as f32).ceil() as usize
        };
        active.set(count.min(METER_SEGMENTS));
    });

    let mut bar = view().w_full().flex_row().gap(px(METER_GAP));
    for i in 0..METER_SEGMENTS {
        let segment = view().flex_1().h(px(height)).rounded(px(1.0)).bg(move || {
            if i < active.get() {
                tone()
            } else {
                theme().muted
            }
        });
        bar = bar.child(segment);
    }
    bar
}

/// Medidor de uso (0–100 %, `percent` binding): lectura numérica en mono
/// y barra segmentada plana del tono (`tone` binding, p. ej. `primary` →
/// `warning` → `destructive` según presión). Sin canvas, arcos, halos ni
/// animación. El elemento entero es un `Progressbar` accesible con su
/// rango 0–100.
pub fn ring_gauge(
    percent: impl Fn() -> f32 + Copy + 'static,
    tone: impl Fn() -> AdaptiveColor + Copy + 'static,
) -> impl IntoElement {
    ring_gauge_sized(percent, tone, 64.0)
}

/// Igual que [`ring_gauge`] con un lado explícito en pt (el panel de
/// recursos usa 92 para los héroes de CPU y memoria; la tipografía y el
/// alto de la barra escalan con el lado).
pub fn ring_gauge_sized(
    percent: impl Fn() -> f32 + Copy + 'static,
    tone: impl Fn() -> AdaptiveColor + Copy + 'static,
    size: f32,
) -> impl IntoElement {
    let font_size = (size * 0.24).max(16.0);
    let bar_height = (size * 0.08).clamp(6.0, 10.0);

    view()
        .w(px(size))
        .flex_col()
        .items_center()
        .gap_2()
        .child(
            text(move || format!("{:.0}%", percent().clamp(0.0, 100.0)))
                .font_family("monospace")
                .text_size(px(font_size))
                .text_color(move || theme().foreground),
        )
        .child(meter_bar(percent, tone, bar_height))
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
