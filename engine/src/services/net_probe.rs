//! Estado de red y sonda de salida a internet del Panel de recursos.
//!
//! La **fuente** del tipo de enlace es NSH (`ambient::network()`): la UI
//! traduce `NetworkKind`/`expensive`/`constrained` a [`NetworkFacts`] y se
//! los pasa al monitor. Aquí viven la semántica (modos, conectividad) y una
//! sonda TCP ligera en un hilo propio que nunca bloquea la UI ni el hilo
//! del monitor: un handshake a `1.1.1.1:443` con fallback a `8.8.8.8:53`
//! y timeout de 1.5 s por endpoint. No envía datos ni resuelve DNS.

use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::services::clock::unix_ms;

/// Tipo de enlace efectivo, independiente de NSH.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LinkKind {
    /// NSH no supo clasificar la red (puede haber salida).
    #[default]
    Unknown,
    /// Sin red (`NetworkKind::None`).
    Offline,
    /// Wi-Fi.
    Wifi,
    /// Datos móviles (celular).
    Cellular,
    /// Ethernet / cable.
    Wired,
    /// Otra clase (VPN, Bluetooth, loopback…).
    Other,
}

impl LinkKind {
    /// Clave estable para JSON/eventos.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Offline => "offline",
            Self::Wifi => "wifi",
            Self::Cellular => "cellular",
            Self::Wired => "wired",
            Self::Other => "other",
        }
    }

    /// Etiqueta breve en español para la UI.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "Red (sin detectar)",
            Self::Offline => "Sin conexión",
            Self::Wifi => "Wi-Fi",
            Self::Cellular => "Datos móviles",
            Self::Wired => "Ethernet",
            Self::Other => "Otra red",
        }
    }
}

/// Hechos de red que entrega la capa NSH (sin acoplar el engine a NSH).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NetworkFacts {
    /// Enlace efectivo.
    pub link: LinkKind,
    /// La red se cobra por uso (`Network::expensive`).
    pub expensive: bool,
    /// Ahorro de datos activo (`Network::constrained`).
    pub data_saver: bool,
}

impl NetworkFacts {
    /// `true` cuando el enlace no está declarado offline (Unknown cuenta
    /// como posible salida: la sonda decide).
    #[must_use]
    pub fn online(&self) -> bool {
        self.link != LinkKind::Offline
    }
}

/// Estado de la sonda de salida a internet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProbeState {
    /// Sin sonda ejecutada todavía.
    #[default]
    Idle,
    /// Sonda en curso.
    Checking,
    /// Hay salida TCP al endpoint.
    Reachable,
    /// Ningún endpoint respondió dentro del timeout.
    Unreachable,
}

impl ProbeState {
    /// Clave estable para JSON.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Checking => "checking",
            Self::Reachable => "reachable",
            Self::Unreachable => "unreachable",
        }
    }

    /// Etiqueta breve en español.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Sin probar",
            Self::Checking => "Comprobando…",
            Self::Reachable => "Con salida",
            Self::Unreachable => "Sin salida",
        }
    }
}

/// Resultado de la última sonda.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProbeResult {
    /// Fase actual.
    pub state: ProbeState,
    /// Epoch ms en que terminó la última sonda (0 si nunca terminó).
    pub checked_at_ms: u64,
    /// Epoch ms en que empezó la sonda en curso/última.
    pub started_at_ms: u64,
    /// Latencia del handshake TCP en ms (solo `Reachable`).
    pub latency_ms: Option<u32>,
    /// Endpoint que respondió (o lista probada si falló).
    pub endpoint: String,
    /// Error/detalle de la última sonda (`Unreachable`).
    pub detail: Option<String>,
}

/// Conectividad efectiva derivada de enlace + sonda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Connectivity {
    /// Hay enlace pero aún no hay sonda.
    #[default]
    Pending,
    /// Sin enlace (`LinkKind::Offline`).
    Offline,
    /// Sonda en curso.
    Checking,
    /// Enlace + sonda alcanzable.
    Online,
    /// Enlace presente pero la sonda no alcanzó ningún endpoint.
    NoInternet,
}

impl Connectivity {
    /// Clave estable para JSON.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Offline => "offline",
            Self::Checking => "checking",
            Self::Online => "online",
            Self::NoInternet => "no_internet",
        }
    }

    /// Etiqueta breve en español para la UI.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "Sin comprobar",
            Self::Offline => "Sin conexión",
            Self::Checking => "Comprobando…",
            Self::Online => "Conectado",
            Self::NoInternet => "Sin salida a internet",
        }
    }
}

/// Cruza enlace y sonda. Offline manda: una sonda vieja no pinta "online"
/// si NSH ya dice que no hay red.
#[must_use]
pub fn connectivity(network: &NetworkFacts, probe: &ProbeResult) -> Connectivity {
    if !network.online() {
        return Connectivity::Offline;
    }
    match probe.state {
        ProbeState::Idle => Connectivity::Pending,
        ProbeState::Checking => Connectivity::Checking,
        ProbeState::Reachable => Connectivity::Online,
        ProbeState::Unreachable => Connectivity::NoInternet,
    }
}

const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);
const PROBE_ENDPOINTS: [&str; 2] = ["1.1.1.1:443", "8.8.8.8:53"];

struct ProbeShared {
    version: AtomicU64,
    result: Mutex<ProbeResult>,
}

impl ProbeShared {
    fn publish(&self, result: ProbeResult) {
        if let Ok(mut slot) = self.result.lock() {
            *slot = result;
        }
        self.version.fetch_add(1, Ordering::Relaxed);
    }
}

/// Sonda TCP en hilo propio; `request()` coalesce pedidos pendientes.
pub struct NetProbe {
    shared: Arc<ProbeShared>,
    tx: Sender<()>,
}

impl NetProbe {
    /// Arranca el hilo de la sonda (vive lo que viva la app).
    #[must_use]
    pub fn spawn() -> Arc<Self> {
        let shared = Arc::new(ProbeShared {
            version: AtomicU64::new(1),
            result: Mutex::new(ProbeResult::default()),
        });
        let (tx, rx) = mpsc::channel::<()>();
        let shared_for_thread = Arc::clone(&shared);
        let _ = std::thread::Builder::new()
            .name("arpia-net-probe".into())
            .spawn(move || probe_loop(rx, shared_for_thread));
        Arc::new(Self { shared, tx })
    }

    /// Pide una sonda nueva (no bloquea; si hay una en curso, se coalesce).
    pub fn request(&self) {
        let _ = self.tx.send(());
    }

    /// Versión monotónica del resultado (para detectar cambios).
    #[must_use]
    pub fn version(&self) -> u64 {
        self.shared.version.load(Ordering::Relaxed)
    }

    /// Copia del último resultado.
    #[must_use]
    pub fn result(&self) -> ProbeResult {
        self.shared
            .result
            .lock()
            .map(|r| r.clone())
            .unwrap_or_default()
    }
}

fn probe_loop(rx: Receiver<()>, shared: Arc<ProbeShared>) {
    while rx.recv().is_ok() {
        while rx.try_recv().is_ok() {}
        let started_at_ms = unix_ms();
        shared.publish(ProbeResult {
            state: ProbeState::Checking,
            started_at_ms,
            ..Default::default()
        });
        shared.publish(run_probe(started_at_ms));
    }
}

/// Ejecuta la sonda TCP: primer endpoint que acepte conexión gana.
#[must_use]
pub fn run_probe(started_at_ms: u64) -> ProbeResult {
    let mut last_error = String::new();
    for endpoint in PROBE_ENDPOINTS {
        let Ok(addr) = endpoint.parse::<SocketAddr>() else {
            continue;
        };
        let started = Instant::now();
        match TcpStream::connect_timeout(&addr, PROBE_TIMEOUT) {
            Ok(_stream) => {
                let latency_ms = started
                    .elapsed()
                    .as_millis()
                    .min(u128::from(u32::MAX))
                    .try_into()
                    .unwrap_or(u32::MAX);
                return ProbeResult {
                    state: ProbeState::Reachable,
                    checked_at_ms: unix_ms(),
                    started_at_ms,
                    latency_ms: Some(latency_ms),
                    endpoint: endpoint.to_owned(),
                    detail: None,
                };
            }
            Err(error) => {
                last_error = format!("{endpoint}: {error}");
            }
        }
    }
    ProbeResult {
        state: ProbeState::Unreachable,
        checked_at_ms: unix_ms(),
        started_at_ms,
        latency_ms: None,
        endpoint: "1.1.1.1:443 · 8.8.8.8:53".to_owned(),
        detail: Some(if last_error.is_empty() {
            "sin ruta de red".to_owned()
        } else {
            last_error
        }),
    }
}
