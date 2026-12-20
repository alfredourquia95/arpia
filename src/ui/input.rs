//! `input` — el único campo de texto de Arpía (PLAN.md P1.0.2). El
//! caret, la selección, el teclado y la corrección son de la base
//! (`nsh` Input); el look y los estados viven aquí desde tokens
//! (DESIGN.md §5): borde `input`, anillo de focus `ring`, estado de error
//! (`destructive`) y disabled.

use nsh_base::{Input, input as base_input, theme};
use nsh_core::prelude::*;

/// El callback del cambio de texto (la UI es monohilo, como NSH).
type OnChange = std::rc::Rc<dyn Fn(&str)>;

/// Construye el campo de texto de Arpía: [`input`](self::input) con su
/// placeholder, y [`InputBuilder::build`]. El valor lo guarda el propio
/// campo (no controlado); [`InputBuilder::on_change`] oye cada cambio.
#[derive(Clone)]
pub struct InputBuilder {
    placeholder: SharedString,
    on_change: Option<OnChange>,
    error: bool,
    disabled: bool,
}

impl std::fmt::Debug for InputBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InputBuilder")
            .field("placeholder", &self.placeholder)
            .field("error", &self.error)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

/// El campo de texto de Arpía con `placeholder` (visible mientras está
/// vacío).
pub fn input(placeholder: impl Into<SharedString>) -> InputBuilder {
    InputBuilder {
        placeholder: placeholder.into(),
        on_change: None,
        error: false,
        disabled: false,
    }
}

impl InputBuilder {
    /// El texto cambió (el texto nuevo).
    pub fn on_change(mut self, on_change: impl Fn(&str) + 'static) -> Self {
        self.on_change = Some(std::rc::Rc::new(on_change));
        self
    }

    /// Estado de error: el borde pasa a `destructive`. El mensaje de
    /// error lo escribe quien llama, con texto —nunca solo color
    /// (DESIGN.md §5 "Color").
    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    /// Sin edición ni presses; atenuado.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// El elemento Input de la base con el look y los estados de Arpía.
    pub fn build(self) -> Input {
        let InputBuilder {
            placeholder,
            on_change,
            error,
            disabled,
        } = self;

        base_input()
            .placeholder(placeholder.to_string())
            // placeholder, caret y selección conservan los colores por
            // defecto de la base (muted_foreground / texto / selección del
            // sistema): sus setters piden `Hsla` y no hay consulta pública
            // de la apariencia actual para resolver un token — pulir en
            // P1.2 si hace falta (TRABAJO.md).
            .bg(move || theme().background)
            .text_color(move || theme().foreground)
            .border(px(1.0))
            .border_color(move || {
                if error {
                    theme().destructive
                } else {
                    theme().input
                }
            })
            // Un solo radio para la app (DESIGN.md §5 "Radios").
            .rounded(move || theme().radius)
            // El objetivo de touch mínimo de la app (DESIGN.md §5).
            .h(px(44.0))
            .px_3()
            .text_size(px(14.0))
            // El mismo focus ring que el Button, por el mismo motivo.
            .focus_visible(|s| {
                s.outline(px(2.0))
                    .outline_color(move || theme().ring)
                    .outline_offset(px(2.0))
            })
            .disabled_style(|s| s.opacity(0.5))
            .disabled(disabled)
            .on_change(move |text: &str| {
                if let Some(on_change) = &on_change {
                    on_change(text);
                }
            })
    }
}
