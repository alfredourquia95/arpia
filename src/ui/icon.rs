//! `icon` — la familia de iconos de Arpía (PLAN.md P1.0.2): **Lucide**
//! (lucide.dev, v1.94.0, licencia ISC — ver abajo), un solo familia para
//! toda la app. Los trazos van con `stroke="currentColor"`: el icono toma
//! el color del `text_color` del elemento alrededor, así que se colorea
//! con tokens del theme (DESIGN.md §5). Nunca caracteres de texto ni emoji
//! como iconos (DESIGN.md §5).
//!
//! El markup va inline (no como asset): el `svg` de NSH lo dibuja desde el
//! primer frame (docs de `nsh_core::element::svg`).
//!
//! Lucide static v1.94.0 — ISC License:
//! Permission to use, copy, modify, and/or distribute this software for any
//! purpose with or without fee is hereby granted, provided that the above
//! copyright notice and this permission notice appear in all copies.

use nsh_core::element::{ImageSrc, Svg};
use nsh_core::prelude::*;

/// Los iconos de la app (Lucide v1.94.0). Familia corta: cada icono nuevo
/// tiene que corresponder a una necesidad real de una pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconName {
    /// Una shell/sesión: la sección Terminal del rail.
    Terminal,
    /// Procesos y máquina: la sección Procesos del rail.
    Cpu,
    /// Comenzar una acción ("Iniciar").
    Play,
    /// Estado de éxito.
    Check,
    /// Error o cierre.
    X,
    /// Preparar/reintentar (el bootstrap del entorno).
    RefreshCw,
    /// Ocupado/cargando (P1.2: el estado loading del Button).
    Loader,
    /// Advertencia o error con contenido.
    TriangleAlert,
    /// Monitor de recursos: la sección Recursos del rail.
    Activity,
}

impl IconName {
    /// Los trazos internos del icono (el markup de Lucide, sin el `<svg>`).
    fn body(&self) -> &'static str {
        match self {
            IconName::Terminal => r#"<path d="M12 19h8"/><path d="m4 17 6-6-6-6"/>"#,
            IconName::Cpu => {
                r#"<path d="M12 20v2"/><path d="M12 2v2"/><path d="M17 20v2"/><path d="M17 2v2"/><path d="M2 12h2"/><path d="M2 17h2"/><path d="M2 7h2"/><path d="M20 12h2"/><path d="M20 17h2"/><path d="M20 7h2"/><path d="M7 20v2"/><path d="M7 2v2"/><rect x="4" y="4" width="16" height="16" rx="2"/><rect x="8" y="8" width="8" height="8" rx="1"/>"#
            }
            IconName::Play => {
                r#"<path d="M5 5a2 2 0 0 1 3.008-1.728l11.997 6.998a2 2 0 0 1 .003 3.458l-12 7A2 2 0 0 1 5 19z"/>"#
            }
            IconName::Check => r#"<path d="M20 6 9 17l-5-5"/>"#,
            IconName::X => r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#,
            IconName::RefreshCw => {
                r#"<path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/><path d="M8 16H3v5"/>"#
            }
            IconName::Loader => {
                r#"<path d="M12 2v4"/><path d="m16.2 7.8 2.9-2.9"/><path d="M18 12h4"/><path d="m16.2 16.2 2.9 2.9"/><path d="M12 18v4"/><path d="m4.9 19.1 2.9-2.9"/><path d="M2 12h4"/><path d="m4.9 4.9 2.9 2.9"/>"#
            }
            IconName::TriangleAlert => {
                r#"<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><path d="M12 9v4"/><path d="M12 17h.01"/>"#
            }
            IconName::Activity => r#"<path d="M22 12h-4l-3 9L9 3l-3 9H2"/>"#,
        }
    }
}

/// El icono a `size` pt. El `<svg>`: `viewBox` 24×24 y tamaño en los
/// atributos `width`/`height` (el `svg` de NSH layouta por ellos — docs
/// de `nsh_core::element::svg`); `stroke="currentColor"` para heredar el
/// `text_color` del elemento alrededor (léelo de un token del theme).
pub fn icon(name: IconName, size: f32) -> Svg {
    let markup = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{body}</svg>"#,
        width = size,
        height = size,
        body = name.body(),
    );
    svg(ImageSrc::svg_markup(&markup))
}
