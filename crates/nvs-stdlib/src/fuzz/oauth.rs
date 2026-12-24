//! The door to the reader of a token server's reply, which is private to
//! `crate::mail::oauth`. This module is that one's child, so it reads it
//! without a wider visibility.

use std::time::Duration;

use super::{parse_reply, read_reply, token_of};
use crate::fuzz::{Peer, verdict};

/// The most bytes one reply of a token server may have.
pub const TOKEN_REPLY_MAX: usize = super::REPLY_CEILING;

/// What a token server's reply gave.
#[derive(Debug, PartialEq, Eq)]
pub struct TokenReply {
    /// The status and the body, where the reply is complete.
    pub reply: Option<(u16, Vec<u8>)>,
    /// The token and how long it lasts, where the reply has a usable one.
    pub token: Option<(String, Option<Duration>)>,
}

/// The reply in `sent`, which arrives in pieces of at most `chunk` octets, or
/// `None` where it is over [`TOKEN_REPLY_MAX`].
///
/// # Panics
///
/// On a `FATAL`, which is a bug.
#[must_use]
pub fn token_reply(sent: &[u8], chunk: usize) -> Option<TokenReply> {
    let raw = read_reply(&mut Peer::sending(sent, chunk).0).ok()?;
    Some(TokenReply {
        reply: parse_reply(&raw),
        token: verdict(token_of(&raw, "mail.fuzz", "example.com", "a fuzz check")),
    })
}
