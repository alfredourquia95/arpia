//! Sección «Panel de recursos» — laboratorio en tiempo real de Arpía.
//!
//! **Fase A:** resumen glass (CPU, memoria, interfaz NSH, núcleos) y el
//! bloque de procesos, en una sola sección.
//!
//! **Fase B:** el panel se reorganiza como laboratorio:
//! - tira de salud (estable/atención/alerta) con motivos y edad de muestra;
//! - resumen glass adaptativo (1/2/3 columnas) con tooltip al pulsar cada
//!   card (qué mide, fuente y limitación): CPU, memoria, térmica, red,
//!   interfaz NSH y núcleos, con sparklines;
//! - gráfica de CPU de 60 s (global + núcleos, leyenda, eje de tiempo);
//! - térmica con estados/mini-historial y batería;
//! - red con modo de enlace, sonda TCP, latencia y animación al comprobar;
//! - info del dispositivo + botón para copiar diagnóstico JSON;
//! - eventos recientes (feed, kill, térmica, red, sonda);
//! - procesos con filas expandibles (PPID, cmdline, CPU/RSS exactos).
//!
//! **Capa UI separada de la lógica:** todo el muestreo, historial, sonda,
//! térmica, batería, dispositivo, transiciones y JSON viven en
//! `engine`/`core`/`agent`. Aquí solo se pinta NSH y se empujan al monitor
//! los hechos de red que solo NSH conoce (`ambient::network()`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use arpia_engine::services::clock::unix_ms;
use arpia_engine::services::host_probe::{
    CpuCluster, CpuCore, HostDeviceInfo, ThermalLevel, ThermalSnapshot,
};
use arpia_engine::services::net_probe::{Connectivity, LinkKind, NetworkFacts};
use arpia_engine::services::panel_events::{EventKind, EventLog, PanelEvent};
use arpia_engine::services::panel_monitor::{PanelMonitor, PanelSnapshot};
use arpia_engine::services::panel_report::{HostTimings, PanelDiagnostics, PerfSample};
use arpia_engine::services::resource_history::{HealthLevel, ResourceHistory};
use nsh_base::theme;
use nsh_core::element::description::VERSION as NSH_VERSION;
use nsh_core::platform::{Lifecycle, NetworkKind};
use nsh_core::prelude::*;

use crate::prefs::Prefs;
use crate::processes::{self, FeedState};
use crate::ui::{self, BadgeTone, ButtonSize, ButtonVariant, IconName, SparkKind};

/// Monitor único del panel (hilo propio del engine; arranca una vez y se
/// activa/pausa con la sección).
static MONITOR: OnceLock<Arc<PanelMonitor>> = OnceLock::new();

/// Snapshot compartido que empuja el monitor (sin clonar historial/eventos).
type SnapshotSignal = Signal<Arc<PanelSnapshot>>;
/// Historial aparte: el canvas y las sparklines solo se suscriben a este
/// signal, que cambia como máximo cada 2 s aunque el motor muestree a 1 s
/// (cada publicación trae 2 columnas nuevas).
type HistorySignal = Signal<Arc<ResourceHistory>>;
/// Eventos aparte: la lista solo se re-evalúa cuando el monitor añade un
/// evento (no en cada muestra del historial).
type EventsSignal = Signal<Arc<EventLog>>;

pub(crate) fn monitor() -> Arc<PanelMonitor> {
    MONITOR
        .get_or_init(|| PanelMonitor::start(processes::feed()))
        .clone()
}

/// El Panel de recursos completo dentro de un único scroll. `active` dice
/// si la sección está a la vista (señal de `panel`).
pub fn resources_panel(active: impl Fn() -> bool + Copy + 'static) -> impl IntoElement {
    let state = processes::start_feed(active);
    let mon = monitor();

    let snapshot = signal(Arc::new(PanelSnapshot::default()));
    let history = signal(Arc::new(ResourceHistory::default()));
    let events = signal(Arc::new(EventLog::new()));
    let host_cpu = signal(Vec::<CpuCore>::new());
    let snap_version = signal(0_u64);

    let mon_active = Arc::clone(&mon);
    effect(move || {
        // El monitor solo corre con la sección visible Y la app activa:
        // en segundo plano no se sondea ni se pinta FPS.
        let on = active() && lifecycle() == Lifecycle::Active;
        mon_active.set_active(on);
        if on {
            set_fps_mode(FpsMode::Hidden);
            set_fps_enabled(true);
        } else {
            set_fps_enabled(false);
        }
        let mon_clean = Arc::clone(&mon_active);
        cleanup(move || {
            mon_clean.set_active(false);
            set_fps_enabled(false);
        });
    });

    let mon_net = Arc::clone(&mon);
    effect(move || {
        mon_net.set_network(network_facts());
    });

    // Poll de la UI: 1 s dentro de un effect solo con la sección visible y la
    // app activa (oculto/inactivo no despierta timers; el monitor del motor
    // muestrea el host a 1 s activo y 0 en pausa). La UI publica como máximo
    // cada 2 s —dos columnas nuevas del historial—; los ticks intermedios
    // solo comparan versión y no leen el snapshot. Al reactivarse,
    // `last_ui_ms` vuelve a 0 para publicar en el primer tick con cambios.
    const UI_PUBLISH_MS: u64 = 2000;
    let mon_poll = Arc::clone(&mon);
    let last_ui_ms = Arc::new(AtomicU64::new(0));
    let poll_epoch = Instant::now();
    effect(move || {
        if !(active() && lifecycle() == Lifecycle::Active) {
            return;
        }
        let mon_tick = Arc::clone(&mon_poll);
        let last_ui = Arc::clone(&last_ui_ms);
        let last_ui_clean = Arc::clone(&last_ui_ms);
        let handle = set_interval(Duration::from_secs(1), move || {
            let version = mon_tick.version();
            if version == snap_version.get_untracked() {
                return;
            }
            let now_ms = u64::try_from(poll_epoch.elapsed().as_millis()).unwrap_or(u64::MAX);
            let last = last_ui.load(Ordering::Relaxed);
            if last != 0 && now_ms.saturating_sub(last) < UI_PUBLISH_MS {
                return;
            }
            let next = mon_tick.snapshot();
            if !Arc::ptr_eq(&next.history, &history.get_untracked()) {
                history.set(Arc::clone(&next.history));
            }
            if !Arc::ptr_eq(&next.events, &events.get_untracked()) {
                events.set(Arc::clone(&next.events));
            }
            if host_cpu.with_untracked(|current| current != &next.host.cpu.cores) {
                host_cpu.set(next.host.cpu.cores.clone());
            }
            snapshot.set(next);
            snap_version.set(version);
            last_ui.store(now_ms, Ordering::Relaxed);
        });
        cleanup(move || {
            handle.cancel();
            last_ui_clean.store(0, Ordering::Relaxed);
        });
    });

    // La gráfica ya no anima un punto: el valor queda fijo y no dispara
    // redibujos entre muestras.
    let pulse = animated_value(1.0_f32);

    let compact = move || horizontal_size_class() == SizeClass::Compact;
    let prefs = use_context::<Prefs>().expect("Prefs en contexto");
    let desktop = move || prefs.desktop_mode();
    let telemetry_cols = move || -> u16 { if desktop() { 2 } else { 1 } };

    view()
        .flex_1()
        .flex_col()
        .bg(move || theme().background)
        .child(header(state, snapshot))
        .child(
            scroll().flex_1().child(
                view().w_full().flex_row().justify_center().child(
                    view()
                        .flex_col()
                        .w_full()
                        .style_with(move |s| {
                            if desktop() {
                                s.gap_2().px_4().py_2().max_w(px(1600.0))
                            } else if compact() {
                                s.gap_3().px_2().py_3().max_w(px(1200.0))
                            } else {
                                s.gap_3().px_3().py_3().max_w(px(1200.0))
                            }
                        })
                        .child(health_strip(state, snapshot))
                        .child(summary_grid(state, snapshot, history))
                        .child(
                            view()
                                .w_full()
                                .grid()
                                .grid_cols(telemetry_cols)
                                .gap_3()
                                .child(cpu_history_card(history, pulse))
                                .child(host_cpu_card(host_cpu, snapshot)),
                        )
                        .child(processes::processes_block(state))
                        .child(bottom_grid(snapshot, events, Arc::clone(&mon))),
                ),
            ),
        )
}

/// Hechos de red de NSH traducidos a tipos del engine (sin acoplar el
/// engine a NSH).
fn network_facts() -> NetworkFacts {
    let n = network();
    let link = match n.kind {
        NetworkKind::None => LinkKind::Offline,
        NetworkKind::Wifi => LinkKind::Wifi,
        NetworkKind::Cellular => LinkKind::Cellular,
        NetworkKind::Wired => LinkKind::Wired,
        NetworkKind::Other => LinkKind::Other,
        _ => LinkKind::Unknown,
    };
    NetworkFacts {
        link,
        expensive: n.expensive,
        data_saver: n.constrained,
    }
}

/// Cabecera glass con icono, título, badge del feed y línea de contexto.
fn header(state: FeedState, snapshot: SnapshotSignal) -> impl IntoElement {
    let compact = move || horizontal_size_class() == SizeClass::Compact;
    ui::glass_bar(
        view()
            .flex_col()
            .gap_1()
            .style_with(move |s| {
                if compact() {
                    s.px_2()
                } else {
                    s.px_3()
                }
            })
            .py_2()
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        view()
                            .text_color(move || theme().foreground)
                            .child(ui::icon(IconName::Activity, 18.0)),
                    )
                    .child(
                        text("Panel de recursos")
                            .flex_1()
                            .text_size(px(16.0))
                            .text_color(move || theme().foreground),
                    )
                    .child(feed_badge(state, snapshot)),
            )
            .child(
                text("Laboratorio en tiempo real: CPU del guest y del host, RAM, térmica, red, interfaz NSH, procesos e historial de 60 s.")
                    .text_size(px(12.0))
                    .text_color(move || theme().muted_foreground),
            ),
    )
}

/// Estado del feed del guest: en vivo, esperando o reconectando. Solo el
/// error de conexión pinta «reconectando» (un kill rechazado no es caída).
fn feed_badge(state: FeedState, snapshot: SnapshotSignal) -> impl IntoElement {
    when(
        move || snapshot.with(|s| s.feed.feed_error),
        move || ui::badge(BadgeTone::Warning, "reconectando"),
    )
    .otherwise(move || {
        when(
            move || state.loaded.get(),
            || ui::badge(BadgeTone::Success, "en vivo"),
        )
        .otherwise(|| ui::badge(BadgeTone::Muted, "esperando"))
    })
}

fn health_tone(level: HealthLevel) -> AdaptiveColor {
    match level {
        HealthLevel::Stable => theme().color("success").unwrap_or(ui::chart_color(1)),
        HealthLevel::Attention => theme().color("warning").unwrap_or(theme().destructive),
        HealthLevel::Alert => theme().destructive,
    }
}

fn meta_text(value: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(value)
        .text_size(px(12.0))
        .font_family("monospace")
        .text_color(move || theme().muted_foreground)
}

fn feed_age_text(snapshot: &PanelSnapshot) -> String {
    if !snapshot.feed.loaded || snapshot.feed.last_sample_ms == 0 {
        return "Muestra: —".to_owned();
    }
    let now = snapshot
        .host
        .sampled_at_ms
        .max(snapshot.feed.last_sample_ms);
    let age = now.saturating_sub(snapshot.feed.last_sample_ms);
    if age < 1_000 {
        format!("Muestra hace {age} ms")
    } else {
        format!("Muestra hace {:.1} s", age as f64 / 1000.0)
    }
}

fn health_strip(state: FeedState, snapshot: SnapshotSignal) -> impl IntoElement {
    let level = move || snapshot.with(|s| s.health.level);
    let tone = move || health_tone(level());
    let card = ui::glass_card(
        view()
            .flex_col()
            .gap_2()
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(ui::status_dot(tone, move || level() != HealthLevel::Stable))
                    .child(
                        text(move || level().label())
                            .text_size(px(15.0))
                            .text_color(tone),
                    )
                    .child(
                        text(move || {
                            let reasons = snapshot.with(|s| s.health.reasons.join(" · "));
                            if reasons.is_empty() {
                                "Todo en orden".to_owned()
                            } else {
                                reasons
                            }
                        })
                        .flex_1()
                        .min_w(px(160.0))
                        .text_size(px(13.0))
                        .text_color(move || theme().foreground),
                    )
                    .child(
                        view()
                            .flex_none()
                            .text_color(move || theme().muted_foreground)
                            .accessibility_elements_hidden(true)
                            .child(ui::icon(IconName::Info, 14.0)),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(14.0))
                    .gap_y(px(4.0))
                    .child(meta_text(move || snapshot.with(|s| feed_age_text(s))))
                    .child(meta_text(move || {
                        format!("Reconexiones {}", snapshot.with(|s| s.feed.reconnects))
                    }))
                    .child(meta_text(move || {
                        format!("Sonda: {}", snapshot.with(|s| s.connectivity.label()))
                    }))
                    .child(meta_text(move || {
                        format!("Enlace: {}", snapshot.with(|s| s.network.link.label()))
                    })),
            )
            .child(when(
                move || snapshot.with(|s| s.feed.feed_error),
                move || {
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .p_2()
                        .rounded(move || theme().radius)
                        .border_1()
                        .border_color(move || theme().destructive.opacity(0.5))
                        .bg(move || theme().destructive.opacity(0.12))
                        .child(
                            view()
                                .flex_none()
                                .text_color(move || theme().destructive)
                                .accessibility_elements_hidden(true)
                                .child(ui::icon(IconName::TriangleAlert, 16.0)),
                        )
                        .child(
                            view()
                                .flex_col()
                                .gap_1()
                                .flex_1()
                                .min_w(px(160.0))
                                .child(
                                    text("Feed del guest sin conexión")
                                        .text_size(px(13.0))
                                        .text_color(move || theme().destructive),
                                )
                                .child(
                                    text(move || {
                                        let message = state.error.get();
                                        if message.is_empty() {
                                            "Reintentando la conexión con el agente…".to_owned()
                                        } else {
                                            message
                                        }
                                    })
                                    .text_size(px(12.0))
                                    .font_family("monospace")
                                    .text_color(move || theme().foreground),
                                ),
                        )
                        .child(
                            ui::button(ButtonVariant::Secondary, ButtonSize::Sm, "Reintentar")
                                .icon(IconName::RefreshCw)
                                .on_press(|| processes::feed().retry())
                                .build(),
                        )
                },
            )),
    );
    info_card(
        "Salud del panel",
        "Veredicto agregado del laboratorio: Alerta si el feed nunca conectó, la muestra tiene >6 s o la térmica es crítica (≥75 °C); Atención si el feed reintenta, la muestra pasa de 2.5 s, la térmica está caliente (60–75 °C) o la red no tiene salida; Estable en el resto. Los motivos se listan al lado.",
        "assess_health() del monitor (engine) con el feed, la edad de la última muestra, el nivel térmico y la conectividad; el host se muestrea cada 1 s con el panel visible (activo) y se pausa cuando está oculto o la app no está activa.",
        "Es una lectura de laboratorio, no una alarma del sistema. Una sonda pendiente o sin ejecutar no implica falta de red; los umbrales son del panel.",
        card,
        ui::no_extra(),
    )
}

/// Envuelve una card para que **pulsarla** abra el popover explicativo.
fn info_card(
    title: &'static str,
    measures: &'static str,
    source: &'static str,
    caveats: &'static str,
    card: impl IntoElement,
    extra: impl IntoElement,
) -> impl IntoElement {
    let trigger = view()
        .w_full()
        .accessible(true)
        .role(AccessibilityRole::Button)
        .label(format!("{title}: ver qué mide y de dónde sale"))
        .child(card);
    ui::info_popover(title, measures, source, caveats, trigger, extra)
}

/// Título de card: label 14 pt, trailing opcional e icono info (señal de
/// que la card se pulsa para ver la explicación).
fn card_title(title: &'static str, trailing: impl IntoElement) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(
            text(title)
                .flex_1()
                .text_size(px(14.0))
                .text_color(move || theme().foreground),
        )
        .child(trailing)
        .child(
            view()
                .flex_none()
                .text_color(move || theme().muted_foreground)
                .accessibility_elements_hidden(true)
                .child(ui::icon(IconName::Info, 14.0)),
        )
}

/// Tono de presión para CPU/RAM/núcleos: normal (color de serie),
/// warning ≥ 65 %, destructivo ≥ 85 %. El porcentaje siempre va al lado.
fn pressure_tone(pct: f32, normal: AdaptiveColor) -> AdaptiveColor {
    if pct >= 85.0 {
        theme().destructive
    } else if pct >= 65.0 {
        theme().color("warning").unwrap_or(theme().destructive)
    } else {
        normal
    }
}

/// Estado vacío de una card del guest: distingue «aún no llegó el agente»
/// de «llegó, pero no hay esa lectura en `/proc`».
fn guest_empty(state: FeedState, missing: &'static str) -> impl IntoElement {
    view().items_center().py_4().child(
        text(move || {
            if state.loaded.get() {
                missing
            } else {
                "Esperando al agente…"
            }
        })
        .text_size(px(13.0))
        .text_color(move || theme().muted_foreground),
    )
}

fn icon_disc(
    icon: IconName,
    tone: impl Fn() -> AdaptiveColor + Copy + 'static,
) -> impl IntoElement {
    view()
        .w(px(44.0))
        .h(px(44.0))
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(move || theme().radius)
        .bg(move || tone().opacity(0.16))
        .text_color(tone)
        .child(ui::icon(icon, 22.0))
}

/// Resumen glass adaptativo: 1 columna Compact, 2 Regular, 3 en pantallas
/// anchas (≥1000 pt). Las seis cards comparten el mismo patrón de tooltip.
fn summary_grid(
    state: FeedState,
    snapshot: SnapshotSignal,
    history: HistorySignal,
) -> impl IntoElement {
    let compact = move || horizontal_size_class() == SizeClass::Compact;
    let cols = move || -> u16 {
        if compact() {
            1
        } else if window().width.0 >= 1000.0 {
            3
        } else {
            2
        }
    };
    view()
        .w_full()
        .grid()
        .grid_cols(cols)
        .gap_3()
        .child(cpu_card(state, history))
        .child(memory_card(state, history))
        .child(thermal_card(snapshot, history))
        .child(network_card(snapshot, monitor()))
        .child(interface_card())
        .child(cores_card(state))
}

/// Mapa de calor de CPU del host (big.LITTLE): una celda por núcleo,
/// agrupadas por clúster y coloreadas por carga. La señal `host_cpu` la
/// actualiza el monitor desde `PanelSnapshot.host.cpu`.
fn host_cpu_card(host_cpu: Signal<Vec<CpuCore>>, snapshot: SnapshotSignal) -> impl IntoElement {
    let trailing = move || {
        let count = host_cpu.with(|cores| cores.len());
        let source = snapshot.with(|s| s.host.cpu.source);
        if count == 0 {
            source.label().to_owned()
        } else {
            let noun = if count == 1 { "núcleo" } else { "núcleos" };
            format!("{count} {noun} · {}", source.label())
        }
    };
    let card = ui::glass_card(
        view()
            .flex_col()
            .gap_3()
            .child(card_title("CPU del host · big.LITTLE", meta_text(trailing)))
            .child(
                when(
                    move || host_cpu.with(|cores| !cores.is_empty()),
                    move || {
                        view()
                            .flex_col()
                            .gap_3()
                            .child(cluster_row(host_cpu, CpuCluster::Big))
                            .child(cluster_row(host_cpu, CpuCluster::Mid))
                            .child(cluster_row(host_cpu, CpuCluster::Little))
                            .child(cluster_row(host_cpu, CpuCluster::Unknown))
                            .child(heat_legend())
                            .child(when(
                                move || {
                                    snapshot.with(|s| {
                                        s.host.cpu.cores.iter().any(|c| c.pct.is_none())
                                    })
                                },
                                || {
                                    text("Tomando la primera muestra de CPU del host…")
                                        .text_size(px(12.0))
                                        .text_color(move || theme().muted_foreground)
                                },
                            ))
                            .child(when(
                                move || snapshot.with(|s| s.host.cpu.note.is_some()),
                                move || {
                                    meta_text(move || {
                                        snapshot.with(|s| {
                                            s.host.cpu.note.clone().unwrap_or_default()
                                        })
                                    })
                                },
                            ))
                    },
                )
                .otherwise(move || {
                    view()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .py_4()
                        .child(
                            text("Sin lectura de CPU del host")
                                .text_size(px(13.0))
                                .text_color(move || theme().muted_foreground),
                        )
                        .child(meta_text(move || {
                            snapshot.with(|s| {
                                s.host.cpu.note.clone().unwrap_or_else(|| {
                                    "Se intenta /proc/stat directo y, si SELinux lo bloquea, vía uProot."
                                        .to_owned()
                                })
                            })
                        }))
                }),
            ),
    );
    info_card(
        "CPU del host (núcleos)",
        "Mapa de calor por núcleo del dispositivo Android: cada celda es un cpuN con su uso 0–100 % en el intervalo; la intensidad y el borde suben con la carga. Las celdas se agrupan en big/mid/little según la frecuencia máxima.",
        "Se intenta leer /proc/stat del host directamente, muestreado cada 1 s con el panel visible (se pausa cuando está oculto); si SELinux lo bloquea, se usan las métricas por núcleo del agente dentro de uProot (que lee el /proc/stat virtualizado por uProot, sintetizado desde contadores del host). La topología big.LITTLE sale de /sys/devices/system/cpu/cpu*/cpufreq.",
        "No es la CPU del guest por proceso (eso está en Procesos). El /proc/stat de uProot puede limitar el número de CPUs visibles y la clasificación big/mid/little es por frecuencia máxima, no un dato del fabricante; si no se puede leer la frecuencia se muestra «núcleos».",
        card,
        ui::no_extra(),
    )
}

fn cluster_row(host_cpu: Signal<Vec<CpuCore>>, cluster: CpuCluster) -> impl IntoElement {
    let present = move || host_cpu.with(|cores| cores.iter().any(|core| core.cluster == cluster));
    let items = move || {
        host_cpu.with(|cores| {
            cores
                .iter()
                .filter(|core| core.cluster == cluster)
                .cloned()
                .collect::<Vec<_>>()
        })
    };
    when(present, move || {
        let tiles = each(
            items,
            |core: &CpuCore| core.id,
            move |core, _| core_heat_tile(core),
        );
        view()
            .flex_row()
            .items_center()
            .gap_2()
            .child(
                text(cluster.label())
                    .w(px(56.0))
                    .flex_none()
                    .text_size(px(11.0))
                    .font_family("monospace")
                    .text_color(move || theme().muted_foreground),
            )
            .child(view().flex_1().flex_row().flex_wrap().gap_2().child(tiles))
    })
}

fn core_heat_tile(core: ReadSignal<CpuCore>) -> impl IntoElement {
    let pct = move || core.with(|c| c.pct);
    let tone = move || host_cpu_tone(pct());
    let alpha = move || host_heat_alpha(pct());
    view()
        .w(px(64.0))
        .h(px(58.0))
        .flex_none()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1()
        .rounded(px(10.0))
        .border_1()
        .border_color(move || tone().opacity(alpha().2))
        .bg(move || tone().opacity(alpha().1))
        .child(
            text(move || format!("c{}", core.with(|c| c.id)))
                .text_size(px(11.0))
                .font_family("monospace")
                .text_color(move || theme().muted_foreground),
        )
        .child(
            text(move || pct().map_or_else(|| "–".to_owned(), |value| format!("{value:.0}%")))
                .text_size(px(13.0))
                .font_family("monospace")
                .text_color(move || theme().foreground),
        )
}

fn host_cpu_tone(pct: Option<f32>) -> AdaptiveColor {
    match pct {
        None => theme().muted_foreground,
        Some(value) if value >= 85.0 => theme().destructive,
        Some(value) if value >= 65.0 => theme().color("warning").unwrap_or(theme().destructive),
        Some(_) => ui::chart_color(1),
    }
}

fn host_heat_alpha(pct: Option<f32>) -> (f32, f32, f32) {
    let load = pct.unwrap_or(0.0).clamp(0.0, 100.0) / 100.0;
    let scale = if pct.is_some() { 1.0 } else { 0.35 };
    (
        (0.08 + 0.10 * load) * scale,
        (0.15 + 0.27 * load) * scale,
        (0.30 + 0.45 * load) * scale,
    )
}

fn heat_legend() -> impl IntoElement {
    let segment = |tone: AdaptiveColor, opacity: f32| {
        view().h(px(4.0)).flex_1().bg(move || tone.opacity(opacity))
    };
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(meta_text("0 %"))
        .child(segment(ui::chart_color(1), 0.35))
        .child(segment(ui::chart_color(1), 0.70))
        .child(segment(
            theme()
                .color("warning")
                .unwrap_or_else(|| ui::chart_color(1)),
            0.70,
        ))
        .child(segment(theme().destructive, 0.85))
        .child(meta_text("100 %"))
}

fn cpu_card(state: FeedState, history: HistorySignal) -> impl IntoElement {
    let stats = state.stats;
    let cpu_pct = move || stats.with(|s| s.as_ref().and_then(|s| s.cpu_pct).unwrap_or(0.0) as f32);
    let tone = move || pressure_tone(cpu_pct(), ui::chart_color(1));
    let mhz_text = move || {
        stats.with(|s| {
            s.as_ref()
                .and_then(|s| s.cpu_mhz)
                .map_or_else(|| "–".to_owned(), |mhz| format!("{:.2} GHz", mhz / 1000.0))
        })
    };
    let load_text = move || {
        stats.with(|s| {
            s.as_ref().and_then(|s| s.load_avg).map_or_else(
                || "Carga –".to_owned(),
                |l| format!("Carga {:.2} · {:.2} · {:.2}", l[0], l[1], l[2]),
            )
        })
    };
    let cores_trailing = move || {
        stats.with(|s| {
            s.as_ref()
                .map_or_else(|| "–".to_owned(), |s| format!("{} núcleos", s.core_count))
        })
    };
    let waiting = move || stats.with(|s| s.as_ref().is_some_and(|s| s.cpu_pct.is_none()));
    let card = ui::glass_card(
        view()
            .flex_col()
            .gap_3()
            .child(card_title("CPU del guest", meta_text(cores_trailing)))
            .child(
                when(
                    move || stats.with(|s| s.is_some()),
                    move || {
                        view()
                            .flex_col()
                            .gap_3()
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_4()
                                    .child(ui::ring_gauge_sized(cpu_pct, tone, 92.0))
                                    .child(
                                        view()
                                            .flex_col()
                                            .gap_1()
                                            .flex_1()
                                            .child(meta_text("Frecuencia"))
                                            .child(
                                                text(mhz_text)
                                                    .text_size(px(18.0))
                                                    .font_family("monospace")
                                                    .text_color(move || theme().foreground),
                                            )
                                            .child(meta_text(load_text))
                                            .child(when(waiting, || {
                                                text("Tomando la segunda muestra de /proc/stat…")
                                                    .text_size(px(12.0))
                                                    .text_color(move || theme().muted_foreground)
                                            })),
                                    ),
                            )
                            .child(ui::sparkline(
                                move || history.get(),
                                SparkKind::Cpu,
                                tone,
                                34.0,
                            ))
                    },
                )
                .otherwise(move || guest_empty(state, "Sin lectura de /proc/stat del guest.")),
            ),
    );
    info_card(
        "CPU del guest",
        "Porcentaje global de CPU del guest (uProot) a partir del delta de /proc/stat, frecuencia media y load average de 1/5/15 min.",
        "Agente del guest (proc/watch → /proc/stat, /proc/cpuinfo, /proc/loadavg), con el feed a 1 s visible / 10 s oculto; el sparkline sale del historial de 60 s del monitor (1 muestra/s).",
        "Es la CPU vista dentro del contenedor guest, no la del dispositivo completo. El % global va de 0 a 100; el % de un proceso puede superar 100 porque es relativo a un núcleo.",
        card,
        ui::no_extra(),
    )
}

fn mem_used_pct(m: arpia_core::agent::GuestMemory) -> f32 {
    if m.total_kb == 0 {
        0.0
    } else {
        (m.total_kb.saturating_sub(m.available_kb) as f64 / m.total_kb as f64 * 100.0) as f32
    }
}

fn memory_card(state: FeedState, history: HistorySignal) -> impl IntoElement {
    let memory = state.memory;
    let used_pct = move || memory.with(|m| m.map_or(0.0, mem_used_pct));
    let tone = move || pressure_tone(used_pct(), ui::chart_color(2));
    let used_text = move || {
        memory.with(|m| {
            m.map_or_else(
                || "–".to_owned(),
                |m| ui::format_kb(m.total_kb.saturating_sub(m.available_kb)),
            )
        })
    };
    let total_text =
        move || memory.with(|m| m.map_or_else(|| "–".to_owned(), |m| ui::format_kb(m.total_kb)));
    let available_text = move || {
        memory.with(|m| {
            m.map_or_else(
                || "–".to_owned(),
                |m| format!("{} disponibles", ui::format_kb(m.available_kb)),
            )
        })
    };
    let swap_text = move || {
        memory.with(|m| {
            m.and_then(|m| {
                (m.swap_total_kb > 0).then(|| {
                    let used = m.swap_total_kb.saturating_sub(m.swap_free_kb);
                    format!(
                        "Swap {} usados de {}",
                        ui::format_kb(used),
                        ui::format_kb(m.swap_total_kb)
                    )
                })
            })
            .unwrap_or_else(|| "Swap no configurado".to_owned())
        })
    };
    let card = ui::glass_card(
        view()
            .flex_col()
            .gap_3()
            .child(card_title(
                "Memoria del guest",
                meta_text(move || format!("{:.0}% usada", used_pct())),
            ))
            .child(
                when(
                    move || memory.with(|m| m.is_some()),
                    move || {
                        view()
                            .flex_col()
                            .gap_3()
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_4()
                                    .child(ui::ring_gauge_sized(used_pct, tone, 92.0))
                                    .child(
                                        view()
                                            .flex_col()
                                            .gap_1()
                                            .flex_1()
                                            .child(meta_text("Usada / total"))
                                            .child(
                                                text(move || {
                                                    format!("{} / {}", used_text(), total_text())
                                                })
                                                .text_size(px(18.0))
                                                .font_family("monospace")
                                                .text_color(move || theme().foreground),
                                            )
                                            .child(meta_text(available_text))
                                            .child(meta_text(swap_text)),
                                    ),
                            )
                            .child(ui::meter_bar(used_pct, tone, 8.0))
                            .child(ui::sparkline(
                                move || history.get(),
                                SparkKind::Memory,
                                tone,
                                34.0,
                            ))
                    },
                )
                .otherwise(move || guest_empty(state, "Sin lectura de /proc/meminfo del guest.")),
            ),
    );
    info_card(
        "Memoria del guest",
        "RAM usada, disponible y total del guest según /proc/meminfo (usada = total − disponible), más swap si está configurado. El arco y el sparkline muestran el % usado en los últimos 60 s.",
        "/proc/meminfo leído por el agente del guest con el feed (1 s visible / 10 s oculto); el historial lo arma el monitor con una muestra por segundo y la UI publica cada 2 s.",
        "No incluye la RAM del host Android ni la caché reclamable: «disponible» es la estimación MemAvailable del kernel. La swap solo aparece si el guest la tiene montada.",
        card,
        ui::no_extra(),
    )
}

fn thermal_tone(level: Option<ThermalLevel>) -> AdaptiveColor {
    match level {
        Some(ThermalLevel::Normal) => ui::chart_color(1),
        Some(ThermalLevel::Warm) => theme().color("warning").unwrap_or(theme().destructive),
        Some(ThermalLevel::Hot) => ui::chart_color(5),
        Some(ThermalLevel::Critical) => theme().destructive,
        None => theme().muted_foreground,
    }
}

fn thermal_badge(level: Option<ThermalLevel>) -> impl IntoElement {
    let (tone, label) = match level {
        Some(ThermalLevel::Normal) => (BadgeTone::Success, "Nominal"),
        Some(ThermalLevel::Warm) => (BadgeTone::Warning, "Tibio"),
        Some(ThermalLevel::Hot) => (BadgeTone::Warning, "Caliente"),
        Some(ThermalLevel::Critical) => (BadgeTone::Destructive, "Crítico"),
        None => (BadgeTone::Muted, "Sin lectura"),
    };
    ui::badge(tone, label)
}

fn thermal_zones_line(thermal: &ThermalSnapshot) -> String {
    let count = thermal.zones.len();
    let mut parts = Vec::new();
    if count > 0 {
        let hottest = thermal
            .hottest_zone
            .as_deref()
            .unwrap_or("zona más caliente");
        parts.push(format!("{count} zona{}", if count == 1 { "" } else { "s" }));
        parts.push(format!("más caliente: {hottest}"));
    } else if thermal.battery_temp_c.is_some() {
        parts.push("batería (BatteryManager)".to_owned());
    }
    if let Some(status) = thermal.android_status {
        let mut text = format!("estado Android: {}", status.label());
        if let Some(pressure) = thermal.android_thermal_pressure {
            let used = (pressure.clamp(0.0, 1.0) * 100.0).round() as i32;
            let margin = ((1.0 - pressure.clamp(0.0, 1.0)) * 100.0).round() as i32;
            text.push_str(&format!(" · presión térmica {used} % · margen {margin} %"));
        }
        parts.push(text);
    }
    if let Some(note) = thermal.note.as_deref().filter(|n| !n.is_empty()) {
        parts.push(note.to_owned());
    }
    parts.join(" · ")
}

fn thermal_card(snapshot: SnapshotSignal, history: HistorySignal) -> impl IntoElement {
    let temp = move || snapshot.with(|s| s.host.thermal.reading_c());
    let level = move || snapshot.with(|s| s.host.thermal.level());
    let tone = move || thermal_tone(level());
    let card = ui::glass_card(
        view()
            .flex_col()
            .gap_3()
            .child(card_title("Térmico", thermal_badge(level())))
            .child(
                when(
                    move || temp().is_some(),
                    move || {
                        view()
                            .flex_col()
                            .gap_3()
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .child(icon_disc(IconName::Thermometer, tone))
                                    .child(
                                        view()
                                            .flex_col()
                                            .gap_1()
                                            .flex_1()
                                            .child(
                                                text(move || {
                                                    temp().map_or_else(
                                                        || "–".to_owned(),
                                                        |t| format!("{t:.1} °C"),
                                                    )
                                                })
                                                .text_size(px(26.0))
                                                .font_family("monospace")
                                                .text_color(tone),
                                            )
                                            .child(
                                                text(move || {
                                                    snapshot.with(|s| {
                                                        thermal_zones_line(&s.host.thermal)
                                                    })
                                                })
                                                .text_size(px(12.0))
                                                .text_color(move || theme().muted_foreground),
                                            ),
                                    ),
                            )
                            .child(ui::thermal_gauge(move || {
                                snapshot.with(|s| s.host.thermal.reading_c())
                            }))
                            .child(
                                view()
                                    .flex_row()
                                    .justify_between()
                                    .child(meta_text("20 °C"))
                                    .child(meta_text("85 °C")),
                            )
                            .child(ui::sparkline(
                                move || history.get(),
                                SparkKind::Thermal,
                                tone,
                                34.0,
                            ))
                            .child(
                                view()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(meta_text("Batería"))
                                    .child(meta_text(move || {
                                        snapshot.with(|s| battery_line(&s.host.battery))
                                    }))
                                    .child(meta_text(move || {
                                        snapshot.with(|s| battery_power_line(&s.host.battery))
                                    })),
                            )
                    },
                )
                .otherwise(move || thermal_empty(snapshot)),
            ),
    );
    info_card(
        "Temperatura del dispositivo",
        "Temperatura más caliente legible y su nivel. Con zonas de /sys/class/thermal: Normal <45 °C, Tibio 45–60 °C, Caliente 60–75 °C y Crítico ≥75 °C. Si SELinux las bloquea, se usa la temperatura de la batería (Normal <40, Tibio 40–45, Caliente 45–55, Crítico ≥55), el estado térmico de Android y su presión térmica (0 % = lejos del umbral, margen 100 %; 100 % = umbral severo). La barra marca dónde cae la lectura, el sparkline guarda 60 s y la fila inferior resume batería.",
        "El monitor del engine (hilo propio) se pausa con el panel oculto; los sensores lentos (térmica y batería) se leen cada 5 s: thermal_zone*/temp y, en Android, BatteryManager (JNI) y AThermalManager (NDK API 30+) cuando sysfs no responde; aquí solo se pinta.",
        "Los umbrales son de la interfaz, no una política del fabricante. La temperatura de la batería no es la del SoC. Si ninguna fuente responde, se muestra «No disponible» con el motivo y nunca se inventa una lectura. El guest comparte el kernel del host.",
        card,
        ui::no_extra(),
    )
}

fn thermal_empty(snapshot: SnapshotSignal) -> impl IntoElement {
    let note = move || {
        snapshot.with(|s| {
            s.host
                .thermal
                .note
                .clone()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| {
                    "El dispositivo no expuso /sys/class/thermal o SELinux bloqueó la lectura."
                        .to_owned()
                })
        })
    };
    let title = move || {
        snapshot.with(|s| {
            if s.host.thermal.android_status.is_some() {
                "Sin temperatura legible".to_owned()
            } else {
                "No disponible".to_owned()
            }
        })
    };
    let subtitle = move || {
        snapshot.with(|s| {
            let thermal = &s.host.thermal;
            let mut parts = Vec::new();
            if let Some(status) = thermal.android_status {
                parts.push(format!("Estado térmico Android: {}", status.label()));
            }
            if let Some(pressure) = thermal.android_thermal_pressure {
                let used = (pressure.clamp(0.0, 1.0) * 100.0).round() as i32;
                let margin = ((1.0 - pressure.clamp(0.0, 1.0)) * 100.0).round() as i32;
                parts.push(format!("presión térmica {used} % · margen {margin} %"));
            }
            if parts.is_empty() {
                "Sin lectura térmica del host".to_owned()
            } else {
                parts.join(" · ")
            }
        })
    };
    view()
        .flex_col()
        .gap_2()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .child(icon_disc(
                    IconName::Thermometer,
                    move || thermal_tone(snapshot.with(|s| s.host.thermal.level())),
                ))
                .child(
                    view()
                        .flex_col()
                        .gap_1()
                        .child(
                            text(title)
                                .text_size(px(20.0))
                                .text_color(move || theme().muted_foreground),
                        )
                        .child(meta_text(subtitle)),
                ),
        )
        .child(
            text(note)
                .text_size(px(12.0))
                .text_color(move || theme().muted_foreground),
        )
        .child(
            text("No se inventa una lectura; el guest comparte el kernel del host, así que la temperatura sería la del dispositivo.")
                .text_size(px(12.0))
                .text_color(move || theme().muted_foreground),
        )
}

fn conn_tone(conn: Connectivity) -> AdaptiveColor {
    match conn {
        Connectivity::Online => theme().color("success").unwrap_or(ui::chart_color(1)),
        Connectivity::Checking => ui::chart_color(2),
        Connectivity::Pending => theme().muted_foreground,
        Connectivity::Offline | Connectivity::NoInternet => {
            theme().color("warning").unwrap_or(theme().destructive)
        }
    }
}

fn network_icon(link: LinkKind, conn: Connectivity) -> IconName {
    if link == LinkKind::Offline || conn == Connectivity::Offline {
        IconName::WifiOff
    } else {
        match link {
            LinkKind::Wifi => IconName::Wifi,
            LinkKind::Cellular => IconName::Signal,
            _ => IconName::Globe,
        }
    }
}

fn network_icon_disc(snapshot: SnapshotSignal) -> impl IntoElement {
    let tone = move || conn_tone(snapshot.with(|s| s.connectivity));
    let icon = move || snapshot.with(|s| network_icon(s.network.link, s.connectivity));
    view()
        .w(px(44.0))
        .h(px(44.0))
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(move || theme().radius)
        .bg(move || tone().opacity(0.16))
        .text_color(tone)
        .child(
            when(
                move || icon() == IconName::Wifi,
                || ui::icon(IconName::Wifi, 22.0),
            )
            .otherwise(move || {
                when(
                    move || icon() == IconName::WifiOff,
                    || ui::icon(IconName::WifiOff, 22.0),
                )
                .otherwise(move || {
                    when(
                        move || icon() == IconName::Signal,
                        || ui::icon(IconName::Signal, 22.0),
                    )
                    .otherwise(|| ui::icon(IconName::Globe, 22.0))
                })
            }),
        )
}

fn network_detail(snapshot: &PanelSnapshot) -> String {
    let probe = &snapshot.probe;
    let endpoint = if probe.endpoint.is_empty() {
        "sonda sin endpoint".to_owned()
    } else {
        probe.endpoint.clone()
    };
    match snapshot.connectivity {
        Connectivity::Online => match probe.latency_ms {
            Some(ms) => format!("{ms} ms · {endpoint}"),
            None => format!("Sonda {} · {endpoint}", probe.state.label()),
        },
        Connectivity::Checking => format!("Sonda en curso · {endpoint}"),
        Connectivity::NoInternet => format!("Sonda {} · {endpoint}", probe.state.label()),
        Connectivity::Offline => "Sin enlace de red".to_owned(),
        Connectivity::Pending => "Esperando la primera sonda…".to_owned(),
    }
}

fn age_label(age_ms: u64) -> String {
    if age_ms < 1_000 {
        "ahora".to_owned()
    } else if age_ms < 60_000 {
        format!("hace {} s", age_ms / 1_000)
    } else if age_ms < 3_600_000 {
        format!("hace {} min", age_ms / 60_000)
    } else {
        format!("hace {} h", age_ms / 3_600_000)
    }
}

fn network_probe_line(snapshot: SnapshotSignal) -> impl IntoElement {
    meta_text(move || {
        snapshot.with(|s| {
            let age = if s.probe.checked_at_ms > 0 {
                let now = s.host.sampled_at_ms.max(s.probe.checked_at_ms);
                age_label(now.saturating_sub(s.probe.checked_at_ms))
            } else {
                "sin sonda".to_owned()
            };
            let latency = s
                .probe
                .latency_ms
                .map_or_else(|| "–".to_owned(), |ms| format!("{ms} ms"));
            let detail = s
                .probe
                .detail
                .as_deref()
                .filter(|d| !d.is_empty())
                .map(|d| format!(" · {d}"))
                .unwrap_or_default();
            format!(
                "Sonda {} · {age} · {latency}{detail}",
                s.probe.state.label()
            )
        })
    })
}

fn network_checking_row() -> impl IntoElement {
    // Indicador estático: tres segmentos mientras la sonda está activa.
    // Sin spinner a 60 Hz cuando la sonda espera respuesta.
    let segment = || view().w(px(6.0)).h(px(4.0)).bg(move || ui::chart_color(2));
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_1()
                .child(segment())
                .child(segment())
                .child(segment()),
        )
        .child(
            text("Comprobando salida a internet…")
                .text_size(px(12.0))
                .text_color(move || theme().muted_foreground),
        )
}

fn network_card(snapshot: SnapshotSignal, mon: Arc<PanelMonitor>) -> impl IntoElement {
    let probe_extra = view().flex_col().gap_2().w_full().child(
        ui::button(
            ButtonVariant::Secondary,
            ButtonSize::Sm,
            "Comprobar salida ahora",
        )
        .icon(IconName::Gauge)
        .on_press(move || mon.request_probe())
        .build(),
    );
    let link_label = move || snapshot.with(|s| s.network.link.label());
    let card = ui::glass_card(
        view()
            .flex_col()
            .gap_3()
            .child(card_title(
                "Red e internet",
                ui::badge(BadgeTone::Muted, link_label()),
            ))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(network_icon_disc(snapshot))
                    .child(
                        view()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .child(
                                text(move || snapshot.with(|s| s.connectivity.label()))
                                    .text_size(px(22.0))
                                    .text_color(move || {
                                        conn_tone(snapshot.with(|s| s.connectivity))
                                    }),
                            )
                            .child(meta_text(move || snapshot.with(|s| network_detail(s)))),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(when(
                        move || snapshot.with(|s| s.network.expensive),
                        || ui::badge(BadgeTone::Warning, "Red medida"),
                    ))
                    .child(when(
                        move || snapshot.with(|s| s.network.data_saver),
                        || ui::badge(BadgeTone::Info, "Ahorro de datos"),
                    ))
                    .child(when(
                        move || {
                            snapshot.with(|s| {
                                !s.network.expensive
                                    && !s.network.data_saver
                                    && s.network.link != LinkKind::Offline
                            })
                        },
                        move || {
                            ui::badge(
                                BadgeTone::Muted,
                                if snapshot.with(|s| s.network.link == LinkKind::Unknown) {
                                    "Enlace sin detectar"
                                } else {
                                    "Sin restricción"
                                },
                            )
                        },
                    )),
            )
            .child(network_probe_line(snapshot))
            .child(when(
                move || snapshot.with(|s| s.connectivity == Connectivity::Checking),
                network_checking_row,
            ))
            .child(
                text("Sonda TCP ligera a 1.1.1.1:443 (fallback 8.8.8.8:53); no usa DNS ni HTTP.")
                    .text_size(px(12.0))
                    .text_color(move || theme().muted_foreground),
            ),
    );
    info_card(
        "Red e internet",
        "Modo de enlace que reporta NSH (Wi-Fi, datos móviles, Ethernet, otra red o sin conexión), conectividad efectiva, latencia de la sonda TCP y flags de red medida / ahorro de datos.",
        "ambient::network() de NSH (reactivo) se empuja al monitor del engine; la sonda corre en un hilo propio al abrir el panel, al cambiar el enlace y cada 30 s. El botón «Comprobar salida ahora» la dispara a mano.",
        "La sonda hace un handshake TCP sin DNS ni HTTP: indica ruta a internet, no que un servidor concreto responda. «Sin comprobar» no es lo mismo que sin red; el modo de enlace lo da el sistema y puede no distinguir VPN.",
        card,
        probe_extra,
    )
}

fn monitor_badge() -> impl IntoElement {
    when(
        move || perf_stats().is_some(),
        || ui::badge(BadgeTone::Success, "midiendo"),
    )
    .otherwise(|| {
        when(fps_enabled, || {
            ui::badge(BadgeTone::Warning, "esperando lectura")
        })
        .otherwise(|| ui::badge(BadgeTone::Muted, "no disponible"))
    })
}

fn interface_card() -> impl IntoElement {
    let card = ui::glass_card(
        view()
            .flex_col()
            .gap_3()
            .child(card_title("Interfaz (NSH)", monitor_badge()))
            .child(when(move || perf_stats().is_some(), interface_body).otherwise(interface_empty)),
    );
    info_card(
        "Interfaz (NSH)",
        "FPS que NSH está dibujando (frames con cambios), tasa de refresco de la pantalla, % de frames descartados y RSS del proceso Arpía.",
        "perf_stats() de NSH 0.11.1; el monitor de rendimiento se enciende solo con el panel visible (set_fps_enabled / set_fps_mode) y se apaga al salir.",
        "En reposo los FPS leen bajos porque solo cuentan frames con cambios; no es lentitud. La memoria es el RSS del proceso de la app, no la RAM del guest.",
        card,
        ui::no_extra(),
    )
}

fn interface_empty() -> impl IntoElement {
    view().items_center().py_4().child(
        text(move || {
            if fps_enabled() {
                "Esperando la primera lectura del monitor de NSH… (~1 s)"
            } else {
                "El monitor de rendimiento de NSH no está disponible en este dispositivo."
            }
        })
        .text_size(px(13.0))
        .text_color(move || theme().muted_foreground),
    )
}

fn interface_body() -> impl IntoElement {
    let dropped = move || perf_stats().map_or(0.0, |s| s.dropped.0 * 100.0);
    let tone = move || {
        let value = dropped();
        if value >= 10.0 {
            theme().destructive
        } else if value >= 2.0 {
            theme().color("warning").unwrap_or(theme().destructive)
        } else {
            ui::chart_color(3)
        }
    };
    view()
        .flex_col()
        .gap_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .child(
                    text(move || {
                        perf_stats().map_or_else(|| "–".to_owned(), |s| format!("{:.0}", s.fps))
                    })
                    .text_size(px(32.0))
                    .font_family("monospace")
                    .text_color(move || theme().foreground),
                )
                .child(
                    view()
                        .flex_col()
                        .gap_1()
                        .child(meta_text("FPS"))
                        .child(meta_text(move || {
                            perf_stats().map_or_else(
                                || "Refresco –".to_owned(),
                                |s| {
                                    s.refresh_rate.map_or_else(
                                        || "Refresco –".to_owned(),
                                        |hz| format!("Refresco {hz:.0} Hz"),
                                    )
                                },
                            )
                        })),
                ),
        )
        .child(
            view()
                .flex_col()
                .gap_1()
                .child(meta_text(move || {
                    format!("Frames descartados {:.1} %", dropped())
                }))
                .child(ui::meter_bar(dropped, tone, 6.0)),
        )
        .child(meta_text(move || {
            perf_stats().map_or_else(
                || "Memoria de Arpía (RSS): –".to_owned(),
                |s| {
                    s.memory.map_or_else(
                        || "Memoria de Arpía (RSS): –".to_owned(),
                        |bytes| format!("Memoria de Arpía (RSS): {}", ui::format_bytes(bytes)),
                    )
                },
            )
        }))
        .child(
            text(
                "FPS cuenta frames con cambios: en reposo lee bajo. La memoria es RSS del proceso.",
            )
            .text_size(px(12.0))
            .text_color(move || theme().muted_foreground),
        )
}

fn cores_card(state: FeedState) -> impl IntoElement {
    let stats = state.stats;
    let trailing = move || {
        stats.with(|s| {
            s.as_ref()
                .map_or_else(|| "–".to_owned(), |s| format!("{} núcleos", s.core_count))
        })
    };
    let body = when(
        move || stats.with(|s| s.as_ref().is_some_and(|s| s.core_count > 0)),
        move || cores_body(state),
    )
    .otherwise(move || guest_empty(state, "Sin lectura de núcleos en /proc/stat."));
    let card = ui::glass_card(
        view()
            .flex_col()
            .gap_3()
            .child(card_title("Núcleos", meta_text(trailing)))
            .child(body),
    );
    info_card(
        "Núcleos del guest",
        "Uso por núcleo (0–100 %) calculado con el delta de cada línea cpuN de /proc/stat. Cada barra se colorea según la presión (normal, ≥65 % atención, ≥85 % alerta).",
        "Agente del guest (proc/watch), muestras cada 1 s con el panel visible (10 s oculto); la gráfica de historial guarda el global y cada núcleo durante 60 s.",
        "El guest ve los mismos núcleos del dispositivo; el porcentaje es tiempo de CPU del núcleo, no frecuencia ni temperatura.",
        card,
        ui::no_extra(),
    )
}

fn cores_body(state: FeedState) -> impl IntoElement {
    let stats = state.stats;
    let waiting = when(
        move || stats.with(|s| s.as_ref().is_some_and(|s| s.per_core_pct.is_empty())),
        || {
            text("Midiendo el primer intervalo de CPU…")
                .text_size(px(12.0))
                .text_color(move || theme().muted_foreground)
        },
    );
    let bars = list(
        move || stats.with(|s| s.as_ref().map_or(0, |s| s.per_core_pct.len())),
        move |at| {
            let idx = at.index();
            let pct = computed(move || {
                stats.with(|s| {
                    s.as_ref()
                        .and_then(|s| s.per_core_pct.get(idx))
                        .copied()
                        .unwrap_or(0.0) as f32
                })
            });
            core_row(idx, pct)
        },
    )
    .keys(move || {
        (0..stats.with(|s| s.as_ref().map_or(0, |s| s.per_core_pct.len()))).collect::<Vec<_>>()
    })
    .estimated_item_size(px(24.0))
    .viewport(ListViewport::Parent)
    .separator(|| view().h(px(1.0)).bg(move || theme().border.opacity(0.5)));
    view().flex_col().gap_2().child(waiting).child(bars)
}

fn core_row(idx: usize, pct: Memo<f32>) -> impl IntoElement {
    let tone = move || pressure_tone(pct.get(), ui::chart_color(1));
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .py_1()
        .child(
            text(format!("c{idx}"))
                .w(px(28.0))
                .text_size(px(12.0))
                .font_family("monospace")
                .text_color(move || theme().muted_foreground),
        )
        .child(
            view()
                .flex_1()
                .child(ui::meter_bar(move || pct.get(), tone, 6.0)),
        )
        .child(
            text(move || format!("{:.0}%", pct.get()))
                .w(px(40.0))
                .text_right()
                .text_size(px(12.0))
                .font_family("monospace")
                .text_color(move || theme().muted_foreground),
        )
}

fn cpu_history_card(history: HistorySignal, pulse: AnimatedValue) -> impl IntoElement {
    let samples = move || format!("{}/60 muestras", history.with(|h| h.len()));
    let card = ui::glass_card(
        view()
            .flex_col()
            .gap_3()
            .child(card_title(
                "Historial de CPU · 60 s",
                meta_text(samples),
            ))
            .child(ui::history_chart(move || history.get(), pulse, 180.0))
            .child(meta_text("Global 0–100 % · columnas de 2 px · 1 muestra/s"))
            .child(
                text("Cada columna es una muestra de la CPU global del guest; los núcleos se ven en las mini-barras del host y en Núcleos. El eje X son 60 s y el eje Y 0–100 %.")
                    .text_size(px(12.0))
                    .text_color(move || theme().muted_foreground),
            ),
    );
    info_card(
        "Historial de CPU · 60 s",
        "Serie temporal de los últimos 60 s: uso global del guest, una muestra por segundo, dibujada como columnas verticales de 2 px sin área ni suavizado.",
        "El monitor del engine (hilo propio) muestrea el host cada 1 s con el panel visible (en pausa oculto), pide /proc/stat del guest con el feed (1 s visible / 10 s oculto) y guarda un anillo de 60 muestras a 1/s; la UI publica las novedades cada 2 s (2 columnas) y la gráfica se dibuja en canvas NSH.",
        "Solo guarda 60 s y se reinicia al reabrir la app; la primera muestra tras conectar puede quedar vacía hasta tener delta. El detalle por núcleo está en las mini-barras del host y en Núcleos.",
        card,
        ui::no_extra(),
    )
}

fn bottom_grid(
    snapshot: SnapshotSignal,
    events: EventsSignal,
    mon: Arc<PanelMonitor>,
) -> impl IntoElement {
    let cols = move || -> u16 {
        if horizontal_size_class() == SizeClass::Compact || window().width.0 < 900.0 {
            1
        } else {
            2
        }
    };
    view()
        .w_full()
        .flex_col()
        .gap_3()
        .child(device_info_card(snapshot))
        .child(
            view()
                .w_full()
                .grid()
                .grid_cols(cols)
                .gap_3()
                .child(events_card(snapshot, events))
                .child(diagnostics_card(snapshot, mon)),
        )
}

fn info_row(label: &'static str, value: impl IntoReactive<SharedString>) -> impl IntoElement {
    view()
        .flex_col()
        .gap_1()
        .min_w(px(0.0))
        .child(
            text(label)
                .text_size(px(11.0))
                .text_color(move || theme().muted_foreground),
        )
        .child(
            text(value)
                .text_size(px(13.0))
                .text_color(move || theme().foreground),
        )
}

fn device_name(d: &HostDeviceInfo) -> String {
    let mut parts = Vec::new();
    if let Some(manufacturer) = d.manufacturer.as_deref() {
        parts.push(manufacturer.to_owned());
    }
    if let Some(model) = d.model.as_deref() {
        parts.push(model.to_owned());
    }
    let mut out = if parts.is_empty() {
        "No reportado".to_owned()
    } else {
        parts.join(" ")
    };
    if let Some(hardware) = d.hardware.as_deref() {
        out.push_str(&format!(" · {hardware}"));
    }
    out
}

fn platform_line(d: &HostDeviceInfo) -> String {
    if os().name() == "android" {
        d.android_sdk.map_or_else(
            || {
                let (major, _) = os_version();
                format!("Android API {major}")
            },
            |sdk| format!("Android API {sdk}"),
        )
    } else {
        let (major, minor) = os_version();
        format!("{} {major}.{minor}", os().name())
    }
}

fn app_line() -> String {
    match app_info() {
        Some(info) => {
            let name = info.name.unwrap_or_else(|| "Arpía".to_owned());
            match info.id {
                Some(id) => format!("{name} · {id}"),
                None => name,
            }
        }
        None => "Arpía".to_owned(),
    }
}

fn app_version_line() -> String {
    match app_info() {
        Some(info) => {
            let version = info.version.unwrap_or_else(|| "–".to_owned());
            let build = info.build.map_or_else(|| "–".to_owned(), |b| b.to_string());
            let channel = if info.development {
                " · desarrollo"
            } else {
                ""
            };
            format!("{version} · build {build}{channel}")
        }
        None => "No disponible".to_owned(),
    }
}

fn locale_line() -> String {
    let settings = locale_settings();
    format!(
        "{} · {}",
        settings.languages.first().as_str(),
        settings.time_zone.as_str()
    )
}

fn temperature_unit_label() -> String {
    match locale_settings().temperature_unit.name() {
        "fahrenheit" => "Fahrenheit (°F)",
        _ => "Celsius (°C)",
    }
    .to_owned()
}

fn lifecycle_label() -> String {
    match lifecycle() {
        Lifecycle::Active => "activa",
        Lifecycle::Inactive => "inactiva",
        Lifecycle::Background => "segundo plano",
    }
    .to_owned()
}

fn window_line() -> String {
    let size = window();
    format!("{:.0} × {:.0} pt", size.width.0, size.height.0)
}

fn display_line() -> String {
    let mut out = format!("{:.2}× px · fuente {:.2}×", pixel_ratio(), font_scale());
    if let Some(hz) = perf_stats().and_then(|s| s.refresh_rate) {
        out.push_str(&format!(" · {hz:.0} Hz"));
    }
    out.push_str(&format!(" · {:?}", idiom()));
    out
}

fn uptime_line(seconds: Option<f64>) -> String {
    let Some(total) = seconds else {
        return "No disponible".to_owned();
    };
    let total = total.max(0.0) as u64;
    let days = total / 86_400;
    let hours = (total % 86_400) / 3_600;
    let minutes = (total % 3_600) / 60;
    if days > 0 {
        format!("{days} d {hours} h {minutes} min")
    } else if hours > 0 {
        format!("{hours} h {minutes} min")
    } else {
        format!("{minutes} min")
    }
}

fn battery_line(battery: &Option<arpia_engine::services::host_probe::BatteryStatus>) -> String {
    let Some(b) = battery else {
        return "No disponible".to_owned();
    };
    let mut parts = Vec::new();
    if let Some(pct) = b.capacity_pct {
        parts.push(format!("{pct} %"));
    }
    if let Some(status) = b.status.as_deref() {
        parts.push(status.to_owned());
    }
    if let Some(temp) = b.temp_c {
        parts.push(format!("{temp:.1} °C"));
    }
    if parts.is_empty() {
        "Disponible sin campos".to_owned()
    } else {
        parts.join(" · ")
    }
}

fn battery_power_line(
    battery: &Option<arpia_engine::services::host_probe::BatteryStatus>,
) -> String {
    let Some(b) = battery else {
        return "–".to_owned();
    };
    let mut parts = Vec::new();
    if let Some(voltage) = b.voltage_v {
        parts.push(format!("{voltage:.2} V"));
    }
    if let Some(power) = b.power_w {
        parts.push(format!("{power:.2} W"));
    }
    if parts.is_empty() {
        "No reportado".to_owned()
    } else {
        parts.join(" · ")
    }
}

fn guest_line(feed: &arpia_engine::services::panel_monitor::PanelFeedInfo) -> String {
    let agent = if feed.agent_version.is_empty() {
        "–".to_owned()
    } else {
        feed.agent_version.clone()
    };
    let rootfs = if feed.rootfs_id.is_empty() {
        "–".to_owned()
    } else {
        feed.rootfs_id.clone()
    };
    format!("Agente {agent} · rootfs {rootfs}")
}

fn device_info_card(snapshot: SnapshotSignal) -> impl IntoElement {
    let cols = move || -> u16 {
        if horizontal_size_class() == SizeClass::Compact {
            1
        } else {
            2
        }
    };
    let card = ui::glass_card(
        view()
            .flex_col()
            .gap_3()
            .child(card_title("Información del dispositivo", ui::no_extra()))
            .child(
                view()
                    .grid()
                    .grid_cols(cols)
                    .gap_x(px(18.0))
                    .gap_y(px(10.0))
                    .child(info_row(
                        "Dispositivo",
                        move || snapshot.with(|s| device_name(&s.host.device)),
                    ))
                    .child(info_row(
                        "Plataforma",
                        move || snapshot.with(|s| platform_line(&s.host.device)),
                    ))
                    .child(info_row(
                        "Kernel",
                        move || {
                            snapshot.with(|s| {
                                s.host
                                    .device
                                    .kernel
                                    .clone()
                                    .unwrap_or_else(|| "No disponible".to_owned())
                            })
                        },
                    ))
                    .child(info_row(
                        "Uptime del host",
                        move || snapshot.with(|s| uptime_line(s.host.uptime_s)),
                    ))
                    .child(info_row("Aplicación", app_line))
                    .child(info_row("Versión de Arpía", app_version_line))
                    .child(info_row("NSH", move || NSH_VERSION.to_owned()))
                    .child(info_row("Ventana", window_line))
                    .child(info_row("Pantalla", display_line))
                    .child(info_row("Idioma · zona", locale_line))
                    .child(info_row("Unidad térmica", temperature_unit_label))
                    .child(info_row("Ciclo de vida", lifecycle_label))
                    .child(info_row(
                        "Batería",
                        move || snapshot.with(|s| battery_line(&s.host.battery)),
                    ))
                    .child(info_row(
                        "Energía de batería",
                        move || snapshot.with(|s| battery_power_line(&s.host.battery)),
                    ))
                    .child(info_row(
                        "Invitado",
                        move || snapshot.with(|s| guest_line(&s.feed)),
                    )),
            )
            .child(
                text("Identidad y datos de plataforma leídos por NSH 0.11.1 y el host del engine; el invitado es el daemon del guest.")
                    .text_size(px(12.0))
                    .text_color(move || theme().muted_foreground),
            ),
    );
    info_card(
        "Información del dispositivo",
        "Identidad del equipo (fabricante/modelo/hardware/kernel), plataforma y API, versión de Arpía y NSH, ventana/densidad/fuente, idioma/zona/unidad térmica, ciclo de vida, batería, uptime e identidad del daemon del guest.",
        "ambient::app_info(), os(), os_version(), window(), pixel_ratio(), font_scale(), idiom(), lifecycle(), locale_settings() y perf_stats() de NSH; host_probe.rs del engine para dispositivo/kernel/batería/uptime; hello_ack del agente para versión/rootfs.",
        "Lo que el sistema no expone se muestra como «No disponible» o «No reportado». El modelo y el hardware solo se leen en Android; en escritorio pueden faltar. La batería se lee de /sys/class/power_supply o, si SELinux lo bloquea, de BatteryManager (Android).",
        card,
        ui::no_extra(),
    )
}

fn event_kind_label(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Feed => "feed",
        EventKind::Kill => "kill",
        EventKind::Thermal => "térmica",
        EventKind::Network => "red",
        EventKind::Probe => "sonda",
    }
}

fn event_kind_color(kind: EventKind) -> AdaptiveColor {
    match kind {
        EventKind::Feed => ui::chart_color(1),
        EventKind::Kill => theme().destructive,
        EventKind::Thermal => ui::chart_color(5),
        EventKind::Network => ui::chart_color(2),
        EventKind::Probe => ui::chart_color(3),
    }
}

fn events_card(snapshot: SnapshotSignal, events: EventsSignal) -> impl IntoElement {
    let expanded = signal(false);
    let list_view = each(
        move || {
            let limit = if expanded.get() { 10 } else { 4 };
            events.with(|e| e.recent(limit))
        },
        |event: &PanelEvent| (event.at_ms, event.kind.as_str(), event.text.clone()),
        move |event, _| {
            let kind = move || event.with(|e| e.kind);
            let body = move || event.with(|e| e.text.clone());
            let age = move || {
                let at = event.with(|e| e.at_ms);
                snapshot.with(|s| age_label(s.host.sampled_at_ms.saturating_sub(at)))
            };
            view()
                .flex_row()
                .items_start()
                .gap_2()
                .py_2()
                .border_b_1()
                .border_color(move || theme().border.opacity(0.5))
                .child(
                    view()
                        .mt(px(5.0))
                        .w(px(8.0))
                        .h(px(8.0))
                        .flex_none()
                        .rounded_full()
                        .bg(move || event_kind_color(kind())),
                )
                .child(
                    view()
                        .flex_col()
                        .gap_1()
                        .flex_1()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    text(move || event_kind_label(kind()))
                                        .text_size(px(11.0))
                                        .font_family("monospace")
                                        .text_color(move || event_kind_color(kind())),
                                )
                                .child(meta_text(age)),
                        )
                        .child(
                            text(body)
                                .text_size(px(12.0))
                                .text_color(move || theme().foreground),
                        ),
                )
        },
    );
    let empty = when(
        move || events.with(|e| e.is_empty()),
        || {
            text("Sin eventos todavía: aparecerán cuando el feed conecte, cambie la térmica, la red o termine una sonda.")
                .text_size(px(13.0))
                .text_color(move || theme().muted_foreground)
        },
    );
    let card = ui::glass_card(
        view()
            .flex_col()
            .gap_2()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        text("Eventos recientes")
                            .flex_1()
                            .text_size(px(14.0))
                            .text_color(move || theme().foreground),
                    )
                    .child(meta_text(move || {
                        format!("{} guardados", events.with(|e| e.len()))
                    }))
                    .child(
                        when(
                            move || expanded.get(),
                            move || {
                                ui::button(ButtonVariant::Ghost, ButtonSize::Sm, "Ver menos")
                                    .accessibility_label("Ver menos eventos")
                                    .on_press(move || expanded.set(false))
                                    .build()
                            },
                        )
                        .otherwise(move || {
                            ui::button(ButtonVariant::Ghost, ButtonSize::Sm, "Ver más")
                                .accessibility_label("Ver más eventos")
                                .on_press(move || expanded.set(true))
                                .build()
                        }),
                    )
                    .child(
                        view()
                            .flex_none()
                            .text_color(move || theme().muted_foreground)
                            .accessibility_elements_hidden(true)
                            .child(ui::icon(IconName::Info, 14.0)),
                    ),
            )
            .child(empty)
            .child(scroll().max_h(px(260.0)).child(list_view))
            .child(
                text("Transiciones del feed, kills, térmica, enlace y sonda; 4 visibles por defecto y hasta 10 al expandir (el JSON lleva todos).")
                    .text_size(px(12.0))
                    .text_color(move || theme().muted_foreground),
            ),
    );
    info_card(
        "Eventos recientes",
        "Registro acotado de cambios de estado del laboratorio: primera muestra y caídas del feed, kills, cambios de nivel térmico, cambios de enlace y resultado de la sonda (con latencia o error). Muestra los 4 más recientes y hasta 10 al expandir, con scroll interno.",
        "EventTracker del engine compara cada tick del monitor con el anterior y emite solo transiciones; el registro completo va en el JSON de diagnóstico.",
        "No es un log de sistema ni incluye errores de la app fuera del panel. Los tiempos se muestran relativos a la última lectura del host y se reinicia al reabrir la app.",
        card,
        ui::no_extra(),
    )
}

fn build_diagnostics(
    snapshot: &PanelSnapshot,
    measurement: Vec<PerfSample>,
    host_timings: HostTimings,
) -> PanelDiagnostics {
    let app = app_info();
    let locale = locale_settings();
    let perf = perf_stats();
    // El resumen del feed se lee fresco al copiar: `state.counts` solo se
    // actualiza con el drainer de 2 s cuando Recursos está visible.
    let summary = crate::processes::feed().summary();
    let host = snapshot.host.clone();
    let now = unix_ms();
    let age = if summary.loaded && summary.last_sample_ms > 0 {
        let base = now.max(host.sampled_at_ms);
        Some(base.saturating_sub(summary.last_sample_ms))
    } else {
        None
    };
    PanelDiagnostics {
        generated_at_ms: now,
        app_name: app.as_ref().and_then(|a| a.name.clone()),
        app_id: app.as_ref().and_then(|a| a.id.clone()),
        app_version: app.as_ref().and_then(|a| a.version.clone()),
        app_build: app.as_ref().and_then(|a| a.build),
        app_development: app.as_ref().is_some_and(|a| a.development),
        nsh_version: NSH_VERSION.to_owned(),
        platform: os().name().to_owned(),
        os_version: {
            let (major, minor) = os_version();
            format!("{major}.{minor}")
        },
        idiom: format!("{:?}", idiom()),
        lifecycle: lifecycle().name().to_owned(),
        language: locale.languages.first().as_str().to_owned(),
        time_zone: locale.time_zone.as_str().to_owned(),
        temperature_unit: locale.temperature_unit.name().to_owned(),
        window_pt: Some((window().width.0, window().height.0)),
        pixel_ratio: Some(pixel_ratio()),
        font_scale: Some(font_scale()),
        fps: perf.map(|s| s.fps),
        refresh_hz: perf.and_then(|s| s.refresh_rate),
        dropped_pct: perf.map(|s| s.dropped.0 * 100.0),
        interface_memory_bytes: perf.and_then(|s| s.memory),
        reduce_motion: reduce_motion(),
        measurement,
        probe_times_ms: snapshot.trace.probe_times_ms.clone(),
        host_sample_times_ms: snapshot.trace.host_sample_times_ms.clone(),
        sensor_sample_times_ms: snapshot.trace.sensor_sample_times_ms.clone(),
        host_timings,
        network: snapshot.network,
        connectivity: snapshot.connectivity,
        probe: snapshot.probe.clone(),
        host,
        guest_loaded: summary.loaded,
        guest_feed_error: summary.feed_error,
        guest_error: if summary.feed_error {
            "feed sin conexión".to_owned()
        } else {
            summary.last_kill.clone()
        },
        guest_reconnects: summary.reconnects,
        guest_last_sample_age_ms: age,
        guest_process_count: summary.process_count as usize,
        guest_active_processes: summary.active_processes,
        guest_memory: summary.memory,
        guest_stats: summary.stats,
        guest_last_kill: summary.last_kill,
        guest_agent_version: summary.agent_version,
        guest_rootfs_id: summary.rootfs_id,
        events: snapshot.events.all().iter().cloned().collect(),
    }
}

fn diagnostics_card(snapshot: SnapshotSignal, mon: Arc<PanelMonitor>) -> impl IntoElement {
    let copied = signal(false);
    let on_copy = move || {
        let perf_samples = mon.telemetry();
        let host_timings = mon.host_timings();
        let diag =
            snapshot.with(|s| build_diagnostics(s.as_ref(), perf_samples.clone(), host_timings));
        drop(set_clipboard_text(diag.to_json()));
        copied.set(true);
    };
    let title = view()
        .flex_row()
        .items_center()
        .gap_2()
        .accessible(true)
        .role(AccessibilityRole::Button)
        .label("Diagnóstico: ver qué incluye el JSON")
        .child(
            text("Diagnóstico")
                .flex_1()
                .text_size(px(14.0))
                .text_color(move || theme().foreground),
        )
        .child(
            view()
                .flex_none()
                .text_color(move || theme().muted_foreground)
                .accessibility_elements_hidden(true)
                .child(ui::icon(IconName::Info, 14.0)),
        );
    let title = ui::info_popover(
        "Diagnóstico JSON",
        "Instantánea serializable del laboratorio: app y NSH, plataforma, ventana, pantalla, red/sonda, host (térmica, batería, dispositivo, uptime), guest (memoria, stats, procesos, agente, rootfs), ventana de rendimiento de 30 s, marcas del monitor y eventos.",
        "Se arma en el momento de pulsar con el último snapshot del monitor y las señales del feed; lo serializa panel_report.rs del engine y se copia con ambient::set_clipboard_text.",
        "El JSON contiene datos del dispositivo (modelo, kernel, idioma) que no salen del equipo salvo que lo pegues tú. La copia depende del portapapeles del sistema.",
        title,
        ui::no_extra(),
    );
    ui::glass_card(
        view()
            .flex_col()
            .gap_3()
            .child(title)
            .child(
                text("JSON con app y NSH, plataforma, ventana, red y sonda, host/térmica/batería, guest, rendimiento de 30 s y cadencia del monitor. Se copia al portapapeles para pegarlo en un informe.")
                    .text_size(px(12.0))
                    .text_color(move || theme().muted_foreground),
            )
            .child(
                ui::button(
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    "Copiar diagnóstico JSON",
                )
                .icon(IconName::Copy)
                .on_press(on_copy)
                .build(),
            )
            .child(when(
                move || copied.get(),
                || {
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(ui::status_dot(
                            move || theme().color("success").unwrap_or(ui::chart_color(1)),
                            || false,
                        ))
                        .child(
                            text("Diagnóstico copiado al portapapeles")
                                .text_size(px(12.0))
                                .text_color(move || theme().muted_foreground),
                        )
                },
            )),
    )
}

#[cfg(test)]
mod tests {
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};

    use super::*;
    use arpia_engine::services::host_probe::{HostCpuSnapshot, HostCpuSource, HostSnapshot};

    fn snapshot_with(cores: Vec<CpuCore>, source: HostCpuSource) -> Arc<PanelSnapshot> {
        Arc::new(PanelSnapshot {
            host: HostSnapshot {
                cpu: HostCpuSnapshot {
                    cores: cores.clone(),
                    source,
                    note: None,
                },
                ..Default::default()
            },
            ..Default::default()
        })
    }

    /// La card real de CPU del host con su señal `host_cpu`: pulsar el
    /// botón actualiza núcleos, porcentajes, clúster y fuente.
    #[component]
    fn HostCpuHarness() -> impl IntoElement {
        let initial = vec![CpuCore {
            id: 0,
            pct: Some(12.0),
            cluster: CpuCluster::Little,
        }];
        let host_cpu = signal(initial.clone());
        let snapshot = signal(snapshot_with(initial, HostCpuSource::DirectProcStat));
        view()
            .flex_col()
            .child(host_cpu_card(host_cpu, snapshot))
            .child(
                ui::button(ButtonVariant::Secondary, ButtonSize::Sm, "Actualizar")
                    .on_press(move || {
                        let cores = vec![
                            CpuCore {
                                id: 2,
                                pct: Some(77.0),
                                cluster: CpuCluster::Big,
                            },
                            CpuCore {
                                id: 3,
                                pct: None,
                                cluster: CpuCluster::Big,
                            },
                        ];
                        host_cpu.set(cores.clone());
                        snapshot.set(snapshot_with(cores, HostCpuSource::UprootGuest));
                    })
                    .build(),
            )
    }

    #[test]
    fn host_cpu_signal_updates_heatmap() {
        let mut config = EngineConfig::new(windowed_root::<HostCpuHarness>());
        config.viewport = Size::new(Points(900.0), Points(700.0));
        let mut app = Headless::start(config).unwrap();
        app.first_render().unwrap();
        assert!(app.shows("c0"));
        assert!(app.shows("12%"));
        assert!(app.shows("1 núcleo · directo"));

        app.press("role:button[Actualizar]").unwrap();
        app.wait_for("text:c2").unwrap();
        assert!(app.shows("77%"));
        assert!(app.shows("c3"));
        assert!(app.shows("–"));
        assert!(app.shows("2 núcleos · uProot"));
        assert!(app.shows("Tomando la primera muestra de CPU del host…"));
    }
}
