//! Historial en anillo y salud del Panel de recursos (Fase B).
//!
//! El monitor del engine muestrea una vez por segundo y empuja
//! [`HistorySample`] (CPU global/por núcleo, RAM %, térmica). La UI solo
//! lee el anillo para dibujar la gráfica de 60 s y los sparklines; aquí
//! también vive el veredicto de salud (estable/atención/alerta) para que
//! la capa NSH no decida reglas de dominio.

use std::collections::VecDeque;
use std::sync::Arc;

use arpia_core::agent::{GuestMemory, GuestStats};

use crate::services::host_probe::ThermalLevel;
use crate::services::net_probe::Connectivity;

/// Ventana del historial: 60 muestras a 1 s = 60 s.
pub const HISTORY_CAPACITY: usize = 60;

/// Una muestra del panel (todos los valores ya normalizados a `f32`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HistorySample {
    /// Epoch ms de la muestra.
    pub at_ms: u64,
    /// CPU global 0–100 (`None` sin baseline o sin feed).
    pub cpu_pct: Option<f32>,
    /// CPU por núcleo 0–100; vacío si no hay lectura. Compartido con
    /// `Arc<[f32]>` para que clonar el historial (cada segundo, para
    /// publicar el snapshot) no duplique un Vec por cada una de las 60
    /// muestras.
    pub per_core_pct: Arc<[f32]>,
    /// RAM usada 0–100 (`None` sin `/proc/meminfo`).
    pub mem_pct: Option<f32>,
    /// Zona térmica más caliente en °C.
    pub thermal_c: Option<f32>,
}

/// Porcentaje de memoria usada a partir de `/proc/meminfo`.
#[must_use]
pub fn memory_pct(memory: &GuestMemory) -> Option<f32> {
    if memory.total_kb == 0 {
        return None;
    }
    let used = memory.total_kb.saturating_sub(memory.available_kb);
    Some((used as f32 / memory.total_kb as f32 * 100.0).clamp(0.0, 100.0))
}

/// Construye una muestra desde las lecturas del guest/host.
#[must_use]
pub fn make_sample(
    at_ms: u64,
    stats: Option<&GuestStats>,
    memory: Option<&GuestMemory>,
    thermal_c: Option<f32>,
) -> HistorySample {
    HistorySample {
        at_ms,
        cpu_pct: stats
            .and_then(|s| s.cpu_pct)
            .map(|v| v.clamp(0.0, 100.0) as f32),
        per_core_pct: stats
            .map(|s| {
                s.per_core_pct
                    .iter()
                    .map(|v| v.clamp(0.0, 100.0) as f32)
                    .collect::<Arc<[_]>>()
            })
            .unwrap_or_else(|| Arc::from(Vec::new())),
        mem_pct: memory.and_then(memory_pct),
        thermal_c,
    }
}

/// Anillo de las últimas [`HISTORY_CAPACITY`] muestras.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ResourceHistory {
    samples: VecDeque<HistorySample>,
}

impl ResourceHistory {
    /// Anillo vacío con capacidad para 60 s.
    #[must_use]
    pub fn new() -> Self {
        Self {
            samples: VecDeque::with_capacity(HISTORY_CAPACITY),
        }
    }

    /// Añade una muestra; si está lleno, descarta la más vieja.
    pub fn push(&mut self, sample: HistorySample) {
        if self.samples.len() >= HISTORY_CAPACITY {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
    }

    /// Muestras en orden cronológico (más vieja primero).
    #[must_use]
    pub fn samples(&self) -> &VecDeque<HistorySample> {
        &self.samples
    }

    /// Número de muestras actuales.
    #[must_use]
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// `true` si todavía no hay muestras.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

/// Veredicto de salud del panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HealthLevel {
    /// Todo en orden.
    #[default]
    Stable,
    /// Hay algo que mirar (feed reintentando, red sin salida, térmica caliente).
    Attention,
    /// Fallo activo (feed sin conexión, muestra atrasada > 6 s, térmica crítica).
    Alert,
}

impl HealthLevel {
    /// Clave estable para JSON.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Attention => "attention",
            Self::Alert => "alert",
        }
    }

    /// Etiqueta breve en español.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Stable => "Estable",
            Self::Attention => "Atención",
            Self::Alert => "Alerta",
        }
    }
}

/// Entradas para [`assess_health`] (ya resumidas por el monitor).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HealthInput {
    /// Llegó al menos un snapshot del guest.
    pub loaded: bool,
    /// El feed tiene un error activo.
    pub feed_error: bool,
    /// Edad de la última muestra en ms (`None` si nunca hubo muestra).
    pub last_sample_age_ms: Option<u64>,
    /// Nivel térmico actual.
    pub thermal: Option<ThermalLevel>,
    /// Conectividad efectiva actual.
    pub connectivity: Option<Connectivity>,
}

/// Resultado de salud con motivos breves en español.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Health {
    /// Nivel agregado.
    pub level: HealthLevel,
    /// Motivos ordenados (alertas primero); vacío si estable.
    pub reasons: Vec<&'static str>,
}

/// Reglas de salud del panel:
/// - **Alerta**: feed sin conexión y nunca hubo muestra; muestra atrasada
///   > 6 s; térmica crítica (≥ 75 °C).
/// - **Atención**: conectando; feed reintentando con muestra reciente;
///   muestra atrasada > 2.5 s; térmica caliente (60–75 °C); red offline o
///   sin salida.
/// - **Estable**: todo lo demás.
#[must_use]
pub fn assess_health(input: &HealthInput) -> Health {
    let mut alerts: Vec<&'static str> = Vec::new();
    let mut attentions: Vec<&'static str> = Vec::new();

    match input.last_sample_age_ms {
        Some(age) if age > 6_000 => alerts.push("última muestra atrasada (> 6 s)"),
        Some(age) if age > 2_500 => attentions.push("última muestra atrasada"),
        _ => {}
    }

    if input.feed_error {
        if !input.loaded || input.last_sample_age_ms.is_none() {
            alerts.push("feed sin conexión — reintentando");
        } else if input.last_sample_age_ms.is_some_and(|age| age <= 2_500) {
            attentions.push("feed reintentando conexión");
        }
    } else if !input.loaded {
        attentions.push("conectando con el guest…");
    }

    match input.thermal {
        Some(ThermalLevel::Critical) => alerts.push("temperatura crítica"),
        Some(ThermalLevel::Hot) => attentions.push("temperatura caliente"),
        _ => {}
    }

    match input.connectivity {
        Some(Connectivity::Offline) => attentions.push("sin conexión de red"),
        Some(Connectivity::NoInternet) => attentions.push("sin salida a internet"),
        _ => {}
    }

    let level = if !alerts.is_empty() {
        HealthLevel::Alert
    } else if !attentions.is_empty() {
        HealthLevel::Attention
    } else {
        HealthLevel::Stable
    };
    alerts.extend(attentions);
    Health {
        level,
        reasons: alerts,
    }
}
