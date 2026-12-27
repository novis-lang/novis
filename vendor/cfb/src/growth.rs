//! Novis patch: a limit on the memory one compound file takes.
//!
//! A directory entry of 128 bytes in the file takes several times that in memory: the entry
//! itself, its name twice, and its place in the index and in the sets that check the tree. The
//! sector tables take up to three times their size while they grow. [`with`] sets a function for
//! the files this thread opens, reads and writes. Each table asks it before it grows.
//!
//! Once the function has returned `false`, no table grows until [`with`] returns, and each call
//! that needs one to grow is an error. A walk of the entries of a storage ends early instead. The
//! caller asks [`refused`], and must not use what it read or wrote.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hash};
use std::io;
use std::mem::size_of;

/// What one call of [`with`] has on this thread.
#[derive(Clone, Copy)]
struct State {
    /// Whether that many more bytes may be allocated.
    may_grow: Option<fn(usize) -> bool>,
    refused: bool,
}

const IDLE: State = State { may_grow: None, refused: false };

std::thread_local! {
    static STATE: Cell<State> = const { Cell::new(IDLE) };
}

/// Runs `call`, and stops the growth of each compound file inside it once
/// `may_grow` returns `false`.
///
/// The state that was there before is back on every way out, so calls may
/// nest.
pub fn with<T>(may_grow: fn(usize) -> bool, call: impl FnOnce() -> T) -> T {
    struct Restore(State);
    impl Drop for Restore {
        fn drop(&mut self) {
            STATE.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(STATE.with(|cell| {
        cell.replace(State { may_grow: Some(may_grow), refused: false })
    }));
    call()
}

/// Whether the function of the innermost [`with`] has returned `false`.
pub fn refused() -> bool {
    STATE.with(|cell| cell.get().refused)
}

/// Whether `bytes` more may be allocated. `false` for every call after a
/// refusal.
pub(crate) fn allows(bytes: usize) -> bool {
    STATE.with(|cell| {
        let mut state = cell.get();
        if !state.refused {
            state.refused =
                state.may_grow.map_or(false, |may_grow| !may_grow(bytes));
            cell.set(state);
        }
        !state.refused
    })
}

/// [`allows`], with a refusal as an error.
pub(crate) fn ask(bytes: usize) -> io::Result<()> {
    if allows(bytes) {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::OutOfMemory,
        "the compound file needs more memory than its caller allows",
    ))
}

/// Makes room for `count` more items. It asks for the whole new block,
/// because the old block and the new one are both there while the items move.
pub(crate) fn reserve<T>(items: &mut Vec<T>, count: usize) -> io::Result<()> {
    if items.capacity() - items.len() >= count {
        return Ok(());
    }
    let block = items
        .len()
        .saturating_add(count)
        .max(items.capacity().saturating_mul(2))
        .max(4);
    ask(block.saturating_mul(size_of::<T>()))?;
    items.reserve(count);
    Ok(())
}

/// Adds `item` to `items`, after [`reserve`].
pub(crate) fn push<T>(items: &mut Vec<T>, item: T) -> io::Result<()> {
    reserve(items, 1)?;
    items.push(item);
    Ok(())
}

/// Adds `item` to `items`, and asks first where the set must grow. The result
/// is that of `HashSet::insert`.
pub(crate) fn insert<T: Eq + Hash, S: BuildHasher>(
    items: &mut HashSet<T, S>,
    item: T,
) -> io::Result<bool> {
    ask_table::<T>(items.len(), items.capacity())?;
    Ok(items.insert(item))
}

/// [`insert`] for a map. The result is that of `HashMap::insert`.
pub(crate) fn insert_key<K: Eq + Hash, V, S: BuildHasher>(
    entries: &mut HashMap<K, V, S>,
    key: K,
    value: V,
) -> io::Result<Option<V>> {
    ask_table::<(K, V)>(entries.len(), entries.capacity())?;
    Ok(entries.insert(key, value))
}

/// Asks for the table that the next insert into one of `len` entries makes, or
/// for nothing where `capacity` has room. A table has a power of two of
/// buckets, at most seven eighths full, with one control byte per bucket and
/// one group of 16 more.
fn ask_table<T>(len: usize, capacity: usize) -> io::Result<()> {
    if len < capacity {
        return Ok(());
    }
    let buckets =
        ((capacity.saturating_add(1).max(4)).saturating_mul(8) / 7 + 1)
            .next_power_of_two();
    ask(buckets.saturating_mul(size_of::<T>() + 1).saturating_add(16))
}
