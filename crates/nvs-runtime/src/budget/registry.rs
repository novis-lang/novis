//! The process's live heap, exact to the byte: [`process_live_bytes`].
//!
//! `rule:programs/memory-comes-back-to-its-baseline` compares the live heap after the long idle
//! with a baseline, to the byte. The gauges in `gauge` cannot give that figure, because each one
//! is stale by up to a whole step. So every thread that allocates or frees links its counters
//! into one list, and [`process_live_bytes`] sums them under the list's lock.
//!
//! **A thread links itself at its first allocation or free.** A new thread's two marks start
//! as far from its balances as they can be ([`FAR`]), so its first allocation crosses a step and
//! reaches `gauge::report`, the path that already runs once per step. That path calls [`visit`],
//! which links the thread. The allocation path gets no new compare and no new branch.
//!
//! **A thread that ends adds what it still holds to [`DEPARTED`] and unlinks itself.** A
//! thread-local with a destructor ([`LEAVE`]) does that. It is touched only from [`visit`], after
//! the marks are set, so the allocation its registration makes does not reach [`visit`] again.
//! After it ran, the thread's marks are set far again. Each later allocation or free of the
//! ending thread, such as another thread-local's destructor, reaches [`visit`], which adds the
//! change to [`DEPARTED`]. A thread that ends before its destructor could be registered never
//! links, and adds every change to [`DEPARTED`] the same way.
//!
//! **The sum is exact at rest.** A block one thread allocates and another frees adds to one
//! balance and takes from the other, so the sum counts it until the free. While threads allocate,
//! the sum reads each balance at a slightly different moment. A reader that wants the exact
//! figure reads it when the process has no work.
//!
//! # What it spends
//!
//! Per `rule:programs/memory-priority`: three words and a state byte per thread, beside the
//! counters, one shared mutex and one shared atomic. Linking costs one lock per thread, once,
//! and ending one more. A reading takes the lock and adds two balances per thread. The two
//! balances are relaxed atomics read and written with a plain load and a plain store, which is
//! the code a `Cell` compiles to on every platform CI runs.

use std::cell::Cell;
use std::ptr;
#[expect(
    clippy::disallowed_types,
    reason = "inside the global allocator, which a lock whose first park allocates would re-enter"
)]
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, AtomicPtr, Ordering};

use super::{Counters, PerThread, THREAD};

/// A mark as far from `balance` as an `isize` reaches, so the next change crosses a step.
pub(super) const fn far(balance: isize) -> isize {
    balance.wrapping_add(isize::MIN)
}

/// The mark a new thread's counters start with: [`far`] from a balance of zero.
pub(super) const FAR: isize = far(0);

/// One of a thread's two balances: a relaxed atomic its own thread reads and writes with a plain
/// load and a plain store, so [`process_live_bytes`] can read it from another thread.
#[derive(Debug)]
pub(super) struct Balance(AtomicIsize);

impl Balance {
    pub(super) const fn new() -> Self {
        Self(AtomicIsize::new(0))
    }

    #[inline]
    pub(super) fn get(&self) -> isize {
        self.0.load(Ordering::Relaxed)
    }

    /// Written by the owning thread alone, so a load and a store need no read-modify-write.
    #[inline]
    pub(super) fn set(&self, value: isize) {
        self.0.store(value, Ordering::Relaxed);
    }
}

/// Where a thread stands in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// The thread has not allocated or freed yet.
    New,
    /// The thread is in the list.
    Linked,
    /// The thread has ended, or ends before it could link: its changes go to [`DEPARTED`].
    Gone,
}

/// A thread's place in the list, inside its `PerThread`.
#[derive(Debug)]
pub(super) struct Link {
    /// The next linked thread. Read and written under [`LIST`]'s lock alone.
    next: AtomicPtr<PerThread>,
    /// The linked thread before this one. Read and written under [`LIST`]'s lock alone.
    prev: AtomicPtr<PerThread>,
    /// Read and written by the owning thread alone.
    state: Cell<State>,
    /// What this thread has added to [`DEPARTED`] so far. Owning thread alone.
    folded: Cell<isize>,
}

impl Link {
    pub(super) const fn new() -> Self {
        Self {
            next: AtomicPtr::new(ptr::null_mut()),
            prev: AtomicPtr::new(ptr::null_mut()),
            state: Cell::new(State::New),
            folded: Cell::new(0),
        }
    }
}

/// The first linked thread. The mutex guards every `next` and `prev` of the list.
struct Head(*mut PerThread);

#[expect(
    unsafe_code,
    reason = "the head points at a thread's storage, which the list's lock guards; a thread \
              unlinks itself under that lock before its storage goes"
)]
// SAFETY: only read or written under `LIST`'s lock, and every pointee stays valid while linked.
unsafe impl Send for Head {}

/// Every thread that allocated and has not ended. A thread's first allocation links it here from
/// inside the global allocator, so this is `std`'s lock.
#[expect(
    clippy::disallowed_types,
    reason = "inside the global allocator, which a lock whose first park allocates would re-enter"
)]
static LIST: Mutex<Head> = Mutex::new(Head(ptr::null_mut()));

/// What the threads that ended held when they ended, and every change they made after.
static DEPARTED: AtomicIsize = AtomicIsize::new(0);

/// What the footprint log keeps of the bytes its writes allocated: its set of lines. The log
/// is the recording's, not the program's, so [`process_live_bytes`] leaves these bytes out.
static KEPT_OUT: AtomicIsize = AtomicIsize::new(0);

/// Leaves `bytes` the footprint log kept out of [`process_live_bytes`], negative for bytes it
/// gave back. `budget::keep_footprint_outside` calls it once per write.
pub(super) fn keep_out(bytes: isize) {
    if bytes != 0 {
        KEPT_OUT.fetch_add(bytes, Ordering::Relaxed);
    }
}

/// Unlinks the thread whose storage this is when the thread ends.
struct Leave;

impl Drop for Leave {
    fn drop(&mut self) {
        // The process is ending, so no thread walks the list again, and the lock may be held by a
        // thread the exit already killed. Waiting on it hung `nvs dap` on Windows.
        if process_is_ending() {
            return;
        }
        // A thread whose storage is gone has nothing to unlink, and `try_with` says so.
        let _ = THREAD.try_with(leave);
    }
}

/// Whether this destructor runs inside the process's exit, after every other thread was ended.
///
/// Windows ends every other thread at `ExitProcess` first, wherever it stood, and then runs the
/// main thread's thread-local destructors. A thread killed inside [`leave`] keeps [`LIST`] locked
/// for good, so the main thread's own [`leave`] would wait on it forever. Nothing reads the list
/// after that point, so skipping the unlink loses nothing. Elsewhere the other threads keep
/// running while the process exits, so a lock one of them holds is released, and the answer is
/// always `false`.
#[cfg(windows)]
fn process_is_ending() -> bool {
    #[link(name = "ntdll")]
    #[expect(
        unsafe_code,
        reason = "`windows-sys` has no binding for this ntdll function, and its signature is fixed: \
                  no arguments and a `BOOLEAN` result"
    )]
    unsafe extern "system" {
        /// `TRUE` while the loader runs the process-detach notifications of `ExitProcess`.
        fn RtlDllShutdownInProgress() -> u8;
    }
    #[expect(
        unsafe_code,
        reason = "an ntdll call with no arguments that reads the loader's shutdown flag and has no \
                  other effect"
    )]
    // SAFETY: the function takes nothing and only reads process state.
    let ending = unsafe { RtlDllShutdownInProgress() };
    ending != 0
}

#[cfg(not(windows))]
fn process_is_ending() -> bool {
    false
}

thread_local! {
    /// Touched once, when the thread links, so its destructor runs as the thread ends.
    static LEAVE: Leave = const { Leave };
}

/// What this thread holds now: its live balance and its detached one.
fn held(counters: &Counters) -> isize {
    counters.live.get().wrapping_add(counters.detached.get())
}

/// Sets both of this thread's marks [`far`] from its balances, so its next change reaches
/// [`visit`].
fn mark_far(counters: &Counters) {
    counters.live_mark.set(far(counters.live.get()));
    counters.detached_mark.set(far(counters.detached.get()));
}

/// Links the calling thread at its first allocation or free, and adds a gone thread's change to
/// [`DEPARTED`]. `gauge::report` calls it once per step, after it set the marks.
pub(super) fn visit(thread: &PerThread) {
    match thread.link.state.get() {
        State::Linked => {}
        State::New => {
            // Marked first, so the allocation `LEAVE`'s registration may make comes back here
            // and finds the thread no longer new.
            thread.link.state.set(State::Gone);
            if LEAVE.try_with(|_| ()).is_ok() {
                link(thread);
            } else {
                fold(thread);
            }
        }
        State::Gone => fold(thread),
    }
}

/// Adds what a gone thread's balances moved by since its last fold to [`DEPARTED`], and sets its
/// marks far again.
fn fold(thread: &PerThread) {
    let now = held(&thread.counters);
    let before = thread.link.folded.replace(now);
    DEPARTED.fetch_add(now.wrapping_sub(before), Ordering::Relaxed);
    mark_far(&thread.counters);
}

/// The linked thread `at` points to, or `None` for null.
///
/// # Safety
///
/// The caller holds [`LIST`]'s lock, `at` was read from the list under that hold, and the
/// reference is not used after the lock is released. A thread unlinks itself under the lock
/// before its storage goes, so a linked thread's storage is valid for that long.
///
/// The caller reads only the atomics of a thread that is not its own. The `Cell`s of a
/// [`PerThread`] belong to the thread that has it, which writes them without the lock.
#[expect(
    unsafe_code,
    reason = "the lock's hold and the pointer's origin cannot be expressed in the signature"
)]
unsafe fn linked<'a>(at: *mut PerThread) -> Option<&'a PerThread> {
    // SAFETY: `at` is null or a linked thread's storage, and the caller holds the lock. The
    // shared reference reads no `Cell` itself, and the caller reads none through it.
    unsafe { at.as_ref() }
}

/// Puts `thread` at the head of the list.
fn link(thread: &PerThread) {
    let this = ptr::from_ref(thread).cast_mut();
    let mut head = LIST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    thread.link.next.store(head.0, Ordering::Relaxed);
    thread.link.prev.store(ptr::null_mut(), Ordering::Relaxed);
    #[expect(
        unsafe_code,
        reason = "the list's head, read under the lock `head` holds to the end of this function"
    )]
    // SAFETY: as the reason says.
    if let Some(first) = unsafe { linked(head.0) } {
        first.link.prev.store(this, Ordering::Relaxed);
    }
    head.0 = this;
    thread.link.state.set(State::Linked);
}

/// Takes the ending `thread` out of the list and adds what it holds to [`DEPARTED`].
fn leave(thread: &PerThread) {
    if thread.link.state.get() != State::Linked {
        return;
    }
    {
        let mut head = LIST
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let next = thread.link.next.load(Ordering::Relaxed);
        let prev = thread.link.prev.load(Ordering::Relaxed);
        #[expect(
            unsafe_code,
            reason = "both are this linked thread's neighbours, read under the lock `head` holds to \
                      the end of this block"
        )]
        // SAFETY: as the reason says.
        let (after, before) = unsafe { (linked(next), linked(prev)) };
        if let Some(after) = after {
            after.link.prev.store(prev, Ordering::Relaxed);
        }
        match before {
            Some(before) => before.link.next.store(next, Ordering::Relaxed),
            None => head.0 = next,
        }
        // Inside the lock, so a reading never misses these bytes or counts them twice.
        thread.link.state.set(State::Gone);
        thread.link.folded.set(0);
        fold(thread);
    }
}

/// How many bytes the whole process has allocated and not yet freed, summed over every thread,
/// the threads that ended included.
///
/// Exact when no thread allocates while it is read, which is the case once the process is at
/// rest. Blocks in the allocator's free lists are freed bytes, so they are not in it. Neither
/// are the bytes the footprint log keeps ([`keep_out`]).
#[must_use]
pub fn process_live_bytes() -> isize {
    let head = LIST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut sum = DEPARTED
        .load(Ordering::Relaxed)
        .wrapping_sub(KEPT_OUT.load(Ordering::Relaxed));
    let mut at = head.0;
    #[expect(
        unsafe_code,
        reason = "`at` is the list's head or a linked thread's next, read under the lock `head` \
                  holds to the end of this function"
    )]
    // SAFETY: as the reason says.
    while let Some(thread) = unsafe { linked(at) } {
        sum = sum.wrapping_add(held(&thread.counters));
        at = thread.link.next.load(Ordering::Relaxed);
    }
    sum
}
