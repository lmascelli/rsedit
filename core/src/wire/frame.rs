//! A frame: nine bytes of header -- the length of the content, the type, the
//! number -- then the content, little-endian, at most `MAX_FRAME` long.
//!
//! Design: `doc/architettura-editor.typ, <remoto-protocollo>`.
use super::WireError;
use std::io::{ErrorKind, Read, Write};

/// The most bytes a frame's content holds: what is longer travels in parts.
pub const MAX_FRAME: usize = 1 << 20;

/// The bytes before the content: its length as a `u32`, the type as a `u8`,
/// the number as a `u32`.
pub const HEADER: usize = 9;

/// The types of frame of one protocol, each a byte on the wire: the agent's
/// [`Kind`](super::Kind), the screen's own.
pub trait FrameKind: Copy + Eq + std::fmt::Debug {
    /// Returns the byte this type is written as.
    fn code(self) -> u8;

    /// Returns the type written as CODE, or `None` for a byte that is none.
    fn from_code(code: u8) -> Option<Self>;
}

/// One frame: its type, the number of the request, channel or snapshot it
/// belongs to, and its content, the fields of the type in order, unnamed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame<K> {
    pub kind: K,
    pub number: u32,
    pub body: Vec<u8>,
}

/// Writes FRAME to OUT. A content over [`MAX_FRAME`] is refused before a
/// byte is written.
pub fn write_frame<K: FrameKind>(out: &mut impl Write, frame: &Frame<K>) -> Result<(), WireError> {
    let len = frame.body.len();
    if len > MAX_FRAME {
        return Err(WireError::TooLong(len));
    }
    let mut header = [0u8; HEADER];
    header[0..4].copy_from_slice(&(len as u32).to_le_bytes());
    header[4] = frame.kind.code();
    header[5..9].copy_from_slice(&frame.number.to_le_bytes());
    out.write_all(&header)?;
    out.write_all(&frame.body)?;
    Ok(())
}

/// Reads the next frame from INPUT: `None` when the stream ends between two
/// frames. A stream that ends inside one, a length over [`MAX_FRAME`] and a
/// type that is not one of K's are errors, the last two found before the
/// content is read.
pub fn read_frame<K: FrameKind>(input: &mut impl Read) -> Result<Option<Frame<K>>, WireError> {
    let mut header = [0u8; HEADER];
    let mut filled = 0;
    while filled < HEADER {
        match input.read(&mut header[filled..]) {
            Ok(0) if filled == 0 => return Ok(None),
            Ok(0) => return Err(WireError::Truncated),
            Ok(n) => filled += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    let len = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
    if len > MAX_FRAME {
        return Err(WireError::TooLong(len));
    }
    let kind = K::from_code(header[4]).ok_or(WireError::UnknownKind(header[4]))?;
    let number = u32::from_le_bytes([header[5], header[6], header[7], header[8]]);
    let mut body = vec![0u8; len];
    input.read_exact(&mut body).map_err(|e| match e.kind() {
        ErrorKind::UnexpectedEof => WireError::Truncated,
        _ => WireError::Io(e),
    })?;
    Ok(Some(Frame { kind, number, body }))
}
