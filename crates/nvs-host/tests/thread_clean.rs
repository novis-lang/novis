//! A worker thread has nothing of a request that ended
//! (`rule:security/isolate-shares-nothing`).
//!
//! The runtime keeps what a running request needs in thread-locals: its context, its
//! safepoint word, its memory ceiling and its refused allocation. A pointer that stays
//! there after the request ends points into freed memory, and the next request on the
//! thread writes through it.
//!
//! Each test runs its requests on its own thread and reads that same thread with
//! [`thread_state`]. A task records what it saw, and the test asserts on it outside the
//! task, because the scheduler contains a panic inside one.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nvs_host::{Scheduler, TaskId, Waiting, current_task, spawn_child, suspend, suspend_current};
use nvs_runtime::budget::{ByteWriter, Reporting, ThreadState, refused, thread_state};
use nvs_runtime::{
    Ctx, FATAL, Fault, Helper, HelperFrame, HelperResult, OK, OutputSink, SafepointFlags, THROWN,
    TaskRoot, Teardown, Value, call, nvs_safepoint, run_helper,
};

/// The memory limit of the request that runs after each ending. It is between the two
/// [`ENDED_LIMITS`], and no other number here equals it.
const NEXT_LIMIT: usize = (1 << 20) + 3;

/// The memory limits of the requests that end. A ceiling left by the first one refuses
/// what the next request may allocate. One left by the second allows what it may not.
const ENDED_LIMITS: [usize; 2] = [1 << 16, 4 << 20];

/// What the requests write. It is a static, so it is on no request's balance.
static BYTES: [u8; (4 << 20) + 1] = [0; (4 << 20) + 1];

/// Asserts that the calling thread has nothing of any request.
fn assert_at_rest(what: &str) {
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
        assert_at_rest(&format!("{what}, while it waits"));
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
    /// Parks the running task with every cell of its thread in use.
    fn park(&self, name: &'static str, ctx: &mut Ctx) {
        let limit = ctx.memory_limit();
        ctx.enter(|| {
            pass_the_ceiling(limit);
            let _reserve = Reporting::begin();
            let mine = state_of_this_stack();
            self.parked.borrow_mut().push((name, mine));
            suspend_current(Waiting::Parked);
            if state_of_this_stack() != mine {
                self.changed.borrow_mut().push(name);
            }
        });
    }
}

/// Ends a parent and its child, both parked, in the order asked for. The parent is a
/// task's child itself, so the scheduler drops its context as it ends.
fn drop_across_a_park(kind: Child, parent_first: bool) {
    let what = format!("{kind:?}, parent first: {parent_first}");
    let seen = Seen::default();
    let ids: Rc<Cell<[Option<TaskId>; 2]>> = Rc::default();
    let mut sched = Scheduler::new();

    let (in_parent, child_ids) = (seen.clone(), Rc::clone(&ids));
    let parent = move |ctx: &mut Ctx| {
        let _end = EndsAs("parent", in_parent.clone());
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
            let _frame = (kind == Child::OnAHelper).then(HelperFrame::enter);
            in_child.park("child", ctx);
        });
        child_ids.set([child_ids.get()[0], id]);
        in_parent.park("parent", ctx);
    };
    let parent_ids = Rc::clone(&ids);
    let root = sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |ctx| {
        let id = spawn_child(limited(ENDED_LIMITS[1]), TaskRoot::Request, parent);
        parent_ids.set([id, None]);
        suspend(ctx, Waiting::Parked);
    });

    let report = sched.run();
    assert_eq!(report.parked, 3, "{what}: a task did not park");
    assert_at_rest(&format!("{what}, while both wait"));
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
                && state.refused
                && state.reporting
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
        assert_at_rest(&format!("{what}, after the child"));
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

#[test]
fn contexts_dropped_out_of_order_leave_the_thread_clean() {
    assert_at_rest("before the first context");
    drop_on_one_stack();
    drop_on_two_stacks_in_turns();
    for kind in [Child::Unwindable, Child::OnAHelper, Child::Placed] {
        for parent_first in [true, false] {
            drop_across_a_park(kind, parent_first);
        }
    }
}
