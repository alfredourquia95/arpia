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

/// What a terminal session was asked to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PtyRequest {
    /// Program to run (a shell, normally).
    pub program: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// Initial window size, in cells.
    pub cols: u16,
    pub rows: u16,
    /// Working directory, if any.
    pub cwd: Option<PathBuf>,
}

/// A live terminal session over a PTY. One per spawned program; every
/// method is callable from any thread.
pub trait PtySession: Send {
    /// Sends user input (or an answer to the program's queries) to the
    /// program.
    fn write_input(&self, data: &[u8]);
    /// Tells the program its window size changed, in cells.
    fn resize(&self, cols: u16, rows: u16);
    /// Whether the program is still running.
    fn is_alive(&self) -> bool;
    /// Terminates the program. Idempotent.
    fn kill(&self);
}

/// Spawns terminal sessions. Adapters: the host PTY (`NativePtyPort`,
/// desktops; on Android it runs guest programs through uProot over a
/// manually opened Unix98 PTY) and fakes (the contract reference). Output
/// bytes reach `on_output` from a background thread until the program exits.
pub trait PtyPort: Send + Sync {
    fn spawn(
        &self,
        request: &PtyRequest,
        on_output: std::sync::Arc<dyn Fn(Vec<u8>) + Send + Sync>,
    ) -> CoreResult<Box<dyn PtySession>>;
}
