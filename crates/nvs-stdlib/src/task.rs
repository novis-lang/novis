//! `Core\Task` — `rule:concurrency/one-scheduler`'s
//! structured concurrency: two members that hand their host a group, and a
//! third that hands the request one callable to run once it is over.
//!
//! The typing `rule:concurrency/all-answers-a-typed-shape` and
//! `rule:concurrency/map-preserves-keys-and-order` state is the half that reaches furthest. `Task::all` takes a
//! shape of zero-argument callables and answers a shape with the same field
//! names, each field carrying *that field's* declared return type.
//! [`crate::registry::CoreTy::ShapeOfCallables`] is the mechanism and owns why
//! no writable type at that position could say it; `nvs_types::generics`'
//! `bind` is the one place the answer's shape is assembled.
//!
//! `Task::map` needs none of that, and the contrast is `rule:concurrency/map-preserves-keys-and-order`'s whole argument for
//! two members rather than one. Its subject is an `array<T>` and its callback
//! is written once for every element, so one ordinary
//! [`crate::registry::CoreTy::CallableSig`] binds `U` from that callback's own
//! written return type and the answer is `array<U>` — the same three-line
//! shape `Core\Arr::map` already has, plus `rule:concurrency/limit-and-deadline-are-the-only-bounds`'s options bag. A shape cannot
//! express "one per element of a runtime array" and an array cannot carry a
//! per-element type; each member is the cheap spelling of exactly the job the
//! other cannot state.
//!
//! # Both bodies are the same three steps
//!
//! Neither member runs a child itself. [`nvs_runtime::host`] is the seam, and
//! that module's docs are the one home for why it is a thread-local declared in
//! `nvs-runtime` rather than a dependency on `nvs-host`, and why what crosses
//! it is a **whole group** rather than a `spawn`/`wait`/`cancel` for this
//! member to sequence. So each body is:
//!
//! 1. Turn its argument into one [`Job`](nvs_runtime::host::Job) per child —
//!    the one thing the two members do differently, since an anonymous object
//!    carries a different callable per field and an array shares one callback.
//! 2. Hand the jobs and `rule:concurrency/limit-and-deadline-are-the-only-bounds`'s [`Bounds`](nvs_runtime::host::Bounds) to the host
//!    through [`run_group`](nvs_runtime::host::Host::run_group), which returns
//!    only with nothing still running (`rule:concurrency/nothing-is-still-running-when-a-call-returns`).
//! 3. Put the answers back into the shape the signature promised — the same
//!    field names for `all`, the same keys and order for `map`.
//!
//! **A job's captures are borrowed, not owned**, which is what discharges the
//! release obligation [`Job`](nvs_runtime::host::Job) documents for a job that
//! is dropped without ever being called. This frame outlives the group: the
//! call does not return while a child is still running, and a cancelled
//! parent's children are unwound without being resumed. What a job borrows
//! stays alive for as long, although a child may write the property it came
//! from:
//!
//! - `map`'s elements and its callback. The compiled caller holds both
//!   arguments, so a child's write copies the array first
//!   (`rule:expressions/an-operand-keeps-its-value-while-later-operands-run`).
//! - `all`'s callables. An object is changed in place, so a child can replace
//!   a field of the held argument. `all` therefore holds each callable itself.
//!   **What it spends:** one retain and one release per field.
//!
//! The one thing a job owns is `map`'s rendered `$key`, and it owns it
//! as a Rust `String` rather than as a [`Value`] precisely so that dropping the
//! job releases it with no `Drop` of our own to remember.
//!
//! **`all`'s result is the argument's own class, and the tags it promises are
//! the result's.** Step 3 builds the answer from the argument's class
//! descriptor, because `rule:types/object-top`'s shape class is named for its
//! field names alone (`nvs_ir::lower::shape_class_label`) and those are
//! identical on both sides. That descriptor's per-slot tags would otherwise be
//! the *argument's*, where every field holds a callable, and `$page->count = 5`
//! on a field declared `fn (): int` would be refused for writing an `int` to a
//! slot promising `object`. So the call site records the **result** shape's
//! representations against that same label
//! (`nvs_ir::lower::Lowering::record_core_result_shape`), which degrades every
//! slot the two spell differently to unchecked, exactly as two disagreeing
//! anonymous objects of one shape already do — `nvs_runtime::object`'s module doc
//! § *What a shape write checks*, case 4.
//!
//! # `{limit, deadline}` is the only optioned spelling
//!
//! `rule:concurrency/limit-and-deadline-are-the-only-bounds`: one trailing options shape
//! (`rule:core-api/shape-rules` R2), the same two fields on `all` and on `map`.
//! Both default to [`Const::Null`] and both mean "unbounded" there — `limit`
//! because an anonymous object is already bounded by its field count, and
//! `deadline` because a call that names none is bounded by its request's own
//! `wall_time` and `cpu_time`, which are uncapped unless the deployment writes
//! them. There is no `timeout` member and no `race`: a timeout on a group *is*
//! the `deadline` option, and `race`'s wanted case keeps the name `Task::first`.
//!
//! # `runAfterResponse` is a registration, not a group
//!
//! `rule:concurrency/after-response-outlives-the-connection`'s member shares the class and nothing else: it starts no child, waits
//! for nothing, and returns while the request is still running. Its whole body
//! is a retain and a push, and everything that makes it a *task* — when the
//! callable runs, what a host with no response does about "after the response",
//! why the queue seals while it drains, where a throw out of it goes, and why
//! `rule:concurrency/deferred-is-bounded-by-two-directives`'s `max_concurrent` is a gap rather than a count — belongs to
//! [`nvs_runtime::deferred`], which is that behaviour's one home.
//! Its options bag is [`DEFERRED_OPTIONS`] rather than [`OPTIONS`] for the same
//! reason: a single callable has no concurrency for a `limit` to shape.

use std::time::Duration;

use nvs_runtime::host::{Bounds, Job, Outcome};
use nvs_runtime::{
    Ctx, Fault, NvsArray, NvsObj, OwnedValue, Tag, ThrownClass, TypeArguments, Value,
};

use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreOption, CoreTy, ErrorDoc, MethodDoc, ParamDoc,
    TextOrigin,
};
use crate::time::DURATION_NAME;

/// This class's fully-qualified name, in one place so the registry row and
/// every consumer that matches on it cannot drift apart.
pub(crate) const NAME: &str = r"Core\Task";

/// `rule:concurrency/limit-and-deadline-are-the-only-bounds`'s `{ limit?: uint, deadline?: Duration }`, in the order the ABI passes
/// them.
///
/// Both are [`Const::Null`] rather than a number, for that variant's own
/// stated reason: neither type has an "unbounded" value in it, and a `limit`
/// of `0` would be a real bound meaning "run nothing". The module doc above is
/// the one home for what each default means.
const OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "limit",
        ty: CoreTy::Uint,
        default: Const::Null,
    },
    CoreOption {
        name: "deadline",
        ty: CoreTy::Instance(DURATION_NAME),
        default: Const::Null,
    },
];

/// `rule:concurrency/after-response-outlives-the-connection`'s own options bag: one field, because a single deferred callable has no
/// concurrency for a `limit` to shape. `deadline` means what `rule:concurrency/deferred-is-bounded-by-two-directives` says rather
/// than what [`OPTIONS`] says — omitted, the call inherits `[deferred]
/// deadline` and not the tree's `wall_time`, which is over by then.
const DEFERRED_OPTIONS: &[CoreOption] = &[CoreOption {
    name: "deadline",
    ty: CoreTy::Instance(DURATION_NAME),
    default: Const::Null,
}];

/// `Core\Task`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Runs work as tasks. `all()` and `map()` run several tasks at the same time and return \
            when every one has finished. `runAfterResponse()` runs one function after the response is \
            sent.",
};

/// The registry row. See [`crate::registry::CLASSES`].
///
/// `rule:concurrency/all-answers-a-typed-shape`'s `Core\Task`: structured
/// concurrency is a language surface over the `nvs-host` scheduler. The
/// signature is here and the body is a placeholder — [`crate::task`] owns
/// why, and it is the one row of the three that is not compile-time folded.
// rank: 510
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "all",
            names: &["tasks"],
            params: &[CoreTy::ShapeOfCallables("S"), CoreTy::Options(OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::Var("S"),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_task_all",
            doc: Some(&ALL_DOC),
        },
        CoreMethod {
            name: "map",
            names: &["items", "fn"],
            params: &[
                CoreTy::Array(&CoreTy::Var("T")),
                CoreTy::CallableSig(&[CoreTy::Var("T"), CoreTy::Key], &CoreTy::Var("U")),
                CoreTy::Options(OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Var("U")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_task_map",
            doc: Some(&MAP_DOC),
        },
        CoreMethod {
            name: "runAfterResponse",
            names: &["fn"],
            params: &[
                CoreTy::CallableSig(&[], &CoreTy::Mixed),
                CoreTy::Options(DEFERRED_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_task_run_after_response",
            doc: Some(&AFTER_RESPONSE_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `rule:concurrency/limit-and-deadline-are-the-only-bounds`'s two options, documented once — both members carry the same two.
const LIMIT_DOC: ParamDoc = ParamDoc {
    name: "limit",
    desc: "The most tasks that run at the same time. The other tasks wait until one finishes. \
           Without it, every task starts at once.",
    shape: &[],
};

/// See [`LIMIT_DOC`].
const DEADLINE_DOC: ParamDoc = ParamDoc {
    name: "deadline",
    desc: "The time limit for the whole call, not for each task. Without it, the request's \
           `[limits] wall_time` setting is the limit.",
    shape: &[],
};

/// `rule:concurrency/nothing-is-still-running-when-a-call-returns`'s table, as the two rows a card names — the same on both
/// members, because [`run_group`] is.
const GROUP_ERRORS: &[ErrorDoc] = &[
    ErrorDoc {
        error: "LogicError",
        desc: "When `limit` is `0`. No task could start, so the call could never finish.",
    },
    ErrorDoc {
        error: "TimeoutError",
        desc: "When `deadline` runs out before every task has finished. Every task is stopped \
               first, and the call waits until they have stopped.",
    },
];

/// `Core\Task::all`'s reference card — `rule:core-api/reference-card`.
const ALL_DOC: MethodDoc = MethodDoc {
    short: "Runs every function in the `$tasks` object at the same time, and waits until all \
            of them have finished. The result is an object with the same field names, and each \
            field has the type its function returns. Each task has the same capabilities and the \
            same memory limit as the code that calls `all()`.",
    params: &[
        ParamDoc {
            name: "tasks",
            desc: "An object whose fields are anonymous functions with no parameters, such as \
                   `{ a: fn (): int => 1 }`. You can write the object in the call, or pass a \
                   variable or a property that contains it. The type `callable` does not say what \
                   a function returns. For a field with that type, the result has the type `mixed`.",
            shape: &[],
        },
        LIMIT_DOC,
        DEADLINE_DOC,
    ],
    ret: "An object with the value each function returned. No task is still running when the call \
          returns. If a task throws an error, the other tasks are stopped, and the call throws \
          that same error.",
    errors: GROUP_ERRORS,
};

/// `Core\Task::map`'s reference card — `rule:core-api/reference-card`.
const MAP_DOC: MethodDoc = MethodDoc {
    short: "Calls `$fn` once for each element of `$items`, and runs the calls at the same time. \
            The result has the same keys in the same order as `$items`, whichever call finishes \
            first.",
    params: &[
        ParamDoc {
            name: "items",
            desc: "The array. Each element is given to `$fn` in a task of its own.",
            shape: &[],
        },
        ParamDoc {
            name: "fn",
            desc: "The function to call. It gets `($value, $key)`, and it may declare only \
                   `$value`. The key is always a `string`. Its return type is the type of each \
                   element of the result.",
            shape: &[],
        },
        LIMIT_DOC,
        DEADLINE_DOC,
    ],
    ret: "An array with what `$fn` returned for each element, under the element's own key. An \
          empty `$items` gives an empty array. No task is still running when the call returns. \
          If a task throws an error, the other tasks are stopped, and the call throws that same \
          error.",
    errors: GROUP_ERRORS,
};

/// `Core\Task::runAfterResponse`'s reference card — `rule:core-api/reference-card`.
const AFTER_RESPONSE_DOC: MethodDoc = MethodDoc {
    short: "Runs `$fn` after the response is sent, so the client does not wait for it. Use it for \
            receipts, webhooks and audit logs. The work is not saved anywhere: if the process \
            stops, the work is lost and nothing tries it again.",
    params: &[
        ParamDoc {
            name: "fn",
            desc: "The function to run. It takes no arguments, and its return value is ignored. An \
                   error it throws is written to the log, and no `catch` in the request sees it. \
                   On a server and in `Core\\Test::request`, all that it prints with `echo` goes \
                   to the log as one record. The record's `output` field has at most 64 KiB of \
                   it. The `output_bytes` field is the length of the whole output.",
            shape: &[],
        },
        ParamDoc {
            name: "deadline",
            desc: "The longest time `$fn` may run. Without it, the `[deferred] deadline` \
                   setting is the limit. The request's `[limits] wall_time` does not apply here, \
                   but its other `[limits]` settings do.",
            shape: &[],
        },
    ],
    ret: "Nothing. The functions run one at a time, in the order you added them. They do not run \
          if the request ends with an uncaught error, an `exit` or a fatal error.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "When the call is made inside a task that `Core\\Task::all`, `Core\\Task::map` or \
               `runAfterResponse` started. Only the request itself may call it, so return the work \
               to the request and call `runAfterResponse` there.",
    }],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::symbols`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_task_all" => nvs_core_task_all::ENTRY,
        "nvs_core_task_map" => return Some(nvs_core_task_map::entry()),
        "nvs_core_task_run_after_response" => nvs_core_task_run_after_response::ENTRY,
        _ => return None,
    }))
}

// ============================================================================
// The three steps both members share
// ============================================================================

/// `rule:concurrency/limit-and-deadline-are-the-only-bounds`'s two options, decoded off the trailing slots that start at `at`.
///
/// `null` is "unspecified" in both, which is [`Const::Null`]'s own meaning
/// here and [`Bounds`]' `None` on the other side — the module doc above is the
/// one home for why neither default is a number.
///
/// # Errors
///
/// A `limit` of `0`, as a catchable `LogicError`. `rule:concurrency/limit-and-deadline-are-the-only-bounds` makes exceeding the limit
/// *schedule* rather than throw, so every positive value is a shaper and none
/// of them is an error; zero is the one value that is not a shaper at all — it
/// admits no child, so the group could never reach `rule:concurrency/nothing-is-still-running-when-a-call-returns`'s "every child
/// returned" and the call would wait for a completion nothing can produce.
/// Refusing it where it is written is the only answer that is not a wedge
/// (security and request isolation), and a program can write it, so `rule:errors/propagation` makes it
/// a throw rather than a fault.
fn bounds(args: &[Value], at: usize, member: &str) -> Result<Bounds, Fault> {
    let limit = match args[at].as_uint() {
        None => None,
        Some(0) => {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "{member}: `limit` is how many children may run at once, so `0` is a group \
                     that can never finish; omit the option for unbounded"
                ),
            ));
        }
        // Saturating rather than refusing: a limit past `u32::MAX` is one no
        // anonymous object and no array can reach, so it means the same thing the
        // largest representable one does.
        Some(count) => Some(u32::try_from(count).unwrap_or(u32::MAX)),
    };
    let deadline = if args[at + 1].obj_ptr().is_some() {
        let nanos = crate::time::nanos_of(args, at + 1, "deadline")?;
        // A deadline already in the past is a group that is out of time before
        // it starts, which `Duration::ZERO` says exactly.
        Some(Duration::from_nanos(u64::try_from(nanos).unwrap_or(0)))
    } else {
        None
    };
    Ok(Bounds { limit, deadline })
}

/// Runs one child's callable and leaves any failure where the host reads it.
///
/// A [`Job`] answers with a [`Value`] and has no error channel, because the
/// host takes a child's failure off the child's own context — `Ctx::pending`
/// is what `nvs_host::group` tests, and `rule:concurrency/nothing-is-still-running-when-a-call-returns`'s *first* throw is decided from
/// there. So a fault that would ordinarily become this helper's return status
/// is recorded on the child's context instead, which is the same translation
/// `nvs_runtime`'s helper ABI performs one frame further out.
///
/// `Core\Task::map` is the one member that passes arguments here, and its row
/// declares the callback's signature, so the type arguments are proven.
fn call_child(ctx: &mut Ctx, callback: Value, args: &[Value]) -> Value {
    match nvs_runtime::call_callable_at(ctx, callback, args, TypeArguments::Proven) {
        Ok(answer) => answer,
        // The callee already recorded what failed. Which tier it was is the
        // status, and it is said on the context because a job has no status to
        // return it in.
        Err(Fault::Pending(status)) => {
            ctx.mark_status(status);
            Value::null()
        }
        Err(Fault::Thrown(class, message)) => {
            ctx.set_pending_as(class, message);
            Value::null()
        }
        Err(Fault::ThrownWithSlots(class, message, slots)) => {
            #[expect(
                unsafe_code,
                reason = "the fault transferred these references, and \
                          `raise_with_slots` takes each of them; whoever built \
                          the fault gave each slot its declared type and named \
                          every slot that needs a value"
            )]
            unsafe {
                ctx.raise_with_slots(class, &message, &slots.into_vec());
            }
            Value::null()
        }
        Err(Fault::Fatal(message)) => {
            ctx.set_pending_fatal(message);
            Value::null()
        }
        // `Fault` is `#[non_exhaustive]`: a variant added later still has to
        // reach the child's context as *something*, and the tier that cannot
        // be silently wrong is the fatal one.
        Err(other) => {
            ctx.set_pending_fatal(format!(
                "internal error: an unhandled fault reached a task child: {other:?}"
            ));
            Value::null()
        }
    }
}

/// Hands `jobs` to this thread's host and turns `rule:concurrency/nothing-is-still-running-when-a-call-returns`'s table into what a member
/// returns.
///
/// # Errors
///
/// The child's throw, re-raised on this context so the class and the trace a
/// child built are the ones that propagate rather than a message copied out of
/// them; `TimeoutError` for an expired deadline, which is the one row of `rule:concurrency/nothing-is-still-running-when-a-call-returns`'s
/// table the host cannot name because it does not know the class; and a
/// [`Fault::fatal`] for a thread with no host at all, which is an embedder that
/// installed none — `nvs run` and every `.nvst` case go through
/// `nvs_host::Scheduler::run`, which installs one.
fn run_group(
    ctx: &mut Ctx,
    jobs: Vec<Job>,
    bounds: Bounds,
    member: &str,
) -> Result<Vec<Value>, Fault> {
    let outcome = nvs_runtime::host::with_current(|host| host.run_group(ctx, jobs, bounds));
    match outcome {
        Some(Outcome::Completed(answers)) => Ok(answers),
        Some(Outcome::Threw(thrown)) => {
            ctx.raise(thrown);
            Err(Fault::Pending(nvs_runtime::THROWN))
        }
        Some(Outcome::Fatal(message)) => Err(Fault::fatal(message)),
        // The child's `exit` ends this caller too, with the same status.
        Some(Outcome::Exited(code)) => {
            ctx.set_exit_code(code);
            Err(Fault::Pending(nvs_runtime::EXITED))
        }
        Some(Outcome::TimedOut) => Err(Fault::thrown_as(
            ThrownClass::Timeout,
            format!("{member}: the deadline expired before every child returned"),
        )),
        // The *calling* task was cancelled while it waited here — `rule:concurrency/nothing-is-still-running-when-a-call-returns`'s last
        // row. Not a throw and not a value: the request is over, so the answer
        // is the flag `nvs_safepoint` already reports as a `FATAL` no `catch`
        // sees, and the member returns ordinarily to let the frames between
        // here and that poll unwind by `rule:errors/propagation`'s status. `Host::sleep`'s
        // `Woken::Cancelled` takes the identical route.
        Some(Outcome::Cancelled) => Err(ctx.cancel()),
        None => Err(Fault::fatal(format!(
            "{member} needs a scheduler on this thread and there is none"
        ))),
    }
}

// ============================================================================
// The two members
// ============================================================================

nvs_runtime::nvs_helper! {
    /// `Core\Task::all({...}, {limit?, deadline?}): S` — `rule:concurrency/all-answers-a-typed-shape`'s fixed,
    /// heterogeneous set.
    ///
    /// The argument is an `rule:types/object-top` shape value, which is an ordinary object
    /// whose slots are its fields in sorted name order, so a job per slot is a
    /// job per field and the *order* the host is given is the same order the
    /// answers come back in. The result reuses the argument's class descriptor:
    /// a shape class is named for its field names alone and the two shapes
    /// share them, which is also where this module's one known gap is.
    fn nvs_core_task_all(ctx, args: [3]) {
        let shape = receiver(args, "Core\\Task::all")?;
        let bounds = bounds(args, 1, "Core\\Task::all")?;

        // The checker refuses a field whose written signature has a parameter
        // (`E0878`), and a field typed bare `callable` reaches here unproven.
        // Each child is called with no arguments, so such a field throws here,
        // before any child starts.
        //
        // `callables` holds one reference to each until every child is over,
        // because a child may replace a field of the argument — the module
        // doc's paragraph on what a job captures.
        let mut callables = Vec::with_capacity(shape.field_count());
        for slot in 0..shape.field_count() {
            let callable = shape.field(slot);
            let arity = nvs_runtime::callable_arity(callable)?;
            if arity > 0 {
                return Err(Fault::thrown_as(
                    ThrownClass::Logic,
                    format!(
                        "Core\\Task::all calls each field's function with no arguments, and one \
                         of them has {arity} parameter(s)"
                    ),
                ));
            }
            #[expect(
                unsafe_code,
                reason = "the field of a live object owns a reference to its \
                          value, and no program code runs between the read and \
                          this retain"
            )]
            callables.push(unsafe { OwnedValue::retained(callable) });
        }

        let jobs: Vec<Job> = callables
            .iter()
            .map(|held| {
                let callable = held.get();
                Box::new(move |ctx: &mut Ctx| call_child(ctx, callable, &[])) as Job
            })
            .collect();
        let answers = run_group(ctx, jobs, bounds, "Core\\Task::all")?;

        #[expect(
            unsafe_code,
            reason = "the descriptor is the argument's own, and the context \
                      shares ownership of the table it lives in — `Unit::install_in` \
                      is what makes it outlive both this call and the unit"
        )]
        let result = unsafe { NvsObj::new(shape.class()) };
        for (slot, answer) in answers.into_iter().enumerate() {
            // Each answer is a child's own reference, transferred into the slot.
            result.set_field(slot, answer);
        }
        Ok(Value::object(result))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Task::map(array<T> $items, callable $fn, {limit?, deadline?}): array<U>`
    /// — `rule:concurrency/map-preserves-keys-and-order`'s homogeneous case.
    ///
    /// The keys and the order are the subject's, "regardless of completion
    /// order" (`rule:concurrency/map-preserves-keys-and-order`): the jobs are built in the subject's own slot order, the
    /// answers come back in that same order, and each is stored under the key
    /// its entry already had. Nothing sorts and nothing renumbers.
    ///
    /// The callback receives `($value, $key)` and may declare fewer parameters,
    /// the same rule `Core\Arr::map` documents — and the same reason to read
    /// `callable_arity` once before the walk rather than build a key per element
    /// for `nvs_runtime::call_callable` to trim away.
    fn nvs_core_task_map(ctx, args: [4]) -> Value, owns NvsArray {
        // Unreachable from source: the subject is a `CoreTy::Array` parameter,
        // so anything else is `E0401: expected array<T>, found …` at the call.
        // A wrong tag here is compiled code disagreeing with the registry.
        let subject = args[0].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Task::map expected an `array`, got tag {}",
                args[0].tag_byte()
            ))
        })?;
        let base = crate::arr::borrowed(subject);
        let bounds = bounds(args, 2, "Core\\Task::map")?;
        let wants_key = nvs_runtime::callable_arity(args[1])? >= 2;
        let callback = args[1];

        // The keys stay here, borrowed from the subject, because a job is
        // `'static` and cannot hold one; what a job carries is the *rendered*
        // key, and only where the callback declared a parameter for it.
        //
        // Both lists and each job's own box are asked of the memory limit
        // first. A box has what its job captures: the rendered key, the
        // callback and the element.
        let count = base.count();
        let each = size_of::<nvs_runtime::SlotKey>()
            + size_of::<Job>()
            + size_of::<(Option<nvs_runtime::NvsStr>, Value, Value)>();
        nvs_runtime::affordable(count.checked_mul(each), "Core\\Task::map")?;
        let mut keys = Vec::with_capacity(count);
        let mut jobs: Vec<Job> = Vec::with_capacity(count);
        let mut from = 0usize;
        let slots = std::iter::from_fn(|| {
            let slot = base.next_slot(from)?;
            from = slot + 1;
            Some(slot)
        });
        nvs_runtime::bounded_loop(ctx, "Core\\Task::map", slots, |ctx, slot| {
            let value = base
                .value_at(slot)
                .expect("next_slot only names live entries");
            let key = base
                .slot_key(slot)
                .expect("next_slot only names live entries");
            // A `String` rather than a `Value`, so that a job the group never
            // reaches releases it by being dropped — the module doc's own
            // paragraph on what a job owns.
            let rendered = wants_key.then(|| key.to_str().to_owned());
            // The key of a list is a new text, which asks the memory limit
            // itself. A refused one is empty, and no callback may see it.
            if wants_key && let Some(fault) = ctx.memory_breach() {
                return Err(fault);
            }
            keys.push(key);
            jobs.push(Box::new(move |ctx: &mut Ctx| {
                let Some(text) = rendered else {
                    return call_child(ctx, callback, &[value]);
                };
                // One reference for the duration of the call; `call_callable`
                // takes its own.
                #[expect(clippy::disallowed_methods, reason = "an array key is a `string`")]
                let key_arg = OwnedValue::str(text);
                let answer = call_child(ctx, callback, &[value, key_arg.get()]);
                drop(key_arg);
                answer
            }));
            Ok(())
        })?;

        let answers = run_group(ctx, jobs, bounds, "Core\\Task::map")?;
        // The whole store at once, so no old one is there beside a new one.
        let mut out = NvsArray::with_capacity(answers.len());
        for (key, answer) in keys.into_iter().zip(answers) {
            crate::arr::store_at(&mut out, key, answer);
        }
        Ok(Value::array(out))
    } apply(result, _subject) {
        result
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Task::runAfterResponse(callable $fn, {deadline?}): void` — `rule:concurrency/after-response-outlives-the-connection`
    /// 's deferred work.
    ///
    /// The registration is the whole body, and the two things it does that a
    /// caller could not are the retain and the cap. `nvs_runtime::deferred` is
    /// the one home for *when* the callable runs — a host with no response has
    /// to answer that too — and for why the cap counts request trees rather
    /// than callables.
    fn nvs_core_task_run_after_response(ctx, args: [2]) {
        // The row's first parameter is `CoreTy::Callable`, so `E0401` refuses a
        // `null` at the call and this guard is unreachable from source: what it
        // catches is a lowering bug, and it is here because the slot it would
        // otherwise write is one nothing looks at again until the request is
        // over.
        if args[0].tag() == Some(Tag::Null) {
            return Err(Fault::fatal(
                "Core\\Task::runAfterResponse expected a callable, got null".to_string(),
            ));
        }
        // `rule:concurrency/deferred-is-bounded-by-two-directives`: the option the call named, or the tree's own default, both in
        // nanoseconds, where the queue reads `0` as "no deadline". A named
        // deadline of zero or less is out of time before the callable starts,
        // as [`bounds`] reads it for a group, so it becomes the smallest one
        // there is rather than that `0`.
        let deadline = if args[1].obj_ptr().is_some() {
            let nanos = crate::time::nanos_of(args, 1, "deadline")?;
            u64::try_from(nanos).unwrap_or(0).max(1)
        } else {
            ctx.deferred_deadline()
        };
        #[expect(
            unsafe_code,
            reason = "the argument is borrowed from the caller's frame and the \
                      context keeps it past this call, so it needs a reference \
                      of its own — which `Ctx::defer` then owns, or hands back \
                      by refusing"
        )]
        // SAFETY: the value is owned by the caller's argument slot, which
        // outlives this call; the reference taken here is the one the queue
        // releases when the work runs or the request ends.
        let callable = unsafe { OwnedValue::retained(args[0]) }.into_raw();
        let refused = match ctx.defer(callable, deadline) {
            Ok(()) => return Ok(Value::null()),
            Err(refused) => refused,
        };
        #[expect(
            unsafe_code,
            reason = "a refused registration kept nothing, so the reference \
                      retained just above is this frame's to release"
        )]
        // SAFETY: `defer` took no ownership on the refusal path, and this is the
        // reference taken immediately above.
        drop(unsafe { OwnedValue::from_raw(callable) });
        Err(Fault::thrown(match refused {
            // `rule:concurrency/only-the-request-registers-deferred-work`: retrying cannot help, so the message says what
            // to do instead rather than what went wrong.
            nvs_runtime::deferred::DeferError::Sealed => {
                "Core\\Task::runAfterResponse: only the request's own task may defer work, and this \
                 is a child task — a `Core\\Task` child or deferred work itself; \
                 hand it back to the request that started you"
                    .to_string()
            }
            // `rule:concurrency/a-full-deferred-executor-throws`: load rather than a mistake, so the message names the
            // directive an operator would change and the two things the
            // program can still do about it.
            nvs_runtime::deferred::DeferError::AtCapacity { cap } => format!(
                "Core\\Task::runAfterResponse: this core is already holding {cap} request trees for \
                 after-response work, which is `[deferred] max_concurrent`; do the work inline, \
                 respond without it, or ask the caller to retry"
            ),
        }))
    }
}

/// The anonymous object in argument slot 0, borrowed.
///
/// # Errors
///
/// A [`Fault::fatal`] for a non-object: [`CoreTy::ShapeOfCallables`] accepts a
/// shape and nothing else, and `nvs_types` has already refused everything
/// else where it was written, so a wrong tag here is compiled code disagreeing
/// with the registry rather than anything a program can write.
fn receiver(args: &[Value], member: &str) -> Result<std::mem::ManuallyDrop<NvsObj>, Fault> {
    let ptr = args[0].obj_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "{member} expected a shape, got tag {}",
            args[0].tag_byte()
        ))
    })?;
    #[expect(
        unsafe_code,
        reason = "an object argument owns a reference to a live allocation, so \
                  it is live for the length of this call, and the handle is \
                  never dropped"
    )]
    Ok(std::mem::ManuallyDrop::new(unsafe {
        NvsObj::from_raw(ptr)
    }))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use nvs_runtime::host::{
        Bounds, Entry, Host, Job, Narrowing, Outcome, Output, Placement, Running, StartError,
        Waker, Woken,
    };
    use nvs_runtime::{
        CALLABLE_ARITY_SLOT, CALLABLE_INVOKE, CALLABLE_PARAM_TAG_ANY, CALLABLE_PARAM_TAGS_SLOT,
        ClassTable, Ctx, MethodRow, NvsArray, NvsFn, NvsObj, NvsStr, OwnedValue, Value,
    };

    /// How many times [`counts_a_run`] was called. Registering must never call
    /// it: the callable runs at the drain, which no test here reaches.
    static RUNS: AtomicUsize = AtomicUsize::new(0);

    /// The registered callable, as the callee side of `call_callable`'s contract:
    /// it counts, sweeps the receiver it was handed and answers nothing.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes one live value this callee owes a release, \
                  and the address of a live `Value` for the result"
    )]
    unsafe extern "C" fn counts_a_run(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        RUNS.fetch_add(1, Ordering::SeqCst);
        unsafe {
            drop(OwnedValue::from_raw(*args));
            *out = Value::null();
        }
        nvs_runtime::OK
    }

    /// A callable declaring `arity` parameters of any type and calling `invoke`,
    /// owned by the caller — `crates/nvs-stdlib/tests/allocation_policy.rs`'s
    /// `callable_of`, whose doc comment says why this is a whole callable. The
    /// table is made once per `invoke` and test thread, and [`CALLABLE_TABLES`]
    /// frees it when the thread ends: a descriptor's address is its identity and
    /// it must outlive every instance made from it, and every test releases its
    /// callables before it returns.
    fn callable_of(arity: u32, invoke: NvsFn) -> Value {
        let (table, id) = CALLABLE_TABLES.with(|tables| {
            let mut tables = tables.borrow_mut();
            let (table, id) = tables
                .entry(invoke as usize)
                .or_insert_with(|| callable_table(invoke));
            (std::ptr::from_ref::<ClassTable>(table), *id)
        });
        #[expect(
            unsafe_code,
            reason = "the table is boxed in `CALLABLE_TABLES`, which frees it only \
                      when this thread ends, and every value made from it is \
                      released before the test returns"
        )]
        let table: &'static ClassTable = unsafe { &*table };
        #[expect(
            unsafe_code,
            reason = "the table above outlives every instance made from it — \
                      `NvsObj::new`'s whole obligation"
        )]
        let object = unsafe { NvsObj::new(table.desc(id)) };
        let mut tags: u64 = 0;
        for parameter in 0..arity {
            tags |= u64::from(CALLABLE_PARAM_TAG_ANY) << (parameter * 4);
        }
        object.set_field(CALLABLE_ARITY_SLOT, Value::int(i64::from(arity)));
        object.set_field(
            CALLABLE_PARAM_TAGS_SLOT,
            Value::int(i64::from_ne_bytes(tags.to_ne_bytes())),
        );
        Value::object(object)
    }

    thread_local! {
        /// The class table [`callable_of`] makes for each `invoke`, keyed by its
        /// address, freed when the test thread ends.
        static CALLABLE_TABLES: std::cell::RefCell<
            std::collections::HashMap<usize, (Box<ClassTable>, nvs_runtime::ClassId)>,
        > = std::cell::RefCell::new(std::collections::HashMap::new());

        /// The table of `all`'s `{shape}` argument, freed when the test thread
        /// ends.
        static SHAPE_TABLE: (Box<ClassTable>, nvs_runtime::ClassId) = {
            let mut table = ClassTable::new();
            let id = table.define("{shape}", &["size", "total"], &[]);
            (Box::new(table), id)
        };
    }

    /// The one-class table of a `callable` whose `invoke` is `invoke`.
    fn callable_table(invoke: NvsFn) -> (Box<ClassTable>, nvs_runtime::ClassId) {
        let mut table = ClassTable::new();
        let id = table.define("{callable}", &["arity", "params"], &[]);
        #[expect(
            unsafe_code,
            reason = "each `invoke` is a function of this test, which owns its arguments, and \
                      reads as many as the `arity` slot of its callable names; a callable is \
                      called by that slot, and nothing reads the row's own `arity`"
        )]
        unsafe {
            table.set_methods(
                id,
                vec![MethodRow {
                    name: CALLABLE_INVOKE.into(),
                    code: invoke as *const u8,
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
        (Box::new(table), id)
    }

    /// A registration on the request's own context keeps one reference of its
    /// own, holds one of the core's tree slots, and runs nothing; the context
    /// going down unrun releases both. The same call on a child context is
    /// refused with the sentence that says what to do instead, and keeps
    /// nothing — the queue it would have written is nobody's to drain.
    // covers: Core\Task::runAfterResponse
    #[test]
    fn after_response_queues_one_reference_on_the_request_and_refuses_a_child() {
        let callable = callable_of(0, counts_a_run);
        let header = callable.obj_ptr().expect("the callable is an object");
        let trees = nvs_runtime::deferred::trees_in_flight();
        let refcount = || {
            #[expect(
                unsafe_code,
                reason = "`callable` keeps the allocation live until the last line of this test"
            )]
            unsafe {
                NvsObj::refcount_of(header)
            }
        };

        let mut request = Ctx::buffered();
        for _ in 0..2 {
            let answer = nvs_runtime::call(
                super::nvs_core_task_run_after_response::HELPER,
                &mut request,
                &[callable, Value::null()],
            )
            .expect("the request's own task may defer work");
            assert_eq!(
                answer.tag(),
                Some(nvs_runtime::Tag::Null),
                "`runAfterResponse` returns nothing"
            );
        }
        assert!(request.has_deferred(), "both registrations are queued");
        assert_eq!(refcount(), 3, "each registration is one more owner");
        assert_eq!(
            nvs_runtime::deferred::trees_in_flight(),
            trees + 1,
            "two registrations hold one tree slot, not two"
        );

        {
            #[expect(
                unsafe_code,
                reason = "`request` outlives the child, which is dropped at the end of this block, \
                          and nothing reads or replaces its statics"
            )]
            let mut child = unsafe { request.child() };
            let refused = nvs_runtime::call(
                super::nvs_core_task_run_after_response::HELPER,
                &mut child,
                &[callable, Value::null()],
            );
            assert!(refused.is_err(), "a child task may not defer work");
            let message = child.take_pending().expect("the refusal has a sentence");
            assert!(
                message.contains("only the request's own task may defer work")
                    && message.contains("hand it back to the request that started you"),
                "the refusal says what to do instead, got {message:?}"
            );
            assert!(!child.has_deferred(), "the child queued nothing");
        }
        assert_eq!(refcount(), 3, "a refused registration keeps no reference");

        drop(request);
        assert_eq!(
            refcount(),
            1,
            "a context going down releases its unrun work"
        );
        assert_eq!(
            nvs_runtime::deferred::trees_in_flight(),
            trees,
            "and gives its tree slot back"
        );
        assert_eq!(RUNS.load(Ordering::SeqCst), 0, "registering runs nothing");
        #[expect(
            unsafe_code,
            reason = "the test built the callable and owns its last reference"
        )]
        unsafe {
            drop(OwnedValue::from_raw(callable));
        }
    }

    thread_local! {
        /// How many groups [`Serial`] was handed on this thread. A host is
        /// installed per thread, and the test binary runs `all`'s test and
        /// `map`'s at the same time, so one shared count would mix the two.
        static GROUPS: Cell<usize> = const { Cell::new(0) };
    }

    /// A host that runs every job of a group on the caller's own context, one
    /// after the other and in the order given. That order is the only thing
    /// `all` and `map` read their answers back in, so it is all a scheduler
    /// has to be here.
    #[derive(Debug)]
    struct Serial;

    static SERIAL: Serial = Serial;

    impl Host for Serial {
        fn run_group(&self, ctx: &mut Ctx, jobs: Vec<Job>, bounds: Bounds) -> Outcome {
            GROUPS.with(|groups| groups.set(groups.get() + 1));
            assert_eq!(bounds, Bounds::default(), "no option was named");
            Outcome::Completed(jobs.into_iter().map(|job| job(ctx)).collect())
        }

        fn sleep(&self, _duration: Duration) -> Woken {
            Woken::Elapsed
        }

        fn waker(&self) -> Option<Waker> {
            None
        }

        fn park(&self, _deadline: Option<Instant>) -> Woken {
            Woken::Elapsed
        }

        fn yield_slice(&self) -> Woken {
            Woken::Elapsed
        }

        fn start_isolate(
            &self,
            _ctx: &mut Ctx,
            _entry: Entry,
            _args: Value,
            _output: Output,
            _placement: Placement,
            _narrowing: Narrowing,
        ) -> Result<Box<dyn Running>, StartError> {
            unreachable!("a task group starts no isolate")
        }
    }

    /// The first field's callable: sweeps its receiver and answers `7`.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes one live value this callee owes a release, \
                  and the address of a live `Value` for the result"
    )]
    unsafe extern "C" fn answers_seven(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        unsafe {
            drop(OwnedValue::from_raw(*args));
            *out = Value::int(7);
        }
        nvs_runtime::OK
    }

    /// The second field's callable: sweeps its receiver and answers `11`.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes one live value this callee owes a release, \
                  and the address of a live `Value` for the result"
    )]
    unsafe extern "C" fn answers_eleven(
        _ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        unsafe {
            drop(OwnedValue::from_raw(*args));
            *out = Value::int(11);
        }
        nvs_runtime::OK
    }

    /// `all` answers an object of the argument's own class, each slot holding
    /// what that slot's callable returned, and borrows the callables rather than
    /// keeping them. A `limit` of `0` is refused before any host is asked, and
    /// a thread with no host is a fatal that names the member.
    // covers: Core\Task::all
    #[test]
    fn all_answers_the_arguments_shape_in_slot_order_and_refuses_a_limit_of_zero() {
        let desc = SHAPE_TABLE.with(|(table, id)| table.desc(*id));
        #[expect(
            unsafe_code,
            reason = "`SHAPE_TABLE` frees the descriptor only when this thread \
                      ends, and the shape is released before the test returns"
        )]
        let shape = unsafe { NvsObj::new(desc) };
        let seven = callable_of(0, answers_seven);
        let eleven = callable_of(0, answers_eleven);
        shape.set_field(0, seven);
        shape.set_field(1, eleven);
        let shape = Value::object(shape);
        let refcounts = || {
            #[expect(
                unsafe_code,
                reason = "`shape` holds both callables until the last line of this test"
            )]
            unsafe {
                [
                    NvsObj::refcount_of(seven.obj_ptr().expect("a callable is an object")),
                    NvsObj::refcount_of(eleven.obj_ptr().expect("a callable is an object")),
                ]
            }
        };

        let mut ctx = Ctx::buffered();
        let no_host = nvs_runtime::call(
            super::nvs_core_task_all::HELPER,
            &mut ctx,
            &[shape, Value::null(), Value::null()],
        );
        assert!(no_host.is_err(), "a thread with no host runs no group");
        let message = ctx.take_pending().expect("the fatal has a sentence");
        assert!(
            message.contains("Core\\Task::all needs a scheduler"),
            "the fatal names the member, got {message:?}"
        );

        let _installed = nvs_runtime::host::install(&SERIAL);
        let mut ctx = Ctx::buffered();
        let zero = nvs_runtime::call(
            super::nvs_core_task_all::HELPER,
            &mut ctx,
            &[shape, Value::uint(0), Value::null()],
        );
        assert!(zero.is_err(), "a limit of zero is refused");
        let message = ctx.take_pending().expect("the refusal has a sentence");
        assert!(
            message.contains("`limit` is how many children may run at once"),
            "the refusal says what `limit` means, got {message:?}"
        );
        assert_eq!(GROUPS.with(Cell::get), 0, "no group was started");

        let answer = nvs_runtime::call(
            super::nvs_core_task_all::HELPER,
            &mut ctx,
            &[shape, Value::null(), Value::null()],
        )
        .expect("a group whose children all return completes");
        assert_eq!(GROUPS.with(Cell::get), 1, "one call is one group");
        {
            let result = super::receiver(&[answer], "test").expect("the answer is an object");
            let argument = super::receiver(&[shape], "test").expect("the shape is an object");
            assert!(
                std::ptr::eq(result.class(), argument.class()),
                "the answer is the argument's own shape class"
            );
            assert_eq!(
                result.field(0).as_int(),
                Some(7),
                "`size` is its callable's answer"
            );
            assert_eq!(
                result.field(1).as_int(),
                Some(11),
                "`total` is its callable's answer"
            );
        }
        assert_eq!(refcounts(), [1, 1], "the call kept no callable");

        #[expect(
            unsafe_code,
            reason = "the test owns the answer and the shape, and the shape owns both callables"
        )]
        unsafe {
            drop(OwnedValue::from_raw(answer));
            drop(OwnedValue::from_raw(shape));
        }
    }

    /// A one-parameter callback: sweeps its receiver and its entry, and
    /// answers ten times the entry.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and one argument, each \
                  retained for this callee to release, and the address of a \
                  live `Value` for the result"
    )]
    unsafe extern "C" fn times_ten(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        let entry = unsafe { *args.add(1) }
            .as_int()
            .expect("this test's entries are ints");
        for index in 0..2 {
            drop(unsafe { OwnedValue::from_raw(*args.add(index)) });
        }
        unsafe {
            *out = Value::int(entry * 10);
        }
        nvs_runtime::OK
    }

    /// A two-parameter callback: sweeps its receiver and both arguments, and
    /// answers the key it was shown, a `=` and the entry, as one text.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and two arguments, each \
                  retained for this callee to release, and the address of a \
                  live `Value` for the result"
    )]
    unsafe extern "C" fn names_the_key(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        let entry = unsafe { *args.add(1) }
            .as_int()
            .expect("this test's entries are ints");
        let mut named = unsafe { *args.add(2) }
            .as_str_bytes()
            .expect("the key arrives as a text")
            .to_vec();
        named.extend_from_slice(format!("={entry}").as_bytes());
        for index in 0..3 {
            drop(unsafe { OwnedValue::from_raw(*args.add(index)) });
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "a key that is already a string, then `=` and ASCII digits"
        )]
        let answer = Value::str(NvsStr::new(&named));
        unsafe {
            *out = answer;
        }
        nvs_runtime::OK
    }

    /// Every entry of the array `answer` as `key => value`, in the array's own
    /// order, releasing the one reference the member answered with.
    fn entries_of(answer: Value) -> Vec<String> {
        #[expect(
            unsafe_code,
            reason = "the handle takes over the one reference the member \
                      answered with, and releases it on drop"
        )]
        let array =
            unsafe { NvsArray::from_raw(answer.array_ptr().expect("map answers an array")) };
        let mut entries = Vec::new();
        let mut from = 0usize;
        while let Some(slot) = array.next_slot(from) {
            let key = array.key_at(slot).expect("a live entry has a key");
            let value = array.value_at(slot).expect("a live entry has a value");
            let value = match value.as_int() {
                Some(number) => number.to_string(),
                None => String::from_utf8_lossy(value.as_str_bytes().expect("an int or a text"))
                    .into_owned(),
            };
            entries.push(format!(
                "{} => {value}",
                String::from_utf8_lossy(key.as_bytes())
            ));
            from = slot + 1;
        }
        entries
    }

    /// `map` keeps a key and a job per element until the group ends, and each
    /// is counted against the memory limit before it is made.
    // covers: Core\Task::map
    #[test]
    #[cfg_attr(miri, ignore = "it maps 131,072 elements many times")]
    fn the_jobs_of_a_long_array_stop_at_the_memory_limit() {
        let mut subject = NvsArray::new();
        for value in 0..1_i64 << 17 {
            subject.append(Value::int(value));
        }
        let subject = OwnedValue::from(subject);
        let _installed = nvs_runtime::host::install(&SERIAL);
        let past = [callable_of(1, times_ten), callable_of(2, names_the_key)].map(|callback| {
            let past = crate::tests::limit::most_past_the_limit(
                super::nvs_core_task_map::HELPER,
                &[subject.get(), callback, Value::null(), Value::null()],
            );
            #[expect(
                unsafe_code,
                reason = "the test owns the last reference to the callable"
            )]
            drop(unsafe { OwnedValue::from_raw(callback) });
            past
        });
        assert!(
            past.iter().all(|most| *most < 512 << 10),
            "bytes past the limit, without and with the key: {past:?}"
        );
    }

    /// `map` answers each callback's result under the subject's own key and in
    /// the subject's own order, shows the key, as a text, only to a callback
    /// that declares a second parameter, and answers an empty array for an
    /// empty subject. It borrows the callback rather than keeping it, and a
    /// `limit` of `0` is refused before any host is asked.
    // covers: Core\Task::map
    #[test]
    fn map_keeps_the_subjects_keys_and_order_and_shows_the_key_only_when_asked() {
        let mut subject = NvsArray::new();
        for (key, value) in [(&b"b"[..], 2), (&b"a"[..], 1), (&b"10"[..], 5)] {
            subject.set(NvsStr::new(key), Value::int(value));
        }
        let subject = Value::array(subject);
        let empty = Value::array(NvsArray::new());
        let by_value = callable_of(1, times_ten);
        let by_key = callable_of(2, names_the_key);
        let refcounts = || {
            #[expect(
                unsafe_code,
                reason = "the test holds both callables until its last line"
            )]
            unsafe {
                [
                    NvsObj::refcount_of(by_value.obj_ptr().expect("a callable is an object")),
                    NvsObj::refcount_of(by_key.obj_ptr().expect("a callable is an object")),
                ]
            }
        };

        let _installed = nvs_runtime::host::install(&SERIAL);
        let mut ctx = Ctx::buffered();
        let zero = nvs_runtime::call(
            super::nvs_core_task_map::HELPER,
            &mut ctx,
            &[subject, by_value, Value::uint(0), Value::null()],
        );
        assert!(zero.is_err(), "a limit of zero is refused");
        let message = ctx.take_pending().expect("the refusal has a sentence");
        assert!(
            message.contains("Core\\Task::map: `limit` is how many children may run at once"),
            "the refusal names the member and says what `limit` means, got {message:?}"
        );
        assert_eq!(GROUPS.with(Cell::get), 0, "no group was started");

        let mut map = |items: Value, callback: Value| {
            entries_of(
                nvs_runtime::call(
                    super::nvs_core_task_map::HELPER,
                    &mut ctx,
                    &[items, callback, Value::null(), Value::null()],
                )
                .expect("a group whose children all return completes"),
            )
        };
        assert_eq!(map(subject, by_value), ["b => 20", "a => 10", "10 => 50"]);
        assert_eq!(map(subject, by_key), ["b => b=2", "a => a=1", "10 => 10=5"]);
        assert!(
            map(empty, by_value).is_empty(),
            "an empty subject answers `[]`"
        );
        assert_eq!(
            GROUPS.with(Cell::get),
            3,
            "one call is one group, an empty one included"
        );
        assert_eq!(refcounts(), [1, 1], "the call kept no callback");

        #[expect(
            unsafe_code,
            reason = "the test built all four values and owns their last references"
        )]
        unsafe {
            drop(OwnedValue::from_raw(subject));
            drop(OwnedValue::from_raw(empty));
            drop(OwnedValue::from_raw(by_value));
            drop(OwnedValue::from_raw(by_key));
        }
    }
}
