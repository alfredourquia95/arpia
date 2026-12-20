//! The app's Rust UI: its root component, which `nsh run`, `nsh package`
//! and `cargo run` mount.
//!
//! Fase 1 (PLAN.md §10 P1-T): the screen is the multisession terminal — an
//! independent visual component ([`terminal::terminal_panel`]) driven by
//! `arpia-engine`'s `TerminalService`. A slim top bar keeps the environment
//! actions (Ubuntu + nsh bootstrap, container probe) reachable for device
//! work; both run on background threads and an engine-thread drainer polls
//! the versioned [`spike::SpikeLog`] — the producer/drainer shape qrush-ide's
//! bridge proves on NSH 0.9. Nothing heavy ever runs on the engine thread.

use std::sync::Arc;
use std::time::Duration;

use nsh_base::{button, theme};
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;

mod spike;
pub mod terminal;
/// The app's UI layer (PLAN.md P1.0.2): the only controls feature code
/// imports — look and feedback from `theme.json` tokens, behavior from
/// `nsh/base` (DESIGN.md §5).
pub mod ui;

/// The app's UI set (`nsh.json` `"rust"`): what a TSX entry may import from
/// `arpia/native` (`README.md`, "Adding a TSX entry").
#[native_module("arpia/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

/// The application's root component: the first window's content on the
/// desktops, the app's screen off them.
#[component]
pub fn App() -> impl IntoElement {
    // The terminal hub over the native PTY port: a real shell on desktops,
    // and the guest bash through uProot on Android (PLAN.md P1-T.5).
    let hub = terminal::Hub::new(Arc::new(arpia_engine::infra::pty::NativePtyPort));

    let log = Arc::new(spike::SpikeLog::default());
    let status = signal(SharedString::from("Comprobando el entorno…"));
    let version = signal(0_u64);

    // Engine-thread drainer: 150 ms poll, and only a version bump costs a
    // signal write. Producers (the two buttons) never touch UI state.
    {
        let log = log.clone();
        set_interval(Duration::from_millis(150), move || {
            let (current, fresh) = log.poll();
            if current == version.get() {
                return;
            }
            version.set(current);
            if let Some(last) = fresh.last() {
                status.set(SharedString::from(last.clone()));
            }
        });
    }

    // Boot run (P1-T.9): the environment prepares itself at launch — an
    // idempotent check when ready (a few file stats, no network), the full
    // bootstrap on a fresh install. `Once` keeps it to one run per process;
    // the button shares the in-flight gate in `spike`.
    static BOOT_PREPARE: std::sync::Once = std::sync::Once::new();
    BOOT_PREPARE.call_once(|| {
        spike::spawn_prepare(&log);
    });

    let prepare_log = log.clone();
    let probe_log = log.clone();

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
                                        .on_press({
                                            let log = prepare_log.clone();
                                            move || {
                                                spike::spawn_prepare(&log);
                                            }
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
                                        .on_press({
                                            let log = probe_log.clone();
                                            move || {
                                                let log = log.clone();
                                                std::thread::spawn(move || spike::probe(&log));
                                            }
                                        })
                                        .child(
                                            text("Probar contenedor")
                                                .text_size(px(12.0))
                                                .text_color(move || theme().primary_foreground),
                                        ),
                                )
                                .child(
                                    text(move || status.get())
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
