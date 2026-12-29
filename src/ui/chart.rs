//! `chart` — gráficas del Panel de recursos (Fase B): la gráfica de
//! historial de CPU (global + por núcleo, 60 s), los sparklines de las
//! cards de resumen y la barra térmica con gradiente.
//!
//! Solo dibujo NSH (`CanvasView`/`Painter`): los datos vienen del
//! historial del engine (`ResourceHistory`), ya normalizados; aquí no hay
//! reglas de dominio. Colores siempre desde tokens (`ui::chart_color`,
//! `theme()`), nunca literales.

use arpia_engine::services::resource_history::{HISTORY_CAPACITY, ResourceHistory};
use nsh_base::theme;
use nsh_core::canvas::{CanvasGradient, CanvasTextAlign, CanvasTextBaseline, LineCap, LineJoin};
use nsh_core::prelude::*;

use crate::ui;

fn sans(size: f32) -> String {
    format!("500 {size}px system-ui")
}

/// Gráfica de CPU de los últimos 60 s: línea global (relleno degradado)
/// y una línea fina por núcleo, con ejes 0/50/100 % y tiempo (-60 s,
/// -30 s, ahora). El punto más nuevo lleva un halo que pulsa al llegar
/// cada muestra (`pulse` 0→1; con reduced motion queda quieto).
pub fn history_chart(
    history: impl Fn() -> ResourceHistory + Copy + 'static,
    pulse: AnimatedValue,
    height: f32,
) -> impl IntoElement {
    let width = signal(0.0_f32);
    canvas(move || {
        let w = width.get();
        if w > 0.0 {
            let data = history();
            draw_history(&data, w, height, &pulse)
        } else {
            Painter::new()
        }
    })
    .w_full()
    .h(px(height))
    .on_layout(move |frame: &Bounds<Points>| width.set(frame.size.width.0))
}

fn draw_history(
    history: &ResourceHistory,
    width: f32,
    height: f32,
    pulse: &AnimatedValue,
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
        .font(&sans(12.0))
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
    let left_label = format!("-{span_s}s");
    let mid_label = format!("-{}s", span_s / 2);
    p = p.fill_color(c_label);
    p = p.fill_text(&left_label, plot_left, height - 6.0);
    p = p.fill_text(&mid_label, plot_left + plot_w / 2.0 - 10.0, height - 6.0);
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

    // Serie global con relleno degradado.
    let global: Vec<(usize, f32, f32)> = samples
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.cpu_pct.map(|v| (i, x_at(i), y_at(v))))
        .collect();
    if global.len() >= 2 {
        let (_, first_x, _) = global[0];
        let (_, last_x, last_y) = *global.last().unwrap_or(&global[0]);
        let base_y = plot_top + plot_h;
        let gradient =
            CanvasGradient::linear(point(px(0.0), px(plot_top)), point(px(0.0), px(base_y)))
                .add_color_stop(Percentage(0.0), c_global.opacity(0.28))
                .add_color_stop(Percentage(1.0), c_global.opacity(0.0));

        p = p.begin_path().move_to(global[0].1, global[0].2);
        for (_, x, y) in global.iter().skip(1) {
            p = p.line_to(*x, *y);
        }
        p = p
            .line_to(last_x, base_y)
            .line_to(first_x, base_y)
            .close_path()
            .fill_style(gradient)
            .fill()
            .begin_path()
            .move_to(global[0].1, global[0].2);
        for (_, x, y) in global.iter().skip(1) {
            p = p.line_to(*x, *y);
        }
        p = p
            .line_width(2.4)
            .line_join(LineJoin::Round)
            .line_cap(LineCap::Round)
            .stroke_color(c_global)
            .stroke();

        // Punto más nuevo: halo animado con el pulso de muestra nueva.
        let halo_radius = pulse.mul(4.0).add(5.0);
        p = p
            .begin_path()
            .arc(last_x, last_y, &halo_radius, 0.0, std::f32::consts::TAU)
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
    history: impl Fn() -> ResourceHistory + Copy + 'static,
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
        let values: Vec<f32> = data
            .samples()
            .iter()
            .filter_map(|s| match kind {
                SparkKind::Cpu => s.cpu_pct,
                SparkKind::Memory => s.mem_pct,
                SparkKind::Thermal => s
                    .thermal_c
                    .map(|t| ((t - 20.0) / 65.0 * 100.0).clamp(0.0, 100.0)),
            })
            .collect();
        draw_sparkline(&values, w, height, color(tone()))
    })
    .w_full()
    .h(px(height))
    .on_layout(move |frame: &Bounds<Points>| width.set(frame.size.width.0))
}

fn draw_sparkline(values: &[f32], width: f32, height: f32, tone: Hsla) -> Painter {
    if values.len() < 2 || width <= 2.0 || height <= 2.0 {
        return Painter::new();
    }
    let top = 3.0;
    let bottom = height - 3.0;
    let plot_h = (bottom - top).max(2.0);
    let x_at = |i: usize| i as f32 / (values.len() - 1) as f32 * width;
    let y_at = |v: f32| top + plot_h * (1.0 - v.clamp(0.0, 100.0) / 100.0);
    let gradient = CanvasGradient::linear(point(px(0.0), px(top)), point(px(0.0), px(bottom)))
        .add_color_stop(Percentage(0.0), tone.opacity(0.24))
        .add_color_stop(Percentage(1.0), tone.opacity(0.0));
    let mut p = Painter::new()
        .begin_path()
        .move_to(x_at(0), y_at(values[0]));
    for (i, value) in values.iter().enumerate().skip(1) {
        p = p.line_to(x_at(i), y_at(*value));
    }
    p = p
        .line_to(x_at(values.len() - 1), bottom)
        .line_to(x_at(0), bottom)
        .close_path()
        .fill_style(gradient)
        .fill()
        .begin_path()
        .move_to(x_at(0), y_at(values[0]));
    for (i, value) in values.iter().enumerate().skip(1) {
        p = p.line_to(x_at(i), y_at(*value));
    }
    let (lx, ly) = (x_at(values.len() - 1), y_at(*values.last().unwrap_or(&0.0)));
    p = p
        .line_width(1.8)
        .line_join(LineJoin::Round)
        .line_cap(LineCap::Round)
        .stroke_color(tone)
        .stroke()
        .begin_path()
        .arc(lx, ly, 2.2, 0.0, std::f32::consts::TAU)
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
    .on_layout(move |frame: &Bounds<Points>| width.set(frame.size.width.0))
}
