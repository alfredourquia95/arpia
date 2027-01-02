//! Sensores y datos del host Android (térmica, batería, CPU por núcleo,
//! modelo, kernel).
//!
//! Todo es best-effort y sin NSH: el monitor del panel corre en un hilo del
//! engine y lee `/sys`/`/proc` (y `getprop` en Android). Si SELinux o el
//! fabricante bloquean un sensor, el snapshot lleva `None` y una `note`
//! explicando por qué — nunca se inventa una temperatura. En Android, cuando
//! `/sys/class/thermal` o `/sys/class/power_supply` no son legibles, se
//! consultan las APIs del sistema (`AThermalManager` para el estado térmico y
//! `BatteryManager` para la batería y su temperatura) desde el módulo interno
//! `host_android`. Para la CPU del host hay
//! una alternativa cuando `/proc/stat` directo está bloqueado: el agente del
//! guest lee el `/proc/stat` virtualizado por uProot (ver
//! [`HostCpuSampler`]).
//!
//! El kernel que ve el guest uProot es el del dispositivo (comparten
//! kernel), así que `kernel`/`uptime_s` describen ese mismo kernel; se
//! etiquetan como tales en la UI.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use arpia_core::agent::GuestStats;

/// Umbrales (°C) del indicador térmico del panel: normal < 45, tibio
/// 45–60, caliente 60–75, crítico ≥ 75. Son umbrales de interfaz, no una
/// política térmica del dispositivo (cada fabricante tiene los suyos).
const WARM_C: f32 = 45.0;
const HOT_C: f32 = 60.0;
const CRITICAL_C: f32 = 75.0;

/// Umbrales (°C) cuando la única lectura es la temperatura de la batería:
/// normal < 40, tibio 40–45, caliente 45–55, crítico ≥ 55.
const BATTERY_WARM_C: f32 = 40.0;
const BATTERY_HOT_C: f32 = 45.0;
const BATTERY_CRITICAL_C: f32 = 55.0;

/// Estado térmico derivado de la temperatura más alta legible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ThermalLevel {
    /// Por debajo de 45 °C.
    Normal,
    /// 45–60 °C.
    Warm,
    /// 60–75 °C.
    Hot,
    /// 75 °C o más.
    Critical,
}

impl ThermalLevel {
    /// Clasifica una temperatura en °C.
    #[must_use]
    pub fn from_temp(temp_c: f32) -> Self {
        if temp_c >= CRITICAL_C {
            Self::Critical
        } else if temp_c >= HOT_C {
            Self::Hot
        } else if temp_c >= WARM_C {
            Self::Warm
        } else {
            Self::Normal
        }
    }

    /// Clasifica la temperatura de la batería (umbrales propios, más bajos
    /// que los del SoC).
    #[must_use]
    pub fn from_battery_temp(temp_c: f32) -> Self {
        if temp_c >= BATTERY_CRITICAL_C {
            Self::Critical
        } else if temp_c >= BATTERY_HOT_C {
            Self::Hot
        } else if temp_c >= BATTERY_WARM_C {
            Self::Warm
        } else {
            Self::Normal
        }
    }

    /// Etiqueta estable para eventos/JSON.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Warm => "warm",
            Self::Hot => "hot",
            Self::Critical => "critical",
        }
    }

    /// Etiqueta breve en español para la UI y el registro de eventos.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Warm => "Tibio",
            Self::Hot => "Caliente",
            Self::Critical => "Crítico",
        }
    }
}

/// Estado de estrangulamiento térmico que reporta Android
/// (`AThermalManager`, NDK API 30+).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AndroidThermalStatus {
    /// Sin estrangulamiento térmico (`AThermal_Status_None`).
    Nominal,
    /// Estrangulamiento leve.
    Light,
    /// Estrangulamiento moderado.
    Moderate,
    /// Estrangulamiento severo.
    Severe,
    /// Estrangulamiento crítico.
    Critical,
    /// Emergencia térmica.
    Emergency,
    /// Apagado por temperatura.
    Shutdown,
}

impl AndroidThermalStatus {
    /// Decodifica el entero de `AThermal_getCurrentThermalStatus`.
    #[must_use]
    pub fn from_raw(raw: i32) -> Option<Self> {
        Some(match raw {
            0 => Self::Nominal,
            1 => Self::Light,
            2 => Self::Moderate,
            3 => Self::Severe,
            4 => Self::Critical,
            5 => Self::Emergency,
            6 => Self::Shutdown,
            _ => return None,
        })
    }

    /// Etiqueta estable para eventos/JSON.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Nominal => "nominal",
            Self::Light => "light",
            Self::Moderate => "moderate",
            Self::Severe => "severe",
            Self::Critical => "critical",
            Self::Emergency => "emergency",
            Self::Shutdown => "shutdown",
        }
    }

    /// Etiqueta breve en español para la UI.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Nominal => "Nominal",
            Self::Light => "Leve",
            Self::Moderate => "Moderado",
            Self::Severe => "Severo",
            Self::Critical => "Crítico",
            Self::Emergency => "Emergencia",
            Self::Shutdown => "Apagado",
        }
    }

    /// Nivel del indicador del panel.
    #[must_use]
    pub fn level(self) -> ThermalLevel {
        match self {
            Self::Nominal => ThermalLevel::Normal,
            Self::Light => ThermalLevel::Warm,
            Self::Moderate => ThermalLevel::Hot,
            Self::Severe | Self::Critical | Self::Emergency | Self::Shutdown => {
                ThermalLevel::Critical
            }
        }
    }
}

/// Una zona térmica legible de `/sys/class/thermal`.
#[derive(Debug, Clone, PartialEq)]
pub struct ThermalZone {
    /// `type` de la zona (p. ej. `cpu-thermal`, `battery`).
    pub name: String,
    /// Temperatura en °C.
    pub temp_c: f32,
}

/// Lectura térmica del host: la zona más caliente y todas las legibles.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ThermalSnapshot {
    /// Temperatura de la zona más caliente, si hay alguna legible.
    pub hottest_c: Option<f32>,
    /// Nombre de esa zona.
    pub hottest_zone: Option<String>,
    /// Zonas legibles ordenadas de más caliente a más fría.
    pub zones: Vec<ThermalZone>,
    /// Temperatura de la batería en °C (BatteryManager o power_supply);
    /// respaldo cuando no hay zonas sysfs legibles.
    pub battery_temp_c: Option<f32>,
    /// Estado térmico del sistema Android (`AThermalManager`), si existe.
    pub android_status: Option<AndroidThermalStatus>,
    /// Presión térmica de Android (`AThermal_getThermalHeadroom`, 10 s):
    /// 0.0 lejos del umbral severo, 1.0 = severo, >1.0 más allá. Pese al
    /// nombre «headroom» de la API, crece con la carga térmica.
    pub android_thermal_pressure: Option<f32>,
    /// Motivo cuando no hay lecturas (SELinux, sin sensores…).
    pub note: Option<String>,
}

impl ThermalSnapshot {
    /// Temperatura que muestra el panel: la zona más caliente de sysfs o,
    /// si no hay, la de la batería.
    #[must_use]
    pub fn reading_c(&self) -> Option<f32> {
        self.hottest_c.or(self.battery_temp_c)
    }

    /// Zona o fuente de [`Self::reading_c`].
    #[must_use]
    pub fn reading_zone(&self) -> Option<&str> {
        if let Some(zone) = self.hottest_zone.as_deref() {
            Some(zone)
        } else if self.battery_temp_c.is_some() {
            Some("batería")
        } else {
            None
        }
    }

    /// Nivel térmico del panel: el peor entre la zona más caliente (o, sin
    /// zonas, la batería) y el estado térmico que reporta Android.
    #[must_use]
    pub fn level(&self) -> Option<ThermalLevel> {
        let by_status = self.android_status.map(AndroidThermalStatus::level);
        if let Some(temp) = self.hottest_c {
            let by_zone = ThermalLevel::from_temp(temp);
            return Some(by_status.map_or(by_zone, |status| by_zone.max(status)));
        }
        let by_battery = self.battery_temp_c.map(ThermalLevel::from_battery_temp);
        match (by_battery, by_status) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }
}

/// Estado de la batería leído de `/sys/class/power_supply`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BatteryStatus {
    /// Capacidad 0–100 %.
    pub capacity_pct: Option<u8>,
    /// `status` tal cual (`Charging`, `Discharging`, `Full`…).
    pub status: Option<String>,
    /// Temperatura de la batería en °C.
    pub temp_c: Option<f32>,
    /// Voltaje en V.
    pub voltage_v: Option<f32>,
    /// Potencia instantánea en W (voltaje × |corriente|), si ambos existen.
    pub power_w: Option<f32>,
}

/// Identidad estática del dispositivo (se lee una vez y se cachea).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HostDeviceInfo {
    /// Fabricante (`ro.product.manufacturer` en Android).
    pub manufacturer: Option<String>,
    /// Modelo (`ro.product.model` en Android).
    pub model: Option<String>,
    /// Plataforma/hardware (`ro.board.platform` o `ro.hardware`).
    pub hardware: Option<String>,
    /// Nivel de API Android (`ro.build.version.sdk`), si existe.
    pub android_sdk: Option<u32>,
    /// Release del kernel (`/proc/sys/kernel/osrelease`).
    pub kernel: Option<String>,
}

/// Clúster de un núcleo del host según su frecuencia máxima: big.LITTLE.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CpuCluster {
    /// Núcleo de mayor frecuencia (big).
    Big,
    /// Frecuencia intermedia (algunos SoC de tres clústeres).
    Mid,
    /// Núcleo de menor frecuencia (little).
    Little,
    /// Sin clasificar: no se pudo leer la frecuencia máxima.
    Unknown,
}

impl CpuCluster {
    /// Etiqueta estable para el JSON de diagnóstico.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Big => "big",
            Self::Mid => "mid",
            Self::Little => "little",
            Self::Unknown => "unknown",
        }
    }

    /// Etiqueta breve para agrupar celdas en la UI.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Big => "big",
            Self::Mid => "mid",
            Self::Little => "little",
            Self::Unknown => "núcleos",
        }
    }
}

/// Un núcleo de CPU del host Android: id (`cpuN`), uso en el intervalo y
/// su clúster big.LITTLE.
#[derive(Debug, Clone, PartialEq)]
pub struct CpuCore {
    /// Número de núcleo que reporta `/proc/stat` (`cpu0`, `cpu1`…).
    pub id: usize,
    /// Uso 0–100 % en el intervalo; `None` en la primera muestra.
    pub pct: Option<f32>,
    /// Clúster derivado de la frecuencia máxima.
    pub cluster: CpuCluster,
}

/// De dónde salió la lectura de CPU del host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HostCpuSource {
    /// Sin lectura fresca.
    #[default]
    Unavailable,
    /// `/proc/stat` del host leído directamente por la app.
    DirectProcStat,
    /// `/proc/stat` virtualizado por uProot y reportado por el agente del
    /// guest (el host bloquea la lectura directa con SELinux).
    UprootGuest,
}

impl HostCpuSource {
    /// Etiqueta estable para el JSON de diagnóstico.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unavailable => "unavailable",
            Self::DirectProcStat => "direct_proc_stat",
            Self::UprootGuest => "uproot_guest",
        }
    }

    /// Etiqueta breve para la UI.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Unavailable => "sin lectura",
            Self::DirectProcStat => "directo",
            Self::UprootGuest => "uProot",
        }
    }
}

/// Estado de los núcleos del host en una muestra.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HostCpuSnapshot {
    /// Núcleos ordenados por id.
    pub cores: Vec<CpuCore>,
    /// Fuente de la lectura.
    pub source: HostCpuSource,
    /// Motivo o nota de la fuente (p. ej. bloqueo de SELinux).
    pub note: Option<String>,
}

impl HostCpuSnapshot {
    /// Clúster de la lectura, si hay núcleos.
    #[must_use]
    pub fn cluster_of(&self, id: usize) -> Option<CpuCluster> {
        self.cores
            .iter()
            .find(|core| core.id == id)
            .map(|core| core.cluster)
    }
}

/// Snapshot del host que consume el monitor del panel.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HostSnapshot {
    /// Epoch ms de esta lectura.
    pub sampled_at_ms: u64,
    /// Térmica del dispositivo.
    pub thermal: ThermalSnapshot,
    /// Batería, si el host la expone.
    pub battery: Option<BatteryStatus>,
    /// Identidad estática del dispositivo.
    pub device: HostDeviceInfo,
    /// Uptime del kernel en segundos (`/proc/uptime`).
    pub uptime_s: Option<f64>,
    /// CPU del host por núcleo (big.LITTLE) y su fuente.
    pub cpu: HostCpuSnapshot,
}

/// Lee la identidad estática del host una sola vez.
#[must_use]
pub fn sample_host_device() -> HostDeviceInfo {
    let kernel = read_trim("/proc/sys/kernel/osrelease");
    let mut info = HostDeviceInfo {
        kernel,
        ..Default::default()
    };
    if cfg!(target_os = "android") {
        info.manufacturer = getprop("ro.product.manufacturer");
        info.model = getprop("ro.product.model");
        info.hardware = getprop("ro.board.platform").or_else(|| getprop("ro.hardware"));
        info.android_sdk = getprop("ro.build.version.sdk").and_then(|v| v.parse().ok());
    }
    info
}

/// Intervalo mínimo entre refrescos de los sensores lentos del host
/// (batería, térmica y uptime). Entre refrescos se reutiliza la última
/// lectura: en Android la sonda JNI/NDK es cara y no cambia cada segundo.
pub const SENSOR_REFRESH_INTERVAL: Duration = Duration::from_secs(5);

/// Resultado de una muestra del host con caché de sensores lentos.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HostSample {
    /// Snapshot del host; `sampled_at_ms` es siempre el instante pedido y
    /// `cpu` queda vacío para que el monitor lo rellene con
    /// [`HostCpuSampler`].
    pub snapshot: HostSnapshot,
    /// `true` si esta llamada releyó batería/térmica/uptime (caché vencida).
    pub sensor_refreshed: bool,
    /// Duración medida de la lectura lenta en ms; `0.0` si sirvió caché.
    pub sensors_ms: f32,
}

/// Caché de un solo hilo para los sensores lentos del host (batería,
/// térmica y uptime). La primera llamada refresca; las siguientes reutilizan
/// la lectura hasta [`SENSOR_REFRESH_INTERVAL`]. La CPU no se cachea: la
/// muestrea [`HostCpuSampler`] en cada tick.
#[derive(Debug, Default)]
pub struct HostSensorCache {
    last_refresh: Option<Instant>,
    battery: Option<BatteryStatus>,
    thermal: ThermalSnapshot,
    uptime_s: Option<f64>,
}

/// Margen para que el tick de 1 s que cae en el 5.º segundo no se salte al
/// 6.º por jitter: el refresco efectivo sigue siendo cada ~5 s (nunca más
/// tarde que el intervalo pedido).
const SENSOR_REFRESH_TOLERANCE: Duration = Duration::from_millis(100);

impl HostSensorCache {
    /// Toma una muestra del host reutilizando los sensores lentos cuando
    /// todavía no pasó [`SENSOR_REFRESH_INTERVAL`] desde el último refresco.
    /// La cadencia se mide con `Instant` (monotónico): un salto del reloj
    /// de pared no dispara refrescos extra ni retrasa los sensores.
    #[must_use]
    pub fn sample(&mut self, device: &HostDeviceInfo, sampled_at_ms: u64) -> HostSample {
        let refresh = self.last_refresh.is_none_or(|last| {
            last.elapsed() + SENSOR_REFRESH_TOLERANCE >= SENSOR_REFRESH_INTERVAL
        });
        let (sensor_refreshed, sensors_ms) = if refresh {
            let started = Instant::now();
            let battery = sample_battery();
            let mut thermal = sample_thermal();
            thermal.battery_temp_c = battery.as_ref().and_then(|b| b.temp_c);
            let uptime_s = sample_uptime_s();
            self.battery = battery;
            self.thermal = thermal;
            self.uptime_s = uptime_s;
            self.last_refresh = Some(Instant::now());
            (true, started.elapsed().as_secs_f32() * 1000.0)
        } else {
            (false, 0.0)
        };
        HostSample {
            snapshot: HostSnapshot {
                sampled_at_ms,
                thermal: self.thermal.clone(),
                battery: self.battery.clone(),
                device: device.clone(),
                uptime_s: self.uptime_s,
                cpu: HostCpuSnapshot::default(),
            },
            sensor_refreshed,
            sensors_ms,
        }
    }
}

/// Toma una lectura fresca de sensores del host con la identidad ya leída.
///
/// Se implementa con una [`HostSensorCache`] de un solo uso: siempre lee
/// batería, térmica y uptime en el momento.
#[must_use]
pub fn sample_host(device: &HostDeviceInfo, sampled_at_ms: u64) -> HostSnapshot {
    HostSensorCache::default()
        .sample(device, sampled_at_ms)
        .snapshot
}

/// Contadores crudos de un núcleo de `/proc/stat` (ticks).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CoreTicks {
    id: usize,
    total: u64,
    idle: u64,
}

/// Muestreador stateful de CPU del host: intenta `/proc/stat` directo
/// (Linux de escritorio o Android permisivo) y, si SELinux lo bloquea,
/// usa las métricas por núcleo del agente del guest (que lee el
/// `/proc/stat` virtualizado por uProot, sintetizado desde el host).
/// La topología big.LITTLE sale de las frecuencias máximas de
/// `/sys/devices/system/cpu/cpu*/cpufreq`.
#[derive(Debug, Default)]
pub struct HostCpuSampler {
    prev: Vec<CoreTicks>,
    topology: Option<Vec<Option<u64>>>,
    topology_attempted: bool,
}

impl HostCpuSampler {
    /// Crea un muestreador sin baseline.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Toma una muestra con el `GuestStats` fresco del feed, si existe.
    /// La primera lectura directa no tiene delta (`pct: None`); la
    /// siguiente ya da porcentajes por núcleo.
    #[must_use]
    pub fn sample(&mut self, guest: Option<&GuestStats>) -> HostCpuSnapshot {
        if let Some(current) = read_proc_stat() {
            let clusters = self.clusters_for_ids(&current.iter().map(|c| c.id).collect::<Vec<_>>());
            let cores = current
                .iter()
                .enumerate()
                .map(|(idx, ticks)| {
                    let prev = self.prev.iter().find(|p| p.id == ticks.id);
                    let pct = prev.and_then(|p| delta_cpu_pct(p, ticks));
                    CpuCore {
                        id: ticks.id,
                        pct,
                        cluster: clusters.get(idx).copied().unwrap_or(CpuCluster::Unknown),
                    }
                })
                .collect();
            self.prev = current;
            return HostCpuSnapshot {
                cores,
                source: HostCpuSource::DirectProcStat,
                note: None,
            };
        }

        // El host bloqueó /proc/stat (SELinux en Android): no arrastramos
        // baseline directo para el próximo intento.
        self.prev.clear();
        if let Some(stats) = guest
            && let Some(snapshot) = self.sample_guest(stats)
        {
            return snapshot;
        }

        HostCpuSnapshot {
            cores: Vec::new(),
            source: HostCpuSource::Unavailable,
            note: Some(
                "SELinux bloqueó /proc/stat del host; esperando al agente vía uProot.".to_owned(),
            ),
        }
    }

    /// Muestra de CPU a partir del `GuestStats` del agente (ruta de respaldo
    /// cuando SELinux bloquea `/proc/stat` directo; el agente lee el
    /// `/proc/stat` virtualizado por uProot). `None` si aún no hay núcleos.
    #[must_use]
    pub fn sample_guest(&mut self, stats: &GuestStats) -> Option<HostCpuSnapshot> {
        self.prev.clear();
        let ids: Vec<usize> = if stats.per_core_pct.is_empty() {
            (0..(stats.core_count as usize).min(256)).collect()
        } else {
            (0..stats.per_core_pct.len()).collect()
        };
        let clusters = self.clusters_for_ids(&ids);
        let cores: Vec<CpuCore> = ids
            .iter()
            .enumerate()
            .map(|(idx, id)| CpuCore {
                id: *id,
                pct: stats
                    .per_core_pct
                    .get(*id)
                    .map(|pct| pct.clamp(0.0, 100.0) as f32),
                cluster: clusters.get(idx).copied().unwrap_or(CpuCluster::Unknown),
            })
            .collect();
        if cores.is_empty() {
            return None;
        }
        Some(HostCpuSnapshot {
            cores,
            source: HostCpuSource::UprootGuest,
            note: Some(
                "SELinux bloquea /proc/stat directo; leído vía uProot (puede limitar núcleos virtuales)."
                    .to_owned(),
            ),
        })
    }

    fn clusters_for_ids(&mut self, ids: &[usize]) -> Vec<CpuCluster> {
        if !self.topology_attempted {
            self.topology_attempted = true;
            self.topology = Some(load_cpu_max_freqs());
        }
        match &self.topology {
            Some(freqs) => classify_clusters(freqs, ids),
            None => vec![CpuCluster::Unknown; ids.len()],
        }
    }
}

/// Lee y parsea `/proc/stat` del host; `None` si SELinux lo niega o no
/// hay líneas `cpuN` legibles.
fn read_proc_stat() -> Option<Vec<CoreTicks>> {
    let text = fs::read_to_string("/proc/stat").ok()?;
    let cores = parse_proc_stat(&text);
    (!cores.is_empty()).then_some(cores)
}

/// Parsea las líneas `cpuN` de `/proc/stat`: total = primeros 8 campos
/// (user…steal), idle = idle + iowait. La línea agregada `cpu ` se ignora.
fn parse_proc_stat(text: &str) -> Vec<CoreTicks> {
    let mut cores = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(label) = parts.next() else {
            continue;
        };
        let Some(id_str) = label.strip_prefix("cpu") else {
            continue;
        };
        let Ok(id) = id_str.parse::<usize>() else {
            continue;
        };
        let mut vals = Vec::with_capacity(8);
        for part in parts.take(8) {
            let Ok(value) = part.parse::<u64>() else {
                break;
            };
            vals.push(value);
        }
        if vals.len() < 4 {
            continue;
        }
        let idle = vals[3].saturating_add(vals.get(4).copied().unwrap_or(0));
        let total = vals.iter().fold(0_u64, |acc, v| acc.saturating_add(*v));
        cores.push(CoreTicks { id, total, idle });
    }
    cores.sort_by_key(|core| core.id);
    cores
}

fn delta_cpu_pct(prev: &CoreTicks, now: &CoreTicks) -> Option<f32> {
    if now.total <= prev.total {
        return None;
    }
    let dt = now.total - prev.total;
    let di = now.idle.saturating_sub(prev.idle).min(dt);
    Some(((dt - di) as f64 / dt as f64 * 100.0).clamp(0.0, 100.0) as f32)
}

/// Frecuencia máxima (kHz) por id de núcleo leída de
/// `/sys/devices/system/cpu/cpu*/cpufreq`.
fn load_cpu_max_freqs() -> Vec<Option<u64>> {
    let Ok(entries) = fs::read_dir("/sys/devices/system/cpu") else {
        return Vec::new();
    };
    let mut freqs: Vec<Option<u64>> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Some(id) = name
            .strip_prefix("cpu")
            .and_then(|suffix| suffix.parse::<usize>().ok())
        else {
            continue;
        };
        let cpufreq = entry.path().join("cpufreq");
        let freq = read_trim_from(&cpufreq, "cpuinfo_max_freq")
            .and_then(|value| value.parse::<u64>().ok())
            .or_else(|| {
                read_trim_from(&cpufreq, "scaling_max_freq")
                    .and_then(|value| value.parse::<u64>().ok())
            });
        if freqs.len() <= id {
            freqs.resize(id + 1, None);
        }
        freqs[id] = freq;
    }
    freqs
}

/// Clasifica cada id como Big/Mid/Little comparando su frecuencia máxima
/// con el mínimo y el máximo del SoC. Si todas las frecuencias son
/// iguales (o no hay lecturas), no se inventa un clúster: `Unknown`.
fn classify_clusters(freqs: &[Option<u64>], ids: &[usize]) -> Vec<CpuCluster> {
    let known: Vec<u64> = freqs.iter().flatten().copied().collect();
    let min = known.iter().min().copied();
    let max = known.iter().max().copied();
    let split = matches!((min, max), (Some(a), Some(b)) if a < b);
    ids.iter()
        .map(|id| {
            if !split {
                return CpuCluster::Unknown;
            }
            match freqs.get(*id).copied().flatten() {
                Some(freq) if Some(freq) == max => CpuCluster::Big,
                Some(freq) if Some(freq) == min => CpuCluster::Little,
                Some(_) => CpuCluster::Mid,
                None => CpuCluster::Unknown,
            }
        })
        .collect()
}

/// Lee y clasifica las zonas de `/sys/class/thermal/thermal_zone*`.
#[must_use]
pub fn sample_thermal() -> ThermalSnapshot {
    const BASE: &str = "/sys/class/thermal";
    let entries = match fs::read_dir(BASE) {
        Ok(entries) => entries,
        Err(err) => {
            let note = match err.kind() {
                std::io::ErrorKind::PermissionDenied => {
                    "Permiso denegado en /sys/class/thermal (SELinux en Android)"
                }
                std::io::ErrorKind::NotFound => "Sin /sys/class/thermal en este host",
                _ => "Sin /sys/class/thermal accesible",
            };
            return finish_thermal(Vec::new(), Some(note.to_owned()));
        }
    };
    let mut zones = Vec::new();
    for entry in entries.flatten() {
        let dir_name = entry.file_name().to_string_lossy().into_owned();
        if !dir_name.starts_with("thermal_zone") {
            continue;
        }
        let path = entry.path();
        let Some(temp_c) = read_thermal_temp(&path) else {
            continue;
        };
        let name = fs::read_to_string(path.join("type"))
            .map(|s| s.trim().to_owned())
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or(dir_name);
        zones.push(ThermalZone { name, temp_c });
    }
    let note = zones
        .is_empty()
        .then(|| "Sensores térmicos no legibles (permisos o sin thermal_zone)".to_owned());
    finish_thermal(zones, note)
}

/// Ordena las zonas, elige la más caliente y suma la sonda Android
/// (`AThermalManager`) para el estado térmico solo cuando no hay zonas
/// sysfs legibles: en Android `/sys/class/thermal` suele estar bloqueado
/// por SELinux y ahí sí aporta; en escritorio con zonas legibles se evita
/// la sonda Android (no aplica y cuesta abrir `libandroid.so`).
fn finish_thermal(mut zones: Vec<ThermalZone>, note: Option<String>) -> ThermalSnapshot {
    zones.sort_by(|a, b| b.temp_c.total_cmp(&a.temp_c));
    let hottest = zones.first();
    let android = if zones.is_empty() {
        crate::services::host_android::thermal()
    } else {
        Default::default()
    };
    ThermalSnapshot {
        hottest_c: hottest.map(|z| z.temp_c),
        hottest_zone: hottest.map(|z| z.name.clone()),
        zones,
        battery_temp_c: None,
        android_status: android.status,
        android_thermal_pressure: android.thermal_pressure,
        note,
    }
}

fn read_thermal_temp(path: &Path) -> Option<f32> {
    let raw = fs::read_to_string(path.join("temp")).ok()?;
    let value = raw.trim().parse::<f32>().ok()?;
    if !value.is_finite() {
        return None;
    }
    // Estándar Linux: mili-°C (45000). Algunos vendors exponen °C (45).
    let temp_c = if value.abs() > 200.0 {
        value / 1000.0
    } else {
        value
    };
    (-40.0..=150.0).contains(&temp_c).then_some(temp_c)
}

/// Lee la primera batería de `/sys/class/power_supply`, si existe.
///
/// Si sysfs ya dio los cuatro campos relevantes (capacidad, estado,
/// temperatura y voltaje) no se consulta `BatteryManager`: en Android
/// sysfs falla por SELinux y sí se usa la sonda JNI, pero el monitor la
/// llama como mucho cada [`SENSOR_REFRESH_INTERVAL`] gracias a la caché.
#[must_use]
pub fn sample_battery() -> Option<BatteryStatus> {
    let sysfs = sample_battery_sysfs();
    if let Some(s) = sysfs.as_ref()
        && s.capacity_pct.is_some()
        && s.status.is_some()
        && s.temp_c.is_some()
        && s.voltage_v.is_some()
    {
        return sysfs;
    }
    let android = crate::services::host_android::battery();
    match (sysfs, android) {
        (Some(mut s), Some(a)) => {
            s.capacity_pct = s.capacity_pct.or(a.capacity_pct);
            s.status = s.status.or(a.status);
            s.temp_c = s.temp_c.or(a.temp_c);
            s.voltage_v = s.voltage_v.or(a.voltage_v);
            s.power_w = s.power_w.or(a.power_w);
            Some(s)
        }
        (Some(s), None) => Some(s),
        (None, a) => a,
    }
}

/// Lee la batería de `/sys/class/power_supply` (SELinux lo bloquea en el
/// dominio de la app; en Android entra el respaldo `BatteryManager`).
fn sample_battery_sysfs() -> Option<BatteryStatus> {
    let entries = fs::read_dir("/sys/class/power_supply").ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = fs::read_to_string(path.join("type")) else {
            continue;
        };
        if !kind.trim().eq_ignore_ascii_case("battery") {
            continue;
        }
        let capacity_pct = read_trim_from(&path, "capacity")
            .and_then(|v| v.parse::<u8>().ok())
            .filter(|v| *v <= 100);
        let status = read_trim_from(&path, "status");
        let temp_c = read_trim_from(&path, "temp")
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .map(|v| {
                if v.abs() > 1000.0 {
                    v / 1000.0
                } else if v.abs() > 100.0 {
                    v / 10.0
                } else {
                    v
                }
            })
            .filter(|v| (-40.0..=100.0).contains(v));
        let voltage_v = read_trim_from(&path, "voltage_now")
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| {
                if v > 100_000.0 {
                    v / 1_000_000.0
                } else if v > 100.0 {
                    v / 1_000.0
                } else {
                    v
                }
            });
        let current_a = read_trim_from(&path, "current_now")
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .map(|v| {
                let a = if v.abs() > 1000.0 {
                    v / 1_000_000.0
                } else {
                    v / 1000.0
                };
                a.abs()
            });
        let power_w = match (voltage_v, current_a) {
            (Some(v), Some(a)) => Some(v * a),
            _ => None,
        };
        if capacity_pct.is_none()
            && status.is_none()
            && temp_c.is_none()
            && voltage_v.is_none()
            && power_w.is_none()
        {
            continue;
        }
        return Some(BatteryStatus {
            capacity_pct,
            status,
            temp_c,
            voltage_v,
            power_w,
        });
    }
    None
}

/// Uptime del kernel en segundos (`/proc/uptime`), compartido con el guest.
#[must_use]
pub fn sample_uptime_s() -> Option<f64> {
    let text = fs::read_to_string("/proc/uptime").ok()?;
    let value = text.split_whitespace().next()?.parse::<f64>().ok()?;
    (value.is_finite() && value >= 0.0).then_some(value)
}

fn read_trim(path: &str) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn read_trim_from(dir: &Path, file: &str) -> Option<String> {
    let text = fs::read_to_string(dir.join(file)).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn getprop(key: &str) -> Option<String> {
    let output = Command::new("getprop").arg(key).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!value.is_empty()).then_some(value)
}
