//! The buffer a rendering is written into, which asks before it grows.
//!
//! This crate depends on no `nvs-*` crate, so it cannot read a request's memory
//! limit. The caller passes the question instead, as an [`Afford`]:
//! `nvs_runtime::budget::affords` for a request, and [`always`] for a caller
//! with no limit.

use std::{fmt, io};

/// Whether the caller may allocate this many bytes more.
pub type Afford = fn(usize) -> bool;

/// The [`Afford`] of a caller with no limit.
pub(crate) fn always(_: usize) -> bool {
    true
}

/// The smallest block a rendering starts with, so a short line grows once.
const FIRST: usize = 128;

/// A growing text that asks for each new block before it allocates it.
///
/// A refusal frees what was written, and everything written after it is
/// dropped. So a rendering needs no check of its own between two pieces, and
/// [`Self::finish`] answers `None` for it.
pub(crate) struct Out {
    /// The text so far. Only whole pieces of text are put into it.
    bytes: Vec<u8>,
    /// The question asked before each growth.
    afford: Afford,
    /// Whether a growth was refused.
    over: bool,
}

impl Out {
    /// An empty text that asks `afford`.
    pub(crate) fn new(afford: Afford) -> Self {
        Self {
            bytes: Vec::new(),
            afford,
            over: false,
        }
    }

    /// Whether a growth was refused.
    pub(crate) fn is_over(&self) -> bool {
        self.over
    }

    /// Adds `text`, or drops it after a refusal.
    pub(crate) fn push_str(&mut self, text: &str) {
        self.put(text.as_bytes());
    }

    /// Adds `piece`. A growth asks for the whole new block, because the old one
    /// is there until its bytes are moved.
    fn put(&mut self, piece: &[u8]) {
        let needed = self.bytes.len().saturating_add(piece.len());
        if needed > self.bytes.capacity() {
            let grown = needed
                .max(self.bytes.capacity().saturating_mul(2))
                .max(FIRST);
            if self.over || !(self.afford)(grown) {
                self.over = true;
                self.bytes = Vec::new();
                return;
            }
            self.bytes.reserve_exact(grown - self.bytes.len());
        }
        self.bytes.extend_from_slice(piece);
    }

    /// The text, or `None` after a refusal.
    pub(crate) fn finish(self) -> Option<String> {
        if self.over {
            return None;
        }
        // Every piece is text, so the second arm is never reached.
        Some(
            String::from_utf8(self.bytes)
                .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned()),
        )
    }
}

impl fmt::Write for Out {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.push_str(text);
        Ok(())
    }
}

/// The JSON writer's door. A refusal is an error here, so the writer stops at
/// the piece that was refused.
impl io::Write for Out {
    fn write(&mut self, piece: &[u8]) -> io::Result<usize> {
        self.put(piece);
        if self.over {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        Ok(piece.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A writer that keeps nothing and counts what it is given.
#[derive(Default)]
pub(crate) struct Counted(pub(crate) usize);

impl io::Write for Counted {
    fn write(&mut self, piece: &[u8]) -> io::Result<usize> {
        self.0 = self.0.saturating_add(piece.len());
        Ok(piece.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
