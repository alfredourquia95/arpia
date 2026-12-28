//! WelcomeView (PLAN.md P1.2.1): la landing de la app — identidad de
//! Arpía (nombre, marca, bajada), 2–3 propuestas de valor y **Iniciar**
//! gateado por el boot-run (`EnvState`). Se muestra en cada arranque;
//! la navegación bienvenida ↔ panel es una señal dentro de una sola
//! ventana (decisión del usuario 2026-12-20; `NavStack` con back del
//! sistema queda como evolución).
//!
//! Estado → controles: `Ready` habilita **Iniciar** (navega al panel);
//! `Checking`/`Preparing` muestran el botón deshabilitado con el dot
//! respirando y la barra; `Failed` ofrece **Reintentar** (vuelve a
//! correr el boot). El texto del estado es plano: el porcentaje se
//! refresca varias veces por segundo y no lleva motion (DESIGN.md §3
//! fila 4).

use arpia_engine::services::env::{EnvState, PreparePhase};
use nsh_base::theme;
use nsh_core::prelude::*;

use crate::Screen;
use crate::spike;
use crate::store::{AppStore, env_tone};
use crate::ui::{self, ButtonSize, ButtonVariant, IconName};

/// La línea de estado del entorno (DESIGN.md §3 filas 3–4): texto plano
/// derivado de [`EnvState`].
fn status_label(state: &EnvState) -> String {
    match state {
        EnvState::Checking => "Comprobando el entorno…".to_string(),
        EnvState::Preparing { phase, percent } => {
            format!("Preparando {}… {}%", phase_label(phase), percent)
        }
        EnvState::Ready => "Entorno listo".to_string(),
        EnvState::Failed { .. } => "Error al preparar — reintenta".to_string(),
    }
}

/// El nombre legible de cada fase del bootstrap.
fn phase_label(phase: &PreparePhase) -> &'static str {
    match phase {
        PreparePhase::Ubuntu => "Ubuntu Base",
        PreparePhase::Nsh => "nsh",
        PreparePhase::Verify => "verificación",
    }
}

/// Una propuesta de valor: icono + texto (DESIGN.md §3 fila 7 — la
/// entrada de la marca y la ola de las filas quedan para la pasada de
/// pulso con verificación en tablet; ver TRABAJO.md).
fn value_prop(icon: IconName, label: &'static str) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_3()
        .child(
            view()
                .text_color(move || theme().primary)
                .child(ui::icon(icon, 18.0)),
        )
        .child(
            text(label)
                .text_size(px(14.0))
                .text_color(move || theme().muted_foreground),
        )
}

/// La WelcomeView: ocupa la ventana; el layout (centro, una columna
/// corta) respira en tablet.
pub fn welcome_view(screen: Signal<Screen>, store: AppStore) -> impl IntoElement {
    let env = store.env();
    view().flex_1().items_center().justify_center().p_6().child(
        view()
            .flex_col()
            .items_center()
            .gap_6()
            // Responsive: llena el ancho en pantallas estrechas y se
            // queda en una columna corta en tablet.
            .w_full()
            .max_w(px(460.0))
            // Identidad: marca + bajada.
            .child(
                view()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(
                        text("Arpía")
                            .text_size(px(34.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme().foreground),
                    )
                    .child(
                        text("Tu entorno de desarrollo Linux, en la tablet")
                            .text_size(px(15.0))
                            .text_color(move || theme().muted_foreground),
                    ),
            )
            // Propuestas de valor: qué gana la persona al usar la
            // app (terminal real, procesos del guest, entorno
            // gestionado en el dispositivo).
            .child(
                view()
                    .flex_col()
                    .gap_3()
                    .child(value_prop(
                        IconName::Terminal,
                        "Terminal real dentro del guest Ubuntu",
                    ))
                    .child(value_prop(
                        IconName::Cpu,
                        "Los procesos del guest, leídos de /proc",
                    ))
                    .child(value_prop(
                        IconName::Check,
                        "Ubuntu Base y nsh, preparados en la tablet",
                    )),
            )
            // Estado del entorno: dot + etiqueta + barra mientras
            // prepara (DESIGN.md §3 filas 5–6; los mismos
            // componentes que la tira del panel).
            .child(
                view()
                    .flex_col()
                    .gap_2()
                    .w_full()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(ui::status_dot(
                                move || env_tone(&env.get()),
                                move || {
                                    matches!(
                                        env.get(),
                                        EnvState::Checking | EnvState::Preparing { .. }
                                    )
                                },
                            ))
                            .child(
                                text(move || status_label(&env.get()))
                                    .flex_1()
                                    .text_size(px(13.0))
                                    .text_color(move || theme().foreground),
                            ),
                    )
                    .child(when(
                        move || matches!(env.get(), EnvState::Preparing { .. }),
                        move || {
                            ui::progress_bar(move || match env.get() {
                                EnvState::Preparing { percent, .. } => percent,
                                _ => 0,
                            })
                        },
                    )),
            )
            // Iniciar / Preparando… / Reintentar: tres ramas de la
            // misma señal; al voltear el estado la rama se rehace
            // (el cross-fade de DESIGN.md §3 fila 3 queda para la
            // pasada de pulso).
            .child(start_button(screen, store)),
    )
}

/// El botón de acción gateado por [`EnvState`] (decisión del usuario
/// 2026-12-20: el boot-run gatea el botón Iniciar).
fn start_button(screen: Signal<Screen>, store: AppStore) -> impl IntoElement {
    let env = store.env();
    when(
        move || env.get() == EnvState::Ready,
        move || {
            ui::button(ButtonVariant::Primary, ButtonSize::Lg, "Iniciar")
                .icon(IconName::Play)
                .accessibility_label("Iniciar — abrir el panel principal")
                .on_press(move || screen.set(Screen::Panel))
                .build()
        },
    )
    .otherwise(move || {
        when(
            move || matches!(env.get(), EnvState::Failed { .. }),
            move || {
                ui::button(ButtonVariant::Primary, ButtonSize::Lg, "Reintentar")
                    .icon(IconName::RefreshCw)
                    .accessibility_label("Reintentar la preparación del entorno")
                    .on_press(move || {
                        // El boot-run del arranque ya corrió (y falló);
                        // Reintentar lo corre otra vez — la compuerta
                        // PREPARE_IN_FLIGHT sigue valiendo y el bridge
                        // ya drena al store de la app.
                        spike::spawn_prepare();
                    })
                    .build()
            },
        )
        .otherwise(move || {
            // Checking/Preparing: el botón muestra el progreso y la
            // base rechaza el press mientras está deshabilitado
            // (DESIGN.md §2 — nunca un handler que no hace nada).
            ui::button(ButtonVariant::Primary, ButtonSize::Lg, "Preparando…")
                .icon(IconName::Loader)
                .accessibility_label("Preparando el entorno")
                .build()
                .disabled(true)
        })
    })
}
