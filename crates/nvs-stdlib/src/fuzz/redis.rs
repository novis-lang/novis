//! The door to the reader of a shared store's replies, which is private to
//! `crate::cache::redis`. This module is that one's child, so it reads it
//! without a wider visibility.

use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr};

use super::{Reply, Target, Wire};

/// The most bytes one reply may take, every element together.
pub const REDIS_REPLY_MAX: usize = super::REPLY_CEILING;

/// One reply of a shared store.
#[derive(Debug, PartialEq, Eq)]
pub enum RedisReply {
    /// A status word, such as `OK`.
    Simple(String),
    /// The store's own error text.
    Error(String),
    /// The bytes of one value.
    Bulk(Vec<u8>),
    /// No value.
    Nil,
    /// An integer.
    Number(i64),
    /// A list of integers, or an empty list.
    Array(Vec<i64>),
    /// A list of values.
    Strings(Vec<Vec<u8>>),
}

/// A connection that hands out `bytes` in pieces of at most `chunk` octets, and
/// then is closed.
struct Pieces<'a> {
    bytes: &'a [u8],
    chunk: usize,
}

impl Read for Pieces<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let take = self.chunk.min(self.bytes.len()).min(out.len());
        let (head, tail) = self.bytes.split_at(take);
        out[..take].copy_from_slice(head);
        self.bytes = tail;
        Ok(take)
    }
}

/// The one reply in `bytes`, arriving in pieces of at most `chunk` octets.
///
/// # Errors
///
/// The refusal's text, where the connection is closed for these bytes. Bytes
/// after a reply are refused only where they arrive with its last piece,
/// because the reader asks for none once the reply is whole.
pub fn redis_reply(bytes: &[u8], chunk: usize) -> Result<RedisReply, String> {
    let target = Target::Tcp(SocketAddr::from((Ipv4Addr::LOCALHOST, super::DEFAULT_PORT)));
    let read = Wire {
        stream: &mut Pieces {
            bytes,
            chunk: chunk.max(1),
        },
        target: &target,
        buf: Vec::new(),
        at: 0,
    }
    .reply()?;
    Ok(match read {
        Reply::Simple(word) => RedisReply::Simple(word),
        Reply::Error(why) => RedisReply::Error(why),
        Reply::Bulk(bytes) => RedisReply::Bulk(bytes),
        Reply::Nil => RedisReply::Nil,
        Reply::Number(n) => RedisReply::Number(n),
        Reply::Array(numbers) => RedisReply::Array(numbers),
        Reply::Strings(strings) => RedisReply::Strings(strings),
    })
}
