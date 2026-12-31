//! The door to the framing of a reply's body, which is private to
//! `crate::http::transport`. This module is that one's child, so it reads it
//! without a wider visibility.

use std::time::{Duration, Instant};

use super::{Connection, Frame, Framed, Incoming, Session};
use crate::fuzz::{Peer, verdict};

/// How long a body waits for its peer. [`Peer`] never waits, so this is an hour: the bound must not
/// end a body that Miri or a loaded machine reads slowly.
const PATIENCE: Duration = Duration::from_secs(3600);

/// What ends the body of a reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyFrame {
    /// `Transfer-Encoding: chunked`.
    Chunked,
    /// `Content-Length`, with this value.
    Sized(u64),
    /// The end of the connection.
    UntilClose,
}

/// The body of one reply, read to its end.
#[derive(Debug, PartialEq, Eq)]
pub struct ReplyBody {
    /// The bytes of the body.
    pub body: Vec<u8>,
    /// How many of the bytes sent came after the body's end.
    pub after: usize,
}

impl Connection for Peer {
    fn bound_by(&mut self, _: Option<Instant>) {}

    fn tls(&self) -> Option<Session> {
        None
    }

    fn has_waiting(&mut self) -> bool {
        false
    }
}

impl From<ReplyFrame> for Frame {
    fn from(frame: ReplyFrame) -> Self {
        match frame {
            ReplyFrame::Chunked => Self::Chunked,
            ReplyFrame::Sized(length) => Self::Sized(length),
            ReplyFrame::UntilClose => Self::UntilClose,
        }
    }
}

/// The body in `sent`, or `None` where the reader refuses it.
///
/// The first `beside` bytes arrive with the reply's head, and the others in
/// pieces of at most `chunk` octets. Then the connection is closed.
///
/// # Panics
///
/// On a `FATAL`, which is a bug.
#[must_use]
pub fn reply_body(
    sent: &[u8],
    frame: ReplyFrame,
    beside: usize,
    chunk: usize,
) -> Option<ReplyBody> {
    let (raw, rest) = sent.split_at(beside.min(sent.len()));
    let (peer, unread) = Peer::sending(rest, chunk);
    let mut framed = verdict(Framed::over(
        Box::new(peer),
        raw.to_vec(),
        frame.into(),
        PATIENCE,
        Instant::now() + PATIENCE,
        "a fuzz check",
        None,
    ))?;
    let mut body = Vec::new();
    loop {
        body.extend_from_slice(framed.held());
        framed.consume(framed.held().len());
        if framed.ended() {
            break;
        }
        verdict(framed.pull())?;
    }
    Some(ReplyBody {
        body,
        after: framed.raw.len() + unread.get(),
    })
}

/// A streamed body of a known length, for the door to the event stream.
///
/// Each read clears the buffer it reads into, and the build of a search does
/// that one byte at a time. A read of a body with a length asks for no more
/// than is left. A read of a body that ends with its connection asks for
/// 64 KiB, which leaves a search about 14 inputs per second.
pub(in crate::http) fn streamed(sent: &[u8], chunk: usize) -> Option<Incoming> {
    verdict(Incoming::over(
        Box::new(Peer::sending(sent, chunk).0),
        Vec::new(),
        Frame::Sized(u64::try_from(sent.len()).expect("a length fits")),
        PATIENCE,
        Instant::now() + PATIENCE,
        "a fuzz check",
        None,
    ))
}
