//! A connection to an agent, over the program that reaches it or over two
//! pipes already open: three dedicated threads that read, write and log; the
//! requests in flight, each answered by its number; the state it is in, and
//! its close once nothing has used it for a while.
//!
//! Design: `doc/architettura-editor.typ, <remoto-connessione>`.
use super::cache::{self, Cache};
use super::channel::{Incoming, window};
use crate::host::local::{self, Spec};
use crate::host::process;
use crate::wire::{
    Failure, Frame, Hello, Kind, Op, Reader, SshHost, WireError, Writer, read_frame, write_frame,
};
use crate::work::Stop;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// The most bytes of one `Part` or `Data` frame: what the writer gives a
/// lane in one turn.
pub(super) const PIECE: usize = 16 * 1024;

/// What each channel of a process starts with, on either side: the bytes
/// that may be sent on it before the other side grants more.
pub(super) const WINDOW: u64 = 256 * 1024;

/// How long the writer stays silent before it sends a `Ping`.
const HEARTBEAT: Duration = Duration::from_secs(5);

/// How long nothing may come while something waits before the connection is
/// unresponsive.
const QUIET: Duration = Duration::from_secs(10);

/// How long a question asked on the command thread waits for its whole
/// answer, unless `remote-timeout` says otherwise.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(2);

/// How many of the last lines of the program's errors are kept.
const ERROR_LINES: usize = 10;

/// A dedicated thread's body, as a connection hands it to whoever starts its
/// threads: for the editor, `spawn_work`.
pub(crate) type Body = Box<dyn FnOnce(&Stop) + Send>;

/// Where a connection is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// The program runs, and the agent has not said hello yet: what is
    /// queued waits for it.
    Connecting,
    /// The agent has said hello.
    Ready,
    /// Nothing has come for `QUIET` while something waited: a synchronous
    /// call fails at once. The first frame makes it ready again.
    Unresponsive,
    /// The program ended, or its pipes failed: whoever waited was told
    /// [`RemoteError::Lost`].
    Lost,
    /// Closed on purpose: [`Connection::close`], a stop of its threads, or
    /// nothing that used it for its idle timeout.
    Closed,
}

impl State {
    pub(crate) fn is_over(self) -> bool {
        matches!(self, State::Lost | State::Closed)
    }

    /// The state's name, as `remote-connections` says it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            State::Connecting => "connecting",
            State::Ready => "ready",
            State::Unresponsive => "unresponsive",
            State::Lost => "lost",
            State::Closed => "closed",
        }
    }
}

/// Why a request has no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RemoteError {
    /// The connection ended without being asked to.
    Lost,
    /// SSH or the agent failed before the connection was ready.
    Opening(String),
    /// The connection was closed.
    Closed,
    /// Nothing comes from the connection: a synchronous call does not wait.
    Unresponsive,
    /// The agent has not said hello yet: a question asked on the command
    /// thread does not wait.
    Connecting,
    /// No answer before the deadline.
    TimedOut,
    /// The agent's `Fail`.
    Failed(Failure),
    /// An answer that is not what the protocol says it is.
    Invalid(String),
}

impl std::fmt::Display for RemoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RemoteError::Lost => write!(f, "connection lost"),
            RemoteError::Opening(why) => f.write_str(why),
            RemoteError::Closed => write!(f, "connection closed"),
            RemoteError::Unresponsive => write!(f, "connection not responding"),
            RemoteError::Connecting => write!(f, "connecting; try again once it is open"),
            RemoteError::TimedOut => write!(f, "no answer in time"),
            RemoteError::Failed(failure) => write!(f, "{}", failure.message),
            RemoteError::Invalid(what) => write!(f, "malformed answer: {what}"),
        }
    }
}

impl std::error::Error for RemoteError {}

impl From<RemoteError> for io::Error {
    fn from(why: RemoteError) -> io::Error {
        let kind = match &why {
            RemoteError::Failed(failure) => return failure.clone().into(),
            RemoteError::Lost | RemoteError::Opening(_) => io::ErrorKind::ConnectionAborted,
            RemoteError::Closed | RemoteError::Connecting => io::ErrorKind::NotConnected,
            RemoteError::Unresponsive | RemoteError::TimedOut => io::ErrorKind::TimedOut,
            RemoteError::Invalid(_) => io::ErrorKind::InvalidData,
        };
        io::Error::new(kind, why)
    }
}

/// The writer's queues: it empties the first before anything else, and
/// takes from the other two in turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lane {
    /// Requests, `Window`, `Ping`, `Pong`, `Cancel`.
    Control,
    /// The channels of processes: a shell, a language server.
    Interactive,
    /// The pieces of a long request: the bytes of a file written.
    Bulk,
}

/// What a request's waiter is handed: a frame of its answer, or why the
/// connection will not answer it.
type Answered = Result<Frame<Kind>, RemoteError>;

/// The `Exit`s and `Event`s of a number: kept until someone listens, then
/// sent to them.
enum Notice {
    Kept(Vec<Frame<Kind>>),
    Sent(Sender<Frame<Kind>>),
}

/// A connection's state, under its one lock.
pub(super) struct Inner {
    state: State,
    hello: Option<Hello>,
    opening_error: Option<String>,
    /// The number of the next request.
    next: u32,
    /// Who waits for the answer of each request in flight.
    requests: HashMap<u32, Sender<Answered>>,
    /// The frames to write, a queue per [`Lane`].
    queues: [VecDeque<Frame<Kind>>; 3],
    /// When the last frame came, and when the last went.
    received: Instant,
    sent: Instant,
    /// When something last used the connection, and how long it may go
    /// unused before it is closed: `None`, never.
    used: Instant,
    idle: Option<Duration>,
    /// The `Ping` in flight, by number, and when it went; how many have had
    /// their `Pong`, and the delay the last one measured.
    ping: Option<(u32, Instant)>,
    pings: u32,
    pongs: u64,
    delay: Option<Duration>,
    /// What has come on each channel of a process, and what the agent lets
    /// the editor send on each.
    pub(super) incoming: HashMap<u32, Incoming>,
    pub(super) outgoing: HashMap<u32, u64>,
    notices: HashMap<(Kind, u32), Notice>,
    /// The last lines of the program's errors.
    errors: VecDeque<String>,
}

impl Inner {
    /// Why nothing more will come: `None` while the connection lasts.
    pub(super) fn over(&self) -> Option<RemoteError> {
        match self.state {
            State::Lost => Some(
                self.opening_error
                    .as_ref()
                    .map_or(RemoteError::Lost, |why| RemoteError::Opening(why.clone())),
            ),
            State::Closed => Some(RemoteError::Closed),
            _ => None,
        }
    }

    /// Whether nothing uses the connection: no request in flight, no process
    /// or watch listened to, no channel of a process open.
    fn unused(&self) -> bool {
        self.requests.is_empty()
            && self.incoming.values().all(|channel| channel.ended)
            && self.outgoing.is_empty()
            && !self
                .notices
                .values()
                .any(|notice| matches!(notice, Notice::Sent(_)))
    }

    /// How many processes someone waits for the `Exit` of.
    fn processes(&self) -> usize {
        self.notices
            .iter()
            .filter(|((kind, _), notice)| *kind == Kind::Exit && matches!(notice, Notice::Sent(_)))
            .count()
    }

    /// Returns a number no request in flight has. Never 0, the hello's.
    fn number(&mut self) -> u32 {
        loop {
            let number = self.next;
            self.next = self.next.wrapping_add(1).max(1);
            if !self.requests.contains_key(&number) {
                return number;
            }
        }
    }

    /// Queues a `Ping`, which is in flight from NOW.
    fn queue_ping(&mut self, now: Instant) {
        self.pings = self.pings.wrapping_add(1);
        self.ping = Some((self.pings, now));
        self.queues[Lane::Control as usize].push_back(Frame {
            kind: Kind::Ping,
            number: self.pings,
            body: Vec::new(),
        });
    }

    /// Takes the next frame to write: control first, then the interactive
    /// and the bulk lanes in turn, BULK_FIRST saying whose turn it is.
    fn next_frame(&mut self, bulk_first: &mut bool) -> Option<Frame<Kind>> {
        if let Some(frame) = self.queues[Lane::Control as usize].pop_front() {
            return Some(frame);
        }
        let mut lanes = [Lane::Interactive, Lane::Bulk];
        if *bulk_first {
            lanes.reverse();
        }
        for lane in lanes {
            if let Some(frame) = self.queues[lane as usize].pop_front() {
                *bulk_first = lane == Lane::Interactive;
                return Some(frame);
            }
        }
        None
    }

    /// Hands FRAME, an `Exit` or an `Event`, to whoever listens for it, or
    /// keeps it until someone does. An `Exit` is a process's last.
    fn notify(&mut self, frame: Frame<Kind>) {
        let last = frame.kind == Kind::Exit;
        match self.notices.entry((frame.kind, frame.number)) {
            Entry::Vacant(entry) => {
                entry.insert(Notice::Kept(vec![frame]));
            }
            Entry::Occupied(mut entry) => {
                let gone = match entry.get_mut() {
                    Notice::Kept(frames) => {
                        frames.push(frame);
                        false
                    }
                    Notice::Sent(listener) => listener.send(frame).is_err() || last,
                };
                if gone {
                    entry.remove();
                }
            }
        }
    }
}

/// What a connection's threads, its requests and its channels share.
pub(super) struct Shared {
    inner: Mutex<Inner>,
    /// What the writer waits on: a frame to write, the hello, the end.
    wake: Condvar,
    /// What everyone else waits on: the hello, a `Pong`, the bytes or the
    /// window of a channel, the end.
    pub(super) changed: Condvar,
    /// Ends the other side: kills the program, or closes what the pipes lead
    /// to.
    hangup: Box<dyn Fn() + Send + Sync>,
    log: Box<dyn Fn(&str) + Send + Sync>,
    /// The bytes read from the agent, and written to it.
    bytes_in: AtomicU64,
    bytes_out: AtomicU64,
}

impl Shared {
    pub(super) fn lock(&self) -> MutexGuard<'_, Inner> {
        // A poisoned lock still guards the waiters to tell of the end.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits on `changed` with INNER, at most until DEADLINE: `None` once
    /// it has passed.
    pub(super) fn wait_until<'a>(
        &self,
        inner: MutexGuard<'a, Inner>,
        deadline: Instant,
    ) -> Option<MutexGuard<'a, Inner>> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        let waited = self.changed.wait_timeout(inner, left);
        Some(waited.unwrap_or_else(PoisonError::into_inner).0)
    }

    /// Queues FRAME in LANE, and wakes the writer. A connection that has
    /// ended queues nothing.
    pub(super) fn queue(&self, inner: &mut Inner, frame: Frame<Kind>, lane: Lane) {
        if inner.state.is_over() {
            return;
        }
        inner.queues[lane as usize].push_back(frame);
        self.wake.notify_one();
    }

    /// Ends the connection in STATE, `Lost` or `Closed`, unless it has ended
    /// already: whoever waits is told, what was queued is dropped, and the
    /// other side is hung up.
    fn end(&self, state: State) {
        self.finish(state, None);
    }

    fn finish(&self, state: State, error: Option<String>) {
        {
            let mut inner = self.lock();
            if inner.state.is_over() {
                return;
            }
            if inner.state == State::Connecting {
                inner.opening_error = error;
            }
            inner.state = state;
            let why = inner.over().unwrap_or(RemoteError::Lost);
            for (_, waiter) in inner.requests.drain() {
                let _ = waiter.send(Err(why.clone()));
            }
            for queue in &mut inner.queues {
                queue.clear();
            }
            inner.notices.clear();
        }
        self.changed.notify_all();
        self.wake.notify_all();
        (self.hangup)();
    }

    /// Hands out FRAME, one the agent wrote. An error is a frame that does
    /// not hold what its type says.
    fn take(&self, frame: Frame<Kind>) -> Result<(), WireError> {
        let now = Instant::now();
        let mut inner = self.lock();
        if inner.state.is_over() {
            return Ok(());
        }
        inner.received = now;
        // The answer, the exit or the bytes of what used the connection: it
        // is unused, if at all, from now.
        if !inner.unused() {
            inner.used = now;
        }
        if inner.state == State::Unresponsive {
            inner.state = State::Ready;
            self.changed.notify_all();
        }
        match frame.kind {
            Kind::Hello => {
                inner.hello = Some(Hello::read(&mut Reader::new(&frame.body))?);
                if inner.state == State::Connecting {
                    inner.state = State::Ready;
                    inner.sent = now;
                    inner.used = now;
                }
                self.changed.notify_all();
                self.wake.notify_one();
            }
            Kind::Part | Kind::Reply | Kind::Fail => {
                let last = frame.kind != Kind::Part;
                // A request no one waits for any more: its pieces in flight
                // are dropped.
                if let Entry::Occupied(waiter) = inner.requests.entry(frame.number) {
                    let gone = waiter.get().send(Ok(frame)).is_err();
                    if last || gone {
                        waiter.remove();
                    }
                }
            }
            Kind::Data => {
                let channel = frame.number;
                let incoming = inner.incoming.entry(channel).or_default();
                if incoming.abandoned {
                    let granted = frame.body.len() as u64;
                    self.queue(&mut inner, window(channel, granted), Lane::Control);
                } else {
                    incoming.bytes.extend(&frame.body);
                    self.changed.notify_all();
                }
            }
            Kind::Eof => {
                match inner.incoming.entry(frame.number) {
                    Entry::Occupied(entry) if entry.get().abandoned => {
                        entry.remove();
                    }
                    entry => entry.or_default().ended = true,
                }
                self.changed.notify_all();
            }
            Kind::Window => {
                let mut r = Reader::new(&frame.body);
                let granted = r.u64()?;
                let window = inner.outgoing.entry(frame.number).or_insert(WINDOW);
                *window = window.saturating_add(granted);
                self.changed.notify_all();
            }
            Kind::Exit | Kind::Event => inner.notify(frame),
            Kind::Ping => {
                let pong = Frame {
                    kind: Kind::Pong,
                    ..frame
                };
                self.queue(&mut inner, pong, Lane::Control);
            }
            Kind::Pong => {
                if let Some((number, sent)) = inner.ping
                    && number == frame.number
                {
                    inner.ping = None;
                    inner.delay = Some(now.saturating_duration_since(sent));
                    inner.pongs += 1;
                    self.changed.notify_all();
                }
            }
            // The editor's own: an agent does not write them.
            Kind::Request | Kind::Cancel => {}
        }
        Ok(())
    }

    /// What the writer does with nothing to write: a `Ping` after
    /// `HEARTBEAT` of silence, and after `QUIET` with nothing come while
    /// something waits, the connection unresponsive. Returns how long the
    /// writer may sleep: zero when it has queued a frame; `None` when the
    /// connection has gone unused for its idle timeout, and is to be closed.
    fn beat(&self, inner: &mut Inner, now: Instant) -> Option<Duration> {
        if inner.state == State::Connecting {
            return Some(HEARTBEAT);
        }
        if !inner.unused() {
            inner.used = now;
        }
        let unused = now.saturating_duration_since(inner.used);
        if inner.idle.is_some_and(|idle| unused >= idle) {
            return None;
        }
        let waiting = !inner.requests.is_empty() || inner.ping.is_some();
        let quiet = now.saturating_duration_since(inner.received);
        if inner.state == State::Ready && waiting && quiet >= QUIET {
            inner.state = State::Unresponsive;
            for waiter in inner.requests.values() {
                let _ = waiter.send(Err(RemoteError::Unresponsive));
            }
            self.changed.notify_all();
        }
        let mut sleep = HEARTBEAT;
        if inner.ping.is_none() {
            let silent = now.saturating_duration_since(inner.sent);
            if silent >= HEARTBEAT {
                inner.queue_ping(now);
                return Some(Duration::ZERO);
            }
            sleep = HEARTBEAT - silent;
        }
        if inner.state == State::Ready && waiting {
            sleep = sleep.min(QUIET - quiet);
        }
        if let Some(idle) = inner.idle {
            sleep = sleep.min(idle - unused);
        }
        Some(sleep)
    }
}

/// The answer to a request: the contents of its `Part`s, in order, and of
/// the `Reply` that ends it.
#[derive(Debug, Default)]
pub(crate) struct Answer {
    pub(crate) parts: Vec<Vec<u8>>,
    pub(crate) reply: Vec<u8>,
}

/// A request in flight, and its answer as it comes. Dropped before its end,
/// it stops waiting: the agent is sent a `Cancel`, and what still comes of
/// the answer is dropped.
pub(crate) struct Pending {
    shared: Arc<Shared>,
    number: u32,
    frames: Receiver<Answered>,
    /// Its `Reply` or `Fail` has come, or the connection has ended.
    done: bool,
}

impl Pending {
    /// The request's number: what its `Part`s are sent with.
    pub(crate) fn number(&self) -> u32 {
        self.number
    }

    /// Returns the next frame of the answer, a `Part` or the `Reply` that
    /// ends it, waiting until DEADLINE. A `Fail` is `Failed`. `Unresponsive`
    /// says that the connection has gone quiet, and the answer may still
    /// come.
    pub(crate) fn next(&mut self, deadline: Instant) -> Result<Frame<Kind>, RemoteError> {
        if self.done {
            return Err(RemoteError::Invalid("an answer after its end".into()));
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match self.frames.recv_timeout(left) {
            Ok(Ok(frame)) if frame.kind == Kind::Fail => {
                self.done = true;
                let mut r = Reader::new(&frame.body);
                Err(r.failure().map_or_else(
                    |why| RemoteError::Invalid(why.to_string()),
                    RemoteError::Failed,
                ))
            }
            Ok(Ok(frame)) => {
                self.done = frame.kind == Kind::Reply;
                Ok(frame)
            }
            Ok(Err(why)) => {
                self.done = matches!(
                    why,
                    RemoteError::Lost | RemoteError::Opening(_) | RemoteError::Closed
                );
                Err(why)
            }
            Err(RecvTimeoutError::Timeout) => Err(RemoteError::TimedOut),
            Err(RecvTimeoutError::Disconnected) => {
                self.done = true;
                Err(self.shared.lock().over().unwrap_or(RemoteError::Lost))
            }
        }
    }

    /// Lets the answer go, without cancelling the request: what comes of it
    /// is dropped. A `Watch` and an `Unwatch` are not waited for.
    pub(crate) fn forget(mut self) {
        self.done = true;
    }

    /// Waits for the whole answer, until DEADLINE.
    pub(crate) fn wait(mut self, deadline: Instant) -> Result<Answer, RemoteError> {
        let mut answer = Answer::default();
        loop {
            let frame = self.next(deadline)?;
            if frame.kind == Kind::Reply {
                answer.reply = frame.body;
                return Ok(answer);
            }
            answer.parts.push(frame.body);
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        let mut inner = self.shared.lock();
        if inner.requests.remove(&self.number).is_some() {
            let cancel = Frame {
                kind: Kind::Cancel,
                number: self.number,
                body: Vec::new(),
            };
            self.shared.queue(&mut inner, cancel, Lane::Control);
        }
    }
}

/// A connection to an agent. Dropped, it is closed.
pub(crate) struct Connection {
    pub(super) shared: Arc<Shared>,
    /// What [`Connection::machine`] answers, once the thread that opens the
    /// connection has asked ssh.
    pub(super) machine: Arc<OnceLock<SshHost>>,
    /// What it keeps of its answers to `Stat` and `List`.
    pub(crate) cache: Cache,
    /// How long a question asked on the command thread waits.
    pub(super) timeout: Duration,
}

impl Connection {
    /// Starts SPEC's program -- `ssh` and the agent's command line, or any
    /// other -- and connects to the agent on its input and its output, as
    /// [`Connection::over`] does; its errors go to LOG, a line at a time.
    /// SPEC's input is made a pipe, and its errors are kept apart.
    pub(crate) fn start(
        name: &str,
        mut spec: Spec,
        spawn: &dyn Fn(&str, Body) -> bool,
        log: impl Fn(&str) + Send + Sync + 'static,
    ) -> io::Result<Connection> {
        spec.input = true;
        spec.merged = false;
        let (mut child, _) = local::spawn(spec)?;
        let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let program = process::Process::local(Some(child));
        let (Some(input), Some(output), Some(errors)) = pipes else {
            process::abandon(&program);
            return Err(io::Error::other("the program has no pipes"));
        };
        let hangup = move || process::abandon(&program);
        Connection::over(name, output, input, errors, hangup, spawn, log)
    }

    /// Connects over pipes already open: INPUT, what the agent writes;
    /// OUTPUT, what it reads; ERRORS, whose lines go to LOG. HANGUP ends the
    /// other side, once, when the connection ends. The three threads are
    /// started with SPAWN: NAME reads, `NAME out` writes, `NAME errors`
    /// logs; each ends the connection, closed, when it is stopped.
    pub(crate) fn over(
        name: &str,
        input: impl Read + Send + 'static,
        output: impl Write + Send + 'static,
        errors: impl Read + Send + 'static,
        hangup: impl Fn() + Send + Sync + 'static,
        spawn: &dyn Fn(&str, Body) -> bool,
        log: impl Fn(&str) + Send + Sync + 'static,
    ) -> io::Result<Connection> {
        let now = Instant::now();
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                state: State::Connecting,
                hello: None,
                opening_error: None,
                next: 1,
                requests: HashMap::new(),
                queues: Default::default(),
                received: now,
                sent: now,
                used: now,
                idle: None,
                ping: None,
                pings: 0,
                pongs: 0,
                delay: None,
                incoming: HashMap::new(),
                outgoing: HashMap::new(),
                notices: HashMap::new(),
                errors: VecDeque::new(),
            }),
            wake: Condvar::new(),
            changed: Condvar::new(),
            hangup: Box::new(hangup),
            log: Box::new(log),
            bytes_in: AtomicU64::new(0),
            bytes_out: AtomicU64::new(0),
        });
        let (reader, writer, logger) = (shared.clone(), shared.clone(), shared.clone());
        let threads: [(String, Body); 3] = [
            (
                name.to_string(),
                Box::new(move |stop: &Stop| reading(&reader, input, stop)),
            ),
            (
                format!("{name} out"),
                Box::new(move |stop: &Stop| writing(&writer, output, stop)),
            ),
            (
                format!("{name} errors"),
                Box::new(move |stop: &Stop| logging(&logger, errors, stop)),
            ),
        ];
        for (thread, body) in threads {
            if !spawn(&thread, body) {
                shared.end(State::Closed);
                return Err(io::Error::other(format!("no thread for {thread}")));
            }
        }
        Ok(Connection {
            shared,
            machine: Arc::default(),
            cache: Cache::new(cache::TTL),
            timeout: TIMEOUT,
        })
    }

    pub(crate) fn state(&self) -> State {
        self.shared.lock().state
    }

    pub(crate) fn end_reason(&self) -> Option<RemoteError> {
        self.shared.lock().over()
    }

    /// The machine the connection reaches, as `ssh -G` names it -- the user,
    /// the host's name and the port -- once the connection's thread has asked:
    /// two prefixes of the same machine have the same. `None` before, when
    /// ssh could not say, and for a connection ssh did not open.
    pub(crate) fn machine(&self) -> Option<SshHost> {
        self.machine.get().cloned()
    }

    /// How long a question asked on the command thread waits for its whole
    /// answer: `remote-timeout`, when the connection was opened.
    pub(crate) fn timeout(&self) -> Duration {
        self.timeout
    }

    /// The agent's hello, once it has come.
    pub(crate) fn hello(&self) -> Option<Hello> {
        self.shared.lock().hello.clone()
    }

    /// Waits for the agent's hello, at most TIMEOUT, and returns it.
    pub(crate) fn ready(&self, timeout: Duration) -> Result<Hello, RemoteError> {
        let deadline = Instant::now() + timeout;
        let mut inner = self.shared.lock();
        loop {
            if let Some(why) = inner.over() {
                return Err(why);
            }
            if let Some(hello) = &inner.hello {
                return Ok(hello.clone());
            }
            inner = self
                .shared
                .wait_until(inner, deadline)
                .ok_or(RemoteError::TimedOut)?;
        }
    }

    /// Sends the request OP, its arguments written by ARGUMENTS, and returns
    /// it in flight. Queued while the connection is connecting.
    pub(crate) fn request(
        &self,
        op: Op,
        arguments: impl FnOnce(&mut Writer),
    ) -> Result<Pending, RemoteError> {
        let mut w = Writer::new();
        w.u8(op.code());
        arguments(&mut w);
        let (waiter, frames) = mpsc::channel();
        let mut inner = self.shared.lock();
        if let Some(why) = inner.over() {
            return Err(why);
        }
        let number = inner.number();
        inner.requests.insert(number, waiter);
        inner.used = Instant::now();
        let request = Frame {
            kind: Kind::Request,
            number,
            body: w.into_bytes(),
        };
        self.shared.queue(&mut inner, request, Lane::Control);
        Ok(Pending {
            shared: self.shared.clone(),
            number,
            frames,
            done: false,
        })
    }

    /// Sends the request OP and waits for its whole answer, at most TIMEOUT.
    /// On a connection that is unresponsive it fails at once, and sends
    /// nothing.
    pub(crate) fn call(
        &self,
        op: Op,
        arguments: impl FnOnce(&mut Writer),
        timeout: Duration,
    ) -> Result<Answer, RemoteError> {
        if self.state() == State::Unresponsive {
            return Err(RemoteError::Unresponsive);
        }
        let deadline = Instant::now() + timeout;
        self.request(op, arguments)?.wait(deadline)
    }

    /// Sends BYTES in `Part`s of the request NUMBER, a piece each, in the
    /// bulk lane: the bytes of a `Write` or an `Install`.
    pub(crate) fn part(&self, number: u32, bytes: &[u8]) -> Result<(), RemoteError> {
        let mut inner = self.shared.lock();
        if let Some(why) = inner.over() {
            return Err(why);
        }
        for piece in bytes.chunks(PIECE) {
            let part = Frame {
                kind: Kind::Part,
                number,
                body: piece.to_vec(),
            };
            self.shared.queue(&mut inner, part, Lane::Bulk);
        }
        Ok(())
    }

    /// Sends a `Ping`, unless one is in flight, and waits for the `Pong`, at
    /// most TIMEOUT: returns the delay it measured.
    pub(crate) fn ping(&self, timeout: Duration) -> Result<Duration, RemoteError> {
        let deadline = Instant::now() + timeout;
        let mut inner = self.shared.lock();
        if let Some(why) = inner.over() {
            return Err(why);
        }
        if inner.ping.is_none() {
            inner.queue_ping(Instant::now());
            self.shared.wake.notify_one();
        }
        let seen = inner.pongs;
        loop {
            if let Some(why) = inner.over() {
                return Err(why);
            }
            if inner.pongs > seen
                && let Some(delay) = inner.delay
            {
                return Ok(delay);
            }
            inner = self
                .shared
                .wait_until(inner, deadline)
                .ok_or(RemoteError::TimedOut)?;
        }
    }

    /// The delay the last `Pong` measured.
    pub(crate) fn delay(&self) -> Option<Duration> {
        self.shared.lock().delay
    }

    /// The bytes read from the agent so far, and those written to it.
    pub(crate) fn bytes(&self) -> (u64, u64) {
        (
            self.shared.bytes_in.load(Ordering::Relaxed),
            self.shared.bytes_out.load(Ordering::Relaxed),
        )
    }

    /// How many processes run through the connection, and are waited for.
    pub(crate) fn processes(&self) -> usize {
        self.shared.lock().processes()
    }

    /// Has the connection closed once nothing has used it for IDLE -- no
    /// request in flight, no process, no watch, no channel -- or never, for
    /// `None`. A connection starts with `None`.
    pub(crate) fn close_when_unused(&self, idle: Option<Duration>) {
        let mut inner = self.shared.lock();
        inner.idle = idle;
        inner.used = Instant::now();
        self.shared.wake.notify_one();
    }

    /// The last lines the program wrote on its errors: what explains why it
    /// did not connect.
    pub(crate) fn errors(&self) -> Vec<String> {
        self.shared.lock().errors.iter().cloned().collect()
    }

    /// Returns what comes for NUMBER of KIND: the `Exit` of a process, the
    /// `Event`s of a `Watch`, those that came before included. After an
    /// `Exit`, and once the connection has ended, nothing more comes.
    pub(crate) fn listen(&self, kind: Kind, number: u32) -> Receiver<Frame<Kind>> {
        let (listener, notices) = mpsc::channel();
        let mut inner = self.shared.lock();
        let kept = match inner.notices.remove(&(kind, number)) {
            Some(Notice::Kept(frames)) => frames,
            _ => Vec::new(),
        };
        let ended = kept.iter().any(|frame| frame.kind == Kind::Exit);
        for frame in kept {
            let _ = listener.send(frame);
        }
        if !ended && inner.over().is_none() {
            inner.notices.insert((kind, number), Notice::Sent(listener));
        }
        notices
    }

    /// Stops listening for what comes for NUMBER of KIND: the `Event`s of a
    /// `Watch` the editor ends, after which the connection may go unused.
    pub(crate) fn unlisten(&self, kind: Kind, number: u32) {
        self.shared.lock().notices.remove(&(kind, number));
    }

    /// Closes the connection: whoever waits is told `Closed`, and the
    /// program is killed.
    pub(crate) fn close(&self) {
        self.shared.end(State::Closed);
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.close();
    }
}

/// A pipe whose bytes are added to COUNT as they pass.
struct Counted<'a, T> {
    pipe: T,
    count: &'a AtomicU64,
}

impl<T: Read> Read for Counted<'_, T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.pipe.read(buf)?;
        self.count.fetch_add(read as u64, Ordering::Relaxed);
        Ok(read)
    }
}

impl<T: Write> Write for Counted<'_, T> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.pipe.write(buf)?;
        self.count.fetch_add(written as u64, Ordering::Relaxed);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.pipe.flush()
    }
}

/// Has STOP end the connection SHARED, closed: what unblocks each of its
/// threads, since the end kills the program and so closes its pipes.
fn on_stop(shared: &Arc<Shared>, stop: &Stop) {
    let shared = Arc::clone(shared);
    stop.on_cancel(move || shared.end(State::Closed));
}

/// The body of the thread NAME: reads the agent's frames and hands each
/// out, until INPUT ends or fails; then the connection is lost.
fn reading(shared: &Arc<Shared>, input: impl Read, stop: &Stop) {
    on_stop(shared, stop);
    let input = Counted {
        pipe: input,
        count: &shared.bytes_in,
    };
    let mut input = BufReader::with_capacity(64 * 1024, input);
    let failed = loop {
        match read_frame::<Kind>(&mut input) {
            Ok(Some(frame)) => {
                if let Err(why) = shared.take(frame) {
                    break Some(why);
                }
            }
            Ok(None) => break None,
            Err(why) => break Some(why),
        }
    };
    let state = shared.lock().state;
    if let Some(why) = &failed
        && !state.is_over()
    {
        let action = if state == State::Connecting {
            "opening the connection"
        } else {
            "reading the agent"
        };
        (shared.log)(&format!("{action}: {why}"));
    }
    shared.finish(State::Lost, failed.map(|why| why.to_string()));
}

/// The body of the thread `NAME out`: writes what is queued, control first
/// and then the other two lanes in turn, a frame at a time; with nothing to
/// write, keeps the heartbeat, and closes the connection once it has gone
/// unused for its idle timeout. Writes nothing before the hello, and ends
/// with the connection, closing OUTPUT.
fn writing(shared: &Arc<Shared>, output: impl Write, stop: &Stop) {
    on_stop(shared, stop);
    let output = Counted {
        pipe: output,
        count: &shared.bytes_out,
    };
    let mut output = BufWriter::with_capacity(64 * 1024, output);
    let mut bulk_first = false;
    loop {
        let frame = {
            let mut inner = shared.lock();
            loop {
                if inner.state.is_over() {
                    return;
                }
                if inner.state != State::Connecting
                    && let Some(frame) = inner.next_frame(&mut bulk_first)
                {
                    inner.sent = Instant::now();
                    break Some(frame);
                }
                if !output.buffer().is_empty() {
                    break None;
                }
                let Some(sleep) = shared.beat(&mut inner, Instant::now()) else {
                    let idle = inner.idle.unwrap_or_default();
                    drop(inner);
                    (shared.log)(&format!("closed, unused for {}s", idle.as_secs_f64()));
                    shared.end(State::Closed);
                    return;
                };
                if !sleep.is_zero() {
                    inner = shared
                        .wake
                        .wait_timeout(inner, sleep)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                }
            }
        };
        let written = match &frame {
            Some(frame) => write_frame(&mut output, frame),
            None => output.flush().map_err(WireError::Io),
        };
        if let Err(why) = written {
            if !shared.lock().state.is_over() {
                (shared.log)(&format!("writing to the agent: {why}"));
            }
            shared.end(State::Lost);
            return;
        }
    }
}

/// The body of the thread `NAME errors`: hands each line the program writes
/// on ERRORS to the log, and keeps the last ones.
fn logging(shared: &Arc<Shared>, errors: impl Read, stop: &Stop) {
    on_stop(shared, stop);
    let mut errors = BufReader::new(errors);
    let mut line = Vec::new();
    loop {
        line.clear();
        if !matches!(errors.read_until(b'\n', &mut line), Ok(1..)) {
            return;
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim_end_matches(['\n', '\r']);
        {
            let mut inner = shared.lock();
            if inner.errors.len() == ERROR_LINES {
                inner.errors.pop_front();
            }
            inner.errors.push_back(text.to_string());
        }
        (shared.log)(text);
    }
}
