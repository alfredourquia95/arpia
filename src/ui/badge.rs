//! `badge` — la píldora de estado de Arpía (PLAN.md P1.0.2). El tono sale
//! de tokens y **siempre va con label de texto**: el estado nunca se
//! comunica solo con color (DESIGN.md §5). Es el único `rounded_full` de
//! la app, un pill intencional (DESIGN.md §5 "Radios").

use nsh_base::theme;
use nsh_core::prelude::*;

/// Los tonos del badge. Los tokens `success`/`warning`/`destructive` son
/// del theme de Arpía (`theme.json`); `muted` y `info` (primary) son
/// estados neutros/informativos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    /// Todo bien, confirmado.
    Success,
    /// Atención, preparando, transitorio.
    Warning,
    /// Error, fallo.
    Destructive,
    /// Informativo neutro.
    Muted,
    /// Información de la marca (primary).
    Info,
}

impl BadgeTone {
    /// El fondo del tono. `success`/`warning` no son campos del Theme
    /// (shadcn no los trae): son tokens del theme.json leídos por nombre —
    /// existen y fueron validados en P1.0.1; el fallback neutro nunca
    /// debería hacer falta.
    fn background(&self) -> AdaptiveColor {
        match self {
            BadgeTone::Success => theme().color("success").unwrap_or(theme().muted),
            BadgeTone::Warning => theme().color("warning").unwrap_or(theme().muted),
            BadgeTone::Destructive => theme().destructive,
            BadgeTone::Muted => theme().muted,
            BadgeTone::Info => theme().primary,
        }
    }

    /// El texto del badge: sobre los tonos llenos, `background` es
    /// casi-blanco en el tono claro y casi-negro en el oscuro — AA en
    /// ambas apariencias (DESIGN.md §5 "Color").
    fn foreground(&self) -> AdaptiveColor {
        match self {
            BadgeTone::Muted => theme().muted_foreground,
            BadgeTone::Info => theme().primary_foreground,
            BadgeTone::Success | BadgeTone::Warning | BadgeTone::Destructive => theme().background,
        }
    }
}

/// El badge con `label` dentro: pill del tono, texto de 12 pt (el mínimo
/// de lectura — DESIGN.md §5).
pub fn badge(tone: BadgeTone, label: impl Into<SharedString>) -> impl IntoElement {
    let label: SharedString = label.into();
    view()
        .bg(move || tone.background())
        .rounded_full()
        .px_2()
        .py_1()
        .child(
            text(label)
                .text_size(px(12.0))
                .text_color(move || tone.foreground()),
        )
}
