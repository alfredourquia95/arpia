//! Diagnóstico del Panel de recursos: un struct plano con todo lo que la UI
//! puede leer (NSH ambient + feed del guest + host + red + eventos) y su
//! serialización JSON para copiar al portapapeles.
//!
//! La UI NSH rellena los campos de plataforma (que solo ella puede leer con
//! `ambient`) y llama a [`PanelDiagnostics::to_json`]; aquí no hay NSH.

use arpia_core::agent::{GuestMemory, GuestStats};
use serde_json::{Value, json};

use crate::services::host_probe::HostSnapshot;
use crate::services::net_probe::{Connectivity, NetworkFacts, ProbeResult};
use crate::services::panel_events::PanelEvent;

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
