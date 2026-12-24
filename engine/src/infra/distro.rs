//! On-demand Ubuntu Base 24.04.5 LTS rootfs bootstrap (PLAN.md §10, P1-U.1).
//!
//! Nothing is embedded in the app package (decision 2026-12-17: no Alpine
//! fallback). A rootfs is downloaded on a caller-managed background thread,
//! verified against Ubuntu's published SHA-256 digest, and extracted with its
//! symlinks and hardlinks intact. Pattern ported from qrush-ide
//! `qrush-infra-distro`; markers and temp names are Arpía's own.

use std::path::{Path, PathBuf};

use arpia_core::error::{CoreError, CoreResult};

/// Ubuntu Base release this engine bootstraps. Bump together with the URLs,
/// digests and the `bin/bash` fast-path check when Canonical republishes.
pub const UBUNTU_BASE_VERSION: &str = "24.04.5";
pub const UBUNTU_BASE_AMD64_URL: &str = "https://cdimage.ubuntu.com/ubuntu-base/releases/24.04/release/ubuntu-base-24.04.5-base-amd64.tar.gz";
pub const UBUNTU_BASE_ARM64_URL: &str = "https://cdimage.ubuntu.com/ubuntu-base/releases/24.04/release/ubuntu-base-24.04.5-base-arm64.tar.gz";
/// SHA-256 of `ubuntu-base-24.04.5-base-amd64.tar.gz` as published by Canonical.
pub const UBUNTU_BASE_AMD64_SHA256: &str =
    "e77b6f10c2590cef872b33ee9f635a0e3fd1f57fb074c0e52b5c7f56147a0c86";
/// SHA-256 of `ubuntu-base-24.04.5-base-arm64.tar.gz` as published by Canonical.
pub const UBUNTU_BASE_ARM64_SHA256: &str =
    "a91d5a93010193712d346d761372b7c9db6dfcf093893161c64ca107f05914f2";
/// Written inside the rootfs directory only after a successful, verified unpack.
pub const UBUNTU_READY_MARKER: &str = ".arpia-ubuntu-ready";

/// Architectures for which Ubuntu publishes the rootfs images Arpía uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UbuntuArch {
    /// Ubuntu's `amd64` image, for x86_64 hosts.
    Amd64,
    /// Ubuntu's `arm64` image, for aarch64 Android devices and hosts.
    Arm64,
}

impl UbuntuArch {
    /// Selects the image matching the Rust compilation target.
    pub fn current() -> CoreResult<Self> {
        match std::env::consts::ARCH {
            "x86_64" => Ok(Self::Amd64),
            "aarch64" => Ok(Self::Arm64),
            _ => Err(CoreError::Unsupported(
                "Ubuntu Base rootfs is available only for x86_64 and aarch64",
            )),
        }
    }

    /// Ubuntu's own name for this architecture (URL and marker spelling).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Amd64 => "amd64",
            Self::Arm64 => "arm64",
        }
    }

    /// Official download URL of the rootfs tarball.
    pub const fn tarball_url(self) -> &'static str {
        match self {
            Self::Amd64 => UBUNTU_BASE_AMD64_URL,
            Self::Arm64 => UBUNTU_BASE_ARM64_URL,
        }
    }

    /// SHA-256 the downloaded tarball must match before extraction.
    pub const fn tarball_sha256(self) -> &'static str {
        match self {
            Self::Amd64 => UBUNTU_BASE_AMD64_SHA256,
            Self::Arm64 => UBUNTU_BASE_ARM64_SHA256,
        }
    }
}

/// Guest DNS: guarantees `<rootfs>/etc/resolv.conf` is a usable regular
/// file with at least one nameserver.
///
/// Ubuntu Base ships `/etc/resolv.conf` as a dangling symlink to the
/// systemd-resolved stub (no systemd runs inside uProot), and uProot's own
/// fallback (generate one with public DNS and mount it) did not materialize
/// inside PTY-mode sessions on device — P1-T.6 evidence: `apt update` failed
/// with "Temporary failure resolving 'ports.ubuntu.com'". A regular file
/// inside the rootfs is always visible to the guest (the rootfs is a bind),
/// so write one whenever none is usable. Idempotent: an existing regular
/// file that already names a nameserver is left untouched.
pub fn ensure_guest_resolv_conf(rootfs: &Path) -> CoreResult<()> {
    let resolv = rootfs.join("etc").join("resolv.conf");
    let usable = std::fs::metadata(&resolv).is_ok_and(|m| m.is_file())
        && std::fs::read_to_string(&resolv).is_ok_and(|c| c.contains("nameserver"));
    if !usable {
        // Removes a dangling symlink or an empty/broken file; writing through a
        // dangling symlink would fail (or escape the rootfs), so replace it.
        let _ = std::fs::remove_file(&resolv);
        let etc = rootfs.join("etc");
        std::fs::create_dir_all(&etc).map_err(|error| {
            super::fetch::io_error(
                format!("cannot create guest DNS directory {}", etc.display()),
                error,
            )
        })?;
        std::fs::write(&resolv, "nameserver 8.8.8.8\nnameserver 1.1.1.1\n").map_err(|error| {
            super::fetch::io_error(
                format!("cannot write guest DNS {}", resolv.display()),
                error,
            )
        })?;
    }
    // uProot's own fallback writes this file 0644; std::fs::write inherits the
    // app's umask (0077 on Android), leaving it owner-only. Guest processes
    // run as root under uProot, but 0644 keeps it readable for any guest user
    // and matches the fallback's mode.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&resolv, std::fs::Permissions::from_mode(0o644)).map_err(
            |error| {
                super::fetch::io_error(format!("cannot set mode on {}", resolv.display()), error)
            },
        )?;
    }
    Ok(())
}

/// ¿El marker de "listo" existe y corresponde a lo que esta build
/// instala (versión, arch y SHA-256)? (P1.5.5)
///
/// El fast path viejo solo miraba `bin/bash`: una extracción interrumpida
/// (muerte de batería o LMK a mitad del unpack) dejaba un rootfs parcial
/// que se reportaba "listo" para siempre. Con el marker validado, la
/// ausencia/corrupción/desactualización fuerza la re-extracción completa
/// (el unpack sobreescribe y el marker se reescribe al final).
fn ready_marker_valid(target_dir: &Path, arch: UbuntuArch) -> bool {
    let Ok(marker) = std::fs::read_to_string(target_dir.join(UBUNTU_READY_MARKER)) else {
        return false;
    };
    let mut version = None;
    let mut arch_field = None;
    let mut sha256 = None;
    for line in marker.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "version" => version = Some(value.trim()),
            "arch" => arch_field = Some(value.trim()),
            "sha256" => sha256 = Some(value.trim()),
            _ => {}
        }
    }
    version == Some(UBUNTU_BASE_VERSION)
        && arch_field == Some(arch.as_str())
        && sha256 == Some(arch.tarball_sha256())
}

/// Ensures that `target_dir` contains an Ubuntu Base 24.04.5 rootfs.
///
/// The cache fast path (P1.5.5) requires BOTH `bin/bash` and a valid
/// [`UBUNTU_READY_MARKER`] (version + arch + SHA-256 matching this build):
/// an interrupted extraction leaves no valid marker, so the next call
/// re-extracts instead of trusting a partial rootfs forever. An existing
/// rootfs with a valid marker is returned immediately without network
/// access or progress callbacks. Otherwise the official archive is streamed
/// to a temporary file in `target_dir`, its SHA-256 is checked before
/// extraction, and the marker is written only after a successful unpack.
/// Calling this again is idempotent.
///
/// `progress` receives `(bytes_downloaded, content_length)`; the total is
/// `None` when the server does not provide it. This function blocks: run it
/// on a background thread, never on the UI thread. Use one target directory
/// per architecture.
pub fn ensure_ubuntu_rootfs(
    target_dir: impl AsRef<Path>,
    arch: UbuntuArch,
    progress: impl Fn(u64, Option<u64>),
) -> CoreResult<PathBuf> {
    let target_dir = target_dir.as_ref();
    if target_dir.join("bin/bash").is_file() && ready_marker_valid(target_dir, arch) {
        // Cached rootfs: still guarantee guest DNS (an install predates the
        // fix, or its resolv.conf is the dangling base symlink).
        ensure_guest_resolv_conf(target_dir)?;
        return Ok(target_dir.to_path_buf());
    }

    std::fs::create_dir_all(target_dir).map_err(|error| {
        super::fetch::io_error(
            format!("cannot create rootfs directory {}", target_dir.display()),
            error,
        )
    })?;

    let temporary_archive =
        super::fetch::temporary_download_path(target_dir, "arpia-ubuntu-base", arch.as_str());
    let result = download_verify_and_extract(arch, &temporary_archive, target_dir, &progress);
    // Best-effort cleanup on both success and failure. The verified rootfs is
    // usable even if the OS refuses to remove this temporary download.
    let _ = std::fs::remove_file(&temporary_archive);
    result?;

    // The base rootfs ships a dangling /etc/resolv.conf symlink; give the
    // guest a real one before anything (apt, nsh) tries to resolve.
    ensure_guest_resolv_conf(target_dir)?;

    let marker = format!(
        "version={}\narch={}\nsha256={}\n",
        UBUNTU_BASE_VERSION,
        arch.as_str(),
        arch.tarball_sha256()
    );
    std::fs::write(target_dir.join(UBUNTU_READY_MARKER), marker).map_err(|error| {
        super::fetch::io_error(
            format!("cannot write ready marker in {}", target_dir.display()),
            error,
        )
    })?;

    Ok(target_dir.to_path_buf())
}

fn download_verify_and_extract(
    arch: UbuntuArch,
    temporary_archive: &Path,
    target_dir: &Path,
    progress: &impl Fn(u64, Option<u64>),
) -> CoreResult<()> {
    let url = arch.tarball_url();
    super::fetch::fetch_verified_tarball(url, arch.tarball_sha256(), temporary_archive, progress)?;
    super::fetch::extract_tar_gz(temporary_archive, target_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn cached_fake_rootfs_skips_network_and_is_idempotent() {
        let temp = tempfile::tempdir().unwrap();
        let rootfs = temp.path().join("ubuntu");
        std::fs::create_dir_all(rootfs.join("bin")).unwrap();
        std::fs::write(rootfs.join("bin/bash"), b"fake rootfs").unwrap();
        // P1.5.5: el fast path ahora exige el marker válido (versión + arch
        // + sha256 de esta build); sin él, una extracción interrumpida se
        // re-extraería en vez de confiarse para siempre.
        std::fs::write(
            rootfs.join(UBUNTU_READY_MARKER),
            format!(
                "version={}\narch={}\nsha256={}\n",
                UBUNTU_BASE_VERSION,
                UbuntuArch::Amd64.as_str(),
                UbuntuArch::Amd64.tarball_sha256()
            ),
        )
        .unwrap();

        let progress_calls = Cell::new(0);
        for _ in 0..2 {
            let result = ensure_ubuntu_rootfs(&rootfs, UbuntuArch::Amd64, |_, _| {
                progress_calls.set(progress_calls.get() + 1);
            })
            .unwrap();
            assert_eq!(result, rootfs);
        }

        assert_eq!(progress_calls.get(), 0);
        assert_eq!(
            std::fs::read(rootfs.join("bin/bash")).unwrap(),
            b"fake rootfs"
        );
    }
}
