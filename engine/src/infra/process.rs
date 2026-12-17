//! Host process adapter: runs real programs with `tokio::process`. Fase 0
//! uses it for `arpia-dev` on the dev machine; the uProot adapter (Fase 2)
//! will run the same commands inside the container.

use std::path::Path;

use async_trait::async_trait;
use tokio::process::Command;

use arpia_core::error::CoreResult;
use arpia_core::ports::{ExecOutput, ExecPort};

#[derive(Default)]
pub struct ProcessExecPort;

impl ProcessExecPort {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl ExecPort for ProcessExecPort {
    async fn exec(
        &self,
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
    ) -> CoreResult<ExecOutput> {
        let mut command = Command::new(program);
        command.args(args);
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        let output = command.output().await.map_err(|e| {
            // A spawn failure (binary missing) reads as ProcessFailed too:
            // callers branch on the code, not the origin.
            arpia_core::error::CoreError::ProcessFailed {
                code: None,
                stderr: e.to_string(),
            }
        })?;
        Ok(ExecOutput {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}
