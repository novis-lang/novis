//! Novis patch: a poll that ends one long call of the inliner, and an ask before it allocates.
//!
//! The work of one call grows with the rules times the elements, and this crate has no way to end
//! it from outside. [`with`] sets a function for the calls of this thread. Every loop whose length
//! is a product of two parts of the input counts its work with `step`, which calls the function
//! once per `WORK_PER_POLL` units.
//!
//! Once the function has returned `true`, `step` returns `true` until [`with`] returns. The
//! callbacks of `selectors` have no way to return an error, so they then act as if the element had
//! no parent and no sibling, and each walk ends. The inliner looks at `stopped` after such a walk
//! and returns [`InlineError::Stopped`](crate::InlineError::Stopped), so no wrong result leaves it.
//!
//! Every buffer whose size grows with the input calls the second function of [`with`] with the
//! bytes of its new block before it allocates. That function ends the call by unwinding, because
//! most of these places have no way to return an error. A push that fits asks nothing.

use smallvec::{Array, SmallVec};
use std::{
    cell::Cell,
    collections::HashMap,
    io::{self, Write},
    mem::size_of,
    ops::{Deref, DerefMut},
};

/// The units of work between two calls of the poll function.
const WORK_PER_POLL: usize = 4096;

/// What one call of [`with`] has on this thread.
#[derive(Clone, Copy)]
struct State {
    poll: Option<fn() -> bool>,
    ask: Option<fn(usize)>,
    /// The bytes each ask adds to its own: what `cssparser` may allocate for one token.
    headroom: usize,
    /// The work since the last call of `poll`.
    work: usize,
    /// The units one step to another element costs: the length of the selector that is matched.
    weight: usize,
    stopped: bool,
}

const IDLE: State = State {
    poll: None,
    ask: None,
    headroom: 0,
    work: 0,
    weight: 1,
    stopped: false,
};

std::thread_local! {
    static STATE: Cell<State> = const { Cell::new(IDLE) };
}

/// Runs `call`, and ends each inlining inside it once `poll` returns `true`.
///
/// `ask` gets the bytes of each block before the inliner allocates it. It unwinds when there is
/// no room for them.
///
/// The state that was there before is back on every way out, so calls may nest.
pub fn with<T>(poll: fn() -> bool, ask: fn(usize), call: impl FnOnce() -> T) -> T {
    struct Restore(State);
    impl Drop for Restore {
        fn drop(&mut self) {
            STATE.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(STATE.with(|cell| {
        cell.replace(State {
            poll: Some(poll),
            ask: Some(ask),
            ..IDLE
        })
    }));
    call()
}

/// Counts `units` of work. `true` when the call must end.
#[inline]
pub(crate) fn step(units: usize) -> bool {
    STATE.with(|cell| {
        let mut state = cell.get();
        state.work = state.work.saturating_add(units);
        if state.work >= WORK_PER_POLL && !state.stopped {
            state.work = 0;
            state.stopped = state.poll.is_some_and(|poll| poll());
        }
        cell.set(state);
        state.stopped
    })
}

/// Sets what [`walk`] counts: the length of the selector that is matched next. A list inside
/// `:is()` is tested again at each element a walk reaches, and its parts call nothing here.
#[inline]
pub(crate) fn weigh(selector: &str) {
    STATE.with(|cell| {
        let mut state = cell.get();
        state.weight = selector.len().max(1);
        cell.set(state);
    });
}

/// Counts one step to another element. `true` when the walk must end.
#[inline]
pub(crate) fn walk() -> bool {
    step(STATE.with(|cell| cell.get().weight))
}

/// Whether the call must end.
#[inline]
pub(crate) fn stopped() -> bool {
    STATE.with(|cell| cell.get().stopped)
}

/// Asks for a block of `bytes`. It unwinds when there is no room for it.
pub(crate) fn ask(bytes: usize) {
    let state = STATE.with(Cell::get);
    if let Some(ask) = state.ask {
        ask(bytes.saturating_add(state.headroom));
    }
}

/// Raises the bytes that each later ask adds, for the tokens of `css`.
///
/// `cssparser` copies a token with an escape or a NUL into a string of its own, and it has no way
/// to ask. The copy doubles as it grows, and a NUL takes three bytes.
pub(crate) fn headroom(css: &str) {
    let copied = memchr::memchr2(b'\\', 0, css.as_bytes()).is_some();
    STATE.with(|cell| {
        let mut state = cell.get();
        if copied {
            state.headroom = state.headroom.max(css.len().saturating_mul(3));
        }
        cell.set(state);
    });
}

/// Asks for the room of `len` items of `T`.
pub(crate) fn ask_for<T>(len: usize) {
    if len > 0 {
        ask(len.saturating_mul(size_of::<T>()));
    }
}

/// An empty vector with room for `capacity` items.
pub(crate) fn with_capacity<T>(capacity: usize) -> Vec<T> {
    ask_for::<T>(capacity);
    Vec::with_capacity(capacity)
}

/// Adds `item`, and asks first when the vector must grow.
#[inline]
pub(crate) fn push<T>(items: &mut Vec<T>, item: T) {
    if items.len() == items.capacity() {
        ask_for::<T>(items.capacity().saturating_mul(2).max(4));
    }
    items.push(item);
}

/// [`push`] for a `SmallVec`, which allocates only past its inline items.
#[inline]
pub(crate) fn push_small<A: Array>(items: &mut SmallVec<A>, item: A::Item) {
    if items.len() == items.capacity() {
        ask_for::<A::Item>(items.capacity().saturating_mul(2).max(4));
    }
    items.push(item);
}

/// Asks for the table that `map` moves into when it is full and takes one more entry. A table has
/// a power of two of buckets, at most seven eighths full, and one control byte per bucket.
#[inline]
pub(crate) fn entry<K, V, S>(map: &HashMap<K, V, S>) {
    if map.len() == map.capacity() {
        let buckets = map.capacity().max(3).saturating_mul(3);
        ask(buckets.saturating_mul(size_of::<(K, V)>().saturating_add(1)));
    }
}

/// `parts` as one string.
pub(crate) fn text(parts: &[&str]) -> String {
    ask(parts.iter().map(|part| part.len()).fold(0, usize::saturating_add));
    parts.concat()
}

/// `parts` with `sep` between them, and between `before` and `after`.
pub(crate) fn wrapped(before: &str, parts: &[String], sep: &str, after: &str) -> String {
    let size = parts
        .iter()
        .map(|part| part.len().saturating_add(sep.len()))
        .fold(before.len().saturating_add(after.len()), usize::saturating_add);
    ask(size);
    let mut out = String::with_capacity(size);
    out.push_str(before);
    for (idx, part) in parts.iter().enumerate() {
        if idx != 0 {
            out.push_str(sep);
        }
        out.push_str(part);
    }
    out.push_str(after);
    out
}

/// Bytes that ask before they grow, as [`push`] does.
#[derive(Debug, Default)]
pub(crate) struct Buffer(pub(crate) Vec<u8>);

impl Buffer {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Buffer(with_capacity(capacity))
    }

    /// Makes room for `more` bytes.
    #[inline]
    pub(crate) fn room(&mut self, more: usize) {
        let needed = self.0.len().saturating_add(more);
        if needed > self.0.capacity() {
            ask(needed.max(self.0.capacity().saturating_mul(2)));
            self.0.reserve(more);
        }
    }
}

impl Write for Buffer {
    #[inline]
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.write_all(bytes)?;
        Ok(bytes.len())
    }

    #[inline]
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.room(bytes.len());
        self.0.extend_from_slice(bytes);
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Deref for Buffer {
    type Target = Vec<u8>;

    fn deref(&self) -> &Vec<u8> {
        &self.0
    }
}

impl DerefMut for Buffer {
    fn deref_mut(&mut self) -> &mut Vec<u8> {
        &mut self.0
    }
}
