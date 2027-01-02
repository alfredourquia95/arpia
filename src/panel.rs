//! MainPanel (PLAN.md P1.2.2): el rail (Terminal, Recursos y Diagnóstico) +
//! el área de trabajo `flex-1`; la tira de estado/acciones del
//! entorno vive arriba (delgada), conservando lo probado en P1-T (Preparar /
//! Probar + la última línea de status). Layout adaptativo por
//! `horizontal_size_class()`: en Regular (≥ 600 pt) el rail es la columna
//! lateral de 200 pt; en Compact (< 600 pt) es una barra inferior de tabs
//! (`ButtonSize::Tab`, icono sobre label) y el área de trabajo ocupa todo el
//! ancho. Las secciones no se remontan al rotar: solo cambian el estilo y el
//! tamaño del botón del rail (las sesiones del terminal sobreviven).
//!
//! Las secciones quedan montadas y la inactiva se oculta con
//! `hidden()` (`display:none` — el patrón de tabs de las guías): las
//! sesiones del terminal sobreviven el cambio de sección, porque
//! `terminal_panel` spawnea su primera sesión al montar y remontarla en
//! cada switch spawnaría una por visita. El «Panel de recursos» (sección
//! Recursos) reúne el monitor de NSH y el bloque de procesos.

use std::sync::Arc;
use std::time::Duration;

use arpia_engine::services::env::EnvState;
use nsh_base::theme;
use nsh_core::platform::Lifecycle;
use nsh_core::prelude::*;

use crate::diagnostics;
use crate::prefs::Prefs;
use crate::resources;
use crate::spike;
use crate::store::{AppStore, env_tone};
use crate::terminal;
use crate::ui::{self, BadgeTone, ButtonSize, ButtonVariant, IconName};
use nsh_base::ButtonElement;

/// Las secciones del rail (v1: Terminal, Recursos y Diagnóstico —
/// PLAN.md P1.2/P1.3a; los agregados llegan cuando exista algo real que
/// agregar).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    /// La terminal multisesión (P1-T): el componente existente, sin
    /// cambios (P1.2.3).
    Terminal,
    /// El Panel de recursos: monitor de NSH + CPU/RAM/núcleos del guest +
    /// procesos en una sola vista (P1.2.4 + P1.4.3 + panel único).
    Resources,
    /// Los cinco chequeos del plano 1:1 — store + daemon arpia-agent
    /// (P1.3a): la prueba en la app del cableado del agente.
    Diagnostics,
}

/// El panel: tira de estado arriba, rail + área de trabajo abajo.
pub fn main_panel(hub: terminal::Hub, store: AppStore) -> impl IntoElement {
    let section = signal(Section::Terminal);
    let compact = move || horizontal_size_class() == SizeClass::Compact;

    // Muestreo de rendimiento del panel (1 s) mientras el Panel esté montado
    // y la app activa, en cualquier sección: mide la CPU de Arpía leyendo
    // /proc/self/stat aunque FPS esté deshabilitado en Terminal (allí
    // fps/memoria pueden ser None, es esperado). Al pasar a segundo plano se
    // cancela el intervalo (cero wakeups).
    let mon_perf = resources::monitor();
    effect(move || {
        if lifecycle() != Lifecycle::Active {
            return;
        }
        let mon_tick = Arc::clone(&mon_perf);
        let handle = set_interval(Duration::from_secs(1), move || {
            let perf = perf_stats();
            mon_tick.record_perf(
                perf.map(|s| s.fps),
                perf.map(|s| s.dropped.0 * 100.0),
                perf.and_then(|s| s.memory),
            );
        });
        cleanup(move || handle.cancel());
    });

    view().flex_1().flex_col().child(env_strip(store)).child(
        view()
            .flex_1()
            // Compact: columna invertida = paneles arriba y el rail
            // (primer hijo) al fondo. Regular: fila con el rail a la
            // izquierda. Las secciones siguen montadas (hidden), no se
            // intercambian con `when`.
            .style_when(compact, |s| s.flex_col_reverse())
            .style_when(move || !compact(), |s| s.flex_row())
            .child(rail(section))
            .child(
                view()
                    .flex_1()
                    .style_when(move || section.get() != Section::Terminal, |s| s.hidden())
                    .child(terminal::terminal_panel(hub.clone(), move || {
                        section.get() == Section::Terminal
                    })),
            )
            .child(
                view()
                    .flex_1()
                    .style_when(
                        move || section.get() != Section::Diagnostics,
                        |s| s.hidden(),
                    )
                    .child(diagnostics::diagnostics_panel(move || {
                        section.get() == Section::Diagnostics
                    })),
            )
            .child(
                view()
                    .flex_1()
                    .style_when(move || section.get() != Section::Resources, |s| s.hidden())
                    .child(resources::resources_panel(move || {
                        section.get() == Section::Resources
                    })),
            ),
    )
}

/// La tira del entorno (DESIGN.md §4 filas 5/12): el dot compartido +
/// la última línea de status + las dos acciones de P1-T; la barra del
/// prepare crece debajo mientras corre.
fn env_strip(store: AppStore) -> impl IntoElement {
    let env = store.env();
    let compact = move || horizontal_size_class() == SizeClass::Compact;
    let prefs = use_context::<Prefs>().expect("Prefs en contexto");
    view()
        .flex_col()
        .bg(move || theme().card)
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .style_with(move |s| if compact() { s.px_2() } else { s.px_3() })
                .py_2()
                .child(ui::status_dot(
                    move || env_tone(&env.get()),
                    move || matches!(env.get(), EnvState::Checking | EnvState::Preparing { .. }),
                ))
                .child(
                    text(move || store.status().get())
                        .flex_1()
                        .min_w(px(120.0))
                        .text_size(px(12.0))
                        .text_color(move || theme().foreground),
                )
                .child(when(
                    move || prefs.desktop_mode(),
                    || ui::badge(BadgeTone::Info, "escritorio"),
                ))
                .child(ui::switch(
                    move || prefs.is_dark(),
                    move |next| prefs.set_dark(next),
                    "Modo oscuro",
                    || "Oscuro".to_owned(),
                ))
                .child(
                    ui::button(ButtonVariant::Secondary, ButtonSize::Sm, "Preparar")
                        .accessibility_label("Preparar el entorno (Ubuntu + nsh)")
                        .on_press(move || {
                            spike::spawn_prepare();
                        })
                        .build(),
                )
                .child(
                    ui::button(ButtonVariant::Secondary, ButtonSize::Sm, "Probar")
                        .accessibility_label("Probar el contenedor (glibc + nsh init)")
                        .on_press(move || {
                            spike::spawn_probe();
                        })
                        .build(),
                ),
        )
        .child(when(
            move || matches!(env.get(), EnvState::Preparing { .. }),
            move || {
                view()
                    .px_3()
                    .pb_2()
                    .child(ui::progress_bar(move || match env.get() {
                        EnvState::Preparing { percent, .. } => percent,
                        _ => 0,
                    }))
            },
        ))
}

/// El rail izquierdo: dos items `Row` (48 pt de objetivo táctil,
/// DESIGN.md §5 "Touch"). La selección deslizante de DESIGN.md §4 fila 2
/// queda para la pasada de pulso; v1 marca la selección con el acento de
/// fondo (la fila ya se profundiza al press — tamaño `Row`).
fn rail(section: Signal<Section>) -> impl IntoElement {
    let compact = move || horizontal_size_class() == SizeClass::Compact;
    view()
        .style_with(move |s| {
            if compact() {
                s.flex_row().items_center().w_full().gap_1().px_2().py_1()
            } else {
                s.flex_col().gap_1().p_2().w(px(200.0))
            }
        })
        // La hairline superior separa la barra inferior del contenido
        // solo en Compact (en Regular el ancho de borde es 0).
        .style_with(move |s| if compact() { s.border_t_1() } else { s })
        .border_color(move || theme().border)
        .bg(move || theme().card)
        .child(rail_item(
            section,
            Section::Terminal,
            "Terminal",
            "Terminal",
            IconName::Terminal,
        ))
        .child(rail_item(
            section,
            Section::Resources,
            "Panel de recursos",
            "Recursos",
            IconName::Activity,
        ))
        .child(rail_item(
            section,
            Section::Diagnostics,
            "Diagnóstico",
            "Diagnóstico",
            IconName::TriangleAlert,
        ))
}

/// Un item del rail: el botón `Row` de la capa `ui` con el estado
/// `selected` enlazado a la señal (la selección y el texto leen la
/// misma señal: un solo dueño).
fn rail_item(
    section: Signal<Section>,
    target: Section,
    label: &'static str,
    compact_label: &'static str,
    icon: IconName,
) -> impl IntoElement {
    let compact = move || horizontal_size_class() == SizeClass::Compact;
    // Tab (icono sobre label, flex_1 para repartir el ancho) en Compact;
    // Row (fila de 48 pt a ancho completo) en Regular. Solo cambia el
    // tamaño del botón — el estado `selected` y el press son los mismos.
    // En Compact el label puede acortarse para caber en 3 tabs; el
    // accessibility_label conserva siempre el nombre completo.
    when(compact, move || {
        view().flex_1().child(rail_button(
            section,
            target,
            compact_label,
            label,
            icon,
            ButtonSize::Tab,
        ))
    })
    .otherwise(move || rail_button(section, target, label, label, icon, ButtonSize::Row))
}

/// El botón del rail con el estado `selected` enlazado a la señal (la
/// selección y el texto leen la misma señal: un solo dueño).
fn rail_button(
    section: Signal<Section>,
    target: Section,
    label: &'static str,
    accessibility_label: &'static str,
    icon: IconName,
    size: ButtonSize,
) -> ButtonElement {
    ui::button(ButtonVariant::Ghost, size, label)
        .icon(icon)
        .accessibility_label(accessibility_label)
        .on_press(move || section.set(target))
        .build()
        .selected(move || section.get() == target)
        .selected_style(|s| s.bg(move || theme().accent))
        .text_color(move || {
            if section.get() == target {
                theme().foreground
            } else {
                theme().muted_foreground
            }
        })
}

#[cfg(test)]
mod tests {
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};

    use super::*;

    /// El rail real conectado a una señal `Section`, con un texto que la
    /// refleja: pulsar un botón debe cambiar la sección (mismo contrato
    /// que `main_panel`, sin montar terminal ni monitor).
    #[component]
    fn RailHarness() -> impl IntoElement {
        let section = signal(Section::Terminal);
        view()
            .flex_col()
            .child(rail(section))
            .child(text(move || format!("seleccion:{:?}", section.get())))
    }

    #[test]
    fn rail_selection_updates_section() {
        let mut config = EngineConfig::new(windowed_root::<RailHarness>());
        config.viewport = Size::new(Points(900.0), Points(420.0));
        let mut app = Headless::start(config).unwrap();
        app.first_render().unwrap();
        assert!(app.shows("seleccion:Terminal"));

        app.press("role:button[Panel de recursos]").unwrap();
        app.wait_for("text:seleccion:Resources").unwrap();

        app.press("role:button[Diagnóstico]").unwrap();
        app.wait_for("text:seleccion:Diagnostics").unwrap();

        app.press("role:button[Terminal]").unwrap();
        app.wait_for("text:seleccion:Terminal").unwrap();
    }
}
