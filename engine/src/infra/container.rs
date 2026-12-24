//! uProot exec adapter: runs programs inside a Linux rootfs (PLAN.md §10,
//! P1-U.2). Pattern ported from qrush-ide `qrush-infra-container`, with two
//! deliberate differences:
//!
//! 1. The rootfs is NOT embedded — it is the on-demand Ubuntu Base fetched
//!    by [`crate::infra::distro`]. Nothing distro-sized ships in the APK.
//! 2. Only the tiny static `uproot` binary (787 KB aarch64 / 918 KB x86_64,
//!    uProot 0.3.4)
//!    is embedded, via `include_bytes!` from `engine/assets/`.
//!
//! Android note: on device, qrush-ide runs `uproot` from the APK's extracted
//! native-library directory because Android forbids executing files from app
//! data (W^X). Here the binary is written to `work_dir/bin/uproot`, which is
//! correct on desktop and on the dev sandbox; whether Android needs the
//! native-library route for Arpía is decided by the P1-U.4 device spike.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use tokio::process::Command;

use arpia_core::error::{CoreError, CoreResult};
use arpia_core::path_resolver::{LOGICAL_STORE, LOGICAL_WORKSPACE, WorkDirs};
use arpia_core::ports::{ExecOutput, ExecPort};

#[cfg(target_arch = "aarch64")]
const UPROOT_BIN: &[u8] = include_bytes!("../../assets/uproot-aarch64");
#[cfg(target_arch = "x86_64")]
const UPROOT_BIN: &[u8] = include_bytes!("../../assets/uproot-x86_64");
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
compile_error!("Arpía embeds the uProot binary for aarch64 and x86_64 only");

/// A host path visible inside the guest at the same (or a different) path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindMount {
    /// Existing host directory or file.
    pub host: PathBuf,
    /// Path the guest should see it at. `None` reuses `host`.
    pub guest: Option<PathBuf>,
}

/// The logical binds every guest session gets (PLAN.md §11.1/§11.4): the
/// workspace at `/workspace` and the store at `/opt/arpia`, in addition
/// to the 1:1 binds. Purely additive — these guest paths did not exist
/// before, so sessions that resolve through the 1:1 binds keep working
/// exactly as they did.
///
/// uProot binds existing host paths, so both directories must exist
/// before spawning: prepare creates `store/`, and the PTY adapter (and
/// the diagnostics service) create each one on demand.
pub fn logical_binds(dirs: &WorkDirs) -> Vec<BindMount> {
    vec![
        BindMount {
            host: dirs.projects(),
            guest: Some(PathBuf::from(LOGICAL_WORKSPACE)),
        },
        BindMount {
            host: dirs.store(),
            guest: Some(PathBuf::from(LOGICAL_STORE)),
        },
    ]
}

/// Executes programs through uProot against a prepared rootfs.
pub struct UprootExecPort {
    /// Where the uProot binary is materialized (`bin/uproot` inside it).
    work_dir: PathBuf,
    /// Prepared Ubuntu rootfs (must contain `bin/bash`).
    rootfs: PathBuf,
    /// Extra host paths to expose inside the guest.
    binds: Vec<BindMount>,
}

impl UprootExecPort {
    pub fn new(work_dir: impl Into<PathBuf>, rootfs: impl Into<PathBuf>) -> Self {
        Self {
            work_dir: work_dir.into(),
            rootfs: rootfs.into(),
            binds: Vec::new(),
        }
    }

    /// Adds a bind mount; builder-style so call sites read top-down.
    pub fn with_bind(mut self, bind: BindMount) -> Self {
        self.binds.push(bind);
        self
    }

    /// Adds several bind mounts at once (builder-style), e.g.
    /// [`logical_binds`].
    pub fn with_binds(mut self, binds: impl IntoIterator<Item = BindMount>) -> Self {
        self.binds.extend(binds);
        self
    }

    /// The uProot binary path (public for tests).
    ///
    /// On Android this is the APK's `nativeLibraryDir` (`libuproot.so`
    /// injected into `lib/arm64-v8a/` at package time — see the CI
    /// workflow): the only app-data directory the kernel lets you
    /// `execve()` from on targetSdk 29+ (W^X). The rootfs still lives in
    /// the work dir because uProot loads guest binaries in user space —
    /// only the initial `execve(uproot)` needs an executable directory.
    /// Pattern proven in qrush-ide `qrush-infra-container`.
    pub fn binary_path(&self) -> PathBuf {
        #[cfg(target_os = "android")]
        {
            if let Some(dir) = native_library_dir() {
                return dir.join("libuproot.so");
            }
        }
        self.work_dir.join("bin").join("uproot")
    }

    /// Materializes the uProot binary. Idempotent: an existing binary is
    /// reused as-is. On Android the binary ships inside the APK
    /// (read-only), so this only verifies it arrived.
    pub fn ensure_binary(&self) -> CoreResult<PathBuf> {
        let bin = self.binary_path();
        if bin.is_file() {
            return Ok(bin);
        }
        #[cfg(target_os = "android")]
        {
            return Err(CoreError::Io(format!(
                "libuproot.so not found at {} — it must be injected into the APK at package time",
                bin.display()
            )));
        }
        #[cfg(not(target_os = "android"))]
        {
            let dir = bin
                .parent()
                .ok_or_else(|| CoreError::Io("binary path has no parent".into()))?;
            std::fs::create_dir_all(dir).map_err(|e| CoreError::Io(e.to_string()))?;
            std::fs::write(&bin, UPROOT_BIN).map_err(|e| CoreError::Io(e.to_string()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755))
                    .map_err(|e| CoreError::Io(e.to_string()))?;
            }
            Ok(bin)
        }
    }

    /// The full uProot argv for one execution: same as
    /// [`argv_with_extra`](Self::argv_with_extra) with no extra flags.
    pub fn argv(
        &self,
        bin: &Path,
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
    ) -> Vec<String> {
        self.argv_with_extra(&[], bin, program, args, cwd)
    }

    /// The full uProot argv for one execution (public for tests and the
    /// PTY adapter): the binary, `-r <rootfs>`, the binds,
    /// `--workdir=<cwd>` when a guest working directory is requested, the
    /// `-0 --` separator and the guest command.
    ///
    /// `extra_flags` are uProot options (not guest arguments) inserted
    /// before the `-0 --` separator — e.g. `--kill-on-exit` for the
    /// persistent daemon pipe ([`crate::infra::pipe`]).
    ///
    /// uProot does NOT inherit the host cwd into the guest (tablet P1-U.4
    /// evidence: the child starts at `/` regardless of the host process's
    /// cwd), so the guest cwd must be passed explicitly with `--workdir`.
    pub fn argv_with_extra(
        &self,
        extra_flags: &[&str],
        bin: &Path,
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
    ) -> Vec<String> {
        let mut argv = vec![
            bin.display().to_string(),
            "-r".to_owned(),
            self.rootfs.display().to_string(),
        ];
        for bind in &self.binds {
            let guest = bind.guest.as_ref().unwrap_or(&bind.host);
            argv.push("-b".to_owned());
            argv.push(format!("{}:{}", bind.host.display(), guest.display()));
        }
        for flag in extra_flags {
            argv.push((*flag).to_owned());
        }
        if let Some(cwd) = cwd {
            argv.push(format!("--workdir={}", cwd.display()));
        }
        argv.push("-0".to_owned());
        argv.push("--".to_owned());
        argv.push(program.to_owned());
        argv.extend(args.iter().cloned());
        argv
    }

    /// True when the rootfs looks prepared (Ubuntu Base unpacked).
    pub fn is_ready(&self) -> bool {
        self.rootfs.join("bin").join("bash").is_file()
    }

    /// Synchronous execution for callers on a background thread (the CLI and
    /// bootstrap flows). Same contract as the async [`ExecPort::exec`].
    pub fn exec_blocking(
        &self,
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
    ) -> CoreResult<ExecOutput> {
        let bin = self.ensure_binary()?;
        if !self.is_ready() {
            return Err(CoreError::ContainerNotReady);
        }
        let argv = self.argv(&bin, program, args, cwd);
        let mut command = std::process::Command::new(&argv[0]);
        command.args(&argv[1..]);
        // P1.5.7: NO se fija el cwd del proceso host. uProot no hereda el
        // cwd host al guest (evidencia en la doc de `argv`), el cwd del
        // guest viaja en `--workdir=<cwd>` dentro de argv, y un
        // `current_dir(ruta_guest)` aquí era redundante Y una bomba de
        // tiempo: un caller que pasara una ruta lógica del guest
        // (p. ej. `/workspace`) recibiría ENOENT en el spawn host
        // (auditoría Qwen). `process.rs` (adapter host puro) conserva su
        // `current_dir` —ahí el cwd sí es host y legítimo.
        let output = command
            .output()
            .map_err(|e| CoreError::Io(format!("cannot spawn uProot: {e}")))?;
        Ok(ExecOutput {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

#[async_trait]
impl ExecPort for UprootExecPort {
    async fn exec(
        &self,
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
    ) -> CoreResult<ExecOutput> {
        let bin = self.ensure_binary()?;
        if !self.is_ready() {
            return Err(CoreError::ContainerNotReady);
        }
        let argv = self.argv(&bin, program, args, cwd);
        let mut command = Command::new(&argv[0]);
        command.args(&argv[1..]);
        // P1.5.7: sin `current_dir` host —ver el comentario completo en
        // `exec_blocking` (más arriba).
        let output = command
            .output()
            .await
            .map_err(|e| CoreError::Io(format!("cannot spawn uProot: {e}")))?;
        Ok(ExecOutput {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

/// Convenience alias for sharing the port behind an `Arc`.
pub type SharedUprootExec = Arc<UprootExecPort>;

/// The APK's native library directory, resolved from `/proc/self/maps`:
/// the directory where Android extracted `libnsh.so` (and, with it, our
/// injected `libuproot.so`). That directory is executable on targetSdk 29+.
/// Ported verbatim from qrush-ide `qrush-infra-container` (proven on device).
#[cfg(target_os = "android")]
fn native_library_dir() -> Option<PathBuf> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    for line in maps.lines() {
        if line.contains("libnsh.so") {
            let path = line.split_whitespace().last()?;
            return Path::new(path).parent().map(|p| p.to_path_buf());
        }
    }
    None
}
#[cfg(test)]
mod tests {
    use super::*;

    fn port_with_fake_rootfs() -> (tempfile::TempDir, UprootExecPort) {
        let work = tempfile::tempdir().unwrap();
        let rootfs = work.path().join("rootfs");
        std::fs::create_dir_all(rootfs.join("bin")).unwrap();
        std::fs::write(rootfs.join("bin/bash"), b"#!/bin/sh\n").unwrap();
        let port = UprootExecPort::new(work.path().join("container"), &rootfs);
        (work, port)
    }

    #[test]
    fn ensure_binary_writes_executable_and_is_idempotent() {
        let (_work, port) = port_with_fake_rootfs();
        let bin = port.ensure_binary().unwrap();
        assert!(bin.is_file());
        assert_eq!(
            std::fs::metadata(&bin).unwrap().len(),
            UPROOT_BIN.len() as u64
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&bin).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111, "uproot binary must be executable");
        }
        // Second call must not fail nor rewrite.
        let again = port.ensure_binary().unwrap();
        assert_eq!(again, bin);
    }

    #[test]
    fn argv_composes_rootfs_binds_separator_and_command() {
        let (_work, port) = port_with_fake_rootfs();
        let port = port
            .with_bind(BindMount {
                host: PathBuf::from("/sdcard/projects"),
                guest: None,
            })
            .with_bind(BindMount {
                host: PathBuf::from("/data/local/tmp"),
                guest: Some(PathBuf::from("/tmp")),
            });
        let argv = port.argv(
            Path::new("/w/bin/uproot"),
            "nsh",
            &["init".to_owned(), "mi-app".to_owned()],
            Some(Path::new("/sdcard/projects")),
        );
        assert_eq!(
            argv,
            vec![
                "/w/bin/uproot".to_owned(),
                "-r".to_owned(),
                port.rootfs.display().to_string(),
                "-b".to_owned(),
                "/sdcard/projects:/sdcard/projects".to_owned(),
                "-b".to_owned(),
                "/data/local/tmp:/tmp".to_owned(),
                // uProot does not inherit the host cwd: the guest working
                // directory must be explicit or the child starts at `/`.
                "--workdir=/sdcard/projects".to_owned(),
                "-0".to_owned(),
                "--".to_owned(),
                "nsh".to_owned(),
                "init".to_owned(),
                "mi-app".to_owned(),
            ]
        );
        // Without a cwd request there is no --workdir flag.
        let argv = port.argv(Path::new("/w/bin/uproot"), "/bin/sh", &[], None);
        assert!(!argv.iter().any(|arg| arg.starts_with("--workdir")));
    }

    #[tokio::test]
    async fn exec_without_ready_rootfs_reports_container_not_ready() {
        let work = tempfile::tempdir().unwrap();
        let port = UprootExecPort::new(work.path().join("container"), work.path().join("nope"));
        let err = port
            .exec("nsh", &["init".to_owned(), "x".to_owned()], None)
            .await
            .unwrap_err();
        assert_eq!(err, CoreError::ContainerNotReady);
    }

    // Real in-guest execution (glibc `/bin/sh` or `nsh init`) cannot pass on
    // the dev sandbox: it is itself a nested proot that blocks the guest's
    // executable mmap. The device spike (PLAN.md §10 P1-U.4) verifies it on
    // the tablet; do not add a "real exec" unit test here.
}

#[cfg(test)]
mod device_smoke {
    //! Real-execution smoke test, opt-in via `ARPIA_TEST_ROOTFS`. On the dev
    //! sandbox only musl guests execute (nested-proot W^X), so the command is
    //! a musl binary; on the tablet (P1-U.4) the same test covers glibc.
    use super::*;

    #[tokio::test]
    #[ignore = "requires ARPIA_TEST_ROOTFS pointing at a prepared rootfs"]
    async fn smoke_real_uproot_exec() {
        let rootfs = std::env::var("ARPIA_TEST_ROOTFS").expect("set ARPIA_TEST_ROOTFS");
        let work = tempfile::tempdir().unwrap();
        let port = UprootExecPort::new(work.path().join("c"), rootfs);
        let out = port
            .exec(
                "/busybox-musl",
                &["echo".to_owned(), "UPROOT_EXEC_OK".to_owned()],
                None,
            )
            .await
            .unwrap();
        assert_eq!(out.code, Some(0), "stderr: {}", out.stderr);
        assert!(
            out.stdout.contains("UPROOT_EXEC_OK"),
            "stdout: {}",
            out.stdout
        );
    }
}
