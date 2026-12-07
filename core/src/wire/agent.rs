//! The agent's protocol: the types of its frames, the operations a request
//! names, the two forms that never change, the hello and `Install`, and what
//! `Stat` and `List` say of a path.
//!
//! Design: `doc/architettura-editor.typ, <remoto-protocollo>`.
use super::{Failure, FrameKind, Reader, WireError, Writer};
use std::path::PathBuf;
use std::time::SystemTime;

/// The version of the agent's protocol, which the hello carries. An editor
/// speaks only to the agent it carries, so a change asks for no
/// compatibility, but in the hello and in `Install`.
pub const PROTOCOL: u32 = 2;

/// The types of the agent's frames. The codes of `Hello`, `Request`, `Part`
/// and `Fail` never change: they are what a newer editor installs an older
/// agent's replacement with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Kind {
    /// Agent to editor: who it is, a [`Hello`]. The first frame, number 0.
    Hello = 1,
    /// Editor to agent: an [`Op`], as a `u8`, and its arguments.
    Request = 2,
    /// Either way: a piece of a long reply, or of a long request.
    Part = 3,
    /// Agent to editor: the reply, or the end of one in parts.
    Reply = 4,
    /// Agent to editor: why a request failed, a `Failure`.
    Fail = 5,
    /// Editor to agent: stop the request of the frame's number.
    Cancel = 6,
    /// Either way: bytes of a process's channel, the frame's number.
    Data = 7,
    /// Either way: the end of a channel.
    Eof = 8,
    /// Either way: how many more bytes the other side may send on a channel.
    Window = 9,
    /// Agent to editor: how a process ended.
    Exit = 10,
    /// Agent to editor: a file watched has changed, or is gone.
    Event = 11,
    /// Either way: the heartbeat, and the measure of the delay.
    Ping = 12,
    Pong = 13,
}

impl Kind {
    /// Every type, in the order of the codes.
    pub const ALL: [Kind; 13] = [
        Kind::Hello,
        Kind::Request,
        Kind::Part,
        Kind::Reply,
        Kind::Fail,
        Kind::Cancel,
        Kind::Data,
        Kind::Eof,
        Kind::Window,
        Kind::Exit,
        Kind::Event,
        Kind::Ping,
        Kind::Pong,
    ];
}

impl FrameKind for Kind {
    fn code(self) -> u8 {
        self as u8
    }

    fn from_code(code: u8) -> Option<Self> {
        Kind::ALL.into_iter().find(|kind| kind.code() == code)
    }
}

/// What a request asks the agent to do: the first field of its content. The
/// code of `Install` never changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Op {
    /// Replace the agent with the one whose bytes follow: [`Install`].
    Install = 0,
    Stat = 1,
    StatMany = 2,
    Read = 3,
    Write = 4,
    List = 5,
    Delete = 6,
    Rename = 7,
    Copy = 8,
    MakeDir = 9,
    Locate = 10,
    Walk = 11,
    Index = 12,
    Grep = 13,
    Spawn = 14,
    Signal = 15,
    Stop = 16,
    Env = 17,
    Executables = 18,
    Watch = 19,
    Unwatch = 20,
    Pty = 21,
    Resize = 22,
}

impl Op {
    /// Every operation, in the order of the codes.
    pub const ALL: [Op; 23] = [
        Op::Install,
        Op::Stat,
        Op::StatMany,
        Op::Read,
        Op::Write,
        Op::List,
        Op::Delete,
        Op::Rename,
        Op::Copy,
        Op::MakeDir,
        Op::Locate,
        Op::Walk,
        Op::Index,
        Op::Grep,
        Op::Spawn,
        Op::Signal,
        Op::Stop,
        Op::Env,
        Op::Executables,
        Op::Watch,
        Op::Unwatch,
        Op::Pty,
        Op::Resize,
    ];

    /// Returns the byte this operation is written as.
    pub fn code(self) -> u8 {
        self as u8
    }

    /// Returns the operation written as CODE, or `None`.
    pub fn from_code(code: u8) -> Option<Op> {
        Op::ALL.into_iter().find(|op| op.code() == code)
    }
}

/// Who an agent is: the first frame it writes. Its form never changes, so
/// that an editor reads it from an agent of any version and knows whether to
/// replace it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hello {
    /// The version of the protocol it speaks, [`PROTOCOL`] in its own.
    pub protocol: u32,
    /// The agent's version and the hash of its executable.
    pub version: String,
    pub hash: String,
    /// The machine: its system, its architecture, its name.
    pub os: String,
    pub arch: String,
    pub host: String,
    /// The user it runs as, their home and their shell.
    pub user: String,
    pub home: PathBuf,
    pub shell: PathBuf,
    /// The `PATH` of a login shell, as bytes: a list of paths, not one.
    pub path: Vec<u8>,
    /// The kind of names its paths have. After the rest, and only if there:
    /// an agent that does not write it has POSIX names, and an editor that
    /// does not read it stops before it.
    pub names: Names,
}

/// The kind of names a host's paths have, as a `u8`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Names {
    /// `/` separates, and case counts.
    #[default]
    Posix = 0,
    /// A drive letter, `\` and `/` both separate, and case does not count.
    Windows = 1,
}

impl Hello {
    /// Writes the hello, the whole content of its frame.
    pub fn write(&self, w: &mut Writer) {
        w.u32(self.protocol)
            .text(&self.version)
            .text(&self.hash)
            .text(&self.os)
            .text(&self.arch)
            .text(&self.host)
            .text(&self.user)
            .path(&self.home)
            .path(&self.shell)
            .bytes(&self.path)
            .u8(self.names as u8);
    }

    pub fn read(r: &mut Reader) -> Result<Hello, WireError> {
        Ok(Hello {
            protocol: r.u32()?,
            version: r.text()?,
            hash: r.text()?,
            os: r.text()?,
            arch: r.text()?,
            host: r.text()?,
            user: r.text()?,
            home: r.path()?,
            shell: r.path()?,
            path: r.bytes()?.to_vec(),
            names: match r.remaining() {
                0 => Names::Posix,
                _ => match r.u8()? {
                    0 => Names::Posix,
                    1 => Names::Windows,
                    _ => {
                        return Err(WireError::Invalid(
                            "a kind of names the protocol does not have",
                        ));
                    }
                },
            },
        })
    }
}

/// The arguments of an `Install` request: how many bytes of the new agent
/// follow, in `Part` frames of the request's number, and the hash its hello
/// will carry. The new agent answers with its hello. Its form never changes,
/// as the hello's does not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Install {
    pub length: u64,
    pub hash: String,
}

#[cfg_attr(not(test), expect(dead_code))]
impl Install {
    /// Writes the arguments, after the `u8` of [`Op::Install`].
    pub fn write(&self, w: &mut Writer) {
        w.u64(self.length).text(&self.hash);
    }

    pub fn read(r: &mut Reader) -> Result<Install, WireError> {
        Ok(Install {
            length: r.u64()?,
            hash: r.text()?,
        })
    }
}

/// What is at a path, as a `u8`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum FileKind {
    /// Neither of the others: a device, a pipe, a socket.
    Other = 0,
    File = 1,
    Directory = 2,
    /// A symbolic link, which `List` does not follow.
    Link = 3,
}

/// What `Stat` finds at a path, and `List` at each name of a directory: what
/// it is, its stamp, and its permissions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub kind: FileKind,
    pub len: u64,
    pub modified: Option<SystemTime>,
    /// The permission bits as Unix writes them, `0o7777` at most; elsewhere
    /// `0o444` for what is read-only, `0o666` for the rest.
    pub mode: u32,
}

/// What a `Stat` answers for a path: what is there, nothing, or why it could
/// not tell.
pub type Found = Result<Option<Status>, Failure>;

impl Status {
    /// Writes the status: the kind as a `u8`, the stamp, the mode as a `u32`.
    pub fn write(&self, w: &mut Writer) {
        w.u8(self.kind as u8)
            .stamp(self.len, self.modified)
            .u32(self.mode);
    }

    pub fn read(r: &mut Reader) -> Result<Status, WireError> {
        let kind = match r.u8()? {
            0 => FileKind::Other,
            1 => FileKind::File,
            2 => FileKind::Directory,
            3 => FileKind::Link,
            _ => {
                return Err(WireError::Invalid(
                    "a kind of file the protocol does not have",
                ));
            }
        };
        let (len, modified) = r.stamp()?;
        Ok(Status {
            kind,
            len,
            modified,
            mode: r.u32()?,
        })
    }

    /// Writes FOUND: a `u8`, 0 for nothing there, 1 and a status, 2 and a
    /// failure.
    pub fn write_found(found: &Found, w: &mut Writer) {
        match found {
            Ok(None) => {
                w.u8(0);
            }
            Ok(Some(status)) => {
                w.u8(1);
                status.write(w);
            }
            Err(failure) => {
                w.u8(2).failure(failure);
            }
        }
    }

    pub fn read_found(r: &mut Reader) -> Result<Found, WireError> {
        match r.u8()? {
            0 => Ok(Ok(None)),
            1 => Ok(Ok(Some(Status::read(r)?))),
            2 => Ok(Err(r.failure()?)),
            _ => Err(WireError::Invalid(
                "a stat neither absent, found nor failed",
            )),
        }
    }
}
