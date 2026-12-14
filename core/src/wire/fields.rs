//! The fields of a frame's content: integers of fixed width, little-endian;
//! bytes behind their length; and text, paths, a file's stamp and an error,
//! built on those. Written in order, without names.
//!
//! Design: `doc/architettura-editor.typ, <remoto-protocollo>`.
use super::WireError;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The nanoseconds of a stamp whose instant is missing: never a count of
/// nanoseconds within a second.
pub const NO_INSTANT: u32 = u32::MAX;

/// The instant a file was last modified, as the system that holds the file
/// gave it: the seconds from the epoch, and the nanoseconds after them, as a
/// stamp is written.
///
/// Not a `SystemTime`, because a stamp is only ever compared, and has to
/// compare equal to itself after a round trip to the other machine and back.
/// A `SystemTime` holds an instant only as finely as its own system counts:
/// on Windows, in tenths of a microsecond. The stamp of a file on Linux,
/// read there to the nanosecond, would lose its last two digits in an editor
/// on Windows, and the agent, asked to write only over the file it was
/// given, would find another and refuse every save.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileTime {
    secs: i64,
    /// Fewer than a second's: [`NO_INSTANT`] is never one.
    nanos: u32,
}

impl FileTime {
    /// Whole seconds since the Unix epoch and the nanoseconds within that second.
    pub(crate) fn parts(self) -> (i64, u32) {
        (self.secs, self.nanos)
    }

    /// Returns the instant SECS seconds and NANOS nanoseconds from the epoch;
    /// `None` when NANOS are a second or more.
    pub fn new(secs: i64, nanos: u32) -> Option<FileTime> {
        (nanos < 1_000_000_000).then_some(FileTime { secs, nanos })
    }
}

impl From<SystemTime> for FileTime {
    /// The instant as this system holds it: to the nanosecond where it
    /// counts so finely, an instant before 1970 too.
    fn from(instant: SystemTime) -> FileTime {
        let (secs, nanos) = split_instant(instant);
        FileTime { secs, nanos }
    }
}

/// The kinds of error the wire names, each by its index. The table only
/// grows, at the end: a kind written by a newer process and unknown here is
/// read as [`io::ErrorKind::Other`], as is a kind of this process the table
/// does not have.
pub const ERROR_KINDS: [io::ErrorKind; 39] = {
    use io::ErrorKind::*;
    [
        Other,
        NotFound,
        PermissionDenied,
        ConnectionRefused,
        ConnectionReset,
        HostUnreachable,
        NetworkUnreachable,
        ConnectionAborted,
        NotConnected,
        AddrInUse,
        AddrNotAvailable,
        NetworkDown,
        BrokenPipe,
        AlreadyExists,
        WouldBlock,
        NotADirectory,
        IsADirectory,
        DirectoryNotEmpty,
        ReadOnlyFilesystem,
        StaleNetworkFileHandle,
        InvalidInput,
        InvalidData,
        TimedOut,
        WriteZero,
        StorageFull,
        NotSeekable,
        QuotaExceeded,
        FileTooLarge,
        ResourceBusy,
        ExecutableFileBusy,
        Deadlock,
        CrossesDevices,
        TooManyLinks,
        InvalidFilename,
        ArgumentListTooLong,
        Interrupted,
        Unsupported,
        UnexpectedEof,
        OutOfMemory,
    ]
};

/// An error as it crosses the wire: its kind, the code the system gave it,
/// and its message, written where it happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub kind: io::ErrorKind,
    /// The system's own number, on the machine that failed -- `errno`, or a
    /// Windows code -- or `None`. Zero on the wire, which no error has.
    pub code: Option<i32>,
    pub message: String,
}

impl From<&io::Error> for Failure {
    fn from(e: &io::Error) -> Self {
        Failure {
            kind: e.kind(),
            code: e.raw_os_error(),
            message: e.to_string(),
        }
    }
}

impl From<Failure> for io::Error {
    fn from(failure: Failure) -> Self {
        io::Error::new(failure.kind, failure.message)
    }
}

/// The content of a frame, written field by field. Nothing here fails: a
/// content grown past `MAX_FRAME` is refused by `write_frame`.
#[derive(Debug, Default)]
pub struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    /// Returns a writer with nothing written.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns what was written: a frame's content.
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    pub fn u8(&mut self, value: u8) -> &mut Self {
        self.bytes.push(value);
        self
    }

    pub fn u16(&mut self, value: u16) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn u32(&mut self, value: u32) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn u64(&mut self, value: u64) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn i32(&mut self, value: i32) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn i64(&mut self, value: i64) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    /// Writes VALUE as a `u8`, 1 or 0.
    pub fn bool(&mut self, value: bool) -> &mut Self {
        self.u8(u8::from(value))
    }

    /// Writes how many elements follow, as a `u32`.
    pub fn count(&mut self, count: usize) -> &mut Self {
        self.u32(u32::try_from(count).unwrap_or(u32::MAX))
    }

    /// Writes VALUE behind its length, a `u32`.
    pub fn bytes(&mut self, value: &[u8]) -> &mut Self {
        self.count(value.len());
        self.bytes.extend_from_slice(value);
        self
    }

    /// Writes VALUE as its UTF-8 bytes.
    pub fn text(&mut self, value: &str) -> &mut Self {
        self.bytes(value.as_bytes())
    }

    /// Writes VALUE as bytes: a Unix name need not be UTF-8, and is written
    /// as it is; elsewhere a path is written as its text.
    pub fn path(&mut self, value: &Path) -> &mut Self {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            self.bytes(value.as_os_str().as_bytes())
        }
        #[cfg(not(unix))]
        {
            self.text(&value.to_string_lossy())
        }
    }

    /// Writes a file's stamp, its length LEN and the instant it was MODIFIED,
    /// if it has one: the seconds from the epoch as an `i64`, the nanoseconds
    /// as a `u32` -- [`NO_INSTANT`] for none -- and the length as a `u64`.
    pub fn stamp(&mut self, len: u64, modified: Option<FileTime>) -> &mut Self {
        let (secs, nanos) = modified.map_or((0, NO_INSTANT), |at| (at.secs, at.nanos));
        self.i64(secs).u32(nanos).u64(len)
    }

    /// Writes FAILURE: its kind's index in [`ERROR_KINDS`] as a `u8`, its
    /// code as an `i32`, its message as text.
    pub fn failure(&mut self, failure: &Failure) -> &mut Self {
        let kind = ERROR_KINDS
            .iter()
            .position(|kind| *kind == failure.kind)
            .unwrap_or(0);
        self.u8(kind as u8)
            .i32(failure.code.unwrap_or(0))
            .text(&failure.message)
    }
}

/// The content of a frame, read field by field in the order it was written.
/// A field cut short is [`WireError::Truncated`]; one holding what it cannot
/// is [`WireError::Invalid`].
#[derive(Debug)]
pub struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    /// Returns a reader of BYTES, a frame's content.
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// Returns how many bytes are left to read.
    pub fn remaining(&self) -> usize {
        self.bytes.len()
    }

    /// Returns `Ok` if everything was read, so that a content longer than its
    /// fields is an error rather than a field ignored.
    pub fn finish(self) -> Result<(), WireError> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(WireError::Invalid("bytes after the last field"))
        }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], WireError> {
        if n > self.bytes.len() {
            return Err(WireError::Truncated);
        }
        let (head, rest) = self.bytes.split_at(n);
        self.bytes = rest;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], WireError> {
        let mut array = [0u8; N];
        array.copy_from_slice(self.take(N)?);
        Ok(array)
    }

    pub fn u8(&mut self) -> Result<u8, WireError> {
        Ok(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16, WireError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    pub fn u32(&mut self) -> Result<u32, WireError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    pub fn u64(&mut self) -> Result<u64, WireError> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    pub fn i32(&mut self) -> Result<i32, WireError> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    pub fn i64(&mut self) -> Result<i64, WireError> {
        Ok(i64::from_le_bytes(self.array()?))
    }

    /// Reads a `u8` that must be 0 or 1.
    pub fn bool(&mut self) -> Result<bool, WireError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(WireError::Invalid("a flag neither 0 nor 1")),
        }
    }

    /// Reads how many elements follow. Each takes a byte at least, so a count
    /// over the bytes left is refused before anything is allocated for it.
    pub fn count(&mut self) -> Result<usize, WireError> {
        let count = self.u32()? as usize;
        if count <= self.remaining() {
            Ok(count)
        } else {
            Err(WireError::Invalid("a count over the bytes that follow"))
        }
    }

    pub fn bytes(&mut self) -> Result<&'a [u8], WireError> {
        let len = self.u32()? as usize;
        self.take(len)
    }

    pub fn text(&mut self) -> Result<String, WireError> {
        let bytes = self.bytes()?;
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| WireError::Invalid("text that is not UTF-8"))
    }

    pub fn path(&mut self) -> Result<PathBuf, WireError> {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            Ok(PathBuf::from(std::ffi::OsStr::from_bytes(self.bytes()?)))
        }
        #[cfg(not(unix))]
        {
            self.text().map(PathBuf::from)
        }
    }

    /// Reads a file's stamp: its length, and its instant if it has one, to
    /// the nanosecond it was written with, whatever this system's clock
    /// counts in.
    pub fn stamp(&mut self) -> Result<(u64, Option<FileTime>), WireError> {
        let secs = self.i64()?;
        let nanos = self.u32()?;
        let len = self.u64()?;
        if nanos == NO_INSTANT {
            return Ok((len, None));
        }
        let instant = FileTime::new(secs, nanos)
            .ok_or(WireError::Invalid("more nanoseconds than a second has"))?;
        Ok((len, Some(instant)))
    }

    pub fn failure(&mut self) -> Result<Failure, WireError> {
        let kind = self.u8()?;
        let code = self.i32()?;
        let message = self.text()?;
        Ok(Failure {
            kind: ERROR_KINDS
                .get(kind as usize)
                .copied()
                .unwrap_or(io::ErrorKind::Other),
            code: (code != 0).then_some(code),
            message,
        })
    }
}

/// Returns INSTANT as whole seconds from the epoch, rounded down, and the
/// nanoseconds after them: an instant before 1970 too.
fn split_instant(instant: SystemTime) -> (i64, u32) {
    match instant.duration_since(UNIX_EPOCH) {
        Ok(after) => (
            i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
            after.subsec_nanos(),
        ),
        Err(before) => {
            let before = before.duration();
            let secs = i64::try_from(before.as_secs()).unwrap_or(i64::MAX);
            match before.subsec_nanos() {
                0 => (-secs, 0),
                nanos => ((-secs).saturating_sub(1), 1_000_000_000 - nanos),
            }
        }
    }
}
