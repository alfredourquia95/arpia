//! In-memory fakes: the contract reference every real adapter is measured
//! against (PLAN.md §5). They perform the same observable effects — create
//! the guaranteed files — without a container.

use std::sync::Mutex;

use arpia_core::error::{CoreError, CoreResult};
use arpia_core::model::ProjectSummary;
use arpia_core::ports::{ProjectScaffoldPort, ScaffoldReport, ScaffoldRequest};

/// A scaffold that creates the guaranteed files directly. Records every
/// request so tests can assert on the calls.
#[derive(Default)]
pub struct FakeScaffoldPort {
    calls: Mutex<Vec<ScaffoldRequest>>,
    /// When set, the next call fails with this message instead of creating.
    fail_next: Mutex<Option<String>>,
}

impl FakeScaffoldPort {
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes the next `scaffold` call fail.
    pub fn fail_next(&self, message: impl Into<String>) {
        *self.fail_next.lock().expect("fake mutex") = Some(message.into());
    }

    /// Requests recorded so far.
    pub fn calls(&self) -> Vec<ScaffoldRequest> {
        self.calls.lock().expect("fake mutex").clone()
    }
}

#[async_trait::async_trait]
impl ProjectScaffoldPort for FakeScaffoldPort {
    async fn scaffold(&self, request: ScaffoldRequest) -> CoreResult<ScaffoldReport> {
        if let Some(message) = self.fail_next.lock().expect("fake mutex").take() {
            return Err(CoreError::Io(message));
        }
        let project_dir = request.dest.join(&request.name);
        std::fs::create_dir_all(project_dir.join("src"))
            .map_err(|e| CoreError::Io(e.to_string()))?;
        let files = crate::infra::layout::guaranteed_paths(&project_dir, request.template);
        for file in &files {
            std::fs::write(file, b"")
                .map_err(|e| CoreError::Io(format!("{}: {}", file.display(), e)))?;
        }
        self.calls.lock().expect("fake mutex").push(request.clone());
        Ok(ScaffoldReport {
            project: ProjectSummary {
                name: request.name.clone(),
                template: request.template,
                path: project_dir,
            },
            files: files.clone(),
        })
    }
}
