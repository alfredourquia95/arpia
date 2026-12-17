//! The environment spike (PLAN.md §10 P1-U.4): bootstrap and probe, on
//! device, from a button press. Two steps, mirroring the engine ports:
//!
//! 1. `prepare` — download the on-demand Ubuntu Base rootfs and the NSH
//!    CLI toolchain under the work dir, with 5%-step progress.
//! 2. `probe` — prove the environment works: a glibc `/bin/sh` inside the
//!    guest, then a real `nsh init spike-app --template rust` whose
//!    guaranteed files are checked on disk.
//!
//! Threading: the buttons spawn `std::thread`s; only the engine-thread
//! drainer in `App` touches signals. The shared [`SpikeLog`] is the sole
//! crossing point (a versioned `Mutex<Vec<String>>`), the same
//! producer/drainer shape qrush-ide's bridge proves on NSH 0.9.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use arpia_core::error::CoreResult;
use arpia_engine::infra::container::{BindMount, UprootExecPort};
use arpia_engine::infra::distro::{UbuntuArch, ensure_ubuntu_rootfs};
use arpia_engine::infra::toolchain::{NshCliArch, ensure_nsh_toolchain, nsh_bin};

/// The log both steps write to and the UI polls. Capped at 200 lines.
#[derive(Default)]
pub struct SpikeLog {
    inner: Mutex<LogState>,
}

#[derive(Default)]
struct LogState {
    version: u64,
    lines: Vec<String>,
}

impl SpikeLog {
    pub fn push(&self, line: impl Into<String>) {
        if let Ok(mut state) = self.inner.lock() {
            state.lines.push(line.into());
            if state.lines.len() > 200 {
                let drop = state.lines.len() - 200;
                state.lines.drain(0..drop);
            }
            state.version += 1;
        }
    }

    /// `(version, lines)`; an unchanged version lets the UI skip the update.
    pub fn poll(&self) -> (u64, Vec<String>) {
        match self.inner.lock() {
            Ok(state) => (state.version, state.lines.clone()),
            Err(_) => (0, Vec::new()),
        }
    }
}

/// The app's private work dir. On Android this must be internal storage
/// (exec from the sdcard is blocked) and NSH does not expose `filesDir`
/// publicly, so the well-known package path is used — the same resolution
/// qrush-ide proved writable on the tablet.
pub fn work_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        const PKG: &str = "com.example.arpia";
        for candidate in [format!("/data/data/{PKG}"), format!("/data/user/0/{PKG}")] {
            let dir = PathBuf::from(candidate);
            if dir.exists() {
                return dir.join("arpia-env");
            }
        }
        PathBuf::from(format!("/data/data/{PKG}/arpia-env"))
    }
    #[cfg(not(target_os = "android"))]
    {
        std::env::temp_dir().join("arpia-env")
    }
}

/// Step 1 — on-demand Ubuntu Base + NSH CLI under the work dir. Idempotent:
/// a prepared environment returns through the fast paths without network.
pub fn prepare(log: &SpikeLog) {
    let dir = work_dir();
    log.push(format!("trabajo: {}", dir.display()));
    let result = (|| -> CoreResult<()> {
        let rootfs = ensure_ubuntu_rootfs(
            dir.join("ubuntu"),
            UbuntuArch::current()?,
            progress_reporter(log),
        )?;
        log.push(format!("ubuntu listo: {}", rootfs.display()));
        let toolchain = ensure_nsh_toolchain(&dir, NshCliArch::current()?, progress_reporter(log))?;
        log.push(format!("nsh listo: {}", nsh_bin(&toolchain).display()));
        Ok(())
    })();
    match result {
        Ok(()) => log.push("✓ entorno preparado".to_string()),
        Err(error) => log.push(format!("✗ fallo al preparar: {error}")),
    }
}

/// Step 2 — the device proof (P1-U.4): glibc shell and `nsh init` inside
/// the guest. Needs step 1 first; reports every failure verbatim.
pub fn probe(log: &SpikeLog) {
    let dir = work_dir();
    let rootfs = dir.join("ubuntu");
    let toolchain = dir.join("nsh");
    let projects = dir.join("projects");
    if let Err(error) = std::fs::create_dir_all(&projects) {
        log.push(format!(
            "✗ no se puede crear {}: {error}",
            projects.display()
        ));
        return;
    }
    // Binds keep host and guest paths identical, so the absolute nsh path
    // and the cwd the scaffold passes mean the same thing on both sides.
    let port = UprootExecPort::new(&dir, &rootfs)
        .with_bind(BindMount {
            host: dir.clone(),
            guest: None,
        })
        .with_bind(BindMount {
            host: projects.clone(),
            guest: None,
        });

    log.push("probar: /bin/sh del guest (glibc)…".to_string());
    match port.exec_blocking(
        "/bin/sh",
        &["-c".to_owned(), "cat /etc/os-release | head -1".to_owned()],
        None,
    ) {
        Ok(out) if out.code == Some(0) => log.push(format!("✓ guest glibc: {}", out.stdout.trim())),
        Ok(out) => log.push(format!(
            "✗ guest shell code={:?} stderr={}",
            out.code,
            out.stderr.trim()
        )),
        Err(error) => log.push(format!("✗ guest shell: {error}")),
    }

    // Guest diagnostics: what `nsh` sees inside — cwd, current_exe (via
    // /proc/self/exe), /proc, the projects bind and the guest environment.
    // Tablet P1-U.4 evidence gathering: the absolute-Dir `nsh init` failed
    // with a bare io ENOENT and the log must say what was missing.
    log.push("diagnóstico del guest…".to_string());
    let diag = format!(
        "echo \"cwd=$(pwd)\"; \
         echo \"exe=$(readlink /proc/self/exe 2>&1)\"; \
         echo \"proc=$(ls /proc 2>/dev/null | wc -l) entradas\"; \
         echo \"projects:\"; ls -la {} 2>&1 | head -4; \
         env | sort | head -6",
        projects.display()
    );
    match port.exec_blocking("/bin/sh", &["-c".to_owned(), diag], None) {
        Ok(out) => {
            for line in out.stdout.lines().take(14) {
                log.push(format!("  {line}"));
            }
            if out.code != Some(0) {
                log.push(format!(
                    "  (diag code={:?} stderr={})",
                    out.code,
                    tail(out.stderr.trim(), 160)
                ));
            }
        }
        Err(error) => log.push(format!("  ✗ diag: {error}")),
    }

    log.push("probar: nsh init spike-app dentro del guest…".to_string());
    let project = projects.join("spike-app");
    // A previous run under the old (relative-Dir) contract scaffolded into
    // the rootfs at `/spike-app`; clean the orphan so storage and evidence
    // stay honest, and make the probe idempotent for retesting.
    let orphan = rootfs.join("spike-app");
    if orphan.exists() {
        match std::fs::remove_dir_all(&orphan) {
            Ok(()) => log.push(format!("limpio huérfano del rootfs: {}", orphan.display())),
            Err(error) => log.push(format!("✗ no puedo limpiar {}: {error}", orphan.display())),
        }
    }
    if project.exists() {
        let _ = std::fs::remove_dir_all(&project);
    }
    // Attempt A: absolute DIR (the binds keep host and guest paths
    // identical). Attempt B: relative DIR with the guest cwd set by
    // `--workdir` — the shape run 1 proved works (it created /spike-app
    // from a cwd of `/`). Each attempt runs `-v` so the log carries
    // nsh's own trace, and every ✗ keeps the verbatim tail.
    let attempts = [
        ("A absoluto", project.display().to_string()),
        ("B relativo", "spike-app".to_owned()),
    ];
    for (label, dir) in attempts {
        let args = [
            "init".to_owned(),
            dir,
            "--template".to_owned(),
            "rust".to_owned(),
            "-v".to_owned(),
        ];
        match port.exec_blocking(
            &nsh_bin(&toolchain).display().to_string(),
            &args,
            Some(&projects),
        ) {
            Ok(out) if out.code == Some(0) => {
                let report = tail(out.stdout.trim(), 300);
                if !report.is_empty() {
                    log.push(format!("nsh [{label}]: {report}"));
                }
                let mut missing = None;
                for required in ["nsh.json", "Cargo.toml", "src/lib.rs"] {
                    if !project.join(required).is_file() {
                        missing = Some(required.to_owned());
                        break;
                    }
                }
                match missing {
                    None => {
                        log.push(format!("✓ proyecto creado en {}", project.display()));
                        log.push(
                            "✓✓ entorno confirmado: Ubuntu + nsh viven dentro de uProot"
                                .to_string(),
                        );
                        break;
                    }
                    Some(file) => log.push(format!(
                        "✗ intento {label}: exit 0 pero falta {}",
                        project.join(file).display()
                    )),
                }
            }
            Ok(out) => log.push(format!(
                "✗ intento {label}: code={:?} stderr={} stdout={}",
                out.code,
                tail(out.stderr.trim(), 300),
                tail(out.stdout.trim(), 300)
            )),
            Err(error) => log.push(format!("✗ intento {label}: {error}")),
        }
    }
}

/// The last `max` characters of `text` — enough of a guest report to be
/// evidence without overflowing the 200-line log.
fn tail(text: &str, max: usize) -> String {
    text.chars()
        .rev()
        .take(max)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

/// A progress callback that logs in 5% steps (the download UI would subscribe
/// to the same numbers later; PLAN.md §10 P1.1).
fn progress_reporter(log: &SpikeLog) -> impl Fn(u64, Option<u64>) + '_ {
    let last_percent = AtomicU64::new(0);
    move |bytes: u64, total: Option<u64>| match total.filter(|t| *t > 0) {
        Some(total) => {
            let percent = bytes * 20 / total; // 20 steps of 5%
            if percent > last_percent.load(Ordering::Relaxed) {
                last_percent.store(percent, Ordering::Relaxed);
                log.push(format!(
                    "  …{}% ({} de {} bytes)",
                    percent * 5,
                    bytes,
                    total
                ));
            }
        }
        // No Content-Length: stay quiet between megabytes, never per chunk.
        None => {
            if bytes / (5 * 1024 * 1024) > last_percent.load(Ordering::Relaxed) {
                last_percent.store(bytes / (5 * 1024 * 1024), Ordering::Relaxed);
                log.push(format!("  …{} bytes", bytes));
            }
        }
    }
}
