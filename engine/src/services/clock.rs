//! Reloj de pared del panel de recursos (epoch en milisegundos).
//!
//! Un solo helper para que el guest, el host y la red compartan la misma
//! referencia temporal al calcular antigüedades y ordenar eventos.

use std::time::{SystemTime, UNIX_EPOCH};

/// Milisegundos desde el epoch Unix; `0` si el reloj del sistema está
/// antes de 1970 o el valor desborda `u64` (degradación, nunca pánico).
#[must_use]
pub fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}
