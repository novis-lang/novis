//! What the whole process holds, published one core at a time, and the server's memory limit a
//! crossing of it is measured against.
//!
//! `rule:http-server/admission-is-arithmetic-not-a-number` admits a request by the memory the
//! process holds now, so something has to say how much that is without a lock and without an
//! atomic on the allocation path. The per-thread balances in the parent module are exact and
//! private to their threads; a sum of per-*request* readings is not, because one core runs several
//! requests interleaved and each reading includes the others' bytes. So each core owns one
//! [`Gauge`] and publishes its thread's live balance plus its detached one, less what its
//! connections hold between requests ([`IDLE`]), into it, and [`held_by_cores`] is the sum of
//! every gauge.
//!
//! **A connection between requests is not a request.** `hyper`'s buffers and the head of the next
//! request are allocated on the connection's turns, and an idle keep-alive connection keeps them.
//! Counted, enough idle connections would refuse every request while no request held anything. So
//! a connection whose place has gone back marks its tree idle
//! ([`Ctx::between_requests`](crate::Ctx::between_requests)), and what that tree holds above the
//! balance its last request started at is moved into [`IDLE`] at each of its parks. The next
//! request's start ([`Ctx::reroot`](crate::Ctx::reroot)) takes it out again, so those bytes count
//! while a request is in flight on the connection, and its base leaves them below it, so they are
//! set aside again once that request ends. A tree with a child still running moves nothing,
//! because that child is a request's work. After-response work runs in the tree its request left,
//! which the connection is no longer in, so its bytes stay counted. The fresh tree the connection
//! waits on starts its base under what the connection held as that request started, so its own
//! buffers are set aside there all the same.
//!
//! **Past the server's limit, connections between requests are shed.** Each gauge publishes
//! [`IDLE`] beside the balance, and [`held_between_requests`] is their sum. A publish where the
//! balance or [`IDLE`] grew, while a limit is set, compares [`held_with_connections`] with the
//! limit: each gauge's balance and [`IDLE`] together, written by one store, so a park that moves
//! bytes between the two while another thread reads is never counted twice or not at all. Where it
//! is past, the core records the excess, and the server takes it
//! ([`take_shed`]) on its next connection turn on that core. The server then closes that core's
//! connections between requests until they have freed the excess: a connection part-way through a
//! head first, then the largest idle one. A connection with a request in flight is never closed
//! for this, because that request is stopped by the crossing below. Admission still leaves these
//! bytes out, so idle connections never refuse a valid request: they are freed instead.
//!
//! **An open connection counts [`CONNECTION_OUTSIDE_HEAP`] beside its heap.** Its stack and what
//! the kernel keeps for it are in no balance, and a container's memory limit counts both. So
//! [`open_connection`] adds that figure to [`IDLE`] and to the published sum, for as long as the
//! connection is open. Admission leaves it out, as it leaves out all of [`IDLE`], until a WebSocket
//! or an event stream runs on the connection. Such a connection is not idle, and no shed closes
//! it, so [`connection_runs_a_program`] takes the figure out of [`IDLE`] for that time.
//!
//! **The stack of a running program counts [`PROGRAM_STACK_OUTSIDE_HEAP`].** An open socket, an
//! event stream and a request that waits each keep a second stack, their program's. It is a
//! request's memory, so [`program_stack_taken`] adds the figure to what admission reads
//! ([`STACKS`]) and not to [`IDLE`]. No request's own limit counts it. A program that calls deeper
//! than the figure counts each further [`STACK_STEP`](crate::STACK_STEP) as it first reaches it
//! ([`program_stack_grew`]), until its stack's pages go back.
//!
//! **A core publishes when its balance has moved by [`STEP`] since its last publish**, and at a
//! request's start and end ([`publish_held`]). The allocation path compares the balance against the
//! last published value, and writes nothing shared until the step is crossed. The two marks it
//! compares against, the live one and the detached one, live in the parent module's counter
//! struct beside the balances, so the compare is one more load from the lookup the allocation has
//! already made. So the sum is stale by at most one step per core, and the store a publish
//! makes goes to a cache line only that core writes.
//!
//! **A thread that is not a core publishes into one shared sum instead**, [`held_outside_cores`],
//! which admission never reads. A process with no core reads its live heap there. A core claims its gauge as it starts
//! ([`CoreGauge::claim`], which `nvs_host::Worker::spawn` calls) and gives it back as it ends. A
//! blocking-pool thread hands what it built to the core that waits for it
//! ([`carry`](super::carry)), so the core's gauge counts those bytes from then on.
//!
//! **A crossing after admission stops the request that grew.** The server sets the limit with
//! [`set_process_limit`]. A publish that raised the sum past it, on a thread where a request is
//! armed, records the verdict beside the request's own refusal and raises the same poll flag its
//! own ceiling does. Work with no request armed is never stopped, because there is nobody to stop:
//! the engine's own bytes are what the reserve under the limit exists for.
//!
//! **A request admitted and not yet grown counts one [`STEP`].** Before it allocates, an admitted
//! request looks like no request at all, so a burst on one core would be admitted whole before any
//! of it allocated. Admission takes a share ([`hold_share`]) for each request it admits, and the
//! core publishes one [`STEP`] per share on top of its balance. A publish where a request armed on
//! this thread grew a whole step gives one share back, and so does a request's end
//! ([`give_share_back`]). The shares are the core's, not each request's: a growth gives back a
//! share whichever request grew, so a request that has not grown can go uncounted by one step,
//! which is the staleness the sum already has. The count never passes the requests admitted on
//! the core, and it is zero once they end. The shares count against the server's limit too, so a
//! request that grows can be stopped up to one step per share early.
//!
//! # What it spends
//!
//! Per `rule:programs/memory-priority`: one padded atomic per core, in blocks of [`CHUNK`] that are
//! never freed and are reused as cores come and go, one thread-local cell per thread, and two
//! fields of the parent module's counter struct. That is O(cores) and nothing per request. On the
//! allocation path it is one load from that struct and one compare per balance change; a publish
//! is one relaxed store, plus one relaxed load per core when a limit is set and the balance grew.
//! [`BESIDE`] is one more thread-local cell, and a connection's start and end each pay two adds.
//! [`STACKS`] and its mark are two more, and a program's start and end each pay an add and a compare.
//! [`GROWN`] is one more, and each resume of a task swaps it twice.
//! [`IDLE`] is two more thread-local cells, and an idle
//! tree's park pays two relaxed loads, a swap and a compare. Each tree carries three words for it.
//! [`SHARES`] is one more thread-local cell, and admitting or ending a request one more publish.
//! [`OUTSIDE`] is one shared atomic and [`FOLDED`] one more thread-local cell; a thread that is
//! not a core pays one relaxed add per publish, and a core nothing. Shedding adds one atomic
//! per gauge, on the gauge's own cache line, for the balance with [`IDLE`], one relaxed store per
//! publish, and [`SHED`], one thread-local cell. While a limit is set, a publish where the balance
//! or [`IDLE`] grew loads that atomic on every core. A server with no limit set pays the store
//! alone. Nothing is added to the allocation path.

use super::{POLLED, REFUSED, Refusal, with_counters};
use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};

/// How far a thread's balance moves before its core publishes again: one mebibyte.
pub const STEP: isize = 1 << 20;

/// What one open connection takes outside the heap, in bytes, as the server's limit counts it.
///
/// Measured on a release build on Linux with 10,000 keep-alive connections, each idle after one
/// request: 28 KiB of stack, 2 KiB of page tables and 4 KiB of other kernel memory. It is a fixed
/// figure, because asking the system what each stack holds is a system call per connection.
pub const CONNECTION_OUTSIDE_HEAP: isize = 36 * 1024;

/// What the stack of one running program takes, in bytes, as the server's limit counts it.
///
/// Measured on a release build on Linux with 2,000 open WebSockets whose program waits in
/// `receive()`: 18 KiB of stack and 2.5 KiB of page tables, rounded up. A request that only sleeps
/// takes about 6 KiB and counts the same. [`program_stack_grew`] counts what a deeper call adds.
pub const PROGRAM_STACK_OUTSIDE_HEAP: isize = 24 * 1024;

/// How many gauges one block holds. The first block is a `static`, so a process with this many
/// cores or fewer allocates nothing for its gauges.
const CHUNK: usize = 16;

/// The limit [`set_process_limit`] stores where there is none. A sum never passes it.
const NO_LIMIT: isize = isize::MAX;

/// One core's published balance, on a cache line of its own so a publish never invalidates a
/// neighbour's line.
#[repr(align(128))]
#[derive(Debug)]
struct Gauge {
    /// The owning thread's balance at its last publish, less what its connections hold between
    /// requests.
    held: AtomicIsize,
    /// `held` plus what the owning thread's connections held between requests ([`IDLE`]) at the
    /// same publish. One atomic, so a reader on another thread never pairs one publish's `held`
    /// with another's [`IDLE`]: a park moves bytes from one to the other, and such a pair counts
    /// them twice or not at all.
    whole: AtomicIsize,
    /// Whether a live core owns this gauge.
    owned: AtomicBool,
}

impl Gauge {
    const fn new() -> Self {
        Self {
            held: AtomicIsize::new(0),
            whole: AtomicIsize::new(0),
            owned: AtomicBool::new(false),
        }
    }
}

/// A block of gauges and the block after it, appended when every gauge before it is owned.
#[derive(Debug)]
struct Chunk {
    gauges: [Gauge; CHUNK],
    next: OnceLock<&'static Chunk>,
}

impl Chunk {
    const fn new() -> Self {
        Self {
            gauges: [const { Gauge::new() }; CHUNK],
            next: OnceLock::new(),
        }
    }
}

/// The first block of gauges.
static FIRST: Chunk = Chunk::new();

/// How many gauges have ever been claimed at once: the reader sums this many and no more.
static SPAN: AtomicUsize = AtomicUsize::new(0);

/// The sum past which a growing request is stopped, or [`NO_LIMIT`].
static LIMIT: AtomicIsize = AtomicIsize::new(NO_LIMIT);

thread_local! {
    /// The gauge this thread publishes into, or `None` for a thread that is not a core.
    static GAUGE: Cell<Option<&'static Gauge>> = const { Cell::new(None) };
    /// What the trees of this thread's connections between requests hold, as each last parked:
    /// the module doc's *a connection between requests is not a request*. A publish subtracts it.
    static IDLE: Cell<isize> = const { Cell::new(0) };
    /// [`IDLE`] at this thread's last publish.
    static IDLE_MARK: Cell<isize> = const { Cell::new(0) };
    /// What this core's open connections take outside the heap: [`CONNECTION_OUTSIDE_HEAP`] for
    /// each. It is in [`IDLE`] too, so a publish adds it to `whole` and never to `held`.
    static BESIDE: Cell<isize> = const { Cell::new(0) };
    /// What the stacks of this core's running programs take: [`PROGRAM_STACK_OUTSIDE_HEAP`] for
    /// each. A publish adds it to `held` and to `whole`.
    static STACKS: Cell<isize> = const { Cell::new(0) };
    /// [`STACKS`] at this thread's last publish.
    static STACKS_MARK: Cell<isize> = const { Cell::new(0) };
    /// How many bytes the running task's stack grew since the task was resumed:
    /// [`swap_stack_growth`].
    static GROWN: Cell<usize> = const { Cell::new(0) };
    /// How many requests admitted on this core have not yet grown a whole [`STEP`]: the module
    /// doc's *a request admitted and not yet grown counts one step*. A publish adds a step for each.
    static SHARES: Cell<isize> = const { Cell::new(0) };
    /// What this thread last added to [`OUTSIDE`], while it is not a core.
    static FOLDED: Cell<isize> = const { Cell::new(0) };
    /// How many bytes this core's connections between requests should free, set by a publish that
    /// found the process past the server's limit: the module doc's *a connection between requests
    /// is not a request*. The server takes it with [`take_shed`].
    static SHED: Cell<isize> = const { Cell::new(0) };
}

/// What the threads that are not cores hold, each as it last published: [`held_outside_cores`].
static OUTSIDE: AtomicIsize = AtomicIsize::new(0);

/// Moves [`IDLE`] by `by`, and publishes once it has moved a whole [`STEP`] since the last
/// publish. Called at a switch, never on the allocation path.
pub(super) fn move_idle(by: isize) {
    if by == 0 {
        return;
    }
    let idle = IDLE.with(|idle| {
        let now = idle.get().wrapping_add(by);
        idle.set(now);
        now
    });
    if far_from(idle, IDLE_MARK.with(Cell::get)) {
        report(false);
    }
}

/// Counts one more open connection on this core at [`CONNECTION_OUTSIDE_HEAP`]. The server calls
/// it as a connection starts, and [`close_connection`] on the same core as it ends.
pub fn open_connection() {
    beside(CONNECTION_OUTSIDE_HEAP);
}

/// Takes back what [`open_connection`] counted.
pub fn close_connection() {
    beside(-CONNECTION_OUTSIDE_HEAP);
}

/// Moves the [`CONNECTION_OUTSIDE_HEAP`] of one open connection on this core into what
/// [`held_by_cores`] reads where `runs` is `true`, and back out where it is `false`. The server
/// calls it as a WebSocket or an event stream starts on the connection, and again as it ends and
/// before [`close_connection`].
pub fn connection_runs_a_program(runs: bool) {
    move_idle(if runs {
        -CONNECTION_OUTSIDE_HEAP
    } else {
        CONNECTION_OUTSIDE_HEAP
    });
}

/// Counts the stack of one more program on this core at [`PROGRAM_STACK_OUTSIDE_HEAP`] and `deep`,
/// the bytes below it that earlier programs left resident. The scheduler calls it as a task takes
/// the stack, and [`program_stack_given_back`] on the same core as the task ends.
pub fn program_stack_taken(deep: usize) {
    stacks(PROGRAM_STACK_OUTSIDE_HEAP.wrapping_add(deep.cast_signed()));
}

/// Takes back what [`program_stack_taken`] counted, and what [`program_stack_grew`] added since:
/// `deep` is the sum of both.
pub fn program_stack_given_back(deep: usize) {
    stacks(-PROGRAM_STACK_OUTSIDE_HEAP.wrapping_add(deep.cast_signed()));
}

/// Counts `by` more bytes of the running program's stack, which it has now reached for the first
/// time. The call-stack check's slow path calls it once per [`STACK_STEP`](crate::STACK_STEP).
pub(crate) fn program_stack_grew(by: usize) {
    GROWN.with(|grown| grown.set(grown.get().saturating_add(by)));
    stacks(by.cast_signed());
}

/// Puts `now` in place of the stack growth counted on this thread, and returns what was there. The
/// scheduler puts `0` before it resumes a task and the earlier figure back after it, so each task
/// gets its own growth, also where one task drives another scheduler.
pub fn swap_stack_growth(now: usize) -> usize {
    GROWN.with(|grown| grown.replace(now))
}

/// Moves [`STACKS`] by `by`, and publishes once it has moved a whole [`STEP`] since the last
/// publish.
fn stacks(by: isize) {
    let now = STACKS.with(|stacks| {
        let now = stacks.get().wrapping_add(by);
        stacks.set(now);
        now
    });
    if far_from(now, STACKS_MARK.with(Cell::get)) {
        report(by > 0);
    }
}

/// Moves [`BESIDE`] by `by`, and [`IDLE`] with it.
fn beside(by: isize) {
    BESIDE.with(|beside| beside.set(beside.get().wrapping_add(by)));
    move_idle(by);
}

/// Whether `now` has moved a whole [`STEP`] away from `mark`, the value at the last publish. The
/// allocation path's one compare, against a mark it has already loaded from the parent's counters.
#[inline]
pub(super) fn far_from(now: isize, mark: isize) -> bool {
    now.wrapping_sub(mark).unsigned_abs() >= STEP.unsigned_abs()
}

/// Publishes this thread's balance into its gauge, and stops the armed request where the publish
/// took the sum past the server's limit.
///
/// Out of line, because the allocation path reaches it once per [`STEP`]. It allocates nothing and
/// takes no lock, which is what lets the global allocator be the caller. A thread with no gauge
/// still moves its marks, so it also reaches this once per step and not once per allocation.
#[cold]
#[inline(never)]
pub(super) fn report(grew: bool) {
    let (live, detached) = with_counters(|c| {
        let live = c.live.get();
        let detached = c.detached.get();
        c.live_mark.set(live);
        c.detached_mark.set(detached);
        (live, detached)
    });
    // Links a new thread into the list `process_live_bytes` sums, and counts a gone thread's change.
    super::THREAD.with(super::registry::visit);
    let idle = IDLE.with(Cell::get);
    let idle_before = IDLE_MARK.with(|mark| mark.replace(idle));
    let stacks = STACKS.with(Cell::get);
    STACKS_MARK.with(|mark| mark.set(stacks));
    // A request that grew a step has published what it holds, so a share goes back.
    if grew && !POLLED.with(Cell::get).is_null() {
        SHARES.with(|shares| shares.set((shares.get() - 1).max(0)));
    }
    let Some(gauge) = GAUGE.with(Cell::get) else {
        let held = live.wrapping_add(detached);
        let before = FOLDED.with(|folded| folded.replace(held));
        OUTSIDE.fetch_add(held.wrapping_sub(before), Ordering::Relaxed);
        return;
    };
    let shares = SHARES.with(Cell::get).wrapping_mul(STEP);
    let whole = live
        .wrapping_add(detached)
        .wrapping_add(shares)
        .wrapping_add(stacks)
        .wrapping_add(BESIDE.with(Cell::get));
    gauge
        .held
        .store(whole.wrapping_sub(idle), Ordering::Relaxed);
    gauge.whole.store(whole, Ordering::Relaxed);
    if grew || idle > idle_before {
        full(grew);
    }
}

/// Acts on a publish that grew this core's share of the sum: stops the armed request where what
/// requests hold is past the limit, and asks this core to shed connections between requests where
/// that plus what they hold is past it.
fn full(grew: bool) {
    let limit = LIMIT.load(Ordering::Relaxed);
    if limit == NO_LIMIT {
        return;
    }
    if grew {
        stop_if_full(held_by_cores(), limit, super::live_bytes());
    }
    let excess = held_with_connections().wrapping_sub(limit);
    if excess > 0 {
        SHED.with(|shed| shed.set(shed.get().max(excess)));
    }
}

/// How far the memory every core holds, plus what their connections hold between requests, is past
/// the server's limit now, in bytes, or `0` where it is not or no limit is set.
///
/// This core publishes first, so its own share is exact. The server reads it as a connection it
/// closed for memory ends, so a crossing that no later publish repeats is still met.
#[must_use]
pub fn held_past_the_limit() -> isize {
    let limit = LIMIT.load(Ordering::Relaxed);
    if limit == NO_LIMIT {
        return 0;
    }
    report(false);
    held_with_connections().wrapping_sub(limit).max(0)
}

/// How many bytes this core's connections between requests should free now, and `0` once taken.
///
/// A publish sets it when the memory every core holds, plus what their connections hold between
/// requests, has passed the server's limit ([`set_process_limit`]). The server reads it on each
/// turn of a connection, and closes this core's connections between requests until they have freed
/// that much. One thread-local read; nothing is shared.
#[must_use]
pub fn take_shed() -> isize {
    SHED.with(|shed| shed.replace(0))
}

/// Records the server's memory as full for the request armed on this thread, when the sum is past
/// the limit.
fn stop_if_full(held: isize, limit: isize, live: isize) {
    if POLLED.with(Cell::get).is_null() || held <= limit {
        return;
    }
    REFUSED.with(|refused| {
        if refused.get().is_none() {
            refused.set(Some(Refusal {
                asked: 0,
                live,
                full: true,
            }));
        }
    });
    super::publish();
}

/// Publishes this thread's balance now, whatever it moved by. A core calls it as a request starts
/// and as one ends, so the sum is fresh at the moment admission reads it. It never stops a
/// request.
pub fn publish_held() {
    report(false);
}

/// Counts one more admitted request on this core at [`STEP`] until it grows, and publishes. The
/// server's admission calls it for each request it admits.
pub fn hold_share() {
    SHARES.with(|shares| shares.set(shares.get() + 1));
    report(false);
}

/// Gives back a share [`hold_share`] took, where one is still held, and publishes. The server
/// calls it as an admitted request ends.
pub fn give_share_back() {
    SHARES.with(|shares| shares.set((shares.get() - 1).max(0)));
    report(false);
}

/// What every core holds, as each last published it: the sum of their gauges, in bytes.
///
/// Each gauge is stale by at most [`STEP`]. A gauge whose core has ended reads `0`.
#[must_use]
pub fn held_by_cores() -> isize {
    let mut left = SPAN.load(Ordering::Relaxed);
    let mut chunk = &FIRST;
    let mut sum: isize = 0;
    loop {
        for gauge in chunk.gauges.iter().take(left) {
            sum = sum.wrapping_add(gauge.held.load(Ordering::Relaxed));
        }
        left = left.saturating_sub(CHUNK);
        match chunk.next.get() {
            Some(next) if left > 0 => chunk = next,
            _ => return sum,
        }
    }
}

/// What every core's connections hold between requests, as each core last published it, in bytes.
///
/// [`held_by_cores`] leaves these bytes out. Each gauge is stale by at most [`STEP`]. A publish on
/// another core can land between this read and a read of [`held_by_cores`], so the two do not add
/// up to what the process holds: [`held_with_connections`] is that sum.
#[must_use]
pub fn held_between_requests() -> isize {
    let mut left = SPAN.load(Ordering::Relaxed);
    let mut chunk = &FIRST;
    let mut sum: isize = 0;
    loop {
        for gauge in chunk.gauges.iter().take(left) {
            let whole = gauge.whole.load(Ordering::Relaxed);
            sum = sum.wrapping_add(whole.wrapping_sub(gauge.held.load(Ordering::Relaxed)));
        }
        left = left.saturating_sub(CHUNK);
        match chunk.next.get() {
            Some(next) if left > 0 => chunk = next,
            _ => return sum,
        }
    }
}

/// What every core holds plus what its connections hold between requests, as each core last
/// published it, in bytes. This is the sum the server's limit is compared with.
///
/// Each core's term is one atomic written by one publish, so a park that moves bytes from
/// [`held_by_cores`] to [`held_between_requests`] never counts them twice. Each gauge is stale by
/// at most [`STEP`].
#[must_use]
pub fn held_with_connections() -> isize {
    let mut left = SPAN.load(Ordering::Relaxed);
    let mut chunk = &FIRST;
    let mut sum: isize = 0;
    loop {
        for gauge in chunk.gauges.iter().take(left) {
            sum = sum.wrapping_add(gauge.whole.load(Ordering::Relaxed));
        }
        left = left.saturating_sub(CHUNK);
        match chunk.next.get() {
            Some(next) if left > 0 => chunk = next,
            _ => return sum,
        }
    }
}

/// What every thread that is not a core holds, as each last published, in bytes.
///
/// A thread with no gauge adds the change of its balance here at each [`STEP`] it crosses, and
/// once more as it ends ([`release_pooled_blocks`](super::release_pooled_blocks)). So a block one
/// thread allocates and another frees counts until the free, and an ended thread's balance stays in
/// the sum. Each running thread is stale by at most one [`STEP`]; a thread that calls
/// [`publish_held`] first reads its own share exact. A process with no core, such as the language
/// server, reads its live heap here. It costs a thread that is not a core one relaxed add per
/// [`STEP`], and one thread-local cell; a core pays nothing more.
#[must_use]
pub fn held_outside_cores() -> isize {
    OUTSIDE.load(Ordering::Relaxed)
}

/// What this thread last published into its gauge, in bytes, or `None` on a thread that is not a
/// core. One term of [`held_by_cores`], which a test reads to leave other cores out.
#[must_use]
pub fn held_by_this_core() -> Option<isize> {
    GAUGE
        .with(Cell::get)
        .map(|gauge| gauge.held.load(Ordering::Relaxed))
}

/// Sets the sum past which a growing request is stopped, or removes it with `None`.
///
/// The server sets it at boot and again at each reload. A limit too large for the balance's type
/// is no limit.
pub fn set_process_limit(bytes: Option<u64>) {
    let limit = bytes.map_or(NO_LIMIT, |bytes| isize::try_from(bytes).unwrap_or(NO_LIMIT));
    LIMIT.store(limit, Ordering::Relaxed);
}

/// The limit [`set_process_limit`] last set, or `None`.
#[must_use]
pub fn process_limit() -> Option<u64> {
    match LIMIT.load(Ordering::Relaxed) {
        NO_LIMIT => None,
        limit => u64::try_from(limit).ok(),
    }
}

/// This thread's gauge, held for as long as the thread runs as a core.
///
/// Not `Send`: the gauge belongs to the thread that claimed it. Dropping it sets the gauge to `0`
/// and gives it back for the next core to claim.
#[derive(Debug)]
pub struct CoreGauge {
    /// `None` where this thread already had a gauge when it claimed again.
    gauge: Option<&'static Gauge>,
    _thread: std::marker::PhantomData<*const ()>,
}

impl CoreGauge {
    /// Claims a free gauge for this thread and publishes its balance into it.
    ///
    /// A thread that already has one keeps it, and the guard this returns gives nothing back.
    #[must_use]
    pub fn claim() -> Self {
        let mut held = Self {
            gauge: None,
            _thread: std::marker::PhantomData,
        };
        if GAUGE.with(Cell::get).is_some() {
            return held;
        }
        let gauge = free_gauge();
        // From now on the gauge counts this thread's whole balance, so its share of
        // `OUTSIDE` comes out, or the sum would count it twice.
        let folded = FOLDED.with(|folded| folded.replace(0));
        OUTSIDE.fetch_sub(folded, Ordering::Relaxed);
        GAUGE.with(|mine| mine.set(Some(gauge)));
        held.gauge = Some(gauge);
        publish_held();
        held
    }
}

impl Drop for CoreGauge {
    fn drop(&mut self) {
        let Some(gauge) = self.gauge else {
            return;
        };
        GAUGE.with(|mine| mine.set(None));
        gauge.held.store(0, Ordering::Relaxed);
        gauge.whole.store(0, Ordering::Relaxed);
        gauge.owned.store(false, Ordering::Release);
    }
}

/// The first gauge no core owns, owned now, appending a block where every one is taken.
fn free_gauge() -> &'static Gauge {
    let mut chunk = &FIRST;
    let mut index = 0;
    loop {
        for gauge in &chunk.gauges {
            index += 1;
            if gauge
                .owned
                .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
            {
                SPAN.fetch_max(index, Ordering::Relaxed);
                return gauge;
            }
        }
        chunk = chunk.next.get_or_init(|| Box::leak(Box::new(Chunk::new())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Ctx, OutputSink};

    /// What a connection takes outside the heap counts for admission while a program runs on it,
    /// and not before or after.
    #[test]
    fn a_connection_that_runs_a_program_counts_for_admission() {
        std::thread::spawn(|| {
            let _core = CoreGauge::claim();
            let held = || {
                publish_held();
                GAUGE
                    .with(Cell::get)
                    .map_or(0, |gauge| gauge.held.load(Ordering::Relaxed))
            };
            open_connection();
            let idle = held();
            connection_runs_a_program(true);
            assert_eq!(held() - idle, CONNECTION_OUTSIDE_HEAP);
            assert_eq!(idle_here(), 0, "the connection still counts as idle");
            connection_runs_a_program(false);
            assert_eq!(held(), idle);
            assert_eq!(idle_here(), CONNECTION_OUTSIDE_HEAP);
            close_connection();
            assert_eq!(held(), idle);
        })
        .join()
        .expect("the case panicked");
    }

    /// What this thread's gauge last published for its connections between requests.
    fn idle_here() -> isize {
        GAUGE.with(Cell::get).map_or(0, |gauge| {
            gauge.whole.load(Ordering::Relaxed) - gauge.held.load(Ordering::Relaxed)
        })
    }

    /// A connection on this core, armed on this stack as a spawn arms it, that holds a buffer of
    /// `bytes` between requests once its stack has parked.
    fn an_idle_connection(bytes: usize) -> (Ctx, Vec<u8>) {
        let mut connection = Ctx::new(OutputSink::Sink);
        connection.leave_this_stack();
        connection.arm_on_this_stack();
        connection.between_requests();
        let buffer = vec![1_u8; bytes];
        super::super::ArmedStack::take().resume();
        publish_held();
        (connection, buffer)
    }

    /// Every core publishes what its connections hold between requests beside its balance, and
    /// the sum of every core is at least each core's figure. A request on the connection counts
    /// those bytes until it ends, and they are set aside again after it.
    #[test]
    fn every_core_publishes_what_its_idle_connections_hold() {
        const BYTES: usize = 8 * 1024 * 1024;
        let bytes = isize::try_from(BYTES).expect("a small constant");
        let (seen_tx, seen_rx) = crossbeam_channel::unbounded();
        let mut ends = Vec::new();
        let mut cores = Vec::new();
        for _ in 0..2 {
            let seen = seen_tx.clone();
            let (end_tx, end_rx) = crossbeam_channel::unbounded::<()>();
            ends.push(end_tx);
            cores.push(std::thread::spawn(move || {
                let _core = CoreGauge::claim();
                let held = an_idle_connection(BYTES);
                seen.send(idle_here()).expect("the test is waiting");
                // The core stays claimed until the sum has been read.
                let _ = end_rx.recv();
                drop(held);
            }));
        }
        let each: Vec<isize> = (0..2)
            .map(|_| seen_rx.recv().expect("a core published"))
            .collect();
        let sum = held_between_requests();
        drop(ends);
        for core in cores {
            core.join().expect("a core thread panicked");
        }
        for figure in &each {
            assert!(
                *figure >= bytes,
                "a core published {figure} bytes for a connection that holds {bytes}"
            );
        }
        assert!(
            sum >= each.iter().sum::<isize>(),
            "the sum {sum} is less than the cores' figures {each:?}"
        );

        let (on_turn, in_flight, again) = std::thread::spawn(move || {
            let _core = CoreGauge::claim();
            let (mut connection, buffer) = an_idle_connection(BYTES);
            let on_turn = connection.held_between_requests().unwrap_or(0);
            // A request starts on the connection, so its bytes count as held again.
            connection.reroot();
            publish_held();
            let in_flight = idle_here();
            connection.between_requests();
            super::super::ArmedStack::take().resume();
            publish_held();
            let again = idle_here();
            drop((buffer, connection));
            (on_turn, in_flight, again)
        })
        .join()
        .expect("the core thread panicked");
        assert!(
            on_turn >= bytes,
            "the connection read {on_turn} bytes between requests"
        );
        assert!(
            in_flight < bytes,
            "a connection with a request in flight was still published as idle: {in_flight}"
        );
        assert!(
            again >= bytes,
            "the buffer that grew before a request was not set aside after it: {again}"
        );
    }

    /// A request that leaves after-response work running sends its connection to wait on a fresh
    /// tree. The buffer the connection held as that request started is set aside there, and the
    /// gauge's idle figure counts it, as it does where the connection keeps its tree.
    #[test]
    fn after_response_work_leaves_the_connections_buffer_idle() {
        const BYTES: usize = 8 * 1024 * 1024;
        let bytes = isize::try_from(BYTES).expect("a small constant");
        let (in_flight, again, read) = std::thread::spawn(move || {
            let _core = CoreGauge::claim();
            let (mut connection, buffer) = an_idle_connection(BYTES);
            connection.reroot();
            publish_held();
            let in_flight = idle_here();
            // The request leaves work running in its tree, so the connection waits on a fresh one.
            let mut deferred = connection.isolate(OutputSink::Buffer(Vec::new()));
            deferred.leave_this_stack();
            let left = connection.tree_key();
            connection.between_requests();
            assert_ne!(
                connection.tree_key(),
                left,
                "a connection whose request left work running kept that request's tree"
            );
            super::super::ArmedStack::take().resume();
            publish_held();
            let again = idle_here();
            let read = connection.held_between_requests().unwrap_or(0);
            drop((deferred, buffer, connection));
            (in_flight, again, read)
        })
        .join()
        .expect("the core thread panicked");
        assert!(
            in_flight < bytes,
            "a connection with a request in flight was still published as idle: {in_flight}"
        );
        assert!(
            again >= bytes,
            "the connection's buffer was counted as a request's while after-response work ran: \
             the core published {again} bytes idle"
        );
        assert!(
            read >= bytes,
            "the connection read {read} bytes between requests while after-response work ran"
        );
    }
}
