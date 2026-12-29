//! `chart` — gráficas del Panel de recursos (Fase B): la gráfica de
//! historial de CPU (global + por núcleo, 60 s), los sparklines de las
//! cards de resumen y la barra térmica con gradiente.
//!
//! Solo dibujo NSH (`CanvasView`/`Painter`): los datos vienen del
//! historial del engine (`ResourceHistory`), ya normalizados; aquí no hay
//! reglas de dominio. Colores siempre desde tokens (`ui::chart_color`,
//! `theme()`), nunca literales.

use std::sync::Arc;

use arpia_engine::services::resource_history::{HISTORY_CAPACITY, HistorySample, ResourceHistory};
use nsh_base::theme;
use nsh_core::canvas::{CanvasGradient, CanvasTextAlign, CanvasTextBaseline, LineCap, LineJoin};
use nsh_core::prelude::*;

use crate::ui;

/// Fuente fija del canvas: evita asignar un `String` en cada frame de la
/// animación de pulso.
const CANVAS_FONT: &str = "500 12px system-ui";

/// Gráfica de CPU de los últimos 60 s: línea global (relleno degradado)
/// y una línea fina por núcleo, con ejes 0/50/100 % y tiempo (-60 s,
/// -30 s, ahora). El punto más nuevo lleva un halo que pulsa al llegar
/// cada muestra (`pulse` 0→1; con reduced motion queda quieto).
pub fn history_chart(
    history: impl Fn() -> Arc<ResourceHistory> + Copy + 'static,
    pulse: AnimatedValue,
    height: f32,
) -> impl IntoElement {
    let width = signal(0.0_f32);
    // El halo se deriva UNA vez, fuera del `draw`. Antes `pulse.mul().add()`
    // se evaluaba en cada frame del canvas y creaba un nodo animado nuevo
    // por frame (churn de memoria durante el pulso).
    let halo_radius = pulse.mul(4.0).add(5.0);
    canvas(move || {
        let w = width.get();
        if w > 0.0 {
            let data = history();
            draw_history(data.as_ref(), w, height, &halo_radius)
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

fn draw_history(
    history: &ResourceHistory,
    width: f32,
    height: f32,
    halo_radius: &AnimatedNode,
) -> Painter {
    let c_grid = color(theme().border).opacity(0.5);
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

    // Eje X: ventana de 60 s con «ahora» a la derecha.
    let samples = history.samples();
    let span_s = if samples.len() >= HISTORY_CAPACITY {
        HISTORY_CAPACITY.saturating_sub(1)
    } else {
        samples.len().saturating_sub(1)
    };
    p = p.fill_color(c_label);
    // Con la ventana llena las etiquetas son estáticas: así el pulso (que
    // redibuja cada frame) no asigna dos Strings por frame.
    p = if span_s == HISTORY_CAPACITY.saturating_sub(1) {
        p.fill_text("-60s", plot_left, height - 6.0).fill_text(
            "-30s",
            plot_left + plot_w / 2.0 - 10.0,
            height - 6.0,
        )
    } else {
        let left_label = format!("-{span_s}s");
        let mid_label = format!("-{}s", span_s / 2);
        p.fill_text(&left_label, plot_left, height - 6.0).fill_text(
            &mid_label,
            plot_left + plot_w / 2.0 - 10.0,
            height - 6.0,
        )
    };
    p = p.fill_text("ahora", width - plot_right - 34.0, height - 6.0);

    if samples.len() < 2 {
        p = p.text_align(CanvasTextAlign::Center).fill_text(
            "Recolectando historia de CPU…",
            width / 2.0,
            plot_top + plot_h / 2.0 + 4.0,
        );
        return p;
    }

    let slots = samples.len().saturating_sub(1).max(1) as f32;
    let x_at = |idx: usize| plot_left + idx as f32 / slots * plot_w;
    let y_at = |pct: f32| plot_top + plot_h * (1.0 - pct.clamp(0.0, 100.0) / 100.0);

    // Series por núcleo: finas, con la paleta chart-2..5 en ciclo.
    let core_count = samples
        .iter()
        .map(|s| s.per_core_pct.len())
        .max()
        .unwrap_or(0);
    for core in 0..core_count {
        let tone = color(ui::chart_color(2 + (core % 4) as u8)).opacity(0.5);
        let mut started = false;
        for (i, sample) in samples.iter().enumerate() {
            if let Some(value) = sample.per_core_pct.get(core) {
                let (x, y) = (x_at(i), y_at(*value));
                p = if started {
                    p.line_to(x, y)
                } else {
                    p.begin_path().move_to(x, y)
                };
                started = true;
            } else if started {
                p = p
                    .line_width(1.3)
                    .line_join(LineJoin::Round)
                    .stroke_color(tone)
                    .stroke();
                started = false;
            }
        }
        if started {
            p = p
                .line_width(1.3)
                .line_join(LineJoin::Round)
                .stroke_color(tone)
                .stroke();
        }
    }

    // Serie global con relleno degradado. Dos pasadas sobre las muestras
    // sin recolectar un Vec por frame (antes se asignaba en cada pulso).
    let points = || {
        samples
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.cpu_pct.map(|v| (x_at(i), y_at(v))))
    };
    let count = points().count();
    if count >= 2 {
        let mut iter = points();
        let (first_x, first_y) = iter.next().unwrap_or_default();
        let mut last = (first_x, first_y);
        for point in iter {
            last = point;
        }
        let (last_x, last_y) = last;
        let base_y = plot_top + plot_h;
        let gradient =
            CanvasGradient::linear(point(px(0.0), px(plot_top)), point(px(0.0), px(base_y)))
                .add_color_stop(Percentage(0.0), c_global.opacity(0.28))
                .add_color_stop(Percentage(1.0), c_global.opacity(0.0));

        p = p.begin_path().move_to(first_x, first_y);
        for (x, y) in points().skip(1) {
            p = p.line_to(x, y);
        }
        p = p
            .line_to(last_x, base_y)
            .line_to(first_x, base_y)
            .close_path()
            .fill_style(gradient)
            .fill()
            .begin_path()
            .move_to(first_x, first_y);
        for (x, y) in points().skip(1) {
            p = p.line_to(x, y);
        }
        p = p
            .line_width(2.4)
            .line_join(LineJoin::Round)
            .line_cap(LineCap::Round)
            .stroke_color(c_global)
            .stroke();

        // Punto más nuevo: halo animado con el pulso de muestra nueva.
        p = p
            .begin_path()
            .arc(last_x, last_y, halo_radius, 0.0, std::f32::consts::TAU)
            .fill_color(c_global.opacity(0.20))
            .fill()
            .begin_path()
            .arc(last_x, last_y, 3.5, 0.0, std::f32::consts::TAU)
            .fill_color(c_global)
            .fill();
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
/// cards de resumen. La escala es fija: CPU/RAM 0–100 %, térmica 20–85 °C.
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
    let gradient = CanvasGradient::linear(point(px(0.0), px(top)), point(px(0.0), px(bottom)))
        .add_color_stop(Percentage(0.0), tone.opacity(0.24))
        .add_color_stop(Percentage(1.0), tone.opacity(0.0));

    // Dos pasadas sobre las muestras, sin recolectar un Vec por redibujo.
    let mut p = Painter::new();
    let mut first = true;
    let mut last = (0.0_f32, 0.0_f32);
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
        last = (x, y);
        index += 1;
    }
    p = p
        .line_to(last.0, bottom)
        .line_to(x_at(0), bottom)
        .close_path()
        .fill_style(gradient)
        .fill()
        .begin_path();

    let mut first = true;
    let mut index = 0usize;
    for sample in samples {
        let Some(value) = spark_value(sample, kind) else {
            continue;
        };
        let (x, y) = (x_at(index), y_at(value));
        p = if first {
            first = false;
            p.move_to(x, y)
        } else {
            p.line_to(x, y)
        };
        index += 1;
    }
    p = p
        .line_width(1.8)
        .line_join(LineJoin::Round)
        .line_cap(LineCap::Round)
        .stroke_color(tone)
        .stroke()
        .begin_path()
        .arc(last.0, last.1, 2.2, 0.0, std::f32::consts::TAU)
        .fill_color(tone)
        .fill();
    p
}

/// Barra térmica horizontal con gradiente frío→caliente (chart-1 →
/// warning → destructive) y un marcador en la temperatura más caliente.
/// Si no hay lectura, la pista queda atenuada y sin marcador.
pub fn thermal_gauge(temp_c: impl Fn() -> Option<f32> + Copy + 'static) -> impl IntoElement {
    let width = signal(0.0_f32);
    canvas(move || {
        let w = width.get();
        if w <= 0.0 {
            return Painter::new();
        }
        let x0 = 5.0;
        let x1 = (w - 5.0).max(x0 + 1.0);
        let y = 7.0;
        let cool = color(ui::chart_color(1));
        let warm = color(theme().color("warning").unwrap_or(theme().destructive));
        let hot = color(theme().destructive);
        let gradient = CanvasGradient::linear(point(px(x0), px(0.0)), point(px(x1), px(0.0)))
            .add_color_stop(Percentage(0.0), cool)
            .add_color_stop(Percentage(0.55), warm)
            .add_color_stop(Percentage(1.0), hot);
        let mut p = Painter::new()
            .begin_path()
            .move_to(x0, y)
            .line_to(x1, y)
            .line_width(7.0)
            .line_cap(LineCap::Round)
            .stroke_style(gradient)
            .stroke();
        if let Some(t) = temp_c() {
            let ratio = ((t - 20.0) / 65.0).clamp(0.0, 1.0);
            let mx = x0 + (x1 - x0) * ratio;
            p = p
                .begin_path()
                .arc(mx, y, 5.5, 0.0, std::f32::consts::TAU)
                .fill_color(color(theme().background))
                .fill()
                .begin_path()
                .arc(mx, y, 5.5, 0.0, std::f32::consts::TAU)
                .line_width(2.5)
                .stroke_color(color(theme().foreground))
                .stroke();
        }
        p
    })
    .w_full()
    .h(px(14.0))
    .on_layout(move |frame: &Bounds<Points>| {
        let w = frame.size.width.0;
        if (width.get_untracked() - w).abs() > 0.01 {
            width.set(w);
        }
    })
}
