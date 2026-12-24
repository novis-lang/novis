//! The fuzzing seam: the doors to the readers of a database server's replies,
//! for the checks in `nvs-fuzz-checks` that the targets under
//! `fuzz/fuzz_targets/` and a plain `cargo test` both run
//! (`rule:testing/a-fuzz-search-gates-nothing`).
//!
//! **One hidden module rather than a wider visibility on each reader.** Each
//! door is a child module of the driver it reads, in `fuzz/`, and is named
//! again here. It takes the bytes a server sends and gives plain data. Nothing
//! here is called on a request path, and it spends nothing until a target
//! calls it.

use std::io::{self, Read, Write};

pub use crate::mysql::fuzz_door::*;
pub use crate::pg::fuzz_door::*;
pub use crate::tds::fuzz_door::*;

/// A connection that hands out its bytes in pieces of at most `chunk` octets,
/// and then is closed. What is written to it is dropped.
pub(crate) struct Sent<'a> {
    rest: &'a [u8],
    chunk: usize,
}

impl<'a> Sent<'a> {
    /// The connection a server sent `bytes` on.
    pub(crate) fn over(bytes: &'a [u8], chunk: usize) -> Self {
        Self {
            rest: bytes,
            chunk: chunk.max(1),
        }
    }
}

impl Read for Sent<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let take = self.chunk.min(self.rest.len()).min(out.len());
        let (now, rest) = self.rest.split_at(take);
        out[..take].copy_from_slice(now);
        self.rest = rest;
        Ok(take)
    }
}

impl Write for Sent<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
