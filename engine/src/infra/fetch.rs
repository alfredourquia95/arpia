//! Shared fetch-and-extract helpers for the on-demand downloads (Ubuntu
//! Base rootfs, NSH CLI toolchain). Ported from qrush-ide
//! `qrush-infra-distro` with the Android-safe extraction rules.

use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};

use arpia_core::error::{CoreError, CoreResult};

pub(crate) static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Streams `url` into `archive_path`, hashing on the fly, and fails on
/// SHA-256 mismatch or a short body against `Content-Length`. `progress`
/// receives `(bytes_downloaded, content_length)`; the total is `None` when
/// the server does not provide it. Blocks: caller owns the thread.
pub(crate) fn fetch_verified_tarball(
    url: &str,
    expected_sha256: &str,
    archive_path: &Path,
    progress: &impl Fn(u64, Option<u64>),
) -> CoreResult<()> {
    let mut response = ureq::get(url)
        .call()
        .map_err(|error| CoreError::Io(format!("cannot download {url}: {error}")))?;
    let total = response.body().content_length();
    progress(0, total);

    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(archive_path)
        .map_err(|error| io_error(format!("cannot create {}", archive_path.display()), error))?;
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
        output
            .write_all(&buffer[..count])
            .map_err(|error| io_error(format!("cannot write {}", archive_path.display()), error))?;
        hasher.update(&buffer[..count]);
        downloaded += count as u64;
        progress(downloaded, total);
    }
    output
        .flush()
        .map_err(|error| io_error(format!("cannot flush {}", archive_path.display()), error))?;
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
    if actual_sha256 != expected_sha256 {
        return Err(CoreError::Io(format!(
            "SHA256 mismatch for {url}: expected {expected_sha256}, got {actual_sha256}"
        )));
    }
    Ok(())
}

/// Extracts a `.tar.gz` into `target_dir`, preserving symlinks and
/// materializing hardlinks as copies.
///
/// Ubuntu Base ships hardlinks (perl5.38.2 <-> perl, and others);
/// `tar::Archive::unpack` fails on Android when the link target does not
/// exist yet on disk. Regular entries are unpacked first, then hardlinks are
/// copied from their targets.
pub(crate) fn extract_tar_gz(archive_path: &Path, target_dir: &Path) -> CoreResult<()> {
    let file = File::open(archive_path).map_err(|error| {
        io_error(
            format!("cannot open verified archive {}", archive_path.display()),
            error,
        )
    })?;
    let decoder = GzDecoder::new(BufReader::new(file));
    let mut archive = tar::Archive::new(decoder);

    let mut hardlinks: Vec<(std::path::PathBuf, std::path::PathBuf)> = Vec::new();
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

/// Unique-in-process temporary download path inside `dir`.
pub(crate) fn temporary_download_path(dir: &Path, prefix: &str, tag: &str) -> std::path::PathBuf {
    let sequence = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(
        ".{prefix}-{tag}-{}-{sequence}.tar.gz.part",
        std::process::id()
    ))
}

pub(crate) fn io_error(context: String, error: std::io::Error) -> CoreError {
    CoreError::Io(format!("{context}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        extract_tar_gz(&archive_path, &rootfs).unwrap();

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
        extract_tar_gz(&archive_path, &rootfs).unwrap();

        assert_eq!(std::fs::read(rootfs.join("bin/bash")).unwrap(), b"bash");
        assert_eq!(
            std::fs::read_link(rootfs.join("bin/sh")).unwrap(),
            std::path::PathBuf::from("bash")
        );
    }
}
