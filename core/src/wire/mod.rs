//! The wire between two processes: frames, and the fields of their content,
//! written by hand and the same in both directions. Knows nothing of editors:
//! the agent links it as it is, and `screen/` writes snapshots with it.
//!
//! Design: `doc/architettura-editor.typ, <remoto-protocollo>`.
mod agent;
mod fields;
mod frame;

pub use agent::{Hello, Install, Kind, Op, PROTOCOL};
pub use fields::{ERROR_KINDS, Failure, NO_INSTANT, Reader, Writer};
pub use frame::{Frame, FrameKind, HEADER, MAX_FRAME, read_frame, write_frame};

/// What goes wrong reading or writing the wire.
#[derive(Debug)]
pub enum WireError {
    /// The stream under the frames failed.
    Io(std::io::Error),
    /// The stream, or a frame's content, ended inside something.
    Truncated,
    /// A content longer than [`MAX_FRAME`], by the length it has or declares.
    TooLong(usize),
    /// A type of frame the protocol does not have, by its byte.
    UnknownKind(u8),
    /// A field holding what it cannot: what was expected.
    Invalid(&'static str),
}

impl std::fmt::Display for WireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WireError::Io(e) => write!(f, "{e}"),
            WireError::Truncated => write!(f, "frame cut short"),
            WireError::TooLong(len) => {
                write!(f, "frame of {len} bytes, over the {MAX_FRAME} allowed")
            }
            WireError::UnknownKind(code) => write!(f, "unknown frame type {code}"),
            WireError::Invalid(what) => write!(f, "malformed frame: {what}"),
        }
    }
}

impl std::error::Error for WireError {}

impl From<std::io::Error> for WireError {
    fn from(e: std::io::Error) -> Self {
        WireError::Io(e)
    }
}
