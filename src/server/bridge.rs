//! The bridge, `rsedit --attach-stdio NAME`: what ssh runs on the machine of
//! the session NAME for a client on another, the bytes passed between its
//! standard input and output and the session's socket; a session that is
//! not running is started first. Unix only.
//!
//! Design: `doc/architettura-editor.typ, <remoto-schermo>`.
use rsedit_core::{AppDir, DirOptions, app_dir, in_own_session};
use std::io::{ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long a session the bridge starts has to listen: its login shell, and
/// then the socket bound before the editor is built.
const START_WAIT: Duration = Duration::from_secs(10);

/// How often the bridge looks for the socket of the session it started.
const START_POLL: Duration = Duration::from_millis(20);

/// Passes the standard input and output to the session NAME, started first
/// when it is not running, until the session closes the connection.
pub fn attach_stdio_main(name: &str) -> Result<(), Box<dyn std::error::Error>> {
    let dir = app_dir(DirOptions {
        dir: AppDir::Runtime,
        create: true,
    })
    .map_err(|why| format!("rsedit has nowhere for its sessions: {why}"))?;
    attach_stdio(&dir, name, std::io::stdin(), std::io::stdout(), || {
        start_server(name)
    })?;
    Ok(())
}

/// Passes what comes on INPUT to the session NAME, whose socket is in DIR,
/// and what it sends to OUTPUT, until the session closes the connection. The
/// end of INPUT closes the connection's writing half: for the session, the
/// client left. When nobody listens there, START starts the session, which
/// has `START_WAIT` to.
pub fn attach_stdio(
    dir: &Path,
    name: &str,
    mut input: impl Read + Send + 'static,
    mut output: impl Write,
    start: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let path = dir.join(name);
    let stream = match UnixStream::connect(&path) {
        Ok(stream) => stream,
        Err(why)
            if matches!(
                why.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            ) =>
        {
            start()?;
            started(&path, name)?
        }
        Err(why) => return Err(format!("rsedit cannot reach the session {name}: {why}")),
    };
    let mut to_session = stream
        .try_clone()
        .map_err(|why| format!("rsedit cannot reach the session {name}: {why}"))?;
    std::thread::Builder::new()
        .name("bridge input".into())
        .spawn(move || {
            let _ = std::io::copy(&mut input, &mut to_session);
            let _ = to_session.shutdown(Shutdown::Write);
        })
        .map_err(|why| format!("rsedit cannot start the bridge: {why}"))?;
    let mut from_session = stream;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = match from_session.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(read) => read,
            Err(why) if why.kind() == ErrorKind::Interrupted => continue,
            Err(why) => return Err(format!("the session {name} broke off: {why}")),
        };
        // Written at once: what holds it back holds a snapshot back.
        let written = output
            .write_all(&buffer[..read])
            .and_then(|()| output.flush());
        if written.is_err() {
            // The client is gone: the session is told.
            let _ = from_session.shutdown(Shutdown::Both);
            return Ok(());
        }
    }
}

/// Connects to the socket at PATH once the session NAME listens there,
/// within `START_WAIT`.
fn started(path: &Path, name: &str) -> Result<UnixStream, String> {
    let deadline = Instant::now() + START_WAIT;
    loop {
        match UnixStream::connect(path) {
            Ok(stream) => return Ok(stream),
            Err(_) if Instant::now() < deadline => std::thread::sleep(START_POLL),
            Err(why) => {
                return Err(format!(
                    "the session {name} did not start in {} s: {why}",
                    START_WAIT.as_secs()
                ));
            }
        }
    }
}

/// Starts `rsedit --server NAME`, this executable, from a login shell,
/// `$SHELL -l -i -c`, for the environment of a terminal, as the agent asks
/// for its own. In a session of its own, which outlives ssh's, and with
/// none of the bridge's standard streams: ssh does not close while something
/// holds one open.
fn start_server(name: &str) -> Result<(), String> {
    let program =
        std::env::current_exe().map_err(|why| format!("rsedit cannot find itself: {why}"))?;
    let program = program.to_str().ok_or("rsedit's path is not UTF-8")?;
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| "/bin/sh".into());
    let mut command = Command::new(&shell);
    command
        .args(["-l", "-i", "-c"])
        .arg(format!(
            "exec '{}' --server {name}",
            program.replace('\'', r"'\''")
        ))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    in_own_session(&mut command);
    command
        .spawn()
        .map(drop)
        .map_err(|why| format!("rsedit cannot start the session {name} with {shell}: {why}"))
}
