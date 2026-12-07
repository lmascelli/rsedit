//! What ssh is told to reach the other end of a wire, and what comes back
//! before its first frame: the command line, the script that finds the
//! program to run on the other machine or asks for it, or the command for a
//! Windows machine's cmd and the sftp that copies it the agent, and the text
//! a login shell prints first, skipped; and the machine `ssh -G` says a name
//! reaches. The agent's connection and the screen's bridge share it.
//!
//! Design: `doc/architettura-editor.typ, <remoto-connessione>`.
use super::HEADER;
use std::io::{self, ErrorKind, Read, Write};

/// The options every connection gives ssh, before the user's: no terminal,
/// no escape character, the user's master used and none made, no
/// forwarding, X's and the key agent's included, and a connection that says
/// nothing closed after 45 s.
pub const SSH_OPTIONS: [&str; 15] = [
    "-T",
    "-e",
    "none",
    "-o",
    "ControlMaster=no",
    "-o",
    "ClearAllForwardings=yes",
    "-o",
    "ForwardX11=no",
    "-o",
    "ForwardAgent=no",
    "-o",
    "ServerAliveInterval=15",
    "-o",
    "ServerAliveCountMax=3",
];

/// The most text taken before the greeting: what a login shell prints on
/// its way, a `.bashrc` that writes even without a terminal.
pub const MAX_PREAMBLE: usize = 64 * 1024;

/// The type of the first frame of either protocol, the agent's and the
/// screen's: the hello, numbered 0.
pub(crate) const HELLO: u8 = 1;

/// A machine as a remote name gives it, `[USER@]HOST[#PORT]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshHost {
    pub user: Option<String>,
    /// The host as `~/.ssh/config` or the network names it: an IPv6 address
    /// without its brackets.
    pub host: String,
    pub port: Option<u16>,
}

impl SshHost {
    /// Returns the machine TEXT names, `[USER@]HOST[#PORT]`, an IPv6 address
    /// between brackets; an error says why it names none. A host or a user
    /// that starts with `-` is refused: ssh would read it as an option.
    pub fn parse(text: &str) -> Result<SshHost, String> {
        let refused = |why: &str| format!("{text} names no machine, [USER@]HOST[#PORT]: {why}");
        let (user, rest) = match text.rsplit_once('@') {
            Some((user, rest)) => (Some(user), rest),
            None => (None, text),
        };
        let (host, port) = match rest.rsplit_once('#') {
            Some((host, port)) => {
                let port = port.parse::<u16>().ok().filter(|port| *port != 0);
                (
                    host,
                    Some(port.ok_or_else(|| refused("a port is 1 to 65535"))?),
                )
            }
            None => (rest, None),
        };
        let host = host
            .strip_prefix('[')
            .and_then(|host| host.strip_suffix(']'))
            .unwrap_or(host);
        if host.is_empty() || user.is_some_and(str::is_empty) {
            return Err(refused("a name is empty"));
        }
        if host.starts_with('-') || user.is_some_and(|user| user.starts_with('-')) {
            return Err(refused("a name starts with -"));
        }
        Ok(SshHost {
            user: user.map(str::to_owned),
            host: host.to_owned(),
            port,
        })
    }
}

impl std::fmt::Display for SshHost {
    /// Writes the machine as [`SshHost::parse`] reads it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(user) = &self.user {
            write!(f, "{user}@")?;
        }
        if self.host.contains(':') {
            write!(f, "[{}]", self.host)?;
        } else {
            write!(f, "{}", self.host)?;
        }
        if let Some(port) = self.port {
            write!(f, "#{port}")?;
        }
        Ok(())
    }
}

/// Returns the arguments of ssh that run COMMAND on HOST, the program's name
/// left out: `SSH_OPTIONS`, `BatchMode=yes` when BATCH, where nobody can
/// answer a question, the user and the port of HOST, EXTRA, the user's own
/// options, and the host and COMMAND, which ssh gives to the login shell
/// over there.
pub fn ssh_arguments(host: &SshHost, batch: bool, extra: &[String], command: &str) -> Vec<String> {
    let mut arguments: Vec<String> = SSH_OPTIONS
        .iter()
        .map(|option| option.to_string())
        .collect();
    if batch {
        arguments.extend(["-o".into(), "BatchMode=yes".into()]);
    }
    if let Some(user) = &host.user {
        arguments.extend(["-l".into(), user.clone()]);
    }
    if let Some(port) = host.port {
        arguments.extend(["-p".into(), port.to_string()]);
    }
    arguments.extend(extra.iter().cloned());
    arguments.extend([host.host.clone(), command.into()]);
    arguments
}

/// Returns the command that has `sh` run SCRIPT, for a login shell that may
/// not be `sh`: SCRIPT between `'`, each `'` in it closed and written `\'`.
pub fn sh_c(script: &str) -> String {
    format!("sh -c '{}'", script.replace('\'', r"'\''"))
}

/// Returns the POSIX script, one line, that runs NAME with ARGUMENTS on the
/// other machine: the first of FOUND, words of `sh` that may name it, that
/// is an executable file, else the copy in DIR. When there is none it writes
/// `RSEDIT-NEED SYSTEM MACHINE`, as `uname -s` and `uname -m` say, reads a
/// line with a length and then that many bytes, keeps them as the copy,
/// through a temporary and `mv`, and runs it; `RSEDIT-FAILED` when that
/// fails. `read` takes the line a byte at a time and `dd bs=1` exactly the
/// bytes: what follows reaches the program intact. DIR, NAME and ARGUMENTS
/// go as they are.
pub fn script(found: &[&str], dir: &str, name: &str, arguments: &[&str]) -> String {
    let found: String = found.iter().map(|word| format!("\"{word}\" ")).collect();
    let arguments: String = arguments.iter().map(|word| format!(" {word}")).collect();
    format!(
        "d={dir}; a=$d/{name}; \
         for p in {found}\"$a\"; do [ -f \"$p\" ] && [ -x \"$p\" ] && exec \"$p\"{arguments}; done; \
         printf \"RSEDIT-NEED %s %s\\n\" \"$(uname -s)\" \"$(uname -m)\"; \
         mkdir -p \"$d\" && t=$a.$$ && IFS= read -r n && \
         dd bs=1 count=\"$n\" of=\"$t\" 2>/dev/null && \
         chmod 700 \"$t\" && mv \"$t\" \"$a\" && exec \"$a\"{arguments}; \
         echo RSEDIT-FAILED; exit 1"
    )
}

/// Returns the script that runs `rsedit --attach-stdio SESSION` on the
/// other machine: the rsedit of the `PATH`, of `~/.local/bin` or of
/// `~/.cargo/bin`, else the copy of VERSION in the cache directory,
/// `${XDG_CACHE_HOME:-$HOME/.cache}/rsedit/server/VERSION`. SESSION and
/// VERSION are letters, digits, `-`, `_` and `.`.
pub fn attach_script(version: &str, session: &str) -> String {
    script(
        &[
            "$(command -v rsedit)",
            "$HOME/.local/bin/rsedit",
            "$HOME/.cargo/bin/rsedit",
        ],
        &format!("${{XDG_CACHE_HOME:-$HOME/.cache}}/rsedit/server/{version}"),
        "rsedit",
        &["--attach-stdio", session],
    )
}

/// Returns the script that runs the agent on the other machine: the copy of
/// VERSION in the cache directory,
/// `${XDG_CACHE_HOME:-$HOME/.cache}/rsedit/agent/VERSION/rsedit-agent`, and
/// none other. VERSION is letters, digits, `-`, `_` and `.`.
pub fn agent_script(version: &str) -> String {
    agent_script_under("${XDG_CACHE_HOME:-$HOME/.cache}", version)
}

/// Returns the script that runs the agent as [`agent_script`] does, but kept
/// under BASE, a word of `sh`, in place of the cache directory:
/// `BASE/rsedit/agent/VERSION/rsedit-agent`.
fn agent_script_under(base: &str, version: &str) -> String {
    script(
        &[],
        &format!("{base}/rsedit/agent/{version}"),
        "rsedit-agent",
        &[],
    )
}

/// Returns the script that runs the agent as [`agent_script`] does, but kept
/// in DIRECTORY of the other machine in place of the cache directory, as
/// `DIRECTORY/rsedit/agent/VERSION/rsedit-agent`: for a machine whose home
/// may not run programs. DIRECTORY is taken as it is written, but a `~` or a
/// `~/` at its start, which is the home over there.
pub fn agent_script_in(directory: &str, version: &str) -> String {
    agent_script_under(&sh_directory(directory), version)
}

/// Returns DIRECTORY as a word of `sh` that means it as written: between
/// `'`, each `'` in it closed and written `\'`; a `~` at its start, alone or
/// before a `/`, is the home, `"$HOME"`.
fn sh_directory(directory: &str) -> String {
    let quoted = |text: &str| format!("'{}'", text.replace('\'', r"'\''"));
    match directory.strip_prefix('~') {
        Some("") => "\"$HOME\"".into(),
        Some(rest) if rest.starts_with('/') => format!("\"$HOME\"{}", quoted(rest)),
        _ => quoted(directory),
    }
}

/// The shell OpenSSH uses to start remote commands on Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowsShell {
    Cmd,
    PowerShell,
}

impl WindowsShell {
    pub(crate) fn from_errors(errors: &str) -> Option<Self> {
        if errors.contains("The term 'sh' is not recognized")
            || errors.contains("MissingOpenParenthesisInIfStatement")
            || errors.contains("Missing '(' after 'if' in if statement")
            || (errors.contains("CommandNotFoundException")
                && errors.lines().any(|line| {
                    line.contains("The term 'sh'") || line.trim_start().starts_with("+ sh -c ")
                }))
        {
            Some(Self::PowerShell)
        } else if errors.lines().any(|line| line.starts_with("'sh' is not recognized")) {
            Some(Self::Cmd)
        } else {
            None
        }
    }

    pub(crate) fn setting(self) -> &'static str {
        match self {
            Self::Cmd => "windows",
            Self::PowerShell => "powershell",
        }
    }

    pub(crate) fn agent_command(self, version: &str) -> String {
        match self {
            Self::Cmd => windows_agent_command(version),
            Self::PowerShell => {
                // Let the agent inherit the SSH handles directly. PowerShell's
                // native command pipeline can decode or re-encode its bytes.
                format!(
                    "$ErrorActionPreference = 'Stop'; \
                     $agent = Join-Path $env:LOCALAPPDATA 'rsedit\\agent\\{version}\\rsedit-agent.exe'; \
                     if (Test-Path -LiteralPath $agent -PathType Leaf) {{ \
                     $start = New-Object System.Diagnostics.ProcessStartInfo; \
                     $start.FileName = $agent; $start.UseShellExecute = $false; \
                     $process = [System.Diagnostics.Process]::Start($start); \
                     $process.WaitForExit(); exit $process.ExitCode \
                     }} else {{ [Console]::WriteLine('RSEDIT-NEED windows ' + $env:PROCESSOR_ARCHITECTURE) }}"
                )
            }
        }
    }
}

/// Returns the command, for cmd, that runs the agent of VERSION on a Windows
/// machine: `%LOCALAPPDATA%\rsedit\agent\VERSION\rsedit-agent.exe` when it is
/// there, the command itself, with the channel's input and output; else
/// `RSEDIT-NEED windows ARCH`, as `%PROCESSOR_ARCHITECTURE%` says, and
/// nothing read: [`sftp_commands`] copy the agent in a connection of its own.
/// VERSION is letters, digits, `-`, `_` and `.`.
fn windows_agent_command(version: &str) -> String {
    let agent = format!("\"%LOCALAPPDATA%\\rsedit\\agent\\{version}\\rsedit-agent.exe\"");
    format!("if exist {agent} ({agent}) else (echo RSEDIT-NEED windows %PROCESSOR_ARCHITECTURE%)")
}

/// Returns the sftp that goes with PROGRAM, the ssh of the settings: the one
/// beside it when its name is `ssh` or `ssh.exe`, else `sftp`, from the
/// `PATH`.
pub fn sftp_program(program: &str) -> String {
    let path = std::path::Path::new(program);
    match path.file_name().and_then(|name| name.to_str()) {
        Some("ssh") => path.with_file_name("sftp").display().to_string(),
        Some("ssh.exe") => path.with_file_name("sftp.exe").display().to_string(),
        _ => "sftp".into(),
    }
}

/// Returns the arguments of sftp that reach HOST as [`ssh_arguments`] does:
/// the options of [`SSH_OPTIONS`] sftp takes, `BatchMode=yes` when BATCH,
/// the user and the port, EXTRA, the user's own options, and the host. Its
/// commands come on its input.
pub fn sftp_arguments(host: &SshHost, batch: bool, extra: &[String]) -> Vec<String> {
    let mut arguments: Vec<String> = SSH_OPTIONS[3..]
        .iter()
        .map(|option| option.to_string())
        .collect();
    if batch {
        arguments.extend(["-o".into(), "BatchMode=yes".into()]);
    }
    if let Some(user) = &host.user {
        arguments.extend(["-o".into(), format!("User={user}")]);
    }
    if let Some(port) = host.port {
        arguments.extend(["-P".into(), port.to_string()]);
    }
    arguments.extend(extra.iter().cloned());
    arguments.push(if host.host.contains(':') {
        format!("[{}]", host.host)
    } else {
        host.host.clone()
    });
    arguments
}

/// Returns the commands that have sftp keep LOCAL, the agent, as
/// `AppData/Local/rsedit/agent/VERSION/rsedit-agent.exe` in the home of a
/// Windows machine, where [`windows_agent_command`] looks: the directories
/// made where they are missing, and the agent put under another name and
/// then renamed, so that a copy cut short is never run.
pub fn sftp_commands(version: &str, local: &str) -> String {
    let dir = format!("AppData/Local/rsedit/agent/{version}");
    let local = local.replace('\\', r"\\").replace('"', "\\\"");
    format!(
        "-mkdir AppData/Local/rsedit\n\
         -mkdir AppData/Local/rsedit/agent\n\
         -mkdir {dir}\n\
         put \"{local}\" {dir}/rsedit-agent.exe.part\n\
         rename {dir}/rsedit-agent.exe.part {dir}/rsedit-agent.exe\n"
    )
}

/// Returns the arguments of `ssh -G`, which prints the configuration ssh
/// would use for HOST, and connects nowhere: the user and the port of HOST,
/// and EXTRA, the user's own options, as [`ssh_arguments`] gives them.
pub fn config_arguments(host: &SshHost, extra: &[String]) -> Vec<String> {
    let mut arguments = vec!["-G".to_string()];
    if let Some(user) = &host.user {
        arguments.extend(["-l".into(), user.clone()]);
    }
    if let Some(port) = host.port {
        arguments.extend(["-p".into(), port.to_string()]);
    }
    arguments.extend(extra.iter().cloned());
    arguments.push(host.host.clone());
    arguments
}

/// Returns the machine that TEXT, what `ssh -G` printed, says ssh reaches:
/// its `user`, `hostname` and `port` lines. `None` when one is missing.
pub fn read_config(text: &str) -> Option<SshHost> {
    let value = |key: &str| {
        text.lines().find_map(|line| {
            let (name, value) = line.split_once(' ')?;
            (name == key).then(|| value.trim().to_string())
        })
    };
    Some(SshHost {
        user: Some(value("user")?),
        host: value("hostname")?,
        port: Some(value("port")?.parse().ok()?),
    })
}

/// What comes first on a connection, past the text before it.
#[derive(Debug, PartialEq, Eq)]
pub enum Greeting {
    /// `RSEDIT-NEED`: the program is not there. The system and the
    /// architecture of the machine, as `std::env::consts` names them:
    /// `Darwin` is `macos`, `arm64` is `aarch64`.
    Need(String, String),
    /// `RSEDIT-FAILED`: the program sent could not be kept or run.
    Failed,
    /// The first `HEADER` bytes of the hello's frame: what reads the frame
    /// reads them first.
    Hello([u8; HEADER]),
}

/// Why no greeting came.
#[derive(Debug)]
pub enum Unheard {
    /// The connection ended first.
    Ended,
    /// [`MAX_PREAMBLE`] bytes of text came, and no greeting.
    TooLong,
    Io(io::Error),
}

/// Reads INPUT up to the first line, or end of a line, `RSEDIT-NEED SYSTEM
/// MACHINE` or `RSEDIT-FAILED`, or to the header of the hello's frame,
/// wherever it starts, and returns it; the
/// text before it goes to SKIPPED. A byte at a time, so that nothing after it
/// is read. Text has no null byte, and the header of the hello ends with the
/// last byte of its length, null, its type and its number, four null bytes.
pub fn read_greeting(input: &mut impl Read, skipped: &mut Vec<u8>) -> Result<Greeting, Unheard> {
    let hello = [0, HELLO, 0, 0, 0, 0];
    let mut read = Vec::new();
    let mut line = 0;
    loop {
        if read.len() > MAX_PREAMBLE + HEADER {
            skipped.extend(read);
            return Err(Unheard::TooLong);
        }
        let mut byte = [0];
        match input.read(&mut byte) {
            Ok(0) => {
                skipped.extend(read);
                return Err(Unheard::Ended);
            }
            Ok(_) => read.push(byte[0]),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => {
                skipped.extend(read);
                return Err(Unheard::Io(e));
            }
        }
        if read.len() >= HEADER && read.ends_with(&hello) {
            let start = read.len() - HEADER;
            let mut header = [0; HEADER];
            header.copy_from_slice(&read[start..]);
            read.truncate(start);
            skipped.extend(read);
            return Ok(Greeting::Hello(header));
        }
        if byte[0] == b'\n' {
            // After text that did not end its line, too.
            let mark = b"RSEDIT-";
            if let Some(at) = read[line..]
                .windows(mark.len())
                .position(|seen| seen == mark)
            {
                let text = String::from_utf8_lossy(&read[line + at..]).into_owned();
                let greeting = match text.split_whitespace().collect::<Vec<_>>()[..] {
                    ["RSEDIT-NEED", system, machine] => Some(need(system, machine)),
                    ["RSEDIT-FAILED"] => Some(Greeting::Failed),
                    _ => None,
                };
                if let Some(greeting) = greeting {
                    read.truncate(line + at);
                    skipped.extend(read);
                    return Ok(greeting);
                }
            }
            line = read.len();
        }
    }
}

/// Returns the `Need` of SYSTEM and MACHINE, as `uname -s` and `uname -m`
/// say them, or `%PROCESSOR_ARCHITECTURE%` on Windows, named as
/// `std::env::consts` names them.
fn need(system: &str, machine: &str) -> Greeting {
    let system = match system {
        "Darwin" => "macos".into(),
        other => other.to_lowercase(),
    };
    let machine = match machine {
        "arm64" | "ARM64" => "aarch64".into(),
        "amd64" | "AMD64" => "x86_64".into(),
        other => other.into(),
    };
    Greeting::Need(system, machine)
}

/// Writes PROGRAM to INPUT, the standard input of the script that asked for
/// it with `RSEDIT-NEED`: its length on a line, then its bytes.
pub fn send_program(input: &mut impl Write, program: &[u8]) -> io::Result<()> {
    writeln!(input, "{}", program.len())?;
    input.write_all(program)?;
    input.flush()
}
