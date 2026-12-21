//! Logical guest paths ↔ physical Android paths (PLAN.md §11.1).
//!
//! The guest sees canonical logical paths (`/`, `/workspace`, `/opt/arpia`,
//! `/root`); the device stores them under a private work dir whose physical
//! subdirectory names predate this module (`ubuntu/`, `projects/`, `nsh/`,
//! `bin/`) and must not be renamed. This module maps between the two planes
//! as pure functions: no IO, no panics on bad input.
//!
//! Hard rule (PLAN.md §11.2): kernel virtual paths (`/proc`, `/sys`, `/dev`,
//! `/run` and their prefixes) are **never** resolved to physical paths here.
//! They are served by the guest daemon (`arpia-agent`) or hidden in the
//! explorer; resolving them natively would read Android's kernel, not the
//! guest's. [`ResolveError::VirtualPath`] expresses that refusal.

use std::fmt;
use std::path::{Path, PathBuf};

/// Logical root of the guest filesystem (`/` → physical rootfs dir).
pub const LOGICAL_ROOT: &str = "/";
/// Logical workspace mount (`/workspace` → physical projects dir).
pub const LOGICAL_WORKSPACE: &str = "/workspace";
/// Logical Arpía store mount (`/opt/arpia` → physical store dir).
pub const LOGICAL_STORE: &str = "/opt/arpia";
/// Logical home of the guest user (`/root`, inside the rootfs).
pub const GUEST_HOME_ROOT: &str = "/root";
/// Alternative logical home of the guest user (`/home/arpia`, inside the rootfs).
pub const GUEST_HOME_ARPIA: &str = "/home/arpia";

/// Kernel virtual path prefixes that must never resolve to physical paths.
pub const VIRTUAL_MOUNTS: [&str; 4] = ["/proc", "/sys", "/dev", "/run"];

/// Physical subdirectory names under the work dir (defaults match what the
/// engine already uses; they are data, not constants to rename).
pub const DEFAULT_ROOTFS_DIR: &str = "ubuntu";
pub const DEFAULT_PROJECTS_DIR: &str = "projects";
pub const DEFAULT_NSH_DIR: &str = "nsh";
pub const DEFAULT_BIN_DIR: &str = "bin";
/// New store directory (PLAN.md §11.4); added in parallel, nothing moves (D2).
pub const DEFAULT_STORE_DIR: &str = "store";

/// Why a logical path could not be resolved to a physical one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
    /// A kernel virtual path (`/proc`, `/sys`, `/dev`, `/run` or a prefix of
    /// one). Served by the guest daemon or hidden in the explorer; never
    /// resolved natively (PLAN.md §11.2).
    VirtualPath(String),
    /// The logical path is not absolute or is malformed.
    Invalid(String),
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::VirtualPath(path) => write!(f, "virtual path never resolves natively: {}", path),
            Self::Invalid(path) => write!(f, "invalid logical path: {}", path),
        }
    }
}

impl std::error::Error for ResolveError {}

/// The physical layout under the Android work dir, with the subdirectory
/// names as data (defaults match the existing on-device layout: `ubuntu/` is
/// the rootfs; `nsh/` and `bin/` stay where they are; `store/` is new).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkDirs {
    /// Private Android work dir (never exposed raw in the UI, PLAN.md §11.1).
    pub work_dir: PathBuf,
    /// Physical dir holding the guest rootfs (logical `/`).
    pub rootfs_dir: String,
    /// Physical dir holding projects (logical `/workspace`).
    pub projects_dir: String,
    /// Physical dir holding the host-side nsh data (not a guest mount).
    pub nsh_dir: String,
    /// Physical dir holding host binaries such as the uproot binary.
    pub bin_dir: String,
    /// Physical dir holding the Arpía store (logical `/opt/arpia`).
    pub store_dir: String,
}

impl WorkDirs {
    /// Builds the layout with the default (real, already deployed) names.
    pub fn new(work_dir: PathBuf) -> Self {
        Self {
            work_dir,
            rootfs_dir: DEFAULT_ROOTFS_DIR.to_owned(),
            projects_dir: DEFAULT_PROJECTS_DIR.to_owned(),
            nsh_dir: DEFAULT_NSH_DIR.to_owned(),
            bin_dir: DEFAULT_BIN_DIR.to_owned(),
            store_dir: DEFAULT_STORE_DIR.to_owned(),
        }
    }

    /// Physical dir of the guest rootfs.
    pub fn rootfs(&self) -> PathBuf {
        self.work_dir.join(&self.rootfs_dir)
    }

    /// Physical dir of the workspace (`projects/`).
    pub fn projects(&self) -> PathBuf {
        self.work_dir.join(&self.projects_dir)
    }

    /// Physical dir of the Arpía store (`store/`).
    pub fn store(&self) -> PathBuf {
        self.work_dir.join(&self.store_dir)
    }

    /// Maps a logical guest path to its physical path (PLAN.md §11.1).
    ///
    /// Mount points are matched by longest prefix: `/workspace` and
    /// `/opt/arpia` win over the `/` (rootfs) mapping. Everything else
    /// (including `/root`) resolves inside the rootfs. Virtual paths never
    /// resolve — see [`ResolveError::VirtualPath`].
    pub fn physical_for(&self, logical: &str) -> Result<PathBuf, ResolveError> {
        let path = normalize_logical(logical)?;
        if let Some(virtual_mount) = virtual_prefix(&path) {
            return Err(ResolveError::VirtualPath(virtual_mount.to_owned()));
        }
        let mounts = self.mounts();
        for (mount, base) in &mounts {
            if path == *mount {
                return Ok(base.clone());
            }
            let prefix = format!("{mount}/");
            if let Some(rest) = path.strip_prefix(&prefix) {
                return Ok(base.join(rest));
            }
        }
        // Unreachable: "/" matches every absolute path.
        Err(ResolveError::Invalid(logical.to_owned()))
    }

    /// Maps a physical path back to its logical guest path when it lies
    /// under a known mount of this work dir; `None` for anything outside
    /// (host-only dirs like `nsh/` or `bin/`, or paths not under the work
    /// dir at all).
    pub fn logical_for(&self, physical: &Path) -> Option<String> {
        let rest = physical.strip_prefix(&self.work_dir).ok()?;
        let mut segments = rest.components();
        let first = segments.next()?.as_os_str().to_str()?;
        let tail = tail_logical(segments)?;
        if first == self.rootfs_dir {
            // Virtual subtrees inside the rootfs still report their logical
            // path; the explorer must hide or delegate them (PLAN.md §11.5).
            Some(joined(tail))
        } else if first == self.projects_dir {
            Some(join_under(LOGICAL_WORKSPACE, tail))
        } else if first == self.store_dir {
            Some(join_under(LOGICAL_STORE, tail))
        } else {
            None
        }
    }

    /// Mount points ordered by longest prefix first, so `/workspace` and
    /// `/opt/arpia` win over `/`.
    fn mounts(&self) -> Vec<(&'static str, PathBuf)> {
        vec![
            (LOGICAL_WORKSPACE, self.projects()),
            (LOGICAL_STORE, self.store()),
            (LOGICAL_ROOT, self.rootfs()),
        ]
    }
}

/// Collects the remaining segments of a physical path as owned `String`s,
/// or `None` if any segment is not valid UTF-8.
fn tail_logical<'a>(
    segments: impl Iterator<Item = std::path::Component<'a>>,
) -> Option<Vec<String>> {
    segments
        .map(|component| component.as_os_str().to_str().map(str::to_owned))
        .collect()
}

/// Joins a logical mount with its segments into an absolute path string.
fn join_under(mount: &str, tail: Vec<String>) -> String {
    if tail.is_empty() {
        mount.to_owned()
    } else {
        format!("{mount}/{}", tail.join("/"))
    }
}

/// Joins segments into an absolute path string (`"/"` when empty).
fn joined(tail: Vec<String>) -> String {
    join_under(LOGICAL_ROOT, tail)
}

/// Normalizes a logical guest path without IO: must be absolute, collapses
/// `.` and `..` segments (a `..` above `/` stays at `/`), drops duplicate
/// separators. Never panics.
pub fn normalize_logical(input: &str) -> Result<String, ResolveError> {
    let mut out: Vec<&str> = Vec::new();
    for segment in input.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            segment => out.push(segment),
        }
    }
    if !input.starts_with('/') {
        return Err(ResolveError::Invalid(input.to_owned()));
    }
    if out.is_empty() {
        return Ok(LOGICAL_ROOT.to_owned());
    }
    Ok(format!("/{}", out.join("/")))
}

/// Returns the virtual mount that `normalized` is or lives under, if any.
/// `normalized` must already be normalized (absolute, no `.`/`..`).
fn virtual_prefix(normalized: &str) -> Option<&'static str> {
    VIRTUAL_MOUNTS.into_iter().find(|mount| {
        normalized == *mount || normalized.strip_prefix(&format!("{mount}/")).is_some()
    })
}
