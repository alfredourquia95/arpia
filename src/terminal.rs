//! The app's terminal: an independent visual component (PLAN.md P1-T.4).
//!
//! `terminal_panel` owns the presentation only — tab bar (one tab per
//! session + a new-session button) and the `Terminal` element for the
//! active session. All state lives in `arpia_engine::services::terminal::
//! TerminalService` behind the [`Hub`] handle: the panel writes keystrokes
//! in through `on_data`, size changes through `on_resize`, and a 60 ms
//! engine-thread drainer projects each session's versioned output buffer
//! into `TerminalApi::write_bytes` — the same producer/drainer shape as the
//! app's spike log, so nothing heavy ever runs on the engine thread.
//!
//! The hub is a plain argument, not a `Props` field: props must cross to
//! JS, and a service handle cannot. Colors come from the PTY stream itself
//! (the shell emits ANSI; the fake emits a colored banner), and every color
//! in the chrome is a theme token.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use arpia_core::ports::PtyPort;
use arpia_engine::services::terminal::{SessionId, SessionInfo, TerminalService};
use nsh_base::{Terminal, TerminalApi, TerminalEvent, button, terminal, theme};
use nsh_core::prelude::*;

/// Shared handle to the terminal hub. One hub can feed several panels; the
/// panel keeps it alive through clones of the `Arc`.
#[derive(Clone)]
pub struct Hub(Arc<TerminalService>);

impl Hub {
    /// Builds a hub over a PTY adapter (native on desktops, fake in tests).
    pub fn new(pty: Arc<dyn PtyPort>) -> Self {
        Self(Arc::new(TerminalService::new(pty)))
    }

    /// The service behind the handle.
    pub fn service(&self) -> &Arc<TerminalService> {
        &self.0
    }
}

/// The terminal screen: tabs on top, the active session's `Terminal` below.
pub fn terminal_panel(hub: Hub) -> impl IntoElement {
    let sessions = signal(Vec::<SessionInfo>::new());
    let active = signal(None::<SessionId>);
    let error = signal(SharedString::from(""));
    let term_ref = component_ref::<Terminal>();

    // First session on mount; an adapter without a PTY (Android, until
    // P1-T.5) reports through the error line instead of failing silently.
    {
        let hub = hub.clone();
        let active = active.clone();
        let error = error.clone();
        set_timeout(Duration::ZERO, move || {
            if let Err(e) = hub.service().spawn(None) {
                active.set(None);
                error.set(SharedString::from(format!("terminal no disponible: {e}")));
            }
        });
    }

    // Engine-thread drainer: 60 ms. The panel remembers which session the
    // emulator shows and the version already written into it; switching
    // sessions resets the emulator and replays the buffer, so every session
    // catches up on return.
    {
        let hub = hub.clone();
        let drain = Arc::new(Mutex::new(DrainState::default()));
        set_interval(Duration::from_millis(60), move || {
            let list = hub.service().sessions();
            if list != sessions.get_untracked() {
                sessions.set(list);
            }
            let Some(api) = term_ref.api::<TerminalApi>() else {
                return;
            };
            let Some(id) = active.get_untracked() else {
                return;
            };
            let mut state = drain.lock().expect("drain state");
            if state.last != Some(id) {
                api.reset();
                state.last = Some(id);
                state.consumed = 0;
            }
            let (version, bytes) = hub.service().poll(id, state.consumed);
            if !bytes.is_empty() {
                api.write_bytes(&bytes);
                state.consumed = version;
            }
        });
    }

    let error_text = error;

    view()
        .flex_1()
        .flex_col()
        .bg(move || theme().background)
        .child(
            view()
                .flex_col()
                .bg(move || theme().card)
                // The tab row scrolls sideways on narrow screens (a phone
                // or a tablet with many sessions) instead of crushing the
                // buttons; the error line sits below it, outside the scroll.
                .child(
                    scroll()
                        .horizontal()
                        .scrollbar(false)
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .px_2()
                                .py_1()
                                .children(
                                    sessions
                                        .get()
                                        .iter()
                                        .map(|session| {
                                            let is_active = active.get() == Some(session.id);
                                            let tab_active = active;
                                            let tab_id = session.id;
                                            button()
                                                .test_id(&format!("tab-{}", session.id.get()))
                                                .accessibility_label(format!("Sesión {}", session.name))
                                                .h(px(32.0))
                                                .px_2()
                                                .rounded_md()
                                                .bg(move || {
                                                    if is_active {
                                                        theme().primary
                                                    } else {
                                                        theme().muted
                                                    }
                                                })
                                                .on_press(move || tab_active.set(Some(tab_id)))
                                                .child(
                                                    text(session.name.clone())
                                                        .text_size(px(12.0))
                                                        .text_color(move || {
                                                            if is_active {
                                                                theme().primary_foreground
                                                            } else {
                                                                theme().foreground
                                                            }
                                                        }),
                                                )
                                                .into_element()
                                        })
                                        .collect::<Vec<_>>(),
                                )
                                .child({
                                    let hub_new = hub.clone();
                                    let active_new = active;
                                    let error_new = error;
                                    button()
                                        .test_id("new-session")
                                        .accessibility_label("Nueva sesión")
                                        .h(px(32.0))
                                        .px_2()
                                        .rounded_md()
                                        .bg(move || theme().muted)
                                        .on_press(move || match hub_new.service().spawn(None) {
                                            Ok(id) => {
                                                error_new.set(SharedString::from(""));
                                                active_new.set(Some(id));
                                            }
                                            Err(e) => error_new.set(SharedString::from(format!("{e}"))),
                                        })
                                        .child(
                                            text("Nueva sesión")
                                                .text_size(px(12.0))
                                                .text_color(move || theme().foreground),
                                        )
                                }),
                        ),
                )
                .child(
                    text(move || error_text.get())
                        .text_size(px(11.0))
                        .px_2()
                        .pb_1()
                        .text_color(move || theme().destructive),
                ),
        )
        .child(
            view()
                .flex_1()
                .p_1()
                .child(
                    terminal()
                        .font_family("monospace")
                        .component_ref(&term_ref)
                        .flex_1()
                        .accessibility_label("Terminal")
                        .on_data({
                            let hub = hub.clone();
                            let active = active;
                            move |data: &SharedString| {
                                if let Some(id) = active.get_untracked() {
                                    hub.service().write(id, data.as_bytes());
                                }
                            }
                        })
                        .on_resize({
                            let hub = hub.clone();
                            let active = active;
                            move |e: &TerminalEvent| {
                                if let TerminalEvent::Resize(cols, rows) = e {
                                    if let Some(id) = active.get_untracked() {
                                        hub.service().resize(id, *cols as u16, *rows as u16);
                                    }
                                }
                            }
                        }),
                ),
        )
}

/// What the drainer remembers between ticks: the session whose output the
/// emulator currently shows and the version already written into it.
#[derive(Default)]
struct DrainState {
    last: Option<SessionId>,
    consumed: u64,
}