//! The login environment: asked once of a login shell, which runs the agent
//! again with `--print-env`, and given to every process the agent starts;
//! what `Env` answers, and `Executables`, the programs of its `PATH`.
//!
//! Design: `doc/architettura-editor.typ, <remoto-agente>`.
use super::hello::bytes_of;
use crate::host::local::{self, Variables};
use crate::wire::Writer;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::sync::OnceLock;

/// What comes before the variables `print_env` writes: what a shell prints
/// before the agent, from its profile, is skipped up to here.
const MARK: &[u8] = b"RSEDIT-ENV\0";

/// The variables of an environment, names and values as they are.
type Environment = Vec<(OsString, OsString)>;

/// The login environment, asked once.
struct Login {
    /// Its variables: the session's, when no login shell gave them.
    variables: Environment,
    /// What a process is given over the session's environment to have this
    /// one: the variables it changes, and those it does not have.
    over: Variables,
}

/// Writes to OUTPUT the environment of this process, for whoever started it
/// to read: `RSEDIT-ENV` and a null byte, then each variable as
/// `NAME=VALUE` and a null byte, as they are. A value may hold any byte but
/// the null one, a new line too. The agent run with `--print-env` does only
/// this, for the login shell its `Env` asks.
pub fn print_env(mut output: impl Write) -> io::Result<()> {
    let mut bytes = MARK.to_vec();
    for (name, value) in std::env::vars_os() {
        bytes.extend(bytes_of(name));
        bytes.push(b'=');
        bytes.extend(bytes_of(value));
        bytes.push(0);
    }
    output.write_all(&bytes)?;
    output.flush()
}

/// Returns the variables `print_env` wrote in BYTES, after what came before
/// its mark; `None` when the mark is not there. Only Unix asks a login shell.
#[cfg_attr(not(any(unix, test)), expect(dead_code))]
pub(crate) fn read_env(bytes: &[u8]) -> Option<Environment> {
    let start = bytes.windows(MARK.len()).position(|seen| seen == MARK)? + MARK.len();
    let variables = bytes[start..]
        .split(|byte| *byte == 0)
        .filter_map(|variable| {
            // A name never starts with its `=`: on Windows `=C:` is a name.
            let equals = 1 + variable.get(1..)?.iter().position(|byte| *byte == b'=')?;
            Some((os_of(&variable[..equals]), os_of(&variable[equals + 1..])))
        })
        .collect();
    Some(variables)
}

/// Returns BYTES as a name or a value of the environment: as they are on
/// Unix, as their text elsewhere.
#[cfg_attr(not(any(unix, test)), expect(dead_code))]
fn os_of(bytes: &[u8]) -> OsString {
    #[cfg(unix)]
    {
        std::os::unix::ffi::OsStringExt::from_vec(bytes.to_vec())
    }
    #[cfg(not(unix))]
    {
        String::from_utf8_lossy(bytes).into_owned().into()
    }
}

/// Returns the login environment, asked of the login shell the first time,
/// and then kept: on Unix, and when the shell does not answer, the session's,
/// with a line on the standard error, the editor's log.
fn login() -> &'static Login {
    static LOGIN: OnceLock<Login> = OnceLock::new();
    LOGIN.get_or_init(|| {
        let session: Environment = std::env::vars_os().collect();
        #[cfg(unix)]
        let variables = unix::ask_login_shell().unwrap_or_else(|why| {
            eprintln!("rsedit-agent: no login environment, the session's instead: {why}");
            session.clone()
        });
        #[cfg(not(unix))]
        let variables = session.clone();
        let login: HashMap<&OsStr, &OsStr> = variables
            .iter()
            .map(|(name, value)| (name.as_os_str(), value.as_os_str()))
            .collect();
        let mut over: Variables = session
            .iter()
            .filter(|(name, _)| !login.contains_key(name.as_os_str()))
            .filter_map(|(name, _)| Some((name.to_str()?.to_owned(), None)))
            .collect();
        let session: HashMap<&OsStr, &OsStr> = session
            .iter()
            .map(|(name, value)| (name.as_os_str(), value.as_os_str()))
            .collect();
        over.extend(
            variables
                .iter()
                .filter(|(name, value)| session.get(name.as_os_str()) != Some(&value.as_os_str()))
                .filter_map(|(name, value)| {
                    Some((name.to_str()?.to_owned(), Some(value.to_str()?.to_owned())))
                }),
        );
        Login { variables, over }
    })
}

/// Returns VARIABLES, those given to a process to start, after what gives it
/// the login environment: of two for the same name, VARIABLES win.
pub(super) fn with_login(variables: Variables) -> Variables {
    login().over.iter().cloned().chain(variables).collect()
}

/// Returns the content of the reply to `Env`: how many variables, and each
/// its name and its value, bytes.
pub(super) fn env() -> Vec<u8> {
    let variables = &login().variables;
    let mut w = Writer::new();
    w.count(variables.len());
    for (name, value) in variables {
        w.bytes(&bytes_of(name.clone()))
            .bytes(&bytes_of(value.clone()));
    }
    w.into_bytes()
}

/// Returns the content of the reply to `Executables`: how many names, and
/// the names, of the programs in the directories of the login `PATH`.
pub(super) fn executables() -> Vec<u8> {
    let path = login()
        .variables
        .iter()
        .find(|(name, _)| name == "PATH")
        .map_or(OsStr::new(""), |(_, value)| value.as_os_str());
    let names = local::executables(path);
    let mut w = Writer::new();
    w.count(names.len());
    for name in &names {
        w.text(name);
    }
    w.into_bytes()
}

#[cfg(unix)]
mod unix {
    use super::{Environment, read_env};
    use crate::host::local::{self, Leads, Spec};
    use crate::host::process;
    use std::io::Read;
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    /// How long the login shell may take to answer.
    const LOGIN_WAIT: Duration = Duration::from_secs(5);

    /// Asks the login shell, `$SHELL -l -i`, for its environment: it runs
    /// this agent again with `--print-env`, in a session of its own, with
    /// nothing on its input, and has `LOGIN_WAIT` to answer, or is killed
    /// with what it started. What it writes on its errors, before the agent,
    /// goes with its output, and `read_env` skips it. An error says why there
    /// is no environment.
    pub(super) fn ask_login_shell() -> Result<Environment, String> {
        let agent = std::env::current_exe().map_err(|why| format!("the agent's path: {why}"))?;
        let agent = agent.to_str().ok_or("the agent's path is not UTF-8")?;
        let shell = std::env::var("SHELL")
            .ok()
            .filter(|shell| !shell.is_empty())
            .unwrap_or_else(|| "/bin/sh".into());
        let script = format!("exec '{}' --print-env", agent.replace('\'', r"'\''"));
        let spec = Spec {
            program: shell.clone(),
            arguments: vec!["-l".into(), "-i".into(), "-c".into(), script],
            directory: ".".into(),
            variables: Vec::new(),
            input: false,
            merged: true,
            leads: Leads::Session,
        };
        let (child, output) = local::spawn(spec).map_err(|why| format!("{shell}: {why}"))?;
        let child: process::Process = Arc::new(Mutex::new(Some(child)));
        let (sender, printed) = mpsc::channel();
        let reading = output.map(|mut output| {
            std::thread::Builder::new()
                .name("agent-login".into())
                .spawn(move || {
                    let mut bytes = Vec::new();
                    let _ = sender.send(output.read_to_end(&mut bytes).map(|_| bytes));
                })
        });
        let printed = match reading {
            Some(Ok(_)) => printed.recv_timeout(LOGIN_WAIT).ok(),
            _ => None,
        };
        let Some(printed) = printed else {
            process::abandon(&child);
            return Err(format!(
                "{shell} did not answer in {} s",
                LOGIN_WAIT.as_secs()
            ));
        };
        let _ = process::reap(&child);
        let bytes = printed.map_err(|why| format!("reading {shell}: {why}"))?;
        read_env(&bytes).ok_or_else(|| format!("{shell} wrote no environment"))
    }
}
