//! In-memory fakes: the contract reference every real adapter is measured
//! against (PLAN.md §5). They perform the same observable effects — create
//! the guaranteed files — without a container.

use std::sync::{Arc, Mutex};

use arpia_core::error::{CoreError, CoreResult};
use arpia_core::model::ProjectSummary;
use arpia_core::ports::{
    ProjectScaffoldPort, PtyPort, PtyRequest, PtySession, ScaffoldReport, ScaffoldRequest,
};

/// A scaffold that creates the guaranteed files directly. Records every
/// request so tests can assert on the calls.
#[derive(Default)]
pub struct FakeScaffoldPort {
    calls: Mutex<Vec<ScaffoldRequest>>,
    /// When set, the next call fails with this message instead of creating.
    fail_next: Mutex<Option<String>>,
}

impl FakeScaffoldPort {
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes the next `scaffold` call fail.
    pub fn fail_next(&self, message: impl Into<String>) {
        *self.fail_next.lock().expect("fake mutex") = Some(message.into());
    }

    /// Requests recorded so far.
    pub fn calls(&self) -> Vec<ScaffoldRequest> {
        self.calls.lock().expect("fake mutex").clone()
    }
}

#[async_trait::async_trait]
impl ProjectScaffoldPort for FakeScaffoldPort {
    async fn scaffold(&self, request: ScaffoldRequest) -> CoreResult<ScaffoldReport> {
        if let Some(message) = self.fail_next.lock().expect("fake mutex").take() {
            return Err(CoreError::Io(message));
        }
        let project_dir = request.dest.join(&request.name);
        std::fs::create_dir_all(project_dir.join("src"))
            .map_err(|e| CoreError::Io(e.to_string()))?;
        let files = crate::infra::layout::guaranteed_paths(&project_dir, request.template);
        for file in &files {
            std::fs::write(file, b"")
                .map_err(|e| CoreError::Io(format!("{}: {}", file.display(), e)))?;
        }
        self.calls.lock().expect("fake mutex").push(request.clone());
        Ok(ScaffoldReport {
            project: ProjectSummary {
                name: request.name.clone(),
                template: request.template,
                path: project_dir,
            },
            files: files.clone(),
        })
    }
}

/// A PTY port that spawns nothing: it emits a deterministic ANSI-colored
/// banner at spawn and echoes every input back through the same callback.
/// The contract reference for the terminal (P1-T): headless tests see the
/// "colored syntax" stream without a real shell.
#[derive(Default)]
pub struct FakePtyPort {
    calls: Mutex<Vec<PtyRequest>>,
    resizes: Arc<Mutex<Vec<(u16, u16)>>>,
}

impl FakePtyPort {
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests recorded so far.
    pub fn calls(&self) -> Vec<PtyRequest> {
        self.calls.lock().expect("fake mutex").clone()
    }

    /// `(cols, rows)` resizes recorded so far, in order.
    pub fn resizes(&self) -> Vec<(u16, u16)> {
        self.resizes.lock().expect("fake mutex").clone()
    }
}

impl PtyPort for FakePtyPort {
    fn spawn(
        &self,
        request: &PtyRequest,
        on_output: std::sync::Arc<dyn Fn(Vec<u8>) + Send + Sync>,
    ) -> CoreResult<Box<dyn PtySession>> {
        self.calls.lock().expect("fake mutex").push(request.clone());
        on_output(fake_banner());
        Ok(Box::new(FakePtySession {
            on_output,
            writes: Mutex::new(Vec::new()),
            resizes: Arc::clone(&self.resizes),
            alive: std::sync::atomic::AtomicBool::new(true),
        }))
    }
}

/// The fake's deterministic output: green/yellow/cyan/magenta colors so the
/// emulator's color path is exercised, plus a plain line for text asserts.
fn fake_banner() -> Vec<u8> {
    let mut out =
        b"\x1b[1;32mArpia\x1b[0m \x1b[33mfake\x1b[0m \x1b[36mpty\x1b[0m listo\r\n".to_vec();
    out.extend_from_slice(b"sesion lista\r\n");
    out
}

/// One fake session: echoes input (so a UI round trip is testable), records
/// resizes, and dies on `kill`.
struct FakePtySession {
    on_output: std::sync::Arc<dyn Fn(Vec<u8>) + Send + Sync>,
    writes: Mutex<Vec<Vec<u8>>>,
    resizes: Arc<Mutex<Vec<(u16, u16)>>>,
    alive: std::sync::atomic::AtomicBool,
}

impl PtySession for FakePtySession {
    fn write_input(&self, data: &[u8]) {
        if !self.alive.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let mut echo = b"\x1b[90mfake>\x1b[0m ".to_vec();
        echo.extend_from_slice(data);
        echo.extend_from_slice(b"\r\n");
        (self.on_output)(echo);
        self.writes.lock().expect("fake mutex").push(data.to_vec());
    }

    fn resize(&self, cols: u16, rows: u16) {
        self.resizes.lock().expect("fake mutex").push((cols, rows));
    }

    fn is_alive(&self) -> bool {
        self.alive.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn kill(&self) {
        self.alive.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}
