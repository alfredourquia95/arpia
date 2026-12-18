//! The ProjectScaffoldPort contract suite (PLAN.md §5): one generic
//! function asserts the observable behavior; every adapter — fake and real
//! — must pass it. Here the fake (reference) and `UprootScaffoldPort` over
//! a stub exec that mimics `nsh init`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use arpia_core::error::CoreError;
use arpia_core::model::{ProjectSummary, ProjectTemplate};
use arpia_core::ports::{ExecOutput, ExecPort, ProjectScaffoldPort, ScaffoldRequest};
use arpia_engine::infra::fake::FakeScaffoldPort;
use arpia_engine::infra::layout;
use arpia_engine::infra::uproot::UprootScaffoldPort;

/// What the contract guarantees for any adapter.
async fn scaffold_contract(port: &dyn ProjectScaffoldPort, dest: &Path) {
    for template in [
        ProjectTemplate::Rust,
        ProjectTemplate::Tsx,
        ProjectTemplate::Mixed,
    ] {
        let name = format!("mi-app-{}", template.as_str());
        let report = port
            .scaffold(ScaffoldRequest {
                name: name.clone(),
                template,
                dest: dest.to_path_buf(),
            })
            .await
            .expect("scaffold succeeds");

        // Reported identity is what was asked.
        assert_eq!(report.project.name, name);
        assert_eq!(report.project.template, template);
        assert_eq!(report.project.path, dest.join(&name));

        // Every guaranteed file exists on disk, at the reported paths.
        let expected = layout::guaranteed_paths(&report.project.path, template);
        assert_eq!(report.files, expected);
        for file in &expected {
            assert!(file.is_file(), "{} should exist", file.display());
        }
    }
}

#[tokio::test]
async fn fake_scaffold_passes_the_contract() {
    let dest = tempfile::tempdir().unwrap();
    scaffold_contract(&FakeScaffoldPort::new(), dest.path()).await;
}

/// A stub `ExecPort` that mimics `uproot … -- sh -c "nsh init …"`: records
/// the argv and cwd, creates the guaranteed files, exits 0. With
/// `fail = true` it exits 1 like a broken `nsh init`.
type ExecCall = (String, Vec<String>, Option<PathBuf>);

struct StubExec {
    calls: Mutex<Vec<ExecCall>>,
    fail: bool,
}

#[async_trait]
impl ExecPort for StubExec {
    async fn exec(
        &self,
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
    ) -> Result<ExecOutput, CoreError> {
        self.calls.lock().unwrap().push((
            program.to_owned(),
            args.to_owned(),
            cwd.map(|p| p.to_path_buf()),
        ));
        if self.fail {
            return Ok(ExecOutput {
                code: Some(1),
                stdout: String::new(),
                stderr: "stub: nsh init failed".to_owned(),
            });
        }
        // `nsh init <name> --template <slug>`: DIR is the bare project name.
        // The device-proven contract (tablet P1-U.4, 2026-12-17): uProot does
        // NOT map the host cwd into the guest (the child starts at `/`), so
        // the port passes the dest as `cwd` and the adapter turns it into
        // `--workdir=<dest>`; a relative DIR then lands inside the dest.
        // (An absolute DIR was tried on device and fails with a bare io
        // ENOENT — see PLAN.md §10.)
        let template = ProjectTemplate::parse(&args[3]).expect("stub gets a known template");
        let dir = cwd.expect("stub runs inside the dest").join(&args[1]);
        for file in layout::guaranteed_paths(&dir, template) {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, b"").unwrap();
        }
        Ok(ExecOutput {
            code: Some(0),
            stdout: String::new(),
            stderr: String::new(),
        })
    }
}

#[tokio::test]
async fn uproot_scaffold_passes_the_contract() {
    let dest = tempfile::tempdir().unwrap();
    let stub = Arc::new(StubExec {
        calls: Mutex::new(Vec::new()),
        fail: false,
    });
    scaffold_contract(&UprootScaffoldPort::new(stub.clone()), dest.path()).await;

    // It really invoked `nsh init` inside the dest.
    let calls = stub.calls.lock().unwrap();
    assert!(!calls.is_empty());
    for (program, args, cwd) in calls.iter() {
        assert_eq!(program, "nsh");
        assert_eq!(args[0], "init");
        assert_eq!(args[2], "--template");
        // The device-proven shape (tablet P1-U.4, 2026-12-17): bare name +
        // dest as cwd — the adapter maps cwd to uProot's `--workdir`, and an
        // absolute DIR fails on device with a bare io ENOENT.
        assert_eq!(cwd.as_deref(), Some(dest.path()));
        let dir = Path::new(&args[1]);
        assert!(
            !dir.is_absolute(),
            "DIR must be the bare name, got {:?}",
            args[1]
        );
        assert_eq!(dir.parent(), Some(Path::new("")));
    }
}

#[tokio::test]
async fn uproot_scaffold_propagates_process_failure() {
    let dest = tempfile::tempdir().unwrap();
    let stub = Arc::new(StubExec {
        calls: Mutex::new(Vec::new()),
        fail: true,
    });
    let error = UprootScaffoldPort::new(stub)
        .scaffold(ScaffoldRequest {
            name: "roto".to_owned(),
            template: ProjectTemplate::Rust,
            dest: dest.path().to_path_buf(),
        })
        .await
        .expect_err("failing exec must surface");
    assert!(
        matches!(error, CoreError::ProcessFailed { code: Some(1), .. }),
        "got {:?}",
        error
    );
}

#[tokio::test]
async fn fake_records_calls_and_can_fail() {
    let dest = tempfile::tempdir().unwrap();
    let fake = FakeScaffoldPort::new();
    fake.fail_next("disk on fire");
    let error = fake
        .scaffold(ScaffoldRequest {
            name: "x".to_owned(),
            template: ProjectTemplate::Rust,
            dest: dest.path().to_path_buf(),
        })
        .await
        .expect_err("fail_next must fire once");
    assert!(matches!(error, CoreError::Io(_)));
    assert!(fake.calls().is_empty(), "failed calls are not recorded");
}

// ProjectSummary is part of the reported contract; pin its shape.
#[allow(dead_code)]
fn _summary_shape(summary: &ProjectSummary) -> String {
    format!(
        "{}:{}:{}",
        summary.name,
        summary.template.as_str(),
        summary.path.display()
    )
}
