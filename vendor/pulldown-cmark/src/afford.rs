//! Novis: the question the parser asks before one of its tables grows.
//!
//! A text of short blocks makes many times its own size in tree nodes, so the
//! caller has to be able to stop the parse before that memory is taken. It
//! gives a plain function, which stops the parse by an unwind. It is no
//! thread-local, because a callback of the program may park in the middle of a
//! render, and another task of the same thread would then find it.
//!
//! The question costs one compare per push, and one call per growth.

use std::collections::HashMap;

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
