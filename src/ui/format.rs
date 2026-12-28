//! `format` — formato común de números de recursos (KB/bytes) para que
//! el panel, los procesos y el monitor usen las mismas unidades
//! (convención de la app: 1 MB = 1024 KiB).

/// KiB en MB (0 decimales) o GB (2 decimales) si pasa de 1024 MB.
pub fn format_kb(kb: u64) -> String {
    let mib = kb as f64 / 1024.0;
    if mib >= 1024.0 {
        format!("{:.2} GB", mib / 1024.0)
    } else {
        format!("{mib:.0} MB")
    }
}

/// Bytes en MB (1 decimal) o GB (2 decimales) si pasa de 1024 MB.
pub fn format_bytes(bytes: u64) -> String {
    let mib = bytes as f64 / (1024.0 * 1024.0);
    if mib >= 1024.0 {
        format!("{:.2} GB", mib / 1024.0)
    } else {
        format!("{mib:.1} MB")
    }
}
