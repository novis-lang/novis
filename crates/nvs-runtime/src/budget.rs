//! The per-request resource budget: the live-byte counter the runtime keeps in
//! every build, and the `[limits] memory` ceiling a request is measured
//! against. The output count of `[limits] max_output` is the request tree's.
//!
//! `rule:errors/on-limit` names
//! memory among the resource limits whose breach is a `FATAL`,
//! and [`crate::affordable`]'s own doc comment says why the count lives
//! here rather than at the members that allocate: a guard written per call site
//! is a guard the next call site forgets, which is the shape of PHP's own
//! history — its `memory_limit` is enforced in the allocator precisely because
//! per-function checks did not hold. So the counter sits in the one place every
//! allocation passes through, and [`Ctx`](crate::Ctx) holds the request's share
//! of it.
//!
//! # Why this is not `counting_alloc`
//!
//! That module counts too, and it is `#[cfg(test)]`: it exists for the leak
//! guards, its counters are read by assertions and by nothing else, and a build
//! that ships never has it. This one is the opposite in every one of those —
//! it is compiled into every build, it is read by the request path, and a tree
//! without it has no enforceable cap. They share an arithmetic and nothing
//! else, so `Counting` feeds `add` rather than keeping a count of its own: a
//! test build registers `Counting` as its global allocator, so without that
//! call the very builds the unit tests run in would be the only ones not
//! counting.
//!
//! # Per *thread*, read as per *request*
//!
//! [`live_bytes`] is a thread-local balance, for the reason `counting_alloc`'s
//! own header gives: a process-wide counter would fold every other worker's
//! allocations into the answer, and every allocation a request makes happens on
//! the thread running it. A request is charged the *difference* between that
//! balance now and the balance when its [`Ctx`](crate::Ctx) was made —
//! [`Ctx::memory_used`](crate::Ctx::memory_used).
//!
//! # Per request *tree* across switches
//!
//! A core interleaves many requests: each one parks at an await and at every
//! time slice, and its neighbours allocate and free while it is parked. So the
//! balance a task reads is its request *tree's*, not the thread's: every turn
//! is charged to the tree that ran it. [`TreeState::balance`](crate::TreeState)
//! is that tree's balance as its last turn on its root core left it, and
//! [`FOREIGN`] is how far the thread's balance stands from it, which
//! [`live_bytes`] subtracts. A park stores the running tree's balance, and
//! every resume, a task's first turn included, sets [`FOREIGN`] from the
//! balance of the tree it resumes. That is O(1) per switch and allocates
//! nothing. A child's context is dropped as one more turn of its tree
//! ([`Ctx::end_in_its_turn`](crate::Ctx::end_in_its_turn)), and a connection
//! that starts the next request's tree hands its running turn to it
//! ([`Ctx::reroot`](crate::Ctx::reroot)), so a byte is given back on the tree
//! it was charged to. A spawn that hands a new tree its context moves the
//! context's own allocations and the task's body off the spawning tree
//! ([`Ctx::hand_over_its_making`](crate::Ctx::hand_over_its_making)), because
//! the new tree frees them. Otherwise an accept loop is charged once for every
//! connection it serves.
//!
//! **The unit is the tree and never one task's stack**
//! (`rule:security/isolate-budget-is-the-trees`). A `Core\Task` child charges
//! its stack to its parent and files results the parent then holds, so the
//! tasks of one tree read one balance, and children that each stay under the
//! tree's ceiling still cross it together. Only turns of *other* trees move a
//! parked tree's offset, so two requests that take turns on one core are each
//! charged their own bytes, and only the one past its own limit stops
//! (`rule:security/isolate-shares-nothing`, `rule:errors/on-limit`). The
//! ceiling, the mark and the refusal's figure are read in the same units, and
//! the allocation path is unchanged: the ceiling is stored against the
//! thread's live balance, and moves with the offset at each resume.
//!
//! A task is in its tree's units from its first turn to its end, whatever
//! context it makes inline. A context running off its tree's root core has no
//! tree balance to share there, and its stack keeps the offset it had, which
//! is the thread's balance as before. A block one request allocates and
//! another frees is still charged to the one that frees it, as a block that
//! crosses threads is below. The bytes a request hands to a neighbour are rare
//! and bounded by what it was allowed to hold.
//!
//! A block allocated on one thread and freed on another makes the freeing
//! thread's balance go negative, which is why the counter is signed: it stays a
//! readable number rather than a huge one, and a request's *used* figure
//! saturates at zero rather than wrapping. A negative balance is also a credit
//! the freeing request could spend past its ceiling, so a block that crosses
//! threads on purpose — the answer of a job on the blocking pool — is moved
//! from one balance to the other with [`carry`].
//!
//! **The output count is the tree's, and no thread has one.** `[limits]
//! max_output` counts what a request and every isolate under it wrote
//! (`rule:security/isolate-shares-nothing`), so the count is one word of
//! [`TreeState`](crate::TreeState), and each context subtracts what the tree
//! had written when the context was made. A write names its context, so the
//! right tree is charged whatever else the core ran, and a switch saves
//! nothing. A child placed on another core has a count of its own, which the
//! contexts it makes there share. The count only grows, because bytes written
//! to a response are never given back.
//!
//! # The part a thread cannot hold
//!
//! A request tree is one core's until a child is placed on another one
//! (`rule:concurrency/on-worker-runs-the-child-on-another-core`), and from that
//! moment the counters above hold only part of the answer: the child's bytes
//! are on the far core's balance, where the root's reading cannot see them and
//! the root's ceiling cannot stop them. [`OffCore`] is the rest — an atomic
//! pair, one per request tree, that a context running off the root's core
//! charges its own share into and every context on the root's core adds to its
//! reading.
//!
//! **It is the tree's and not the placing context's.** A pair made by whichever
//! context happened to place the child would be one that context's own
//! ancestors never learn about, and the ceiling that stops a tree is the root's
//! (`rule:security/isolate-budget-is-the-trees`) — the root has no registry of
//! live descendants to walk, which is the same argument that puts the safepoint
//! word in one allocation per tree. So the pair sits in that allocation, and a
//! tree that places nothing off its core pays two words nothing ever writes and
//! one relaxed load per reading.
//!
//! A member off the root's core publishes **at its own polls**, not at its
//! allocations, so the root's reading of it is as fresh as that member's last
//! poll. Nothing enforced rests on that freshness: what bounds such a child is
//! the sub-cap it is handed where it is placed, which is what remains of the
//! tree's budget there and never more.
//!
//! # Where the breach is noticed
//!
//! Counting is universal; *noticing* is not, and the difference is worth
//! knowing before trusting the cap.
//! [`Ctx::memory_breach`](crate::Ctx::memory_breach) is asked by
//! [`crate::run_helper`], on the way in to every `Core` member, and by
//! [`crate::nvs_safepoint`], the poll compiled code makes between statements.
//! Together those bound any program that calls anything.
//!
//! **The allocator itself is what bounds the rest.** A request whose ceiling
//! is armed carries it here as an absolute balance — [`armed_ceiling`] — and
//! [`add_to`] compares every *growing* allocation against it. A crossing raises
//! [`SafepointFlags::MEMORY_LIMIT`](crate::SafepointFlags) — and beside it
//! [`SafepointFlags::COLLECT`](crate::SafepointFlags), which is where the
//! in-flight cycle collector runs ([`publish`]), as it also does a little
//! earlier (*collecting before the ceiling* below) — in the word that
//! request's tree polls, which is why a loop allocating only through the
//! ctx-less helpers — `nvs_str_concat`, `nvs_array_append` — stops at its own
//! next back edge rather than at whatever member it happens to call next. The
//! flag is a *request to poll*, not the verdict: what it wakes asks
//! [`Ctx::memory_breach`](crate::Ctx::memory_breach) against these counters, so
//! a crossing given back before the poll arrives is lowered there rather than
//! reported.
//!
//! **Bounding one operation rather than a loop means refusing in front of the
//! allocation**, where the size is known and the caller is ours. [`affords`] is
//! that question, and a `false` from it is the refusal itself: the bytes are
//! never asked for, so the request goes on holding *less* than its ceiling and
//! no counter here can say what happened. The verdict is therefore kept beside
//! the counters rather than derived from them, and
//! [`Ctx::over_memory_limit`](crate::Ctx::over_memory_limit) is where the poll
//! reads it. The seam that asks is the value allocators in [`crate::string`]
//! and [`crate::array`], never this module's own `GlobalAlloc`, whose null
//! reaches `handle_alloc_error` and aborts the process.
//!
//! Every allocator whose size is a **count off a call site** asks it: the value
//! allocators named above, and [`crate::affordable`], which is the one seam
//! every count-shaped `Core` argument is checked at. So a request cannot ask
//! for its whole ceiling twice over in a single operation and hold the bytes
//! until its next poll — the ask is refused in front of the allocation, where
//! [`add_to`]'s compare could only have caught the *second* such operation.
//!
//! # Collecting before the ceiling
//!
//! A refusal is final, and the collector never runs for it. So the collector
//! has to run while the request is still under its ceiling, or a program whose
//! live data fits is stopped by the cycles it has already dropped. Collecting
//! only at a crossing leaves that to luck: a growth through the global
//! allocator crosses first, often by kilobytes, and an ordinary value
//! allocation made before the next poll is refused in front of the bytes
//! the collector would have given back.
//!
//! So a capped request arms a second threshold, [`Counters::collect_at`], an
//! eighth of its limit below the ceiling. A growing allocation that passes it
//! raises [`SafepointFlags::COLLECT`](crate::SafepointFlags) alone, and the
//! next poll collects while the request is under its ceiling. The compare is
//! the one [`add_to`] already made: it reads the collect threshold in place of
//! the ceiling, and the cold [`crossed`] tells the two apart. A request far
//! below its limit pays exactly what it paid before.
//!
//! **It asks again only after a collect.** The ask moves the threshold up to
//! the ceiling, and [`rearm_collect`], after the walk, moves it back above the
//! balance the walk left by half of the room left under the ceiling, and by
//! at least a sixteenth of the limit. It is never under the eighth and never
//! over the ceiling. So two collects the threshold asks for are always at
//! least a sixteenth of the limit of growth apart, and a request whose live
//! data sits near its ceiling makes at most one per sixteenth of its limit
//! that it allocates. A request that never holds more than seven eighths of
//! its limit makes no extra collect at all. A balance that settles within a
//! sixteenth of the ceiling is asked for a collect only at a crossing, as
//! before.
//!
//! Half of the room, because a step of a sixteenth alone put the threshold
//! under the peak of a request that keeps most of its limit live and makes one
//! large temporary per round. Each round then crossed it, and each collect
//! found nothing to free. Half of the room moves the threshold past that peak
//! wherever the temporary is smaller than half of what is left.
//!
//! An eighth, because the threshold must sit further below the ceiling than
//! what a request grows between two polls, and that growth is a value or an
//! object, or one doubling of a vector that holds a share of what the request
//! holds. A global-allocator growth in the map cycles of `nvs-codegen`'s
//! `revocable` tests crosses the ceiling by about 21 KB of a 512 KiB limit,
//! a twenty-fifth of it.
//!
//! **What it spends.** Latency: the extra collects above, only for a request
//! within an eighth of its limit. Memory: per request, up to half of the room
//! left under its ceiling may be cycles not yet collected, always inside the
//! ceiling the request already has, and the threshold is one hot cell of
//! [`Counters`] and one cold one. Security: unchanged. The ceiling,
//! the refusal in [`affords`] and the overshoot bound are the same numbers,
//! and the threshold only asks for a collect, which a request inside its
//! ceiling was always allowed to have.
//!
//! # Whose bytes they are
//!
//! A per-*thread* balance reads as a per-*request* one only while every byte on
//! the thread belongs to the request running there, and a cross-request store
//! is where that stops being true: a `Core\Cache` entry outlives the request
//! that wrote it and is freed by whichever request evicts it. Left on
//! [`live_bytes`], that is a ceiling a program widens at will — fill the store
//! in one request, free it in the next, and the second request's balance falls
//! below the baseline its ceiling was armed against, buying headroom the
//! operator never granted.
//!
//! [`Detached`] is the bracket that answers it. An allocation or a release made
//! while one is held moves [`detached_bytes`] instead, so the bytes stay
//! counted against the process and leave the running request's reading exactly
//! where they found it. What bounds them is the store's own limit, because they
//! are not the request's to cap.
//!
//! **What a bracket owes is symmetry**, and that is the one part the shape
//! cannot enforce: a block allocated inside one and freed outside it lowers a
//! balance its allocation never raised, which is this same hole pointing the
//! other way. So the bracket belongs to the store, around every path that
//! allocates or frees what it holds, rather than to a call site that happens to
//! be storing. Charging a free to whoever allocated the block instead needs
//! per-request provenance, which is what a request arena
//! gives; until then, a store that is not bracketed is one whose frees are the
//! freeing request's.
//!
//! # What it spends
//!
//! Per `rule:programs/memory-priority`'s *say what
//! you spend*: the counter cells below, one set per thread — never per request,
//! and never growing with requests served — plus one `isize` on each
//! [`Ctx`](crate::Ctx) for the mark it displaced, which
//! `rule:observability/a-memory-peak-is-recorded-not-asked-for` states. The
//! cells an allocation touches are one `const`-initialized struct,
//! [`Counters`], at the start of [`PerThread`], every cell they read in its
//! first 64 bytes. `crate::alloc`'s block cache is the rest of that storage,
//! so [`Accounting`]'s `alloc`, `alloc_zeroed`, `dealloc` and `realloc` each
//! make **one** thread-local lookup and serve both the cache and the
//! counters from it. A `realloc` charges its new size and gives back its old
//! one through that same lookup. On the
//! allocation path it is a read-modify-write of the live balance per
//! `dealloc`, and of each memory counter per `alloc` — the high-water mark a
//! compare that stores only when it moves. Each is a load, an add and a store
//! at a fixed offset from that one lookup. Timed alone, the update of an
//! allocation and its release reads from 0.67x to 1.15x of a platform heap
//! round trip, depending on the CPU, and
//! `the_memory_mark_stays_small_beside_the_allocation_it_fronts` in
//! `benches/abi-probe/tests/perf_guards.rs` holds it under twice that.
//! `crate::alloc`'s ignored probe times the whole counted round trip, cache
//! and counters together: about 7.5 ns on a Linux machine whose platform heap
//! round trip took 5.2 ns.
//!
//! Per request, the cost is that update once for each allocation and once
//! for each free. `nvs-cli`'s `serve` tests record how many allocations one
//! served request makes in a debug build: 25 for `hello`, 163 for the
//! `json-api` compare case and 664 for `html-page`. At the 1.15x bound above,
//! about 6 ns per allocation and its free, that is roughly 0.15 µs, 1 µs and
//! 4 µs of a request. It is bought deliberately: AGENTS.md's priority
//! ordering puts request isolation above latency, and a cap nothing counts
//! against is not a cap.
//!
//! The ceiling above it is five more cells of the same set — the threshold,
//! the collect threshold and its step, the address a crossing publishes into,
//! and the bit a refusal is remembered in — and on the allocation path one
//! load from [`Counters`] and one compare per *growing* allocation. A request under no ceiling arms `0` and stops at that
//! compare, which is why the sentinel is zero rather than a maximum: the
//! uncapped case is the one that must stay shortest. [`affords`] is one more
//! load and an add, paid only by an allocator that asks it, and each
//! [`Ctx`](crate::Ctx) carries the bit it displaced beside the threshold it
//! displaced.
//!
//! The accounting boundary is three more fields of [`Counters`] and one
//! predictable branch per allocation, taken by the store that opened a bracket
//! and by nothing else. The flag sits among the fields every allocation
//! reads, and the detached balance and its mark after them.
//!
//! [`OffCore`] is two words per request *tree*, inside an allocation the tree
//! already makes, plus one relaxed load per reading taken on its root core and
//! one read-modify-write per poll taken by a member off it. Nothing on the
//! allocation path reads or writes them.
//!
//! The per-core gauge admission reads is `gauge`'s, and its module doc says
//! what it spends: one compare per balance change on the allocation path, and
//! a relaxed store once the balance has moved a mebibyte.
//!
//! A memory `FATAL` reports the peak, through
//! [`Ctx::memory_held`](crate::Ctx), and it adds no cell and no work on the
//! allocation path: the mark it reads is the one [`Counters`] already keeps.
//! Before a breach the request was under its ceiling, so the mark since its
//! context began is also the mark since the breach. The read happens only
//! once a poll has found the breach. A debug build also checks each member
//! call against `bun nv proofs --overshoot`'s bound (`run_helper`'s
//! `overshoot_backstop`). That is two thread-local loads per call, and a
//! release build does not compile it. The backstop judges only a context with
//! a ceiling, so a debug build's [`Ctx::new`](crate::Ctx::new) arms the shipped
//! default one: every Rust test runs under it, and a test that needs a larger
//! heap sets its own limit and says why.

use std::alloc::{GlobalAlloc, Layout};
use std::cell::Cell;

mod gauge;
mod registry;

use registry::Balance;
pub use registry::process_live_bytes;

pub(crate) use gauge::program_stack_grew;
pub use gauge::{
    CONNECTION_OUTSIDE_HEAP, CoreGauge, PROGRAM_STACK_OUTSIDE_HEAP, STEP as GAUGE_STEP,
    close_connection, connection_runs_a_program, give_share_back, held_between_requests,
    held_by_cores, held_by_this_core, held_outside_cores, held_past_the_limit,
    held_with_connections, hold_share, open_connection, process_limit, program_stack_given_back,
    program_stack_taken, publish_held, set_process_limit, swap_stack_growth, take_shed,
};

/// What [`Accounting`] forwards to: the calling thread's block cache wherever
/// the pool is used, taken from the same lookup as its counters, and the
/// platform heap everywhere else. In an optimized build the cache takes its
/// blocks from mimalloc in secure mode, and in a test build from the platform
/// heap unless it is also optimized.
///
/// The split is `crate::alloc`'s, not this module's (its § *The backing*). A
/// debug build is left on the platform heap so a recycled block is never a
/// block valgrind fails to see freed, and the `sanitizer` feature takes the
/// pool and mimalloc out for the same reason. Counting is orthogonal to both: it sits outside whichever backing
/// allocator is chosen, so [`live_bytes`] means the same thing in every build.
#[cfg(all(any(test, not(debug_assertions)), not(feature = "sanitizer")))]
#[inline]
fn backing(thread: &PerThread) -> &crate::alloc::Cache {
    &thread.cache
}

/// [`backing`] where the pool is not used: the platform heap.
#[cfg(not(all(any(test, not(debug_assertions)), not(feature = "sanitizer"))))]
#[inline]
fn backing(_: &PerThread) -> &'static std::alloc::System {
    &std::alloc::System
}

/// The cells every allocation and every free on this thread reads or writes,
/// in one thread-local so the allocation path looks the thread's storage up
/// once.
///
/// `#[repr(C)]` so the order below is the layout: the cells an ordinary
/// allocation touches come first and sit inside the first 64 bytes, which
/// [`HOT_SPAN`] asserts, and the two a [`Detached`] bracket alone moves
/// follow. `gauge`'s marks live here too, because the allocation path
/// compares against them on every call.
///
/// Not `#[repr(align(64))]`, so the hot cells may cross a cache line. A
/// thread-local's alignment is held to the platform loader's TLS alignment,
/// which no Windows, Miri or ASAN run here has tested, and Linux's guards show
/// no cost to buy back. [`HOT_SPAN`] keeps the cells within 64 bytes, so the
/// attribute is all a later change adds.
#[repr(C)]
#[derive(Debug)]
struct Counters {
    /// How many bytes this thread has allocated and not yet freed.
    live: Balance,
    /// [`live`](Counters::live) at this thread's last publish into its gauge.
    live_mark: Cell<isize>,
    /// The highest [`live`](Counters::live) has reached since the innermost
    /// live [`Ctx`](crate::Ctx) rebased this mark —
    /// `rule:observability/a-memory-peak-is-recorded-not-asked-for`'s recorded
    /// high-water mark. It moves in [`carry`], inside the branch that already
    /// tests for a positive delta, rather than being sampled by whoever asks:
    /// deterministic release means a spike is gone by the time a reader
    /// arrives, and the spike is what the mark exists for.
    peak: Cell<isize>,
    /// The [`live`](Counters::live) balance the running request may not pass,
    /// or `0` for one under no ceiling.
    ///
    /// `rule:errors/on-limit`'s memory limit as an **absolute** balance rather
    /// than as the request's own reading, so that the compare in [`carry`]
    /// subtracts nothing first. [`Ctx::refresh_limits`](crate::Ctx) is the one
    /// pass that computes the ceiling and [`arm`] the one writer of this, but
    /// for [`credit_turn`], which moves it with [`FOREIGN`] so the ceiling in
    /// the tree's own units stays where it is.
    ceiling: Cell<isize>,
    /// The [`live`](Counters::live) balance past which a growing allocation
    /// asks the next poll to collect, or `0` where
    /// [`ceiling`](Counters::ceiling) is `0`. Never above the ceiling, so the
    /// one compare in [`shift`] against it is also the compare that notices a
    /// crossing of the ceiling. The module doc's *collecting before the
    /// ceiling* owns where it is armed and how it moves.
    collect_at: Cell<isize>,
    /// Monotonic: how many allocation requests this thread has made.
    requests: Cell<usize>,
    /// Monotonic: how many bytes those requests asked for.
    total: Cell<usize>,
    /// Whether this thread is inside a [`Detached`] bracket, where an
    /// allocation is the process's rather than the running request's.
    detaching: Cell<bool>,
    /// The balance a [`Detached`] bracket moves in place of
    /// [`live`](Counters::live): how many bytes this thread has allocated on
    /// the process's behalf and not yet given back.
    ///
    /// Signed for the live balance's reason, and more plainly so — a store
    /// filled by a request on one core and emptied by a request on another is
    /// the ordinary case for cross-request state rather than the exception it
    /// is for a request's own values.
    detached: Balance,
    /// [`detached`](Counters::detached) at this thread's last publish.
    detached_mark: Cell<isize>,
    /// How far a collect moves [`collect_at`](Counters::collect_at) above the
    /// balance it left: a sixteenth of the armed request's limit. Read only
    /// after a collect, so it sits outside the hot cells.
    collect_step: Cell<isize>,
}

impl Counters {
    const fn new() -> Self {
        Self {
            live: Balance::new(),
            // Far from the balance, so the thread's first change reaches `registry::visit`.
            live_mark: Cell::new(registry::FAR),
            peak: Cell::new(0),
            ceiling: Cell::new(0),
            collect_at: Cell::new(0),
            requests: Cell::new(0),
            total: Cell::new(0),
            detaching: Cell::new(false),
            detached: Balance::new(),
            detached_mark: Cell::new(registry::FAR),
            collect_step: Cell::new(0),
        }
    }
}

/// How far into [`Counters`] the cells an ordinary allocation touches reach.
/// Held to one 64-byte line.
const HOT_SPAN: usize =
    std::mem::offset_of!(Counters, detaching) + std::mem::size_of::<Cell<bool>>();
const _: () = assert!(HOT_SPAN <= 64);

/// Everything the allocation path reads or writes on this thread: the memory
/// counters and, where `crate::alloc` is compiled, its block cache.
///
/// They share one thread-local so [`Accounting`]'s `alloc`, `alloc_zeroed`,
/// `dealloc` and `realloc` each look the thread's storage up once, and hand
/// the cache to the free list and the counters to [`add_to`]. Two
/// thread-locals cost two lookups per allocation for the same work.
///
/// `#[repr(C)]` keeps [`Counters`] first, so [`HOT_SPAN`] still measures from
/// the start of the storage. The cache's 16 classes follow, 256 bytes.
#[repr(C)]
#[derive(Debug)]
struct PerThread {
    counters: Counters,
    #[cfg(any(test, not(debug_assertions)))]
    cache: crate::alloc::Cache,
    /// The thread's place in the list [`process_live_bytes`] sums.
    link: registry::Link,
}

impl PerThread {
    const fn new() -> Self {
        Self {
            counters: Counters::new(),
            #[cfg(any(test, not(debug_assertions)))]
            cache: crate::alloc::Cache::new(),
            link: registry::Link::new(),
        }
    }
}

thread_local! {
    /// The calling thread's [`PerThread`].
    ///
    /// It **must** be `const`-initialized and hold no `Drop` type, which is
    /// `crate::alloc`'s *one trap*. A lazily-initialized thread-local
    /// allocates its own state, and one with a destructor registers that
    /// destructor. Both happen from inside the allocator, which recurses.
    /// `Cell`s of integers and pointers are neither.
    static THREAD: PerThread = const { PerThread::new() };
    /// How far the thread's live balance stands from the running tree's own
    /// balance: the module doc's *per request tree across switches*. [`live_bytes`]
    /// subtracts it, and [`ArmedStack`] carries it with the stack.
    static FOREIGN: Cell<isize> = const { Cell::new(0) };
    /// The request tree whose turn the running stack is, or `None` on a stack
    /// that runs no task of a tree on its root core.
    ///
    /// A handle rather than an address, because the scheduler takes it off the
    /// thread after a task's last turn, when the task's context and maybe the
    /// tree's last other holder are gone. Only moved at a switch, so no
    /// reference count changes there: one clone at a task's first turn, one
    /// drop after its last. Never read by the allocator, which is what lets it
    /// hold a type with `Drop`.
    static TURN: Cell<Option<std::sync::Arc<crate::TreeState>>> = const { Cell::new(None) };
    /// The request tree whose wall deadline bounds the running stack's parks
    /// where [`TURN`] is `None`: a child placed on another core, whose turns
    /// are not its tree's ([`crate::Ctx::arm_on_this_stack`]). Moved at a
    /// switch with [`TURN`], and read only by [`ArmedStack::bound`]. The
    /// memory accounting still reads [`TURN`] alone. It costs one word per
    /// parked task and one thread-local move per park and per resume. Reading
    /// the view the child published to the watchdog was declined: that view is
    /// `nvs-host`'s, and the `Ctx` already has the same tree.
    static BOUND: Cell<Option<std::sync::Arc<crate::TreeState>>> = const { Cell::new(None) };

    /// The safepoint word the request that armed the ceiling polls, or null
    /// where nothing is armed.
    ///
    /// Read by an allocation that has already crossed the ceiling and by
    /// nothing else, which is why it is a second cell rather than a field
    /// beside the threshold: the ordinary path loads the ceiling alone.
    static POLLED: Cell<*const std::sync::atomic::AtomicU64> =
        const { Cell::new(std::ptr::null()) };
    /// The first allocation this thread's running request was refused, or
    /// `None` — [`refuse`]'s verdict, which no counter can be read for.
    ///
    /// Per thread because the allocators that hit a refusal hold no
    /// [`Ctx`](crate::Ctx) to record it on, and confined to one request because
    /// the context that is refused displaces this cell exactly as it displaces
    /// the ceiling.
    static REFUSED: Cell<Option<Refusal>> = const { Cell::new(None) };
    /// Whether this thread is inside `rule:errors/on-limit`'s reserve, where
    /// [`affords`] answers without asking the balance — see [`Reporting`].
    static REPORTING: Cell<bool> = const { Cell::new(false) };
}

/// `rule:errors/on-limit`'s reserve, open for as long as this value lives: the
/// pre-check in front of an allocation answers `true` while one is held.
///
/// The bytes a *report* costs are bytes the request has already been told it
/// cannot afford — it is over its ceiling, which is the entire reason there is
/// a report — so a pre-check applied to the runtime building one is a tier that
/// says nothing, for the same reason a handler that cannot allocate is. What
/// still bounds it is the counting ceiling: [`add_to`] compares the widened
/// threshold behind every allocation, and the poll that follows stops a report
/// that overran the slice it was lent.
///
/// It covers the runtime's **own** construction and never user code. A limit
/// handler's body runs outside it, so a program lent the reserve is still
/// refused a single allocation past the widened ceiling. Nesting is safe: each
/// guard puts back what it found rather than closing the reserve outright.
///
/// The request's verdict ([`refused`]) is set aside too. A graph copy and a
/// string's allocation read it, and each would stop for a refusal that came
/// before the report. It is back when the guard closes, so the next poll still
/// stops the request.
#[derive(Debug)]
pub struct Reporting {
    /// Whether the reserve was open already.
    open: bool,
    /// The verdict from before this guard.
    refused: Option<Refusal>,
}

impl Reporting {
    /// Opens the reserve, and answers the guard that closes it again.
    #[must_use]
    pub fn begin() -> Self {
        Self {
            open: REPORTING.with(|open| open.replace(true)),
            refused: take_refusal(),
        }
    }
}

impl Drop for Reporting {
    fn drop(&mut self) {
        REPORTING.with(|open| open.set(self.open));
        // With none from before, one recorded meanwhile stays: the server's
        // memory may run out while a report is built.
        if self.refused.is_some() {
            restore_refusal(self.refused);
        }
    }
}

/// The accounting boundary of a cross-request store, open for as long as this
/// value lives: an allocation or a release made while one is held moves
/// [`detached_bytes`] and leaves [`live_bytes`] — and with it every request's
/// reading and every armed ceiling — where it found it.
///
/// The module doc's *whose bytes they are* says which bytes these are and why a
/// request must not be charged or credited for them. What a bracket owes is
/// symmetry, so it is held by the **store**, around every path that allocates
/// or frees what it holds, and never by a call site that happens to be storing.
/// `Drop` closes it on an unwind as well as on a return, which is why this is a
/// guard rather than a pair of calls.
///
/// Nesting is safe: each guard puts back what it found rather than closing the
/// bracket outright. [`allocations`] and [`allocated_bytes`] keep moving inside
/// one, because an allocation made on the process's behalf is still an
/// allocation this thread made, and a guard asserting that a member allocates
/// nothing has to fail on it.
#[derive(Debug)]
pub struct Detached(bool);

impl Detached {
    /// Opens the bracket, and answers the guard that closes it again.
    #[must_use]
    pub fn begin() -> Self {
        Self(with_counters(|c| c.detaching.replace(true)))
    }
}

impl Drop for Detached {
    fn drop(&mut self) {
        with_counters(|c| c.detaching.set(self.0));
    }
}

/// Runs every write to the footprint log inside a [`Detached`] bracket, from the first call on.
///
/// The log is the recording tool's store, and it lives as long as the process, so it is a store this
/// bracket exists for: what it keeps is counted against the process, never the request that
/// happened to read a path. A program then reaches its memory limit at the same step whether a log
/// is written or not. Every write the log makes is inside the bracket, which keeps it symmetric.
/// [`crate::Ctx`]'s constructor calls this, so it is installed before any program runs, and `nvs`
/// calls it first thing, so it covers the front end too.
///
/// A write also gives back what it added to [`allocations`] and [`allocated_bytes`], and in a debug
/// build it moves none of [`process_heap`]'s counts. Those count the work this thread and the
/// process did, and the log's lines are the recording's work. A counted run then prints the same
/// figures with a log as without one, as `rule:testing/bench-counters` needs. The bytes the log
/// keeps, its set of lines, stay out of [`process_live_bytes`] too, so a heap compared to its
/// baseline to the byte reads the same with a log. Lines kept by `nvs_footprint::capture` are
/// freed by its caller, so they stay counted.
///
/// **Cost:** one atomic load per call. Without a log, a write is never reached. With one, a
/// write adds one relaxed atomic add and sets one thread-local flag.
pub fn keep_footprint_outside() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        nvs_footprint::keep_outside(|write| {
            std::thread_local! {
                /// Whether this thread is inside a write already. The log opens inside its
                /// first write, so that opening is a write inside a write, and only the outer
                /// one keeps its bytes out.
                static WRITING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
            }
            let before = with_counters(|c| (c.requests.get(), c.total.get()));
            let outer = !WRITING.with(|on| on.replace(true));
            let kept_by_log = outer && !nvs_footprint::capturing();
            {
                let _process = Detached::begin();
                let start = detached_bytes();
                #[cfg(debug_assertions)]
                process::while_recording(write);
                #[cfg(not(debug_assertions))]
                write();
                if kept_by_log {
                    registry::keep_out(detached_bytes().wrapping_sub(start));
                }
            }
            if outer {
                WRITING.with(|on| on.set(false));
            }
            with_counters(|c| {
                c.requests.set(before.0);
                c.total.set(before.1);
            });
        });
    });
}

/// What a request tree holds, and has written, on cores other than the one its
/// root runs on — the module doc's *the part a thread cannot hold*.
///
/// One per request tree, in the allocation its safepoint word already occupies.
/// [`Ctx::memory_used`](crate::Ctx::memory_used) and
/// [`Ctx::output_used`](crate::Ctx::output_used) add these figures to the
/// thread-local share when the context asking runs on the tree's root core, and
/// add nothing when it does not: a context off that core reads its own thread's
/// balance, which already holds every context beneath it there.
///
/// `Relaxed` on both sides, exactly as the safepoint word is. The number is the
/// whole of what is published — nothing is ordered behind it — and a reading one
/// poll out of date is a reading of a tree that is still allocating anyway.
#[derive(Debug, Default)]
pub struct OffCore {
    /// A balance: charged as a member off the root's core grows, and given back
    /// whole when that member's context ends.
    ///
    /// Signed for [`live_bytes`]'s reason and one sharper — a child that
    /// releases what it was handed drives its own share below zero, and the
    /// reading that adds it floors rather than wrapping.
    memory: std::sync::atomic::AtomicIsize,
    /// Monotonic: bytes written to a response are never given back, so a
    /// member's share stays on the tree's count after that member has ended.
    output: std::sync::atomic::AtomicUsize,
}

impl OffCore {
    /// A tree with nothing placed off its root's core.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            memory: std::sync::atomic::AtomicIsize::new(0),
            output: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// How many bytes this tree holds on cores other than its root's.
    #[must_use]
    #[inline]
    pub fn memory(&self) -> isize {
        self.memory.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// How many bytes this tree has written from cores other than its root's.
    #[must_use]
    pub fn output(&self) -> usize {
        self.output.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Charges `delta` to the balance — negative where a member is giving its
    /// share back.
    pub fn charge_memory(&self, delta: isize) {
        self.memory
            .fetch_add(delta, std::sync::atomic::Ordering::Relaxed);
    }

    /// Charges `bytes` to the written count.
    ///
    /// Saturating, because a count that wrapped would answer "under the
    /// ceiling" for the one tree that most certainly is not.
    pub fn charge_output(&self, bytes: usize) {
        let _ = self.output.try_update(
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
            |written| Some(written.saturating_add(bytes)),
        );
    }
}

/// A ceiling and the word a crossing of it publishes into — what [`arm`] sets
/// and [`displace`] hands back.
///
/// The two travel together because arming one without the other is either a
/// threshold nothing can report or an address nothing will reach.
///
/// The collect threshold travels with them, as it stands. A task that parks
/// after a collect asked from the threshold, and before the collect ran, keeps
/// its threshold where that ask left it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Armed {
    ceiling: isize,
    /// [`Counters::collect_at`] in the same units as `ceiling`. Meaningless
    /// where `ceiling` is `0`.
    collect_at: isize,
    /// [`Counters::collect_step`].
    step: isize,
    word: *const std::sync::atomic::AtomicU64,
}

/// The collect threshold sits this many halvings of the limit below the
/// ceiling: an eighth of the limit. The module doc's *collecting before the
/// ceiling* says why an eighth.
const COLLECT_SHIFT: u32 = 3;

impl Armed {
    /// Nothing armed: no threshold, and no word to publish a crossing into —
    /// the state a thread running no request is left in. A request under no
    /// ceiling arms a threshold of `0` with its word, so the server's memory
    /// running out can still stop it (`gauge`'s module doc).
    pub(crate) const NONE: Self = Self {
        ceiling: 0,
        collect_at: 0,
        step: 0,
        word: std::ptr::null(),
    };

    /// The threshold `ceiling` published into `word`, for a request whose
    /// limit is `limit` bytes above its baseline. The collect threshold is
    /// armed an eighth of `limit` below `ceiling`.
    ///
    /// `word` must be the address of an `AtomicU64` that outlives the arming —
    /// [`arm`] owns what the caller owes for that.
    pub(crate) const fn new(
        ceiling: isize,
        limit: isize,
        word: *const std::sync::atomic::AtomicU64,
    ) -> Self {
        let step = if limit > 0 {
            limit >> (COLLECT_SHIFT + 1)
        } else {
            0
        };
        Self {
            ceiling,
            collect_at: ceiling.saturating_sub(step.saturating_mul(2)),
            step,
            word,
        }
    }
}

/// `units`, a threshold in the running stack's units, as the absolute balance
/// the counters compare against. A threshold that lands on the `0` sentinel is
/// moved one byte up, so a capped request never reads as uncapped.
fn absolute(units: isize) -> isize {
    match units.saturating_add(FOREIGN.with(Cell::get)) {
        0 => 1,
        raw => raw,
    }
}

/// Arms `next` for this thread.
///
/// **What the caller owes:** the word `next` names must still be there at every
/// allocation until something arms over it. Two arrangements discharge that
/// together. [`Ctx`](crate::Ctx) holds the pair it displaced in a field and arms
/// it again as it drops, which is [`rebase_peak`]'s arrangement applied to a
/// second number, and covers contexts that nest on one stack. [`ArmedStack`]
/// takes the pair off the thread whenever a task's stack stops running, which
/// covers contexts on different stacks: a context made while another task is
/// parked displaces nothing of that task's. So the address armed always belongs
/// to a context that is still running, on the stack the thread is running.
///
/// `next.ceiling` is in the running stack's own units, as [`live_bytes`] is,
/// and the ceiling is stored against the thread's live balance so the compare
/// in [`carry`] subtracts nothing. A threshold that lands on the `0` sentinel is
/// moved one byte up, so a capped request never reads as uncapped. The collect
/// threshold is held at or under the ceiling, so the compare against it alone
/// still notices every crossing of the ceiling.
pub(crate) fn arm(next: Armed) {
    let (ceiling, collect_at) = if next.ceiling == 0 {
        (0, 0)
    } else {
        let ceiling = absolute(next.ceiling);
        (ceiling, absolute(next.collect_at).min(ceiling))
    };
    with_counters(|c| {
        c.ceiling.set(ceiling);
        c.collect_at.set(collect_at);
        c.collect_step.set(next.step);
    });
    POLLED.with(|polled| polled.set(next.word));
}

/// Arms `next` and hands back the pair it displaced.
///
/// [`Ctx::new`](crate::Ctx)'s half of the nesting above: a context made inside
/// another takes the thread's arming with its own and carries the enclosing
/// pair until it drops.
pub(crate) fn displace(next: Armed) -> Armed {
    let (collect_at, step) = with_counters(|c| (c.collect_at.get(), c.collect_step.get()));
    let displaced = Armed {
        ceiling: armed_ceiling(),
        collect_at: collect_at.wrapping_sub(FOREIGN.with(Cell::get)),
        step,
        word: POLLED.with(Cell::get),
    };
    arm(next);
    displaced
}

/// The arming, the refusal and the reserve of the stack that is about to stop
/// running, carried off the thread until that stack runs again.
///
/// `crate::CurrentStack` is the model and its doc the argument. All four cells
/// describe one *task*, while the thread-local they live in is shared by every
/// coroutine the core runs. Without this, a task that makes a context while
/// another task is parked saves *that* task's arming and writes it back as its
/// context drops. Two requests interleaved on one core are then each measured
/// against the other's ceiling. If the parked task ended in between, the
/// restore leaves [`POLLED`] naming the safepoint word of a tree that is gone,
/// and the next allocation past the ceiling writes into freed memory.
/// `rule:security/isolate-shares-nothing` is the rule this holds.
///
/// `nvs_host`'s `yield_on` is the one caller, beside `CurrentStack`:
/// [`take`](ArmedStack::take) on the way out of a stack, and
/// [`restore`](ArmedStack::restore) on the way back in. A cancelled task whose
/// stack is unwound where it parked takes this back first, so what the unwind
/// frees leaves the balance of the tree it was charged to. Its contexts' own
/// drops then put back what they displaced on that stack, which is nothing.
///
/// It also carries the stack's share of the balance: the tree whose turn it
/// is ([`TURN`]), its [`FOREIGN`] offset and its high-water mark. The module
/// doc's *per request tree across switches* is what they are for. The live
/// balance itself stays the thread's, because the core's gauge publishes it.
/// The output count is no thread's, so nothing here saves it.
///
/// It carries [`BOUND`] too: the tree whose wall deadline bounds the parks of
/// a stack that runs no turn of its tree, a child placed on another core.
///
/// **Cost:** eight thread-local moves per park and eight per resume, one
/// relaxed store at a park and one relaxed load at a resume, against a switch
/// that already costs a stack change, and nothing on the allocation path.
/// **Memory:** twelve words per parked task, O(in-flight).
#[derive(Debug)]
#[must_use = "the task's arming is off the thread until this is restored"]
pub struct ArmedStack {
    armed: Armed,
    refused: Option<Refusal>,
    reporting: bool,
    /// The tree whose turn the stack was, its balance stored as it parked.
    turn: Option<std::sync::Arc<crate::TreeState>>,
    /// [`BOUND`] when the stack parked: the tree that bounds its parks when
    /// `turn` is `None`.
    bounded_by: Option<std::sync::Arc<crate::TreeState>>,
    /// [`FOREIGN`] when the stack parked, which is put back only on a stack
    /// with no tree.
    foreign: isize,
    /// The stack's mark in its own units, as [`peak_bytes`] reads it.
    peak: isize,
}

impl ArmedStack {
    /// Takes the cells off the thread and leaves it under nothing: no
    /// threshold, no word, no refusal, no reserve, no tree, no offset, and a
    /// mark at the balance as it stands.
    ///
    /// The tree whose turn ends here is given the balance it ends at, which
    /// is how a task's last turn reaches its tree as well: the scheduler takes
    /// the stack once more after the task returns.
    pub fn take() -> Self {
        let turn = TURN.with(Cell::take);
        if let Some(tree) = &turn {
            let balance = live_bytes();
            tree.balance
                .store(balance, std::sync::atomic::Ordering::Relaxed);
            settle_idle(tree, balance);
        }
        let live = thread_live_bytes();
        let taken = Self {
            armed: displace(Armed::NONE),
            refused: take_refusal(),
            reporting: REPORTING.with(|open| open.replace(false)),
            turn,
            bounded_by: BOUND.with(Cell::take),
            foreign: FOREIGN.with(|cell| cell.replace(0)),
            peak: 0,
        };
        let peak = with_counters(|c| c.peak.replace(live));
        Self {
            peak: peak.wrapping_sub(taken.foreign),
            ..taken
        }
    }

    /// Puts back what [`take`](ArmedStack::take) answered.
    ///
    /// The scheduler's side of a resume. A scheduler that runs on no tree's
    /// turn is charged for every task it resumes, as a caller is charged for
    /// what it calls, and its mark keeps the higher of its own and the balance
    /// the task left.
    pub fn restore(self) {
        self.resume();
        with_counters(|c| c.peak.set(c.peak.get().max(c.live.get())));
    }

    /// Puts back what [`take`](ArmedStack::take) answered, in the units of
    /// the tree whose turn this stack is.
    ///
    /// The task's side of a resume, in `nvs_host`'s `yield_on`: a request
    /// parked here reads, and is measured against its ceiling by, its own
    /// tree's allocations alone, however many other trees ran on the core
    /// meanwhile.
    pub fn resume(self) {
        let foreign = match &self.turn {
            Some(tree) => enter(tree),
            None => self.foreign,
        };
        TURN.with(|cell| cell.set(self.turn));
        BOUND.with(|cell| cell.set(self.bounded_by));
        FOREIGN.with(|cell| cell.set(foreign));
        arm(self.armed);
        restore_refusal(self.refused);
        REPORTING.with(|open| open.set(self.reporting));
        with_counters(|c| c.peak.set(self.peak.wrapping_add(foreign)));
    }

    /// The instant a park of this stack ends at: the open handler slice's
    /// end, or the wall deadline of the tree whose turn the stack is, or of
    /// the tree a child placed on another core belongs to. `None` for a stack
    /// of no tree or a tree with no `wall_time` (`rule:errors/on-limit`).
    /// `nvs_host`'s `yield_on` reads it for every `Waiting::Parked`. One load
    /// for a tree with no `wall_time`.
    #[must_use]
    pub fn bound(&self) -> Option<std::time::Instant> {
        self.bounding_tree().and_then(crate::TreeState::park_bound)
    }

    /// Stops the tree [`Self::bound`] read for a park that reached it, as the
    /// watchdog stops it at the wall deadline.
    pub fn stop_at_bound(&self) {
        if let Some(tree) = self.bounding_tree() {
            tree.stop_past_park_bound();
        }
    }

    fn bounding_tree(&self) -> Option<&crate::TreeState> {
        self.turn.as_deref().or(self.bounded_by.as_deref())
    }

    /// Whether the stack this came off had a safepoint word armed.
    ///
    /// For the assertion a caller cannot otherwise make: a thread between
    /// tasks names no word, and a restore that crossed a switch is what would
    /// make it name one that is gone.
    #[must_use]
    pub fn is_armed(&self) -> bool {
        !self.armed.word.is_null()
    }
}

/// [`ArmedStack::bound`] for the stack running now, read after a resume,
/// when the arming is back on the thread. The bound may have moved while the
/// stack was parked, since `Core\Config::set` moves `wall_time`.
#[must_use]
pub fn turn_bound() -> Option<std::time::Instant> {
    with_bounding_tree(|tree| tree.and_then(crate::TreeState::park_bound))
}

/// [`ArmedStack::stop_at_bound`] for the stack running now.
pub fn stop_turn_at_bound() {
    with_bounding_tree(|tree| {
        if let Some(tree) = tree {
            tree.stop_past_park_bound();
        }
    });
}

/// What the running stack's tree asks of a loop that has not parked for a
/// while, such as a stream whose reads never block
/// (`rule:http-server/time-is-bounded-inside-a-helper`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusyAsks {
    /// Go on: the tree is not stopped and no slice is over.
    Nothing,
    /// Give the core back: the slice clock raised `YIELD`, and this read lowered it.
    Yield,
    /// End the loop: the tree is stopped for `WALL_TIME` or `CPU_LIMIT`, or its
    /// park bound has passed, which this read stopped it at.
    Stop,
}

/// [`BusyAsks`] for the running stack, read at `now` from [`TURN`]'s tree,
/// else [`BOUND`]'s, and [`BusyAsks::Nothing`] on a stack of no tree. One
/// load for a tree with no `wall_time` and nothing raised.
#[must_use]
pub fn busy_asks(now: std::time::Instant) -> BusyAsks {
    with_bounding_tree(|tree| tree.map_or(BusyAsks::Nothing, |tree| tree.asks_of_a_busy_loop(now)))
}

/// Runs `f` on the tree whose wall deadline bounds the running stack's parks:
/// [`TURN`]'s, else [`BOUND`]'s.
fn with_bounding_tree<R>(f: impl FnOnce(Option<&crate::TreeState>) -> R) -> R {
    let turn = TURN.with(Cell::take);
    let bound = BOUND.with(Cell::take);
    let answer = f(turn.as_deref().or(bound.as_deref()));
    TURN.with(|cell| cell.set(turn));
    BOUND.with(|cell| cell.set(bound));
    answer
}

/// Names `tree` as the one whose wall deadline bounds the running stack's
/// parks, for a stack that runs no turn of it: a child placed on another
/// core ([`crate::Ctx::arm_on_this_stack`]). One clone per such child.
pub(crate) fn bound_by(tree: &std::sync::Arc<crate::TreeState>) {
    BOUND.with(|cell| cell.set(Some(std::sync::Arc::clone(tree))));
}

/// The [`FOREIGN`] offset that puts this thread in `tree`'s units: its
/// balance as the last turn left it is what [`live_bytes`] reads next.
fn enter(tree: &crate::TreeState) -> isize {
    thread_live_bytes().wrapping_sub(tree.balance.load(std::sync::atomic::Ordering::Relaxed))
}

/// Starts a turn of `tree` on a stack that runs no tree yet: a task's first
/// turn, in [`Ctx::arm_on_this_stack`](crate::Ctx::arm_on_this_stack). The
/// threshold armed next is read in the tree's units.
pub(crate) fn begin_turn(tree: &std::sync::Arc<crate::TreeState>) {
    FOREIGN.with(|cell| cell.set(enter(tree)));
    TURN.with(|cell| cell.set(Some(std::sync::Arc::clone(tree))));
}

/// Hands the running turn from `old` to `new` where the running stack is
/// `old`'s turn: [`Ctx::reroot`](crate::Ctx::reroot) on a connection that
/// serves one request after another. Both trees are given the balance as it
/// stands, so the stack's units do not move. A carrier the connection parsed
/// under the last request's tree and the next request frees is given back on
/// the tree it was charged to. Without this, the connection's turns charge a
/// tree no request reads, and each request's freed carrier stays on it.
pub(crate) fn reroot_turn(
    old: &std::sync::Arc<crate::TreeState>,
    new: &std::sync::Arc<crate::TreeState>,
) {
    TURN.with(|cell| {
        let running = cell.take();
        let next = match running {
            Some(tree) if std::sync::Arc::ptr_eq(&tree, old) => {
                let live = live_bytes();
                tree.balance
                    .store(live, std::sync::atomic::Ordering::Relaxed);
                new.balance
                    .store(live, std::sync::atomic::Ordering::Relaxed);
                Some(std::sync::Arc::clone(new))
            }
            other => other,
        };
        cell.set(next);
    });
}

/// Whether the running stack is `tree`'s turn, which means [`TURN`] has one
/// handle on `tree`. [`Ctx::between_requests`](crate::Ctx::between_requests)
/// counts that handle as the connection's own.
pub(crate) fn turn_holds(tree: &std::sync::Arc<crate::TreeState>) -> bool {
    TURN.with(|cell| {
        let turn = cell.take();
        let holds = turn
            .as_ref()
            .is_some_and(|turn| std::sync::Arc::ptr_eq(turn, tree));
        cell.set(turn);
        holds
    })
}

/// The tree whose turn the running stack is, by address, or null on a stack
/// that runs no tree's turn. [`Ctx::new`](crate::Ctx::new) notes it, so a
/// spawn can tell whether the context was made on the turn that hands it over.
pub(crate) fn running_turn() -> *const crate::TreeState {
    TURN.with(|cell| {
        let turn = cell.take();
        let at = turn
            .as_ref()
            .map_or(std::ptr::null(), std::sync::Arc::as_ptr);
        cell.set(turn);
        at
    })
}

/// Takes `bytes` off the running tree's balance and leaves the thread's live
/// balance where it is.
///
/// For bytes this turn allocated that another tree's last turn frees: a
/// context a spawn hands to a task of its own tree
/// ([`Ctx::hand_over_its_making`](crate::Ctx::hand_over_its_making)). Left on
/// this tree, they are a charge nobody frees, one per task spawned. The mark,
/// the ceiling and the collect threshold move with the balance, so in the
/// tree's units only the balance moves.
pub(crate) fn credit_turn(bytes: isize) {
    FOREIGN.with(|cell| cell.set(cell.get().wrapping_add(bytes)));
    with_counters(|c| {
        c.peak.set(c.peak.get().wrapping_add(bytes));
        let raw = c.ceiling.get();
        if raw != 0 {
            let moved = |at: isize| match at.saturating_add(bytes) {
                0 => 1,
                moved => moved,
            };
            let ceiling = moved(raw);
            c.ceiling.set(ceiling);
            c.collect_at.set(moved(c.collect_at.get()).min(ceiling));
        }
    });
}

/// Sets the running tree's balance back to `mark`, an earlier [`live_bytes`]
/// of this same stack, and leaves the thread's live balance where it is.
///
/// For a stretch of a turn that hands values to a task of another tree, or
/// takes some from one, and keeps nothing itself: what it allocated is freed
/// there, or what it freed was allocated there. Left as it stands, the tree
/// keeps a charge that nobody frees, or loses one that it still owes. A caller
/// that does keep some bytes adds them to `mark`. `nvs_host::ladder` calls it
/// around each `[log] handler` it starts.
///
/// **Cost:** one balance reading and [`credit_turn`]'s stores, per handler.
pub fn settle_turn(mark: isize) {
    credit_turn(live_bytes().wrapping_sub(mark));
}

/// Starts counting `tree` as a request's from the balance as it stands:
/// [`Ctx::reroot`](crate::Ctx::reroot), in front of each request a connection
/// serves. What the tree holds above this is what [`begin_idle`] later sets
/// aside.
///
/// `carried` is what the connection held between requests as this request
/// started ([`end_idle`]). The base is that much lower, so the connection's
/// buffers are set aside again once the request ends. Without it, a buffer
/// that grew before one request would count as a request's from then on.
pub(crate) fn count_from_here(tree: &crate::TreeState, carried: isize) {
    use std::sync::atomic::Ordering::Relaxed;
    tree.base.store(live_bytes().wrapping_sub(carried), Relaxed);
    tree.idling.store(COUNTED, Relaxed);
}

/// [`TreeState::idling`](crate::TreeState) of a tree whose base nothing has
/// set: a fresh tree, whose balance starts where the stack that made it stood.
const UNBASED: u8 = 0;
/// [`TreeState::idling`](crate::TreeState) of a tree that counts as a
/// request's and has a base.
const COUNTED: u8 = 1;
/// [`TreeState::idling`](crate::TreeState) of a connection's tree between
/// requests.
const IDLE: u8 = 2;

/// Marks `tree` as a connection's between requests, so what it holds above its
/// base leaves this core's published balance from its next park on
/// (`gauge`'s *a connection between requests is not a request*).
///
/// Answers whether the tree is idle now. It is not where the running stack is
/// not `tree`'s turn, because only a turn keeps the tree's balance current.
pub(crate) fn begin_idle(tree: &std::sync::Arc<crate::TreeState>) -> bool {
    if !turn_holds(tree) {
        return false;
    }
    let balance = live_bytes();
    // A connection waiting for its first request measures from here.
    if tree.idling.swap(IDLE, std::sync::atomic::Ordering::Relaxed) == UNBASED {
        tree.base
            .store(balance, std::sync::atomic::Ordering::Relaxed);
    }
    settle_idle(tree, balance);
    true
}

/// Counts `tree` as a request's again: the next request on its connection has
/// started, or the connection's context is ending. What it had set aside goes
/// back onto the published balance.
///
/// Answers what the tree held between requests as it ended, read now where the
/// running stack is the tree's turn, or `0` where it was not idle.
pub(crate) fn end_idle(tree: &std::sync::Arc<crate::TreeState>) -> isize {
    let Some(held_now) = idle_bytes(tree) else {
        return 0;
    };
    if tree
        .idling
        .compare_exchange(
            IDLE,
            COUNTED,
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
        )
        .is_ok()
    {
        let held = tree.idle_held.swap(0, std::sync::atomic::Ordering::Relaxed);
        gauge::move_idle(held.wrapping_neg());
        return held_now;
    }
    0
}

/// How much of `carried`, what a connection held between requests as its last
/// request started, `tree` still holds above its base: `carried` less what that
/// request freed below it, and never under zero. `0` where the running stack is
/// not `tree`'s turn, because only a turn keeps the balance current.
///
/// [`Ctx::between_requests`](crate::Ctx::between_requests) carries it into the
/// fresh tree a connection waits on while after-response work keeps the old
/// one. What the work allocated is above `carried` and is not carried, so it
/// stays counted.
pub(crate) fn still_held(tree: &std::sync::Arc<crate::TreeState>, carried: isize) -> isize {
    if !turn_holds(tree) {
        return 0;
    }
    let above = live_bytes().wrapping_sub(tree.base.load(std::sync::atomic::Ordering::Relaxed));
    carried.min(above).max(0)
}

/// What an idle `tree` holds between requests, or `None` where it is not idle.
///
/// Where the running stack is the tree's turn the figure is read from the
/// balance now, and elsewhere it is the one its last park set aside. A tree
/// with a child still running holds `0`, because that child is a request's
/// work. The server reads it to choose which connection to close when the
/// process is full (`gauge`'s *a connection between requests is not a
/// request*).
pub(crate) fn idle_bytes(tree: &std::sync::Arc<crate::TreeState>) -> Option<isize> {
    use std::sync::atomic::Ordering::Relaxed;
    if tree.idling.load(Relaxed) != IDLE {
        return None;
    }
    if tree.tasks.load(Relaxed) > 0 {
        return Some(0);
    }
    if turn_holds(tree) {
        return Some(live_bytes().wrapping_sub(tree.base.load(Relaxed)).max(0));
    }
    Some(tree.idle_held.load(Relaxed))
}

/// Sets aside what an idle `tree` holds at `balance`, in its own units, above
/// its base. Nothing while a child of the tree is still running, and never
/// less than zero: a tree that freed more than it allocated since its base
/// gave back bytes another turn charged, and sets none of its own aside.
fn settle_idle(tree: &crate::TreeState, balance: isize) {
    use std::sync::atomic::Ordering::Relaxed;
    if tree.idling.load(Relaxed) != IDLE {
        return;
    }
    let held = if tree.tasks.load(Relaxed) > 0 {
        0
    } else {
        balance.wrapping_sub(tree.base.load(Relaxed)).max(0)
    };
    let before = tree.idle_held.swap(held, Relaxed);
    gauge::move_idle(held.wrapping_sub(before));
}

/// Raises [`SafepointFlags::MEMORY_LIMIT`](crate::SafepointFlags) and
/// [`SafepointFlags::COLLECT`](crate::SafepointFlags) in the word the armed
/// request's tree polls.
///
/// **Both bits, because this is the only place that knows the ceiling was
/// crossed**: the poll the first bit brings the request to is where the second
/// is answered, so a cycle holding the bytes is reclaimed before the counter
/// decides whether the request stops. The collect threshold under the ceiling
/// ([`crossed`]) usually asked for a collect already, and this is the ask for
/// the growth that passed both at once. `crate::object::collect` owns what that walk costs and
/// `Ctx::collect_if_asked` is the door it goes through.
///
/// Out of line from [`add_to`], because it is reached only by an allocation that
/// has already crossed the ceiling. It allocates nothing and takes no lock,
/// which is what lets the global allocator be the caller.
fn publish() {
    raise(crate::SafepointFlags::MEMORY_LIMIT | crate::SafepointFlags::COLLECT);
}

/// What a growing allocation does once the balance has passed
/// [`Counters::collect_at`]: [`publish`] where it has also passed the
/// ceiling, and otherwise a request for a collect alone.
///
/// The collect threshold is moved up to the ceiling as it asks, so the
/// allocations between here and the poll compare against the ceiling alone and
/// ask nothing more. The collect moves it back down ([`rearm_collect`]). So a
/// request that sits above its threshold asks once, not once per allocation.
///
/// Out of line and cold for [`publish`]'s reason, and safe from the global
/// allocator for the same one.
#[cold]
#[inline(never)]
fn crossed(counters: &Counters, live: isize) {
    let ceiling = counters.ceiling.get();
    if live > ceiling {
        publish();
        return;
    }
    counters.collect_at.set(ceiling);
    raise(crate::SafepointFlags::COLLECT);
}

/// Moves the collect threshold to its place after a collect: half of the room
/// left under the ceiling above the balance the collect left, and at least
/// `step` above it. It is never under the eighth of the limit it was armed at,
/// nor over the ceiling.
///
/// `Ctx::collect_if_asked` calls it after every walk, whatever raised the ask.
/// The next collect the threshold asks for therefore comes only after the
/// balance has grown at least `step` bytes, a sixteenth of the limit, past
/// what this one left. A balance that stays within `step` of the ceiling arms
/// the threshold at the ceiling, which asks for a collect at a crossing alone.
///
/// **What it spends:** per request, the cycles a request makes between two
/// collects stay allocated until the second one. That is at most half of the
/// room left under its ceiling, and always inside the ceiling. The module
/// doc's *collecting before the ceiling* says why half.
pub(crate) fn rearm_collect() {
    with_counters(|c| {
        let ceiling = c.ceiling.get();
        if ceiling == 0 {
            return;
        }
        let step = c.collect_step.get();
        let floor = ceiling.saturating_sub(step.saturating_mul(2));
        let live = c.live.get();
        let half_room = ceiling.saturating_sub(live) / 2;
        let next = live
            .saturating_add(half_room.max(step))
            .max(floor)
            .min(ceiling);
        c.collect_at.set(if next == 0 { ceiling } else { next });
    });
}

/// Sets `flags` in the word the armed request's tree polls. Nothing where no
/// word is armed.
fn raise(flags: crate::SafepointFlags) {
    let word = POLLED.with(Cell::get);
    if word.is_null() {
        return;
    }
    #[expect(
        unsafe_code,
        reason = "the word is reached by address because the allocator has no \
                  `Ctx` to reach it through; the reference made here is shared \
                  and the store below is atomic, so this is the access the \
                  watchdog thread already makes through `SafepointView`"
    )]
    // SAFETY: `POLLED` is non-null only between an `arm` and the arming that
    // replaces it, and every armed address is the `Arc` allocation a live
    // `Ctx` holds — the word lives in that allocation rather than inside the
    // context, so a `&mut Ctx` on this thread grants no unique access to it
    // and this shared reference does not alias one. The context is live
    // because contexts made on one stack end in the reverse order, which
    // `Ctx::new` asks of its caller: each one's drop arms what it displaced.
    let word = unsafe { &*word };
    word.fetch_or(flags.bits(), std::sync::atomic::Ordering::Relaxed);
}

/// Records that an allocation was refused, and asks for the poll that reports
/// it.
///
/// Both halves are needed and neither is the other. The flag alone is what
/// brings compiled code to a poll at all, and the poll asks the counters —
/// which, after a refusal, say the request is comfortably inside its ceiling,
/// because the bytes it asked for were never handed over. So the verdict is
/// remembered here, where
/// [`Ctx::over_memory_limit`](crate::Ctx::over_memory_limit) reads it.
///
/// Private, so that a refusal cannot be recorded without the arithmetic in
/// [`affords`] that justifies it. Only the first refusal is kept: it is the
/// breach, and anything the request asks for after it is a consequence.
fn refuse(asked: isize, live: isize) {
    REFUSED.with(|refused| {
        if refused.get().is_none() {
            refused.set(Some(Refusal {
                asked,
                live,
                full: false,
            }));
        }
    });
    publish();
}

/// Why the running request was stopped by the allocator: an allocation
/// [`affords`] refused, or the server's memory running out while it grew. It
/// carries what was asked for and the thread's [`live_bytes`] balance at that
/// moment.
///
/// Kept because the poll that reports the breach comes after the refusal, and
/// by then the reading has moved — an operation refused half way, such as a
/// concatenation, has already given back the operand it was growing. The
/// `FATAL` names these numbers instead, which is what tells an operator
/// how close the program was to fitting.
///
/// The server's memory running out is kept here rather than in a cell of its
/// own because it travels exactly as a refusal does: a context takes the
/// thread's verdict as it starts, gives it back as it ends, and a limit handler
/// runs without it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    /// The bytes the refused allocation asked for, saturated at `isize::MAX`,
    /// and `0` where `full` is set.
    pub(crate) asked: isize,
    /// The running stack's absolute balance when it asked, as [`live_bytes`]
    /// reads it.
    pub(crate) live: isize,
    /// Whether what ran out was the server's memory and not the request's own
    /// ceiling: a publish took the sum of every core's balance past
    /// [`set_process_limit`]'s limit while this request was growing.
    pub(crate) full: bool,
}

/// Whether the running request has been refused an allocation.
///
/// Sticky: the request that is refused is over, and nothing it does afterwards
/// brings it back under a ceiling it never held the bytes against.
/// [`take_refusal`] is the only way back. Its callers are the context that
/// ends, the handler that is lent a slice to report with, and the reserve a
/// report is built in ([`Reporting`]).
///
/// Public for a `Core` member's walk: a refused write stores nothing, so a
/// walk that keeps going after one spends its time for no result. Reading
/// this once per row or per nested array, and returning, is what stops it.
#[inline]
#[must_use]
pub fn refused() -> bool {
    REFUSED.with(Cell::get).is_some()
}

/// Whether the running request was stopped because the server's memory is
/// full — the verdict [`Refusal::full`] names. Sticky as [`refused`] is.
#[inline]
pub(crate) fn server_full() -> bool {
    REFUSED.with(Cell::get).is_some_and(|refusal| refusal.full)
}

/// The first allocation the running request was refused, or `None` while it
/// has been refused nothing.
pub(crate) fn refusal() -> Option<Refusal> {
    REFUSED.with(Cell::get)
}

/// Hands the refusal back and clears it.
///
/// [`displace`]'s arrangement for the verdict that travels with the threshold:
/// [`Ctx::new`](crate::Ctx::new) takes what the thread was carrying so a
/// request starts under no refusal of anyone else's, and
/// [`Ctx::run_limit_handler`](crate::Ctx) takes it for the length of the call
/// so `rule:errors/on-limit`'s handler can allocate the report it exists to
/// write.
#[must_use]
pub(crate) fn take_refusal() -> Option<Refusal> {
    REFUSED.with(|cell| cell.replace(None))
}

/// Puts back what [`take_refusal`] handed out.
pub(crate) fn restore_refusal(refused: Option<Refusal>) {
    REFUSED.with(|cell| cell.set(refused));
}

/// How many bytes the running stack has allocated on this thread and not yet
/// freed.
///
/// The absolute balance, not a request's share — [`Ctx::memory_used`](crate::Ctx::memory_used)
/// is the per-request reading and the module doc says how the two relate.
/// What other tasks moved the thread's balance by while this stack was parked
/// is left out, so on a stack that never parked this is the thread's whole
/// balance.
#[must_use]
#[inline]
pub fn live_bytes() -> isize {
    thread_live_bytes().wrapping_sub(FOREIGN.with(Cell::get))
}

/// How many bytes this thread has allocated and not yet freed, whatever task
/// allocated them.
///
/// [`live_bytes`] with every parked task's share left in: the balance the
/// core's gauge publishes. A test reads it to count what many waiting requests
/// on one core hold together.
#[must_use]
pub fn thread_live_bytes() -> isize {
    with_counters(|c| c.live.get())
}

/// How many bytes this thread has allocated inside a [`Detached`] bracket and
/// not yet given back inside one.
///
/// The process's share of what the thread holds, which [`live_bytes`] and every
/// per-request reading derived from it exclude on purpose. It is a figure to
/// attribute bytes with rather than a ceiling to enforce: what bounds a store's
/// entries is the store's own limit, `[cache.memory] max_size` for
/// `Core\Cache::memory()`.
#[must_use]
pub fn detached_bytes() -> isize {
    with_counters(|c| c.detached.get())
}

/// The highest [`live_bytes`] has reached since the innermost live
/// [`Ctx`](crate::Ctx) rebased the mark.
///
/// The absolute mark, not a request's share —
/// [`Ctx::memory_peak`](crate::Ctx::memory_peak) is the per-request reading and
/// stands to this exactly as [`Ctx::memory_used`](crate::Ctx::memory_used)
/// stands to [`live_bytes`].
/// `rule:observability/a-memory-peak-is-recorded-not-asked-for` is why the
/// runtime keeps this at all rather than leaving a program to sample the
/// balance.
#[must_use]
pub fn peak_bytes() -> isize {
    with_counters(|c| c.peak.get()).wrapping_sub(FOREIGN.with(Cell::get))
}

/// Starts a fresh mark at the current balance, and hands back the one it
/// displaced.
///
/// [`Ctx::new`](crate::Ctx::new)'s half of the nesting the rule above states:
/// a context created inside another rebases the mark to its own baseline and
/// carries the enclosing value, so it measures its own allocation and no
/// caller's.
pub(crate) fn rebase_peak() -> isize {
    with_counters(|c| c.peak.replace(c.live.get())).wrapping_sub(FOREIGN.with(Cell::get))
}

/// Starts the mark again at the current balance, keeping the one
/// [`rebase_peak`] displaced where its caller holds it.
///
/// [`Ctx::rebase_memory`](crate::Ctx::rebase_memory)'s half: the context's
/// baseline moves, so the mark it measures from moves with it.
pub(crate) fn restart_peak() {
    with_counters(|c| c.peak.set(c.live.get()));
}

/// Restores `enclosing` as the mark, keeping whichever of the two is higher.
///
/// The other half, run as a context drops: publishing `max(enclosing, reached)`
/// is what stops an isolate that allocated little from erasing the peak of the
/// request that spawned it.
pub(crate) fn publish_peak(enclosing: isize) {
    let enclosing = enclosing.saturating_add(FOREIGN.with(Cell::get));
    with_counters(|c| c.peak.set(c.peak.get().max(enclosing)));
}
/// How many allocation requests this thread has made, never decreasing.
///
/// One per `alloc`, `alloc_zeroed` and `realloc`, and none per `dealloc` —
/// which is what a guard asserting "this member allocates nothing" counts. It
/// answers where [`live_bytes`] cannot: a call that allocates and frees again
/// before it returns balances to zero and still made the allocation.
#[must_use]
pub fn allocations() -> usize {
    with_counters(|c| c.requests.get())
}

#[cfg(debug_assertions)]
thread_local! {
    /// Monotonic: how many times this thread entered one of the six typed
    /// refcount entries — see [`refcount_calls`]. Its own thread local, so
    /// [`Counters`]' hot line is the same in every build.
    static REFCOUNT_CALLS: Cell<usize> = const { Cell::new(0) };
    /// Monotonic: how many of those entries were a retain — see
    /// [`retain_calls`].
    static RETAIN_CALLS: Cell<usize> = const { Cell::new(0) };
}

/// Counts one entry into a typed refcount helper: `nvs_str_retain`,
/// `nvs_str_release`, `nvs_object_retain`, `nvs_object_release`,
/// `nvs_array_retain` or `nvs_array_release`. Each calls this first, and
/// `retain` says which half it is.
///
/// It compiles to nothing without `debug_assertions`, so a release build pays
/// nothing for the guards that read it.
#[inline]
pub(crate) fn count_refcount_call(retain: bool) {
    #[cfg(debug_assertions)]
    {
        REFCOUNT_CALLS.with(|c| c.set(c.get().wrapping_add(1)));
        if retain {
            RETAIN_CALLS.with(|c| c.set(c.get().wrapping_add(1)));
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = retain;
}

/// How many times this thread has entered a typed refcount helper, never
/// decreasing. A null operand and an immortal header count too, because the
/// call was still made.
///
/// It exists only under `debug_assertions`. A guard that compiled code makes
/// no helper call for some value reads it around a run, as it reads
/// [`allocations`] (`rule:testing/bench-counters`).
#[cfg(debug_assertions)]
#[must_use]
pub fn refcount_calls() -> usize {
    REFCOUNT_CALLS.with(Cell::get)
}

/// How many times this thread has entered `nvs_str_retain`,
/// `nvs_object_retain` or `nvs_array_retain`, never decreasing. Compiled code
/// retains a string, an object or an array inline, so its run adds nothing
/// here. A Rust caller of the three entries still does.
///
/// It exists only under `debug_assertions`, as [`refcount_calls`] does.
#[cfg(debug_assertions)]
#[must_use]
pub fn retain_calls() -> usize {
    RETAIN_CALLS.with(Cell::get)
}

#[cfg(debug_assertions)]
thread_local! {
    /// Monotonic: how many times this thread walked a revocable object's
    /// memberships — see [`membership_walks`].
    static MEMBERSHIP_WALKS: Cell<usize> = const { Cell::new(0) };
}

/// Counts one walk of a revocable object's memberships: a `revoke()` or an
/// unlink. It compiles to nothing without `debug_assertions`.
#[inline]
pub(crate) fn count_membership_walk() {
    #[cfg(debug_assertions)]
    MEMBERSHIP_WALKS.with(|c| c.set(c.get().wrapping_add(1)));
}

/// How many times this thread has walked a revocable object's memberships,
/// never decreasing. The guard that the request's end walks none reads it
/// around a teardown. It exists only under `debug_assertions`.
#[cfg(debug_assertions)]
#[must_use]
pub fn membership_walks() -> usize {
    MEMBERSHIP_WALKS.with(Cell::get)
}

/// How many bytes this thread has ever allocated, never decreasing.
///
/// The other half of [`allocations`]: a run that allocated nothing has a zero
/// balance too, so a guard reading [`live_bytes`] alone cannot tell "released
/// everything" from "never ran".
#[must_use]
pub fn allocated_bytes() -> usize {
    with_counters(|c| c.total.get())
}

/// Takes `bytes` off [`allocated_bytes`]'s total: what a debug build allocates
/// for a check that a release build does not make. A counted run then prints
/// the same `bytes` on every build (`rule:testing/bench-counters`). The live
/// balance keeps them, because they are held, so a ceiling still sees them.
#[cfg(debug_assertions)]
pub(crate) fn uncount_debug_bytes(bytes: usize) {
    with_counters(|c| c.total.set(c.total.get().saturating_sub(bytes)));
}

/// Makes the process stop when the heap under the allocator cache reports
/// corruption, such as a double free. A build on the platform heap does
/// nothing here. `crate::alloc`'s `stop_on_heap_errors` says why.
///
/// A binary calls it once, first thing in `main`.
pub fn stop_on_heap_errors() {
    #[cfg(any(test, not(debug_assertions)))]
    crate::alloc::stop_on_heap_errors();
}

/// Gives the pages that freed memory left empty back to the system now,
/// without waiting for later allocations to do it. A build on the platform
/// heap does nothing here. `crate::alloc`'s `return_freed_memory` says when
/// to call it.
///
/// The calling thread's cache of freed blocks goes back to the heap first. A
/// cached block is free to Novis and in use to mimalloc, so it keeps its page.
/// The blocks a thread frees after a compile or at the long idle are spread
/// over the pages that work made: measured on Linux with `bun nv serve-mem
/// --copies 16`, 1757 pages of small blocks, about 100 MB, held 5.4 MB in use
/// above a 3.0 MB live heap at rest. Cost: the thread's next allocations of
/// each size refill the cache from the heap.
pub fn return_freed_memory() {
    #[cfg(any(test, not(debug_assertions)))]
    {
        crate::alloc::release_cache();
        crate::alloc::return_freed_memory();
    }
}

/// The bytes the heap holds from the system for the whole process, or `None`
/// on the platform heap. `crate::alloc`'s `heap_committed` says what it
/// counts on each system.
#[must_use]
pub fn heap_committed() -> Option<usize> {
    #[cfg(any(test, not(debug_assertions)))]
    return crate::alloc::heap_committed();
    #[cfg(not(any(test, not(debug_assertions))))]
    None
}

/// Gives back the freed memory whose wait is over, whichever thread freed it.
/// A build on the platform heap does nothing here. `crate::alloc`'s
/// `return_due_memory` says who calls it.
pub fn return_due_memory() {
    #[cfg(any(test, not(debug_assertions)))]
    crate::alloc::return_due_memory();
}

/// Hands every block this thread's allocator cache keeps back to the heap,
/// then gives the pages this thread's frees left empty back to the system,
/// as [`return_freed_memory`] does. A build that has no cache only publishes
/// the thread's balance, as [`publish_held`] does.
///
/// A thread that is about to end calls it once, after it dropped what it
/// held. The blocks of a thread that ended are otherwise kept until the
/// process ends, up to about 1 MB per thread, because no other thread can
/// take them. Its empty pages are kept too: mimalloc returns a page only when
/// the thread that freed it allocates again, and an ended thread never does.
/// Measured on Windows, a language server's cold index of 486 files held
/// 1027 MB private after its workers ended, and the platform heap 272 MB. It
/// costs one pass over the ending thread's heap, once per thread.
pub fn release_pooled_blocks() {
    // The thread's empty array goes first, so its header reaches the heap and
    // not the cache emptied below.
    crate::array::release_empty_array();
    // A thread that ends folds what it still holds into `held_outside_cores`,
    // so the sum keeps the bytes it allocated and another thread frees later.
    publish_held();
    #[cfg(any(test, not(debug_assertions)))]
    {
        crate::alloc::release_cache();
        crate::alloc::return_freed_memory();
    }
}

/// Hands this thread's cached blocks back, keeps its cache shut from then
/// on, and gives back the freed memory whose wait is over, as
/// [`return_due_memory`] does. A build on the platform heap does nothing.
///
/// For a thread a library starts and Novis cannot ask to collect, such as a
/// file watcher's: its callback calls this after each call. Such a thread is
/// never told the process went quiet, so a cached block would keep its page
/// for the process. Measured on Windows with `bun nv serve-mem --copies 16`,
/// the watcher's cache grew by about 25 blocks per burst of edits, and the
/// resting private memory by about 1.5 MB. Cost: that thread's frees skip
/// the cache, and one pass over its small heap per call.
pub fn shut_pooled_blocks() {
    #[cfg(any(test, not(debug_assertions)))]
    {
        crate::alloc::shut_cache();
        crate::alloc::return_due_memory();
    }
}

/// How far a test moved the idle clock forward, in milliseconds.
static IDLE_SKIPPED_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The clock a process measures its idle times on: the system's monotonic
/// clock, plus every skip [`skip_idle_time`] made.
///
/// `rule:programs/memory-comes-back-to-its-baseline`'s short and long idle are
/// deadlines on this clock, so a test reaches either one without waiting.
/// It costs one relaxed load beside the system clock's read.
#[must_use]
pub fn idle_clock() -> std::time::Instant {
    let skipped = IDLE_SKIPPED_MS.load(std::sync::atomic::Ordering::Relaxed);
    let now = std::time::Instant::now();
    // [`IDLE_SKIP_CEILING_MS`] keeps the add in range on every platform, so the fallback is
    // never taken.
    now.checked_add(std::time::Duration::from_millis(skipped))
        .unwrap_or(now)
}

/// The most [`skip_idle_time`] moves [`idle_clock`] in total: about 100 years. A deadline on the
/// moved clock, such as the long idle after it, still fits in an [`std::time::Instant`], so no
/// skip makes an add panic.
const IDLE_SKIP_CEILING_MS: u64 = 100 * 365 * 24 * 60 * 60 * 1000;

/// How far [`skip_idle_time`] moved [`idle_clock`] so far, in milliseconds.
///
/// A process that waits on an idle deadline in several threads compares it, to know that a
/// thread read the clock after a skip: read before [`idle_clock`], the clock is at least as far.
#[must_use]
pub fn idle_time_skipped() -> u64 {
    IDLE_SKIPPED_MS.load(std::sync::atomic::Ordering::Acquire)
}

/// Moves [`idle_clock`] forward by `by` for the whole process: a test hook,
/// so a test reaches an idle deadline without waiting for it.
///
/// A process that waits on an idle deadline reads the clock again when it
/// next wakes. Nothing in a served program calls it.
pub fn skip_idle_time(by: std::time::Duration) {
    let ms = u64::try_from(by.as_millis()).unwrap_or(u64::MAX);
    // Saturates at the ceiling: a skip of any size is a clock that moved as far as it can.
    let _ = IDLE_SKIPPED_MS.try_update(
        std::sync::atomic::Ordering::Relaxed,
        std::sync::atomic::Ordering::Relaxed,
        |skipped| Some(skipped.saturating_add(ms).min(IDLE_SKIP_CEILING_MS)),
    );
}

/// Runs `body`, then hands this thread's cached blocks back as
/// [`release_pooled_blocks`] does, also when `body` panics, and keeps the
/// thread's cache shut from then on.
///
/// The body of a thread that ends once its work is done runs through it, so the
/// blocks its work freed do not stay allocated until the process ends. Every
/// block the thread frees after it, such as what `body` returns and the
/// thread's own end, goes straight to the heap (`crate::alloc`'s `shut_cache`).
/// So only a thread's body calls it: the thread allocates through the heap
/// alone afterwards.
pub fn run_then_release_pooled_blocks<R>(body: impl FnOnce() -> R) -> R {
    /// Releases the blocks when it is dropped, which a panic does too.
    struct Release;
    impl Drop for Release {
        fn drop(&mut self) {
            release_pooled_blocks();
            #[cfg(any(test, not(debug_assertions)))]
            crate::alloc::shut_cache();
        }
    }
    let _release = Release;
    body()
}

/// How many freed blocks this thread's allocator cache holds for a request of
/// `layout`, or `0` in a build that has no cache and for a layout it does not
/// serve.
///
/// The count falls by one for each allocation the cache serves and rises by
/// one for each block freed back into it, so a guard reads it to show that the
/// registered allocator served a request from the cache and not from the
/// platform heap. A debug build has no cache, for the reason `crate::alloc`
/// gives, and a `sanitizer` build keeps one that no allocation reaches, so its
/// count never moves.
#[must_use]
pub fn pooled_blocks(layout: std::alloc::Layout) -> u32 {
    #[cfg(any(test, not(debug_assertions)))]
    let blocks = crate::alloc::cached_blocks(layout);
    #[cfg(not(any(test, not(debug_assertions))))]
    let blocks = {
        let _ = layout;
        0
    };
    blocks
}

/// The [`live_bytes`] balance the running request may not pass, or `0` for one
/// under no ceiling.
///
/// The absolute threshold [`add_to`] compares a growing allocation against, which
/// is [`Ctx::memory_limit`](crate::Ctx::memory_limit) plus the balance the
/// request started from. The `0` is not a small ceiling but the sentinel the
/// allocator short-circuits on, and reading it is how a case asks whether a
/// request armed anything at all.
///
/// Read in the running stack's units, as [`live_bytes`] is, so a task that
/// parks reads the same threshold when it resumes.
#[must_use]
pub fn armed_ceiling() -> isize {
    match with_counters(|c| c.ceiling.get()) {
        0 => 0,
        raw => raw.wrapping_sub(FOREIGN.with(Cell::get)),
    }
}

/// Whether this build has the `sanitizer` feature, for a test of another crate that is many times
/// slower under a sanitizer. Only a test reads it.
#[doc(hidden)]
pub const SANITIZER: bool = cfg!(feature = "sanitizer");

/// What the calling thread has of the request that runs on it.
///
/// Each pointer is an address, and `0` is a null pointer. A thread with no
/// request running equals [`ThreadState::default`].
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadState {
    /// The context whose compiled frames are running.
    pub current: usize,
    /// The live list of that context.
    pub current_live: usize,
    /// The safepoint word a crossing of the ceiling is written into.
    pub polled: usize,
    /// The armed ceiling, as [`armed_ceiling`] reads it.
    pub ceiling: isize,
    /// The balance past which an allocation asks for a collect, in the
    /// thread's own units.
    pub collect_at: isize,
    /// Whether an allocation was refused.
    pub refused: bool,
    /// The balance the first refused allocation would have reached, in the
    /// running stack's units, or `0` where nothing was refused.
    pub refused_at: isize,
    /// Whether the limit report's reserve is open.
    pub reporting: bool,
    /// Whether allocations count as the process's own.
    pub detaching: bool,
    /// The request tree whose turn the thread runs.
    pub turn: usize,
    /// The request tree that bounds the parks of a child placed on this core.
    pub bound: usize,
    /// The offset between the thread's balance and the running tree's.
    pub foreign: isize,
}

/// Reads [`ThreadState`] for the calling thread and changes nothing.
///
/// Only a test calls it. It reads cells that are there already, so it costs
/// nothing where nobody calls it.
#[doc(hidden)]
#[must_use]
pub fn thread_state() -> ThreadState {
    let (collect_at, detaching) = with_counters(|c| (c.collect_at.get(), c.detaching.get()));
    ThreadState {
        current: crate::ctx::current_address(),
        current_live: crate::ctx::current_live_list().addr(),
        polled: POLLED.with(Cell::get).addr(),
        ceiling: armed_ceiling(),
        collect_at,
        refused: refused(),
        refused_at: refusal().map_or(0, |refusal| refusal.live.saturating_add(refusal.asked)),
        reporting: REPORTING.with(Cell::get),
        detaching,
        turn: running_turn().addr(),
        bound: BOUND.with(|cell| {
            let bound = cell.take();
            let at = bound
                .as_ref()
                .map_or(0, |tree| std::sync::Arc::as_ptr(tree).addr());
            cell.set(bound);
            at
        }),
        foreign: FOREIGN.with(Cell::get),
    }
}

/// Whether the running request can still afford `bytes` — and the refusal
/// itself where it cannot.
///
/// **A `false` answer has already recorded the breach.** What the caller owes
/// is to allocate nothing and hand back a value that cost nothing: the request
/// is over, its next poll will say so, and between here and there it may build
/// wrong values and compare them but can write no output and reach no `Core`
/// member, because every one of those passes [`crate::run_helper`]'s question
/// first.
///
/// **A wrong value still has the right type.** Compiled code reads a value, an
/// array's element and a property by the declared type, with no check of the
/// tag, and it does so before the next poll. So an empty string for a longer one
/// is allowed, and an `array<int>` for an `array<string>` is not. A helper that
/// has no value of the right type returns a [`Fault::Fatal`](crate::Fault::Fatal).
///
/// Asked *in front of* the allocation, which is the only position from which
/// one operation is bounded rather than a loop of them — [`add_to`] compares after
/// the backing allocator has already handed the block over. It lives here rather than at
/// the call site for [`crate::affordable`]'s reason: a guard written per call
/// site is a guard the next call site forgets.
///
/// An uncapped request answers on the sentinel without reading the balance at
/// all, and so do a thread inside [`Reporting`]'s reserve and one inside a
/// [`Detached`] bracket, whose bytes are not the request's to be refused.
#[must_use]
pub fn affords(bytes: usize) -> bool {
    let Some((ceiling, live)) = with_counters(|c| {
        let ceiling = c.ceiling.get();
        if ceiling == 0 || c.detaching.get() {
            return None;
        }
        Some((ceiling, c.live.get()))
    }) else {
        return true;
    };
    if REPORTING.with(Cell::get) {
        return true;
    }
    // Saturating in the direction that refuses: an ask too large to count in
    // the balance's own type is one no request can afford, so it must not wrap
    // into a number that fits.
    let ask = isize::try_from(bytes).unwrap_or(isize::MAX);
    if live.saturating_add(ask) <= ceiling {
        return true;
    }
    refuse(ask, live.wrapping_sub(FOREIGN.with(Cell::get)));
    false
}

/// [`affords`] for the store of an array, which grows piece by piece: `false`
/// too for a request that was already refused an allocation, where `bytes` is
/// not zero.
///
/// An array asks for the difference between its new store and its old one. So
/// an array that was refused its whole room at once could still afford each
/// small growth, and it would copy its entries until the old store beside the
/// new one passed the ceiling.
///
/// [`Reporting`]'s reserve, a [`Detached`] bracket and an uncapped request are
/// exempt, as they are from [`affords`]. The cost is one thread-local read for
/// each growth, and nothing for a write into room that is there.
#[must_use]
pub(crate) fn affords_store(bytes: usize) -> bool {
    if !affords(bytes) {
        return false;
    }
    bytes == 0
        || !refused()
        || REPORTING.with(Cell::get)
        || with_counters(|c| c.ceiling.get() == 0 || c.detaching.get())
}

/// Whether the running request can afford the block a vector of `len` items
/// moves into when `more` items of `size` bytes are added to it, and [`affords`]'
/// refusal where it cannot. `true` with no question where they fit `capacity`.
///
/// The ask is for the whole new block, twice the old one at least, because both
/// are there while the items move. A `String` is a vector of items of one byte.
#[must_use]
pub fn affords_growth(len: usize, capacity: usize, more: usize, size: usize) -> bool {
    let needed = len.saturating_add(more);
    needed <= capacity || affords(needed.max(capacity.saturating_mul(2)).saturating_mul(size))
}

/// Adds `entry` to `list`, a list that grows by one entry per call of a member,
/// or gives it back where the running request cannot afford the new block.
///
/// The old block and the new one are there at once, so a loop of such calls
/// would otherwise pass the ceiling by the whole new block inside one call. A
/// refusal records the breach, and the request ends at its next poll. Cost: one
/// comparison per entry, and [`affords`] per growth.
///
/// # Errors
///
/// `entry` itself, which the caller frees.
pub(crate) fn push_asked<T>(list: &mut Vec<T>, entry: T) -> Result<(), T> {
    if !affords_growth(list.len(), list.capacity(), 1, size_of::<T>()) {
        return Err(entry);
    }
    list.push(entry);
    Ok(())
}

/// The bytes a `HashMap` or `HashSet` of the standard library allocates to have
/// room for `room` entries of `entry` bytes, a map's key and value together.
/// It is never less than the real block. The table has a power of two of
/// buckets, at most seven eighths full, one control byte per bucket and one
/// group of control bytes more.
#[must_use]
pub fn table_bytes(room: usize, entry: usize) -> usize {
    const GROUP: usize = 16;
    room.max(4)
        .saturating_mul(8)
        .div_ceil(7)
        .next_power_of_two()
        .saturating_mul(entry.saturating_add(1))
        .saturating_add(GROUP)
}

/// The bytes the next insert into such a table of `len` entries allocates for
/// the table itself: `0` while `capacity` has room, and otherwise the whole
/// new table, because it is built beside the old one.
#[must_use]
pub fn table_growth(len: usize, capacity: usize, entry: usize) -> usize {
    if len < capacity {
        return 0;
    }
    table_bytes(capacity.saturating_add(1), entry)
}

/// What the running request may still allocate before it crosses its ceiling,
/// or `None` where nothing holds it to one.
///
/// For work this thread hands to another thread while it waits. A job on
/// `nvs_host::blocking`'s pool allocates on a thread armed with no ceiling, and
/// what it builds is carried onto this balance only when it returns. So the job
/// is handed this figure before it starts and stops once it holds more, and the
/// caller then asks [`affords`] for what the job reached, which records the
/// refusal. `None` in the cases [`affords`] answers without reading the
/// balance: an uncapped request, and a thread inside [`Reporting`] or
/// [`Detached`].
#[must_use]
pub fn headroom() -> Option<usize> {
    let (ceiling, detaching, live) =
        with_counters(|c| (c.ceiling.get(), c.detaching.get(), c.live.get()));
    if ceiling == 0 || REPORTING.with(Cell::get) || detaching {
        return None;
    }
    Some(usize::try_from(ceiling.saturating_sub(live)).unwrap_or(0))
}

/// Whether the running request now holds more than its ceiling.
///
/// For a loop that builds one value out of many allocations and reaches no
/// poll on the way, such as a buffered database read appending its rows.
/// [`add_to`] has already raised the poll flag at the crossing, and this is how
/// the loop learns of it before its next row. The `FATAL` is
/// [`Ctx::memory_breach`](crate::Ctx::memory_breach)'s to write.
#[must_use]
pub fn over_ceiling() -> bool {
    let (ceiling, detaching, live) =
        with_counters(|c| (c.ceiling.get(), c.detaching.get(), c.live.get()));
    ceiling != 0 && !REPORTING.with(Cell::get) && !detaching && live > ceiling
}

/// The bytes [`ByteWriter::read_from`] takes from its reader in one read.
pub const READ_STEP: usize = 16 * 1024;

/// Why a [`ByteWriter`] stopped writing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stopped {
    /// The request's memory ceiling refused the buffer's growth. The breach is
    /// recorded, and the request's next poll stops it.
    Refused,
    /// The bytes grew past the writer's own limit, which its caller set.
    Over,
}

/// A byte buffer that asks the running request's budget in front of every
/// growth, for every `Core` member that writes a payload of bytes.
///
/// **Asked before the allocation, not charged after it**, for [`affords`]'s
/// reason: the live balance sees a `Vec`'s block only once it is handed over,
/// so a payload of ten gigabytes was written whole before the copy into a
/// `bytes` value was refused. The ask is the whole new block, because a
/// reallocation holds the old one and the new one at once. One writer here and
/// not a check per member, because a guard written per call site is a guard
/// the next call site forgets
/// (`rule:errors/an-allocation-past-the-ceiling-is-refused-in-front-of-itself`).
///
/// **A write that fits the buffer allocates nothing, so it asks nothing.**
/// [`Self::put`] is inlined into its caller and tests three things: that the
/// writer has not stopped, that the bytes fit the room left, and that they fit
/// the caller's limit. Only a write that needs a bigger block leaves that path,
/// for [`Self::grow_and_put`], which asks the budget first. An encoder writes
/// a document as many small writes, a key or a comma at a time, and almost
/// every one of them fits.
///
/// After a refusal or a write past the limit, nothing more is written and
/// nothing more is allocated, and [`Self::finish`] says which one stopped it.
/// What it spends: nothing beyond its payload's buffer, which starts empty and
/// grows by doubling, so it holds at most twice its payload.
#[derive(Debug)]
pub struct ByteWriter {
    /// The bytes written so far.
    out: Vec<u8>,
    /// The longest payload the caller keeps, and `usize::MAX` for any.
    limit: usize,
    /// What stopped the writes, once something has.
    stopped: Option<Stopped>,
}

impl Default for ByteWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl ByteWriter {
    /// An empty writer that only the request's memory ceiling stops.
    #[must_use]
    pub const fn new() -> Self {
        Self::within(usize::MAX)
    }

    /// An empty writer that also stops once its payload would pass `limit`
    /// bytes. A write past the limit is checked first and allocates nothing,
    /// so a caller that would throw a long payload away never pays for it.
    #[must_use]
    pub const fn within(limit: usize) -> Self {
        Self {
            out: Vec::new(),
            limit,
            stopped: None,
        }
    }

    /// Appends `bytes`, or nothing once the writer has stopped.
    ///
    /// A write that fits the room left in the buffer and the caller's limit is
    /// copied here and asks nothing. Every other write is
    /// [`Self::grow_and_put`]'s.
    #[inline]
    pub fn put(&mut self, bytes: &[u8]) {
        let room = self.out.capacity() - self.out.len();
        if self.stopped.is_none()
            && bytes.len() <= room
            && self.out.len() + bytes.len() <= self.limit
        {
            self.out.extend_from_slice(bytes);
            return;
        }
        self.grow_and_put(bytes);
    }

    /// [`Self::put`] for a write that does not fit the buffer: it checks the
    /// limit, asks the budget for the grown block, and only then grows it.
    /// Out of line, so the fast path stays small in every caller.
    #[cold]
    #[inline(never)]
    fn grow_and_put(&mut self, bytes: &[u8]) {
        if self.stopped.is_some() {
            return;
        }
        let needed = self.out.len().saturating_add(bytes.len());
        if needed > self.limit {
            self.stopped = Some(Stopped::Over);
            return;
        }
        if needed > self.out.capacity() {
            let grown = needed.max(self.out.capacity().saturating_mul(2).min(self.limit));
            if !affords(grown) {
                self.stopped = Some(Stopped::Refused);
                return;
            }
            self.out.reserve_exact(grown - self.out.len());
        }
        self.out.extend_from_slice(bytes);
    }

    /// Appends one byte, as [`Self::put`] does.
    pub fn put_byte(&mut self, byte: u8) {
        self.put(&[byte]);
    }

    /// Appends everything `reader` gives until its end, or until the writer
    /// stops. A file, a pipe and standard input are read this way, so a source
    /// larger than the request can hold stops at the growth that does not fit.
    ///
    /// What it spends: one [`READ_STEP`] buffer on the stack, and one copy of
    /// each step into the payload.
    ///
    /// # Errors
    ///
    /// Whatever `reader` said, other than an interrupted read, which is asked
    /// again.
    pub fn read_from(&mut self, reader: &mut impl std::io::Read) -> std::io::Result<()> {
        let mut step = [0_u8; READ_STEP];
        while self.stopped.is_none() {
            match reader.read(&mut step) {
                Ok(0) => break,
                Ok(read) => self.put(&step[..read]),
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    /// How many bytes are written.
    #[must_use]
    pub fn len(&self) -> usize {
        self.out.len()
    }

    /// Whether nothing is written.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.out.is_empty()
    }

    /// What stopped the writes, or `None` while every write has landed. A
    /// caller whose work has no other end checks this and stops its work too.
    #[must_use]
    pub const fn stopped(&self) -> Option<Stopped> {
        self.stopped
    }

    /// The bytes written, or what stopped the writes. A writer that stopped
    /// frees its partial payload here.
    ///
    /// # Errors
    ///
    /// [`Stopped`], where a write was refused or passed the limit.
    pub fn finish(self) -> Result<Vec<u8>, Stopped> {
        match self.stopped {
            None => Ok(self.out),
            Some(stopped) => Err(stopped),
        }
    }
}

/// [`ByteWriter::put`] for a writer that takes `io::Write`, such as
/// `serde_json`'s formatter. A write never fails: after a stop the bytes are
/// discarded, and the caller reads [`ByteWriter::stopped`] to end its work.
impl std::io::Write for ByteWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.put(bytes);
        Ok(bytes.len())
    }

    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.put(bytes);
        Ok(())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The size of every [`ChunkWriter`] chunk but the first.
pub const CHUNK: usize = 64 * 1024;

/// A payload written as a list of chunks, for an encoder whose output can be
/// large: a JSON document.
///
/// [`ByteWriter`] grows one buffer by doubling, so at each growth the old block
/// and the new one are held at once, and a payload peaks at three times its
/// size. This writer never moves what it wrote. The first chunk grows by
/// doubling up to [`CHUNK`], so a small payload costs what it costs in a
/// `ByteWriter`. Past that, each chunk is a new block of [`CHUNK`] bytes. **What
/// it spends:** the payload, plus at most one chunk of room, plus one pointer
/// list of 24 bytes per chunk.
///
/// Every allocation asks the request's budget first, as [`ByteWriter`]'s do
/// (`rule:errors/an-allocation-past-the-ceiling-is-refused-in-front-of-itself`).
/// After a refusal nothing more is written, and [`Self::stopped`] says so.
#[derive(Debug, Default)]
pub struct ChunkWriter {
    /// The chunks that are full, in order.
    full: Vec<Vec<u8>>,
    /// The chunk being written.
    open: Vec<u8>,
    /// How many bytes are written, in every chunk.
    len: usize,
    /// Set once the budget refused an allocation.
    stopped: Option<Stopped>,
}

impl ChunkWriter {
    /// An empty writer, which has allocated nothing.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            full: Vec::new(),
            open: Vec::new(),
            len: 0,
            stopped: None,
        }
    }

    /// Appends `bytes`, or nothing once the writer has stopped. A write that
    /// fits the open chunk is copied and asks nothing.
    #[inline]
    pub fn put(&mut self, bytes: &[u8]) {
        if self.stopped.is_none() && bytes.len() <= self.open.capacity() - self.open.len() {
            self.open.extend_from_slice(bytes);
            self.len += bytes.len();
            return;
        }
        self.grow_and_put(bytes);
    }

    /// [`Self::put`] for a write that does not fit the open chunk. It fills the
    /// chunk, then grows the first chunk or opens the next one, asking the
    /// budget before each allocation.
    #[cold]
    #[inline(never)]
    fn grow_and_put(&mut self, mut bytes: &[u8]) {
        while self.stopped.is_none() && !bytes.is_empty() {
            let room = self.open.capacity() - self.open.len();
            if room > 0 {
                let (now, later) = bytes.split_at(room.min(bytes.len()));
                self.open.extend_from_slice(now);
                self.len += now.len();
                bytes = later;
                continue;
            }
            if self.full.is_empty() && self.open.capacity() < CHUNK {
                // The first chunk doubles until it is a whole chunk, so a
                // small payload never asks for 64 KiB.
                let grown = (self.open.capacity() * 2)
                    .max(self.open.len() + bytes.len())
                    .clamp(64, CHUNK);
                if !affords(grown) {
                    self.stopped = Some(Stopped::Refused);
                    return;
                }
                self.open.reserve_exact(grown - self.open.len());
                continue;
            }
            // The list has room for this chunk and for the one being opened, so
            // [`Self::finish`] moves no list. The old list is there beside the
            // new one, so the ask is for the whole new list.
            let list = if self.full.len() + 2 > self.full.capacity() {
                (self.full.capacity() * 2).max(4)
            } else {
                0
            };
            if !affords(CHUNK + list * size_of::<Vec<u8>>()) {
                self.stopped = Some(Stopped::Refused);
                return;
            }
            self.full
                .reserve_exact(list.saturating_sub(self.full.len()));
            let next = Vec::with_capacity(CHUNK);
            self.full.push(std::mem::replace(&mut self.open, next));
        }
    }

    /// How many bytes are written.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether nothing is written.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// What stopped the writes, or `None` while every write has landed.
    #[must_use]
    pub const fn stopped(&self) -> Option<Stopped> {
        self.stopped
    }

    /// The chunks in order, none of them empty, or what stopped the writes. A
    /// writer that stopped frees what it wrote here.
    ///
    /// # Errors
    ///
    /// [`Stopped`], where the budget refused an allocation.
    pub fn finish(self) -> Result<Vec<Vec<u8>>, Stopped> {
        if let Some(stopped) = self.stopped {
            return Err(stopped);
        }
        let mut chunks = self.full;
        if !self.open.is_empty() {
            chunks.push(self.open);
        }
        Ok(chunks)
    }

    /// The payload as one buffer. A payload of one chunk is that chunk and is
    /// not copied. A longer one is copied once into a buffer of its exact
    /// length, and each chunk is freed once it is copied, so the peak is twice
    /// the payload. A refused buffer gives an empty one, and the breach is
    /// already recorded.
    ///
    /// # Errors
    ///
    /// [`Stopped`], where the budget refused an allocation.
    pub fn joined(self) -> Result<Vec<u8>, Stopped> {
        let len = self.len;
        let mut chunks = self.finish()?;
        if chunks.len() <= 1 {
            return Ok(chunks.pop().unwrap_or_default());
        }
        if !affords(len) {
            return Err(Stopped::Refused);
        }
        let mut out = Vec::with_capacity(len);
        for chunk in chunks {
            out.extend_from_slice(&chunk);
        }
        Ok(out)
    }
}

/// [`ChunkWriter::put`] for a writer that takes `io::Write`, as
/// [`ByteWriter`]'s is.
impl std::io::Write for ChunkWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.put(bytes);
        Ok(bytes.len())
    }

    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.put(bytes);
        Ok(())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The counters that say an allocation was made, whoever ends up holding the
/// bytes.
///
/// Out of line from [`add_to`] because both of its balances move them: which
/// balance a delta lands on is a question of attribution, and whether the
/// thread allocated is not.
#[inline]
fn record(counters: &Counters, bytes: isize) {
    counters
        .requests
        .set(counters.requests.get().wrapping_add(1));
    let grew = usize::try_from(bytes).unwrap_or(0);
    counters.total.set(counters.total.get().wrapping_add(grew));
    #[cfg(debug_assertions)]
    watched(counters, grew);
}

#[cfg(debug_assertions)]
thread_local! {
    /// The hook [`watch_allocations`] installed on this thread, if any.
    static WATCH: Cell<Option<fn(usize)>> = const { Cell::new(None) };
}

/// Calls this thread's [`watch_allocations`] hook with the size of the
/// allocation just counted.
///
/// The hook is taken out while it runs, so what it allocates is not watched,
/// and the two counters are put back after it, so what it allocates is not
/// counted either: a watched run counts what an unwatched one does.
#[cfg(debug_assertions)]
#[inline]
fn watched(counters: &Counters, bytes: usize) {
    let Ok(Some(hook)) = WATCH.try_with(Cell::take) else {
        return;
    };
    let before = (counters.requests.get(), counters.total.get());
    hook(bytes);
    counters.requests.set(before.0);
    counters.total.set(before.1);
    WATCH.with(|watch| watch.set(Some(hook)));
}

/// Installs `hook` to be called with the size of every allocation this
/// thread makes from now on, or removes it with `None`.
///
/// For a test that names the call site of each allocation a run makes: the
/// hook captures a backtrace. The hook's own allocations are neither watched
/// nor counted in [`allocations`]. It exists only under `debug_assertions`,
/// and what it costs a debug build is one thread-local read per allocation.
#[cfg(debug_assertions)]
pub fn watch_allocations(hook: Option<fn(usize)>) {
    WATCH.with(|watch| watch.set(hook));
}

/// Charges `bytes` to this thread's counters — negative for a release.
///
/// `counting_alloc`'s own arithmetic calls it in a test build, where that
/// allocator is registered in place of [`Accounting`]. It looks the thread's
/// [`Counters`] up once and hands them to [`add_to`].
#[cfg(test)]
pub(crate) fn add(bytes: isize) {
    with_counters(|counters| add_to(counters, bytes));
}

/// Charges `bytes` to `counters`, which the caller has already looked up —
/// negative for a release.
///
/// [`Accounting`] calls it with the counters from the lookup that also gave
/// it the block cache, and `add` in a test build. A positive delta is one
/// allocation *request*, which is why the memory counters move together here
/// rather than at each allocating call site — the high-water mark among them,
/// so the mark is exact for every allocation rather than approximate between
/// two reads. A release moves the balance and nothing else: bytes given back
/// cannot raise a high-water mark, and the branch is the one the monotonic
/// counters already needed.
///
/// Inside a [`Detached`] bracket the delta lands on the process's balance
/// instead, and every question this asks of the request — its mark, its
/// ceiling — is one the bytes are not the request's to answer.
#[inline]
fn add_to(counters: &Counters, bytes: isize) {
    #[cfg(debug_assertions)]
    if !process::recording() {
        process::add(bytes);
    }
    if bytes > 0 {
        record(counters, bytes);
    }
    shift(counters, bytes);
}

/// The whole process's heap in a debug build: how many allocations every thread made, and the
/// highest number of bytes live at once. See [`ProcessHeap`].
///
/// A release build keeps no process counts and returns `None`.
#[must_use]
pub fn process_heap() -> Option<ProcessHeap> {
    #[cfg(debug_assertions)]
    {
        Some(process::read())
    }
    #[cfg(not(debug_assertions))]
    {
        None
    }
}

/// What [`process_heap`] returns: the process's counts across every thread, from its start.
///
/// The per-thread counters above are what a request is charged and capped by. These are for a
/// command's whole run, whose work spreads over worker threads that end before it does, so no
/// sum of thread counters could give them. A debug `nvs` prints them as `allocations=` and
/// `peak_heap=` on its `work:` line under `NOVIS_COUNT_WORK`, and
/// `crates/nvs-cli/tests/start_cost.rs` bounds them per token and per source byte
/// (`rule:programs/less-work-is-taken`).
///
/// **Cost, in a debug build alone:** one relaxed atomic add per allocation and per free, one
/// more per allocation for the count, and a relaxed load of the peak, which is written only
/// when it rises. A release build compiles none of it (`rule:programs/memory-priority`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessHeap {
    /// Every `alloc`, `alloc_zeroed` and `realloc` of every thread, as [`allocations`] counts
    /// them for one.
    pub allocations: u64,
    /// The highest number of bytes the process had allocated and not yet freed, at any moment.
    /// Exact for the order the allocations happened in, which moves a little with thread timing.
    pub peak: isize,
}

#[cfg(debug_assertions)]
mod process {
    use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};

    static LIVE: AtomicIsize = AtomicIsize::new(0);
    static PEAK: AtomicIsize = AtomicIsize::new(0);
    static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

    std::thread_local! {
        /// Whether this thread is writing the footprint log, inside
        /// [`super::keep_footprint_outside`]'s bracket.
        static RECORDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// Whether this thread is writing the footprint log. The log's allocations and frees then
    /// stay out of the process's counts, so a counted run prints the same figures with a log as
    /// without one. A line's text is made and freed inside the write, and the log's set of lines
    /// is only grown inside one, so the balance stays exact.
    #[inline]
    pub(super) fn recording() -> bool {
        RECORDING.with(std::cell::Cell::get)
    }

    /// Runs `write` with [`recording`] true on this thread.
    pub(super) fn while_recording(write: &mut dyn FnMut()) {
        let outer = RECORDING.with(|on| on.replace(true));
        write();
        RECORDING.with(|on| on.set(outer));
    }

    /// Charges `bytes` to the process, negative for a free. Every update of [`LIVE`] is one
    /// atomic add, so each value it returns is the balance at one moment, and the peak is the
    /// highest of them.
    #[inline]
    pub(super) fn add(bytes: isize) {
        let now = LIVE.fetch_add(bytes, Ordering::Relaxed).wrapping_add(bytes);
        if bytes > 0 {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
            if now > PEAK.load(Ordering::Relaxed) {
                PEAK.fetch_max(now, Ordering::Relaxed);
            }
        }
    }

    pub(super) fn read() -> super::ProcessHeap {
        super::ProcessHeap {
            allocations: ALLOCATIONS.load(Ordering::Relaxed),
            peak: PEAK.load(Ordering::Relaxed),
        }
    }
}

/// Runs `f` on the calling thread's [`Counters`].
#[inline]
fn with_counters<R>(f: impl FnOnce(&Counters) -> R) -> R {
    THREAD.with(|thread| f(&thread.counters))
}

/// Runs `f` on the calling thread's block cache: `crate::alloc`'s way to it.
#[cfg(any(test, not(debug_assertions)))]
#[inline]
pub(crate) fn with_cache<R>(f: impl FnOnce(&crate::alloc::Cache) -> R) -> R {
    THREAD.with(|thread| f(&thread.cache))
}

/// Moves `bytes` onto this thread's balance without counting an allocation —
/// negative to move them off it.
///
/// For a block that crosses threads while it is alive. The module doc's
/// *Per thread* section says what a cross-thread free does to two balances
/// left alone: the allocating thread keeps a charge nobody frees and the
/// freeing thread goes negative, which is a credit its request can spend past
/// its own ceiling. The thread that hands a block over moves its size off
/// with a negative delta, and the thread that takes it moves the same size on,
/// so each block is charged to the thread that will free it. A positive delta
/// raises the mark and meets the ceiling exactly as an allocation does,
/// because the bytes are this thread's to hold from here on;
/// `nvs_host::blocking::run` is the caller.
///
/// `#[inline]`, so a caller in another crate runs the same inlined update as
/// the registered allocator. Thin LTO otherwise decides that per build.
#[inline]
pub fn carry(bytes: isize) {
    with_counters(|counters| shift(counters, bytes));
}

/// [`carry`] on counters the caller has already looked up: [`add_to`] and
/// [`carry`] each take [`THREAD`] once and pass its counters here.
#[inline]
fn shift(counters: &Counters, bytes: isize) {
    if counters.detaching.get() {
        let held = counters.detached.get().wrapping_add(bytes);
        counters.detached.set(held);
        if gauge::far_from(held, counters.detached_mark.get()) {
            gauge::report(bytes > 0);
        }
        return;
    }
    let live = counters.live.get().wrapping_add(bytes);
    counters.live.set(live);
    // The core's published balance, which admission sums across cores
    // (`gauge`'s module doc). One compare here, and a publish only once the
    // balance has moved a whole step.
    if gauge::far_from(live, counters.live_mark.get()) {
        gauge::report(bytes > 0);
    }
    if bytes > 0 {
        if live > counters.peak.get() {
            counters.peak.set(live);
        }
        // `rule:errors/on-limit`'s memory ceiling, asked here because this is
        // the one place a growing allocation passes: a loop growing a string
        // through the ctx-less primitives reaches no other question until it
        // calls something. A release is deliberately outside this branch —
        // bytes given back cannot cross a ceiling, exactly as they cannot raise
        // the mark above. The compare is against the collect threshold, which
        // is never above the ceiling, so it notices both, and `crossed` tells
        // them apart.
        let collect_at = counters.collect_at.get();
        if collect_at != 0 && live > collect_at {
            crossed(counters, live);
        }
    }
}

/// The size a layout charges, saturating rather than wrapping.
fn charge(bytes: usize) -> isize {
    isize::try_from(bytes).unwrap_or(isize::MAX)
}

/// [`backing`], plus the per-thread byte count above — the global allocator every
/// build that is not a test build registers.
///
/// A test build compiles it too and registers `counting_alloc` instead, so
/// `crate::alloc`'s timing probe can time the counted round trip a release
/// build runs.
#[derive(Debug)]
pub(crate) struct Accounting;

#[expect(
    unsafe_code,
    reason = "a global allocator's contract is inherently unsafe to implement; \
              every method below forwards to `backing` unchanged and only adds \
              arithmetic on a thread-local Cell"
)]
unsafe impl GlobalAlloc for Accounting {
    #[expect(
        unsafe_code,
        reason = "the caller's `layout` obligations are forwarded to `backing` \
                  verbatim"
    )]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        THREAD.with(|thread| {
            #[expect(unsafe_code, reason = "forwarding the caller's own contract")]
            let ptr = unsafe { backing(thread).alloc(layout) };
            if !ptr.is_null() {
                add_to(&thread.counters, charge(layout.size()));
                #[cfg(feature = "blocks")]
                crate::blocks::allocated(ptr, layout.size());
            }
            ptr
        })
    }

    #[expect(
        unsafe_code,
        reason = "the caller's `ptr`/`layout` obligations are forwarded to \
                  `backing` verbatim"
    )]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        THREAD.with(|thread| {
            add_to(&thread.counters, -charge(layout.size()));
            #[cfg(feature = "blocks")]
            crate::blocks::freed(ptr);
            #[expect(unsafe_code, reason = "forwarding the caller's own contract")]
            unsafe {
                backing(thread).dealloc(ptr, layout);
            }
        });
    }

    #[expect(
        unsafe_code,
        reason = "the caller's `layout` obligations are forwarded to `backing` \
                  verbatim"
    )]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        THREAD.with(|thread| {
            #[expect(unsafe_code, reason = "forwarding the caller's own contract")]
            let ptr = unsafe { backing(thread).alloc_zeroed(layout) };
            if !ptr.is_null() {
                add_to(&thread.counters, charge(layout.size()));
                #[cfg(feature = "blocks")]
                crate::blocks::allocated(ptr, layout.size());
            }
            ptr
        })
    }

    /// Charges the new size first and then gives the old one back, so the
    /// mark rises by the new size exactly as an allocation followed by a free
    /// would raise it.
    #[expect(
        unsafe_code,
        reason = "the caller's `ptr`/`layout`/`new_size` obligations are \
                  forwarded to `backing` verbatim"
    )]
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        THREAD.with(|thread| {
            #[expect(unsafe_code, reason = "forwarding the caller's own contract")]
            let fresh = unsafe { backing(thread).realloc(ptr, layout, new_size) };
            if !fresh.is_null() {
                add_to(&thread.counters, charge(new_size));
                add_to(&thread.counters, -charge(layout.size()));
                #[cfg(feature = "blocks")]
                {
                    crate::blocks::freed(ptr);
                    crate::blocks::allocated(fresh, new_size);
                }
            }
            fresh
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread that ends keeps no cached block, whether its body returned or
    /// panicked. Each case runs on a thread of its own, so the cache it reads is
    /// the one its body filled. A `sanitizer` build caches nothing, so it has
    /// nothing to check.
    #[cfg(not(feature = "sanitizer"))]
    #[test]
    fn a_thread_body_run_then_released_leaves_no_cached_block() {
        let layout = Layout::from_size_align(48, 8).expect("a valid layout");
        let fill = move || {
            let blocks: Vec<Box<[u8; 48]>> = (0..64).map(|_| Box::new([0_u8; 48])).collect();
            drop(blocks);
            assert!(
                pooled_blocks(layout) > 0,
                "the freed blocks were not cached, so this asserts nothing"
            );
        };
        let returned = std::thread::spawn(move || {
            let kept = run_then_release_pooled_blocks(|| {
                fill();
                Box::new([0_u8; 48])
            });
            // What the body returned is freed after the release, as a thread's end is.
            drop(kept);
            pooled_blocks(layout)
        });
        assert_eq!(returned.join().expect("no panic"), 0);
        let panicked = std::thread::spawn(move || {
            let caught = std::panic::catch_unwind(|| {
                run_then_release_pooled_blocks(|| {
                    fill();
                    panic!("the body panics");
                });
            });
            assert!(caught.is_err(), "the body did not panic");
            pooled_blocks(layout)
        });
        assert_eq!(panicked.join().expect("the panic was caught"), 0);
    }

    #[test]
    fn the_balance_returns_to_where_it_started() {
        let before = live_bytes();
        let held = vec![0_u8; 4096];
        assert!(live_bytes() >= before + 4096);
        drop(held);
        assert_eq!(live_bytes(), before);
    }

    /// The mark is what the balance cannot say: it survives the release.
    ///
    /// This is the whole case
    /// `rule:observability/a-memory-peak-is-recorded-not-asked-for` exists for
    /// — a spike deterministic release has already given back — so both halves
    /// are asserted together. A reader sampling [`live_bytes`] after the drop
    /// sees the baseline and would report a request that never grew.
    ///
    /// The mark is asserted against the *balance at the spike* and not against
    /// its own earlier reading: with no [`Ctx`](crate::Ctx) to rebase it, this
    /// is whatever the test thread has ever reached, which a fresh megabyte
    /// need not pass. [`Ctx::memory_peak`](crate::Ctx::memory_peak) is where
    /// the figure becomes a request's, and the case below is where the
    /// rebasing is asserted.
    #[test]
    fn the_mark_keeps_a_spike_the_balance_has_already_given_back() {
        let spike = 1 << 20;
        let baseline = live_bytes();
        let held = vec![0_u8; spike];
        let raised = live_bytes();
        assert!(
            raised >= baseline + isize::try_from(spike).expect("a megabyte fits"),
            "the balance did not record an allocation, so this asserts nothing"
        );
        let reached = peak_bytes();
        assert!(
            reached >= raised,
            "the mark is below a balance the allocator reached"
        );
        drop(held);
        assert!(
            live_bytes() < reached,
            "the release did not lower the balance, so this asserts nothing"
        );
        assert_eq!(peak_bytes(), reached, "the release lowered the mark");
    }

    /// The module doc's *collecting before the ceiling*. A growth past seven
    /// eighths of the limit asks for a collect alone, and asks once. After a
    /// collect, the next ask comes a sixteenth of the limit further on. Within
    /// a sixteenth of the ceiling, only the crossing asks, with both bits.
    #[test]
    fn a_growth_past_the_collect_threshold_asks_for_one_collect_under_the_ceiling() {
        use std::sync::atomic::Ordering::Relaxed;
        let collect = crate::SafepointFlags::COLLECT.bits();
        let crossing =
            (crate::SafepointFlags::COLLECT | crate::SafepointFlags::MEMORY_LIMIT).bits();
        let word = std::sync::atomic::AtomicU64::new(0);
        let limit: usize = 1 << 20;
        let step = limit / 16;
        let outside = ArmedStack::take();
        let wide = isize::try_from(limit).expect("a mebibyte fits");
        arm(Armed::new(live_bytes() + wide, wide, &raw const word));

        let past = vec![0_u8; limit / 8 * 7 + 4096];
        assert_eq!(
            word.swap(0, Relaxed),
            collect,
            "a growth past seven eighths did not ask for a collect alone"
        );
        let more = vec![0_u8; 4096];
        assert_eq!(
            word.load(Relaxed),
            0,
            "the threshold asked again before a collect"
        );

        rearm_collect();
        let under_a_step = vec![0_u8; step - 4096];
        assert_eq!(
            word.load(Relaxed),
            0,
            "the threshold asked within a sixteenth of the last collect"
        );
        let past_a_step = vec![0_u8; 8192];
        assert_eq!(
            word.swap(0, Relaxed),
            collect,
            "a sixteenth of growth past the last collect did not ask for one"
        );

        // Within a sixteenth of the ceiling, the threshold is the ceiling.
        rearm_collect();
        assert_eq!(
            with_counters(|c| c.collect_at.get()),
            with_counters(|c| c.ceiling.get())
        );
        let crossed = vec![0_u8; step];
        assert_eq!(
            word.swap(0, Relaxed),
            crossing,
            "the crossing did not ask for the collect and the limit"
        );

        drop((past, more, under_a_step, past_a_step, crossed));
        drop(ArmedStack::take());
        outside.restore();
    }

    /// The module doc's *collecting before the ceiling*, counted. A request
    /// keeps 82 % of its limit live and makes one temporary of 7 % per round,
    /// so each round's peak is past seven eighths and under the ceiling. Each
    /// time the word asks, the test does what the poll does: it lowers the
    /// flag and rearms. With a step of a sixteenth alone, every round asked.
    // covers: directive:limits
    #[test]
    fn a_request_near_its_ceiling_collects_as_its_live_data_grows() {
        use std::sync::atomic::Ordering::Relaxed;
        let word = std::sync::atomic::AtomicU64::new(0);
        let limit: usize = 1 << 20;
        let rounds = 300;
        let outside = ArmedStack::take();
        let wide = isize::try_from(limit).expect("a mebibyte fits");
        arm(Armed::new(live_bytes() + wide, wide, &raw const word));

        let live = vec![0_u8; limit / 100 * 82];
        let mut collects = 0;
        let mut poll = || {
            if word.swap(0, Relaxed) != 0 {
                collects += 1;
                rearm_collect();
            }
        };
        poll();
        for _ in 0..rounds {
            let temporary = std::hint::black_box(vec![0_u8; limit / 100 * 7]);
            drop(temporary);
            poll();
        }
        assert!(
            collects < rounds / 2,
            "{collects} collects in {rounds} rounds, where fewer than half were expected"
        );
        assert!(
            collects > 0,
            "no round passed seven eighths, so this counts nothing"
        );

        drop(live);
        drop(ArmedStack::take());
        outside.restore();
    }

    /// A tree whose balance starts where this stack stands, so its first turn
    /// reads what the stack read.
    fn tree_here() -> std::sync::Arc<crate::TreeState> {
        let tree = std::sync::Arc::new(crate::TreeState::default());
        tree.balance
            .store(live_bytes(), std::sync::atomic::Ordering::Relaxed);
        tree
    }

    /// The module doc's *per request tree across switches*, without a
    /// scheduler. A stack that parks reads the balance and the ceiling it
    /// parked with, whatever a task of another tree allocated meanwhile. The
    /// stack that ran both still counts the neighbour's bytes.
    #[test]
    fn a_parked_stack_reads_its_own_balance_and_ceiling_when_it_resumes() {
        let neighbour_size = 2 << 20;
        let outside = ArmedStack::take();
        let outside_before = live_bytes();
        let tree = tree_here();
        begin_turn(&tree);
        arm(Armed::new(
            live_bytes() + (1 << 20),
            1 << 20,
            std::ptr::null(),
        ));
        let before = live_bytes();
        let ceiling = armed_ceiling();
        let parked = ArmedStack::take();
        let neighbour = vec![0_u8; neighbour_size];
        parked.resume();
        assert_eq!(
            live_bytes(),
            before,
            "a neighbour's bytes reached a parked stack"
        );
        assert_eq!(
            armed_ceiling(),
            ceiling,
            "the ceiling moved across the switch"
        );
        assert!(
            !over_ceiling(),
            "a neighbour's bytes took a parked stack past its own ceiling"
        );
        drop(ArmedStack::take());
        outside.restore();
        assert!(
            live_bytes() >= outside_before + isize::try_from(neighbour_size).expect("fits"),
            "the stack that ran both lost the neighbour's bytes"
        );
        drop(neighbour);
    }

    /// The other half of the same section: two stacks of one tree read one
    /// balance, so what one task holds counts against its sibling's ceiling.
    #[test]
    fn the_tasks_of_one_tree_read_one_balance() {
        let sibling_size: isize = 2 << 20;
        let outside = ArmedStack::take();
        let tree = tree_here();
        begin_turn(&tree);
        let before = live_bytes();
        let first = ArmedStack::take();
        begin_turn(&tree);
        let sibling = vec![0_u8; 2 << 20];
        drop(ArmedStack::take());
        first.resume();
        assert!(
            live_bytes() >= before + sibling_size,
            "a task did not see the bytes its sibling holds: {before} then {}",
            live_bytes()
        );
        drop(ArmedStack::take());
        outside.restore();
        drop(sibling);
    }

    /// A context created inside another measures its own allocation, and gives
    /// the enclosing mark back no smaller than it found it.
    ///
    /// Both directions are the rule's *nesting saves and restores*: without the
    /// rebase the inner reading would inherit the outer's spike, and without
    /// the `max` on drop the outer's would come back as whatever the inner
    /// happened to reach.
    #[test]
    fn a_nested_context_measures_its_own_allocation_and_restores_what_it_displaced() {
        let spike = 1 << 20;
        let outer = crate::Ctx::new(crate::OutputSink::Sink);
        let held = vec![0_u8; spike];
        let reached = outer.memory_peak();
        assert!(
            reached >= spike,
            "the outer context did not see its own spike"
        );
        {
            let inner = crate::Ctx::new(crate::OutputSink::Sink);
            assert!(
                inner.memory_peak() < spike,
                "a nested context inherited the mark of the one that made it"
            );
        }
        assert!(
            outer.memory_peak() >= reached,
            "the nested context erased the peak of the one that made it"
        );
        drop(held);
    }

    /// The `ceiling-backstop` check's cases: what a request past its ceiling
    /// reports, here, and what a debug build does to a member that grows past
    /// it inside one call, in `abi.rs`.
    mod past_its_ceiling {
        /// The poll comes after the growth. A request that grew far past its
        /// ceiling and gave most of it back before the poll reports what it
        /// held at the top, because that is what the ceiling was for.
        #[test]
        fn a_breach_reports_the_peak_the_request_held_not_the_balance_at_the_poll() {
            let ceiling = 1 << 20;
            let spike = 16 << 20;
            let mut ctx = crate::Ctx::buffered();
            ctx.set_memory_limit(ceiling);
            let kept = vec![1_u8; 2 << 20];
            drop(vec![1_u8; spike]);
            assert!(
                ctx.memory_used() < spike,
                "the spike was not given back, so this asserts nothing"
            );
            let Some(crate::Fault::Fatal(message)) = ctx.memory_breach() else {
                panic!("a request holding twice its ceiling was not stopped");
            };
            let held: usize = message
                .split(" bytes held")
                .next()
                .and_then(|head| head.rsplit(' ').next())
                .and_then(|figure| figure.parse().ok())
                .unwrap_or_else(|| panic!("the message names no reading: {message}"));
            assert!(
                held >= spike,
                "the message reads {held} bytes, the balance at the poll, and not the {spike}-byte peak: {message}"
            );
            drop(kept);
        }
    }

    /// Stage 3's two growth seams under a 16 KiB ceiling. Each is asked to
    /// grow one step past `CEILING`, stops near it, and records the breach
    /// the request's next poll reports. Every append past the ceiling is
    /// refused one at a time, so each asks for no more than crosses it.
    mod a_buffer_stops_at_its_ceiling {
        use crate::budget::{ByteWriter, Stopped};

        const CEILING: usize = 16 << 10;

        #[test]
        fn an_array_a_producer_fills_stops_growing_at_the_ceiling() {
            let mut ctx = crate::Ctx::buffered();
            ctx.set_memory_limit(CEILING);
            let mut out = crate::NvsArray::new();
            // One entry more than `CEILING` bytes of entries.
            let entries = CEILING / size_of::<crate::Value>() + 1;
            for at in 0..entries {
                out.append(crate::Value::int(i64::try_from(at).expect("fits")));
            }
            let kept = out.count() * size_of::<crate::Value>();
            assert!(
                kept <= CEILING,
                "the array kept {kept} bytes of entries under a {CEILING}-byte ceiling"
            );
            assert!(
                ctx.memory_peak() <= CEILING + CEILING / 2,
                "the array's growth peaked at {} bytes",
                ctx.memory_peak()
            );
            assert!(
                matches!(ctx.memory_breach(), Some(crate::Fault::Fatal(_))),
                "the refused growth recorded no breach"
            );
            drop(out);
        }

        /// The list of chunks doubles while the old list is still there, so the
        /// ask is for the whole new list. The limits are 1 KiB apart, so one of
        /// them ends between the old size of the list and the new one.
        #[test]
        fn a_chunk_writer_and_its_list_stay_under_the_ceiling() {
            use crate::budget::{CHUNK, ChunkWriter};

            let chunk = vec![7_u8; CHUNK];
            // Miri takes minutes for every ceiling, so it takes one in eight.
            let past: Vec<(usize, usize)> = (0..192)
                .step_by(if cfg!(miri) { 8 } else { 1 })
                .map(|step| 64 * CHUNK + step * 1024)
                .filter_map(|ceiling| {
                    let mut ctx = crate::Ctx::buffered();
                    ctx.set_memory_limit(ceiling);
                    let mut out = ChunkWriter::new();
                    for _ in 0..70 {
                        out.put(&chunk);
                    }
                    assert_eq!(out.stopped(), Some(Stopped::Refused));
                    let peak = ctx.memory_peak();
                    (peak > ceiling).then(|| (ceiling, peak - ceiling))
                })
                .collect();
            assert!(past.is_empty(), "limits and the bytes past them: {past:?}");
        }

        #[test]
        fn a_byte_writer_stops_writing_at_the_ceiling() {
            let mut ctx = crate::Ctx::buffered();
            ctx.set_memory_limit(CEILING);
            let mut out = ByteWriter::new();
            let chunk = [7_u8; 4096];
            // One chunk more than `CEILING` bytes.
            for _ in 0..CEILING / chunk.len() + 1 {
                out.put(&chunk);
            }
            assert_eq!(out.stopped(), Some(Stopped::Refused));
            assert!(
                out.len() <= CEILING,
                "the writer kept {} bytes under a {CEILING}-byte ceiling",
                out.len()
            );
            assert!(
                ctx.memory_peak() <= CEILING + CEILING / 2,
                "the writer's growth peaked at {} bytes",
                ctx.memory_peak()
            );
            assert!(
                matches!(ctx.memory_breach(), Some(crate::Fault::Fatal(_))),
                "the refused growth recorded no breach"
            );
            assert_eq!(out.finish(), Err(Stopped::Refused));
        }
    }

    /// A byte writer asks the budget only for a growth. Each case grows a
    /// writer to 4096 bytes of room with 2049 written, then lowers the ceiling
    /// below what the thread already holds, so any ask is refused and recorded.
    mod a_byte_writer_asks_only_to_grow {
        use crate::budget::{ByteWriter, Stopped, refused};

        fn grown_then_squeezed(ctx: &mut crate::Ctx) -> ByteWriter {
            ctx.set_memory_limit(64 << 10);
            let mut out = ByteWriter::new();
            out.put(&[1_u8; 2048]);
            out.put(&[2_u8]);
            assert_eq!(
                out.out.capacity(),
                4096,
                "the second write doubles the buffer"
            );
            ctx.set_memory_limit(1);
            assert!(!refused(), "lowering the ceiling records no refusal");
            out
        }

        #[test]
        fn a_write_that_fits_the_buffer_asks_the_budget_nothing() {
            let mut ctx = crate::Ctx::buffered();
            let mut out = grown_then_squeezed(&mut ctx);
            out.put(&[3_u8; 2047]);
            assert_eq!(out.stopped(), None);
            assert!(!refused(), "a write that fit the buffer asked the budget");
            assert_eq!(out.len(), 4096);
            assert_eq!(out.out.capacity(), 4096);
            ctx.clear_memory_ceiling();
        }

        #[test]
        fn a_write_that_grows_the_buffer_asks_the_budget_first() {
            let mut ctx = crate::Ctx::buffered();
            let mut out = grown_then_squeezed(&mut ctx);
            out.put(&[3_u8; 2048]);
            assert_eq!(out.stopped(), Some(Stopped::Refused));
            assert!(refused(), "the refused growth recorded no refusal");
            assert_eq!(out.len(), 2049, "the refused write landed");
            assert_eq!(out.out.capacity(), 4096, "the buffer grew before it asked");
            out.put(&[4_u8]);
            assert_eq!(out.len(), 2049, "a write after the stop landed");
            ctx.clear_memory_ceiling();
        }
    }
}
