//! Native PTY adapter: real terminal sessions via the host's PTY layer.
//!
//! Desktops (unix/windows) spawn a real shell behind `portable-pty`. On
//! Android, where bionic has no `openpty`, [`uproot::UprootPtyPort`] opens
//! the Unix98 PTY manually (`posix_openpt` + `grantpt` + `unlockpt` +
//! `TIOCGPTN`) and execs the guest program through uProot with the slave as
//! its controlling terminal (PLAN.md P1-T.5).
//!
//! This module is the only place in the engine that talks to a PTY directly;
//! everything above it sees `PtyPort`/`PtySession` (core), never `portable-pty`
//! or libc PTY calls.

use std::sync::Arc;

use arpia_core::ports::{PtyPort, PtyRequest, PtySession};

#[cfg(target_os = "android")]
use arpia_core::error::CoreResult;
#[cfg(not(target_os = "android"))]
use arpia_core::error::CoreResult;
#[cfg(not(target_os = "android"))]
use imp::NativeSession;

#[derive(Debug, Default)]
pub struct NativePtyPort;

/// Android: sessions run guest programs through uProot over a manually
/// opened Unix98 PTY (the `Unsupported` stub is gone — P1-T.5).
#[cfg(target_os = "android")]
impl PtyPort for NativePtyPort {
    fn spawn(
        &self,
        request: &PtyRequest,
        on_output: Arc<dyn Fn(Vec<u8>) + Send + Sync>,
    ) -> CoreResult<Box<dyn PtySession>> {
        uproot::UprootPtyPort::default().spawn(request, on_output)
    }
}

/// The Android adapter (PLAN.md P1-T.5): every session is a guest program
/// executed through uProot with its stdio on a real Unix98 PTY.
///
/// bionic has no `openpty()`, so the pair is assembled from the pieces the
/// kernel does export: `posix_openpt` (master), `grantpt`/`unlockpt`, the
/// slave name via `TIOCGPTN` on the master, and the slave opened by path.
/// The child gets `setsid` + `TIOCSCTTY` on fd 0 in `pre_exec` — std has
/// already duplicated the slave onto 0/1/2 by then — so guest shells get a
/// real controlling terminal (job control, SIGINT), exactly like
/// `proot-distro` on Termux.
#[cfg(target_os = "android")]
mod uproot {
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::process::CommandExt;
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    use arpia_core::error::{CoreError, CoreResult};
    use arpia_core::path_resolver::WorkDirs;
    use arpia_core::ports::{PtyPort, PtyRequest, PtySession};

    use crate::infra::container::{BindMount, UprootExecPort, logical_binds};
    use crate::services::env::work_dir;

    /// PTY adapter over uProot, wired to the app's work dir: same rootfs,
    /// binds and binary resolution as [`UprootExecPort`], so a prepared
    /// environment ("Preparar entorno") is all a session needs.
    pub struct UprootPtyPort {
        exec: UprootExecPort,
        /// Guest directory sessions without an explicit cwd start in: the
        /// app's `projects/` folder (P1-T.6).
        projects: PathBuf,
        /// The rootfs, for the guest-DNS guarantee at spawn time (P1-T.7).
        rootfs: PathBuf,
        /// Physical store dir — bind source of the `/opt/arpia` logical
        /// bind (P1.3a); created on demand at spawn, like `projects`.
        store: PathBuf,
    }

    impl Default for UprootPtyPort {
        fn default() -> Self {
            let dir = work_dir();
            let dirs = WorkDirs::new(dir.clone());
            let projects = dirs.projects();
            let store = dirs.store();
            let rootfs = dirs.rootfs();
            let exec = UprootExecPort::new(dir, rootfs.clone())
                // Host and guest paths stay identical (the probe's rule), so
                // `--workdir` and binds mean the same thing on both sides.
                .with_bind(BindMount {
                    host: dirs.work_dir.clone(),
                    guest: None,
                })
                .with_bind(BindMount {
                    host: projects.clone(),
                    guest: None,
                })
                // Logical binds (P1.3a): `/workspace` and `/opt/arpia` on
                // top of the 1:1 ones — additive, existing sessions keep
                // resolving as before.
                .with_binds(logical_binds(&dirs));
            Self {
                exec,
                projects,
                rootfs,
                store,
            }
        }
    }

    impl PtyPort for UprootPtyPort {
        fn spawn(
            &self,
            request: &PtyRequest,
            on_output: Arc<dyn Fn(Vec<u8>) + Send + Sync>,
        ) -> CoreResult<Box<dyn PtySession>> {
            let bin = self.exec.ensure_binary()?;
            if !self.exec.is_ready() {
                return Err(CoreError::Io(
                    "el entorno aún no está preparado: pulsa «Preparar entorno» y reintenta".into(),
                ));
            }
            // Guest DNS (P1-T.7): the base rootfs ships a dangling
            // /etc/resolv.conf and uProot's fallback does not materialize in
            // PTY mode on device, so `apt update` cannot resolve. A regular
            // file in the rootfs is always visible — guarantee it here too,
            // not only in prepare, so an install predating the fix heals on
            // the next session.
            crate::infra::distro::ensure_guest_resolv_conf(&self.rootfs)?;
            // Sessions without an explicit cwd start in the projects folder
            // (P1-T.6): the `--workdir` shape proven on device in P1-U.4, and
            // a live diagnostic for the PTY-mode binds — uProot resolves
            // --workdir through the jail, so a session that opens inside
            // projects/ has its binds active; one that lands on `/` does not.
            if !self.projects.is_dir() {
                let _ = std::fs::create_dir_all(&self.projects);
            }
            // The store bind (P1.3a): uProot binds existing host paths, so
            // the bind source is guaranteed here too — an install predating
            // the store (or a failed store step in prepare) must not break
            // session spawning.
            if !self.store.is_dir() {
                let _ = std::fs::create_dir_all(&self.store);
            }
            let cwd = request.cwd.clone().unwrap_or_else(|| self.projects.clone());
            let argv = self
                .exec
                .argv(&bin, &request.program, &request.args, Some(&cwd));
            Session::spawn(&argv, request.cols, request.rows, on_output)
        }
    }

    /// One live guest session: master fd for input and size, child for kill,
    /// and a reader thread streaming master output into the caller's callback.
    struct Session {
        master: OwnedFd,
        child: Mutex<Child>,
        alive: Arc<AtomicBool>,
    }

    impl Session {
        fn spawn(
            argv: &[String],
            cols: u16,
            rows: u16,
            on_output: Arc<dyn Fn(Vec<u8>) + Send + Sync>,
        ) -> CoreResult<Box<dyn PtySession>> {
            let master = open_master(cols, rows)?;
            let slave_path = slave_name(master.as_raw_fd())?;
            let slave = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&slave_path)
                .map_err(|e| CoreError::Io(format!("cannot open {slave_path}: {e}")))?;

            let mut command = Command::new(&argv[0]);
            command.args(&argv[1..]);
            // Colors and 256-color escape support, like a real terminal.
            command.env("TERM", "xterm-256color");
            command.env("COLORTERM", "truecolor");
            command.stdin(Stdio::from(dup_fd(&slave)?));
            command.stdout(Stdio::from(dup_fd(&slave)?));
            command.stderr(Stdio::from(dup_fd(&slave)?));
            // A controlling terminal, like a terminal emulator gives it:
            // shells need it for job control and keyboard signals. std runs
            // this after duplicating the slave onto fd 0/1/2.
            unsafe {
                command.pre_exec(|| {
                    if libc::setsid() < 0 {
                        return Err(io::Error::last_os_error());
                    }
                    if libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            let child = command
                .spawn()
                .map_err(|e| CoreError::Io(format!("cannot spawn uProot: {e}")))?;

            let alive = Arc::new(AtomicBool::new(true));
            let thread_alive = Arc::clone(&alive);
            let read_fd = dup_raw(master.as_raw_fd())?;
            std::thread::Builder::new()
                .name("arpia-uproot-pty".into())
                .spawn(move || {
                    let mut buf = [0u8; 8192];
                    loop {
                        let n = unsafe { libc::read(read_fd, buf.as_mut_ptr().cast(), buf.len()) };
                        if n <= 0 {
                            break;
                        }
                        on_output(buf[..n as usize].to_vec());
                    }
                    thread_alive.store(false, Ordering::SeqCst);
                    unsafe { libc::close(read_fd) };
                })
                .map_err(|e| CoreError::Io(format!("reader thread: {e}")))?;

            Ok(Box::new(Self {
                master,
                child: Mutex::new(child),
                alive,
            }))
        }
    }

    impl PtySession for Session {
        fn write_input(&self, data: &[u8]) {
            let mut offset = 0;
            while offset < data.len() {
                let n = unsafe {
                    libc::write(
                        self.master.as_raw_fd(),
                        data[offset..].as_ptr().cast(),
                        data.len() - offset,
                    )
                };
                if n <= 0 {
                    break;
                }
                offset += n as usize;
            }
        }

        fn resize(&self, cols: u16, rows: u16) {
            set_winsize(self.master.as_raw_fd(), cols, rows);
        }

        fn is_alive(&self) -> bool {
            self.alive.load(Ordering::SeqCst)
        }

        fn kill(&self) {
            if let Ok(mut child) = self.child.lock() {
                let _ = child.kill();
            }
            self.alive.store(false, Ordering::SeqCst);
        }
    }

    /// Opens the master side of a Unix98 PTY pair: `posix_openpt` +
    /// `grantpt` + `unlockpt` (the pieces bionic does export) and the size
    /// set before the child starts.
    fn open_master(cols: u16, rows: u16) -> CoreResult<OwnedFd> {
        let fd = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY) };
        if fd < 0 {
            return Err(CoreError::Io(format!(
                "posix_openpt: {}",
                io::Error::last_os_error()
            )));
        }
        let master = unsafe { OwnedFd::from_raw_fd(fd) };
        if unsafe { libc::grantpt(master.as_raw_fd()) } != 0 {
            return Err(CoreError::Io(format!(
                "grantpt: {}",
                io::Error::last_os_error()
            )));
        }
        if unsafe { libc::unlockpt(master.as_raw_fd()) } != 0 {
            return Err(CoreError::Io(format!(
                "unlockpt: {}",
                io::Error::last_os_error()
            )));
        }
        set_winsize(master.as_raw_fd(), cols, rows);
        Ok(master)
    }

    /// The slave's device path for a master fd (`/dev/pts/N` via `TIOCGPTN`;
    /// the libc crate does not export it on android, where `Ioctl` is a
    /// bare `c_int`, so the number is the `_IOR('T', 0x30, c_uint)` value).
    const TIOCGPTN: libc::c_int = 0x8004_5430u32 as libc::c_int;

    fn slave_name(master_fd: libc::c_int) -> CoreResult<String> {
        let mut index: libc::c_uint = 0;
        if unsafe { libc::ioctl(master_fd, TIOCGPTN, &mut index) } != 0 {
            return Err(CoreError::Io(format!(
                "TIOCGPTN: {}",
                io::Error::last_os_error()
            )));
        }
        Ok(format!("/dev/pts/{index}"))
    }

    fn set_winsize(fd: libc::c_int, cols: u16, rows: u16) {
        let size = libc::winsize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        unsafe { libc::ioctl(fd, libc::TIOCSWINSZ, &size) };
    }

    /// A close-on-exec duplicate of `file`'s fd, for the child's stdio.
    fn dup_fd(file: &File) -> CoreResult<OwnedFd> {
        Ok(unsafe { OwnedFd::from_raw_fd(dup_raw(file.as_fd().as_raw_fd())?) })
    }

    fn dup_raw(fd: libc::c_int) -> CoreResult<libc::c_int> {
        let copy = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
        if copy < 0 {
            return Err(CoreError::Io(format!(
                "dup fd: {}",
                io::Error::last_os_error()
            )));
        }
        Ok(copy)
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
