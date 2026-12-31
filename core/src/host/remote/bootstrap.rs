//! Opening a connection with the system's OpenSSH: `ssh -G` for the machine
//! a name reaches; ssh in a session of its own, with the script that runs the
//! agent or asks for it; the agent sent when the machine has none, and
//! replaced with `Install` when its hash is not the editor's. A Windows
//! machine, whose cmd or PowerShell answers the script, is started again with its own
//! command, and sent the agent with sftp. All on the connection's own
//! thread, before it reads the first frame.
//!
//! Design: `doc/architettura-editor.typ, <remoto-connessione>`.
use super::askpass;
use super::cache::{self, Cache};
use super::connection::{Body, Connection, PIECE, TIMEOUT};
use crate::host::local::{self, Leads, Spec, Variables};
use crate::host::process::{self, Process};
use crate::wire::{
    Frame, Greeting, Hello, Install, Kind, MAX_PREAMBLE, Op, Reader, SshHost, Unheard, WireError,
    WindowsShell, Writer, agent_script, agent_script_in, config_arguments, read_config,
    read_frame, read_greeting, send_program, sftp_arguments, sftp_commands, sftp_program, sh_c,
    ssh_arguments, write_frame,
};
use std::io::{self, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStderr, ChildStdin, ChildStdout};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock, PoisonError};
use std::time::Duration;

/// The agent's executable, as the editor keeps one for each system and the
/// other machine runs it.
pub(crate) const AGENT: &str = "rsedit-agent";

/// What the agent's directory on the other machine is named after:
/// `rsedit_core`'s version, the one its hello says.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The number of the `Install` the opening sends, before any request: the
/// agent that reads it is gone once it has answered.
const INSTALL: u32 = 1;

/// Tells the files [`Opening::copy`] gives sftp apart within one process: two
/// machines may be sent the same agent at the same time.
static NEXT_COPY: AtomicUsize = AtomicUsize::new(0);

/// The agents the editor's executable carries, `SYSTEM-MACHINE` and bytes:
/// what [`embed_agents`] was given, once, at the start.
static EMBEDDED: OnceLock<&'static [(&'static str, &'static [u8])]> = OnceLock::new();

/// Gives the editor AGENTS, the agents its executable carries, each
/// `SYSTEM-MACHINE` and its bytes: looked in before `remote-agent-directory`,
/// and sent from memory. Only the first call counts.
pub fn embed_agents(agents: &'static [(&'static str, &'static [u8])]) {
    let _ = EMBEDDED.set(agents);
}

/// Returns the agents the executable carries, each `SYSTEM-MACHINE` with the
/// hash its hello says; none unless [`embed_agents`] gave them.
pub fn embedded_agents() -> Vec<(&'static str, String)> {
    let agents = EMBEDDED.get().copied().unwrap_or_default();
    agents
        .iter()
        .map(|(name, bytes)| (*name, hash_of(bytes)))
        .collect()
}

/// How long a connection may go unused before it is closed, unless
/// `remote-idle-timeout` says otherwise.
pub(crate) const IDLE: Duration = Duration::from_secs(600);

/// How long the opening waits for the rest of ssh's errors, once ssh has
/// ended without an answer, for the diagnostic and shell detection.
const ERRORS_WAIT: Duration = Duration::from_secs(5);

/// How a connection is opened, read anew for each: `remote-ssh-program`,
/// `remote-ssh-options`, `remote-agent-directory`, `remote-idle-timeout`,
/// `remote-timeout`, `remote-cache-ttl`, `remote-batch`,
/// `remote-host-agent-directories` and `remote-host-systems`; and where
/// ssh's questions go.
#[derive(Clone, Debug)]
pub(crate) struct Settings {
    /// The program, `ssh` unless the user says otherwise.
    pub(crate) program: String,
    /// The user's options, after the editor's and before the host.
    pub(crate) options: Vec<String>,
    /// Where the agents are, each under `SYSTEM-ARCH/`.
    pub(crate) agents: Option<PathBuf>,
    /// How long it may go unused before it is closed: `None`, never.
    pub(crate) idle: Option<Duration>,
    /// How long a question asked on the command thread waits.
    pub(crate) timeout: Duration,
    /// How long an answer to `Stat` or `List` is kept.
    pub(crate) cache_ttl: Duration,
    /// Whether ssh may ask nothing: `BatchMode=yes`.
    pub(crate) batch: bool,
    /// The socket ssh's questions are asked on, through the editor's
    /// executable: `None`, ssh asks nothing it could not ask before.
    pub(crate) askpass: Option<PathBuf>,
    /// The configured and remembered shells, in order of precedence.
    pub(crate) host_systems: Vec<(String, String)>,
    /// The machines whose agent is kept in a directory of theirs in place of
    /// the cache directory, each `[USER@]HOST[#PORT]` or HOST, and the
    /// directory, absolute or from `~/`.
    pub(crate) agent_directories: Vec<(String, String)>,
    /// What keeps the shell detected on a Windows machine.
    pub(crate) remember: Remember,
}

/// What a connection calls with its machine and detected Windows shell.
#[derive(Clone, Default)]
pub(crate) struct Remember(pub(crate) Option<Arc<dyn Fn(&str, WindowsShell) + Send + Sync>>);

impl std::fmt::Debug for Remember {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() {
            "Remember(..)"
        } else {
            "Remember(None)"
        })
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            program: "ssh".into(),
            options: Vec::new(),
            agents: None,
            idle: Some(IDLE),
            timeout: TIMEOUT,
            cache_ttl: cache::TTL,
            batch: false,
            askpass: None,
            host_systems: Vec::new(),
            agent_directories: Vec::new(),
            remember: Remember::default(),
        }
    }
}

/// Opens the connection NAME to HOST, as SETTINGS say, and returns it at
/// once, connecting: its thread NAME asks `ssh -G`, starts ssh and brings
/// the agent up before it reads the first frame, while what is asked waits.
/// It is closed once unused for SETTINGS' idle timeout, and keeps its
/// answers, and waits for them, as SETTINGS say.
/// When it cannot, the connection is lost and LOG says why; LOG also has
/// ssh's errors, and the text the login shell printed first, skipped, with a
/// warning. FORGET_PASSWORD removes an askpass cache entry when SSH rejects
/// authentication. SPAWN and LOG are what [`Connection::over`] takes.
pub(crate) fn connect(
    name: &str,
    host: SshHost,
    settings: Settings,
    spawn: &dyn Fn(&str, Body) -> bool,
    log: impl Fn(&str) + Send + Sync + 'static,
    forget_password: impl Fn(&str) + Send + 'static,
) -> io::Result<Connection> {
    let log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(log);
    let (idle, timeout, cache_ttl) = (settings.idle, settings.timeout, settings.cache_ttl);
    let program = Process::local(None);
    let ended = Arc::new(AtomicBool::new(false));
    let machine = Arc::new(OnceLock::new());
    let (input, waiting_input) = mpsc::channel();
    let (errors, waiting_errors) = mpsc::channel();
    let opening = Opening {
        host,
        settings,
        program: program.clone(),
        ended: Arc::clone(&ended),
        machine: Arc::clone(&machine),
        log: Arc::clone(&log),
        forget_password: Box::new(forget_password),
        input,
        errors,
    };
    let hangup = move || {
        ended.store(true, Ordering::SeqCst);
        process::abandon(&program);
    };
    let mut connection = Connection::over(
        name,
        Opened::Opening(Box::new(opening)),
        Later::Waiting(waiting_input),
        Later::Waiting(waiting_errors),
        hangup,
        spawn,
        move |line: &str| log(line),
    )?;
    connection.machine = machine;
    connection.cache = Cache::new(cache_ttl);
    connection.timeout = timeout;
    connection.close_when_unused(idle);
    Ok(connection)
}

/// What the connection's thread reads: the opening, made at its first read;
/// then the hello the opening read, and what ssh writes after it.
enum Opened {
    Opening(Box<Opening>),
    Open(io::Chain<Cursor<Vec<u8>>, ChildStdout>),
    Failed,
}

impl Read for Opened {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if matches!(self, Opened::Opening(_))
            && let Opened::Opening(opening) = std::mem::replace(self, Opened::Failed)
        {
            *self = Opened::Open(opening.open().map_err(io::Error::other)?);
        }
        match self {
            Opened::Open(input) => input.read(buf),
            _ => Ok(0),
        }
    }
}

/// A pipe of ssh's that the opening hands over once ssh runs: its input,
/// which the connection writes nothing to before the hello, or its errors.
/// Used before, it waits for it; once the opening has ended without handing
/// it, it is closed. Errors that end are followed by those of the next ssh
/// the opening starts, if it starts one.
enum Later<T> {
    Waiting(Receiver<T>),
    Ready(T, Receiver<T>),
    Closed,
}

impl<T> Later<T> {
    fn pipe(&mut self) -> Option<&mut T> {
        if let Later::Waiting(_) = self
            && let Later::Waiting(handed) = std::mem::replace(self, Later::Closed)
            && let Ok(pipe) = handed.recv()
        {
            *self = Later::Ready(pipe, handed);
        }
        match self {
            Later::Ready(pipe, _) => Some(pipe),
            _ => None,
        }
    }
}

impl<T: Read> Read for Later<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let read = self.pipe().map_or(Ok(0), |pipe| pipe.read(buf))?;
            if read == 0
                && !buf.is_empty()
                && let Later::Ready(_, handed) = std::mem::replace(self, Later::Closed)
            {
                *self = Later::Waiting(handed);
                continue;
            }
            return Ok(read);
        }
    }
}

/// ssh's errors, as the connection reads them, with a copy of what it reads
/// sent to the opening, while it listens.
struct Errors {
    pipe: ChildStderr,
    copy: Option<Sender<Vec<u8>>>,
}

impl Read for Errors {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.pipe.read(buf)?;
        if let Some(copy) = &self.copy
            && copy.send(buf[..read].to_vec()).is_err()
        {
            self.copy = None;
        }
        Ok(read)
    }
}

impl<T: Write> Write for Later<T> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self.pipe() {
            Some(pipe) => pipe.write(buf),
            None => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.pipe().map_or(Ok(()), Write::flush)
    }
}

/// An agent the editor can send: its bytes, and their hash as its hello
/// says it.
struct Agent {
    bytes: Vec<u8>,
    hash: String,
}

/// What came first from ssh, started with the agent's script or the command
/// for Windows.
enum Came {
    /// The frame of the agent's hello.
    Hello(Frame<Kind>),
    /// The agent a Windows machine asked for, to be copied with sftp.
    Need(Rc<Agent>),
    /// ssh ended first.
    Ended,
}

/// Returns what COPIES brought of ssh's errors, up to their end, or until
/// none has come for [`ERRORS_WAIT`].
fn said(copies: &Receiver<Vec<u8>>) -> Vec<u8> {
    let mut said = Vec::new();
    while let Ok(bytes) = copies.recv_timeout(ERRORS_WAIT) {
        said.extend(bytes);
    }
    said
}

/// Keeps the message of a PowerShell error record and the last useful line
/// of an OpenSSH error. The log still has every line.
fn ssh_failure_summary(errors: &str) -> String {
    let mut lines = errors.lines().map(str::trim).filter(|line| {
        !line.is_empty()
            && !["debug1:", "debug2:", "debug3:"]
                .iter()
                .any(|prefix| line.starts_with(prefix))
    });
    let reason = if errors.contains("FullyQualifiedErrorId") {
        lines.find(|line| {
            !line.starts_with(['+', '~'])
                && !line.starts_with("At line:")
                && !line.contains("FullyQualifiedErrorId")
                && !line.contains("CategoryInfo")
        })
    } else {
        lines.next_back()
    };
    reason
        .unwrap_or("ssh ended before the agent answered")
        .chars()
        .filter(|ch| !ch.is_control())
        .collect()
}

/// What the connection's thread opens it with.
struct Opening {
    host: SshHost,
    settings: Settings,
    /// The program the opening runs, `ssh -G` and then ssh: what the hangup
    /// kills.
    program: Process,
    /// Whether the connection has ended: nothing more is started.
    ended: Arc<AtomicBool>,
    machine: Arc<OnceLock<SshHost>>,
    log: Arc<dyn Fn(&str) + Send + Sync>,
    forget_password: Box<dyn Fn(&str) + Send>,
    /// Where ssh's input and errors go, once it runs.
    input: Sender<ChildStdin>,
    errors: Sender<Errors>,
}

impl Opening {
    /// Opens the connection and returns what its thread reads from then on.
    fn open(self) -> Result<io::Chain<Cursor<Vec<u8>>, ChildStdout>, String> {
        self.ask_machine();
        self.bring_up()
    }

    /// Starts PROGRAM with ARGUMENTS and VARIABLES, in a session of its own,
    /// where the hangup finds it, and returns its pipes.
    fn start(
        &self,
        program: &str,
        arguments: Vec<String>,
        variables: Variables,
    ) -> Result<(ChildStdin, ChildStdout, ChildStderr), String> {
        if self.ended.load(Ordering::SeqCst) {
            return Err("closed".into());
        }
        let directory = std::env::home_dir()
            .unwrap_or_else(std::env::temp_dir)
            .to_string_lossy()
            .into_owned();
        let spec = Spec {
            program: program.to_string(),
            arguments,
            directory: directory.clone(),
            variables,
            input: true,
            merged: false,
            leads: Leads::Session,
        };
        let (mut child, _) =
            local::spawn(spec).map_err(|why| process::cannot_run(program, &directory, &why))?;
        let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        if let Process::Local(program) = &self.program {
            *program.lock().unwrap_or_else(PoisonError::into_inner) = Some(child);
        }
        // After the program is where the hangup looks: a hangup before this
        // found nothing to kill, and is seen here.
        if self.ended.load(Ordering::SeqCst) {
            process::abandon(&self.program);
            return Err("closed".into());
        }
        match pipes {
            (Some(input), Some(output), Some(errors)) => Ok((input, output, errors)),
            _ => {
                process::abandon(&self.program);
                Err(format!("{program} has no pipes"))
            }
        }
    }

    /// Returns the variables that bring ssh's questions to the editor, as the
    /// machine's, `USER@HOST` as `ssh -G` said: none in batch mode, or with
    /// no socket to ask on.
    fn askpass(&self) -> Variables {
        let Some(socket) = self.settings.askpass.as_ref().filter(|_| !self.settings.batch) else {
            return Vec::new();
        };
        let asker = askpass::Asker::Machine(self.askpass_machine());
        askpass::variables(socket, &asker).unwrap_or_else(|why| {
            (self.log)(&format!("ssh cannot ask through the editor: {why}"));
            Vec::new()
        })
    }

    fn askpass_machine(&self) -> String {
        let machine = self.machine.get().unwrap_or(&self.host);
        match &machine.user {
            Some(user) => format!("{user}@{}", machine.host),
            None => machine.host.clone(),
        }
    }

    fn forget_refused_password(&self, errors: &str) {
        if self.settings.askpass.is_some()
            && errors.lines().any(|line| {
                line.contains(": Permission denied (")
                    || line.trim() == "Permission denied, please try again."
            })
        {
            (self.forget_password)(&askpass::password_key(&self.askpass_machine()));
        }
    }

    /// Asks `ssh -G` which machine the host is, and keeps the answer; says
    /// in the log when it does not say.
    fn ask_machine(&self) {
        let asked = self
            .start(
                &self.settings.program,
                config_arguments(&self.host, &self.settings.options),
                Vec::new(),
            )
            .and_then(|(input, mut output, mut errors)| {
                drop(input);
                let mut text = String::new();
                let read = output.read_to_string(&mut text);
                let mut why = String::new();
                let _ = errors.read_to_string(&mut why);
                let status = process::reap(&self.program).map_err(|why| why.to_string())?;
                read.map_err(|why| why.to_string())?;
                read_config(&text)
                    .filter(|_| status == process::Ended::Exited(0))
                    .ok_or_else(|| why.trim().to_string())
            });
        match asked {
            Ok(machine) => {
                let _ = self.machine.set(machine);
            }
            Err(why) if !self.ended.load(Ordering::SeqCst) => (self.log)(&format!(
                "`{} -G {}` did not name the machine: {why}",
                self.settings.program, self.host
            )),
            Err(_) => {}
        }
    }

    /// Starts ssh with the agent's script, and reads what comes until the
    /// hello of an agent whose hash is the editor's: sends the agent after
    /// `RSEDIT-NEED`, and replaces it with `Install` when the hash is
    /// another. When a Windows shell rejects the script, or the settings say the machine
    /// is Windows, starts ssh again with the command for Windows, copies the
    /// agent with sftp when that asks for it, and starts once more. Hands
    /// ssh's input and errors over, and returns that hello's frame, as it
    /// came, before what ssh writes next.
    fn bring_up(&self) -> Result<io::Chain<Cursor<Vec<u8>>, ChildStdout>, String> {
        let named = self.host.to_string();
        let mut windows = self
            .settings
            .host_systems
            .iter()
            .find(|(host, _)| *host == named || *host == self.host.host)
            .and_then(|(_, system)| match system.as_str() {
                "windows" => Some(WindowsShell::Cmd),
                "powershell" => Some(WindowsShell::PowerShell),
                _ => None,
            });
        // Where the script keeps the agent: a directory of the machine's own,
        // when the settings name one, else the cache directory.
        let script = match self
            .settings
            .agent_directories
            .iter()
            .find(|(known, _)| *known == named || *known == self.host.host)
        {
            Some((_, directory)) => agent_script_in(directory, VERSION),
            None => agent_script(VERSION),
        };
        // The same agent answers the need and the hello: read once.
        let mut kept: Option<(String, Rc<Agent>)> = None;
        let mut agent = |system: &str, machine: &str| -> Result<Rc<Agent>, String> {
            let name = format!("{system}-{machine}");
            if let Some((kept_name, agent)) = &kept
                && *kept_name == name
            {
                return Ok(Rc::clone(agent));
            }
            let agent = Rc::new(self.agent(system, machine)?);
            kept = Some((name, Rc::clone(&agent)));
            Ok(agent)
        };
        let mut copied = false;
        let (mut input, mut output, mut frame) = loop {
            let command =
                windows.map_or_else(|| sh_c(&script), |shell| shell.agent_command(VERSION));
            let batch = self.settings.batch;
            let arguments = ssh_arguments(&self.host, batch, &self.settings.options, &command);
            let (mut input, mut output, errors) =
                self.start(&self.settings.program, arguments, self.askpass())?;
            let (copy, copies) = mpsc::channel();
            let _ = self.errors.send(Errors {
                pipe: errors,
                copy: Some(copy),
            });
            match self.greet(&mut input, &mut output, windows.is_some(), &mut agent)? {
                Came::Hello(frame) => break (input, output, frame),
                Came::Need(agent) if !copied => {
                    drop((input, output));
                    let _ = process::reap(&self.program);
                    self.copy(&agent)?;
                    copied = true;
                }
                Came::Need(_) => {
                    return Err(format!("{} asked for the agent again", self.host));
                }
                Came::Ended => {
                    let errors = said(&copies);
                    let text = String::from_utf8_lossy(&errors);
                    let next = WindowsShell::from_errors(&text).filter(|shell| match windows {
                        None => true,
                        Some(WindowsShell::Cmd) => *shell == WindowsShell::PowerShell,
                        Some(WindowsShell::PowerShell) => false,
                    });
                    let Some(shell) = next else {
                        self.forget_refused_password(&text);
                        return Err(ssh_failure_summary(&text));
                    };
                    drop((input, output));
                    let _ = process::reap(&self.program);
                    if let Some(remember) = &self.settings.remember.0 {
                        remember(&named, shell);
                    }
                    windows = Some(shell);
                }
            }
        };
        let mut installed = false;
        loop {
            let hello = Hello::read(&mut Reader::new(&frame.body))
                .map_err(|why| format!("the agent's hello: {why}"))?;
            // With no agent here for its system, the one there, of this
            // version, stays.
            let Ok(agent) = agent(&hello.os, &hello.arch) else {
                break;
            };
            if agent.hash == hello.hash {
                break;
            }
            if installed {
                return Err(format!(
                    "the agent installed says its hash is {}, not {}",
                    hello.hash, agent.hash
                ));
            }
            install(&mut input, &agent).map_err(|why| format!("sending the agent: {why}"))?;
            installed = true;
            frame = next_hello(&mut input, &mut output)?;
        }
        let mut hello = Vec::new();
        write_frame(&mut hello, &frame).map_err(|why| format!("the agent's hello: {why}"))?;
        let _ = self.input.send(input);
        Ok(Cursor::new(hello).chain(output))
    }

    /// Says in the log that the login shell printed TEXT before the agent,
    /// and that it was skipped, with where to look; then TEXT, a line at a
    /// time.
    fn skipped(&self, text: &[u8]) {
        if text.is_empty() {
            return;
        }
        (self.log)(&format!(
            "warning: the login shell on {} printed {} bytes before the agent, skipped: a file \
             it reads at the start, as ~/.bashrc, writes even without a terminal",
            self.host,
            text.len()
        ));
        for line in String::from_utf8_lossy(text).lines() {
            (self.log)(&format!("before the agent: {line}"));
        }
    }

    /// Reads OUTPUT, ssh's, until the agent's hello, and returns its frame:
    /// after `RSEDIT-NEED`, sends AGENT's agent on INPUT, once, or returns it
    /// when WINDOWS, whose start cannot take it there. `Ended` when ssh ends
    /// first.
    fn greet(
        &self,
        input: &mut ChildStdin,
        output: &mut ChildStdout,
        windows: bool,
        agent: &mut impl FnMut(&str, &str) -> Result<Rc<Agent>, String>,
    ) -> Result<Came, String> {
        let mut sent = false;
        loop {
            let mut skipped = Vec::new();
            let greeting = read_greeting(output, &mut skipped);
            self.skipped(&skipped);
            match greeting {
                Ok(Greeting::Need(system, machine)) if windows => {
                    return Ok(Came::Need(agent(&system, &machine)?));
                }
                Ok(Greeting::Need(system, machine)) if !sent => {
                    let agent = agent(&system, &machine)?;
                    send_program(input, &agent.bytes)
                        .map_err(|why| format!("sending the agent: {why}"))?;
                    sent = true;
                }
                Ok(Greeting::Need(..)) => {
                    return Err(format!("{} asked for the agent again", self.host));
                }
                Ok(Greeting::Failed) => {
                    return Err(format!(
                        "{} could not keep the agent sent, or run it",
                        self.host
                    ));
                }
                Ok(Greeting::Hello(header)) => {
                    return match read_frame::<Kind>(&mut (&header[..]).chain(output)) {
                        Ok(Some(frame)) => Ok(Came::Hello(frame)),
                        Ok(None) => Err("the agent's hello is cut short".into()),
                        Err(why) => Err(format!("the agent's hello: {why}")),
                    };
                }
                Err(Unheard::Ended) => return Ok(Came::Ended),
                Err(Unheard::TooLong) => {
                    return Err(format!(
                        "{MAX_PREAMBLE} bytes came from {} and no answer of the agent",
                        self.host
                    ));
                }
                Err(Unheard::Io(why)) => return Err(format!("reading ssh: {why}")),
            }
        }
    }

    /// Copies AGENT to the Windows machine with the sftp of the settings'
    /// ssh, in a connection of its own, where the command for Windows finds
    /// it: through a file of its own in the temporary directory here, since
    /// sftp puts files, removed after.
    fn copy(&self, agent: &Agent) -> Result<(), String> {
        let local = std::env::temp_dir().join(format!(
            "rsedit-agent-{}-{}.exe",
            std::process::id(),
            NEXT_COPY.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_file(&local);
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&local)
            .and_then(|mut file| file.write_all(&agent.bytes));
        let copied = written
            .map_err(|why| format!("writing the agent to {}: {why}", local.display()))
            .and_then(|()| self.sftp(&local));
        let _ = std::fs::remove_file(&local);
        copied
    }

    /// Runs sftp with the commands that keep LOCAL as the agent over there,
    /// and returns why it failed: its errors, when it did not exit with 0.
    fn sftp(&self, local: &Path) -> Result<(), String> {
        let program = sftp_program(&self.settings.program);
        let arguments = sftp_arguments(&self.host, self.settings.batch, &self.settings.options);
        let (mut input, mut output, mut errors) =
            self.start(&program, arguments, self.askpass())?;
        let commands = sftp_commands(VERSION, &local.to_string_lossy());
        let written = input.write_all(commands.as_bytes());
        drop(input);
        let _ = output.read_to_end(&mut Vec::new());
        let mut said = Vec::new();
        let _ = errors.read_to_end(&mut said);
        let status = process::reap(&self.program).map_err(|why| why.to_string())?;
        if status != process::Ended::Exited(0) || written.is_err() {
            let errors = String::from_utf8_lossy(&said);
            self.forget_refused_password(&errors);
            return Err(format!(
                "{program} could not copy the agent to {}: {}",
                self.host,
                errors.trim()
            ));
        }
        Ok(())
    }

    /// Returns the agent for SYSTEM and MACHINE, as `std::env::consts` names
    /// them, by its [`agent_name`]: in the table the executable carries;
    /// else in the directory of the agents, under that name; else, for this
    /// machine's own, next to the editor's executable. When there is none,
    /// the error says how to build it and where to put it.
    fn agent(&self, system: &str, machine: &str) -> Result<Agent, String> {
        let name = agent_name(system, machine);
        let carried = EMBEDDED.get().copied().unwrap_or_default();
        if let Some((_, bytes)) = carried.iter().find(|(of, _)| *of == name) {
            return Ok(Agent {
                hash: hash_of(bytes),
                bytes: bytes.to_vec(),
            });
        }
        let kept = self
            .settings
            .agents
            .as_ref()
            .map(|agents| agents.join(&name).join(AGENT));
        let beside = (system == std::env::consts::OS && machine == std::env::consts::ARCH)
            .then(std::env::current_exe)
            .and_then(Result::ok)
            .and_then(|executable| Some(executable.parent()?.join(AGENT)));
        for place in kept.iter().chain(beside.iter()) {
            if let Ok(bytes) = std::fs::read(place) {
                return Ok(Agent {
                    hash: hash_of(&bytes),
                    bytes,
                });
            }
        }
        let target = match system {
            "linux" => format!("{machine}-unknown-linux-musl"),
            "macos" => format!("{machine}-apple-darwin"),
            other => format!("{machine}-unknown-{other}"),
        };
        let into = kept.map_or_else(
            || format!("remote-agent-directory, under {name}/"),
            |path| path.display().to_string(),
        );
        Err(format!(
            "no agent for {system} {machine}: build it with `cargo build --release -p \
             rsedit-agent --target {target}` and copy it to {into}"
        ))
    }
}

/// Returns the name of the agent for SYSTEM and MACHINE, as
/// `std::env::consts` names them, in the table the executable carries and in
/// the directory of the agents: `SYSTEM-MACHINE`, but `macos-universal` for
/// every Mac, arm64 or x86_64, whose two architectures are in one file.
pub(crate) fn agent_name(system: &str, machine: &str) -> String {
    match system {
        "macos" => "macos-universal".into(),
        _ => format!("{system}-{machine}"),
    }
}

/// Returns the FNV-1a hash of BYTES, 64 bits in sixteen hex digits: what an
/// agent's hello says of its executable.
pub(crate) fn hash_of(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("{hash:016x}")
}

/// Sends AGENT to the agent INPUT leads to, to run in its place: an
/// `Install` and the bytes in its `Part`s.
fn install(input: &mut impl Write, agent: &Agent) -> Result<(), WireError> {
    let mut w = Writer::new();
    w.u8(Op::Install.code());
    Install {
        length: agent.bytes.len() as u64,
        hash: agent.hash.clone(),
    }
    .write(&mut w);
    let request = Frame {
        kind: Kind::Request,
        number: INSTALL,
        body: w.into_bytes(),
    };
    write_frame(input, &request)?;
    for piece in agent.bytes.chunks(PIECE) {
        let part = Frame {
            kind: Kind::Part,
            number: INSTALL,
            body: piece.to_vec(),
        };
        write_frame(input, &part)?;
    }
    Ok(())
}

/// Reads from OUTPUT, after an `Install`, until the hello of the agent run in
/// the place of the one that read it: a `Ping` has its `Pong` on INPUT, a
/// `Fail` is the error.
fn next_hello(input: &mut impl Write, output: &mut impl Read) -> Result<Frame<Kind>, String> {
    loop {
        match read_frame::<Kind>(output) {
            Ok(Some(frame)) => match frame.kind {
                Kind::Hello => return Ok(frame),
                Kind::Fail => {
                    let failure = Reader::new(&frame.body).failure();
                    return Err(format!(
                        "the agent was not replaced: {}",
                        failure.map_or_else(|why| why.to_string(), |failure| failure.message)
                    ));
                }
                Kind::Ping => {
                    let pong = Frame {
                        kind: Kind::Pong,
                        ..frame
                    };
                    write_frame(input, &pong).map_err(|why| format!("writing the agent: {why}"))?;
                }
                _ => {}
            },
            Ok(None) => return Err("the agent ended while it was replaced".into()),
            Err(why) => return Err(format!("reading the agent: {why}")),
        }
    }
}
