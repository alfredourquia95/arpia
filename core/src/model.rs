//! The domain's models: plain data every layer may read.

use std::path::PathBuf;

/// A project template accepted by `nsh init --template`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectTemplate {
    Rust,
    Tsx,
    Mixed,
}

impl ProjectTemplate {
    /// The CLI spelling (`nsh init --template <slug>`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Tsx => "ts",
            Self::Mixed => "mixed",
        }
    }

    /// Parses the CLI spelling; case-insensitive.
    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "rust" => Some(Self::Rust),
            "ts" | "tsx" => Some(Self::Tsx),
            "mixed" => Some(Self::Mixed),
            _ => None,
        }
    }
}

/// What a scaffold produced: enough identity for events and the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSummary {
    pub name: String,
    pub template: ProjectTemplate,
    /// Absolute path of the created project directory.
    pub path: PathBuf,
}
