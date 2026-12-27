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
*/

use core::cell::Cell;

/// The steps of the PikeVM between two calls of the poll function.
#[cfg(feature = "nfa-pikevm")]
pub(crate) const WORK_PER_POLL: usize = 4096;

std::thread_local! {
    static POLL: Cell<Option<fn() -> bool>> = const { Cell::new(None) };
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

/// Whether the search that runs on this thread must stop.
#[cfg(any(feature = "hybrid", feature = "nfa-pikevm"))]
pub(crate) fn stopped() -> bool {
    POLL.with(Cell::get).map_or(false, |poll| poll())
}
