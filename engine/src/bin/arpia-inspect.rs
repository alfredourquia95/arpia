//! `arpia-inspect`: headless measurement CLI for the Arpía core (PLAN.md §12, P1.4.0).
//!
//! Captures real metrics from the shell — no NSH, no UI, no tablet — so P1.4.x
//! fixes are driven by data instead of guesses:
//!
//! ```text
//! arpia-inspect procs [--sample-ms N] [--json] [--save F]    # host table: pid ppid name state rss cpu class
//! arpia-inspect mem [--json] [--save F]                      # meminfo + RSS aggregated per class
//! arpia-inspect tree [--json] [--save F]                     # ppid chains of uproot/daemon/app/tool processes
//! arpia-inspect kill <pid> [--sig N] [--wait-ms N] [--json] [--save F]  # typed signal + death verification
//! arpia-inspect guest [--work DIR] [--kill PID] [--json] [--save F]     # real daemon under uProot:
//!         #   hello_ack, proc snapshot, in-guest meminfo, host↔guest pid diff,
//!         #   kill observed through deltas
//! arpia-inspect daemon [--wait-ms N] [--json] [--save F]               # host-direct daemon: the
//!         #   protocol over stdio (no uProot) — hello_ack + proc/watch with
//!         #   snapshot & deltas, the same frames the tablet UI receives
//! arpia-inspect host-cpu [--sample-ms N] [--guest] [--json] [--save F]  # CPU por núcleo del host (panel):
//!         #   /proc/stat directo o fallback GuestStats vía uProot (--guest)
//! arpia-inspect host-thermal [--json] [--save F]                       # térmica y batería del host (panel):
//!         #   zonas sysfs + BatteryManager (JNI) y AThermalManager en Android
//! arpia-inspect host-sysinfo [--sample-ms N] [--json] [--save F]       # sonda sysinfo (feature lab-sysinfo):
//!         #   tiempos, RSS y superficies CPU/mem/components/red/discos/procesos
//! arpia-inspect kill-lab [plain|stopped|zombie|uproot] [--sig N] [--wait-ms N] # scripted kill experiments
//!         #   against the real daemon: signal delivery, death/zombie states,
//!         #   stopped-target SIGKILL escalation, kill under uProot supervision, all recorded in the ledger
//! ```
//!
//! `--save F` appends a JSONL record `{ts_ms, cmd, payload}` to the metrics
//! ledger (repo `metrics/`). The `guest` mode reuses the exact stack the app
//! uses (`UprootExecPort` + `PipeSession` + the protocol contract), so what is
//! measured here is what runs on the tablet.
//!
//! Classification is heuristic (comm/cmdline): `tool` (this binary), `daemon`
//! (`arpia-agent`), `uproot` (`libuproot.so` supervisors), `app` (the Android
//! app), `other`. On the tablet, verify with real data before trusting labels.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use arpia_core::agent::{
    ClientMessage, FrameError, GuestMemory, GuestStats, MAX_FRAME_BYTES, PROTOCOL_VERSION,
    ProcessInfo, ServerMessage, read_server_message, write_client_message, write_frame,
};
use arpia_core::path_resolver::WorkDirs;
use arpia_engine::services::host_probe::{
    HostCpuSampler, HostCpuSnapshot, ThermalSnapshot, sample_host, sample_host_device,
};
use arpia_engine::services::net_probe::{LinkKind, NetworkFacts};
use arpia_engine::services::panel_monitor::PanelMonitor;
use arpia_engine::services::proc_feed::ProcFeed;

const USAGE: &str = "\
arpia-inspect <command> [flags]

commands:
  procs            host process table (pid ppid name state rss cpu class cmd)
  mem              meminfo + RSS totals per class (attribution)
  tree             ppid chains of uproot/daemon/app/tool processes
  kill <pid>       send a signal and verify death (polls /proc/<pid>)
  guest            run the real daemon under uProot: snapshot + meminfo +
                   host-vs-guest pid diff (+ --kill PID to measure the kill
                   path end to end)
  daemon           talk protocol to arpia-agent DIRECT on the host (no
                   uProot): hello_ack + proc/watch snapshot & deltas — the
                   same frames the tablet UI receives
  kill-lab [name]  scripted kill experiments against the real daemon:
                   plain | stopped | zombie | uproot (static target under
                   uProot supervision). Records signal delivery, death/
                   zombie states, stopped-target escalation and cleanup;
                   no name = runs all four
  watch            live streaming mirror: daemon deltas applied to a table
                   rendered at ~2 Hz (TTY only) — the same frames the
                   tablet UI consumes; counters + per-class RSS totals
  sim              the app's REAL Procesos service (ProcFeed) over the
                   host-direct transport: the exact rows/counters the
                   tablet panel shows, headless and bounded
  feed-kill        the app's REAL kill path through ProcFeed (P1.4.4b):
                   a live process removed after feed.kill (gone →
                   remove_row), a zombie counted dead (Z, is_dead) and
                   out of the active count — engine logic the panel runs
  host-cpu         CPU por núcleo del host como la card del panel:
                   /proc/stat directo y, con --guest, el mismo cálculo
                   desde GuestStats del agente real (fallback uProot)
  host-thermal     térmica y batería del host como la card del panel:
                   zonas de /sys/class/thermal y, en Android, BatteryManager
                   (JNI) + AThermalManager (NDK API 30+) como respaldo
  host-sysinfo     sonda sysinfo (requiere build con --features lab-sysinfo;
                   solo laboratorio): tiempos, RSS y superficies CPU/mem/
                   components/red/discos/procesos para decidir qué vale la pena
  panel-bench      monitor del panel en host: cadencia de muestreo host
                   (1 s), refresco de sensores lentos (~5 s), sondas de red,
                   pausa y reactivación inmediata (--secs N, default 90)
  cpu-burn         regression P1.4.6: the agent must report real CPU% for
                   a user-mode burner (`yes`); before the procfs fix it
                   read stime+cutime and the burner showed ~0 %
  exec-lab         regression P1.4.6: exec/one_shot timeout must kill the
                   whole process GROUP — before the fix a background
                   grandchild held the pipes and ExecResult was late.
                   Also P1.5.3: capture is capped at 512 KiB with a
                   `truncated` flag — before the fix a >8 MiB stdout
                   frame killed the wire (core cap) and respawned the
                   daemon
  proto-lab        protocol robustness P1.5.2: ping -> frame with
                   Content-Length beyond the 8 MiB cap -> ping. Before
                   the fix the agent's skip_payload left the stream
                   misaligned (headers + CRLF desync) and the second
                   ping died as invalid_request; after, core resyncs and
                   the daemon keeps serving
  queue-lab        watch memory conflation P1.5.1: subscribe + flood with
                   churn while reading slowly; before the fix the
                   writer queue was unbounded (grows with every tick,
                   OOM on a tablet); after, bounded + conflating.
                   Long by design (default 300 s): the cap only saturates
                   after ~520 ticks (~156 s)
  diff <a.jsonl> <b.jsonl>
                   compare the last ledger record per cmd between two
                   runs: changed scalars, by_class deltas and row-name
                   adds/removes — measurable iteration without the tablet

flags:
  --json           machine-readable output
  --save FILE      append a JSONL record to the metrics ledger
  --sample-ms N    CPU sampling window for procs (default 500)
  --sig N          signal for kill (default 15 = SIGTERM)
  --wait-ms N      kill verification / daemon watch window (default 3000)
  --secs N         queue-lab flood window (default 300; ≥300 para un veredicto
                   concluyente — el pipeline absorbe ~900 frames).
                   panel-bench active window (default 90)
                   daemon/watch use --wait-ms instead
  --work DIR       guest work dir (default $ARPIA_WORK_DIR or /tmp/arpia-inspect-guest)
  --guest          host-cpu: mide también vía GuestStats del agente real
                   (la ruta de respaldo cuando SELinux bloquea /proc/stat)

env:
  ARPIA_AGENT      use this agent binary instead of the embedded asset for
                   exec-lab/proto-lab/queue-lab — A/B between agent
                   versions without touching the asset (P1.5)
";

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Host /proc readers
// ---------------------------------------------------------------------------

/// One process as observed from the host `/proc`.
struct ProcStat {
    pid: i32,
    ppid: i32,
    name: String,
    state: char,
    rss_kb: u64,
    /// `utime + stime` in USER_HZ ticks (100/s on Linux).
    ticks: u64,
    /// Field 22 of `/proc/<pid>/stat`: boot-relative start time in ticks.
    /// Part of the pid identity — two processes with the same pid but
    /// different start times are not the same process (anti-TOCTOU, P1.4.4).
    start_time: u64,
    cmd: String,
}

fn page_kb() -> u64 {
    // SAFETY: `sysconf` is thread-safe and always callable; `_SC_PAGESIZE` is
    // a valid name on Linux and returns the page size in bytes (> 0).
    let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    u64::try_from(size).unwrap_or(4096) / 1024
}

fn read_proc_stat(pid: i32) -> Option<ProcStat> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // comm can contain spaces and parentheses: cut at the LAST ')'.
    let open = stat.rfind('(')?;
    let close = stat.rfind(')')?;
    let name = stat[open + 1..close].to_string();
    // Fields after comm, 0-based: 0=state (field 3), 1=ppid (field 4),
    // 11=utime (field 14), 12=stime (field 15), 19=starttime (field 22).
    let rest: Vec<&str> = stat[close + 1..].split_whitespace().collect();
    let state = rest.first()?.chars().next()?;
    let ppid: i32 = rest.get(1)?.parse().ok()?;
    let utime: u64 = rest.get(11)?.parse().ok()?;
    let stime: u64 = rest.get(12)?.parse().ok()?;
    let start_time: u64 = rest.get(19).and_then(|s| s.parse().ok()).unwrap_or(0);
    let statm = std::fs::read_to_string(format!("/proc/{pid}/statm")).ok()?;
    let resident_pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
    let rss_kb = resident_pages * page_kb();
    let cmd = std::fs::read(format!("/proc/{pid}/cmdline"))
        .ok()
        .map(|bytes| {
            bytes
                .split(|b| *b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).to_string())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    Some(ProcStat {
        pid,
        ppid,
        name,
        state,
        rss_kb,
        ticks: utime + stime,
        start_time,
        cmd: cmd.chars().take(160).collect(),
    })
}

fn all_pids() -> Vec<i32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut pids: Vec<i32> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|name| name.parse::<i32>().ok())
        .collect();
    pids.sort_unstable();
    pids
}

/// Selected `/proc/meminfo` keys, in kB.
fn meminfo() -> Value {
    let mut out = BTreeMap::new();
    let Ok(text) = std::fs::read_to_string("/proc/meminfo") else {
        return json!({});
    };
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        if !matches!(
            key,
            "MemTotal"
                | "MemFree"
                | "MemAvailable"
                | "Buffers"
                | "Cached"
                | "Slab"
                | "SwapTotal"
                | "SwapFree"
        ) {
            continue;
        }
        let kb: u64 = value
            .split_whitespace()
            .next()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        out.insert(key.to_string(), kb);
    }
    serde_json::to_value(out).unwrap_or_else(|_| json!({}))
}

/// Heuristic origin label for a process (comm + cmdline).
fn classify(name: &str, cmd: &str) -> &'static str {
    let hay = cmd.to_lowercase();
    if name == "arpia-inspect" || hay.contains("arpia-inspect") {
        "tool"
    } else if name == "arpia-agent" || hay.contains("arpia-agent") {
        "daemon"
    } else if name == "libuproot.so"
        || name == "libproot.so"
        || hay.contains("uproot")
        || hay.contains("libproot.so")
    {
        "uproot"
    } else if name.starts_with("com.alfredourq") || hay.contains("com.alfredourquia95.arpia") {
        "app"
    } else {
        "other"
    }
}

struct Row {
    stat: ProcStat,
    cpu_pct: Option<f64>,
    class: &'static str,
}

/// Two-pass sample: CPU% needs two ticks readings separated by an interval.
fn collect_rows(sample_ms: u64) -> Vec<Row> {
    let first: BTreeMap<i32, u64> = all_pids()
        .iter()
        .filter_map(|pid| read_proc_stat(*pid))
        .map(|s| (s.pid, s.ticks))
        .collect();
    if sample_ms > 0 {
        std::thread::sleep(Duration::from_millis(sample_ms));
    }
    let elapsed_s = f64::from(u32::try_from(sample_ms).unwrap_or(u32::MAX)) / 1000.0;
    let mut rows: Vec<Row> = all_pids()
        .iter()
        .filter_map(|pid| read_proc_stat(*pid))
        .map(|s| {
            let cpu_pct = if elapsed_s > 0.0 {
                first.get(&s.pid).map(|ticks0| {
                    let delta = s.ticks.saturating_sub(*ticks0);
                    // USER_HZ is 100 ticks/s on Linux (documented constant).
                    f64::from(u32::try_from(delta).unwrap_or(u32::MAX)) / 100.0 / elapsed_s * 100.0
                })
            } else {
                None
            };
            let class = classify(&s.name, &s.cmd);
            Row {
                stat: s,
                cpu_pct,
                class,
            }
        })
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.stat.rss_kb));
    rows
}

// ---------------------------------------------------------------------------
// Payloads
// ---------------------------------------------------------------------------

fn proc_to_json(row: &Row) -> Value {
    json!({
        "pid": row.stat.pid,
        "ppid": row.stat.ppid,
        "name": row.stat.name,
        "state": row.stat.state.to_string(),
        "rss_kb": row.stat.rss_kb,
        "cpu_pct": row.cpu_pct.map(|c| (c * 10.0).round() / 10.0),
        "start_time": row.stat.start_time,
        "class": row.class,
        "cmd": row.stat.cmd,
    })
}

fn payload_procs(sample_ms: u64) -> Value {
    let rows = collect_rows(sample_ms);
    json!({
        "ts_ms": now_ms(),
        "meminfo": meminfo(),
        "count": rows.len(),
        "procs": rows.iter().map(proc_to_json).collect::<Vec<_>>(),
    })
}

fn payload_mem() -> Value {
    let rows = collect_rows(0);
    let mut by_class: BTreeMap<&str, (u32, u64)> = BTreeMap::new();
    for row in &rows {
        let entry = by_class.entry(row.class).or_default();
        entry.0 += 1;
        entry.1 = entry.1.saturating_add(row.stat.rss_kb);
    }
    let total_kb: u64 = rows.iter().map(|r| r.stat.rss_kb).sum();
    json!({
        "ts_ms": now_ms(),
        "meminfo": meminfo(),
        "by_class": by_class
            .iter()
            .map(|(class, (count, rss))| json!({
                "class": class, "count": count, "rss_kb": rss,
            }))
            .collect::<Vec<_>>(),
        "total_rss_kb": total_kb,
        "top": rows.iter().take(15).map(proc_to_json).collect::<Vec<_>>(),
    })
}

fn payload_tree() -> Value {
    let rows = collect_rows(0);
    let by_pid: BTreeMap<i32, &Row> = rows.iter().map(|r| (r.stat.pid, r)).collect();
    let mut chains = Vec::new();
    for row in &rows {
        if row.class == "other" {
            continue;
        }
        let mut chain = vec![json!({
            "pid": row.stat.pid, "name": row.stat.name, "class": row.class,
        })];
        let mut current = row.stat.ppid;
        for _ in 0..12 {
            if current <= 0 {
                break;
            }
            match by_pid.get(&current) {
                Some(parent) => {
                    chain.push(json!({
                        "pid": parent.stat.pid,
                        "name": parent.stat.name,
                        "class": parent.class,
                    }));
                    current = parent.stat.ppid;
                }
                None => {
                    chain.push(json!({"pid": current, "name": "?", "class": "unknown"}));
                    break;
                }
            }
            if chains.len() >= 40 {
                break;
            }
        }
        let leaf = chain.first().cloned();
        chains.push(json!({ "leaf": leaf, "chain": chain }));
        if chains.len() >= 40 {
            break;
        }
    }
    json!({ "ts_ms": now_ms(), "chains": chains })
}

fn payload_kill(pid: i32, sig: i32, wait_ms: u64) -> Value {
    let before = read_proc_stat(pid);
    // SAFETY: `kill` with a valid pid_t and a valid signal number is the
    // documented POSIX interface; `pid` comes from argv parsed as i32 and any
    // value the kernel rejects surfaces as an errno below (no UB).
    let rc = unsafe { libc::kill(pid, sig) };
    let errno = std::io::Error::last_os_error().raw_os_error();
    let delivered = rc == 0;
    let start = Instant::now();
    let mut gone = false;
    let mut final_state: Option<char> = None;
    while start.elapsed().as_millis() < u128::from(wait_ms) {
        match read_proc_stat(pid) {
            None => {
                gone = true;
                break;
            }
            Some(s) => {
                final_state = Some(s.state);
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
    if !gone {
        final_state = read_proc_stat(pid).map(|s| s.state);
    }
    let note = match final_state {
        Some('Z') => "zombie: signal delivered but the parent has not reaped it",
        Some(_) if !delivered => "process still alive and signal not delivered",
        Some(_) => "process still alive after the wait window",
        None if !delivered => "process not found and signal not delivered",
        None => "process gone",
    };
    json!({
        "ts_ms": now_ms(),
        "pid": pid,
        "sig": sig,
        "delivered": delivered,
        "errno": errno,
        "gone": gone,
        "elapsed_ms": u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        "final_state": final_state.map(|c| c.to_string()),
        "before_rss_kb": before.map(|s| s.rss_kb),
        "note": note,
    })
}

// ---------------------------------------------------------------------------
// Guest mode: the real daemon under uProot, spoken to over the real contract
// ---------------------------------------------------------------------------

fn wait_frame(
    rx: &mut std::sync::mpsc::Receiver<arpia_engine::infra::pipe::PipeIn>,
    pred: impl Fn(&ServerMessage) -> bool,
    timeout: Duration,
    label: &str,
) -> Result<ServerMessage, String> {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(format!("timeout waiting for {label}"));
        }
        use std::sync::mpsc::RecvTimeoutError;
        match rx.recv_timeout(left.min(Duration::from_millis(500))) {
            Ok(arpia_engine::infra::pipe::PipeIn::Frame(msg)) if pred(&msg) => return Ok(msg),
            Ok(arpia_engine::infra::pipe::PipeIn::Frame(_)) => {
                // Unrelated frame (deltas, pongs…): keep waiting.
            }
            Ok(arpia_engine::infra::pipe::PipeIn::Eof) => {
                return Err(format!("daemon EOF while waiting for {label}"));
            }
            Ok(arpia_engine::infra::pipe::PipeIn::Io(error)) => {
                return Err(format!(
                    "daemon IO error while waiting for {label}: {error}"
                ));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(format!("channel disconnected while waiting for {label}"));
            }
        }
    }
}

fn nested_proot() -> bool {
    std::env::var_os("PROOT_TMP_DIR").is_some()
        || std::env::var_os("PROOT_LOADER").is_some()
        || std::fs::read_to_string("/proc/self/maps")
            .is_ok_and(|maps| maps.lines().any(|line| line.contains("libproot")))
}

fn guest_error(session: &arpia_engine::infra::pipe::PipeSession, error: String) -> String {
    let tail = session.stderr_tail();
    if tail.is_empty() {
        error
    } else {
        format!("{error}; stderr: {}", tail.join(" | "))
    }
}

fn payload_guest(work: &Path, kill_pid: Option<i32>) -> Result<Value, String> {
    use arpia_engine::infra::agent_asset::{self, AGENT_GUEST_PATH};
    use arpia_engine::infra::container::{UprootExecPort, logical_binds};
    use arpia_engine::infra::distro::{UbuntuArch, ensure_ubuntu_rootfs};
    use arpia_engine::infra::pipe::{PipeIn, PipeSession};
    use std::sync::atomic::{AtomicU64, Ordering};

    if nested_proot() {
        return Err(
            "guest bloqueado: `arpia-inspect` ya corre bajo proot (libproot-loader / PROOT_*); \
             uProot anidado no puede ejecutar el guest (abort SIGPIPE del runtime Rust, P1.4.0). \
             Medir en la tablet fuera de proot, o usar `arpia-inspect daemon` o \
             `host-cpu --guest` (transporte host-direct, mismos frames)"
                .to_string(),
        );
    }

    std::fs::create_dir_all(work.join("projects")).map_err(|e| format!("projects dir: {e}"))?;
    std::fs::create_dir_all(work.join("store")).map_err(|e| format!("store dir: {e}"))?;
    let dirs = WorkDirs::new(work.to_path_buf());
    let arch = UbuntuArch::current().map_err(|e| format!("arch: {e}"))?;

    eprintln!(
        "[guest] ensuring rootfs ({arch:?}) under {}",
        dirs.rootfs().display()
    );
    let last_mb = AtomicU64::new(0);
    let rootfs = ensure_ubuntu_rootfs(dirs.rootfs(), arch, |bytes, _total| {
        let mb = bytes / (1024 * 1024);
        if mb >= last_mb.load(Ordering::Relaxed) + 10 {
            last_mb.store(mb, Ordering::Relaxed);
            eprintln!("[guest] rootfs {mb} MiB");
        }
    })
    .map_err(|e| format!("rootfs: {e}"))?;

    eprintln!(
        "[guest] ensuring agent binary under {}",
        dirs.store().display()
    );
    agent_asset::ensure_agent_binary(&dirs.store()).map_err(|e| format!("agent asset: {e}"))?;

    let exec = UprootExecPort::new(work, &rootfs).with_binds(logical_binds(&dirs));
    eprintln!("[guest] spawning the daemon through uProot + PipeSession");
    let mut session = PipeSession::spawn(&exec, AGENT_GUEST_PATH, &[], None)
        .map_err(|e| format!("spawn: {e}"))?;
    let supervisor_pid = session.pid() as i32;
    let mut rx = session.take_receiver().ok_or("no receiver")?;

    session
        .send(&ClientMessage::Hello {
            id: Some(1),
            protocol_version: PROTOCOL_VERSION,
            client: "arpia-inspect".to_string(),
            compatibility_key: "arpia-inspect".to_string(),
        })
        .map_err(|e| format!("send hello: {e}"))?;
    let hello = wait_frame(
        &mut rx,
        |m: &ServerMessage| matches!(m, ServerMessage::HelloAck { .. }),
        Duration::from_secs(30),
        "hello_ack",
    )
    .map_err(|e| guest_error(&session, e))?;
    let hello_val = serde_json::to_value(&hello).map_err(|e| e.to_string())?;
    let daemon_pid = hello_val["pid"].as_i64().unwrap_or(-1) as i32;

    session
        .send(&ClientMessage::ProcWatch {
            id: Some(2),
            interval_ms: 500,
            include_cpu: true,
            include_mem: true,
        })
        .map_err(|e| format!("send proc/watch: {e}"))?;
    let snapshot = wait_frame(
        &mut rx,
        |m: &ServerMessage| matches!(m, ServerMessage::ProcSnapshot { .. }),
        Duration::from_secs(15),
        "proc/snapshot",
    )
    .map_err(|e| guest_error(&session, e))?;
    let ServerMessage::ProcSnapshot { processes, .. } = snapshot else {
        return Err("unreachable: snapshot variant".to_string());
    };
    let guest_procs: Vec<Value> = processes
        .iter()
        .map(|p: &ProcessInfo| {
            json!({
                "pid": p.pid,
                "name": p.name,
                "state": p.state.to_string(),
                "cpu_pct": p.cpu_pct,
                "mem_rss_kb": p.mem_rss_kb,
            })
        })
        .collect();

    // In-guest meminfo through the same one-shot exec the app uses.
    session
        .send(&ClientMessage::ExecOneShot {
            id: Some(3),
            cmd: "/bin/sh".to_string(),
            args: vec![
                "-c".to_string(),
                "grep -E 'MemTotal|MemAvailable' /proc/meminfo".to_string(),
            ],
            cwd: None,
            env: BTreeMap::new(),
            timeout_ms: Some(10_000),
        })
        .map_err(|e| format!("send exec: {e}"))?;
    let exec_result = wait_frame(
        &mut rx,
        |m: &ServerMessage| matches!(m, ServerMessage::ExecResult { .. }),
        Duration::from_secs(20),
        "exec_result",
    )
    .and_then(|m| serde_json::to_value(&m).map_err(|e| e.to_string()));

    // Host ↔ guest pid diff: does the guest see host pids (shared namespace,
    // the `libuproot.so` mystery) or translated ones (PID namespace)?
    let host_stats: BTreeMap<i32, ProcStat> = all_pids()
        .iter()
        .filter_map(|pid| read_proc_stat(*pid))
        .map(|s| (s.pid, s))
        .collect();
    let guest_pid_set: std::collections::BTreeSet<i32> = processes.iter().map(|p| p.pid).collect();
    let host_pid_set: std::collections::BTreeSet<i32> = host_stats.keys().copied().collect();
    let overlap = host_stats
        .keys()
        .filter(|p| guest_pid_set.contains(p))
        .count();
    let guest_only: Vec<Value> = guest_pid_set
        .difference(&host_pid_set)
        .take(20)
        .map(|pid| {
            let name = processes
                .iter()
                .find(|p| p.pid == *pid)
                .map(|p| p.name.clone())
                .unwrap_or_default();
            json!({ "pid": pid, "name": name })
        })
        .collect();
    let host_special: Vec<Value> = host_stats
        .values()
        .filter(|s| classify(&s.name, &s.cmd) != "other")
        .map(|s| {
            json!({
                "pid": s.pid,
                "name": s.name,
                "class": classify(&s.name, &s.cmd),
                "visible_in_guest": guest_pid_set.contains(&s.pid),
            })
        })
        .collect();

    // Optional kill: measure the full path the UI uses, observed via deltas.
    let kill_result = match kill_pid {
        None => Value::Null,
        Some(pid) => {
            session
                .send(&ClientMessage::ProcKill {
                    id: Some(4),
                    pid,
                    sig: None,
                })
                .map_err(|e| format!("send proc/kill: {e}"))?;
            let ack = wait_frame(
                &mut rx,
                |m: &ServerMessage| matches!(m, ServerMessage::ProcKillAck { .. }),
                Duration::from_secs(10),
                "proc/kill_ack",
            )
            .and_then(|m| serde_json::to_value(&m).map_err(|e| e.to_string()));
            let mut removal_seen = false;
            let mut upsert_seen = false;
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(2) {
                use std::sync::mpsc::TryRecvError;
                match rx.try_recv() {
                    Ok(PipeIn::Frame(ServerMessage::ProcDelta {
                        ref upserts,
                        ref removals,
                        ..
                    })) => {
                        if removals.contains(&pid) {
                            removal_seen = true;
                        }
                        if upserts.iter().any(|p| p.pid == pid) {
                            upsert_seen = true;
                        }
                    }
                    Ok(PipeIn::Frame(_)) => {}
                    Ok(PipeIn::Eof) | Ok(PipeIn::Io(_)) => break,
                    Err(TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(50)),
                    Err(TryRecvError::Disconnected) => break,
                }
            }
            json!({
                "pid": pid,
                "ack": ack,
                "removal_seen": removal_seen,
                "upsert_seen_after_kill": upsert_seen,
            })
        }
    };

    let _ = session.send(&ClientMessage::Shutdown);
    let _ = session.shutdown();

    Ok(json!({
        "ts_ms": now_ms(),
        "work": work.display().to_string(),
        "rootfs": rootfs.display().to_string(),
        "supervisor_pid_host": supervisor_pid,
        "hello_ack": hello_val,
        "daemon_pid": daemon_pid,
        "daemon_pid_in_host": host_stats.contains_key(&daemon_pid),
        "processes": guest_procs,
        "guest_meminfo": exec_result,
        "diff": {
            "host_pid_count": host_stats.len(),
            "guest_pid_count": guest_pid_set.len(),
            "overlap_count": overlap,
            "guest_only_sample": guest_only,
            "host_special": host_special,
        },
        "kill": kill_result,
        "daemon_stderr_tail": session.stderr_tail(),
    }))
}

// ---------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------

fn render_human(cmd: &str, payload: &Value) -> String {
    let mut out = String::new();
    match cmd {
        "procs" => {
            out.push_str(&format!(
                "MEM MemTotal={}kB MemAvailable={}kB\n",
                payload["meminfo"]["MemTotal"], payload["meminfo"]["MemAvailable"]
            ));
            out.push_str(&format!(
                "{:<7} {:<7} {:<16} {:<3} {:>8} {:>6} {:<7} {}\n",
                "PID", "PPID", "NAME", "ST", "RSS_KB", "CPU%", "CLASS", "CMD"
            ));
            for p in payload["procs"].as_array().into_iter().flatten() {
                out.push_str(&format!(
                    "{:<7} {:<7} {:<16} {:<3} {:>8} {:>6} {:<7} {}\n",
                    p["pid"],
                    p["ppid"],
                    truncate(p["name"].as_str().unwrap_or("?"), 16),
                    p["state"],
                    p["rss_kb"],
                    p["cpu_pct"]
                        .as_f64()
                        .map(|c| format!("{c:.1}"))
                        .unwrap_or("-".into()),
                    p["class"],
                    truncate(p["cmd"].as_str().unwrap_or(""), 60),
                ));
            }
        }
        "mem" => {
            if let Some(obj) = payload["meminfo"].as_object() {
                for (k, v) in obj {
                    out.push_str(&format!("{k:<14} {v} kB\n"));
                }
            }
            out.push_str("BY CLASS:\n");
            for c in payload["by_class"].as_array().into_iter().flatten() {
                out.push_str(&format!(
                    "  {:<8} {:>4} procs {:>10} kB\n",
                    c["class"], c["count"], c["rss_kb"]
                ));
            }
            out.push_str(&format!("  total RSS {} kB\n", payload["total_rss_kb"]));
        }
        "tree" => {
            for chain in payload["chains"].as_array().into_iter().flatten() {
                let parts: Vec<String> = chain["chain"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|n| {
                        format!(
                            "{}({},{})",
                            n["pid"],
                            n["name"].as_str().unwrap_or("?"),
                            n["class"]
                        )
                    })
                    .collect();
                out.push_str(&parts.join(" <- "));
                out.push('\n');
            }
        }
        "kill" => {
            out.push_str(&format!(
                "pid={} sig={} delivered={} errno={:?} gone={} elapsed_ms={} state={:?} :: {}\n",
                payload["pid"],
                payload["sig"],
                payload["delivered"],
                payload["errno"].as_i64(),
                payload["gone"],
                payload["elapsed_ms"],
                payload["final_state"].as_str(),
                payload["note"].as_str().unwrap_or(""),
            ));
        }
        "guest" => {
            out.push_str(&format!(
                "HELLO agent={} daemon_pid={} (in host: {}) rootfs_id={} caps={}\n",
                payload["hello_ack"]["agent_version"]
                    .as_str()
                    .unwrap_or("?"),
                payload["daemon_pid"],
                payload["daemon_pid_in_host"],
                payload["hello_ack"]["rootfs_id"].as_str().unwrap_or("?"),
                serde_json::Value::String(
                    payload["hello_ack"]["capabilities"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .cloned()
                        .collect::<Vec<_>>()
                        .into_iter()
                        .map(|v| v.to_string())
                        .collect::<Vec<_>>()
                        .join(",")
                ),
            ));
            out.push_str(&format!(
                "GUEST PROCS ({}):\n{:<7} {:<16} {:<3} {:>9} {:>6}\n",
                payload["processes"].as_array().map_or(0, Vec::len),
                "PID",
                "NAME",
                "ST",
                "RSS_KB",
                "CPU%"
            ));
            for p in payload["processes"].as_array().into_iter().flatten() {
                out.push_str(&format!(
                    "{:<7} {:<16} {:<3} {:>9} {:>6}\n",
                    p["pid"],
                    truncate(p["name"].as_str().unwrap_or("?"), 16),
                    p["state"],
                    p["mem_rss_kb"]
                        .as_u64()
                        .map_or("-".to_string(), |v| v.to_string()),
                    p["cpu_pct"]
                        .as_f64()
                        .map(|c| format!("{c:.1}"))
                        .unwrap_or("-".into()),
                ));
            }
            if let Some(mem) = payload["guest_meminfo"]["stdout"].as_str() {
                out.push_str(&format!("GUEST MEMINFO:\n{mem}"));
            } else {
                out.push_str(&format!(
                    "GUEST MEMINFO: error {:?}",
                    payload["guest_meminfo"]
                ));
            }
            let d = &payload["diff"];
            out.push_str(&format!(
                "DIFF host={} guest={} overlap={} guest_only_sample={}\n",
                d["host_pid_count"],
                d["guest_pid_count"],
                d["overlap_count"],
                d["guest_only_sample"]
            ));
            for s in d["host_special"].as_array().into_iter().flatten() {
                out.push_str(&format!(
                    "  host {}({}) class={} visible_in_guest={}\n",
                    s["pid"],
                    s["name"].as_str().unwrap_or("?"),
                    s["class"],
                    s["visible_in_guest"],
                ));
            }
            if !payload["kill"].is_null() {
                out.push_str(&format!("KILL: {}\n", payload["kill"]));
            }
        }
        "daemon" => {
            out.push_str(&format!(
                "DAEMON host-direct: agente {} (pid {}) rootfs={}\n",
                payload["hello"]["agent_version"].as_str().unwrap_or("?"),
                payload["hello"]["daemon_pid"].as_u64().unwrap_or(0),
                payload["hello"]["rootfs_id"].as_str().unwrap_or("?"),
            ));
            if let Some(caps) = payload["hello"]["capabilities"].as_array() {
                out.push_str(&format!(
                    "  capabilities: {}\n",
                    caps.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            if !payload["watch"].is_null() {
                out.push_str(&format!(
                    "WATCH: snapshot={} procesos, deltas={}\n",
                    payload["watch"]["snapshot_count"], payload["watch"]["delta_frames"],
                ));
                if let Some(top) = payload["watch"]["top_by_rss"].as_array() {
                    for p in top {
                        out.push_str(&format!(
                            "  {:>7} {:<14} {} {:>8} kB\n",
                            p["pid"],
                            p["name"].as_str().unwrap_or("?"),
                            p["state"].as_str().unwrap_or("?"),
                            p["rss_kb"].as_u64().unwrap_or(0),
                        ));
                    }
                }
                out.push_str(&format!(
                    "  upserts={} removals={}\n",
                    payload["watch"]["upsert_events"], payload["watch"]["removal_events"],
                ));
            }
            if let Some(t) = payload["daemon_stderr_tail"].as_array()
                && !t.is_empty()
            {
                out.push_str("DAEMON STDERR:\n");
                for l in t {
                    out.push_str(&format!("  {l}\n"));
                }
            }
        }
        "kill-lab" => {
            out.push_str(&format!(
                "KILL-LAB host-direct: agente {} (pid {})\n",
                payload["hello"]["agent_version"].as_str().unwrap_or("?"),
                payload["hello"]["daemon_pid"].as_u64().unwrap_or(0),
            ));
            for s in payload["scenarios"].as_array().into_iter().flatten() {
                let name = s["name"].as_str().unwrap_or("?");
                if s["skipped"].as_bool().unwrap_or(false) {
                    out.push_str(&format!(
                        "- {name}: OMITIDO — {}\n",
                        s["reason"].as_str().unwrap_or("?")
                    ));
                    continue;
                }
                if let Some(err) = s["error"].as_str() {
                    out.push_str(&format!("- {name}: ERROR — {err}\n"));
                    continue;
                }
                let mark = if s["ok"].as_bool().unwrap_or(false) {
                    "OK"
                } else {
                    "FALLO"
                };
                out.push_str(&format!(
                    "- {name} [{mark}] {}\n",
                    s["verdict"].as_str().unwrap_or("?")
                ));
                if let Some(pid) = s["pid"].as_i64().or_else(|| s["tracee_pid"].as_i64()) {
                    out.push_str(&format!("    pid={pid}\n"));
                }
                if let Some(k) = s["kill_ack"].as_object() {
                    // `.get` (no index): en acks con `error`/`state`
                    // ausentes (skip_serializing_if) el index de Map
                    // paniquea ("no entry found for key").
                    out.push_str(&format!(
                        "    ack_ok={} error={} state={}\n",
                        k["ok"],
                        k.get("error").and_then(|v| v.as_str()).unwrap_or("-"),
                        k.get("state").and_then(|v| v.as_str()).unwrap_or("-"),
                    ));
                }
                if let Some(dd) = s["death"].as_object() {
                    out.push_str(&format!(
                        "    gone={} zombie={} estados={:?} elapsed_ms={}\n",
                        dd["gone"],
                        dd["zombie_seen"],
                        dd["states_seen"]
                            .as_array()
                            .map(|a| {
                                a.iter()
                                    .filter_map(Value::as_str)
                                    .collect::<Vec<_>>()
                                    .join("")
                            })
                            .unwrap_or_default(),
                        dd["elapsed_ms"],
                    ));
                }
            }
            if let Some(t) = payload["daemon_stderr_tail"].as_array()
                && !t.is_empty()
            {
                out.push_str("DAEMON STDERR:\n");
                for l in t {
                    out.push_str(&format!("  {l}\n"));
                }
            }
        }
        "watch" => {
            out.push_str(&format!(
                "WATCH host-direct: {} procs · ΣRSS {:.1} MiB · {} delta frames (+{}/-{}) · window {}ms\n",
                payload["final_count"].as_u64().unwrap_or(0),
                payload["total_rss_kb"].as_u64().unwrap_or(0) as f64 / 1024.0,
                payload["delta_frames"].as_u64().unwrap_or(0),
                payload["upsert_events"].as_u64().unwrap_or(0),
                payload["removal_events"].as_u64().unwrap_or(0),
                payload["window_ms"].as_u64().unwrap_or(0),
            ));
            push_class_line(&mut out, payload);
            if payload["window_error"].as_str().is_some() {
                out.push_str(&format!("ERROR: {}\n", payload["window_error"]));
            }
        }
        "host-cpu" => {
            let block = |name: &str, data: &Value| -> String {
                let mut s = format!(
                    "{name}: fuente={} ({}) núcleos={} avg={}%\n",
                    data["source"].as_str().unwrap_or("?"),
                    data["source_label"].as_str().unwrap_or("?"),
                    data["core_count"],
                    data["avg_pct"]
                        .as_f64()
                        .map(|v| format!("{v:.1}"))
                        .unwrap_or_else(|| "-".into()),
                );
                if let Some(note) = data["note"].as_str() {
                    s.push_str(&format!("  nota: {note}\n"));
                }
                for core in data["cores"].as_array().into_iter().flatten() {
                    s.push_str(&format!(
                        "  cpu{}={} ({})\n",
                        core["id"],
                        core["pct"]
                            .as_f64()
                            .map(|v| format!("{v:.1}%"))
                            .unwrap_or_else(|| "-".into()),
                        core["cluster"].as_str().unwrap_or("?"),
                    ));
                }
                s
            };
            out.push_str(&block("HOST-CPU directo", &payload["direct"]));
            if payload["guest_fallback"].is_object() {
                out.push_str(&block("HOST-CPU fallback", &payload["guest_fallback"]));
            }
        }
        "host-thermal" => {
            let t = &payload["thermal"];
            let reading = t["reading_c"]
                .as_f64()
                .map(|v| format!("{v:.1} °C"))
                .unwrap_or_else(|| "-".into());
            out.push_str(&format!(
                "HOST-THERMAL: lectura={reading} ({}) · nivel={} · zonas={} · target={}\n",
                t["reading_zone"].as_str().unwrap_or("-"),
                t["level"].as_str().unwrap_or("-"),
                t["zones"].as_array().map_or(0, Vec::len),
                payload["target"].as_str().unwrap_or("?"),
            ));
            if let Some(note) = t["note"].as_str() {
                out.push_str(&format!("  nota: {note}\n"));
            }
            if let Some(status) = t["android_status"].as_str() {
                out.push_str(&format!(
                    "  android: status={status} presión térmica a 10 s={} (1.0=severo)\n",
                    t["android_thermal_pressure"]
                        .as_f64()
                        .map(|v| format!("{v:.3}"))
                        .unwrap_or_else(|| "-".into())
                ));
            }
            let battery = &payload["battery"];
            if battery.is_object() {
                let cap = battery["capacity_pct"]
                    .as_u64()
                    .map(|v| format!("{v}%"))
                    .unwrap_or_else(|| "-".into());
                let temp = battery["temp_c"]
                    .as_f64()
                    .map(|v| format!("{v:.1} °C"))
                    .unwrap_or_else(|| "-".into());
                let volt = battery["voltage_v"]
                    .as_f64()
                    .map(|v| format!("{v:.2} V"))
                    .unwrap_or_else(|| "-".into());
                out.push_str(&format!(
                    "  batería: cap={cap} · estado={} · temp={temp} · volt={volt}\n",
                    battery["status"].as_str().unwrap_or("-"),
                ));
            } else {
                out.push_str("  batería: no disponible\n");
            }
        }
        "host-sysinfo" => {
            out.push_str(&format!(
                "SYSINFO system_init={}ms cpu_refresh={}ms rounds={} rss_total={}kB\n",
                payload["system"]["init_ms"],
                payload["system"]["cpu"]["refresh_ms"],
                payload["system"]["cpu"]["rounds"],
                payload["rss_delta_kb"],
            ));
            out.push_str(&format!(
                "  mem total={} avail={} cgroup={}\n",
                payload["system"]["mem_total"],
                payload["system"]["mem_available"],
                payload["system"]["cgroup"],
            ));
            out.push_str(&format!(
                "  cpu sysinfo={}% host_probe={}% cores={}\n",
                payload["system"]["cpu"]["global_pct"],
                payload["system"]["cpu"]["host_probe_avg_pct"],
                payload["system"]["cpu"]["core_count"],
            ));
            out.push_str(&format!(
                "  components={} init={}ms refresh={}ms\n",
                payload["components"]["count"],
                payload["components"]["init_ms"],
                payload["components"]["refresh_ms"],
            ));
            out.push_str(&format!(
                "  networks={} init={}ms refresh={}ms\n",
                payload["networks"]["count"],
                payload["networks"]["init_ms"],
                payload["networks"]["refresh_ms"],
            ));
            out.push_str(&format!(
                "  disks={} init={}ms refresh={}ms\n",
                payload["disks"]["mount_count"],
                payload["disks"]["init_ms"],
                payload["disks"]["refresh_ms"],
            ));
            out.push_str(&format!(
                "  processes={} refresh={}ms rss_delta={}kB\n",
                payload["processes"]["count"],
                payload["processes"]["refresh_ms"],
                payload["processes"]["rss_delta_kb"],
            ));
        }
        "cpu-burn" => {
            out.push_str(&format!(
                "CPU-BURN host-direct: pid={} max_cpu={:.1}% · {} muestras (umbral >50%)\n",
                payload["pid"],
                payload["max_cpu_pct"].as_f64().unwrap_or(-1.0),
                payload["samples"].as_u64().unwrap_or(0),
            ));
            let verdict = payload["verdict"].as_str().unwrap_or("?");
            let tag = if payload["ok"].as_bool().unwrap_or(false) {
                "OK"
            } else {
                "FALLO"
            };
            out.push_str(&format!("cpu-burn [{tag}] {verdict}\n"));
        }
        "exec-lab" => {
            out.push_str(&format!(
                "EXEC-LAB host-direct: timeout_ms={} killed={} duration_ms={} code={}\n",
                payload["timeout_ms"], payload["killed"], payload["duration_ms"], payload["code"],
            ));
            let verdict = payload["verdict"].as_str().unwrap_or("?");
            let tag = if payload["ok"].as_bool().unwrap_or(false) {
                "OK"
            } else {
                "FALLO"
            };
            out.push_str(&format!("exec [{tag}] {verdict}\n"));
            out.push_str(&format!(
                "    cap-lab: ok={} stdout={} chars truncated={} — {}\n",
                payload["cap_ok"],
                payload["cap_stdout_chars"],
                payload["cap_truncated"],
                payload["cap_detail"].as_str().unwrap_or("?"),
            ));
        }
        "proto-lab" => {
            out.push_str(&format!(
                "PROTO-LAB host-direct (P1.5.2): pong_a={} err_b={} pong_c={} oversized={}\n",
                payload["pong_a"], payload["err_b"], payload["pong_c"], payload["oversized"],
            ));
            let verdict = payload["verdict"].as_str().unwrap_or("?");
            let tag = if payload["ok"].as_bool().unwrap_or(false) {
                "OK"
            } else {
                "FALLO"
            };
            out.push_str(&format!("proto-lab [{tag}] {verdict}\n"));
        }
        "queue-lab" => {
            out.push_str(&format!(
                "QUEUE-LAB host-direct (P1.5.1): secs={} frames={} (snapshot={} delta={}) bound={}\n",
                payload["secs"],
                payload["frames"],
                payload["snapshots"],
                payload["deltas"],
                payload["bound"],
            ));
            out.push_str(&format!(
                "    RSS agente: {} → {} → {} kB (inicio → fin del flood → drenado)\n",
                payload["rss_start_kb"], payload["rss_flood_end_kb"], payload["rss_drained_kb"],
            ));
            let verdict = payload["verdict"].as_str().unwrap_or("?");
            let tag = if payload["ok"].as_bool().unwrap_or(false) {
                "OK"
            } else {
                "FALLO"
            };
            out.push_str(&format!("queue-lab [{tag}] {verdict}\n"));
        }
        "panel-bench" => {
            out.push_str(&format!(
                "PANEL-BENCH host ({}s): host={} avg={:?} ms (coste {:.2} ms) · sensores={} avg={:?} ms · probes={} avg={:?} ms · versiones={}\n",
                payload["secs"],
                payload["active"]["host_samples"],
                payload["active"]["host_intervals"]["avg_ms"].as_u64(),
                payload["active"]["host_sample_ms"]["avg"].as_f64().unwrap_or(0.0),
                payload["active"]["sensor_refreshes"],
                payload["active"]["sensor_intervals"]["avg_ms"].as_u64(),
                payload["active"]["probe_completions"],
                payload["active"]["probe_intervals"]["avg_ms"].as_u64(),
                payload["active"]["snapshot_versions"],
            ));
            out.push_str(&format!(
                "    pausa {} ms: host={} probes={} · reanudación: host={} primera={:?} ms\n",
                payload["pause"]["duration_ms"],
                payload["pause"]["host_samples"],
                payload["pause"]["probe_completions"],
                payload["resume"]["host_samples"],
                payload["resume"]["first_host_sample_delay_ms"].as_u64(),
            ));
            let verdict = payload["verdict"].as_str().unwrap_or("?");
            let tag = if payload["ok"].as_bool().unwrap_or(false) {
                "OK"
            } else {
                "FALLO"
            };
            out.push_str(&format!("panel-bench [{tag}] {verdict}\n"));
        }
        "sim" => {
            out.push_str(&format!(
                "SIM ProcFeed+host-direct: {} rows · ΣRSS {:.1} MiB · loaded={} · version={} · {} table changes\n",
                payload["count"].as_u64().unwrap_or(0),
                payload["total_rss_kb"].as_u64().unwrap_or(0) as f64 / 1024.0,
                payload["loaded"],
                payload["table_version"],
                payload["table_changes"].as_u64().unwrap_or(0),
            ));
            push_class_line(&mut out, payload);
            let err = payload["error"].as_str().unwrap_or("");
            if !err.is_empty() {
                out.push_str(&format!("ERROR: {err}\n"));
            }
            out.push_str(&format!(
                "{:<7} {:<16} {:<3} {:>6} {:>8} {:<7} {:<6}\n",
                "PID", "NAME", "ST", "CPU%", "RSS_MiB", "CLASS", "KIND"
            ));
            for p in payload["rows"].as_array().into_iter().flatten().take(20) {
                out.push_str(&format!(
                    "{:<7} {:<16} {:<3} {:>6} {:>8} {:<7} {:<6}\n",
                    p["pid"],
                    truncate(p["name"].as_str().unwrap_or("?"), 16),
                    p["state"],
                    p["cpu_pct"]
                        .as_f64()
                        .map(|c| format!("{c:.1}"))
                        .unwrap_or_else(|| "-".into()),
                    p["rss_kb"]
                        .as_u64()
                        .map(|k| format!("{:.1}", k as f64 / 1024.0))
                        .unwrap_or_else(|| "-".into()),
                    p["class"].as_str().unwrap_or("?"),
                    p["kind"].as_str().unwrap_or("?"),
                ));
            }
        }
        "feed-kill" => {
            let verdict = payload["verdict"].as_str().unwrap_or("?");
            let tag = if payload["ok"].as_bool().unwrap_or(false) {
                "OK"
            } else {
                "FALLO"
            };
            out.push_str(&format!(
                "FEED-KILL ProcFeed+host-direct (P1.4.4b): vivo pid={} zombi pid={}\n",
                payload["live_pid"], payload["zombie_pid"],
            ));
            out.push_str(&format!("- feed-kill [{tag}] {verdict}\n"));
            out.push_str(&format!(
                "    saw_live={} saw_zombie={} live_removed_ms={} zombie_state={} is_dead={}\n",
                payload["saw_live"],
                payload["saw_zombie"],
                payload["live_removed_ms"]
                    .as_u64()
                    .map(|ms| ms.to_string())
                    .unwrap_or_else(|| "-".into()),
                payload["zombie_state"].as_str().unwrap_or("-"),
                payload["zombie_is_dead"],
            ));
            out.push_str(&format!(
                "    propia: name={} kind={} rss_kb={} closable={}\n",
                payload["self_name"].as_str().unwrap_or("-"),
                payload["self_kind"].as_str().unwrap_or("-"),
                payload["self_rss_kb"]
                    .as_u64()
                    .map(|k| k.to_string())
                    .unwrap_or_else(|| "-".into()),
                payload["self_closable"],
            ));
            out.push_str(&format!(
                "    last_kill: {} (ok={})\n",
                payload["last_kill"].as_str().unwrap_or("-"),
                payload["kill_status_ok"],
            ));
        }
        "diff" => {
            out.push_str(&format!(
                "DIFF old={} new={}: {} cmds · {} changed · identical={}\n",
                payload["old_file"].as_str().unwrap_or("?"),
                payload["new_file"].as_str().unwrap_or("?"),
                payload["compared"].as_u64().unwrap_or(0),
                payload["changed_cmds"].as_u64().unwrap_or(0),
                payload["identical"],
            ));
            for c in payload["cmds"].as_array().into_iter().flatten() {
                let name = c["cmd"].as_str().unwrap_or("?");
                if !c["changed"].as_bool().unwrap_or(false) {
                    out.push_str(&format!("  {name}: identical\n"));
                    continue;
                }
                out.push_str(&format!("  {name}:\n"));
                for s in c["scalars"].as_array().into_iter().flatten().take(10) {
                    let field = s["field"].as_str().unwrap_or("?");
                    if let Some(d) = s["delta"].as_str() {
                        out.push_str(&format!("    {field}: {} (Δ {d})\n", s["old"]));
                    } else {
                        out.push_str(&format!("    {field}: {} -> {}\n", s["old"], s["new"]));
                    }
                }
                for d in c["class_deltas"].as_array().into_iter().flatten() {
                    let class = d["class"].as_str().unwrap_or("?");
                    let old_mib = d["old_kb"].as_i64().unwrap_or(0) as f64 / 1024.0;
                    let new_mib = d["new_kb"].as_i64().unwrap_or(0) as f64 / 1024.0;
                    let delta = d["delta_kb"].as_i64().unwrap_or(0) as f64 / 1024.0;
                    out.push_str(&format!(
                        "    class {class}: {old_mib:.1} -> {new_mib:.1} MiB (Δ {delta:+.1})\n"
                    ));
                }
                let added: Vec<String> = c["rows_added"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|r| format!("{} x{}", r["name"].as_str().unwrap_or("?"), r["new"]))
                    .collect();
                let removed: Vec<String> = c["rows_removed"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|r| format!("{} x{}", r["name"].as_str().unwrap_or("?"), r["old"]))
                    .collect();
                if !added.is_empty() {
                    out.push_str(&format!("    rows +{}\n", added.join(" ")));
                }
                if !removed.is_empty() {
                    out.push_str(&format!("    rows -{}\n", removed.join(" ")));
                }
            }
            let only_old: Vec<String> = payload["only_in_old"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(String::from))
                .collect();
            let only_new: Vec<String> = payload["only_in_new"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(String::from))
                .collect();
            if !only_old.is_empty() {
                out.push_str(&format!("  only in old: {}\n", only_old.join(" ")));
            }
            if !only_new.is_empty() {
                out.push_str(&format!("  only in new: {}\n", only_new.join(" ")));
            }
        }
        _ => {}
    }
    out
}

/// La línea `classes: …` (ΣRSS por clase, ordenado desc) que comparten
/// `watch` y `sim` — la atribución P1.4.2 sobre las filas que ve la app.
fn push_class_line(out: &mut String, payload: &Value) {
    if let Some(obj) = payload["by_class"].as_object() {
        let mut classes: Vec<(&String, &Value)> = obj.iter().collect();
        classes.sort_by_key(|(_, v)| std::cmp::Reverse(v.as_u64().unwrap_or(0)));
        let parts: Vec<String> = classes
            .iter()
            .map(|(c, v)| format!("{c}: {:.1} MiB", v.as_u64().unwrap_or(0) as f64 / 1024.0))
            .collect();
        out.push_str(&format!("classes: {}\n", parts.join("  ")));
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    }
}

fn save_ledger(path: &Path, cmd: &str, payload: &Value) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let record = json!({ "ts_ms": now_ms(), "cmd": cmd, "payload": payload });
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "{record}")?;
    Ok(())
}

// ---------------------------------------------------------------------------
// kill-lab + daemon host-direct (P1.4.1): habla el protocolo contra un
// arpia-agent REAL por stdio (sin uProot — el proot anidado de esta VM bloquea
// el guest con un abort SIGPIPE, ver TRABAJO.md P1.4.0). Mismo binario que
// corre en la tablet, mismos frames que recibe la UI. Los escenarios
// scriptados miden entrega de señal, muerte/zombie y comportamiento del
// supervisor uProot, y todo queda en el ledger.
// ---------------------------------------------------------------------------

enum RawIn {
    Frame(ServerMessage),
    Eof,
    Io(String),
}

struct RawDaemon {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    rx: Receiver<RawIn>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
}

impl RawDaemon {
    fn spawn(agent: &Path) -> Result<Self, String> {
        let mut child = Command::new(agent)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("no se pudo spawnear el agente {}: {e}", agent.display()))?;
        let stdin = child.stdin.take().ok_or("el agente no tiene stdin")?;
        let stdout = child.stdout.take().ok_or("el agente no tiene stdout")?;
        let stderr = child.stderr.take().ok_or("el agente no tiene stderr")?;

        let (tx, rx) = sync_channel::<RawIn>(256);
        std::thread::spawn(move || {
            let mut reader = std::io::BufReader::new(stdout);
            loop {
                match read_server_message(&mut reader) {
                    Ok(msg) => {
                        if tx.send(RawIn::Frame(msg)).is_err() {
                            return;
                        }
                    }
                    Err(FrameError::UnexpectedEof) => {
                        let _ = tx.send(RawIn::Eof);
                        return;
                    }
                    Err(e) => {
                        let _ = tx.send(RawIn::Io(e.to_string()));
                        return;
                    }
                }
            }
        });

        // La stderr del daemon NO se descarta (lección P1.4.0: el abort
        // SIGPIPE solo se vio reproduciéndolo a mano).
        let stderr_tail = Arc::new(Mutex::new(VecDeque::new()));
        let tail = Arc::clone(&stderr_tail);
        std::thread::spawn(move || {
            use std::io::BufRead;
            let mut lines = std::io::BufReader::new(stderr);
            let mut buf = String::new();
            loop {
                buf.clear();
                match lines.read_line(&mut buf) {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {
                        let line = buf.trim_end().to_string();
                        if line.is_empty() {
                            continue;
                        }
                        if let Ok(mut q) = tail.lock() {
                            if q.len() >= 40 {
                                q.pop_front();
                            }
                            q.push_back(line);
                        }
                    }
                }
            }
        });

        Ok(Self {
            child,
            stdin,
            rx,
            stderr_tail,
        })
    }

    fn send(&mut self, msg: &ClientMessage) -> Result<(), String> {
        use std::io::Write;
        write_client_message(&mut self.stdin, msg).map_err(|e| format!("write: {e}"))?;
        self.stdin.flush().map_err(|e| format!("flush: {e}"))
    }

    /// Frame crudo (payload arbitrario, no un `ClientMessage` tipado): para
    /// los labs de protocolo (P1.5.2, frame oversized). El writer del agente
    /// no tiene cap —solo el reader—, así que el frame sale completo y el
    /// daemon debe rechazarlo + resincronizar.
    fn send_raw(&mut self, payload: &[u8]) -> Result<(), String> {
        use std::io::Write;
        write_frame(&mut self.stdin, payload).map_err(|e| format!("write: {e}"))?;
        self.stdin.flush().map_err(|e| format!("flush: {e}"))
    }

    fn recv(&self, timeout: Duration) -> Result<RawIn, RecvTimeoutError> {
        self.rx.recv_timeout(timeout)
    }

    fn stderr_tail(&self) -> Vec<String> {
        self.stderr_tail
            .lock()
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }

    fn shutdown(&mut self) {
        let _ = self.send(&ClientMessage::Shutdown);
        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            match self.recv(Duration::from_millis(100)) {
                Ok(RawIn::Eof) | Err(_) => break,
                Ok(_) => {}
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Binario del agente para los labs host-direct: `ARPIA_AGENT` sobreescribe
/// el asset embebido (P1.5: A/B rojo-verde entre versiones del daemon sin
/// tocar el asset —p. ej. `/tmp/arpia-agent-old` contra el arreglado).
fn lab_agent(dirs: &WorkDirs) -> Result<PathBuf, String> {
    // `var` + filter: un `ARPIA_AGENT=` vacío cuenta como ausente (no como
    // ruta ""), para poder desactivarlo con `ARPIA_AGENT= cmd ...`.
    if let Ok(path) = std::env::var("ARPIA_AGENT")
        && !path.is_empty()
    {
        return Ok(PathBuf::from(path));
    }
    arpia_engine::infra::agent_asset::ensure_agent_binary(&dirs.store())
        .map_err(|e| format!("agent asset: {e}"))
}

/// VmRSS de un pid desde `/proc/<pid>/status` en kB: la métrica de memoria
/// del `queue-lab` (P1.5.1) —cola ilimitada crece, cola acotada plafona.
fn proc_rss_kb(pid: u32) -> Result<u64, String> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status"))
        .map_err(|e| format!("/proc/{pid}/status: {e}"))?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| format!("/proc/{pid}: VmRSS sin valor").to_string());
        }
    }
    Err(format!("/proc/{pid}: VmRSS ausente"))
}

fn wait_raw_frame(
    d: &RawDaemon,
    timeout: Duration,
    pred: impl Fn(&ServerMessage) -> bool,
) -> Result<ServerMessage, String> {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("timeout esperando frame del daemon".to_string());
        }
        match d.recv(left) {
            Ok(RawIn::Frame(m)) if pred(&m) => return Ok(m),
            Ok(RawIn::Frame(_)) => {}
            Ok(RawIn::Eof) => return Err("daemon EOF".to_string()),
            Ok(RawIn::Io(e)) => return Err(format!("daemon io: {e}")),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("reader desconectado".to_string()),
        }
    }
}

fn daemon_hello(d: &mut RawDaemon) -> Result<Value, String> {
    d.send(&ClientMessage::Hello {
        id: Some(1),
        protocol_version: PROTOCOL_VERSION,
        client: "arpia-inspect".to_string(),
        compatibility_key: "arpia-inspect-host".to_string(),
    })?;
    let ack = wait_raw_frame(d, Duration::from_millis(5000), |m| {
        matches!(m, ServerMessage::HelloAck { .. })
    })?;
    Ok(match ack {
        ServerMessage::HelloAck {
            agent_version,
            pid,
            rootfs_id,
            capabilities,
            ..
        } => json!({
            "agent_version": agent_version,
            "daemon_pid": pid,
            "rootfs_id": rootfs_id,
            "capabilities": capabilities,
        }),
        _ => json!({}),
    })
}

/// Estado de un pid según `/proc/<pid>/stat`. `None` = el pid ya no existe.
/// Reutiliza [`read_proc_stat`]: mismo parseo que el resto de la tool, sin
/// lógica duplicada.
fn proc_state(pid: i32) -> Option<char> {
    read_proc_stat(pid).map(|s| s.state)
}

/// Observa la muerte de un pid. Si el hijo es propio (`own_child`) y queda en
/// estado `Z` (zombie), lo reapienta con `wait()` para que la fila desaparezca.
fn poll_death(
    pid: i32,
    timeout: Duration,
    mut own_child: Option<&mut std::process::Child>,
) -> Value {
    let start = Instant::now();
    let mut states: Vec<String> = Vec::new();
    let mut zombie_seen = false;
    while start.elapsed() < timeout {
        match proc_state(pid) {
            None => {
                return json!({
                    "gone": true,
                    "zombie_seen": zombie_seen,
                    "states_seen": states,
                    "elapsed_ms": start.elapsed().as_millis(),
                });
            }
            Some('Z') => {
                zombie_seen = true;
                if let Some(child) = own_child.as_mut() {
                    let _ = child.wait();
                }
            }
            Some(c) => {
                let s = c.to_string();
                if !states.contains(&s) {
                    states.push(s);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    json!({
        "gone": false,
        "zombie_seen": zombie_seen,
        "states_seen": states,
        "elapsed_ms": start.elapsed().as_millis(),
        "final_state": proc_state(pid).map(|c| c.to_string()),
    })
}

fn watch_snapshot(d: &mut RawDaemon, id: u64, interval_ms: u64) -> Result<Vec<i32>, String> {
    let snap = wait_snapshot(d, id, interval_ms, 5000)?;
    Ok(snap)
}

fn wait_snapshot(
    d: &mut RawDaemon,
    id: u64,
    interval_ms: u64,
    timeout_ms: u64,
) -> Result<Vec<i32>, String> {
    d.send(&ClientMessage::ProcWatch {
        id: Some(id),
        interval_ms,
        include_cpu: false,
        include_mem: true,
    })?;
    let frame = wait_raw_frame(
        d,
        Duration::from_millis(timeout_ms),
        |m| matches!(m, ServerMessage::ProcSnapshot { id: Some(i), .. } if *i == id),
    )?;
    Ok(match frame {
        ServerMessage::ProcSnapshot { processes, .. } => processes.iter().map(|p| p.pid).collect(),
        _ => Vec::new(),
    })
}

fn daemon_kill(d: &mut RawDaemon, id: u64, pid: i32, sig: i32) -> Result<Value, String> {
    d.send(&ClientMessage::ProcKill {
        id: Some(id),
        pid,
        sig: Some(sig),
    })?;
    let frame = wait_raw_frame(
        d,
        Duration::from_millis(3000),
        |m| matches!(m, ServerMessage::ProcKillAck { id: Some(i), .. } if *i == id),
    )?;
    Ok(match frame {
        // `state` explícito (P1.4.4): el ack del agente trae el estado
        // final observado (gone/killed/zombie/alive); reconstruir el JSON
        // a mano con `..` lo tiraba y el lab reportaba "state=-" falso.
        ServerMessage::ProcKillAck {
            ok, error, state, ..
        } => json!({ "ok": ok, "error": error, "state": state }),
        _ => json!({}),
    })
}

fn find_pid_by_argv0(argv0: &str) -> Option<i32> {
    let entries = std::fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let pid: i32 = match name.to_string_lossy().parse() {
            Ok(p) => p,
            Err(_) => continue,
        };
        let Ok(cmdline) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
            continue;
        };
        let first = cmdline.split(|b| *b == 0).next().unwrap_or(&[] as &[u8]);
        if first == argv0.as_bytes() {
            return Some(pid);
        }
    }
    None
}

/// Mata el grupo de procesos completo de `pgid` (pid negativo). uProot
/// corre un par supervisor + tracer con el mismo cmdline; matar solo el hijo
/// directo deja el tracer huérfano (ppid=1) sosteniendo pipes heredados.
/// Requiere haber spawnneado el hijo con `process_group(0)` (pgid == pid).
fn kill_group(pgid: i32) {
    // SAFETY: `kill(-pgid, SIGKILL)` es la interfaz POSIX documentada para
    // señalar un grupo de procesos; si el grupo ya no existe el kernel
    // devuelve ESRCH (sin UB). El pgid viene de un hijo spawnneado con
    // `process_group(0)`, así que pgid == pid del hijo y no puede señalar
    // el grupo de otra sesión.
    unsafe {
        libc::kill(-pgid, libc::SIGKILL);
    }
}

/// Barrido de orphans del escenario uproot: pares supervisor+tracer de
/// corridas previas fallidas quedan con ppid=1 y sostienen pipes heredados.
/// Solo mata procesos cuyo cmdline contenga a la vez "uproot" y la ruta del
/// guest, o cuyo argv[0] sea exactamente la ruta del guest — nunca el propio
/// pid, nunca pid 1, y nunca procesos que solo tengan el string en argumentos
/// (p.ej. un shell que corra este comando).
fn sweep_killab_orphans(guest_path: &str) {
    let me = std::process::id() as i32;
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return;
    };
    for entry in entries.flatten() {
        let pid: i32 = match entry.file_name().to_string_lossy().parse() {
            Ok(p) => p,
            Err(_) => continue,
        };
        if pid == me || pid == 1 {
            continue;
        }
        let Ok(cmdline) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
            continue;
        };
        let argv0: &[u8] = cmdline.split(|b| *b == 0).next().unwrap_or(&[]);
        let text = String::from_utf8_lossy(&cmdline);
        let is_tracee = argv0 == guest_path.as_bytes();
        let is_supervisor = text.contains("uproot") && text.contains(guest_path);
        if is_tracee || is_supervisor {
            // SAFETY: pid leído de /proc en este mismo instante; ESRCH
            // (yuguló) se ignora. Misma interfaz POSIX que `kill_group`.
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
        }
    }
}

/// Lee hasta 20 líneas de la stderr del hijo CON deadline duro: si un
/// nieto sobreviviente (el tracer de uProot) sostiene el extremo de escritura
/// del pipe, `read_line` bloquea para siempre — exactamente lo que colgó la
/// primera versión de este escenario. El hilo lector puede quedar bloqueado
/// tras el deadline; la tool termina pocos instantes después y se lleva al
/// hilo consigo.
fn read_stderr(child: &mut std::process::Child, deadline_ms: u64) -> Vec<String> {
    use std::io::BufRead;
    let Some(stderr) = child.stderr.take() else {
        return Vec::new();
    };
    let (tx, rx) = sync_channel::<String>(64);
    std::thread::spawn(move || {
        let mut reader = std::io::BufReader::new(stderr);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(line.trim_end().to_string()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let mut lines = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(deadline_ms);
    while lines.len() < 20 && Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(l) => lines.push(l),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    lines
}

/// Escenario base: proceso propio `sleep 300`, kill vía daemon, muerte
/// verificada. Si el kill no funciona, cleanup directo para no dejar nada.
fn scenario_plain(
    d: &mut RawDaemon,
    interval_ms: u64,
    sig: i32,
    verify_ms: u64,
) -> Result<Value, String> {
    let mut target = Command::new("sleep")
        .arg("300")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn sleep: {e}"))?;
    let pid = target.id() as i32;
    let pids = watch_snapshot(d, 10, interval_ms)?;
    let in_snapshot = pids.contains(&pid);
    let kill = daemon_kill(d, 11, pid, sig).unwrap_or_else(|e| json!({ "ok": false, "error": e }));
    let death = poll_death(pid, Duration::from_millis(verify_ms), Some(&mut target));
    let gone = death["gone"].as_bool().unwrap_or(false);
    if !gone {
        let _ = target.kill();
        let _ = target.wait();
    }
    let ack_ok = kill["ok"].as_bool().unwrap_or(false);
    let ack_state = kill["state"].as_str().unwrap_or("");
    // P1.4.4: el ack debe reportar el estado final del objetivo. Para un
    // proceso vivo que recibe SIGTERM se espera `gone`; `killed` también
    // es éxito (el daemon escaló porque la señal fue ignorada), pero se
    // mide aparte.
    let state_ok = ack_state == "gone" || ack_state == "killed";
    let ok = in_snapshot && ack_ok && gone && state_ok;
    let verdict = if !in_snapshot {
        "ANOMALIA: el pid spawnneado por la tool no estuvo en el snapshot del daemon".to_owned()
    } else if !ack_ok {
        "FALLO: el daemon no pudo entregar la senal".to_owned()
    } else if !gone {
        "FALLO: ack ok pero el proceso persiste (zombie no reapado o senal ignorada)".to_owned()
    } else if !state_ok {
        format!(
            "FALLO: el proceso murio pero el ack reporto state={ack_state} (esperado gone|killed)"
        )
    } else {
        format!(
            "OK: el daemon vio el pid, entrego la senal, el proceso murio y el ack lo reporta (state={ack_state})"
        )
    };
    Ok(json!({
        "name": "plain",
        "ok": ok,
        "pid": pid,
        "in_snapshot": in_snapshot,
        "kill_ack": kill,
        "death": death,
        "sig": sig,
        "verdict": verdict,
    }))
}

/// Escenario ignoring (regresión P1.4.5): un objetivo con SIGTERM en
/// SIG_IGN (bash `trap '' TERM; exec sleep 300` — la disposición
/// ignorada sobrevive al `exec`) acepta la señal (kill(2) devuelve 0)
/// pero no muere. El daemon debe gastar el presupuesto completo de
/// observación, escalar a SIGKILL y reportar `killed`. Antes de P1.4.5
/// la guardia `sig < SIGKILL` (`15 < 9` = falsa) se saltaba la
/// escalada y reportaba `alive` en ~313 ms: el síntoma exacto de
/// tablet con el bash bajo uProot ("kill 11982: alive en 313 ms").
/// Nota medida 2026-12-22: un `sleep` SIGSTOPpeado NO sirve de
/// objetivo — la acción por defecto de SIGTERM lo mata igual
/// (state=gone en 56 ms); el objetivo real debe IGNORAR la señal.
fn scenario_stopped(
    d: &mut RawDaemon,
    interval_ms: u64,
    sig: i32,
    verify_ms: u64,
) -> Result<Value, String> {
    let mut target = Command::new("bash")
        .args(["-c", "trap '' TERM; exec sleep 300"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn objetivo que ignora SIGTERM: {e}"))?;
    let pid = target.id() as i32;
    std::thread::sleep(Duration::from_millis(150));
    let state_before = proc_state(pid).map(|c| c.to_string());
    let pids = watch_snapshot(d, 10, interval_ms)?;
    let in_snapshot = pids.contains(&pid);
    let t0 = Instant::now();
    let kill = daemon_kill(d, 31, pid, sig).unwrap_or_else(|e| json!({ "ok": false, "error": e }));
    let kill_ms = t0.elapsed().as_millis() as u64;
    let death = poll_death(pid, Duration::from_millis(verify_ms), Some(&mut target));
    let gone = death["gone"].as_bool().unwrap_or(false);
    if !gone {
        let _ = target.kill();
        let _ = target.wait();
    }
    let ack_ok = kill["ok"].as_bool().unwrap_or(false);
    let ack_state = kill["state"].as_str().unwrap_or("");
    // Con SIGTERM (default) se espera `killed`: la señal fue aceptada
    // pero ignorada (SIG_IGN) y el daemon debió escalar. Con `--sig 9`
    // la muerte es inmediata y el estado correcto es `gone`.
    let expected = if sig == 9 { "gone" } else { "killed" };
    let state_ok = ack_state == expected;
    // Sanity de la instrumentación: el primer presupuesto (300 ms, el
    // objetivo sobrevive SIGTERM) debe gastarse entero; el segundo
    // termina apenas muere (≈311 ms total medido). <290 ms delataría
    // una escalada sin observación. Lo que PRUEBA la escalada es el
    // estado: `killed` solo existe si el daemon mandó SIGKILL.
    let escalated_ok = sig == 9 || kill_ms >= 290;
    let ok = in_snapshot && ack_ok && gone && state_ok && escalated_ok;
    let verdict = if !in_snapshot {
        "ANOMALIA: el pid spawnneado no estuvo en el snapshot del daemon".to_owned()
    } else if !ack_ok {
        "FALLO: el daemon no pudo entregar la senal".to_owned()
    } else if !state_ok {
        format!(
            "FALLO: al objetivo que ignora SIGTERM se le reporto state={ack_state} (esperado {expected}: la escalada a SIGKILL no corrio — guardia P1.4.4 rota)"
        )
    } else if !escalated_ok {
        format!(
            "FALLO: state={expected} pero volvio en {kill_ms} ms (<290 ms: el presupuesto de observacion de SIGTERM no se gasto entero)"
        )
    } else if !gone {
        "FALLO: el ack dice muerto pero el proceso persiste".to_owned()
    } else {
        format!(
            "OK: el objetivo ignoro SIGTERM, el daemon gasto el presupuesto de observacion y escalo a SIGKILL (state={ack_state}, kill_ms={kill_ms})"
        )
    };
    Ok(json!({
        "name": "stopped",
        "ok": ok,
        "pid": pid,
        "in_snapshot": in_snapshot,
        "state_before": state_before,
        "kill_ack": kill,
        "kill_ms": kill_ms,
        "death": death,
        "sig": sig,
        "verdict": verdict,
    }))
}

/// Escenario zombie: el hijo de python muere y el padre NO lo reapienta →
/// estado Z persistente. Mide qué hace el daemon al pedille kill (el zombie
/// absorbe la señal: kill() devuelve 0) y confirma que solo desaparece cuando
/// el padre muere. Es la mecánica exacta detrás de "el bash que no muere".
fn scenario_zombie(d: &mut RawDaemon, interval_ms: u64, verify_ms: u64) -> Result<Value, String> {
    let script = "import os,sys,time\np=os.fork()\nif p==0:\n    os._exit(0)\nprint(p,flush=True)\ntime.sleep(300)\n";
    let mut parent = Command::new("python3")
        .args(["-c", script])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn python3: {e}"))?;
    let zombie_pid = {
        use std::io::BufRead;
        let mut line = String::new();
        let out = parent.stdout.take().ok_or("python3 sin stdout")?;
        let n = std::io::BufReader::new(out)
            .read_line(&mut line)
            .map_err(|e| format!("read pid zombie: {e}"))?;
        if n == 0 {
            return Err("python3 no imprimio el pid del hijo".to_string());
        }
        line.trim()
            .parse::<i32>()
            .map_err(|e| format!("pid invalido {line:?}: {e}"))?
    };
    std::thread::sleep(Duration::from_millis(400));
    let state_before = proc_state(zombie_pid).map(|c| c.to_string());
    let parent_pid = parent.id() as i32;
    let pids = watch_snapshot(d, 20, interval_ms)?;
    let in_snapshot = pids.contains(&zombie_pid);
    let kill =
        daemon_kill(d, 21, zombie_pid, 15).unwrap_or_else(|e| json!({ "ok": false, "error": e }));
    // El zombie no puede morir: su padre (python) vive y no lo reapienta.
    let death = poll_death(zombie_pid, Duration::from_millis(verify_ms), None);
    let survived = !death["gone"].as_bool().unwrap_or(false);
    // Cleanup: matar al padre → el zombie se reparenta a init y se reapienta.
    let _ = parent.kill();
    let _ = parent.wait();
    std::thread::sleep(Duration::from_millis(500));
    let reaped_after_parent_death = proc_state(zombie_pid).is_none();
    let ack_ok = kill["ok"].as_bool().unwrap_or(false);
    let ack_state = kill["state"].as_str().unwrap_or("");
    let was_zombie = state_before.as_deref() == Some("Z");
    // Regresión P1.4.4: el ack debe declarar el zombie observado
    // (state=zombie) — es el dato que la UI necesita para tratar la fila
    // como muerta aunque persista en /proc.
    let ack_said_zombie = ack_ok && ack_state == "zombie";
    let ok = was_zombie && ack_said_zombie && survived && reaped_after_parent_death;
    let verdict = if ok {
        "REPLICA+ACK: el zombie absorbe SIGTERM y el ack lo declara state=zombie (la UI puede tratarlo como muerto ya); la fila PERSISTE en /proc hasta que el padre lo reapienta — misma mecanica detras del 'bash que no muere'".to_owned()
    } else if !was_zombie {
        "ANOMALIA: el objetivo no estuvo en estado Z antes del kill".to_owned()
    } else {
        format!(
            "PARCIAL: zombie confirmado pero el ciclo no cerro (ack_state={ack_state}, survived={survived}, reaped={reaped_after_parent_death})"
        )
    };
    Ok(json!({
        "name": "zombie",
        "ok": ok,
        "pid": zombie_pid,
        "parent_pid": parent_pid,
        "state_before": state_before,
        "in_snapshot": in_snapshot,
        "kill_ack": kill,
        "death": death,
        "reaped_after_parent_death": reaped_after_parent_death,
        "verdict": verdict,
    }))
}

/// Escenario uProot: target estático bajo supervisión real de uProot
/// (los binarios dinámicos no pueden mapear libc en el proot anidado de
/// esta VM — hallazgo P1.4.0). Mide si la señal entregada por el daemon
/// mata al tracee y si el supervisor sale con `--kill-on-exit`.
fn scenario_uproot(
    d: &mut RawDaemon,
    work: &Path,
    interval_ms: u64,
    sig: i32,
    verify_ms: u64,
) -> Result<Value, String> {
    let rootfs = work.join("ubuntu");
    let uproot = work.join("bin").join("uproot");
    if !uproot.exists() {
        return Ok(json!({
            "name": "uproot",
            "skipped": true,
            "reason": format!("falta {} (corre `guest` primero)", uproot.display()),
        }));
    }
    if !rootfs.exists() {
        return Ok(json!({
            "name": "uproot",
            "skipped": true,
            "reason": format!("falta el rootfs {}", rootfs.display()),
        }));
    }
    let sleeper_src = work.join("killab-sleeper.c").to_path_buf();
    let sleeper_bin = work.join("killab-sleeper");
    std::fs::write(
        &sleeper_src,
        "int main(void){ for(;;){ sleep(60); } return 0; }\n",
    )
    .map_err(|e| format!("escribir {}: {e}", sleeper_src.display()))?;
    let cc = Command::new("gcc")
        .args(["-static", "-o"])
        .arg(&sleeper_bin)
        .arg(&sleeper_src)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("gcc no disponible: {e}"))?;
    if !cc.status.success() {
        let _ = std::fs::remove_file(&sleeper_src);
        return Ok(json!({
            "name": "uproot",
            "skipped": true,
            "reason": format!("gcc -static fallo: {}", String::from_utf8_lossy(&cc.stderr).trim()),
        }));
    }
    std::fs::copy(&sleeper_bin, rootfs.join("killab-sleeper"))
        .map_err(|e| format!("copiar al rootfs: {e}"))?;
    let guest_path = "/killab-sleeper";
    // Limpiar pares supervisor+tracer huérfanos de corridas previas
    // (quedan con ppid=1 y sostienen pipes heredados).
    sweep_killab_orphans(guest_path);
    use std::os::unix::process::CommandExt;
    let mut sup = Command::new(&uproot)
        .args([
            "-r",
            rootfs.to_str().ok_or("rootfs path no UTF-8")?,
            "--kill-on-exit",
            "-0",
            "--",
            guest_path,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        // Grupo de procesos nuevo: uProot spawnea un par supervisor+tracer
        // con el mismo cmdline; matar solo el hijo directo deja el tracer
        // vivo como orphan. Con pgid == pid, `kill_group` baja al par entero.
        .process_group(0)
        .spawn()
        .map_err(|e| format!("spawn uproot: {e}"))?;
    let sup_pid = sup.id() as i32;
    // El tracee aparece en /proc con argv[0] == guest_path (el cmdline del
    // supervisor lo tiene como argumento posterior; argv[0] exacto desempata).
    let mut tracee = None;
    let deadline = Instant::now() + Duration::from_millis(4000);
    while Instant::now() < deadline {
        if let Some(pid) = find_pid_by_argv0(guest_path) {
            tracee = Some(pid);
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let Some(tracee_pid) = tracee else {
        kill_group(sup_pid);
        let _ = sup.wait();
        let stderr_tail = read_stderr(&mut sup, 1500);
        return Ok(json!({
            "name": "uproot",
            "skipped": true,
            "reason": "el tracee no aparecio en /proc: el proot anidado de esta VM no puede ejecutar el binario del guest (mismo bloqueo estructural que el abort SIGPIPE de P1.4.0). El par supervisor+tracer de uProot si corre; se limpiaron con kill_group",
            "supervisor_stderr": stderr_tail,
        }));
    };
    let pids = watch_snapshot(d, 30, interval_ms)?;
    let in_snapshot = pids.contains(&tracee_pid);
    let kill =
        daemon_kill(d, 31, tracee_pid, sig).unwrap_or_else(|e| json!({ "ok": false, "error": e }));
    let death = poll_death(tracee_pid, Duration::from_millis(verify_ms), None);
    let gone = death["gone"].as_bool().unwrap_or(false);
    // ¿El supervisor sale con --kill-on-exit? (try_wait lo reapienta al salir)
    let mut sup_gone = false;
    let deadline = Instant::now() + Duration::from_millis(2500);
    while Instant::now() < deadline {
        match sup.try_wait() {
            Ok(Some(_)) | Err(_) => {
                sup_gone = true;
                break;
            }
            Ok(None) => {}
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Cleanup final: bajar el grupo completo (aunque el supervisor haya
    // salido, el tracer podría seguir vivo). Si el grupo ya está vacío,
    // `kill(-pgid)` devuelve ESRCH — inofensivo.
    kill_group(sup_pid);
    let _ = sup.wait();
    let ack_ok = kill["ok"].as_bool().unwrap_or(false);
    let verdict = if in_snapshot && ack_ok && gone && sup_gone {
        "OK: senal entregada al tracee bajo supervision uProot, murio y el supervisor salio (--kill-on-exit)"
    } else if in_snapshot && ack_ok && gone && !sup_gone {
        "PARCIAL: el tracee murio pero el supervisor NO salio"
    } else if in_snapshot && ack_ok && !gone {
        "FALLO: ack ok pero el tracee persiste bajo supervision uProot"
    } else {
        "FALLO: traza incompleta (ver metricas)"
    };
    Ok(json!({
        "name": "uproot",
        "ok": in_snapshot && ack_ok && gone && sup_gone,
        "tracee_pid": tracee_pid,
        "supervisor_pid": sup_pid,
        "in_snapshot": in_snapshot,
        "kill_ack": kill,
        "death": death,
        "supervisor_gone": sup_gone,
        "sig": sig,
        "verdict": verdict,
    }))
}

fn payload_daemon(work: &Path, watch_ms: u64, interval_ms: u64) -> Result<Value, String> {
    let dirs = WorkDirs::new(work.to_path_buf());
    let agent = arpia_engine::infra::agent_asset::ensure_agent_binary(&dirs.store())
        .map_err(|e| format!("agent asset: {e}"))?;
    let mut d = RawDaemon::spawn(&agent)?;
    let hello = daemon_hello(&mut d)?;
    let mut watch = Value::Null;
    if watch_ms > 0 {
        d.send(&ClientMessage::ProcWatch {
            id: Some(2),
            interval_ms,
            include_cpu: true,
            include_mem: true,
        })?;
        let frame = wait_raw_frame(&d, Duration::from_millis(5000), |m| {
            matches!(m, ServerMessage::ProcSnapshot { id: Some(2), .. })
        })?;
        let (count, top, ts, mut memory, mut stats) = match frame {
            ServerMessage::ProcSnapshot {
                ts,
                processes,
                memory,
                stats,
                ..
            } => {
                let count = processes.len();
                let mut procs: Vec<&ProcessInfo> = processes.iter().collect();
                procs.sort_by_key(|p| std::cmp::Reverse(p.mem_rss_kb.unwrap_or(0)));
                let top: Vec<Value> = procs
                    .iter()
                    .take(12)
                    .map(|p| {
                        json!({
                            "pid": p.pid,
                            "name": p.name,
                            "state": p.state.to_string(),
                            "rss_kb": p.mem_rss_kb,
                            "cpu_pct": p.cpu_pct,
                        })
                    })
                    .collect();
                (count, top, ts, memory, stats)
            }
            _ => (0usize, Vec::new(), 0u64, None, None),
        };
        let deadline = Instant::now() + Duration::from_millis(watch_ms);
        let mut deltas = 0u64;
        let mut upserts = 0u64;
        let mut removals = 0u64;
        let mut last_removals: Vec<i32> = Vec::new();
        let mut window_error = Value::Null;
        while Instant::now() < deadline {
            match d.recv(Duration::from_millis(100)) {
                Ok(RawIn::Frame(ServerMessage::ProcDelta {
                    upserts: u,
                    removals: r,
                    memory: m,
                    stats: s,
                    ..
                })) => {
                    if m.is_some() {
                        memory = m;
                    }
                    if s.is_some() {
                        stats = s;
                    }
                    deltas += 1;
                    upserts += u.len() as u64;
                    removals += r.len() as u64;
                    if !r.is_empty() {
                        last_removals = r.clone();
                    }
                }
                Ok(RawIn::Frame(_)) => {}
                Ok(RawIn::Eof) => {
                    window_error = json!("daemon EOF durante la ventana");
                    break;
                }
                Ok(RawIn::Io(e)) => {
                    window_error = json!(e);
                    break;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        watch = json!({
            "interval_ms": interval_ms,
            "snapshot_ts": ts,
            "snapshot_count": count,
            "top_by_rss": top,
            "guest_memory": memory,
            "guest_stats": stats,
            "delta_frames": deltas,
            "upsert_events": upserts,
            "removal_events": removals,
            "last_removals": last_removals,
            "window_error": window_error,
        });
    }
    let stderr_tail = d.stderr_tail();
    d.shutdown();
    Ok(json!({
        "mode": "host-direct",
        "agent": agent.display().to_string(),
        "hello": hello,
        "watch": watch,
        "daemon_stderr_tail": stderr_tail,
    }))
}

/// Snapshot de CPU del host como JSON (mismo contrato que
/// `PanelReport.host.cpu`: fuente, nota, clústeres y pct por núcleo).
fn cpu_snapshot_json(snapshot: &HostCpuSnapshot) -> Value {
    let mut big = 0usize;
    let mut mid = 0usize;
    let mut little = 0usize;
    let mut unknown = 0usize;
    for core in &snapshot.cores {
        match core.cluster {
            arpia_engine::services::host_probe::CpuCluster::Big => big += 1,
            arpia_engine::services::host_probe::CpuCluster::Mid => mid += 1,
            arpia_engine::services::host_probe::CpuCluster::Little => little += 1,
            arpia_engine::services::host_probe::CpuCluster::Unknown => unknown += 1,
        }
    }
    let pcts: Vec<f32> = snapshot.cores.iter().filter_map(|c| c.pct).collect();
    let round1 = |value: f32| (f64::from(value) * 10.0).round() / 10.0;
    let avg = (!pcts.is_empty()).then(|| {
        let mean = pcts.iter().sum::<f32>() / pcts.len() as f32;
        round1(mean)
    });
    json!({
        "source": snapshot.source.as_str(),
        "source_label": snapshot.source.label(),
        "note": snapshot.note,
        "core_count": snapshot.cores.len(),
        "avg_pct": avg,
        "clusters": {
            "big": big,
            "mid": mid,
            "little": little,
            "unknown": unknown,
        },
        "cores": snapshot
            .cores
            .iter()
            .map(|core| json!({
                "id": core.id,
                "pct": core.pct.map(round1),
                "cluster": core.cluster.as_str(),
            }))
            .collect::<Vec<_>>(),
    })
}

/// Pide un `GuestStats` fresco al agente real (host-direct, sin uProot) para
/// probar el fallback de CPU del host sin depender de la tablet.
fn daemon_guest_stats(work: &Path, interval_ms: u64) -> Result<GuestStats, String> {
    let dirs = WorkDirs::new(work.to_path_buf());
    let agent = lab_agent(&dirs)?;
    let mut d = RawDaemon::spawn(&agent)?;
    let _ = daemon_hello(&mut d)?;
    d.send(&ClientMessage::ProcWatch {
        id: Some(77),
        interval_ms,
        include_cpu: true,
        include_mem: false,
    })?;
    // El primer snapshot puede no traer `per_core_pct` (aún no hay delta);
    // esperamos hasta un delta con porcentajes por núcleo, como el feed real.
    let deadline = Instant::now() + Duration::from_millis(5000);
    let mut latest: Option<GuestStats> = None;
    while Instant::now() < deadline {
        match d.recv(Duration::from_millis(100)) {
            Ok(RawIn::Frame(ServerMessage::ProcSnapshot {
                stats: Some(stats), ..
            }))
            | Ok(RawIn::Frame(ServerMessage::ProcDelta {
                stats: Some(stats), ..
            })) => {
                if !stats.per_core_pct.is_empty() {
                    d.shutdown();
                    return Ok(stats);
                }
                latest = Some(stats);
            }
            Ok(RawIn::Eof) | Ok(RawIn::Io(_)) => break,
            Ok(RawIn::Frame(_)) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    d.shutdown();
    latest.ok_or_else(|| "el agente no envió GuestStats con per_core_pct".to_string())
}

fn thermal_snapshot_json(thermal: &ThermalSnapshot) -> Value {
    json!({
        "hottest_c": thermal.hottest_c,
        "hottest_zone": thermal.hottest_zone,
        "battery_temp_c": thermal.battery_temp_c,
        "reading_c": thermal.reading_c(),
        "reading_zone": thermal.reading_zone(),
        "level": thermal.level().map(|l| l.as_str()),
        "android_status": thermal.android_status.map(|s| s.as_str()),
        "android_thermal_pressure": thermal.android_thermal_pressure,
        "note": thermal.note,
        "zones": thermal
            .zones
            .iter()
            .map(|z| json!({ "name": z.name, "temp_c": z.temp_c }))
            .collect::<Vec<_>>(),
    })
}

fn payload_host_thermal() -> Result<Value, String> {
    let device = sample_host_device();
    let host = sample_host(&device, now_ms());
    Ok(json!({
        "mode": "host-thermal",
        "sampled_at_ms": host.sampled_at_ms,
        "target": if cfg!(target_os = "android") { "android" } else { "host" },
        "thermal": thermal_snapshot_json(&host.thermal),
        "battery": host.battery.as_ref().map(|b| json!({
            "capacity_pct": b.capacity_pct,
            "status": b.status,
            "temp_c": b.temp_c,
            "voltage_v": b.voltage_v,
            "power_w": b.power_w,
        })),
    }))
}

fn payload_host_cpu(work: &Path, sample_ms: u64, use_guest: bool) -> Result<Value, String> {
    let interval = sample_ms.clamp(200, 5000);
    let mut sampler = HostCpuSampler::new();
    let _ = sampler.sample(None);
    // `/proc/stat` puede tardar en mover los contadores (VM/contenedor):
    // reintenta el delta hasta tres ventanas, igual que el monitor del panel.
    let mut direct = HostCpuSnapshot::default();
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(interval));
        direct = sampler.sample(None);
        if direct.cores.iter().any(|core| core.pct.is_some()) {
            break;
        }
    }
    let guest_fallback = if use_guest {
        let stats = daemon_guest_stats(work, interval)?;
        let mut guest_sampler = HostCpuSampler::new();
        guest_sampler
            .sample_guest(&stats)
            .map(|snapshot| cpu_snapshot_json(&snapshot))
    } else {
        None
    };
    Ok(json!({
        "mode": "host-cpu",
        "sample_ms": interval,
        "direct": cpu_snapshot_json(&direct),
        "guest_fallback": guest_fallback,
    }))
}

#[cfg(feature = "lab-sysinfo")]
fn payload_host_sysinfo(sample_ms: u64) -> Result<Value, String> {
    use sysinfo::{
        Components, CpuRefreshKind, Disks, MemoryRefreshKind, Networks, ProcessesToUpdate,
        RefreshKind, System,
    };

    let interval = sample_ms.clamp(200, 5000);
    let pid = std::process::id();
    let rss_kb = || proc_rss_kb(pid).unwrap_or(0);
    let round_ms = |d: Duration| (d.as_secs_f64() * 100_000.0).round() / 100.0;
    let round1 = |v: f32| (f64::from(v) * 10.0).round() / 10.0;

    let rss_before = rss_kb();
    let t = Instant::now();
    let mut sys = System::new_with_specifics(
        RefreshKind::nothing()
            .with_memory(MemoryRefreshKind::everything())
            .with_cpu(CpuRefreshKind::nothing().with_usage()),
    )
    .map_err(|e| format!("sysinfo System: {e}"))?;
    let system_init_ms = round_ms(t.elapsed());
    let rss_after_system = rss_kb();

    // Paridad de CPU: sysinfo y HostCpuSampler al mismo ritmo, con los
    // reintentos del panel porque /proc/stat puede mover contadores a saltos.
    let mut host_sampler = HostCpuSampler::new();
    let _ = host_sampler.sample(None);
    let mut host_snapshot = HostCpuSnapshot::default();
    let mut cpu_refresh_ms = 0.0;
    let mut cpu_rounds = 0u32;
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(interval));
        let t = Instant::now();
        sys.refresh_cpu_usage();
        cpu_refresh_ms = round_ms(t.elapsed());
        host_snapshot = host_sampler.sample(None);
        cpu_rounds += 1;
        let sysinfo_seen =
            sys.global_cpu_usage() > 0.0 || sys.cpus().iter().any(|cpu| cpu.usage() > 0.0);
        let host_seen = host_snapshot.cores.iter().any(|core| core.pct.is_some());
        if sysinfo_seen && host_seen {
            break;
        }
    }
    let host_pcts: Vec<f32> = host_snapshot
        .cores
        .iter()
        .filter_map(|core| core.pct)
        .collect();
    let host_probe_avg_pct = (!host_pcts.is_empty()).then(|| {
        let mean = host_pcts.iter().sum::<f32>() / host_pcts.len() as f32;
        round1(mean)
    });
    let first_cpu = sys.cpus().first();
    let cpu = json!({
        "refresh_ms": cpu_refresh_ms,
        "rounds": cpu_rounds,
        "global_pct": round1(sys.global_cpu_usage()),
        "host_probe_avg_pct": host_probe_avg_pct,
        "host_probe_cores": host_pcts.iter().copied().map(round1).collect::<Vec<_>>(),
        "core_count": sys.cpus().len(),
        "brand": first_cpu.map(|cpu| cpu.brand().to_owned()),
        "vendor": first_cpu.map(|cpu| cpu.vendor_id().to_owned()),
        "max_freq_mhz": sys.cpus().iter().map(|cpu| cpu.frequency()).max().unwrap_or(0),
        "cores": sys
            .cpus()
            .iter()
            .enumerate()
            .map(|(id, cpu)| json!({
                "id": id,
                "pct": round1(cpu.usage()),
                "freq_mhz": cpu.frequency(),
            }))
            .collect::<Vec<_>>(),
    });
    let cgroup = sys.cgroup_limits().map(|limits| {
        json!({
            "total_memory": limits.total_memory,
            "free_memory": limits.free_memory,
            "free_swap": limits.free_swap,
            "rss": limits.rss,
        })
    });
    let load_avg = System::load_average()
        .map(|load| json!({ "one": load.one, "five": load.five, "fifteen": load.fifteen }))
        .ok();
    let system = json!({
        "init_ms": system_init_ms,
        "rss_delta_kb": rss_after_system.saturating_sub(rss_before),
        "mem_total": sys.total_memory(),
        "mem_available": sys.available_memory(),
        "mem_used": sys.used_memory(),
        "swap_total": sys.total_swap(),
        "swap_used": sys.used_swap(),
        "cgroup": cgroup,
        "load_avg": load_avg,
        "uptime_s": System::uptime().ok(),
        "name": System::name().ok(),
        "os_version": System::os_version().ok(),
        "kernel_version": System::kernel_version().ok(),
        "long_os_version": System::long_os_version().ok(),
        "host_name": System::host_name().ok(),
        "physical_cores": System::physical_core_count().ok(),
        "cpu": cpu,
    });

    let rss_components = rss_kb();
    let t = Instant::now();
    let mut components =
        Components::new_with_refreshed_list().map_err(|e| format!("sysinfo Components: {e}"))?;
    let components_init_ms = round_ms(t.elapsed());
    let t = Instant::now();
    components.refresh(true);
    let components_refresh_ms = round_ms(t.elapsed());
    let component_items: Vec<Value> = components
        .iter()
        .map(|c| {
            json!({
                "label": c.label(),
                "temp_c": c.temperature().map(f64::from),
                "max_c": c.max().map(f64::from),
                "critical_c": c.critical().map(f64::from),
            })
        })
        .collect();
    let components_json = json!({
        "init_ms": components_init_ms,
        "refresh_ms": components_refresh_ms,
        "count": component_items.len(),
        "rss_delta_kb": rss_kb().saturating_sub(rss_components),
        "items": component_items,
    });

    let rss_disks = rss_kb();
    let t = Instant::now();
    let mut disks = Disks::new_with_refreshed_list().map_err(|e| format!("sysinfo Disks: {e}"))?;
    let disks_init_ms = round_ms(t.elapsed());
    let t = Instant::now();
    disks.refresh(true);
    let disks_refresh_ms = round_ms(t.elapsed());
    let disk_items: Vec<Value> = disks
        .iter()
        .filter(|d| d.total_space() > 0)
        .take(16)
        .map(|d| {
            json!({
                "mount": d.mount_point().display().to_string(),
                "name": d.name().to_string_lossy(),
                "fs": d.file_system().to_string_lossy(),
                "total": d.total_space(),
                "available": d.available_space(),
                "removable": d.is_removable(),
                "read_only": d.is_read_only(),
            })
        })
        .collect();
    let disks_json = json!({
        "init_ms": disks_init_ms,
        "refresh_ms": disks_refresh_ms,
        "mount_count": disks.len(),
        "rss_delta_kb": rss_kb().saturating_sub(rss_disks),
        "items": disk_items,
    });

    let rss_networks = rss_kb();
    let t = Instant::now();
    let mut networks =
        Networks::new_with_refreshed_list().map_err(|e| format!("sysinfo Networks: {e}"))?;
    let networks_init_ms = round_ms(t.elapsed());
    std::thread::sleep(Duration::from_millis(interval));
    let t = Instant::now();
    networks.refresh(true);
    let networks_refresh_ms = round_ms(t.elapsed());
    let network_items: Vec<Value> = networks
        .iter()
        .map(|(name, net)| {
            json!({
                "name": name.to_string_lossy(),
                "rx_delta": net.received(),
                "tx_delta": net.transmitted(),
                "rx_total": net.total_received(),
                "tx_total": net.total_transmitted(),
                "link_speed_bps": net.transmit_link_speed(),
                "state": format!("{:?}", net.operational_state()),
                "ips": net.ip_networks().len(),
                "mac": net.mac_address().to_string(),
            })
        })
        .collect();
    let networks_json = json!({
        "init_ms": networks_init_ms,
        "refresh_ms": networks_refresh_ms,
        "count": network_items.len(),
        "rss_delta_kb": rss_kb().saturating_sub(rss_networks),
        "items": network_items,
    });

    let rss_processes = rss_kb();
    let t = Instant::now();
    let process_count = sys.refresh_processes(ProcessesToUpdate::All, true);
    let processes_refresh_ms = round_ms(t.elapsed());
    let mut top: Vec<_> = sys.processes().values().collect();
    top.sort_by_key(|p| std::cmp::Reverse(p.memory()));
    let process_items: Vec<Value> = top
        .iter()
        .take(3)
        .map(|p| {
            json!({
                "pid": p.pid().as_u32(),
                "name": p.name().to_string_lossy(),
                "mem_kb": p.memory() / 1024,
                "cpu_pct": round1(p.cpu_usage()),
            })
        })
        .collect();
    let processes_json = json!({
        "refresh_ms": processes_refresh_ms,
        "count": process_count,
        "rss_delta_kb": rss_kb().saturating_sub(rss_processes),
        "top": process_items,
    });

    let rss_end = rss_kb();
    Ok(json!({
        "mode": "host-sysinfo",
        "sample_ms": interval,
        "rss_before_kb": rss_before,
        "rss_end_kb": rss_end,
        "rss_delta_kb": rss_end.saturating_sub(rss_before),
        "system": system,
        "components": components_json,
        "networks": networks_json,
        "disks": disks_json,
        "processes": processes_json,
    }))
}

#[cfg(not(feature = "lab-sysinfo"))]
fn payload_host_sysinfo(_sample_ms: u64) -> Result<Value, String> {
    Err("host-sysinfo requiere build con --features lab-sysinfo (solo laboratorio)".to_string())
}

fn payload_kill_lab(
    work: &Path,
    only: Option<&str>,
    interval_ms: u64,
    sig: i32,
    verify_ms: u64,
) -> Result<Value, String> {
    let dirs = WorkDirs::new(work.to_path_buf());
    let agent = arpia_engine::infra::agent_asset::ensure_agent_binary(&dirs.store())
        .map_err(|e| format!("agent asset: {e}"))?;
    let mut d = RawDaemon::spawn(&agent)?;
    let hello = daemon_hello(&mut d)?;
    let mut scenarios: Vec<Value> = Vec::new();
    let want = |name: &str| only.map(|o| o == name).unwrap_or(true);
    if want("plain") {
        scenarios.push(match scenario_plain(&mut d, interval_ms, sig, verify_ms) {
            Ok(v) => v,
            Err(e) => json!({ "name": "plain", "error": e }),
        });
    }
    if want("stopped") {
        scenarios.push(
            match scenario_stopped(&mut d, interval_ms, sig, verify_ms) {
                Ok(v) => v,
                Err(e) => json!({ "name": "stopped", "error": e }),
            },
        );
    }
    if want("zombie") {
        scenarios.push(match scenario_zombie(&mut d, interval_ms, verify_ms) {
            Ok(v) => v,
            Err(e) => json!({ "name": "zombie", "error": e }),
        });
    }
    if want("uproot") {
        scenarios.push(
            match scenario_uproot(&mut d, work, interval_ms, sig, verify_ms) {
                Ok(v) => v,
                Err(e) => json!({ "name": "uproot", "error": e }),
            },
        );
    }
    let stderr_tail = d.stderr_tail();
    d.shutdown();
    let all_ok = scenarios
        .iter()
        .all(|s| s["ok"].as_bool().unwrap_or(false) || s["skipped"].as_bool().unwrap_or(false));
    let mut summary: Vec<Value> = Vec::new();
    for s in &scenarios {
        summary.push(json!({
            "name": s["name"],
            "ok": s["ok"],
            "skipped": s["skipped"],
            "verdict": s["verdict"],
        }));
    }
    Ok(json!({
        "mode": "kill-lab host-direct",
        "agent": agent.display().to_string(),
        "hello": hello,
        "scenarios": scenarios,
        "summary": summary,
        "all_ok": all_ok,
        "daemon_stderr_tail": stderr_tail,
    }))
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Fase 2 (P1.4.2): watch — espejo vivo a nivel de protocolo (los mismos
// deltas que consume la UI) y sim — el servicio REAL de la app (ProcFeed)
// sobre el transporte host-direct. Ambos acotados por --wait-ms;
// --json/--save para el experimento espejo tablet (mismo dispositivo: la
// app abre allá, el /proc se espejea aquí).
// ---------------------------------------------------------------------------

/// Contadores sobre filas `(nombre, rss_kb)`: total, ΣRSS y ΣRSS por
/// clase — la misma [`classify`] que usa `procs` (atribución P1.4.2).
fn summarize_names(
    rows: impl Iterator<Item = (String, Option<u64>)>,
) -> (usize, u64, BTreeMap<&'static str, u64>) {
    let mut count = 0usize;
    let mut total_rss_kb = 0u64;
    let mut by_class: BTreeMap<&'static str, u64> = BTreeMap::new();
    for (name, rss) in rows {
        count += 1;
        let rss = rss.unwrap_or(0);
        total_rss_kb += rss;
        *by_class.entry(classify(&name, "")).or_insert(0) += rss;
    }
    (count, total_rss_kb, by_class)
}

/// La derivación de identidad del agente (`agent/src/identity.rs`) aplicada
/// al `/etc/os-release` del host: `ID-VERSION_CODENAME-arch` o
/// `"unknown-unknown"`. El handshake de [`arpia_engine::infra::agent`]
/// compara el manifest contra el `hello_ack` del agente, así que el key del
/// manifest del work-dir de la herramienta debe derivarse igual.
fn host_identity() -> String {
    let content = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let mut id: Option<String> = None;
    let mut codename: Option<String> = None;
    for line in content.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"').trim_matches('\'');
        match key.trim() {
            "ID" if !value.is_empty() => id = Some(value.to_owned()),
            "VERSION_CODENAME" if !value.is_empty() => codename = Some(value.to_owned()),
            _ => {}
        }
    }
    match (id, codename) {
        (Some(i), Some(c)) => format!("{i}-{c}-{}", std::env::consts::ARCH),
        _ => "unknown-unknown".to_owned(),
    }
}

/// Materializa un `store/manifest.json` mínimo para el work-dir de la
/// herramienta (en el entorno real lo escribe el `prepare` de la app). Sin
/// manifest, `prereq_config` de ProcFeed degrada el feed y `sim` no arranca.
fn ensure_tool_manifest(work: &Path) -> Result<(), String> {
    use arpia_core::store::{
        CompatibilityKey, MANIFEST_SCHEMA, RustToolchain, StoreManifest, StorePaths, Toolchains,
    };
    use arpia_engine::infra::store_layout;
    let dirs = WorkDirs::new(work.to_path_buf());
    if store_layout::read_manifest(&dirs).is_ok() {
        return Ok(());
    }
    let key = host_identity();
    let manifest = StoreManifest {
        schema: MANIFEST_SCHEMA,
        compatibility_key: CompatibilityKey::parse(&key)
            .map_err(|e| format!("compatibility key '{key}': {e}"))?,
        toolchains: Toolchains {
            rust: RustToolchain {
                channel: "stable".to_owned(),
                path: "/opt/arpia/store/toolchains/rust".to_owned(),
            },
        },
        paths: StorePaths {
            cargo_home: "/opt/arpia/store/cargo".to_owned(),
            rustup_home: "/opt/arpia/store/rustup".to_owned(),
            bin: "/opt/arpia/store/bin".to_owned(),
        },
    };
    store_layout::write_manifest(&dirs, &manifest)
        .map_err(|e| format!("escribir manifest: {e}"))?;
    Ok(())
}

/// Un frame ANSI de `watch`: home + clear, cabecera con contadores, línea
/// de clases y las 24 filas mayores por RSS. Solo se llama con TTY.
fn render_watch_frame(
    table: &BTreeMap<i32, ProcessInfo>,
    memory: Option<GuestMemory>,
    stats: Option<&GuestStats>,
    delta_frames: u64,
    upsert_events: u64,
    removal_events: u64,
    out: &mut impl std::io::Write,
) -> std::io::Result<()> {
    let rows: Vec<&ProcessInfo> = rows_by_rss_desc(table);
    let (count, total_rss_kb, by_class) = {
        let owned: Vec<(String, Option<u64>)> = rows
            .iter()
            .map(|p| (p.name.clone(), p.mem_rss_kb))
            .collect();
        summarize_names(owned.into_iter())
    };
    let mut classes: Vec<(&'static str, u64)> = by_class.into_iter().collect();
    classes.sort_by_key(|(_, v)| std::cmp::Reverse(*v));
    let class_str: Vec<String> = classes
        .iter()
        .map(|(c, v)| format!("{c}: {:.1} MiB", *v as f64 / 1024.0))
        .collect();
    let mut s = String::new();
    s.push_str("\x1b[H\x1b[2J");
    s.push_str(&format!(
        "arpia watch (host-direct) — {} procs · ΣRSS {:.1} MiB · {} deltas (+{}/-{})\n",
        count,
        total_rss_kb as f64 / 1024.0,
        delta_frames,
        upsert_events,
        removal_events
    ));
    s.push_str(&format!("classes: {}\n", class_str.join("  ")));
    match memory {
        Some(m) => s.push_str(&format!(
            "RAM guest: {:.1} MiB disponibles de {:.1} MiB ({:.0} % en uso)\n",
            m.available_kb as f64 / 1024.0,
            m.total_kb as f64 / 1024.0,
            (1.0 - m.available_kb as f64 / m.total_kb as f64) * 100.0
        )),
        None => s.push_str("RAM guest: sin lectura de /proc/meminfo\n"),
    }
    match stats {
        Some(st) => {
            let cpu = st
                .cpu_pct
                .map(|c| format!("{c:.1} %"))
                .unwrap_or_else(|| "–".into());
            let load = st
                .load_avg
                .map(|[a, b, c]| format!("{a:.2} {b:.2} {c:.2}"))
                .unwrap_or_else(|| "–".into());
            let mhz = st
                .cpu_mhz
                .map(|m| format!("{m:.0} MHz"))
                .unwrap_or_else(|| "–".into());
            let cores: Vec<String> = st
                .per_core_pct
                .iter()
                .enumerate()
                .map(|(i, p)| format!("c{i} {p:.0}%"))
                .collect();
            s.push_str(&format!(
                "CPU guest: {cpu} ({}/{} núcleos @ {mhz}) · load {load}{}\n",
                st.per_core_pct.len(),
                st.core_count,
                if cores.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", cores.join(" "))
                }
            ));
        }
        None => s.push_str("CPU guest: sin lectura de /proc/stat\n"),
    }
    s.push_str(&format!(
        "{:>7} {:<16} {:<2} {:>6} {:>8} {:<7}\n",
        "PID", "NAME", "ST", "CPU%", "RSS_MiB", "CLASS"
    ));
    for p in rows.iter().take(24) {
        s.push_str(&format!(
            "{:>7} {:<16} {:<2} {:>6} {:>8} {:<7}\n",
            p.pid,
            truncate(&p.name, 16),
            p.state.to_string(),
            p.cpu_pct
                .map(|c| format!("{c:.1}"))
                .unwrap_or_else(|| "-".into()),
            p.mem_rss_kb
                .map(|k| format!("{:.1}", k as f64 / 1024.0))
                .unwrap_or_else(|| "-".into()),
            classify(&p.name, "")
        ));
    }
    if rows.len() > 24 {
        s.push_str(&format!("… {} filas más\n", rows.len() - 24));
    }
    write!(out, "{s}")?;
    out.flush()
}

/// Las filas de la tabla como referencias ordenadas por RSS desc (helper
/// compartido por el render vivo).
fn rows_by_rss_desc(table: &BTreeMap<i32, ProcessInfo>) -> Vec<&ProcessInfo> {
    let mut rows: Vec<&ProcessInfo> = table.values().collect();
    rows.sort_by_key(|p| std::cmp::Reverse(p.mem_rss_kb.unwrap_or(0)));
    rows
}

/// `cpu-burn [--wait-ms N] [--json] [--save F]`: regresión P1.4.6 — el
/// agente debe reportar el CPU% real de un quemador en **user-mode puro**
/// (`sh -c 'while :; do :; done'`, el perfil de rustc/cargo en la tablet).
/// Antes del fix, `procfs.rs` leía `stime+cutime` en vez de `utime+stime`
/// (off-by-one de tokens tras el estado): un quemador user-mode puro
/// aparecía en ~0 % y los padres de hijos CPU-bound recibían picos
/// falsos al reaparlos (`cutime`). Ojo con el quemador: `yes >/dev/null`
/// NO sirve — quema system-time (syscalls de write) y enmascara el bug
/// (medido 2026-12-22: el lector roto aún reportaba ~81 %).
fn payload_cpu_burn(work: &Path, wait_ms: u64) -> Result<Value, String> {
    let dirs = WorkDirs::new(work.to_path_buf());
    let agent = arpia_engine::infra::agent_asset::ensure_agent_binary(&dirs.store())
        .map_err(|e| format!("agent asset: {e}"))?;
    let mut d = RawDaemon::spawn(&agent)?;
    let hello = daemon_hello(&mut d)?;
    let mut burner = Command::new("sh")
        .args(["-c", "while :; do :; done"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn quemador: {e}"))?;
    let pid = burner.id() as i32;
    d.send(&ClientMessage::ProcWatch {
        id: Some(3),
        interval_ms: 300,
        include_cpu: true,
        include_mem: false,
    })?;
    let deadline = Instant::now() + Duration::from_millis(wait_ms);
    let mut max_cpu = 0.0f64;
    let mut samples = 0u32;
    let mut window_error = Value::Null;
    while Instant::now() < deadline {
        match d.recv(Duration::from_millis(60)) {
            Ok(RawIn::Frame(ServerMessage::ProcDelta { upserts, .. })) => {
                for p in upserts {
                    if p.pid == pid
                        && let Some(c) = p.cpu_pct
                    {
                        samples += 1;
                        if c > max_cpu {
                            max_cpu = c;
                        }
                    }
                }
            }
            Ok(RawIn::Frame(_)) => {}
            Ok(RawIn::Eof) => {
                window_error = json!("daemon EOF durante la ventana");
                break;
            }
            Ok(RawIn::Io(e)) => {
                window_error = json!(e);
                break;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                window_error = json!("canal del daemon desconectado");
                break;
            }
        }
    }
    let _ = burner.kill();
    let _ = burner.wait();
    d.shutdown();
    let ok = samples > 0 && max_cpu > 50.0;
    let verdict = if window_error != Value::Null {
        format!("FALLO: ventana de watch rota: {window_error}")
    } else if samples == 0 {
        "FALLO: el quemador no tuvo upserts con cpu_pct en la ventana".to_owned()
    } else if !ok {
        format!(
            "FALLO: max_cpu={max_cpu:.1}% (<=50%): el agente no ve el CPU del quemador — off-by-one de procfs (lee stime+cutime)"
        )
    } else {
        format!(
            "OK: el quemador user-mode reporta {max_cpu:.1}% (umbral >50%; el agente lee utime+stime de /proc)"
        )
    };
    Ok(json!({
        "name": "cpu-burn",
        "ok": ok,
        "pid": pid,
        "wait_ms": wait_ms,
        "samples": samples,
        "max_cpu_pct": max_cpu,
        "hello": hello,
        "window_error": window_error,
        "verdict": verdict,
    }))
}

/// `exec-lab [--json] [--save F]`: laboratorio de regresión — dos casos
/// contra el daemon real (host-direct, sin uProot):
///
/// 1. **Timeout de grupo (P1.4.6)**: el timeout de `exec/one_shot` debe matar
///    el **árbol** de procesos, no solo al hijo directo. Antes del fix, los
///    nietos heredaban los pipes y `read_to_end` bloqueaba hasta EOF:
///    `sh -c 'sleep 8 & wait'` con timeout 800 ms solo devolvía `ExecResult`
///    tras ~8000 ms, y el hilo detached quedaba colgado mientras viviera
///    cualquier nieto (en `env.rs` eso cuelga la preparación del entorno
///    entera).
/// 2. **Cap de captura (P1.5.3)**: `head -c 12000000 /dev/urandom` produce
///    ~12 MB de bytes aleatorios; el escapeo JSON (~12.5 % de chars de
///    control → `\uXXXX`) hincha el frame más allá del cap de 8 MiB del
///    núcleo. Antes del fix: el reader rechazaba el frame (TooLarge), el
///    stream moría y el motor respawnaba el daemon. Después: stdout topado
///    a 512 KiB con `stdout_truncated=true` y el frame sobrevive.
fn payload_exec_lab(work: &Path) -> Result<Value, String> {
    let dirs = WorkDirs::new(work.to_path_buf());
    let agent = lab_agent(&dirs)?;
    let mut d = RawDaemon::spawn(&agent)?;
    let hello = daemon_hello(&mut d)?;
    let timeout_ms: u64 = 800;
    d.send(&ClientMessage::ExecOneShot {
        id: Some(41),
        cmd: "/bin/sh".to_owned(),
        args: vec!["-c".to_owned(), "sleep 8 & wait".to_owned()],
        cwd: None,
        env: BTreeMap::new(),
        timeout_ms: Some(timeout_ms),
    })?;
    // Deadline generoso: pre-fix el resultado no llega hasta que muere el
    // nieto (~8 s); post-fix llega en ~timeout. 20 s dan margen holgado.
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut result: Option<Value> = None;
    let mut window_error = Value::Null;
    while result.is_none() && Instant::now() < deadline {
        match d.recv(Duration::from_millis(100)) {
            Ok(RawIn::Frame(ServerMessage::ExecResult {
                id,
                code,
                killed,
                duration_ms,
                ..
            })) => {
                if id == Some(41) {
                    result = Some(json!({
                        "code": code,
                        "killed": killed,
                        "duration_ms": duration_ms,
                    }));
                }
            }
            Ok(RawIn::Frame(_)) => {}
            Ok(RawIn::Eof) => {
                window_error = json!("daemon EOF antes del ExecResult");
                break;
            }
            Ok(RawIn::Io(e)) => {
                window_error = json!(e);
                break;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                window_error = json!("canal del daemon desconectado");
                break;
            }
        }
    }
    // --- Caso 2: cap de captura (P1.5.3). ---
    let mut cap_ok = false;
    let mut cap_stdout_chars = 0usize;
    let mut cap_truncated: Value = Value::Null;
    d.send(&ClientMessage::ExecOneShot {
        id: Some(42),
        cmd: "/bin/sh".to_owned(),
        args: vec!["-c".to_owned(), "head -c 12000000 /dev/urandom".to_owned()],
        cwd: None,
        env: BTreeMap::new(),
        timeout_ms: Some(30_000),
    })?;
    let cap_detail = match wait_raw_frame(&d, Duration::from_secs(30), |m| {
        matches!(m, ServerMessage::ExecResult { id: Some(42), .. })
    }) {
        Ok(ServerMessage::ExecResult {
            stdout,
            stdout_truncated,
            ..
        }) => {
            cap_stdout_chars = stdout.chars().count();
            cap_truncated = stdout_truncated.map(|t| json!(t)).unwrap_or(Value::Null);
            cap_ok = cap_stdout_chars <= 512 * 1024 && stdout_truncated == Some(true);
            if cap_ok {
                format!(
                    "OK: stdout topado a {cap_stdout_chars} chars con truncated=true — el frame (<8 MiB) sobrevivió el wire"
                )
            } else {
                format!(
                    "FALLO: ExecResult llegó pero stdout={cap_stdout_chars} chars truncated={cap_truncated} — el cap de 512 KiB no se aplicó"
                )
            }
        }
        Ok(other) => format!("FALLO: frame inesperado en vez de ExecResult id=42: {other:?}"),
        // Agente viejo: el frame (~15 MB: 12 MB aleatorios + escapeo JSON)
        // superaba el cap de 8 MiB del núcleo — TooLarge mataba el reader y
        // el stream moría; el motor respawnaba el daemon.
        Err(e) => {
            format!("FALLO: no llegó ExecResult id=42 — el reader murió con el frame (>8 MiB): {e}")
        }
    };

    d.shutdown();

    // --- Veredicto: los dos casos. ---
    let (timeout_ok, killed, duration_ms, code, verdict) = match &result {
        Some(r) => {
            let killed = r["killed"].as_bool().unwrap_or(false);
            let duration_ms = r["duration_ms"].as_u64().unwrap_or(u64::MAX);
            let code = r["code"].clone();
            let ok = killed && duration_ms < timeout_ms + 2000;
            let verdict = if !killed {
                "FALLO: el timeout no marcó killed=true".to_owned()
            } else if duration_ms >= timeout_ms + 2000 {
                format!(
                    "FALLO: killed=true pero duration_ms={duration_ms} (timeout={timeout_ms}): el grupo no se mató — un nieto sostuvo los pipes y read_to_end bloqueó hasta EOF"
                )
            } else {
                format!(
                    "OK: el timeout mató el grupo completo en {duration_ms} ms (killed=true, code=None)"
                )
            };
            (ok, killed, duration_ms, code, verdict)
        }
        None => (
            false,
            false,
            u64::MAX,
            Value::Null,
            format!(
                "FALLO: no llegó ExecResult en 20 s ({window_error}) — el worker quedó colgado por un nieto"
            ),
        ),
    };
    let ok = timeout_ok && cap_ok;
    Ok(json!({
        "name": "exec-lab",
        "ok": ok,
        "agent": agent.display().to_string(),
        "timeout_ms": timeout_ms,
        "killed": killed,
        "duration_ms": duration_ms,
        "code": code,
        "cap_ok": cap_ok,
        "cap_stdout_chars": cap_stdout_chars,
        "cap_truncated": cap_truncated,
        "cap_detail": cap_detail,
        "hello": hello,
        "window_error": window_error,
        "verdict": verdict,
    }))
}

/// `proto-lab [--json] [--save F]`: robustez de protocolo contra un cliente
/// malformado (P1.5.2). Secuencia: (A) ping → pong; (B) frame con
/// `Content-Length` fuera del cap de 8 MiB + payload exacto → `invalid_request`;
/// (C) ping → pong de nuevo.
///
/// Pre-fix, (B) dejaba el stream desalineado: el `skip_payload` del agente
/// consumía `announced` bytes pero el header del frame oversized venía con
/// `\r\n` pendiente y los bytes del payload sobraban 2 — el ping (C) leía
/// basura (`xxContent-Length: …`) y respondía `invalid_request` en vez de
/// pong: el daemon quedaba funcionalmente muerto pero vivo (el motor lo
/// detectaba recién al siguiente frame). Post-fix, el núcleo resincroniza
/// (`read_frame` consume resto de headers + payload en chunks acotados de
/// 64 KiB) y (C) recupera el pong.
fn payload_proto_lab(work: &Path) -> Result<Value, String> {
    let dirs = WorkDirs::new(work.to_path_buf());
    let agent = lab_agent(&dirs)?;
    let mut d = RawDaemon::spawn(&agent)?;
    let hello = daemon_hello(&mut d)?;

    // (A) Ping base: el daemon vivo responde pong.
    d.send(&ClientMessage::Ping {
        id: Some(11),
        ts: now_ms(),
    })?;
    let pong_a = wait_raw_frame(&d, Duration::from_secs(5), |m| {
        matches!(m, ServerMessage::Pong { id: Some(11), .. })
    });

    // (B) Frame oversized: `Content-Length` = cap+1 con payload exacto. El
    // writer del agente no tiene cap (solo el reader), así que el frame sale
    // completo. 8 MiB por el pipe: instantáneo (memoria).
    let oversized = MAX_FRAME_BYTES + 1;
    let mut frame = format!("Content-Length: {oversized}\r\n\r\n").into_bytes();
    frame.resize(frame.len() + oversized, b'x');
    let sent_b = d.send_raw(&frame);

    // Respuesta esperada: `invalid_request` (el frame era ilegible; sin id).
    let err_b = wait_raw_frame(&d, Duration::from_secs(10), |m| {
        matches!(m, ServerMessage::Error { .. })
    });

    // (C) El examen: ping DESPUÉS del frame oversized. Pre-fix el stream
    // estaba desalineado y este ping moría (invalid_request en vez de pong).
    d.send(&ClientMessage::Ping {
        id: Some(13),
        ts: now_ms(),
    })?;
    let pong_c = wait_raw_frame(&d, Duration::from_secs(5), |m| {
        matches!(m, ServerMessage::Pong { id: Some(13), .. })
    });
    d.shutdown();

    let a_ok = pong_a.is_ok();
    let b_ok = sent_b.is_ok() && err_b.is_ok();
    let c_ok = pong_c.is_ok();
    let c_detail = match &pong_c {
        Ok(_) => "pong".to_string(),
        Err(e) => format!("sin pong: {e}"),
    };
    let ok = a_ok && b_ok && c_ok;
    let verdict = if ok {
        "OK: el ping sobrevivió al frame oversized — el núcleo resincronizó (P1.5.2)".to_string()
    } else if !b_ok {
        format!(
            "FALLO: el frame oversized no se rechazó limpio (send_ok={}, error_response={})",
            sent_b.is_ok(),
            err_b.is_ok()
        )
    } else {
        format!(
            "FALLO: tras el frame oversized el ping final no obtuvo pong ({c_detail}) — stream desalineado (pre-P1.5.2: skip_payload desfasado por headers + \\r\\n)"
        )
    };
    Ok(json!({
        "name": "proto-lab",
        "ok": ok,
        "agent": agent.display().to_string(),
        "hello": hello,
        "pong_a": a_ok,
        "err_b": err_b.is_ok(),
        "pong_c": c_ok,
        "oversized": oversized,
        "verdict": verdict,
    }))
}

/// `queue-lab [--secs N] [--json] [--save F]`: conflation de memoria bajo
/// flood del watch (P1.5.1). Se suscribe al watch con churn (~20 concurrentes
/// `sleep 0.5`) y durante N segundos lee poco el stdout del agente: el hilo
/// reader satura su propio canal acotado → el pipe se llena → el writer se
/// bloquea → la cola del agente se llena.
///
/// Pre-fix (canal `mpsc` ilimitado): la cola crecía con cada tick (~3.3/s a
/// 300 ms) — OOM gradual en la tablet si el client dejaba de leer (auditoría
/// Qwen). Post-fix (canal acotado a 256 + conflation: deltas descartados
/// cuando la cola está llena, snapshots nunca): el flood se entrega parcial
/// y la RSS plafona.
///
/// Métricas: frames entregados tras drenar (pre-fix ≈ ticks totales; post-fix
/// ≈ capacidad del pipeline: 256 cola + 256 canal + ~290 pipe ≈ 800) y RSS
/// del agente (inicio → fin del flood → drenado). No va al smoke: dura
/// `--secs` por diseño (default 300 — el pipeline satura tras ~800 frames,
/// así que el flood necesita ≥900 ticks para ser concluyente); métrica de
/// hito, se guarda al ledger.
fn payload_queue_lab(work: &Path, secs: u64) -> Result<Value, String> {
    let dirs = WorkDirs::new(work.to_path_buf());
    let agent = lab_agent(&dirs)?;
    let mut d = RawDaemon::spawn(&agent)?;
    let hello = daemon_hello(&mut d)?;

    // Suscripción al watch: desde aquí el lab lee POCO el stdout — el hilo
    // reader acumula en su canal (cap 256) y se bloquea; el pipe y la cola
    // del agente absorben el resto. `interval_ms: 0` lo acota el agente a
    // ≥300 ms.
    d.send(&ClientMessage::ProcWatch {
        id: Some(21),
        interval_ms: 0,
        include_cpu: true,
        include_mem: true,
    })?;
    // Confirmar la suscripción con el snapshot inicial (si no, el flood
    // empieza a ciegas).
    let _ = wait_raw_frame(&d, Duration::from_secs(5), |m| {
        matches!(m, ServerMessage::ProcSnapshot { .. })
    });

    let agent_pid = d.child.id();
    let rss0 = proc_rss_kb(agent_pid)?;

    // Churn: ~20 concurrentes `sleep 0.5` (spawn cada 25 ms) para que cada
    // delta lleve ~40 upserts/removals (~5-10 KB): flood medible.
    let stop = Arc::new(AtomicBool::new(false));
    let churn_stop = Arc::clone(&stop);
    let churn = std::thread::spawn(move || {
        let mut kids: Vec<std::process::Child> = Vec::new();
        while !churn_stop.load(Ordering::SeqCst) {
            if let Ok(kid) = Command::new("/bin/sleep").arg("0.5").spawn() {
                kids.push(kid);
            }
            std::thread::sleep(Duration::from_millis(25));
            kids.retain_mut(|k| k.try_wait().map(|o| o.is_none()).unwrap_or(true));
        }
        for mut k in kids {
            let _ = k.kill();
            let _ = k.wait();
        }
    });

    std::thread::sleep(Duration::from_secs(secs));
    stop.store(true, Ordering::SeqCst);
    let _ = churn.join();

    // RSS en el pico (cola llena, antes de drenar): la métrica que importa.
    let rss1 = proc_rss_kb(agent_pid)?;

    // Drenado: leer hasta 3 s de silencio (o 90 s máx). Cada frame consumido
    // deja que el reader jale del pipe y de la cola del agente — lo que llega
    // es lo que nunca se descartó.
    let mut frames = 0_u64;
    let mut deltas = 0_u64;
    let mut snapshots = 0_u64;
    let drain_deadline = Instant::now() + Duration::from_secs(90);
    let mut last_frame = Instant::now();
    while Instant::now() < drain_deadline && last_frame.elapsed() < Duration::from_secs(3) {
        match d.recv(Duration::from_millis(200)) {
            Ok(RawIn::Frame(m)) => {
                frames += 1;
                last_frame = Instant::now();
                match m {
                    ServerMessage::ProcSnapshot { .. } => snapshots += 1,
                    ServerMessage::ProcDelta { .. } => deltas += 1,
                    _ => {}
                }
            }
            Ok(RawIn::Eof) | Ok(RawIn::Io(_)) => break,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let rss2 = proc_rss_kb(agent_pid).unwrap_or(rss1);
    d.shutdown();

    // Veredicto: pre-fix la cola ilimitada entrega ~ticks (secs/0.3) y
    // crece con --secs; post-fix (cola acotada + conflation) la entrega
    // satura en la capacidad del pipeline: cola del agente (256) + canal
    // del lab (256) + pipe (~290 frames al delta observado ≈ 227 B) ≈ 800.
    // El flood debe SUPERAR esa capacidad para ser concluyente (de ahí el
    // default de 300 s = 1000 ticks); el drenaje añade unos segundos de
    // ticks extra al conteo (el agente sigue muestreando hasta shutdown).
    let ticks_est = secs * 10 / 3;
    let bound = 900_u64;
    let meaningful = ticks_est > bound;
    let ok = meaningful && (snapshots + deltas) <= bound;
    let verdict = if !meaningful {
        format!(
            "INCONCLUSO: flood de {secs}s (~{ticks_est} ticks) no supera la capacidad del pipeline (~{bound} frames) — usá --secs ≥ 300"
        )
    } else if ok {
        format!(
            "OK: flood de {secs}s conflado — {frames} frames entregados ≤ {bound} (capacidad del pipeline), RSS {}→{}→{} kB",
            rss0, rss1, rss2
        )
    } else {
        format!(
            "FALLO: flood de {secs}s entregó {frames} frames (> {bound}) — la cola ilimitada crece con cada tick (pre-P1.5.1); RSS {}→{}→{} kB",
            rss0, rss1, rss2
        )
    };
    Ok(json!({
        "name": "queue-lab",
        "ok": ok,
        "agent": agent.display().to_string(),
        "secs": secs,
        "hello": hello,
        "frames": frames,
        "snapshots": snapshots,
        "deltas": deltas,
        "rss_start_kb": rss0,
        "rss_flood_end_kb": rss1,
        "rss_drained_kb": rss2,
        "bound": bound,
        "verdict": verdict,
    }))
}

/// Estado del observador de `panel-bench`: muestras host, refrescos de
/// sensores y sondas vistas en el `PanelMonitor` real (mismo monitor que
/// usa la UI).
#[derive(Default)]
struct PanelProbeState {
    last_version: u64,
    snapshots: u64,
    last_host: u64,
    last_probe: u64,
    last_sensor: u64,
    /// Epoch ms de pared observados (traza informativa; en un sandbox
    /// virtualizado el reloj puede saltar).
    host_times_ms: Vec<u64>,
    probe_times_ms: Vec<u64>,
    sensor_times_ms: Vec<u64>,
    /// Instante monotónico en que se observó cada muestra nueva. La
    /// cadencia, pausa y reanudación se miden con estos deltas.
    host_observed_at: Vec<Instant>,
    probe_observed_at: Vec<Instant>,
    sensor_observed_at: Vec<Instant>,
}

impl PanelProbeState {
    fn observe(&mut self, mon: &PanelMonitor, duration: Duration) {
        let deadline = Instant::now() + duration;
        loop {
            let version = mon.version();
            if version != self.last_version {
                self.last_version = version;
                self.snapshots += 1;
                let snap = mon.snapshot();
                let observed_at = Instant::now();
                if snap.host.sampled_at_ms != 0 && snap.host.sampled_at_ms != self.last_host {
                    self.last_host = snap.host.sampled_at_ms;
                    self.host_times_ms.push(self.last_host);
                    self.host_observed_at.push(observed_at);
                }
                if snap.probe.checked_at_ms != 0 && snap.probe.checked_at_ms != self.last_probe {
                    self.last_probe = snap.probe.checked_at_ms;
                    self.probe_times_ms.push(self.last_probe);
                    self.probe_observed_at.push(observed_at);
                }
                if let Some(&latest) = snap.trace.sensor_sample_times_ms.last()
                    && latest != 0
                    && latest != self.last_sensor
                {
                    self.last_sensor = latest;
                    self.sensor_times_ms.push(latest);
                    self.sensor_observed_at.push(observed_at);
                }
            }
            if Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Deltas monotónicos (ms) entre observaciones consecutivas.
fn panel_observed_intervals_ms(instants: &[Instant]) -> Vec<u64> {
    instants
        .windows(2)
        .map(|pair| {
            u64::try_from(pair[1].saturating_duration_since(pair[0]).as_millis())
                .unwrap_or(u64::MAX)
        })
        .collect()
}

fn panel_interval_stats(intervals: &[u64]) -> (Value, Option<u64>) {
    let avg =
        (!intervals.is_empty()).then(|| intervals.iter().sum::<u64>() / intervals.len() as u64);
    let min = intervals.iter().copied().min();
    let max = intervals.iter().copied().max();
    (
        json!({
            "count": intervals.len(),
            "avg_ms": avg,
            "min_ms": min,
            "max_ms": max,
        }),
        avg,
    )
}

/// `panel-bench`: mide el `PanelMonitor` real en el host — cadencia del
/// muestreo host (TICK 1 s), refresco de sensores lentos (~5 s), cadencia
/// de las sondas de red, pausa con el panel oculto (cero muestras) y
/// reactivación inmediata. No necesita adb ni UI.
fn payload_panel_bench(work: &Path, secs: u64) -> Result<Value, String> {
    let secs = secs.max(5);
    let feed = ProcFeed::start(work);
    let mon = PanelMonitor::start(feed);
    mon.set_network(NetworkFacts {
        link: LinkKind::Wifi,
        expensive: false,
        data_saver: false,
    });

    let mut obs = PanelProbeState {
        last_version: mon.version(),
        ..Default::default()
    };
    mon.set_active(true);
    obs.observe(&mon, Duration::from_secs(secs));
    let timings_active = mon.host_timings();
    let active_host_n = obs.host_observed_at.len();
    let active_probe_n = obs.probe_observed_at.len();
    let active_sensor_n = obs.sensor_observed_at.len();
    let active_host_intervals = panel_observed_intervals_ms(&obs.host_observed_at[..active_host_n]);
    let active_probe_intervals =
        panel_observed_intervals_ms(&obs.probe_observed_at[..active_probe_n]);
    let active_sensor_intervals =
        panel_observed_intervals_ms(&obs.sensor_observed_at[..active_sensor_n]);

    // Deja que termine un tick en vuelo antes de contar la pausa; el
    // despertar de pausa ya es por condvar (inmediato), así que basta un
    // margen corto.
    mon.set_active(false);
    std::thread::sleep(Duration::from_millis(200));
    let pause_host_base = obs.host_observed_at.len();
    let pause_probe_base = obs.probe_observed_at.len();
    let pause_started = Instant::now();
    obs.observe(&mon, Duration::from_secs(5));
    let pause_ended = Instant::now();
    let paused_host = obs.host_observed_at.len() - pause_host_base;
    let paused_probe = obs.probe_observed_at.len() - pause_probe_base;
    let pause_duration_ms = u64::try_from(
        pause_ended
            .saturating_duration_since(pause_started)
            .as_millis(),
    )
    .unwrap_or(u64::MAX);

    mon.set_active(true);
    let resume_at = Instant::now();
    let resume_host_base = obs.host_observed_at.len();
    let resume_probe_base = obs.probe_observed_at.len();
    obs.observe(&mon, Duration::from_secs(4));
    let resumed_host = obs.host_observed_at.len() - resume_host_base;
    let resumed_probe = obs.probe_observed_at.len() - resume_probe_base;
    let first_resume_delay_ms = obs.host_observed_at.get(resume_host_base).map(|at| {
        u64::try_from(at.saturating_duration_since(resume_at).as_millis()).unwrap_or(u64::MAX)
    });
    mon.set_active(false);

    let snap = mon.snapshot();
    let (host_stats, _) = panel_interval_stats(&active_host_intervals);
    let (probe_stats, probe_avg) = panel_interval_stats(&active_probe_intervals);
    let (sensor_stats, sensor_avg) = panel_interval_stats(&active_sensor_intervals);
    // La cadencia se mide con `Instant` al observar cada muestra nueva:
    // los epoch ms del snapshot pueden saltar con el reloj de pared en un
    // host virtualizado.
    let host_min_interval = active_host_intervals.iter().copied().min();
    let host_ok = active_host_n >= 2
        && active_host_n >= (secs as usize * 8 / 10)
        && host_min_interval.is_some_and(|ms| ms >= 800);
    let sensor_intervals_ok = active_sensor_intervals
        .iter()
        .all(|ms| (4_000..=7_000).contains(ms));
    let sensor_ok = sensor_intervals_ok
        && (secs < 10 || (active_sensor_n >= 2 && active_sensor_intervals.len() >= 2));
    let paused_ok = paused_host == 0;
    let resume_ok = resumed_host >= 1 && first_resume_delay_ms.is_some_and(|ms| ms <= 2000);
    let ok = host_ok && paused_ok && resume_ok && sensor_ok;
    let probe_part = probe_avg.map_or_else(
        || "sondas: sin datos".to_owned(),
        |ms| format!("sondas ~{ms} ms (n={active_probe_n})"),
    );
    let sensor_part = sensor_avg.map_or_else(
        || format!("sensores: n={active_sensor_n}"),
        |ms| format!("sensores ~{ms} ms (n={active_sensor_n})"),
    );
    let host_cost_avg_ms = timings_active.host_sample_avg_ms;
    let round_ms = |value: f32| -> f64 {
        if value.is_finite() {
            (f64::from(value) * 100.0).round() / 100.0
        } else {
            0.0
        }
    };
    let verdict = if ok {
        format!(
            "OK: muestreo host {active_host_n}/{secs} s (intervalo mín {} ms, coste medio {host_cost_avg_ms:.2} ms); {sensor_part}; pausa 0 muestras; reactivación {} ms; {probe_part}",
            host_min_interval.unwrap_or(0),
            first_resume_delay_ms.unwrap_or(0),
        )
    } else {
        format!(
            "FALLO: host={active_host_n}/{secs} s min_interval={host_min_interval:?} ms coste_medio={host_cost_avg_ms:.2} ms; {sensor_part}; pausa={paused_host} muestras; reactivación={first_resume_delay_ms:?} ms; {probe_part}"
        )
    };
    Ok(json!({
        "name": "panel-bench",
        "ok": ok,
        "target": "host",
        "secs": secs,
        "active": {
            "host_samples": active_host_n,
            "host_intervals": host_stats,
            "probe_completions": active_probe_n,
            "probe_intervals": probe_stats,
            "probe_times_ms": obs.probe_times_ms[..active_probe_n],
            "sensor_refreshes": active_sensor_n,
            "sensor_intervals": sensor_stats,
            "host_sample_ms": {
                "last": round_ms(timings_active.host_sample_last_ms),
                "avg": round_ms(timings_active.host_sample_avg_ms),
                "max": round_ms(timings_active.host_sample_max_ms),
            },
            "sensor_refresh": {
                "count": timings_active.sensor_refreshes,
                "last_ms": round_ms(timings_active.sensor_refresh_last_ms),
            },
            "snapshot_versions": obs.snapshots,
        },
        "pause": {
            "duration_ms": pause_duration_ms,
            "host_samples": paused_host,
            "probe_completions": paused_probe,
        },
        "resume": {
            "host_samples": resumed_host,
            "probe_completions": resumed_probe,
            "first_host_sample_delay_ms": first_resume_delay_ms,
        },
        "ring": {
            "probe_times_ms": snap.trace.probe_times_ms,
            "host_sample_times_ms": snap.trace.host_sample_times_ms,
        },
        "guest_feed": {
            "loaded": snap.feed.loaded,
            "error": snap.feed.feed_error,
        },
        "verdict": verdict,
    }))
}

/// `watch [--wait-ms N] [--sample-ms N] [--json] [--save F]`: espejo vivo
/// a nivel de protocolo — mismo ProcWatch/ProcDelta que consume la UI de
/// la tablet, aplicado a una tabla local. En TTY renderiza ~2 Hz; fuera de
/// TTY solo emite el payload final (loguesible). Acotado por --wait-ms.
fn payload_watch(work: &Path, wait_ms: u64, interval_ms: u64) -> Result<Value, String> {
    let dirs = WorkDirs::new(work.to_path_buf());
    let agent = arpia_engine::infra::agent_asset::ensure_agent_binary(&dirs.store())
        .map_err(|e| format!("agent asset: {e}"))?;
    let mut d = RawDaemon::spawn(&agent)?;
    let hello = daemon_hello(&mut d)?;
    d.send(&ClientMessage::ProcWatch {
        id: Some(2),
        interval_ms,
        include_cpu: true,
        include_mem: true,
    })?;
    let tty = std::io::stdout().is_terminal();
    let mut table: BTreeMap<i32, ProcessInfo> = BTreeMap::new();
    let mut guest_memory: Option<GuestMemory> = None;
    let mut guest_stats: Option<GuestStats> = None;
    let mut snapshot_count = 0usize;
    let mut delta_frames = 0u64;
    let mut upsert_events = 0u64;
    let mut removal_events = 0u64;
    let mut window_error = Value::Null;
    let deadline = Instant::now() + Duration::from_millis(wait_ms);
    let mut last_render = Instant::now() - Duration::from_secs(2);
    loop {
        match d.recv(Duration::from_millis(60)) {
            Ok(RawIn::Frame(ServerMessage::ProcSnapshot {
                processes,
                memory,
                stats,
                ..
            })) => {
                table = processes.into_iter().map(|p| (p.pid, p)).collect();
                guest_memory = memory;
                guest_stats = stats;
                snapshot_count = table.len();
            }
            Ok(RawIn::Frame(ServerMessage::ProcDelta {
                upserts: u,
                removals: r,
                memory,
                stats,
                ..
            })) => {
                if memory.is_some() {
                    guest_memory = memory;
                }
                if stats.is_some() {
                    guest_stats = stats;
                }
                delta_frames += 1;
                upsert_events += u.len() as u64;
                removal_events += r.len() as u64;
                for p in u {
                    table.insert(p.pid, p);
                }
                for pid in r {
                    table.remove(&pid);
                }
            }
            Ok(RawIn::Frame(_)) => {}
            Ok(RawIn::Eof) => {
                window_error = json!("daemon EOF durante el watch");
                break;
            }
            Ok(RawIn::Io(e)) => {
                window_error = json!(e);
                break;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                window_error = json!("canal del daemon desconectado");
                break;
            }
        }
        if tty && last_render.elapsed() >= Duration::from_millis(500) {
            last_render = Instant::now();
            render_watch_frame(
                &table,
                guest_memory,
                guest_stats.as_ref(),
                delta_frames,
                upsert_events,
                removal_events,
                &mut std::io::stdout(),
            )
            .map_err(|e| format!("render: {e}"))?;
        }
        if Instant::now() >= deadline {
            break;
        }
    }
    let stderr_tail = d.stderr_tail();
    d.shutdown();
    let owned: Vec<(String, Option<u64>)> = table
        .values()
        .map(|p| (p.name.clone(), p.mem_rss_kb))
        .collect();
    let (final_count, total_rss_kb, by_class) = summarize_names(owned.into_iter());
    Ok(json!({
        "cmd": "watch",
        "mode": "host-direct-stream",
        "agent": agent.display().to_string(),
        "hello": hello,
        "window_ms": wait_ms,
        "interval_ms": interval_ms,
        "tty": tty,
        "snapshot_count": snapshot_count,
        "final_count": final_count,
        "total_rss_kb": total_rss_kb,
        "by_class": by_class,
        "delta_frames": delta_frames,
        "upsert_events": upsert_events,
        "removal_events": removal_events,
        "guest_memory": guest_memory,
        "guest_stats": guest_stats,
        "window_error": window_error,
        "daemon_stderr_tail": stderr_tail,
    }))
}

/// `sim [--wait-ms N] [--json] [--save F]`: el servicio REAL de la app
/// ([`ProcFeed`]) sobre [`HostDirectExec`] — las mismas filas, contadores
/// y semántica de error/loaded que proyecta el panel Procesos de la
/// tablet, headless. Muestrea `table()` mientras cambia `version()`
/// durante la ventana.
fn payload_sim(work: &Path, wait_ms: u64) -> Result<Value, String> {
    use arpia_engine::infra::pipe::HostDirectExec;
    use arpia_engine::services::proc_feed::ProcFeed;

    ensure_tool_manifest(work)?;
    let dirs = WorkDirs::new(work.to_path_buf());
    arpia_engine::infra::agent_asset::ensure_agent_binary(&dirs.store())
        .map_err(|e| format!("agent asset: {e}"))?;
    let exec = HostDirectExec::new(work);
    let feed = ProcFeed::start_with_spawn(exec, work);

    let deadline = Instant::now() + Duration::from_millis(wait_ms);
    let mut last_version = 0u64;
    let mut rows = Vec::new();
    let mut error = String::new();
    let mut loaded = false;
    let mut version = 0u64;
    let mut table_changes = 0u64;
    let mut guest_memory: Option<GuestMemory> = None;
    let mut guest_stats: Option<GuestStats> = None;
    while Instant::now() < deadline {
        if feed.version() != last_version {
            last_version = feed.version();
            let table = feed.table();
            rows = table.rows.clone();
            error = table.error.clone();
            loaded = table.loaded;
            version = table.version;
            guest_memory = table.memory;
            guest_stats = table.stats.clone();
            table_changes += 1;
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    let (count, total_rss_kb, by_class) =
        summarize_names(rows.iter().map(|r| (r.name.clone(), r.mem_rss_kb)));
    let json_rows: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "pid": r.pid,
                "kind": r.kind.as_str(),
                "closable": r.closable(),
                "name": r.name,
                "state": r.state,
                "cpu_pct": r.cpu_pct,
                "rss_kb": r.mem_rss_kb,
                "class": classify(&r.name, ""),
            })
        })
        .collect();
    Ok(json!({
        "cmd": "sim",
        "mode": "proc-feed-host-direct",
        "wait_ms": wait_ms,
        "table_version": version,
        "loaded": loaded,
        "error": error,
        "table_changes": table_changes,
        "count": count,
        "total_rss_kb": total_rss_kb,
        "by_class": by_class,
        "guest_memory": guest_memory,
        "guest_stats": guest_stats,
        "rows": json_rows,
    }))
}

// ---------------------------------------------------------------------------
// feed-kill (P1.4.4b): mide headless el camino de kill REAL de la app —
// no el agente (eso es kill-lab), sino el `ProcFeed` del engine: el ack
// `gone` debe remover la fila (`remove_row`), el zombie debe quedar
// contado como muerto (`is_dead`, fuera del contador activo) y ningún
// kill debe dejar error en la mesa. Dos hijos reales de esta herramienta:
// uno vivo (`sleep 300`, que el feed mata con SIGTERM) y uno zombie
// (`sh -c 'exit 0'` sin reapientar hasta la limpieza). Al final la
// herramienta reapienta ambos: no puede dejar zombies propios.
// ---------------------------------------------------------------------------

/// `feed-kill [--wait-ms N] [--json] [--save F]`: corre el [`ProcFeed`]
/// real sobre [`HostDirectExec`] y mide dos kills end to end: el proceso
/// vivo (fila removida tras `feed.kill`, con ms transcurridos) y el
/// zombie (fila en `Z`, `is_dead`, excluido del contador activo, sin
/// error en la mesa).
fn payload_feed_kill(work: &Path, wait_ms: u64) -> Result<Value, String> {
    use arpia_engine::infra::pipe::HostDirectExec;
    use arpia_engine::services::proc_feed::ProcFeed;

    ensure_tool_manifest(work)?;
    let dirs = WorkDirs::new(work.to_path_buf());
    arpia_engine::infra::agent_asset::ensure_agent_binary(&dirs.store())
        .map_err(|e| format!("agent asset: {e}"))?;
    let exec = HostDirectExec::new(work);
    let feed = ProcFeed::start_with_spawn(exec, work);

    // Objetivo vivo: el feed lo mata con SIGTERM (gone → remove_row).
    let mut sleeper = Command::new("sleep")
        .arg("300")
        .spawn()
        .map_err(|e| format!("no se pudo spawnear el sleeper: {e}"))?;
    // Objetivo zombie: `sh` sale enseguida; como esta herramienta no lo
    // `wait`ea hasta la limpieza, queda `Z` visible desde el /proc.
    let mut zombie_child = Command::new("sh")
        .arg("-c")
        .arg("exit 0")
        .spawn()
        .map_err(|e| format!("no se pudo spawnear el zombie: {e}"))?;
    let live_pid = i32::try_from(sleeper.id()).unwrap_or(i32::MAX);
    let zom_pid = i32::try_from(zombie_child.id()).unwrap_or(i32::MAX);

    // Fase 1: esperar el snapshot que muestre ambos pids.
    let deadline = Instant::now() + Duration::from_millis(wait_ms.max(5000));
    let mut saw_live = false;
    let mut saw_zombie = false;
    while Instant::now() < deadline && !(saw_live && saw_zombie) {
        let table = feed.table();
        saw_live |= table.rows.iter().any(|r| r.pid as i32 == live_pid);
        saw_zombie |= table.rows.iter().any(|r| r.pid as i32 == zom_pid);
        std::thread::sleep(Duration::from_millis(120));
    }

    // Fase 2: matar por el feed y medir la respuesta de la mesa.
    feed.kill(live_pid);
    feed.kill(zom_pid);
    let started = Instant::now();
    let mut live_removed_ms: Option<u64> = None;
    let mut zombie_state = String::new();
    let mut zombie_is_dead = false;
    let mut active_excludes_zombie = false;
    let mut table_error = String::new();
    let deadline2 = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline2 {
        let table = feed.table();
        table_error = table.error.clone();
        if live_removed_ms.is_none() && !table.rows.iter().any(|r| r.pid as i32 == live_pid) {
            live_removed_ms = Some(started.elapsed().as_millis() as u64);
        }
        if let Some(row) = table.rows.iter().find(|r| r.pid as i32 == zom_pid) {
            zombie_state = row.state.clone();
            zombie_is_dead = row.is_dead();
            // El predicado exacto del contador activo de la UI.
            active_excludes_zombie = !table
                .rows
                .iter()
                .filter(|r| !r.is_dead())
                .any(|r| r.pid as i32 == zom_pid);
        }
        if live_removed_ms.is_some() && zombie_is_dead && active_excludes_zombie {
            break;
        }
        std::thread::sleep(Duration::from_millis(120));
    }

    // Limpieza: SIGTERM + reap de los dos hijos.
    let _ = sleeper.kill();
    let _ = sleeper.wait();
    let _ = zombie_child.wait();

    // P1.4.4c: la fila propia de Arpía — pid 0 inyectado por el feed con
    // su RSS real de `/proc/self/status` — debe existir, clasificarse
    // `app` y NO ser closable (matarla sacaría la app/herramienta).
    let final_table = feed.table();
    let self_row = final_table.rows.iter().find(|r| r.pid == 0);
    let self_name = self_row.map(|r| r.name.clone()).unwrap_or_default();
    let self_kind = self_row
        .map(|r| r.kind.as_str().to_string())
        .unwrap_or_default();
    let self_rss_kb = self_row.and_then(|r| r.mem_rss_kb).unwrap_or(0);
    let self_closable = self_row.is_some_and(|r| r.closable());
    let self_ok = self_row.is_some() && self_kind == "app" && self_rss_kb > 0 && !self_closable;

    // P1.4.4e: el último kill es el del zombie — `last_kill` (la línea
    // de instrumentación que ve la UI) debe reflejar su estado legible.
    let last_kill = feed.table().last_kill.clone();
    let kill_status_ok =
        last_kill.contains(&format!("kill {zom_pid}")) && last_kill.contains("zombie");

    let ok = saw_live
        && saw_zombie
        && live_removed_ms.is_some()
        && zombie_is_dead
        && active_excludes_zombie
        && table_error.is_empty()
        && self_ok
        && kill_status_ok;
    let verdict = if ok {
        format!(
            "OK: la fila viva se removió tras feed.kill (gone → remove_row) en {} ms; el zombie cuenta como muerto (Z, is_dead, excluido del contador activo); la fila propia (pid 0, kind=app, RSS real {} kB) no es closable; last_kill=\"{}\"; la mesa quedó sin errores",
            live_removed_ms.unwrap_or(0),
            self_rss_kb,
            last_kill
        )
    } else {
        format!(
            "FALLO: saw_live={saw_live} saw_zombie={saw_zombie} live_removed_ms={} zombie_state={zombie_state} is_dead={zombie_is_dead} excluido={active_excludes_zombie} self_ok={self_ok} (kind={self_kind} rss_kb={self_rss_kb} closable={self_closable}) kill_status_ok={kill_status_ok} last_kill=\"{}\" error={table_error}",
            live_removed_ms
                .map(|ms| ms.to_string())
                .unwrap_or_else(|| "-".into()),
            last_kill
        )
    };
    Ok(json!({
        "name": "feed-kill",
        "ok": ok,
        "verdict": verdict,
        "live_pid": live_pid,
        "zombie_pid": zom_pid,
        "saw_live": saw_live,
        "saw_zombie": saw_zombie,
        "live_removed_ms": live_removed_ms,
        "zombie_state": zombie_state,
        "zombie_is_dead": zombie_is_dead,
        "active_excludes_zombie": active_excludes_zombie,
        "self_name": self_name,
        "self_kind": self_kind,
        "self_rss_kb": self_rss_kb,
        "self_closable": self_closable,
        "self_ok": self_ok,
        "last_kill": last_kill,
        "kill_status_ok": kill_status_ok,
        "error": table_error,
    }))
}

// ---------------------------------------------------------------------------
// diff (fase 3, tooling): compara dos corridas del ledger — el último
// registro por `cmd` de cada archivo. Para iterar con resultados medibles
// sin la tablet: correr `sim`/`watch`/`daemon` antes y después de un
// cambio, guardar con `--save`, y `diff` dice exactamente qué se movió
// (escalares, ΣRSS por clase, nombres de filas). Mismo contrato: `--json`.
// ---------------------------------------------------------------------------

/// Último payload por `cmd` de un ledger JSONL (`{ts_ms, cmd, payload}`).
fn load_ledger_last(path: &Path) -> Result<BTreeMap<String, Value>, String> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut last: BTreeMap<String, Value> = BTreeMap::new();
    for (i, line) in content.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let record: Value = serde_json::from_str(line)
            .map_err(|e| format!("{} line {}: {e}", path.display(), i + 1))?;
        let cmd = record
            .get("cmd")
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_string();
        last.insert(cmd, record.get("payload").cloned().unwrap_or(Value::Null));
    }
    if last.is_empty() {
        return Err(format!("{}: no records", path.display()));
    }
    Ok(last)
}

/// Comparación numérica con tolerancia relativa — los % de CPU y promedios
/// son floats; nunca `==` directo entre valores calculados.
fn numbers_equal(a: f64, b: f64) -> bool {
    let scale = a.abs().max(b.abs()).max(1.0);
    (a - b).abs() <= 1e-6 * scale
}

fn number_of(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_i64() {
        Some(n as f64)
    } else {
        v.as_u64().map(|n| n as f64).or_else(|| v.as_f64())
    }
}

fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v:.1}")
    }
}

fn fmt_delta(d: f64) -> String {
    if d >= 0.0 {
        format!("+{}", fmt_num(d))
    } else {
        fmt_num(d)
    }
}

/// Multiset de `rows[].name` de un payload: nombre → conteo.
fn row_name_counts(payload: &Value) -> BTreeMap<String, u64> {
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for r in payload["rows"].as_array().into_iter().flatten() {
        *counts
            .entry(r["name"].as_str().unwrap_or("?").to_string())
            .or_insert(0) += 1;
    }
    counts
}

/// Compara dos payloads del mismo `cmd`: escalares de primer nivel que
/// cambiaron, deltas por clase (`by_class`) y altas/bajas de filas por
/// nombre (`rows[].name`). Sin diffs de filas sueltas por pid: los pids
/// cambian entre corridas por diseño; los nombres son la señal estable.
fn compare_payloads(old: &Value, new: &Value) -> Value {
    let mut scalars: Vec<Value> = Vec::new();
    let old_obj = old.as_object();
    let new_obj = new.as_object();
    let mut keys: Vec<&String> = Vec::new();
    for src in [old_obj, new_obj].into_iter().flatten() {
        for k in src.keys() {
            if !keys.contains(&k) && k != "by_class" && k != "rows" {
                keys.push(k);
            }
        }
    }
    keys.sort();
    for k in keys {
        let (ov, nv) = (
            old_obj.and_then(|o| o.get(k)),
            new_obj.and_then(|o| o.get(k)),
        );
        let (Some(ov), Some(nv)) = (ov, nv) else {
            continue;
        };
        let entry = match (number_of(ov), number_of(nv)) {
            (Some(a), Some(b)) if !numbers_equal(a, b) => {
                json!({"field": k, "old": ov, "new": nv, "delta": fmt_delta(b - a)})
            }
            (Some(_), Some(_)) => continue,
            _ if ov.is_boolean() && nv.is_boolean() => {
                if ov == nv {
                    continue;
                }
                json!({"field": k, "old": ov, "new": nv})
            }
            _ if ov.is_string() && nv.is_string() => {
                if ov == nv {
                    continue;
                }
                json!({"field": k, "old": ov, "new": nv})
            }
            _ => continue,
        };
        scalars.push(entry);
    }

    let mut class_deltas: Vec<Value> = Vec::new();
    let mut classes: BTreeSet<String> = BTreeSet::new();
    for p in [old, new] {
        if let Some(obj) = p["by_class"].as_object() {
            classes.extend(obj.keys().cloned());
        }
    }
    for c in classes {
        let a = old["by_class"][&c].as_u64().unwrap_or(0) as i64;
        let b = new["by_class"][&c].as_u64().unwrap_or(0) as i64;
        if a != b {
            class_deltas.push(json!({"class": c, "old_kb": a, "new_kb": b, "delta_kb": b - a}));
        }
    }

    let old_names = row_name_counts(old);
    let new_names = row_name_counts(new);
    let mut rows_removed: Vec<Value> = Vec::new();
    let mut rows_added: Vec<Value> = Vec::new();
    for (name, oc) in &old_names {
        let nc = new_names.get(name).copied().unwrap_or(0);
        if nc < *oc {
            rows_removed.push(json!({"name": name, "old": oc, "new": nc}));
        }
    }
    for (name, nc) in &new_names {
        let oc = old_names.get(name).copied().unwrap_or(0);
        if *nc > oc {
            rows_added.push(json!({"name": name, "old": oc, "new": nc}));
        }
    }

    let changed = !scalars.is_empty()
        || !class_deltas.is_empty()
        || !rows_added.is_empty()
        || !rows_removed.is_empty();
    json!({
        "scalars": scalars,
        "class_deltas": class_deltas,
        "rows_added": rows_added,
        "rows_removed": rows_removed,
        "changed": changed,
    })
}

fn payload_diff(old_path: &Path, new_path: &Path) -> Result<Value, String> {
    let old = load_ledger_last(old_path)?;
    let new = load_ledger_last(new_path)?;
    let mut cmds: Vec<Value> = Vec::new();
    let mut only_in_old: Vec<String> = Vec::new();
    let mut only_in_new: Vec<String> = Vec::new();
    let mut changed_count = 0usize;
    for (cmd, old_payload) in &old {
        match new.get(cmd) {
            Some(new_payload) => {
                let cmp = compare_payloads(old_payload, new_payload);
                if cmp["changed"].as_bool().unwrap_or(false) {
                    changed_count += 1;
                }
                let mut obj = serde_json::Map::new();
                obj.insert("cmd".to_string(), json!(cmd));
                if let Value::Object(m) = cmp {
                    for (k, v) in m {
                        obj.insert(k, v);
                    }
                }
                cmds.push(Value::Object(obj));
            }
            None => only_in_old.push(cmd.clone()),
        }
    }
    for cmd in new.keys() {
        if !old.contains_key(cmd) {
            only_in_new.push(cmd.clone());
        }
    }
    let identical = changed_count == 0 && only_in_old.is_empty() && only_in_new.is_empty();
    Ok(json!({
        "cmd": "diff",
        "old_file": old_path.display().to_string(),
        "new_file": new_path.display().to_string(),
        "compared": old.len(),
        "changed_cmds": changed_count,
        "only_in_old": only_in_old,
        "only_in_new": only_in_new,
        "identical": identical,
        "cmds": cmds,
    }))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        eprint!("{USAGE}");
        std::process::exit(2);
    };

    let mut json_mode = false;
    let mut save: Option<PathBuf> = None;
    let mut sample_ms: u64 = 500;
    let mut sig: i32 = 15;
    let mut wait_ms: u64 = 3000;
    let mut secs: u64 = 300;
    let mut secs_given = false;
    let mut work: Option<PathBuf> = None;
    let mut kill_pid: Option<i32> = None;
    let mut positional_pid: Option<i32> = None;
    let mut scenario: Option<String> = None;
    let mut use_guest = false;
    let mut positional_paths: Vec<String> = Vec::new();

    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--json" => json_mode = true,
            "--guest" => use_guest = true,
            "--save" => match iter.next() {
                Some(v) => save = Some(PathBuf::from(v)),
                None => {
                    eprintln!("--save requires a file");
                    std::process::exit(2);
                }
            },
            "--sample-ms" => match iter.next().and_then(|v| v.parse().ok()) {
                Some(v) => sample_ms = v,
                None => {
                    eprintln!("--sample-ms requires a number");
                    std::process::exit(2);
                }
            },
            "--sig" => match iter.next().and_then(|v| v.parse().ok()) {
                Some(v) => sig = v,
                None => {
                    eprintln!("--sig requires a number");
                    std::process::exit(2);
                }
            },
            "--wait-ms" => match iter.next().and_then(|v| v.parse().ok()) {
                Some(v) => wait_ms = v,
                None => {
                    eprintln!("--wait-ms requires a number");
                    std::process::exit(2);
                }
            },
            "--secs" => match iter.next().and_then(|v| v.parse().ok()) {
                Some(v) => {
                    secs = v;
                    secs_given = true;
                }
                None => {
                    eprintln!("--secs requires a number");
                    std::process::exit(2);
                }
            },
            "--work" => match iter.next() {
                Some(v) => work = Some(PathBuf::from(v)),
                None => {
                    eprintln!("--work requires a directory");
                    std::process::exit(2);
                }
            },
            "--kill" => match iter.next().and_then(|v| v.parse().ok()) {
                Some(v) => kill_pid = Some(v),
                None => {
                    eprintln!("--kill requires a pid");
                    std::process::exit(2);
                }
            },
            other => {
                if cmd == "kill" {
                    match other.parse::<i32>() {
                        Ok(v) => positional_pid = Some(v),
                        Err(_) => {
                            eprintln!("kill requires a numeric pid, got {other:?}");
                            std::process::exit(2);
                        }
                    }
                } else if cmd == "kill-lab" {
                    scenario = Some(other.to_string());
                } else if cmd == "diff" {
                    positional_paths.push(other.to_string());
                } else {
                    eprintln!("unknown argument {other:?}");
                    std::process::exit(2);
                }
            }
        }
    }

    let work_dir = work.unwrap_or_else(|| {
        std::env::var("ARPIA_WORK_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("/tmp/arpia-inspect-guest"))
    });

    let result: Result<Value, String> = match cmd.as_str() {
        "procs" => Ok(payload_procs(sample_ms)),
        "mem" => Ok(payload_mem()),
        "tree" => Ok(payload_tree()),
        "kill" => match positional_pid {
            Some(pid) => Ok(payload_kill(pid, sig, wait_ms)),
            None => Err("kill requires <pid>".to_string()),
        },
        "guest" => payload_guest(&work_dir, kill_pid),
        "daemon" => payload_daemon(&work_dir, wait_ms, sample_ms),
        "watch" => payload_watch(&work_dir, wait_ms, sample_ms),
        "sim" => payload_sim(&work_dir, wait_ms),
        "feed-kill" => payload_feed_kill(&work_dir, wait_ms),
        "host-cpu" => payload_host_cpu(&work_dir, sample_ms, use_guest),
        "host-thermal" => payload_host_thermal(),
        "host-sysinfo" => payload_host_sysinfo(sample_ms),
        "panel-bench" => payload_panel_bench(&work_dir, if secs_given { secs.max(5) } else { 90 }),
        "cpu-burn" => payload_cpu_burn(&work_dir, wait_ms.max(1500)),
        "exec-lab" => payload_exec_lab(&work_dir),
        "proto-lab" => payload_proto_lab(&work_dir),
        "queue-lab" => payload_queue_lab(&work_dir, secs.max(30)),
        "diff" => match (positional_paths.first(), positional_paths.get(1)) {
            (Some(a), Some(b)) => payload_diff(Path::new(a), Path::new(b)),
            _ => Err("diff requires <old.jsonl> <new.jsonl>".to_string()),
        },
        "kill-lab" => payload_kill_lab(
            &work_dir,
            scenario.as_deref(),
            sample_ms,
            sig,
            wait_ms.max(1000),
        ),
        _ => {
            eprint!("{USAGE}");
            std::process::exit(2);
        }
    };

    match result {
        Ok(payload) => {
            if json_mode {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into())
                );
            } else {
                print!("{}", render_human(cmd, &payload));
            }
            if let Some(path) = save {
                if let Err(e) = save_ledger(&path, cmd, &payload) {
                    eprintln!("warn: cannot save ledger to {}: {e}", path.display());
                } else {
                    eprintln!("metrics saved to {}", path.display());
                }
            }
        }
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    }
}
