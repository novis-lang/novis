//! Growth that asks the request's memory limit first, for what this crate builds from a program's
//! input or a server's answer: a request's bytes, a filter's tree and text, a DN's tree and text,
//! the lists of a page, and the schema.
//!
//! A `Vec` or a `String` asks nobody when it grows, and one short item of a program's text may take
//! many times its length in a tree. So each builder grows through this module and stops at the first
//! refusal. A refusal is already recorded on the request then, which ends with the memory `FATAL`,
//! so no program sees what a stopped builder gives.

use std::fmt;

use nvs_runtime::budget::affords_growth;

/// What is wrong with a text whose tree the request cannot afford.
pub(crate) const TOO_LARGE: &str = "the request's memory limit has no room for the rest";

/// Makes room for `more` items in `list`, and gives `false` where the request cannot afford it.
#[inline]
pub(crate) fn grow<T>(list: &mut Vec<T>, more: usize) -> bool {
    if list.capacity() - list.len() >= more {
        return true;
    }
    let affords = affords_growth(list.len(), list.capacity(), more, size_of::<T>());
    if affords {
        list.reserve(more);
    }
    affords
}

/// A copy of `octets`, or `None` where the request cannot afford it.
pub(crate) fn bytes(octets: &[u8]) -> Option<Vec<u8>> {
    affords_growth(0, 0, octets.len(), 1).then(|| octets.to_vec())
}

/// A copy of `text`, or `None` where the request cannot afford it.
pub(crate) fn text(text: &str) -> Option<String> {
    affords_growth(0, 0, text.len(), 1).then(|| text.to_owned())
}

/// `text` in lower case, or `None` where the request cannot afford the copy.
pub(crate) fn lower(name: &str) -> Option<String> {
    let mut lower = text(name)?;
    lower.make_ascii_lowercase();
    Some(lower)
}

/// A text written in pieces, which writes nothing more after a refused growth.
#[derive(Debug, Default)]
pub(crate) struct Text {
    out: String,
    refused: bool,
}

impl Text {
    /// Adds `piece`.
    pub(crate) fn push_str(&mut self, piece: &str) {
        if self.room(piece.len()) {
            self.out.push_str(piece);
        }
    }

    /// Adds `c`.
    pub(crate) fn push(&mut self, c: char) {
        if self.room(c.len_utf8()) {
            self.out.push(c);
        }
    }

    /// Ends the text, for a writer that was refused memory of its own.
    pub(crate) fn refuse(&mut self) {
        self.refused = true;
    }

    /// Whether a growth was refused, so a writer can stop its walk.
    pub(crate) fn refused(&self) -> bool {
        self.refused
    }

    /// The whole text, or an empty one after a refusal.
    pub(crate) fn into_string(self) -> String {
        if self.refused {
            String::new()
        } else {
            self.out
        }
    }

    fn room(&mut self, more: usize) -> bool {
        if self.refused {
            return false;
        }
        if self.out.capacity() - self.out.len() < more {
            if !affords_growth(self.out.len(), self.out.capacity(), more, 1) {
                self.refused = true;
                return false;
            }
            self.out.reserve(more);
        }
        true
    }
}

impl fmt::Write for Text {
    fn write_str(&mut self, piece: &str) -> fmt::Result {
        self.push_str(piece);
        Ok(())
    }
}
