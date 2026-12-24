//! The door to the reader of an SMTP server's replies, which is private to
//! `crate::mail::smtp`. This module is that one's child, so it reads it
//! without a wider visibility.

use super::Session;
use crate::fuzz::{Peer, verdict};

/// The most lines one reply may have.
pub const SMTP_REPLY_LINES: usize = super::REPLY_LINES;

/// The most bytes one line of a reply may have.
pub const SMTP_LINE_MAX: usize = super::REPLY_LINE_CEILING;

/// Every SMTP reply at the front of `sent`, as its code and its lines, up to the
/// first one the reader refuses. The bytes arrive in pieces of at most `chunk`
/// octets, and then the connection is closed.
///
/// # Panics
///
/// On a `FATAL`, which is a bug.
#[must_use]
pub fn smtp_replies(sent: &[u8], chunk: usize) -> Vec<(i64, Vec<String>)> {
    let mut session = Session {
        stream: Peer::sending(sent, chunk).0,
        held: Vec::new(),
        extensions: Vec::new(),
        after_dot: false,
        refused: None,
    };
    std::iter::from_fn(|| verdict(session.reply("a command", "a fuzz check"))).collect()
}
