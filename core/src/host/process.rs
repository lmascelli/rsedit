//! What every process started shares, whoever reads it: on this machine, a
//! group or a session of its own, stopping it -- `TERM`, then `KILL` after a
//! grace -- or sending its group one signal, waiting for it without keeping a
//! stop out; on another, the same asked of its agent, `Stop` and `Signal`,
//! and its `Exit` waited for; reading its output a piece at a time.
//! `local::spawn` starts it here, [`spawn_remote`] there; the shell commands
//! and the dialogues of `primitives/` use the rest.
//!
//! Design: `doc/architettura-editor.typ, <processi-figli>`.
use super::local::{Leads, Spec};
#[cfg(windows)]
use super::pty::Job;
use super::remote::channel::{ChannelReader, ChannelWriter};
use super::remote::connection::{Connection, RemoteError};
use crate::wire::{Frame, Kind, Op, Reader, WireError, Writer};
use std::io::{ErrorKind, Read};
use std::process::{Child, Command, ExitStatus};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// How long a process asked to stop is given to go before it is killed.
///
/// Long enough for a build to tidy up after `TERM` -- `git` removes its lock
/// files, `make` its half-written targets -- and short enough that a process
/// that ignores it is gone before anybody wonders why it has not stopped.
/// Elsewhere than on Unix there is no `TERM` to give it after, and a process
/// asked to stop is killed at once.
pub(crate) const GRACE: Duration = Duration::from_secs(2);

/// The most output taken in one read. What is already waiting in the pipe is
/// taken together, up to this, so that a process that prints fast is read in
/// a few pieces rather than one per line.
pub(crate) const BATCH: usize = 64 * 1024;

/// A process started -- a shell command, a dialogue -- for as long as it has
/// not been waited for: shared between the threads reading it, whoever asks
/// it to stop, and the editor, which kills what is left of it at the end.
#[derive(Clone)]
pub(crate) enum Process {
    /// On this machine. Waited for under the same lock that a signal is sent
    /// under: once a process has been waited for, its number is free to be
    /// given to another, and a signal sent to that number then would reach a
    /// stranger.
    Local(Arc<Mutex<Option<Child>>>),
    /// On this machine, on a pty of Windows, where it is not a `Child`: see
    /// [`Job`]. Under its lock as `Local` is.
    #[cfg(windows)]
    Job(Arc<Mutex<Option<Job>>>),
    /// On another, by its agent: stopping it is a `Stop`, a signal a
    /// `Signal`, and waiting for it waiting for its `Exit`.
    Remote(Arc<Remote>),
}

/// A [`Process`] of this machine, by weak reference: what is remembered of
/// one without keeping it.
pub(crate) enum WeakProcess {
    Local(Weak<Mutex<Option<Child>>>),
    #[cfg(windows)]
    Job(Weak<Mutex<Option<Job>>>),
}

impl WeakProcess {
    /// Returns the process, while somebody still has it.
    pub(crate) fn upgrade(&self) -> Option<Process> {
        match self {
            WeakProcess::Local(local) => local.upgrade().map(Process::Local),
            #[cfg(windows)]
            WeakProcess::Job(job) => job.upgrade().map(Process::Job),
        }
    }
}

impl Process {
    /// Returns CHILD, a process of this machine, or none yet: the one a
    /// connection's opening starts later.
    pub(crate) fn local(child: Option<Child>) -> Process {
        Process::Local(Arc::new(Mutex::new(child)))
    }

    /// Whether it is on another machine whose connection has ended: nothing
    /// more comes of it, and how it ended will not be known.
    pub(crate) fn lost(&self) -> bool {
        match self {
            Process::Local(_) => false,
            #[cfg(windows)]
            Process::Job(_) => false,
            Process::Remote(remote) => remote
                .connection
                .upgrade()
                .is_none_or(|connection| connection.state().is_over()),
        }
    }

    /// Returns it by weak reference: none for one on another machine.
    pub(crate) fn downgrade(&self) -> Option<WeakProcess> {
        match self {
            Process::Local(local) => Some(WeakProcess::Local(Arc::downgrade(local))),
            #[cfg(windows)]
            Process::Job(job) => Some(WeakProcess::Job(Arc::downgrade(job))),
            Process::Remote(_) => None,
        }
    }
}

/// A process started on another machine: its number there, and the `Exit`
/// it ends with, until it has been waited for. The connection is not kept
/// alive by it.
pub(crate) struct Remote {
    connection: Weak<Connection>,
    number: u32,
    exit: Mutex<Option<Receiver<Frame<Kind>>>>,
}

impl Remote {
    /// Sends OP for the process, its number and then what MORE writes,
    /// without waiting for the answer, and returns whether it went: not once
    /// the process has been waited for, nor once its connection has ended.
    fn ask(&self, op: Op, more: impl FnOnce(&mut Writer)) -> bool {
        let exit = lock(&self.exit);
        let Some(connection) = self.connection.upgrade().filter(|_| exit.is_some()) else {
            return false;
        };
        let sent = connection.request(op, |w| {
            w.u32(self.number);
            more(w);
        });
        sent.map(|pending| pending.forget()).is_ok()
    }

    /// Stops waiting for its `Exit`: it has been waited for.
    fn forget(&self) {
        lock(&self.exit).take();
        if let Some(connection) = self.connection.upgrade() {
            connection.unlisten(Kind::Exit, self.number);
        }
    }
}

/// The channels of a process started on another machine.
pub(crate) struct Channels {
    pub(crate) input: ChannelWriter,
    /// Its output, and its errors too when they were merged.
    pub(crate) output: ChannelReader,
    /// Its errors, when they have a channel of their own.
    pub(crate) errors: Option<ChannelReader>,
}

/// Starts on CONNECTION's machine, by its agent, the process SPEC describes,
/// its input always a channel, in its directory there, with the login
/// environment over there and SPEC's variables over it; waits for the answer
/// at most the connection's timeout. Returns it with its channels, or what to
/// say when it could not be started.
pub(crate) fn spawn_remote(
    connection: &Arc<Connection>,
    spec: &Spec,
) -> Result<(Process, Channels), String> {
    start_remote(connection, spec, Op::Spawn, spec.merged, |w| {
        w.bool(spec.merged).bool(spec.leads == Leads::Session);
    })
}

/// Starts on CONNECTION's machine, by its agent, the process SPEC describes
/// as [`spawn_remote`] does, but on a pty of COLUMNS by ROWS that the agent
/// opens there: its output and its errors are one channel, and it has a
/// session of its own whatever SPEC says.
pub(crate) fn spawn_remote_pty(
    connection: &Arc<Connection>,
    spec: &Spec,
    columns: u16,
    rows: u16,
) -> Result<(Process, Channels), String> {
    start_remote(connection, spec, Op::Pty, true, |w| {
        w.u16(columns).u16(rows);
    })
}

/// Asks CONNECTION's agent for OP, with the program, the arguments, the
/// directory and the variables of SPEC and then what MORE writes, and
/// returns the process it started, with its channels: the errors on the
/// output's when MERGED.
fn start_remote(
    connection: &Arc<Connection>,
    spec: &Spec,
    op: Op,
    merged: bool,
    more: impl FnOnce(&mut Writer),
) -> Result<(Process, Channels), String> {
    let answer = connection.call(
        op,
        |w| {
            w.text(&spec.program).count(spec.arguments.len());
            for argument in &spec.arguments {
                w.text(argument);
            }
            w.text(&spec.directory).count(spec.variables.len());
            for (name, value) in &spec.variables {
                w.text(name).bool(value.is_some());
                if let Some(value) = value {
                    w.text(value);
                }
            }
            more(w);
        },
        connection.timeout(),
    );
    let number = answer
        .map_err(|why| match why {
            RemoteError::Failed(failure) => failure.message,
            why => format!("Cannot run {}: {why}", spec.program),
        })
        .and_then(|answer| {
            let mut r = Reader::new(&answer.reply);
            let number = r.u32().map_err(|why| why.to_string())?;
            r.finish().map_err(|why| why.to_string())?;
            Ok(number)
        })?;
    // The channels before anything else: what has come on them is there.
    let channels = Channels {
        input: connection.writer(number),
        output: connection.reader(number + 1),
        errors: (!merged).then(|| connection.reader(number + 2)),
    };
    let remote = Remote {
        connection: Arc::downgrade(connection),
        number,
        exit: Mutex::new(Some(connection.listen(Kind::Exit, number))),
    };
    Ok((Process::Remote(Arc::new(remote)), channels))
}

/// How a process ended, as [`reap`] found it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// By itself, with this code.
    Exited(i32),
    /// By the signal of this number: 0 where the system has none to say.
    Killed(i32),
    /// The connection to its machine ended first.
    Lost,
}

impl From<ExitStatus> for Ended {
    fn from(status: ExitStatus) -> Ended {
        match status.code() {
            Some(code) => Ended::Exited(code),
            #[cfg(unix)]
            None => {
                Ended::Killed(std::os::unix::process::ExitStatusExt::signal(&status).unwrap_or(0))
            }
            #[cfg(not(unix))]
            None => Ended::Killed(0),
        }
    }
}

/// Returns what the body of an `Exit` says: a `u8`, 0 and the code, an
/// `i32`; 1 and the signal, an `i32`; 2 and why the agent could not follow
/// the process, a text.
fn exit_of(body: &[u8]) -> Result<std::io::Result<Ended>, WireError> {
    let mut r = Reader::new(body);
    let ended = match r.u8()? {
        0 => Ok(Ended::Exited(r.i32()?)),
        1 => Ok(Ended::Killed(r.i32()?)),
        2 => Err(std::io::Error::other(r.text()?)),
        _ => {
            return Err(WireError::Invalid(
                "an exit of a code, a signal or a failure",
            ));
        }
    };
    r.finish()?;
    Ok(ended)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    // A poisoned lock still guards a process that has to be stopped.
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Has COMMAND start in a process group of its own, which it leads: what
/// [`stop_process`] reaches, with all it starts. Unix only: elsewhere a
/// process is stopped alone.
pub(crate) fn in_own_group(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(not(unix))]
    let _ = command;
}

/// Has COMMAND start in a session of its own, which it leads, and so in a
/// group of its own as `in_own_group` does, with no controlling terminal: a
/// program that opens `/dev/tty` -- an interactive shell taking the terminal
/// for its jobs, a password asked for -- is told there is none, rather than
/// stopped for touching the terminal the editor draws on, or let take it.
/// Unix only: elsewhere a process is stopped alone, and has no session.
pub fn in_own_session(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe extern "C" {
            fn setsid() -> i32;
        }
        // SAFETY: the closure runs in the child between fork and exec, where
        // only async-signal-safe calls are allowed: `setsid` is one, and the
        // closure touches no memory but the error it may return. The child of
        // a fork is never a group leader, so `setsid` cannot fail for that.
        unsafe {
            command.pre_exec(|| {
                if setsid() == -1 {
                    Err(std::io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
    }
    #[cfg(not(unix))]
    let _ = command;
}

/// Sends each of SIGNALS, in order, to every process in the group GROUP.
///
/// Through the shell's own `kill`, because the standard library can signal a
/// process but not a group. In the form POSIX gives, `-s` and then `--` before
/// the negative number: `dash`, the `/bin/sh` of Debian, takes
/// `kill -TERM -- -123` for a number it cannot read, and signals nothing.
#[cfg(unix)]
fn signal_group(group: u32, signals: &[&str]) {
    use std::process::Stdio;
    let script: Vec<String> = signals
        .iter()
        .map(|signal| format!("kill -s {signal} -- -{group}"))
        .collect();
    let _ = Command::new("/bin/sh")
        .arg("-c")
        .arg(script.join("; "))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Asks PROCESS to stop: `TERM` to its whole group at once, and `KILL` after
/// [`GRACE`] to whatever of it is still there. `CONT` after the `TERM`, for
/// whatever of it the system had stopped: until it is continued, a stopped
/// process does not hear the `TERM`. Elsewhere than on Unix, it is killed.
/// On another machine, its agent is sent a `Stop`, and does the same there.
///
/// What [`Stop::on_cancel`](crate::work::Stop::on_cancel) runs, on the thread
/// that asked: so it waits for nothing. The `KILL` comes from a thread of its
/// own, which finds nothing to do when the process went on the `TERM`. An
/// editor that exits sooner than that takes the thread with it, and kills what
/// is left itself, with `kill_left_over`.
pub(crate) fn stop_process(process: &Process) {
    let local = match process {
        Process::Local(local) => local,
        // No `TERM` to its tree: killed at once, with it.
        #[cfg(windows)]
        Process::Job(_) => {
            kill(process);
            return;
        }
        Process::Remote(remote) => {
            remote.ask(Op::Stop, |_| {});
            return;
        }
    };
    #[cfg(unix)]
    {
        {
            // Under the lock: see [`Process`].
            let guard = lock(local);
            let Some(child) = guard.as_ref() else {
                return;
            };
            signal_group(child.id(), &["TERM", "CONT"]);
        }
        let later = process.clone();
        let finishing = std::thread::Builder::new()
            .name("stop process".into())
            .spawn(move || {
                std::thread::sleep(GRACE);
                kill(&later);
            });
        if finishing.is_err() {
            kill(process);
        }
    }
    #[cfg(not(unix))]
    {
        // No group and no `TERM`: the process alone, killed at once.
        let _ = local;
        kill(process);
    }
}

/// A signal [`signal`] sends, by what it is for rather than its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Signal {
    /// `INT`: what `C-c` at a terminal sends.
    Interrupt,
    /// `QUIT`: what `C-\` at a terminal sends.
    Quit,
    /// `HUP`: the terminal has gone.
    Hangup,
    /// `TERM`: asked to end.
    Terminate,
    /// `KILL`: ended, without being asked.
    Kill,
}

impl Signal {
    /// Returns the code a `Signal` to an agent sends it by.
    fn code(self) -> u8 {
        match self {
            Self::Interrupt => 0,
            Self::Quit => 1,
            Self::Hangup => 2,
            Self::Terminate => 3,
            Self::Kill => 4,
        }
    }

    /// Returns the name the shell's `kill` knows it by.
    #[cfg(unix)]
    fn name(self) -> &'static str {
        match self {
            Self::Interrupt => "INT",
            Self::Quit => "QUIT",
            Self::Hangup => "HUP",
            Self::Terminate => "TERM",
            Self::Kill => "KILL",
        }
    }
}

/// Sends SIGNAL to PROCESS and its group, under the lock that guards it, and
/// returns whether it was sent: false once it has been waited for, and
/// elsewhere than on Unix for any signal but [`Signal::Terminate`] and
/// [`Signal::Kill`], which kill the process alone, as [`stop_process`] does
/// there.
///
/// Unlike [`stop_process`], nothing follows: a process that handles the
/// signal, as an interactive shell handles `INT`, goes on. On another
/// machine, its agent is sent the `Signal`, and the answer is not waited for:
/// true once it has gone.
pub(crate) fn signal(process: &Process, signal: Signal) -> bool {
    let local = match process {
        Process::Local(local) => local,
        #[cfg(windows)]
        Process::Job(job) => {
            let mut guard = lock(job);
            let Some(job) = guard.as_mut() else {
                return false;
            };
            return match signal {
                Signal::Terminate | Signal::Kill => job.kill().is_ok(),
                Signal::Interrupt | Signal::Quit | Signal::Hangup => false,
            };
        }
        Process::Remote(remote) => {
            return remote.ask(Op::Signal, |w| {
                w.u8(signal.code());
            });
        }
    };
    let mut guard = lock(local);
    let Some(child) = guard.as_mut() else {
        return false;
    };
    #[cfg(unix)]
    {
        signal_group(child.id(), &[signal.name()]);
        true
    }
    #[cfg(not(unix))]
    match signal {
        Signal::Terminate | Signal::Kill => {
            let _ = child.kill();
            true
        }
        Signal::Interrupt | Signal::Quit | Signal::Hangup => false,
    }
}

/// Tells the agent of PROCESS, on another machine, to make its pty COLUMNS
/// by ROWS, as `Resize`, without waiting for the answer; returns whether it
/// went. A process of this machine is not on a pty its agent has: false.
pub(crate) fn resize_remote(process: &Process, columns: u16, rows: u16) -> bool {
    match process {
        Process::Remote(remote) => remote.ask(Op::Resize, |w| {
            w.u16(columns).u16(rows);
        }),
        _ => false,
    }
}

/// Kills PROCESS, and its group with it, if it has not been waited for.
pub(crate) fn kill(process: &Process) {
    let local = match process {
        Process::Local(local) => local,
        #[cfg(windows)]
        Process::Job(job) => {
            if let Some(job) = lock(job).as_mut() {
                let _ = job.kill();
            }
            return;
        }
        Process::Remote(_) => {
            signal(process, Signal::Kill);
            return;
        }
    };
    let mut guard = lock(local);
    if let Some(child) = guard.as_mut() {
        #[cfg(unix)]
        signal_group(child.id(), &["KILL"]);
        let _ = child.kill();
    }
}

/// Kills, and waits for, the process of a reader that never ran. On another
/// machine, its `Exit` is not waited for: it is the agent's.
pub(crate) fn abandon(process: &Process) {
    kill(process);
    match process {
        Process::Local(local) => {
            if let Some(mut child) = lock(local).take() {
                let _ = child.wait();
            }
        }
        // Closing the job ends what is left of it.
        #[cfg(windows)]
        Process::Job(job) => drop(lock(job).take()),
        Process::Remote(remote) => remote.forget(),
    }
}

/// Waits for PROCESS to end, and takes it out: from here on, stopping it does
/// nothing. On another machine, the end is its `Exit`, or the connection's,
/// which is [`Ended::Lost`].
///
/// A short sleep between looks rather than a blocking wait, so that the lock
/// is free for whoever wants to stop it meanwhile. By the time its output has
/// ended a process has almost always ended too, and the first look finds it.
pub(crate) fn reap(process: &Process) -> std::io::Result<Ended> {
    let mut pause = Duration::from_millis(1);
    loop {
        let looked = match process {
            Process::Local(local) => look(local, Child::try_wait),
            #[cfg(windows)]
            Process::Job(job) => look(job, Job::try_wait),
            Process::Remote(remote) => look_remote(remote),
        };
        if let Some(ended) = looked {
            return ended;
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(50));
    }
}

/// Looks once, with TRY_WAIT, whether the process of LOCAL has ended: `None`
/// while it runs.
fn look<T>(
    local: &Mutex<Option<T>>,
    try_wait: fn(&mut T) -> std::io::Result<Option<ExitStatus>>,
) -> Option<std::io::Result<Ended>> {
    let mut guard = lock(local);
    let Some(child) = guard.as_mut() else {
        return Some(Err(std::io::Error::other("it has already been waited for")));
    };
    match try_wait(child) {
        Ok(Some(status)) => {
            guard.take();
            Some(Ok(status.into()))
        }
        Ok(None) => None,
        Err(why) => {
            guard.take();
            Some(Err(why))
        }
    }
}

/// Looks once whether the `Exit` of REMOTE has come, or its connection has
/// ended: `None` while neither.
fn look_remote(remote: &Remote) -> Option<std::io::Result<Ended>> {
    let mut guard = lock(&remote.exit);
    let Some(exits) = guard.as_ref() else {
        return Some(Err(std::io::Error::other("it has already been waited for")));
    };
    let ended = match exits.try_recv() {
        Ok(frame) => exit_of(&frame.body).unwrap_or_else(|why| {
            Err(std::io::Error::new(ErrorKind::InvalidData, why.to_string()))
        }),
        Err(TryRecvError::Disconnected) => Ok(Ended::Lost),
        Err(TryRecvError::Empty) => return None,
    };
    guard.take();
    Some(ended)
}

/// Returns how many bytes at the end of BYTES are the start of a character
/// that has not arrived whole: what is kept for the next read, rather than
/// show one character as two broken ones.
pub(crate) fn incomplete_tail(bytes: &[u8]) -> usize {
    for back in 1..=bytes.len().min(4) {
        let byte = bytes[bytes.len() - back];
        // Continuation bytes are 10xxxxxx: walk back over them to the first.
        if byte & 0b1100_0000 != 0b1000_0000 {
            let length = match byte {
                0xc0..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf7 => 4,
                _ => 1,
            };
            return if length > back { back } else { 0 };
        }
    }
    0
}

/// Reads what the process has written into INTO -- whatever is waiting in the
/// pipe, as much as INTO holds, waiting only while nothing is -- and returns
/// how many bytes, `0` at the end of the output.
///
/// Not a line at a time: what does not end a line -- a progress bar, a
/// question asked before reading the input -- is had as it comes, rather than
/// when the line ends, which may be never.
pub(crate) fn read_some(output: &mut impl Read, into: &mut [u8]) -> std::io::Result<usize> {
    loop {
        match output.read(into) {
            // A signal came while it waited, and nothing was read.
            Err(why) if why.kind() == ErrorKind::Interrupted => {}
            read => return read,
        }
    }
}

/// Returns what to say when PROGRAM could not be started in DIRECTORY, for
/// WHY. A directory that has gone since `cd` is said as such: the system's own
/// answer, "No such file or directory", would seem to be about the program.
pub(crate) fn cannot_run(program: &str, directory: &str, why: &std::io::Error) -> String {
    if std::path::Path::new(directory).is_dir() {
        format!("Cannot run {program}: {why}")
    } else {
        format!("Cannot run {program} in {directory}: it is not a directory")
    }
}
