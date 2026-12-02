//! The agent: what answers the editor's requests on the other machine, with
//! the same `host::local` the editor uses on its own. The thread that calls
//! `serve_agent` reads the frames and hands them out; a writer keeps three
//! queues; four threads do what touches the disk.
//!
//! Design: `doc/architettura-editor.typ, <remoto-agente>`.
mod hello;
mod ops;
mod writer;

use crate::buffer::FileStamp;
use crate::wire::{Failure, Frame, Kind, MAX_FRAME, Op, Reader, WireError, read_frame};
use ops::Pool;
use std::collections::HashMap;
use std::io::{self, ErrorKind, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use writer::Queues;

/// Serves the agent's protocol on INPUT and OUTPUT, its stdin and stdout:
/// writes the hello, then answers each request read from INPUT, until INPUT
/// ends. An error is the input's -- a frame cut short, too long or of a type
/// the protocol does not have -- or the output's.
pub fn serve_agent(mut input: impl Read, output: impl Write + Send + 'static) -> io::Result<()> {
    let pool = Pool::start()?;
    let (queues, writer) = writer::start(output)?;
    queues.send(Frame {
        kind: Kind::Hello,
        number: 0,
        body: hello::hello(),
    });
    let mut uploads = HashMap::new();
    let read = loop {
        match read_frame::<Kind>(&mut input) {
            Ok(Some(frame)) => dispatch(frame, &queues, &pool, &mut uploads),
            Ok(None) => break Ok(()),
            Err(why) => break Err(why),
        }
    };
    queues.close();
    let written = writer
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("the agent's writer panicked")));
    read.map_err(|why| match why {
        WireError::Io(why) => why,
        other => io::Error::new(ErrorKind::InvalidData, other),
    })?;
    written
}

/// A `Write` waiting for its bytes: where, the stamp expected there, how
/// many bytes are announced and those come so far.
struct Upload {
    path: PathBuf,
    expected: Option<FileStamp>,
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
}

/// Does what FRAME asks: a `Ping` answered at once, a `Pong` given to the
/// writer, a request started, a piece of a `Write` added to it. The frames
/// the agent does not serve are dropped.
fn dispatch(
    frame: Frame<Kind>,
    queues: &Arc<Queues>,
    pool: &Pool,
    uploads: &mut HashMap<u32, Upload>,
) {
    let number = frame.number;
    match frame.kind {
        Kind::Ping => queues.send(Frame {
            kind: Kind::Pong,
            number,
            body: frame.body,
        }),
        Kind::Pong => queues.answered(number),
        Kind::Request => match request(&frame.body) {
            Ok(Asked::Write(upload)) if upload.length > 0 => {
                uploads.insert(number, upload);
            }
            Ok(asked) => start(asked, number, queues, pool),
            Err(why) => queues.send(ops::failed(number, &why)),
        },
        Kind::Part => {
            let Some(upload) = uploads.get_mut(&number) else {
                return;
            };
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
                start(Asked::Write(upload), number, queues, pool);
            }
        }
        _ => {}
    }
}

/// Hands ASKED, the request NUMBER, to a thread of POOL.
fn start(asked: Asked, number: u32, queues: &Arc<Queues>, pool: &Pool) {
    let queues = Arc::clone(queues);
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
    }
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
            let expected = if r.bool()? {
                let (len, modified) = r.stamp()?;
                Some(FileStamp { modified, len })
            } else {
                None
            };
            let length = r.u64()?;
            Asked::Write(Upload {
                path,
                expected,
                length,
                bytes: Vec::with_capacity(length.min(MAX_FRAME as u64) as usize),
            })
        }
        Op::List => Asked::List(r.path()?),
        _ => return Ok(None),
    }))
}
