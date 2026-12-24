//! What this crate has in thread-locals for the task a thread runs, read as one value
//! for a test.
//!
//! `nvs_runtime::budget::thread_state` is the same for the runtime's own cells.
//! `crates/nvs-host/tests/thread_clean.rs` compares both before and after a request.

/// The thread-locals of the calling thread that a scheduler, a registration, a handler
/// or a blocking job sets and puts back. An address is `0` where nothing is installed.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadState {
    /// The task tree of the scheduler that runs on this thread.
    pub tree: usize,
    /// The thread's seat in the slice clock.
    pub seat: usize,
    /// The turn that seat has, or `0` in no turn.
    pub turn: u64,
    /// The meter that charges CPU time on this thread.
    pub meter: usize,
    /// The request tree the meter charges, or `0` outside any task.
    pub charged: usize,
    /// How many publications of request trees stand in the meter.
    pub publications: usize,
    /// The flag that says whether this thread's core is wedged.
    pub wedged: usize,
    /// Whether the thread waits for a `[log] handler`.
    pub handler: bool,
    /// Whether the thread runs a blocking job.
    pub job: bool,
}

/// Reads [`ThreadState`] for the calling thread and changes nothing.
///
/// Only a test calls it. It reads cells that are there already, so it costs nothing
/// where nobody calls it.
#[doc(hidden)]
#[must_use]
pub fn thread_state() -> ThreadState {
    let (meter, charged, publications, wedged) = crate::watchdog::installed_here();
    ThreadState {
        tree: crate::scheduler::installed_tree(),
        seat: crate::slice::installed_seat(),
        turn: crate::slice::current_turn(),
        meter,
        charged,
        publications,
        wedged,
        handler: crate::ladder::waits_for_a_handler(),
        job: crate::blocking::runs_a_job(),
    }
}
