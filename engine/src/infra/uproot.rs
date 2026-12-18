//! Scaffolding through `nsh init` inside the Linux container (Fase 0 of the
//! master doc: `UprootScaffoldPort que invoca nsh init en uProot`).
//!
//! The port itself only composes the command over any [`ExecPort`], so the
//! contract suites run it against a stub. Fase 2 swaps in the real uProot
//! exec adapter (embedded `uproot-aarch64` binary + Ubuntu Base rootfs,
//! pattern copied from qrush-ide `qrush-infra-container`).

use std::sync::Arc;

use async_trait::async_trait;

use arpia_core::error::{CoreError, CoreResult};
use arpia_core::model::ProjectSummary;
use arpia_core::ports::{ExecPort, ProjectScaffoldPort, ScaffoldReport, ScaffoldRequest};

/// Scaffolds projects by running `nsh init <name> --template <slug>` in
/// `request.dest` through an [`ExecPort`], then verifies the guaranteed
/// files landed on disk.
pub struct UprootScaffoldPort {
    exec: Arc<dyn ExecPort>,
    /// How the guest refers to the `nsh` CLI. The default suits the contract
    /// suites (PATH-resolved `nsh`); the real uProot wiring passes the
    /// absolute path of the toolchain it downloaded into the guest
    /// (`infra::toolchain`), where PATH resolution is not guaranteed.
    program: String,
}

impl UprootScaffoldPort {
    pub fn new(exec: Arc<dyn ExecPort>) -> Self {
        Self {
            exec,
            program: "nsh".to_owned(),
        }
    }

    /// Builder: absolute (or PATH-resolvable) path of the `nsh` binary the
    /// [`ExecPort`] can see. Defaults to `"nsh"`.
    pub fn with_program(mut self, program: impl Into<String>) -> Self {
        self.program = program.into();
        self
    }

    /// The argv `nsh init` receives (public for the contract suites). DIR is
    /// the **bare project name**; the dest goes as the exec `cwd`, which the
    /// uProot adapter turns into `--workdir=<dest>` (uProot does not inherit
    /// the host cwd — the guest child starts at `/`). Device-proven shape
    /// (tablet P1-U.4, 2026-12-17): a relative name + workdir scaffolds into
    /// the dest; an absolute DIR failed on device with a bare io ENOENT.
    pub fn init_args(name: &str, template: arpia_core::model::ProjectTemplate) -> Vec<String> {
        vec![
            "init".to_owned(),
            name.to_owned(),
            "--template".to_owned(),
            template.as_str().to_owned(),
        ]
    }
}

#[async_trait]
impl ProjectScaffoldPort for UprootScaffoldPort {
    async fn scaffold(&self, request: ScaffoldRequest) -> CoreResult<ScaffoldReport> {
        let project_dir = request.dest.join(&request.name);
        let output = self
            .exec
            .exec(
                &self.program,
                &Self::init_args(&request.name, request.template),
                Some(&request.dest),
            )
            .await?;
        if output.code != Some(0) {
            return Err(CoreError::ProcessFailed {
                code: output.code,
                stderr: output.stderr,
            });
        }
        let files = crate::infra::layout::guaranteed_paths(&project_dir, request.template);
        for file in &files {
            if !file.is_file() {
                return Err(CoreError::Io(format!(
                    "nsh init reported success but {} is missing",
                    file.display()
                )));
            }
        }
        Ok(ScaffoldReport {
            project: ProjectSummary {
                name: request.name,
                template: request.template,
                path: project_dir,
            },
            files,
        })
    }
}
