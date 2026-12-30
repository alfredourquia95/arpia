//! Monitor del Panel de recursos (Fase B): un solo hilo del engine que
//! orquesta muestreo host, historial, red y eventos, y se pausa cuando el
//! panel no está visible.
//!
//! La UI NSH solo hace tres cosas: marca `set_active(bool)` según la
//! sección visible, empuja `NetworkFacts` derivados de `ambient::network()`
//! con `set_network`, y drena `version()/snapshot()` cada 1 s. Todo lo
//! demás — cadencia de 1 s del historial, sonda automática cada 12 s (y al
//! cambiar de enlace), tracking de transiciones, salud — vive aquí y no
//! depende de NSH.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::services::clock::unix_ms;
use crate::services::host_probe::{HostCpuSampler, HostSnapshot, sample_host, sample_host_device};
use crate::services::net_probe::{
    Connectivity, NetProbe, NetworkFacts, ProbeResult, ProbeState, connectivity,
};
use crate::services::panel_events::{EventLog, EventTracker};
use crate::services::panel_report::{PanelMeasurement, PerfSample};
use crate::services::proc_feed::ProcFeed;
use crate::services::resource_history::{
    Health, HealthInput, ResourceHistory, assess_health, make_sample,
};

/// Cadencia del bucle del monitor mientras el panel está visible.
const TICK: Duration = Duration::from_millis(500);
/// Separación mínima entre muestras del historial (60 muestras = 60 s).
const HISTORY_STEP: Duration = Duration::from_millis(1_000);
/// Refresco automático de la sonda de internet.
const PROBE_REFRESH_MS: u64 = 12_000;
/// Últimas sondas terminadas que se conservan para medir cadencia y pausa.
const PROBE_TRACE_CAP: usize = 8;
/// Últimas muestras host que se conservan (16 s visibles; deja ver un
/// hueco de pausa al volver).
const HOST_TRACE_CAP: usize = 16;
/// Antigüedad máxima de la muestra del feed usada como fallback de CPU
/// del host (el agente muestrea cada 500 ms; 2.5 s tolera un par de
/// intervalos perdidos sin enseñar una lectura rancia).
const HOST_CPU_FRESH_MS: u64 = 2_500;

/// Marcas de tiempo recientes del monitor para diagnosticar cadencia,
/// pausa y reactivación sin depender de `adb`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MonitorTrace {
    /// Epoch ms de las últimas sondas de red terminadas (hasta 8).
    pub probe_times_ms: Vec<u64>,
    /// Epoch ms de las últimas muestras host (hasta 16).
    pub host_sample_times_ms: Vec<u64>,
}

impl MonitorTrace {
    fn push_bounded(times: &mut Vec<u64>, cap: usize, at_ms: u64) {
        if at_ms == 0 || times.last() == Some(&at_ms) {
            return;
        }
        if times.len() == cap {
            times.remove(0);
        }
        times.push(at_ms);
    }
}

/// Resumen del feed que viaja en el snapshot del panel.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PanelFeedInfo {
    /// Llegó al menos un snapshot del guest.
    pub loaded: bool,
    /// El feed tiene un error de conexión activo.
    pub feed_error: bool,
    /// Reconexiones acumuladas del feed.
    pub reconnects: u64,
    /// `ts` de la última muestra aplicada.
    pub last_sample_ms: u64,
    /// Último resultado de kill.
    pub last_kill: String,
    /// Versión del daemon en el guest.
    pub agent_version: String,
    /// Rootfs reportado por el daemon.
    pub rootfs_id: String,
}

/// Todo lo que la UI necesita para el panel, en una copia consistente.
/// `history` y `events` van tras `Arc`: la UI y el canvas comparten la
/// instantánea sin clonar sus vectores/strings; el monitor solo reemplaza
/// el `Arc` cuando de verdad hay una muestra o un evento nuevo.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PanelSnapshot {
    /// Última lectura de sensores/dispositivo del host.
    pub host: HostSnapshot,
    /// Historial de 60 s de CPU/RAM/térmica (compartido).
    pub history: Arc<ResourceHistory>,
    /// Último resultado de la sonda de internet.
    pub probe: ProbeResult,
    /// Conectividad efectiva (enlace + sonda).
    pub connectivity: Connectivity,
    /// Hechos de red actuales entregados por NSH.
    pub network: NetworkFacts,
    /// Registro de eventos del panel (compartido).
    pub events: Arc<EventLog>,
    /// Resumen del feed de procesos.
    pub feed: PanelFeedInfo,
    /// Veredicto de salud del panel (estable/atención/alerta).
    pub health: Health,
    /// Marcas de tiempo recientes de sonda y muestreo host.
    pub trace: MonitorTrace,
}

struct Shared {
    version: AtomicU64,
    snapshot: Mutex<Arc<PanelSnapshot>>,
    measurement: Mutex<PanelMeasurement>,
}

/// Handle clonable del monitor (hilo propio, vive lo que viva la app).
pub struct PanelMonitor {
    shared: Arc<Shared>,
    network: Arc<Mutex<NetworkFacts>>,
    active: Arc<AtomicBool>,
    probe: Arc<NetProbe>,
}

impl PanelMonitor {
    /// Arranca el hilo del monitor sobre un feed ya iniciado.
    #[must_use]
    pub fn start(feed: Arc<ProcFeed>) -> Arc<Self> {
        let probe = NetProbe::spawn();
        let shared = Arc::new(Shared {
            version: AtomicU64::new(1),
            snapshot: Mutex::new(Arc::new(PanelSnapshot::default())),
            measurement: Mutex::new(PanelMeasurement::new()),
        });
        let network = Arc::new(Mutex::new(NetworkFacts::default()));
        let active = Arc::new(AtomicBool::new(false));
        let monitor = Arc::new(Self {
            shared: Arc::clone(&shared),
            network: Arc::clone(&network),
            active: Arc::clone(&active),
            probe: Arc::clone(&probe),
        });
        let feed_for_thread = feed;
        let shared_for_thread = Arc::clone(&shared);
        let network_for_thread = Arc::clone(&network);
        let active_for_thread = Arc::clone(&active);
        let probe_for_thread = Arc::clone(&probe);
        let _ = std::thread::Builder::new()
            .name("arpia-panel-monitor".into())
            .spawn(move || {
                monitor_loop(
                    feed_for_thread,
                    shared_for_thread,
                    network_for_thread,
                    active_for_thread,
                    probe_for_thread,
                );
            });
        monitor
    }

    /// Pausa/reanuda todo el muestreo (el panel visible).
    pub fn set_active(&self, on: bool) {
        self.active.store(on, Ordering::Relaxed);
    }

    /// `true` si el monitor está muestreando.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    /// Actualiza los hechos de red que entrega NSH (solo si cambian).
    pub fn set_network(&self, facts: NetworkFacts) {
        if let Ok(mut slot) = self.network.lock()
            && *slot != facts
        {
            *slot = facts;
        }
    }

    /// Hechos de red actuales.
    #[must_use]
    pub fn network(&self) -> NetworkFacts {
        self.network.lock().map(|n| *n).unwrap_or_default()
    }

    /// Fuerza una sonda de internet ya (botón del popover de red).
    pub fn request_probe(&self) {
        self.probe.request();
    }

    /// Registra una muestra de rendimiento (la UI lee `perf_stats()` una
    /// vez por segundo mientras el panel está visible). La CPU del proceso
    /// se mide aquí, entre muestras consecutivas.
    pub fn record_perf(
        &self,
        fps: Option<f32>,
        dropped_pct: Option<f32>,
        memory_bytes: Option<u64>,
    ) {
        if let Ok(mut measurement) = self.shared.measurement.lock() {
            measurement.record(fps, dropped_pct, memory_bytes);
        }
    }

    /// Copia de la ventana de rendimiento para el diagnóstico JSON.
    #[must_use]
    pub fn telemetry(&self) -> Vec<PerfSample> {
        self.shared
            .measurement
            .lock()
            .map(|m| m.samples().to_vec())
            .unwrap_or_default()
    }

    /// Versión monotónica del snapshot.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.shared.version.load(Ordering::Relaxed)
    }

    /// Último snapshot compartido (lectura rápida: clona solo el `Arc`).
    #[must_use]
    pub fn snapshot(&self) -> Arc<PanelSnapshot> {
        self.shared
            .snapshot
            .lock()
            .map(|s| Arc::clone(&s))
            .unwrap_or_else(|_| Arc::new(PanelSnapshot::default()))
    }
}

/// Igualdad para decidir si hay que publicar una instantánea nueva.
/// Compara por puntero el historial y los eventos: comparar su contenido
/// (60 muestras × núcleos, 24 eventos con Strings) en cada tick de 500 ms
/// era trabajo puro cuando el `Arc` no cambió.
fn same_content(next: &PanelSnapshot, current: &PanelSnapshot) -> bool {
    next.host == current.host
        && Arc::ptr_eq(&next.history, &current.history)
        && next.probe == current.probe
        && next.connectivity == current.connectivity
        && next.network == current.network
        && Arc::ptr_eq(&next.events, &current.events)
        && next.feed == current.feed
        && next.health == current.health
        && next.trace == current.trace
}

fn monitor_loop(
    feed: Arc<ProcFeed>,
    shared: Arc<Shared>,
    network_slot: Arc<Mutex<NetworkFacts>>,
    active: Arc<AtomicBool>,
    probe: Arc<NetProbe>,
) {
    let mut current = Arc::new(PanelSnapshot::default());
    let mut tracker = EventTracker::default();
    let mut history = ResourceHistory::new();
    let mut history_arc = Arc::new(ResourceHistory::new());
    let mut events = EventLog::new();
    let mut events_arc = Arc::new(EventLog::new());
    let device = sample_host_device();
    let mut host_cpu_sampler = HostCpuSampler::new();
    let mut host: Option<HostSnapshot> = None;
    let mut last_history = Instant::now()
        .checked_sub(HISTORY_STEP)
        .unwrap_or_else(Instant::now);
    let mut last_network = NetworkFacts::default();
    let mut network_seen = false;
    let mut last_probe_request: Option<Instant> = None;
    let mut reprobe_after_check = false;
    let mut trace = MonitorTrace {
        probe_times_ms: Vec::with_capacity(PROBE_TRACE_CAP),
        host_sample_times_ms: Vec::with_capacity(HOST_TRACE_CAP),
    };
    let mut last_probe_checked_ms = 0u64;

    loop {
        if !active.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(250));
            continue;
        }
        let now_ms = unix_ms();
        let feed_info = feed.summary();
        let network = network_slot.lock().map(|n| *n).unwrap_or_default();
        let probe_result = probe.result();
        if probe_result.checked_at_ms != 0 && probe_result.checked_at_ms != last_probe_checked_ms {
            last_probe_checked_ms = probe_result.checked_at_ms;
            MonitorTrace::push_bounded(
                &mut trace.probe_times_ms,
                PROBE_TRACE_CAP,
                probe_result.checked_at_ms,
            );
        }

        if let Some(event) = tracker.observe_feed(
            now_ms,
            feed_info.loaded,
            feed_info.feed_error,
            feed_info.reconnects,
        ) {
            events.push(event);
            events_arc = Arc::new(events.clone());
        }
        if let Some(event) = tracker.observe_kill(now_ms, &feed_info.last_kill) {
            events.push(event);
            events_arc = Arc::new(events.clone());
        }
        if let Some(event) = tracker.observe_network(now_ms, network.link) {
            events.push(event);
            events_arc = Arc::new(events.clone());
        }
        if let Some(event) = tracker.observe_probe(now_ms, network.online(), &probe_result) {
            events.push(event);
            events_arc = Arc::new(events.clone());
        }

        let link_changed = !network_seen || network != last_network;
        if !network_seen {
            network_seen = true;
        }
        last_network = network;

        // Sonda automática: al abrir/volver al panel, al cambiar de enlace
        // y cada 12 s mientras haya enlace. Nunca mientras ya está corriendo.
        let mut due = match probe_result.state {
            ProbeState::Idle => network.online(),
            ProbeState::Checking => false,
            ProbeState::Reachable | ProbeState::Unreachable => {
                network.online()
                    && (link_changed
                        || probe_result.checked_at_ms == 0
                        || now_ms.saturating_sub(probe_result.checked_at_ms) >= PROBE_REFRESH_MS)
            }
        };
        if network.online() && link_changed {
            if probe_result.state == ProbeState::Checking {
                reprobe_after_check = true;
            } else {
                due = true;
            }
        }
        if reprobe_after_check
            && matches!(
                probe_result.state,
                ProbeState::Reachable | ProbeState::Unreachable
            )
        {
            due = true;
            reprobe_after_check = false;
        }
        let throttle_ok =
            last_probe_request.is_none_or(|at| at.elapsed() >= Duration::from_millis(800));
        if due && throttle_ok {
            probe.request();
            last_probe_request = Some(Instant::now());
        }

        if last_history.elapsed() >= HISTORY_STEP {
            let mut fresh = sample_host(&device, now_ms);
            MonitorTrace::push_bounded(
                &mut trace.host_sample_times_ms,
                HOST_TRACE_CAP,
                fresh.sampled_at_ms,
            );
            let guest_stats = if feed_info.loaded
                && !feed_info.feed_error
                && feed_info.last_sample_ms > 0
                && now_ms.saturating_sub(feed_info.last_sample_ms) <= HOST_CPU_FRESH_MS
            {
                feed_info.stats.as_ref()
            } else {
                None
            };
            fresh.cpu = host_cpu_sampler.sample(guest_stats);
            if let Some(event) = tracker.observe_thermal(now_ms, &fresh.thermal) {
                events.push(event);
                events_arc = Arc::new(events.clone());
            }
            if feed_info.loaded || !history.is_empty() {
                history.push(make_sample(
                    now_ms,
                    feed_info.stats.as_ref(),
                    feed_info.memory.as_ref(),
                    fresh.thermal.reading_c(),
                ));
                history_arc = Arc::new(history.clone());
            }
            host = Some(fresh);
            last_history = Instant::now();
        }

        let effective = connectivity(&network, &probe_result);
        let sample_age_ms = if feed_info.loaded && feed_info.last_sample_ms > 0 {
            Some(now_ms.saturating_sub(feed_info.last_sample_ms))
        } else {
            None
        };
        let health = assess_health(&HealthInput {
            loaded: feed_info.loaded,
            feed_error: feed_info.feed_error,
            last_sample_age_ms: sample_age_ms,
            thermal: host.as_ref().and_then(|h| h.thermal.level()),
            connectivity: Some(effective),
        });
        let next = PanelSnapshot {
            host: host.clone().unwrap_or_default(),
            history: Arc::clone(&history_arc),
            probe: probe_result,
            connectivity: effective,
            network,
            events: Arc::clone(&events_arc),
            feed: PanelFeedInfo {
                loaded: feed_info.loaded,
                feed_error: feed_info.feed_error,
                reconnects: feed_info.reconnects,
                last_sample_ms: feed_info.last_sample_ms,
                last_kill: feed_info.last_kill,
                agent_version: feed_info.agent_version,
                rootfs_id: feed_info.rootfs_id,
            },
            health,
            trace: trace.clone(),
        };
        if !same_content(&next, &current) {
            let next = Arc::new(next);
            if let Ok(mut slot) = shared.snapshot.lock() {
                *slot = Arc::clone(&next);
            }
            current = next;
            shared.version.fetch_add(1, Ordering::Relaxed);
        }
        std::thread::sleep(TICK);
    }
}
