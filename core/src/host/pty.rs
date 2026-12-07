//! A pseudo-terminal of this machine, `Pty`: opened at a size, a `Spec`
//! started on it, its output read and its input written, resized. The
//! program on it is a `Process`, stopped and waited for as any other. Two
//! engines give it: `unix.rs`, with a pty of the system, and `windows.rs`,
//! with ConPTY.
//!
//! Design: `doc/architettura-editor.typ, <term-pty>`.
use super::local::Spec;
use super::process::Process;
use std::fs::File;
use std::io::{Read, Write};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as engine;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as engine;
#[cfg(windows)]
pub(crate) use windows::Job;

/// A pseudo-terminal, from the editor's side: what a program started on it
/// takes for a terminal. Closing it hangs up on the program.
pub(crate) struct Pty(engine::Pty);

impl Pty {
    /// Opens a pty of COLUMNS by ROWS cells, with nothing on it yet.
    pub(crate) fn open(columns: u16, rows: u16) -> std::io::Result<Pty> {
        engine::Pty::open(columns, rows).map(Pty)
    }

    /// Starts on it the process SPEC describes, in a session of its own with
    /// the pty for its terminal, and returns it. Its input, output and errors
    /// are the pty: the `input`, `merged` and `leads` of SPEC are not read.
    /// One program to a pty: a second is refused.
    pub(crate) fn spawn(&mut self, spec: &Spec) -> std::io::Result<Process> {
        self.0.spawn(spec)
    }

    /// Returns its output, which ends once the program has gone and its
    /// terminal with it.
    pub(crate) fn output(&self) -> std::io::Result<Output> {
        self.0.output().map(Output)
    }

    /// Returns its input: what is written is what the program reads as
    /// typed, `^C` included.
    pub(crate) fn input(&self) -> std::io::Result<Input> {
        self.0.input().map(Input)
    }

    /// Makes it COLUMNS by ROWS cells: the program is told, as by a window
    /// resized.
    pub(crate) fn resize(&self, columns: u16, rows: u16) -> std::io::Result<()> {
        self.0.resize(columns, rows)
    }
}

/// What the program on a pty writes, as the editor reads it. The end of the
/// terminal reads as the end of the output, which on Unix the system says
/// with an error.
pub(crate) struct Output(File);

impl Read for Output {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        match self.0.read(into) {
            Err(why) if engine::is_hangup(&why) => Ok(0),
            read => read,
        }
    }
}

/// What the program on a pty reads, as the editor writes it.
pub(crate) struct Input(File);

impl Write for Input {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// The error for a second program on one pty.
fn taken() -> std::io::Error {
    std::io::Error::other("the pty already has a program")
}
