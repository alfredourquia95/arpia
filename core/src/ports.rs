//! The ports: what the domain needs from the outside world.
//!
//! `arpia-engine` implements these traits over uProot, the host and fakes;
//! tests implement them with stubs. Async ports use `async_trait` so they
//! stay object-safe (`Arc<dyn Port>`).

use std::path::{Path, PathBuf};

use async_trait::async_trait;

use crate::error::CoreResult;
use crate::model::{ProjectSummary, ProjectTemplate};

/// What a process execution returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecOutput {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Runs a program. Fase 0 adapters: the host (`ProcessExecPort`) and test
/// stubs; the uProot adapter (embedded binary, `exec_blocking`) lands in
/// Fase 2 (qrush-ide `qrush-infra-container` is the reference).
#[async_trait]
pub trait ExecPort: Send + Sync {
    async fn exec(
        &self,
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
    ) -> CoreResult<ExecOutput>;
}

/// What a scaffold was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaffoldRequest {
    pub name: String,
    pub template: ProjectTemplate,
    /// Directory the project is created inside (must exist).
    pub dest: PathBuf,
}

/// What a scaffold produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaffoldReport {
    pub project: ProjectSummary,
    /// Files the scaffold guarantees exist (contract suites assert them).
    pub files: Vec<PathBuf>,
}

/// Creates a project from a template. Fase 0 real adapter: `UprootScaffoldPort`
/// (invokes `nsh init` through an [`ExecPort`]); `FakeScaffoldPort` in the
/// engine is the contract reference.
#[async_trait]
pub trait ProjectScaffoldPort: Send + Sync {
    async fn scaffold(&self, request: ScaffoldRequest) -> CoreResult<ScaffoldReport>;
}
