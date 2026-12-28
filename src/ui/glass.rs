//! `glass` — la superficie glassmorphism del Panel de recursos (Fase A)
//! y la paleta de series para sus medidores/gráficas.
//!
//! El glassmorphism se dibuja **solo con tokens** de `theme.json`
//! (`glass`, `glass-sub`, `glass-border`, `glass-highlight`): un degradado
//! diagonal translúcido + borde hairline + un reflejo superior de 1 px.
//! Nada de blur ni `BackdropMaterial` (es iOS-only; ver MAPA.md §5): el
//! efecto se obtiene con capas de color adaptativas que funcionan igual en
//! Android, escritorio y con reduced motion (sin motion: los degradados son
//! estáticos).
//!
//! `surface` es la variante plana (sin degradado glass) para el bloque de
//! procesos: mismo radio/borde, menos profundidad — la jerarquía queda
//! panel (background con lavado) > glass cards (resumen) > surface (tabla).

use nsh_base::theme;
use nsh_core::prelude::*;

/// El color de una serie `chart-1..chart-5` del theme (paleta fresca:
/// aqua, cielo, violeta, menta, coral). Si el theme no los trae, cae a
/// `primary` — nunca a un color hardcodeado.
pub fn chart_color(index: u8) -> AdaptiveColor {
    let name = match index {
        1 => "chart-1",
        2 => "chart-2",
        3 => "chart-3",
        4 => "chart-4",
        5 => "chart-5",
        _ => return theme().primary,
    };
    theme().color(name).unwrap_or(theme().primary)
}

/// El color de `glass`/`glass-sub` con opacidad (el theme los define
/// opacos; el vidrio los necesita translúcidos sobre el fondo del panel).
fn glass_token(name: &str, opacity: f32, fallback: AdaptiveColor) -> AdaptiveColor {
    theme().color(name).unwrap_or(fallback).opacity(opacity)
}

/// La hairline del vidrio: `glass-border` al 60 % (más suave que el
/// `border` normal para no competir con los datos).
fn glass_border() -> AdaptiveColor {
    glass_token("glass-border", 0.6, theme().border)
}

/// La card glass: degradado diagonal `glass` → `glass-sub` con alfas
/// (translúcido sobre el lavado de color del panel), borde hairline,
/// radio único de la app, padding y reflejo superior de 1 px. Estática:
/// no anima ni se eleva (DESIGN.md §2); el contenido sí es reactivo.
pub fn glass_card(children: impl IntoElement) -> impl IntoElement {
    view()
        .w_full()
        .flex_col()
        .rounded(move || theme().radius)
        .border(px(1.0))
        .border_color(glass_border)
        .bg_linear_to_br()
        .gradient_from(move || glass_token("glass", 0.92, theme().card))
        .gradient_via(move || glass_token("glass-sub", 0.78, theme().card))
        .gradient_to(move || glass_token("glass-sub", 0.62, theme().card))
        .overflow_hidden()
        .p_3()
        .gap_3()
        .child(specular_highlight())
        .child(children)
}

/// La barra superior del panel: un vidrio horizontal (glass → glass-sub)
/// con hairline inferior; el llamador añade su padding. Mantiene el mismo
/// lenguaje que [`glass_card`] sin competir con las cards de datos.
pub fn glass_bar(children: impl IntoElement) -> impl IntoElement {
    view()
        .w_full()
        .flex_col()
        .border_b_1()
        .border_color(glass_border)
        .bg_linear_to_r()
        .gradient_from(move || glass_token("glass", 0.78, theme().card))
        .gradient_to(move || glass_token("glass-sub", 0.5, theme().card))
        .child(children)
}

/// La superficie plana del bloque de procesos: `card` con un leve
/// degradado glass (menos profundo que `glass_card`) y borde `border`.
/// Sin padding: las filas de la tabla son full-bleed.
pub fn surface(children: impl IntoElement) -> impl IntoElement {
    view()
        .w_full()
        .flex_col()
        .rounded(move || theme().radius)
        .border(px(1.0))
        .border_color(glass_border)
        .bg_linear_to_br()
        .gradient_from(move || theme().card.opacity(0.82))
        .gradient_to(move || theme().card)
        .overflow_hidden()
        .child(children)
}

/// El reflejo superior de 1 px que da el filo de vidrio (de
/// `glass-highlight` 35 % a transparente). Decorativo: no se anuncia.
fn specular_highlight() -> impl IntoElement {
    view()
        .h(px(1.0))
        .w_full()
        .bg_linear_to_r()
        .gradient_from(move || glass_token("glass-highlight", 0.35, theme().foreground))
        .gradient_to(move || glass_token("glass-highlight", 0.0, theme().foreground))
        .accessibility_elements_hidden(true)
}
