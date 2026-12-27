//! Novis patch: a poll that ends one long call of the inliner.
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

use std::cell::Cell;

/// The units of work between two calls of the poll function.
const WORK_PER_POLL: usize = 4096;

/// What one call of [`with`] has on this thread.
#[derive(Clone, Copy)]
struct State {
    poll: Option<fn() -> bool>,
    /// The work since the last call of `poll`.
    work: usize,
    /// The units one step to another element costs: the length of the selector that is matched.
    weight: usize,
    stopped: bool,
}

const IDLE: State = State {
    poll: None,
    work: 0,
    weight: 1,
    stopped: false,
};

std::thread_local! {
    static STATE: Cell<State> = const { Cell::new(IDLE) };
}

/// Runs `call`, and ends each inlining inside it once `poll` returns `true`.
///
/// The state that was there before is back on every way out, so calls may nest.
pub fn with<T>(poll: fn() -> bool, call: impl FnOnce() -> T) -> T {
    struct Restore(State);
    impl Drop for Restore {
        fn drop(&mut self) {
            STATE.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(STATE.with(|cell| {
        cell.replace(State {
            poll: Some(poll),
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
