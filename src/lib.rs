//! The app's Rust UI: its root component, which `nsh run`, `nsh package`
//! and `cargo run` mount.
//!
//! Fase 1 (PLAN.md §10 P1.2): the screen is WelcomeView + MainPanel —
//! navigation between them is the [`Screen`] signal inside one window
//! (user decision 2026-12-20; a `NavStack` with system back stays as an
//! evolution). The panel holds the rail (Terminal — the P1-T component
//! unchanged —, Processes and Diagnostics) and the environment strip. App state is
//! the [`store::AppStore`] (PLAN.md P1.1.1): background threads publish
//! [`bridge::BridgeEvent`]s on a bounded channel ([`bridge`], P1.1.2) and
//! an engine-thread drainer coalesces them into the store's signals. The
//! engine returns values; only the drainer writes signals, and nothing
//! heavy runs on the engine thread.

use std::sync::Arc;

use nsh_base::theme;
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;

mod diagnostics;
mod panel;
mod prefs;
mod processes;
mod resources;
mod spike;
pub mod terminal;
/// The app's UI layer (PLAN.md P1.0.2): the only controls feature code
/// imports — look and feedback from `theme.json` tokens, behavior from
/// `nsh/base` (DESIGN.md §5).
pub mod ui;
mod welcome;

/// The app's state and the engine→UI bridge (PLAN.md P1.1).
pub mod bridge;
pub mod store;

/// La pantalla visible: la navegación bienvenida ↔ panel es una señal
/// dentro de una sola ventana (decisión del usuario 2026-12-20; PLAN.md
/// P1.2.1 — `NavStack` con back del sistema queda como evolución).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// La landing: identidad + estado del entorno + Iniciar.
    Welcome,
    /// El panel: rail (Terminal, Procesos, Diagnóstico, Recursos) + tira
    /// de estado.
    Panel,
}

/// The app's UI set (`nsh.json` `"rust"`): what a TSX entry may import from
/// `arpia/native` (`README.md`, "Adding a TSX entry").
#[native_module("arpia/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

/// The application's root component: the first window's content on the
/// desktops, the app's screen off them. Provides the [`store::AppStore`]
/// context and starts the bridge for this engine (PLAN.md P1.1).
#[component]
pub fn App() -> impl IntoElement {
    // The terminal hub over the native PTY port: a real shell on desktops,
    // and the guest bash through uProot on Android (PLAN.md P1-T.5).
    let hub = terminal::Hub::new(Arc::new(arpia_engine::infra::pty::NativePtyPort));

    // The app's state (P1.1.1): a `Copy` struct of signals — features read
    // them in bindings, the bridge is the only writer. provide_context
    // reaches every component this root makes; bodies read it with
    // use_context.
    let store = store::AppStore::new();
    provide_context(store);
    // Tema persistido + modo escritorio (horizontal + mouse): la raíz
    // escucha el puntero y el panel lee las señales.
    let prefs = prefs::Prefs::new();
    provide_context(prefs);
    // The bridge for this engine (P1.1.2): bounded channel + the
    // engine-thread drainer owned by this component — closing the app
    // closes the drainer.
    bridge::start(&store);

    // Boot run (P1-T.9): the environment prepares itself at launch — an
    // idempotent check when ready (a few file stats, no network), the full
    // bootstrap on a fresh install. `Once` keeps it to one run per process;
    // the button shares the in-flight gate in `spike`.
    static BOOT_PREPARE: std::sync::Once = std::sync::Once::new();
    BOOT_PREPARE.call_once(|| {
        spike::spawn_prepare();
    });

    // La navegación bienvenida ↔ panel (P1.2.1): la señal vive en la
    // raíz — un solo dueño — y las dos vistas la reciben como argumento.
    let screen = signal(Screen::Welcome);
    let content = move || {
        // Un clone del hub por montaje: el closure interior de `when` se
        // lo lleva por valor y `content` debe seguir siendo `Fn`.
        let hub = hub.clone();
        view()
            .flex_1()
            .bg(move || theme().background)
            .text_color(move || theme().foreground)
            .on_mouse_enter(move |ev: &MouseEvent| prefs.note_pointer(ev.pointer_type))
            .on_mouse_move(move |ev: &MouseEvent| prefs.note_pointer(ev.pointer_type))
            .on_press_down(move |_: &PressEvent| prefs.note_press())
            .child(
                view().flex_1().p_safe_area().child(
                    when(
                        move || screen.get() == Screen::Panel,
                        move || panel::main_panel(hub.clone(), store),
                    )
                    .otherwise(move || welcome::welcome_view(screen, store)),
                ),
            )
    };
    // One declaration everywhere: off the desktops `window()` shows its
    // content in the app's one surface.
    app_window().id("main").content(content)
}
