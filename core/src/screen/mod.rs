//! The screen on the wire, for a front end in another process than its
//! editor: a `FrameSnapshot` written with the fields of `wire/`, whole or as
//! its difference by rows from one before, and what the front end sends back.
//!
//! Design: `doc/architettura-editor.typ, <remoto-protocollo>`.
mod events;
mod snapshot;

pub use events::Input;
pub use snapshot::{read_snapshot, write_snapshot};

use crate::wire::{FrameKind, Reader, WireError, Writer};

/// The version of the screen's protocol, apart from the agent's: a server
/// outlives the client that updates, and the two may differ.
pub const SCREEN_PROTOCOL: u32 = 1;

/// The types of the screen's frames. The code of `Hello` never changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Message {
    /// Either way, first: a [`ScreenHello`].
    Hello = 1,
    /// Server to client: a snapshot, whole or as a difference, numbered by
    /// the frame.
    Snapshot = 2,
    /// Client to server: the snapshot of the frame's number is drawn, and the
    /// next may come.
    Ack = 3,
    /// Client to server: an [`Input`].
    Input = 4,
}

impl Message {
    /// Every type, in the order of the codes.
    pub const ALL: [Message; 4] = [
        Message::Hello,
        Message::Snapshot,
        Message::Ack,
        Message::Input,
    ];
}

impl FrameKind for Message {
    fn code(self) -> u8 {
        self as u8
    }

    fn from_code(code: u8) -> Option<Self> {
        Message::ALL.into_iter().find(|kind| kind.code() == code)
    }
}

/// The first frame each side writes: the screen protocol it speaks and the
/// version of rsedit, so that a client which does not speak the session's
/// says which version the session is. Its form never changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScreenHello {
    pub protocol: u32,
    pub version: String,
}

impl ScreenHello {
    pub fn write(&self, w: &mut Writer) {
        w.u32(self.protocol).text(&self.version);
    }

    pub fn read(r: &mut Reader) -> Result<ScreenHello, WireError> {
        Ok(ScreenHello {
            protocol: r.u32()?,
            version: r.text()?,
        })
    }
}
