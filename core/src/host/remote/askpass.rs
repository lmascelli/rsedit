//! The questions ssh asks -- a password, a passphrase, whether to trust a
//! host's key -- brought to the editor: ssh runs the editor's executable as
//! its `SSH_ASKPASS`, which hands the question to the thread `askpass` --
//! over a socket in the runtime directory on Unix, over a named pipe on
//! Windows -- and prints the answer it is given.
//!
//! Design: `doc/architettura-editor.typ, <remoto-askpass>`.
#[cfg(any(unix, windows))]
use super::connection::Body;
use crate::host::local::Variables;
#[cfg(any(unix, windows))]
use crate::work::Stop;
#[cfg(any(unix, windows))]
use std::io::Read;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::time::Duration;

/// The variable that makes the executable the helper: the socket it asks on.
pub const ASKPASS: &str = "RSEDIT_ASKPASS";

/// The variable that says which machine asks, as `USER@HOST`.
pub(crate) const ASKPASS_FOR: &str = "RSEDIT_ASKPASS_FOR";

/// The name of the thread that takes the questions.
#[cfg(any(unix, windows))]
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
    (question.ends_with("password: ") && !machine.is_empty()).then(|| password_key(machine))
}

pub(crate) fn password_key(machine: &str) -> String {
    format!("ssh:{machine}")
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
#[cfg(any(unix, windows))]
fn request(machine: &str, prompt: &str, question: &str) -> Vec<u8> {
    [machine, "\0", prompt, "\0", question].concat().into_bytes()
}

/// Reads REQUEST back: the machine, the prompt and the question.
#[cfg(any(unix, windows))]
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

#[cfg(any(unix, windows))]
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

#[cfg(not(any(unix, windows)))]
fn helping(_socket: &Path) -> i32 {
    eprintln!("rsedit askpass: Unix and Windows only");
    1
}

/// The pipe the helpers ask on, `\\.\pipe\rsedit-askpass-PID-NONCE`: the
/// Windows side of [`Bridge`], where there is no runtime directory. The
/// pipe is the user's alone, by its security descriptor, and reached from
/// this machine only.
#[cfg(windows)]
pub(crate) struct Bridge {
    path: PathBuf,
}

#[cfg(windows)]
impl Bridge {
    /// Makes the pipe, its first instance before returning, so that a
    /// helper ssh starts at once finds it, and starts the thread `askpass`
    /// with SPAWN: it hands ASK each question a helper asks. The name ends
    /// with a number nobody can guess, and the first instance must be the
    /// first of its name: nobody else's pipe is taken for this one. The pipe
    /// goes with its last instance, when the thread is stopped.
    pub(crate) fn start(
        spawn: &dyn Fn(&str, Body) -> bool,
        ask: impl Fn(Question) + Send + 'static,
    ) -> io::Result<Bridge> {
        let path = PathBuf::from(format!(
            r"\\.\pipe\rsedit-askpass-{}-{:016x}",
            std::process::id(),
            pipe::nonce()
        ));
        let first = pipe::create(&path, true)?;
        let name = path.clone();
        let body: Body = Box::new(move |stop: &Stop| {
            // A stop wakes the wait for a helper up: a connection of its own.
            let woken = name.clone();
            stop.on_cancel(move || {
                let _ = pipe::open(&woken);
            });
            listening(first, &name, &ask, stop);
        });
        if !spawn(THREAD, body) {
            return Err(io::Error::other(format!("no thread for {THREAD}")));
        }
        Ok(Bridge { path })
    }

    /// The pipe's name: what `SSH_ASKPASS`'s helper is told.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

/// The body of the thread `askpass` on Windows: waits for a helper on
/// INSTANCE, makes the next instance of NAME before taking the question, so
/// that the name is never without one, and hands the question to ASK, until
/// it is stopped. The instance goes with the question, which answers on it.
///
/// A helper's question is read without a deadline, as the socket's is not:
/// only the user's own programs can open the pipe, and the helper writes its
/// question at once.
#[cfg(windows)]
fn listening(mut instance: std::fs::File, name: &Path, ask: &dyn Fn(Question), stop: &Stop) {
    loop {
        let connected = pipe::connect(&instance);
        if stop.is_cancelled() {
            return;
        }
        let next = pipe::create(name, false);
        if connected.is_ok() {
            let mut asked = vec![0; pipe::LARGEST];
            // One message, the whole question: one longer is refused.
            if let Ok(read) = instance.read(&mut asked) {
                asked.truncate(read);
                if let Some((machine, prompt, text)) = read_request(&asked) {
                    let kind = classify(&text, &prompt);
                    ask(Question::new(
                        &machine,
                        &text,
                        kind,
                        Box::new(pipe::Reply(instance)),
                    ));
                }
            }
        }
        match next {
            Ok(next) => instance = next,
            Err(_) => return,
        }
    }
}

/// Asks QUESTION on the pipe PIPE, as MACHINE's, PROMPT being
/// `SSH_ASKPASS_PROMPT`: the answer, or `None` when it was refused. The
/// question is one message; the answer is read to the end of the pipe,
/// which the editor closes once it has written it.
#[cfg(windows)]
pub(crate) fn ask(
    pipe: &Path,
    machine: &str,
    prompt: &str,
    question: &str,
) -> io::Result<Option<Vec<u8>>> {
    let mut stream = pipe::open(pipe)?;
    stream.write_all(&request(machine, prompt, question))?;
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply)?;
    if reply.first() == Some(&1) {
        reply.remove(0);
        Ok(Some(reply))
    } else {
        Ok(None)
    }
}

/// The named pipe of the Windows bridge, through the system's own calls,
/// as the rest of the editor makes them: no crate in between.
#[cfg(windows)]
mod pipe {
    use std::ffi::c_void;
    use std::fs::File;
    use std::io::{self, Write};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::path::Path;
    use std::time::{Duration, Instant};

    /// The longest question read: a message longer than this is refused.
    pub(super) const LARGEST: usize = 64 * 1024;

    /// How long a helper waits for an instance while every one is busy.
    const BUSY_WAIT: Duration = Duration::from_secs(5);

    /// The pipe's security descriptor, in SDDL: a protected DACL whose only
    /// entry gives everything to the owner, the user the editor runs as, and
    /// nothing to anybody else -- not even the reading the default DACL
    /// gives everyone.
    const OWNER_ONLY: &str = "D:P(A;;GA;;;OW)";

    const PIPE_ACCESS_DUPLEX: u32 = 0x0000_0003;
    const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
    const PIPE_TYPE_MESSAGE: u32 = 0x0000_0004;
    const PIPE_READMODE_MESSAGE: u32 = 0x0000_0002;
    const PIPE_REJECT_REMOTE_CLIENTS: u32 = 0x0000_0008;
    const PIPE_UNLIMITED_INSTANCES: u32 = 255;
    const BUFFER: u32 = 4096;
    const SDDL_REVISION_1: u32 = 1;
    const ERROR_PIPE_BUSY: i32 = 231;
    const ERROR_PIPE_CONNECTED: i32 = 535;

    #[repr(C)]
    struct SecurityAttributes {
        length: u32,
        descriptor: *mut c_void,
        inherit: i32,
    }

    unsafe extern "system" {
        fn CreateNamedPipeW(
            name: *const u16,
            open_mode: u32,
            pipe_mode: u32,
            instances: u32,
            out_buffer: u32,
            in_buffer: u32,
            timeout: u32,
            security: *const SecurityAttributes,
        ) -> *mut c_void;
        fn ConnectNamedPipe(pipe: *mut c_void, overlapped: *mut c_void) -> i32;
        fn FlushFileBuffers(file: *mut c_void) -> i32;
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl: *const u16,
            revision: u32,
            descriptor: *mut *mut c_void,
            size: *mut u32,
        ) -> i32;
    }

    fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
        text.encode_wide().chain(Some(0)).collect()
    }

    /// Returns a number nobody can guess, for the pipe's name: the random
    /// keys the standard library gives each `RandomState`.
    pub(super) fn nonce() -> u64 {
        use std::hash::{BuildHasher, Hasher};
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_nanos()),
        );
        hasher.finish()
    }

    /// Makes an instance of the pipe NAME, the user's alone, of messages,
    /// for this machine; FIRST, the first of its name, failing when the name
    /// is somebody else's already.
    pub(super) fn create(name: &Path, first: bool) -> io::Result<File> {
        let sddl = wide(std::ffi::OsStr::new(OWNER_ONLY));
        let mut descriptor: *mut c_void = std::ptr::null_mut();
        // SAFETY: SDDL is a string ending with a NUL; DESCRIPTOR is written
        // by the call, and freed with `LocalFree` below.
        let converted = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        };
        if converted == 0 {
            return Err(io::Error::last_os_error());
        }
        let security = SecurityAttributes {
            length: size_of::<SecurityAttributes>() as u32,
            descriptor,
            inherit: 0,
        };
        let name = wide(name.as_os_str());
        let first = if first {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
        let open_mode = PIPE_ACCESS_DUPLEX | first;
        // SAFETY: NAME ends with a NUL, and SECURITY lives across the call,
        // which copies the descriptor.
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                open_mode,
                PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                BUFFER,
                BUFFER,
                0,
                &security,
            )
        };
        let made = io::Error::last_os_error();
        // SAFETY: allocated by the conversion, and no longer used.
        unsafe { LocalFree(descriptor) };
        // INVALID_HANDLE_VALUE.
        if handle as isize == -1 {
            return Err(made);
        }
        // SAFETY: a handle just made, owned by nobody else.
        Ok(unsafe { File::from_raw_handle(handle) })
    }

    /// Waits for a helper to open INSTANCE: one that opened it before the
    /// wait counts too.
    pub(super) fn connect(instance: &File) -> io::Result<()> {
        // SAFETY: the handle is INSTANCE's, open while it is; no overlapped
        // structure, the wait is synchronous.
        if unsafe { ConnectNamedPipe(instance.as_raw_handle(), std::ptr::null_mut()) } != 0 {
            return Ok(());
        }
        let why = io::Error::last_os_error();
        match why.raw_os_error() {
            Some(ERROR_PIPE_CONNECTED) => Ok(()),
            _ => Err(why),
        }
    }

    /// Opens the pipe NAME as a helper, waiting a while when every instance
    /// is busy: between a question and the next instance there is none
    /// free.
    pub(super) fn open(name: &Path) -> io::Result<File> {
        let deadline = Instant::now() + BUSY_WAIT;
        loop {
            match File::options().read(true).write(true).open(name) {
                Err(why)
                    if why.raw_os_error() == Some(ERROR_PIPE_BUSY) && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                opened => return opened,
            }
        }
    }

    /// The way back to a helper: its instance of the pipe. Dropped, it waits
    /// for the helper to have read what was written before closing, as a
    /// named pipe asks: closed at once, the answer could be lost.
    pub(super) struct Reply(pub(super) File);

    impl Write for Reply {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Drop for Reply {
        fn drop(&mut self) {
            // SAFETY: the handle is the instance's, open until the field is
            // dropped, after this.
            unsafe { FlushFileBuffers(self.0.as_raw_handle()) };
        }
    }
}
