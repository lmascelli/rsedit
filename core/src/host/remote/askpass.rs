//! The questions ssh asks -- a password, a passphrase, whether to trust a
//! host's key -- brought to the editor: ssh runs the editor's executable as
//! its `SSH_ASKPASS`, which hands the question over a socket in the runtime
//! directory to the thread `askpass`, and prints the answer it is given.
//!
//! Design: `doc/architettura-editor.typ, <remoto-askpass>`.
#[cfg(unix)]
use super::connection::Body;
use crate::host::local::Variables;
#[cfg(unix)]
use crate::work::Stop;
#[cfg(unix)]
use std::io::Read;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The variable that makes the executable the helper: the socket it asks on.
pub const ASKPASS: &str = "RSEDIT_ASKPASS";

/// The variable that says which machine asks, as `USER@HOST`.
pub(crate) const ASKPASS_FOR: &str = "RSEDIT_ASKPASS_FOR";

/// The name of the thread that takes the questions.
#[cfg(unix)]
pub(crate) const THREAD: &str = "askpass";

/// What `DISPLAY` is set to when it is not set: an OpenSSH before 8.4 asks
/// through the helper only with one. It names no display, and `ForwardX11=no`
/// keeps ssh from looking for it.
const DISPLAY: &str = "rsedit-askpass:0";

/// How long the thread waits for a helper's question: a helper writes it at
/// once, and one that does not is dropped.
#[cfg(unix)]
const READ_TIMEOUT: Duration = Duration::from_secs(5);

/// What a question asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A password, a passphrase, a code: read where it is not shown.
    Secret,
    /// Whether to go on -- the key of a host not known yet, a confirmation:
    /// a yes, in clear, or a refusal.
    YesNo,
    /// Something to be told, with no answer: `SSH_ASKPASS_PROMPT=none`.
    Message,
}

/// Returns what QUESTION asks for, PROMPT being `SSH_ASKPASS_PROMPT`. OpenSSH
/// sets it only for a confirmation and a notice, so the key of a host is
/// known by its text, and anything else is a secret.
pub(crate) fn classify(question: &str, prompt: &str) -> Kind {
    match prompt {
        "none" => Kind::Message,
        "confirm" => Kind::YesNo,
        _ if question.trim_end().ends_with("(yes/no/[fingerprint])?")
            || question.starts_with("Please type 'yes', 'no' or the fingerprint") =>
        {
            Kind::YesNo
        }
        _ => Kind::Secret,
    }
}

/// Returns the key MACHINE's password is cached under, `ssh:USER@HOST`, when
/// QUESTION asks for a password: never for a passphrase or a one-time code.
pub(crate) fn cache_key(question: &str, machine: &str) -> Option<String> {
    (question.ends_with("password: ") && !machine.is_empty()).then(|| format!("ssh:{machine}"))
}

/// A question a helper has asked, and the way back to it. Dropped without an
/// answer, it is refused.
pub(crate) struct Question {
    /// Which machine asks, `USER@HOST`.
    pub(crate) machine: String,
    pub(crate) text: String,
    pub(crate) kind: Kind,
    reply: Option<Box<dyn Write + Send>>,
}

impl Question {
    /// Returns the question MACHINE asks with TEXT, of KIND, answered on
    /// REPLY.
    pub(crate) fn new(
        machine: &str,
        text: &str,
        kind: Kind,
        reply: Box<dyn Write + Send>,
    ) -> Question {
        Question {
            machine: machine.to_string(),
            text: text.to_string(),
            kind,
            reply: Some(reply),
        }
    }

    /// Hands ANSWER to the helper, which prints it for ssh; returns whether
    /// it went.
    pub(crate) fn answer(mut self, answer: &[u8]) -> bool {
        self.send(Some(answer))
    }

    /// Refuses the question: the helper ends with 1, and ssh tries another
    /// way in, or gives up.
    pub(crate) fn refuse(mut self) {
        self.send(None);
    }

    fn send(&mut self, answer: Option<&[u8]>) -> bool {
        let Some(mut reply) = self.reply.take() else {
            return false;
        };
        let written = match answer {
            Some(answer) => reply
                .write_all(&[1])
                .and_then(|()| reply.write_all(answer)),
            None => reply.write_all(&[0]),
        };
        written.and_then(|()| reply.flush()).is_ok()
    }
}

impl Drop for Question {
    fn drop(&mut self) {
        self.send(None);
    }
}

/// Returns the variables ssh is given for its questions to come to SOCKET,
/// as MACHINE's: this executable as `SSH_ASKPASS`, asked even with no
/// display, and a `DISPLAY` when there is none.
pub(crate) fn variables(socket: &Path, machine: &str) -> io::Result<Variables> {
    let helper = std::env::current_exe()?;
    let mut variables: Variables = vec![
        (
            "SSH_ASKPASS".into(),
            Some(helper.to_string_lossy().into_owned()),
        ),
        ("SSH_ASKPASS_REQUIRE".into(), Some("force".into())),
        (ASKPASS.into(), Some(socket.to_string_lossy().into_owned())),
        (ASKPASS_FOR.into(), Some(machine.to_string())),
    ];
    if std::env::var_os("DISPLAY").is_none_or(|display| display.is_empty()) {
        variables.push(("DISPLAY".into(), Some(DISPLAY.into())));
    }
    Ok(variables)
}

/// What the helper writes: MACHINE, PROMPT and QUESTION, each but the last
/// followed by a NUL.
#[cfg(unix)]
fn request(machine: &str, prompt: &str, question: &str) -> Vec<u8> {
    [machine, "\0", prompt, "\0", question].concat().into_bytes()
}

/// Reads REQUEST back: the machine, the prompt and the question.
#[cfg(unix)]
fn read_request(request: &[u8]) -> Option<(String, String, String)> {
    let text = String::from_utf8_lossy(request);
    let mut fields = text.splitn(3, '\0');
    let machine = fields.next()?.to_string();
    let prompt = fields.next()?.to_string();
    let question = fields.next()?.to_string();
    Some((machine, prompt, question))
}

/// The socket the helpers ask on, `askpass-PID` in the runtime directory.
#[cfg(unix)]
pub(crate) struct Bridge {
    path: PathBuf,
}

#[cfg(unix)]
impl Bridge {
    /// Listens on `askpass-PID` in DIRECTORY, which must be the user's alone,
    /// and starts the thread `askpass` with SPAWN: it hands ASK each question
    /// a helper asks. One left there by a process of the same number that is
    /// gone is replaced. The thread removes the socket when it is stopped.
    pub(crate) fn start(
        directory: &Path,
        spawn: &dyn Fn(&str, Body) -> bool,
        ask: impl Fn(Question) + Send + 'static,
    ) -> io::Result<Bridge> {
        use std::os::unix::net::{UnixListener, UnixStream};
        let path = directory.join(format!("askpass-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        let socket = path.clone();
        let body: Body = Box::new(move |stop: &Stop| {
            // A stop wakes the `accept` up: a connection of its own.
            let woken = socket.clone();
            stop.on_cancel(move || {
                let _ = UnixStream::connect(&woken);
            });
            listening(&listener, &ask, stop);
            let _ = std::fs::remove_file(&socket);
        });
        if !spawn(THREAD, body) {
            let _ = std::fs::remove_file(&path);
            return Err(io::Error::other(format!("no thread for {THREAD}")));
        }
        Ok(Bridge { path })
    }

    /// The socket's path: what `SSH_ASKPASS`'s helper is told.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

/// The body of the thread `askpass`: takes each helper's question and hands
/// it to ASK, until it is stopped.
#[cfg(unix)]
fn listening(
    listener: &std::os::unix::net::UnixListener,
    ask: &dyn Fn(Question),
    stop: &Stop,
) {
    for stream in listener.incoming() {
        if stop.is_cancelled() {
            return;
        }
        let Ok(mut stream) = stream else {
            continue;
        };
        let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
        let mut asked = Vec::new();
        if stream.read_to_end(&mut asked).is_err() {
            continue;
        }
        let Some((machine, prompt, text)) = read_request(&asked) else {
            continue;
        };
        let kind = classify(&text, &prompt);
        ask(Question::new(&machine, &text, kind, Box::new(stream)));
    }
}

/// Asks QUESTION on SOCKET, as MACHINE's, PROMPT being `SSH_ASKPASS_PROMPT`:
/// the answer, or `None` when it was refused.
#[cfg(unix)]
pub(crate) fn ask(
    socket: &Path,
    machine: &str,
    prompt: &str,
    question: &str,
) -> io::Result<Option<Vec<u8>>> {
    let mut stream = std::os::unix::net::UnixStream::connect(socket)?;
    stream.write_all(&request(machine, prompt, question))?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply)?;
    if reply.first() == Some(&1) {
        reply.remove(0);
        Ok(Some(reply))
    } else {
        Ok(None)
    }
}

/// Runs the executable as ssh's `SSH_ASKPASS` when `RSEDIT_ASKPASS` names the
/// socket to ask on: asks the question of its first argument there, prints
/// the answer, and returns the status to exit with, 0, or 1 when the
/// question was refused or could not be asked. `None` when the variable is
/// not set: the executable is the editor. It reads nothing from its input,
/// which is ssh's, and so the agent's.
pub fn askpass_helper() -> Option<i32> {
    let socket = std::env::var_os(ASKPASS).filter(|socket| !socket.is_empty())?;
    Some(helping(&PathBuf::from(socket)))
}

#[cfg(unix)]
fn helping(socket: &Path) -> i32 {
    let question = std::env::args_os()
        .nth(1)
        .map(|question| question.to_string_lossy().into_owned())
        .unwrap_or_default();
    let prompt = std::env::var("SSH_ASKPASS_PROMPT").unwrap_or_default();
    let machine = std::env::var(ASKPASS_FOR).unwrap_or_default();
    match ask(socket, &machine, &prompt, &question) {
        Ok(Some(mut answer)) => {
            answer.push(b'\n');
            let mut out = io::stdout().lock();
            let printed = out.write_all(&answer).and_then(|()| out.flush());
            answer.iter_mut().for_each(|byte| *byte = 0);
            if printed.is_ok() { 0 } else { 1 }
        }
        Ok(None) => 1,
        Err(why) => {
            eprintln!("rsedit askpass: {}: {why}", socket.display());
            1
        }
    }
}

#[cfg(not(unix))]
fn helping(_socket: &Path) -> i32 {
    eprintln!("rsedit askpass: Unix only");
    1
}
