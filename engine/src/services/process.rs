//! Guest process listing (PLAN.md P1.2.4): the processes of the uProot
//! guest, read from `/proc` over exec. Ubuntu Base ships no procps and
//! v1 installs nothing, so one `sh -c` reads `/proc/<pid>/comm` and the
//! `State:` line of `/proc/<pid>/status`. Pure logic, no NSH (PLAN.md
//! §2): the app's Processes section drives it from a background thread.

use std::path::Path;

use arpia_core::error::{CoreError, CoreResult};

use crate::infra::container::UprootExecPort;

/// One guest process, as the Processes section shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessRow {
    /// The `/proc` directory number.
    pub pid: u32,
    /// `/proc/<pid>/comm` — the program name (15-char kernel limit).
    pub name: String,
    /// The first word of `State:` in `/proc/<pid>/status` (R, S, D,
    /// Z, T, …). Empty when the process exited mid-read.
    pub state: String,
}

/// The guest-side script: one `pid|name|state` line per process. A
/// process that exits mid-read loses its `comm` — `|| continue` skips
/// it. Ubuntu Base has no awk and no procps; `sed` and shell
/// parameter expansion are all it takes.
const LIST_SCRIPT: &str = r#"for d in /proc/[0-9]*; do
  c=$(cat "$d/comm" 2>/dev/null) || continue
  s=$(sed -n 's/^State:[ \t]*//p' "$d/status" 2>/dev/null)
  printf '%s|%s|%s\n' "${d#/proc/}" "$c" "$s"
done"#;

/// Lists the guest's processes through uProot against a prepared
/// rootfs.
pub struct ProcessService {
    exec: UprootExecPort,
}

impl ProcessService {
    /// The service over the app's work dir: the rootfs lives at
    /// `<work>/ubuntu`, the layout [`EnvService`](super::env) prepares
    /// (and `UprootExecPort::is_ready` checks).
    pub fn new(work_dir: &Path) -> Self {
        Self {
            exec: UprootExecPort::new(work_dir, work_dir.join("ubuntu")),
        }
    }

    /// One listing, sorted by pid ascending (the `/proc` glob sorts
    /// lexicographically, so 10 would come before 9). A guest command
    /// that fails surfaces as its [`CoreError`]; the UI shows the
    /// message and retries on the next tick.
    pub fn list(&self) -> CoreResult<Vec<ProcessRow>> {
        let out = self.exec.exec_blocking(
            "/bin/sh",
            &["-c".to_string(), LIST_SCRIPT.to_string()],
            None,
        )?;
        if out.code != Some(0) {
            return Err(CoreError::ProcessFailed {
                code: out.code,
                stderr: out.stderr,
            });
        }
        let mut rows: Vec<ProcessRow> = out
            .stdout
            .lines()
            .filter_map(|line| {
                let mut parts = line.split('|');
                let pid = parts.next()?.parse().ok()?;
                let name = parts.next().unwrap_or_default().to_string();
                // `status` reports `State:\tS (sleeping), …` — the
                // letter is the first word; the rest is decoration.
                let state = parts
                    .next()
                    .unwrap_or_default()
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .to_string();
                Some(ProcessRow { pid, name, state })
            })
            .collect();
        rows.sort_by_key(|row| row.pid);
        Ok(rows)
    }
}
