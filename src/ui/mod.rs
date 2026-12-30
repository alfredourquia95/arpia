//! La capa `ui` de Arpía (PLAN.md P1.0.2): los únicos controles que el
//! código de features importa (DESIGN.md §5). Reglas, de DESIGN.md:
//!
//! - **Nada de colores, radios, paddings ni fuentes en las llamadas**:
//!   todo sale de los tokens de `theme.json` (`theme()` y sus
//!   `color`/`number` para los tokens propios).
//! - **Cada control envuelve a su contraparte `nsh/base`**: el
//!   comportamiento (presses, caret, accesibilidad) es de la base; el
//!   look y las capas de feedback (§2) viven aquí.
//! - **Un solo `Button`** = un press feedback, un focus ring y un
//!   disabled en toda la app.
//! - **`reduceMotion()` se honra en toda la capa** (§1): sin escalas con
//!   el motion apagado; los estados siguen siendo comprensibles.
//! - **Iconos solo desde [`icon`]** (una familia, Lucide), coloreados por
//!   herencia de `text_color`; nunca caracteres de texto ni emoji (§5).

mod badge;
mod button;
mod card;
mod chart;
mod format;
mod glass;
mod icon;
mod info;
mod input;
mod meter;
mod status;
mod switch;

pub use badge::{BadgeTone, badge};
pub use button::{ButtonBuilder, ButtonSize, ButtonVariant, button};
pub use card::card;
pub use chart::{SparkKind, history_chart, sparkline, thermal_gauge};
pub use format::{format_bytes, format_kb};
pub use glass::{chart_color, glass_bar, glass_card, surface};
pub use icon::{IconName, icon};
pub use info::{info_popover, no_extra};
pub use input::{InputBuilder, input};
pub use meter::{meter_bar, progress_bar, ring_gauge, ring_gauge_sized};
pub use status::status_dot;
pub use switch::switch;

use nsh_base::theme;

/// Los milisegundos de un token de motion (`theme.json`,
/// `cssVars.theme`); cuando el theme no lo trae, el valor base de
/// DESIGN.md §1. Leerlo así (binding) mantiene el motion ligado al
/// theme.
pub(crate) fn motion_ms(token: &str, fallback: f32) -> f32 {
    theme().number(token).unwrap_or(fallback)
}
