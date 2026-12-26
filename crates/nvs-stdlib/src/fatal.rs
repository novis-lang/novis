//! `Core\Fatal` — `rule:errors/on-limit` and `rule:errors/on-uncaught-throw`'s tiers 1 and 2: the two places a program gets to say anything at all
//! after a resource limit has stopped it, or after a throw reached the root of
//! the request with nothing left to catch it.
//!
//! **Registration and nothing else lives here.** Each member takes a callable
//! and puts it on the request's context; what a breach or a root throw then
//! does with it — the reserved slice tier 1 runs under and tier 2 has none of,
//! the zero-retry rule, the fall to tier 3 — belongs to the ladder in
//! `nvs_runtime`, because the ladder is what *has* the failure in hand.
//! `Ctx::set_limit_handler` and `Ctx::set_uncaught_handler` are the boundary,
//! and their own doc comments are the home for the ownership rule.
//!
//! **Two tiers, two slots, one shape of registration.** The members differ in
//! what fires them and in what the handler is handed — `rule:errors/on-limit`'s
//! `LimitReport` array, `rule:errors/on-uncaught-throw`'s real `Throwable`
//! object — and in nothing else, so a program
//! registering both gets two independent handlers and neither registration
//! disturbs the other.
//!
//! **Why the callable is held by the context and not by this module.** A handler
//! is request-local by `rule:errors/on-limit` — it dies with the request like every other
//! per-request slot (`rule:statements/static-is-a-member-modifier`,
//! `rule:statements/no-host-populated-variables`) — so a `static`
//! here would be the exact thing that section refuses: one request's safety net
//! still armed while another request runs on the same core.
//!
//! **The row is `callable` whatever the report is.** `rule:errors/on-limit` gives the parameter a
//! signature taking a `LimitReport`, but `rule:types/callable-is-the-only-function-type` makes `callable` the only
//! function type there is and it says nothing about what a callable takes, so
//! what the handler is *handed* is decided at the call rather than here. It is
//! an array with a `limit` key naming the limit that stopped the request, and
//! `nvs_runtime::Limit` is that decision's home — including why an array and
//! not a `Core` class. A handler declaring no parameter at all still runs.

use nvs_runtime::{Fault, OwnedValue, Tag, Value};

use crate::registry::{ClassDoc, CoreClass, CoreMethod, CoreTy, MethodDoc, ParamDoc, TextOrigin};

/// This class's fully-qualified name, in one place so the registry row and
/// every consumer that matches on it cannot drift apart.
pub(crate) const NAME: &str = "Core\\Fatal";

/// `Core\Fatal`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Runs your code after a request is stopped because it went over a limit, such as \
            its memory or time limit. Use it to log what happened.",
};

/// The registry row. See [`crate::registry::CLASSES`].
///
/// `rule:errors/on-limit`: that rule is where this
/// member is specified, because what it registers is a rung of the
/// escalation ladder rather than a library facility. [`crate::fatal`] owns why the
/// callable is held by the request's context and not by the module.
// rank: 840
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "onLimit",
            names: &["handler"],
            params: &[CoreTy::CallableSig(
                &[CoreTy::Array(&CoreTy::Str)],
                &CoreTy::Mixed,
            )],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_fatal_on_limit",
            doc: Some(&ON_LIMIT_DOC),
        },
        CoreMethod {
            name: "onUncaughtThrow",
            names: &["handler"],
            params: &[CoreTy::CallableSig(
                &[CoreTy::Instance("Throwable")],
                &CoreTy::Mixed,
            )],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_fatal_on_uncaught_throw",
            doc: Some(&ON_UNCAUGHT_THROW_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Fatal::onLimit`'s reference card — `rule:core-api/reference-card`.
const ON_LIMIT_DOC: MethodDoc = MethodDoc {
    short: "Registers a function that runs when a resource limit stops this request. The limits \
            are memory, CPU time, output, wall time, script depth and call-stack depth. The \
            function runs once, with a small amount of memory and time kept aside for it. It is \
            the only code that sees a `FATAL` error, because a `catch` never gets one.",
    params: &[ParamDoc {
        name: "handler",
        desc: "The function to run. It gets one array. Its `limit` key is the name of the limit \
               that stopped the request, as the setting writes it, such as `memory` or \
               `cpu_time`. The function returns nothing, and it may have no parameter. If it \
               throws, or goes over the memory and time kept aside for it, it stops at once.",
        shape: &[],
    }],
    ret: "Nothing. The function belongs to this request only, and a second call replaces the \
          first. It is deleted when the request ends, and no other request can see it.",
    errors: &[],
};

/// `Core\Fatal::onUncaughtThrow`'s reference card — `rule:core-api/reference-card`.
const ON_UNCAUGHT_THROW_DOC: MethodDoc = MethodDoc {
    short: "Registers a function that runs when an exception is not caught anywhere in this \
            request. The function runs once, with the memory and time the request has left. It \
            gets the exception itself.",
    params: &[ParamDoc {
        name: "handler",
        desc: "The function to run. It gets the uncaught `Throwable`: the object the program \
               threw, with its class, message and backtrace. The function returns nothing, and \
               it may have no parameter. If it throws, or uses up what the request has left, it \
               stops at once. The error that is reported is still the original uncaught one.",
        shape: &[],
    }],
    ret: "Nothing. The function belongs to this request only, and a second call replaces the \
          first. It is deleted when the request ends, and no other request can see it. Novis \
          still writes its own record of the error. The exit status does not change.",
    errors: &[],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::address_of`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_fatal_on_limit" => nvs_core_fatal_on_limit::ENTRY,
        "nvs_core_fatal_on_uncaught_throw" => nvs_core_fatal_on_uncaught_throw::ENTRY,
        _ => return None,
    }))
}

nvs_runtime::nvs_helper! {
    /// `Core\Fatal::onLimit(callable $handler): void` — `rule:errors/on-limit`.
    ///
    /// The retain is the whole body's reason for existing: a helper's arguments
    /// are borrowed from the caller's frame, and this one outlives the call by
    /// the whole of the request.
    fn nvs_core_fatal_on_limit(ctx, args: [1]) {
        // The row's one parameter is `CoreTy::Callable`, so `E0401` refuses a
        // `null` at the call and the guard below is unreachable from source:
        // what it catches is a lowering bug, and it is here rather than absent
        // because the slot it would otherwise write is the one the ladder reads
        // to decide whether a handler exists at all.
        if args[0].tag() == Some(Tag::Null) {
            return Err(Fault::fatal(
                "Core\\Fatal::onLimit expected a callable for its handler, got null".to_string(),
            ));
        }
        #[expect(
            unsafe_code,
            reason = "the argument is borrowed from the caller's frame and the \
                      context keeps it past this call, so it needs a reference \
                      of its own — which `Ctx::set_limit_handler` then owns"
        )]
        // SAFETY: the value is owned by the caller's argument slot, which
        // outlives this call. The context releases the reference taken here
        // when a limit runs the handler, when a second registration replaces
        // it, or when the request ends.
        let handler = unsafe { OwnedValue::retained(args[0]) }.into_raw();
        ctx.set_limit_handler(handler);
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Fatal::onUncaughtThrow(callable $handler): void` — `rule:errors/on-uncaught-throw`.
    ///
    /// Its sibling above, over the second slot: the retain is again the whole
    /// body's reason for existing, because a helper's arguments are borrowed
    /// from the caller's frame and this one outlives the call by the whole of
    /// the request. What the two members do *not* share is on the ladder's side
    /// of the boundary — `Ctx::run_uncaught_handler` owns the real `Throwable`,
    /// the absent reserve and the tiers below that still run.
    fn nvs_core_fatal_on_uncaught_throw(ctx, args: [1]) {
        // `nvs_core_fatal_on_limit`'s guard, for its reason: the row's one
        // parameter is `CoreTy::Callable`, so this is unreachable from source
        // and what it catches is a lowering bug writing the slot the ladder
        // reads to decide whether a handler exists at all.
        if args[0].tag() == Some(Tag::Null) {
            return Err(Fault::fatal(
                "Core\\Fatal::onUncaughtThrow expected a callable for its handler, got null"
                    .to_string(),
            ));
        }
        #[expect(
            unsafe_code,
            reason = "the argument is borrowed from the caller's frame and the \
                      context keeps it past this call, so it needs a reference \
                      of its own — which `Ctx::set_uncaught_handler` then owns"
        )]
        // SAFETY: the value is owned by the caller's argument slot, which
        // outlives this call. The context releases the reference taken here
        // when an uncaught throw runs the handler, when a second registration
        // replaces it, or when the request ends.
        let handler = unsafe { OwnedValue::retained(args[0]) }.into_raw();
        ctx.set_uncaught_handler(handler);
        Ok(Value::null())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use nvs_runtime::{
        CALLABLE_ARITY_SLOT, CALLABLE_INVOKE, CALLABLE_PARAM_TAG_ANY, CALLABLE_PARAM_TAGS_SLOT,
        ClassTable, Ctx, ErrorClass, Limit, MethodRow, NvsFn, NvsObj, OK, Tag, Value, call,
    };

    use super::{nvs_core_fatal_on_limit, nvs_core_fatal_on_uncaught_throw};

    thread_local! {
        /// The payload bits of whatever [`records`] was handed, which is how a
        /// plain `extern "C"` callback reports back to the test that installed
        /// it: a callback with no captured state has nowhere else to put it.
        static SEEN: Cell<u64> = const { Cell::new(0) };
        /// The payload bits of the callable [`counts`] ran as, [`SEEN`]'s
        /// reason: which of two registered handlers the ladder called.
        static RAN: Cell<u64> = const { Cell::new(0) };
        /// How many times [`counts`] ran, and whether its one argument was an
        /// array — `rule:errors/on-limit`'s `LimitReport` shape.
        static CALLS: Cell<u32> = const { Cell::new(0) };
        static HANDED_ARRAY: Cell<bool> = const { Cell::new(false) };
    }

    /// `rule:errors/on-limit`'s registration, driven through the member itself
    /// and fired through the ladder: the context takes a reference of its own,
    /// a second registration replaces the first and gives that reference back,
    /// nothing runs until a limit is reached, and the ladder then runs the
    /// *last* handler once — the slot is empty on the way in, which is its
    /// zero-retry rule.
    ///
    /// The refcount is the half no `.nvst` case can see: a replacement that
    /// forgot the release still behaves correctly from source, and leaks one
    /// callable per registration for the rest of the request.
    // covers: Core\Fatal::onLimit
    #[test]
    fn on_limit_keeps_the_last_handler_and_runs_it_once() {
        let mut ctx = Ctx::buffered();
        let first = callable_of(1, counts);
        let second = callable_of(1, counts);
        let first_ptr = first.obj_ptr().expect("a callable is an object");
        #[expect(
            unsafe_code,
            reason = "this frame owns a reference to the callable for the whole test"
        )]
        let count_of = |ptr| unsafe { NvsObj::refcount_of(ptr) };
        let before = count_of(first_ptr);

        call(nvs_core_fatal_on_limit::HELPER, &mut ctx, &[first])
            .expect("registering answers `void` and cannot fail");
        assert_eq!(
            count_of(first_ptr),
            before + 1,
            "the context keeps a reference of its own past the call"
        );
        call(nvs_core_fatal_on_limit::HELPER, &mut ctx, &[second])
            .expect("registering answers `void` and cannot fail");
        assert_eq!(
            count_of(first_ptr),
            before,
            "a second registration gives the first one's reference back"
        );
        assert_eq!(ctx.limit_handler().bits(), second.bits());

        RAN.with(|ran| ran.set(0));
        CALLS.with(|calls| calls.set(0));
        HANDED_ARRAY.with(|handed| handed.set(false));
        ctx.run_limit_handler(Limit::Memory);
        assert_eq!(CALLS.with(Cell::get), 1, "the ladder runs the handler once");
        assert_eq!(
            RAN.with(Cell::get),
            second.bits(),
            "the handler that runs is the last one registered"
        );
        assert!(
            HANDED_ARRAY.with(Cell::get),
            "the handler is handed the report as an array"
        );
        assert!(
            !ctx.has_limit_handler(),
            "a limit handler gets zero retries: the registration leaves the slot on the way in"
        );
        ctx.run_limit_handler(Limit::Memory);
        assert_eq!(CALLS.with(Cell::get), 1, "a second breach runs nothing");
        release(first);
        release(second);
    }

    /// The callback [`on_limit_keeps_the_last_handler_and_runs_it_once`]
    /// registers: note which callable ran and what it was handed, sweep the
    /// references `call_callable` retained for this callee, and answer `null`.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes exactly two live values, each retained \
                  for this callee to release, and `abi::call` passes the \
                  address of a live `Value` for the result"
    )]
    unsafe extern "C" fn counts(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        // Slot 0 is the callable itself and slot 1 the report.
        let (itself, report) = unsafe { (*args, *args.add(1)) };
        RAN.with(|ran| ran.set(itself.bits()));
        CALLS.with(|calls| calls.set(calls.get() + 1));
        HANDED_ARRAY.with(|handed| handed.set(report.tag() == Some(Tag::Array)));
        for index in 0..2 {
            release(unsafe { *args.add(index) });
        }
        unsafe {
            *out = Value::null();
        }
        OK
    }

    /// `rule:errors/on-uncaught-throw`'s headline claim, asked as an **identity** rather than as a
    /// resemblance: the tier-2 handler is handed "the **real `Throwable`
    /// object**, not copied data", so the value that arrives is the very
    /// allocation the request threw and not a report rebuilt from it.
    ///
    /// Comparing the payload bits is what makes that a check on the *ladder*
    /// rather than on a serialiser: a `Ctx::run_uncaught_handler` that built an
    /// array like `rule:errors/on-limit`'s `LimitReport`, or that copied the
    /// exception across the way an `rule:security/isolate-shares-nothing`
    /// boundary has to, would still carry the right class and message and
    /// would differ here in the one respect `rule:errors/on-uncaught-throw` names.
    ///
    /// Both halves are driven for real — the registration through
    /// [`super::nvs_core_fatal_on_uncaught_throw`] itself, the firing through
    /// the ladder — so this also pins the boundary between them: the member
    /// takes a reference of its own, and the ladder takes the registration out
    /// of the slot on the way in, which is the whole of
    /// `rule:errors/on-uncaught-throw`'s zero-retry rule.
    // covers: Core\Fatal::onUncaughtThrow
    #[test]
    fn on_uncaught_throw_receives_the_real_throwable() {
        // `RuntimeError`'s root shape, installed the one way a context takes one —
        // an installed class is what promotes a bare failure to an object at
        // all, exactly as `crate::log`'s own agreement test needs.
        const SLOTS: [&str; 4] = ["message", "previous", "backtrace", "location"];
        let mut classes = ClassTable::new();
        let root = classes.define("RuntimeError", &SLOTS, &[]);
        let mut ctx = Ctx::buffered();
        ctx.set_runtime_error_class(ErrorClass::new(std::sync::Arc::new(classes), root));
        ctx.set_pending("the store said no");
        ctx.push_frame("Main::main");
        let thrown = ctx.take_thrown();
        assert!(
            !thrown.is_none(),
            "an installed class is what promotes a bare failure to an object"
        );

        let handler = callable_of(1, records);
        call(
            nvs_core_fatal_on_uncaught_throw::HELPER,
            &mut ctx,
            &[handler],
        )
        .expect("registering answers `void` and cannot fail");
        assert!(
            ctx.has_uncaught_handler(),
            "the member's whole job is to fill the slot the ladder reads"
        );

        SEEN.with(|seen| seen.set(0));
        ctx.run_uncaught_handler(&thrown);

        assert_eq!(
            SEEN.with(Cell::get),
            thrown.as_value().bits(),
            "`rule:errors/on-uncaught-throw`: the handler is handed the object the program threw, \
             not a copy of what it said"
        );
        assert_eq!(
            thrown.as_value().tag(),
            Some(Tag::Object),
            "and it arrives as the exception object rather than as a report"
        );
        assert!(
            !ctx.has_uncaught_handler(),
            "an uncaught-throw handler gets zero retries: the registration leaves the slot on the way in"
        );
        // The handler borrowed the exception rather than consuming it: this
        // frame still owns the only reference, and the object is still readable
        // after the call that was handed it.
        assert_eq!(thrown.message(), "the store said no");
        assert_eq!(thrown.class_name(), "RuntimeError");
        release(handler);
    }

    /// The callback the test registers: record what arrived, sweep the
    /// references `call_callable` retained for this callee, and answer `null` —
    /// which is what a `void` callable answers.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes exactly two live values, each retained \
                  for this callee to release, and `abi::call` passes the \
                  address of a live `Value` for the result — neither is \
                  expressible in the signature compiled code calls through"
    )]
    unsafe extern "C" fn records(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        // Slot 0 is the callable itself and slot 1 its one parameter, which is
        // the exception — `nvs_runtime::call_callable` builds the frame that
        // way for a compiled callee and for this one alike.
        let thrown = unsafe { *args.add(1) };
        SEEN.with(|seen| seen.set(thrown.bits()));
        for index in 0..2 {
            release(unsafe { *args.add(index) });
        }
        unsafe {
            *out = Value::null();
        }
        OK
    }

    /// A callable value whose `invoke` is a plain Rust function —
    /// `crates/nvs-stdlib/tests/allocation_policy.rs`'s `callable_of`, and its
    /// doc comment is the home for why this is a whole callable: `call_callable`
    /// reads the arity slot, the tags slot and the invoke address, and nothing
    /// else in a compiled anonymous function's representation is anything but captured
    /// state a native callback does not have.
    ///
    /// The table is made once per `invoke` and test thread, and
    /// [`CALLABLE_TABLES`] frees it when the thread ends: a descriptor's
    /// *address* is its identity and it must outlive every instance made from
    /// it, and every test releases its callables before it returns.
    fn callable_of(arity: usize, invoke: NvsFn) -> Value {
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
        object.set_field(
            CALLABLE_ARITY_SLOT,
            Value::int(i64::try_from(arity).expect("a small arity")),
        );
        let mut tags: u64 = 0;
        for parameter in 0..arity {
            tags |= u64::from(CALLABLE_PARAM_TAG_ANY) << (parameter * 4);
        }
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
    }

    /// The one-class table of a callable whose `invoke` is `invoke`.
    fn callable_table(invoke: NvsFn) -> (Box<ClassTable>, nvs_runtime::ClassId) {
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

    /// One reference, given back through the ABI's own entry point.
    #[expect(
        unsafe_code,
        reason = "every value released here is one this test or its callee \
                  owns a reference to"
    )]
    fn release(value: Value) {
        unsafe {
            nvs_runtime::nvs_value_release(u64::from(value.tag_byte()), value.bits());
        }
    }
}
