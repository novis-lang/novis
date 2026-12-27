//! Novis: the question the parser asks before one of its tables grows.
//!
//! A text of short blocks makes many times its own size in tree nodes, so the
//! caller has to be able to stop the parse before that memory is taken. It
//! gives a plain function, which stops the parse by an unwind. It is no
//! thread-local, because a callback of the program may park in the middle of a
//! render, and another task of the same thread would then find it.
//!
//! The question costs one compare per push, and one call per growth.
//!
//! A text the parser builds asks too: a title with an entity, a code span over
//! two lines, a tag in a block quote. Only the texts of the math and the smart
//! punctuation extensions do not, because Novis turns neither on.

use std::collections::HashMap;

use crate::strings::CowStr;

/// Called with the bytes a table is about to allocate.
pub type Afford = fn(usize);

/// The [`Afford`] of a parser with no limit.
pub(crate) fn unasked(_: usize) {}

/// The bytes of the block a full list of `capacity` items moves into. The old
/// block is still there while the items move, so all of the new one counts.
pub(crate) fn doubled<T>(capacity: usize) -> usize {
    capacity
        .saturating_mul(2)
        .max(4)
        .saturating_mul(size_of::<T>())
}

/// Asks for the block one more push onto `items` allocates, if it does.
#[inline]
pub(crate) fn before_push<T>(items: &Vec<T>, afford: Afford) {
    if items.len() == items.capacity() {
        afford(doubled::<T>(items.capacity()));
    }
}

/// Asks for the block a buffer of `len` bytes moves into for `more` bytes, if
/// it does. A `String` and a `Vec<u8>` at least double.
#[inline]
fn before_extend(len: usize, capacity: usize, more: usize, afford: Afford) {
    if more > capacity - len {
        afford(len.saturating_add(more).max(doubled::<u8>(capacity)));
    }
}

/// Appends `more` to `out`, and asks first if `out` grows.
#[inline]
pub(crate) fn push_str(out: &mut String, more: &str, afford: Afford) {
    before_extend(out.len(), out.capacity(), more.len(), afford);
    out.push_str(more);
}

/// [`push_str`] for bytes.
#[inline]
pub(crate) fn push_bytes(out: &mut Vec<u8>, more: &[u8], afford: Afford) {
    before_extend(out.len(), out.capacity(), more.len(), afford);
    out.extend_from_slice(more);
}

/// An empty text with room for `len` bytes.
pub(crate) fn with_room(len: usize, afford: Afford) -> String {
    afford(len);
    String::with_capacity(len)
}

/// `text` as a [`CowStr`]. That gives back the room `text` does not use, and
/// the bytes may move to a new block, so it asks for that block.
pub(crate) fn finished<'a>(text: String, afford: Afford) -> CowStr<'a> {
    if text.len() < text.capacity() {
        afford(text.len());
    }
    text.into()
}

/// A copy of `text`, which allocates only where `text` has a block of its own.
pub(crate) fn copy<'a>(text: &CowStr<'a>, afford: Afford) -> CowStr<'a> {
    if let CowStr::Boxed(text) = text {
        afford(text.len());
    }
    text.clone()
}

/// A copy of `text` that borrows nothing.
pub(crate) fn owned(text: &str, afford: Afford) -> String {
    if !text.is_empty() {
        afford(text.len());
    }
    text.to_owned()
}

/// Asks for the block one more key in `map` allocates, if it does. A map
/// keeps an eighth of its slots free and has one byte more per slot, so three
/// times the old capacity is at least the new block.
#[inline]
pub(crate) fn before_insert<K, V, S>(map: &HashMap<K, V, S>, afford: Afford) {
    if map.len() == map.capacity() {
        afford(
            map.capacity()
                .saturating_mul(3)
                .max(4)
                .saturating_mul(size_of::<(K, V)>() + 1),
        );
    }
}
