//! `arpia-dev`: the engine's dev CLI (master doc, Fase 0). Runs services
//! on the host with readable output — no NSH, no UI.
//!
//! ```text
//! arpia-dev project new <name> [--template rust|tsx|mixed] [--dest DIR] [--fake]
//! ```
//!
//! Without `--fake` it scaffolds through `UprootScaffoldPort` over a host
//! process exec (real `nsh init`); Fase 2 swaps the exec for uProot.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use arpia_core::events::{DomainEvent, EVENT_SCHEMA_VERSION};
use arpia_core::model::ProjectTemplate;
use arpia_core::ports::ExecPort;
use arpia_engine::infra::fake::FakeScaffoldPort;
use arpia_engine::infra::process::ProcessExecPort;
use arpia_engine::infra::uproot::UprootScaffoldPort;
use arpia_engine::services::project::ProjectService;

fn usage() -> ExitCode {
    eprintln!(
        "usage: arpia-dev project new <name> [--template rust|tsx|mixed] [--dest DIR] [--fake]"
    );
    ExitCode::from(2)
}

#[tokio::main]
async fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (Some(group), Some(command)) = (args.next(), args.next()) else {
        return usage();
    };
    if group != "project" || command != "new" {
        return usage();
    }

    let mut name: Option<String> = None;
    let mut template = ProjectTemplate::Rust;
    let mut dest = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut fake = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--template" => match args.next() {
                Some(value) => match ProjectTemplate::parse(&value) {
                    Some(parsed) => template = parsed,
                    None => {
                        eprintln!("unknown template {:?} (rust|tsx|mixed)", value);
                        return ExitCode::from(2);
                    }
                },
                None => return usage(),
            },
            "--dest" => match args.next() {
                Some(value) => dest = PathBuf::from(value),
                None => return usage(),
            },
            "--fake" => fake = true,
            other if !other.starts_with('-') && name.is_none() => name = Some(other.to_owned()),
            other => {
                eprintln!("unknown argument {:?}", other);
                return usage();
            }
        }
    }
    let Some(name) = name else {
        return usage();
    };

    let scaffold: Arc<dyn arpia_core::ports::ProjectScaffoldPort> = if fake {
        Arc::new(FakeScaffoldPort::new())
    } else {
        let exec: Arc<dyn ExecPort> = Arc::new(ProcessExecPort::new());
        Arc::new(UprootScaffoldPort::new(exec))
    };
    let service = ProjectService::new(scaffold);

    match service.create_project(&name, template, &dest).await {
        Ok(DomainEvent::ProjectCreated { project }) => {
            println!(
                "ProjectCreated name={} template={} path={}",
                project.name,
                project.template.as_str(),
                project.path.display()
            );
            println!("(event schema v{})", EVENT_SCHEMA_VERSION);
            ExitCode::SUCCESS
        }
        Ok(event) => {
            eprintln!("unexpected event: {}", event.kind());
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("Error code=scaffold.failed message={}", error);
            ExitCode::FAILURE
        }
    }
}
