//! Preferencias de la app: tema claro/oscuro persistido y detección de
//! modo escritorio (horizontal + manipulado con mouse).
//!
//! El tema se guarda en `nsh/storage` (clave `arpia.appearance`). El modo
//! escritorio no se persiste: es una condición viva — ventana horizontal y
//! último puntero de tipo mouse (NSH reporta `PointerType` en los eventos
//! de ratón). Un toque en pantalla devuelve el modo táctil.

use arpia_engine::services::clock::unix_ms;
use nsh_core::prelude::*;
use nsh_core::storage::Storage;

const APPEARANCE_KEY: &str = "arpia.appearance";
/// Un toque deja de ser "mouse" si no hubo movimiento de ratón reciente.
/// Un clic normal llega pegado a su `mouse_enter`/`mouse_move`.
const MOUSE_IDLE_MS: u64 = 700;

/// Señales de preferencias compartidas por la raíz (para el seguimiento de
/// puntero) y el panel (switch, layout). Es `Copy` como `AppStore`.
#[derive(Clone, Copy)]
pub struct Prefs {
    /// `None` = seguir al sistema; `Some(true)` = oscuro; `Some(false)` =
    /// claro. El switch escribe una elección explícita.
    dark_choice: Signal<Option<bool>>,
    pointer_is_mouse: Signal<bool>,
    last_mouse_ms: Signal<u64>,
}

impl Prefs {
    /// Lee la preferencia guardada y aplica el esquema si existe.
    pub fn new() -> Self {
        let dark_choice = match Storage::get_item(APPEARANCE_KEY).as_deref() {
            Some("dark") => Some(true),
            Some("light") => Some(false),
            _ => None,
        };
        if let Some(dark) = dark_choice {
            apply_appearance(dark);
        }
        Self {
            dark_choice: signal(dark_choice),
            pointer_is_mouse: signal(false),
            last_mouse_ms: signal(0),
        }
    }

    /// Tema oscuro efectivo (elección explícita o el del sistema).
    pub fn is_dark(self) -> bool {
        self.dark_choice.get().unwrap_or_else(dark)
    }

    /// Fija oscuro (`true`) o claro (`false`) y lo persiste.
    pub fn set_dark(self, dark: bool) {
        self.dark_choice.set(Some(dark));
        apply_appearance(dark);
        let _ = Storage::set_item(APPEARANCE_KEY, if dark { "dark" } else { "light" });
    }

    /// Modo escritorio: ventana horizontal y último puntero mouse.
    pub fn desktop_mode(self) -> bool {
        let size = window();
        size.width.0 > size.height.0 && self.pointer_is_mouse.get()
    }

    /// Registra el puntero de un evento de ratón/pen.
    pub fn note_pointer(self, pointer: PointerType) {
        if pointer == PointerType::Mouse {
            self.last_mouse_ms.set(unix_ms());
            if !self.pointer_is_mouse.get_untracked() {
                self.pointer_is_mouse.set(true);
            }
        } else if self.pointer_is_mouse.get_untracked() {
            self.pointer_is_mouse.set(false);
        }
    }

    /// Un press sin mouse reciente es un dedo o lápiz: vuelve a táctil.
    pub fn note_press(self) {
        let last = self.last_mouse_ms.get_untracked();
        let stale = last == 0 || unix_ms().saturating_sub(last) > MOUSE_IDLE_MS;
        if stale && self.pointer_is_mouse.get_untracked() {
            self.pointer_is_mouse.set(false);
        }
    }
}

fn apply_appearance(dark: bool) {
    set_color_scheme(if dark {
        Appearance::Dark
    } else {
        Appearance::Light
    });
}
