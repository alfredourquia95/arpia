//! Identidad del rootfs del guest para el `hello_ack`: `rootfs_id` y
//! `compatibility_key` derivados de `/etc/os-release` (PLAN.md §11.1/§11.4).
//!
//! Formato: `{ID}-{VERSION_CODENAME}-{arch}` con `arch` de
//! [`std::env::consts::ARCH`] (p. ej. `ubuntu-noble-aarch64`), que es el
//! vocabulario que usa [`arpia_core::agent`] para [`CompatibilityKey`].
//!
//! Fallback: si `/etc/os-release` no existe, no trae `ID` o no trae
//! `VERSION_CODENAME`, se emite `"unknown-unknown"` en ambos campos. El
//! fallback existe porque el daemon puede arrancar en imágenes mínimas sin
//! os-release (chroots de bootstrap) y el motor solo usa estos campos para
//! detectar rootfs equivocado al reconectar: mejor un valor honestamente
//! desconocido que tumbar el handshake.

use std::path::Path;

/// Identidad del rootfs que anuncia el `hello_ack`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Identity {
    /// Identidad legible del rootfs (ej. `ubuntu-noble-aarch64`).
    pub rootfs_id: String,
    /// [`CompatibilityKey`](arpia_core::store::CompatibilityKey) que el
    /// daemon cree que sirve este rootfs; mismo valor que [`Self::rootfs_id`].
    pub compatibility_key: String,
}

/// Valor de emergencia cuando os-release no existe o está incompleto.
const UNKNOWN: &str = "unknown-unknown";

/// Lee `os_release_path` (normalmente `/etc/os-release`) y deriva la
/// identidad. Nunca falla: ante archivo ausente o campos faltantes devuelve
/// [`UNKNOWN`] (ver doc del módulo).
pub(crate) fn detect(os_release_path: &Path) -> Identity {
    let mut id: Option<String> = None;
    let mut codename: Option<String> = None;
    if let Ok(content) = std::fs::read_to_string(os_release_path) {
        for line in content.lines() {
            // Formato shell `KEY=VALUE` con value entrecomillado opcional.
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim().trim_matches('"').trim_matches('\'');
            match key.trim() {
                "ID" if !value.is_empty() => id = Some(value.to_owned()),
                "VERSION_CODENAME" if !value.is_empty() => codename = Some(value.to_owned()),
                _ => {}
            }
        }
    }
    let derived = match (id, codename) {
        (Some(id), Some(codename)) => Some(format!("{id}-{codename}-{}", std::env::consts::ARCH)),
        _ => None,
    };
    let key = derived.unwrap_or_else(|| UNKNOWN.to_owned());
    Identity {
        rootfs_id: key.clone(),
        compatibility_key: key,
    }
}
