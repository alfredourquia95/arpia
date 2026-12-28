//! `button` — el único Button de la app (DESIGN.md §5): un press feedback
//! (escala 0.97 con asentado suave; el tamaño `Row` profundiza el fondo en
//! vez de escalar), un focus ring y un disabled en toda la app.
//!
//! Envuelve el Button de `nsh_base` ("a press target with no look of its
//! own"): el comportamiento —presses, `disabled`, `selected`, `busy`,
//! roles y labels de accesibilidad— es de la base; el look y las capas de
//! feedback (DESIGN.md §2) viven aquí, enteros desde tokens de
//! `theme.json`. Los estados reactivos (`disabled`, `selected`, `busy`,
//! `hit_slop`) se encadenan sobre el [`ButtonElement`] resultado, ligados
//! a señales.

use nsh_base::{ButtonElement, button as base_button, theme};
use nsh_core::prelude::*;

use crate::ui::icon::{IconName, icon};
use crate::ui::motion_ms;

/// Las cuatro variantes del Button de Arpía. Los colores salen de tokens
/// (nunca de llamadas — DESIGN.md §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonVariant {
    /// La acción primaria de la superficie (el "Iniciar" de la
    /// bienvenida); una por superficie (DESIGN.md §5).
    #[default]
    Primary,
    /// Una acción secundaria junto a la primaria.
    Secondary,
    /// Una acción peligrosa (borrar, detener): escasa.
    Destructive,
    /// Una acción tranquila: sin relleno, lavado en hover (items del
    /// rail, tiras de herramientas).
    Ghost,
}

/// Los tamaños del Button. `Sm`/`Md`/`Lg` son botones; `Row` es la fila
/// ancha de rail y listas: objetivo de 48 pt, ancho completo, y en el
/// press profundiza el fondo en vez de escalar (DESIGN.md §1 "Escalas",
/// §4 fila 1). `Tab` es el item de la barra inferior adaptativa: icono
/// sobre label, 56 pt de alto y ancho completo — su press también
/// profundiza el fondo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonSize {
    Sm,
    #[default]
    Md,
    Lg,
    Row,
    Tab,
}

impl ButtonSize {
    /// La altura dibujada en pt.
    fn height(&self) -> f32 {
        match self {
            ButtonSize::Sm => 36.0,
            ButtonSize::Md => 44.0,
            ButtonSize::Lg => 52.0,
            // El objetivo de touch mínimo de la app (DESIGN.md §5 "Touch").
            ButtonSize::Row => 48.0,
            // Icono + label apilados con aire: objetivo de barra inferior.
            ButtonSize::Tab => 56.0,
        }
    }

    /// El tamaño del label en pt (nada bajo 12 — DESIGN.md §5).
    fn text_size(&self) -> f32 {
        match self {
            ButtonSize::Sm | ButtonSize::Tab => 12.0,
            ButtonSize::Md | ButtonSize::Row => 14.0,
            ButtonSize::Lg => 16.0,
        }
    }

    /// El tamaño del icono en pt.
    fn icon_size(&self) -> f32 {
        match self {
            ButtonSize::Sm => 14.0,
            ButtonSize::Md => 16.0,
            ButtonSize::Lg | ButtonSize::Row | ButtonSize::Tab => 18.0,
        }
    }
}

/// El fondo de la variante. `Ghost` no llama a esto: no tiene relleno
/// (el Button de la base "no look of its own" ya es transparente).
fn variant_background(variant: ButtonVariant) -> AdaptiveColor {
    match variant {
        ButtonVariant::Primary => theme().primary,
        ButtonVariant::Secondary => theme().secondary,
        ButtonVariant::Destructive => theme().destructive,
        ButtonVariant::Ghost => theme().background,
    }
}

/// El color del texto (y del icono, por herencia de `currentColor`).
fn variant_foreground(variant: ButtonVariant) -> AdaptiveColor {
    match variant {
        ButtonVariant::Primary => theme().primary_foreground,
        ButtonVariant::Secondary => theme().secondary_foreground,
        // No hay token destructive-foreground: `background` es
        // casi-blanco sobre el rojo claro y casi-negro sobre el rojo
        // oscuro — AA en ambas apariencias (DESIGN.md §5 "Color").
        ButtonVariant::Destructive => theme().background,
        ButtonVariant::Ghost => theme().foreground,
    }
}

/// El lavado del hover: translúcido, no crece el control ni mueve vecinos
/// (DESIGN.md §2). Filas y ghosts lavan con `accent`, la superficie sutil.
fn hover_wash(variant: ButtonVariant, size: ButtonSize) -> AdaptiveColor {
    match (variant, size) {
        (_, ButtonSize::Row | ButtonSize::Tab) | (ButtonVariant::Ghost, _) => {
            theme().accent.opacity(0.6)
        }
        (ButtonVariant::Primary, _) => theme().primary.opacity(0.88),
        (ButtonVariant::Secondary, _) => theme().secondary.opacity(0.88),
        (ButtonVariant::Destructive, _) => theme().destructive.opacity(0.88),
    }
}

/// El press de filas y ghosts: el fondo se profundiza (accent a su valor
/// completo sobre el lavado 0.6 del hover) en vez de escalar.
fn pressed_background() -> AdaptiveColor {
    theme().accent
}

/// Construye el Button de Arpía: [`button`](self::button) con
/// variante/tamaño/label, icono y press opcionales, y
/// [`ButtonBuilder::build`]. El resultado es el elemento Button de
/// `nsh_base`: encima se encadenan los estados reactivos
/// (`.disabled(...)`, `.selected(...)`, `.busy(...)`, `.hit_slop(...)`).
#[derive(Clone)]
pub struct ButtonBuilder {
    variant: ButtonVariant,
    size: ButtonSize,
    label: SharedString,
    icon: Option<IconName>,
    on_press: Option<std::rc::Rc<dyn Fn()>>,
    accessibility_label: Option<SharedString>,
}

impl std::fmt::Debug for ButtonBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ButtonBuilder")
            .field("variant", &self.variant)
            .field("size", &self.size)
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

/// El Button de Arpía: `button(ButtonVariant::Primary, ButtonSize::Lg,
/// "Iniciar")`. El label es obligatorio; el press y el icono llegan con
/// [`ButtonBuilder::on_press`] / [`ButtonBuilder::icon`].
pub fn button(
    variant: ButtonVariant,
    size: ButtonSize,
    label: impl Into<SharedString>,
) -> ButtonBuilder {
    ButtonBuilder {
        variant,
        size,
        label: label.into(),
        icon: None,
        on_press: None,
        accessibility_label: None,
    }
}

impl ButtonBuilder {
    /// Un icono de la familia antes del label ( [`crate::ui::icon`]).
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Lo que hace el press.
    pub fn on_press(mut self, on_press: impl Fn() + 'static) -> Self {
        self.on_press = Some(std::rc::Rc::new(on_press));
        self
    }

    /// Lo que dicen los lectores de pantalla cuando el label no basta
    /// (un botón solo-icono lo necesita — DESIGN.md §5).
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// El elemento Button de `nsh_base` con el look y las capas de
    /// feedback de Arpía puestos.
    pub fn build(self) -> ButtonElement {
        let ButtonBuilder {
            variant,
            size,
            label,
            icon: icon_name,
            on_press,
            accessibility_label,
        } = self;

        let mut b = base_button()
            // El look de la variante: tokens nada más.
            .text_color(move || variant_foreground(variant))
            // Un solo radio para la app, del theme (DESIGN.md §5 "Radios").
            .rounded(move || theme().radius)
            // Transiciones: el transform del press y los colores de los
            // lavados comparten la única duración del elemento —
            // `motion-fast`, la crítica para el spec es la del press; el
            // lavado acompañando 30 ms más largo es imperceptible.
            .transition_all()
            .duration(motion_ms("motion-fast", 150.0))
            // El asentado suave del press (DESIGN.md §1 "Easings").
            .ease_bezier(0.22, 1.0, 0.36, 1.0)
            // El lavado entra en hover —solo el host de desarrollo
            // desktop: el touch no tiene hover y no debe quedar pegado
            // tras un tap (DESIGN.md §2).
            .hover(move |s| s.bg(hover_wash(variant, size)))
            // Un solo focus ring para la app, fuera del clip (DESIGN.md
            // §5 "Otros estados").
            .focus_visible(|s| {
                s.outline(px(2.0))
                    .outline_color(move || theme().ring)
                    .outline_offset(px(2.0))
            })
            // Un solo disabled para la app: atenuado; la base rechaza los
            // presses (DESIGN.md §2: sin hover ni press).
            .disabled_style(|s| s.opacity(0.5))
            // El contenido centrado.
            .justify_center();

        if variant != ButtonVariant::Ghost {
            b = b.bg(move || variant_background(variant));
        }

        // La geometría del tamaño.
        b = b.h(px(size.height()));
        b = match size {
            ButtonSize::Sm => b.px_2(),
            ButtonSize::Md | ButtonSize::Row => b.px_3(),
            ButtonSize::Lg => b.px_4(),
            ButtonSize::Tab => b.px_1(),
        };
        if matches!(size, ButtonSize::Row | ButtonSize::Tab) {
            b = b.w_full();
        }

        // El press (DESIGN.md §2): filas y ghosts profundizan el fondo;
        // los botones rellenos escalan a 0.97. Con reduced motion el
        // escala salta omitido —un atenuado dice el press igual
        // (DESIGN.md §1: todo estado comprensible con el motion apagado).
        b = if matches!(size, ButtonSize::Row | ButtonSize::Tab) || variant == ButtonVariant::Ghost
        {
            b.active(move |s| s.bg(pressed_background()))
        } else if reduce_motion() {
            b.active(|s| s.opacity(0.85))
        } else {
            b.active(|s| s.scale(0.97))
        };

        // El press handler.
        b = b.on_press(move || {
            if let Some(on_press) = &on_press {
                on_press();
            }
        });

        if let Some(accessibility_label) = accessibility_label {
            b = b.accessibility_label(accessibility_label);
        }

        // El contenido: icono + label en fila, o apilados en un `Tab` (el
        // icono hereda el text_color del botón por su `currentColor`).
        let mut content = if size == ButtonSize::Tab {
            view().flex_col().items_center().justify_center().gap_1()
        } else {
            view().flex_row().items_center().gap_2()
        };
        if let Some(icon_name) = icon_name {
            content = content.child(icon(icon_name, size.icon_size()));
        }
        content = content.child(text(label).text_size(px(size.text_size())));
        b.child(content)
    }
}
