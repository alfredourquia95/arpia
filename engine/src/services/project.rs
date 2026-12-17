//! Project lifecycle: turns a scaffold request into a [`DomainEvent`].

use std::sync::Arc;

use arpia_core::error::{CoreError, CoreResult};
use arpia_core::events::DomainEvent;
use arpia_core::model::{ProjectSummary, ProjectTemplate};
use arpia_core::ports::{ProjectScaffoldPort, ScaffoldRequest};

/// Creates projects through a [`ProjectScaffoldPort`] and reports the
/// outcome as a domain event the bridge projects onto signals.
pub struct ProjectService {
    scaffold: Arc<dyn ProjectScaffoldPort>,
}

impl ProjectService {
    pub fn new(scaffold: Arc<dyn ProjectScaffoldPort>) -> Self {
        Self { scaffold }
    }

    /// Validates the request, scaffolds, and returns the resulting event.
    pub async fn create_project(
        &self,
        name: &str,
        template: ProjectTemplate,
        dest: &std::path::Path,
    ) -> CoreResult<DomainEvent> {
        let name = name.trim();
        if name.is_empty() {
            return Err(CoreError::InvalidRequest("project name is empty".into()));
        }
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return Err(CoreError::InvalidRequest(format!(
                "project name {:?} contains invalid characters",
                name
            )));
        }
        if !dest.is_dir() {
            return Err(CoreError::InvalidRequest(format!(
                "destination {:?} does not exist",
                dest
            )));
        }
        let report = self
            .scaffold
            .scaffold(ScaffoldRequest {
                name: name.to_owned(),
                template,
                dest: dest.to_path_buf(),
            })
            .await?;
        Ok(DomainEvent::ProjectCreated {
            project: ProjectSummary {
                name: name.to_owned(),
                template,
                path: report.project.path,
            },
        })
    }
}
