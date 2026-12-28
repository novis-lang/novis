//! The per-request context: the first argument of every compiled function and
//! every helper.
//!
//! `Ctx` is where everything that is "ambient" to running Novis code lives,
//! because `rule:statements/no-host-populated-variables` means nothing
//! is ambient to the *language*: no variable is host-populated, so the host's
//! state has to travel somewhere, and it travels here.
//!
//! # Layout is part of the ABI
//!
//! The hot words come first, in a `#[repr(C)]` struct, because compiled
//! code loads them inline rather than calling anything:
//!
//! * [`SAFEPOINT_OFFSET`] — the *address* of the word the safepoint poll
//!   `nvs-codegen` emits at every function entry and loop back edge reads
//!   (`nvs-codegen`'s module doc). The address is loaded
//!   once in the ABI entry block, which dominates every block below it, so the
//!   poll itself is a load of the word, a test, and a predicted-not-taken
//!   branch to the [`nvs_safepoint`] slow path. The word is out of line
//!   because the threads that raise a bit in it — a CPU sampler, a
//!   cancellation, the allocator — are not the one running the request, and a
//!   word inside this struct could only be written through the `&mut Ctx` a
//!   helper body is already holding.
//! * [`DEBUG_FLAGS_OFFSET`] — `rule:testing/debug-probes`'s probe check, at every statement boundary and every call site. Same
//!   shape, same cost class, and present in every compiled unit whether or not
//!   any request ever sets a bit — that is what makes coverage and tracing
//!   start/stoppable *mid-request*, which the rejected instrumented-tier
//!   design could not do.
//! * [`STACK_LIMIT_OFFSET`] — `rule:errors/on-limit`'s call-stack ceiling, compared against the stack pointer at the same
//!   emit site the safepoint poll uses. It sits in this line rather than
//!   anywhere colder precisely so the compare costs a load that is already
//!   paid for.
//! * [`DEADLINE_OFFSET`] — `rule:http-server/time-is-bounded-inside-a-helper`
//!   's deadline flag, polled from *inside* a helper whose runtime scales
//!   with its input. See *The request's deadline* below.
//! * [`STATICS_OFFSET`] — the base of this request's static-property storage,
//!   loaded inline by every `Class::$prop` read and write. See *Static
//!   properties are request-scoped* below.
//! * [`DEPRECATED_OFFSET`] — `rule:errors/a-use-of-deprecated-code-may-log-or-throw`'s
//!   word, loaded at every use of deprecated code. See `deprecated`'s module
//!   docs.
//!
//! All of them are exposed as `offset_of!` constants rather than restated
//! numbers, so adding a field can never silently desynchronise codegen from
//! this struct. They fit one [`HOT_LINE_BYTES`] line together, and
//! `ctx::tests::the_hot_words_come_first_and_are_a_word_apart` is what says so.
//!
//! # The call-stack limit
//!
//! Novis compiles natively, so a user call is a real machine frame and
//! exhausting the stack is a `SIGSEGV` rather than something
//! `rule:errors/propagation`'s checked returns
//! could carry. `rule:errors/on-limit`'s answer is a bounds pair, armed per request and compared at every
//! non-leaf function entry:
//!
//! * `stack_limit` is the **soft** address. Crossing it is a catchable
//!   [`ThrownClass::Recursion`], so a recursive-descent parser over
//!   untrusted-depth input degrades instead of killing the request.
//! * `stack_floor` is the **hard** address, [`STACK_RESERVE`] further down.
//!   Crossing it is a [`crate::FATAL`] no `catch` sees, like every other
//!   resource limit. The reserve between the two is the room the throw has to
//!   unwind in.
//!
//! Compiled code compares against one word only, and [`nvs_stack_check`]
//! decides what a crossing is. [`Ctx::arm_stack_limit`] is the one place
//! the pair is computed, so they cannot be written inconsistently.
//!
//! That word is the soft address, or a mark above it on a program's own stack
//! ([`Ctx::count_stack_below`]). The pages of a deep call stay resident until
//! the stack goes back, and no balance has them. So a crossing of the mark
//! counts them toward the server's memory and lowers the mark by whole
//! [`STACK_STEP`]s, until it is the soft address. The compare is the same one,
//! so a function entry pays nothing for it. A stack pays one slow call per step
//! that it reaches for the first time. The frames of a native helper below the
//! deepest compiled one are not counted.
//!
//! The pair is armed twice, and the second arming is the one a program runs
//! under. [`Ctx::new`] arms from the stack pointer at construction and
//! [`STACK_CEILING`]; the scheduler re-arms from the base and size of the
//! coroutine stack it hands the task, at the one place a task's coroutine is
//! built (`nvs_host::stack::bounds`). That second pair is
//! `rule:concurrency/a-tasks-recursion-limit-comes-from-its-own-stack`'s — the
//! host allocated that stack and knows its bounds exactly — and every program
//! reaches it, because `nvs run`, `nvs serve`, a queue worker and a test suite
//! all start their work through `nvs_host::Scheduler::spawn`.
//!
//! So the constructed pair bounds a context driven directly on a thread's own
//! stack, which is an embedder's case and no request's. It is correct on a
//! thread stack at least [`STACK_CEILING`] deep and permissive on a shallower
//! one, where the guard page is reached first and `nvs-codegen`'s
//! `enable_probestack` turns that into a clean crash rather than a stack
//! clash; an embedder that knows its bounds calls [`Ctx::arm_stack_limit`]
//! with them.
//!
//! # The request's deadline
//!
//! The safepoint word above bounds Novis code because compiled code polls it
//! between calls. A helper is *one* call, so a helper whose runtime is O(its
//! input) — a sort, a scan, an encode, a hash over a large value — runs
//! entirely inside the gap that poll leaves.
//! `rule:http-server/time-is-bounded-inside-a-helper`
//! 's answer is [`Ctx::deadline_expired`]: a flag, in the line the stack
//! check has already loaded, polled from inside the loop and amortised over a
//! batch of iterations. Reading a flag rather than a clock is the whole of why
//! it is affordable — a clock read amortised over the same batch would cost
//! more than the iteration it protects.
//!
//! **It is a separate word from `safepoint` rather than another bit in it**,
//! and that is the one decision worth stating here. The safepoint word is
//! written through `&mut self` by the request's own thread; this flag's writer
//! is a timer that by construction is *not* that thread, because a helper that
//! has not returned cannot have run one. So it is an
//! [`std::sync::atomic::AtomicU64`], written through `&self`, and folding it
//! into `safepoint` would have made every safepoint write atomic to serve the
//! one word that needs it.
//!
//! `Relaxed` on both sides: no data is published behind the flag, and a poll
//! that observes it one batch late is inside the amortisation window the batch
//! already grants.
//!
//! **One word per request *tree*, not per context.** The field is a shared
//! handle rather than the word itself, so a `spawn script` child polls the same
//! word its root does:
//! `rule:security/isolate-shares-nothing` gives a tree
//! one ceiling to divide and charges a child's CPU to the root, and the timer
//! that expires a request only ever holds the root to fire at. [`Ctx::isolate`]
//! owns what the sharing costs.
//!
//! **Who reads it is not a member's decision.** `rule:http-server/time-is-bounded-inside-a-helper`'s first constraint
//! puts the poll in a combinator rather than in every helper that remembers to
//! ask, and that combinator is [`crate::bounded_loop`] — it owns the batch
//! ([`crate::DEADLINE_POLL_BATCH`]) and what a fired poll returns. Nothing here
//! polls on its own.
//!
//! # Static properties are request-scoped
//!
//! A `public static int $total;` has exactly one storage slot **per request**,
//! not per process: [`Ctx::install_statics`] materializes every slot from its
//! declared initializer when the request's context is armed, and [`Ctx`]'s
//! `Drop` releases them when the request ends.
//! `rule:statements/storage-that-outlives-a-call` owns the decision and its
//! reasoning; what belongs here is the shape it takes.
//!
//! The slots are one flat `[Value]`, indexed by a slot number `nvs-codegen`
//! resolves at compile time from `nvs_ir::ir::Program::statics` — the same
//! "the label is resolved once, the machine sees an index" arrangement a
//! field slot already has. Compiled code loads the base out of
//! [`STATICS_OFFSET`] and indexes it, so a static read is two loads and no
//! call, exactly like a `FieldGet` after its receiver.
//!
//! **What it spends:** 16 bytes per *accessed* static property per in-flight
//! request, plus whatever a `string` or array initializer allocates — one
//! [`crate::NvsStr`] per request per string-valued static. O(in-flight
//! requests), never O(requests served), which is what
//! `rule:programs/memory-priority` asks of any per-request allocation.
//!
//! # Output
//!
//! `Ctx` owns where `echo` writes, rather than the runtime writing to the
//! process's stdout directly. Two reasons, in `AGENTS.md`'s priority order:
//! under `nvs serve` a request's output is its HTTP response body, not a
//! process-wide stream (request isolation); and a test can assert on
//! [`OutputSink::Buffer`] without capturing the process's real stdout
//! (simplicity).

use std::borrow::Cow;
use std::io::{self, Write};
use std::net::IpAddr;

use nvs_config::log::Format as LogFormat;
use nvs_render::{Level, Record};

use crate::object::{ClassDesc, ClassId, ClassTable, FieldDefault};
use crate::throwable::{Thrown, ThrownClass};

/// How the exit queue is drained — [`Ctx::exit_drain`]'s one word, named
/// because the seam is spelled out at both ends of it and `nvs-stdlib`'s end is
/// in another crate.
pub(crate) type ExitDrain = fn(&mut Ctx, Result<(), i32>, Option<&Thrown>);

/// The `Core` half of [`Ctx::class_desc`]'s answer: a name to the descriptor
/// `nvs-stdlib` leaked for it, or `None` for a name that crate does not own.
///
/// A plain `fn` and not a boxed Rust closure, because the table behind it is the
/// **process's** — one leaked `ClassTable`, built on first use and never
/// dropped — so there is nothing per request to capture and installing this
/// costs one word.
pub type CoreClasses = fn(&str) -> Option<*const ClassDesc>;
use crate::value::Value;

mod answers;
mod current;
mod deprecated;
mod error;
mod frames;
mod held;
mod hooks;
mod inbound;
mod isolate;
mod late_init;
mod limits;
mod output;
mod profile;
mod safepoint;
mod trace;
mod visibility;
mod wiring;

// A glob re-export takes each item at its own visibility, so what these
// lines decide is only the ceiling. `limits` and `hooks` have no line at all:
// everything in them is a method on `Ctx`, found through the type rather than
// through a module path. `isolate` is named for its two items that are not
// methods: the seed a context crosses a thread as, and the kind of run.
pub(crate) use self::current::*;
// The one item of that module a host needs: `nvs_host`'s stack switch is what
// carries the pair off the thread and back — see [`CurrentStack`].
pub use self::answers::*;
pub use self::current::{CurrentStack, current_was_cancelled};
pub use self::deprecated::{OnDeprecated, nvs_deprecated_use};
pub use self::error::*;
pub use self::frames::*;
pub use self::held::*;
pub use self::inbound::*;
pub use self::isolate::{PlacedIsolate, RunKind};
pub use self::late_init::{LateInit, LateInitCall, Settled};
pub use self::output::*;
pub use self::profile::*;
pub use self::safepoint::*;
pub use self::trace::*;
pub use self::wiring::*;

bitflags::bitflags! {
    /// What a safepoint poll has been asked to do.
    ///
    /// The word is checked, not the individual bits: compiled code branches on
    /// "is this non-zero", and only the [`nvs_safepoint`] slow path looks at
    /// which bit is set.
    ///
    /// **Every bit here is the request tree's.** The word lives outside [`Ctx`]
    /// and a child polls the one its root does, so a bit raised in it is raised
    /// for every context in the tree — which is what a ceiling the tree divides
    /// needs, and what stops a runaway wherever in the tree it is running. A
    /// cancellation is not one of those: cancelling one task is not stopping
    /// the request, and `nvs_host::group` asks a child about its own
    /// cancellation exactly to tell a child that *failed* from one that was
    /// stopped. So it is [`Ctx::cancel`]'s own per-context flag, and bit 1 is
    /// absent here rather than reused.
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    #[repr(transparent)]
    pub struct SafepointFlags: u64 {
        /// The request has exceeded its CPU-time budget.
        const CPU_LIMIT = 1 << 0;
        /// A growing allocation has come within an eighth of the memory
        /// ceiling, or crossed it, so the cyclic garbage this request is
        /// holding is worth walking for.
        ///
        /// Raised by [`crate::budget`]'s collect threshold alone, and by its
        /// ceiling beside [`Self::MEMORY_LIMIT`]. Answered by
        /// [`Ctx::collect_if_asked`] at the next poll, ahead of the counter
        /// the breach is read from, so cycles are reclaimed while the request
        /// is still under its ceiling and a ceiling hit that a dead cycle was
        /// holding becomes a collection rather than a stop. Those two raisers
        /// are the whole of *a collector that runs only near the memory
        /// ceiling*: nothing else asks, so a request that stays under seven
        /// eighths of its ceiling never walks its live list at all.
        const COLLECT = 1 << 2;
        /// A debugger wants to break here.
        const DEBUG_BREAK = 1 << 3;
        /// A growing allocation has carried this request past
        /// `rule:errors/on-limit`'s memory ceiling.
        ///
        /// Raised by [`crate::budget`]'s threshold, at the allocation, and it
        /// is a request to *poll* rather than the verdict: the branch it wakes
        /// asks [`Ctx::memory_breach`] against the counter, so a crossing that
        /// has been given back again by the time the poll arrives lowers this
        /// and carries on. That is what makes an allocation's share of the work
        /// one compare and a store — the ceiling is read where it was already
        /// being read, between two statements.
        const MEMORY_LIMIT = 1 << 5;
        /// A terminating signal has been delivered to this process and the
        /// handler `Core\Signal::onShutdown` registered has not run yet.
        ///
        /// The one flag whose branch is not a stop: it runs user code and
        /// returns [`crate::OK`], because a graceful shutdown asks the request
        /// to finish rather than ends it where it stands
        /// (`rule:concurrency/a-drain-closes-a-connection-cleanly`). Raising it
        /// is what makes the delivery — which is a store in a signal context and
        /// nothing else — reach Novis code at a safepoint.
        const SHUTDOWN = 1 << 4;
        /// The request has run past its `[limits] wall_time`.
        ///
        /// Raised by whoever times the request — `nvs run`'s wall clock — beside
        /// the expired deadline, for [`SafepointView::expire_deadline`]'s reason:
        /// the flag stops compiled code at its next poll, and the deadline stops
        /// a helper loop already running. A sleep is not either: the
        /// scheduler ends a parked sleep at the request's wall deadline.
        const WALL_TIME = 1 << 6;
        /// A write has carried the request past its `[limits] max_output`.
        ///
        /// Raised by [`Ctx::write_output`] at the write that crosses the
        /// ceiling, and like [`Self::MEMORY_LIMIT`] it asks for a poll rather
        /// than being the verdict: the poll asks [`Ctx::output_breach`].
        const OUTPUT_LIMIT = 1 << 7;
        /// The request's task has held its core for a time slice, so the core's
        /// other requests are owed a turn.
        ///
        /// Raised by `nvs_host::slice`'s clock thread on the tree its core is
        /// running, once that core's turn is two epochs old, and it is not a
        /// stop. Like every bit here it is the tree's, so a child of the same
        /// request running on another core may also take the slow path once
        /// for it. Bit 1 stays unused for the reason this set's doc gives.
        const YIELD = 1 << 8;
    }
}

bitflags::bitflags! {
    /// `rule:testing/debug-probes`'s per-request debug-flags word.
    ///
    /// Setting a bit on a request that is already running is the whole
    /// mechanism: no recompilation, no re-resolution, no second cache key.
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    #[repr(transparent)]
    pub struct DebugFlags: u64 {
        /// Count a hit per line at every statement boundary.
        const COVERAGE = 1 << 0;
        /// Count a hit per conditional CFG edge, keyed by `nvs_ir::EdgeId`.
        const BRANCH = 1 << 1;
        /// Emit an entry/exit probe around every call.
        const TRACE = 1 << 2;
        /// Accumulate self/inclusive time around every call.
        const PROFILE = 1 << 3;
        /// Count statements executed and calls made, as two integers and
        /// nothing per site beyond the increment — `rule:testing/bench-counters`'s
        /// counting mode, which a bench under `nvs run --count` reads at exit.
        const COUNT = 1 << 4;
        /// Take every probe site's slow path and record nothing. Compiled code tests the
        /// whole word, so each site calls its helper, and no helper acts on this bit.
        /// `rule:testing/probes-on-is-a-tested-configuration`'s probes-on run, which
        /// [`crate::probe_every_site`] turns on for a whole process. Nothing turns it off.
        const SITES = 1 << 5;
    }
}

/// Per-request state, passed to every compiled Novis function and every helper.
#[repr(C)]
#[derive(Debug)]
pub struct Ctx {
    /// Hot. The address of `safepoint_word`, loaded inline by every safepoint
    /// poll; see the module docs. **Only compiled code follows it** — every
    /// reader on this side goes through the handle beside it, which is why
    /// nothing here is `unsafe`.
    ///
    /// A pointer is the eight bytes the flags word was, so the arrangement
    /// `tests::the_hot_words_come_first_and_are_a_word_apart` pins is the one
    /// it always was.
    ///
    /// **What it spends:** one allocation per request *tree* — [`Self::child`]
    /// and [`Self::isolate`] share the root's — and one pointer hop, which the
    /// poll does not pay: the address is fixed for the life of the context, so
    /// `nvs-codegen` binds it once at function entry and a back edge keeps the
    /// single load it always had.
    safepoint: *const std::sync::atomic::AtomicU64,
    /// Hot. Read inline by every `rule:testing/debug-probes` probe site; see the module docs.
    debug: DebugFlags,
    /// Hot. Polled from inside a helper whose runtime scales with its input —
    /// see the module docs' *The request's deadline* section. Zero while the
    /// request may keep running; any other value means its deadline has
    /// passed.
    ///
    /// Atomic because it is the one word in this struct whose writer is not
    /// the thread reading it: a helper that has not returned cannot have run
    /// the timer that expires it. `Relaxed` on both sides, because nothing is
    /// published behind the flag and a poll that observes it one batch late is
    /// already inside the amortisation window.
    ///
    /// **Shared with every context in the request tree, which is why it is a
    /// handle and not the word.**
    /// `rule:security/isolate-shares-nothing` gives a
    /// tree "one ceiling to divide" and charges a child's CPU to the root. A
    /// copied flag would satisfy that only in one direction — a child built
    /// *after* the timer fired would be born expired, while one built a
    /// microsecond before it would run on with a zero of its own that nothing
    /// would ever set, because the timer holds the root and no registry of live
    /// children exists for it to walk. So [`Self::child`] and [`Self::isolate`]
    /// clone the handle, and the tree stops on the one store.
    ///
    /// **What it spends:** one allocation per request *tree* — the children
    /// share the root's — and one pointer hop on a poll already amortised over
    /// [`crate::bounded_loop`]'s batch. The handle is in the hot line the stack
    /// check loads; the word it names is not, so the hop is a second cache line
    /// and the batch is what makes it affordable.
    deadline: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Hot. Read inline by every non-leaf function entry; see the module docs'
    /// call-stack-limit section. The **soft** address, below which a
    /// [`ThrownClass::Recursion`] throws, or the mark above it that
    /// [`Ctx::count_stack_below`] set.
    stack_limit: usize,
    /// The **hard** address beneath [`Self::stack_limit`], read only by
    /// [`nvs_stack_check`]'s slow path: below it, the request is over.
    ///
    /// Cold as far as compiled code is concerned — it is never loaded inline —
    /// but it shares the hot line anyway, because the slow path that reads it
    /// has just read the word beside it.
    stack_floor: usize,
    /// Hot. The base of [`Self::statics_store`], loaded inline by every
    /// static-property read and write — see the module docs.
    ///
    /// Null until [`Ctx::install_statics`] runs, which is safe because a unit
    /// declaring no static property emits no instruction that loads it: the
    /// slot index compiled code carries comes from `nvs_ir::Program::statics`,
    /// so there is an index only where there is a slot.
    statics: *mut Value,
    /// Hot. [`OnDeprecated`] as a word, loaded inline at every use of
    /// deprecated code; zero when a use does nothing. Written by
    /// [`Self::refresh_limits`] from `[errors] deprecated`.
    deprecated: u64,
    /// The program version's call table under `[opcache] incremental`, and
    /// null otherwise. Compiled code placed per source file loads it at
    /// [`CALLS_OFFSET`] for every call, descriptor and base number it reaches
    /// through the table ([`Ctx::install_calls`]). Code placed as one mapping
    /// never loads it.
    calls: *const usize,
    /// The sites `"log"` has already written a record for in this request,
    /// keyed by the address of each site's own message bytes. Empty unless the
    /// request logs deprecated uses, and freed with the context.
    deprecated_logged: std::collections::HashSet<usize>,
    /// Under the debug switch, the record of the innermost call in flight, and
    /// null otherwise. Compiled code links and unlinks it at the offset
    /// [`DEBUG_FRAMES_OFFSET`] names, and [`Ctx::frames`] walks it. Cold:
    /// only code compiled with the switch loads it.
    frames: *const FrameRecord,
    /// Under the debug switch, one while [`Self::step`] is set and zero
    /// otherwise. Compiled code loads it at the offset [`DEBUG_STEP_OFFSET`]
    /// names, at every stop site and every return. Cold, like `frames`.
    stepping: u8,
    /// Whether a release holds back an abandoned generator's `finally`: zero
    /// for no, one while a hold is on, and two once [`Self::held_generators`]
    /// has an entry. Compiled code stores one before an element write that
    /// took a slot's own reference, and loads and clears the word after the
    /// slot has its new array (`nvs_ir::ir::InstKind::ReleaseHold`), at the
    /// offset [`RELEASE_HOLD_OFFSET`] names. No program code runs in between,
    /// so no hold is ever inside another.
    pub(crate) release_hold: u64,
    /// How many `finally` blocks of abandoned generators are running, one
    /// inside another ([`Ctx::while_unwinding`]). A release runs such a block,
    /// and a slot may then still name the array that release has freed: a lent
    /// body frees its parameter before the caller's store gives the slot its new
    /// value (`rule:types/a-replaced-value-is-changed-in-place`). The compiler
    /// refuses the lend where the block itself reaches the slot. So while this is
    /// not zero, nothing else may read a slot:
    ///
    /// - no collection runs, because [`crate::object::collect`] reads every slot;
    /// - no handler of `Core\Fatal::onLimit` or `Core\Signal` runs;
    /// - the task does not yield its core to another task of the request, and
    ///   `nvs run` does not wait for the `[log] handler` script;
    /// - the report of a throw that leaves the block reads no property that the
    ///   exception's class adds ([`crate::floor::uncaught_in_a_release`]).
    ///
    /// **What it spends:** one word per context, and one add and one subtract
    /// per abandoned generator.
    unwinding: usize,
    /// One while a call has a value that a slot of the program still names and
    /// does not own, and zero otherwise (`nvs_ir::ir::InstKind::LendHold`).
    /// Compiled code stores one just before such a call, and stores the old word
    /// back just after it, at the offset [`LENT_CALL_OFFSET`] names. While it is
    /// not zero, a sibling task that replaces the slot would free the value under
    /// the call. So a task of a group keeps its core ([`Ctx::keeps_its_core`]), no
    /// handler of `Core\Signal` runs, and no debugger stops at a poll.
    ///
    /// **What it spends:** one word per context.
    lent_call: u64,
    /// The generators whose last reference went while the hold was on, each
    /// with one reference this list owns, in the order they were released.
    /// The end of the hold releases them ([`crate::object::end_release_hold`]).
    /// A context that ends with a hold on drops the list and runs nothing:
    /// each generator is still on its live list, and the sweep frees it.
    ///
    /// **What it spends:** four words per context, and one heap block while a
    /// hold that met a suspended generator is on.
    pub(crate) held_generators: Vec<*mut crate::object::ObjHeader>,
    /// This context's step in progress ([`Ctx::set_step`]).
    step: Option<Step>,
    /// The value the step's frame returned, until the next stop takes it.
    returned: Option<Returned>,
    /// Whether this context is running its tree's stop handler, so a poll
    /// inside the handler does not stop it again ([`Ctx::run_debug_stop`]).
    debug_stopping: bool,
    /// Whether [`nvs_debug_throw`] has already run the stop handler for the
    /// pending exception. A new exception clears it, so one exception stops
    /// once while it travels through every frame.
    throw_reported: bool,
    /// The state this request tree shares — the safepoint word [`Self::safepoint`]
    /// names, and the counters a member of the tree running on another core
    /// charges into. [`TreeState`] owns what it holds and what it costs.
    ///
    /// Cold, and below `statics` for [`Self::memory_base`]'s reason: compiled
    /// code loads the address above and never this field, and the hot line is
    /// an arrangement this crate's tests pin by offset.
    ///
    /// **Shared with every context in the request tree.**
    /// `rule:security/isolate-shares-nothing` gives a tree one ceiling to
    /// divide, so it gives it one word to be stopped by and one pair to be
    /// counted in: a child built after a flag was raised must not be born clean,
    /// and the raiser holds the root and has no registry of live children to
    /// walk. [`Self::child`] and [`Self::isolate`] therefore clone the handle
    /// rather than copy what it holds, through [`Self::share_safepoint_with`] —
    /// the one place the handle and the address are written together, which
    /// [`Self::join_tree`] is across a thread boundary.
    tree: std::sync::Arc<TreeState>,
    /// Whether this context has been cancelled, which [`Self::cancel`] is the
    /// only writer of.
    ///
    /// Per context rather than a bit in the word above, because the word is the
    /// whole tree's and a cancellation is one context's: a task cancelled by
    /// its group has not stopped the request that spawned it, and the group
    /// runner asks each child this to tell one that *failed* from one that was
    /// stopped.
    ///
    /// It needs no poll to be delivered, which is why nothing is lost by
    /// keeping it out of the word compiled code reads. [`Self::cancel`] takes
    /// `&mut self`, so the only party that can raise it is one holding
    /// exclusive access — and the thread running this context holds that for as
    /// long as it runs, so a cancellation is always handed to a frame that is
    /// parked or to the frame that asked for it, and that frame is the one that
    /// stops.
    cancelled: bool,
    /// The process status `exit`/`exit(n)` named, `0` until one runs.
    ///
    /// Cold: written once by `nvs_exit` on the way out, read once at the
    /// request boundary. It sits beside [`Self::pending`] rather than inside
    /// it because an `exit` is not a failure and carries no message — see
    /// [`crate::EXITED`] for why it is its own status.
    exit_code: i64,
    /// The thread's live-byte balance when this context was made — the zero
    /// point [`Self::memory_used`] measures this request's own allocation
    /// from. [`crate::budget`] owns why the counter is kept per *thread* and
    /// read per *request*, and what maintaining it costs.
    ///
    /// **Cold, and here rather than beside the stack limit it reads like.**
    /// Compiled code never loads it: the hot words at the top are an
    /// arrangement this crate's tests pin by offset, so a field added among
    /// them moves `statics` and fails them. Nothing below `statics` has that
    /// constraint.
    memory_base: isize,
    /// The high-water mark this context displaced when it rebased
    /// [`crate::budget::peak_bytes`] to its own baseline, republished as the
    /// larger of the two when it drops.
    /// `rule:observability/a-memory-peak-is-recorded-not-asked-for` owns why a
    /// nested context saves and restores rather than clobbering: an isolate
    /// that allocated little would otherwise erase the peak of the request that
    /// spawned it. Cold, and beside [`Self::memory_base`] for that field's own
    /// reason.
    memory_peak_saved: isize,
    /// The mark [`crate::budget::peak_bytes`] stood at when a lowered ceiling
    /// found the request already past it, or `isize::MIN` when no ceiling did.
    ///
    /// A breach reports the mark since the ceiling it crossed was set
    /// ([`Self::memory_held`]), so that lowering restarts the mark at the live
    /// balance. [`Self::memory_peak`] still reports the whole request's peak,
    /// and this field is where it keeps the part before the restart. Cold, and
    /// beside its twin for [`Self::memory_base`]'s reason.
    memory_peak_before_lowering: isize,
    /// The allocator threshold this context displaced when it armed its own,
    /// armed again as it drops.
    ///
    /// [`Self::memory_peak_saved`]'s arrangement applied to
    /// [`crate::budget::armed_ceiling`], and for a sharper reason: the thread's
    /// armed pair names a word by address, so a context that took the arming
    /// and did not give it back would leave the allocator publishing into a
    /// request that has ended. Restoring here is what keeps the armed address
    /// one a live context holds — [`crate::budget::arm`] states the obligation
    /// this field discharges. Cold, and beside its twin for that field's own
    /// reason.
    memory_ceiling_saved: crate::budget::Armed,
    /// The refused allocation the thread was already carrying when this
    /// context took the arming, if any, handed back as it drops.
    ///
    /// [`Self::memory_ceiling_saved`]'s arrangement applied to the verdict that
    /// travels with the threshold. A refusal is recorded per thread because the
    /// allocators that hit one hold no `Ctx` to record it on, and this field is
    /// what confines it to the request it belongs to: a request born on a
    /// worker whose last request was refused starts clear, and an isolate gives
    /// its parent's answer back rather than the one it was stopped by.
    memory_refused_saved: Option<crate::budget::Refusal>,
    /// Whether the two fields above hold this context's *own* arming and
    /// refusal rather than what it displaced: set by [`Self::leave_this_stack`]
    /// and cleared by [`Self::arm_on_this_stack`]. A context dropped in between
    /// was never run, so it was never armed on any stack, and its drop leaves
    /// the thread as it is. Arming its own word there would name a word the
    /// rest of the drop frees.
    memory_off_stack: bool,
    /// Where [`Self::new`] made this context and what it allocated, until a
    /// spawn hands those bytes to the context's own tree
    /// ([`Self::hand_over_its_making`]). `None` where it was made on no
    /// tree's turn, and after the hand-over.
    ///
    /// **What it spends:** four words per context.
    made: Option<limits::Made>,
    /// The tree's output count when this context joined it — the zero point
    /// [`Self::output_used`] measures this context's own writing from.
    output_base: usize,
    /// The output count of a member placed on a core other than its root's,
    /// shared with every context it makes there, or `None` on the root's core,
    /// where [`TreeState::written`] is the count. The far core cannot add to
    /// that one without a race, so [`TreeShare`] publishes this one.
    ///
    /// **What it spends:** one word per context, and one allocation per member
    /// placed on another core.
    placed_output: Option<std::rc::Rc<std::cell::Cell<usize>>>,
    /// Whether this context runs on the core its request tree's root runs on,
    /// which is every context of a tree that has placed no child elsewhere.
    ///
    /// What it decides is one branch in [`Self::memory_used`] and
    /// [`Self::output_used`]: a context on the root's core adds the tree's
    /// off-core counters to its thread-local share, and one off it adds nothing,
    /// because its own thread's balance already holds every context beneath it
    /// there. [`Self::join_tree`] is the only writer and
    /// [`Self::share_safepoint_with`] carries the answer down.
    on_root_core: bool,
    /// Whether this context marked its tree as a connection's between requests
    /// ([`Self::between_requests`]), so [`Self::reroot`] and its drop count the
    /// tree as a request's again. Only a connection's context sets it.
    idles_tree: bool,
    /// What this connection held between requests as its last request started
    /// ([`Self::reroot`]), in bytes. [`Self::between_requests`] carries it into
    /// the fresh tree it waits on where after-response work keeps the old one,
    /// so `hyper`'s buffers are set aside as idle there too. `0` on every
    /// context that is not a connection's.
    connection_held: isize,
    /// Whether this context states its request tree's CPU ceiling, which is
    /// every context until it joins another's tree, and the served request's
    /// own isolate after it does.
    ///
    /// What it decides is who writes [`TreeState::cpu_limit`]: a tree is charged
    /// against one CPU ceiling and that ceiling is the request's
    /// (`rule:security/isolate-budget-is-the-trees`), so a child that narrows
    /// its own `[limits] cpu_time` moves its own number and leaves the tree's
    /// where the request put it. [`Self::share_safepoint_with`] and
    /// [`Self::join_tree`] clear it, and [`Self::take_tree_cpu_limit`] sets it
    /// on the isolate a served request runs in.
    tree_root: bool,
    /// The kind of run the constructor or the host stored, which
    /// [`Self::run_kind`] reads only after it has ruled out a request and a
    /// connection. **What it spends:** one byte, beside the flags above.
    run_kind: RunKind,
    /// What this context has already published into its tree's off-core
    /// counters, or `None` for one that publishes nothing — which is every
    /// context on the root's core and every descendant of a member off it.
    ///
    /// `Some` is the whole of what makes a context a *publisher*, so an
    /// ordinary request pays one predictable branch per poll and no atomic.
    /// [`Self::publish_off_core`] is the step and [`TreeShare`] the pair.
    tree_share: Option<TreeShare>,
    /// `[limits] memory` as a byte count, or `0` for a request under no cap —
    /// `rule:errors/on-limit`'s
    /// first resource limit. A configuration that writes none gives
    /// [`nvs_config::defaults::LIMITS_MEMORY`], so `0` is a `false` the operator wrote
    /// or a context with no configuration.
    ///
    /// **Cached, not re-derived.** The value on disk is a string with a suffix
    /// (`"256M"`), and parsing one per poll would put a string parse on the
    /// path a runaway loop is stopped from. So it is resolved whenever the
    /// request's configuration changes — [`Self::set_config`] at start, and
    /// [`Self::refresh_limits`] after `Core\Config::set` or `::restore` moves
    /// the overlay — and read as a bare integer everywhere else.
    memory_limit: usize,
    /// `[limits] max_output` as a byte count, or `0` for a request under no cap
    /// — the response-size ceiling beside the memory one, cached for
    /// [`Self::memory_limit`]'s reason.
    ///
    /// **No reserved slice, unlike its siblings.**
    /// `rule:errors/on-limit` carves
    /// one out of `memory` and one out of `cpu_time` because a tier-1 handler
    /// cannot run without allocating and cannot run without taking time. It can
    /// run without writing, and nothing refuses a write in the first place —
    /// [`Self::write_output`] raises [`SafepointFlags::OUTPUT_LIMIT`] at the
    /// write that crosses it, and the stop is the safepoint poll's. So there is
    /// no `fatal_reserve_output` for
    /// [`Self::refresh_limits`] to carve, and this one field is the whole of
    /// what the directive becomes.
    ///
    /// **Read twice, in two units.** [`Self::output_limit`] reads it as the
    /// running total above; [`Self::intake_limit`] reads the same number as the
    /// ceiling on one buffer a `Core` member fills from outside the request,
    /// which is what `rule:core-classes/process-run` reuses rather than adding a
    /// second directive. Those two readings fail differently and that method's
    /// doc owns why.
    ///
    /// **What it spends:** one word per request.
    output_limit: usize,
    /// `rule:errors/on-limit`'s
    /// tier-1 handler: the callable `Core\Fatal::onLimit` registered, owned, or
    /// `null` for a request that registered none.
    ///
    /// **Here, beside the ceiling, because this is where the breach is asked.**
    /// The rule makes the registration request-local and puts it next to the pending
    /// slot for the reason this field is a field at all: it dies with the
    /// request, exactly as `rule:statements/static-is-a-member-modifier`
    /// and `rule:statements/no-host-populated-variables` require of
    /// everything a request holds, so there is no process-wide table for a
    /// second request to inherit one from.
    ///
    /// Cold: nothing loads it inline, and only the slow path that has already
    /// decided a limit was breached reads it.
    ///
    /// **What it spends:** two words per request, and one reference to the
    /// callable for a request that registers one — O(in-flight requests), per
    /// `rule:programs/memory-priority`.
    limit_handler: Value,
    /// The first limit that stopped this request — [`Ctx::limit_reached`].
    /// One word per request.
    limit_reached: Option<Limit>,
    /// Whether a member's boundary contained a panic in this request — [`Ctx::panicked`].
    /// One byte per request, in the padding beside [`Self::limit_reached`].
    panicked: bool,
    /// `rule:errors/on-limit`'s
    /// reserved slice, in bytes: what [`Ctx::memory_limit`] was *reduced by* so
    /// that the tier-1 handler has somewhere to run once ordinary execution has
    /// spent everything it may.
    ///
    /// Carved at request start rather than found later, because the point of a
    /// reserve is that nothing else could have taken it. Cold in the same way
    /// the handler slot above is: only the slow path that has already decided a
    /// limit was breached reads it.
    ///
    /// **What it spends:** nothing beyond a word per request — the bytes
    /// themselves are the operator's own `[limits] memory`, moved from one side
    /// of the ceiling to the other, so a request's total is unchanged.
    fatal_reserve: usize,
    /// `[limits] cpu_time` in nanoseconds, or `0` for a request under no cap —
    /// `rule:errors/on-limit`'s
    /// second resource limit, cached for [`Self::memory_limit`]'s reason. A
    /// configuration that writes none gives server work
    /// [`nvs_config::defaults::LIMITS_CPU_TIME`] and a CLI program or a test no cap.
    ///
    /// **What measures it is the request thread's own CPU clock, and never the
    /// wall clock [`Self::deadline`] is written from.** The two are different
    /// directives — `[limits] wall_time` is the other one — and they answer
    /// different questions: wall time bounds how long a client waits, and CPU
    /// time bounds how much of this machine one request may burn. Charging a
    /// request for the time it spent descheduled or blocked on a socket would
    /// make a runaway loop and a slow database indistinguishable, and the
    /// limits `rule:errors/on-limit` reports exist to stop the first without touching the second.
    ///
    /// **The sampling is the host's, not this crate's.** A thread-per-core host
    /// runs many requests in one process, so the clock has to be per-thread
    /// (`CLOCK_THREAD_CPUTIME_ID` on Unix, `GetThreadTimes` on Windows) rather
    /// than per-process, and reading another thread's is a platform call
    /// `nvs-runtime` has no dependency to make. So the split is the one
    /// [`Self::deadline`] already uses: this crate holds the ceiling and the
    /// flag, and `nvs_host::watchdog` samples every request a thread has
    /// published and raises [`SafepointFlags::CPU_LIMIT`] when the clock passes
    /// it. [`nvs_safepoint`]'s CPU branch says which requests are published.
    ///
    /// **What it spends:** one word per request.
    cpu_limit: u64,
    /// The nanoseconds carved out of [`Self::cpu_limit`] and left for the tier-1
    /// handler — [`Self::fatal_reserve`]'s other half, and the same slice.
    ///
    /// Held rather than re-derived for the reason its sibling is: the number is
    /// read once by [`Self::refresh_limits`] and then only by the slow path that
    /// has already decided a limit was breached.
    ///
    /// **What it spends:** one word per request. The time itself is the
    /// operator's own `[limits] cpu_time`, moved from one side of the ceiling to
    /// the other, so a request's total is unchanged.
    fatal_reserve_time: u64,
    /// Whether the limit handler is running with its CPU slice open: from
    /// where [`Self::run_limit_handler`] widens [`Self::cpu_limit`] to where it
    /// puts the ordinary ceiling back. The poll reads it only when
    /// [`SafepointFlags::CPU_LIMIT`] is raised ([`Self::in_cpu_slice`]).
    ///
    /// **What it spends:** one byte per request.
    cpu_slice_open: bool,
    /// Takes ownership of the callable `Core\Fatal::onUncaughtThrow` registered
    /// — `rule:errors/on-uncaught-throw`'s
    /// tier 2, and the second handler slot beside [`Self::limit_handler`].
    ///
    /// **Nothing is reserved for it, and that is the rule's own decision**: a throw
    /// that reached the root means execution was healthy up to the moment it
    /// was raised, so the request's ordinary remaining budget is what this
    /// handler runs under. The two words [`Self::fatal_reserve`] and
    /// [`Self::fatal_reserve_time`] hold for tier 1 have no twin here, and
    /// [`Self::run_uncaught_handler`] widens no ceiling on the way in.
    ///
    /// Request-local for [`Self::limit_handler`]'s reason, and released in the
    /// same place for it: the request ending is the only unregistration.
    ///
    /// **What it spends:** one word per request, and one reference to the
    /// callable for a request that registers one — O(in-flight requests), per
    /// `rule:programs/memory-priority`.
    uncaught_handler: Value,
    /// Takes ownership of the callable `Core\Signal::onShutdown` registered —
    /// what this request runs when the process is asked to stop.
    ///
    /// The third handler slot, and the one whose *firing* is not a failure:
    /// [`Self::run_shutdown_handler`] widens no ceiling and returns the request
    /// to what it was doing, because a drain asks a request to finish rather
    /// than stops it ([`crate::drain`]).
    ///
    /// Request-local for [`Self::limit_handler`]'s reason, and released in the
    /// same place for it: the request ending is the only unregistration. That a
    /// process-wide event is answered by a per-request slot is the point —
    /// `rule:security/no-cross-request-state` leaves no table for a second
    /// request to inherit a handler from, so the delivery raises a flag on each
    /// running request and each of them runs its own handler or none.
    ///
    /// **What it spends:** one word per request, and one reference to the
    /// callable for a request that registers one — O(in-flight requests), per
    /// `rule:programs/memory-priority`.
    shutdown_handler: Value,
    /// `rule:observability/script-on-exit`
    /// 's end-of-script queue, in registration order — what
    /// `Core\Script::onExit` appends to and [`Self::run_exit_hooks`] drains
    /// once, as the last user code of the script.
    ///
    /// **A queue rather than a slot**, which is the one way it differs from the
    /// handlers above it: a hook does not replace the hook before it, so
    /// registering twice registers twice and the rule's FIFO order is this vec's
    /// order. A hook registered *by* a hook joins the tail of the same drain,
    /// which is why [`Self::run_exit_hooks`] walks by index rather than
    /// draining the vec it is iterating.
    ///
    /// Request-local for [`Self::limit_handler`]'s reason, and released in the
    /// same place for it: a script stopped by a `FATAL` reaches [`Drop`] with
    /// its queue unrun, exactly as its deferred work does, because
    /// `rule:observability/a-fatal-and-a-cancellation-run-no-exit-hook` says a
    /// limit breach runs none of it.
    ///
    /// **What it spends:** one reference per registration, plus whatever each
    /// hook captured, held from the registration to the end of the script —
    /// per request, O(registrations), which is the spend `rule:observability/script-on-exit` states
    /// and `rule:programs/memory-priority` asks
    /// for.
    exit_hooks: Vec<Value>,
    /// Whether [`Self::run_exit_hooks`] has already run — `rule:observability/three-endings-fire-the-exit-queue`'s "the
    /// queue runs once, at most once per script".
    ///
    /// A flag rather than "the vec is empty": a hook that registers a hook
    /// empties neither, and an ending that ran an empty queue has still had its
    /// one drain.
    exit_hooks_drained: bool,
    /// The ABI status the isolate's program answered with, where it recorded
    /// one — `None` for a program that ran to its end, and for one written in
    /// Rust, which records nothing.
    ///
    /// [`crate::script::Program`] answers a [`crate::Value`] and no status, so
    /// an ending that leaves nothing else behind is invisible to the classifier
    /// on the other side of the boundary: a [`crate::THROWN`] leaves
    /// [`Self::pending`], but a [`crate::EXITED`] leaves only
    /// [`Self::exit_code`], and `0` is what that reads both for `exit(0)` and
    /// for a script that never called `exit`. Recording the status is what lets
    /// one classifier tell every ending apart, which is what
    /// `rule:observability/three-endings-fire-the-exit-queue`'s table is read
    /// against. Four bytes per request, in the word
    /// [`Self::exit_hooks_drained`] is already holding.
    ending: Option<i32>,
    /// How the exit queue is drained when the program that registered a hook
    /// ends — `rule:observability/script-on-exit`'s routing half, travelling
    /// **on the context** rather than being reached for at the end.
    ///
    /// It travels for the reason `Session::write_back` does: the report each
    /// hook is handed is a `Core` instance, so only `nvs-stdlib` can build one,
    /// while the two places a program ends are `nvs-host`'s isolate teardown
    /// and `nvs run`'s root task. `nvs-stdlib` already depends on `nvs-host`,
    /// so that edge cannot run the other way; this crate is the one all three
    /// rest on, so the seam is inverted through it and `Core\Script::onExit` —
    /// the one member that registers anything — fills the pointer.
    ///
    /// `None` until a hook is registered, so a script that registers none costs
    /// one word and no call.
    exit_drain: Option<ExitDrain>,
    /// How deep a chain of `spawn script` may nest — `[limits] max_script_depth`,
    /// [`Self::DEFAULT_MAX_SCRIPT_DEPTH`] where nothing states one, and `0`
    /// (no ceiling) only where an operator wrote `false`.
    ///
    /// **A written `0` takes the default here, and so does a malformed value.**
    /// A recursion of isolates left unbounded does not run on forever, it
    /// exhausts the tree's heap, so no ceiling would mean the breach is reported
    /// as an out-of-memory — the confusion `rule:security/isolate-budget-is-the-trees`
    /// has this directive remove. Its siblings read malformed as no cap; on is
    /// the safe direction for a net.
    ///
    /// **Counting the depth is the host's, not this crate's**, the same split
    /// [`Self::cpu_limit`] describes for the clock: `nvs-runtime` has no isolate
    /// to number, so it holds the ceiling and `nvs_host::Isolate` compares its
    /// own depth against it.
    ///
    /// **What it spends:** one word per request.
    max_script_depth: u32,
    /// What the spawn that made this context decided it may spend, or `None`
    /// for a context no spawn made. [`Self::refresh_limits`] clamps every
    /// ceiling it reads to it, so no `Core\Config` call in a spawned script
    /// raises a ceiling above what its tree had left
    /// (`rule:security/isolate-budget-is-the-trees`). `Self::hold_to_tree` is
    /// its one writer.
    ///
    /// **What it spends:** four words per request.
    spawn_clamp: Option<isolate::SpawnClamp>,
    /// How many `spawn script` boundaries stand between this context and the
    /// request that started the tree — `0` for the request itself, and one more
    /// for each isolate beneath it ([`Self::isolate`] is where it is counted).
    ///
    /// Held here rather than on `nvs_host::Isolate` because the depth has to
    /// survive the crossing, and a [`Ctx`] is the only thing that does: an
    /// isolate is built, run and dropped, while its context is what its own
    /// children are built from. That is also why the ceiling beside it is not
    /// re-read from the configuration by [`Self::isolate`] — see that
    /// constructor.
    ///
    /// **What it spends:** one word per request, and one per in-flight isolate.
    script_depth: u32,
    /// The place this context takes in its tree's count of running child
    /// isolates, or `None` for a context that is not one — [`Self::claim_task`]
    /// makes it, `nvs_host::Isolate` hands it to the child, and dropping this
    /// context gives it back.
    ///
    /// **What it spends:** one pointer per context.
    task_slot: Option<TaskSlot>,
    /// `rule:concurrency/after-response-outlives-the-connection`
    /// 's after-response work, in registration order — `None` once the
    /// queue has been drained, which is the encoding of
    /// [`crate::deferred::DeferError::Sealed`].
    ///
    /// Request-local for [`Self::limit_handler`]'s reason, and the one thing
    /// that makes the rule's "memory, CPU and tasks stay charged to the request
    /// tree" true by construction rather than by remembering to: the
    /// registrations are the request's, so the request ending is what releases
    /// them. [`mod@crate::deferred`] is the one home for when the queue runs
    /// and why the cap beside it counts trees.
    ///
    /// **What it spends:** four words per request, and two words plus one
    /// callable reference per registration — no allocation at all for a request
    /// that defers nothing.
    deferred: Option<Vec<crate::deferred::Deferred>>,
    /// Whether this tree is one of the ones this core is counting against
    /// `[deferred] max_concurrent` (`rule:concurrency/deferred-is-bounded-by-two-directives`).
    ///
    /// A flag rather than a reading of the queue above, because the two say
    /// different things at the one moment that matters: the drain takes the
    /// queue at its start and the slot is not given back until its end, so a
    /// tree running its last registration has an empty queue and is still very
    /// much being held. [`mod@crate::deferred`] owns what the count means.
    ///
    /// **What it spends:** one word per request.
    holds_deferred_slot: bool,
    /// `rule:core-classes/html-later`'s slots, or `None` for a request that
    /// never called `Core\Html::later`. [`mod@crate::later`] owns when they run.
    ///
    /// **What it spends:** one word per request, and the slots themselves only
    /// for a request that registers one.
    pub(crate) later: Option<Box<crate::later::Slots>>,
    /// Whether this context runs a `Core\Html::later` slot, or a task inside
    /// one, where the response head is closed (`rule:core-classes/html-later`).
    /// Set by [`mod@crate::later`] and copied by [`Ctx::child`]; read by every
    /// `Core` member that changes the head, through [`Ctx::in_later_slot`].
    ///
    /// **What it spends:** one byte per context.
    pub(crate) in_later: bool,
    /// Whether this context runs `Core\Task::runAfterResponse` work, or a task
    /// inside it, where the response is already sent
    /// (`rule:concurrency/deferred-work-cannot-write-the-response`). Set by
    /// [`mod@crate::deferred`] and copied by [`Ctx::child`]; read by every
    /// `Core` member that changes the response, through
    /// [`Ctx::in_deferred_work`].
    ///
    /// **What it spends:** one byte per context.
    pub(crate) in_deferred: bool,
    /// Whether this context runs a `Core\Task` child task, set by
    /// [`Ctx::child`] alone. [`Ctx::end_abandoned_children`] reads it to say
    /// that the task ended, not the program.
    ///
    /// **What it spends:** one byte per context.
    pub(crate) task_child: bool,
    /// Whether this request's own frame has returned, so its main script is
    /// over and `Core\Response::sendSlotted()` throws. Set by
    /// [`crate::later::run_later`] and copied by [`Ctx::child`], so a slot and
    /// after-response work both read it.
    ///
    /// **What it spends:** one byte per context.
    pub(crate) main_ended: bool,
    /// Whether `Core\Response::sendSlotted()` was called on this context. A route
    /// declared `slotted: true` is read off the match instead, and
    /// [`Ctx::is_slotted`] answers both.
    ///
    /// **What it spends:** one byte per context.
    pub(crate) slotted: bool,
    /// What is behind a pending `THROWN` or `FATAL` status — see [`Pending`]
    /// for why one field carries both shapes rather than two sitting beside
    /// each other.
    pending: Option<Pending>,
    /// Whether the innermost frame of [`Self::pending`]'s backtrace is the one
    /// the raise rendered from its own site, rather than one a compiled frame
    /// pushed — [`Ctx::raise_sited`] sets it and [`Ctx::push_frame`] spends it,
    /// and between them they are why a frame the throw unwinds out of is named
    /// once rather than twice.
    ///
    /// **What it spends:** one word per request.
    site_frame_pending: bool,
    /// Whether [`Self::pending`] is behind a `FATAL` rather than a `THROWN`.
    /// [`Ctx::set_pending_fatal`] and [`Ctx::mark_pending_fatal`] set it, and
    /// recording or taking any other failure clears it.
    ///
    /// Everywhere else the returned status says which tier a failure is. This
    /// is for the one seam with no status to return: a [`crate::host::Job`]
    /// answers a value, so a child that stopped on a limit says so here, and
    /// [`Ctx::take_fatal`] is how its group stops the caller with the same
    /// `FATAL` rather than handing it a throw a `catch` would see
    /// (`rule:errors/on-limit`).
    ///
    /// **What it spends:** one word per request.
    pending_fatal: bool,
    /// Where `echo` writes.
    output: OutputSink,
    /// Where a **diagnostic** writes — `rule:errors/debug-dump`'s destination for a CLI
    /// `Core\Debug::dump`, and every log record's when `[log] target` names nothing
    /// ([`Self::write_log_record`]).
    ///
    /// A second sink rather than another [`OutputSink`] variant, because the
    /// two channels differ in *where they go* and not in what is written to
    /// them: a request may capture its output ([`Self::captures`]) without
    /// capturing its diagnostics, and a dump must reach the developer whether
    /// or not a `Core\Out::capture` is in force. [`Self::write_diagnostic`] is
    /// therefore deliberately not routed through the capture stack.
    ///
    /// [`OutputSink::Stderr`] for every context by default, including a
    /// buffered one: a test that wants to *read* a dump asks for
    /// [`Self::set_diagnostic_sink`] explicitly, so a test that does not is
    /// never quietly swallowing one.
    diagnostic: OutputSink,
    /// Where `[log] target` sends a record — [`Self::write_log_record`]'s
    /// destination, resolved from the directive on first use and held here
    /// because [`OutputSink::File`] is stateful: the rotation bound is counted
    /// against a handle, so re-deriving the sink per record would re-open the
    /// file per record and count nothing.
    ///
    /// **What it spends:** one discriminant per context while the directive is
    /// unset, and one `LogFile` handle for a context that writes to a configured
    /// file; the file itself is shared by every context naming the same path.
    /// Nothing is O(records).
    log: LogTarget,
    /// The quietest level `[log] level` writes — [`Self::write_log_record`]'s
    /// floor, resolved beside [`Self::log`] on the same first use because one
    /// call reads both directives and a second "have I read it yet" flag would
    /// be a second thing to keep in step with it.
    ///
    /// **What it spends:** one discriminant per context, and nothing per
    /// record beyond the comparison. [`Level::Debug`] is every level, so a
    /// context whose configuration names none writes what it was handed.
    log_minimum: Level,
    /// Which of `rule:errors/renderings`'s two renderings the target emits — resolved on
    /// the same first use as the two above, for the same reason, and read at
    /// every record [`Self::write_log_record`] does not drop.
    ///
    /// **What it spends:** one discriminant per context, and one `String` per
    /// written record, which is the allocation the caller made when it rendered
    /// for itself.
    log_format: LogFormat,
    /// `rule:routing/an-absolute-link-takes-a-configured-origin`
    /// 's configured origin: the scheme and authority
    /// `Core\Router::urlAbsolute` puts in front of a link, with no trailing
    /// `/`.
    ///
    /// **Configured, never sniffed.** The rule refuses `Host` and
    /// `X-Forwarded-Host` outright, which is why this is written *before* the
    /// request runs and nothing during it can move it — `nvs run` reads
    /// `nvs.toml`'s `[[app]] origin` today, and the mount that accepted the
    /// request will write it once there is a server, since
    /// `rule:http-server/a-mount-table-expands-at-boot`
    /// makes a mount's own origin win over the application's. `None` is a
    /// unit that resolves neither, and the link helper throws rather than
    /// answering with an empty authority in it.
    ///
    /// **What it spends:** two words per context, plus the origin's own bytes
    /// and two counts once per request — tens of bytes, not thousands — and
    /// nothing at all for a program that configures none. A task or an isolate
    /// shares the request's string through the `Arc`, at one atomic increment
    /// each, and copies no bytes.
    origin: Option<std::sync::Arc<str>>,
    /// Where each link to another module goes from the mount this request
    /// came through (`rule:routing/a-link-reaches-another-module`), or `None`
    /// where the door wrote none. Written before the request runs, like
    /// [`Self::origin`].
    ///
    /// **What it spends:** one word per request and one `Arc` count. The
    /// table itself is the mount row's, shared by every request of the row.
    module_links: Option<std::sync::Arc<nvs_config::mount::Links>>,
    /// `rule:config/the-config-is-an-immutable-snapshot`
    /// 's configuration, as this request sees it: the snapshot it cloned at
    /// start and the copy-on-write overlay `Core\Config::set` writes over it.
    ///
    /// **The clone happens once, here, and never per read.** `nvs run` builds
    /// the snapshot before the program starts and hands it over with
    /// [`Self::set_config`]; every `Core\Config` member then reads this field.
    /// A reload landing mid-request replaces what `Current::load` would hand
    /// out next and cannot touch the `Arc` this one already holds, which is the
    /// whole of the rule's "reads from that clone for its whole life".
    ///
    /// `None` is a context nobody configured — every test context, and any
    /// caller that has not built a snapshot. The members answer as they do for
    /// a directive nothing set, rather than throwing: an unconfigured host is
    /// `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults` step 3's shipped defaults and not an error.
    ///
    /// **What it spends:** one `Arc` clone per request, plus a `String` pair
    /// per key that request actually set. O(in-flight requests), per
    /// `rule:programs/memory-priority` — the tree
    /// itself is shared and is charged to the snapshot, not to the request.
    config: Option<nvs_config::Request>,
    /// The capabilities a spawn site's `grants:` left this context able to ask
    /// for, and `None` for one no spawn narrowed —
    /// `rule:security/isolate-shares-nothing`.
    ///
    /// A whitelist laid **over** [`Self::config`] rather than an edit of it, and
    /// that is the direction the option is defined in: a grant is a list and not
    /// a quantity, so narrowing it is an intersection with what the parent
    /// already held, and a name the parent lacks stays lacking because the
    /// overlay below is still asked. It is inherited by everything this context
    /// spawns ([`Ctx::isolate`]), so a second `grants:` deeper in the tree can
    /// only shorten the list again.
    ///
    /// An [`Arc`](std::sync::Arc) because it crosses to the core a placed child
    /// runs on ([`crate::ctx::PlacedIsolate`]) and is read on every capability
    /// question either side. **What it spends**
    /// (`rule:programs/memory-priority`): one allocation per spawn that wrote
    /// `grants:`, shared by every descendant of that child.
    grant_filter: Option<std::sync::Arc<[nvs_config::capability::Cap]>>,
    /// The own-file word of the `Core\IO` read running now, and `0` outside
    /// one ([`Ctx::with_own_file`]). A read door passes `fs.read` for the one
    /// path whose [`nvs_config::capability::own_file_word`] it is.
    own_file: i64,
    /// This request's place in a distributed trace —
    /// `rule:observability/a-trace-id-exists-for-every-request`, whose id
    /// is Novis's only request identifier.
    ///
    /// **Not [`Self::trace`]**, which is `rule:testing/debug-probes`'s per-call-site event list;
    /// [`crate::trace_context`]'s module doc opens on why the two are separate
    /// and what each is for.
    ///
    /// Drawn eagerly in [`Self::new`] rather than on first ask, because
    /// `rule:observability/a-trace-id-exists-for-every-request` has
    /// an id exist for every request whatever the sampling decision — a lazy one
    /// would be the same id in the end and a second place for two readers to
    /// disagree about whether there is one at all. A request that arrived with a
    /// `traceparent` gets [`Self::set_trace_context`] before it runs, exactly as
    /// [`Self::config`] does.
    ///
    /// **What it spends:** 25 bytes per request and one CSPRNG draw.
    trace_context: crate::trace_context::TraceContext,
    /// `rule:tooling/commands-are-compiled`'s
    /// command table, or `None` for a program that declared no `#[Command]` —
    /// [`crate::commands`] owns why the rows cross into the runtime at all and
    /// why both absences answer alike.
    ///
    /// **Isolate configuration, written before the program runs**, exactly as
    /// [`Self::origin`] and [`Self::config`] are: the table is a compile
    /// product, so re-reading it mid-request could only ever produce the same
    /// answer or a wrong one.
    ///
    /// **What it spends:** one `Arc` clone per request; the rows themselves are
    /// shared and charged to whoever compiled them.
    commands: Option<std::sync::Arc<crate::commands::CommandTable>>,
    /// `rule:routing/matched-once-before-the-handler`
    /// 's route table, as the compiler built it — what the door matched this
    /// request against, and what `Core\Router`'s own members ask a second
    /// question of.
    ///
    /// The table, and never this request's *match*: that is a fact about the
    /// request and lives on [`Inbound`], because the rule is that it is taken
    /// once before any application code and travels from there.
    ///
    /// Written before the program runs and never rewritten, on
    /// [`Self::commands`]' argument exactly — and `None` is a program that
    /// declared no `#[Route]`, which is `rule:routing/table-is-opt-in`'s opt-in rule as a member
    /// sees it.
    ///
    /// **What it spends:** one `Arc` clone per request; the rows themselves are
    /// shared and charged to whoever compiled them.
    routes: Option<std::sync::Arc<crate::routes::Routes>>,
    /// The extension set this context's unit was compiled against, which only the
    /// extension host that set it can read back ([`Ctx::set_unit_extensions`]).
    ///
    /// It goes wherever the unit's own code goes, as [`Self::routes`] does: compiled
    /// code reads a result by the type this set declared, so a call has to reach a
    /// component with that signature, whatever a reload loaded since.
    ///
    /// **What it spends:** one fat pointer per context, and one `Arc` clone for a unit
    /// that calls an `[[extension]]` class.
    unit_extensions: Option<ExtensionHost>,
    /// The process argument vector past the program itself — what
    /// `rule:tooling/commands-are-compiled`'s
    /// `Core\Command::run` matches against the table above, and what
    /// `rule:core-classes/cli-arguments`'
    /// `Core\Cli::arguments` will hand back unchanged.
    ///
    /// **Isolate configuration, written before the program runs**, for
    /// [`Self::commands`]'s reason and one more: a command line is a fact about
    /// how this process was started, so a request served over HTTP has none and
    /// gets the empty vector rather than the launcher's own words.
    ///
    /// **What it spends:** one `String` per word a `nvs run` was given, and one
    /// empty `Vec` — no allocation — for every context nobody wrote one onto,
    /// which is every served request. O(in-flight requests), per
    /// `rule:programs/memory-priority`.
    arguments: Vec<String>,
    /// The standard input of a `Core\Test::run` child, read from its start
    /// (`rule:testing/a-test-runs-a-command`). `Some` on that child alone, even
    /// where the run gave no input, so it is also how [`crate::inproc::run`]
    /// knows a context is already inside a run.
    ///
    /// **What it spends:** one pointer on every context, and the run's input
    /// on the child of a run, freed with it.
    run_input: Option<Box<std::io::Cursor<Vec<u8>>>>,
    /// The name the shell knows this program by — what
    /// `rule:tooling/commands-are-compiled`'s
    /// `Core\Command::completions` registers its script against. See
    /// [`Self::program_name`] for which name that is, which is the whole of
    /// what the member can be wrong about.
    ///
    /// **Isolate configuration, written before the program runs**, for
    /// [`Self::arguments`]'s two reasons — and it is separate from that vector
    /// rather than a zeroth word of it, because the two do not always come from
    /// the same place: a bundled program's name is its executable's while its
    /// words are everything past that executable.
    ///
    /// **What it spends:** one short `String` per `nvs run`, and one empty
    /// `String` — no allocation — for every context nobody wrote one onto.
    /// O(in-flight requests), per
    /// `rule:programs/memory-priority`.
    program_name: String,
    /// The identity of the whole program this context runs — what
    /// `rule:programs/no-runtime-autoload`'s
    /// `Core\Program::id()` answers, as 64 lowercase hex characters, or `None`
    /// for a context no host wrote one onto.
    ///
    /// **Written before the program runs and never during it**, like every
    /// other value in `ctx/wiring.rs`, and this one could not be written any
    /// later: it is `BLAKE3(each unit's content hash in program order ‖
    /// env_hash)` — `nvs_config::cache::program_id` owns the formula — and only
    /// a host still holding the resolved graph can compute it. The member reads
    /// this slot and hashes nothing, so a first call cannot be the request that
    /// pays for every unit digest, and two reads in one run cannot disagree.
    ///
    /// Shared rather than owned because a server computes the id once per
    /// compiled unit and writes it onto every request that unit serves: a
    /// reference count is what keeps that write off the allocator.
    ///
    /// **What it spends:** one pointer per context, and the 64 bytes behind it
    /// once per compiled program rather than once per context.
    /// O(in-flight requests), per `rule:programs/memory-priority`.
    program_id: Option<std::sync::Arc<str>>,
    /// `rule:testing/determinism-declared-on-the-test`'s fixed clock: the wall-clock reading `Core\Time::now` answers
    /// with, in nanoseconds since the Unix epoch, or `None` for a context that
    /// reads the host's clock.
    ///
    /// **Isolate configuration, written before the program runs**, exactly as
    /// [`Self::origin`] is — the test runner reads `#[Test(at: …)]` and writes
    /// it onto the isolate's own context, and a context nobody wrote it onto
    /// is every context outside a test. That is why this does not reopen
    /// `rule:statements/static-is-a-member-modifier`'s "nothing holds
    /// state behind a function's back": the one thing that moves it afterwards
    /// is `Core\Test::advance`, which `rule:testing/determinism-declared-on-the-test` declares beside the clock and which
    /// exists nowhere but inside a test.
    ///
    /// Nanoseconds since the epoch rather than a `jiff::Timestamp` because this
    /// crate is the one every compiled unit links and `jiff` is `nvs-stdlib`'s
    /// dependency, not this one's; `nvs_stdlib::time` owns both conversions and
    /// is the only reader.
    ///
    /// **Shared by the test's task tree**: [`Ctx::child`] clones the `Rc`, so a
    /// task's sleep moves the clock its parent reads, and an isolate a test
    /// starts is armed with a clock of its own
    /// (`rule:testing/task-tree-and-virtual-clock`). [`crate::test_clock`] owns
    /// the deadlines parked on it.
    ///
    /// **What it spends:** one word per request, and nothing at all on the
    /// `Core\Time::now` path beyond one predictable not-taken branch.
    fixed_clock: Option<std::rc::Rc<crate::test_clock::TestClock>>,
    /// `#[Test(env:)]`'s variables, as `(name, value)` in the order written, or `None` for a
    /// context no test armed (`rule:testing/test-attribute`). [`crate::capability::env_var`] and
    /// `env_vars` read them before the process environment.
    ///
    /// **Shared by the test's task tree and the isolates it starts**, as [`Self::fixed_clock`]
    /// is: [`Ctx::child`] clones the `Rc`, and `nvs_cli::runner` hands the same `Rc` to each
    /// request and run the test makes, which run on the test's own thread. Nothing writes it
    /// after the test's isolate is armed.
    ///
    /// **What it spends:** one word per context, and the test's own variables once per test.
    test_env: Option<std::rc::Rc<[(String, String)]>>,
    /// The log records and mail of the test that owns this context, or `None` for a context no
    /// test armed (`rule:testing/a-test-reads-its-logs-and-mail`). `Core\Log::write` keeps each
    /// record here as well, and `Core\Mail::send` keeps the message here and sends nothing.
    ///
    /// **Shared as [`Self::test_env`] is**: [`Ctx::child`] clones the `Rc`, and `nvs_cli::runner`
    /// hands the same `Rc` to each request and run the test makes. The suite's own context has
    /// one too, so a class hook's mail is never sent either.
    ///
    /// **What it spends:** one word per context, and the records of one test, freed with it.
    test_records: Option<std::rc::Rc<crate::test_records::TestRecords>>,
    /// Whether a `#[Test]` method owns this context: `true` on the isolate
    /// `nvs_cli::runner` builds for one test, and on every task context
    /// [`Ctx::child`] opens under it. Only such a context keeps
    /// [`Self::assertions`]' ledger, because the runner is its one reader.
    ///
    /// **What it spends:** one byte per request.
    owned_by_test: bool,
    /// How many `Core\Test` assertions failed on a context no test owns, and
    /// were not discharged by `Core\Test::expectFailure`. That member is the one
    /// reader outside a test, and a count is all it reads, so an assertion
    /// outside a test keeps no ledger entry (`rule:programs/memory-priority`).
    ///
    /// **What it spends:** one word per request, whatever the traffic.
    unowned_failures: usize,
    /// `rule:testing/determinism-declared-on-the-test`'s seeded generator, as its **live state** rather than as the seed
    /// it started from, or `None` for a context whose draws come from the
    /// operating system.
    ///
    /// The state and not the seed because every draw has to move it: two
    /// `Core\Random::int` calls in one test are two different numbers, and the
    /// *sequence* is what a seed reproduces. `nvs_stdlib::random` owns the step
    /// that turns one state into the next and into a drawn value; this crate
    /// holds the word and knows nothing about how it is stirred, for the same
    /// reason [`Self::fixed_clock`] holds a count rather than a timestamp.
    ///
    /// **Unreachable outside a test**, which is the whole of why a seedable
    /// generator does not weaken `Core\Random`: the only writer is the test
    /// runner arming a `#[Test(seed: …)]` isolate, so every context a request
    /// or a `nvs run` ever gets has `None` here and draws from the CSPRNG
    /// `nvs_stdlib::random`'s module docs describe. `rule:testing/determinism-declared-on-the-test` puts
    /// `Core\Random\Seeded` behind a separate *type* in production for exactly
    /// this reason, and this field does not reopen that — it adds no spelling a
    /// program outside a test can write.
    ///
    /// **What it spends:** two words per request, and one predictable
    /// not-taken branch per draw.
    random_state: Option<u64>,
    /// `rule:testing/in-process-request`'s second mechanism, as the one thing a test can observe of it: the
    /// base URL of the ephemeral listener the runner bound for a
    /// `#[Test(server: true)]` case, or `None` for every other context there
    /// has ever been.
    ///
    /// **Beside [`Self::fixed_clock`] for that field's own reason** — a test
    /// declares the world its subject runs in and the isolate is what scopes
    /// the declaration (`rule:testing/isolate-per-test`), so the address lives on the child's context and
    /// dies with it. A `thread_local` would outlive the listener it names and
    /// answer the next test with a port nothing is bound to.
    ///
    /// A `String` and not a `SocketAddr`: what a program does with it is write
    /// it into a URL, this crate has no URL type, and the scheme is a fact the
    /// runner knows and the address does not carry (`rule:testing/in-process-request`'s listener is `http`,
    /// `rule:http-server/two-deployments-and-nothing-a-proxy-owns`
    /// having dropped the TLS listener). `nvs_stdlib::test`'s `serverUrl` is
    /// the only reader and `nvs_cli::runner` the only writer.
    ///
    /// **What it spends:** three words per request, and the URL itself only in
    /// the tests that asked for a listener.
    test_server: Option<String>,
    /// `rule:tooling/a-prompt-is-a-core-member`'s
    /// scripted answer queue: what the next `Core\Cli` prompts read instead of
    /// a terminal, oldest first, and empty for every context outside a test.
    ///
    /// **Beside [`Self::fixed_clock`] because it is the same idea** — a test
    /// declares the world its subject runs in, and the isolate is what scopes
    /// the declaration (`rule:testing/isolate-per-test` gives each test its own context). A queue held in a `thread_local`
    /// would outlive the test that filled it and answer the next one's prompt,
    /// which is the failure a fixed clock avoids the same way.
    ///
    /// The only writer is `Core\Test::answerCli`, so a request or a
    /// `nvs run` never has one — and a program cannot script its own prompts
    /// into a state nobody typed, which is what keeps
    /// `rule:tooling/a-prompt-never-blocks`
    /// a statement about the terminal rather than about this field.
    ///
    /// **What it spends:** three words per request for the empty queue, and the
    /// answers themselves only where a test wrote them.
    scripted_answers: std::collections::VecDeque<String>,
    /// `rule:testing/an-outbound-call-is-answered-from-a-table`'s table: the
    /// answers a test registered for outbound calls, and the calls it has made
    /// since — empty for every context outside a test.
    ///
    /// **Beside [`Self::scripted_answers`] because it is the same idea one
    /// door over**: a test declares the world its subject runs in, and the
    /// isolate is what scopes the declaration. The only writer of the answers
    /// half is `Core\Test::answerHttp`, so a request or a `nvs run` never has
    /// one — and the switch it arms only ever *removes* a program's reach,
    /// since a call answered from here opens no socket at all.
    ///
    /// **What it spends:** four words per request for the two empty vectors,
    /// then a row per registered answer and a record per call taken, both
    /// charged to the test that wrote them and released with its isolate.
    /// [`AnswerTable`] is the home of the rest.
    faked_http: AnswerTable,
    /// `Core\Out::capture`'s buffers, innermost last —
    /// `rule:security/capture-answers-the-carrier`
    /// .
    ///
    /// A **stack**, because a capture is scoped to the callable it runs and therefore
    /// nests by call nesting; PHP's global `ob_*` stack, which can be started
    /// in one function and ended in another, is exactly what
    /// `Core\Out` does not have. While it is non-empty
    /// [`Self::write_output`] appends to its last entry and the sink below
    /// sees nothing, which is how `capture` always swallows.
    ///
    /// **What it spends:** nothing until a capture begins — an empty `Vec` is
    /// three words in the [`Ctx`] and no allocation — then one buffer per
    /// nesting level, holding what that level has captured, charged to the
    /// request and freed when the level ends. The cost on the `echo` path is
    /// one predictable not-taken branch, which is the latency price of not
    /// giving [`OutputSink`] another variant that every other writer would
    /// have to match on.
    captures: Vec<Vec<u8>>,
    /// The leading chunks of an in-memory body, ahead of what the sink's
    /// buffer holds: a large `CoreResponse::json` document, taken as the
    /// encoder wrote it ([`Self::write_body_chunks`]). Empty for every other
    /// body. A reader that needs the body as one buffer gets the chunks and
    /// the buffer joined ([`Self::take_buffered_output`]), and the finish
    /// path hands them on unjoined ([`Self::take_buffered_body`]).
    ///
    /// **What it spends:** three words in the [`Ctx`] and no allocation for a
    /// body that is not chunked. A chunked body saves the copy a join makes,
    /// so it peaks at its own size plus one chunk.
    body_chunks: Vec<Vec<u8>>,
    /// The media type this request's output has been *declared* to be —
    /// `rule:security/response-body-is-one-typed-member`
    /// 's body members, each of which owns one body shape and sets its
    /// own `Content-Type`. `None` for a request that only echoed, which the
    /// rule reads as `text/html`.
    ///
    /// **A declaration and not the bytes.** The bytes are
    /// [`Self::write_output`]'s, because `rule:tooling/echo-always-has-a-sink`'s
    /// table already binds a request's
    /// `echo` to the response body and a second buffer beside it would be two
    /// answers to the question of what the body is. What a body member adds
    /// over an `echo` is this one string, so this one string is what it
    /// records.
    ///
    /// Nothing here adjudicates a disagreement between two declarations:
    /// `rule:security/response-body-is-one-typed-member` makes mixing writers a **compile** error, so the last one
    /// wins by construction rather than by a rule this field enforces.
    ///
    /// **What it spends:** one word per request, and one short allocation per
    /// request that declares — never per write.
    content_type: Option<Box<str>>,
    /// What this request's `Core\Debug::dump` calls rendered for its body, held
    /// until the body is finished — `rule:errors/debug-dump`'s `[debug] inline`
    /// row, and empty on every context that dumped nothing.
    ///
    /// Collected rather than written where the dump was made, because both
    /// questions a block's placement turns on are answered only at the end.
    /// Whether the body is HTML at all is [`Self::content_type`], which the body
    /// member that declares it may not have run yet; and markup a block is
    /// appended *after* cannot be markup the block landed in the middle of.
    /// [`Self::flush_inline_debug`] is the one reader.
    ///
    /// **What it spends:** the rendered blocks of one request's dumps, released
    /// with the request. Nothing at all outside a mode whose `[debug] inline`
    /// ceiling is open, which a host that wrote no configuration does not have.
    inline_debug: Vec<u8>,
    /// The CSP nonce the `[debug] inline` block's `<style>` element carries,
    /// drawn by [`Self::flush_inline_debug`] the one time it writes that
    /// element and taken by [`Self::take_style_nonce`] for the response's
    /// `Content-Security-Policy`. `None` on every response that has no block.
    style_nonce: Option<Box<str>>,
    /// The file this response's body **is** — `Core\Response::sendFile`, the one
    /// body member whose bytes never pass through this context.
    ///
    /// Beside [`Self::content_type`] because it is the same kind of fact and is
    /// taken on the same path: a name the finish path lifts onto a
    /// [`crate::host::Completion`] for whoever is answering. What it holds is a
    /// path and never the bytes at it, so a response carrying a file of any size
    /// costs this context one name — the read belongs to the server, which
    /// streams it under the static policy and answers a range request over it.
    ///
    /// `None` on every context that never called that member, which is every
    /// request answering with what it wrote.
    ///
    /// **What it spends:** one word per request, and three short allocations per
    /// request that sends a file.
    file_body: Option<Box<crate::host::FileBody>>,
    /// The size of the file [`Self::file_body`] names, when the server will
    /// send it, charged to `[limits] max_output` by [`Self::output_used`].
    ///
    /// Kept here rather than added to the thread's written count, because a
    /// later `Core\Response::sendFile` replaces the file and must replace its
    /// charge too, and that count never decreases. `0` until a request
    /// declares a file.
    ///
    /// **What it spends:** one word per request.
    file_body_bytes: usize,
    /// The writing half of a response body being written **over time**, for the
    /// request that opened one — `rule:concurrency/a-stream-that-outlives-its-request-is-a-connection`'s
    /// streaming response, whose other half the connection is draining.
    ///
    /// Beside [`Self::content_type`] because it answers the same question the
    /// field above does and the buffer below does: where this response's bytes
    /// go. A request that opened a stream writes through this; every other
    /// request writes through [`Self::write_output`], and the member that writes
    /// a chunk reads this field to tell which it is.
    ///
    /// `None` on every context that never opened one, which is every request
    /// that answered whole. Dropped with this context, and dropping it is what
    /// ends the body — `crate::stream::Emit`'s own `Drop` owns why an isolate
    /// that ended can never leave a response open.
    ///
    /// **What it spends:** one pointer per request, and — only for a request
    /// that streams — the one chunk in flight, which is the writer's own
    /// allocation on its way to the wire rather than a copy of it.
    body_stream: Option<crate::stream::Emit>,
    /// The window a stream with a stated length writes, and `None` for every
    /// other body ([`crate::stream::Window`]).
    stream_window: Option<crate::stream::Window>,
    /// The label of a stream the program said it will end with
    /// `Core\Response\Stream::end`, while it has not ended it, and `None` for
    /// every other body. [`Self::end_unfinished_stream`] reads it when the
    /// program stops: `rule:core-classes/spreadsheet-writes-as-a-stream`'s
    /// workbook that was never finished.
    ///
    /// **What it spends:** one pointer per request, and the label's bytes for a
    /// request that marked its stream.
    stream_must_end: Option<Box<str>>,
    /// `Core\Response\Stream::end` was called on this request's stream, so a
    /// later write throws.
    stream_ended: bool,
    /// Which door opened the **event stream** this context writes, and `None`
    /// for a program that opened neither — the one thing `Core\Sse::current()`
    /// separates from every other program.
    ///
    /// Beside [`Self::body_stream`] because it says what that half *is* where
    /// the field above says where the bytes go, and neither that field nor the
    /// peer can answer it: a request streaming an ordinary body holds an
    /// [`crate::stream::Emit`] too, and an event stream that outlives its
    /// request was handed no socket, `rule:concurrency/two-doors-one-isolate`'s
    /// hand-over taking nothing. That rule makes both doors answer one handle,
    /// and the door itself is held here because the two are not the same
    /// program: one ends with its response and the other is a connection, so
    /// `Core\Topic` admits the second beside a peer and refuses the first.
    ///
    /// Written by whoever opened the stream and never cleared: a stream that has
    /// ended is still the only thing this context was.
    ///
    /// **What it spends:** one byte per request, and never an allocation.
    event_stream: Option<EventStreamDoor>,
    /// What this request's response says it *is* — `Core\Response::setStatus`,
    /// or `None` where nothing set one and the answer is whatever the server's
    /// own default is.
    ///
    /// Beside [`Self::content_type`] and not folded into it: a status and a
    /// media type are declared by different members — every body member sets
    /// the second and only `setStatus` sets the first — so one field holding
    /// both would make a body member that did not mean to touch the status
    /// able to.
    ///
    /// The last declaration wins here too, and for a weaker reason than
    /// `content_type`'s: `rule:security/response-body-is-one-typed-member`
    /// does not reach `setStatus` at all,
    /// since setting a status twice writes no body twice. Two calls are a
    /// program saying two things about one response, and the later one is the
    /// one it meant.
    ///
    /// **What it spends:** one half-word per request, and never an allocation.
    status: Option<u16>,
    /// The headers this request's response carries beyond the ones whoever is
    /// answering wrote for itself — `Core\Response`'s `setHeader` and `addCookie`, in
    /// the order they were first declared.
    ///
    /// A **list** where the two fields above are words, because a header is a
    /// map rather than a property of the response:
    /// `rule:http-server/policy-headers-are-runtime-class-and-setheader-wins`
    /// makes `setHeader` an override of *one* policy-owned header on one
    /// response, so what has to cross is every pair a program set rather than
    /// one of them.
    ///
    /// Rows in order rather than a map from name to value: the order a
    /// program set them in is the order the peer sees them in, and a map keyed
    /// by name could not hold a second `Set-Cookie` at all, which is why a name
    /// declared twice stays two rows and each row says for itself how it
    /// joins. [`DeclaredHeaders`] indexes the rows by name so that replacing
    /// one never scans the rest, and says what that index spends.
    /// [`Self::declare_header`] owns the comparison and
    /// [`DeclaredHeader::append`] the distinction.
    ///
    /// **What it spends:** nothing for a request that sets none — an empty
    /// `Vec` and an empty map do not allocate — and a few short allocations
    /// per declared header for one that does, charged to that request's own
    /// budget like every other allocation it makes.
    headers: DeclaredHeaders,
    /// The request this context is answering, as it arrived —
    /// `Core\Request`, and `None` in every process that is not serving one.
    ///
    /// The fields above are the response half of the same channel and
    /// this is the inbound half, which is why it sits here rather than beside
    /// the configuration: what is on it is per *request*, written once before
    /// the program runs and never again.
    ///
    /// **`None` is an answer, not a missing value.** A CLI program, a scheduled
    /// script and a test all run with no request, and
    /// `rule:security/request-state-throws-in-an-isolate` makes reading
    /// `Core\Request` there a **throw** rather than an empty string — "there is
    /// no request here" and "the request sent nothing" are different facts, and
    /// an `Option` is what keeps them different this far down.
    ///
    /// **Boxed, to keep this struct from growing per request.** A task's
    /// context crosses `corosensei`'s stack switch boxed, and that crossing has
    /// a **1024-byte** limit whose breach reads as `type is too big to
    /// transfer` from an unrelated test. `nvs_host::scheduler`'s
    /// `a_tasks_entry_callable_leaves_the_stack_switch_room_to_spare` guards
    /// the crossing. A per-request aggregate still belongs behind one pointer
    /// here: everything else `Core\Request` owes — the headers, the cookies,
    /// the mount captures — grows [`Inbound`] and not this struct.
    ///
    /// **What it spends:** one word per request that has none, and one
    /// allocation holding an [`Inbound`] — itself a few short allocations — for
    /// one that does.
    inbound: Option<Box<Inbound>>,
    /// This isolate's [`StmtHits`] table, which [`DebugFlags::COVERAGE`]
    /// and [`DebugFlags::BRANCH`] count into and `Core\Debug::coverage` reads.
    /// `None` unless the host installed one; a task gets a clone of the
    /// handle, and an isolate a fresh table of the same shape.
    stmt_hits: Option<std::sync::Arc<StmtHits>>,
    /// The host's run table, which a joined isolate's table is added into
    /// ([`Ctx::join_coverage`]). Every child context gets a clone of the handle.
    run_hits: Option<std::sync::Arc<StmtHits>>,
    /// The query site table of the program this context runs ([`Ctx::set_query_sites`]). A task
    /// gets a clone of the handle. `None` unless the host installed one.
    query_sites: Option<std::sync::Arc<QuerySites>>,
    /// The copy site table of the program this context runs ([`Ctx::set_copy_sites`]). A child
    /// context gets a clone of the handle. `None` unless the host installed one.
    copy_sites: Option<std::sync::Arc<CopySites>>,
    /// How many copies each copy site made in this context, and how many entries or bytes they
    /// copied, indexed by site id minus one ([`nvs_copy_count`]). Armed exactly when the context
    /// has a copy site table and `[debug] store` is in force ([`Ctx::set_copy_sites`],
    /// [`Ctx::set_config`]), and read once when the request ends ([`Ctx::take_copies`]).
    ///
    /// **What it spends:** two words in every context, and for a recorded request one allocation
    /// of two `u64`s per copy site in the program.
    copy_counts: Option<Box<[(u64, u64)]>>,
    /// The host's profiler ([`Ctx::set_run_profile`]). Every child context gets a clone of the
    /// handle and a track of its own in it.
    run_profile: Option<std::sync::Arc<Profiler>>,
    /// `rule:testing/debug-mode-directive`'s ceiling: the probes `Core\Debug` may turn on in this
    /// context ([`Ctx::start_probes`]). `[debug] mode` and every bit the host turns on raise it, and
    /// a child starts with its parent's current [`DebugFlags`] as its own, so a child only narrows.
    debug_ceiling: DebugFlags,
    /// The files `Core\Debug::startTrace` and `Core\Debug::startProfile` named, each while it runs.
    debug_sinks: DebugSinks,
    /// `rule:testing/bench-counters`'s three counts, kept only under
    /// [`DebugFlags::COUNT`]: statements executed, compiled call sites entered
    /// and in-flight collections run. Words rather than `stmt_hits` and `trace`, because a bench
    /// runs a loop hundreds of thousands of times and the question at its end
    /// is a total, not a per-site table or a per-call record — and because the
    /// counts are the same on every machine, which is what makes them worth
    /// keeping beside a wall-clock figure that is not.
    counted_stmts: u64,
    counted_calls: u64,
    counted_gc_cycles: u64,
    /// `rule:observability/four-kinds-become-a-span`'s events, in the order
    /// they were filed: a `query`, an `http`, a `spawn` and a `gc`, at most
    /// [`SPAN_EVENT_CEILING`] of them, written through [`Ctx::records_spans`].
    /// A request that is neither recorded nor traced never touches this vector
    /// and never allocates it.
    ///
    /// **No `call` event is ever in it.** `rule:testing/debug-surface` streams
    /// the call trace to the [`TraceSink`] `Core\Debug::startTrace` opened,
    /// because it grows with the call count; a run under [`DebugFlags::TRACE`]
    /// with no sink writes its calls nowhere. So the vector is bounded under
    /// every bit, and no buffer needs a limit of its own.
    trace: Vec<TraceEvent>,
    /// The class a bare-message failure is promoted to, if one was
    /// installed — see [`Ctx::set_runtime_error_class`].
    runtime_error_class: Option<ErrorClass>,
    /// The `Core` classes, as the resolver an embedder installs at boot — see
    /// [`Ctx::set_core_classes`], and [`Ctx::class_desc`] for why a name is
    /// asked of the program's own table first and of this second.
    ///
    /// **What it spends:** one word per context, and nothing per request
    /// beyond it: the descriptors are `nvs_stdlib::instance`'s process-wide
    /// table, shared by every core rather than built per boot.
    core_classes: Option<CoreClasses>,
    /// The coroutine yielder of the task this request is running inside, or
    /// null on the main stack — `nvs-host`'s scheduler publishes it on entry
    /// and clears it before the context leaves the coroutine.
    ///
    /// **This is what removes async colouring.** A helper that has to wait
    /// reaches the yielder through the context it was already handed rather
    /// than through its own signature, so no caller up the chain is marked
    /// `async` and Novis needs no such marker at all
    /// (`rule:http-server/a-core-is-never-blocked-on-a-syscall`,
    /// `rule:concurrency/one-scheduler`).
    ///
    /// **Opaque on purpose.** It is a `*const ()` rather than a
    /// `*const corosensei::Yielder<…>` so that the coroutine crate stays out
    /// of the crate every compiled unit links; `nvs-host` is the only code
    /// that knows what it points at, and the `unsafe` that dereferences it
    /// lives there. Writing it here is safe — a stored pointer is inert — and
    /// [`Ctx::set_yielder`] carries the contract the reader relies on.
    ///
    /// Cold as far as compiled code is concerned: nothing loads it inline, so
    /// it sits below the hot line and costs one word per request.
    yielder: *const (),
    /// The armed fault-injection site, if any. See [`FaultSite`].
    ///
    /// A request with nothing armed — every request that is not a
    /// `nvs run --fault-inject=…` — pays one `Option` test per helper entry
    /// and touches `helper_calls` never.
    fault: Option<FaultSite>,
    /// How many runtime helpers this request has entered, counted only while
    /// `fault` is armed. See [`FaultSite::HelperPanic`].
    helper_calls: u32,
    /// This request's static-property slots, owned. Cold: compiled code
    /// reaches them through [`Self::statics`], never through this field.
    ///
    /// A `Vec` and not a boxed slice, because a `Box` claims its contents as
    /// unique each time it moves, also inside a moved [`Ctx`]. The pointer
    /// beside it would then no longer be allowed to reach the slots. Nothing
    /// may push to this list, because a push can move the buffer.
    /// [`Ctx::install_statics`] and `Ctx::release_statics` are the only places
    /// the two are written.
    statics_store: Vec<Value>,
    /// The **recipes** the slots above were materialized from — the compiled
    /// unit whose code this context is running, as the one thing a child of it
    /// needs that its own class table does not already carry.
    ///
    /// `rule:security/isolate-shares-nothing`'s method entry
    /// is what reads it: a `Class::method` isolate runs code out of the
    /// *parent's* unit, so it has to arm a fresh store against that unit's slot
    /// numbering and there is no path for a resolver to compile. Shared rather
    /// than copied — one atomic increment per isolate, against a list whose
    /// length is the unit's static-property count — and `None` for a context
    /// nobody armed through [`Ctx::install_statics`], which is every hand-built
    /// fixture. `crate::script`'s module doc owns why this is the whole handle.
    unit_statics: Option<std::sync::Arc<[Option<FieldDefault>]>>,
    /// This core's constant arrays of the unit this context runs, which
    /// [`crate::nvs_array_constant`] reads by slot. `None` for a context never
    /// armed through [`Ctx::install_constant_arrays`].
    constant_arrays: Option<std::rc::Rc<crate::ConstantArrays>>,
    /// The call table [`Self::calls`] points into, shared with the unit that
    /// built it, and carried to every child that runs this unit's code beside
    /// [`Self::unit_statics`]. `None` for a unit placed as one mapping.
    unit_calls: Option<std::sync::Arc<[usize]>>,
    /// The value that crossed into this isolate, owned — see
    /// [`Ctx::set_isolate_argument`].
    ///
    /// Cold, and null for every context that is not an isolate's, which is
    /// every request. It is a field here rather than a slot the program keeps
    /// because it is the isolate's ownership *root*
    /// (`rule:security/isolate-teardown-is-a-drain-then-a-sweep`
    /// ): what releases it is dropping this context, and nothing else knows
    /// when that happens.
    isolate_argument: Value,
    /// `rule:testing/failure-ledger`'s per-test assertion ledger, in the order the assertions ran.
    ///
    /// It lives here, and nowhere a program can name, because that is the
    /// whole of what makes it work: the runner reads the ledger rather than
    /// the exception state, so `try { … } catch (Throwable $t) {}` around an
    /// assertion cannot erase the fact that it failed. A `Core` member that
    /// answered "how many assertions failed" would hand the test back the very
    /// eraser this exists to take away, so there is none, and the only member
    /// that *writes* to it beyond appending is
    /// `Core\Test::expectFailure(callable)` — `rule:testing/failure-ledger`'s single greppable spelling
    /// for "this failure was on purpose".
    ///
    /// **What it spends:** one entry per assertion executed, charged to the
    /// request and freed with it, and nothing at all for a request that runs
    /// no assertion — an empty `Vec` is three words in the [`Ctx`] and no
    /// allocation. A passing assertion allocates nothing beyond the entry
    /// itself, [`AssertionOutcome::member`] being a `&'static str` the member
    /// names rather than a built string.
    assertions: Vec<AssertionOutcome>,
    /// `rule:testing/inline-snapshots`'s inline snapshots that did not hold, in the order they ran — the
    /// material `nvs test --update` splices from, and empty for every run that
    /// asserted no snapshot or whose snapshots all held.
    ///
    /// Beside the ledger rather than inside it: an entry here is not a verdict
    /// and nothing reads it to decide one. What it spends is one pair of
    /// strings per *failed* snapshot, so an ordinary green run allocates
    /// nothing at all for it ([`SnapshotMismatch`] owns the rest).
    snapshot_mismatches: Vec<SnapshotMismatch>,
    /// The isolates this request has started and not yet awaited, by the key
    /// its `Core\Script\Handle` carries — see [`Ctx::hold_started_script`].
    started_scripts: Vec<(u64, Option<Box<dyn crate::host::Running>>)>,
    /// The files this request has opened and not yet closed, by the key its
    /// `Core\IO\File` carries — see [`Ctx::hold_open_file`].
    open_files: Vec<(u64, Option<OpenFile>)>,
    /// `Core\Reflect`'s roster arrays this request has built, one owned
    /// reference each — see [`Ctx::kept_roster`].
    rosters: std::collections::HashMap<RosterKey, Value>,
    /// The children this task has spawned, by the key its `Core\Process\Handle`
    /// carries — see [`Ctx::hold_spawned_child`], and [`HeldChild`] for the
    /// kill that makes none of them outlive this context.
    spawned_children: Vec<(u64, Option<HeldChild>)>,
    /// The sockets this request has opened and not yet closed, by the key its
    /// `Core\Net\Stream` or `Core\Net\Listener` carries — see
    /// [`Ctx::hold_open_socket`].
    open_sockets: Vec<(u64, Option<held::CountedSocket>)>,
    /// The streamed reply bodies this request is still reading, by the key its
    /// `Core\Http\Stream` — and then the one walk that took the body — carries;
    /// see [`Ctx::hold_open_reader`].
    open_readers: Vec<(u64, Option<held::CountedReader>)>,
    /// The database connections this request has opened, each with the
    /// memoization key it was reached by and the pool lease it goes home on —
    /// see [`Ctx::hold_open_connection`].
    open_connections: Vec<(u64, OpenConnection)>,
    /// The temporary directories `Core\IO::createTemporaryDirectory` has handed this script,
    /// in the order it handed them out — see [`Ctx::track_temporary_dir`], and
    /// `rule:core-classes/temporary-directory-sweep` for the sweep that reads it.
    ///
    /// Unlike its neighbours this is a list and not a table: a directory
    /// is a path rather than a handle, nothing in Novis holds a key to one, and
    /// a program removing its own directory is the sweep's goal state reached early
    /// rather than a slot to empty. So an entry is never taken back out
    /// individually and the sweep drains the whole list once.
    temporary_dirs: Vec<std::path::PathBuf>,
    /// The session this request opened, or `None` for a request that has made
    /// no `Core\Session` call — see [`Session`].
    ///
    /// The first call of any member fills it
    /// (`rule:core-classes/a-session-opens-on-its-first-use`), so a request that
    /// calls none reaches no store.
    session: Option<Session>,
    /// The request's session while its `Core\Html::later` slots run — see
    /// [`LentSession`]. Set on the request's context for the length of the
    /// slots, and copied into every child it starts then.
    lent_session: Option<std::rc::Rc<LentSession>>,
    /// `rule:concurrency/a-connection-is-a-root-isolate`'s
    /// socket, on the connection isolate the upgrade opened and on nothing else
    /// — [`crate::peer`] is the home of the seam and of why it is a trait
    /// object.
    ///
    /// `None` for every other kind of context, which is what makes
    /// `Core\Socket::current()` a refusal outside a connection rather than a
    /// rule to remember. It is dropped with this context, and dropping it is
    /// what closes the descriptor.
    peer: Option<Box<dyn crate::peer::PeerSocket>>,
    /// The debug record of the connection this context runs, on a connection isolate whose
    /// upgrading request is recorded, and `None` everywhere else. Dropping it writes the
    /// connection's `close` line ([`crate::spool::Connecting`]).
    connection: Option<Box<crate::spool::Connecting>>,
    /// `rule:concurrency/a-connection-is-a-loop`'s
    /// **second source**: values published to topics this connection
    /// subscribed to, in arrival order, waiting for the next `receive()`.
    ///
    /// `None` on every context that is not a connection's, and on most that
    /// are — see [`Ctx::deliver`], which owns why the queue is here beside
    /// [`Self::peer`] rather than anywhere else. Each entry holds one owned
    /// reference, given back in [`Drop`] for whatever is still queued when the
    /// connection ends.
    ///
    /// **An [`Option`] because the allocation is on the request path.** The
    /// queue is a separate allocation because `rule:core-classes/topic`'s subscriber table shares it
    /// ([`crate::peer::Inbox`]), and an eager one would charge every request
    /// ever served for a connection's facility; [`Ctx::inbox`] makes it the
    /// first time something asks, which is a subscribe or a delivery and
    /// therefore a connection.
    deliveries: Option<std::rc::Rc<crate::peer::Inbox>>,
    /// The database statements this context has run, and those of every task
    /// it started that has ended: `rule:observability/a-request-counts-its-statements`.
    /// [`Self::count_statement`] adds one per statement, and a task's count is
    /// added to its parent's where the group collects it
    /// ([`Self::take_statement_count`], [`Self::add_statements`]).
    ///
    /// A plain word and not a handle the tree shares, because a task's context
    /// is made on its parent's core and its parent waits for it to end
    /// (`rule:concurrency/nothing-is-still-running-when-a-call-returns`). An
    /// isolate starts at zero, so a served request, a test case and a
    /// `spawn script` child each count their own.
    ///
    /// **What it spends:** eight bytes per context, and one add per statement.
    statements: u64,
    /// The `initProperty` calls running in this task, each keyed by the
    /// object's address and the slot it initializes. Empty, and unallocated, in
    /// a task that never reaches `initProperty`. [`late_init`] owns the
    /// mechanism and what it costs.
    late_inits: Vec<(usize, usize)>,
    /// The `initProperty` calls running in any task of this request, shared by
    /// [`Ctx::child`] and made the first time anything asks for it. See
    /// [`late_init`].
    late_table: std::cell::OnceCell<std::rc::Rc<late_init::Table>>,
    /// Every object this context has allocated and not yet dismantled — the
    /// live list of `rule:security/isolate-teardown-is-a-drain-then-a-sweep`,
    /// whose sweep in [`Drop`] reclaims the cyclic graph
    /// the root drain could not. [`crate::object`]'s own docs are the home of
    /// the mechanism and of what it spends, including why the list is a
    /// separate allocation rather than a word of this struct.
    ///
    /// Last, and never in the hot line: nothing on the request path reads it,
    /// and the one write per object allocation reaches it through
    /// [`current_live_list`] rather than through the context at all.
    live: std::rc::Rc<crate::object::LiveList>,
    /// Makes this type not `Unpin`, so a `&mut Ctx` does not claim to be the
    /// only way to the context. [`CurrentCtx`] owns why. It has no size.
    shared: std::marker::PhantomPinned,
}

/// The request ends here, and so does everything its static properties held.
///
/// This is the whole of what makes a static's storage request-scoped rather
/// than process-global: nothing outside the [`Ctx`] ever points at a slot, so
/// dropping the context is what returns the memory and drops the references —
/// there is no second owner to coordinate with and no table to clear.
impl Drop for Ctx {
    fn drop(&mut self) {
        // No context is current while this one ends. A host with no scheduler
        // runs a child on its parent's stack, so the parent is the thread's
        // current context here, and a generator the child left would run its
        // `finally` on the parent: on another program's static properties. With
        // none it runs no program code, as when a scheduler drops the context.
        // It costs two thread-local word swaps per context.
        let current = CurrentStack::take();
        // A connection that ends between requests stops setting its tree's
        // bytes aside, so nothing it left stays off this core's balance.
        if self.idles_tree {
            let _carried = crate::budget::end_idle(&self.tree);
        }
        // Before the teardown below, so what that allocates on this core is no
        // longer being charged to a tree whose root is on another one —
        // `Ctx::end_off_core_share` owns why the memory share is given back
        // whole and the written one is not.
        self.end_off_core_share();
        // First, because what the teardown below allocates is not part of what
        // this request held: republishing here leaves those bytes to raise the
        // enclosing context's mark, where they belong. `Ctx::memory_peak_saved`
        // is the field, and the rule it names owns why the larger of the two
        // wins.
        crate::budget::publish_peak(self.memory_peak_saved);
        // Beside it, and first for the same reason twice over: what the
        // teardown below allocates belongs to whatever context encloses this
        // one, and the word this context armed stops being a word anything may
        // publish into the moment it drops. What it puts back is what was armed
        // on this stack when it was made, because `crate::budget::ArmedStack`
        // takes the arming off the thread at every task switch: a context never
        // saves another task's word. `Ctx::memory_ceiling_saved` is the field
        // and `crate::budget::arm` the obligation. A context handed to a task
        // that never ran it armed nothing, and puts nothing back —
        // `Ctx::memory_off_stack`.
        if !self.memory_off_stack {
            crate::budget::arm(self.memory_ceiling_saved);
            // And the verdict that travels with it, for the same reason in the
            // other direction: a refusal this request was stopped by is not one
            // the thread's next request inherits. `Ctx::memory_refused_saved`
            // is the field.
            crate::budget::restore_refusal(self.memory_refused_saved);
        }
        self.release_statics();
        // An isolate's argument is one of its roots and is released with them
        // — `Ctx::set_isolate_argument` owns why it is held here at all.
        self.set_isolate_argument(Value::null());
        // `Core\Reflect`'s roster arrays are the request's, and are released
        // with its other roots — `Ctx::kept_roster` owns why they are kept.
        self.release_rosters();
        // `rule:errors/on-limit`'s handler is request-local, so the request ending is
        // what unregisters it — see `Ctx::set_limit_handler`.
        self.set_limit_handler(Value::null());
        // `rule:errors/on-uncaught-throw`'s handler is request-local for the same reason and is
        // unregistered the same way — see `Ctx::set_uncaught_handler`.
        self.set_uncaught_handler(Value::null());
        // And the shutdown handler, which is request-local for that reason and
        // no other: a signal is the process's, but nothing outlives the request
        // that registered what to run — see `Ctx::set_shutdown_handler`.
        self.set_shutdown_handler(Value::null());
        // `rule:observability/script-on-exit`'s exit hooks are request-local for the same reason. A
        // script that ended at a `FATAL` or a cancellation reaches here with the
        // queue unrun — `rule:observability/a-fatal-and-a-cancellation-run-no-exit-hook`
        // — so this is where those registrations are given
        // back, exactly as an unrun deferred registration is below.
        #[expect(
            unsafe_code,
            reason = "the queue holds exactly one reference per registration and \
                      nothing else points at it"
        )]
        for hook in std::mem::take(&mut self.exit_hooks) {
            // SAFETY: `Ctx::push_exit_hook` was handed that reference and this
            // is the only other place it is given back.
            unsafe { hook.release() };
        }
        // Taking the delivery queue is what unsubscribes this connection from
        // every topic it joined: `Core\Topic`'s table holds a `Weak` onto this
        // queue and nothing else, so dropping the last strong reference is the
        // subscription ending — see `crate::peer::Inbox`. A delivery no
        // `receive()` reached holds bytes and no value, so it frees itself.
        drop(self.deliveries.take());
        // `rule:concurrency/after-response-outlives-the-connection`'s deferred work is request-local for the same reason,
        // and a request that never returned ordinarily reaches here with its
        // registrations unrun — `crate::deferred`'s module doc owns why they
        // are released rather than run. `take_deferred` also takes this tree
        // back out of the core's count.
        for work in self.take_deferred() {
            // SAFETY: the queue holds exactly one reference per registration
            // and nothing else points at it.
            #[expect(
                unsafe_code,
                reason = "the queue owned the reference it is handing over as it \
                          goes down"
            )]
            unsafe {
                work.callable.release();
            }
        }
        // `rule:core-classes/html-later`'s slots that never ran, for the same
        // reason: a field drop comes after `current.restore()`, so a generator
        // that only a slot's callable has would run its `finally` on the parent.
        drop(self.later.take());
        // An isolate this request started and never awaited: a handle whose
        // child already ended owns the child's answer, so it goes before the
        // sweep below like every other root.
        drop(std::mem::take(&mut self.started_scripts));
        // The other end of the `[deferred] max_concurrent` count, for a tree that ended without draining
        // — and a no-op for one that drained, which gave its slot back there.
        self.release_deferred_slot();
        // `rule:security/db-pool-reset-is-a-boundary`: a connection the request is still holding is released
        // to this core's pool under the lease it was filed with, rather than
        // closed here — `crate::pool` decides which of those two happens, and
        // its module doc owns why the reset is the acquiring request's job and
        // not this one's. Either way the lease is consumed, which is what gives
        // the key's `max` slot back. The clock is read once for the whole set
        // and not at all for a request that opened no connection.
        //
        // An entry a `Core\Db\Connection::close` already emptied is skipped:
        // `Ctx::close_open_connection` ran these same two lines for it then,
        // and took its lease with it.
        if !self.open_connections.is_empty() {
            let now = std::time::Instant::now();
            for (_, held) in std::mem::take(&mut self.open_connections) {
                let Some(connection) = held.connection else {
                    continue;
                };
                match held.lease {
                    Some(lease) => crate::pool::release(lease, now, connection),
                    None => drop(connection),
                }
            }
        }
        // `rule:core-classes/temporary-directory-sweep`'s sweep, and this is the only place it is called from —
        // `crate::sweep`'s module doc owns why a context's teardown *is* that
        // section's "after the last user code" for every ending at once.
        //
        // The files come first, and deliberately: a `Core\IO\File` the program
        // opened inside its own temporary directory and never closed is dropped
        // as a field a moment after this body either way, but on Windows a held
        // handle is what makes a deletion fail — so closing them here is the
        // difference between a program that forgot to close being swept and
        // being logged about. Nothing else observes the order; a descriptor has
        // no teardown but the close.
        drop(std::mem::take(&mut self.open_files));
        // `rule:core-classes/process-spawn`'s lifetime, and it is here rather
        // than left to the field drop for the line above's reason twice over: a
        // child still running holds its working directory and whatever it has
        // open, so on Windows it is what makes the sweep's deletion fail, and
        // it is also the one resource whose release is a *kill* rather than a
        // close. [`HeldChild`]'s `Drop` is that kill. A child the program left
        // running without a `wait()` or a `kill()` is reported first, and
        // `Ctx::end_abandoned_children` owns why.
        self.end_abandoned_children();
        drop(std::mem::take(&mut self.spawned_children));
        // A stream the program said it would end and did not is reported and
        // cut off, for a context no finish path reached first.
        // `Ctx::end_unfinished_stream` owns why.
        self.end_unfinished_stream();
        crate::sweep::at_script_end(self);
        // A failure that ended the request still owns its exception object,
        // and `Thrown`'s own `Drop` is what releases it. Taken here rather
        // than left to the field drop below, because a field is dropped
        // *after* this body: the sweep would otherwise reach an object that is
        // about to be released a second time.
        drop(self.pending.take());
        // `Core\Request::json`'s decoded document, taken here for that same
        // reason: the carrier holding it is a field too, so leaving the
        // reference to `HeldValue`'s own `Drop` would give it back after the
        // sweep below had already reached what it points at.
        drop(
            self.inbound
                .as_deref_mut()
                .and_then(Inbound::take_decoded_body),
        );
        // The parsed form and query string, `Core\Request::formField`'s and
        // `::query`'s, for the same reason.
        drop(self.inbound.as_deref_mut().map(Inbound::take_parsed));
        // Last, and only once every root above is gone: what is still on the
        // live list is then exactly the cyclic garbage the refcounts could not
        // free. `rule:security/isolate-teardown-is-a-drain-then-a-sweep` is the decision and `crate::object::sweep` the
        // mechanism.
        crate::object::sweep(&self.live);
        current.restore();
    }
}

/// Byte offset of the handle to the safepoint word within [`Ctx`] — see the
/// module docs, which own why the word itself is the request tree's and this
/// line holds only the way to it.
pub const SAFEPOINT_OFFSET: usize = std::mem::offset_of!(Ctx, safepoint);

/// Byte offset of the debug-flags word within [`Ctx`] — see the module docs.
pub const DEBUG_FLAGS_OFFSET: usize = std::mem::offset_of!(Ctx, debug);

/// Byte offset of the head of the debug switch's frame records within [`Ctx`]
/// — see `frames`'s module docs.
pub const DEBUG_FRAMES_OFFSET: usize = std::mem::offset_of!(Ctx, frames);

/// Byte offset of the byte a stop site and a return read to see whether this
/// context steps — see `frames`'s module docs.
pub const DEBUG_STEP_OFFSET: usize = std::mem::offset_of!(Ctx, stepping);

/// Byte offset of the word that holds back a released generator's `finally`
/// within [`Ctx`] (`nvs_ir::ir::InstKind::ReleaseHold`).
pub const RELEASE_HOLD_OFFSET: usize = std::mem::offset_of!(Ctx, release_hold);

/// Byte offset of the word that says a call has a lent slot within [`Ctx`]
/// (`nvs_ir::ir::InstKind::LendHold`).
pub const LENT_CALL_OFFSET: usize = std::mem::offset_of!(Ctx, lent_call);

/// Byte offset of the soft call-stack limit within [`Ctx`] — see the module
/// docs.
pub const STACK_LIMIT_OFFSET: usize = std::mem::offset_of!(Ctx, stack_limit);

/// Byte offset of the deadline handle within [`Ctx`] — see the module docs'
/// *The request's deadline* section, which owns why the word itself is the
/// tree's and this line holds only the way to it.
pub const DEADLINE_OFFSET: usize = std::mem::offset_of!(Ctx, deadline);

/// The bytes an x86-64 or AArch64 cache line holds, which is what
/// [`DEADLINE_OFFSET`] and its neighbours have to fit inside together.
///
/// Not a portability claim: a target with a wider line still holds them, and
/// one with a narrower line would cost a second load rather than be wrong.
pub const HOT_LINE_BYTES: usize = 64;

/// Byte offset of the static-property base pointer within [`Ctx`] — see the
/// module docs' *Static properties are request-scoped* section.
pub const STATICS_OFFSET: usize = std::mem::offset_of!(Ctx, statics);

/// Byte offset of the deprecation word within [`Ctx`] — see the module docs.
pub const DEPRECATED_OFFSET: usize = std::mem::offset_of!(Ctx, deprecated);

/// Byte offset of the call-table pointer within [`Ctx`] — see
/// [`Ctx::install_calls`].
pub const CALLS_OFFSET: usize = std::mem::offset_of!(Ctx, calls);

/// The depth [`Ctx::new`] asserts for a context nothing has put on a task
/// yet: **8 MiB of reserved address space**, the default Linux thread stack,
/// of which only the touched pages are ever resident.
///
/// A request never runs under it — `nvs-host` re-arms every task from the
/// coroutine stack it handed out, so `rule:errors/on-limit`'s call-stack
/// ceiling for a program is `nvs_host::stack::TASK_STACK_SIZE` and this number
/// bounds an embedder driving a [`Ctx`] on a thread's own stack. Stated as
/// `rule:programs/memory-priority` requires: address space and not resident
/// memory, and what it buys is a soft limit a deep recursion reaches before
/// the guard page rather than one sitting under the stack's own floor.
pub const STACK_CEILING: usize = 8 << 20;

/// The slice between [`Ctx::arm_stack_limit`]'s soft address and its hard one.
///
/// It is what a [`ThrownClass::Recursion`] unwinds in, and it is also the
/// slack that lets a **leaf** function skip the check entirely: its caller
/// passed the compare with this much stack still under it, so a frame that
/// allocates no further calls cannot cross the floor.
pub const STACK_RESERVE: usize = 256 << 10;

/// How much of a program's stack one crossing of its mark counts
/// ([`Ctx::count_stack_below`]): 32 KiB, so a program that uses all of its stack
/// makes 24 slow calls, once.
pub const STACK_STEP: usize = 32 << 10;

/// The stack [`Ctx::native_stack_step`] keeps above the hard floor: room for
/// one native step's frame and for the fault that ends the request.
///
/// 64 KiB, a quarter of [`STACK_RESERVE`], so the native threshold sits inside
/// the reserve and below the soft address compiled code throws at. The largest
/// native step today is a JSON decode level, about 8 KiB in a debug build.
pub const NATIVE_STEP_ROOM: usize = 64 << 10;

/// Which of `rule:errors/on-limit`'s resource limits stopped the request, as the tier-1 handler is told it.
///
/// The rule spells that handler's parameter `LimitReport`, and this is what the
/// report is built from: [`Ctx::run_limit_handler`] hands the callable an array
/// whose `limit` key is [`Limit::name`]. **An array and not a class**, because
/// the report is built where the breach is — in this crate, which holds no
/// `Core` class descriptor to instantiate one from and would have to reach into
/// `nvs-stdlib` to get one — and because a keyed array is the one shape a later
/// field can be added to without changing the signature of a handler already
/// written. What it spends is two allocations out of the rule's reserved slice, once
/// per request that both registers a handler and is stopped.
///
/// **A variant per enforced limit.** The rule lists more than these; call-stack
/// depth gains a variant in the slice that gives it a breach to report, since a
/// variant nothing can produce is a word in this report's vocabulary that no
/// handler could see.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// `[limits] memory`, reached at a helper boundary ([`crate::run_helper`])
    /// or at the safepoint poll.
    Memory,
    /// `[limits] cpu_time`, reached at the safepoint poll.
    CpuTime,
    /// `[limits] max_output`, reached at the safepoint poll — the one place it
    /// is reached, since [`Ctx::output_limit`]'s field doc has the write itself
    /// refusing nothing.
    Output,
    /// `[limits] max_script_depth`, reached where a `spawn script` would build
    /// a child past the ceiling — the one limit in this list that is not
    /// reached in flight, since nothing is over it until an isolate is asked
    /// for. [`Ctx::script_depth_breach`] is where the question is asked.
    ScriptDepth,
    /// `[limits] max_tasks`, reached where a spawn would run one child more
    /// than the ceiling allows. Like [`Self::ScriptDepth`] it is asked once, at
    /// the spawn, by [`Ctx::claim_task`].
    Tasks,
    /// `[limits] wall_time`, reached at the safepoint poll under
    /// [`SafepointFlags::WALL_TIME`], or by `Core\Time::sleep` where the sleep
    /// would end past it ([`Ctx::wall_time_breach`]).
    WallTime,
}

impl Limit {
    /// The `nvs.toml` directive's own spelling, which is what the report
    /// carries.
    ///
    /// The directive's name rather than a sentence: the one thing a handler can
    /// do with the report that reading the `FATAL`'s message cannot is branch on
    /// it, and the name an operator would raise is the name they already know.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::CpuTime => "cpu_time",
            Self::Output => "max_output",
            Self::ScriptDepth => "max_script_depth",
            Self::Tasks => "max_tasks",
            Self::WallTime => "wall_time",
        }
    }
}

impl Default for Ctx {
    fn default() -> Self {
        Self::stdout()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A request that ends before its exit hooks and its after-response work
    /// ran gives back the one reference it has to each of them.
    #[test]
    fn a_registration_that_never_ran_is_released_once_with_its_context() {
        let hook = crate::NvsStr::new(b"an exit hook, long enough for the heap");
        let work = crate::NvsStr::new(b"after-response work, long enough for the heap");
        let mut ctx = Ctx::buffered();
        for _ in 0..2 {
            ctx.push_exit_hook(Value::bytes(hook.clone()));
            ctx.defer(Value::bytes(work.clone()), 0)
                .expect("a request takes after-response work");
        }
        assert_eq!((hook.refcount(), work.refcount()), (3, 3));
        drop(ctx);
        assert_eq!((hook.refcount(), work.refcount()), (1, 1));
    }

    #[test]
    fn the_hot_words_come_first_and_are_a_word_apart() {
        assert_eq!(SAFEPOINT_OFFSET, 0);
        assert_eq!(DEBUG_FLAGS_OFFSET, 8);
        assert_eq!(DEADLINE_OFFSET, 16);
        assert_eq!(STACK_LIMIT_OFFSET, 24);
        assert_eq!(STATICS_OFFSET, 40);
        assert_eq!(DEPRECATED_OFFSET, 48);
        assert_eq!(CALLS_OFFSET, 56);
        // The offsets above are the arrangement; this is the property `rule:http-server/time-is-bounded-inside-a-helper`
        // actually buys with it, and it is what fails first when a field
        // is added rather than appended.
        for (name, offset) in [
            ("safepoint", SAFEPOINT_OFFSET),
            ("debug", DEBUG_FLAGS_OFFSET),
            ("deadline", DEADLINE_OFFSET),
            ("stack_limit", STACK_LIMIT_OFFSET),
            ("statics", STATICS_OFFSET),
            ("deprecated", DEPRECATED_OFFSET),
            ("calls", CALLS_OFFSET),
        ] {
            assert!(
                offset + size_of::<u64>() <= HOT_LINE_BYTES,
                "`{name}` at {offset} has left the hot line"
            );
        }
    }
}
