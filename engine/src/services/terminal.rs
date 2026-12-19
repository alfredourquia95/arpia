//! Multisession terminal service (PLAN.md P1-T): owns N live PTY sessions,
//! each with a versioned output buffer the UI drains.
//!
//! Pure logic, no NSH (PLAN.md §2): the UI supplies bytes through [`Self::write`]
//! and polls bytes out through [`Self::poll`]; the PTY itself sits behind
//! [`PtyPort`] (native on desktops, fake in tests). Each session's output is
//! capped so a noisy program cannot grow the engine without bound — the same
//! producer/drainer shape as the app's spike log.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use arpia_core::error::CoreResult;
use arpia_core::ports::{PtyPort, PtyRequest, PtySession};

/// Retained output per session: 256 KiB. Beyond that the oldest bytes are
/// dropped and the UI resyncs from the oldest retained byte.
const OUTPUT_CAP: usize = 256 * 1024;

/// A terminal session handle. Newtype so ids cannot be mixed with other u64s.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionId(u64);

impl SessionId {
    /// The raw id, for display and for the UI's per-session maps.
    pub fn get(self) -> u64 {
        self.0
    }
}

/// What the UI needs to render the session list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub id: SessionId,
    pub name: String,
    pub alive: bool,
}

/// Versioned byte buffer: `(version, bytes)` lets a drainer ask only for
/// what it has not consumed yet.
#[derive(Debug)]
struct OutputBuffer {
    inner: Mutex<BufferState>,
}

#[derive(Debug)]
struct BufferState {
    /// Total bytes ever written; the cursor `read_since` reports.
    version: u64,
    /// Retained tail, at most `cap` bytes.
    bytes: VecDeque<u8>,
    /// Version of `bytes[0]`; bytes before it were dropped.
    start: u64,
    cap: usize,
}

impl OutputBuffer {
    fn new() -> Self {
        Self {
            inner: Mutex::new(BufferState {
                version: 0,
                bytes: VecDeque::new(),
                start: 0,
                cap: OUTPUT_CAP,
            }),
        }
    }

    fn push(&self, data: &[u8]) {
        if let Ok(mut state) = self.inner.lock() {
            state.bytes.extend(data);
            state.version += data.len() as u64;
            let over = state.bytes.len().saturating_sub(state.cap);
            for _ in 0..over {
                state.bytes.pop_front();
                state.start += 1;
            }
        }
    }

    /// `(new_version, bytes written after `since`)`. If `since` is older
    /// than the retained window, the oldest retained byte is returned and
    /// the caller can detect the gap (`start() > since`).
    fn read_since(&self, since: u64) -> (u64, Vec<u8>) {
        match self.inner.lock() {
            Ok(state) => {
                let from = since.max(state.start);
                let offset = (from - state.start) as usize;
                (
                    state.version,
                    state.bytes.iter().skip(offset).copied().collect(),
                )
            }
            Err(_) => (0, Vec::new()),
        }
    }

    /// The oldest byte the buffer still holds, for gap detection.
    fn start(&self) -> u64 {
        self.inner.lock().map(|s| s.start).unwrap_or(0)
    }
}

struct SessionEntry {
    id: SessionId,
    name: String,
    // Arc<Mutex<…>> so a session's handles clone out of the map lock and the
    // entry stays Sync: `dyn PtySession` is Send but not Sync, and the hub
    // crosses to the UI through an `Arc`.
    child: Arc<Mutex<Box<dyn PtySession>>>,
    out: Arc<OutputBuffer>,
}

/// Clonable handles of one session, safe to use after the map lock drops.
struct SessionHandles {
    child: Arc<Mutex<Box<dyn PtySession>>>,
    out: Arc<OutputBuffer>,
}

/// The terminal hub: one per app, shared with every `terminal_panel`.
pub struct TerminalService {
    pty: Arc<dyn PtyPort>,
    sessions: Mutex<Vec<SessionEntry>>,
    next_id: Mutex<u64>,
}

impl TerminalService {
    pub fn new(pty: Arc<dyn PtyPort>) -> Self {
        Self {
            pty,
            sessions: Mutex::new(Vec::new()),
            next_id: Mutex::new(1),
        }
    }

    /// Spawns a session running the default shell (`$SHELL`, else `/bin/sh`).
    pub fn spawn(&self, name: Option<&str>) -> CoreResult<SessionId> {
        let (program, args) = default_shell();
        self.spawn_program(name, &program, &args, None)
    }

    /// Spawns a session running an explicit program.
    pub fn spawn_program(
        &self,
        name: Option<&str>,
        program: &str,
        args: &[String],
        cwd: Option<PathBuf>,
    ) -> CoreResult<SessionId> {
        let id = {
            let mut next = self.next_id.lock().expect("terminal next_id");
            let id = SessionId(*next);
            *next += 1;
            id
        };
        let request = PtyRequest {
            program: program.to_string(),
            args: args.to_vec(),
            cols: 80,
            rows: 24,
            cwd,
        };
        let out = Arc::new(OutputBuffer::new());
        let sink = out.clone();
        let child = Arc::new(Mutex::new(
            self.pty
                .spawn(&request, Arc::new(move |bytes| sink.push(&bytes)))?,
        ));
        let name = name
            .map(str::to_string)
            .unwrap_or_else(|| format!("sesión {}", id.get()));
        self.sessions
            .lock()
            .expect("terminal sessions")
            .push(SessionEntry {
                id,
                name,
                child,
                out,
            });
        Ok(id)
    }

    /// The live session list, in spawn order.
    pub fn sessions(&self) -> Vec<SessionInfo> {
        self.sessions
            .lock()
            .expect("terminal sessions")
            .iter()
            .map(|s| {
                let alive = s.child.lock().map(|c| c.is_alive()).unwrap_or(false);
                SessionInfo {
                    id: s.id,
                    name: s.name.clone(),
                    alive,
                }
            })
            .collect()
    }

    /// Sends user input to a session. Unknown or closed ids are ignored.
    pub fn write(&self, id: SessionId, data: &[u8]) {
        if let Some(handles) = self.handles(id) {
            if let Ok(child) = handles.child.lock() {
                child.write_input(data);
            }
        }
    }

    /// Propagates a window-size change (in cells) to the session's PTY.
    pub fn resize(&self, id: SessionId, cols: u16, rows: u16) {
        if let Some(handles) = self.handles(id) {
            if let Ok(child) = handles.child.lock() {
                child.resize(cols, rows);
            }
        }
    }

    /// `(version, bytes written after `since`)` for a session.
    pub fn poll(&self, id: SessionId, since: u64) -> (u64, Vec<u8>) {
        match self.handles(id) {
            Some(handles) => handles.out.read_since(since),
            None => (0, Vec::new()),
        }
    }

    /// The oldest byte a session's buffer still holds (for resync after a gap).
    pub fn buffer_start(&self, id: SessionId) -> u64 {
        self.handles(id).map(|h| h.out.start()).unwrap_or(0)
    }

    /// Kills and removes a session.
    pub fn close(&self, id: SessionId) {
        let mut sessions = self.sessions.lock().expect("terminal sessions");
        if let Some(position) = sessions.iter().position(|s| s.id == id) {
            let session = sessions.remove(position);
            if let Ok(child) = session.child.lock() {
                child.kill();
            }
        }
    }

    /// Clones one session's handles out of the map lock; the lock is held
    /// only for the clone, so PTY calls never happen under it.
    fn handles(&self, id: SessionId) -> Option<SessionHandles> {
        self.sessions
            .lock()
            .expect("terminal sessions")
            .iter()
            .find(|s| s.id == id)
            .map(|s| SessionHandles {
                child: Arc::clone(&s.child),
                out: Arc::clone(&s.out),
            })
    }
}

/// The shell new sessions start with: `$SHELL` when set, `/bin/sh` otherwise
/// (Windows gets `cmd`). On Android the program is a **guest** path: the
/// uProot PTY adapter (P1-T.5) execs it inside the Ubuntu rootfs, so
/// interactive bash is the default there.
fn default_shell() -> (String, Vec<String>) {
    #[cfg(target_os = "android")]
    {
        (String::from("/bin/bash"), vec!["-i".to_owned()])
    }
    #[cfg(windows)]
    {
        (String::from("cmd"), Vec::new())
    }
    #[cfg(not(any(windows, target_os = "android")))]
    {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
        (shell, Vec::new())
    }
}
