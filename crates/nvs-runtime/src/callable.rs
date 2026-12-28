//! Calling a `callable` value — an `rule:types/anonymous-function` or a
//! method reference — from native code.
//!
//! A callable is an ordinary Novis object whose class declares exactly one
//! method, [`CALLABLE_INVOKE`], and one field per captured variable —
//! `nvs_ir::lower::lower_anon_fn` owns that representation and says why it
//! reuses the object machinery rather than adding a second heap shape. So
//! everything here is already available: [`crate::nvs_class_method`] finds
//! the compiled address, and [`crate::call`] reaches it under exactly the
//! `rule:errors/propagation` signature every
//! other compiled function has.
//!
//! # Why this exists at all
//!
//! `Core\Arr::filter` and its siblings are native Rust helpers, and a helper
//! *borrows* its arguments while a compiled method *owns* its parameters —
//! the two halves of the convention `nvs_stdlib`'s own module docs state.
//! [`call_callable`] is the one place that mismatch is reconciled: it retains
//! the receiver and every argument on the way in, so the callee's exit sweep
//! releases references this function paid for rather than the caller's.
//! Getting that wrong in each `Core` member separately is exactly the kind of
//! hand-written refcount protocol Stage 6's valgrind leg exists to catch, so
//! there is one implementation and no second one.
//!
//! # Why the parameter types are checked here, of all places
//!
//! `rule:types/anonymous-function`
//! gives `callable` no parameter list, so **no checker can compare a call site
//! against the body it will reach**, and the compiled `invoke` reads argument
//! slot *i* at its own declared representation. Hand it a mismatch and the
//! callee reinterprets the payload — an `int` read as an `NvsStr` pointer is
//! an arbitrary dereference, not a fault, and
//! `Core\Arr::map($ints, fn (string $s): string => $s)` over an `array<int>`
//! is all it takes to write one.
//!
//! So the callable object carries its parameter tags
//! ([`CALLABLE_PARAM_TAGS_SLOT`]) the way it already carries its arity
//! ([`CALLABLE_ARITY_SLOT`]), written where the anonymous function is built by
//! `nvs_ir::lower::lower_anon_fn_expr` from the declared types, and
//! [`check_param_tags`] compares one against each argument on the way in —
//! throwing the [`crate::ThrownClass::Logic`] `LogicError` [`nvs_call_callable`]
//! answers a bad arity with. It sits in [`call_callable`] because that is the
//! one path *both* callers take, a `Core` member's callback and `rule:types/anonymous-function`'s
//! `$fn(...)` alike; putting it in either caller would leave the other one
//! holding the hole. What it costs, and the one argument it converts rather
//! than compares — `rule:types/conversion`'s `int`-into-`float` widening, which no checker
//! was there to insert — are that function's own doc comment.
//!
//! One caller does have a checker in front of it. Where a call site's callee
//! carries `rule:types/callable-signature`'s written signature, every argument
//! was proven against a declared parameter type where it was written, and the
//! widening the paragraph above names was inserted there rather than here — so
//! that site reaches [`nvs_call_callable_proven`] and pays nothing per argument.
//! [`TagCheck`] is which of the two a call is, and it is the only difference
//! between them: the metadata stays on every callable object, because the
//! place that builds a callable does not know which kind of site will call it.

use crate::abi::{Fault, NvsFn, OK};
use crate::ctx::Ctx;
use crate::object::{ClassDesc, NvsObj, ObjHeader, TypeArguments};
use crate::value::{Tag, Value};

/// The one method a callable's captured-environment class answers. Must agree
/// with `nvs_ir::lower`'s own constant; `nvs-codegen`'s
/// `a_callable_is_reachable_through_the_method_table` holds the two together.
pub const CALLABLE_INVOKE: &str = "invoke";

/// The field slot holding how many parameters a callable declares, not
/// counting the receiver — always the first, since a descriptor carries no
/// field names for a native caller to search.
///
/// `nvs_ir::lower`'s `FN_ARITY` is the definition side and owns the reason
/// the arity is stored per object at all; `nvs-codegen`'s
/// `a_callable_object_carries_its_own_arity_in_slot_zero` holds the two
/// together.
pub const CALLABLE_ARITY_SLOT: usize = 0;

/// The field slot holding which tag each of a callable's parameters requires —
/// always the second, and read by index for the same reason
/// [`CALLABLE_ARITY_SLOT`] is.
///
/// The payload is an `int` carrying one nibble per parameter, parameter 0 in
/// the least significant four bits, and each nibble is the [`Tag`]
/// discriminant an argument in that position must carry — so reading one costs
/// a shift and a mask and needs no table here. `nvs_ir::lower`'s
/// `FN_PARAM_TAGS` is the definition side and owns why the object carries this
/// at all; `nvs-codegen`'s `param_tag_nibbles_are_the_runtime_tag_bytes` holds
/// its map against the tag bytes compiled code actually writes.
pub const CALLABLE_PARAM_TAGS_SLOT: usize = 1;

/// The field a **method reference**'s object records its target's
/// parameter names under, comma-separated in declaration order.
///
/// Read by name rather than by index, and that is the whole safety argument:
/// `nvs_ir::lower`'s `FN_PARAM_NAMES` writes this field at a `Class::method(...)`
/// and at nothing else, so an anonymous function's object — whose third field is its
/// first *capture* — answers [`callable_param_names`] `None` rather than having
/// a captured string read as a parameter list. [`CALLABLE_PARAM_NAMES_SLOT`] is
/// the hint that keeps the lookup one comparison.
///
/// Must agree with that constant; `nvs-ir`'s
/// `a_method_reference_records_its_targets_parameter_names` is the writing
/// side asserted on its own — the field list and the joined names — and it
/// stands alone rather than beside a behavioural end-to-end case for the
/// reason that file's module doc gives: the one member that reads these needs
/// a connection's slot, which no corpus case is offered.
pub const CALLABLE_PARAM_NAMES: &str = "fn#names";

/// Where [`CALLABLE_PARAM_NAMES`] sits on a method reference's object —
/// third, after the arity and the tags.
///
/// A **hint** rather than an index, unlike [`CALLABLE_ARITY_SLOT`] and
/// [`CALLABLE_PARAM_TAGS_SLOT`], because this field is not on every callable
/// class: [`ClassDesc::field_slot`] takes it, checks that one slot, and falls
/// back to a search that answers `None` for a class without the field. So the
/// common case costs a comparison and the absent case cannot be mistaken for
/// a hit.
pub const CALLABLE_PARAM_NAMES_SLOT: usize = 2;

/// The private class constant a **method reference**'s class records its
/// target under, as `Class::method` — the text a route row's handler is
/// written in.
///
/// `nvs_ir::lower`'s `FN_TARGET` writes it on a forwarding reference's class
/// and on nothing else, so an anonymous function's callable answers
/// [`callable_target`] `None`. Must agree with that constant.
pub const CALLABLE_TARGET: &str = "fn#target";

/// The one [`CALLABLE_PARAM_TAGS_SLOT`] nibble that is not a [`Tag`]: the
/// parameter is `mixed`, `?T` or another union, whose representation *is* a
/// tag chosen at run time, so no argument can be wrong for it.
///
/// Fifteen is the **top** of the nibble rather than the first number past the
/// tag roster, and that is deliberate: the roster grows — `rule:classes/an-unwritten-property-read-throws`'s
/// never-written storage state ([`Tag::Unset`]) is one of its tags — so a
/// nibble chosen as "one past the last tag" is one a later tag collides with.
/// [`Tag::from_byte`] answering `None` for it is half of `nvs-codegen`'s
/// `the_any_nibble_denotes_no_tag_at_all`, which holds the two apart;
/// `nvs_ir::lower::FN_PARAM_TAG_ANY` is the other end of the same number and
/// the two are held together by that test.
pub const CALLABLE_PARAM_TAG_ANY: u8 = 15;

/// How many parameters [`CALLABLE_PARAM_TAGS_SLOT`] can describe: one nibble
/// each in a 64-bit payload. A callable declaring more cannot be called —
/// [`check_param_tags`] says why refusing is the answer.
const CALLABLE_PARAM_TAGS_CAPACITY: usize = 16;

/// Whether a call still owes [`check_param_tags`], which is the whole of what
/// `rule:types/callable-signature`'s proof buys.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TagCheck {
    /// Nothing proved what the arguments hold: the callee is reached through
    /// bare `callable` or from a `Core` member's own roster, where the callback
    /// arrived as a value and its declared parameters are the callable object's
    /// metadata alone. The check reads tags and classes, and [`TypeArguments`]
    /// says whether the checker compared what an object cannot show.
    Required(TypeArguments),
    /// The call site's callee carried a written signature, so `nvs_types`
    /// checked every argument against a declared parameter type and `nvs-ir`
    /// inserted the one conversion the tag check would otherwise have
    /// performed. Reading the tags again could only agree.
    ///
    /// A `Core\Arr` member's callback is this kind too when its slot carries
    /// [`Value::PROVEN_CALLABLE_BIT`]: the checker proved that every
    /// parameter the anonymous function declares takes what the member
    /// passes, with no conversion (`nvs_types::expr::assign::callback_is_proven`).
    /// The proof travels in the argument's own slot, so a callback the
    /// callee passes on to another member is checked there again. A debug
    /// build still runs both checks on it and stops on a mismatch.
    Proven,
}

/// Calls `callable` with as many leading `args` as it declares
/// parameters, borrowing every one of them.
///
/// The trailing arguments a shorter callable does not want are dropped rather
/// than passed, which is `Core\Arr`'s "every callback receives `($value, $key)` and may
/// declare fewer parameters" — the rule that removes PHP's `ARRAY_FILTER_USE_KEY`/
/// `ARRAY_FILTER_USE_BOTH` flags. A caller therefore passes every argument it
/// already holds and lets the trimming happen here; the one reason to ask
/// [`callable_arity`] first is an argument that would have to be *built* — see
/// that function.
///
/// The receiver and each argument actually passed are retained before the
/// call and released by the callee, so the caller keeps owning exactly what
/// it owned before — the borrowing convention every `Core` helper is written
/// against.
///
/// # Errors
///
/// [`Fault::Pending`] carrying the callee's own status when the callable
/// throws or faults, so the exception the callee recorded in `ctx` reaches
/// the request unchanged rather than being replaced by a message from here.
/// [`Fault::Thrown`] for an argument whose tag is not the one the callable
/// declares in that position, and which `rule:types/conversion`'s `int`-into-`float`
/// widening does not reconcile — [`check_param_tags`], which runs before
/// anything is retained or passed.
/// [`Fault::Fatal`] when `callable` is not a callable value at all, or declares
/// more parameters than the caller has to offer — both engine faults: the
/// checker only admits an `rule:types/callable-values` callable value where a `callable` is
/// expected, and no `Core` member offers fewer than its published signature says it does.
pub fn call_callable(ctx: &mut Ctx, callable: Value, args: &[Value]) -> Result<Value, Fault> {
    call_callable_at(ctx, callable, args, TypeArguments::Unknown)
}

/// [`call_callable`], where the caller says whether the checker compared the
/// type arguments of the objects in `args`, such as the `int` of an
/// `Iterator<int>`. A `Core` member passes [`TypeArguments::Proven`] only for a
/// parameter its registry row declares with a full signature
/// (`CoreTy::CallableSig`), because a bare `callable` does not fit there. An
/// option declared `callable` takes any function, so its types stay unknown.
///
/// # Errors
///
/// As [`call_callable`]. With [`TypeArguments::Unknown`], a parameter that
/// declares a class with type arguments refuses every object.
pub fn call_callable_at(
    ctx: &mut Ctx,
    callable: Value,
    args: &[Value],
    arguments: TypeArguments,
) -> Result<Value, Fault> {
    call_callable_with(ctx, callable, args, TagCheck::Required(arguments), None)
}

/// [`call_callable`], where the caller gives away its reference to
/// `args[given]` instead of lending it. The callee owns that argument on every
/// path, as a compiled function owns each parameter, so it takes no retain
/// here, and a change the callee makes to it is in place when nothing else
/// shares it. Where the argument never reaches the callee, because the call
/// fails before it or the callable declares fewer parameters, this function
/// releases it. Either way the caller holds no reference to it afterwards.
/// `Core\Arr::reduce` gives its carry this way
/// (`rule:types/a-replaced-value-is-changed-in-place`). Its row declares the
/// callback's full signature, so the type arguments are proven, as
/// [`call_callable_at`] says.
///
/// # Errors
///
/// As [`call_callable`].
pub fn call_callable_giving(
    ctx: &mut Ctx,
    callable: Value,
    args: &[Value],
    given: usize,
) -> Result<Value, Fault> {
    let tags = TagCheck::Required(TypeArguments::Proven);
    call_callable_with(ctx, callable, args, tags, Some(given))
}

/// How many slots, the receiver included, [`call_callable_with`] builds in its
/// own frame. Every `Core` callback passes at most three arguments, and eight
/// covers almost every `$fn(...)` too. **What it spends:** 128 bytes of stack
/// per call through a callable, and no heap.
const INLINE_SLOTS: usize = 8;

/// [`call_callable`], plus which of [`TagCheck`]'s two kinds of call site this
/// is — the one function both spellings run through, so a caller that skips the
/// per-argument check still gets the arity trim, the retains and the error edge
/// unchanged.
fn call_callable_with(
    ctx: &mut Ctx,
    callable: Value,
    args: &[Value],
    tags: TagCheck,
    given: Option<usize>,
) -> Result<Value, Fault> {
    let mut handed = false;
    let result = call_prepared(ctx, callable, args, tags, given, &mut handed);
    if !handed && let Some(&value) = given.and_then(|g| args.get(g)) {
        #[expect(
            unsafe_code,
            reason = "the caller gave this reference away, and it never \
                      reached the callee"
        )]
        unsafe {
            value.release();
        }
    }
    result
}

/// The body of [`call_callable_with`]. `handed` is set once the argument at
/// `given` is passed to the callee, which then owns it.
fn call_prepared(
    ctx: &mut Ctx,
    callable: Value,
    args: &[Value],
    tags: TagCheck,
    given: Option<usize>,
    handed: &mut bool,
) -> Result<Value, Fault> {
    // The class is read here and not after the call, because the body may free the
    // callable: `($this->f)()` borrows it from a property the body can replace.
    let class = callable_class(callable)?.1;
    let row = invoke_row(callable)?;
    let arity = callable_arity(callable)?;
    let args = args.get(..arity).ok_or_else(|| {
        Fault::fatal(format!(
            "internal error: a `callable` declaring {arity} parameters was called with only \
             {} available",
            args.len()
        ))
    })?;
    #[expect(
        unsafe_code,
        reason = "the address came out of a live descriptor's method table, and \
                  `ClassTable::set_methods` takes only functions of this \
                  signature: compiled ones, and `invoke_native`"
    )]
    let target: NvsFn = unsafe { std::mem::transmute::<*const u8, NvsFn>(row.code) };

    // The slots are the receiver and the trimmed arguments. Up to
    // `INLINE_SLOTS` of them sit in this frame, so a callback costs no
    // allocation, and only a longer list takes a heap vector.
    let mut inline = [Value::null(); INLINE_SLOTS];
    let mut spilled;
    let slots: &mut [Value] = if let Some(room) = inline.get_mut(..=args.len()) {
        room[0] = callable;
        room[1..].copy_from_slice(args);
        room
    } else {
        spilled = Vec::with_capacity(args.len() + 1);
        spilled.push(callable);
        spilled.extend_from_slice(args);
        &mut spilled
    };
    // Over this frame's own copy rather than the caller's slice, because the
    // check both refuses and *converts*: a widened `int` must reach the callee
    // as a `float` while the caller keeps owning the `int` it passed. Neither
    // tag is refcounted, so the retain below is unaffected by the substitution.
    // A proven site had both done for it where the call was written, and the
    // slots are already what the callee reads. After the tags, the `invoke`
    // row's checks test the rest of each declared type: the class, an array's
    // elements and an enum's case values.
    //
    // A callable a `Core\Arr` member was handed with
    // `Value::PROVEN_CALLABLE_BIT` set was proven by the checker against the
    // member's callback signature, so the check could only agree. A debug
    // build checks it anyway and stops on a mismatch, so a wrong proof shows
    // in the tests and the fuzzer before a release build trusts it.
    let tags = if callable.is_proven_callable() {
        TagCheck::Proven
    } else {
        tags
    };
    if let TagCheck::Required(arguments) = tags {
        check_param_tags(
            &"a `callable`",
            callable_param_tags(callable)?,
            &mut slots[1..],
        )?;
        crate::dispatch::check_param_types(&"a `callable`", row, &slots[1..], arguments)?;
    } else if cfg!(debug_assertions) && callable.is_proven_callable() {
        assert_proven(callable, row, &slots[1..]);
    }
    #[expect(
        unsafe_code,
        reason = "every value here is one the caller already owns a reference \
                  to, so each payload is live for the length of this call"
    )]
    unsafe {
        for (at, slot) in slots.iter().enumerate() {
            // Slot 0 is the receiver, so argument `g` is slot `g + 1`.
            if given.is_some_and(|g| g + 1 == at) {
                *handed = true;
                continue;
            }
            slot.retain();
        }
    }

    // `rule:testing/debug-probes`'s probe pair, here rather than at the
    // compiled call site, because a `Core` member calls a callback through
    // this function too. The label is the name the callable's body is
    // compiled under.
    ctx.enter_runtime_call(|| invoke_label(class));
    #[expect(
        unsafe_code,
        reason = "the slots are the receiver and exactly the arguments the callable declares"
    )]
    // SAFETY: `args` was trimmed to `callable_arity`, the callable's recorded
    // arity, so `slots` is the receiver plus every parameter the target reads.
    let result = unsafe { crate::abi::call_unchecked(target, ctx, slots) };
    ctx.exit_runtime_call(
        || invoke_label(class),
        result.as_ref().map_or_else(|status| *status, |_| OK),
    );
    result.map_err(|status| {
        debug_assert_ne!(status, OK, "call reports Err only for a non-OK status");
        Fault::Pending(status)
    })
}

/// The debug build's check of a callback the checker proved: the same two
/// checks [`TagCheck::Required`] runs, over a copy of the arguments, so the
/// call itself is what a release build makes.
///
/// # Panics
///
/// When an argument fails either check, or the tag check would convert it.
/// Either means the proof in `nvs_types::expr::assign::callback_is_proven` is
/// wrong, and a release build would pass the callee a value it reads unchecked.
#[expect(
    clippy::panic,
    reason = "a wrong proof is an engine bug that a debug build stops at, \
              which is the whole purpose of this check"
)]
fn assert_proven(callable: Value, row: &crate::MethodRow, args: &[Value]) {
    let mut copy = args.to_vec();
    let checked = callable_param_tags(callable)
        .and_then(|word| check_param_tags(&"a proven `callable`", word, &mut copy))
        .and_then(|()| {
            let proven = TypeArguments::Proven;
            crate::dispatch::check_param_types(&"a proven `callable`", row, args, proven)
        });
    let converted = copy.iter().zip(args).any(|(after, before)| {
        after.tag_byte() != before.tag_byte() || after.bits() != before.bits()
    });
    if checked.is_err() || converted {
        panic!(
            "internal error: `{}` was called as a proven callback, and an argument fails \
             the check the proof skips",
            callable_class(callable)
                .map_or_else(|_| String::new(), |(_, class)| invoke_label(class))
        );
    }
}

/// `Class::invoke` for the class of a callable, which is the name its body is
/// compiled under. It takes the class and not the callable, because the call
/// it names may have freed the callable.
fn invoke_label(class: &ClassDesc) -> String {
    format!("{}::{CALLABLE_INVOKE}", class.name())
}

/// `nvs_ir::Helper::CallCallable` — `rule:types/anonymous-function`'s `$fn(...)`, which is compiled
/// code's own way into [`call_callable`]. `args[0]` is the callable and
/// `args[1..argc]` the arguments it was called with, in written order.
///
/// **The one helper that takes a count.** Every other one's arity is a
/// literal in its [`crate::nvs_helper!`] expansion, because a conversion or a
/// comparison has the same shape at every call site; a callable call's arity is
/// the *call site's*, so it travels beside the slot and this function is
/// written out rather than generated. `nvs-codegen`'s `Signatures::helper_variadic`
/// is the other half of that ABI.
///
/// Too *many* arguments is not an error: [`call_callable`] trims to the
/// arity the callable recorded, which is `Core\Arr`'s "every callback receives
/// `($value, $key)` and may declare fewer parameters" and is also PHP's own
/// answer for extra positional arguments to a userland function. Too *few* is
/// the catchable `LogicError` below rather than the engine fault
/// [`call_callable`] answers a native caller with: a `callable` carries no
/// parameter list for the checker to count against
/// (`rule:types/anonymous-function`), so a program can reach it, and a program-reachable failure is a
/// throw (`rule:errors/propagation`).
///
/// # Safety
///
/// `ctx`, `args` and `out` must each be non-null, aligned and valid for the
/// duration of the call; `args` must point at `argc` initialized values, of
/// which there must be at least one; and `out` must be writable. Compiled Novis
/// code satisfies all of it by construction.
#[expect(
    unsafe_code,
    reason = "the helper ABI's pointer contract, discharged exactly where \
              `nvs_helper!` discharges it for every fixed-arity helper"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_call_callable(
    ctx: *mut Ctx,
    args: *const Value,
    argc: usize,
    out: *mut Value,
) -> i32 {
    #[expect(
        unsafe_code,
        reason = "the caller's contract is exactly `run_helper`'s"
    )]
    unsafe {
        crate::run_helper(ctx, args, argc, out, |ctx, args| {
            callable_call_body(ctx, args, TagCheck::Required(TypeArguments::Unknown))
        })
    }
}

/// `nvs_ir::Helper::CallCallableProven` — [`nvs_call_callable`] for a call site
/// whose callee carried `rule:types/callable-signature`'s written signature.
///
/// Identical in every respect but one: the arguments are not compared against
/// the callable's recorded parameter tags, because `nvs_types` compared them
/// against the *declared* ones where the call was written and `nvs-ir` inserted
/// the conversion [`check_param_tags`] would have performed. That is what the
/// signature is for — the check is a security guard under
/// `rule:programs/memory-priority`, and a proven site discharges it at compile time rather than per
/// argument, per call.
///
/// The arity trim, the retains, the borrowed arguments and the error edge are
/// all [`nvs_call_callable`]'s unchanged, including the catchable `LogicError`
/// for too few arguments: the checker counts a call site's list against the
/// *type's* parameters, and the callable the value actually is may declare
/// any number up to that (`rule:types/callable-arity`), so the arity read here
/// is still the callable's own.
///
/// # Safety
///
/// [`nvs_call_callable`]'s. Each argument must also have the type that the
/// callable declares for its parameter, because nothing here compares them.
#[expect(
    unsafe_code,
    reason = "the helper ABI's pointer contract, discharged exactly where \
              `nvs_helper!` discharges it for every fixed-arity helper"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_call_callable_proven(
    ctx: *mut Ctx,
    args: *const Value,
    argc: usize,
    out: *mut Value,
) -> i32 {
    #[expect(
        unsafe_code,
        reason = "the caller's contract is exactly `run_helper`'s"
    )]
    unsafe {
        crate::run_helper(ctx, args, argc, out, |ctx, args| {
            callable_call_body(ctx, args, TagCheck::Proven)
        })
    }
}

/// The body both callable-call helpers hand [`crate::run_helper`]: split the
/// callable off the front of the slot run, and call it.
fn callable_call_body(ctx: &mut Ctx, args: &[Value], tags: TagCheck) -> Result<Value, Fault> {
    let Some((callable, passed)) = args.split_first() else {
        return Err(Fault::fatal(
            "internal error: a call reached the runtime with no callable to call",
        ));
    };
    call_callable_from_nvs(ctx, *callable, passed, tags)
}

crate::nvs_helper! {
    /// `nvs_ir::Helper::CallCallableArray` — `rule:types/anonymous-function`'s `$fn(...)` where the
    /// call site wrote a `...` argument, so how many arguments there are is the
    /// spread subject's own run-time length rather than the site's own count.
    ///
    /// `args[0]` is the callable and `args[1]` **one array** holding every
    /// argument in call order: the array `nvs_ir::lower::call` already builds
    /// for a variadic parameter's tail, with each spread flattened into it by
    /// [`crate::array::nvs_array_spread`]. That is the whole reason this is a second
    /// helper rather than a wider [`nvs_call_callable`] — that one's argument
    /// count is a literal in the emitted call, which is exactly the fact a `...`
    /// does not have.
    ///
    /// Everything after the unpacking is [`nvs_call_callable`]'s, through the
    /// one [`call_callable_from_nvs`] they share: entries are passed positionally
    /// in key order, extra ones are trimmed by [`call_callable`], and too few is
    /// the same catchable `LogicError`. The entries are **borrowed** from an
    /// array the caller owns for the length of this call, and `call_callable`
    /// retains each one it actually passes.
    ///
    /// It has no [`nvs_call_callable_proven`] twin, and needs none: what a
    /// signature proves is each argument against the parameter it fills, and a
    /// `...` is precisely the shape where which argument fills which parameter
    /// is not known until this function unpacks it. So a spread keeps
    /// [`TagCheck::Required`] whatever the callee's type says.
    fn nvs_call_callable_array(ctx, args: [2]) {
        let array = args[1].array_ptr().ok_or_else(|| {
            crate::helpers::wrong_tag("nvs_call_callable_array", Tag::Array, args[1])
        })?;
        // Only the entries the callable declares a parameter for are read, so a
        // long array costs no copy of it. Where there are fewer, all of them
        // are read, and the error below has their count.
        require_callable(args[0])?;
        let arity = callable_arity(args[0])?;
        #[expect(
            unsafe_code,
            reason = "a Tag::Array argument owns a reference to a live \
                      allocation, so it is live for this read"
        )]
        // The caller's reference is the caller's: this handle reads the table
        // and must not run its own drop, exactly as `nvs_array_spread`'s
        // subject handle does.
        let entries = unsafe {
            let source = std::mem::ManuallyDrop::new(crate::array::NvsArray::from_raw(array));
            let mut entries = Vec::with_capacity(arity.min(source.count()));
            let mut from = 0;
            while entries.len() < arity {
                let Some(slot) = source.next_slot(from) else {
                    break;
                };
                from = slot + 1;
                entries.push(source.value_at(slot).expect("next_slot names a live entry"));
            }
            entries
        };
        let tags = TagCheck::Required(TypeArguments::Unknown);
        call_callable_from_nvs(ctx, args[0], &entries, tags)
    }
}

/// The field a callable that uses `$this` stores it under. `nvs_ir::lower`'s
/// capture list names it, and [`bind_callable`] finds it by this name because
/// a capture has no fixed slot.
pub const CALLABLE_THIS_FIELD: &str = "this";

crate::nvs_helper! {
    /// `nvs_ir::Helper::BindCallable` — `$fn->bindTo($obj)` and `$fn->bind($obj)`,
    /// and the first half of `$fn->call($obj, ...)`. [`bind_callable`] is the
    /// whole operation.
    fn nvs_callable_bind(_ctx, args: [2]) {
        bind_callable(args[0], args[1])
    }
}

/// `rule:types/callable-is-the-only-function-type`'s rebind: `callable` with `$this`
/// replaced by `this`, as a fresh reference the caller owns.
///
/// An anonymous function whose body does not use `$this` has no [`CALLABLE_THIS_FIELD`]
/// (`rule:statements/an-anonymous-function-captures-this-only-where-it-uses-it`), so it comes
/// back unchanged, one more reference to the same object, whatever `this` is.
///
/// One that does is copied with [`crate::object::nvs_object_clone`], and the
/// copy's `this` slot takes the new object. The compiled body reads `$this` at
/// the layout of the class it was checked against, and that class is the
/// slot's one entry in [`ClassDesc::field_classes`]. So the new object must
/// conform to it, which a subclass does because its slots extend its parent's.
/// Anything else, `null` among them, throws a `LogicError` and copies nothing:
/// reading an unrelated class at that layout would be a memory-safety hole.
///
/// **Cost:** one class test by name and one callable copy per rebind, freed like
/// any object. A `$this`-free callable pays only the field lookup.
///
/// # Errors
///
/// The `LogicError` above, and [`require_callable`]'s for a receiver that is
/// not a callable.
pub fn bind_callable(callable: Value, this: Value) -> Result<Value, Fault> {
    require_callable(callable)?;
    let ptr = callable
        .obj_ptr()
        .ok_or_else(|| Fault::fatal("internal error: a callable reached a rebind untagged"))?;
    #[expect(
        unsafe_code,
        reason = "`require_callable` just read this object's descriptor, and the \
                  caller owns a reference to the object for this whole call"
    )]
    let desc: &ClassDesc = unsafe { &*NvsObj::class_of(ptr) };
    let Some(slot) = desc.field_slot(CALLABLE_THIS_FIELD, 2) else {
        #[expect(
            unsafe_code,
            reason = "the caller's reference keeps the object live, and the \
                      retain is the reference the returned value owns"
        )]
        unsafe {
            callable.retain();
        }
        return Ok(callable);
    };
    let admitted = desc.field_classes(slot).unwrap_or(&[]);
    let refused = match this.obj_ptr() {
        Some(target) if !target.is_null() => {
            #[expect(
                unsafe_code,
                reason = "the caller owns a reference to this value, so the \
                          object is live and its descriptor is too"
            )]
            let class = unsafe { &*NvsObj::class_of(target) };
            if admitted.iter().any(|label| class.conforms_to_name(label)) {
                None
            } else {
                Some(format!("an object of class `{}`", class.name()))
            }
        }
        _ => Some(crate::object::describe_value(this)),
    };
    if let Some(given) = refused {
        let wanted = admitted.first().map_or("its own class", String::as_str);
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!(
                "this callable uses `$this`, so it can only be bound to an object of class \
                 `{wanted}` or a subclass of it. The argument is {given}"
            ),
        ));
    }
    #[expect(
        unsafe_code,
        reason = "the caller's reference keeps the callable live for the copy, \
                  and `this` is live for the retain the copy's slot takes over"
    )]
    let copy = unsafe {
        let copy = NvsObj::from_raw(crate::object::nvs_object_clone(ptr));
        this.retain();
        copy
    };
    copy.set_field(slot, this);
    Ok(Value::object(copy))
}

/// [`call_callable`] under the one check a *program* can reach, shared by the
/// two helpers compiled Novis code calls a callable through.
///
/// A native caller has no arity mistake to make — a `Core` member offers every
/// argument its published signature says it does, so [`call_callable`] answers it with an
/// engine fault. An Novis call site's list is whatever was written there, and
/// `rule:types/anonymous-function`
/// gives the checker no parameter list to count it against, so too few is
/// program-reachable and therefore a throw
/// (`rule:errors/propagation`).
///
/// The callee itself is checked first, for the same reason: a callee typed
/// `mixed` or `?callable` reaches here unproven, so a value that is not a
/// callable is program-reachable and throws ([`require_callable`]) rather than
/// reaching the engine faults below.
///
/// # Errors
///
/// The catchable `LogicError`s above, plus everything [`call_callable`] itself
/// answers with.
fn call_callable_from_nvs(
    ctx: &mut Ctx,
    callable: Value,
    passed: &[Value],
    tags: TagCheck,
) -> Result<Value, Fault> {
    require_callable(callable)?;
    let arity = callable_arity(callable)?;
    if passed.len() < arity {
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!(
                "too few arguments to a `callable`: it declares {arity} parameter(s), {} given",
                passed.len()
            ),
        ));
    }
    call_callable_with(ctx, callable, passed, tags, None)
}

/// `rule:types/callable-values`'s run-time half: a compiled `$f(...)`
/// whose callee is not a callable throws a `LogicError` naming what it is.
///
/// # Errors
///
/// The catchable `LogicError` for a value whose tag or class is not a
/// callable's, and [`Fault::Fatal`] for an object with no class descriptor.
fn require_callable(callable: Value) -> Result<(), Fault> {
    let called = match callable.obj_ptr() {
        Some(ptr) if !ptr.is_null() => {
            #[expect(
                unsafe_code,
                reason = "the caller owns a reference to this object, so the \
                          allocation and its descriptor are both live for this read"
            )]
            let desc: *const ClassDesc = unsafe { NvsObj::class_of(ptr) };
            if desc.is_null() {
                return Err(Fault::fatal(
                    "internal error: a called object has no class descriptor".to_owned(),
                ));
            }
            #[expect(
                unsafe_code,
                reason = "just checked the descriptor is non-null, and it is owned by \
                          the compiled unit's class table for that unit's whole life"
            )]
            let class = unsafe { &*desc };
            if class.is_callable() {
                return Ok(());
            }
            format!("an object of class `{}`", class.name())
        }
        _ => crate::object::describe_value(callable),
    };
    Err(Fault::thrown_as(
        crate::ThrownClass::Logic,
        format!(
            "{called} cannot be called. Only an anonymous function or a method reference is a `callable`"
        ),
    ))
}

/// How many parameters `callable` declares — [`CALLABLE_ARITY_SLOT`], read
/// straight off the object with no call made.
///
/// [`call_callable`] uses it to trim the argument list, and a caller asks it
/// directly to avoid *building* an argument that trimming would throw away:
/// `Core\Arr::map`'s `$key` costs a rendered decimal and an `NvsStr` per
/// entry on a list, which `nvs_stdlib`'s `arr` module doc states. That is the
/// only reason to inspect an arity — a caller that already holds every
/// argument still passes them all and lets the trimming happen here.
///
/// # Errors
///
/// [`Fault::Fatal`] when `callable` is not a callable value at all, the same
/// engine fault [`call_callable`] answers with.
pub fn callable_arity(callable: Value) -> Result<usize, Fault> {
    let slot = callable_slot(callable, CALLABLE_ARITY_SLOT)?;
    let arity = slot.as_int().ok_or_else(|| {
        Fault::fatal(format!(
            "internal error: a `callable`'s arity slot carried tag {} rather than an int",
            slot.tag_byte()
        ))
    })?;
    usize::try_from(arity)
        .map_err(|_| Fault::fatal("internal error: a `callable` recorded a negative arity"))
}

/// The tag of the enum the parameter at `position` of `callable` is declared
/// as, `E` or `?E`, or `None` for any other parameter or none at all.
///
/// A `Core\Arr` member reads it once per walk, so a callback that declares its
/// key as an enum gets each key as a case, and every other callback gets the
/// key as a `string` (`rule:types/arrays`). The parameter's check still runs on
/// the case it gets, so a key that is no case of the enum throws there.
///
/// # Errors
///
/// [`Fault::Fatal`] when `callable` is not a callable value, as
/// [`call_callable`] reports it.
pub fn callable_param_enum(callable: Value, position: usize) -> Result<Option<Tag>, Fault> {
    let enum_tag = |check: &crate::object::SlotCheck| match check {
        crate::object::SlotCheck::Values(tag @ (Tag::EnumInt | Tag::EnumUint), _) => Some(*tag),
        _ => None,
    };
    let check = invoke_row(callable)?
        .param_checks
        .get(position)
        .and_then(Option::as_ref);
    Ok(check.and_then(|check| match check {
        crate::object::SlotCheck::AnyOf(arms) => arms.iter().find_map(enum_tag),
        other => enum_tag(other),
    }))
}

/// The [`CALLABLE_PARAM_TAGS_SLOT`] word `callable` recorded — the nibbles
/// [`check_param_tags`] judges its arguments against, read straight off the
/// object with no call made.
///
/// Split out of that check so the check itself takes a word: an erased method
/// call reads the same encoding off [`crate::MethodRow::param_tags`] instead,
/// and only *where the word comes from* differs between the two paths.
///
/// # Errors
///
/// [`Fault::Fatal`] when `callable` is not a callable value at all, or when its
/// tag slot does not hold an `int` — both compiler or runtime bugs rather than
/// anything a program can write.
fn callable_param_tags(callable: Value) -> Result<u64, Fault> {
    let slot = callable_slot(callable, CALLABLE_PARAM_TAGS_SLOT)?;
    let word = slot.as_int().ok_or_else(|| {
        Fault::fatal(format!(
            "internal error: a `callable`'s parameter-tag slot carried tag {} rather than an int",
            slot.tag_byte()
        ))
    })?;
    // The sixteenth nibble sits in the sign bit; the slot holds the same 64
    // bits either way, and only the nibbles are ever read.
    Ok(u64::from_ne_bytes(word.to_ne_bytes()))
}

/// The parameter names `callable`'s target declares, in declaration order, or
/// `None` for a callable that records none.
///
/// `None` is the honest answer for an anonymous function and is not a failure:
/// [`CALLABLE_PARAM_NAMES`] is written at a `Class::method(...)` and nowhere
/// else, so an anonymous function's object genuinely has no such field. A caller that
/// *needs* names — `rule:security/isolate-shares-nothing`'s `arguments:` binding, which is by name — turns that `None` into
/// its own refusal naming the form the program wrote, because only the caller
/// knows which member it is refusing on behalf of.
///
/// An empty name list is `Some(&[][..])`-shaped rather than `None`: a target
/// declaring no parameters is a callable an `arguments:`-less entry may open, and
/// it is not the same fact as a callable that never recorded any.
///
/// # Errors
///
/// [`Fault::Fatal`] when `callable` is not an object, when its class has no
/// descriptor, or when the field is present and does not hold text. Each is a
/// compiler or embedder bug rather than a program's: this lowering writes a
/// `ConstStr` into that slot or writes no field at all.
pub fn callable_param_names(callable: Value) -> Result<Option<Vec<String>>, Fault> {
    let (ptr, class) = callable_class(callable)?;
    let found = class.field_slot(CALLABLE_PARAM_NAMES, CALLABLE_PARAM_NAMES_SLOT);
    let Some(slot) = found else {
        return Ok(None);
    };
    #[expect(
        unsafe_code,
        reason = "the slot index came from this object's own descriptor, and \
                  the caller owns a reference keeping the object live"
    )]
    let value = unsafe { crate::object::nvs_object_field_get(ptr, slot) };
    let text = value.as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "internal error: a `callable`'s parameter-name slot carried tag {} rather than text",
            value.tag_byte()
        ))
    })?;
    // An entry declaring no parameters writes the empty string, which splits
    // to one empty name — the filter is what makes that the empty list the
    // caller means. No declared name can be empty, so nothing else is lost.
    Ok(Some(
        text.split(',')
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect(),
    ))
}

/// The `Class::method` a method reference forwards to, read off its class's
/// [`CALLABLE_TARGET`] constant, or `None` for a callable that is not a method
/// reference.
///
/// `Core\Router::url` reads it for a reference passed as a value, and finds the
/// route whose handler it is (`rule:routing/link-target-and-params-are-checked`).
///
/// # Errors
///
/// A fatal fault when `callable` is not an object or its object has no class
/// descriptor — [`callable_param_names`]' two compiler bugs.
pub fn callable_target(callable: Value) -> Result<Option<String>, Fault> {
    let found = callable_class(callable)?.1.constant(CALLABLE_TARGET);
    Ok(found.and_then(|constant| match &constant.value {
        crate::object::ConstantValue::Str(target) => Some(target.clone()),
        _ => None,
    }))
}

/// Refuses `args` unless every one of them carries the tag the callee's
/// corresponding parameter declares — the check that stands in for the one no
/// checker can make — over the nibble `word` that callee recorded, naming it
/// `callee` in whatever it has to report.
///
/// `rule:types/anonymous-function`
/// gives `callable` no parameter list, so a call site has nothing to compare
/// against and the compiled `invoke` reads argument slot *i* at its own
/// declared representation — an `int` handed to a `string` parameter is
/// dereferenced as an `NvsStr` pointer. This is the one place that can still
/// tell, because the callable object carries what its source declared
/// (`nvs_ir::lower`'s `FN_PARAM_TAGS`), and it is on the path *both* callers
/// take: a `Core` member's callback and `rule:types/anonymous-function`'s `$fn(...)` alike.
///
/// **It is the erased *method* call's check too**, which is why it takes a
/// word rather than a callable object. A `mixed` receiver defers the same
/// question one storage kind along (`rule:types/erased-member-access`), and
/// [`crate::MethodRow::param_tags`] carries the callee's nibbles in this very
/// encoding so that `rule:types/conversion`'s one implicit conversion is written once —
/// two copies of it are two places for it to stop agreeing.
/// `rule:types/erased-member-access` owns that decision, and
/// [`crate::dispatch::call_erased_method`] is the other caller.
///
/// One shift, one mask and one byte comparison per argument, on the callback
/// path — latency spent on security, which is the direction AGENTS.md's
/// ordering names, and the only design available while `callable` stays
/// unparameterized.
///
/// # The one conversion, rather than a refusal
///
/// The comparison is exact everywhere except the single position
/// `rule:types/conversion` admits an
/// implicit conversion: an `int` or `uint` arriving at a `float` parameter is
/// *widened in place* rather than refused, through
/// [`crate::helpers::widen_to_float`] and therefore through the same row a
/// written `as float` takes. Above 2^53 that row refuses, and so does this —
/// as `ArithmeticError`, the class `rule:types/arithmetic` names for a numeric overflow
/// and the one `crate::helpers`' `numeric_does_not_fit` raises for the written
/// `as float`.
///
/// Because it converts, `args` is the caller's *copy* rather than the caller's
/// slice; [`call_callable`] owns that distinction.
///
/// # Errors
///
/// [`Fault::Thrown`] carrying [`crate::ThrownClass::Arithmetic`] for an
/// integer argument to a `float` parameter that the widening above cannot
/// represent exactly, and [`crate::ThrownClass::Logic`] for a mismatched
/// argument, and for a callable declaring more parameters than
/// [`CALLABLE_PARAM_TAGS_CAPACITY`] can record — a program can reach both and a
/// program-reachable failure is a throw
/// (`rule:errors/propagation`). Refusing the
/// call in the second case is deliberate: passing an argument whose declared
/// tag was never written down is exactly the read this function exists to
/// prevent, and no spec callback comes close to sixteen parameters.
///
/// [`Fault::Fatal`] when either side carries a byte that denotes no
/// representation at all — a compiler or runtime bug rather than something a
/// program can write. Where the word itself comes from is the caller's, and so
/// are the faults reading it can raise ([`callable_param_tags`]).
pub(crate) fn check_param_tags(
    callee: &dyn std::fmt::Display,
    word: u64,
    args: &mut [Value],
) -> Result<(), Fault> {
    for (i, arg) in args.iter_mut().enumerate() {
        if i >= CALLABLE_PARAM_TAGS_CAPACITY {
            return Err(Fault::thrown_as(
                crate::ThrownClass::Logic,
                format!(
                    "{callee} declares more than {CALLABLE_PARAM_TAGS_CAPACITY} parameters and \
                     cannot be called: nothing recorded what its parameter {} requires",
                    i + 1
                ),
            ));
        }
        // The mask leaves four bits, which is what a nibble is.
        let nibble = ((word >> (i * 4)) & 0xf) as u8;
        if nibble == CALLABLE_PARAM_TAG_ANY {
            continue;
        }
        let required = Tag::from_byte(nibble).ok_or_else(|| {
            Fault::fatal(format!(
                "internal error: {callee} recorded nibble {nibble} for parameter {}, which \
                 denotes no representation",
                i + 1
            ))
        })?;
        let given = arg.exact_tag().ok_or_else(|| {
            Fault::fatal(format!(
                "internal error: argument {} to {callee} carried tag {}, which denotes no \
                 representation",
                i + 1,
                arg.tag_byte()
            ))
        })?;
        // `fits_tag` also takes the `null` zero word at a class value's tag,
        // which the callee reads as "no class".
        if !arg.fits_tag(required) {
            // `rule:types/conversion`'s one implicit conversion, and there is no second:
            // an `int` or `uint` arriving at a `float` parameter widens under
            // that rule's 2^53 row instead of being refused. It is applied
            // here because no checker saw this call site to insert it — a
            // `callable` has no parameter list (`rule:types/anonymous-function`) — and out of
            // `crate::helpers`'s own row, so the boundary is the same one a
            // written `as float` lands on.
            // `tests/conformance/core/arr-a-callback-float-parameter-widens-an-int-and-stops-at-2-53.nvst`
            // pins both sides of it from Novis.
            if required == Tag::Float && matches!(given, Tag::Int | Tag::Uint) {
                *arg = crate::helpers::widen_to_float(*arg).ok_or_else(|| {
                    Fault::thrown_as(
                        crate::ThrownClass::Arithmetic,
                        format!(
                            "cannot convert argument {} to {callee} from `{}` to `float`",
                            i + 1,
                            given.describe()
                        ),
                    )
                })?;
                continue;
            }
            return Err(Fault::thrown_as(
                crate::ThrownClass::Logic,
                format!(
                    "argument {} to {callee} must be of type {}, {} given",
                    i + 1,
                    required.describe(),
                    given.describe()
                ),
            ));
        }
    }
    Ok(())
}

/// `callable`'s object and its class descriptor.
///
/// # Errors
///
/// [`Fault::Fatal`] when `callable` is not an object or its object has no class descriptor. Both
/// are compiler bugs: the checker admits only a callable object where a `callable` is declared.
fn callable_class<'a>(callable: Value) -> Result<(*mut ObjHeader, &'a ClassDesc), Fault> {
    let ptr = callable.obj_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "internal error: a `callable` argument carried tag {} rather than an object",
            callable.tag_byte()
        ))
    })?;
    #[expect(
        unsafe_code,
        reason = "the caller owns a reference to this object, so the \
                  allocation and its descriptor are both live for this read"
    )]
    let desc: *const ClassDesc = unsafe { NvsObj::class_of(ptr) };
    if desc.is_null() {
        return Err(Fault::fatal(
            "internal error: a `callable` argument's object has no class descriptor".to_owned(),
        ));
    }
    #[expect(
        unsafe_code,
        reason = "just checked the descriptor is non-null, and it is owned by \
                  the compiled unit's class table for that unit's whole life"
    )]
    let class = unsafe { &*desc };
    Ok((ptr, class))
}

/// What slot `index` of `callable` has, where `index` is one of the slots every
/// callable class has: [`CALLABLE_ARITY_SLOT`] or [`CALLABLE_PARAM_TAGS_SLOT`].
///
/// # Errors
///
/// [`Fault::Fatal`] when `callable` is not a callable value, or when its class
/// has no slot `index`. An ordinary object may have fewer slots, so reading one
/// without this check could read past its allocation.
fn callable_slot(callable: Value, index: usize) -> Result<Value, Fault> {
    let (ptr, class) = callable_class(callable)?;
    if !class.is_callable() || index >= class.field_count() {
        return Err(Fault::fatal(format!(
            "internal error: `{}` was passed where a `callable` was expected, and is not a callable",
            class.name()
        )));
    }
    #[expect(
        unsafe_code,
        reason = "the caller owns a reference to this object, and its class was \
                  just seen to have more than `index` slots"
    )]
    Ok(unsafe { crate::object::nvs_object_field_get(ptr, index) })
}

/// The method row of `callable`'s [`CALLABLE_INVOKE`], or a [`Fault`] naming
/// what was passed instead. The row has the compiled address and each
/// parameter's check.
///
/// What makes a value a callable is its class's
/// [`ClassDesc::is_callable()`] bit, not the `invoke` in its method table: an
/// ordinary class may declare that name, and calling into one would jump
/// through a method the caller never type-checked against
/// `rule:types/callable-values`'s anonymous function. The method lookup that
/// follows the bit can therefore only fail on a descriptor built wrong, which
/// is why it reports an internal error rather than a mismatch.
fn invoke_row<'a>(callable: Value) -> Result<&'a crate::MethodRow, Fault> {
    let class = callable_class(callable)?.1;
    if !class.is_callable() {
        return Err(Fault::fatal(format!(
            "internal error: `{}` was passed where a `callable` was expected, and is not a callable",
            class.name()
        )));
    }
    class.method_row(CALLABLE_INVOKE).ok_or_else(|| {
        Fault::fatal(format!(
            "internal error: `{}` is marked a callable and declares no `{CALLABLE_INVOKE}`",
            class.name()
        ))
    })
}

/// A Rust function a callable value can run as its body: what
/// [`native_callable`] builds a `callable` from.
pub trait NativeBody: 'static {
    /// Runs on the context of the call, each time the callable is called.
    fn run(ctx: &mut Ctx);
}

/// A callable that declares no parameters and runs `B::run` when called — a
/// `callable` written in Rust, for a caller with no compiled code to take one
/// from: a crate whose tests register work on `Core\Task::runAfterResponse`'s
/// queue, which takes only a callable, and forbid the `unsafe` building one by
/// hand takes.
///
/// **One class table per body type and thread, built at the first call and
/// leaked**, because a descriptor's address is its identity and has to outlive
/// every value made from it. What that holds is bounded by the body types in
/// the binary and never grows with calls.
pub fn native_callable<B: NativeBody>() -> Value {
    use std::any::TypeId;
    use std::cell::RefCell;
    use std::collections::HashMap;

    use crate::object::{ClassId, ClassTable, MethodRow};

    thread_local! {
        static TABLES: RefCell<HashMap<TypeId, (&'static ClassTable, ClassId)>> =
            RefCell::new(HashMap::new());
    }
    let (table, id) = TABLES.with(|tables| {
        *tables
            .borrow_mut()
            .entry(TypeId::of::<B>())
            .or_insert_with(|| {
                let mut table = ClassTable::new();
                let id = table.define("{callable}", &["arity", "params"], &[]);
                let invoke: NvsFn = invoke_native::<B>;
                #[expect(
                    unsafe_code,
                    reason = "`invoke_native` reads and releases the receiver alone, and the \
                              row declares no parameter. A function of this binary is never \
                              unloaded"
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
                (&*Box::leak(Box::new(table)), id)
            })
    });
    #[expect(
        unsafe_code,
        reason = "the table is leaked, so the descriptor outlives every \
                  instance made from it — `NvsObj::new`'s whole obligation"
    )]
    // SAFETY: as the reason says.
    let object = unsafe { NvsObj::new(table.desc(id)) };
    object.set_field(CALLABLE_ARITY_SLOT, Value::int(0));
    object.set_field(CALLABLE_PARAM_TAGS_SLOT, Value::int(0));
    Value::object(object)
}

/// [`native_callable`]'s `invoke`: the callee side of [`call_callable`]'s
/// contract, which releases the one reference it is handed — the receiver,
/// since the callable declares no parameters — and answers `null`.
///
/// The body runs inside [`crate::abi::contain_panic`], so a panic in it ends
/// this one request with a `FATAL`, as a panic in a helper body does. The
/// receiver is released and `out` written on that path too. A forced unwind
/// that tears a cancelled task down still passes through, because it is not
/// this body's to contain.
#[expect(
    unsafe_code,
    reason = "`call_callable` passes the live context of the call, one live value \
              this callee owes a release, and the address of a live `Value` for \
              the result; none is expressible in the signature compiled code is \
              called through"
)]
unsafe extern "C" fn invoke_native<B: NativeBody>(
    ctx: *mut Ctx,
    args: *const Value,
    out: *mut Value,
) -> i32 {
    // SAFETY: as the reason above says; nothing else uses the context while
    // the call runs.
    unsafe {
        let status = crate::abi::contain_panic(ctx, |ctx| {
            B::run(ctx);
            OK
        });
        (*args).release();
        *out = Value::null();
        status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OutputSink;
    use crate::object::{ClassTable, MethodRow};

    /// The callee of [`one_int_param`]: releases the receiver and its one
    /// argument, as a compiled callee's exit sweep does, and returns `null`.
    #[expect(
        unsafe_code,
        reason = "`call_callable` passes the receiver and one argument, each \
                  retained, and the address of a live `Value` for the result"
    )]
    unsafe extern "C" fn takes_one(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        // SAFETY: as the reason says.
        unsafe {
            (*args).release();
            (*args.add(1)).release();
            *out = Value::null();
        }
        OK
    }

    /// An object of a class with no slot is no callable, and neither reader
    /// reads past its allocation to find that out.
    #[test]
    fn an_object_that_is_no_callable_has_no_arity_and_no_parameter_tags() {
        let mut table = ClassTable::new();
        let id = table.define("Plain", &[] as &[&str], &[]);
        let table = Box::new(table);
        #[expect(
            unsafe_code,
            reason = "the table is boxed, so its descriptor does not move, and the \
                      one instance is released before the box is dropped"
        )]
        // SAFETY: as the reason says.
        let value = Value::object(unsafe { NvsObj::new(table.desc(id)) });
        assert!(callable_arity(value).is_err());
        assert!(callable_param_tags(value).is_err());
        #[expect(unsafe_code, reason = "this test owns the one reference")]
        // SAFETY: as the reason says.
        unsafe {
            value.release();
        }
    }

    /// A callable declaring one `int` parameter, built by hand the way
    /// `nvs_ir::lower::lower_anon_fn` lays one out: the arity and the tag
    /// nibbles in its first two slots, and `invoke` in its class's table.
    /// The caller releases the callable, then drops the table.
    fn one_int_param() -> (Box<ClassTable>, Value) {
        let mut table = ClassTable::new();
        let id = table.define("{callable}", &["arity", "params"], &[]);
        let invoke: NvsFn = takes_one;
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
        let table = Box::new(table);
        #[expect(
            unsafe_code,
            reason = "the table is boxed, so its descriptor does not move, and the \
                      caller releases the one instance before it drops the box"
        )]
        // SAFETY: as the reason says.
        let object = unsafe { NvsObj::new(table.desc(id)) };
        object.set_field(CALLABLE_ARITY_SLOT, Value::int(1));
        object.set_field(CALLABLE_PARAM_TAGS_SLOT, Value::int(Tag::Int as i64));
        (table, Value::object(object))
    }

    /// A proven callable called with the argument it declares runs, and an
    /// unproven one called with the wrong argument throws. A debug build
    /// checks the proven one too, and a `bool` where it declares an `int`
    /// stops the test at the check, before the callee reads it. The trap is
    /// caught here and its message asserted, not declared with
    /// `#[should_panic]`, so a runner that counts `... ok` lines counts it.
    #[test]
    #[cfg(debug_assertions)]
    fn a_debug_build_checks_a_proven_callback_and_traps_a_mismatch() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let (table, callable) = one_int_param();
        assert!(!callable.is_proven_callable());
        assert!(
            call_callable(&mut ctx, callable, &[Value::bool(true)]).is_err(),
            "an unproven callable checks its argument"
        );
        let proven = callable.proven_callable();
        assert!(proven.is_proven_callable());
        assert!(call_callable(&mut ctx, proven, &[Value::int(3)]).is_ok());
        let trapped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = call_callable(&mut ctx, proven, &[Value::bool(true)]);
        }));
        let payload = trapped.expect_err("a mismatch on a proven callback traps");
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or_default();
        assert!(
            message.contains("called as a proven callback"),
            "the trap names the proof: {message}"
        );
        #[expect(
            unsafe_code,
            reason = "the case owns the one reference `one_int_param` made"
        )]
        // SAFETY: as the reason says, and the table is dropped after it.
        unsafe {
            callable.release();
        }
        drop(table);
    }

    /// A call with `...` reads as many entries of the array as the callable has
    /// parameters, so a long array costs no copy of it. Too few entries is
    /// still an error with both counts.
    #[test]
    fn a_spread_of_a_long_array_reads_only_the_declared_arguments() {
        // A copy of the array takes 16 bytes for each entry, so it is past the bound in both.
        const ENTRIES: i64 = if cfg!(miri) { 1 << 11 } else { 1 << 16 };
        const BOUND: usize = if cfg!(miri) { 16 << 10 } else { 64 << 10 };
        let (table, callable) = one_int_param();
        let mut long = crate::NvsArray::new();
        for value in 0..ENTRIES {
            long.append(Value::int(value));
        }
        let long = crate::OwnedValue::from(long);
        let empty = crate::OwnedValue::from(crate::NvsArray::new());
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_memory_limit(1 << 20);
        let before = ctx.memory_used();
        let spread = nvs_call_callable_array::HELPER;
        let called = crate::call(spread, &mut ctx, &[callable, long.get()]);
        let held = ctx.memory_peak().saturating_sub(before);
        assert!(called.is_ok(), "the first entry is the `int` it declares");
        assert!(held < BOUND, "the call held {held} bytes");

        let few = crate::call(spread, &mut ctx, &[callable, empty.get()]);
        assert!(few.is_err(), "it declares one parameter");
        let message = ctx.take_pending().expect("the error has a sentence");
        assert!(
            message.contains("declares 1 parameter(s), 0 given"),
            "{message}"
        );
        #[expect(
            unsafe_code,
            reason = "the case owns the one reference `one_int_param` made"
        )]
        // SAFETY: as the reason says, and the table is dropped after it.
        unsafe {
            callable.release();
        }
        drop(table);
    }

    /// The argument a caller gives away is released once: by the callee it
    /// reaches, and by the call itself where it never reaches one. A lent
    /// argument keeps its count.
    #[test]
    fn a_given_argument_is_released_once_whether_or_not_it_reaches_the_callee() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let (table, callable) = one_int_param();
        let text = crate::NvsStr::new(b"an argument long enough to be on the heap");
        let given = || Value::bytes(text.clone());

        let wrong_type = call_callable_giving(&mut ctx, callable, &[given()], 0);
        assert!(wrong_type.is_err(), "the parameter takes an `int`");
        assert_eq!(text.refcount(), 1, "a refused argument is released");

        let past_the_last = call_callable_giving(&mut ctx, callable, &[Value::int(1), given()], 1);
        assert!(past_the_last.is_ok());
        assert_eq!(text.refcount(), 1, "a trimmed argument is released");

        #[expect(
            unsafe_code,
            reason = "this frame has the callable, and the handle is never dropped"
        )]
        // SAFETY: as the reason says.
        let object = std::mem::ManuallyDrop::new(unsafe {
            NvsObj::from_raw(callable.obj_ptr().expect("an object"))
        });
        let any = Value::int(i64::from(CALLABLE_PARAM_TAG_ANY));
        object.set_field(CALLABLE_PARAM_TAGS_SLOT, any);
        assert!(call_callable_giving(&mut ctx, callable, &[given()], 0).is_ok());
        assert_eq!(text.refcount(), 1, "the callee released it");

        let lent = crate::OwnedValue::bytes(text.clone());
        assert!(call_callable(&mut ctx, callable, &[lent.get()]).is_ok());
        assert_eq!(text.refcount(), 2, "a lent argument keeps its count");
        assert_eq!(object.refcount(), 1, "each call gave the receiver back");
        #[expect(
            unsafe_code,
            reason = "the case owns the one reference `one_int_param` made"
        )]
        // SAFETY: as the reason says, and the table is dropped after it.
        unsafe {
            callable.release();
        }
        drop(table);
    }
}
