//! A task's stack: reserved wide, resident narrow, pooled per worker.
//!
//! `rule:concurrency/a-task-stack-is-reserved-wide-and-pooled`
//! is this policy's only home; what follows is how it is spelled here and
//! the facts about the platforms that make it true.
//!
//! # Reserved is not resident
//!
//! [`TASK_STACK_SIZE`] is a *reservation*. `corosensei`'s `DefaultStack` maps
//! the whole width with no access rights and then makes the usable part
//! writable (`mmap` + `mprotect` on Unix, `VirtualAlloc(MEM_RESERVE)` plus a
//! commit of the first page and the guard pages on Windows) — so a page a task
//! never touches is never backed by memory on any platform this runs on. A
//! shallow handler costs the handful of pages its frames actually wrote, and
//! 100k concurrent tasks is 100 GiB of *address space* in a 64-bit process
//! against a resident cost measured in what the handlers touched.
//!
//! **Linux bounds the mappings rather than the bytes**, and that is the limit
//! this width meets first. Each reservation leaves more than one VMA behind —
//! the `mmap` and the `mprotect` that opens the usable part — and a process may
//! hold only `vm.max_map_count` of them, a sysctl whose stock setting is well
//! under what a hundred thousand stacks needs. Nothing here can raise it, so
//! `scheduler`'s release-only width test demands it of the kernel and names the
//! sysctl when it is short, rather than shrinking to a width that would prove
//! the claim only where nobody doubted it. `docs/setup.md` § *Linux and macOS*
//! is what an operator does about it.
//!
//! **The stacks never take every mapping.** An idle connection is a task, so
//! without a limit of their own a client's connections take them all. The
//! allocator then gets no memory, and a failed allocation ends the process. So
//! [`TaskStack`] counts the stacks of the whole process, and a fresh one past
//! [`most_stacks`] is refused as if the system had refused it. The server's own
//! tasks stop at 13 sixteenths of the mappings and compiled code at 14, so
//! connections leave stacks for the requests on them. The last eighth is for the
//! allocator, threads and compiled units. What it spends: one atomic add per
//! fresh reservation and one per freed one, none for a pooled stack, and a read
//! of the sysctl per scheduler.
//!
//! What it spends, in the terms
//! `rule:programs/memory-priority` asks for: one
//! reservation per in-flight task, charged to the request that owns it, plus at
//! most the worker's cap of reservations held idle in each of its two pools, which is its
//! share of `[server] max_in_flight` on a serving core. Both are O(in-flight)
//! and neither grows with requests served.
//!
//! # Why the width is 1 MiB and not chosen freely
//!
//! `nvs_runtime`'s `STACK_RESERVE` is already 256 KiB of unwinding room between
//! the soft recursion limit and the hard floor
//! (`rule:errors/on-limit`). A stack
//! narrower than several times that would put the soft limit so close to its
//! own base that a handler would be refused before it had done anything; 1 MiB
//! leaves 768 KiB of ordinary depth above a reserve that is itself sized for
//! the throw. [`bounds`] is where the two meet.
//!
//! # Why a pool
//!
//! A stack is an `mmap`/`VirtualAlloc` pair and a request is not a thing to do
//! one of those for. A finished task's stack goes back to the worker's pool and
//! the next task takes it, so the syscall is paid once per concurrency level
//! rather than once per request. The pool is per worker and therefore never
//! shared, never locked and never `Send` — it lives in that worker's
//! [`Scheduler`](crate::Scheduler), which is `!Send` for the same reason
//! everything else on a core is.
//!
//! **A serving core caps its pool at its share of the server's idle stacks**:
//! `nvs serve` hands [`Scheduler::bound_pool_by`](crate::Scheduler::bound_pool_by)
//! a function reading admission's live number for one core
//! (`Admission::idle_stacks_per_core`), so a reload that moves
//! `max_in_flight` moves the cap at the next stack that comes back, and a
//! lowered cap frees the excess there. The number is `max_in_flight`, or fewer
//! where the stacks of all cores would not fit in the engine's memory reserve:
//! no balance counts an idle stack's pages. Without a cap the
//! pool's only bound is the most tasks the worker has had in flight at once,
//! so one burst would leave its stacks, and the pages they touched, resident
//! for the life of the worker. Handing a stack back to the OS past the cap is
//! the deliberate trade: the burst pays a syscall on the way down so the
//! steady state does not pay a footprint forever.
//!
//! A scheduler that is not a serving core has no admission number and keeps
//! that high-water mark. Each program's tasks are bounded by its `max_tasks`,
//! and `nvs run`'s scheduler ends with its one program, so a compiled-in
//! number here would bound nothing the work does not.
//!
//! # One pool per role
//!
//! A worker keeps two pools ([`Stacks`]): one for the server's own work — the
//! accept loop, a connection, a ticker — and one for compiled Novis code — an
//! isolate's task, a handler script, and every task beneath one of them
//! ([`Role`]). A child takes the pool of the task that spawned it. A pooled
//! stack keeps the pages its deepest task touched, so with one pool a
//! connection that took a stack a program had grown deep kept the program's
//! pages for a task that needs a few. With two, a connection's stack stays at a
//! connection's depth. Each pool has the cap, so a serving core may hold twice
//! its share idle: what a waiting request holds in flight, a connection stack
//! and a program stack.
//!
//! # The idle trim
//!
//! A pooled stack keeps every page it was given, so the pages of a burst stay
//! resident after it. When the core is about to wait with nothing ready and
//! has taken no stack for a whole [`TRIM_INTERVAL`], each idle stack that came
//! back since the last trim gives back its pages, except its top
//! [`KEPT_RESIDENT`] bytes: `madvise(MADV_DONTNEED)` on Unix and
//! `DiscardVirtualMemory` on Windows. A stack keeps its mapping and its place in
//! the pool, so the next task pays page faults and no `mmap`.
//!
//! The trim never runs on a give, which would be a system call per request, and
//! never while the core is busy, which would fault the pages of a hot stack back
//! in once a second. A stack a program grew deep is the exception, below. While a
//! stack waits for its trim, the core's wait is
//! bounded by the interval, so a core that then goes quiet wakes at most twice
//! more to trim. A trim is not a scrubbing guarantee: on macOS the old bytes may
//! stay. Novis code cannot read them, because the language is memory-safe.
//!
//! A stack is not cleared when it goes back to the pool, so a busy core gives
//! the next task the last task's bytes on every platform. Declined: clearing
//! the used part on each give. It costs latency on every request, and the
//! allocator's block cache reuses freed heap memory the same way. A read of
//! old bytes is a memory-safety bug in compiled code, and clearing one of the
//! two would not close it.
//!
//! What it spends: one system call per idle stack per trim on Unix and a few on
//! Windows, and up to two wakes of a quiet core. It gives back all but 8 KiB of
//! each trimmed stack.
//!
//! # A stack that a program grew deep
//!
//! A program that recursed leaves up to 1 MiB resident on its stack. The
//! call-stack check counts what it reaches past
//! [`PROGRAM_STACK_OUTSIDE_HEAP`] toward the server's memory
//! (`nvs_runtime::Ctx::count_stack_below`), [`Task`](crate::scheduler) adds it
//! up, and [`TaskStack`] keeps the sum for as long as the pages stay. So the next
//! task on the stack counts them from its start, and the mark it is checked
//! against begins below them.
//!
//! No balance counts an idle stack, so a capped pool keeps at most
//! [`DEEP_PER_IDLE_STACK`] of such bytes per stack of its cap. A stack past that
//! gives its pages back as it comes back, and stays in the pool. That is one
//! system call, and the page faults of the next deep call, for each deep stack a
//! core has past its share.
//!
//! # The long idle frees every idle stack
//!
//! A trim keeps a stack's mapping, and on Windows its committed pages:
//! `DiscardVirtualMemory` gives back the pages' contents, not the commit. So
//! the pool's committed bytes stayed at the deepest stacks of the busiest
//! burst the core ever served, and the resting memory depended on that
//! history. Once the core ran no work for `crate::quiet::LONG_IDLE`, it frees
//! every idle stack of both pools ([`Stacks::free_idle`]). The pools keep
//! their lists' room, so freeing them allocates and frees no heap byte.
//!
//! What it spends: after ten minutes with no work, the next burst pays one
//! reservation per task it runs at once, as the core's first burst did.
//!
//! # What a sleeping program touches
//!
//! An isolate's task that sleeps as `Core\Time::sleep` does, on a fresh stack,
//! has 1 page resident in a release build on Windows and 2 in a debug one. The
//! task's entry, `corosensei`'s start and the closure in `Scheduler::start`, is
//! 0.4 KiB in release, because no frame holds a `Ctx` by value: the context is
//! boxed where it is spawned, and the box is what the task's `Finished` gives
//! back. No frame of the host's path is worth splitting, and [`KEPT_RESIDENT`]
//! covers it whole.
//! `a_sleeping_program_touches_the_pages_its_own_frames_need` holds the host's
//! part to its count. A pooled stack also keeps the pages a deeper call
//! touched before it returned, until the idle trim.
//!
//! # What a waiting request holds
//!
//! `nvs-cli`'s `a_waiting_request_holds_its_connection_and_its_isolate_on_the_heap`
//! opens 32 connections to one core and then sends a request on each whose
//! program sleeps. It reads the heap and, in a debug build,
//! [`crate::counts::StackPages`] at each step. A release build measured with
//! that reading turned on by hand gives the stack figures below; the test holds
//! the debug ones.
//!
//! A waiting request has about 7 pages of stack resident in release, 19 in
//! debug:
//!
//! - **An idle connection, 3.1 pages (8.3 in debug)** on its connection's
//!   stack. The frame it parks in is `nvs_server`'s connection drive, inlined
//!   into the accept loop's spawn, 7.9 KiB in release. About 2.4 KiB of that is
//!   the connection's own state: `hyper`'s connection, 1,264 bytes, its I/O
//!   adapter and its service. The rest is the drive loop's temporaries.
//! - **Its request, 2.9 more pages (8.0)** on the connection's stack. None of it
//!   is a frame held while the request waits: `hyper`'s dispatch down to the
//!   service is 4.6 KiB, and `crate::isolate`'s start 4.6 KiB more, with the
//!   child context's making below it. Each has returned before the connection
//!   parks, and its pages stay resident until the idle trim.
//! - **Its program, 1.0 page (3.0)** on the program's own stack, which is the
//!   host's path above and little more.
//!
//! The frames were found by reading the stack pointer against the resident
//! pages at each step of a release build. Three were made smaller, and a
//! waiting request's stack went from 10 pages to 7. The isolate's start moved
//! its context by value four times, 10.3 KiB, and every task's entry returned
//! its context by value, 4.1 KiB. The context is now boxed where it is made and
//! stays in that box until the task's `Finished` is dropped. The drive's code
//! for a connection that has ended, the upgrade hand-over and the close, is out
//! of line, 1.2 KiB less in the parked frame. What the box spends: nothing
//! more. It is the one heap block per task the scheduler allocated before,
//! made at the spawn and not at the start. It also saves the copies on the
//! request path.
//!
//! What is left is the parked drive's frame and the pages the request's start
//! touched. Moving the start onto another stack would make every request switch
//! stacks to save one or two pages per waiting request, and is not done.
//!
//! Its heap on the serving core is about 26 KiB, measured in a debug build:
//!
//! - **The connection, about 22 KiB.** `hyper`'s read buffer and its header
//!   write buffer, 8 KiB each, sized inside `hyper` with no setting to change
//!   them. The future that serves the connection's requests, about 2.4 KiB,
//!   which `hyper` boxes. The connection task's `Ctx`, 1,872 bytes, and about
//!   1 KiB of small cells and handles.
//! - **The request, about 3.7 KiB.** The isolate's `Ctx`, 1,872 bytes and
//!   about 550 more of its own, and the request's parsed head and slots.
//!
//! Two 8 KiB parts were not needed per request and are gone. The read scratch
//! of `nvs_server::io` is one per core, because no read parks while it holds
//! it. The access line copies the request path out of the head, so `hyper`
//! reuses its read buffer: a clone of the `Uri` kept that buffer for the whole
//! request, and `hyper` read the next bytes into a second one.
//!
//! # A coroutine's stack
//!
//! [`suspendable`] runs a parse that stops in the middle and goes on in a
//! later call. It runs on a stack of its own, [`COROUTINE_STACK_SIZE`]
//! reserved, made with the coroutine and freed when it drops.
//!
//! What it spends: one reservation per coroutine in flight, O(in-flight) and
//! never O(requests), plus the pages its parse touched.

use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[cfg(windows)]
use corosensei::stack::StackTebFields;
use corosensei::stack::{DefaultStack, Stack, StackPointer};
use corosensei::{Coroutine, CoroutineResult, Yielder};
use nvs_runtime::budget::{CONNECTION_OUTSIDE_HEAP, PROGRAM_STACK_OUTSIDE_HEAP};

use crate::tsan::Fiber;

/// The address space one task's stack reserves, guard page excluded.
///
/// Reserved, not committed — this module's docs own why that distinction is the
/// whole footprint answer, and why the number is 1 MiB rather than anything
/// else. Public because it is the quantity an admission decision counts ahead
/// of time (`rule:http-server/a-wedged-core-is-detected-by-its-deadline`), which is the only thing outside this crate that has
/// a reason to know it.
pub const TASK_STACK_SIZE: usize = 1 << 20;

/// How many [`TaskStack`]s this process has, in use and idle.
static STACKS: AtomicUsize = AtomicUsize::new(0);

/// How many mappings the system lets this process have, as [`Stacks::new`] last
/// read it. `usize::MAX` where the system names no limit.
static MAPPINGS: AtomicUsize = AtomicUsize::new(usize::MAX);

/// How many mappings the system lets this process have: `vm.max_map_count` on
/// Linux. `usize::MAX` on Windows and macOS, which limit no such count, and
/// where the number cannot be read.
fn allowed_mappings() -> usize {
    if cfg!(target_os = "linux") {
        std::fs::read_to_string("/proc/sys/vm/max_map_count")
            .ok()
            .and_then(|read| read.trim().parse().ok())
            .unwrap_or(usize::MAX)
    } else {
        usize::MAX
    }
}

/// The most stacks the process may have for one more of `role` to be made,
/// where the system allows `mappings`. A stack takes two mappings. The module
/// doc's *Reserved is not resident* owns the shares.
fn most_stacks(role: Role, mappings: usize) -> usize {
    let sixteenths = match role {
        Role::Host => 13,
        Role::Program => 14,
    };
    mappings / 16 * sixteenths / 2
}

/// One stack's place in [`STACKS`], given back when it drops.
struct Counted;

impl Counted {
    /// A place for one more stack, or an error where the process has `most`.
    fn within(most: usize) -> std::io::Result<Self> {
        let before = STACKS.fetch_add(1, Ordering::Relaxed);
        let counted = Self;
        if before >= most {
            return Err(std::io::Error::other(
                "the process has as many tasks as `vm.max_map_count` leaves room for",
            ));
        }
        Ok(counted)
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        STACKS.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A stack that counts toward the process's mappings while it exists.
pub(crate) struct TaskStack {
    // Declared first, so the mappings are gone before the place is free.
    stack: DefaultStack,
    _counted: Counted,
    /// The bytes below [`PROGRAM_STACK_OUTSIDE_HEAP`] that programs reached on
    /// this stack since its pages last went back.
    deep: usize,
}

impl TaskStack {
    /// Adds what the task that ran on this stack grew it by.
    pub(crate) fn deepen(&mut self, by: usize) {
        self.deep = self.deep.saturating_add(by);
    }

    /// The address above which this stack's bytes are counted already.
    pub(crate) fn mark(&self) -> usize {
        self.base()
            .get()
            .saturating_sub(PROGRAM_STACK_OUTSIDE_HEAP.unsigned_abs())
            .saturating_sub(self.deep)
    }

    /// Reserves `size` bytes for a task of `role`.
    ///
    /// # Errors
    ///
    /// The operating system's error where it refuses the reservation, and one
    /// of its own where the process has [`most_stacks`] already.
    pub(crate) fn new(role: Role, size: usize) -> std::io::Result<Self> {
        let counted = Counted::within(most_stacks(role, MAPPINGS.load(Ordering::Relaxed)))?;
        Ok(Self {
            stack: DefaultStack::new(size)?,
            _counted: counted,
            deep: 0,
        })
    }
}

#[allow(
    unsafe_code,
    reason = "a coroutine takes any type that owns a stack, and every method is `DefaultStack`'s own"
)]
// SAFETY: `DefaultStack` has the guard page and the usable bytes the trait asks for. It is a
// private field that nothing replaces, so both stay for as long as this value does.
unsafe impl Stack for TaskStack {
    #[inline]
    fn base(&self) -> StackPointer {
        self.stack.base()
    }

    #[inline]
    fn limit(&self) -> StackPointer {
        self.stack.limit()
    }

    #[cfg(windows)]
    #[inline]
    fn teb_fields(&self) -> StackTebFields {
        self.stack.teb_fields()
    }

    #[cfg(windows)]
    #[inline]
    fn update_teb_fields(&mut self, stack_limit: usize, guaranteed_stack_bytes: usize) {
        self.stack
            .update_teb_fields(stack_limit, guaranteed_stack_bytes);
    }
}

/// The address space a [`suspendable`] coroutine reserves, guard page
/// excluded.
///
/// 256 KiB. The one caller, `Core\Json::decodeEach`, reads with loops whose
/// frames do not grow with the document, so its stack holds a few frames at
/// any depth. A debug build's frames are several times a release build's, and
/// this width holds them with room left over.
const COROUTINE_STACK_SIZE: usize = 256 << 10;

/// A coroutine that runs on a stack of its own, for a parse that stops in the
/// middle and goes on in a later call.
///
/// A parse a `foreach` loop drives stops after each element and goes on at the
/// next `advance()`, so its frames have to live between calls:
/// `Core\Json::decodeEach` is the caller. `body` runs inside [`native_frame`],
/// as every closure handed to `corosensei` does.
///
/// `body` must not call compiled Novis code. The context's recursion limit is
/// armed for the task's stack, so a Novis frame on this one would be checked
/// against the wrong bounds. A coroutine dropped while it is suspended unwinds
/// its stack, so every value its frames own is dropped then.
///
/// **What it spends:** [`COROUTINE_STACK_SIZE`] of address space per
/// coroutine, of which only the pages the parse touches are committed. It is
/// freed when the coroutine drops, so it is O(walks in flight).
///
/// # Errors
///
/// [`TaskStack::new`]'s.
pub fn suspendable<I: 'static, Y: 'static, R: 'static>(
    body: impl FnOnce(&Yielder<I, Y>, I) -> R + 'static,
) -> std::io::Result<Suspendable<I, Y, R>> {
    let stack = TaskStack::new(Role::Program, COROUTINE_STACK_SIZE)?;
    Ok(Suspendable {
        coro: Coroutine::with_stack(stack, move |yielder: &Yielder<I, Y>, input: I| {
            native_frame(|| body(yielder, input))
        }),
        fiber: Fiber::new(),
    })
}

/// The address space [`on_deep_stack`] reserves, guard page excluded.
///
/// 8 MiB, the width of `nvs`'s own main thread. Each caller walks a tree whose
/// depth is bounded. `a_parse_needs_none_of_its_callers_stack` and
/// `the_deepest_tree_is_written_as_markdown_on_a_small_stack` in `nvs-stdlib`
/// run the deepest ones on a debug build, whose frames are several times a
/// release build's.
pub(crate) const DEEP_STACK_SIZE: usize = 8 << 20;

/// Runs `f` on a stack of its own, wide enough for a native recursion whose
/// depth is bounded but does not fit what is left of a task's stack.
///
/// A task's stack is [`TASK_STACK_SIZE`], and the program may have used most of
/// it before it calls a member. So a member that recurses many levels deep
/// cannot count on any part of it. `Core\Ast::parse` calls this, and so does
/// `Core\Markdown::fromHtml` for a tree that nests deeply.
///
/// `f` must not call compiled Novis code and must not park. The context's
/// recursion limit is armed for the task's stack, and a task that parks here
/// would leave its frames on a stack the scheduler does not know. A panic in
/// `f` goes on in the caller.
///
/// **What it spends:** [`DEEP_STACK_SIZE`] of address space per call, of which
/// only the pages `f` touches are committed. Nothing parks here, so a core has
/// at most one, and it is freed when the call returns. It also costs one
/// reservation and one release, a few system calls per call.
///
/// # Errors
///
/// The operating system's error where it refuses to reserve the stack.
pub fn on_deep_stack<R>(f: impl FnOnce() -> R) -> std::io::Result<R> {
    // Miri cannot run a stack switch, and its own stack does not overflow.
    if cfg!(miri) {
        return Ok(f());
    }
    let stack = DefaultStack::new(DEEP_STACK_SIZE)?;
    // The panic is caught on the stack it happened on, because `Fiber::around`
    // needs its switch to return.
    let ended = Fiber::new().around(|| {
        corosensei::on_stack(stack, || {
            native_frame(|| std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)))
        })
    });
    Ok(ended.unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
}

/// A coroutine [`suspendable`] made.
///
/// Every switch onto its stack is bracketed by a ThreadSanitizer fiber switch,
/// as a scheduler task's is ([`crate::tsan`]). A parse suspends with its frames
/// still open, so without the bracket the sanitizer's shadow call stack would
/// pop the caller's frames for the parse's. That holds for [`Self::resume`]
/// and for the forced unwind a drop makes while the parse is suspended.
pub struct Suspendable<I, Y, R> {
    coro: Coroutine<I, Y, R, TaskStack>,
    /// A zero-sized nothing in every build but the sanitizer leg's.
    fiber: Fiber,
}

impl<I, Y, R> Suspendable<I, Y, R> {
    /// Runs the coroutine until it yields or returns, as
    /// [`Coroutine::resume`] does.
    pub fn resume(&mut self, input: I) -> CoroutineResult<Y, R> {
        let Self { coro, fiber } = self;
        fiber.around(|| coro.resume(input))
    }
}

impl<I, Y, R> Drop for Suspendable<I, Y, R> {
    /// Unwinds a suspended parse inside the fiber bracket. `Coroutine`'s own
    /// drop would make the same switch with nothing to announce it. A
    /// coroutine that never started or already returned switches no stack.
    fn drop(&mut self) {
        let Self { coro, fiber } = self;
        if coro.started() && !coro.done() {
            fiber.around(|| coro.force_unwind());
        }
    }
}

impl<I, Y, R> std::fmt::Debug for Suspendable<I, Y, R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Suspendable").finish_non_exhaustive()
    }
}

/// Calls `f` in a frame of its own: the one wrapper every closure handed to
/// `corosensei` runs inside.
///
/// On x86_64 Windows `corosensei` calls the closure from an
/// `extern "sysv64-unwind"` entry, and LLVM compiles a cleanup funclet under
/// its parent's convention. So a drop the optimizer inlines into that entry
/// saves only SysV's callee-saved registers, and clobbers the `rsi`, `rdi` and
/// `xmm6`–`xmm15` that the C++ runtime calling the funclet expects kept. The
/// runtime then reads through a zeroed register (an access violation at
/// address `0x4`) as soon as a panic unwinds out of `f`, which a forced unwind
/// of every cancelled task does. Kept out of line, `f` is a Rust function
/// under the Win64 convention, and its funclets save what Win64 requires.
/// [`crate::scheduler`]'s `Task::force_unwind` records the evidence, and
/// `tests/forced_unwind.rs` on the `proof` profile is the test that crashed
/// without it.
///
/// **What it costs:** one call per task start and per coroutine start, on
/// x86_64 Windows alone. Every other target inlines it away.
#[cfg_attr(all(windows, target_arch = "x86_64"), inline(never))]
#[cfg_attr(not(all(windows, target_arch = "x86_64")), inline)]
pub(crate) fn native_frame<R>(f: impl FnOnce() -> R) -> R {
    f()
}

/// The `(base, ceiling)` pair `Ctx::arm_stack_limit` wants for a task running
/// on `stack`.
///
/// The ceiling is [`TASK_STACK_SIZE`] and **not** `base - limit`, which is the
/// mistake this function exists to make impossible: `corosensei`'s `limit()` is
/// documented to include the guard pages, so arming from it would put the hard
/// floor *below* the guard and the overflow would fault before the limit ever
/// compared unequal. Every platform rounds its allocation up from the requested
/// size, so `base - TASK_STACK_SIZE` is at or above the first usable byte and
/// the floor is always inside memory the task may write.
pub(crate) fn bounds(stack: &TaskStack) -> (usize, usize) {
    (stack.base().get(), TASK_STACK_SIZE)
}

/// How long a core must go without taking a stack before its pools give their
/// pages back, and so the most often a trim runs. The module doc's *The idle
/// trim* owns why.
pub(crate) const TRIM_INTERVAL: Duration = Duration::from_secs(1);

/// The top of a pooled stack a trim leaves resident: the pages the next task's
/// first frames write.
pub(crate) const KEPT_RESIDENT: usize = 8 << 10;

/// How many deep bytes a capped pool keeps per stack of its cap: what is left of
/// the figure `nvs_server`'s admission sizes the cap by, once a program's usual
/// stack is taken off. The module doc's *A stack that a program grew deep* owns it.
const DEEP_PER_IDLE_STACK: usize =
    (CONNECTION_OUTSIDE_HEAP - PROGRAM_STACK_OUTSIDE_HEAP).unsigned_abs();

/// Which pool a task's stack comes from. The module doc's *One pool per role*
/// owns the split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// The server's own work: the accept loop, a connection, a ticker.
    Host,
    /// Compiled Novis code: an isolate's task, a handler script, and every
    /// task beneath one of them.
    Program,
}

/// One worker's two pools and the trim that serves both.
///
/// Not `Send`, for [`StackPool`]'s reason.
#[derive(Debug)]
pub(crate) struct Stacks {
    host: StackPool,
    program: StackPool,
    /// When the core last asked whether it was idle a whole interval.
    checked: Instant,
    /// Whether a stack was taken since [`Self::checked`].
    taken: bool,
}

impl Stacks {
    /// Two empty pools with no cap. Reads how many mappings the process may
    /// have, so no task's start does.
    pub(crate) fn new() -> Self {
        MAPPINGS.store(allowed_mappings(), Ordering::Relaxed);
        Self {
            host: StackPool::new(Role::Host),
            program: StackPool::new(Role::Program),
            checked: Instant::now(),
            taken: false,
        }
    }

    fn pool(&mut self, role: Role) -> &mut StackPool {
        match role {
            Role::Host => &mut self.host,
            Role::Program => &mut self.program,
        }
    }

    /// A stack for a task of `role`, from that role's pool. A program's stack counts toward the
    /// server's memory until [`Self::give`] has it back
    /// ([`nvs_runtime::budget::program_stack_taken`]).
    ///
    /// # Errors
    ///
    /// [`StackPool::take`]'s.
    pub(crate) fn take(&mut self, role: Role) -> std::io::Result<TaskStack> {
        self.taken = true;
        let stack = self.pool(role).take()?;
        if role == Role::Program {
            nvs_runtime::budget::program_stack_taken(stack.deep);
        }
        #[cfg(debug_assertions)]
        LIVE.with_borrow_mut(|live| live.push((role, stack.base().get())));
        Ok(stack)
    }

    /// A finished task's stack, back to the pool of the role it was taken for.
    pub(crate) fn give(&mut self, role: Role, stack: TaskStack) {
        #[cfg(debug_assertions)]
        LIVE.with_borrow_mut(|live| {
            let base = stack.base().get();
            if let Some(at) = live.iter().position(|&(_, live)| live == base) {
                live.swap_remove(at);
            }
        });
        if role == Role::Program {
            nvs_runtime::budget::program_stack_given_back(stack.deep);
        }
        self.pool(role).give(stack);
    }

    /// Caps each pool at what `cap` returns, read each time a stack comes back.
    pub(crate) fn bound_by(&mut self, cap: Rc<dyn Fn() -> usize>) {
        self.host.cap = Some(Rc::clone(&cap));
        self.program.cap = Some(cap);
    }

    /// How many stacks are idle in both pools.
    pub(crate) fn pooled(&self) -> usize {
        self.host.pooled() + self.program.pooled()
    }

    /// Makes room for `tasks` idle stacks in each pool, so a stack given back
    /// does not grow the pool's list. [`crate::Scheduler::reserve_for_serving`]
    /// says why.
    pub(crate) fn reserve(&mut self, tasks: usize) {
        self.host.free.reserve(tasks);
        self.program.free.reserve(tasks);
        #[cfg(debug_assertions)]
        LIVE.with_borrow_mut(|live| live.reserve(tasks));
    }

    /// How many stacks are idle in `role`'s pool.
    #[cfg(test)]
    pub(crate) fn pooled_for(&self, role: Role) -> usize {
        match role {
            Role::Host => self.host.pooled(),
            Role::Program => self.program.pooled(),
        }
    }

    /// Called when the core is about to wait with nothing ready. Trims every
    /// idle stack a trim has not reached yet once the core has taken no stack
    /// for a whole [`TRIM_INTERVAL`], and returns how long the wait may last
    /// before the next call is due. `None` when no stack is left to trim, so
    /// the wait is not bounded for it.
    pub(crate) fn idle_wait(&mut self, now: Instant) -> Option<Duration> {
        if !self.host.untrimmed() && !self.program.untrimmed() {
            return None;
        }
        let since = now.saturating_duration_since(self.checked);
        if since < TRIM_INTERVAL {
            return Some(TRIM_INTERVAL - since);
        }
        if !self.taken {
            self.host.trim();
            self.program.trim();
        }
        self.taken = false;
        self.checked = now;
        (self.host.untrimmed() || self.program.untrimmed()).then_some(TRIM_INTERVAL)
    }

    /// Frees every idle stack of both pools, with its mapping, and keeps the
    /// pools' room. The module doc's *The long idle frees every idle stack*
    /// says when and why.
    pub(crate) fn free_idle(&mut self) {
        self.host.clear();
        self.program.clear();
    }

    /// Makes every reservation either pool would make from now on fail.
    #[cfg(any(test, debug_assertions))]
    pub(crate) fn refuse_fresh(&mut self) {
        self.host.refuse_fresh();
        self.program.refuse_fresh();
    }
}

#[cfg(debug_assertions)]
thread_local! {
    /// The role and base of every stack this thread's [`Stacks`] handed to a
    /// task and has not taken back, for [`live_resident_pages`].
    static LIVE: std::cell::RefCell<Vec<(Role, usize)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// How many pages are resident on the stacks this thread's tasks run on now,
/// the host's and the programs', in that order. A stack whose task was dropped
/// with its scheduler is still listed, and its range reads as not resident.
#[cfg(debug_assertions)]
pub(crate) fn live_resident_pages() -> (usize, usize) {
    LIVE.with_borrow(|live| {
        live.iter().fold((0, 0), |(host, program), &(role, base)| {
            let pages = resident_pages(base - TASK_STACK_SIZE, TASK_STACK_SIZE);
            match role {
                Role::Host => (host + pages, program),
                Role::Program => (host, program + pages),
            }
        })
    })
}

/// How many pages of the `len` bytes at `start` are resident. A range that is
/// not mapped has none.
#[cfg(all(any(test, debug_assertions), target_os = "linux"))]
pub(crate) fn resident_pages(start: usize, len: usize) -> usize {
    let page = 4096;
    let mut flags = vec![0_u8; len.div_ceil(page)];
    #[expect(
        unsafe_code,
        reason = "`mincore` has no `std` spelling; the vector has one byte per page of the range"
    )]
    // SAFETY: the range is page aligned, and `flags` has one byte per page of it.
    // An unmapped range fails with `ENOMEM` and writes nothing.
    let read = unsafe {
        libc::mincore(
            std::ptr::with_exposed_provenance_mut::<libc::c_void>(start),
            len,
            flags.as_mut_ptr(),
        )
    };
    if read != 0 {
        return 0;
    }
    flags.iter().filter(|flag| **flag & 1 == 1).count()
}

/// [`resident_pages`] on Windows, through the working set.
#[cfg(all(any(test, debug_assertions), windows))]
pub(crate) fn resident_pages(start: usize, len: usize) -> usize {
    use windows_sys::Win32::System::ProcessStatus::{
        K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let page = 4096;
    let mut pages: Vec<PSAPI_WORKING_SET_EX_INFORMATION> = (0..len.div_ceil(page))
        .map(|n| PSAPI_WORKING_SET_EX_INFORMATION {
            VirtualAddress: std::ptr::with_exposed_provenance_mut(start + n * page),
            ..Default::default()
        })
        .collect();
    let bytes = u32::try_from(size_of_val(pages.as_slice())).expect("a small query");
    #[expect(
        unsafe_code,
        reason = "`QueryWorkingSetEx` has no `std` spelling; the buffer is `bytes` long"
    )]
    // SAFETY: the buffer is live and `bytes` long, and the handle is this process's.
    let read =
        unsafe { K32QueryWorkingSetEx(GetCurrentProcess(), pages.as_mut_ptr().cast(), bytes) };
    assert_ne!(read, 0, "QueryWorkingSetEx failed");
    #[expect(
        unsafe_code,
        reason = "both fields of the union are a `usize` of flags"
    )]
    // SAFETY: every bit pattern of the union is valid.
    pages
        .iter()
        .filter(|page| unsafe { page.VirtualAttributes.Flags } & 1 == 1)
        .count()
}

/// [`resident_pages`] where there is no query: it counts every page.
#[cfg(all(any(test, debug_assertions), not(any(target_os = "linux", windows))))]
pub(crate) fn resident_pages(_start: usize, len: usize) -> usize {
    len / 4096
}

/// A stack idle in a pool, and whether its pages may still be resident.
struct Pooled {
    stack: TaskStack,
    /// `false` once a trim gave its pages back, until a task takes it again.
    resident: bool,
}

impl Pooled {
    /// Gives the stack's pages back, except its top [`KEPT_RESIDENT`] bytes.
    fn discard(&mut self) {
        let base = self.stack.base().get();
        // `bounds`' floor: at or above the first byte the task may write,
        // so the range is inside the stack's writable part.
        let floor = base - TASK_STACK_SIZE;
        discard(floor, base - KEPT_RESIDENT - floor);
        self.stack.deep = 0;
        self.resident = false;
    }
}

/// One role's supply of task stacks on one worker.
///
/// Not `Send`: it holds no lock because it is never reached from a second
/// thread, which is the same structural property [`crate::Scheduler`] carries
/// and for the same reason.
pub(crate) struct StackPool {
    /// Whose stacks these are, which decides how many the process may have.
    role: Role,
    free: Vec<Pooled>,
    /// The sum of [`TaskStack::deep`] over `free`.
    deep: usize,
    /// How many idle stacks the pool keeps, read each time one comes back.
    /// `None` keeps every one, so the pool is bounded by the most tasks its
    /// scheduler has had in flight at once. The module doc owns which
    /// schedulers have a cap.
    cap: Option<Rc<dyn Fn() -> usize>>,
    /// Whether a fresh reservation fails, which only a test sets.
    #[cfg(any(test, debug_assertions))]
    refuse_fresh: bool,
}

impl std::fmt::Debug for StackPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // A stack's address says nothing a reader can use and would differ
        // between runs; how many are idle is the only interesting fact.
        f.debug_struct("StackPool")
            .field("pooled", &self.free.len())
            .field("cap", &self.cap.as_ref().map(|cap| cap()))
            .finish()
    }
}

impl StackPool {
    /// An empty pool with no cap of its own.
    pub(crate) fn new(role: Role) -> Self {
        Self {
            role,
            free: Vec::new(),
            deep: 0,
            cap: None,
            #[cfg(any(test, debug_assertions))]
            refuse_fresh: false,
        }
    }

    /// An empty pool that keeps at most `cap` idle stacks.
    #[cfg(test)]
    pub(crate) fn with_cap(cap: usize) -> Self {
        let mut pool = Self::new(Role::Host);
        pool.bound_by(Rc::new(move || cap));
        pool
    }

    /// Keeps at most what `cap` returns idle, from the next stack given back.
    #[cfg(test)]
    pub(crate) fn bound_by(&mut self, cap: Rc<dyn Fn() -> usize>) {
        self.cap = Some(cap);
    }

    /// A stack for a task, recycled if the pool has one and freshly reserved if
    /// it does not.
    ///
    /// # Errors
    ///
    /// [`TaskStack::new`]'s, when the pool is empty.
    /// [`crate::Scheduler`] ends the task the stack was for as a limit
    /// (`rule:errors/on-limit`), so a refusal fails that task's request and
    /// the worker goes on serving the others.
    pub(crate) fn take(&mut self) -> std::io::Result<TaskStack> {
        if let Some(pooled) = self.pop() {
            return Ok(pooled.stack);
        }
        #[cfg(any(test, debug_assertions))]
        if self.refuse_fresh {
            return Err(std::io::Error::other("the test refused the reservation"));
        }
        TaskStack::new(self.role, TASK_STACK_SIZE)
    }

    /// Makes every reservation this pool would make from now on fail, so a
    /// test can reach the refusal without exhausting the address space.
    #[cfg(any(test, debug_assertions))]
    pub(crate) fn refuse_fresh(&mut self) {
        self.refuse_fresh = true;
    }

    /// Takes a finished task's stack back, keeping it for the next task unless
    /// the pool is already at its cap. A cap lowered since the last call frees
    /// the idle stacks past it here.
    pub(crate) fn give(&mut self, stack: TaskStack) {
        let mut pooled = Pooled {
            stack,
            resident: true,
        };
        let cap = self.cap.as_ref().map_or(usize::MAX, |cap| cap());
        if self.free.len() < cap {
            let deep = self.deep.saturating_add(pooled.stack.deep);
            if pooled.stack.deep > 0 && deep > cap.saturating_mul(DEEP_PER_IDLE_STACK) {
                pooled.discard();
            }
            self.deep = self.deep.saturating_add(pooled.stack.deep);
            self.free.push(pooled);
        }
        while self.free.len() > cap {
            self.pop();
        }
    }

    /// Takes the idle stack that came back last off the list.
    fn pop(&mut self) -> Option<Pooled> {
        let pooled = self.free.pop()?;
        self.deep = self.deep.saturating_sub(pooled.stack.deep);
        Some(pooled)
    }

    /// Frees every idle stack and keeps the list's room.
    fn clear(&mut self) {
        self.free.clear();
        self.deep = 0;
    }

    /// How many stacks are idle in this pool.
    pub(crate) fn pooled(&self) -> usize {
        self.free.len()
    }

    /// Whether an idle stack here may still hold pages a trim would give back.
    fn untrimmed(&self) -> bool {
        self.free.iter().any(|pooled| pooled.resident)
    }

    /// Gives back the pages of every idle stack a trim has not reached since
    /// it came back, except its top [`KEPT_RESIDENT`] bytes. One system call
    /// per such stack on Unix, and a few on Windows.
    fn trim(&mut self) {
        for pooled in self.free.iter_mut().filter(|pooled| pooled.resident) {
            pooled.discard();
        }
        self.deep = 0;
    }
}

/// Tells the OS the `len` bytes at `start`, inside an idle pooled stack, hold
/// nothing, so it may take their pages back. A failure leaves them resident,
/// which costs memory and nothing else, so it is ignored.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn discard(start: usize, len: usize) {
    // `madvise` rounds a length up to whole pages. On a host whose pages are
    // larger than 4 KiB that would reach into the kept top, so the range ends
    // at the last whole page below it instead.
    #[expect(
        unsafe_code,
        reason = "`sysconf` has no `std` spelling; it reads a constant of the process"
    )]
    // SAFETY: `_SC_PAGESIZE` is a valid name, and the call writes no memory.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    let page = usize::try_from(page).unwrap_or(4096).max(1);
    let len = ((start + len) / page * page).saturating_sub(start);
    if len == 0 {
        return;
    }
    #[expect(
        unsafe_code,
        reason = "`madvise` has no `std` spelling. The range is inside the writable part of a \
                  stack this pool owns and no task runs on, so no live frame is in it. A page \
                  read after `MADV_DONTNEED` reads as zero on Linux and keeps or loses its old \
                  bytes on macOS, and the next task writes every frame before it reads one."
    )]
    // SAFETY: as the reason above says, nothing reads these bytes until a new
    // task's frames write them.
    let _ = unsafe {
        libc::madvise(
            std::ptr::with_exposed_provenance_mut::<libc::c_void>(start),
            len,
            libc::MADV_DONTNEED,
        )
    };
}

/// [`discard`] on Windows: `DiscardVirtualMemory` over each committed,
/// read-write region of the range. The pages stay committed, so the guard page
/// `corosensei` moves down a growing stack still works. The reserved pages
/// below it are skipped, because the call fails on a range that holds one.
#[cfg(windows)]
fn discard(start: usize, len: usize) {
    use windows_sys::Win32::System::Memory::{
        DiscardVirtualMemory, MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualQuery,
    };
    let end = start + len;
    let mut at = start;
    while at < end {
        let mut info = MEMORY_BASIC_INFORMATION::default();
        #[expect(
            unsafe_code,
            reason = "`VirtualQuery` has no `std` spelling. It reads the attributes of an address \
                      this pool's stack reserved, into a stack struct this call owns."
        )]
        // SAFETY: the out-parameter is a live, correctly sized struct.
        let filled = unsafe {
            VirtualQuery(
                std::ptr::with_exposed_provenance::<std::ffi::c_void>(at),
                &raw mut info,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if filled == 0 {
            return;
        }
        let region_end = (info.BaseAddress.addr() + info.RegionSize).min(end);
        if region_end <= at {
            return;
        }
        if info.State == MEM_COMMIT && info.Protect == PAGE_READWRITE {
            #[expect(
                unsafe_code,
                reason = "`DiscardVirtualMemory` has no `std` spelling. The region is committed, \
                          read-write and inside a stack this pool owns and no task runs on, so \
                          no live frame is in it, and the next task writes every frame before it \
                          reads one."
            )]
            // SAFETY: as the reason above says.
            let _ = unsafe {
                DiscardVirtualMemory(
                    std::ptr::with_exposed_provenance_mut::<std::ffi::c_void>(at),
                    region_end - at,
                )
            };
        }
        at = region_end;
    }
}

/// [`discard`] where neither call exists: the pages stay resident.
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn discard(_start: usize, _len: usize) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_task_s_stack_is_handed_to_the_next_one() {
        let mut pool = StackPool::new(Role::Host);
        let first = pool.take().expect("a test stack");
        let base = first.base();
        assert_eq!(pool.pooled(), 0, "a stack in use is not idle");

        pool.give(first);
        assert_eq!(pool.pooled(), 1);

        let second = pool.take().expect("a test stack");
        assert_eq!(
            second.base(),
            base,
            "the next task must get the stack back rather than a new mapping"
        );
        assert_eq!(pool.pooled(), 0);
    }

    #[test]
    fn connections_leave_stacks_for_programs() {
        // The kernel's stock limit, and the raised one the 100k test demands.
        for (mappings, host, program) in [(65_530, 26_617, 28_665), (262_144, 106_496, 114_688)] {
            assert_eq!(most_stacks(Role::Host, mappings), host);
            assert_eq!(most_stacks(Role::Program, mappings), program);
        }
        // Another test may hold stacks now, so only a limit of none is sure to refuse.
        assert!(Counted::within(0).is_err());
        assert!(Counted::within(usize::MAX).is_ok());
    }

    #[test]
    fn a_stack_past_the_cap_goes_back_to_the_os() {
        // A burst that ends does not leave its whole peak resident.
        let mut pool = StackPool::with_cap(2);
        for _ in 0..4 {
            pool.give(TaskStack::new(Role::Host, TASK_STACK_SIZE).expect("a test stack"));
        }
        assert_eq!(pool.pooled(), 2);
    }

    #[test]
    fn the_long_idle_frees_every_idle_stack_and_keeps_the_room() {
        let mut stacks = Stacks::new();
        stacks.reserve(4);
        for role in [Role::Host, Role::Program] {
            let stack = stacks.take(role).expect("a test stack");
            stacks.give(role, stack);
        }
        assert_eq!(stacks.pooled(), 2, "one idle stack per role");
        stacks.free_idle();
        assert_eq!(stacks.pooled(), 0, "the long idle left an idle stack");
        assert!(stacks.host.free.capacity() >= 4);
        assert!(stacks.program.free.capacity() >= 4);
    }

    #[test]
    fn a_lowered_cap_frees_the_idle_stacks_past_it_at_the_next_give() {
        let cap = std::rc::Rc::new(std::cell::Cell::new(4));
        let mut pool = StackPool::new(Role::Host);
        let read = std::rc::Rc::clone(&cap);
        pool.bound_by(Rc::new(move || read.get()));
        for _ in 0..4 {
            pool.give(TaskStack::new(Role::Host, TASK_STACK_SIZE).expect("a test stack"));
        }
        assert_eq!(pool.pooled(), 4);
        cap.set(1);
        pool.give(TaskStack::new(Role::Host, TASK_STACK_SIZE).expect("a test stack"));
        assert_eq!(pool.pooled(), 1, "a reload's lower cap was not met");
    }

    #[test]
    fn a_connection_stack_and_a_program_stack_come_from_their_own_pools() {
        let mut stacks = Stacks::new();
        let program = stacks.take(Role::Program).expect("a test stack");
        let program_base = program.base();
        stacks.give(Role::Program, program);
        assert_eq!(stacks.pooled_for(Role::Program), 1);
        assert_eq!(stacks.pooled_for(Role::Host), 0);

        let host = stacks.take(Role::Host).expect("a test stack");
        assert_ne!(
            host.base(),
            program_base,
            "a connection took the stack a program ran on"
        );
        assert_eq!(
            stacks.pooled_for(Role::Program),
            1,
            "the program's stack stays in its pool"
        );
        stacks.give(Role::Host, host);

        let again = stacks.take(Role::Program).expect("a test stack");
        assert_eq!(
            again.base(),
            program_base,
            "the next program gets the program's stack back"
        );
    }

    /// A core counts the stack of each program that runs as a request's memory, and stops when
    /// the stack comes back. A connection's stack is counted with its connection and not here.
    #[test]
    fn the_stack_of_a_running_program_counts_as_a_requests_memory() {
        use nvs_runtime::budget::{
            CoreGauge, PROGRAM_STACK_OUTSIDE_HEAP, held_by_this_core, publish_held,
        };
        const PROGRAMS: usize = 16;

        /// Takes a stack per program for `role`, and returns how far the core's figure moved
        /// while they ran and after they ended.
        fn moved(role: Role) -> (isize, isize) {
            std::thread::spawn(move || {
                let _core = CoreGauge::claim();
                let held = || {
                    publish_held();
                    held_by_this_core().expect("this thread is a core")
                };
                let mut stacks = Stacks::new();
                stacks.reserve(PROGRAMS);
                let mut running = Vec::with_capacity(PROGRAMS);
                let before = held();
                for _ in 0..PROGRAMS {
                    running.push(stacks.take(role).expect("a test stack"));
                }
                let during = held();
                for stack in running.drain(..) {
                    stacks.give(role, stack);
                }
                (during - before, held() - before)
            })
            .join()
            .expect("the core thread panicked")
        }

        // The heap of the test's own lists may move too, by less than one stack's figure.
        let near =
            |moved: isize, expected: isize| (moved - expected).abs() < PROGRAM_STACK_OUTSIDE_HEAP;
        let (during, after) = moved(Role::Program);
        assert!(
            near(during, PROGRAMS.cast_signed() * PROGRAM_STACK_OUTSIDE_HEAP),
            "{PROGRAMS} running programs moved the core's figure by {during} bytes"
        );
        assert!(near(after, 0), "ended programs left {after} bytes counted");
        let (during, after) = moved(Role::Host);
        assert!(
            near(during, 0) && near(after, 0),
            "connections' stacks counted as requests' memory: {during}, then {after}"
        );
    }

    /// What a program's deep calls left on its stack counts until the stack comes back, and again
    /// for the next program on it, because the pages are still there. A pool past its share of
    /// such bytes gives them back, and then neither counts.
    #[test]
    fn the_deep_pages_of_a_program_count_while_they_stay() {
        use nvs_runtime::budget::{CoreGauge, held_by_this_core, publish_held};
        const DEEP: usize = 512 << 10;
        std::thread::spawn(|| {
            let _core = CoreGauge::claim();
            let held = || {
                publish_held();
                held_by_this_core().expect("this thread is a core")
            };
            let mut stacks = Stacks::new();
            stacks.reserve(2);
            let room = std::rc::Rc::new(std::cell::Cell::new(DEEP / DEEP_PER_IDLE_STACK + 1));
            let cap = std::rc::Rc::clone(&room);
            stacks.bound_by(Rc::new(move || cap.get()));

            let mut stack = stacks.take(Role::Program).expect("a test stack");
            let shallow = held();
            let fresh = stack.mark();
            // The scheduler adds what the check counted, so the count is made here by hand.
            nvs_runtime::budget::program_stack_given_back(0);
            stack.deepen(DEEP);
            nvs_runtime::budget::program_stack_taken(DEEP);
            assert_eq!(held() - shallow, DEEP.cast_signed());
            stacks.give(Role::Program, stack);
            assert_eq!(
                held() - shallow,
                -PROGRAM_STACK_OUTSIDE_HEAP,
                "an idle stack still counts"
            );

            let stack = stacks.take(Role::Program).expect("a test stack");
            assert_eq!(
                held() - shallow,
                DEEP.cast_signed(),
                "the pages came uncounted"
            );
            assert_eq!(fresh - stack.mark(), DEEP, "the pages would count twice");
            room.set(1);
            stacks.give(Role::Program, stack);
            assert_eq!(
                stacks.pooled_for(Role::Program),
                1,
                "the stack left the pool"
            );
            let stack = stacks.take(Role::Program).expect("a test stack");
            assert_eq!(held(), shallow, "the pool kept more than its share");
            assert_eq!(stack.mark(), fresh);
        })
        .join()
        .expect("the core thread panicked");
    }

    #[test]
    fn each_pool_is_held_to_the_cap_on_its_own() {
        let mut stacks = Stacks::new();
        stacks.bound_by(Rc::new(|| 2));
        for role in [Role::Host, Role::Program] {
            for _ in 0..4 {
                stacks.give(
                    role,
                    TaskStack::new(Role::Host, TASK_STACK_SIZE).expect("a test stack"),
                );
            }
        }
        assert_eq!(stacks.pooled_for(Role::Host), 2);
        assert_eq!(
            stacks.pooled_for(Role::Program),
            2,
            "the program pool kept its burst"
        );
        assert_eq!(stacks.pooled(), 4, "a core keeps the cap once per pool");
    }

    /// [`on_deep_stack`] runs a frame wider than a task's whole stack, gives
    /// its result back, and lets a panic go on in the caller.
    #[test]
    #[cfg_attr(miri, ignore = "it switches stacks, which Miri cannot run")]
    fn a_deep_stack_holds_more_than_a_task_and_passes_a_panic_on() {
        let given = std::hint::black_box(7_u8);
        let read = on_deep_stack(|| {
            let frame = std::hint::black_box([given; 2 * TASK_STACK_SIZE]);
            std::hint::black_box(&frame)[TASK_STACK_SIZE]
        })
        .expect("a deep stack");
        assert_eq!(read, given);
        let ended = std::panic::catch_unwind(|| on_deep_stack(|| panic!("on the deep stack")));
        let panic = ended.expect_err("the panic did not reach the caller");
        assert_eq!(panic.downcast_ref::<&str>(), Some(&"on the deep stack"));
    }

    #[test]
    fn a_pooled_stack_gives_its_pages_back_when_its_core_is_idle() {
        let mut stacks = Stacks::new();
        let mut stack = stacks.take(Role::Program).expect("a test stack");
        corosensei::on_stack(&mut stack, || {
            let frame = std::hint::black_box([1_u8; 256 << 10]);
            std::hint::black_box(&frame);
        });
        let base = stack.base().get();
        let floor = base - TASK_STACK_SIZE;
        let trimmed = base - KEPT_RESIDENT - floor;
        stacks.give(Role::Program, stack);
        let touched = resident_pages(floor, trimmed);
        assert!(
            touched >= 32,
            "the deep frame left {touched} pages resident"
        );

        let start = stacks.checked;
        assert!(
            stacks.idle_wait(start).is_some(),
            "a stack waiting for its trim bounds the core's wait"
        );
        // The core took a stack in its first interval, so it is not idle yet.
        assert!(stacks.idle_wait(start + TRIM_INTERVAL).is_some());
        assert!(
            resident_pages(floor, trimmed) >= 32,
            "a core that took a stack this interval trimmed"
        );
        assert_eq!(
            stacks.idle_wait(start + 2 * TRIM_INTERVAL),
            None,
            "a trimmed pool still bounds the wait"
        );
        if cfg!(any(target_os = "linux", windows)) {
            let left = resident_pages(floor, trimmed);
            assert!(
                left <= 2,
                "the idle trim left {left} of {touched} pages resident"
            );
        }

        let again = stacks.take(Role::Program).expect("a test stack");
        assert_eq!(again.base().get(), base, "a trimmed stack is still pooled");
    }

    /// The module doc's *What a sleeping program touches*, as a count: an
    /// isolate's task that sleeps the way `Core\Time::sleep` does, on a fresh
    /// program stack, read by a neighbour while it is parked. The bound is the
    /// figure measured on Windows in each profile, with one page of margin.
    #[test]
    fn a_sleeping_program_touches_the_pages_its_own_frames_need() {
        use crate::isolate::{Isolate, Output, Program};
        use crate::reactor::{Reactor, install, run_until_idle};
        use crate::scheduler::Scheduler;
        use nvs_runtime::{Ctx, OutputSink, TaskRoot, Value};
        use std::cell::Cell;

        let floor = Rc::new(Cell::new(0_usize));
        let resident = Rc::new(Cell::new(0_usize));
        let mut sched = Scheduler::new();
        let _installed = install(Reactor::new().expect("the OS refused a poll"));

        let armed = Rc::clone(&floor);
        let program: Program = Box::new(move |ctx: &mut Ctx, _args| {
            armed.set(ctx.stack_bounds().1);
            let _ = nvs_runtime::peer::sleep(ctx, Duration::from_millis(200));
            Value::null()
        });
        let mut cell = Some(program);
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |ctx| {
            let program = cell.take().expect("run once");
            let _ = Isolate::new(program, Value::null(), Output::Capture).run(ctx);
        });
        let (read, seen) = (Rc::clone(&floor), Rc::clone(&resident));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            while read.get() == 0 {
                let _ = crate::timer::sleep(Duration::from_millis(10));
            }
            let _ = crate::timer::sleep(Duration::from_millis(20));
            seen.set(resident_pages(read.get(), TASK_STACK_SIZE));
        });
        run_until_idle(&mut sched).expect("the loop failed");

        assert_ne!(floor.get(), 0, "the program never ran");
        if cfg!(any(target_os = "linux", windows)) {
            // 2 pages in a debug build and 1 in a release one.
            let bound = if cfg!(debug_assertions) { 3 } else { 2 };
            let pages = resident.get();
            assert!(
                (1..=bound).contains(&pages),
                "a sleeping program left {pages} pages of its stack resident"
            );
        }
    }

    #[test]
    fn the_armed_floor_lands_inside_the_task_s_own_stack() {
        // `rule:concurrency/a-task-stack-is-reserved-wide-and-pooled`'s last bullet, as arithmetic: the hard floor is below
        // the base and at or above the first byte the task may write, so it is
        // crossed by a deep call before the guard page is.
        let stack = TaskStack::new(Role::Host, TASK_STACK_SIZE).expect("a test stack");
        let (base, ceiling) = bounds(&stack);
        assert_eq!(base, stack.base().get());
        assert_eq!(ceiling, TASK_STACK_SIZE);

        let floor = base - ceiling;
        assert!(floor < base, "the floor is below the base");
        assert!(
            floor >= stack.limit().get(),
            "the floor must not sit below the guard page"
        );
        assert!(
            ceiling > 2 * nvs_runtime::STACK_RESERVE,
            "a stack has to be several times the unwinding reserve to be coherent with it"
        );
    }
}
