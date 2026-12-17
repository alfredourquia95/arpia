//! On-demand Ubuntu Base 24.04.5 LTS rootfs bootstrap (PLAN.md §10, P1-U.1).
//!
//! Nothing is embedded in the app package (decision 2026-12-17: no Alpine
//! fallback). A rootfs is downloaded on a caller-managed background thread,
//! verified against Ubuntu's published SHA-256 digest, and extracted with its
//! symlinks and hardlinks intact. Pattern ported from qrush-ide
//! `qrush-infra-distro`; markers and temp names are Arpía's own.

use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};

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

static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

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

/// Ensures that `target_dir` contains an Ubuntu Base 24.04.5 rootfs.
///
/// The presence of `bin/bash` is the cache fast path: an existing rootfs is
/// returned immediately without network access or progress callbacks.
/// Otherwise the official archive is streamed to a temporary file in
/// `target_dir`, its SHA-256 is checked before extraction, and
/// [UBUNTU_READY_MARKER] is written only after a successful unpack. Calling
/// this again is idempotent.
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
    if target_dir.join("bin/bash").is_file() {
        return Ok(target_dir.to_path_buf());
    }

    std::fs::create_dir_all(target_dir).map_err(|error| {
        io_error(
            format!("cannot create rootfs directory {}", target_dir.display()),
            error,
        )
    })?;

    let temporary_archive = temporary_archive_path(target_dir, arch);
    let result = download_verify_and_extract(arch, &temporary_archive, target_dir, &progress);
    // Best-effort cleanup on both success and failure. The verified rootfs is
    // usable even if the OS refuses to remove this temporary download.
    let _ = std::fs::remove_file(&temporary_archive);
    result?;

    let marker = format!(
        "version={}\narch={}\nsha256={}\n",
        UBUNTU_BASE_VERSION,
        arch.as_str(),
        arch.tarball_sha256()
    );
    std::fs::write(target_dir.join(UBUNTU_READY_MARKER), marker).map_err(|error| {
        io_error(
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
    let mut response = ureq::get(url)
        .call()
        .map_err(|error| CoreError::Io(format!("cannot download {url}: {error}")))?;
    let total = response.body().content_length();
    progress(0, total);

    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temporary_archive)
        .map_err(|error| {
            io_error(
                format!("cannot create {}", temporary_archive.display()),
                error,
            )
        })?;
    let mut output = BufWriter::new(file);
    let mut reader = response.body_mut().as_reader();
    let mut hasher = Sha256::new();
    let mut downloaded = 0_u64;
    let mut buffer = [0_u8; 64 * 1024];

    loop {
        let count = reader
            .read(&mut buffer)
            .map_err(|error| io_error(format!("failed while downloading {url}"), error))?;
        if count == 0 {
            break;
        }
        output.write_all(&buffer[..count]).map_err(|error| {
            io_error(
                format!("cannot write {}", temporary_archive.display()),
                error,
            )
        })?;
        hasher.update(&buffer[..count]);
        downloaded += count as u64;
        progress(downloaded, total);
    }
    output.flush().map_err(|error| {
        io_error(
            format!("cannot flush {}", temporary_archive.display()),
            error,
        )
    })?;
    drop(output);

    match total {
        Some(expected) if expected != downloaded => {
            return Err(CoreError::Io(format!(
                "incomplete download from {url}: expected {expected} bytes, received {downloaded}"
            )));
        }
        _ => {}
    }

    let actual_sha256 = format!("{:x}", hasher.finalize());
    if actual_sha256 != arch.tarball_sha256() {
        return Err(CoreError::Io(format!(
            "SHA256 mismatch for {url}: expected {}, got {actual_sha256}",
            arch.tarball_sha256()
        )));
    }

    extract_archive(temporary_archive, target_dir)
}

fn extract_archive(archive_path: &Path, target_dir: &Path) -> CoreResult<()> {
    let file = File::open(archive_path).map_err(|error| {
        io_error(
            format!("cannot open verified archive {}", archive_path.display()),
            error,
        )
    })?;
    let decoder = GzDecoder::new(BufReader::new(file));
    let mut archive = tar::Archive::new(decoder);

    // Ubuntu Base ships hardlinks (perl5.38.2 <-> perl, and others).
    // tar::Archive::unpack fails on Android when the link target does not
    // exist yet on disk. Extract regular entries first, then materialize
    // hardlinks as plain copies of their targets (Android-safe).
    let mut hardlinks: Vec<(PathBuf, PathBuf)> = Vec::new();
    let entries = archive.entries().map_err(|error| {
        io_error(
            format!("cannot read archive entries of {}", archive_path.display()),
            error,
        )
    })?;

    for entry in entries {
        let mut entry = entry.map_err(|error| {
            io_error(
                format!("cannot read an entry of {}", archive_path.display()),
                error,
            )
        })?;
        if entry.header().entry_type() == tar::EntryType::Link {
            let path = entry
                .path()
                .map_err(|error| io_error("cannot read a hardlink path".to_string(), error))?;
            if let Some(target) = entry
                .link_name()
                .map_err(|error| io_error("cannot read a hardlink target".to_string(), error))?
            {
                hardlinks.push((path.into_owned(), target.into_owned()));
            }
            continue;
        }
        let path = entry
            .path()
            .map_err(|error| io_error("cannot read an entry path".to_string(), error))?;
        let dest = target_dir.join(&path);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                io_error(
                    format!("cannot create parent directory of {}", dest.display()),
                    error,
                )
            })?;
        }
        entry
            .unpack(&dest)
            .map_err(|error| io_error(format!("cannot unpack {}", dest.display()), error))?;
    }

    for (path, target) in hardlinks {
        let dest = target_dir.join(&path);
        let src = target_dir.join(&target);
        std::fs::copy(&src, &dest).map_err(|error| {
            io_error(
                format!(
                    "cannot materialize hardlink {} from {}",
                    dest.display(),
                    src.display()
                ),
                error,
            )
        })?;
    }

    Ok(())
}

fn temporary_archive_path(target_dir: &Path, arch: UbuntuArch) -> PathBuf {
    let sequence = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    target_dir.join(format!(
        ".arpia-ubuntu-base-{}-{}-{}.tar.gz.part",
        arch.as_str(),
        std::process::id(),
        sequence
    ))
}

fn io_error(context: String, error: std::io::Error) -> CoreError {
    CoreError::Io(format!("{context}: {error}"))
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

    #[cfg(unix)]
    #[test]
    fn extraction_materializes_hardlinks_as_copies() {
        use flate2::Compression;
        use flate2::write::GzEncoder;
        use tar::{Builder, EntryType, Header};

        let temp = tempfile::tempdir().unwrap();
        let archive_path = temp.path().join("fake-hardlink.tar.gz");
        let rootfs = temp.path().join("rootfs");
        std::fs::create_dir(&rootfs).unwrap();

        let encoder = GzEncoder::new(File::create(&archive_path).unwrap(), Compression::default());
        let mut builder = Builder::new(encoder);

        // The target must be extracted even when the hardlink appears FIRST
        // in the archive (the Ubuntu perl5.38.2 <-> perl failure).
        let mut link = Header::new_gnu();
        link.set_path("usr/bin/perl5.38.2").unwrap();
        link.set_entry_type(EntryType::Link);
        link.set_size(0);
        link.set_mode(0o755);
        link.set_link_name("usr/bin/perl").unwrap();
        link.set_cksum();
        builder.append(&link, std::io::empty()).unwrap();

        let mut target = Header::new_gnu();
        target.set_path("usr/bin/perl").unwrap();
        target.set_entry_type(EntryType::Regular);
        target.set_size(8);
        target.set_mode(0o755);
        target.set_cksum();
        builder.append(&target, &b"perl-bin"[..]).unwrap();

        let encoder = builder.into_inner().unwrap();
        encoder.finish().unwrap();
        extract_archive(&archive_path, &rootfs).unwrap();

        assert_eq!(
            std::fs::read(rootfs.join("usr/bin/perl5.38.2")).unwrap(),
            b"perl-bin",
            "the hardlink must exist as a real file, not fail on Android"
        );
        assert_eq!(
            std::fs::read(rootfs.join("usr/bin/perl")).unwrap(),
            b"perl-bin"
        );
    }

    #[cfg(unix)]
    #[test]
    fn extraction_preserves_symlinks() {
        use flate2::Compression;
        use flate2::write::GzEncoder;
        use tar::{Builder, EntryType, Header};

        let temp = tempfile::tempdir().unwrap();
        let archive_path = temp.path().join("fake.tar.gz");
        let rootfs = temp.path().join("rootfs");
        std::fs::create_dir(&rootfs).unwrap();

        let encoder = GzEncoder::new(File::create(&archive_path).unwrap(), Compression::default());
        let mut builder = Builder::new(encoder);

        let mut bash = Header::new_gnu();
        bash.set_path("bin/bash").unwrap();
        bash.set_entry_type(EntryType::Regular);
        bash.set_size(4);
        bash.set_mode(0o755);
        bash.set_cksum();
        builder.append(&bash, &b"bash"[..]).unwrap();

        let mut sh = Header::new_gnu();
        sh.set_path("bin/sh").unwrap();
        sh.set_entry_type(EntryType::Symlink);
        sh.set_size(0);
        sh.set_mode(0o777);
        sh.set_link_name("bash").unwrap();
        sh.set_cksum();
        builder.append(&sh, std::io::empty()).unwrap();

        let encoder = builder.into_inner().unwrap();
        encoder.finish().unwrap();
        extract_archive(&archive_path, &rootfs).unwrap();

        assert_eq!(std::fs::read(rootfs.join("bin/bash")).unwrap(), b"bash");
        assert_eq!(
            std::fs::read_link(rootfs.join("bin/sh")).unwrap(),
            PathBuf::from("bash")
        );
    }
}
