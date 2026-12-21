//! Environment lifecycle: the on-demand bootstrap and the device proof.
//!
//! Pure logic, no NSH (PLAN.md §2): every step reports through a callback
//! the caller supplies, so any UI (or the headless CLI and the tests) can
//! drive the same service and render the lines its own way.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use arpia_core::error::{CoreError, CoreResult};
use arpia_core::path_resolver::WorkDirs;
use arpia_core::store::{
    CompatibilityKey, MANIFEST_SCHEMA, RustToolchain, STORE_MOUNT, StoreManifest, StorePaths,
    Toolchains,
};

use crate::infra::agent_asset;
use crate::infra::container::{BindMount, UprootExecPort};
use crate::infra::distro::{UbuntuArch, ensure_ubuntu_rootfs};
use crate::infra::store_layout;
use crate::infra::toolchain::{NshCliArch, ensure_nsh_toolchain, nsh_bin};

/// The app's private work dir. On Android this must be internal storage
/// (exec from the sdcard is blocked) and NSH does not expose `filesDir`
/// publicly, so the well-known package path is used — the same resolution
/// qrush-ide proved writable on the tablet.
pub fn work_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        const PKG: &str = "com.alfredourquia95.arpia";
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

/// Makes `nsh` reachable by bare name inside guest sessions.
///
/// The guest's PATH is Ubuntu's default; the CLI lives at
/// `<work>/nsh/bin/nsh`. `/usr/local/bin` is on every shell's PATH and the
/// rootfs is host-writable, so a symlink there does it. The 1:1 binds keep
/// host and guest paths identical, so the absolute target resolves inside
/// the guest too — the same trick the probe uses to invoke `nsh init`.
/// Idempotent: the link is (re)created on every prepare.
///
/// Unix-only: the uProot guest flow is a unix concept; Windows gets a no-op
/// (symlinks there need elevated privileges anyway).
#[cfg(unix)]
fn ensure_guest_nsh_link(rootfs: &Path, nsh: &Path) -> CoreResult<()> {
    let link = rootfs.join("usr").join("local").join("bin").join("nsh");
    // Removes a stale or dangling link (or a real file from an older layout)
    // so the recreate below always points at the current toolchain.
    let _ = std::fs::remove_file(&link);
    if let Some(parent) = link.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| CoreError::Io(format!("cannot create {}: {e}", parent.display())))?;
    }
    std::os::unix::fs::symlink(nsh, &link)
        .map_err(|e| CoreError::Io(format!("cannot link guest nsh {}: {e}", link.display())))?;
    Ok(())
}

#[cfg(not(unix))]
fn ensure_guest_nsh_link(_rootfs: &Path, _nsh: &Path) -> CoreResult<()> {
    Ok(())
}

/// The environment's structured state (PLAN.md P1.1): what the UI gates
/// on — "Iniciar" waits for [`EnvState::Ready`]. The engine emits it via
/// [`EnvService::prepare_structured`]; the app's bridge projects it into
/// a signal. The engine returns values, it never touches UI state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnvState {
    /// Checking the work dir: markers, rootfs and symlinks — the fast
    /// path, a few file stats and no network when ready.
    Checking,
    /// A phase is running; `percent` moves in 5 % steps while bytes
    /// download and holds its last value without `Content-Length`.
    Preparing { phase: PreparePhase, percent: u8 },
    /// Ubuntu + nsh are in place and verified.
    Ready,
    /// Preparation failed; `message` is the error verbatim (the UI shows
    /// it with a retry).
    Failed { message: String },
}

/// The phase inside [`EnvState::Preparing`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreparePhase {
    /// The Ubuntu Base rootfs.
    Ubuntu,
    /// The NSH CLI toolchain.
    Nsh,
    /// Markers, rootfs and the guest `nsh` symlink.
    Verify,
}

/// Drives the environment lifecycle over a work dir: step 1 prepares it
/// (Ubuntu Base + NSH CLI on demand), step 2 proves it works (glibc shell
/// and a real `nsh init` inside the guest). Both steps report every line
/// through `report` and never fail loudly: each failure is one report line.
pub struct EnvService {
    dir: PathBuf,
}

impl EnvService {
    /// Binds the service to a work dir; use [`work_dir`] for the app's own.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Step 1 — on-demand Ubuntu Base + NSH CLI + Arpía store under the
    /// work dir. Idempotent: a prepared environment returns through the
    /// fast paths without network. The store wiring (PLAN.md §11.4,
    /// P1.3a) is additive: its failures report a line and never fail the
    /// environment — query [`Self::store_status`] for its real state.
    pub fn prepare(&self, report: &impl Fn(String)) {
        self.prepare_structured(report, &|_| {});
    }

    /// [`Self::prepare`] with the structured sink (PLAN.md P1.1.3): every
    /// line crosses `report` as before, and the phase/percent/ready/failed
    /// transitions additionally cross `state`, so the UI can drive its
    /// controls off the state instead of parsing lines.
    pub fn prepare_structured(&self, report: &impl Fn(String), state: &impl Fn(EnvState)) {
        let dir = &self.dir;
        state(EnvState::Checking);
        report(format!("trabajo: {}", dir.display()));
        let result = (|| -> CoreResult<()> {
            state(EnvState::Preparing {
                phase: PreparePhase::Ubuntu,
                percent: 0,
            });
            let rootfs = ensure_ubuntu_rootfs(
                dir.join("ubuntu"),
                UbuntuArch::current()?,
                progress_reporter_with(report, state, PreparePhase::Ubuntu),
            )?;
            report(format!("ubuntu listo: {}", rootfs.display()));
            state(EnvState::Preparing {
                phase: PreparePhase::Nsh,
                percent: 0,
            });
            let toolchain = ensure_nsh_toolchain(
                dir,
                NshCliArch::current()?,
                progress_reporter_with(report, state, PreparePhase::Nsh),
            )?;
            report(format!("nsh listo: {}", nsh_bin(&toolchain).display()));
            state(EnvState::Preparing {
                phase: PreparePhase::Verify,
                percent: 100,
            });
            ensure_guest_nsh_link(&rootfs, &nsh_bin(&toolchain))?;
            // Store wiring (P1.3a, PLAN.md §11.4): additive to the proven
            // rootfs + toolchain flow. A store failure is reported as a
            // line and never fails the environment — the rootfs and the
            // nsh toolchain stay `Ready`, and the store's real state is
            // queryable through [`EnvService::store_status`] and the
            // diagnostics service. Runs inside the `Verify` phase: the
            // `PreparePhase` variants are matched exhaustively by the UI.
            if let Err(error) = ensure_store(dir, report) {
                report(format!("✗ store: {error}"));
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                state(EnvState::Ready);
                report("✓ entorno preparado".to_string());
            }
            Err(error) => {
                state(EnvState::Failed {
                    message: error.to_string(),
                });
                report(format!("✗ fallo al preparar: {error}"));
            }
        }
    }

    /// Step 2 — the device proof (P1-U.4): glibc shell and `nsh init`
    /// inside the guest. Needs [`Self::prepare`] first; reports every
    /// failure verbatim.
    pub fn probe(&self, report: &impl Fn(String)) {
        let dir = &self.dir;
        let rootfs = dir.join("ubuntu");
        let toolchain = dir.join("nsh");
        let projects = dir.join("projects");
        if let Err(error) = std::fs::create_dir_all(&projects) {
            report(format!(
                "✗ no se puede crear {}: {error}",
                projects.display()
            ));
            return;
        }
        // Binds keep host and guest paths identical, so the absolute nsh
        // path and the cwd the scaffold passes mean the same thing on both
        // sides.
        let port = UprootExecPort::new(dir, &rootfs)
            .with_bind(BindMount {
                host: dir.clone(),
                guest: None,
            })
            .with_bind(BindMount {
                host: projects.clone(),
                guest: None,
            });

        report("probar: /bin/sh del guest (glibc)…".to_string());
        match port.exec_blocking(
            "/bin/sh",
            &["-c".to_owned(), "cat /etc/os-release | head -1".to_owned()],
            None,
        ) {
            Ok(out) if out.code == Some(0) => {
                report(format!("✓ guest glibc: {}", out.stdout.trim()))
            }
            Ok(out) => report(format!(
                "✗ guest shell code={:?} stderr={}",
                out.code,
                out.stderr.trim()
            )),
            Err(error) => report(format!("✗ guest shell: {error}")),
        }

        // Guest diagnostics: what `nsh` sees inside — cwd, current_exe (via
        // /proc/self/exe), /proc, the projects bind and the guest
        // environment. Tablet P1-U.4 evidence gathering: the absolute-Dir
        // `nsh init` failed with a bare io ENOENT and the report must say
        // what was missing.
        report("diagnóstico del guest…".to_string());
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
                    report(format!("  {line}"));
                }
                if out.code != Some(0) {
                    report(format!(
                        "  (diag code={:?} stderr={})",
                        out.code,
                        tail(out.stderr.trim(), 160)
                    ));
                }
            }
            Err(error) => report(format!("  ✗ diag: {error}")),
        }

        report("probar: nsh init spike-app dentro del guest…".to_string());
        let project = projects.join("spike-app");
        // A previous run under the old (relative-Dir) contract scaffolded
        // into the rootfs at `/spike-app`; clean the orphan so storage and
        // evidence stay honest, and make the probe idempotent for retesting.
        let orphan = rootfs.join("spike-app");
        if orphan.exists() {
            match std::fs::remove_dir_all(&orphan) {
                Ok(()) => report(format!("limpio huérfano del rootfs: {}", orphan.display())),
                Err(error) => report(format!("✗ no puedo limpiar {}: {error}", orphan.display())),
            }
        }
        if project.exists() {
            let _ = std::fs::remove_dir_all(&project);
        }
        // The device-proven shape (tablet P1-U.4, 2026-12-17): bare relative
        // name + the guest cwd set by `--workdir=<projects>` (uProot does not
        // inherit the host cwd — the child starts at `/`). An absolute DIR was
        // tried on device and fails with a bare io ENOENT. `-v` carries nsh's
        // own trace, and every ✗ keeps the verbatim tail.
        let args = [
            "init".to_owned(),
            "spike-app".to_owned(),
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
                let output = tail(out.stdout.trim(), 300);
                if !output.is_empty() {
                    report(format!("nsh: {output}"));
                }
                let missing = crate::infra::layout::guaranteed_files(
                    arpia_core::model::ProjectTemplate::Rust,
                )
                .iter()
                .find(|required| !project.join(required).is_file());
                match missing {
                    None => {
                        report(format!("✓ proyecto creado en {}", project.display()));
                        report(
                            "✓✓ entorno confirmado: Ubuntu + nsh viven dentro de uProot"
                                .to_string(),
                        );
                    }
                    Some(file) => report(format!(
                        "✗ exit 0 pero falta {}",
                        project.join(file).display()
                    )),
                }
            }
            Ok(out) => report(format!(
                "✗ nsh init code={:?} stderr={} stdout={}",
                out.code,
                tail(out.stderr.trim(), 300),
                tail(out.stdout.trim(), 300)
            )),
            Err(error) => report(format!("✗ nsh init: {error}")),
        }
    }

    /// The store's state right now (PLAN.md §11.4): pure filesystem reads
    /// (a few stats and one small file), never fails — a missing piece
    /// reports `false`. The UI polls this (or runs the diagnostics
    /// service) to answer "is the store prepared?" without driving a
    /// prepare.
    pub fn store_status(&self) -> StoreStatus {
        let dirs = WorkDirs::new(self.dir.clone());
        StoreStatus {
            prepared: store_layout::layout_present(&dirs),
            manifest_ok: store_layout::read_manifest(&dirs).is_ok(),
            agent_installed: agent_asset::agent_binary_installed(&dirs.store()),
        }
    }
}

/// The queryable state of the Arpía store (PLAN.md §11.4, P1.3a): what
/// the UI asks about the `store/` layout without running a prepare.
/// [`EnvService::prepare`] converges an environment to all-`true` when
/// every write succeeds; each flag degrades to `false` on its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoreStatus {
    /// `<store>/` and every store subdirectory exist.
    pub prepared: bool,
    /// `<store>/manifest.json` exists, parses and validates.
    pub manifest_ok: bool,
    /// `<store>/bin/arpia-agent` exists and is executable.
    pub agent_installed: bool,
}

/// Wires the Arpía store under the work dir (PLAN.md §11.4, P1.3a):
/// subdirectories, `manifest.json`, the guest profile
/// (`/etc/profile.d/arpia.sh`) and the `arpia-agent` binary.
///
/// Idempotent — every prepare run converges to the same state: the
/// directories are `create_dir_all` (never swept), the manifest and the
/// profile are regenerated (derived data; see
/// [`store_layout::write_guest_profile`] for the overwrite contract),
/// and the agent binary is rewritten only when it differs from the
/// embedded asset.
///
/// # Errors
/// [`CoreError`] when the layout, the manifest or the profile cannot be
/// written. The agent-binary install does NOT fail the store: its error
/// is reported as a line (the diagnostics service tells the truth about
/// it), because the store stays usable without the daemon.
fn ensure_store(dir: &Path, report: &impl Fn(String)) -> CoreResult<()> {
    let dirs = WorkDirs::new(dir.to_path_buf());
    store_layout::create_layout(&dirs)?;
    let manifest = guest_manifest()?;
    store_layout::write_manifest(&dirs, &manifest)?;
    store_layout::write_guest_profile(&dirs.rootfs(), &manifest)?;
    report(format!(
        "store listo: {} — manifest {}, perfil /etc/profile.d/arpia.sh",
        dirs.store().display(),
        manifest.compatibility_key
    ));
    match agent_asset::ensure_agent_binary(&dirs.store()) {
        Ok(path) => report(format!("agente listo: {}", path.display())),
        Err(error) => report(format!("✗ agente del guest no instalado: {error}")),
    }
    Ok(())
}

/// Builds the store manifest of the guest this engine bootstraps
/// (PLAN.md §11.4).
///
/// - `compatibility_key`: `ubuntu-noble-<arch>` — Ubuntu Base 24.04
///   ("noble", pinned by [`UbuntuArch`] via
///   [`ensure_ubuntu_rootfs`](crate::infra::distro::ensure_ubuntu_rootfs)
///   and `UBUNTU_BASE_VERSION`) with the architecture in the
///   `std::env::consts::ARCH` vocabulary (`aarch64`/`x86_64`): the same
///   one the guest daemon derives in `hello_ack` from `/etc/os-release`
///   (see `agent/src/identity.rs`), so the handshake's compatibility
///   check matches. Bump the codename together with the distro pin.
/// - `toolchains.rust`: the rustup channel the guest installs into the
///   shared store; the sysroot path is the logical `/opt/arpia/rustup` —
///   the manifest is consumed inside the guest through the `/opt/arpia`
///   bind, so every path here is guest-absolute, never physical.
///
/// # Errors
/// [`CoreError::InvalidRequest`] when the derived compatibility key is
/// malformed (it is not for the pinned distro on a supported arch).
fn guest_manifest() -> CoreResult<StoreManifest> {
    let compatibility_key =
        CompatibilityKey::parse(&format!("ubuntu-noble-{}", std::env::consts::ARCH))?;
    Ok(StoreManifest {
        schema: MANIFEST_SCHEMA,
        compatibility_key,
        toolchains: Toolchains {
            rust: RustToolchain {
                channel: "stable".to_owned(),
                path: format!("{STORE_MOUNT}/rustup"),
            },
        },
        paths: StorePaths {
            cargo_home: format!("{STORE_MOUNT}/cargo"),
            rustup_home: format!("{STORE_MOUNT}/rustup"),
            bin: format!("{STORE_MOUNT}/bin"),
        },
    })
}

/// The last `max` characters of `text` — enough of a guest report to be
/// evidence without overflowing a capped log.
fn tail(text: &str, max: usize) -> String {
    text.chars()
        .rev()
        .take(max)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

/// A progress callback that reports in 5% steps, crossing every step as a
/// log line and as [`EnvState::Preparing`] for `phase` (PLAN.md P1.1.3).
fn progress_reporter_with<'a>(
    report: &'a impl Fn(String),
    state: &'a impl Fn(EnvState),
    phase: PreparePhase,
) -> impl Fn(u64, Option<u64>) + 'a {
    let last_percent = AtomicU64::new(0);
    move |bytes: u64, total: Option<u64>| match total.filter(|t| *t > 0) {
        Some(total) => {
            let percent = bytes * 20 / total; // 20 steps of 5%
            if percent > last_percent.load(Ordering::Relaxed) {
                last_percent.store(percent, Ordering::Relaxed);
                // percent ≤ 20 while bytes ≤ total; the clamp keeps the
                // u8 cast lossless even with a lying Content-Length.
                state(EnvState::Preparing {
                    phase,
                    percent: (percent * 5).min(100) as u8,
                });
                report(format!(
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
                report(format!("  …{} bytes", bytes));
            }
        }
    }
}

/// The line-only reporter the tests drive directly; production goes
/// through [`progress_reporter_with`] with a structured sink.
#[cfg(test)]
fn progress_reporter(report: &impl Fn(String)) -> impl Fn(u64, Option<u64>) + '_ {
    progress_reporter_with(report, &|_| {}, PreparePhase::Ubuntu)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn tail_keeps_the_last_max_chars() {
        assert_eq!(tail("abcdef", 3), "def");
        assert_eq!(tail("ab", 5), "ab");
        assert_eq!(tail("", 5), "");
    }

    #[test]
    fn progress_reporter_reports_in_five_percent_steps() {
        let lines = Mutex::new(Vec::new());
        let collect = |line: String| lines.lock().unwrap().push(line);
        let reporter = progress_reporter(&collect);
        reporter(4, Some(100)); // percent=0 — nothing crossed yet, quiet
        reporter(6, Some(100)); // percent=1 — first step, reports "5%"
        reporter(6, Some(100)); // same step, quiet
        reporter(15, Some(100)); // percent=3 — new step, reports "15%"
        reporter(15, Some(100)); // same step, quiet
        drop(reporter);
        let seen = lines.into_inner().unwrap();
        assert_eq!(seen.len(), 2);
        assert!(seen[0].contains("5%"));
        assert!(seen[1].contains("15%"));
    }

    #[test]
    fn progress_reporter_without_total_stays_quiet_under_a_megabyte() {
        let lines = Mutex::new(Vec::new());
        let collect = |line: String| lines.lock().unwrap().push(line);
        let reporter = progress_reporter(&collect);
        reporter(1024, None); // under 5 MB — quiet
        reporter(6 * 1024 * 1024, None); // past 5 MB — one report
        reporter(6 * 1024 * 1024 + 10, None); // same block — quiet
        drop(reporter);
        assert_eq!(lines.into_inner().unwrap().len(), 1);
    }
}
