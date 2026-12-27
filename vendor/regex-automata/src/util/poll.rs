/*!
Novis patch: a poll that ends a long search.

One search costs up to the size of the NFA times the length of the haystack,
and this crate has no way to end it from outside. [`with`] sets a function for
the searches of this thread, and the two engines whose steps cost work in the
size of the NFA call it: the lazy DFA before each state it builds, and the
PikeVM once per `WORK_PER_POLL` steps. The other engines need no poll. A cached
DFA step and a one-pass step each cost a constant, and the bounded backtracker
visits at most a fixed number of states.

A stopped search returns "no match", or a match that may not be the right one.
So the caller of [`with`] must ask its own function once more after its last
search, and discard every result when the answer is `true`. Once the function
has returned `true`, it must return `true` until then.

A second Novis patch: [`grown`] counts the bytes that the caches of the meta
regex take on this thread. A `Regex` keeps such a cache between two searches,
and it grows up to megabytes while a search runs. A program that keeps many
regexes reads the count before and after a search to bound what they take
together. Only a new cache, a new lazy DFA state and a longer visited set add
to it, so a search over cached states costs nothing more.
*/

use core::cell::Cell;

/// The steps of the PikeVM between two calls of the poll function.
#[cfg(feature = "nfa-pikevm")]
pub(crate) const WORK_PER_POLL: usize = 4096;

std::thread_local! {
    static POLL: Cell<Option<fn() -> bool>> = const { Cell::new(None) };
    static GROWN: Cell<usize> = const { Cell::new(0) };
}

/// Runs `search`, and stops each regex search inside it once `poll` returns
/// `true`.
///
/// The function that was set before is back on every way out, so calls may
/// nest.
pub fn with<T>(poll: fn() -> bool, search: impl FnOnce() -> T) -> T {
    struct Restore(Option<fn() -> bool>);
    impl Drop for Restore {
        fn drop(&mut self) {
            POLL.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(POLL.with(|cell| cell.replace(Some(poll))));
    search()
}

/// The bytes that search caches took on this thread so far. It never goes
/// down, and it wraps, so only the difference of two calls says something.
pub fn grown() -> usize {
    GROWN.with(Cell::get)
}

/// Adds `bytes` to [`grown`].
#[cfg(any(feature = "hybrid", feature = "nfa-backtrack"))]
pub(crate) fn grew(bytes: usize) {
    GROWN.with(|cell| cell.set(cell.get().wrapping_add(bytes)));
}

/// Makes a cache of the meta regex, and adds all it takes to [`grown`] once,
/// whatever its parts counted themselves.
#[cfg(feature = "meta")]
pub(crate) fn counted(
    create: impl FnOnce() -> crate::meta::Cache,
) -> crate::meta::Cache {
    let before = grown();
    let cache = create();
    GROWN.with(|cell| cell.set(before.wrapping_add(cache.memory_usage())));
    cache
}

/// Whether the search that runs on this thread must stop.
#[cfg(any(feature = "hybrid", feature = "nfa-pikevm"))]
pub(crate) fn stopped() -> bool {
    POLL.with(Cell::get).map_or(false, |poll| poll())
}
