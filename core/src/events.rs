//! The domain's event vocabulary. Commands go in through the ports;
//! [`DomainEvent`]s come out and the NSH bridge projects them onto signals
//! (PLAN.md §2). The enum is versioned and strictly additive: new variants
//! may appear, existing ones only widen (never rename or remove a field);
//! snapshots in `tests/events.rs` make an accidental change fail CI.

use std::path::PathBuf;

use crate::model::ProjectSummary;

/// Bumped only on a breaking change to the event shape; additive variants
/// keep it. Adapters and the bridge branch on it in later fases.
pub const EVENT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq)]
pub enum DomainEvent {
    /// The workspace root was opened; the UI loads its tree from there.
    WorkspaceOpened { root: PathBuf },
    /// A project directory now exists at `project.path`.
    ProjectCreated { project: ProjectSummary },
    /// A recoverable failure worth showing; `code` is stable for branching.
    Error { code: String, message: String },
}

impl DomainEvent {
    /// Stable machine name of the variant, for logs and `events tail`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::WorkspaceOpened { .. } => "WorkspaceOpened",
            Self::ProjectCreated { .. } => "ProjectCreated",
            Self::Error { .. } => "Error",
        }
    }
}
