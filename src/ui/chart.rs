//! `chart` — gráficas del Panel de recursos (HUD instrumental plano): la
//! gráfica de historial de CPU (60 columnas verticales de 2 px, global),
//! los sparklines de las cards de resumen y la barra térmica segmentada.
//!
//! Solo dibujo NSH (`CanvasView`/`Painter` y views): los datos vienen del
//! historial del engine (`ResourceHistory`), ya normalizados; aquí no hay
//! reglas de dominio. Colores siempre desde tokens (`ui::chart_color`,
//! `theme()`), nunca literales. Sin rellenos, gradientes, halos,
//! suavizados ni animación continua.

use std::sync::Arc;

use arpia_engine::services::resource_history::{HISTORY_CAPACITY, HistorySample, ResourceHistory};
use nsh_base::theme;
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline, LineCap, LineJoin};
use nsh_core::prelude::*;

use crate::ui;

/// Fuente fija del canvas: evita asignar un `String` en cada redibujo.
const CANVAS_FONT: &str = "500 12px system-ui";

/// Gráfica de CPU de los últimos 60 s: rejilla, ejes 0/50/100 % y tiempo
/// (-60 s, -30 s, ahora), y una columna vertical de 2 px por muestra
/// (CPU global, una por segundo), alineada a la derecha en la ventana de
/// 60 s. Sin área rellena, gradiente, halo ni suavizado. `pulse` se
/// conserva en la firma por compatibilidad y se ignora: la gráfica no
/// anima.
pub fn history_chart(
    history: impl Fn() -> Arc<ResourceHistory> + Copy + 'static,
    _pulse: AnimatedValue,
    height: f32,
) -> impl IntoElement {
    let width = signal(0.0_f32);
    canvas(move || {
        let w = width.get();
        if w > 0.0 {
            let data = history();
            draw_history(data.as_ref(), w, height)
        } else {
            Painter::new()
        }
    })
    .w_full()
    .h(px(height))
    .on_layout(move |frame: &Bounds<Points>| {
        let w = frame.size.width.0;
        if (width.get_untracked() - w).abs() > 0.01 {
            width.set(w);
        }
    })
}

fn draw_history(history: &ResourceHistory, width: f32, height: f32) -> Painter {
    let c_grid = color(theme().border);
    let c_label = color(theme().muted_foreground);
    let c_global = color(ui::chart_color(1));
    let plot_left = 42.0;
    let plot_right = 12.0;
    let plot_top = 12.0;
    let plot_bottom = 24.0;
    let plot_w = (width - plot_left - plot_right).max(10.0);
    let plot_h = (height - plot_top - plot_bottom).max(10.0);

    let mut p = Painter::new()
        .font(CANVAS_FONT)
        .text_baseline(CanvasTextBaseline::Alphabetic);

    // Rejilla + etiquetas del eje Y.
    for (value, label) in [(1.0_f32, "100%"), (0.5, "50%"), (0.0, "0%")] {
        let y = plot_top + plot_h * (1.0 - value);
        p = p
            .begin_path()
            .move_to(plot_left, y)
            .line_to(width - plot_right, y)
            .line_width(1.0)
            .stroke_color(c_grid)
            .stroke()
            .fill_color(c_label)
            .text_align(CanvasTextAlign::Right)
            .fill_text(label, plot_left - 6.0, y + 4.0);
    }
    p = p.text_align(CanvasTextAlign::Start);

    // Eje X estático: ventana fija de 60 s con «ahora» a la derecha.
    p = p
        .fill_color(c_label)
        .fill_text("-60s", plot_left, height - 6.0)
        .fill_text("-30s", plot_left + plot_w / 2.0 - 10.0, height - 6.0)
        .fill_text("ahora", width - plot_right - 34.0, height - 6.0);

    let samples = history.samples();
    if samples.is_empty() {
        return p.text_align(CanvasTextAlign::Center).fill_text(
            "Recolectando historia de CPU…",
            width / 2.0,
            plot_top + plot_h / 2.0 + 4.0,
        );
    }

    // 60 columnas de 2 px (una por muestra/segundo, CPU global). Con la
    // ventana incompleta las muestras se alinean a la derecha (más nueva
    // en «ahora»).
    let base_y = plot_top + plot_h;
    let slot_w = plot_w / HISTORY_CAPACITY as f32;
    let start_slot = HISTORY_CAPACITY.saturating_sub(samples.len());
    for (i, sample) in samples.iter().enumerate() {
        let Some(value) = sample.cpu_pct else {
            continue;
        };
        let slot = start_slot + i;
        if slot >= HISTORY_CAPACITY {
            break;
        }
        let x = plot_left + slot as f32 * slot_w + ((slot_w - 2.0).max(0.0) * 0.5);
        let y = plot_top + plot_h * (1.0 - value.clamp(0.0, 100.0) / 100.0);
        let bar_h = (base_y - y).max(1.0);
        p = p.fill_color(c_global).fill_rect(x, y, 2.0, bar_h);
    }
    p
}

/// Qué serie dibuja un sparkline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SparkKind {
    /// CPU global 0–100 %.
    Cpu,
    /// RAM usada 0–100 %.
    Memory,
    /// Térmica (°C normalizada sobre la escala de la barra térmica).
    Thermal,
}

/// Mini gráfica de una serie del historial (sin ejes), para el pie de las
/// cards de resumen: polilínea de 1 px sin relleno ni área. La escala es
/// fija: CPU/RAM 0–100 %, térmica 20–85 °C.
pub fn sparkline(
    history: impl Fn() -> Arc<ResourceHistory> + Copy + 'static,
    kind: SparkKind,
    tone: impl Fn() -> AdaptiveColor + Copy + 'static,
    height: f32,
) -> impl IntoElement {
    let width = signal(0.0_f32);
    canvas(move || {
        let w = width.get();
        if w <= 0.0 {
            return Painter::new();
        }
        let data = history();
        draw_sparkline(data.samples(), kind, w, height, color(tone()))
    })
    .w_full()
    .h(px(height))
    .on_layout(move |frame: &Bounds<Points>| {
        let w = frame.size.width.0;
        if (width.get_untracked() - w).abs() > 0.01 {
            width.set(w);
        }
    })
}

fn spark_value(sample: &HistorySample, kind: SparkKind) -> Option<f32> {
    match kind {
        SparkKind::Cpu => sample.cpu_pct,
        SparkKind::Memory => sample.mem_pct,
        SparkKind::Thermal => sample
            .thermal_c
            .map(|t| ((t - 20.0) / 65.0 * 100.0).clamp(0.0, 100.0)),
    }
}

fn draw_sparkline(
    samples: &std::collections::VecDeque<HistorySample>,
    kind: SparkKind,
    width: f32,
    height: f32,
    tone: Hsla,
) -> Painter {
    let count = samples
        .iter()
        .filter_map(|sample| spark_value(sample, kind))
        .count();
    if count < 2 || width <= 2.0 || height <= 2.0 {
        return Painter::new();
    }
    let top = 3.0;
    let bottom = height - 3.0;
    let plot_h = (bottom - top).max(2.0);
    let x_at = |i: usize| i as f32 / (count - 1) as f32 * width;
    let y_at = |v: f32| top + plot_h * (1.0 - v.clamp(0.0, 100.0) / 100.0);

    // Una sola pasada para la polilínea (sin relleno ni área).
    let mut p = Painter::new();
    let mut first = true;
    let mut index = 0usize;
    for sample in samples {
        let Some(value) = spark_value(sample, kind) else {
            continue;
        };
        let (x, y) = (x_at(index), y_at(value));
        p = if first {
            first = false;
            p.begin_path().move_to(x, y)
        } else {
            p.line_to(x, y)
        };
        index += 1;
    }
    p.line_width(1.0)
        .line_join(LineJoin::Miter)
        .line_cap(LineCap::Butt)
        .stroke_color(tone)
        .stroke()
}

/// Indicador térmico plano segmentado (horizontal): 20 segmentos sobre
/// `muted`; los activos usan un tono fijo por zona (normal, tibio,
/// caliente, crítico) según la lectura, sin gradiente. Si no hay lectura,
/// la pista queda atenuada.
pub fn thermal_gauge(temp_c: impl Fn() -> Option<f32> + Copy + 'static) -> impl IntoElement {
    const SEGMENTS: usize = 20;
    let mut bar = view()
        .w_full()
        .h(px(14.0))
        .flex_row()
        .items_center()
        .gap(px(2.0));
    for i in 0..SEGMENTS {
        let segment = view().flex_1().h(px(8.0)).rounded(px(1.0)).bg(move || {
            let Some(t) = temp_c() else {
                return theme().muted;
            };
            let ratio = ((t - 20.0) / 65.0).clamp(0.0, 1.0);
            let active = if ratio <= 0.0 {
                0
            } else {
                ((ratio * SEGMENTS as f32).ceil() as usize).min(SEGMENTS)
            };
            if i < active {
                thermal_tone(t)
            } else {
                theme().muted
            }
        });
        bar = bar.child(segment);
    }
    bar
}

fn thermal_tone(temp_c: f32) -> AdaptiveColor {
    if temp_c >= 75.0 {
        theme().destructive
    } else if temp_c >= 60.0 {
        ui::chart_color(5)
    } else if temp_c >= 45.0 {
        theme().color("warning").unwrap_or(theme().destructive)
    } else {
        ui::chart_color(1)
    }
}
