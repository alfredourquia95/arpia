//! Arpía Store: manifest, compatibility key, layout and cache cleanup model
//! (PLAN.md §11.4).
//!
//! The store lives at the logical `/opt/arpia` (physical `store/` under the
//! work dir, outside the rootfs) and shares one toolchain + package caches
//! across every project of a given guest. Its `manifest.json` is the wire
//! contract with the `arpia-agent` guest daemon (PLAN.md §11.3 hello), so it
//! is versioned (`schema`) and parsed strictly but forward-compatibly.
//!
//! Pure module: parsing and validation only, no IO. The engine reads and
//! writes the manifest file; core only defines its shape.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};

/// Current wire schema of `store/manifest.json`.
pub const MANIFEST_SCHEMA: u32 = 1;

/// The logical path of the store inside the guest.
pub const STORE_MOUNT: &str = "/opt/arpia";

/// Why a store manifest (or part of it) was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    /// The JSON could not be parsed or a field had the wrong shape.
    Malformed(String),
    /// The `schema` version is not the one this build understands.
    UnsupportedSchema { found: u32, expected: u32 },
    /// A specific field failed validation, with the reason.
    InvalidField { field: String, reason: String },
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(msg) => write!(f, "malformed store manifest: {msg}"),
            Self::UnsupportedSchema { found, expected } => {
                write!(
                    f,
                    "unsupported store manifest schema: found {found}, expected {expected}"
                )
            }
            Self::InvalidField { field, reason } => {
                write!(f, "invalid store manifest field {field}: {reason}")
            }
        }
    }
}

impl std::error::Error for ManifestError {}

impl From<ManifestError> for CoreError {
    fn from(err: ManifestError) -> Self {
        CoreError::InvalidRequest(err.to_string())
    }
}

/// The store partition key: `distro-codename-arch` (e.g. `ubuntu-noble-arm64`).
///
/// The store is partitioned per key (PLAN.md §11.1): swapping the guest
/// rootfs for a different distro, codename or architecture must not reuse a
/// stale toolchain. The key is validated on construction (parse-don't-
/// validate): if you hold a `CompatibilityKey`, it is well-formed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CompatibilityKey(String);

impl CompatibilityKey {
    /// Parses and validates `distro-codename-arch`.
    ///
    /// Each part is non-empty and made of lowercase alphanumerics plus `+`
    /// or `.`; exactly three dash-separated parts. No regex, no panics.
    pub fn parse(value: &str) -> CoreResult<Self> {
        let parts: Vec<&str> = value.split('-').collect();
        if parts.len() != 3 {
            return Err(CoreError::InvalidRequest(format!(
                "compatibility key must be distro-codename-arch (e.g. ubuntu-noble-arm64), got '{value}'"
            )));
        }
        for part in parts {
            if part.is_empty()
                || !part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'+' || b == b'.')
            {
                return Err(CoreError::InvalidRequest(format!(
                    "compatibility key part '{part}' is invalid in '{value}': expected lowercase alphanumerics, '+' or '.'"
                )));
            }
        }
        Ok(Self(value.to_owned()))
    }

    /// The key as a wire string.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The distro part (`ubuntu`).
    pub fn distro(&self) -> &str {
        self.0.split('-').next().unwrap_or("")
    }

    /// The codename part (`noble`).
    pub fn codename(&self) -> &str {
        self.0.split('-').nth(1).unwrap_or("")
    }

    /// The architecture part (`arm64`).
    pub fn arch(&self) -> &str {
        self.0.split('-').nth(2).unwrap_or("")
    }
}

impl std::fmt::Display for CompatibilityKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::str::FromStr for CompatibilityKey {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for CompatibilityKey {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for CompatibilityKey {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse(&value).map_err(serde::de::Error::custom)
    }
}

/// The `toolchains` section of the manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct Toolchains {
    /// The Rust toolchain shared by every project of this store.
    pub rust: RustToolchain,
}

/// The Rust toolchain entry: which channel, and where its sysroot lives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct RustToolchain {
    /// rustup channel (`stable`, `nightly`, `1.85.0`, ...). Non-empty.
    pub channel: String,
    /// Absolute path of the toolchain sysroot inside the store.
    pub path: String,
}

/// The `paths` section of the manifest: absolute guest paths under the store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct StorePaths {
    /// `CARGO_HOME` (guest-absolute, under `/opt/arpia`).
    pub cargo_home: String,
    /// `RUSTUP_HOME` (guest-absolute, under `/opt/arpia`).
    pub rustup_home: String,
    /// Shim directory, first on `PATH` (guest-absolute).
    pub bin: String,
}

/// `store/manifest.json`: the store's identity and layout, versioned for
/// forward compatibility (`schema` must equal [`MANIFEST_SCHEMA`]; unknown
/// fields are rejected so a typo never passes silently, but the schema number
/// gates future shapes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct StoreManifest {
    /// Wire schema version; must be [`MANIFEST_SCHEMA`].
    pub schema: u32,
    /// Store partition key (`distro-codename-arch`).
    pub compatibility_key: CompatibilityKey,
    /// Shared toolchains.
    pub toolchains: Toolchains,
    /// Guest-absolute store paths.
    pub paths: StorePaths,
}

impl StoreManifest {
    /// Parses and validates a manifest from a UTF-8 `&str`.
    pub fn parse(text: &str) -> Result<Self, ManifestError> {
        let manifest: Self =
            serde_json::from_str(text).map_err(|e| ManifestError::Malformed(e.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Parses and validates a manifest from raw bytes (same as
    /// [`StoreManifest::parse`], without assuming UTF-8 up front).
    pub fn parse_bytes(bytes: &[u8]) -> Result<Self, ManifestError> {
        let text =
            std::str::from_utf8(bytes).map_err(|e| ManifestError::Malformed(e.to_string()))?;
        Self::parse(text)
    }

    /// Validates an already-deserialized manifest: schema version, absolute
    /// paths and non-empty channel. (The compatibility key validates itself
    /// during deserialization.)
    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.schema != MANIFEST_SCHEMA {
            return Err(ManifestError::UnsupportedSchema {
                found: self.schema,
                expected: MANIFEST_SCHEMA,
            });
        }
        if self.compatibility_key.as_str().is_empty() {
            return Err(ManifestError::InvalidField {
                field: "compatibility_key".to_owned(),
                reason: "must not be empty".to_owned(),
            });
        }
        if self.toolchains.rust.channel.is_empty() {
            return Err(ManifestError::InvalidField {
                field: "toolchains.rust.channel".to_owned(),
                reason: "must not be empty".to_owned(),
            });
        }
        for (field, value) in self.path_fields() {
            if !Path::new(value).is_absolute() {
                return Err(ManifestError::InvalidField {
                    field: field.to_owned(),
                    reason: format!("must be an absolute path, got '{value}'"),
                });
            }
        }
        Ok(())
    }

    /// The manifest's path fields as `(name, value)` pairs, for validation
    /// and for the profile script generator.
    pub fn path_fields(&self) -> [(&'static str, &str); 3] {
        [
            ("paths.cargo_home", &self.paths.cargo_home),
            ("paths.rustup_home", &self.paths.rustup_home),
            ("paths.bin", &self.paths.bin),
        ]
    }

    /// Generates the guest profile `/etc/profile.d/arpia.sh` (PLAN.md §11.4)
    /// from this manifest: nothing hardcoded, every export derives from the
    /// manifest's own paths. The Flujo Preparar writes the result into the
    /// rootfs after each update.
    pub fn profile_script(&self) -> String {
        let store_bin = &self.paths.bin;
        let cargo_bin = format!("{}/bin", self.paths.cargo_home);
        let store_root = self.store_root_display();
        let cache = StoreSubdir::Cache.as_str();
        let npm_cache = format!("{store_root}/{}/{cache}", StoreSubdir::Npm.as_str());
        let pip_cache = format!("{store_root}/{}/{cache}", StoreSubdir::Pip.as_str());
        format!(
            "# Generated by Arpía from store/manifest.json — do not edit by hand.\n\
             export CARGO_HOME=\"{cargo_home}\"\n\
             export RUSTUP_HOME=\"{rustup_home}\"\n\
             export PATH=\"{store_bin}:{cargo_bin}:$PATH\"\n\
             export NPM_CONFIG_CACHE=\"{npm_cache}\"\n\
             export PIP_CACHE_DIR=\"{pip_cache}\"\n",
            cargo_home = self.paths.cargo_home,
            rustup_home = self.paths.rustup_home,
        )
    }

    /// The store root: the common parent of `bin`, `cargo_home` and
    /// `rustup_home` as written in the manifest (guest-absolute display).
    fn store_root_display(&self) -> String {
        let mut common: Option<PathBuf> = None;
        for (_, value) in self.path_fields() {
            let path = Path::new(value);
            common = Some(match common {
                Some(acc) => longest_common_ancestor(&acc, path),
                None => path.to_path_buf(),
            });
        }
        common
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| STORE_MOUNT.to_owned())
    }
}

/// Longest common ancestor of two paths, component-wise (pure string logic).
fn longest_common_ancestor(a: &Path, b: &Path) -> PathBuf {
    let mut iter_a = a.components().peekable();
    let mut iter_b = b.components().peekable();
    let mut out = PathBuf::new();
    while let (Some(x), Some(y)) = (iter_a.next(), iter_b.next()) {
        if x == y {
            out.push(x.as_os_str());
        } else {
            break;
        }
    }
    out
}

/// A subdirectory of the store, by its wire name (PLAN.md §11.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StoreSubdir {
    /// `cargo/` — CARGO_HOME (registry, git checkouts, cargo's own bin).
    Cargo,
    /// `rustup/` — RUSTUP_HOME (toolchains, proxies).
    Rustup,
    /// `apt/` — shared .deb archive cache and lists.
    Apt,
    /// `npm/` — npm cache and global installs.
    Npm,
    /// `pip/` — pip cache.
    Pip,
    /// `bin/` — shims, first on PATH (incl. `arpia-agent`).
    Bin,
    /// `cache/` — generic shared cache.
    Cache,
}

impl StoreSubdir {
    /// Every store subdirectory, in layout order.
    pub const ALL: [Self; 7] = [
        Self::Cargo,
        Self::Rustup,
        Self::Apt,
        Self::Npm,
        Self::Pip,
        Self::Bin,
        Self::Cache,
    ];

    /// The wire name of the subdirectory (its physical leaf under the store).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cargo => "cargo",
            Self::Rustup => "rustup",
            Self::Apt => "apt",
            Self::Npm => "npm",
            Self::Pip => "pip",
            Self::Bin => "bin",
            Self::Cache => "cache",
        }
    }

    /// Resolves this subdirectory under a store base path (pure; the base is
    /// typically the physical `store/` dir on Android or `/opt/arpia` in the
    /// guest).
    pub fn path(self, store_base: &Path) -> PathBuf {
        store_base.join(self.as_str())
    }
}

/// A cleanup category for the store (PLAN.md §11.6: limpieza por categorías
/// desde UI). Hard rule: never delete toolchains or anything under
/// `rustup/` that an in-use session may hold — cleanup only ever touches
/// *regenerable caches*.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CacheCategory {
    /// Cargo registry/git cache and build-artifact caches under CARGO_HOME
    /// (`registry/`, `git/`). Deleting costs one re-download + rebuild.
    CargoCache,
    /// The shared .deb archive under `apt/archives` (dpkg *state* stays in
    /// the rootfs and is never touched). Deleting costs re-downloads.
    AptArchives,
    /// npm download cache (`npm/`). Deleting costs re-downloads.
    NpmCache,
    /// pip download/build cache (`pip/`). Deleting costs re-downloads.
    PipCache,
    /// Anything under the generic `cache/` dir. Safe to delete; it exists
    /// only for regenerable shared artifacts.
    SharedCache,
}

impl CacheCategory {
    /// Every cleanup category.
    pub const ALL: [Self; 5] = [
        Self::CargoCache,
        Self::AptArchives,
        Self::NpmCache,
        Self::PipCache,
        Self::SharedCache,
    ];

    /// The store subdirectories this category cleans (pure names; the engine
    /// decides what actually exists and deletes).
    pub fn subdirs(self) -> &'static [&'static str] {
        match self {
            Self::CargoCache => &["cargo"],
            Self::AptArchives => &["apt"],
            Self::NpmCache => &["npm"],
            Self::PipCache => &["pip"],
            Self::SharedCache => &["cache"],
        }
    }
}
