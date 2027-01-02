//! El bloque de procesos del Panel de recursos (PLAN.md P1.2.4, data
//! source P1.3b; integrado al panel único en la Fase A). Conserva todo lo
//! validado en tablet: feed persistente (`ProcFeed`, el motor muestrea 1 s
//! visible / 10 s oculto), clasificación por clase (`RowKind`), contador de
//! activos y RAM, resultado del último kill, dos toques para matar y la
//! regla única [`ProcessRow::closable`] (solo guest vivos que no sean el
//! init). El resumen se refresca cada 2 s con el panel visible; las filas
//! solo se clonan al abrir el acordeón.
//!
//! Añade lo pedido para el panel:
//! - **Filtro por clase** (Todos/guest/app/daemon/uproot) y **orden**
//!   (CPU/RAM/Nombre descendente; empates por pid) con chips visibles y
//!   reversibles.
//! - **Barras planas** por fila: CPU con el color de la clase y RAM con
//!   `primary` (el valor numérico va al lado, la barra es apoyo).
//! - **Agregados por clase**: count, suma de CPU% y RSS, con dot de color.
//! - Filas **adaptativas**: Regular de una línea (columnas flexibles) y
//!   Compact de dos líneas con etiquetas CPU/RAM propias.
//! - La lista usa `ListViewport::Parent`: el scroll es el del panel (sin
//!   scroll anidado) y el listado virtualiza igual.

use std::cell::OnceCell;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use arpia_core::agent::{GuestMemory, GuestStats};
use arpia_engine::services::env::work_dir;
use arpia_engine::services::proc_feed::{ProcFeed, ProcessRow, RowKind};
use arpia_engine::services::process_view::{
    ClassAgg, ProcessSort, active_stats, class_aggs, class_index, visible_rows,
};
use nsh_base::{ButtonElement, button, theme};
use nsh_core::platform::Lifecycle;
use nsh_core::prelude::*;

use crate::ui::{self, ButtonSize, ButtonVariant, IconName};

/// El feed compartido: una conexión persistente; el motor marca el watch a
/// 1 s con el panel visible y 10 s oculto, con respawn y backoff propios.
static FEED: OnceLock<Arc<ProcFeed>> = OnceLock::new();

pub(crate) fn feed() -> Arc<ProcFeed> {
    FEED.get_or_init(|| ProcFeed::start(&work_dir())).clone()
}

thread_local! {
    /// `OnceCell` por hilo porque las señales NSH no son `Send`; el estado
    /// se crea una sola vez bajo `Owner::detached()` para que el drainer
    /// sobreviva a remontajes del panel y no se dupliquen intervalos.
    static FEED_STATE: OnceCell<FeedState> = const { OnceCell::new() };
}

/// El estado proyectado del feed en señales NSH: lo crea
/// [`start_feed`] una vez (el panel queda montado aunque esté oculto) y
/// lo consumen tanto el panel (CPU/RAM/stats) como el bloque de procesos.
#[derive(Clone, Copy)]
pub struct FeedState {
    /// Filas del guest + la fila propia de Arpía (pid 0), ordenadas por
    /// pid en el feed (el orden visible lo aplica el panel).
    pub rows: Signal<Vec<Arc<ProcessRow>>>,
    /// Último error de conexión/suscripción (vacío = sano).
    pub error: Signal<String>,
    /// `true` si el error es de conexión del feed (no un kill rechazado).
    pub feed_error: Signal<bool>,
    /// Resultado del último kill (visible hasta el siguiente).
    pub last_kill: Signal<String>,
    /// `true` cuando llegó el primer snapshot.
    pub loaded: Signal<bool>,
    /// Última lectura de `/proc/meminfo` del guest.
    pub memory: Signal<Option<GuestMemory>>,
    /// Últimas métricas globales del guest (`/proc/stat`, `/proc/loadavg`,
    /// frecuencia).
    pub stats: Signal<Option<GuestStats>>,
    /// Estado del acordeón de la lista, compartido entre cabecera y cuerpo.
    pub open: Signal<bool>,
    /// Resumen del feed: `(process_count, active_processes, active_ram_kb)`.
    pub counts: Signal<(u32, u32, u64)>,
}

/// Arranca el drainer del feed (2 s; solo refresca con el panel visible y la
/// app activa) y devuelve las señales que proyecta. Cada tick lee el
/// `summary()` ligero y escribe solo las señales que cambiaron; las filas
/// (que clonan `Arc<ProcessRow>`) solo se leen con el acordeón abierto.
pub fn start_feed(active: impl Fn() -> bool + Copy + 'static) -> FeedState {
    FEED_STATE.with(|cell| *cell.get_or_init(|| Owner::detached().run(move || init_feed(active))))
}

fn init_feed(active: impl Fn() -> bool + Copy + 'static) -> FeedState {
    let feed = feed();
    let feed_drainer = Arc::clone(&feed);
    let initial = feed.summary();
    let rows = signal(Vec::<Arc<ProcessRow>>::new());
    let error = signal(String::new());
    let feed_error = signal(false);
    let last_kill = signal(String::new());
    let loaded = signal(false);
    let version = signal(0_u64);
    let memory = signal(None::<GuestMemory>);
    let stats = signal(None::<GuestStats>);
    let open = signal(false);
    let counts = signal((
        initial.process_count,
        initial.active_processes,
        initial.active_ram_kb,
    ));

    set_interval(Duration::from_millis(2000), move || {
        if !active() || lifecycle() != Lifecycle::Active {
            return;
        }
        let summary = feed_drainer.summary();
        if summary.version == version.get_untracked() {
            return;
        }
        if error.get_untracked() != summary.error {
            error.set(summary.error);
        }
        if feed_error.get_untracked() != summary.feed_error {
            feed_error.set(summary.feed_error);
        }
        if last_kill.get_untracked() != summary.last_kill {
            last_kill.set(summary.last_kill);
        }
        if loaded.get_untracked() != summary.loaded {
            loaded.set(summary.loaded);
        }
        if memory.get_untracked() != summary.memory {
            memory.set(summary.memory);
        }
        if stats.get_untracked() != summary.stats {
            stats.set(summary.stats);
        }
        let next_counts = (
            summary.process_count,
            summary.active_processes,
            summary.active_ram_kb,
        );
        if counts.get_untracked() != next_counts {
            counts.set(next_counts);
        }
        if open.get_untracked() {
            let table = feed_drainer.table();
            rows.set(table.rows);
        }
        version.set(summary.version);
    });

    FeedState {
        rows,
        error,
        feed_error,
        last_kill,
        loaded,
        memory,
        stats,
        open,
        counts,
    }
}

/// Cuenta resumen derivada de las filas (mismo criterio que el summary del
/// engine: total de filas, activos sin zombies y suma de su RSS).
fn counts_from_rows(rows: &[Arc<ProcessRow>]) -> (u32, u32, u64) {
    let (active, ram_kb) = active_stats(rows);
    (rows.len() as u32, active, ram_kb)
}

/// Refresco inmediato al abrir el acordeón: la lista no se actualiza
/// mientras está cerrada, así que al mostrar se lee la tabla actual sin
/// esperar al tick de 2 s. Si el feed aún no cargó, conserva lo que hubiera
/// (permite harness con filas sintéticas).
fn refresh_rows(state: FeedState, feed: &ProcFeed) {
    let table = feed.table();
    if !table.loaded && table.rows.is_empty() {
        return;
    }
    let next_counts = counts_from_rows(&table.rows);
    state.rows.set(table.rows);
    if state.counts.get_untracked() != next_counts {
        state.counts.set(next_counts);
    }
}

/// El color de serie de cada clase (tokens `chart-1..4`): guest aqua,
/// app cielo, daemon violeta, uproot menta. Con el dot + el texto de la
/// clase, el color nunca es la única señal (DESIGN.md §5).
pub(crate) fn kind_color(kind: RowKind) -> AdaptiveColor {
    match kind {
        RowKind::Guest => ui::chart_color(1),
        RowKind::App => ui::chart_color(2),
        RowKind::Daemon => ui::chart_color(3),
        RowKind::Uproot => ui::chart_color(4),
    }
}

/// El bloque de procesos dentro del Panel de recursos: cabecera con
/// contador y controles (clase/orden), líneas de error/kill, tira de
/// agregados por clase, cabecera de columnas (Regular) y lista
/// virtualizada.
pub fn processes_block(state: FeedState) -> impl IntoElement {
    let FeedState {
        rows,
        error,
        feed_error,
        last_kill,
        loaded,
        memory,
        stats: _,
        open,
        counts,
    } = state;
    let feed = feed();
    let feed_for_error = Arc::clone(&feed);
    let feed_open = Arc::clone(&feed);
    let confirm = signal(None::<u32>);
    let expanded = signal(None::<u32>);
    let filter = signal(None::<RowKind>);
    let sort = signal(ProcessSort::Cpu);
    let compact = move || horizontal_size_class() == SizeClass::Compact;
    // Acordeón: `open` vive en FeedState (compartido); la lista virtualizada
    // solo se monta al abrirla y se refresca al momento desde el feed. En
    // tablet el panel queda compacto por defecto; el resumen sigue en la
    // cabecera.

    let visible = computed(move || {
        let filter = filter.get();
        let sort = sort.get();
        rows.with(|r| visible_rows(r, filter, sort))
    });
    let aggregates = computed(move || rows.with(|r| class_aggs(r)));
    let summary = move || {
        counts.with(|&(_, active, kb)| {
            format!("{active} procesos activos · {} en RAM", ui::format_kb(kb))
        })
    };
    let header = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .accessible(true)
        .role(AccessibilityRole::Button)
        .label("Procesos del guest: ver qué mide y de dónde sale")
        .child(
            text("Procesos")
                .text_size(px(16.0))
                .text_color(move || theme().foreground),
        )
        .child(
            text(summary)
                .flex_1()
                .min_w(px(170.0))
                .text_size(px(12.0))
                .font_family("monospace")
                .text_color(move || theme().muted_foreground),
        )
        .child(
            view()
                .flex_none()
                .text_color(move || theme().muted_foreground)
                .accessibility_elements_hidden(true)
                .child(ui::icon(IconName::Info, 14.0)),
        );
    let header = ui::info_popover(
        "Procesos del guest",
        "Tabla viva de procesos del guest: PID, nombre, estado, CPU relativa a un núcleo, RSS, PPID y cmdline al expandir la fila. La cabecera resume activos y suma de RAM.",
        "Agente del guest (procfs.rs) leyendo /proc/<pid>/stat, /proc/meminfo y /proc/<pid>/cmdline (solo al nacer o cambiar de comm); feed persistente del engine (1 s visible / 10 s oculto), resumen cada 2 s y filas solo al abrir el acordeón.",
        "El % de CPU es relativo a un núcleo (puede pasar de 100). Los hilos del kernel no traen cmdline y se indica «sin cmdline». La fila con PID 0 es la propia Arpía (la UI).",
        header,
        ui::no_extra(),
    );

    let body = move || {
        view()
            .flex_col()
            .w_full()
            .child(
                view()
                    .flex_col()
                    .gap_2()
                    .style_with(move |s| if compact() { s.px_2() } else { s.px_3() })
                    .py_2()
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap_1()
                            .child(controls_label("Clase"))
                            .child(filter_chip("Todos", filter, None))
                            .child(filter_chip("guest", filter, Some(RowKind::Guest)))
                            .child(filter_chip("app", filter, Some(RowKind::App)))
                            .child(filter_chip("daemon", filter, Some(RowKind::Daemon)))
                            .child(filter_chip("uproot", filter, Some(RowKind::Uproot))),
                    )
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap_1()
                            .child(controls_label("Orden"))
                            .child(sort_chip("CPU", sort, ProcessSort::Cpu))
                            .child(sort_chip("RAM", sort, ProcessSort::Ram))
                            .child(sort_chip("Nombre", sort, ProcessSort::Name)),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .style_with(move |s| if compact() { s.px_2() } else { s.px_3() })
                    .py_2()
                    .bg(move || theme().muted.opacity(0.3))
                    .child(legend_item(RowKind::Guest, aggregates))
                    .child(legend_item(RowKind::App, aggregates))
                    .child(legend_item(RowKind::Daemon, aggregates))
                    .child(legend_item(RowKind::Uproot, aggregates)),
            )
            .child(
                view()
                    .style_when(compact, |s| s.hidden())
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(move || theme().border)
                    .bg(move || theme().muted.opacity(0.22))
                    .child(header_label("PID").w(px(44.0)))
                    .child(header_label("Nombre").flex_1())
                    .child(header_label("CPU").flex_1())
                    .child(header_label("RAM").flex_1())
                    .child(header_label("Est").w(px(24.0)))
                    .child(header_label("").w(px(36.0)))
                    .child(header_label("").w(px(36.0))),
            )
            .child({
                let feed_row = Arc::clone(&feed);
                list(
                    move || visible.with(Vec::len),
                    move |at| {
                        let row = computed(move || visible.with(|v| v.get(at.index()).cloned()));
                        process_row(Arc::clone(&feed_row), confirm, expanded, memory, row)
                    },
                )
                .keys(move || visible.with(|v| v.iter().map(|row| row.pid).collect::<Vec<_>>()))
                .estimated_item_size(move || if compact() { px(64.0) } else { px(48.0) })
                .viewport(ListViewport::Parent)
                .separator(|| view().h(px(1.0)).bg(move || theme().border))
                .empty(
                    text(move || {
                        if loaded.get() {
                            "Sin procesos en esta vista"
                        } else {
                            "Cargando procesos…"
                        }
                    })
                    .text_size(px(13.0))
                    .p_3()
                    .text_color(move || theme().muted_foreground),
                )
            })
    };

    ui::surface(
        view()
            .flex_col()
            .w_full()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .style_with(move |s| if compact() { s.px_2() } else { s.px_3() })
                    .py_2()
                    .child(view().flex_1().min_w(px(0.0)).child(header))
                    .child(
                        when(
                            move || open.get(),
                            move || {
                                ui::button(ButtonVariant::Secondary, ButtonSize::Sm, "Ocultar")
                                    .accessibility_label("Ocultar procesos")
                                    .on_press(move || open.set(false))
                                    .build()
                            },
                        )
                        .otherwise(move || {
                            let refresh_feed = Arc::clone(&feed_open);
                            ui::button(ButtonVariant::Secondary, ButtonSize::Sm, "Mostrar")
                                .accessibility_label("Mostrar procesos")
                                .on_press(move || {
                                    refresh_rows(state, &refresh_feed);
                                    open.set(true);
                                })
                                .build()
                        }),
                    ),
            )
            .child(when(
                move || !last_kill.get().is_empty(),
                move || {
                    text(move || last_kill.get())
                        .text_size(px(12.0))
                        .font_family("monospace")
                        .px_3()
                        .py_1()
                        .text_color(move || theme().muted_foreground)
                },
            ))
            .child(when(
                move || !error.get().is_empty(),
                move || {
                    let retry_feed = Arc::clone(&feed_for_error);
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .mx_3()
                        .my_2()
                        .p_3()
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
                                .min_w(px(150.0))
                                .child(
                                    text(move || {
                                        if feed_error.get() {
                                            "Feed del guest sin conexión"
                                        } else {
                                            "Error de operación"
                                        }
                                    })
                                    .text_size(px(13.0))
                                    .text_color(move || theme().destructive),
                                )
                                .child(
                                    text(move || error.get())
                                        .text_size(px(12.0))
                                        .font_family("monospace")
                                        .text_color(move || theme().foreground),
                                ),
                        )
                        .child(when(
                            move || feed_error.get(),
                            move || {
                                let retry_feed = Arc::clone(&retry_feed);
                                ui::button(ButtonVariant::Secondary, ButtonSize::Sm, "Reintentar")
                                    .icon(IconName::RefreshCw)
                                    .on_press(move || retry_feed.retry())
                                    .build()
                            },
                        ))
                },
            ))
            .child(when(move || open.get(), body)),
    )
}

fn controls_label(label: &'static str) -> Text {
    text(label)
        .text_size(px(12.0))
        .font_family("monospace")
        .text_color(move || theme().muted_foreground)
}

fn header_label(label: &'static str) -> Text {
    text(label)
        .text_size(px(12.0))
        .font_family("monospace")
        .text_color(move || theme().muted_foreground)
}

/// Un chip de filtro/orden: `ButtonSize::Sm` (36 pt) con `hit_slop` de
/// 4 pt (objetivo táctil efectivo de 44 pt), estado `selected` visible
/// con el acento y texto que cambia con la señal. Un solo eje de
/// selección por fila.
fn filter_chip(
    label: &'static str,
    filter: Signal<Option<RowKind>>,
    target: Option<RowKind>,
) -> ButtonElement {
    let selected = move || filter.get() == target;
    chip(label, selected, move || filter.set(target))
}

fn sort_chip(label: &'static str, sort: Signal<ProcessSort>, target: ProcessSort) -> ButtonElement {
    let selected = move || sort.get() == target;
    chip(label, selected, move || sort.set(target))
}

fn chip(
    label: &'static str,
    selected: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> ButtonElement {
    ui::button(ButtonVariant::Ghost, ButtonSize::Sm, label)
        .on_press(on_press)
        .build()
        .selected(selected)
        .selected_style(|s| s.bg(move || theme().primary.opacity(0.2)))
        .text_color(move || {
            if selected() {
                theme().foreground
            } else {
                theme().muted_foreground
            }
        })
        .hit_slop(EdgeInsets::all(px(4.0)))
}

fn legend_item(kind: RowKind, aggregates: Memo<[ClassAgg; 4]>) -> impl IntoElement {
    let idx = class_index(kind);
    view()
        .flex_row()
        .items_center()
        .gap_1()
        .child(
            view()
                .w(px(8.0))
                .h(px(8.0))
                .rounded_full()
                .flex_none()
                .bg(move || kind_color(kind)),
        )
        .child(
            text(move || {
                let agg = aggregates.with(|a| a[idx]);
                format!(
                    "{} {} · {:.0}% · {}",
                    kind.as_str(),
                    agg.count,
                    agg.cpu_pct,
                    ui::format_kb(agg.rss_kb)
                )
            })
            .text_size(px(12.0))
            .font_family("monospace")
            .text_color(move || theme().muted_foreground),
        )
}

/// Una fila de proceso: Regular de una línea o Compact de dos líneas
/// según el size class horizontal. El `when` solo cambia el layout
/// (orientación), nunca el estado del botón de cierre: el armado de dos
/// toques vive en `confirm` y en `close_button`, que es estable.
fn process_row(
    feed: Arc<ProcFeed>,
    confirm: Signal<Option<u32>>,
    expanded: Signal<Option<u32>>,
    memory: Signal<Option<GuestMemory>>,
    row: Memo<Option<Arc<ProcessRow>>>,
) -> impl IntoElement {
    let compact = move || horizontal_size_class() == SizeClass::Compact;
    let feed_compact = Arc::clone(&feed);
    let feed_regular = Arc::clone(&feed);
    when(compact, move || {
        compact_row(Arc::clone(&feed_compact), confirm, expanded, memory, row)
    })
    .otherwise(move || regular_row(Arc::clone(&feed_regular), confirm, expanded, memory, row))
}

fn regular_row(
    feed: Arc<ProcFeed>,
    confirm: Signal<Option<u32>>,
    expanded: Signal<Option<u32>>,
    memory: Signal<Option<GuestMemory>>,
    row: Memo<Option<Arc<ProcessRow>>>,
) -> impl IntoElement {
    let open = move || {
        row.with(|r| r.as_ref().map(|r| r.pid))
            .is_some_and(|pid| expanded.get() == Some(pid))
    };
    view()
        .flex_col()
        .w_full()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .px_3()
                .h(px(48.0))
                .child(pid_text(row, 44.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .flex_1()
                        .child(row_dot(row))
                        .child(name_text(row)),
                )
                .child(cpu_cell(row))
                .child(ram_cell(row, memory))
                .child(state_text(row))
                .child(detail_button(expanded, row))
                .child(close_button(feed, confirm, row)),
        )
        .child(when(open, move || detail_panel(row, memory, 3)))
}

fn compact_row(
    feed: Arc<ProcFeed>,
    confirm: Signal<Option<u32>>,
    expanded: Signal<Option<u32>>,
    memory: Signal<Option<GuestMemory>>,
    row: Memo<Option<Arc<ProcessRow>>>,
) -> impl IntoElement {
    let open = move || {
        row.with(|r| r.as_ref().map(|r| r.pid))
            .is_some_and(|pid| expanded.get() == Some(pid))
    };
    view()
        .flex_col()
        .w_full()
        .child(
            view()
                .flex_col()
                .gap_1()
                .px_2()
                .py_2()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(pid_text(row, 38.0))
                        .child(row_dot(row))
                        .child(name_text(row))
                        .child(state_text(row))
                        .child(detail_button(expanded, row))
                        .child(close_button(feed, confirm, row)),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .child(compact_metric("CPU", cpu_bar(row), cpu_value(row)))
                        .child(compact_metric("RAM", ram_bar(row, memory), ram_value(row))),
                ),
        )
        .child(when(open, move || detail_panel(row, memory, 2)))
}

/// Botón para expandir/colapsar el detalle de una fila (PPID, cmdline,
/// CPU/RSS exactos). Un solo `expanded` global: abrir una fila cierra la
/// anterior. Mantiene el patrón de botón estable (solo cambia el icono).
fn detail_button(
    expanded: Signal<Option<u32>>,
    row: Memo<Option<Arc<ProcessRow>>>,
) -> impl IntoElement {
    let pid_of = move || row.with(|r| r.as_ref().map(|r| r.pid));
    let open = move || pid_of().is_some_and(|pid| expanded.get() == Some(pid));
    button()
        .h(px(36.0))
        .w(px(36.0))
        .flex_none()
        .rounded_md()
        .hit_slop(EdgeInsets::all(px(4.0)))
        .bg(move || theme().muted)
        .text_color(move || theme().muted_foreground)
        .on_press(move || {
            let Some(pid) = pid_of() else { return };
            if expanded.get() == Some(pid) {
                expanded.set(None);
            } else {
                expanded.set(Some(pid));
            }
        })
        .child(
            when(open, move || ui::icon(IconName::ChevronDown, 16.0))
                .otherwise(move || ui::icon(IconName::ChevronRight, 16.0)),
        )
        .into_element()
}

/// Detalle expandido de una fila: lo que la línea compacta no muestra
/// (PPID, estado completo, cmdline y CPU/RSS exactos). Solo lectura.
fn detail_panel(
    row: Memo<Option<Arc<ProcessRow>>>,
    memory: Signal<Option<GuestMemory>>,
    pad_x: u16,
) -> impl IntoElement {
    view()
        .w_full()
        .flex_col()
        .gap_1()
        .px(px(pad_x as f32 * 4.0))
        .py_2()
        .bg(move || theme().muted.opacity(0.25))
        .border_t_1()
        .border_color(move || theme().border.opacity(0.6))
        .child(
            text(move || {
                row.with(|r| {
                    r.as_ref().map(|r| {
                        let ppid = r.ppid.map_or_else(|| "–".to_owned(), |pid| pid.to_string());
                        format!(
                            "PPID {ppid} · Estado {} · Clase {} · {}",
                            r.state,
                            r.kind.as_str(),
                            if r.closable() {
                                "cerrable (dos toques)"
                            } else {
                                "no cerrable"
                            }
                        )
                    })
                })
                .unwrap_or_default()
            })
            .text_size(px(12.0))
            .font_family("monospace")
            .text_color(move || theme().muted_foreground),
        )
        .child(
            text(move || {
                row.with(|r| {
                    r.as_ref().map(|r| match r.cmdline.as_deref() {
                        Some(cmd) if !cmd.is_empty() => cmd.to_owned(),
                        _ => "Cmdline no disponible (hilo del kernel o sin permiso)".to_owned(),
                    })
                })
                .unwrap_or_default()
            })
            .text_size(px(12.0))
            .font_family("monospace")
            .text_color(move || theme().foreground),
        )
        .child(
            text(move || {
                let (cpu, rss, pct) = row.with(|r| {
                    let r = r.as_ref();
                    let cpu = r
                        .and_then(|r| r.cpu_pct)
                        .map_or_else(|| "–".to_owned(), |c| format!("{c:.2}%"));
                    let rss_kb = r.and_then(|r| r.mem_rss_kb);
                    let rss = rss_kb.map_or_else(|| "–".to_owned(), ui::format_kb);
                    let pct = rss_kb.and_then(|kb| {
                        memory.with(|m| {
                            m.and_then(|m| {
                                (m.total_kb > 0)
                                    .then(|| (kb as f64 / m.total_kb as f64 * 100.0) as f32)
                            })
                        })
                    });
                    (cpu, rss, pct)
                });
                match pct {
                    Some(p) => {
                        format!("CPU {cpu} (relativo a 1 núcleo) · RSS {rss} ({p:.2}% del total)")
                    }
                    None => format!("CPU {cpu} (relativo a 1 núcleo) · RSS {rss}"),
                }
            })
            .text_size(px(12.0))
            .font_family("monospace")
            .text_color(move || theme().muted_foreground),
        )
}

fn pid_text(row: Memo<Option<Arc<ProcessRow>>>, width: f32) -> impl IntoElement {
    text(move || {
        row.with(|r| match r.as_ref() {
            // pid 0 = fila propia inyectada por el feed (la app).
            Some(r) if r.pid == 0 => "–".to_owned(),
            Some(r) => r.pid.to_string(),
            None => String::new(),
        })
    })
    .w(px(width))
    .text_size(px(13.0))
    .font_family("monospace")
    .text_color(move || theme().foreground)
}

fn row_dot(row: Memo<Option<Arc<ProcessRow>>>) -> impl IntoElement {
    view()
        .w(px(8.0))
        .h(px(8.0))
        .rounded_full()
        .flex_none()
        .bg(move || row.with(|r| r.as_ref().map_or(theme().muted, |r| kind_color(r.kind))))
}

fn name_text(row: Memo<Option<Arc<ProcessRow>>>) -> impl IntoElement {
    text(move || {
        row.with(|r| {
            r.as_ref()
                .map(|r| format!("{} · {}", r.name, r.kind.as_str()))
        })
        .unwrap_or_default()
    })
    .flex_1()
    .truncate()
    .text_size(px(13.0))
    .text_color(move || {
        let muted = row.with(|r| {
            r.as_ref()
                .is_some_and(|r| r.is_dead() || matches!(r.kind, RowKind::Daemon | RowKind::Uproot))
        });
        if muted {
            theme().muted_foreground
        } else {
            theme().foreground
        }
    })
}

fn state_text(row: Memo<Option<Arc<ProcessRow>>>) -> impl IntoElement {
    text(move || {
        row.with(|r| r.as_ref().map(|r| r.state.clone()))
            .unwrap_or_default()
    })
    .w(px(24.0))
    .text_size(px(13.0))
    .font_family("monospace")
    .text_color(move || theme().muted_foreground)
}

fn cpu_bar(row: Memo<Option<Arc<ProcessRow>>>) -> impl IntoElement {
    ui::meter_bar(
        move || {
            row.with(|r| {
                r.as_ref()
                    .and_then(|r| r.cpu_pct)
                    .unwrap_or(0.0)
                    .clamp(0.0, 100.0) as f32
            })
        },
        move || row.with(|r| r.as_ref().map_or(theme().primary, |r| kind_color(r.kind))),
        6.0,
    )
}

fn ram_bar(
    row: Memo<Option<Arc<ProcessRow>>>,
    memory: Signal<Option<GuestMemory>>,
) -> impl IntoElement {
    ui::meter_bar(
        move || {
            let rss = row.with(|r| r.as_ref().and_then(|r| r.mem_rss_kb).unwrap_or(0)) as f64;
            memory.with(|m| {
                m.map_or(0.0, |m| {
                    if m.total_kb == 0 {
                        0.0
                    } else {
                        (rss / m.total_kb as f64 * 100.0) as f32
                    }
                })
            })
        },
        move || row.with(|r| r.as_ref().map_or(theme().primary, |r| kind_color(r.kind))),
        6.0,
    )
}

fn cpu_value(row: Memo<Option<Arc<ProcessRow>>>) -> impl IntoElement {
    text(move || {
        row.with(|r| {
            r.as_ref()
                .and_then(|r| r.cpu_pct)
                .map(|cpu| format!("{:.1}%", cpu.min(999.9)))
                .unwrap_or_else(|| "–".to_owned())
        })
    })
    .w(px(52.0))
    .text_right()
    .text_size(px(13.0))
    .font_family("monospace")
    .text_color(move || theme().muted_foreground)
}

fn ram_value(row: Memo<Option<Arc<ProcessRow>>>) -> impl IntoElement {
    text(move || {
        row.with(|r| {
            r.as_ref()
                .and_then(|r| r.mem_rss_kb)
                .map(ui::format_kb)
                .unwrap_or_else(|| "–".to_owned())
        })
    })
    .w(px(64.0))
    .text_right()
    .text_size(px(13.0))
    .font_family("monospace")
    .text_color(move || theme().muted_foreground)
}

fn cpu_cell(row: Memo<Option<Arc<ProcessRow>>>) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_1()
        .child(view().flex_1().child(cpu_bar(row)))
        .child(cpu_value(row))
}

fn ram_cell(
    row: Memo<Option<Arc<ProcessRow>>>,
    memory: Signal<Option<GuestMemory>>,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_1()
        .child(view().flex_1().child(ram_bar(row, memory)))
        .child(ram_value(row))
}

fn compact_metric(
    label: &'static str,
    bar: impl IntoElement,
    value: impl IntoElement,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_1()
        .child(
            text(label)
                .text_size(px(12.0))
                .font_family("monospace")
                .text_color(move || theme().muted_foreground),
        )
        .child(view().flex_1().child(bar))
        .child(value)
}

/// El botón de cierre de la fila (`proc/kill`, P1.3b). Dos toques para
/// confirmar: el primero arma la fila (`?` destructivo), el segundo manda
/// SIGTERM; armar otra fila desarma esta. `ProcessRow::closable` es la
/// regla única (compartida por glifo, color y handler): zombie, app,
/// daemon, uproot e init del guest muestran `–` y no hacen nada.
///
/// Un solo botón estable, nunca un `when/otherwise` según `armed`: el
/// estado solo cambia el look y la decisión del handler en el press; el
/// segundo toque no se pierde al reconstruirse el elemento (regresión
/// válida en tablet).
fn close_button(
    feed: Arc<ProcFeed>,
    confirm: Signal<Option<u32>>,
    row: Memo<Option<Arc<ProcessRow>>>,
) -> impl IntoElement {
    let closable = move || row.with(|r| r.as_ref().is_some_and(|r| r.closable()));
    let pid_of = move || row.with(|r| r.as_ref().map(|r| r.pid));
    let armed = move || closable() && pid_of().is_some_and(|pid| confirm.get() == Some(pid));
    button()
        .h(px(36.0))
        .w(px(36.0))
        .rounded_md()
        .hit_slop(EdgeInsets::all(px(4.0)))
        .bg(move || {
            if armed() {
                theme().destructive
            } else {
                theme().muted
            }
        })
        .on_press({
            // Clone por press: el handler es Fn, el Arc se clona dentro.
            let feed = Arc::clone(&feed);
            move || {
                if !closable() {
                    return;
                }
                let Some(pid) = pid_of() else { return };
                if confirm.get() == Some(pid) {
                    feed.kill(i32::try_from(pid).unwrap_or(i32::MAX));
                    confirm.set(None);
                } else {
                    confirm.set(Some(pid));
                }
            }
        })
        .child(
            text(move || {
                if !closable() {
                    "–"
                } else if armed() {
                    "?"
                } else {
                    "✕"
                }
            })
            .text_size(px(13.0))
            .text_color(move || {
                if armed() {
                    theme().background
                } else {
                    theme().muted_foreground
                }
            })
            .into_element(),
        )
        .into_element()
}

#[cfg(test)]
mod tests {
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};

    use super::*;

    fn row(pid: u32, kind: RowKind, name: &str, cpu: f64, rss_kb: u64) -> Arc<ProcessRow> {
        Arc::new(ProcessRow {
            pid,
            kind,
            name: name.to_owned(),
            state: "S".to_owned(),
            cpu_pct: Some(cpu),
            mem_rss_kb: Some(rss_kb),
            ppid: Some(1),
            cmdline: None,
        })
    }

    #[component]
    fn ProcessesHarness() -> impl IntoElement {
        let initial_rows = vec![
            row(101, RowKind::Guest, "cpu-mayor", 90.0, 2_000),
            row(102, RowKind::App, "ram-mayor", 5.0, 9_000),
            row(103, RowKind::Daemon, "nombre-b", 30.0, 1_000),
            row(104, RowKind::Uproot, "nombre-a", 30.0, 1_000),
        ];
        let counts = counts_from_rows(&initial_rows);
        let state = FeedState {
            rows: signal(initial_rows),
            error: signal(String::new()),
            feed_error: signal(false),
            last_kill: signal(String::new()),
            loaded: signal(true),
            memory: signal(None),
            stats: signal(None),
            open: signal(false),
            counts: signal(counts),
        };
        view()
            .flex_col()
            .w_full()
            .h(px(560.0))
            .child(processes_block(state))
    }

    fn start() -> Headless {
        let mut config = EngineConfig::new(windowed_root::<ProcessesHarness>());
        config.viewport = Size::new(Points(1000.0), Points(800.0));
        let mut app = Headless::start(config).unwrap();
        app.first_render().unwrap();
        app.press("role:button[Mostrar procesos]").unwrap();
        app.wait_for("text:CPU").unwrap();
        app
    }

    /// Nombres visibles en el orden de lectura de la pantalla (las filas
    /// renderizan `nombre · clase`).
    fn shown_order(app: &Headless) -> Vec<String> {
        let names = [
            "cpu-mayor · guest",
            "ram-mayor · app",
            "nombre-a · uproot",
            "nombre-b · daemon",
        ];
        app.screen()
            .texts()
            .into_iter()
            .map(str::trim)
            .filter(|text| names.contains(text))
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn filter_and_sort_update_the_visible_rows() {
        let mut app = start();
        assert_eq!(
            shown_order(&app),
            vec![
                "cpu-mayor · guest",
                "nombre-b · daemon",
                "nombre-a · uproot",
                "ram-mayor · app",
            ],
            "CPU descendente con empate por PID"
        );

        app.press("role:button[RAM]").unwrap();
        assert_eq!(
            shown_order(&app),
            vec![
                "ram-mayor · app",
                "cpu-mayor · guest",
                "nombre-b · daemon",
                "nombre-a · uproot",
            ],
            "RAM descendente con empate por PID"
        );

        app.press("role:button[Nombre]").unwrap();
        assert_eq!(
            shown_order(&app),
            vec![
                "cpu-mayor · guest",
                "nombre-a · uproot",
                "nombre-b · daemon",
                "ram-mayor · app",
            ],
            "Nombre ascendente"
        );

        app.press("role:button[guest]").unwrap();
        assert_eq!(shown_order(&app), vec!["cpu-mayor · guest"]);

        app.press("role:button[app]").unwrap();
        assert_eq!(shown_order(&app), vec!["ram-mayor · app"]);

        app.press("role:button[Todos]").unwrap();
        assert_eq!(shown_order(&app).len(), 4, "Todos restaura el filtro");
    }

    #[component]
    fn FeedErrorHarness() -> impl IntoElement {
        let state = FeedState {
            rows: signal(Vec::new()),
            error: signal("agente caído — reconectando…".to_owned()),
            feed_error: signal(true),
            last_kill: signal(String::new()),
            loaded: signal(false),
            memory: signal(None),
            stats: signal(None),
            open: signal(false),
            counts: signal((0, 0, 0)),
        };
        view().flex_col().w_full().child(processes_block(state))
    }

    #[test]
    fn feed_error_shows_banner_with_retry() {
        let mut config = EngineConfig::new(windowed_root::<FeedErrorHarness>());
        config.viewport = Size::new(Points(900.0), Points(520.0));
        let mut app = Headless::start(config).unwrap();
        app.first_render().unwrap();
        app.wait_for("text:Feed del guest sin conexión").unwrap();
        assert!(app.shows("agente caído — reconectando…"));
        app.wait_for("role:button[Reintentar]").unwrap();
        app.press("role:button[Reintentar]").unwrap();
    }
}
