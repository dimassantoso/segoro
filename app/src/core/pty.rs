use std::ffi::CString;
use std::io;
use std::os::raw::{c_char, c_int, c_ulong, c_ushort, c_void};
use std::os::unix::io::RawFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;

use crate::core::profiles::{DEFAULT_TERMINAL_TYPE, MAX_COLS, MAX_ROWS, MIN_COLS, MIN_ROWS};

// Zero-dependency POSIX / macOS PTY bindings (eliminates `libc` crate).
#[repr(C)]
struct WinSize {
    ws_row: c_ushort,
    ws_col: c_ushort,
    ws_xpixel: c_ushort,
    ws_ypixel: c_ushort,
}

const STDIN_FILENO: c_int = 0;
const STDOUT_FILENO: c_int = 1;
const STDERR_FILENO: c_int = 2;
const SIGHUP: c_int = 1;
const WNOHANG: c_int = 1;

#[cfg(target_os = "macos")]
const TIOCSCTTY: c_ulong = 0x2000_7461;
#[cfg(target_os = "macos")]
const TIOCSWINSZ: c_ulong = 0x8008_7467;

#[cfg(not(target_os = "macos"))]
const TIOCSCTTY: c_ulong = 0x540E;
#[cfg(not(target_os = "macos"))]
const TIOCSWINSZ: c_ulong = 0x5414;

extern "C" {
    fn openpty(
        amaster: *mut c_int,
        aslave: *mut c_int,
        name: *mut c_char,
        termp: *const c_void,
        winp: *const WinSize,
    ) -> c_int;
    fn fork() -> c_int;
    fn setsid() -> c_int;
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn dup2(oldfd: c_int, newfd: c_int) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn chdir(path: *const c_char) -> c_int;
    fn setenv(name: *const c_char, value: *const c_char, overwrite: c_int) -> c_int;
    fn getenv(name: *const c_char) -> *const c_char;
    fn execvp(file: *const c_char, argv: *const *const c_char) -> c_int;
    fn _exit(status: c_int) -> !;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn kill(pid: c_int, sig: c_int) -> c_int;
    fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
}

/// Native Unix PTY process backed by `openpty` + `fork` + `execvp` with zero external crates.
/// Never passes arguments through `sh -c`, eliminating shell-injection vectors.
pub struct PtySession {
    master_fd: RawFd,
    child_pid: c_int,
    rx: Receiver<Vec<u8>>,
    alive: Arc<AtomicBool>,
}

impl PtySession {
    /// Spawn the user's interactive login shell (`$SHELL`, defaulting to `/bin/zsh` or `/bin/sh`).
    pub fn spawn_shell(cols: usize, rows: usize, working_dir: Option<&str>) -> io::Result<Self> {
        let shell = std::env::var("SHELL")
            .ok()
            .filter(|s| !s.is_empty() && !s.contains('\0'))
            .unwrap_or_else(|| {
                if std::path::Path::new("/bin/zsh").exists() {
                    "/bin/zsh".to_string()
                } else {
                    "/bin/sh".to_string()
                }
            });
        Self::spawn_program(
            &shell,
            &[shell.clone(), "-l".to_string()],
            cols,
            rows,
            working_dir,
        )
    }

    /// Spawn an explicit executable + argv directly inside a fresh PTY.
    pub fn spawn_program(
        program: &str,
        argv: &[String],
        cols: usize,
        rows: usize,
        working_dir: Option<&str>,
    ) -> io::Result<Self> {
        if program.is_empty() || program.contains('\0') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid executable name",
            ));
        }

        let cols_u16 = cols.clamp(MIN_COLS, MAX_COLS) as u16;
        let rows_u16 = rows.clamp(MIN_ROWS, MAX_ROWS) as u16;

        let mut master_fd: RawFd = -1;
        let mut slave_fd: RawFd = -1;
        let ws = WinSize {
            ws_row: rows_u16,
            ws_col: cols_u16,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };

        let rc = unsafe {
            openpty(
                &mut master_fd,
                &mut slave_fd,
                std::ptr::null_mut(),
                std::ptr::null(),
                &ws,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }

        let c_prog = CString::new(program)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in program"))?;
        let mut c_args: Vec<CString> = Vec::with_capacity(argv.len().max(1));
        if argv.is_empty() {
            c_args.push(c_prog.clone());
        } else {
            for a in argv {
                c_args.push(
                    CString::new(a.as_str())
                        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in arg"))?,
                );
            }
        }
        let c_dir = working_dir
            .filter(|d| !d.is_empty() && !d.contains('\0'))
            .and_then(|d| CString::new(d).ok());

        let pid = unsafe { fork() };
        if pid < 0 {
            unsafe {
                close(master_fd);
                close(slave_fd);
            }
            return Err(io::Error::last_os_error());
        }

        if pid == 0 {
            // Child process: attach to slave PTY and exec directly.
            unsafe {
                close(master_fd);
                setsid();
                ioctl(slave_fd, TIOCSCTTY, 0 as c_int);

                dup2(slave_fd, STDIN_FILENO);
                dup2(slave_fd, STDOUT_FILENO);
                dup2(slave_fd, STDERR_FILENO);
                if slave_fd > 2 {
                    close(slave_fd);
                }

                if let Some(ref dir) = c_dir {
                    chdir(dir.as_ptr());
                }

                let term_k = CString::new("TERM").unwrap();
                let term_v = CString::new(DEFAULT_TERMINAL_TYPE).unwrap();
                setenv(term_k.as_ptr(), term_v.as_ptr(), 1);

                let color_k = CString::new("COLORTERM").unwrap();
                let color_v = CString::new("truecolor").unwrap();
                setenv(color_k.as_ptr(), color_v.as_ptr(), 1);

                let lang_k = CString::new("LANG").unwrap();
                if getenv(lang_k.as_ptr()).is_null() {
                    let lang_v = CString::new("en_US.UTF-8").unwrap();
                    setenv(lang_k.as_ptr(), lang_v.as_ptr(), 1);
                }

                let mut ptrs: Vec<*const c_char> = c_args.iter().map(|s| s.as_ptr()).collect();
                ptrs.push(std::ptr::null());
                execvp(c_prog.as_ptr(), ptrs.as_ptr());
                _exit(127);
            }
        }

        // Parent process: close slave fd and spawn non-blocking reader thread.
        unsafe {
            close(slave_fd);
        }

        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let alive = Arc::new(AtomicBool::new(true));
        let alive_reader = Arc::clone(&alive);

        let reader_fd = master_fd;
        thread::spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                let n = unsafe { read(reader_fd, buf.as_mut_ptr() as *mut c_void, buf.len()) };
                if n > 0 {
                    if tx.send(buf[..n as usize].to_vec()).is_err() {
                        break;
                    }
                } else if n == 0 {
                    break;
                } else {
                    let err = io::Error::last_os_error();
                    if err.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    break;
                }
            }
            alive_reader.store(false, Ordering::SeqCst);
        });

        Ok(Self {
            master_fd,
            child_pid: pid,
            rx,
            alive,
        })
    }

    pub fn write_bytes(&self, data: &[u8]) -> io::Result<()> {
        if !self.is_alive() {
            return Ok(());
        }
        let mut offset = 0;
        while offset < data.len() {
            let n = unsafe {
                write(
                    self.master_fd,
                    data[offset..].as_ptr() as *const c_void,
                    data.len() - offset,
                )
            };
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err);
            }
            offset += n as usize;
        }
        Ok(())
    }

    /// Drain pending output chunks without blocking the UI frame.
    pub fn drain_output(&self) -> Vec<u8> {
        let mut combined = Vec::new();
        const MAX_FRAME_BYTES: usize = 64 * 1024;
        while combined.len() < MAX_FRAME_BYTES {
            match self.rx.try_recv() {
                Ok(chunk) => combined.extend_from_slice(&chunk),
                Err(_) => break,
            }
        }
        combined
    }

    pub fn resize(&self, cols: usize, rows: usize) {
        let ws = WinSize {
            ws_row: rows.clamp(MIN_ROWS, MAX_ROWS) as u16,
            ws_col: cols.clamp(MIN_COLS, MAX_COLS) as u16,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        unsafe {
            ioctl(self.master_fd, TIOCSWINSZ, &ws as *const WinSize);
        }
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        unsafe {
            kill(self.child_pid, SIGHUP);
            close(self.master_fd);
            let mut status: c_int = 0;
            waitpid(self.child_pid, &mut status, WNOHANG);
        }
    }
}
