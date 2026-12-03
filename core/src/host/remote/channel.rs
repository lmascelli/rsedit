//! The channels of a remote process, as the editor reads and writes them:
//! `ChannelReader`, its output or its errors as a `Read`, which grants the
//! agent its window back as the bytes are read; `ChannelWriter`, its input as
//! a `Write`, which sends no more than the agent has granted.
//!
//! Design: `doc/architettura-editor.typ, <remoto-connessione>`.
use super::connection::{Connection, Lane, PIECE, Shared, WINDOW};
use crate::wire::{Frame, Kind, Writer};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::{Arc, PoisonError};
use std::time::Instant;

/// What has come from the agent on a channel, and has not been read yet.
#[derive(Default)]
pub(super) struct Incoming {
    pub(super) bytes: VecDeque<u8>,
    /// Its `Eof` has come.
    pub(super) ended: bool,
    /// Its reader has gone before its end: what comes is dropped, and
    /// granted back, so that the process is not held by nobody.
    pub(super) abandoned: bool,
}

/// Returns the `Window` frame that grants BYTES more on CHANNEL.
pub(super) fn window(channel: u32, bytes: u64) -> Frame<Kind> {
    let mut w = Writer::new();
    w.u64(bytes);
    Frame {
        kind: Kind::Window,
        number: channel,
        body: w.into_bytes(),
    }
}

impl Connection {
    /// Returns the reader of CHANNEL, the output or the errors of a process:
    /// what has come on it already is there.
    pub(crate) fn reader(&self, channel: u32) -> ChannelReader {
        self.shared.lock().incoming.entry(channel).or_default();
        ChannelReader {
            shared: Arc::clone(&self.shared),
            channel,
            read: 0,
        }
    }

    /// Returns the writer of CHANNEL, the input of a process.
    pub(crate) fn writer(&self, channel: u32) -> ChannelWriter {
        ChannelWriter {
            shared: Arc::clone(&self.shared),
            channel,
            ended: false,
        }
    }
}

/// A channel from the agent, read as a pipe is: a read waits for bytes, and
/// returns none at the channel's end. The bytes read are granted back to the
/// agent, which until then sends no more than its window: a reader that does
/// not read holds the process, as a full pipe does.
pub(crate) struct ChannelReader {
    shared: Arc<Shared>,
    channel: u32,
    /// Bytes read and not granted back yet: they are granted a quarter of
    /// the window at a time, not a frame for each read.
    read: u64,
}

impl ChannelReader {
    /// Waits until at least BYTES wait to be read, the channel or the
    /// connection has ended, or DEADLINE has passed, and returns how many
    /// wait. Reads nothing, and so grants nothing.
    pub(crate) fn wait_for(&self, bytes: usize, deadline: Instant) -> usize {
        let mut inner = self.shared.lock();
        loop {
            let incoming = inner.incoming.entry(self.channel).or_default();
            let (waiting, ended) = (incoming.bytes.len(), incoming.ended);
            if waiting >= bytes || ended || inner.over().is_some() {
                return waiting;
            }
            match self.shared.wait_until(inner, deadline) {
                Some(again) => inner = again,
                None => return waiting,
            }
        }
    }
}

impl Read for ChannelReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut inner = self.shared.lock();
        loop {
            let incoming = inner.incoming.entry(self.channel).or_default();
            if !incoming.bytes.is_empty() {
                let n = incoming.bytes.read(buf)?;
                self.read += n as u64;
                if self.read >= WINDOW / 4 {
                    let granted = window(self.channel, std::mem::take(&mut self.read));
                    self.shared.queue(&mut inner, granted, Lane::Control);
                }
                return Ok(n);
            }
            if incoming.ended {
                return Ok(0);
            }
            if let Some(why) = inner.over() {
                return Err(why.into());
            }
            inner = self
                .shared
                .changed
                .wait(inner)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Drop for ChannelReader {
    fn drop(&mut self) {
        let mut inner = self.shared.lock();
        let Some(incoming) = inner.incoming.get_mut(&self.channel) else {
            return;
        };
        if incoming.ended {
            inner.incoming.remove(&self.channel);
            return;
        }
        incoming.abandoned = true;
        let granted = self.read + incoming.bytes.len() as u64;
        incoming.bytes.clear();
        if granted > 0 {
            self.shared
                .queue(&mut inner, window(self.channel, granted), Lane::Control);
        }
    }
}

/// A channel to the agent, written as a pipe is: a write waits while the
/// agent has granted nothing, and sends at most a piece. Closed, or dropped,
/// it sends the channel's end.
pub(crate) struct ChannelWriter {
    shared: Arc<Shared>,
    channel: u32,
    ended: bool,
}

impl ChannelWriter {
    /// Ends the channel: the process reads what was written, then its end.
    pub(crate) fn close(mut self) -> io::Result<()> {
        self.end()
    }

    fn end(&mut self) -> io::Result<()> {
        if std::mem::replace(&mut self.ended, true) {
            return Ok(());
        }
        let mut inner = self.shared.lock();
        inner.outgoing.remove(&self.channel);
        if let Some(why) = inner.over() {
            return Err(why.into());
        }
        let eof = Frame {
            kind: Kind::Eof,
            number: self.channel,
            body: Vec::new(),
        };
        self.shared.queue(&mut inner, eof, Lane::Interactive);
        Ok(())
    }
}

impl Write for ChannelWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.ended {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let mut inner = self.shared.lock();
        loop {
            if let Some(why) = inner.over() {
                return Err(why.into());
            }
            let window = inner.outgoing.entry(self.channel).or_insert(WINDOW);
            if *window > 0 {
                let n = buf.len().min(PIECE).min(*window as usize);
                *window -= n as u64;
                let data = Frame {
                    kind: Kind::Data,
                    number: self.channel,
                    body: buf[..n].to_vec(),
                };
                self.shared.queue(&mut inner, data, Lane::Interactive);
                return Ok(n);
            }
            inner = self
                .shared
                .changed
                .wait(inner)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// The bytes written are queued already, and the writer sends them as
    /// soon as their turn comes.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for ChannelWriter {
    fn drop(&mut self) {
        let _ = self.end();
    }
}
