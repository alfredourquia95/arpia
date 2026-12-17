//! ProjectService: validation before scaffolding, event out.

use std::sync::Arc;

use arpia_core::error::CoreError;
use arpia_core::events::DomainEvent;
use arpia_core::model::{ProjectSummary, ProjectTemplate};
use arpia_engine::infra::fake::FakeScaffoldPort;
use arpia_engine::services::project::ProjectService;

fn service() -> (ProjectService, Arc<FakeScaffoldPort>) {
    let fake = Arc::new(FakeScaffoldPort::new());
    (ProjectService::new(fake.clone()), fake)
}

#[tokio::test]
async fn create_project_returns_project_created() {
    let dest = tempfile::tempdir().unwrap();
    let (service, fake) = service();
    let event = service
        .create_project("mi-app", ProjectTemplate::Rust, dest.path())
        .await
        .expect("valid request");
    match &event {
        DomainEvent::ProjectCreated { project } => {
            assert_eq!(project.name, "mi-app");
            assert_eq!(project.template, ProjectTemplate::Rust);
            assert_eq!(project.path, dest.path().join("mi-app"));
            assert!(project.path.join("Cargo.toml").is_file());
        }
        other => panic!("expected ProjectCreated, got {:?}", other.kind()),
    }
    assert_eq!(fake.calls().len(), 1);
}

#[tokio::test]
async fn rejects_empty_and_invalid_names() {
    let dest = tempfile::tempdir().unwrap();
    let (service, fake) = service();
    for name in ["", "   ", "mal nombre", "malo;n"] {
        let error = service
            .create_project(name, ProjectTemplate::Rust, dest.path())
            .await
            .expect_err("invalid name must be rejected");
        assert!(
            matches!(error, CoreError::InvalidRequest(_)),
            "got {:?}",
            error
        );
    }
    assert!(fake.calls().is_empty(), "invalid requests never scaffold");
}

#[tokio::test]
async fn rejects_missing_destination() {
    let (service, _) = service();
    let error = service
        .create_project(
            "mi-app",
            ProjectTemplate::Rust,
            std::path::Path::new("/definitely/not/here"),
        )
        .await
        .expect_err("missing dest must be rejected");
    assert!(matches!(error, CoreError::InvalidRequest(_)));
}

#[tokio::test]
async fn scaffold_failure_becomes_an_error_event_path() {
    let dest = tempfile::tempdir().unwrap();
    let (service, fake) = service();
    fake.fail_next("boom");
    let error = service
        .create_project("mi-app", ProjectTemplate::Tsx, dest.path())
        .await
        .expect_err("fake failure propagates");
    assert!(matches!(error, CoreError::Io(_)));
    // The summary type stays constructible outside the service.
    let _ = ProjectSummary {
        name: "x".into(),
        template: ProjectTemplate::Mixed,
        path: dest.path().join("x"),
    };
}
