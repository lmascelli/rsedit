//! The processes the agent starts for the editor, with `local::spawn` or on
//! a `Pty`: for each, a thread for each of its outputs, one that writes its
//! input and one that waits for it; the window of each channel; `Signal`,
//! `Resize`, `Stop`, and the end of them all when the editor goes.
//!
//! Design: `doc/architettura-editor.typ, <remoto-agente>`.
use super::ops;
use super::writer::{PIECE, Queues};
use crate::host::local::{self, Spec};
use crate::host::process::{self, Ended, GRACE, Process, Signal};
use crate::host::pty::Pty;
use crate::wire::{Failure, Frame, Kind, Reader, Writer};
use std::collections::{HashMap, VecDeque};
use std::io::{self, ErrorKind, Read, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The bytes a channel may carry before the other side grants more: at the
/// start, and at most, waiting to be read.
pub(super) const WINDOW: u64 = 256 * 1024;

/// How far apart the numbers of two processes are: the process P has the
/// channels P, its input, P + 1, its output, and P + 2, its errors.
const CHANNELS: u32 = 4;

/// The processes started, by number, for as long as one of their threads is
/// there.
#[derive(Default)]
pub(super) struct Processes {
    running: Mutex<HashMap<u32, Arc<Running>>>,
    next: AtomicU32,
}

/// A process started, and what its threads share.
struct Running {
    process: Process,
    /// The pty it runs on, told its size: none for one on pipes, and once it
    /// has ended.
    pty: Mutex<Option<Pty>>,
    /// The bytes come for its input and not yet written, and whether the
    /// input ends after them.
    input: Mutex<(VecDeque<Vec<u8>>, bool)>,
    /// The bytes its output and its errors may still send.
    windows: Mutex<[u64; 2]>,
    /// Signalled when bytes come for its input, the input ends, or a window
    /// grows.
    changed: Condvar,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Running {
    fn wait<'a, T>(&self, guard: MutexGuard<'a, T>) -> MutexGuard<'a, T> {
        self.changed
            .wait(guard)
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends the input: what is not yet written is dropped, and what comes
    /// later too.
    fn close_input(&self) {
        let mut input = lock(&self.input);
        input.0.clear();
        input.1 = true;
        self.changed.notify_all();
    }

    /// Whether the process has ended, waited for here or by its own thread.
    fn ended(&self) -> bool {
        match &self.process {
            Process::Local(process) => lock(process)
                .as_mut()
                .is_none_or(|child| !matches!(child.try_wait(), Ok(None))),
            #[cfg(windows)]
            Process::Job(job) => lock(job)
                .as_mut()
                .is_none_or(|job| !matches!(job.try_wait(), Ok(None))),
            // The agent's processes are all of its own machine.
            Process::Remote(_) => true,
        }
    }
}

impl Processes {
    /// Returns the process that has CHANNEL, and which of its channels it
    /// is: 0 its input, 1 its output, 2 its errors.
    fn find(&self, channel: u32) -> Option<(Arc<Running>, u32)> {
        let offset = channel % CHANNELS;
        let running = lock(&self.running).get(&(channel - offset)).cloned()?;
        Some((running, offset))
    }

    /// Starts the process SPEC describes, for the request NUMBER, and
    /// answers it: its number, a `u32`, or why it could not start. Its
    /// threads go after the answer, so that its output never comes before
    /// it.
    pub(super) fn spawn(&self, number: u32, spec: Spec, queues: &Arc<Queues>) {
        let (program, directory) = (spec.program.clone(), spec.directory.clone());
        let (mut child, merged) = match local::spawn(spec) {
            Ok(started) => started,
            Err(why) => return queues.send(cannot_run(number, &program, &directory, &why)),
        };
        let input = child
            .stdin
            .take()
            .map(|input| Box::new(input) as Box<dyn Write + Send>);
        let mut outputs: Vec<(u32, Box<dyn Read + Send>)> = Vec::new();
        if let Some(merged) = merged {
            outputs.push((1, Box::new(merged)));
        }
        if let Some(output) = child.stdout.take() {
            outputs.push((1, Box::new(output)));
        }
        if let Some(errors) = child.stderr.take() {
            outputs.push((2, Box::new(errors)));
        }
        self.started(
            number,
            Process::local(Some(child)),
            None,
            input,
            outputs,
            queues,
        );
    }

    /// Opens a pty of SIZE, its columns and rows, starts on it the process
    /// SPEC describes, for the request NUMBER, and answers it as `spawn`
    /// does. Its input is the pty's, and so are its output and its errors,
    /// on one channel.
    pub(super) fn spawn_pty(
        &self,
        number: u32,
        spec: Spec,
        size: (u16, u16),
        queues: &Arc<Queues>,
    ) {
        let opened = Pty::open(size.0, size.1).and_then(|mut pty| {
            let process = pty.spawn(&spec)?;
            match (pty.output(), pty.input()) {
                (Ok(output), Ok(input)) => Ok((pty, process, output, input)),
                (Err(why), _) | (_, Err(why)) => {
                    process::abandon(&process);
                    Err(why)
                }
            }
        });
        let (pty, process, output, input) = match opened {
            Ok(opened) => opened,
            Err(why) => {
                return queues.send(cannot_run(number, &spec.program, &spec.directory, &why));
            }
        };
        let outputs: Vec<(u32, Box<dyn Read + Send>)> = vec![(1, Box::new(output))];
        self.started(
            number,
            process,
            Some(pty),
            Some(Box::new(input)),
            outputs,
            queues,
        );
    }

    /// Answers the request NUMBER with the number of PROCESS, started on
    /// PTY if on one, and starts its threads: one that writes INPUT, one for
    /// each of OUTPUTS, by which of its channels it is, and one that waits
    /// for it.
    fn started(
        &self,
        number: u32,
        process: Process,
        pty: Option<Pty>,
        input: Option<Box<dyn Write + Send>>,
        outputs: Vec<(u32, Box<dyn Read + Send>)>,
        queues: &Arc<Queues>,
    ) {
        let id = self.next.fetch_add(CHANNELS, Ordering::Relaxed);
        let outputs = outputs
            .into_iter()
            .map(|(offset, output)| (id + offset, output))
            .collect();
        let running = Arc::new(Running {
            process,
            pty: Mutex::new(pty),
            input: Mutex::default(),
            windows: Mutex::new([WINDOW; 2]),
            changed: Condvar::new(),
        });
        {
            let mut table = lock(&self.running);
            table.retain(|_, running| Arc::strong_count(running) > 1);
            table.insert(id, Arc::clone(&running));
        }
        let mut w = Writer::new();
        w.u32(id);
        queues.send(ops::reply(number, w.into_bytes()));
        if let Err(why) = follow(&running, id, input, outputs, queues) {
            running.close_input();
            process::abandon(&running.process);
            queues.send(exit(id, Err(why)));
        }
    }

    /// Hands BYTES, come on CHANNEL, to the thread that writes the input of
    /// its process. Nothing for a channel that is not an input still open.
    pub(super) fn data(&self, channel: u32, bytes: Vec<u8>) {
        if let Some((running, 0)) = self.find(channel) {
            let mut input = lock(&running.input);
            if !input.1 {
                input.0.push_back(bytes);
                running.changed.notify_all();
            }
        }
    }

    /// Ends the input CHANNEL after what has come for it.
    pub(super) fn eof(&self, channel: u32) {
        if let Some((running, 0)) = self.find(channel) {
            lock(&running.input).1 = true;
            running.changed.notify_all();
        }
    }

    /// Grows the window of the output CHANNEL by the `u64` in BODY.
    pub(super) fn window(&self, channel: u32, body: &[u8]) {
        let mut r = Reader::new(body);
        let Ok(more) = r.u64() else {
            return;
        };
        if let Some((running, offset @ 1..=2)) = self.find(channel) {
            let window = &mut lock(&running.windows)[offset as usize - 1];
            *window = window.saturating_add(more);
            running.changed.notify_all();
        }
    }

    /// Sends the signal CODE to the group of the process NUMBER, and returns
    /// whether it was there to send it to, a `bool`. The codes: 0 `INT`, 1
    /// `QUIT`, 2 `HUP`, 3 `TERM`, 4 `KILL`.
    pub(super) fn signal(&self, number: u32, code: u8) -> Result<Vec<u8>, Failure> {
        let signal = match code {
            0 => Signal::Interrupt,
            1 => Signal::Quit,
            2 => Signal::Hangup,
            3 => Signal::Terminate,
            4 => Signal::Kill,
            _ => {
                return Err(Failure {
                    kind: ErrorKind::InvalidInput,
                    code: None,
                    message: format!("no signal {code}"),
                });
            }
        };
        let sent = match self.find(number) {
            Some((running, 0)) => process::signal(&running.process, signal),
            _ => false,
        };
        let mut w = Writer::new();
        w.bool(sent);
        Ok(w.into_bytes())
    }

    /// Makes the pty of the process NUMBER COLUMNS by ROWS, and returns
    /// whether it had one to resize, a `bool`: not one on pipes, nor one
    /// that has ended.
    pub(super) fn resize(&self, number: u32, columns: u16, rows: u16) -> Vec<u8> {
        let resized = match self.find(number) {
            Some((running, 0)) => lock(&running.pty)
                .as_ref()
                .is_some_and(|pty| pty.resize(columns, rows).is_ok()),
            _ => false,
        };
        let mut w = Writer::new();
        w.bool(resized);
        w.into_bytes()
    }

    /// Asks the process NUMBER to stop, as `stop_process` does: `TERM` and
    /// `CONT` to its group, and `KILL` after `GRACE`, counted here.
    pub(super) fn stop(&self, number: u32) {
        if let Some((running, 0)) = self.find(number) {
            process::stop_process(&running.process);
        }
    }

    /// Ends every process started: `TERM` to each group, and `KILL` to what
    /// is left of them after `GRACE`, or as soon as they have all ended.
    pub(super) fn end(&self) {
        let running: Vec<Arc<Running>> = lock(&self.running).drain().map(|(_, r)| r).collect();
        for running in &running {
            process::signal(&running.process, Signal::Terminate);
        }
        let deadline = Instant::now() + GRACE;
        let mut pause = Duration::from_millis(1);
        while Instant::now() < deadline && !running.iter().all(|running| running.ended()) {
            std::thread::sleep(pause);
            pause = (pause * 2).min(Duration::from_millis(50));
        }
        for running in &running {
            process::kill(&running.process);
        }
    }
}

/// Starts the threads of the process NUMBER: one that writes INPUT, one for
/// each of OUTPUTS, by channel, and one that waits for it.
fn follow(
    running: &Arc<Running>,
    number: u32,
    input: Option<Box<dyn Write + Send>>,
    outputs: Vec<(u32, Box<dyn Read + Send>)>,
    queues: &Arc<Queues>,
) -> io::Result<()> {
    let thread = |name: String, job: Box<dyn FnOnce() + Send>| {
        std::thread::Builder::new().name(name).spawn(job)
    };
    if let Some(input) = input {
        let (running, queues) = (Arc::clone(running), Arc::clone(queues));
        thread(
            format!("agent-process-{number}-input"),
            Box::new(move || write_input(&running, &queues, number, input)),
        )?;
    }
    let mut readers = Vec::new();
    for (channel, output) in outputs {
        let (running, queues) = (Arc::clone(running), Arc::clone(queues));
        readers.push(thread(
            format!("agent-channel-{channel}"),
            Box::new(move || read_output(&running, &queues, channel, output)),
        )?);
    }
    let (waiting, queues) = (Arc::clone(running), Arc::clone(queues));
    thread(
        format!("agent-process-{number}-wait"),
        Box::new(move || {
            for reader in readers {
                let _ = reader.join();
            }
            let status = process::reap(&waiting.process);
            lock(&waiting.pty).take();
            waiting.close_input();
            queues.send(exit(number, status));
        }),
    )?;
    Ok(())
}

/// Writes to INPUT what comes for the input of the process NUMBER, granting
/// as much again on its channel once written, until the input ends or a
/// write fails.
fn write_input(running: &Running, queues: &Queues, number: u32, mut input: impl Write) {
    loop {
        let (pieces, ended) = {
            let mut state = lock(&running.input);
            while state.0.is_empty() && !state.1 {
                state = running.wait(state);
            }
            (std::mem::take(&mut state.0), state.1)
        };
        let mut written = 0;
        for piece in pieces {
            if input.write_all(&piece).is_err() {
                running.close_input();
                return;
            }
            written += piece.len() as u64;
        }
        if written > 0 {
            let mut w = Writer::new();
            w.u64(written);
            queues.send(Frame {
                kind: Kind::Window,
                number,
                body: w.into_bytes(),
            });
        }
        if ended {
            return;
        }
    }
}

/// Sends what OUTPUT gives on CHANNEL, in `Data` of at most a piece, never
/// reading more than its window lets go, and then its `Eof`.
fn read_output(running: &Running, queues: &Queues, channel: u32, mut output: impl Read) {
    let at = (channel % CHANNELS) as usize - 1;
    let mut buffer = vec![0; PIECE];
    loop {
        let room = {
            let mut windows = lock(&running.windows);
            while windows[at] == 0 {
                windows = running.wait(windows);
            }
            windows[at].min(PIECE as u64) as usize
        };
        let read = match process::read_some(&mut output, &mut buffer[..room]) {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        lock(&running.windows)[at] -= read as u64;
        queues.send(Frame {
            kind: Kind::Data,
            number: channel,
            body: buffer[..read].to_vec(),
        });
    }
    queues.send(Frame {
        kind: Kind::Eof,
        number: channel,
        body: Vec::new(),
    });
}

/// Returns the `Fail` of the request NUMBER, whose PROGRAM could not be
/// started in DIRECTORY, as WHY says.
fn cannot_run(number: u32, program: &str, directory: &str, why: &io::Error) -> Frame<Kind> {
    let mut failure = Failure::from(why);
    failure.message = process::cannot_run(program, directory, why);
    ops::failed(number, &failure)
}

/// Returns the `Exit` of the process NUMBER, which ended with STATUS: a
/// `u8`, 0 and the code it exited with, an `i32`; 1 and the signal that
/// ended it, an `i32`; 2 and why it could not be followed, a text.
fn exit(number: u32, status: io::Result<Ended>) -> Frame<Kind> {
    let mut w = Writer::new();
    match status {
        Ok(Ended::Exited(code)) => w.u8(0).i32(code),
        Ok(Ended::Killed(signal)) => w.u8(1).i32(signal),
        // A process of this machine has no connection to lose.
        Ok(Ended::Lost) => w.u8(2).text("connection lost"),
        Err(why) => w.u8(2).text(&why.to_string()),
    };
    Frame {
        kind: Kind::Exit,
        number,
        body: w.into_bytes(),
    }
}
