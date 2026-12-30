//! Registro de eventos del Panel de recursos (Fase B).
//!
//! El monitor del engine llama a los `observe_*` de [`EventTracker`] en
//! cada tick; el tracker compara contra el estado anterior y emite un
//! [`PanelEvent`] solo cuando hay una transición relevante (feed que cae o
//! vuelve, kill, cambio de nivel térmico, cambio de enlace, resultado de la
//! sonda). Los textos son breves y en español; la UI solo pinta la lista.

use std::collections::VecDeque;

use crate::services::host_probe::{ThermalLevel, ThermalSnapshot};
use crate::services::net_probe::{LinkKind, ProbeResult, ProbeState};

/// Tope del registro en memoria (la UI muestra los más recientes).
pub const EVENT_LOG_CAPACITY: usize = 24;

/// Categoría estable de un evento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    /// Feed de procesos (conexión, snapshot, reconexión).
    Feed,
    /// Kill confirmado o rechazado.
    Kill,
    /// Cambio de nivel térmico.
    Thermal,
    /// Cambio de tipo de enlace.
    Network,
    /// Resultado de la sonda de internet.
    Probe,
}

impl EventKind {
    /// Clave estable para JSON.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Feed => "feed",
            Self::Kill => "kill",
            Self::Thermal => "thermal",
            Self::Network => "network",
            Self::Probe => "probe",
        }
    }
}

/// Un evento fechado del panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelEvent {
    /// Epoch ms del evento.
    pub at_ms: u64,
    /// Categoría.
    pub kind: EventKind,
    /// Texto breve para la UI / JSON.
    pub text: String,
}

/// Registro acotado (más nuevo al final internamente; `recent` invierte).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EventLog {
    events: VecDeque<PanelEvent>,
}

impl EventLog {
    /// Registro vacío.
    #[must_use]
    pub fn new() -> Self {
        Self {
            events: VecDeque::with_capacity(EVENT_LOG_CAPACITY),
        }
    }

    /// Añade un evento descartando el más viejo si está lleno.
    pub fn push(&mut self, event: PanelEvent) {
        if self.events.len() >= EVENT_LOG_CAPACITY {
            self.events.pop_front();
        }
        self.events.push_back(event);
    }

    /// Últimos `n` eventos, del más nuevo al más viejo.
    #[must_use]
    pub fn recent(&self, n: usize) -> Vec<PanelEvent> {
        self.events.iter().rev().take(n).cloned().collect()
    }

    /// Todos los eventos en orden cronológico (JSON/diagnóstico).
    #[must_use]
    pub fn all(&self) -> &VecDeque<PanelEvent> {
        &self.events
    }

    /// Número de eventos guardados.
    #[must_use]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// `true` si no hay eventos.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

/// Compara observaciones consecutivas y produce eventos solo en transiciones.
#[derive(Debug, Default)]
pub struct EventTracker {
    prev_loaded: bool,
    prev_error: bool,
    prev_reconnects: u64,
    prev_kill: String,
    thermal_seen: bool,
    prev_thermal: Option<ThermalLevel>,
    network_seen: bool,
    prev_network: LinkKind,
    prev_probe_final: Option<ProbeState>,
}

impl EventTracker {
    /// Pega un evento al registro si hay transición; devuelve el evento.
    pub fn observe_feed(
        &mut self,
        at_ms: u64,
        loaded: bool,
        has_error: bool,
        reconnects: u64,
    ) -> Option<PanelEvent> {
        let mut event = None;
        if loaded && !self.prev_loaded {
            event = Some(PanelEvent {
                at_ms,
                kind: EventKind::Feed,
                text: "Feed: primera muestra del guest".to_owned(),
            });
        }
        if has_error && !self.prev_error {
            event = Some(PanelEvent {
                at_ms,
                kind: EventKind::Feed,
                text: "Feed: conexión perdida — reintentando".to_owned(),
            });
        } else if !has_error && self.prev_error && loaded {
            let text = if reconnects > self.prev_reconnects {
                format!("Feed: reconectado (reconexión #{reconnects})")
            } else {
                "Feed: reconectado".to_owned()
            };
            event = Some(PanelEvent {
                at_ms,
                kind: EventKind::Feed,
                text,
            });
        }
        self.prev_loaded = loaded;
        self.prev_error = has_error;
        self.prev_reconnects = reconnects;
        event
    }

    /// Registra un cambio de `last_kill` (texto ya formateado por el feed).
    pub fn observe_kill(&mut self, at_ms: u64, last_kill: &str) -> Option<PanelEvent> {
        if last_kill.is_empty() || last_kill == self.prev_kill {
            return None;
        }
        self.prev_kill = last_kill.to_owned();
        Some(PanelEvent {
            at_ms,
            kind: EventKind::Kill,
            text: last_kill.to_owned(),
        })
    }

    /// Registra cambios de nivel térmico (no cada décima de grado).
    pub fn observe_thermal(&mut self, at_ms: u64, thermal: &ThermalSnapshot) -> Option<PanelEvent> {
        let level = thermal.level();
        if !self.thermal_seen {
            self.thermal_seen = true;
            self.prev_thermal = level;
            if level.is_none() {
                return Some(PanelEvent {
                    at_ms,
                    kind: EventKind::Thermal,
                    text: "Térmico: sensores no disponibles en el host".to_owned(),
                });
            }
            return None;
        }
        if level == self.prev_thermal {
            return None;
        }
        self.prev_thermal = level;
        let text = if let (Some(level), Some(temp)) = (level, thermal.hottest_c) {
            let zone = thermal
                .hottest_zone
                .as_deref()
                .map(|z| format!(" ({z})"))
                .unwrap_or_default();
            format!("Térmico: {temp:.0} °C — {}{zone}", level.label())
        } else if thermal.battery_temp_c.is_some() || thermal.android_status.is_some() {
            let mut parts = Vec::new();
            if let Some(temp) = thermal.battery_temp_c {
                parts.push(format!("{temp:.0} °C batería"));
            }
            if let Some(status) = thermal.android_status {
                parts.push(format!("estado Android {}", status.label()));
            }
            match level {
                Some(level) => format!("Térmico: {} — {}", parts.join(" · "), level.label()),
                None => format!("Térmico: {}", parts.join(" · ")),
            }
        } else {
            "Térmico: sensor dejó de responder".to_owned()
        };
        Some(PanelEvent {
            at_ms,
            kind: EventKind::Thermal,
            text,
        })
    }

    /// Registra un cambio de tipo de enlace.
    pub fn observe_network(&mut self, at_ms: u64, link: LinkKind) -> Option<PanelEvent> {
        if !self.network_seen {
            self.network_seen = true;
            self.prev_network = link;
            return None;
        }
        if link == self.prev_network {
            return None;
        }
        let text = format!("Red: {} → {}", self.prev_network.label(), link.label());
        self.prev_network = link;
        Some(PanelEvent {
            at_ms,
            kind: EventKind::Network,
            text,
        })
    }

    /// Registra el resultado final de una sonda si cambió respecto a la
    /// anterior. No emite nada offline ni durante `Checking`.
    pub fn observe_probe(
        &mut self,
        at_ms: u64,
        online: bool,
        probe: &ProbeResult,
    ) -> Option<PanelEvent> {
        if !online || !matches!(probe.state, ProbeState::Reachable | ProbeState::Unreachable) {
            return None;
        }
        if self.prev_probe_final == Some(probe.state) {
            return None;
        }
        self.prev_probe_final = Some(probe.state);
        let text = match probe.state {
            ProbeState::Reachable => {
                let latency = probe
                    .latency_ms
                    .map(|ms| format!("{ms} ms"))
                    .unwrap_or_else(|| "—".to_owned());
                let endpoint = if probe.endpoint.is_empty() {
                    "endpoint desconocido"
                } else {
                    probe.endpoint.as_str()
                };
                format!("Internet: OK · {latency} · {endpoint}")
            }
            ProbeState::Unreachable => {
                let detail = probe
                    .detail
                    .as_deref()
                    .map(|d| truncate_chars(d, 120))
                    .unwrap_or_else(|| "sin detalle".to_owned());
                format!("Internet: sin salida · {detail}")
            }
            _ => return None,
        };
        Some(PanelEvent {
            at_ms,
            kind: EventKind::Probe,
            text,
        })
    }
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}
