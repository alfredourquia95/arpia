//! `arpia-dev`: the engine's dev CLI (master doc, Fase 0). Runs services
//! on the host with readable output — no NSH, no UI.
//!
//! ```text
//! arpia-dev project new <name> [--template rust|tsx|mixed] [--dest DIR] [--fake|--uproot]
//! ```
//!
//! Modes: `--fake` (contract reference), default (host process exec, real
//! `nsh init` on this machine) and `--uproot` (the real container path,
//! PLAN.md §10 P1-U.3): ensures the on-demand Ubuntu Base rootfs and the NSH
//! CLI toolchain under the work dir (`ARPIA_WORK_DIR`, default
//! `~/.local/share/arpia`), then scaffolds through `UprootExecPort`.
//! glibc guests only execute on a real device (P1-U.4 spike).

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
        "usage: arpia-dev project new <name> [--template rust|tsx|mixed] [--dest DIR] [--fake|--uproot]"
    );
    ExitCode::from(2)
}

/// The real container path (PLAN.md §10 P1-U.3): on-demand Ubuntu Base +
/// NSH CLI toolchain under the work dir, scaffolded through uProot with the
/// project and work dirs bind-mounted at identical guest paths.
fn scaffold_over_uproot(
    dest: &std::path::Path,
) -> Result<Arc<dyn arpia_core::ports::ProjectScaffoldPort>, arpia_core::error::CoreError> {
    use arpia_core::error::CoreError;
    use arpia_engine::infra::container::{BindMount, UprootExecPort};
    use arpia_engine::infra::distro::{UbuntuArch, ensure_ubuntu_rootfs};
    use arpia_engine::infra::toolchain::{NshCliArch, ensure_nsh_toolchain, nsh_bin};

    let work: std::path::PathBuf = std::env::var("ARPIA_WORK_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::var("HOME")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|_| std::path::PathBuf::from("."))
                .join(".local/share/arpia")
        });
    std::fs::create_dir_all(&work)
        .map_err(|e| CoreError::Io(format!("cannot create work dir {}: {e}", work.display())))?;

    // Progress goes to stderr in 5% steps: the UI later subscribes to the
    // same bootstrap through its own port.
    let last_percent = std::cell::Cell::new(0_u64);
    let report = |bytes: u64, total: Option<u64>| match total.filter(|t| *t > 0) {
        Some(total) => {
            let percent = bytes * 20 / total; // 20 steps of 5%
            if percent > last_percent.get() {
                last_percent.set(percent);
                eprintln!("downloading {}% ({} of {total} bytes)", percent * 5, bytes);
            }
        }
        None => eprintln!("downloading {bytes} bytes"),
    };

    let rootfs = ensure_ubuntu_rootfs(work.join("ubuntu"), UbuntuArch::current()?, report)?;
    let toolchain = ensure_nsh_toolchain(&work, NshCliArch::current()?, report)?;
    let exec = UprootExecPort::new(&work, &rootfs)
        .with_bind(BindMount {
            host: dest.to_path_buf(),
            guest: None,
        })
        .with_bind(BindMount {
            host: work.clone(),
            guest: None,
        });
    Ok(Arc::new(
        UprootScaffoldPort::new(Arc::new(exec))
            .with_program(nsh_bin(&toolchain).display().to_string()),
    ))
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
    let mut uproot = false;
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
            "--uproot" => uproot = true,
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
    } else if uproot {
        match scaffold_over_uproot(&dest) {
            Ok(port) => port,
            Err(error) => {
                eprintln!("Error code=container.bootstrap message={error}");
                return ExitCode::FAILURE;
            }
        }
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
