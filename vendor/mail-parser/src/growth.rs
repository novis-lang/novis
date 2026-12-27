//! Novis patch: a limit on the memory one parse takes.
//!
//! A header line of three bytes takes a record of about 50, and so do a short address and a
//! short id, so a parse can take many times the size of its message. [`with`] sets a function for
//! the parses of this thread. Each table asks it before it grows, and the header block asks it once
//! per field for the text it decoded. A charset decoder asks it for the whole text before it writes,
//! and gives an empty text after a refusal.
//!
//! Once the function has returned `false`, no table grows until [`with`] returns. The parser then
//! stops at the next field, and the message is cut there. Its caller knows that the function
//! refused, and must not use the message.

use std::cell::Cell;

/// What one call of [`with`] has on this thread.
#[derive(Clone, Copy)]
struct State {
    /// Whether that many more bytes may be allocated.
    may_grow: Option<fn(usize) -> bool>,
    refused: bool,
}

const IDLE: State = State {
    may_grow: None,
    refused: false,
};

std::thread_local! {
    static STATE: Cell<State> = const { Cell::new(IDLE) };
}

#[cfg(debug_assertions)]
std::thread_local! {
    static LINE_BYTES: Cell<usize> = const { Cell::new(0) };
}

/// Adds to [`line_bytes`].
#[cfg(debug_assertions)]
pub(crate) fn count_line(bytes: usize) {
    LINE_BYTES.with(|cell| cell.set(cell.get().saturating_add(bytes)));
}

/// The bytes this thread read to find the ends of delimiter lines. A debug build counts them for
/// the test that no long line is read once per part.
#[cfg(debug_assertions)]
pub fn line_bytes() -> usize {
    LINE_BYTES.with(Cell::get)
}

/// Runs `call`, and stops each parse inside it once `may_grow` returns `false`.
///
/// The state that was there before is back on every way out, so calls may nest.
pub fn with<T>(may_grow: fn(usize) -> bool, call: impl FnOnce() -> T) -> T {
    struct Restore(State);
    impl Drop for Restore {
        fn drop(&mut self) {
            STATE.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(STATE.with(|cell| {
        cell.replace(State {
            may_grow: Some(may_grow),
            ..IDLE
        })
    }));
    call()
}

/// Whether `bytes` more may be allocated. `false` for every call after a refusal.
pub(crate) fn allows(bytes: usize) -> bool {
    STATE.with(|cell| {
        let mut state = cell.get();
        if !state.refused {
            state.refused = state.may_grow.is_some_and(|may_grow| !may_grow(bytes));
            cell.set(state);
        }
        !state.refused
    })
}

/// An empty text with room for `bytes`, or `None` after a refusal.
pub(crate) fn text_of(bytes: usize) -> Option<String> {
    allows(bytes).then(|| String::with_capacity(bytes))
}

/// Makes room for `bytes` more in `out`, and gives whether it has it. It asks for the whole new
/// block, because the old block and the new one are both there while the text moves.
pub(crate) fn reserve(out: &mut String, bytes: usize) -> bool {
    if out.capacity() - out.len() >= bytes {
        return true;
    }
    let block = out
        .len()
        .saturating_add(bytes)
        .max(out.capacity().saturating_mul(2));
    let fits = allows(block);
    if fits {
        out.reserve(bytes);
    }
    fits
}

/// [`reserve`] for bytes.
pub(crate) fn reserve_bytes(out: &mut Vec<u8>, bytes: usize) -> bool {
    if out.capacity() - out.len() >= bytes {
        return true;
    }
    let block = out
        .len()
        .saturating_add(bytes)
        .max(out.capacity().saturating_mul(2));
    let fits = allows(block);
    if fits {
        out.reserve(bytes);
    }
    fits
}

/// The bytes `encodify` reserves past the length of a quoted-printable text, to decode in blocks.
const DECODE_SLACK: usize = 64;

/// [`reserve_bytes`] for the decoding of an encoded word of `bytes` in the header. The decoder
/// reserves [`DECODE_SLACK`] more, which would double a full `out` with no ask.
pub(crate) fn reserve_word(out: &mut Vec<u8>, bytes: usize) -> bool {
    reserve_bytes(out, bytes.saturating_add(DECODE_SLACK))
}

/// Makes room for `count` more items in `items`, and gives whether it has it. It asks for the
/// whole new block, as [`reserve`] does.
pub(crate) fn reserve_items<T>(items: &mut Vec<T>, count: usize) -> bool {
    if items.capacity() - items.len() >= count {
        return true;
    }
    let block = items
        .len()
        .saturating_add(count)
        .max(items.capacity().saturating_mul(2));
    let fits = allows(block.saturating_mul(size_of::<T>()));
    if fits {
        items.reserve(count);
    }
    fits
}

/// Adds `text` to `out`, or nothing after a refusal.
pub(crate) fn push_str(out: &mut String, text: &str) {
    if reserve(out, text.len()) {
        out.push_str(text);
    }
}

/// Whether one more item fits in `items`. A full vector asks for the block it doubles to, because
/// the old block and the new one are both there while it moves.
#[inline]
pub(crate) fn has_room<T>(items: &Vec<T>) -> bool {
    items.len() < items.capacity()
        || allows(
            items
                .capacity()
                .max(4)
                .saturating_mul(2)
                .saturating_mul(size_of::<T>()),
        )
}
