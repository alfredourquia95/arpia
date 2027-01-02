//! Diagnóstico del Panel de recursos: un struct plano con todo lo que la UI
//! puede leer (NSH ambient + feed del guest + host + red + eventos) y su
//! serialización JSON para copiar al portapapeles.
//!
//! La UI NSH rellena los campos de plataforma (que solo ella puede leer con
//! `ambient`) y llama a [`PanelDiagnostics::to_json`]; aquí no hay NSH.

use std::time::Instant;

use arpia_core::agent::{GuestMemory, GuestStats};
use serde_json::{Value, json};

use crate::services::host_probe::HostSnapshot;
use crate::services::net_probe::{Connectivity, NetworkFacts, ProbeResult};
use crate::services::panel_events::PanelEvent;

/// Ventana de telemetría de rendimiento: 30 muestras a 1 Hz.
pub const MEASUREMENT_WINDOW: usize = 30;

/// Tiempos medidos del muestreo host del monitor y de los refrescos lentos
/// de sensores (batería, térmica, uptime).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HostTimings {
    /// Número total de muestras host tomadas.
    pub samples: u64,
    /// Duración de la última muestra host (ms).
    pub host_sample_last_ms: f32,
    /// Duración media de las muestras host (ms).
    pub host_sample_avg_ms: f32,
    /// Duración máxima observada de una muestra host (ms).
    pub host_sample_max_ms: f32,
    /// Número de refrescos lentos de sensores.
    pub sensor_refreshes: u64,
    /// Duración del último refresco lento de sensores (ms).
    pub sensor_refresh_last_ms: f32,
}

/// Una muestra de rendimiento del panel (la toma la UI una vez por segundo
/// mientras el panel está visible).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PerfSample {
    /// FPS medidos por NSH.
    pub fps: Option<f32>,
    /// % de frames descartados (0–100).
    pub dropped_pct: Option<f32>,
    /// Memoria del proceso según NSH (bytes).
    pub memory_bytes: Option<u64>,
    /// CPU del proceso Arpía (%) leída de `/proc/self/stat`; `None` en la
    /// primera muestra o si el kernel no permite leerla.
    pub cpu_pct: Option<f32>,
}

/// Anillo fijo de las últimas muestras de rendimiento del panel.
#[derive(Debug, Default)]
pub struct PanelMeasurement {
    samples: Vec<PerfSample>,
    cpu: ProcessCpuSampler,
}

impl PanelMeasurement {
    /// Anillo vacío con capacidad para la ventana completa (sin realocar
    /// al empujar).
    #[must_use]
    pub fn new() -> Self {
        Self {
            samples: Vec::with_capacity(MEASUREMENT_WINDOW),
            cpu: ProcessCpuSampler::default(),
        }
    }

    /// Registra una muestra; la CPU del proceso se mide aquí para que el
    /// delta sea entre muestras consecutivas del panel.
    pub fn record(
        &mut self,
        fps: Option<f32>,
        dropped_pct: Option<f32>,
        memory_bytes: Option<u64>,
    ) {
        let cpu_pct = self.cpu.sample();
        if self.samples.len() == MEASUREMENT_WINDOW {
            self.samples.remove(0);
        }
        self.samples.push(PerfSample {
            fps,
            dropped_pct,
            memory_bytes,
            cpu_pct,
        });
    }

    /// Muestras en orden cronológico (de la más vieja a la más nueva).
    #[must_use]
    pub fn samples(&self) -> &[PerfSample] {
        &self.samples
    }
}

/// % de CPU del propio proceso entre dos lecturas de `/proc/self/stat`.
#[derive(Debug, Default)]
struct ProcessCpuSampler {
    last: Option<(Instant, u64)>,
}

impl ProcessCpuSampler {
    fn sample(&mut self) -> Option<f32> {
        #[cfg(unix)]
        {
            let ticks = process_cpu_ticks()?;
            let now = Instant::now();
            let pct = match self.last {
                Some((prev_at, prev_ticks)) => {
                    let elapsed = now.saturating_duration_since(prev_at).as_secs_f64();
                    if elapsed <= 0.0 {
                        None
                    } else {
                        let delta = ticks.saturating_sub(prev_ticks) as f64;
                        Some(((delta / clock_ticks_per_second() / elapsed) * 100.0) as f32)
                    }
                }
                None => None,
            };
            self.last = Some((now, ticks));
            pct
        }
        #[cfg(not(unix))]
        {
            None
        }
    }
}

/// utime + stime del proceso (campos 14 y 15 de `/proc/self/stat`).
#[cfg(unix)]
fn process_cpu_ticks() -> Option<u64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    // `comm` (campo 2) puede contener espacios o paréntesis: se corta por
    // el último `)` y se cuentan los campos desde `state` (campo 3).
    let (_, after_comm) = stat.rsplit_once(')')?;
    let mut fields = after_comm.split_whitespace();
    let utime = fields.nth(11)?.parse::<u64>().ok()?;
    let stime = fields.next()?.parse::<u64>().ok()?;
    Some(utime.saturating_add(stime))
}

/// `USER_HZ` del kernel (100 en Linux/Android; se consulta una vez).
#[cfg(unix)]
fn clock_ticks_per_second() -> f64 {
    use std::sync::OnceLock;
    static HZ: OnceLock<f64> = OnceLock::new();
    *HZ.get_or_init(|| {
        // SAFETY: `sysconf(_SC_CLK_TCK)` es una consulta sin punteros.
        let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        if hz > 0 { hz as f64 } else { 100.0 }
    })
}

fn round_finite(value: f32, factor: f32) -> Option<f32> {
    value.is_finite().then(|| (value * factor).round() / factor)
}

/// Snapshot serializable del laboratorio para copiar/compartir.
#[derive(Debug, Clone, Default)]
pub struct PanelDiagnostics {
    /// Epoch ms de la copia.
    pub generated_at_ms: u64,
    /// Nombre de la app (`app_info().name`).
    pub app_name: Option<String>,
    /// Id de la app.
    pub app_id: Option<String>,
    /// Versión de la app.
    pub app_version: Option<String>,
    /// Build de la app.
    pub app_build: Option<u64>,
    /// `true` si la build es de desarrollo.
    pub app_development: bool,
    /// Versión de NSH (`nsh_core::element::description::VERSION`).
    pub nsh_version: String,
    /// SO (`os().name()`).
    pub platform: String,
    /// Versión del SO (`os_version()` → "major.minor").
    pub os_version: String,
    /// Idioma/forma del dispositivo.
    pub idiom: String,
    /// Ciclo de vida actual.
    pub lifecycle: String,
    /// Idioma preferido.
    pub language: String,
    /// Zona horaria.
    pub time_zone: String,
    /// Unidad de temperatura configurada.
    pub temperature_unit: String,
    /// Tamaño lógico de la ventana en pt.
    pub window_pt: Option<(f32, f32)>,
    /// Densidad de píxeles.
    pub pixel_ratio: Option<f32>,
    /// Escala de fuente.
    pub font_scale: Option<f32>,
    /// FPS medidos por NSH (si disponibles).
    pub fps: Option<f32>,
    /// Tasa de refresco de la pantalla (Hz).
    pub refresh_hz: Option<f32>,
    /// % de frames descartados (0–100).
    pub dropped_pct: Option<f32>,
    /// Memoria del proceso según el monitor de NSH (bytes).
    pub interface_memory_bytes: Option<u64>,
    /// `true` si el sistema pide reducir movimiento.
    pub reduce_motion: bool,
    /// Últimas muestras de rendimiento (hasta [`MEASUREMENT_WINDOW`]).
    pub measurement: Vec<PerfSample>,
    /// Epoch ms de las últimas sondas de red terminadas (hasta 8).
    pub probe_times_ms: Vec<u64>,
    /// Epoch ms de las últimas muestras host (hasta 16).
    pub host_sample_times_ms: Vec<u64>,
    /// Epoch ms de los últimos refrescos de sensores lentos (hasta 8).
    pub sensor_sample_times_ms: Vec<u64>,
    /// Tiempos medidos del muestreo host y de los refrescos de sensores.
    pub host_timings: HostTimings,
    /// Hechos de red actuales.
    pub network: NetworkFacts,
    /// Conectividad efectiva.
    pub connectivity: Connectivity,
    /// Última sonda de internet.
    pub probe: ProbeResult,
    /// Host (térmica, batería, CPU del host, dispositivo, uptime).
    pub host: HostSnapshot,
    /// Feed cargado al menos una vez.
    pub guest_loaded: bool,
    /// Error de conexión activo.
    pub guest_feed_error: bool,
    /// Último error visible (conexión o kill).
    pub guest_error: String,
    /// Reconexiones acumuladas.
    pub guest_reconnects: u64,
    /// Edad de la última muestra en ms.
    pub guest_last_sample_age_ms: Option<u64>,
    /// Filas totales de la tabla de procesos.
    pub guest_process_count: usize,
    /// Procesos vivos (sin zombies).
    pub guest_active_processes: u32,
    /// Memoria del guest.
    pub guest_memory: Option<GuestMemory>,
    /// Métricas globales del guest.
    pub guest_stats: Option<GuestStats>,
    /// Último resultado de kill.
    pub guest_last_kill: String,
    /// Versión del daemon en el guest.
    pub guest_agent_version: String,
    /// Rootfs del guest.
    pub guest_rootfs_id: String,
    /// Eventos del panel (cronológico).
    pub events: Vec<PanelEvent>,
}

impl PanelDiagnostics {
    /// Serializa el diagnóstico a JSON indentado (nunca falla: si el
    /// serializer fallara, devuelve `{}`).
    #[must_use]
    pub fn to_json(&self) -> String {
        let host = &self.host;
        let device = &host.device;
        let thermal = &host.thermal;
        let battery = host.battery.as_ref().map(|b| {
            json!({
                "capacity_pct": b.capacity_pct,
                "status": b.status,
                "temp_c": b.temp_c,
                "voltage_v": b.voltage_v,
                "power_w": b.power_w,
            })
        });
        let events: Vec<Value> = self
            .events
            .iter()
            .map(|e| {
                json!({
                    "at_ms": e.at_ms,
                    "kind": e.kind.as_str(),
                    "text": e.text,
                })
            })
            .collect();
        let measurement_samples: Vec<Value> = self
            .measurement
            .iter()
            .map(|s| {
                json!({
                    "fps": s.fps.and_then(|v| round_finite(v, 1000.0)),
                    "dropped_pct": s.dropped_pct.and_then(|v| round_finite(v, 100.0)),
                    "memory_bytes": s.memory_bytes,
                    "cpu_pct": s.cpu_pct.and_then(|v| round_finite(v, 100.0)),
                })
            })
            .collect();
        let fps_values: Vec<f32> = self
            .measurement
            .iter()
            .filter_map(|s| s.fps)
            .filter(|v| v.is_finite())
            .collect();
        let dropped_values: Vec<f32> = self
            .measurement
            .iter()
            .filter_map(|s| s.dropped_pct)
            .filter(|v| v.is_finite())
            .collect();
        let cpu_values: Vec<f32> = self
            .measurement
            .iter()
            .filter_map(|s| s.cpu_pct)
            .filter(|v| v.is_finite())
            .collect();
        let memory_values: Vec<u64> = self
            .measurement
            .iter()
            .filter_map(|s| s.memory_bytes)
            .collect();
        let fps_avg = (!fps_values.is_empty())
            .then(|| fps_values.iter().sum::<f32>() / fps_values.len() as f32)
            .and_then(|v| round_finite(v, 1000.0));
        let fps_max = fps_values
            .iter()
            .copied()
            .reduce(f32::max)
            .and_then(|v| round_finite(v, 1000.0));
        let dropped_max_pct = dropped_values
            .iter()
            .copied()
            .reduce(f32::max)
            .and_then(|v| round_finite(v, 100.0));
        let cpu_avg_pct = (!cpu_values.is_empty())
            .then(|| cpu_values.iter().sum::<f32>() / cpu_values.len() as f32)
            .and_then(|v| round_finite(v, 100.0));
        let mem_max_bytes = memory_values.iter().copied().max();
        let value = json!({
            "generated_at_ms": self.generated_at_ms,
            "app": {
                "name": self.app_name,
                "id": self.app_id,
                "version": self.app_version,
                "build": self.app_build,
                "development": self.app_development,
                "nsh_version": self.nsh_version,
                "platform": self.platform,
                "os_version": self.os_version,
                "idiom": self.idiom,
                "lifecycle": self.lifecycle,
                "language": self.language,
                "time_zone": self.time_zone,
                "temperature_unit": self.temperature_unit,
                "window_pt": self.window_pt.map(|(w, h)| json!([w, h])),
                "pixel_ratio": self.pixel_ratio,
                "font_scale": self.font_scale,
                "fps": self.fps,
                "refresh_hz": self.refresh_hz,
                "dropped_pct": self.dropped_pct,
                "interface_memory_bytes": self.interface_memory_bytes,
                "reduce_motion": self.reduce_motion,
            },
            "measurement": {
                "window_s": MEASUREMENT_WINDOW,
                "samples_n": self.measurement.len(),
                "samples": measurement_samples,
                "fps_avg": fps_avg,
                "fps_max": fps_max,
                "dropped_max_pct": dropped_max_pct,
                "cpu_avg_pct": cpu_avg_pct,
                "mem_max_bytes": mem_max_bytes,
            },
            "monitor": {
                "probe_times_ms": self.probe_times_ms,
                "host_sample_times_ms": self.host_sample_times_ms,
                "sensor_sample_times_ms": self.sensor_sample_times_ms,
                "host_sample_ms": {
                    "last": round_finite(self.host_timings.host_sample_last_ms, 100.0),
                    "avg": round_finite(self.host_timings.host_sample_avg_ms, 100.0),
                    "max": round_finite(self.host_timings.host_sample_max_ms, 100.0),
                },
                "sensor_refresh": {
                    "count": self.host_timings.sensor_refreshes,
                    "last_ms": round_finite(self.host_timings.sensor_refresh_last_ms, 100.0),
                },
            },
            "network": {
                "link": self.network.link.as_str(),
                "expensive": self.network.expensive,
                "data_saver": self.network.data_saver,
                "connectivity": self.connectivity.as_str(),
                "probe": {
                    "state": self.probe.state.as_str(),
                    "checked_at_ms": self.probe.checked_at_ms,
                    "latency_ms": self.probe.latency_ms,
                    "endpoint": self.probe.endpoint,
                    "detail": self.probe.detail,
                },
            },
            "host": {
                "sampled_at_ms": host.sampled_at_ms,
                "uptime_s": host.uptime_s,
                "device": {
                    "manufacturer": device.manufacturer,
                    "model": device.model,
                    "hardware": device.hardware,
                    "android_sdk": device.android_sdk,
                    "kernel": device.kernel,
                },
                "thermal": {
                    "hottest_c": thermal.hottest_c,
                    "hottest_zone": thermal.hottest_zone,
                    "battery_temp_c": thermal.battery_temp_c,
                    "reading_c": thermal.reading_c(),
                    "reading_zone": thermal.reading_zone(),
                    "level": thermal.level().map(|l| l.as_str()),
                    "android_status": thermal.android_status.map(|s| s.as_str()),
                    "android_thermal_pressure": thermal.android_thermal_pressure,
                    "note": thermal.note,
                    "zones": thermal
                        .zones
                        .iter()
                        .map(|z| json!({ "name": z.name, "temp_c": z.temp_c }))
                        .collect::<Vec<_>>(),
                },
                "battery": battery,
                "cpu": {
                    "source": host.cpu.source.as_str(),
                    "note": host.cpu.note,
                    "cores": host
                        .cpu
                        .cores
                        .iter()
                        .map(|c| {
                            json!({
                                "id": c.id,
                                "pct": c.pct,
                                "cluster": c.cluster.as_str(),
                            })
                        })
                        .collect::<Vec<_>>(),
                },
            },
            "guest": {
                "loaded": self.guest_loaded,
                "feed_error": self.guest_feed_error,
                "error": self.guest_error,
                "reconnects": self.guest_reconnects,
                "last_sample_age_ms": self.guest_last_sample_age_ms,
                "process_count": self.guest_process_count,
                "active_processes": self.guest_active_processes,
                "memory": self.guest_memory,
                "stats": &self.guest_stats,
                "last_kill": self.guest_last_kill,
                "agent_version": self.guest_agent_version,
                "rootfs_id": self.guest_rootfs_id,
            },
            "events": events,
        });
        serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_owned())
    }
}
