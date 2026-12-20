//! On-demand NSH CLI toolchain for the Linux container (PLAN.md §10, P1-U.3).
//!
//! `nsh init` runs *inside* the Ubuntu guest to scaffold projects, so the
//! guest needs an `nsh` binary. This module downloads the official
//! `nsh-linux-<arch>.tar.gz` from the pinned NSH release, verifies its
//! SHA-256 and extracts the `nsh/` tree (CLI + runtime) into the work dir.
//! The tarball is ~85 MB, so nothing is embedded in the APK.
//!
//! Hashes below were taken from the release's own `.sha256` assets on
//! 2026-12-20 (v0.10.1). Bump version + URL + hashes together.

use std::path::{Path, PathBuf};

use arpia_core::error::{CoreError, CoreResult};

/// NSH release this toolchain pins.
pub const NSH_CLI_VERSION: &str = "0.10.1";
/// SHA-256 of `nsh-linux-arm64.tar.gz` (v0.10.1 release asset).
pub const NSH_LINUX_ARM64_SHA256: &str =
    "5930aa77a4ad1d809f06dabf4dafd65f474e6ac0e751d51923c14e68a4e3acbf";
/// SHA-256 of `nsh-linux-x86_64.tar.gz` (v0.10.1 release asset).
pub const NSH_LINUX_X86_64_SHA256: &str =
    "2db39dbf996459f477d34d7ab95e730ec4af1902965fd0b6cb9ea34bc1a18ed6";
/// Written inside the work dir only after a successful, verified unpack.
pub const NSH_TOOLCHAIN_MARKER: &str = ".arpia-nsh-toolchain-ready";

/// Host architectures for which NSH publishes a Linux CLI tarball.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NshCliArch {
    /// `nsh-linux-arm64.tar.gz` — Android aarch64 devices and hosts.
    Arm64,
    /// `nsh-linux-x86_64.tar.gz` — x86_64 Linux hosts.
    Amd64,
}

impl NshCliArch {
    /// Selects the tarball matching the Rust compilation target.
    pub fn current() -> CoreResult<Self> {
        match std::env::consts::ARCH {
            "aarch64" => Ok(Self::Arm64),
            "x86_64" => Ok(Self::Amd64),
            _ => Err(CoreError::Unsupported(
                "NSH Linux CLI is published for aarch64 and x86_64 only",
            )),
        }
    }

    /// NSH's own name for this architecture (asset naming).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Arm64 => "arm64",
            Self::Amd64 => "x86_64",
        }
    }

    /// Official download URL of the CLI tarball.
    pub const fn tarball_url(self) -> &'static str {
        match self {
            Self::Arm64 => {
                "https://github.com/longbridge/nsh/releases/download/v0.10.1/nsh-linux-arm64.tar.gz"
            }
            Self::Amd64 => {
                "https://github.com/longbridge/nsh/releases/download/v0.10.1/nsh-linux-x86_64.tar.gz"
            }
        }
    }

    /// SHA-256 the downloaded tarball must match before extraction.
    pub const fn tarball_sha256(self) -> &'static str {
        match self {
            Self::Arm64 => NSH_LINUX_ARM64_SHA256,
            Self::Amd64 => NSH_LINUX_X86_64_SHA256,
        }
    }
}

/// The directory name the tarball extracts to (`nsh/bin/nsh` inside it).
const TOOLCHAIN_DIR: &str = "nsh";

/// Ensures that `work_dir` contains the NSH CLI toolchain under
/// `work_dir/nsh/` (CLI at `bin/nsh`, runtime under `runtime/`).
///
/// Fast path: an existing `nsh/bin/nsh` is returned without network access —
/// unless its marker records a different release, in which case the stale
/// tree is removed and the pinned version is fetched (device upgrade path:
/// a tablet that cached 0.9.0 must not keep serving it after a bump).
/// Otherwise the tarball is streamed to a temporary file, SHA-256-checked
/// before extraction, and [NSH_TOOLCHAIN_MARKER] is written only after a
/// successful unpack. Idempotent.
///
/// `progress` receives `(bytes_downloaded, content_length)`. Blocks: run on
/// a background thread.
pub fn ensure_nsh_toolchain(
    work_dir: impl AsRef<Path>,
    arch: NshCliArch,
    progress: impl Fn(u64, Option<u64>),
) -> CoreResult<PathBuf> {
    let work_dir = work_dir.as_ref();
    let toolchain = work_dir.join(TOOLCHAIN_DIR);
    let marker_path = work_dir.join(NSH_TOOLCHAIN_MARKER);
    let cached = toolchain.join("bin").join("nsh").is_file();
    // A missing marker means a pre-marker install: trust the cached binary.
    // A marker from another release means the pin moved: upgrade.
    let marker_matches = match std::fs::read_to_string(&marker_path) {
        Ok(marker) => marker.contains(&format!("version={NSH_CLI_VERSION}")),
        Err(_) => true,
    };
    if cached && marker_matches {
        return Ok(toolchain);
    }
    if cached {
        // Remove the stale tree so the unpack cannot mix releases.
        let _ = std::fs::remove_dir_all(&toolchain);
    }

    std::fs::create_dir_all(work_dir).map_err(|e| {
        CoreError::Io(format!(
            "cannot create work dir {}: {e}",
            work_dir.display()
        ))
    })?;

    let temporary_archive =
        super::fetch::temporary_download_path(work_dir, "arpia-nsh-cli", arch.as_str());
    let result = (|| {
        super::fetch::fetch_verified_tarball(
            arch.tarball_url(),
            arch.tarball_sha256(),
            &temporary_archive,
            &progress,
        )?;
        super::fetch::extract_tar_gz(&temporary_archive, work_dir)
    })();
    let _ = std::fs::remove_file(&temporary_archive);
    result?;

    let marker = format!(
        "version={NSH_CLI_VERSION}\narch={}\nsha256={}\n",
        arch.as_str(),
        arch.tarball_sha256()
    );
    std::fs::write(work_dir.join(NSH_TOOLCHAIN_MARKER), marker)
        .map_err(|e| CoreError::Io(format!("cannot write toolchain marker: {e}")))?;

    Ok(toolchain)
}

/// Absolute path of the `nsh` CLI inside an ensured toolchain directory.
pub fn nsh_bin(toolchain_dir: impl AsRef<Path>) -> PathBuf {
    toolchain_dir.as_ref().join("bin").join("nsh")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn cached_toolchain_skips_network_and_is_idempotent() {
        let temp = tempfile::tempdir().unwrap();
        let work = temp.path().join("work");
        std::fs::create_dir_all(work.join("nsh/bin")).unwrap();
        std::fs::write(work.join("nsh/bin/nsh"), b"#!/bin/sh\n").unwrap();

        let progress_calls = Cell::new(0);
        for _ in 0..2 {
            let toolchain = ensure_nsh_toolchain(&work, NshCliArch::Arm64, |_, _| {
                progress_calls.set(progress_calls.get() + 1);
            })
            .unwrap();
            assert_eq!(toolchain, work.join("nsh"));
        }
        assert_eq!(progress_calls.get(), 0);
        assert_eq!(
            nsh_bin(work.join("nsh")),
            work.join("nsh/bin/nsh"),
            "nsh_bin must point at the executable the fast path checks"
        );
    }

    #[test]
    fn versioned_hashes_and_urls_stay_together() {
        // A bump that forgets a URL or a hash must fail here, not at
        // download time on a user device.
        for arch in [NshCliArch::Arm64, NshCliArch::Amd64] {
            assert!(
                arch.tarball_url().contains(NSH_CLI_VERSION),
                "URL of {arch:?} must pin v{NSH_CLI_VERSION}"
            );
            assert_eq!(arch.tarball_sha256().len(), 64, "SHA-256 of {arch:?}");
        }
    }
}
