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

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use arpia_core::agent::{ClientMessage, PROTOCOL_VERSION, ProcessInfo, ServerMessage};
use arpia_core::path_resolver::WorkDirs;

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

flags:
  --json           machine-readable output
  --save FILE      append a JSONL record to the metrics ledger
  --sample-ms N    CPU sampling window for procs (default 500)
  --sig N          signal for kill (default 15 = SIGTERM)
  --wait-ms N      kill verification window (default 3000)
  --work DIR       guest work dir (default $ARPIA_WORK_DIR or /tmp/arpia-inspect-guest)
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

fn payload_guest(work: &Path, kill_pid: Option<i32>) -> Result<Value, String> {
    use arpia_engine::infra::agent_asset::{self, AGENT_GUEST_PATH};
    use arpia_engine::infra::container::{UprootExecPort, logical_binds};
    use arpia_engine::infra::distro::{UbuntuArch, ensure_ubuntu_rootfs};
    use arpia_engine::infra::pipe::{PipeIn, PipeSession};
    use std::sync::atomic::{AtomicU64, Ordering};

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
    )?;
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
    )?;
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
        _ => {}
    }
    out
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
// CLI
// ---------------------------------------------------------------------------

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
    let mut work: Option<PathBuf> = None;
    let mut kill_pid: Option<i32> = None;
    let mut positional_pid: Option<i32> = None;

    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--json" => json_mode = true,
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
