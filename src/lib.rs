//! The app's Rust UI: its root component, which `nsh run`, `nsh package`
//! and `cargo run` mount.
//!
//! Fase 1 (PLAN.md §10 P1-T): the screen is the multisession terminal — an
//! independent visual component ([`terminal::terminal_panel`]) driven by
//! `arpia-engine`'s `TerminalService`. A slim top bar keeps the environment
//! actions (Ubuntu + nsh bootstrap, container probe) reachable for device
//! work; both run on background threads. App state is the [`store::AppStore`]
//! (PLAN.md P1.1.1): background threads publish [`bridge::BridgeEvent`]s on
//! a bounded channel ([`bridge`], P1.1.2) and an engine-thread drainer
//! coalesces them into the store's signals. The engine returns values; only
//! the drainer writes signals, and nothing heavy runs on the engine thread.

use std::sync::Arc;

use nsh_base::{button, theme};
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;

mod spike;
pub mod terminal;
/// The app's UI layer (PLAN.md P1.0.2): the only controls feature code
/// imports — look and feedback from `theme.json` tokens, behavior from
/// `nsh/base` (DESIGN.md §5).
pub mod ui;

/// The app's state and the engine→UI bridge (PLAN.md P1.1).
pub mod bridge;
pub mod store;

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
    // use_context (P1.2's welcome + panel).
    let store = store::AppStore::new();
    provide_context(store);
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

    let content = move || {
        view()
            .flex_1()
            .bg(move || theme().background)
            .text_color(move || theme().foreground)
            .child(
                view().flex_1().p_safe_area().child(
                    view()
                        .flex_1()
                        .flex_col()
                        // Slim environment bar: the two spike actions stay
                        // reachable for device work; the terminal is the
                        // screen (P1-T).
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .p_2()
                                .bg(move || theme().card)
                                .child(
                                    button()
                                        .accessibility_label("Preparar entorno (Ubuntu + nsh)")
                                        .h(px(30.0))
                                        .px_2()
                                        .rounded_md()
                                        .bg(move || theme().primary)
                                        .on_press(move || {
                                            spike::spawn_prepare();
                                        })
                                        .child(
                                            text("Preparar entorno")
                                                .text_size(px(12.0))
                                                .text_color(move || theme().primary_foreground),
                                        ),
                                )
                                .child(
                                    button()
                                        .accessibility_label("Probar contenedor (glibc + nsh init)")
                                        .h(px(30.0))
                                        .px_2()
                                        .rounded_md()
                                        .bg(move || theme().primary)
                                        .on_press(move || {
                                            spike::spawn_probe();
                                        })
                                        .child(
                                            text("Probar contenedor")
                                                .text_size(px(12.0))
                                                .text_color(move || theme().primary_foreground),
                                        ),
                                )
                                .child(
                                    text(move || store.status().get())
                                        .text_size(px(12.0))
                                        .text_color(move || theme().foreground),
                                ),
                        )
                        .child(view().flex_1().child(terminal::terminal_panel(hub.clone()))),
                ),
            )
    };
    // One declaration everywhere: off the desktops `window()` shows its
    // content in the app's one surface.
    app_window().id("main").content(content)
}
