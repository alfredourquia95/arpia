//! The diagnostics section (PLAN.md P1.3a): five checks over the Arpía
//! store and the guest-agent wiring (`arpia_engine::services::
//! diagnostics`), driven from a button — the in-app proof that the 1:1
//! plane (store + arpia-agent) works.
//!
//! Same producer/drainer shape as [`crate::processes`]: each run spawns
//! one background thread (`std::thread`, never tokio, nothing blocking
//! on the engine thread) that calls the blocking `run_checks` — worst
//! case ~75 s of protocol timeouts, typically <1 s — and publishes the
//! results into a shared state; an engine-thread
//! drainer (`set_interval`, 500 ms, solo con la sección visible y la app
//! activa) projects them into the panel's signals. A
//! run in flight is never cancelled and never duplicated: it finishes
//! on its own, and the `running` gate (plus the disabled button) drops
//! a second press.
//!
//! The store status line (`EnvService::store_status` — pure, cheap
//! filesystem reads the engine docs sanction for UI polling) sits above
//! the results as context for interpreting the `Fail` rows.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use arpia_engine::services::diagnostics::{CheckResult, CheckState, Diagnostics};
use arpia_engine::services::env::{EnvService, StoreStatus, work_dir};
use nsh_base::theme;
use nsh_core::platform::Lifecycle;
use nsh_core::prelude::*;

use crate::ui::{self, BadgeTone, ButtonSize, ButtonVariant, IconName};

/// El estado de la vista de diagnóstico: sin correr todavía, un run en
/// curso, o terminado con sus cinco resultados en orden.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum DiagRun {
    /// El usuario aún no pulsó «Ejecutar chequeos».
    #[default]
    Idle,
    /// Un run está en el hilo de fondo.
    Running,
    /// El run terminó: los cinco [`CheckResult`], en orden.
    Done(Vec<CheckResult>),
}

/// Estado compartido entre el hilo de fondo y el drainer (el patrón de
/// [`crate::processes`]): versión + último run terminado.
struct Shared {
    state: Mutex<SharedState>,
    /// Un run en curso no se duplica ni se cancela: termina solo.
    running: AtomicBool,
}

#[derive(Default)]
struct SharedState {
    /// Bump en cada run terminado; el drainer compara.
    version: u64,
    run: DiagRun,
}

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

/// Toma el estado compartido sin paniquear si un pánico previo envenenó el
/// mutex; `SharedState` son dos campos triviales y se recupera con su interior.
fn lock_state(state: &Mutex<SharedState>) -> MutexGuard<'_, SharedState> {
    state.lock().unwrap_or_else(|poisoned| {
        static LOGGED: AtomicBool = AtomicBool::new(false);
        if !LOGGED.swap(true, Ordering::Relaxed) {
            log::error!("diagnostics: estado envenenado por un pánico previo; recuperando");
        }
        poisoned.into_inner()
    })
}

/// El estado compartido, iniciado en la primera llamada.
fn shared() -> Arc<Shared> {
    SHARED
        .get_or_init(|| {
            Arc::new(Shared {
                state: Mutex::new(SharedState::default()),
                running: AtomicBool::new(false),
            })
        })
        .clone()
}

/// Lanza un run de chequeos en un hilo de fondo. Si ya hay uno en
/// curso, lo ignora (el botón deshabilitado ya lo cubre en la UI; esta
/// compuerta es la segunda barrera).
fn spawn_run() {
    let shared = shared();
    if shared.running.swap(true, Ordering::SeqCst) {
        return;
    }
    let bg = Arc::clone(&shared);
    std::thread::spawn(move || {
        // `run_checks` nunca panica ni propaga errores (docs del
        // servicio): cada check degrada a `Fail` con su mensaje.
        let results = Diagnostics::new(work_dir()).run_checks();
        let mut state = lock_state(&bg.state);
        state.run = DiagRun::Done(results);
        state.version += 1;
        bg.running.store(false, Ordering::SeqCst);
    });
}

/// La pantalla de diagnóstico: cabecera (botón + estado del store) y
/// los resultados en scroll (el detail puede ser largo — rutas,
/// latencias, stdout).
pub fn diagnostics_panel(active: impl Fn() -> bool + Copy + 'static) -> impl IntoElement {
    let shared = shared();
    let work = work_dir();
    let run = signal(DiagRun::Idle);
    let store = signal(EnvService::new(work.clone()).store_status());
    let version = signal(0_u64);

    // Engine-thread drainer: 500 ms, creado dentro de un effect solo cuando
    // la sección está visible y la app activa; oculta/inactiva no despierta
    // timers. El estado del store se re-lee cada tick (lecturas FS puras y
    // baratas que el servicio documenta para polling de UI; la señal solo se
    // escribe si cambió) y los resultados se proyectan cuando cambia la
    // versión de un run terminado.
    effect(move || {
        if !(active() && lifecycle() == Lifecycle::Active) {
            return;
        }
        let shared_tick = Arc::clone(&shared);
        let work_tick = work.clone();
        let handle = set_interval(Duration::from_millis(500), move || {
            let next_store = EnvService::new(work_tick.clone()).store_status();
            if store.get_untracked() != next_store {
                store.set(next_store);
            }
            let state = lock_state(&shared_tick.state);
            if state.version == version.get_untracked() {
                return;
            }
            run.set(state.run.clone());
            version.set(state.version);
        });
        cleanup(move || handle.cancel());
    });

    view()
        .flex_1()
        .flex_col()
        .bg(move || theme().background)
        .child(
            view()
                .flex_col()
                .gap_2()
                .bg(move || theme().card)
                .px_3()
                .py_2()
                .child(run_button(run))
                .child(store_line(store)),
        )
        .child(scroll().flex_1().child(results_body(run)))
}

/// El botón «Ejecutar chequeos»: deshabilitado con label «Ejecutando…»
/// mientras el run corre (la base rechaza el press — DESIGN.md §2), y
/// con su label normal en Idle/Done. Las dos ramas de la misma señal;
/// al terminar el run la rama se rehace.
fn run_button(run: Signal<DiagRun>) -> impl IntoElement {
    when(
        move || run.get() == DiagRun::Running,
        || {
            ui::button(ButtonVariant::Secondary, ButtonSize::Md, "Ejecutando…")
                .icon(IconName::Loader)
                .accessibility_label("Ejecutando los chequeos de diagnóstico")
                .build()
                .disabled(true)
        },
    )
    .otherwise(move || {
        ui::button(
            ButtonVariant::Secondary,
            ButtonSize::Md,
            "Ejecutar chequeos",
        )
        .icon(IconName::RefreshCw)
        .accessibility_label("Ejecutar los chequeos del store y del agente")
        .on_press(move || {
            run.set(DiagRun::Running);
            spawn_run();
        })
        .build()
    })
}

/// La línea de contexto del store (PLAN.md §11.4): tres badges que
/// dicen qué hay preparado sin correr nada — ayudan a interpretar los
/// `Fail` de los chequeos del agente.
fn store_line(store: Signal<StoreStatus>) -> impl IntoElement {
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            when(
                move || store.get().prepared,
                || ui::badge(BadgeTone::Success, "store listo"),
            )
            .otherwise(|| ui::badge(BadgeTone::Muted, "store sin preparar")),
        )
        .child(
            when(
                move || store.get().manifest_ok,
                || ui::badge(BadgeTone::Success, "manifest ok"),
            )
            .otherwise(|| ui::badge(BadgeTone::Muted, "sin manifest")),
        )
        .child(
            when(
                move || store.get().agent_installed,
                || ui::badge(BadgeTone::Success, "agente instalado"),
            )
            .otherwise(|| ui::badge(BadgeTone::Muted, "sin agente")),
        )
}

/// El cuerpo de resultados según el estado: la invitación en Idle, el
/// aviso en Running y las cinco filas en Done.
fn results_body(run: Signal<DiagRun>) -> impl IntoElement {
    view()
        .flex_col()
        .gap_2()
        .w_full()
        .max_w(px(760.0))
        .p_3()
        .child(
        when(move || run.get() == DiagRun::Idle, || {
            text("Sin ejecutar todavía — pulsa «Ejecutar chequeos» para comprobar el store y el agente del guest.")
                .text_size(px(13.0))
                .text_color(move || theme().muted_foreground)
        }),
    )
    .child(when(
        move || run.get() == DiagRun::Running,
        || {
            text("Ejecutando los cinco chequeos… (puede tardar hasta ~75 s si el agente no responde)")
                .text_size(px(13.0))
                .text_color(move || theme().muted_foreground)
        },
    ))
    .child(when(
        move || matches!(run.get(), DiagRun::Done(_)),
        move || {
            // `get` clona el estado: las filas se construyen sobre una
            // copia propia, no sobre un borrow de la señal.
            let state = run.get();
            view().flex_col().gap_2().children(match state {
                DiagRun::Done(results) => results
                    .into_iter()
                    .enumerate()
                    .map(|(at, result)| check_row(result, at == 0))
                    .collect::<Vec<_>>(),
                DiagRun::Idle | DiagRun::Running => Vec::new(),
            })
        },
    ))
}

/// Una fila de resultado: label + badge de estado, y debajo el detail
/// (evidencia completa — rutas, latencias, nº de procesos, stdout,
/// mensajes de error — que envuelve y se ve entero dentro del scroll).
/// El hairline separa las filas como en la lista de procesos. Consume
/// el resultado: las filas se construyen sobre el estado clonado del
/// run, y los bindings solo necesitan el texto.
fn check_row(result: CheckResult, first: bool) -> impl IntoElement {
    let CheckResult {
        label,
        state,
        detail,
        ..
    } = result;
    view()
        .flex_col()
        .gap_1()
        .child(when(
            move || !first,
            || view().h(px(1.0)).bg(move || theme().border),
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    text(label)
                        .flex_1()
                        .text_size(px(13.0))
                        .text_color(move || theme().foreground),
                )
                .child(state_badge(state)),
        )
        .child(
            text(detail)
                .text_size(px(12.0))
                .text_color(move || theme().muted_foreground),
        )
}

/// El badge de estado de un check (DESIGN.md §5: el tono nunca va solo
/// — siempre con su label de texto).
fn state_badge(state: CheckState) -> impl IntoElement {
    match state {
        CheckState::Ok => ui::badge(BadgeTone::Success, "OK"),
        CheckState::Warn => ui::badge(BadgeTone::Warning, "Atención"),
        CheckState::Fail => ui::badge(BadgeTone::Destructive, "Error"),
    }
}
