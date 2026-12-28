//! A worker thread has nothing of a request that ended
//! (`rule:security/isolate-shares-nothing`).
//!
//! The runtime keeps what a running request needs in thread-locals: its context, its
//! safepoint word, its memory ceiling and its refused allocation. A pointer that stays
//! there after the request ends points into freed memory, and the next request on the
//! thread writes through it.
//!
//! The host keeps more there: the running scheduler's tree, the thread's place in the slice
//! clock and the watchdog's meter, and whether a `[log] handler` or a blocking job runs.
//!
//! Each test registers its own thread as a core ([`OnACore`]), runs its requests on it, and
//! reads that same thread with [`thread_state`] and [`host_state`]. A task records what it
//! saw, and the test asserts on it outside the task, because the scheduler contains a panic
//! inside one.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nvs_config::Snapshot;
use nvs_host::{
    Reactor, Registration, Scheduler, SliceClock, TaskId, ThreadClock, ThreadState as HostState,
    Waiting, Watchdog, blocking, current_task, process_cpus, spawn_child, suspend, suspend_current,
    thread_state as host_state,
};
use nvs_runtime::budget::{ByteWriter, Reporting, ThreadState, refused, thread_state};
use nvs_runtime::{
    Ctx, FATAL, Fault, Helper, HelperFrame, HelperResult, OK, OutputSink, SafepointFlags,
    SafepointView, THROWN, TaskRoot, Teardown, Value, call, nvs_safepoint, run_helper,
};

/// The memory limit of the request that runs after each ending. It is between the two
/// [`ENDED_LIMITS`], and no other number here equals it.
const NEXT_LIMIT: usize = (1 << 20) + 3;

/// The memory limits of the requests that end. A ceiling left by the first one refuses
/// what the next request may allocate. One left by the second allows what it may not.
const ENDED_LIMITS: [usize; 2] = [1 << 16, 4 << 20];

/// What the requests write. It is a static, so it is on no request's balance.
static BYTES: [u8; (4 << 20) + 1] = [0; (4 << 20) + 1];

thread_local! {
    /// The registration of this thread's [`OnACore`], and the host's state at rest with it.
    static CORE: RefCell<Option<(Rc<Registration>, HostState)>> = const { RefCell::new(None) };
}

/// A slice clock and a watchdog that gives each thread it registers a seat in it.
fn watchdog() -> (SliceClock, Watchdog) {
    let slices = SliceClock::start();
    let dog = Watchdog::new();
    dog.slice_with(&slices);
    (slices, dog)
}

/// Registers the calling thread as a core. A platform that lists no CPU has none to name, and
/// registers a thread that only runs requests.
fn register(dog: &Watchdog) -> Registration {
    match process_cpus().first() {
        Some(&cpu) => {
            let reactor = Reactor::new().expect("the OS refused a poll");
            dog.register(cpu, reactor.deadline_view())
        }
        None => dog.register_requests(),
    }
}

/// This thread, registered as `nvs serve` registers a core, until this is dropped.
struct OnACore {
    _watched: (SliceClock, Watchdog),
}

impl OnACore {
    fn new() -> Self {
        let watched = watchdog();
        let registration = Rc::new(register(&watched.1));
        CORE.set(Some((registration, host_state())));
        Self { _watched: watched }
    }
}

impl Drop for OnACore {
    fn drop(&mut self) {
        drop(CORE.take());
    }
}

/// A request's publication to the watchdog, withdrawn when its body ends, as an isolate's is.
struct Published(Rc<Registration>, SafepointView);

impl Published {
    fn new(ctx: &Ctx) -> Self {
        let watch = CORE.with_borrow(|core| {
            let (watch, _) = core.as_ref().expect("the test registered its thread");
            Rc::clone(watch)
        });
        let view = ctx.safepoint_view();
        watch.publish(view.clone());
        Self(watch, view)
    }
}

impl Drop for Published {
    fn drop(&mut self) {
        self.0.withdraw(&self.1);
    }
}

/// Asserts that the calling thread has nothing of any request.
fn assert_at_rest(what: &str) {
    assert_only_published(what, 0);
}

/// Asserts that the calling thread has nothing of any request but the `publications` of those
/// that wait.
fn assert_only_published(what: &str, publications: usize) {
    let rest = CORE.with_borrow(|core| {
        core.as_ref()
            .map_or_else(HostState::default, |(_, rest)| *rest)
    });
    assert_eq!(
        host_state(),
        HostState {
            publications: if rest.meter == 0 { 0 } else { publications },
            ..rest
        },
        "{what}: the host still has something of a request"
    );
    assert_eq!(
        thread_state(),
        ThreadState::default(),
        "{what}: the thread still has something of a request"
    );
    assert_eq!(
        current_task(),
        None,
        "{what}: the thread still names a task"
    );
    assert!(
        !HelperFrame::on_this_stack(),
        "{what}: the thread still counts a helper frame"
    );
    assert!(
        !Teardown::in_progress(),
        "{what}: the thread still counts a teardown"
    );
}

/// Asks for one byte more than `limit`, which the running request is refused.
fn pass_the_ceiling(limit: usize) {
    ByteWriter::default().put(&BYTES[..=limit]);
}

/// Makes the poll that compiled code makes at a back edge.
fn poll(ctx: &mut Ctx) -> i32 {
    #[expect(
        unsafe_code,
        reason = "the safepoint takes a context by pointer, and this one is borrowed for the \
                  whole call"
    )]
    unsafe {
        nvs_safepoint(std::ptr::from_mut(ctx))
    }
}

/// Runs `body` as a `Core` member runs, then polls as the compiled code after it does.
#[expect(
    unsafe_code,
    reason = "`nvs_runtime::call` passes a live context and a writable result, and no helper here \
              reads an argument"
)]
unsafe fn member(
    ctx: *mut Ctx,
    args: *const Value,
    out: *mut Value,
    body: fn(&mut Ctx) -> HelperResult,
) -> i32 {
    let status = unsafe { run_helper(ctx, args, 0, out, |ctx, _| body(ctx)) };
    if status == OK {
        poll(unsafe { &mut *ctx })
    } else {
        status
    }
}

/// Defines a [`Helper`] that runs a body through [`member`].
macro_rules! helper {
    ($name:ident, $body:expr) => {
        #[expect(
            unsafe_code,
            reason = "the compiled ABI's signature, whose contract `member` takes on unchanged; \
                      an arity of zero covers a body that reads no argument"
        )]
        const $name: Helper = {
            unsafe extern "C" fn entry(ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
                unsafe { member(ctx, args, out, $body) }
            }
            unsafe { Helper::new(entry, 0) }
        };
    };
}

helper!(RETURNS, |_| {
    let mut written = ByteWriter::default();
    written.put(&BYTES[..1024]);
    suspend_current(Waiting::Yielded);
    Ok(Value::null())
});
helper!(THROWS, |_| Err(Fault::thrown("the request throws")));
helper!(PASSES_ITS_MEMORY, |ctx| {
    pass_the_ceiling(ctx.memory_limit());
    Ok(Value::null())
});
helper!(PASSES_ITS_WALL_TIME, |ctx| {
    ctx.request_safepoint(SafepointFlags::WALL_TIME);
    Ok(Value::null())
});
helper!(PASSES_ITS_CPU_TIME, |ctx| {
    ctx.request_safepoint(SafepointFlags::CPU_LIMIT);
    Ok(Value::null())
});
helper!(PANICS, |_| {
    let _reserve = Reporting::begin();
    panic!("the member panics")
});
helper!(WAITS, |_| {
    let _reserve = Reporting::begin();
    if suspend_current(Waiting::Parked).cancelled() {
        return Err(Fault::fatal("the member was cancelled"));
    }
    Ok(Value::null())
});

/// One way a request ends.
#[derive(Clone, Copy)]
enum Ending {
    /// A call into a helper returns this status, and the pending error has this text.
    Returns(Helper, i32, &'static str),
    /// The request waits in a helper, and its cancel is delivered as
    /// `Resume::Cancelled`.
    CancelledOnAHelper,
    /// The request waits with no helper on its stack, and its cancel unwinds the stack.
    Unwound,
}

/// Every ending, by name.
const ENDINGS: [(&str, Ending); 8] = [
    ("a normal end", Ending::Returns(RETURNS, OK, "")),
    (
        "a throw",
        Ending::Returns(THROWS, THROWN, "the request throws"),
    ),
    (
        "the memory limit",
        Ending::Returns(PASSES_ITS_MEMORY, FATAL, "memory limit"),
    ),
    (
        "the wall-time limit",
        Ending::Returns(PASSES_ITS_WALL_TIME, FATAL, "wall-time limit"),
    ),
    (
        "the CPU-time limit",
        Ending::Returns(PASSES_ITS_CPU_TIME, FATAL, "CPU-time limit"),
    ),
    (
        "a contained panic",
        Ending::Returns(PANICS, FATAL, "the member panics"),
    ),
    ("a cancel on a helper frame", Ending::CancelledOnAHelper),
    ("a cancel by forced unwind", Ending::Unwound),
];

/// The status and the pending error a request's call ended with, or `None` for a
/// request that never got that far.
type Outcome = Rc<RefCell<Option<(i32, String)>>>;

impl Ending {
    /// Whether the request waits until the test cancels it.
    fn waits(self) -> bool {
        !matches!(self, Self::Returns(..))
    }

    /// The body of a request that ends this way.
    fn body(self, outcome: &Outcome) -> impl FnOnce(&mut Ctx) + 'static {
        let outcome = Rc::clone(outcome);
        move |ctx| {
            let _published = Published::new(ctx);
            let helper = match self {
                Self::Returns(helper, ..) => helper,
                Self::CancelledOnAHelper => WAITS,
                Self::Unwound => {
                    let limit = ctx.memory_limit();
                    ctx.enter(|| {
                        let _reserve = {
                            pass_the_ceiling(limit);
                            Reporting::begin()
                        };
                        suspend_current(Waiting::Parked);
                    });
                    *outcome.borrow_mut() = Some((OK, "ran on after its cancel".to_owned()));
                    return;
                }
            };
            let status = call(helper, ctx, &[]).err().unwrap_or(OK);
            let pending = ctx.pending().map(std::borrow::Cow::into_owned);
            *outcome.borrow_mut() = Some((status, pending.unwrap_or_default()));
        }
    }

    /// Asserts that the request ended this way and no other.
    fn assert_reached(self, outcome: &Outcome, cancelled: usize, what: &str) {
        let outcome = outcome.borrow_mut().take();
        let (status, text) = match self {
            Self::Returns(_, status, text) => (status, text),
            Self::CancelledOnAHelper => (FATAL, "the member was cancelled"),
            Self::Unwound => {
                assert_eq!(outcome, None, "{what}: the request was not unwound");
                assert_eq!(cancelled, 1, "{what}: the scheduler tore down no task");
                return;
            }
        };
        let (got, pending) = outcome.unwrap_or_else(|| panic!("{what}: the request never ended"));
        assert_eq!(got, status, "{what}: the request ended with {pending:?}");
        assert!(
            pending.contains(text),
            "{what}: the request ended with {pending:?}"
        );
        assert_eq!(cancelled, 0, "{what}: the stack was unwound");
    }
}

/// Who starts the request that ends.
#[derive(Clone, Copy, Debug)]
enum Door {
    /// The scheduler. The test drops the request's context after the run.
    Host,
    /// Another task, as a connection starts its request. The scheduler drops the
    /// request's context as the request ends.
    Task,
}

/// A context with a memory limit.
fn limited(limit: usize) -> Ctx {
    let mut ctx = Ctx::new(OutputSink::Sink);
    ctx.set_memory_limit(limit);
    ctx
}

/// Ends one request and reads the thread each time the scheduler returns.
fn end_a_request(sched: &mut Scheduler, door: Door, ending: Ending, limit: usize, what: &str) {
    let outcome = Outcome::default();
    let body = ending.body(&outcome);
    let request = Rc::new(Cell::new(None));
    let starter = match door {
        Door::Host => {
            request.set(Some(sched.spawn(limited(limit), TaskRoot::Request, body)));
            None
        }
        Door::Task => {
            let request = Rc::clone(&request);
            let connection = Ctx::new(OutputSink::Sink);
            Some(sched.spawn(connection, TaskRoot::Request, move |ctx| {
                let mut child = ctx.isolate(OutputSink::Sink);
                child.set_memory_limit(limit);
                request.set(spawn_child(child, TaskRoot::Request, body));
                suspend(ctx, Waiting::Parked);
            }))
        }
    };

    let mut report = sched.run();
    if ending.waits() {
        assert_only_published(&format!("{what}, while it waits"), 1);
        assert_eq!(outcome.borrow().as_ref(), None, "{what}: it did not wait");
        let id = request.get().expect("the request was started");
        assert_eq!(sched.cancel(id), 1, "{what}: the cancel marked no task");
        report = sched.run();
    }
    assert_at_rest(what);
    ending.assert_reached(&outcome, report.cancelled, what);

    if let Some(starter) = starter {
        assert!(sched.wake(starter), "{what}: the connection is not waiting");
        sched.run();
        assert_at_rest(&format!("{what}, after its connection"));
    }
    drop(sched.take_finished());
    assert_at_rest(&format!("{what}, after its context"));
}

/// Runs a new request and asserts that its own memory limit is the only one it meets.
fn assert_the_next_request_has_its_own_ceiling(sched: &mut Scheduler, what: &str) {
    let seen = Rc::new(RefCell::new(None));
    let record = Rc::clone(&seen);
    sched.spawn(limited(NEXT_LIMIT), TaskRoot::Request, move |ctx| {
        let _published = Published::new(ctx);
        let started = refused();
        let mut written = ByteWriter::default();
        written.put(&BYTES[..NEXT_LIMIT / 2]);
        let under = refused();
        let ran_on = poll(ctx);
        drop(written);
        pass_the_ceiling(NEXT_LIMIT);
        let over = refused();
        let stopped = poll(ctx);
        let pending = ctx.pending().map(std::borrow::Cow::into_owned);
        *record.borrow_mut() = Some((
            [started, under, over],
            [ran_on, stopped],
            pending.unwrap_or_default(),
        ));
    });
    sched.run();
    let (refusals, statuses, pending) = seen
        .borrow_mut()
        .take()
        .unwrap_or_else(|| panic!("{what}: the next request did not run"));
    assert_eq!(
        refusals,
        [false, false, true],
        "{what}: the next request is refused only past its own ceiling"
    );
    assert_eq!(
        statuses,
        [OK, FATAL],
        "{what}: the next request is stopped only past its own ceiling"
    );
    assert!(
        pending.contains(&format!("ceiling of {NEXT_LIMIT}")),
        "{what}: the next request was stopped by another ceiling: {pending}"
    );
    drop(sched.take_finished());
    assert_at_rest(&format!("{what}, after the next request"));
}

#[test]
fn every_end_of_a_request_leaves_the_thread_clean() {
    let _core = OnACore::new();
    assert_at_rest("before the first request");
    let mut sched = Scheduler::new();
    for door in [Door::Host, Door::Task] {
        for limit in ENDED_LIMITS {
            for (name, ending) in ENDINGS {
                let what = format!("{name} under {limit} bytes, started by {door:?}");
                end_a_request(&mut sched, door, ending, limit, &what);
                assert_the_next_request_has_its_own_ceiling(&mut sched, &what);
            }
        }
    }
}

/// The calling thread's state without the two numbers that move while other tasks
/// allocate. Both are in the thread's own units.
fn state_of_this_stack() -> ThreadState {
    ThreadState {
        foreign: 0,
        collect_at: 0,
        ..thread_state()
    }
}

/// A parent's context and a child isolate's on this stack, each with a refused
/// allocation, and the state the parent alone left on the thread.
fn parent_and_child() -> (Ctx, ThreadState, Ctx) {
    let parent = limited(ENDED_LIMITS[1]);
    pass_the_ceiling(ENDED_LIMITS[1]);
    let with_parent = thread_state();
    let mut child = parent.isolate(OutputSink::Sink);
    child.set_memory_limit(ENDED_LIMITS[0]);
    pass_the_ceiling(ENDED_LIMITS[0]);
    (parent, with_parent, child)
}

/// Drops a parent's and a child's context on one stack.
///
/// The parent goes first only after `leave_this_stack`, which every spawn calls. Two
/// contexts that both stay on one stack are dropped in reverse order, because each arms
/// again what it displaced (`Ctx::memory_ceiling_saved`).
fn drop_on_one_stack() {
    let (parent, with_parent, child) = parent_and_child();
    assert_ne!(with_parent, thread_state(), "the child armed nothing");
    drop(child);
    assert_eq!(thread_state(), with_parent, "the child, then the parent");
    drop(parent);
    assert_at_rest("the child, then the parent");

    // A spawn takes the child's context off this stack, so either may end first.
    for parent_first in [true, false] {
        let what = format!("a child handed to a task, parent first: {parent_first}");
        let (parent, with_parent, mut child) = parent_and_child();
        child.leave_this_stack();
        assert_eq!(thread_state(), with_parent, "{what}: after the hand-over");
        if parent_first {
            drop(parent);
            assert_at_rest(&what);
            drop(child);
        } else {
            drop(child);
            assert_eq!(thread_state(), with_parent, "{what}: after the child");
            drop(parent);
        }
        assert_at_rest(&what);
    }
}

/// Two tasks each make a parent's and a child's context on their own stack, and each
/// waits for the other between every two steps.
fn drop_on_two_stacks_in_turns() {
    let clean = Rc::new(RefCell::new(Vec::new()));
    let mut sched = Scheduler::new();
    for _ in 0..2 {
        let clean = Rc::clone(&clean);
        sched.spawn(limited(NEXT_LIMIT), TaskRoot::Request, move |_| {
            let before = state_of_this_stack();
            let (parent, _, child) = parent_and_child();
            let with_child = state_of_this_stack();
            suspend_current(Waiting::Yielded);
            let resumed = state_of_this_stack() == with_child;
            drop(child);
            suspend_current(Waiting::Yielded);
            drop(parent);
            suspend_current(Waiting::Yielded);
            let after = state_of_this_stack() == before;
            clean.borrow_mut().push([resumed, after]);
        });
    }
    sched.run();
    assert_at_rest("two stacks in turns");
    assert_eq!(
        *clean.borrow(),
        [[true, true]; 2],
        "a stack came back to another state than the one it left"
    );
    drop(sched);
    assert_at_rest("two stacks in turns, after their contexts");
}

/// What the child of [`drop_across_a_park`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Child {
    /// An isolate whose stack a cancel unwinds.
    Unwindable,
    /// An isolate that waits on a helper frame.
    OnAHelper,
    /// A child of the parent's tree that runs as one placed on another core does.
    Placed,
}

/// What one task of [`drop_across_a_park`] records.
#[derive(Clone, Default)]
struct Seen {
    /// The tasks that ended, in order.
    ended: Rc<RefCell<Vec<&'static str>>>,
    /// The state each task parked with, and whether the same one was back after it.
    parked: Rc<RefCell<Vec<(&'static str, ThreadState)>>>,
    /// The tasks that came back to another state than the one they parked with.
    changed: Rc<RefCell<Vec<&'static str>>>,
}

/// Records the end of a task's stack, by a return or by an unwind.
struct EndsAs(&'static str, Seen);

impl Drop for EndsAs {
    fn drop(&mut self) {
        self.1.ended.borrow_mut().push(self.0);
    }
}

impl Seen {
    /// Parks the running task with every cell of its thread in use. The reserve of a report
    /// sets the refusal aside, so a task parks with its refusal, or with the reserve where
    /// `reports` is set.
    fn park(&self, name: &'static str, reports: bool, ctx: &mut Ctx) {
        let limit = ctx.memory_limit();
        ctx.enter(|| {
            pass_the_ceiling(limit);
            assert!(refused(), "the {name} passed its ceiling");
            let _reserve = reports.then(Reporting::begin);
            let mine = state_of_this_stack();
            self.parked.borrow_mut().push((name, mine));
            suspend_current(Waiting::Parked);
            if state_of_this_stack() != mine {
                self.changed.borrow_mut().push(name);
            }
        });
    }
}

/// Ends a parent and its child, both parked, in the order asked for. The task called
/// `reporter` parks inside the reserve of a report, and the other one with its refusal. The
/// parent is a task's child itself, so the scheduler drops its context as it ends.
fn drop_across_a_park(kind: Child, parent_first: bool, reporter: &'static str) {
    let what = format!("{kind:?}, parent first: {parent_first}, the {reporter} reports");
    let seen = Seen::default();
    let ids: Rc<Cell<[Option<TaskId>; 2]>> = Rc::default();
    let mut sched = Scheduler::new();

    let (in_parent, child_ids) = (seen.clone(), Rc::clone(&ids));
    let parent = move |ctx: &mut Ctx| {
        let _end = EndsAs("parent", in_parent.clone());
        let _published = Published::new(ctx);
        let mut child = if kind == Child::Placed {
            let mut placed = Ctx::new(OutputSink::Sink);
            placed.join_tree(ctx.tree_handle());
            placed
        } else {
            ctx.isolate(OutputSink::Sink)
        };
        child.set_memory_limit(ENDED_LIMITS[0]);
        let in_child = in_parent.clone();
        let id = spawn_child(child, TaskRoot::Request, move |ctx| {
            let _end = EndsAs("child", in_child.clone());
            let _published = Published::new(ctx);
            let _frame = (kind == Child::OnAHelper).then(HelperFrame::enter);
            in_child.park("child", reporter == "child", ctx);
        });
        child_ids.set([child_ids.get()[0], id]);
        in_parent.park("parent", reporter == "parent", ctx);
    };
    let parent_ids = Rc::clone(&ids);
    let root = sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |ctx| {
        let id = spawn_child(limited(ENDED_LIMITS[1]), TaskRoot::Request, parent);
        parent_ids.set([id, None]);
        suspend(ctx, Waiting::Parked);
    });

    let report = sched.run();
    assert_eq!(report.parked, 3, "{what}: a task did not park");
    assert_only_published(&format!("{what}, while both wait"), 2);
    let [Some(parent), Some(child)] = ids.get() else {
        panic!("{what}: a task was not started");
    };
    for (name, state) in seen.parked.borrow().iter() {
        let placed = kind == Child::Placed && *name == "child";
        assert!(
            state.current != 0
                && state.current_live != 0
                && state.polled != 0
                && state.ceiling != 0
                && state.refused == (*name != reporter)
                && state.reporting == (*name == reporter)
                && (state.turn == 0) == placed
                && (state.bound != 0) == placed,
            "{what}: the {name} parked with a cell not in use: {state:?}"
        );
    }

    if parent_first {
        assert!(sched.wake(parent), "{what}: the parent is not parked");
        sched.run();
        assert_eq!(*seen.ended.borrow(), ["parent", "child"], "{what}");
    } else {
        assert!(sched.wake(child), "{what}: the child is not parked");
        sched.run();
        assert_eq!(*seen.ended.borrow(), ["child"], "{what}");
        assert_only_published(&format!("{what}, after the child"), 1);
        assert!(sched.wake(parent), "{what}: the parent is not parked");
        sched.run();
        assert_eq!(*seen.ended.borrow(), ["child", "parent"], "{what}");
    }
    assert_at_rest(&what);
    assert!(
        seen.changed.borrow().is_empty(),
        "{what}: these tasks came back to another state: {:?}",
        seen.changed.borrow()
    );

    assert!(sched.wake(root), "{what}: the root is not parked");
    sched.run();
    drop(sched);
    assert_at_rest(&format!("{what}, after the scheduler"));
}

/// What the running task finds on its thread, without the numbers that other tasks move.
fn found_by_this_task() -> (HostState, ThreadState, Option<TaskId>) {
    (host_state(), state_of_this_stack(), current_task())
}

/// A task runs a scheduler of its own, whose tasks return, panic and are cancelled. The task
/// then finds its thread as it was before.
fn run_a_scheduler_inside_a_task() {
    let found = Rc::new(RefCell::new(Vec::new()));
    let inside = Rc::new(Cell::new(None));
    let (record, saw) = (Rc::clone(&found), Rc::clone(&inside));
    let mut outer = Scheduler::new();
    outer.spawn(limited(ENDED_LIMITS[1]), TaskRoot::Request, move |ctx| {
        let _published = Published::new(ctx);
        record.borrow_mut().push(found_by_this_task());

        let mut inner = Scheduler::new();
        inner.spawn(limited(ENDED_LIMITS[0]), TaskRoot::Request, move |ctx| {
            let _published = Published::new(ctx);
            suspend_current(Waiting::Yielded);
            saw.set(Some(host_state()));
        });
        inner.spawn(limited(ENDED_LIMITS[0]), TaskRoot::Request, |ctx| {
            let _published = Published::new(ctx);
            panic!("a task of the inner scheduler panics");
        });
        let waits = inner.spawn(limited(ENDED_LIMITS[0]), TaskRoot::Request, |ctx| {
            let _published = Published::new(ctx);
            suspend_current(Waiting::Parked);
        });
        inner.run();
        inner.cancel(waits);
        inner.run();
        record.borrow_mut().push(found_by_this_task());
        drop(inner);
        record.borrow_mut().push(found_by_this_task());
    });
    outer.run();
    assert_at_rest("a scheduler inside a task");

    let found = found.borrow();
    let [before, after, dropped] = found.as_slice() else {
        panic!("the outer task did not run to its end: {found:?}");
    };
    let inside = inside.get().expect("the inner task did not run to its end");
    assert_ne!(
        inside.tree, before.0.tree,
        "the inner scheduler installed no tree of its own"
    );
    assert!(
        before.0.meter == 0 || inside.charged != before.0.charged,
        "the inner task was charged to the outer one"
    );
    assert_eq!(after, before, "after the inner scheduler ran");
    assert_eq!(dropped, before, "after the inner scheduler was dropped");
}

/// A thread registers twice more, and each registration that ends puts back the one before.
fn drop_registrations_in_reverse() {
    let (_slices, dog) = watchdog();
    let (first, second) = (limited(NEXT_LIMIT), limited(NEXT_LIMIT));
    let rest = host_state();

    let outer = register(&dog);
    outer.publish(first.safepoint_view());
    let with_outer = host_state();
    assert_ne!(with_outer, rest, "the first registration installed nothing");
    let inner = register(&dog);
    inner.publish(second.safepoint_view());
    assert_ne!(
        host_state(),
        with_outer,
        "the second registration installed nothing"
    );

    drop(inner);
    assert_eq!(host_state(), with_outer, "after the second registration");
    drop(outer);
    assert_eq!(host_state(), rest, "after the first registration");
    drop(second);
    drop(first);
    assert_at_rest("two registrations");
}

/// A blocking job runs another one that panics, and then panics itself.
fn run_a_job_inside_a_job_that_panics() {
    let kept = Arc::new(AtomicBool::new(false));
    let in_job = Arc::clone(&kept);
    let ended = catch_unwind(|| {
        blocking::run::<(), _>(move || {
            let inner = catch_unwind(|| blocking::run::<(), _>(|| panic!("the inner job panics")));
            in_job.store(inner.is_err() && host_state().job, Ordering::Relaxed);
            panic!("the outer job panics");
        });
    });
    assert!(ended.is_err(), "the outer job did not panic");
    assert_eq!(
        kept.load(Ordering::Relaxed),
        ThreadClock::current().is_some(),
        "the outer job did not run on as one after the inner one"
    );
    assert_at_rest("a job inside a job that panics");
}

thread_local! {
    /// How many handlers ran on this thread while [`HostState::handler`] was set.
    static HANDLED: Cell<usize> = const { Cell::new(0) };
}

/// Resolves every `[log] handler` to one program.
#[derive(Debug)]
struct Handler(fn());

impl nvs_runtime::script::Resolver for Handler {
    fn resolve(&self, _path: &str) -> Result<nvs_runtime::script::Prepared, String> {
        let body = self.0;
        let program: nvs_runtime::script::Program = Box::new(move |ctx, args| {
            ctx.set_isolate_argument(args);
            HANDLED.set(HANDLED.get() + usize::from(host_state().handler));
            body();
            Value::null()
        });
        Ok(program.into())
    }
}

/// A context whose configuration names a `[log] handler`.
fn with_a_handler() -> Ctx {
    let table: toml::Table = "[log]\nhandler = '/srv/report.nvs'\n\n\
                              [capabilities.script]\nspawn = true\n"
        .parse()
        .expect("the test writes valid TOML");
    let mut ctx = limited(ENDED_LIMITS[1]);
    ctx.set_config(Arc::new(Snapshot {
        config: table
            .clone()
            .try_into()
            .expect("the test writes a block that exists"),
        table,
        ..Snapshot::default()
    }));
    ctx
}

/// Gives a record to the `[log] handler` of `ctx`, and returns whether the handler reported it.
fn escalate(ctx: &mut Ctx) -> bool {
    let record = nvs_runtime::floor::note(nvs_render::Level::Error, "the request failed");
    nvs_host::ladder::escalate(ctx, &record)
}

/// A `[log] handler` panics, and another one waits while its request is cancelled. After each,
/// the thread runs the next handler, which it does not do while it still names an earlier one.
fn end_a_handler_early() {
    HANDLED.set(0);
    let panics = Handler(|| panic!("the handler panics"));
    for ran in 1..=2 {
        let mut ctx = with_a_handler();
        // With no scheduler the handler runs on this stack, so its panic unwinds
        // through the wait for it.
        let ended = catch_unwind(AssertUnwindSafe(|| {
            nvs_runtime::script::scoped(&panics, || escalate(&mut ctx))
        }));
        assert!(ended.is_err(), "the handler's panic did not unwind");
        assert_eq!(HANDLED.get(), ran, "the handler did not run");
        drop(ctx);
        assert_at_rest("a handler that panics");
    }

    let waits = Handler(|| {
        suspend_current(Waiting::Parked);
    });
    for ran in 3..=4 {
        let seen = Seen::default();
        let in_request = seen.clone();
        let mut sched = Scheduler::new();
        let request = sched.spawn(with_a_handler(), TaskRoot::Request, move |ctx| {
            let _end = EndsAs("request", in_request);
            escalate(ctx);
        });
        nvs_runtime::script::scoped(&waits, || sched.run());
        assert_eq!(HANDLED.get(), ran, "the handler did not run");
        assert!(host_state().handler, "the request does not wait for it");
        assert!(sched.cancel(request) > 0, "the cancel marked no task");
        sched.run();
        assert_eq!(*seen.ended.borrow(), ["request"]);
        drop(sched);
        assert_at_rest("a request cancelled while its handler waits");
    }
}

#[test]
fn contexts_dropped_out_of_order_leave_the_thread_clean() {
    let _core = OnACore::new();
    assert_at_rest("before the first context");
    drop_on_one_stack();
    drop_on_two_stacks_in_turns();
    run_a_scheduler_inside_a_task();
    drop_registrations_in_reverse();
    run_a_job_inside_a_job_that_panics();
    end_a_handler_early();
    for kind in [Child::Unwindable, Child::OnAHelper, Child::Placed] {
        for parent_first in [true, false] {
            for reporter in ["parent", "child"] {
                drop_across_a_park(kind, parent_first, reporter);
            }
        }
    }
}
