//! The one session channel a connection opens (RFC 4254), its two windows, and the `sftp`
//! subsystem request on it.
//!
//! **One channel, one request.** The client opens one `session` channel and asks for the `sftp`
//! subsystem on it, and sends no other channel type and no other request: no `exec`, no shell, no
//! forwarding. A channel the server opens is refused (`SSH_OPEN_ADMINISTRATIVELY_PROHIBITED`), and
//! a global or channel request from the server that wants a reply is answered with a failure.
//! The test server uses the same type for its end, from [`Channel::accepted`].
//!
//! **Flow control.** This side grants [`WINDOW`] bytes and packets of at most [`PACKET`] bytes,
//! as OpenSSH's session channel does, so 64 SFTP reads of 32 KiB fit in flight at once. Data past
//! the window ends the connection. A byte counts as consumed when the layer above takes it, and
//! the window is granted again once half of it is consumed, so the data waiting to be taken is
//! never more than [`WINDOW`]. Data to send waits while the peer's window is closed and goes out
//! as the peer grants more, in pieces no larger than the peer's packet size.
//!
//! **What it spends:** per channel, at most [`WINDOW`] bytes received and not yet taken, and the
//! bytes the layer above sent that the peer's window has not yet taken. The layer above bounds
//! those with [`Channel::pending`].

use std::collections::VecDeque;

use crate::transport::Transport;
use crate::wire::{Reader, Writer};
use crate::{Error, MAX_PACKET};

pub(crate) const MSG_GLOBAL_REQUEST: u8 = 80;
pub(crate) const MSG_REQUEST_FAILURE: u8 = 82;
pub(crate) const MSG_CHANNEL_OPEN: u8 = 90;
pub(crate) const MSG_CHANNEL_OPEN_CONFIRMATION: u8 = 91;
pub(crate) const MSG_CHANNEL_OPEN_FAILURE: u8 = 92;
pub(crate) const MSG_CHANNEL_WINDOW_ADJUST: u8 = 93;
pub(crate) const MSG_CHANNEL_DATA: u8 = 94;
pub(crate) const MSG_CHANNEL_EXTENDED_DATA: u8 = 95;
pub(crate) const MSG_CHANNEL_EOF: u8 = 96;
pub(crate) const MSG_CHANNEL_CLOSE: u8 = 97;
pub(crate) const MSG_CHANNEL_REQUEST: u8 = 98;
pub(crate) const MSG_CHANNEL_SUCCESS: u8 = 99;
pub(crate) const MSG_CHANNEL_FAILURE: u8 = 100;

/// RFC 4254 § 5.1's `SSH_OPEN_ADMINISTRATIVELY_PROHIBITED`.
const OPEN_PROHIBITED: u32 = 1;

/// The window this side grants: 2 MiB, as OpenSSH's session channel.
pub const WINDOW: u32 = 2 * 1024 * 1024;

/// The largest data packet this side takes: 32 KiB, as OpenSSH's session channel.
pub const PACKET: u32 = 32 * 1024;

/// The largest piece of data sent in one packet, whatever the peer allows: 64 KiB, well inside
/// [`MAX_PACKET`] with the packet's own fields.
const MAX_SEND_PIECE: u32 = 64 * 1024;

/// This side's channel number. There is only one channel.
const LOCAL_ID: u32 = 0;

/// What happened on the channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChannelEvent {
    /// The subsystem is running, and data flows both ways.
    Open,
    /// Bytes the peer sent.
    Data(Vec<u8>),
    /// The peer sends no more data.
    Eof,
    /// The channel is closed.
    Closed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Idle,
    Opening,
    Requesting,
    Open,
    Closed,
}

/// The session channel.
pub(crate) struct Channel {
    state: State,
    remote_id: u32,
    remote_window: u32,
    remote_packet: u32,
    /// What this side still lets the peer send.
    local_window: u32,
    /// Bytes taken by the layer above and not yet granted again.
    consumed: u32,
    /// Bytes waiting for the peer's window; the first `sent` of them are gone.
    pending: Vec<u8>,
    sent: usize,
    close_sent: bool,
    pub(crate) events: VecDeque<ChannelEvent>,
}

impl Channel {
    pub(crate) fn new() -> Self {
        Self {
            state: State::Idle,
            remote_id: 0,
            remote_window: 0,
            remote_packet: 0,
            local_window: WINDOW,
            consumed: 0,
            pending: Vec::new(),
            sent: 0,
            close_sent: false,
            events: VecDeque::new(),
        }
    }

    /// The server's end of a channel the client opened with `remote_id`, its window and its
    /// packet size, and whose open this side has confirmed.
    #[cfg(feature = "test-server")]
    pub(crate) fn accepted(remote_id: u32, window: u32, packet: u32) -> Result<Self, Error> {
        let mut channel = Self::new();
        channel.confirmed(remote_id, window, packet)?;
        channel.state = State::Open;
        Ok(channel)
    }

    pub(crate) fn is_open(&self) -> bool {
        self.state == State::Open
    }

    /// The bytes sent and still waiting for the peer's window.
    pub(crate) fn pending(&self) -> usize {
        self.pending.len() - self.sent
    }

    /// Opens the session channel.
    pub(crate) fn open(&mut self, transport: &mut Transport) -> Result<(), Error> {
        let mut w = Writer::new();
        w.byte(MSG_CHANNEL_OPEN)
            .string(b"session")
            .uint32(LOCAL_ID)
            .uint32(WINDOW)
            .uint32(PACKET);
        transport.send(w.0)?;
        self.state = State::Opening;
        Ok(())
    }

    fn confirmed(&mut self, remote_id: u32, window: u32, packet: u32) -> Result<(), Error> {
        if packet == 0 {
            return Err(Error::Channel(
                "the peer's largest packet holds no data".into(),
            ));
        }
        self.remote_id = remote_id;
        self.remote_window = window;
        self.remote_packet = packet.min(MAX_SEND_PIECE);
        Ok(())
    }

    fn check_recipient(r: &mut Reader<'_>) -> Result<(), Error> {
        if r.uint32()? != LOCAL_ID {
            return Err(Error::Protocol(
                "a message names a channel that is not open".into(),
            ));
        }
        Ok(())
    }

    /// Reads one connection-protocol message.
    pub(crate) fn on_message(
        &mut self,
        transport: &mut Transport,
        payload: &[u8],
    ) -> Result<(), Error> {
        let mut r = Reader::new(&payload[1..]);
        match payload[0] {
            MSG_GLOBAL_REQUEST => {
                let _name = r.string()?;
                if r.boolean()? {
                    transport.reply(vec![MSG_REQUEST_FAILURE])?;
                }
                Ok(())
            }
            MSG_CHANNEL_OPEN => {
                let _kind = r.string()?;
                let sender = r.uint32()?;
                let mut w = Writer::new();
                w.byte(MSG_CHANNEL_OPEN_FAILURE)
                    .uint32(sender)
                    .uint32(OPEN_PROHIBITED)
                    .string(b"this client opens no channels for the server")
                    .string(b"");
                transport.reply(w.0)
            }
            MSG_CHANNEL_OPEN_CONFIRMATION if self.state == State::Opening => {
                Self::check_recipient(&mut r)?;
                let (sender, window, packet) = (r.uint32()?, r.uint32()?, r.uint32()?);
                self.confirmed(sender, window, packet)?;
                let mut w = Writer::new();
                w.byte(MSG_CHANNEL_REQUEST)
                    .uint32(self.remote_id)
                    .string(b"subsystem")
                    .boolean(true)
                    .string(b"sftp");
                transport.send(w.0)?;
                self.state = State::Requesting;
                Ok(())
            }
            MSG_CHANNEL_OPEN_FAILURE if self.state == State::Opening => {
                Self::check_recipient(&mut r)?;
                let reason = r.uint32()?;
                let text = String::from_utf8_lossy(r.string()?).into_owned();
                Err(Error::Channel(format!(
                    "the server did not open a session channel (reason {reason}): {text}"
                )))
            }
            MSG_CHANNEL_SUCCESS if self.state == State::Requesting => {
                Self::check_recipient(&mut r)?;
                self.state = State::Open;
                self.events.push_back(ChannelEvent::Open);
                self.flush(transport)
            }
            MSG_CHANNEL_FAILURE if self.state == State::Requesting => {
                Self::check_recipient(&mut r)?;
                Err(Error::Channel(
                    "the server did not start its sftp subsystem".into(),
                ))
            }
            MSG_CHANNEL_REQUEST if self.state != State::Idle => {
                Self::check_recipient(&mut r)?;
                let _name = r.string()?;
                if r.boolean()? {
                    let mut w = Writer::new();
                    w.byte(MSG_CHANNEL_FAILURE).uint32(self.remote_id);
                    transport.reply(w.0)?;
                }
                Ok(())
            }
            MSG_CHANNEL_WINDOW_ADJUST if self.state != State::Idle => {
                Self::check_recipient(&mut r)?;
                let more = r.uint32()?;
                self.remote_window = self.remote_window.saturating_add(more);
                self.flush(transport)
            }
            MSG_CHANNEL_DATA if self.state == State::Open => {
                Self::check_recipient(&mut r)?;
                let data = r.string()?;
                self.receive(data.len())?;
                self.events.push_back(ChannelEvent::Data(data.to_vec()));
                Ok(())
            }
            MSG_CHANNEL_EXTENDED_DATA if self.state == State::Open => {
                Self::check_recipient(&mut r)?;
                let _kind = r.uint32()?;
                let data = r.string()?;
                // The server's error stream is read and discarded, so it is consumed at once.
                self.receive(data.len())?;
                self.consume(transport, data.len())
            }
            MSG_CHANNEL_EOF if self.state != State::Idle => {
                Self::check_recipient(&mut r)?;
                self.events.push_back(ChannelEvent::Eof);
                Ok(())
            }
            MSG_CHANNEL_CLOSE if self.state != State::Idle => {
                Self::check_recipient(&mut r)?;
                self.send_close(transport)?;
                self.state = State::Closed;
                self.events.push_back(ChannelEvent::Closed);
                Ok(())
            }
            number => Err(Error::Protocol(format!(
                "message {number} arrived on a channel in state {:?}",
                self.state
            ))),
        }
    }

    /// Takes `len` bytes off this side's window, or refuses data past it.
    fn receive(&mut self, len: usize) -> Result<(), Error> {
        let len = u32::try_from(len).unwrap_or(u32::MAX);
        if len > self.local_window {
            return Err(Error::Protocol(
                "the peer sent more data than the window allows".into(),
            ));
        }
        self.local_window -= len;
        Ok(())
    }

    /// Counts `len` bytes as taken by the layer above, and grants the window again once half of
    /// it is taken.
    pub(crate) fn consume(&mut self, transport: &mut Transport, len: usize) -> Result<(), Error> {
        self.consumed = self
            .consumed
            .saturating_add(u32::try_from(len).unwrap_or(u32::MAX));
        if self.consumed >= WINDOW / 2 && self.state == State::Open {
            let mut w = Writer::new();
            w.byte(MSG_CHANNEL_WINDOW_ADJUST)
                .uint32(self.remote_id)
                .uint32(self.consumed);
            transport.send(w.0)?;
            self.local_window = self.local_window.saturating_add(self.consumed);
            self.consumed = 0;
        }
        Ok(())
    }

    /// Queues `data` for the peer, and sends what its window allows. Before the subsystem runs,
    /// it waits.
    pub(crate) fn send(&mut self, transport: &mut Transport, data: &[u8]) -> Result<(), Error> {
        if self.state == State::Closed || self.close_sent {
            return Err(Error::Channel("the channel is closed".into()));
        }
        self.pending.extend_from_slice(data);
        self.flush(transport)
    }

    fn flush(&mut self, transport: &mut Transport) -> Result<(), Error> {
        if self.state != State::Open {
            return Ok(());
        }
        while self.sent < self.pending.len() && self.remote_window > 0 {
            let left = self.pending.len() - self.sent;
            // Both bounds are `u32`, so the piece is too.
            let piece = u32::try_from(left)
                .unwrap_or(u32::MAX)
                .min(self.remote_window)
                .min(self.remote_packet);
            let end = self.sent + piece as usize;
            let mut w = Writer::new();
            w.byte(MSG_CHANNEL_DATA)
                .uint32(self.remote_id)
                .string(&self.pending[self.sent..end]);
            debug_assert!(w.0.len() < MAX_PACKET);
            transport.send(w.0)?;
            self.sent = end;
            self.remote_window -= piece;
        }
        if self.sent == self.pending.len() {
            self.pending.clear();
            self.sent = 0;
        }
        Ok(())
    }

    fn send_close(&mut self, transport: &mut Transport) -> Result<(), Error> {
        if !self.close_sent {
            let mut w = Writer::new();
            w.byte(MSG_CHANNEL_CLOSE).uint32(self.remote_id);
            transport.send(w.0)?;
            self.close_sent = true;
        }
        Ok(())
    }

    /// Ends the channel from this side. The peer's `CLOSE` answers it.
    pub(crate) fn close(&mut self, transport: &mut Transport) -> Result<(), Error> {
        if matches!(self.state, State::Open | State::Requesting) {
            self.send_close(transport)?;
        }
        Ok(())
    }
}
