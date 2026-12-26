//! `rule:concurrency/after-response-outlives-the-connection`'s
//! after-response work, at the seam that runs it: the completion path of the
//! isolate a request is.
//!
//! **Why this crate.** The queue and the drain are `nvs-runtime`'s and the
//! connection is `nvs-server`'s, but what that rule promises is about neither on its
//! own — it is about a *task* still running once the task that was waiting for
//! it has gone. `nvs-host` owns both halves of that: it is where the isolate's
//! completion path files an answer and where a task's death cancels what it
//! left running. A joiner that takes the answer and then **returns** is exactly
//! what a connection ending is, and nothing about the claim needs a socket to
//! be true.
//!
//! It could not be filed against `nvs-server` in any case: a registration is a
//! `callable`, the only way to build one with no compiler in front of it is a
//! leaked `ClassTable` carrying an `invoke` address, and that crate inherits the
//! workspace's `unsafe_code = "forbid"` (its `Cargo.toml` says so and says why).
//! `nvs-stdlib`'s `allocation_policy.rs` owns the hand-built callable's shape and why the
//! table is leaked.

use parking_lot::Mutex;

use nvs_host::{Isolate, Output, Program, Scheduler};
use nvs_runtime::{Ctx, OutputSink, OwnedValue, TaskRoot, Value};

/// What happened, in the order it happened.
///
/// The order is the whole assertion: both entries appearing says the work ran,
/// and only their order says it ran *after* the answer was taken rather than as
/// part of producing it.
static ORDER: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

fn note(what: &'static str) {
    ORDER.lock().push(what);
}

/// The registered callable, as the callee side of `call_callable`'s contract: it
/// records that it ran, sweeps the one reference it was handed — the receiver,
/// since it declares no parameters — and answers nothing.
#[expect(
    unsafe_code,
    reason = "`call_callable` passes one live value this callee owes a release, \
              and the address of a live `Value` for the result; neither is \
              expressible in the signature compiled code is called through"
)]
unsafe extern "C" fn records_that_it_ran(
    _ctx: *mut Ctx,
    args: *const Value,
    out: *mut Value,
) -> i32 {
    note("deferred");
    unsafe {
        drop(OwnedValue::from_raw(*args));
        *out = Value::null();
    }
    nvs_runtime::OK
}

std::thread_local! {
    /// The bytes [`returns_the_kept_bytes`] returns one more reference to.
    static KEPT: nvs_runtime::NvsStr =
        nvs_runtime::NvsStr::new(b"a result long enough to be on the heap");
}

/// [`records_that_it_ran`]'s contract, with a result on the heap.
#[expect(
    unsafe_code,
    reason = "the contract is `records_that_it_ran`'s, and the result is one \
              reference that the caller owns"
)]
unsafe extern "C" fn returns_the_kept_bytes(
    _ctx: *mut Ctx,
    args: *const Value,
    out: *mut Value,
) -> i32 {
    unsafe {
        drop(OwnedValue::from_raw(*args));
        *out = Value::bytes(KEPT.with(Clone::clone));
    }
    nvs_runtime::OK
}

/// The result of after-response work is released, because nobody reads it.
#[test]
fn the_result_of_after_response_work_is_released() {
    let mut sched = Scheduler::new();
    sched.spawn(
        Ctx::new(OutputSink::Sink),
        TaskRoot::Request,
        |connection: &mut Ctx| {
            let program: Program = Box::new(|request: &mut Ctx, _args| {
                assert_eq!(
                    request.defer(callable_of(returns_the_kept_bytes), 0),
                    Ok(())
                );
                Value::null()
            });
            let running = Isolate::new(program, Value::null(), Output::Capture)
                .start(connection)
                .expect("the isolate was refused before it started");
            assert!(running.join(connection).ok);
        },
    );
    sched.run();
    assert_eq!(KEPT.with(nvs_runtime::NvsStr::refcount), 1);
}

/// A zero-parameter callable calling `invoke`, owned by the caller.
///
/// The table is leaked because a descriptor's address is its identity and it
/// must outlive every instance made from it; the process exiting is what
/// reclaims it.
fn callable_of(invoke: nvs_runtime::NvsFn) -> Value {
    let mut table = nvs_runtime::ClassTable::new();
    let id = table.define("{callable}", &["arity", "params"], &[]);
    #[expect(
        unsafe_code,
        reason = "each row's address is a function of this test that reads the slots \
                  the row declares, or one nothing here calls"
    )]
    unsafe {
        table.set_methods(
            id,
            vec![nvs_runtime::MethodRow {
                name: nvs_runtime::CALLABLE_INVOKE.into(),
                code: invoke as *const u8,
                // Read off the object's own slots below, never off this row.
                arity: 0,
                param_tags: 0,
                param_names: Default::default(),
                param_types: Default::default(),
                public: true,
                protected: false,
                native: false,
                param_classes: Default::default(),
                param_checks: Default::default(),
                is_static: false,
                by_reference: false,
                declaring: None,
            }],
        );
    }
    table.set_callable(id);
    let table: &'static nvs_runtime::ClassTable = Box::leak(Box::new(table));
    #[expect(
        unsafe_code,
        reason = "the table is leaked, so the descriptor outlives every \
                  instance made from it — `NvsObj::new`'s whole obligation"
    )]
    let object = unsafe { nvs_runtime::NvsObj::new(table.desc(id)) };
    object.set_field(nvs_runtime::CALLABLE_ARITY_SLOT, Value::int(0));
    // No parameters, so no nibble to fill: `call_callable` reads this word and
    // finds nothing to hold an argument to.
    object.set_field(nvs_runtime::CALLABLE_PARAM_TAGS_SLOT, Value::int(0));
    Value::object(object)
}

/// `rule:concurrency/after-response-outlives-the-connection`: the connection ends, the request tree does not.
///
/// The joiner here is a stand-in for `nvs_server::serve`'s connection and does
/// the two things one does — it takes the answer, and then it returns — with
/// the return being the load-bearing half. A task's death cancels whatever it
/// left running (`nvs_host::scheduler`), so a tree that were still this
/// joiner's child would be torn down by the very event that rule says it must
/// outlive, and the registered callable would never record anything.
///
/// The ordering assertion is what separates this from "the work ran at all": a
/// drain placed before the answer was filed would leave both entries in the log
/// and put `deferred` first, which is a request that still holds its connection
/// while it does its after-response work.
#[test]
fn an_after_response_tree_outlives_its_connection() {
    let mut sched = Scheduler::new();
    sched.spawn(
        Ctx::new(OutputSink::Sink),
        TaskRoot::Request,
        |connection: &mut Ctx| {
            let program: Program = Box::new(|request: &mut Ctx, _args| {
                assert_eq!(
                    request.defer(callable_of(records_that_it_ran), 0),
                    Ok(()),
                    "an isolate's queue refused a registration, so it is still sealed"
                );
                request.write_output(b"answered").expect("a buffer");
                Value::null()
            });
            let running = Isolate::new(program, Value::null(), Output::Capture)
                .start(connection)
                .expect("the isolate was refused before it started");
            let completion = running.join(connection);
            assert!(completion.ok, "the request did not return ordinarily");
            assert_eq!(
                completion.output, b"answered",
                "the answer the joiner took is not the one the request produced"
            );
            note("answered");
            // The connection returns here, which is what retires it and cancels
            // the children it still has.
        },
    );
    sched.run();

    let order = ORDER.lock().clone();
    assert_eq!(
        order,
        ["answered", "deferred"],
        "after-response work did not run after the answer was taken and the \
         connection had gone"
    );
}

/// What the completion path handed the seam, and the code beside it.
///
/// A static rather than a capture because the seam is a bare `fn` that captures
/// nothing — `Ctx::set_exit_drain` owns why it is one word and not a Rust closure —
/// so a static is the only way a test reads what it was handed.
static DRAINED: Mutex<Vec<(Result<(), i32>, i64)>> = Mutex::new(Vec::new());

/// `nvs_stdlib::script::run_exit_hooks`'s stand-in: this crate may not depend on
/// `nvs-stdlib`, and the half guarded here is that the isolate's completion path
/// *reaches* the seam with a faithful ending. Turning that ending into a
/// `Core\Script\ExitReport` is the other half, and it is guarded by
/// `rule:observability/three-endings-fire-the-exit-queue`'s own cases.
fn records_the_ending(
    ctx: &mut Ctx,
    outcome: Result<(), i32>,
    _thrown: Option<&nvs_runtime::Thrown>,
) {
    DRAINED.lock().push((outcome, ctx.exit_code()));
}

/// `rule:observability/three-endings-fire-the-exit-queue` on the served path: an
/// isolate that ended at an `exit` drains its queue, with the `exit`'s own
/// ending and the status it named.
///
/// The ending is the whole assertion. An `exit` leaves no pending message, and
/// `Ctx::exit_code` reads `0` both for `exit(0)` and for a script that never
/// called `exit` — so a classifier reading only the context cannot tell one
/// from a normal end, and before the status was recorded there nothing on this
/// path reached the queue at all: the registrations were released unrun at
/// teardown.
#[test]
fn an_exited_isolate_drains_its_exit_queue_as_an_exit() {
    let mut sched = Scheduler::new();
    sched.spawn(
        Ctx::new(OutputSink::Sink),
        TaskRoot::Request,
        |connection: &mut Ctx| {
            let program: Program = Box::new(|request: &mut Ctx, _args| {
                // The two halves the seam is made of, as the production pair
                // does them: `Core\Script::onExit` fills the pointer on its
                // first registration, and `nvs-cli`'s `program_over` records
                // the status its frame came back with.
                request.set_exit_drain(records_the_ending);
                request.set_exit_code(3);
                request.set_ending(nvs_runtime::EXITED);
                Value::null()
            });
            let running = Isolate::new(program, Value::null(), Output::Capture)
                .start(connection)
                .expect("the isolate was refused before it started");
            let completion = running.join(connection);
            assert!(completion.ok, "an `exit` is not a failure");
        },
    );
    sched.run();

    let drained = DRAINED.lock().clone();
    assert_eq!(
        drained,
        [(Err(nvs_runtime::EXITED), 3)],
        "the served path either never reached the exit queue, or reached it \
         with an ending that is not the `exit`"
    );
}

/// Raises an instance of `class` as the pending failure of `ctx`, from a
/// [`Program`] written in Rust rather than compiled.
///
/// The table is the narrowest one that makes either raise legal: `Throwable`
/// for the class `Ctx::set_runtime_error_class` installs, and the finish marker
/// beside it with no parent and no slots, which is what `nvs_hir::errors::TREE`
/// declares it as. It travels in the `Arc` the context now holds, which is what
/// keeps the descriptor alive for as long as the object pointing at it.
///
/// The instance carries no message, and needs none: every `Thrown` accessor
/// reads a null slot as the empty string, so the ladder below can climb this
/// throw and the cases assert on the ending rather than on any text.
fn raise_an_instance_of(ctx: &mut Ctx, class: &str) {
    const THROWABLE: [&str; 4] = ["message", "previous", "backtrace", "location"];
    let mut table = nvs_runtime::ClassTable::new();
    let root = table.define("Throwable", &THROWABLE, &[]);
    table.define(nvs_runtime::FINISH_MARKER_NAME, &[] as &[&str], &[]);
    ctx.set_runtime_error_class(nvs_runtime::ErrorClass::new(
        std::sync::Arc::new(table),
        root,
    ));
    let desc = ctx
        .class_desc(class)
        .expect("the table installed a line above declares both classes");
    #[expect(
        unsafe_code,
        reason = "the descriptor comes out of the table this context now holds, \
                  so it outlives the object, whose one reference is handed to \
                  the `Thrown`"
    )]
    let thrown =
        unsafe { nvs_runtime::Thrown::from_raw(nvs_runtime::NvsObj::new(desc).into_raw()) };
    ctx.raise(thrown);
}

/// Raises the marker `Core\Script::finish()` raises.
///
/// The lowering seals the calling block with a `Terminator::Throw` of an
/// instance of this class (`nvs_ir::lower::exception`), and what reaches the
/// completion path is the pending object that throw left — so a raise here is a
/// faithful stand-in for the whole compiled half, and needs neither a front end
/// nor a JIT in this crate.
fn raise_the_finish_marker(ctx: &mut Ctx) {
    raise_an_instance_of(ctx, nvs_runtime::FINISH_MARKER_NAME);
}

/// Whether the registered callable ran, for the two tests below that ask
/// opposite questions of it.
///
/// One counter rather than [`ORDER`]'s log: these cases are about the drain
/// happening at all, and a separate static is what lets them run beside the
/// ordering case above in the same binary.
static AFTER_A_FINISH: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// [`records_that_it_ran`]'s twin, writing to [`AFTER_A_FINISH`].
#[expect(
    unsafe_code,
    reason = "`call_callable` passes one live value this callee owes a release, \
              and the address of a live `Value` for the result; neither is \
              expressible in the signature compiled code is called through"
)]
unsafe extern "C" fn records_that_it_ran_after(
    _ctx: *mut Ctx,
    args: *const Value,
    out: *mut Value,
) -> i32 {
    AFTER_A_FINISH.lock().push("deferred");
    unsafe {
        drop(OwnedValue::from_raw(*args));
        *out = Value::null();
    }
    nvs_runtime::OK
}

/// `rule:concurrency/after-response-outlives-the-connection` for the fourth
/// ending: a request that called `Core\Script::finish()` ended *ordinarily*, so
/// its after-response work runs like any other finished request's.
///
/// This is the claim the whole ending rests on. The marker travels the throw
/// path — that is what runs every `finally` between the call and the root — and
/// a completion path reading "something is pending" as "this request failed"
/// would leave the registration released unrun, which is the migration trap the
/// member exists to close.
#[test]
fn a_finished_request_runs_its_after_response_work() {
    let mut sched = Scheduler::new();
    sched.spawn(
        Ctx::new(OutputSink::Sink),
        TaskRoot::Request,
        |connection: &mut Ctx| {
            let program: Program = Box::new(|request: &mut Ctx, _args| {
                assert_eq!(
                    request.defer(callable_of(records_that_it_ran_after), 0),
                    Ok(()),
                    "an isolate's queue refused a registration, so it is still sealed"
                );
                raise_the_finish_marker(request);
                Value::null()
            });
            let running = Isolate::new(program, Value::null(), Output::Capture)
                .start(connection)
                .expect("the isolate was refused before it started");
            let completion = running.join(connection);
            assert!(completion.ok, "a finish is an ordinary end, not a failure");
        },
    );
    sched.run();

    let ran = AFTER_A_FINISH.lock().clone();
    assert_eq!(
        ran,
        ["deferred"],
        "a finished request's after-response work did not run"
    );
}

/// Whether the registered callable ran for the `exit` case, which is the control
/// the case above needs: its own static, because the two run concurrently.
static AFTER_AN_EXIT: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// [`records_that_it_ran`]'s twin, writing to [`AFTER_AN_EXIT`].
#[expect(
    unsafe_code,
    reason = "`call_callable` passes one live value this callee owes a release, \
              and the address of a live `Value` for the result; neither is \
              expressible in the signature compiled code is called through"
)]
unsafe extern "C" fn records_that_it_ran_after_an_exit(
    _ctx: *mut Ctx,
    args: *const Value,
    out: *mut Value,
) -> i32 {
    AFTER_AN_EXIT.lock().push("deferred");
    unsafe {
        drop(OwnedValue::from_raw(*args));
        *out = Value::null();
    }
    nvs_runtime::OK
}

/// The bound's other side, and the reason the case above is not just "the gate
/// says yes more often now": `exit` still runs none of its after-response work.
///
/// `rule:concurrency/after-response-outlives-the-connection` names the three
/// endings that run none of it, and `exit` is the one that looks most like an
/// ordinary end from the completion path — it is not a failure, so the answer
/// crosses and `Completion::ok` is true. Only the ending the program recorded
/// tells the two apart, which is what the gate reads.
#[test]
fn an_exited_request_still_runs_no_after_response_work() {
    let mut sched = Scheduler::new();
    sched.spawn(
        Ctx::new(OutputSink::Sink),
        TaskRoot::Request,
        |connection: &mut Ctx| {
            let program: Program = Box::new(|request: &mut Ctx, _args| {
                assert_eq!(
                    request.defer(callable_of(records_that_it_ran_after_an_exit), 0),
                    Ok(()),
                    "an isolate's queue refused a registration, so it is still sealed"
                );
                request.set_ending(nvs_runtime::EXITED);
                Value::null()
            });
            let running = Isolate::new(program, Value::null(), Output::Capture)
                .start(connection)
                .expect("the isolate was refused before it started");
            let completion = running.join(connection);
            assert!(completion.ok, "an `exit` is not a failure");
        },
    );
    sched.run();

    assert!(
        AFTER_AN_EXIT.lock().is_empty(),
        "an `exit` ran after-response work, which is the ending's whole \
         difference from a finish"
    );
}

/// `rule:security/response-body-is-one-typed-member`'s declaration survives the
/// fourth ending: the status a handler set before it finished is the status the
/// completion carries.
///
/// A request finishes *in order to* answer early — it has already declared what
/// its response means and is skipping the rest of the work. So this is not a
/// property the status field shares with the failure path, where the
/// declaration is carried for a reporter rather than for a peer: here it is the
/// answer, and the assertion beside it is that nothing overwrote it with a
/// failure's.
#[test]
fn a_finished_request_reports_the_status_its_handler_declared() {
    let mut sched = Scheduler::new();
    sched.spawn(
        Ctx::new(OutputSink::Sink),
        TaskRoot::Request,
        |connection: &mut Ctx| {
            let program: Program = Box::new(|request: &mut Ctx, _args| {
                request.declare_status(201);
                request.write_output(b"created").expect("a buffer");
                raise_the_finish_marker(request);
                Value::null()
            });
            let running = Isolate::new(program, Value::null(), Output::Capture)
                .start(connection)
                .expect("the isolate was refused before it started");
            let completion = running.join(connection);
            assert!(completion.ok, "a finish is an ordinary end, not a failure");
            assert_eq!(
                completion.status,
                Some(201),
                "the declaration did not stand"
            );
            assert_eq!(
                completion.output, b"created",
                "the bytes written before the finish are not the ones that crossed"
            );
        },
    );
    sched.run();
}

/// The peer-facing half of the same claim: nothing about a finish reaches the
/// answering side as a failure.
///
/// `Completion::error` is what `nvs-server` turns into a 500 — its own field doc
/// ties it to `ok` — so a finish that left either of them set would be answered
/// as an internal error however well the ending was classified everywhere else.
/// Asserted separately from the status because the two fail apart: a gate that
/// reads the ending but takes nothing off the context leaves the error behind.
#[test]
fn a_finished_request_is_not_answered_five_hundred() {
    let mut sched = Scheduler::new();
    sched.spawn(
        Ctx::new(OutputSink::Sink),
        TaskRoot::Request,
        |connection: &mut Ctx| {
            let program: Program = Box::new(|request: &mut Ctx, _args| {
                raise_the_finish_marker(request);
                Value::null()
            });
            let running = Isolate::new(program, Value::null(), Output::Capture)
                .start(connection)
                .expect("the isolate was refused before it started");
            let completion = running.join(connection);
            assert!(completion.ok, "a finish is an ordinary end, not a failure");
            assert_eq!(
                completion.error, None,
                "the marker crossed as a failure, which is a 500 to the peer"
            );
        },
    );
    sched.run();
}

/// What ran at the end of the request, in the order it ran in.
///
/// [`ORDER`]'s shape, on a static of its own for [`AFTER_A_FINISH`]'s reason:
/// the cases in this file run concurrently in one binary, and a log two of them
/// append to says nothing about either.
static AT_THE_END_OF_A_SERVED_REQUEST: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

fn note_at_the_end(what: &'static str) {
    AT_THE_END_OF_A_SERVED_REQUEST.lock().push(what);
}

/// [`records_the_ending`]'s twin for the ordering half: what the ending was is
/// that seam's question, and this one answers only *when* the queue ran.
fn records_that_the_queue_drained(
    _ctx: &mut Ctx,
    _outcome: Result<(), i32>,
    _thrown: Option<&nvs_runtime::Thrown>,
) {
    note_at_the_end("the exit queue");
}

/// [`records_that_it_ran`]'s twin, writing to
/// [`AT_THE_END_OF_A_SERVED_REQUEST`].
#[expect(
    unsafe_code,
    reason = "`call_callable` passes one live value this callee owes a release, \
              and the address of a live `Value` for the result; neither is \
              expressible in the signature compiled code is called through"
)]
unsafe extern "C" fn records_that_the_after_response_work_ran(
    _ctx: *mut Ctx,
    args: *const Value,
    out: *mut Value,
) -> i32 {
    note_at_the_end("the after-response work");
    unsafe {
        drop(OwnedValue::from_raw(*args));
        *out = Value::null();
    }
    nvs_runtime::OK
}

/// `rule:observability/exit-hooks-run-after-the-ladder-before-teardown`'s last
/// paragraph on the host that serves a request: the exit queue is ordinary
/// request code and runs before the work that was registered to outlive the
/// response.
///
/// The order is the whole assertion, and the two queues fail apart. A drain
/// placed after `run_deferred` would leave both entries in the log the other
/// way round — a hook then observing an end the request had already run work
/// past — and a completion path that reached neither would leave the log empty,
/// which is what this path did before the seam was filled.
#[test]
fn a_served_requests_exit_hooks_run_before_its_after_response_work() {
    let mut sched = Scheduler::new();
    sched.spawn(
        Ctx::new(OutputSink::Sink),
        TaskRoot::Request,
        |connection: &mut Ctx| {
            let program: Program = Box::new(|request: &mut Ctx, _args| {
                request.set_exit_drain(records_that_the_queue_drained);
                assert_eq!(
                    request.defer(callable_of(records_that_the_after_response_work_ran), 0),
                    Ok(()),
                    "an isolate's queue refused a registration, so it is still sealed"
                );
                request.write_output(b"answered").expect("a buffer");
                Value::null()
            });
            let running = Isolate::new(program, Value::null(), Output::Capture)
                .start(connection)
                .expect("the isolate was refused before it started");
            let completion = running.join(connection);
            assert!(completion.ok, "the request did not return ordinarily");
            assert_eq!(
                completion.output, b"answered",
                "the answer the joiner took is not the one the request produced"
            );
        },
    );
    sched.run();

    let order = AT_THE_END_OF_A_SERVED_REQUEST.lock().clone();
    assert_eq!(
        order,
        ["the exit queue", "the after-response work"],
        "a served request's exit queue did not run, or did not run before the \
         work registered to outlive its response"
    );
}

/// What ran at the end of the request that threw, in the order it ran in.
static AFTER_AN_UNCAUGHT_THROW: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// `rule:errors/on-uncaught-throw`'s tier-2 handler, as the callable a request
/// registers: the ladder's report, from the one tier a test can observe with no
/// configuration in front of it.
#[expect(
    unsafe_code,
    reason = "`call_callable` passes one live value this callee owes a release, \
              and the address of a live `Value` for the result; neither is \
              expressible in the signature compiled code is called through"
)]
unsafe extern "C" fn records_that_the_ladder_reported(
    _ctx: *mut Ctx,
    args: *const Value,
    out: *mut Value,
) -> i32 {
    AFTER_AN_UNCAUGHT_THROW.lock().push("the ladder's handler");
    unsafe {
        drop(OwnedValue::from_raw(*args));
        *out = Value::null();
    }
    nvs_runtime::OK
}

/// [`records_that_the_queue_drained`]'s twin for the throw path, whose label
/// carries the ending as well as the order.
///
/// A queue that ran here having lost the throw is a different defect from one
/// that ran in the wrong place — the report a hook receives names
/// `UncaughtThrow` and carries the live `Throwable`
/// (`rule:observability/three-endings-fire-the-exit-queue`) — and one log tells
/// the two apart.
fn records_the_drain_after_a_throw(
    _ctx: &mut Ctx,
    outcome: Result<(), i32>,
    thrown: Option<&nvs_runtime::Thrown>,
) {
    AFTER_AN_UNCAUGHT_THROW
        .lock()
        .push(match (outcome, thrown.is_some()) {
            (Err(nvs_runtime::THROWN), true) => "the exit queue, told it was a throw",
            _ => "the exit queue, told something else",
        });
}

/// `rule:observability/exit-hooks-run-after-the-ladder-before-teardown`'s fixed
/// order on the throw path, at the isolate root a served request ends at: the
/// failure hooks first, then this queue.
///
/// The ordering is what the rule buys — a misbehaving queue cannot starve the
/// failure report, because the report has already been made by the time a hook
/// runs. The drain is reached on this path at all only because the ending the
/// isolate hands the seam is read off the pending throw rather than off the
/// status the program recorded, which a throw leaves unset.
#[test]
fn a_served_requests_exit_hooks_run_after_the_ladder_has_reported_a_throw() {
    let mut sched = Scheduler::new();
    sched.spawn(
        Ctx::new(OutputSink::Sink),
        TaskRoot::Request,
        |connection: &mut Ctx| {
            let program: Program = Box::new(|request: &mut Ctx, _args| {
                request.set_uncaught_handler(callable_of(records_that_the_ladder_reported));
                request.set_exit_drain(records_the_drain_after_a_throw);
                raise_an_instance_of(request, "Throwable");
                Value::null()
            });
            let running = Isolate::new(program, Value::null(), Output::Capture)
                .start(connection)
                .expect("the isolate was refused before it started");
            let completion = running.join(connection);
            assert!(
                !completion.ok,
                "an uncaught throw reached the root as an ordinary answer"
            );
        },
    );
    sched.run();

    let order = AFTER_AN_UNCAUGHT_THROW.lock().clone();
    assert_eq!(
        order,
        [
            "the ladder's handler",
            "the exit queue, told it was a throw"
        ],
        "the exit queue did not run after the ladder had reported the throw, \
         or ran with an ending that is not the uncaught throw"
    );
}

/// Which of the two requests below reached the seam.
static DRAINS_ON_ONE_CONNECTION: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// [`records_that_the_queue_drained`]'s twin, writing to
/// [`DRAINS_ON_ONE_CONNECTION`]: this case asks only *how many* requests
/// drained.
fn records_that_a_request_drained(
    _ctx: &mut Ctx,
    _outcome: Result<(), i32>,
    _thrown: Option<&nvs_runtime::Thrown>,
) {
    DRAINS_ON_ONE_CONNECTION.lock().push("a drain");
}

/// `rule:observability/script-on-exit`'s registration is request-local, and a
/// request that registered nothing runs nothing: the drain is what a
/// registration filled, so it costs a request that made none no user code at
/// all.
///
/// Two requests on one connection rather than one bare request, because a bare
/// one asserts an empty log against a seam nothing could have filled. The
/// registering request goes first, so a pointer that outlived the context it
/// was written into — a seam kept on the host instead of on the request
/// (`rule:security/isolate-shares-nothing`) — puts a second entry in the log,
/// and the request that registered nothing is the one that would be running
/// another request's hooks.
#[test]
fn a_served_request_that_registered_no_hook_pays_no_drain() {
    let mut sched = Scheduler::new();
    sched.spawn(
        Ctx::new(OutputSink::Sink),
        TaskRoot::Request,
        |connection: &mut Ctx| {
            let registers: Program = Box::new(|request: &mut Ctx, _args| {
                request.set_exit_drain(records_that_a_request_drained);
                Value::null()
            });
            let running = Isolate::new(registers, Value::null(), Output::Capture)
                .start(connection)
                .expect("the isolate was refused before it started");
            assert!(
                running.join(connection).ok,
                "the registering request did not return ordinarily"
            );

            let registers_nothing: Program = Box::new(|request: &mut Ctx, _args| {
                request.write_output(b"answered").expect("a buffer");
                Value::null()
            });
            let running = Isolate::new(registers_nothing, Value::null(), Output::Capture)
                .start(connection)
                .expect("the isolate was refused before it started");
            let completion = running.join(connection);
            assert!(completion.ok, "the request did not return ordinarily");
            assert_eq!(
                completion.output, b"answered",
                "the request that registered no hook lost its answer"
            );
        },
    );
    sched.run();

    let drains = DRAINS_ON_ONE_CONNECTION.lock().clone();
    assert_eq!(
        drains,
        ["a drain"],
        "the request that registered no hook drained a queue anyway"
    );
}

/// The ending the seam was told a breached request ended at, if it was reached
/// at all.
static AT_A_FATAL: Mutex<Vec<Result<(), i32>>> = Mutex::new(Vec::new());

/// [`records_the_ending`]'s twin for the `FATAL` path, recording the ending
/// alone: a breached request has no exit code to read beside it.
fn records_the_fatal_ending(
    _ctx: &mut Ctx,
    outcome: Result<(), i32>,
    _thrown: Option<&nvs_runtime::Thrown>,
) {
    AT_A_FATAL.lock().push(outcome);
}

/// `rule:observability/a-fatal-and-a-cancellation-run-no-exit-hook`'s first
/// ending, at the host's half of it: a request stopped for exceeding its budget
/// reaches the seam as the `FATAL` it was, and that is the status
/// `nvs_stdlib::script::run_exit_hooks` returns from without building a report.
///
/// **The refusal is not the host's**, which is why this asserts on the ending
/// rather than on an empty log: `Ctx::drain_exit_hooks` owns why which endings
/// fire is decided in one place, and it is the one that reads the rule's table.
/// What can fail here is the half above it — an ending laundered into `Ok(())`
/// or into a `THROWN` on the way out of the isolate would run every hook the
/// breached request had registered, and the seam refusing `FATAL` would never
/// see the case.
///
/// The program records the status its frame came back with, which is what
/// `nvs-cli`'s own `Err(status)` arm does for every non-`OK` ending; a `FATAL`
/// carries no pending `Throwable`, so there is nothing else to stand in for.
#[test]
fn a_fatal_on_the_served_path_runs_no_exit_hook() {
    let mut sched = Scheduler::new();
    sched.spawn(
        Ctx::new(OutputSink::Sink),
        TaskRoot::Request,
        |connection: &mut Ctx| {
            let program: Program = Box::new(|request: &mut Ctx, _args| {
                request.set_exit_drain(records_the_fatal_ending);
                request.set_ending(nvs_runtime::FATAL);
                Value::null()
            });
            let running = Isolate::new(program, Value::null(), Output::Capture)
                .start(connection)
                .expect("the isolate was refused before it started");
            // How a breach that left no message is classified for the peer is
            // `crate::ladder`'s question and not this case's; the answer is
            // taken so the joiner does the one thing a connection does with it.
            drop(running.join(connection));
        },
    );
    sched.run();

    let told = AT_A_FATAL.lock().clone();
    assert_eq!(
        told,
        [Err(nvs_runtime::FATAL)],
        "the seam was told an ending that is not the breach, and every hook the \
         request registered would have run"
    );
}

/// What ran on the cancelled path, the request itself included.
///
/// The request's own entry is what keeps the assertion from holding for the
/// wrong reason: an empty log is equally what an isolate that never started
/// leaves behind, and then nothing was ever registered to not run.
static AT_A_CANCELLATION: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

fn note_at_a_cancellation(what: &'static str) {
    AT_A_CANCELLATION.lock().push(what);
}

/// [`records_the_fatal_ending`]'s twin for the cancelled path, writing to
/// [`AT_A_CANCELLATION`].
fn records_that_the_cancelled_request_drained(
    _ctx: &mut Ctx,
    _outcome: Result<(), i32>,
    _thrown: Option<&nvs_runtime::Thrown>,
) {
    note_at_a_cancellation("the exit queue");
}

/// `rule:observability/a-fatal-and-a-cancellation-run-no-exit-hook`'s second
/// ending, and the one the host decides by itself:
/// `rule:concurrency/cancellation-runs-no-user-code` means no user code runs on
/// the way out, so the completion path does not reach the seam at all.
///
/// The two endings are guarded apart because they fail apart. A `FATAL` travels
/// to the seam and is refused there; a cancellation must not travel, since the
/// seam has no way to tell one from the ending the request would otherwise have
/// had — the flag is on the context and never in the status.
///
/// `Ctx::cancel` is every producer's one door — a sibling throwing, a deadline
/// landing, the parent dying, the peer going away at a safepoint all end here —
/// so raising it from the program is the whole of what a cancelled request is
/// from the completion path's side.
#[test]
fn a_cancelled_request_runs_no_exit_hook() {
    let mut sched = Scheduler::new();
    sched.spawn(
        Ctx::new(OutputSink::Sink),
        TaskRoot::Request,
        |connection: &mut Ctx| {
            let program: Program = Box::new(|request: &mut Ctx, _args| {
                request.set_exit_drain(records_that_the_cancelled_request_drained);
                note_at_a_cancellation("the request");
                // The fault is what a parked `Core` member would have answered
                // compiled code with; the flag beside it is what the completion
                // path reads.
                drop(request.cancel());
                Value::null()
            });
            let running = Isolate::new(program, Value::null(), Output::Capture)
                .start(connection)
                .expect("the isolate was refused before it started");
            let completion = running.join(connection);
            assert!(
                !completion.ok,
                "a cancelled request answered its joiner as though it had run"
            );
        },
    );
    sched.run();

    let ran = AT_A_CANCELLATION.lock().clone();
    assert_eq!(
        ran,
        ["the request"],
        "a cancelled request reached the exit queue, which is user code running \
         on the way out of a cancellation"
    );
}

/// Echoes the carrier its context writes with, which is `Cli\Text` once the
/// drain has made the sink a plain buffer.
#[expect(
    unsafe_code,
    reason = "`call_callable` passes a live context, one live value this callee owes \
              a release, and the address of a live `Value` for the result"
)]
unsafe extern "C" fn echoes_its_carrier(ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
    unsafe {
        let line = format!("carrier {}\n", (*ctx).carrier());
        (*ctx).write_output(line.as_bytes()).expect("a buffer");
        drop(OwnedValue::from_raw(*args));
        *out = Value::null();
    }
    nvs_runtime::OK
}

/// Echoes one line of text.
#[expect(
    unsafe_code,
    reason = "`call_callable` passes a live context, one live value this callee owes \
              a release, and the address of a live `Value` for the result"
)]
unsafe extern "C" fn echoes_a_line(ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
    unsafe {
        (*ctx).write_output(b"receipt sent\n").expect("a buffer");
        drop(OwnedValue::from_raw(*args));
        *out = Value::null();
    }
    nvs_runtime::OK
}

/// How many times [`echoes_nothing`] ran, so a case that expects no record
/// also knows the work ran.
static SILENT_RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Runs, counts that it ran, and echoes nothing.
#[expect(
    unsafe_code,
    reason = "`call_callable` passes one live value this callee owes a release, \
              and the address of a live `Value` for the result"
)]
unsafe extern "C" fn echoes_nothing(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
    SILENT_RUNS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    unsafe {
        drop(OwnedValue::from_raw(*args));
        *out = Value::null();
    }
    nvs_runtime::OK
}

/// Serves one request on a connection of its own. Its log goes to `log`, its
/// trace is `trace`, and before it answers `answered` it registers `work`.
/// Returns the body the connection read.
fn serve_one(
    log: &std::path::Path,
    trace: nvs_runtime::TraceContext,
    work: &'static [nvs_runtime::NvsFn],
) -> Vec<u8> {
    let log = log.to_path_buf();
    let body = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let read = std::rc::Rc::clone(&body);
    let mut sched = Scheduler::new();
    sched.spawn(
        Ctx::new(OutputSink::Sink),
        TaskRoot::Request,
        move |connection: &mut Ctx| {
            let program: Program = Box::new(move |request: &mut Ctx, _args| {
                request.set_diagnostic_sink(OutputSink::File(nvs_runtime::logfile::LogFile::new(
                    &log,
                )));
                for invoke in work {
                    assert_eq!(request.defer(callable_of(*invoke), 0), Ok(()));
                }
                request.write_output(b"answered").expect("a buffer");
                Value::null()
            });
            let mut inbound = nvs_runtime::Inbound::new("GET", "/orders/7", "");
            inbound.set_trace_context(trace);
            let running = Isolate::new(program, Value::null(), Output::Capture)
                .answering(inbound)
                .start(connection)
                .expect("the isolate was refused before it started");
            let completion = running.join(connection);
            assert!(completion.ok, "the request did not return ordinarily");
            *read.borrow_mut() = completion.output.into_bytes();
        },
    );
    sched.run();
    body.take()
}

/// `rule:tooling/echo-always-has-a-sink`'s last row on a server: each
/// registration that echoes is one log record when it ends. The record is at
/// `info`, carries the request's trace id, the `origin` field and the text in
/// an `output` field, and the text is `Cli\Text`. The registration in the
/// middle echoes nothing and writes no record, so two registrations that
/// echo make two records, in registration order. The body the connection
/// read has none of it.
#[test]
fn a_served_requests_after_response_output_is_one_log_record_per_registration() {
    let dir = nvs_repo::scratch_private("deferred-output-served");
    let log = dir.join("nvs.log");
    let trace = nvs_runtime::TraceContext::rooted(1.0);
    let body = serve_one(
        &log,
        trace,
        &[echoes_its_carrier, echoes_nothing, echoes_a_line],
    );
    assert_eq!(
        body, b"answered",
        "after-response output reached the response"
    );

    let written = std::fs::read_to_string(&log).expect("the log was written");
    let records: Vec<&str> = written.lines().collect();
    assert_eq!(
        records.len(),
        2,
        "not one record per echoing registration:\n{written}"
    );
    let trace_id = format!(r#""trace_id":"{}""#, trace.trace_id_hex());
    for record in &records {
        for part in [
            r#""level":"info""#,
            r#""msg":"after-response output""#,
            r#""origin":"deferred work""#,
            trace_id.as_str(),
        ] {
            assert!(record.contains(part), "{part} is missing from {record}");
        }
    }
    assert!(
        records[0].contains(r#""output":"carrier Core\\Cli\\Text\n""#),
        "the first record is not the first registration's text: {}",
        records[0]
    );
    assert!(
        records[1].contains(r#""output":"receipt sent\n""#),
        "the second record is not the third registration's text: {}",
        records[1]
    );
}

/// A registration that echoes nothing writes no record. The count shows the
/// work ran, so an empty log is not a drain that never happened.
#[test]
fn a_registration_that_echoes_nothing_writes_no_record() {
    let dir = nvs_repo::scratch_private("deferred-output-silent");
    let log = dir.join("nvs.log");
    let before = SILENT_RUNS.load(std::sync::atomic::Ordering::SeqCst);
    let body = serve_one(
        &log,
        nvs_runtime::TraceContext::rooted(1.0),
        &[echoes_nothing],
    );
    assert_eq!(body, b"answered");
    assert!(
        SILENT_RUNS.load(std::sync::atomic::Ordering::SeqCst) > before,
        "the registration never ran"
    );
    let written = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(
        written.is_empty(),
        "a silent registration wrote a record:\n{written}"
    );
}

/// An isolate that answers no request, on a host with no scheduler, runs its
/// after-response work before it hands its answer back. That work's output
/// follows the body on the answer its parent joins.
#[test]
fn a_joined_childs_after_response_output_follows_its_body() {
    let mut parent = Ctx::new(OutputSink::Buffer(Vec::new()));
    let program: Program = Box::new(|child: &mut Ctx, _args| {
        assert_eq!(child.defer(callable_of(echoes_a_line), 0), Ok(()));
        child.write_output(b"body\n").expect("a buffer");
        Value::null()
    });
    let done = Isolate::new(program, Value::null(), Output::Capture)
        .run(&mut parent)
        .expect("the argument crosses");
    assert!(done.ok, "the child did not return ordinarily");
    assert_eq!(
        done.output, b"body\nreceipt sent\n",
        "the work's output is not after the body on the joined answer"
    );
}

/// A request that defers nothing keeps its body sink: the drain that replaces
/// the sink runs once, for the request that deferred, and not for the one
/// that did not. A count, so it holds on every machine.
#[test]
fn a_request_that_defers_nothing_keeps_its_body_sink() {
    let dir = nvs_repo::scratch_private("deferred-output-count");
    let log = dir.join("nvs.log");
    let before = nvs_runtime::deferred::logged_drains();
    serve_one(
        &log,
        nvs_runtime::TraceContext::rooted(0.0),
        &[echoes_a_line],
    );
    assert_eq!(nvs_runtime::deferred::logged_drains() - before, 1);
    let body = serve_one(&log, nvs_runtime::TraceContext::rooted(0.0), &[]);
    assert_eq!(body, b"answered");
    assert_eq!(
        nvs_runtime::deferred::logged_drains() - before,
        1,
        "a request that deferred nothing replaced its sink"
    );
}
