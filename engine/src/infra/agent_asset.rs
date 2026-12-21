//! The embedded `arpia-agent` guest daemon binary (PLAN.md §11.2 control
//! plane, decision D1): the engine ships the daemon as a build asset and
//! materializes it into the store (`<store>/bin/arpia-agent`) during
//! prepare, exactly like [`UprootExecPort`](super::container) embeds the
//! tiny static `uproot` binary.
//!
//! Only the aarch64 asset exists (the tablet is the target guest): on
//! every other target [`is_available`] is `false` and the surfaces that
//! need the binary degrade with a clear message instead of panicking.
//! The asset is a static-pie aarch64 binary (NEEDED=0, stripped, ~1.5 MB)
//! cross-compiled against `aarch64-unknown-linux-gnu`; this module never
//! rebuilds or mutates it.

use std::path::{Path, PathBuf};

use arpia_core::error::{CoreError, CoreResult};
use arpia_core::store::StoreSubdir;

/// File name of the daemon inside the store (`<store>/bin/arpia-agent`).
pub const AGENT_BIN_NAME: &str = "arpia-agent";

/// Guest (logical) path of the daemon — what the engine tells uProot to
/// run and what the UI shows. The guest reaches it through the
/// `<work>/store:/opt/arpia` bind, never through a physical path.
/// Tied to `arpia_core::store::STORE_MOUNT` + [`StoreSubdir::Bin`] +
/// [`AGENT_BIN_NAME`].
pub const AGENT_GUEST_PATH: &str = "/opt/arpia/bin/arpia-agent";

/// Message for every surface that needs the binary on a target without
/// the embedded asset (kept together so the wording never drifts).
const UNAVAILABLE: &str = "el binario del agente está embebido solo para targets aarch64";

/// The cross-compiled daemon, embedded like the uProot binaries
/// (`engine/assets/`). aarch64 only — no asset, no `compile_error!`:
/// other targets degrade through [`is_available`].
#[cfg(target_arch = "aarch64")]
const AGENT_BIN: &[u8] = include_bytes!("../../assets/arpia-agent-aarch64");

/// Whether this build embeds the daemon binary (true only on aarch64,
/// the only architecture the asset is cross-compiled for).
pub const fn is_available() -> bool {
    cfg!(target_arch = "aarch64")
}

/// Physical path of the daemon binary under a store dir:
/// `<store>/bin/arpia-agent`.
pub fn agent_binary_path(store: &Path) -> PathBuf {
    store.join(StoreSubdir::Bin.as_str()).join(AGENT_BIN_NAME)
}

/// True when `<store>/bin/arpia-agent` exists and carries an executable
/// permission bit (the mode prepare installs is 0755).
pub fn agent_binary_installed(store: &Path) -> bool {
    let bin = agent_binary_path(store);
    if !bin.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(&bin).is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Materializes the daemon into `<store>/bin/arpia-agent` with mode 0755
/// and returns its physical path.
///
/// Idempotent and self-healing: an installed binary whose bytes already
/// match the embedded asset is kept as-is (only its mode is refreshed),
/// so repeated prepares neither rewrite nor disturb it; a missing or
/// different binary is replaced through a temporary file and an atomic
/// rename, which never corrupts a daemon that is still running from the
/// old inode.
///
/// # Errors
/// [`CoreError::Unsupported`] when the build has no asset (non-aarch64
/// targets) or [`CoreError::Io`] when the directory cannot be created,
/// the binary cannot be written, made executable or renamed.
pub fn ensure_agent_binary(store: &Path) -> CoreResult<PathBuf> {
    if !is_available() {
        return Err(CoreError::Unsupported(UNAVAILABLE));
    }
    #[cfg(target_arch = "aarch64")]
    {
        install_agent_binary(store)
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        // Unreachable: `is_available()` returned false above. Kept so the
        // function stays total on targets without the asset.
        Err(CoreError::Unsupported(UNAVAILABLE))
    }
}

/// The aarch64 write path of [`ensure_agent_binary`].
#[cfg(target_arch = "aarch64")]
fn install_agent_binary(store: &Path) -> CoreResult<PathBuf> {
    let bin = agent_binary_path(store);
    let dir = bin
        .parent()
        .ok_or_else(|| CoreError::Io("agent binary path has no parent".into()))?;
    std::fs::create_dir_all(dir)
        .map_err(|e| CoreError::Io(format!("cannot create {}: {e}", dir.display())))?;
    if installed_matches(&bin) {
        set_executable(&bin)?;
        return Ok(bin);
    }
    // Temporary sibling + atomic rename: a running daemon keeps the old
    // inode, and a failed rename never leaves a half-written binary in
    // place of a working one.
    let temporary = dir.join(format!(".{AGENT_BIN_NAME}.tmp"));
    let result = (|| -> CoreResult<()> {
        std::fs::write(&temporary, AGENT_BIN)
            .map_err(|e| CoreError::Io(format!("cannot write {}: {e}", temporary.display())))?;
        set_executable(&temporary)?;
        std::fs::rename(&temporary, &bin)
            .map_err(|e| CoreError::Io(format!("cannot install {}: {e}", bin.display())))
    })();
    if result.is_err() {
        // Best-effort cleanup; the original (if any) stays untouched.
        let _ = std::fs::remove_file(&temporary);
    }
    result?;
    Ok(bin)
}

/// True when the installed binary is byte-identical to the embedded one
/// (a length mismatch short-circuits the read comparison).
#[cfg(target_arch = "aarch64")]
fn installed_matches(bin: &Path) -> bool {
    std::fs::metadata(bin).is_ok_and(|meta| meta.len() == AGENT_BIN.len() as u64)
        && std::fs::read(bin).is_ok_and(|bytes| bytes == AGENT_BIN)
}

/// Sets mode 0755 on unix; a no-op elsewhere (the guest flow is unix).
fn set_executable(path: &Path) -> CoreResult<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| CoreError::Io(format!("cannot set mode on {}: {e}", path.display())))?;
    }
    Ok(())
}
