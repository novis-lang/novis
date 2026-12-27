//! `rule:concurrency/after-response-outlives-the-connection`'s
//! after-response work: what `Core\Task::runAfterResponse` registered, and the one
//! place it runs.
//!
//! # When "after the response" is, on a host that has no response
//!
//! `rule:concurrency/after-response-outlives-the-connection` is written for a request: the connection ends, the request tree does
//! not. `nvs run` has no response at all — it is a CLI invocation — so the
//! section's trigger has to be stated as something both hosts share. **It is
//! the response being complete: the request task's own frame has returned and
//! every task `Core\Html::later` started has ended**
//! (`rule:core-classes/html-later`). With no `later` call that is the frame
//! returning. Under a server it is the moment the response is fully written;
//! under `nvs run` it is the end of the script. One rule, and nothing about the
//! member's meaning changes with which host is running it.
//!
//! **A request that did not return ordinarily runs none of it.** An uncaught
//! throw, a [`crate::EXITED`] and an
//! `rule:errors/escalation-ladder` `FATAL` all
//! leave the request's status on the context, and that status is what the host
//! is about to report; script running over it would either lose the status or
//! lose its own. `rule:concurrency/after-response-outlives-the-connection`'s subject is a request that produced a response, and every
//! other ending belongs to the ladder rather than to this queue. The
//! registrations are released with the context, unrun.
//!
//! # Only the request's own task may register
//!
//! The queue is a field of one [`Ctx`], and a [`Ctx::child`] — a `Core\Task`
//! child and the deferred callables below, which run as children
//! themselves — is born **sealed**. A registration made on one would be drained
//! by nobody and released when that child ended, so a refusal is the only
//! honest answer: `Core\Task::runAfterResponse` throws the `RuntimeError` `rule:concurrency/after-response-outlives-the-connection`'s
//! last bullet names, at the call site, while there is still a request to
//! decide what to do about it. What this costs is a `Core\Task::all` child that
//! wants to defer having to hand the work back to the request that started it;
//! what it buys is that no registration is ever silently dropped.
//!
//! **An isolate is not sealed**, and that is the rule above read for a program
//! rather than a second rule: a `spawn script` child, a scheduled entry and a
//! served request each run a whole one, so the frame that produced the answer
//! returning is what "after the response" is for every one of them.
//! `nvs_host::isolate`'s completion path is the drain, and it runs there
//! *after* the answer is filed and the joiner has been told it may take it —
//! so a served request's after-response work runs on a tree the connection no
//! longer holds. The connection letting go is not enough on its own: a task's
//! death cancels whatever it left running, so that path detaches the tree from
//! the connection (`nvs_host::detach_current`) before it runs any of `rule:concurrency/after-response-outlives-the-connection`'s
//! work.
//!
//! # Each registration is one task, and the queue is a leaf
//!
//! A deferred callable runs as a group of one through [`crate::host::Host::run_group`],
//! which is what makes it "an ordinary task" in `rule:concurrency/after-response-outlives-the-connection`'s sense: it may `Core\Task::all`
//! inside itself with no special case, it is cancelled with the tree, and `rule:concurrency/deferred-is-bounded-by-two-directives`'s
//! `deadline` is [`Bounds::deadline`] with nothing else to implement. They run
//! in registration order rather than concurrently — `rule:concurrency/after-response-outlives-the-connection` asks for no ordering
//! between two `afterResponse` calls, and running them one at a time keeps a
//! tree's peak where the request already put it.
//!
//! **Deferred work may not defer more**, which is the section above applied to
//! this module's own children and not a second rule: a deferred callable runs on
//! a sealed context like every other child. The drain also seals the request's
//! own queue as it takes it, so nothing extends a drain already under way. A
//! queue that could extend itself is a tree that never leaves flight, and `rule:concurrency/after-response-outlives-the-connection`'s
//! whole affordability argument is that the tree stays in flight only *a
//! little* longer than the connection.
//!
//! # `rule:concurrency/deferred-is-bounded-by-two-directives`'s `max_concurrent` counts trees, and the refusal is at the call site
//!
//! The cap bounds "request trees per core kept alive for deferred work", so the
//! count is **per core and per tree**: a request takes one slot at its *first*
//! registration, however many it goes on to make, and gives it back when the
//! drain ends or when the context goes down with the queue unrun. A count of
//! registrations would bound the wrong thing — what an operator is sizing for
//! is [`Deferred`]'s own sentence about cost, which is one held arena per tree.
//!
//! [`DeferError::AtCapacity`] is the whole of the refusal, and it happens
//! **before** anything is queued: `Core\Task::runAfterResponse` turns it into the
//! `RuntimeError` `rule:concurrency/a-full-deferred-executor-throws` names, at the call site, while the request is still
//! running and can still decide what to do about it. It does not queue and it
//! does not wait, for the reason that section gives — an unbounded queue in
//! front of a non-durable executor hides the overload and then loses the work
//! anyway.
//!
//! The count is a thread-local because a core is a thread here and the cap is
//! `System`-class: nothing inside a request can move it, so there is no reload
//! to race and no lock to take on a path a request reaches.
//!
//! # Deferred work cannot change the response
//!
//! The response is on the wire before any of this runs, so
//! `rule:concurrency/deferred-work-cannot-write-the-response` closes it:
//! [`run_one`] sets [`Ctx::in_deferred_work`] on the work's context,
//! [`Ctx::child`] copies it into every task the work starts, and each `Core`
//! member that sets a status, a header, a cookie or a body, or regenerates the
//! session, throws `LogicError` when it reads it. `nvs_types` refuses the same
//! calls at compile time where they are written inside the callable itself.
//!
//! # What it spends
//!
//! One `Vec` header per request — three words, and no allocation for the
//! requests that register nothing — plus two words and one callable reference
//! per registration. It is
//! O(in-flight trees) rather than O(requests served), per
//! `rule:programs/memory-priority`, and nothing on
//! the request path reads any of it: the queue is touched by the member and by
//! the drain, both of which are already off the hot path.

use std::cell::Cell;
use std::time::Duration;

use nvs_render::{Level, Node, Record, Rendered, Scalar};

use crate::OutputSink;
use crate::ctx::Ctx;
use crate::host::{Bounds, Job, Outcome};
use crate::value::Value;

/// Why a registration was refused — [`Ctx::defer`]'s answers, which
/// `Core\Task::runAfterResponse` renders as `RuntimeError` messages of their own
/// because each obliges a caller to do something different.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeferError {
    /// The queue is sealed: this context is a child — a `Core\Task` child or
    /// deferred work itself, never an isolate — and `rule:concurrency/only-the-request-registers-deferred-work` refuses it. The
    /// caller hands the work back to the request that started it; retrying
    /// cannot help.
    Sealed,
    /// This core is already holding `cap` trees alive for after-response work
    /// (`rule:concurrency/deferred-is-bounded-by-two-directives`). The caller may do the work inline, respond anyway, or tell its own
    /// caller to retry — the load will pass.
    AtCapacity {
        /// `[deferred] max_concurrent` in force, so the message can name the
        /// number an operator would have to change.
        cap: u64,
    },
}

thread_local! {
    /// How many request trees this core is holding open for after-response
    /// work, against `rule:concurrency/deferred-is-bounded-by-two-directives`'s cap.
    ///
    /// Maintained by [`Ctx::defer`] and [`Ctx::release_deferred_slot`] and by
    /// nothing else, which is why it can be a bare [`Cell`]: every write is on
    /// the thread that owns the tree, at a point that already has `&mut Ctx`.
    static TREES: Cell<u64> = const { Cell::new(0) };
}

/// Takes a slot for one tree if the core has one under `cap`.
pub(crate) fn take_tree_slot(cap: u64) -> bool {
    TREES.with(|trees| {
        if trees.get() >= cap {
            return false;
        }
        trees.set(trees.get() + 1);
        crate::metrics::publish_trees(trees.get());
        true
    })
}

/// Gives one back, for a tree that has finished its after-response work or
/// ended without running any.
pub(crate) fn give_back_tree_slot() {
    TREES.with(|trees| {
        trees.set(trees.get().saturating_sub(1));
        crate::metrics::publish_trees(trees.get());
    });
}

thread_local! {
    /// How many logged drains this thread has run: [`run_deferred_logged`]'s
    /// one write, read by [`logged_drains`].
    static LOGGED: Cell<u64> = const { Cell::new(0) };
}

/// How many times this thread replaced a request's sink to log its
/// after-response output.
///
/// A test reads it to show a request that defers nothing keeps its body sink.
/// That is a count, so it holds on any machine. **What it spends:** one add per
/// drain that has work, and nothing on any other path.
#[must_use]
pub fn logged_drains() -> u64 {
    LOGGED.with(Cell::get)
}

/// How many trees this core is holding open for after-response work right now.
///
/// The observable half of `rule:concurrency/deferred-is-bounded-by-two-directives`'s cap: the number an operator sizes
/// `max_concurrent` against, and the one thing a test can read to tell a tree
/// that is still in flight from one that has gone.
#[must_use]
pub fn trees_in_flight() -> u64 {
    TREES.with(Cell::get)
}

/// One `Core\Task::runAfterResponse` registration — a callable this context owns a
/// reference to, and the deadline the call resolved to.
#[derive(Debug)]
pub struct Deferred {
    /// The callable, owned: a helper's arguments are borrowed from the caller's
    /// frame and this one outlives the call by the rest of the request.
    pub(crate) callable: Value,
    /// `rule:concurrency/deferred-is-bounded-by-two-directives`'s `deadline` in nanoseconds — the option the call named, or the
    /// `[deferred] deadline` default it inherited — and `0` for neither, which
    /// is a deferred task under no deadline of its own.
    pub(crate) deadline_nanos: u64,
}

/// Runs everything `Core\Task::runAfterResponse` registered on this request, in
/// registration order, and seals the queue.
///
/// Called by whoever ran the request's own frame, immediately after it returned
/// ordinarily — `nvs-cli`'s `run` for a CLI invocation, and
/// `nvs_host::isolate`'s completion path for everything that runs as an
/// isolate, a served request included. The module doc owns why "ordinarily" is
/// a condition and what a failing request does instead.
///
/// Returns how the first registration that failed ended, as `Class: message`,
/// or `None` where every one ended ordinarily. Each failure is reported at the
/// floor either way. `Core\Test::request` is the one reader of the answer: an
/// after-response task that fails there fails the test
/// (`rule:testing/in-process-request`).
///
/// What the work echoes goes to `ctx`'s own sink, after everything the run
/// wrote before it. That is stdout under `nvs run`, and the answer's output
/// for an isolate that answers no request and whose caller waits for the
/// work. Every other isolate calls [`run_deferred_logged`] instead.
pub fn run_deferred(ctx: &mut Ctx) -> Option<String> {
    drain(ctx, false)
}

/// [`run_deferred`] for an isolate that answers a request, and for one whose
/// answer was handed back before the work runs. A request's response may not
/// change, and nobody reads a detached isolate's output any more, so each
/// registration's output becomes one log record when that registration ends
/// (`rule:tooling/echo-always-has-a-sink`'s last row). A request made by
/// `Core\Test::request` takes this path too, so its response is the one a
/// server sends.
///
/// The record is at `info`, has the `origin` field the failures below have and
/// the text in an `output` field, and carries the request's ids. A
/// registration that wrote nothing writes no record. It is written with
/// [`Ctx::write_log_record`], so it reaches `[log] target` and the debug
/// spool. It does not pass the floor's coalescing window: two registrations
/// that print the same line are two records, as two `Core\Log::write` calls
/// would be.
///
/// Before the first registration, `ctx`'s sink becomes a plain buffer, so the
/// carrier is `Cli\Text` and no HTML escaping reaches the log. `[limits]
/// max_output` is lifted, because it counts response bytes and there is no
/// response left.
///
/// **What it spends:** one buffer per registration while it runs, bounded by
/// the tree's `[limits] memory` and freed when its record is written. A
/// request that defers nothing never reaches this, so it keeps its body sink
/// and pays nothing.
pub fn run_deferred_logged(ctx: &mut Ctx) -> Option<String> {
    LOGGED.with(|logged| logged.set(logged.get() + 1));
    drop(ctx.replace_output(OutputSink::Buffer(Vec::new())));
    ctx.set_output_limit(0);
    drain(ctx, true)
}

/// The loop both drains share. With `logged`, each registration's output is
/// taken off `ctx` as it ends and written as one record.
fn drain(ctx: &mut Ctx, logged: bool) -> Option<String> {
    // `nvs run` reaches here without `crate::later::run_later`, and its main
    // script is over too.
    ctx.main_ended = true;
    let mut first = None;
    for work in ctx.take_deferred() {
        let failed = run_one(ctx, work);
        if logged {
            log_output(ctx);
        }
        if first.is_none() {
            first = failed;
        }
    }
    // At the end and not at the take above, because `rule:concurrency/deferred-is-bounded-by-two-directives`'s cap counts a tree for
    // as long as it is *kept alive* for this work — and the arena an operator
    // is sizing for is still held all the way through the loop.
    ctx.release_deferred_slot();
    first
}

/// Writes what one registration echoed as one log record, and frees the
/// buffer. Writes nothing for a registration that echoed nothing.
///
/// The `output` field has at most [`OUTPUT_CAP`] bytes of it, cut back to the
/// start of a character, and `output_bytes` is the length of all of it
/// (`rule:tooling/echo-always-has-a-sink`). A registration that threw is
/// logged the same way, with what it printed before the throw. The cut costs
/// nothing: the buffer is already in memory, and less of it is written.
fn log_output(ctx: &mut Ctx) {
    let Some(written) = ctx.take_buffered_output() else {
        return;
    };
    if written.is_empty() {
        return;
    }
    let whole = written.len();
    let cap = whole.min(OUTPUT_CAP);
    let mut end = cap;
    // A byte `10xxxxxx` continues a character, so the cut moves back to the
    // byte that starts it, at most three bytes in valid UTF-8.
    while end < whole && cap - end < 3 && written[end] & 0xC0 == 0x80 {
        end -= 1;
    }
    let text = String::from_utf8_lossy(&written[..end]);
    let mut record = Record::at(Level::Info);
    record.envelope.message = Some(Rendered::new(OUTPUT_MESSAGE));
    record
        .envelope
        .fields
        .push(("origin".to_owned(), crate::floor::text(ORIGIN)));
    record
        .envelope
        .fields
        .push(("output".to_owned(), crate::floor::text(&text)));
    record.envelope.fields.push((
        "output_bytes".to_owned(),
        Node::Scalar(Scalar::Int(i64::try_from(whole).unwrap_or(i64::MAX))),
    ));
    ctx.stamp_envelope(&mut record.envelope);
    // Under `nvs test`, the record is kept for `Core\Test::logs` too, as
    // `Core\Log::write` keeps its own, so a test reads what a request's work
    // printed (`rule:testing/a-test-reads-its-logs-and-mail`).
    if ctx.log_writes(Level::Info)
        && let Some(records) = ctx.test_records()
    {
        records.log(crate::test_records::KeptLog {
            level: Level::Info.name(),
            message: OUTPUT_MESSAGE.to_owned(),
            fields: nvs_render::json::fields_text(&record.envelope.fields),
        });
    }
    let _ = ctx.write_log_record(&record);
}

impl Ctx {
    /// Whether this context runs `Core\Task::runAfterResponse` work, or a task it
    /// started. Every `Core` member that changes the response throws
    /// `LogicError` when this holds
    /// (`rule:concurrency/deferred-work-cannot-write-the-response`).
    #[must_use]
    pub fn in_deferred_work(&self) -> bool {
        self.in_deferred
    }
}

/// One registration, as a group of one. Returns how it failed, as
/// `Class: message`, or `None` where it ended ordinarily.
#[expect(
    unsafe_code,
    reason = "the queue handed over the one reference it held to this callable, \
              and this is the frame that releases it"
)]
fn run_one(ctx: &mut Ctx, work: Deferred) -> Option<String> {
    let callable = work.callable;
    let bounds = Bounds {
        limit: None,
        deadline: (work.deadline_nanos != 0).then(|| Duration::from_nanos(work.deadline_nanos)),
    };
    let outcome = crate::host::with_current(|host| {
        let job: Job = Box::new(move |child: &mut Ctx| {
            // The response is sent, so this work and every task it starts may
            // not change it.
            child.in_deferred = true;
            call_deferred(child, callable)
        });
        host.run_group(ctx, vec![job], bounds)
    });
    let failed = match outcome {
        // `rule:concurrency/deferred-work-cannot-write-the-response`: an uncaught throw goes through `rule:errors/escalation-ladder`'s ladder, and tier 2's
        // `onUncaughtThrow` does **not** fire, because it was the finished
        // request's. So this lands at tier 4, the floor, as the same record
        // `Core\Log::write` writes — `crate::floor` owns why one shape and not
        // two. The *request's* status is not touched either way, since there is
        // no response left for this to affect.
        Some(Outcome::Threw(thrown)) => {
            let mut record = crate::floor::uncaught(&thrown);
            record
                .envelope
                .fields
                .push(("origin".to_owned(), crate::floor::text(ORIGIN)));
            crate::floor::report(ctx, &record);
            Some(format!(
                "{}: {}",
                thrown.class_name(),
                thrown.report_message()
            ))
        }
        // A limit stopped the work. It is the work's ending and not the
        // request's, which has already answered, so it is reported at the
        // floor beside the other two rather than stopping anything else.
        Some(Outcome::Fatal(message)) => {
            let stopped = format!("deferred work stopped: {message}");
            let mut record = crate::floor::note(Level::Error, &stopped);
            record
                .envelope
                .fields
                .push(("origin".to_owned(), crate::floor::text(ORIGIN)));
            crate::floor::report(ctx, &record);
            Some(stopped)
        }
        Some(Outcome::TimedOut) => {
            let stopped = "deferred work stopped: its deadline expired";
            let mut record = crate::floor::note(Level::Error, stopped);
            record
                .envelope
                .fields
                .push(("origin".to_owned(), crate::floor::text(ORIGIN)));
            crate::floor::report(ctx, &record);
            Some(stopped.to_owned())
        }
        // The tree itself was cancelled while this ran. Nothing to report and
        // nothing left to run: the remaining registrations are drained into
        // this same loop and each finds the cancellation again.
        //
        // An `exit` ends this work and nothing else. The program it would end
        // has ended, and `exit` is no failure to report.
        Some(Outcome::Cancelled | Outcome::Exited(_)) => None,
        // Nobody reads what the work returned, and the host gave this frame the
        // one reference each answer has.
        Some(Outcome::Completed(answers)) => {
            for answer in answers {
                // SAFETY: the group returned the answer and keeps no reference.
                unsafe { answer.release() };
            }
            None
        }
        // No host on this thread — an embedder that installed none. The work
        // was registered and is owed, so it runs here rather than being
        // dropped, and the only thing it loses is the deadline.
        None => {
            let outer = std::mem::replace(&mut ctx.in_deferred, true);
            let answer = call_deferred(ctx, callable);
            ctx.in_deferred = outer;
            // The request's own ending is not this work's to write.
            ctx.take_exit();
            // SAFETY: `call_deferred` answers with a value it owns.
            unsafe { answer.release() };
            None
        }
    };
    // SAFETY: the queue held exactly one reference to this callable and handed
    // it over with the `Deferred` above; nothing else points at it.
    unsafe { callable.release() };
    failed
}

/// Calls one deferred callable and leaves any failure where the host reads it.
///
/// The same translation `nvs_stdlib::task`'s `call_child` performs and for the
/// same reason: a [`Job`] has no error channel, because the host takes a
/// child's failure off the child's own context.
fn call_deferred(child: &mut Ctx, callable: Value) -> Value {
    match crate::call_callable(child, callable, &[]) {
        Ok(answer) => answer,
        // The callee already recorded what failed, and the status says which
        // tier: it is said on the context, where the host reads it.
        Err(crate::Fault::Pending(status)) => {
            child.mark_status(status);
            Value::null()
        }
        Err(crate::Fault::Thrown(class, message)) => {
            child.set_pending_as(class, message);
            Value::null()
        }
        // `Fault` is `#[non_exhaustive]`, and a deferred call reaches the other
        // variants only through a helper ABI that already raised what it means
        // — the tier that cannot be silently wrong is the fatal one.
        Err(other) => {
            child.set_pending(format!("a deferred task failed: {other:?}"));
            Value::null()
        }
    }
}

/// The `origin` field the failures above carry — `rule:errors/log-write`'s "whatever
/// structured context that call site has", which here is the one fact a reader
/// cannot recover from the record otherwise: the throw happened after the
/// response, in work the request registered rather than in the request.
const ORIGIN: &str = "deferred work";

/// The message of the record [`run_deferred_logged`] writes for one
/// registration's output.
pub const OUTPUT_MESSAGE: &str = "after-response output";

/// The most bytes of one registration's output its record's `output` field
/// has, 64 KiB.
pub const OUTPUT_CAP: usize = if cfg!(miri) { 4 * 1024 } else { 64 * 1024 };

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OutputSink;
    use crate::object::{ClassTable, MethodRow, NvsObj};

    /// `rule:concurrency/deferred-is-bounded-by-two-directives`
    /// : a core holds at most `max_concurrent` request trees open for
    /// after-response work, and the tree past the cap is refused at the call
    /// site rather than queued.
    ///
    /// One rule, so one case: split apart, a plausible implementation could
    /// pass some of these claims while failing the rest. **The cap
    /// counts trees**, so a second registration by a tree that is already
    /// counted takes nothing; **the refusal names the directive**, since that
    /// is what a program's `catch` and an operator's grep both need; and **a
    /// slot comes back when its tree ends**, which is what makes the cap a
    /// ceiling on what is in flight rather than on what has ever run.
    ///
    /// The registrations are `null` on purpose: nothing here drains, so the
    /// callables are never called, and what is being pinned is the arithmetic
    /// in front of the queue. `nvs-host`'s `tests/deferred.rs` is where a real
    /// registration runs.
    ///
    /// The configuration writes a cap of two, so the case fills it with two
    /// trees and refuses a third. The default cap is only checked to be a
    /// number a core can hold trees at.
    #[test]
    fn the_deferred_queue_is_bounded_by_max_concurrent() {
        assert!(
            Ctx::new(OutputSink::Sink).deferred_max_concurrent() > 0,
            "`rule:concurrency/deferred-is-bounded-by-two-directives`'s default cap is not a number to hold trees at"
        );
        let table: toml::Table = "[deferred]\nmax_concurrent = 2\n"
            .parse()
            .expect("the case writes valid TOML");
        let written = std::sync::Arc::new(nvs_config::Snapshot {
            config: table
                .clone()
                .try_into()
                .expect("the case writes a block this tree has"),
            table,
            ..nvs_config::Snapshot::default()
        });
        let new_tree = || {
            let mut ctx = Ctx::new(OutputSink::Sink);
            ctx.set_config(std::sync::Arc::clone(&written));
            ctx
        };
        let cap = new_tree().deferred_max_concurrent();
        assert_eq!(cap, 2, "the written cap is not the one in force");
        assert_eq!(
            trees_in_flight(),
            0,
            "this core was holding trees before the test made one"
        );

        let mut held: Vec<Ctx> = Vec::new();
        for tree in 0..cap {
            let mut ctx = new_tree();
            assert_eq!(
                ctx.defer(Value::null(), 0),
                Ok(()),
                "tree {tree} was refused under a cap of {cap}"
            );
            held.push(ctx);
        }
        assert_eq!(trees_in_flight(), cap, "the core is not counting trees");

        // A tree already counted goes on registering: the second callable is
        // more work for one tree, not a second tree.
        assert_eq!(
            held[0].defer(Value::null(), 0),
            Ok(()),
            "a tree that already holds a slot was refused its second callable"
        );
        assert_eq!(
            trees_in_flight(),
            cap,
            "a second registration by one tree took a second slot"
        );

        let mut over = new_tree();
        assert_eq!(
            over.defer(Value::null(), 0),
            Err(DeferError::AtCapacity { cap }),
            "the tree past the cap was not refused, or was not told the number"
        );

        // The end of a tree is the other half of the count.
        held.pop();
        assert_eq!(
            trees_in_flight(),
            cap - 1,
            "a tree that ended did not give its slot back"
        );
        assert_eq!(
            over.defer(Value::null(), 0),
            Ok(()),
            "the freed slot was not available to the next tree"
        );
    }

    thread_local! {
        /// The temporary directory the deferred callable below is asked about —
        /// the one the request was handed and the one its teardown sweeps.
        static WATCHED: std::cell::RefCell<Option<std::path::PathBuf>> =
            const { std::cell::RefCell::new(None) };
        /// What that callable found, or `None` if it never ran at all — which is
        /// a distinct failure from finding the directory already gone, and the
        /// whole of what the cancelled case below asserts.
        static STILL_STANDING: Cell<Option<bool>> = const { Cell::new(None) };
    }

    /// The `Core\Task::runAfterResponse` work the cases below register: it looks for
    /// the temporary directory the request was handed and records whether it
    /// was still standing when the queue drained.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver live and retained for this \
                  callee to release, and the address of a live `Value` for the \
                  result — neither is expressible in the signature compiled \
                  code calls through"
    )]
    unsafe extern "C" fn looks_for_the_directory(
        _ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        // The receiver, given back exactly as a compiled callee's exit sweep
        // gives it back. [`call_deferred`] calls with no arguments, so slot 0
        // is the whole of what `call_callable` retained.
        // SAFETY: `call_callable` passed one live value and retained it.
        unsafe { (*args).release() };
        let standing = WATCHED.with_borrow(|watched| {
            watched
                .as_ref()
                .expect("the case named a directory before draining the queue")
                .is_dir()
        });
        STILL_STANDING.with(|seen| seen.set(Some(standing)));
        // SAFETY: the caller passed the address of a live `Value` to answer
        // into, and `void` is a `null` there.
        unsafe { *out = Value::null() };
        crate::abi::OK
    }

    /// A callable value declaring no parameters whose `invoke` is a plain Rust
    /// function — a registration with no compiler in front of it.
    ///
    /// [`crate::call_callable`] reads only this much off a callable: the arity
    /// slot, the parameter tags slot, and the `invoke` method's address in its
    /// class. Everything else in `nvs_ir::lower::lower_anon_fn`'s
    /// representation is captured state, and a native callback captures
    /// nothing. The table is built once per `invoke` on each thread and kept in
    /// [`WORK_TABLES`], because a descriptor's *address* is its identity and it
    /// must outlive every instance made from it. It is freed when the thread
    /// ends, after the test has dropped every context that held the work.
    fn work_of(invoke: crate::abi::NvsFn) -> Value {
        let desc = WORK_TABLES.with_borrow_mut(|tables| {
            let table = tables
                .entry(invoke as *const u8)
                .or_insert_with(|| Box::new(work_table(invoke)));
            let id = table.id_of("{callable}").expect("the table defines it");
            table.desc(id)
        });
        #[expect(
            unsafe_code,
            reason = "the table lives in `WORK_TABLES` until the thread ends, and \
                      every instance made from it is released before — \
                      `NvsObj::new`'s whole obligation"
        )]
        let object = unsafe { NvsObj::new(desc) };
        object.set_field(crate::callable::CALLABLE_ARITY_SLOT, Value::int(0));
        object.set_field(crate::callable::CALLABLE_PARAM_TAGS_SLOT, Value::int(0));
        Value::object(object)
    }

    thread_local! {
        /// The callable tables [`work_of`] built on this thread, one per
        /// `invoke` address. They are freed when the thread ends.
        static WORK_TABLES: std::cell::RefCell<
            std::collections::HashMap<*const u8, Box<ClassTable>>,
        > = std::cell::RefCell::new(std::collections::HashMap::new());
    }

    /// The one-class table of a callable whose `invoke` is `invoke`.
    fn work_table(invoke: crate::abi::NvsFn) -> ClassTable {
        let mut table = ClassTable::new();
        let id = table.define("{callable}", &["arity", "params"], &[]);
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(
                id,
                vec![MethodRow {
                    name: crate::callable::CALLABLE_INVOKE.into(),
                    code: invoke as *const u8,
                    // Read off the object's own slots below rather than off this
                    // row — `crate::call_callable` says so.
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
        table
    }

    /// `rule:core-classes/temporary-directory-sweep`'s ordering against `rule:concurrency/after-response-outlives-the-connection`
    /// 's queue, asserted from the one side that can observe it: the last
    /// work the request registered still finds the directory it was handed,
    /// and the teardown behind it is what takes it away.
    ///
    /// Both halves are the test, and this is the request-path twin of
    /// `ctx::hooks`'s `the_sweep_runs_after_the_on_exit_queue`: a sweep that
    /// ran *before* the drain would leave the work looking at nothing, and a
    /// sweep that never ran would leave the directory standing after the
    /// context is gone — either failure alone passes an assertion that names
    /// only the other.
    ///
    /// No host is installed on this thread, so [`run_one`] takes its `None`
    /// arm and calls the work here. That is the arm with the fewest moving
    /// parts and it changes nothing about the ordering: the drain still
    /// returns before the context does.
    #[test]
    fn a_requests_temporary_dirs_are_swept_after_its_after_response_work() {
        let dir = nvs_repo::scratch("deferred-after-response");
        let standing = dir.join("standing");
        std::fs::create_dir(&standing).expect("the scratch directory exists");
        WATCHED.with_borrow_mut(|watched| *watched = Some(standing.clone()));

        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.track_temporary_dir(standing.clone());
        ctx.defer(work_of(looks_for_the_directory), 0)
            .expect("a request's own context is not sealed");
        run_deferred(&mut ctx);

        assert_eq!(
            STILL_STANDING.with(Cell::get),
            Some(true),
            "`rule:concurrency/after-response-outlives-the-connection`'s work is user code, and `rule:core-classes/temporary-directory-sweep` puts the sweep after all of it"
        );

        drop(ctx);
        assert!(
            !standing.exists(),
            "and the context's teardown, which is every ending at once, is what sweeps it"
        );
        assert_eq!(
            trees_in_flight(),
            0,
            "the drained tree is still holding a slot against `rule:concurrency/deferred-is-bounded-by-two-directives`'s cap"
        );
    }

    /// `rule:core-classes/temporary-directory-sweep`'s "a request that died mid-flight", which is only a sweep at all
    /// because of `rule:http-server/a-requests-blast-radius-is-bounded-at-four-tiers`:
    /// the request goes, the worker does not, and the context it is left
    /// holding is what runs the sweep.
    ///
    /// The other half is that the abort runs **no user code** — `rule:concurrency/cancellation-runs-no-user-code`'s
    /// teardown — so the registrations go unrun. Asserted together because a
    /// worker that drained a cancelled request's queue would pass the sweep
    /// assertion while running exactly the script that rule forbids, and one that
    /// dropped the tree without sweeping would pass the ordering one.
    #[test]
    fn an_aborted_requests_dirs_are_swept_by_the_surviving_worker() {
        let dir = nvs_repo::scratch("deferred-aborted");
        let standing = dir.join("standing");
        std::fs::create_dir(&standing).expect("the scratch directory exists");
        WATCHED.with_borrow_mut(|watched| *watched = Some(standing.clone()));

        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.track_temporary_dir(standing.clone());
        ctx.defer(work_of(looks_for_the_directory), 0)
            .expect("a request's own context is not sealed");

        // The abort. Nothing drains the queue on this path: the request's own
        // frame never returned ordinarily, so the host reaches the teardown
        // rather than `run_deferred`.
        let _stopped = ctx.cancel();
        assert!(ctx.cancelled(), "the request was not stopped for the abort");
        assert!(standing.is_dir(), "the abort is not itself a deletion");

        drop(ctx);

        assert_eq!(
            STILL_STANDING.with(Cell::get),
            None,
            "a cancellation ran the request's after-response work"
        );
        assert!(
            !standing.exists(),
            "the worker survived the request and still owes it the sweep"
        );
        assert_eq!(
            trees_in_flight(),
            0,
            "a tree that ended without draining kept its slot against `rule:concurrency/deferred-is-bounded-by-two-directives`'s cap"
        );
    }

    /// The bytes [`prints_past_the_cap`] writes: one byte short of the cap,
    /// then a two-byte character that crosses it, then 100 more bytes.
    fn past_the_cap() -> Vec<u8> {
        let mut bytes = vec![b'a'; OUTPUT_CAP - 1];
        bytes.extend_from_slice("é".as_bytes());
        bytes.extend_from_slice(&[b'b'; 100]);
        bytes
    }

    /// Work that prints [`past_the_cap`] and ends ordinarily.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver live and retained for this \
                  callee to release, and the address of a live `Value` for the result"
    )]
    unsafe extern "C" fn prints_past_the_cap(
        ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        // SAFETY: `call_callable` passed one live value and retained it, and a
        // live context.
        unsafe { (*args).release() };
        // SAFETY: as above.
        let ctx = unsafe { &mut *ctx };
        ctx.write_output(&past_the_cap())
            .expect("a buffer sink does not fail");
        // SAFETY: the caller passed the address of a live `Value`.
        unsafe { *out = Value::null() };
        crate::abi::OK
    }

    /// Work that prints one line and then throws.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver live and retained for this \
                  callee to release, and the address of a live `Value` for the result"
    )]
    unsafe extern "C" fn prints_then_throws(
        ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        // SAFETY: `call_callable` passed one live value and retained it, and a
        // live context.
        unsafe { (*args).release() };
        // SAFETY: as above.
        let ctx = unsafe { &mut *ctx };
        ctx.write_output(b"printed before the throw")
            .expect("a buffer sink does not fail");
        ctx.set_pending("the work failed");
        // SAFETY: the caller passed the address of a live `Value`.
        unsafe { *out = Value::null() };
        crate::abi::THROWN
    }

    /// Runs `work` as a request's only registration through the logged drain,
    /// and returns the fields of each record it kept, parsed.
    fn logged_records(work: crate::abi::NvsFn) -> Vec<serde_json::Value> {
        let records = crate::test_records::TestRecords::new();
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_test_records(std::rc::Rc::clone(&records));
        ctx.defer(work_of(work), 0)
            .expect("a request's own context is not sealed");
        let _ = run_deferred_logged(&mut ctx);
        drop(ctx);
        let kept = records.logs();
        kept.iter()
            .filter(|log| log.message == OUTPUT_MESSAGE)
            .map(|log| serde_json::from_str(&log.fields).expect("the fields are one JSON object"))
            .collect()
    }

    /// `rule:tooling/echo-always-has-a-sink`: the record has at most 64 KiB of
    /// the output, cut at the start of a character, and the length of all of it.
    #[test]
    fn after_response_output_past_the_cap_is_cut_and_its_length_kept() {
        let kept = logged_records(prints_past_the_cap);
        assert_eq!(kept.len(), 1, "one registration is one record: {kept:?}");
        let output = kept[0]["output"]
            .as_str()
            .expect("the record has its output as text");
        assert_eq!(
            output.len(),
            OUTPUT_CAP - 1,
            "the cut is not at the start of the character that crosses the cap"
        );
        assert!(
            output.bytes().all(|byte| byte == b'a'),
            "the kept text is not the output's start"
        );
        assert_eq!(
            kept[0]["output_bytes"].as_u64(),
            u64::try_from(past_the_cap().len()).ok(),
            "the record does not have the length of the whole output"
        );
    }

    /// `rule:tooling/echo-always-has-a-sink`: work that throws is logged with
    /// what it printed before the throw.
    #[test]
    fn a_throwing_after_response_callable_logs_what_it_printed() {
        let kept = logged_records(prints_then_throws);
        assert_eq!(kept.len(), 1, "the throw lost the work's output: {kept:?}");
        assert_eq!(kept[0]["output"].as_str(), Some("printed before the throw"));
        assert_eq!(kept[0]["output_bytes"].as_u64(), Some(24));
    }

    thread_local! {
        /// The string [`returns_a_counted_string`] returns a reference to.
        static RETURNED: std::cell::RefCell<Option<crate::NvsStr>> =
            const { std::cell::RefCell::new(None) };
    }

    /// Work whose result is a counted string that the test has a reference to as well.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver live and retained for this \
                  callee to release, and the address of a live `Value` for the result"
    )]
    unsafe extern "C" fn returns_a_counted_string(
        _ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        // SAFETY: `call_callable` passed one live value and retained it.
        unsafe { (*args).release() };
        let answer = RETURNED
            .with_borrow(Clone::clone)
            .expect("the case made the string");
        // SAFETY: the caller passed the address of a live `Value`.
        unsafe { *out = Value::bytes(answer) };
        crate::abi::OK
    }

    /// Nobody reads what after-response work returns, so the drain gives the reference back. No
    /// host is installed on this thread, so [`run_one`] calls the work itself.
    #[test]
    fn the_result_of_work_with_no_host_is_released_once() {
        let returned = crate::NvsStr::new(b"what the work returned");
        RETURNED.with_borrow_mut(|slot| *slot = Some(returned.clone()));
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.defer(work_of(returns_a_counted_string), 0)
            .expect("a request's own context is not sealed");
        run_deferred(&mut ctx);
        drop(ctx);
        RETURNED.with_borrow_mut(|slot| *slot = None);
        assert_eq!(returned.refcount(), 1, "only this frame has the string");
    }
}
