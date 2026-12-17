//! Snapshot stability of the DomainEvent vocabulary (PLAN.md §5).
//! Debug-format snapshots: core stays zero-dep (no serde) and insta pins
//! the shape. An accidental variant change fails `cargo insta test`.

use std::path::PathBuf;

use arpia_core::events::{DomainEvent, EVENT_SCHEMA_VERSION};
use arpia_core::model::{ProjectSummary, ProjectTemplate};

#[test]
fn workspace_opened_snapshot() {
    let event = DomainEvent::WorkspaceOpened {
        root: PathBuf::from("/workspace/mi-app"),
    };
    insta::assert_debug_snapshot!(event);
}

#[test]
fn project_created_snapshot() {
    let event = DomainEvent::ProjectCreated {
        project: ProjectSummary {
            name: "mi-app".to_owned(),
            template: ProjectTemplate::Rust,
            path: PathBuf::from("/workspace/mi-app"),
        },
    };
    insta::assert_debug_snapshot!(event);
}

#[test]
fn error_snapshot() {
    let event = DomainEvent::Error {
        code: "scaffold.failed".to_owned(),
        message: "nsh init exited with code 1".to_owned(),
    };
    insta::assert_debug_snapshot!(event);
}

#[test]
fn kind_names_are_stable() {
    assert_eq!(
        DomainEvent::WorkspaceOpened {
            root: PathBuf::new()
        }
        .kind(),
        "WorkspaceOpened"
    );
    assert_eq!(EVENT_SCHEMA_VERSION, 1);
}

#[test]
fn template_roundtrips_through_the_cli_spelling() {
    for template in [
        ProjectTemplate::Rust,
        ProjectTemplate::Tsx,
        ProjectTemplate::Mixed,
    ] {
        assert_eq!(ProjectTemplate::parse(template.as_str()), Some(template));
    }
    assert_eq!(ProjectTemplate::parse("TSX"), Some(ProjectTemplate::Tsx));
    assert_eq!(ProjectTemplate::parse("cobol"), None);
}
