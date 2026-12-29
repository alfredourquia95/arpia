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
    /// Wi-Fi conectado (card de red).
    Wifi,
    /// Sin red (card de red, modo offline).
    WifiOff,
    /// Datos móviles (card de red).
    Signal,
    /// Otra red / red sin clasificar (card de red).
    Globe,
    /// Temperatura (card térmica).
    Thermometer,
    /// Batería (info del dispositivo).
    Battery,
    /// Fila de proceso expandida (chevron abajo).
    ChevronDown,
    /// Fila de proceso colapsada (chevron derecha).
    ChevronRight,
    /// Copiar diagnóstico JSON.
    Copy,
    /// Explicación de una card (popover).
    Info,
    /// Sonda / medición de red.
    Gauge,
    /// Identidad del dispositivo.
    Smartphone,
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
            IconName::Wifi => {
                r#"<path d="M12 20h.01"/><path d="M2 8.82a15 15 0 0 1 20 0"/><path d="M5 12.859a10 10 0 0 1 14 0"/><path d="M8.5 16.429a5 5 0 0 1 7 0"/>"#
            }
            IconName::WifiOff => {
                r#"<path d="M12 20h.01"/><path d="M8.5 16.429a5 5 0 0 1 7 0"/><path d="M5 12.859a10 10 0 0 1 5.17-2.69"/><path d="M19 12.859a10 10 0 0 0-2.007-1.523"/><path d="M2 8.82a15 15 0 0 1 4.177-2.643"/><path d="M22 8.82a15 15 0 0 0-11.288-3.764"/><path d="m2 2 20 20"/>"#
            }
            IconName::Signal => {
                r#"<path d="M2 20h.01"/><path d="M7 20v-4"/><path d="M12 20v-8"/><path d="M17 20V8"/><path d="M22 4v16"/>"#
            }
            IconName::Globe => {
                r#"<circle cx="12" cy="12" r="10"/><path d="M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20"/><path d="M2 12h20"/>"#
            }
            IconName::Thermometer => r#"<path d="M14 4v10.54a4 4 0 1 1-4 0V4a2 2 0 0 1 4 0Z"/>"#,
            IconName::Battery => {
                r#"<rect width="16" height="10" x="2" y="7" rx="2" ry="2"/><line x1="22" x2="22" y1="11" y2="13"/>"#
            }
            IconName::ChevronDown => r#"<path d="m6 9 6 6 6-6"/>"#,
            IconName::ChevronRight => r#"<path d="m9 18 6-6-6-6"/>"#,
            IconName::Copy => {
                r#"<rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>"#
            }
            IconName::Info => {
                r#"<circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/>"#
            }
            IconName::Gauge => r#"<path d="m12 14 4-4"/><path d="M3.34 19a10 10 0 1 1 17.32 0"/>"#,
            IconName::Smartphone => {
                r#"<rect width="14" height="20" x="5" y="2" rx="2" ry="2"/><path d="M12 18h.01"/>"#
            }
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
