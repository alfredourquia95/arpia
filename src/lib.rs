//! The app's Rust UI: its root component, which `nsh run`, `nsh package`
//! and `cargo run` mount.
//!
//! Fase 1 spike screen (PLAN.md §10 P1-U.4): two buttons drive the
//! environment bootstrap and the container probe through `arpia-engine`.
//! The work runs on background threads; an engine-thread drainer polls the
//! versioned [`spike::SpikeLog`] and projects it into signals — the
//! producer/drainer shape qrush-ide's bridge proves on NSH 0.9. Nothing
//! heavy ever runs on the engine thread.

use std::sync::Arc;
use std::time::Duration;

use nsh_base::{button, theme};
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;

mod spike;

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
    let log = Arc::new(spike::SpikeLog::default());
    let status = signal(SharedString::from("Listo para preparar el entorno"));
    let lines = signal(Vec::<SharedString>::new());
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
            lines.set(
                fresh
                    .iter()
                    .rev()
                    .take(60)
                    .rev()
                    .map(|line| SharedString::from(line.clone()))
                    .collect(),
            );
        });
    }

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
                        .gap_3()
                        .p_4()
                        .child(text("Arpía — entorno Linux").text_size(px(24.0)))
                        .child(
                            text(move || status.get())
                                .text_size(px(14.0))
                                .text_color(move || theme().foreground),
                        )
                        .child(
                            view().flex_col().gap_2().child(
                                button()
                                    .accessibility_label("Preparar entorno (Ubuntu + nsh)")
                                    .h(px(48.0))
                                    .px_3()
                                    .rounded_md()
                                    .bg(move || theme().primary)
                                    .on_press({
                                        let log = prepare_log.clone();
                                        move || {
                                            let log = log.clone();
                                            std::thread::spawn(move || spike::prepare(&log));
                                        }
                                    })
                                    .child(
                                        text("Preparar entorno")
                                            .text_size(px(16.0))
                                            .text_color(move || theme().primary_foreground),
                                    ),
                            ),
                        )
                        .child(
                            button()
                                .accessibility_label("Probar contenedor (glibc + nsh init)")
                                .h(px(48.0))
                                .px_3()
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
                                        .text_size(px(16.0))
                                        .text_color(move || theme().primary_foreground),
                                ),
                        )
                        .child(scroll().flex_1().child(dynamic(move || {
                            let current = lines.get();
                            view()
                                .flex_col()
                                .gap_1()
                                .children(current.iter().map(|line| {
                                    text(line.clone())
                                        .text_size(px(12.0))
                                        .text_color(move || theme().foreground)
                                        .into_element()
                                }))
                        }))),
                ),
            )
    };
    // One declaration everywhere: off the desktops `window()` shows its
    // content in the app's one surface.
    app_window().id("main").content(content)
}
