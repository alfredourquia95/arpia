//! The files a scaffold guarantees. Shared by the fake adapter, the uProot
//! adapter (which verifies them after `nsh init`) and the contract suites.

use std::path::{Path, PathBuf};

use arpia_core::model::ProjectTemplate;

/// Relative paths every scaffold of `template` must produce.
pub fn guaranteed_files(template: ProjectTemplate) -> &'static [&'static str] {
    match template {
        ProjectTemplate::Rust => &["nsh.json", "Cargo.toml", "src/lib.rs"],
        ProjectTemplate::Tsx => &["nsh.json", "App.tsx"],
        ProjectTemplate::Mixed => &["nsh.json", "Cargo.toml", "App.tsx"],
    }
}

/// Absolute paths of [`guaranteed_files`] inside `project_dir`.
pub fn guaranteed_paths(project_dir: &Path, template: ProjectTemplate) -> Vec<PathBuf> {
    guaranteed_files(template)
        .iter()
        .map(|rel| project_dir.join(rel))
        .collect()
}
