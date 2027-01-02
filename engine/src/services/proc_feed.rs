//! Persistent guest process table over `proc/watch` (PLAN.md P1.3b):
//! replaces the old `sed`-scraping exec poll with a real subscription
//! to the guest daemon.
//!
//! One background thread owns a persistent [`AgentClient`]:
//!
//! 1. Builds the connection config from the store manifest (same
//!    prerequisites as [`Diagnostics`](super::diagnostics)): embedded
//!    asset, prepared rootfs, installed binary, readable manifest.
//! 2. Connects, subscribes (`proc/watch`, 1 s activo / 10 s oculto, cpu +
//!    mem) and drains the event channel: `proc/snapshot` replaces the table,
//!    `proc/delta` applies upserts/removals in place.
//! 3. On [`AgentEvent::Died`] (or any connection failure) it reconnects
//!    with exponential backoff (1 s doubling to a 30 s cap, reset after
//!    a successful handshake). A missing rootfs/manifest/binary is not
//!    an error storm: it retries on a slow 5 s cadence because the
//!    boot-run prepare fixes it on its own.
//!
//! The table lives behind a [`Mutex`] with a monotonic `version`; the UI
//! drainer compares versions and only clones on change — the same
//! producer/drainer shape the panel already uses.
//! Nothing here blocks the engine thread: `start` spawns the thread and
//! returns immediately.
//!
//! Degradation: connection problems surface as `error` on the table (the
//! last known rows stay visible) so the panel keeps showing data while
//! the feed repairs itself.
//!
//! P1.4.4c: cada fila lleva un [`RowKind`] (`app`/`daemon`/`uproot`/
//! `guest`) clasificado por su `comm` — el mismo vocabulario que el
//! `classify` de `arpia-inspect` — y la mesa incluye la fila propia de
//! Arpía (pid centinela 0, [`RowKind::App`]) con su RSS real leído de
//! `/proc/self/status`: el proceso que corre el feed (la app en tablet,
//! la herramienta en `sim`), para que se vea cuánto consume Arpía misma.
//! Solo las filas [`RowKind::Guest`] son closable ([`ProcessRow::closable`]).

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arpia_core::agent::{GuestMemory, GuestStats};
use arpia_core::path_resolver::WorkDirs;

use crate::infra::agent::{AgentClient, AgentConfig, AgentEvent};
use crate::infra::agent_asset::{self, AGENT_GUEST_PATH};
use crate::infra::container::UprootExecPort;
use crate::infra::pipe::DaemonSpawn;
use crate::infra::store_layout;

/// Delta cadence asked of the daemon while the panel is visible (the
/// daemon clamps to its 300 ms floor).
pub const WATCH_ACTIVE_MS: u64 = 1_000;

/// Delta cadence while the panel is hidden: fewer guest deltas and drain
/// wakeups while Recursos is not on screen.
pub const WATCH_IDLE_MS: u64 = 10_000;

/// How long the drain loop blocks on the event channel with the watch
/// active (`applied_ms <= 1 s`) before checking the connection/commands.
const DRAIN_POLL: Duration = Duration::from_millis(250);

/// Blocking ceiling on the event channel while the watch is in the idle
/// cadence (no need to poll as often when deltas arrive every 10 s).
const DRAIN_POLL_IDLE: Duration = Duration::from_millis(500);

/// Backoff schedule for reconnect attempts after a death or a failed
/// handshake: 1 s doubling to a 30 s cap; a successful handshake resets
/// it to the start.
const BACKOFF_START: Duration = Duration::from_secs(1);
const BACKOFF_CAP: Duration = Duration::from_secs(30);

/// Cadence for "environment not ready yet" retries (missing rootfs,
/// manifest or binary): the boot-run prepare fixes those on its own, so
/// a slow retry is enough — no error storm at startup.
const PREREQ_RETRY: Duration = Duration::from_secs(5);

/// Qué representa una fila para el panel (P1.4.4c). Clasificación pura
/// por `comm` (mismo vocabulario que el `classify` de `arpia-inspect`,
/// salvo `tool`: el proceso propio se inyecta como [`RowKind::App`]).
/// Determinista: el mismo nombre siempre da el mismo kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// Arpía misma (la app, o el proceso que corre el feed): fila
    /// propia con pid centinela 0 y RSS real. Matarla sale la app.
    App,
    /// El `arpia-agent` del guest: matarlo tumba el feed.
    Daemon,
    /// Supervisores uProot (`libuproot.so`/`libproot.so`): matarlos
    /// tumba la sesión y el feed la reespaune — infra, no objetivo.
    Uproot,
    /// Todo lo demás del guest: las únicas filas closables.
    Guest,
}

impl RowKind {
    /// Etiqueta estable para el ledger (`sim`/`diff`) y la UI.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Daemon => "daemon",
            Self::Uproot => "uproot",
            Self::Guest => "guest",
        }
    }
}

/// Clasificación por nombre de kernel (`comm`, 15 chars): `arpia-agent`
/// → daemon; `libuproot.so`/`libproot.so`/cualquier nombre con
/// `uproot`/`libproot` → uproot; nombre de paquete
/// (`com.alfredourq…`) o `arpia` → app; el resto → guest.
fn kind_of(name: &str) -> RowKind {
    let n = name.to_lowercase();
    if n == "arpia-agent" {
        RowKind::Daemon
    } else if n == "libuproot.so"
        || n == "libproot.so"
        || n.contains("uproot")
        || n.contains("libproot")
    {
        RowKind::Uproot
    } else if n.starts_with("com.alfredourq") || n == "arpia" {
        RowKind::App
    } else {
        RowKind::Guest
    }
}

/// One guest process row as the panel shows it (PLAN.md §11.6: PID,
/// name, CPU %, memory, state — kill comes later).
#[derive(Clone, Debug, PartialEq)]
pub struct ProcessRow {
    /// The `/proc` directory number. La fila propia de Arpía lleva el
    /// centinela 0 (el glob de `/proc` nunca emite un pid 0, así que
    /// las keys de la lista siguen siendo únicas).
    pub pid: u32,
    /// Qué representa la fila para el panel (P1.4.4c).
    pub kind: RowKind,
    /// Program name (`comm`, 15-char kernel limit).
    pub name: String,
    /// Kernel state letter (`R`, `S`, `D`, `Z`, `T`, …).
    pub state: String,
    /// CPU percent relative to one core since the previous sample;
    /// `None` until the second delta arrives or the daemon omits it.
    pub cpu_pct: Option<f64>,
    /// Resident set size in KiB (`VmRSS`); `None` when unavailable.
    pub mem_rss_kb: Option<u64>,
    /// Parent PID (`ppid`, field 4 of `/proc/<pid>/stat`).
    pub ppid: Option<u32>,
    /// Command line (`/proc/<pid>/cmdline`, NUL → spaces, capped at 512
    /// bytes); `None` for kernel threads, older daemons o cuando el delta
    /// la omite porque no cambió. Compartida con `Arc<str>` para que clonar
    /// una fila o la tabla sea barato.
    pub cmdline: Option<Arc<str>>,
}

impl From<arpia_core::agent::ProcessInfo> for ProcessRow {
    fn from(info: arpia_core::agent::ProcessInfo) -> Self {
        let kind = kind_of(&info.name);
        let ppid = info.ppid.and_then(|p| u32::try_from(p).ok());
        Self {
            pid: u32::try_from(info.pid).unwrap_or(u32::MAX),
            kind,
            name: info.name,
            state: info.state.to_string(),
            cpu_pct: info.cpu_pct,
            mem_rss_kb: info.mem_rss_kb,
            ppid,
            // `Some("")` es el centinela del agente para cmdline vacía en
            // un delta explícito; una fila normal nunca guarda cadena vacía.
            cmdline: info.cmdline.map(Arc::from),
        }
    }
}

impl ProcessRow {
    /// Whether the row represents a dead process: kernel state `Z`
    /// (zombie). The pid still exists in `/proc` (waiting for its
    /// parent to reap it) but consumes no resources and cannot be
    /// killed — only the parent can reap it. P1.4.4b: the UI excludes
    /// these from the active count and drops the ✕ for them.
    #[must_use]
    pub fn is_dead(&self) -> bool {
        self.state == "Z"
    }

    /// Whether the panel should offer a ✕ for this row: solo las
    /// filas [`RowKind::Guest`] vivas que no sean el init del guest
    /// (pid 1). Los zombies no se pueden matar (solo el padre los
    /// reapienta); App/Daemon/Uproot sacarían la app, tumbarían el
    /// feed o la sesión; y el agente rechaza matar el init del guest
    /// — P1.4.4d: en tablet la "sesión de terminal" (el bash que no
    /// cerraba) es ese init, y ofrecerle ✕ era un control que siempre
    /// falla con "no se puede matar el init del guest (pid 1)".
    #[must_use]
    pub fn closable(&self) -> bool {
        !self.is_dead() && self.pid != 1 && self.kind == RowKind::Guest
    }
}

/// The shared process table. `version` is bumped on every change so the
/// UI drainer can skip no-op ticks.
#[derive(Debug, Default)]
pub struct ProcessTable {
    /// Bumped on every applied snapshot/delta or error change.
    pub version: u64,
    /// Rows sorted by pid ascending. Compartidas con `Arc` para que el
    /// drainer de la UI y el monitor clonen la tabla sin duplicar nombres ni
    /// cmdlines en cada tick.
    pub rows: Vec<Arc<ProcessRow>>,
    /// Last connection/subscription failure (empty when healthy). The
    /// last known rows stay visible while this is set.
    pub error: String,
    /// `true` when `error` is a feed/connection failure (not a kill
    /// refusal); salud y eventos usan esto para no confundir un kill
    /// rechazado con el feed caído.
    pub feed_error: bool,
    /// Resultado del último kill (P1.4.4e): `"kill {pid}: {state|error}
    /// en {ms} ms"`, siempre visible bajo el contador. Instrumentación
    /// para distinguir de un vistazo señal entregada (`gone`/`killed`),
    /// señal que no llegó (`alive`), rechazo (error) o ack que miente
    /// sobre el `/proc` virtualizado. Persiste hasta el próximo kill.
    pub last_kill: String,
    /// True once the first snapshot landed — ends the loading state.
    pub loaded: bool,
    /// Última lectura de `/proc/meminfo` del guest (P1.4.3). `None`
    /// mientras no llegue snapshot o si el agente es previo a P1.4.3.
    pub memory: Option<GuestMemory>,
    /// Últimas métricas globales del guest (panel de recursos, Fase A):
    /// CPU global/por núcleo, load average y frecuencia. `None` con
    /// agentes previos.
    pub stats: Option<GuestStats>,
    /// Reconexiones del feed desde el arranque (sesiones establecidas que
    /// se cayeron). Lo muestra la tira de salud.
    pub reconnects: u64,
    /// `ts` de la última muestra aplicada (epoch ms del agente).
    pub last_sample_ms: u64,
    /// Versión del daemon reportada en `hello_ack`.
    pub agent_version: String,
    /// Rootfs reportado por el daemon en `hello_ack`.
    pub rootfs_id: String,
}

/// Copia ligera de la tabla sin las filas (para el monitor del panel).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProcessSummary {
    /// Versión de la tabla.
    pub version: u64,
    /// Llegó al menos un snapshot.
    pub loaded: bool,
    /// Último error (conexión o kill).
    pub error: String,
    /// `true` si `error` es de conexión.
    pub feed_error: bool,
    /// Reconexiones acumuladas.
    pub reconnects: u64,
    /// `ts` de la última muestra.
    pub last_sample_ms: u64,
    /// Resultado del último kill.
    pub last_kill: String,
    /// Memoria del guest.
    pub memory: Option<GuestMemory>,
    /// Métricas globales del guest.
    pub stats: Option<GuestStats>,
    /// Versión del daemon.
    pub agent_version: String,
    /// Rootfs del daemon.
    pub rootfs_id: String,
    /// Total de filas de la tabla (saturado a u32).
    pub process_count: u32,
    /// Procesos vivos (sin zombies).
    pub active_processes: u32,
    /// RSS sumado de los procesos vivos en KiB.
    pub active_ram_kb: u64,
}

/// A running persistent feed. Clone the [`Arc`] returned by
/// [`ProcFeed::start`]; the thread outlives it and the app process (the
/// uProot `--kill-on-exit` sweeps the guest tree on exit, §11.8.1).
pub struct ProcFeed {
    table: Arc<Mutex<ProcessTable>>,
    cmd_tx: Sender<FeedCmd>,
    watch_ms: Arc<AtomicU64>,
}

/// Commands from the UI thread into the feed loop (the only thread that
/// owns the daemon connection).
enum FeedCmd {
    /// Ask the daemon to signal a guest process (`proc/kill`).
    Kill { pid: i32 },
    /// Skip the current wait/backoff and reconnect now (botón Reintentar).
    Retry,
    /// El intervalo deseado del watch cambió: despierta al drain para
    /// aplicar el nuevo `proc/watch` (el valor vive en `ProcFeed::watch_ms`).
    WatchInterval,
}

/// Por qué terminó [`drain`].
enum DrainExit {
    /// Se cayó la conexión o el canal de eventos.
    Died,
    /// El usuario pidió reintentar: reconectar sin backoff.
    Retry,
}

impl ProcFeed {
    /// Alias asociado de [`WATCH_ACTIVE_MS`] (contrato del monitor).
    pub const WATCH_ACTIVE_MS: u64 = crate::services::proc_feed::WATCH_ACTIVE_MS;
    /// Alias asociado de [`WATCH_IDLE_MS`] (contrato del monitor).
    pub const WATCH_IDLE_MS: u64 = crate::services::proc_feed::WATCH_IDLE_MS;

    /// Starts the background feed thread over a work dir (the app's is
    /// [`work_dir`](crate::services::env::work_dir)) and returns the
    /// handle to read the table. Non-blocking. El transporte del daemon es
    /// uProot; para headless ver [`start_with_spawn`](Self::start_with_spawn).
    #[must_use]
    pub fn start(work_dir: &Path) -> Arc<Self> {
        let dirs = WorkDirs::new(work_dir.to_path_buf());
        let exec = UprootExecPort::new(dirs.work_dir.clone(), dirs.rootfs())
            .with_binds(crate::infra::container::logical_binds(&dirs));
        Self::start_with_spawn(exec, work_dir)
    }

    /// Igual que [`start`](Self::start) pero con transporte de daemon
    /// propio (seam [`DaemonSpawn`], P1.4.2 fase 2): la app usa uProot;
    /// las herramientas headless pueden usar
    /// [`HostDirectExec`](crate::infra::pipe::HostDirectExec) donde un proot
    /// anidado no puede execuear el guest (bloqueo estructural P1.4.0). Las
    /// puertas de prerequisito ([`prereq_config`]) siguen siendo del
    /// entorno (rootfs + manifest + asset del agente), no del transporte.
    #[must_use]
    pub fn start_with_spawn<S>(spawn: S, work_dir: &Path) -> Arc<Self>
    where
        S: DaemonSpawn + Send + 'static,
    {
        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
        let watch_ms = Arc::new(AtomicU64::new(WATCH_ACTIVE_MS));
        let feed = Arc::new(Self {
            table: Arc::new(Mutex::new(ProcessTable::default())),
            cmd_tx,
            watch_ms: Arc::clone(&watch_ms),
        });
        let table = Arc::clone(&feed.table);
        let work_dir = work_dir.to_path_buf();
        let table_for_thread = Arc::clone(&table);
        // El hilo no es crítico: sin él el panel se queda en "Cargando…"
        // con el error vacío; degradar sin tumbar la app.
        if std::thread::Builder::new()
            .name("arpia-proc-feed".into())
            .spawn(move || run(spawn, work_dir, table_for_thread, cmd_rx, watch_ms))
            .is_err()
        {
            set_feed_error(&table, "no se pudo iniciar el hilo del feed de procesos");
        }
        feed
    }

    /// Current table version (the drainer compares before cloning).
    pub fn version(&self) -> u64 {
        self.table.lock().map(|t| t.version).unwrap_or(0)
    }

    /// A clone of the whole table. Called only when [`version`](Self::version)
    /// changed since the last read.
    #[must_use]
    pub fn table(&self) -> ProcessTable {
        self.table
            .lock()
            .map(|t| ProcessTable {
                version: t.version,
                rows: t.rows.clone(),
                error: t.error.clone(),
                feed_error: t.feed_error,
                last_kill: t.last_kill.clone(),
                loaded: t.loaded,
                memory: t.memory,
                stats: t.stats.clone(),
                reconnects: t.reconnects,
                last_sample_ms: t.last_sample_ms,
                agent_version: t.agent_version.clone(),
                rootfs_id: t.rootfs_id.clone(),
            })
            .unwrap_or_default()
    }

    /// Copia ligera sin filas para el monitor del panel.
    #[must_use]
    pub fn summary(&self) -> ProcessSummary {
        self.table
            .lock()
            .map(|t| {
                let (active_processes, active_ram_kb) =
                    crate::services::process_view::active_stats(&t.rows);
                ProcessSummary {
                    version: t.version,
                    loaded: t.loaded,
                    error: t.error.clone(),
                    feed_error: t.feed_error,
                    reconnects: t.reconnects,
                    last_sample_ms: t.last_sample_ms,
                    last_kill: t.last_kill.clone(),
                    memory: t.memory,
                    stats: t.stats.clone(),
                    agent_version: t.agent_version.clone(),
                    rootfs_id: t.rootfs_id.clone(),
                    process_count: u32::try_from(t.rows.len()).unwrap_or(u32::MAX),
                    active_processes,
                    active_ram_kb,
                }
            })
            .unwrap_or_default()
    }

    /// Asks the daemon to signal a guest process (SIGTERM by default;
    /// `proc/kill`, P1.3b). Never blocks the caller: the feed thread
    /// performs the RPC while draining the watch; a refused kill shows
    /// up on the table's error line (e.g. the process died just before).
    pub fn kill(&self, pid: i32) {
        // Canal unbounded: `send` nunca bloquea; solo falla si el hilo
        // del feed murió (la app se está yendo — irrelevante).
        let _ = self.cmd_tx.send(FeedCmd::Kill { pid });
    }

    /// Pide al hilo del feed que reintente ya: interrumpe el backoff o la
    /// espera de prerequisitos y vuelve a conectar sin esperar. Nunca
    /// bloquea; si el hilo ya está conectado, fuerza una reconexión.
    pub fn retry(&self) {
        let _ = self.cmd_tx.send(FeedCmd::Retry);
    }

    /// Cambia el intervalo deseado del `proc/watch` (clampeado al suelo de
    /// 300 ms del daemon). Si el valor cambia, despierta al drain para
    /// reenviar `proc/watch`; si ya era ese, es un no-op sin mensaje.
    pub fn set_watch_interval(&self, interval_ms: u64) {
        let desired = interval_ms.max(300);
        if self.watch_ms.load(Ordering::Relaxed) == desired {
            return;
        }
        self.watch_ms.store(desired, Ordering::Relaxed);
        let _ = self.cmd_tx.send(FeedCmd::WatchInterval);
    }

    /// Intervalo deseado actual del `proc/watch` en ms.
    #[must_use]
    pub fn watch_interval_ms(&self) -> u64 {
        self.watch_ms.load(Ordering::Relaxed)
    }
}

/// Espera `duration` pero despierta antes si llega [`FeedCmd::Retry`].
/// Devuelve `true` si el usuario pidió reintentar. Los `Kill` que lleguen
/// durante la espera se descartan: no hay conexión para servirlos.
fn wait_or_retry(duration: Duration, cmd_rx: &Receiver<FeedCmd>) -> bool {
    let deadline = Instant::now() + duration;
    loop {
        loop {
            match cmd_rx.try_recv() {
                Ok(FeedCmd::Retry) => return true,
                Ok(FeedCmd::Kill { .. }) => {}
                // Sin conexión no hay watch que reajustar: al reconectar,
                // `run` lee el valor actual de `watch_ms`.
                Ok(FeedCmd::WatchInterval) => {}
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        std::thread::sleep((deadline - now).min(Duration::from_millis(50)));
    }
}

/// Feed loop: keep the subscription alive forever, repairing on death.
fn run<S: DaemonSpawn>(
    spawn: S,
    work_dir: std::path::PathBuf,
    table: Arc<Mutex<ProcessTable>>,
    cmd_rx: Receiver<FeedCmd>,
    watch_ms: Arc<AtomicU64>,
) {
    let dirs = WorkDirs::new(work_dir);
    let mut backoff = BACKOFF_START;

    loop {
        // Prerequisites: slow retry cadence, plain message (the prepare
        // boot-run fixes them without user action).
        let Some(config) = prereq_config(&dirs) else {
            set_feed_error(&table, &prereq_error(&dirs));
            wait_or_retry(PREREQ_RETRY, &cmd_rx);
            continue;
        };
        // uProot binds existing host paths; best-effort like Diagnostics.
        for dir in [dirs.projects(), dirs.store()] {
            let _ = std::fs::create_dir_all(&dir);
        }

        let client = match AgentClient::connect(&spawn, &config) {
            Ok(client) => client,
            Err(error) => {
                set_feed_error(&table, &format!("agente: {error} — reintentando…"));
                if wait_or_retry(backoff, &cmd_rx) {
                    backoff = BACKOFF_START;
                } else {
                    backoff = (backoff * 2).min(BACKOFF_CAP);
                }
                continue;
            }
        };
        // Handshake survived: the backoff resets and identity is stored
        // for the device-info card.
        backoff = BACKOFF_START;
        set_identity(&table, client.agent_version(), client.rootfs_id());
        clear_error(&table);

        let applied_ms = watch_ms.load(Ordering::Relaxed);
        if let Err(error) = client.proc_watch(applied_ms, true, true) {
            bump_reconnect(&table);
            set_feed_error(&table, &format!("proc/watch: {error} — reintentando…"));
            client.shutdown();
            if wait_or_retry(backoff, &cmd_rx) {
                backoff = BACKOFF_START;
            } else {
                backoff = (backoff * 2).min(BACKOFF_CAP);
            }
            continue;
        }
        let Some(events) = client.events() else {
            bump_reconnect(&table);
            set_feed_error(&table, "canal de eventos del agente indisponible");
            client.shutdown();
            if wait_or_retry(backoff, &cmd_rx) {
                backoff = BACKOFF_START;
            } else {
                backoff = (backoff * 2).min(BACKOFF_CAP);
            }
            continue;
        };

        match drain(
            &client,
            events,
            &cmd_rx,
            &table,
            watch_ms.as_ref(),
            applied_ms,
        ) {
            DrainExit::Retry => {
                client.shutdown();
                backoff = BACKOFF_START;
                continue;
            }
            DrainExit::Died => {}
        }
        // Stream died (or the channel disconnected): the rows stay
        // visible, the error says we are reconnecting. Backoff applies
        // on the next connect.
        bump_reconnect(&table);
        set_feed_error(&table, "agente caído — reconectando…");
    }
}

/// Applies snapshots and deltas until the stream dies, servicing pending
/// [`FeedCmd::Kill`] requests between polls. The kill RPC blocks on its
/// ack (resolved by the client's dispatcher, not by this drain), so the
/// watch frames simply queue on the bounded event channel meanwhile —
/// they are coalescing pushes, dropping stale ones is fine. When the ack
/// carries the final observed state (P1.4.4), the row resolves
/// immediately instead of waiting for the next delta: `gone`/`killed`
/// remove it, `zombie` marks it `Z` (dead but present until reaped).
fn drain(
    client: &AgentClient,
    events: Receiver<AgentEvent>,
    cmd_rx: &Receiver<FeedCmd>,
    table: &Arc<Mutex<ProcessTable>>,
    watch_ms: &AtomicU64,
    mut applied_ms: u64,
) -> DrainExit {
    loop {
        loop {
            match cmd_rx.try_recv() {
                Ok(FeedCmd::Kill { pid }) => handle_kill(client, table, pid),
                Ok(FeedCmd::Retry) => return DrainExit::Retry,
                Ok(FeedCmd::WatchInterval) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return DrainExit::Died,
            }
        }
        let desired_ms = watch_ms.load(Ordering::Relaxed);
        if desired_ms != applied_ms {
            match client.proc_watch(desired_ms, true, true) {
                Ok(_snapshot) => {
                    // El snapshot de la respuesta se ignora: la tabla ya
                    // tiene el último estado y reemplazarla podría pisar
                    // deltas encolados; el daemon empieza a emitir deltas
                    // al nuevo intervalo y el siguiente refresca la vista.
                    applied_ms = desired_ms;
                }
                Err(error) => {
                    set_feed_error(table, &format!("proc/watch: {error} — reintentando…"));
                    return DrainExit::Retry;
                }
            }
        }
        let poll = if applied_ms <= WATCH_ACTIVE_MS {
            DRAIN_POLL
        } else {
            DRAIN_POLL_IDLE
        };
        match events.recv_timeout(poll) {
            Ok(AgentEvent::Push(arpia_core::agent::ServerMessage::ProcSnapshot {
                processes,
                memory,
                stats,
                ts,
                ..
            })) => {
                let mut rows: Vec<Arc<ProcessRow>> = processes
                    .into_iter()
                    .map(|mut info| {
                        if info.cmdline.as_deref() == Some("") {
                            info.cmdline = None;
                        }
                        Arc::new(info.into())
                    })
                    .collect();
                upsert_self_row(&mut rows);
                apply(table, |t| {
                    t.rows = sort_by_pid(rows);
                    t.loaded = true;
                    t.error = String::new();
                    t.feed_error = false;
                    t.memory = memory;
                    t.stats = stats;
                    t.last_sample_ms = sample_ts(ts);
                    t.version += 1;
                });
            }
            Ok(AgentEvent::Push(arpia_core::agent::ServerMessage::ProcDelta {
                upserts,
                removals,
                memory,
                stats,
                ts,
                ..
            })) => {
                let upserts: Vec<ProcessRow> = upserts.into_iter().map(Into::into).collect();
                apply(table, |t| {
                    apply_delta(t, upserts, &removals);
                    t.loaded = true;
                    t.error = String::new();
                    t.feed_error = false;
                    if memory.is_some() {
                        t.memory = memory;
                    }
                    if stats.is_some() {
                        t.stats = stats;
                    }
                    t.last_sample_ms = sample_ts(ts);
                    t.version += 1;
                });
            }
            // Other pushes (session/event, apt/progress…): P1.3b has no
            // consumer for them yet; the bounded channel drops when full.
            Ok(AgentEvent::Push(_)) => {}
            Ok(AgentEvent::Died(_)) | Err(RecvTimeoutError::Disconnected) => {
                return DrainExit::Died;
            }
            Err(RecvTimeoutError::Timeout) => {
                // The client died outside the channel (should not happen:
                // the dispatcher always emits Died); cheap safety net.
                if !client.is_alive() {
                    return DrainExit::Died;
                }
            }
        }
    }
}

/// Servicio de un `FeedCmd::Kill` dentro del drain: ejecuta el RPC y
/// resuelve la fila con el estado observado.
fn handle_kill(client: &AgentClient, table: &Arc<Mutex<ProcessTable>>, pid: i32) {
    // P1.4.4e: todo resultado queda en `last_kill` (línea visible de la
    // UI) — instrumentación para distinguir entrega de señal
    // (gone/killed), señal que no llegó (alive), rechazo (error) o un
    // /proc virtualizado que miente, sin logs ni tablet intermedia.
    let started = Instant::now();
    match client.proc_kill(pid, None) {
        Ok(outcome) if outcome.ok => {
            set_last_kill(
                table,
                &format!(
                    "kill {pid}: {} en {} ms",
                    outcome.state.as_deref().unwrap_or("sin verificar"),
                    started.elapsed().as_millis()
                ),
            );
            match outcome.state.as_deref() {
                Some("gone") | Some("killed") => remove_row(table, pid),
                Some("zombie") => mark_row_dead(table, pid),
                // `None` (unverified) or `alive`: the next delta
                // tells the truth; nothing to resolve here.
                _ => {}
            }
        }
        Ok(outcome) => {
            let detail = outcome.error.as_deref().unwrap_or("sin detalle");
            set_last_kill(table, &format!("kill {pid}: {detail}"));
            set_runtime_error(table, &format!("matar {pid}: {detail}"));
        }
        Err(error) => {
            set_last_kill(table, &format!("kill {pid}: {error}"));
            set_runtime_error(table, &format!("matar {pid}: {error}"));
        }
    }
}

/// Builds the connection config when every prerequisite is met; `None`
/// otherwise (the caller shows [`prereq_error`]).
fn prereq_config(dirs: &WorkDirs) -> Option<AgentConfig> {
    if !agent_asset::is_available() {
        return None;
    }
    if !UprootExecPort::new(dirs.work_dir.clone(), dirs.rootfs()).is_ready() {
        return None;
    }
    let manifest = store_layout::read_manifest(dirs).ok()?;
    if !agent_asset::agent_binary_installed(&dirs.store()) {
        return None;
    }
    Some(AgentConfig {
        daemon_program: AGENT_GUEST_PATH.to_owned(),
        compatibility_key: manifest.compatibility_key.as_str().to_owned(),
        ..Default::default()
    })
}

/// The concrete missing prerequisite, for the panel's error line.
/// Mirrors the gates of [`prereq_config`] in the same order.
fn prereq_error(dirs: &WorkDirs) -> String {
    if !agent_asset::is_available() {
        return "el binario del agente no está disponible en este target".to_owned();
    }
    if !UprootExecPort::new(dirs.work_dir.clone(), dirs.rootfs()).is_ready() {
        return "el entorno no está preparado todavía…".to_owned();
    }
    if store_layout::read_manifest(dirs).is_err() {
        return "manifest del store no legible".to_owned();
    }
    if !agent_asset::agent_binary_installed(&dirs.store()) {
        return "agente no instalado en el store".to_owned();
    }
    "feed del agente no disponible".to_owned()
}

/// Drops a row right after the agent confirmed the process is gone
/// (P1.4.4b): no waiting for the delta — the ✕ feels instant, and the
/// next snapshot/delta will not bring the pid back (it is out of
/// `/proc`).
fn remove_row(table: &Arc<Mutex<ProcessTable>>, pid: i32) {
    apply(table, |t| {
        let before = t.rows.len();
        t.rows
            .retain(|r| i32::try_from(r.pid).unwrap_or(i32::MAX) != pid);
        if t.rows.len() != before {
            t.version += 1;
        }
    });
}

/// Marks a row dead (`Z`) after the agent declared the target a zombie
/// (P1.4.4b): the pid persists in `/proc` until the parent reaps it,
/// but the UI can already treat it as dead (out of the count, no ✕).
/// The next delta confirms the same state from `/proc`.
fn mark_row_dead(table: &Arc<Mutex<ProcessTable>>, pid: i32) {
    apply(table, |t| {
        if let Some(row) = t
            .rows
            .iter_mut()
            .find(|r| i32::try_from(r.pid).unwrap_or(i32::MAX) == pid)
            && row.state != "Z"
        {
            Arc::make_mut(row).state = "Z".to_owned();
            t.version += 1;
        }
    });
}

/// La fila propia de Arpía (P1.4.4c): el proceso que corre el feed (la
/// app en tablet, la herramienta en `sim`) aparece siempre con su RSS
/// real leído de `/proc/self/status` (`VmRSS`, siempre legible para el
/// propio proceso) y el pid centinela 0. Sin esto el usuario no puede
/// ver cuánto consume Arpía misma — la queja que motivó 4c, porque el
/// agente dentro del guest no necesariamente ve el proceso Android.
fn self_row() -> Option<ProcessRow> {
    use std::io::BufRead;

    // Corta en `VmRSS:` sin cargar `/proc/self/status` completo en un
    // String en cada delta (cada 1 s activo, 10 s oculto).
    let file = std::fs::File::open("/proc/self/status").ok()?;
    let rss_kb = std::io::BufReader::new(file)
        .lines()
        .map_while(Result::ok)
        .find_map(|l| {
            let rest = l.strip_prefix("VmRSS:")?;
            rest.split_whitespace().next()?.parse::<u64>().ok()
        })?;
    let name = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        // Android lanza toda app vía `app_process64`: ese exe no
        // informa nada (captura de tablet 2026-12-22) y el usuario
        // pidió "un proceso que diga arpía" → fallback "arpia"; la UI
        // añade el sufijo `· app`.
        .filter(|n| !n.is_empty() && !n.starts_with("app_process"))
        .unwrap_or_else(|| "arpia".to_owned());
    Some(ProcessRow {
        pid: 0,
        kind: RowKind::App,
        name,
        state: String::new(),
        cpu_pct: None,
        mem_rss_kb: Some(rss_kb),
        ppid: None,
        cmdline: None,
    })
}

/// Inserta o refresca la fila propia en cada reconstrucción de la mesa:
/// si ya está (pid 0) se reemplaza con el RSS más fresco; si no, se
/// inserta. La lectura de `/proc/self/status` es un solo fichero por
/// reconstrucción de la tabla (cada delta) — barato.
fn upsert_self_row(rows: &mut Vec<Arc<ProcessRow>>) {
    let Some(row) = self_row() else { return };
    let row = Arc::new(row);
    match rows.iter_mut().position(|r| r.pid == 0) {
        Some(at) => rows[at] = row,
        None => rows.push(row),
    }
}

/// Applies a `proc/delta` to the table: upserts replace by pid (new pids
/// append), removals drop, then the table re-sorts.
fn apply_delta(table: &mut ProcessTable, upserts: Vec<ProcessRow>, removals: &[i32]) {
    for mut row in upserts {
        match table
            .rows
            .iter()
            .position(|existing| existing.pid == row.pid)
        {
            Some(at) => {
                // El agente omite `cmdline` en los deltas de procesos ya
                // conocidos (solo la manda al nacer o cambiar de comm):
                // `None` = sin cambio → conservar la copia previa
                // compartida; `Some("")` = vacía explícita (exec a un
                // proceso sin argv) → limpiar.
                match row.cmdline.as_deref() {
                    None => row.cmdline = table.rows[at].cmdline.clone(),
                    Some("") => row.cmdline = None,
                    Some(_) => {}
                }
                table.rows[at] = Arc::new(row);
            }
            None => {
                if row.cmdline.as_deref() == Some("") {
                    row.cmdline = None;
                }
                table.rows.push(Arc::new(row));
            }
        }
    }
    if !removals.is_empty() {
        table
            .rows
            .retain(|row| !removals.contains(&i32::try_from(row.pid).unwrap_or(i32::MAX)));
    }
    upsert_self_row(&mut table.rows);
    sort_by_pid_in_place(&mut table.rows);
}

/// Stable pid ordering (the daemon emits in `/proc` glob order).
fn sort_by_pid(mut rows: Vec<Arc<ProcessRow>>) -> Vec<Arc<ProcessRow>> {
    sort_by_pid_in_place(&mut rows);
    rows
}

fn sort_by_pid_in_place(rows: &mut [Arc<ProcessRow>]) {
    rows.sort_by_key(|row| row.pid);
}

/// Locks the table, applies `change` and never panics on poisoning
/// (a broken table degrades the panel, it does not take the app down).
fn apply(table: &Arc<Mutex<ProcessTable>>, change: impl FnOnce(&mut ProcessTable)) {
    if let Ok(mut table) = table.lock() {
        change(&mut table);
    }
}

fn sample_ts(ts: u64) -> u64 {
    if ts > 0 {
        ts
    } else {
        crate::services::clock::unix_ms()
    }
}

fn set_feed_error(table: &Arc<Mutex<ProcessTable>>, message: &str) {
    apply(table, |t| {
        if t.error != message || !t.feed_error {
            t.error = message.to_owned();
            t.feed_error = true;
            t.version += 1;
        }
    });
}

fn set_runtime_error(table: &Arc<Mutex<ProcessTable>>, message: &str) {
    apply(table, |t| {
        if t.error != message || t.feed_error {
            t.error = message.to_owned();
            t.feed_error = false;
            t.version += 1;
        }
    });
}

fn clear_error(table: &Arc<Mutex<ProcessTable>>) {
    apply(table, |t| {
        if !t.error.is_empty() || t.feed_error {
            t.error = String::new();
            t.feed_error = false;
            t.version += 1;
        }
    });
}

fn bump_reconnect(table: &Arc<Mutex<ProcessTable>>) {
    apply(table, |t| {
        t.reconnects = t.reconnects.saturating_add(1);
        t.version += 1;
    });
}

fn set_identity(table: &Arc<Mutex<ProcessTable>>, agent_version: &str, rootfs_id: &str) {
    apply(table, |t| {
        if t.agent_version != agent_version || t.rootfs_id != rootfs_id {
            t.agent_version = agent_version.to_owned();
            t.rootfs_id = rootfs_id.to_owned();
            t.version += 1;
        }
    });
}

fn set_last_kill(table: &Arc<Mutex<ProcessTable>>, message: &str) {
    apply(table, |t| {
        if t.last_kill != message {
            t.last_kill = message.to_owned();
            t.version += 1;
        }
    });
}
