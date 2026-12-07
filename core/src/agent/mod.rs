//! The agent: what answers the editor's requests on the other machine, with
//! the same `host::local` the editor uses on its own. A thread reads the
//! frames, and the one that calls `serve_agent` hands them out; a writer
//! keeps three queues; four threads do what touches the disk; one watches
//! files; each process started has threads of its own, and the login
//! environment.
//!
//! Design: `doc/architettura-editor.typ, <remoto-agente>`.
pub mod environment;
mod hello;
mod ops;
mod processes;
pub(crate) mod versions;
mod watch;
mod writer;

pub use environment::print_env;

use crate::buffer::FileStamp;
use crate::host::disk;
use crate::host::local::{self, Leads, Rules, Spec, Variables};
use crate::wire::{Failure, Frame, Install, Kind, MAX_FRAME, Op, Reader, WireError, read_frame};
use ops::Pool;
use processes::Processes;
use std::collections::HashMap;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;
use std::time::Duration;
#[cfg(windows)]
use std::time::Instant;
use watch::Watches;
use writer::Queues;

/// How long the agent waits for a frame before it takes the editor for gone,
/// as if its input had ended: four of its heartbeats missed.
const SILENCE: Duration = Duration::from_secs(60);

/// The flags of the requests a `Cancel` stops, by number: one a thread no
/// longer holds belongs to a request that has ended.
type Stops = HashMap<u32, Arc<AtomicBool>>;

/// What the thread that reads the input hands over: a frame, the end of the
/// input, or why it could not be read.
type Incoming = Result<Option<Frame<Kind>>, WireError>;

/// Serves the agent's protocol on INPUT and OUTPUT, its stdin and stdout:
/// takes away, on a thread of its own, the versions of the agent older than
/// the newest two ([`versions`]); writes the hello, then answers each request
/// read from INPUT, until INPUT
/// ends or nothing comes from it for `SILENCE`; then ends the processes it
/// started, `TERM` and then `KILL`. After an `Install` it ends the same way,
/// and then runs the new agent in its place, on Unix with `exec`, on Windows
/// started and waited for: INPUT and OUTPUT must be the process's stdin and
/// stdout. An error is the input's -- a frame cut short, too long or of a
/// type the protocol does not have -- or the output's, or why the new agent
/// did not run.
pub fn serve_agent(
    input: impl Read + Send + 'static,
    output: impl Write + Send + 'static,
) -> io::Result<()> {
    // The older versions beside this one, on a thread of their own: a slow
    // disk does not hold the hello back, and an error is a line on the
    // agent's errors, which the editor logs.
    let _ = std::thread::Builder::new()
        .name("agent-versions".into())
        .spawn(versions::tidy_on_start);
    let pool = Pool::start()?;
    let (queues, writer) = writer::start(output)?;
    let watches = Watches::start(Arc::clone(&queues))?;
    let (frames, reader) = reading(input)?;
    queues.send(Frame {
        kind: Kind::Hello,
        number: 0,
        body: hello::hello(),
    });
    let processes = Arc::new(Processes::default());
    let mut uploads = HashMap::new();
    let mut stops = Stops::new();
    let read = loop {
        match frames.recv_timeout(SILENCE) {
            Ok(Ok(Some(frame))) => {
                let installed = dispatch(
                    frame,
                    &queues,
                    &pool,
                    &processes,
                    &watches,
                    &mut uploads,
                    &mut stops,
                );
                if installed.is_some() {
                    break Ok(installed);
                }
            }
            Ok(Ok(None)) | Err(_) => break Ok(None),
            Ok(Err(why)) => break Err(why),
        }
    };
    queues.close();
    watches.close();
    processes.end();
    let written = writer
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("the agent's writer panicked")));
    let installed = read.map_err(|why| match why {
        WireError::Io(why) => why,
        other => io::Error::new(ErrorKind::InvalidData, other),
    })?;
    written?;
    match installed {
        Some(agent) => run_again(&agent, reader),
        None => Ok(()),
    }
}

/// Runs AGENT, the executable an `Install` has just written over this one's,
/// with the same arguments, stdin and stdout: in place of this process, with
/// `exec`, which returns only if it fails.
#[cfg(unix)]
fn run_again(agent: &Path, _reader: JoinHandle<()>) -> io::Result<()> {
    Err(local::exec(agent, std::env::args_os().skip(1)))
}

/// Runs AGENT as [`run_again`] does on Unix, where there is no `exec`: once
/// READER, the thread that reads the input, has stopped, with its read
/// cancelled, since the editor sends nothing before the new hello; then AGENT
/// is started on the same handles, and waited for.
#[cfg(windows)]
fn run_again(agent: &Path, reader: JoinHandle<()>) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    unsafe extern "system" {
        fn CancelSynchronousIo(thread: *mut std::ffi::c_void) -> i32;
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while !reader.is_finished() {
        if Instant::now() > deadline {
            return Err(io::Error::other("the old agent still reads its input"));
        }
        // SAFETY: the handle is the reading thread's, open while READER is.
        // Until it waits on its input there is no read to cancel, and the
        // call fails: it is made again.
        unsafe { CancelSynchronousIo(reader.as_raw_handle()) };
        std::thread::sleep(Duration::from_millis(1));
    }
    let status = std::process::Command::new(agent)
        .args(std::env::args_os().skip(1))
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "the agent installed ended: {status}"
        )))
    }
}

#[cfg(not(any(unix, windows)))]
fn run_again(_agent: &Path, _reader: JoinHandle<()>) -> io::Result<()> {
    Err(ErrorKind::Unsupported.into())
}

/// Starts the thread that reads the frames of INPUT, and returns what it
/// reads, up to the end of INPUT or the first error, and the thread. A
/// thread of its own, so that whoever hands the frames out can stop waiting
/// for them.
fn reading(
    mut input: impl Read + Send + 'static,
) -> io::Result<(Receiver<Incoming>, JoinHandle<()>)> {
    let (sender, frames) = mpsc::sync_channel(64);
    let reader = std::thread::Builder::new()
        .name("agent-input".into())
        .spawn(move || {
            loop {
                let frame = read_frame::<Kind>(&mut input);
                let more = matches!(frame, Ok(Some(_)));
                if sender.send(frame).is_err() || !more {
                    return;
                }
            }
        })?;
    Ok((frames, reader))
}

/// A `Write` waiting for its bytes: where, the stamp expected there, how
/// many bytes are announced and those come so far. Or an `Install`, whose
/// bytes go over the agent's own executable, with the hash they must have.
struct Upload {
    path: PathBuf,
    expected: Option<FileStamp>,
    hash: Option<String>,
    length: u64,
    bytes: Vec<u8>,
}

/// A request read whole: an operation and its arguments.
enum Asked {
    Stat(PathBuf),
    StatMany(Vec<PathBuf>),
    Read(PathBuf, u64),
    Write(Upload),
    List(PathBuf),
    Delete(String, bool),
    Rename(String, String),
    Copy(String, String, bool),
    MakeDir(String, bool),
    Locate(PathBuf, Vec<String>, bool),
    Walk(ops::Walk),
    Index(PathBuf, Rules),
    Grep(ops::Grep),
    Spawn(Spec),
    Pty(Spec, u16, u16),
    Signal(u32, u8),
    Resize(u32, u16, u16),
    Stop(u32),
    Env,
    Executables,
    Watch(PathBuf, Option<FileStamp>, Duration),
    Unwatch(u32),
    Install(Upload),
}

/// Does what FRAME asks: a `Ping` answered at once, a `Pong` given to the
/// writer, a request started, a piece of a `Write` or an `Install` added to
/// it, the flag of a walk or a search raised by its `Cancel`, the bytes, the
/// end or the window of a channel of a process. The frames the agent does
/// not serve are dropped. Returns the agent an `Install` has written, to be
/// run in place of this one.
fn dispatch(
    frame: Frame<Kind>,
    queues: &Arc<Queues>,
    pool: &Pool,
    processes: &Arc<Processes>,
    watches: &Watches,
    uploads: &mut HashMap<u32, Upload>,
    stops: &mut Stops,
) -> Option<PathBuf> {
    let number = frame.number;
    match frame.kind {
        Kind::Ping => queues.send(Frame {
            kind: Kind::Pong,
            number,
            body: frame.body,
        }),
        Kind::Pong => queues.answered(number),
        Kind::Request => match request(&frame.body) {
            Ok(Asked::Write(upload) | Asked::Install(upload)) if upload.length > 0 => {
                uploads.insert(number, upload);
            }
            Ok(asked) => return start(asked, number, queues, pool, processes, watches, stops),
            Err(why) => queues.send(ops::failed(number, &why)),
        },
        Kind::Data => processes.data(number, frame.body),
        Kind::Eof => processes.eof(number),
        Kind::Window => processes.window(number, &frame.body),
        Kind::Cancel => {
            if let Some(stop) = stops.remove(&number) {
                stop.store(true, Ordering::Relaxed);
            }
        }
        Kind::Part => {
            let upload = uploads.get_mut(&number)?;
            upload.bytes.extend_from_slice(&frame.body);
            let (come, length) = (upload.bytes.len() as u64, upload.length);
            if come > length {
                uploads.remove(&number);
                let why = Failure {
                    kind: ErrorKind::InvalidData,
                    code: None,
                    message: format!("{come} bytes, over the {length} the write announced"),
                };
                queues.send(ops::failed(number, &why));
            } else if come == length
                && let Some(upload) = uploads.remove(&number)
            {
                let asked = match upload.hash {
                    Some(_) => Asked::Install(upload),
                    None => Asked::Write(upload),
                };
                return start(asked, number, queues, pool, processes, watches, stops);
            }
        }
        _ => {}
    }
    None
}

/// Hands ASKED, the request NUMBER, to a thread of POOL; a walk or a search
/// with a flag in STOPS, which its `Cancel` raises. A `Signal`, a `Resize`
/// or a `Stop` is done here, a `kill` of the shell or a call to the system
/// that touches no disk of the user's;
/// so are a `Watch` and an `Unwatch`, given to WATCHES, and an `Install`,
/// whose agent is returned once written.
fn start(
    asked: Asked,
    number: u32,
    queues: &Arc<Queues>,
    pool: &Pool,
    processes: &Arc<Processes>,
    watches: &Watches,
    stops: &mut Stops,
) -> Option<PathBuf> {
    let queues = Arc::clone(queues);
    let mut stop = || {
        stops.retain(|_, stop| Arc::strong_count(stop) > 1);
        let stop = Arc::new(AtomicBool::new(false));
        stops.insert(number, Arc::clone(&stop));
        stop
    };
    match asked {
        Asked::Stat(path) => pool.run(move || queues.send(ops::reply(number, ops::stat(&path)))),
        Asked::StatMany(paths) => {
            pool.run(move || queues.send(ops::reply(number, ops::stat_many(&paths))))
        }
        Asked::Read(path, limit) => pool.run(move || ops::read(&queues, number, &path, limit)),
        Asked::List(path) => pool.run(move || ops::list(&queues, number, &path)),
        Asked::Write(upload) => pool.run(move || {
            let answer = ops::write(&upload.path, &upload.bytes, upload.expected);
            queues.send(match answer {
                Ok(body) => ops::reply(number, body),
                Err(why) => ops::failed(number, &why),
            })
        }),
        Asked::Delete(path, recursive) => {
            pool.run(move || queues.send(ops::answer(number, ops::delete(&path, recursive))))
        }
        Asked::Rename(from, to) => pool
            .run(move || queues.send(ops::answer(number, ops::moved(local::rename(&from, &to))))),
        Asked::Copy(from, to, recursive) => pool.run(move || {
            let copied = local::copy(&from, &to, recursive);
            queues.send(ops::answer(number, ops::moved(copied)))
        }),
        Asked::MakeDir(path, parents) => {
            pool.run(move || queues.send(ops::answer(number, ops::make_dir(&path, parents))))
        }
        Asked::Locate(start, names, topmost) => {
            pool.run(move || queues.send(ops::reply(number, ops::locate(&start, &names, topmost))))
        }
        Asked::Walk(walk) => {
            let stop = stop();
            pool.run(move || ops::walk(&queues, number, &walk, &stop))
        }
        Asked::Index(root, rules) => {
            let stop = stop();
            pool.run(move || ops::index(&queues, number, &root, &rules, &stop))
        }
        Asked::Grep(grep) => {
            let stop = stop();
            pool.run(move || ops::grep(&queues, number, &grep, &stop))
        }
        Asked::Spawn(mut spec) => {
            let processes = Arc::clone(processes);
            pool.run(move || {
                spec.variables = environment::with_login(spec.variables);
                processes.spawn(number, spec, &queues)
            })
        }
        Asked::Pty(mut spec, columns, rows) => {
            let processes = Arc::clone(processes);
            pool.run(move || {
                spec.variables = environment::with_login(spec.variables);
                processes.spawn_pty(number, spec, (columns, rows), &queues)
            })
        }
        Asked::Resize(process, columns, rows) => {
            queues.send(ops::reply(number, processes.resize(process, columns, rows)))
        }
        Asked::Signal(process, signal) => {
            queues.send(ops::answer(number, processes.signal(process, signal)))
        }
        Asked::Stop(process) => {
            processes.stop(process);
            queues.send(ops::reply(number, Vec::new()))
        }
        Asked::Env => pool.run(move || queues.send(ops::reply(number, environment::env()))),
        Asked::Executables => {
            pool.run(move || queues.send(ops::reply(number, environment::executables())))
        }
        Asked::Watch(path, stamp, every) => {
            watches.add(number, path, stamp, every);
            queues.send(ops::reply(number, Vec::new()))
        }
        Asked::Unwatch(watch) => {
            watches.remove(watch);
            queues.send(ops::reply(number, Vec::new()))
        }
        Asked::Install(upload) => return install(number, &upload, &queues),
    }
    None
}

/// Writes the agent of UPLOAD, the `Install` NUMBER, over this one's
/// executable, if its bytes have the hash announced, and returns where; or
/// answers why it did not. Here and not in the pool: after an `Install` the
/// editor sends nothing until the new hello, so nothing waits behind it.
fn install(number: u32, upload: &Upload, queues: &Queues) -> Option<PathBuf> {
    let hash = hello::hash_of(&upload.bytes);
    let refused = |kind, message| Failure {
        kind,
        code: None,
        message,
    };
    let written = if upload.bytes.is_empty() {
        Err(refused(
            ErrorKind::InvalidInput,
            "an agent of no bytes".into(),
        ))
    } else if upload.hash.as_ref() != Some(&hash) {
        let announced = upload.hash.as_deref().unwrap_or_default();
        let message = format!("an agent whose hash is {hash}, not the {announced} announced");
        Err(refused(ErrorKind::InvalidData, message))
    } else {
        // The path before the write: on Linux, after it, the running
        // executable is a file that has no name.
        std::env::current_exe()
            .and_then(|agent| write_agent(&agent, &upload.bytes).map(|()| agent))
            .map_err(|why| Failure::from(&why))
    };
    written
        .inspect_err(|why| queues.send(ops::failed(number, why)))
        .ok()
}

/// Writes BYTES over AGENT, the running executable, with a temporary and a
/// rename.
#[cfg(not(windows))]
fn write_agent(agent: &Path, bytes: &[u8]) -> io::Result<()> {
    disk::write_atomically(agent, bytes)
}

/// Writes BYTES where AGENT, the running executable, is. Windows does not
/// let it be written over, but lets it be renamed: to `.old` beside it, in
/// place of the one an earlier `Install` left, and back if the write fails.
#[cfg(windows)]
fn write_agent(agent: &Path, bytes: &[u8]) -> io::Result<()> {
    let old = agent.with_extension("old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(agent, &old)?;
    disk::write_atomically(agent, bytes).inspect_err(|_| {
        let _ = std::fs::rename(&old, agent);
    })
}

/// Reads the request in BODY: the operation, a `u8`, and its arguments. One
/// the agent does not serve, or that is malformed, is the failure it answers.
fn request(body: &[u8]) -> Result<Asked, Failure> {
    let malformed = |why: WireError| Failure {
        kind: ErrorKind::InvalidData,
        code: None,
        message: why.to_string(),
    };
    let mut r = Reader::new(body);
    let code = r.u8().map_err(malformed)?;
    let unserved = || Failure {
        kind: ErrorKind::Unsupported,
        code: None,
        message: format!("the agent does not serve operation {code}"),
    };
    let op = Op::from_code(code).ok_or_else(unserved)?;
    let asked = arguments(op, &mut r)
        .map_err(malformed)?
        .ok_or_else(unserved)?;
    r.finish().map_err(malformed)?;
    Ok(asked)
}

/// Reads the arguments of OP from R: `None` for an operation the agent does
/// not serve, whose arguments are left unread.
///
/// - `Stat`, `List`: a path.
/// - `StatMany`: how many paths, and the paths.
/// - `Read`: a path and the most bytes the file may have, a `u64`.
/// - `Write`: a path; the stamp expected there, a `bool` and the stamp if
///   there should be a file; how many bytes follow, a `u64`, in `Part`s of
///   the request's number.
/// - `Delete`, `MakeDir`: a name, a text, and a `bool`: recursive, with the
///   parents.
/// - `Rename`: two names. `Copy`: two names and a `bool`, recursive.
/// - `Locate`: a path, the names, how many and each a text, and a `bool`,
///   the highest directory.
/// - `Walk`: a path; the directory names never entered and the suffixes left
///   out, each how many and the texts; the most files, a `u64`.
/// - `Index`: a path; the `Rules`, their lines and their ignore files, each
///   how many and the texts, and the most files, a `u64`.
/// - `Grep`: a path; the pattern, a text; a regexp, folding case, `bool`s;
///   the directory names never entered; the most files and the most matches,
///   `u64`s.
/// - `Spawn`: the program, a text; its arguments, how many and the texts; the
///   directory, a text; the variables, how many and each a name, a text, and
///   a `bool` and the value, a text, if it is given rather than taken away;
///   the errors merged with the output, a `bool`; a session of its own, a
///   `bool`, else a group.
/// - `Pty`: the program, its arguments, the directory and the variables, as
///   for `Spawn`; the columns and the rows of the pty, `u16`s.
/// - `Signal`: the process, a `u32`, and the signal, a `u8`. `Stop`: the
///   process. `Resize`: the process, the columns and the rows, `u16`s.
/// - `Env`, `Executables`: nothing.
/// - `Watch`: a path; the stamp there, a `bool` and the stamp if there is a
///   file; how often to look, in milliseconds, a `u32`. `Unwatch`: the
///   number of the `Watch`, a `u32`.
/// - `Install`, on Unix and Windows: how many bytes follow, a `u64`, in
///   `Part`s of the request's number, and the hash they have, a text.
fn arguments(op: Op, r: &mut Reader) -> Result<Option<Asked>, WireError> {
    Ok(Some(match op {
        Op::Stat => Asked::Stat(r.path()?),
        Op::StatMany => {
            let count = r.count()?;
            Asked::StatMany((0..count).map(|_| r.path()).collect::<Result<_, _>>()?)
        }
        Op::Read => Asked::Read(r.path()?, r.u64()?),
        Op::Write => {
            let path = r.path()?;
            let expected = stamp(r)?;
            let length = r.u64()?;
            Asked::Write(Upload {
                path,
                expected,
                hash: None,
                length,
                bytes: Vec::with_capacity(length.min(MAX_FRAME as u64) as usize),
            })
        }
        Op::List => Asked::List(r.path()?),
        Op::Delete => Asked::Delete(r.text()?, r.bool()?),
        Op::Rename => Asked::Rename(r.text()?, r.text()?),
        Op::Copy => Asked::Copy(r.text()?, r.text()?, r.bool()?),
        Op::MakeDir => Asked::MakeDir(r.text()?, r.bool()?),
        Op::Locate => Asked::Locate(r.path()?, texts(r)?, r.bool()?),
        Op::Walk => Asked::Walk(ops::Walk {
            root: r.path()?,
            prune: texts(r)?.into_iter().collect(),
            suffixes: texts(r)?,
            limit: size(r)?,
        }),
        Op::Index => Asked::Index(
            r.path()?,
            Rules {
                exclude: texts(r)?,
                ignore_files: texts(r)?,
                limit: size(r)?,
            },
        ),
        Op::Grep => Asked::Grep(ops::Grep {
            root: r.path()?,
            pattern: r.text()?,
            regexp: r.bool()?,
            fold: r.bool()?,
            prune: texts(r)?.into_iter().collect(),
            files: size(r)?,
            matches: size(r)?,
        }),
        Op::Spawn => Asked::Spawn(Spec {
            program: r.text()?,
            arguments: texts(r)?,
            directory: r.text()?,
            variables: variables(r)?,
            input: true,
            merged: r.bool()?,
            leads: if r.bool()? {
                Leads::Session
            } else {
                Leads::Group
            },
        }),
        Op::Pty => Asked::Pty(
            Spec {
                program: r.text()?,
                arguments: texts(r)?,
                directory: r.text()?,
                variables: variables(r)?,
                input: true,
                merged: true,
                leads: Leads::Session,
            },
            r.u16()?,
            r.u16()?,
        ),
        Op::Signal => Asked::Signal(r.u32()?, r.u8()?),
        Op::Resize => Asked::Resize(r.u32()?, r.u16()?, r.u16()?),
        Op::Stop => Asked::Stop(r.u32()?),
        Op::Env => Asked::Env,
        Op::Executables => Asked::Executables,
        Op::Watch => Asked::Watch(
            r.path()?,
            stamp(r)?,
            Duration::from_millis(u64::from(r.u32()?)),
        ),
        Op::Unwatch => Asked::Unwatch(r.u32()?),
        Op::Install if cfg!(any(unix, windows)) => {
            let install = Install::read(r)?;
            Asked::Install(Upload {
                path: PathBuf::new(),
                expected: None,
                hash: Some(install.hash),
                length: install.length,
                bytes: Vec::with_capacity(install.length.min(MAX_FRAME as u64) as usize),
            })
        }
        _ => return Ok(None),
    }))
}

/// Reads from R the stamp of a file that may not be there: a `bool`, and
/// the stamp if it is.
fn stamp(r: &mut Reader) -> Result<Option<FileStamp>, WireError> {
    Ok(if r.bool()? {
        let (len, modified) = r.stamp()?;
        Some(FileStamp { modified, len })
    } else {
        None
    })
}

/// Reads from R the variables of a process: how many, and each a name and,
/// after a `bool`, its value, or nothing when it is taken away.
fn variables(r: &mut Reader) -> Result<Variables, WireError> {
    let count = r.count()?;
    (0..count)
        .map(|_| {
            let name = r.text()?;
            Ok((name, if r.bool()? { Some(r.text()?) } else { None }))
        })
        .collect()
}

/// Reads from R how many texts follow, and the texts.
fn texts(r: &mut Reader) -> Result<Vec<String>, WireError> {
    let count = r.count()?;
    (0..count).map(|_| r.text()).collect()
}

/// Reads from R a `u64` that counts things, as large as a `usize` holds.
fn size(r: &mut Reader) -> Result<usize, WireError> {
    Ok(usize::try_from(r.u64()?).unwrap_or(usize::MAX))
}
