//! Sensores y datos del host Android (térmica, batería, modelo, kernel).
//!
//! Todo es best-effort y sin NSH: el monitor del panel corre en un hilo del
//! engine y lee `/sys`/`/proc` (y `getprop` en Android). Si SELinux o el
//! fabricante bloquean un sensor, el snapshot lleva `None` y una `note`
//! explicando por qué — nunca se inventa una temperatura.
//!
//! El kernel que ve el guest uProot es el del dispositivo (comparten
//! kernel), así que `kernel`/`uptime_s` describen ese mismo kernel; se
//! etiquetan como tales en la UI.

use std::fs;
use std::path::Path;
use std::process::Command;

/// Umbrales (°C) del indicador térmico del panel: normal < 45, tibio
/// 45–60, caliente 60–75, crítico ≥ 75. Son umbrales de interfaz, no una
/// política térmica del dispositivo (cada fabricante tiene los suyos).
const WARM_C: f32 = 45.0;
const HOT_C: f32 = 60.0;
const CRITICAL_C: f32 = 75.0;

/// Estado térmico derivado de la temperatura más alta legible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    /// Motivo cuando no hay lecturas (SELinux, sin sensores…).
    pub note: Option<String>,
}

impl ThermalSnapshot {
    /// Nivel térmico de la lectura más caliente.
    #[must_use]
    pub fn level(&self) -> Option<ThermalLevel> {
        self.hottest_c.map(ThermalLevel::from_temp)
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

/// Toma una lectura fresca de sensores del host con la identidad ya leída.
#[must_use]
pub fn sample_host(device: &HostDeviceInfo, sampled_at_ms: u64) -> HostSnapshot {
    HostSnapshot {
        sampled_at_ms,
        thermal: sample_thermal(),
        battery: sample_battery(),
        device: device.clone(),
        uptime_s: sample_uptime_s(),
    }
}

/// Lee y clasifica las zonas de `/sys/class/thermal/thermal_zone*`.
#[must_use]
pub fn sample_thermal() -> ThermalSnapshot {
    const BASE: &str = "/sys/class/thermal";
    let Ok(entries) = fs::read_dir(BASE) else {
        return ThermalSnapshot {
            note: Some("Sin /sys/class/thermal accesible".to_owned()),
            ..Default::default()
        };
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
    if zones.is_empty() {
        return ThermalSnapshot {
            note: Some("Sensores no legibles (SELinux o sin thermal_zone)".to_owned()),
            ..Default::default()
        };
    }
    zones.sort_by(|a, b| b.temp_c.total_cmp(&a.temp_c));
    let hottest = &zones[0];
    ThermalSnapshot {
        hottest_c: Some(hottest.temp_c),
        hottest_zone: Some(hottest.name.clone()),
        zones,
        note: None,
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
#[must_use]
pub fn sample_battery() -> Option<BatteryStatus> {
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
