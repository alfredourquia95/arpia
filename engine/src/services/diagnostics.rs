//! Diagnostics of the guest-agent wiring (PLAN.md §11.2/§11.4, P1.3a):
//! five checks the UI runs from a background thread to answer "is the
//! daemon wired and alive?".
//!
//! Checks, in the order [`Diagnostics::run_checks`] returns them:
//!
//! 1. `store` — `<store>/manifest.json` exists, parses and validates,
//!    and every [`StoreSubdir`](arpia_core::store::StoreSubdir) exists
//!    (`Warn` when the manifest is valid but the layout is incomplete).
//! 2. `agent-binary` — `<store>/bin/arpia-agent` exists and is
//!    executable.
//! 3. `agent-ping` — [`AgentClient::connect`] (daemon = the logical guest
//!    path, compatibility key from the manifest) plus a `ping` round
//!    trip; the detail carries the latency in ms.
//! 4. `proc-snapshot` — `proc/watch` returns the guest's real `/proc`
//!    table; the detail carries the process count.
//! 5. `exec-uname` — `exec/one_shot("uname", ["-a"])`; the detail is the
//!    trimmed stdout, proof of real Linux exec inside the guest.
//!
//! Client lifecycle (skeleton): each [`Diagnostics::run_checks`]
//! connects a fresh [`AgentClient`], runs the three protocol checks and
//! shuts it down — [`AgentClient::shutdown`] runs the SIGTERM ladder and
//! escalates to SIGKILL internally when graceful shutdown fails. The
//! persistent client with respawn and backoff is P1.3b; this service
//! holds no connection state between runs.
//!
//! Degradation: every check turns its own failure into
//! [`CheckState::Fail`] with a message; `run_checks` never panics and
//! never propagates errors, so a broken wiring cannot take the app down.
//! Prerequisites gate the spawn: without the embedded asset (non-aarch64
//! targets), a prepared rootfs, an installed binary or a readable
//! manifest, the three agent checks fail with a clear message and
//! nothing is spawned.
//!
//! # UI usage (next task)
//!
//! Same shape as the processes panel
//! ([`ProcessService`](crate::services::process::ProcessService)): build
//! the service from the app's work dir and run the checks on a
//! background thread — they block on protocol timeouts (handshake 10 s,
//! responses 30 s, `AgentConfig` defaults):
//!
//! ```text
//! use arpia_engine::services::diagnostics::Diagnostics;
//!
//! let mut diags = Diagnostics::new(arpia_engine::services::env::work_dir());
//! let results: Vec<CheckResult> = diags.run_checks();
//! ```

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use arpia_core::path_resolver::WorkDirs;
use arpia_core::store::StoreManifest;

use crate::infra::agent::{AgentClient, AgentConfig};
use crate::infra::agent_asset::{self, AGENT_GUEST_PATH};
use crate::infra::container::{UprootExecPort, logical_binds};
use crate::infra::store_layout;

/// The timeout of the `exec/one_shot` diagnostic (`uname -a`): far above
/// any real guest exec, and below the 30 s response timeout so a wedged
/// guest surfaces as a per-check timeout, not a hang.
const EXEC_TIMEOUT_MS: u64 = 5_000;

/// The outcome of one check, in the tones the UI renders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckState {
    /// Everything this check looks at is in place.
    Ok,
    /// Usable but incomplete (e.g. the manifest validates but the store
    /// layout is missing subdirectories).
    Warn,
    /// Broken or unavailable; `detail` says why.
    Fail,
}

/// One check result, ready for the UI to render as a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckResult {
    /// Stable machine id: `store`, `agent-binary`, `agent-ping`,
    /// `proc-snapshot` or `exec-uname`.
    pub id: &'static str,
    /// Human label for the UI.
    pub label: String,
    /// The verdict.
    pub state: CheckState,
    /// Evidence: what was found, with paths, messages and latencies.
    pub detail: String,
}

/// The diagnostics service: five checks over the store and the guest
/// agent wiring. Stateless between runs (the ephemeral
/// [`AgentClient`] lives inside [`Self::run_checks`]; the persistent
/// client is P1.3b).
pub struct Diagnostics {
    dirs: WorkDirs,
    exec: UprootExecPort,
}

impl Diagnostics {
    /// Binds the service to a work dir — the app's is
    /// [`work_dir`](crate::services::env::work_dir), the same layout
    /// [`EnvService`](crate::services::env::EnvService) prepares. The
    /// guest side gets the two logical binds of PLAN.md §11.1
    /// (`/workspace`, `/opt/arpia`); the 1:1 binds the terminal uses are
    /// not needed by the daemon.
    pub fn new(work_dir: impl Into<PathBuf>) -> Self {
        let dirs = WorkDirs::new(work_dir.into());
        let exec = UprootExecPort::new(dirs.work_dir.clone(), dirs.rootfs())
            .with_binds(logical_binds(&dirs));
        Self { dirs, exec }
    }

    /// Runs the five checks, in order, and returns one
    /// [`CheckResult`] each. Blocking: run it on a background thread
    /// (the protocol checks wait on bounded timeouts). Never panics and
    /// never propagates errors — each check degrades to
    /// [`CheckState::Fail`] with its own message.
    pub fn run_checks(&mut self) -> Vec<CheckResult> {
        let (store, manifest) = self.check_store();
        let binary = self.check_agent_binary();
        let agent = self.check_agent(manifest.as_ref(), binary.state == CheckState::Ok);
        let mut results = Vec::with_capacity(5);
        results.push(store);
        results.push(binary);
        results.extend(agent);
        results
    }

    /// Check 1 — `store`: the manifest reads, parses and validates; the
    /// layout completeness decides [`CheckState::Ok`] vs
    /// [`CheckState::Warn`]. Also hands the parsed manifest to the agent
    /// checks (its compatibility key feeds the handshake).
    fn check_store(&self) -> (CheckResult, Option<StoreManifest>) {
        match store_layout::read_manifest(&self.dirs) {
            Err(error) => (
                result(
                    "store",
                    "Store",
                    CheckState::Fail,
                    format!("manifest no legible: {error}"),
                ),
                None,
            ),
            Ok(manifest) => {
                let missing = arpia_core::store::StoreSubdir::ALL
                    .iter()
                    .filter(|subdir| !subdir.path(&self.dirs.store()).is_dir())
                    .count();
                if missing == 0 {
                    (
                        result(
                            "store",
                            "Store",
                            CheckState::Ok,
                            format!(
                                "manifest ok: {} (schema {})",
                                manifest.compatibility_key, manifest.schema
                            ),
                        ),
                        Some(manifest),
                    )
                } else {
                    (
                        result(
                            "store",
                            "Store",
                            CheckState::Warn,
                            format!("manifest ok pero faltan {missing} subdirectorios del store"),
                        ),
                        Some(manifest),
                    )
                }
            }
        }
    }

    /// Check 2 — `agent-binary`: `<store>/bin/arpia-agent` exists and
    /// carries an executable bit. On targets without the embedded asset
    /// prepare never installs it, so this can only be
    /// [`CheckState::Fail`] there.
    fn check_agent_binary(&self) -> CheckResult {
        let path = agent_asset::agent_binary_path(&self.dirs.store());
        if agent_asset::agent_binary_installed(&self.dirs.store()) {
            result(
                "agent-binary",
                "Binario del agente",
                CheckState::Ok,
                format!("instalado y ejecutable: {}", path.display()),
            )
        } else {
            result(
                "agent-binary",
                "Binario del agente",
                CheckState::Fail,
                format!("no instalado o no ejecutable: {}", path.display()),
            )
        }
    }

    /// Checks 3–5 over one ephemeral [`AgentClient`]: connect → `ping` →
    /// `proc/watch` snapshot → `exec/one_shot("uname", ["-a"])` →
    /// shutdown. Prerequisites gate the spawn (nothing runs without the
    /// asset, a prepared rootfs, an installed binary and a readable
    /// manifest).
    fn check_agent(&self, manifest: Option<&StoreManifest>, binary_ok: bool) -> [CheckResult; 3] {
        if !agent_asset::is_available() {
            return unavailable("el binario del agente no está disponible en este target");
        }
        if !self.exec.is_ready() {
            return unavailable("el rootfs no está preparado: pulsa «Preparar entorno» primero");
        }
        let Some(manifest) = manifest else {
            return unavailable("manifest del store no legible: sin handshake posible");
        };
        if !binary_ok {
            return unavailable("agente no instalado en el store: sin spawn");
        }
        // uProot binds existing host paths; prepare created them, but an
        // install predating the store (or a failed store step) may not
        // have. Best-effort, like the PTY adapter's spawn guard.
        for dir in [self.dirs.projects(), self.dirs.store()] {
            let _ = std::fs::create_dir_all(&dir);
        }
        let config = AgentConfig {
            daemon_program: AGENT_GUEST_PATH.to_owned(),
            compatibility_key: manifest.compatibility_key.as_str().to_owned(),
            // `cwd: None` — uProot does not inherit the host cwd (evidence
            // P1-U.4), so the daemon starts at the guest's `/`, its
            // neutral default. Timeouts: the `AgentConfig` defaults
            // (handshake 10 s, responses 30 s).
            ..Default::default()
        };
        let client = match AgentClient::connect(&self.exec, &config) {
            Ok(client) => client,
            Err(error) => return unavailable(&format!("handshake fallido: {error}")),
        };
        let results = [
            check_ping(&client),
            check_proc_snapshot(&client),
            check_exec_uname(&client),
        ];
        // Ephemeral client: ordered shutdown — SIGTERM ladder with SIGKILL
        // as the internal last resort (see `AgentClient::shutdown`).
        client.shutdown();
        results
    }
}

/// The three agent checks fail with the same prerequisite message
/// without spawning anything.
fn unavailable(reason: &str) -> [CheckResult; 3] {
    [
        result(
            "agent-ping",
            "Ping del agente",
            CheckState::Fail,
            reason.to_owned(),
        ),
        result(
            "proc-snapshot",
            "Snapshot de procesos",
            CheckState::Fail,
            reason.to_owned(),
        ),
        result(
            "exec-uname",
            "Exec uname",
            CheckState::Fail,
            reason.to_owned(),
        ),
    ]
}

/// Check 3 — `agent-ping`: the `pong` echoes the sent `ts`, so the
/// detail carries the round-trip latency in ms.
fn check_ping(client: &AgentClient) -> CheckResult {
    match client.ping() {
        Ok(ts) => result(
            "agent-ping",
            "Ping del agente",
            CheckState::Ok,
            format!("pong en {} ms", now_ms().saturating_sub(ts)),
        ),
        Err(error) => result(
            "agent-ping",
            "Ping del agente",
            CheckState::Fail,
            error.to_string(),
        ),
    }
}

/// Check 4 — `proc-snapshot`: the guest's real `/proc` through
/// `proc/watch`. Snapshot only: `interval_ms = 0` (the daemon clamps it
/// to its ≥ 300 ms floor) and the deltas land on the bounded event
/// channel nobody drains here — they drop when full, by design.
fn check_proc_snapshot(client: &AgentClient) -> CheckResult {
    match client.proc_watch(0, false, true) {
        Ok(processes) => result(
            "proc-snapshot",
            "Snapshot de procesos",
            CheckState::Ok,
            format!("{} procesos", processes.len()),
        ),
        Err(error) => result(
            "proc-snapshot",
            "Snapshot de procesos",
            CheckState::Fail,
            error.to_string(),
        ),
    }
}

/// Check 5 — `exec-uname`: a real Linux exec inside the guest; the
/// detail is the trimmed stdout (`Linux guest …`).
fn check_exec_uname(client: &AgentClient) -> CheckResult {
    let args = ["-a".to_owned()];
    let env = BTreeMap::new();
    match client.exec_one_shot("uname", &args, None, &env, Some(EXEC_TIMEOUT_MS)) {
        Ok(outcome) if outcome.code == Some(0) => result(
            "exec-uname",
            "Exec uname",
            CheckState::Ok,
            outcome.stdout.trim().to_owned(),
        ),
        Ok(outcome) => result(
            "exec-uname",
            "Exec uname",
            CheckState::Fail,
            format!("code={:?} stderr={}", outcome.code, outcome.stderr.trim()),
        ),
        Err(error) => result(
            "exec-uname",
            "Exec uname",
            CheckState::Fail,
            error.to_string(),
        ),
    }
}

/// Builds one [`CheckResult`].
fn result(id: &'static str, label: &str, state: CheckState, detail: String) -> CheckResult {
    CheckResult {
        id,
        label: label.to_owned(),
        state,
        detail,
    }
}

/// Milliseconds since the UNIX epoch (best effort: 0 before the epoch).
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
