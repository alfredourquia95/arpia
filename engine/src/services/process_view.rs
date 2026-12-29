//! Vista de procesos del panel: filtros, orden y agregados por clase.
//!
//! Lógica pura sobre `ProcessRow` (sin NSH): la UI solo pinta lo que estas
//! funciones devuelven y conserva su estado de filtro/orden como datos.

use std::sync::Arc;

use crate::services::proc_feed::{ProcessRow, RowKind};

/// Criterio de orden de la tabla de procesos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProcessSort {
    /// Mayor CPU primero.
    #[default]
    Cpu,
    /// Mayor RSS primero.
    Ram,
    /// Nombre ascendente (luego PID).
    Name,
}

/// Agregado por [`RowKind`] para las filas-resumen del filtro.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ClassAgg {
    /// Procesos vivos de la clase.
    pub count: u32,
    /// Suma de CPU % (relativa a un núcleo) de la clase.
    pub cpu_pct: f64,
    /// Suma de RSS en KiB.
    pub rss_kb: u64,
}

/// Índice estable de una clase en el array de [`class_aggs`].
#[must_use]
pub fn class_index(kind: RowKind) -> usize {
    match kind {
        RowKind::App => 0,
        RowKind::Daemon => 1,
        RowKind::Uproot => 2,
        RowKind::Guest => 3,
    }
}

/// Orden fijo de las clases en [`class_aggs`].
pub const CLASS_ORDER: [RowKind; 4] = [
    RowKind::App,
    RowKind::Daemon,
    RowKind::Uproot,
    RowKind::Guest,
];

/// Agrega procesos vivos por clase (los zombies no cuentan).
#[must_use]
pub fn class_aggs(rows: &[Arc<ProcessRow>]) -> [ClassAgg; 4] {
    let mut out = [ClassAgg::default(); 4];
    for row in rows {
        if row.is_dead() {
            continue;
        }
        let agg = &mut out[class_index(row.kind)];
        agg.count = agg.count.saturating_add(1);
        agg.cpu_pct += row.cpu_pct.unwrap_or(0.0).max(0.0);
        agg.rss_kb = agg.rss_kb.saturating_add(row.mem_rss_kb.unwrap_or(0));
    }
    out
}

/// Total de procesos vivos y RSS sumado (para el contador del encabezado).
#[must_use]
pub fn active_stats(rows: &[Arc<ProcessRow>]) -> (u32, u64) {
    let mut count = 0u32;
    let mut rss = 0u64;
    for row in rows {
        if row.is_dead() {
            continue;
        }
        count = count.saturating_add(1);
        rss = rss.saturating_add(row.mem_rss_kb.unwrap_or(0));
    }
    (count, rss)
}

/// Filtra por clase (opcional) y ordena según [`ProcessSort`].
#[must_use]
pub fn visible_rows(
    rows: &[Arc<ProcessRow>],
    filter: Option<RowKind>,
    sort: ProcessSort,
) -> Vec<Arc<ProcessRow>> {
    let mut out: Vec<Arc<ProcessRow>> = rows
        .iter()
        .filter(|row| filter.is_none_or(|kind| row.kind == kind))
        .cloned()
        .collect();
    sort_rows(&mut out, sort);
    out
}

/// Ordena in-place con desempate estable por PID.
pub fn sort_rows(rows: &mut [Arc<ProcessRow>], sort: ProcessSort) {
    match sort {
        ProcessSort::Cpu => rows.sort_by(|a, b| {
            let av = a.cpu_pct.unwrap_or(-1.0);
            let bv = b.cpu_pct.unwrap_or(-1.0);
            bv.total_cmp(&av).then_with(|| a.pid.cmp(&b.pid))
        }),
        ProcessSort::Ram => rows.sort_by(|a, b| {
            let av = a.mem_rss_kb.unwrap_or(0);
            let bv = b.mem_rss_kb.unwrap_or(0);
            bv.cmp(&av).then_with(|| a.pid.cmp(&b.pid))
        }),
        ProcessSort::Name => rows.sort_by(|a, b| {
            // Comparación case-insensitive sin asignar Strings por
            // comparación (antes `to_lowercase()` se llamaba O(n log n));
            // `char::to_lowercase` conserva el trato Unicode del original.
            a.name
                .chars()
                .flat_map(char::to_lowercase)
                .cmp(b.name.chars().flat_map(char::to_lowercase))
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.pid.cmp(&b.pid))
        }),
    }
}
