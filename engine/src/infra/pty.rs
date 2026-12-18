//! Native PTY adapter: real terminal sessions via the host's PTY layer.
//!
//! Desktops (unix/windows) spawn a real shell behind `portable-pty`; Android
//! gets an `Unsupported` stub because bionic has no `openpty` — the Android
//! terminal will arrive through uProot once proven on device (PLAN.md P1-T.5).
//!
//! This module is the only place in the engine that talks to a PTY directly;
//! everything above it sees `PtyPort`/`PtySession` (core), never `portable-pty`.

use std::sync::Arc;

use arpia_core::ports::{PtyPort, PtyRequest, PtySession};

#[cfg(target_os = "android")]
use arpia_core::error::{CoreError, CoreResult};
#[cfg(not(target_os = "android"))]
use arpia_core::error::CoreResult;
#[cfg(not(target_os = "android"))]
use imp::NativeSession;

#[derive(Debug, Default)]
pub struct NativePtyPort;

/// Android: no host PTY until the uProot PTY adapter is proven (P1-T.5).
#[cfg(target_os = "android")]
impl PtyPort for NativePtyPort {
    fn spawn(
        &self,
        _request: &PtyRequest,
        _on_output: Arc<dyn Fn(Vec<u8>) + Send + Sync>,
    ) -> CoreResult<Box<dyn PtySession>> {
        Err(CoreError::Unsupported(
            "host PTY on Android awaits the uProot PTY adapter (PLAN.md P1-T.5)",
        ))
    }
}

/// Desktop hosts: a real PTY + child process per session.
#[cfg(not(target_os = "android"))]
impl PtyPort for NativePtyPort {
    fn spawn(
        &self,
        request: &PtyRequest,
        on_output: Arc<dyn Fn(Vec<u8>) + Send + Sync>,
    ) -> CoreResult<Box<dyn PtySession>> {
        NativeSession::spawn(request, on_output)
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

    use arpia_core::error::{CoreError, CoreResult};
    use arpia_core::ports::{PtyRequest, PtySession};

    /// One live PTY session: writer + master for resize, child for kill,
    /// and a reader thread streaming output into the caller's callback.
    pub struct NativeSession {
        writer: Mutex<Box<dyn Write + Send>>,
        master: Box<dyn MasterPty + Send>,
        child: Mutex<Box<dyn Child + Send + Sync>>,
        alive: Arc<AtomicBool>,
    }

    impl NativeSession {
        pub fn spawn(
            request: &PtyRequest,
            on_output: Arc<dyn Fn(Vec<u8>) + Send + Sync>,
        ) -> CoreResult<Box<dyn PtySession>> {
            let pty_system = native_pty_system();
            let pair = pty_system
                .openpty(PtySize {
                    rows: request.rows,
                    cols: request.cols,
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(|e| CoreError::Io(format!("openpty: {e}")))?;

            let mut cmd = CommandBuilder::new(&request.program);
            cmd.args(&request.args);
            if let Some(cwd) = &request.cwd {
                cmd.cwd(cwd);
            }
            // Colors and 256-color escape support, like a real terminal.
            cmd.env("TERM", "xterm-256color");
            cmd.env("COLORTERM", "truecolor");

            let child = pair
                .slave
                .spawn_command(cmd)
                .map_err(|e| CoreError::Io(format!("spawn {}: {e}", request.program)))?;

            let mut reader = pair
                .master
                .try_clone_reader()
                .map_err(|e| CoreError::Io(format!("pty reader: {e}")))?;
            let writer = pair
                .master
                .take_writer()
                .map_err(|e| CoreError::Io(format!("pty writer: {e}")))?;

            let alive = Arc::new(AtomicBool::new(true));
            let thread_alive = Arc::clone(&alive);
            std::thread::Builder::new()
                .name("arpia-pty-reader".into())
                .spawn(move || {
                    let mut buf = [0u8; 8192];
                    loop {
                        match reader.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => on_output(buf[..n].to_vec()),
                            // EIO once the child exits (unix); anything else ends the stream.
                            Err(_) => break,
                        }
                    }
                    thread_alive.store(false, Ordering::SeqCst);
                })
                .map_err(|e| CoreError::Io(format!("reader thread: {e}")))?;

            Ok(Box::new(Self {
                writer: Mutex::new(writer),
                master: pair.master,
                child: Mutex::new(child),
                alive,
            }))
        }
    }

    impl PtySession for NativeSession {
        fn write_input(&self, data: &[u8]) {
            if let Ok(mut writer) = self.writer.lock() {
                let _ = writer.write_all(data);
                let _ = writer.flush();
            }
        }

        fn resize(&self, cols: u16, rows: u16) {
            let _ = self.master.resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            });
        }

        fn is_alive(&self) -> bool {
            self.alive.load(Ordering::SeqCst)
        }

        fn kill(&self) {
            if let Ok(child) = self.child.lock() {
                // `dyn Child` does not expose supertrait methods directly;
                // portable-pty hands out a killer object for exactly this.
                let mut killer = child.clone_killer();
                let _ = killer.kill();
            }
            self.alive.store(false, Ordering::SeqCst);
        }
    }
}