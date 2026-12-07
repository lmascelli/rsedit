//! The pty of Unix: a pair the system opens, whose second side becomes the
//! controlling terminal of a program in a session of its own.
//!
//! Design: `doc/architettura-editor.typ, <term-pty>`.
use crate::host::local::Spec;
use crate::host::process::Process;
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// The editor's side of a pty, and the program's until a program has it.
pub(super) struct Pty {
    editor: File,
    program: Option<File>,
}

/// Returns the error of a call that answered -1, and the answer otherwise.
fn check(answer: libc::c_int) -> std::io::Result<libc::c_int> {
    if answer == -1 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(answer)
    }
}

/// Returns the size of COLUMNS by ROWS cells.
fn size(columns: u16, rows: u16) -> libc::winsize {
    libc::winsize {
        ws_row: rows,
        ws_col: columns,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

impl Pty {
    pub(super) fn open(columns: u16, rows: u16) -> std::io::Result<Pty> {
        // `O_CLOEXEC` where `posix_openpt` takes it, so that no process
        // started meanwhile keeps the editor's side; elsewhere just after.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let flags = libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC;
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let flags = libc::O_RDWR | libc::O_NOCTTY;
        // SAFETY: the descriptor is new, and the file the only owner of it.
        let editor = unsafe { File::from_raw_fd(check(libc::posix_openpt(flags))?) };
        let fd = editor.as_raw_fd();
        // SAFETY: FD is open, and the calls touch nothing else.
        unsafe {
            check(libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC))?;
            check(libc::grantpt(fd))?;
            check(libc::unlockpt(fd))?;
        }
        let name = program_side(fd)?;
        let program = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOCTTY)
            .open(name)?;
        let pty = Pty {
            editor,
            program: Some(program),
        };
        #[cfg(any(target_os = "linux", target_os = "android"))]
        pty.erase_characters()?;
        pty.resize(columns, rows)?;
        Ok(pty)
    }

    /// Has the line discipline take the input as UTF-8, `IUTF8`: erasing
    /// takes away a character rather than a byte of one.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn erase_characters(&self) -> std::io::Result<()> {
        let fd = self.editor.as_raw_fd();
        // SAFETY: `termios` is plain data, filled by `tcgetattr`.
        unsafe {
            let mut modes: libc::termios = std::mem::zeroed();
            check(libc::tcgetattr(fd, &mut modes))?;
            modes.c_iflag |= libc::IUTF8;
            check(libc::tcsetattr(fd, libc::TCSANOW, &modes))?;
        }
        Ok(())
    }

    pub(super) fn spawn(&mut self, spec: &Spec) -> std::io::Result<Process> {
        let program = self.program.take().ok_or_else(super::taken)?;
        let mut command = Command::new(&spec.program);
        command
            .args(&spec.arguments)
            .current_dir(&spec.directory)
            .stdin(Stdio::from(program.try_clone()?))
            .stdout(Stdio::from(program.try_clone()?))
            .stderr(Stdio::from(program));
        for (name, value) in &spec.variables {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        // SAFETY: the closure runs in the child between fork and exec, where
        // only async-signal-safe calls are allowed: `setsid` and `ioctl` are,
        // and it touches no memory but the error it may return. A session
        // leader with no terminal takes the first it is given: standard
        // input, the pty.
        unsafe {
            command.pre_exec(|| {
                check(libc::setsid())?;
                check(libc::ioctl(0, libc::TIOCSCTTY as _, 0))?;
                Ok(())
            });
        }
        let child = command.spawn()?;
        // The program's side goes with the command: until the editor has
        // closed every copy of it, the end of the program is not the end of
        // the output.
        drop(command);
        Ok(Process::local(Some(child)))
    }

    pub(super) fn output(&self) -> std::io::Result<File> {
        self.editor.try_clone()
    }

    pub(super) fn input(&self) -> std::io::Result<File> {
        self.editor.try_clone()
    }

    pub(super) fn resize(&self, columns: u16, rows: u16) -> std::io::Result<()> {
        let size = size(columns, rows);
        // SAFETY: the editor's side is open, and SIZE lives through the call.
        check(unsafe { libc::ioctl(self.editor.as_raw_fd(), libc::TIOCSWINSZ as _, &size) })?;
        Ok(())
    }
}

/// Returns the name of the program's side of the pty whose editor's side is
/// FD. `ptsname` answers in memory of its own, which the next call
/// overwrites: the calls of this process take turns.
fn program_side(fd: libc::c_int) -> std::io::Result<std::ffi::OsString> {
    use std::os::unix::ffi::OsStrExt;
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // SAFETY: under the turn, the answer is not overwritten before it is
    // copied.
    unsafe {
        let name = libc::ptsname(fd);
        if name.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let name = std::ffi::CStr::from_ptr(name);
        Ok(std::ffi::OsStr::from_bytes(name.to_bytes()).to_os_string())
    }
}

/// Whether WHY is the end of the program's side: `EIO`, once no process has
/// it open.
pub(super) fn is_hangup(why: &std::io::Error) -> bool {
    why.raw_os_error() == Some(libc::EIO)
}
