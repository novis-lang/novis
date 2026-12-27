//! Reaching a compiled member from native code, by name — an instance member
//! through its receiver's descriptor, and a `static` one through its class's.
//!
//! A helper that has to ask an *object* something — `Comparable::compareTo`
//! for `rule:classes/comparable`, the
//! `iterate`/`advance`/`current` trio for
//! `rule:iteration/two-interfaces` — cannot
//! name a compiled function: the class is one this crate and `nvs-stdlib` know
//! nothing about, and the interface member is a bodiless declaration
//! (`nvs_types::iter_lib`), so no symbol exists for a call site to resolve.
//! The object's own descriptor carries the table that answers it, and
//! [`crate::call_callable`] already reaches a callable's `invoke` through
//! exactly this lookup with the name fixed.
//!
//! So this is that lookup with the name as an argument, and it is the same
//! dispatch a `foreach` or a `$value->compareTo($other)` in source performs —
//! one indirect call through the class descriptor, no allocation, and nothing
//! cached, because a descriptor's method table is a compile-time constant of
//! the unit that declared it.
//!
//! # What the call retains, and what it hands back
//!
//! [`call_method`] retains the receiver and every argument before it calls,
//! because a compiled Novis function releases its parameters — the same
//! reconciliation [`crate::call_callable`] performs, and for the same reason.
//! The [`Value`] it hands back is a fresh reference this frame owns.

use crate::abi::{Fault, NvsFn, OK};
use crate::ctx::Ctx;
use crate::object::{ClassDesc, NvsObj, TypeArguments};
use crate::value::{OwnedValue, Value};

/// `receiver`'s class descriptor, never null.
///
/// `what` names the caller and `looked_for` what it wanted, both for a fault
/// message no caller can reach from behaving code.
///
/// The descriptor is live as long as `receiver` is: [`NvsObj::new`] requires
/// one that outlives every instance made from it. A caller may read it while
/// it holds its reference to `receiver`.
///
/// # Errors
///
/// [`Fault::Fatal`] when `receiver` is not an object, or is one with no class
/// descriptor — both engine faults rather than anything a program can cause.
pub(crate) fn descriptor_of(
    receiver: Value,
    what: &str,
    looked_for: &str,
) -> Result<*const ClassDesc, Fault> {
    let ptr = receiver.obj_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "internal error: {what} looked for {looked_for} on tag {}",
            receiver.tag_byte()
        ))
    })?;
    #[expect(
        unsafe_code,
        reason = "somebody holds the reference this object `Value` was copied from \
                  (`Value`'s Ownership section), so its header is readable"
    )]
    let desc: *const ClassDesc = unsafe { NvsObj::class_of(ptr) };
    if desc.is_null() {
        return Err(Fault::fatal(format!(
            "internal error: {what} was handed an object with no class descriptor"
        )));
    }
    Ok(desc)
}

/// Calls `receiver`'s `name` with `args` past the receiver, or answers `None`
/// when its class declares no such member.
///
/// A class needs no interface to have a method of this name, so nothing
/// compared its declaration with what `args` holds. [`call_row`] does, before
/// the callee reads a slot. [`call_typed_method`] is the form for a caller
/// whose member the checker compared.
///
/// A native row ([`crate::MethodRow::native`]) takes the same way. It declares
/// no parameter, so a call with an argument is refused, and such a member
/// releases its receiver as a compiled method does.
///
/// # Errors
///
/// [`descriptor_of`]'s, [`call_row`]'s, and [`Fault::Pending`] when the member
/// throws.
pub fn call_method(
    ctx: &mut Ctx,
    receiver: Value,
    name: &str,
    args: &[Value],
    what: &str,
) -> Result<Option<Value>, Fault> {
    let desc = live_descriptor_of(&receiver, what, name)?;
    let Some(row) = desc.method_row(name) else {
        return Ok(None);
    };
    call_row(ctx, receiver, desc, row, args, false).map(Some)
}

/// [`call_method`] with no check of the argument types, for a caller that
/// knows the checker compared them: the receiver's class implements the
/// interface that declares `name`, or the compiler refuses another shape where
/// it is declared.
///
/// It compares the number of arguments and that the member is no `static` one.
/// It allows an `inout` parameter, because a `Core\Test` partial passes the
/// reference of a written call on (`rule:testing/doubles`).
///
/// # Safety
///
/// `receiver` is live, and somebody else has a reference to it. Each entry of
/// `args` is a live value of the type that the parameter at its position
/// declares. For an `inout` parameter, it is a reference to a live
/// variable of that type.
///
/// # Errors
///
/// [`descriptor_of`]'s, [`Fault::Fatal`] where the member has another number of
/// parameters or is `static`, and [`Fault::Pending`] when the member throws.
#[expect(
    unsafe_code,
    reason = "a signature cannot say that the arguments fit the member"
)]
pub unsafe fn call_typed_method(
    ctx: &mut Ctx,
    receiver: Value,
    name: &str,
    args: &[Value],
    what: &str,
) -> Result<Option<Value>, Fault> {
    let desc = live_descriptor_of(&receiver, what, name)?;
    let Some(row) = desc.method_row(name) else {
        return Ok(None);
    };
    if row.is_static || row.arity as usize != args.len() {
        return Err(misfit(desc, row, args.len()));
    }
    #[expect(
        unsafe_code,
        reason = "the address and the count are the row's own. The caller gives a live \
                  receiver that somebody else has a reference to, and live arguments of \
                  the declared types"
    )]
    unsafe { call_at(ctx, receiver, row.code, args) }.map(Some)
}

/// The fault of a typed call whose member has another shape than its caller
/// passes. The checker refuses each such declaration, so no program reaches it.
#[cold]
fn misfit(desc: &ClassDesc, row: &crate::MethodRow, given: usize) -> Fault {
    Fault::fatal(format!(
        "internal error: `{}::{}` does not have the shape its caller passes {given} argument(s) to",
        desc.name(),
        row.name
    ))
}

/// `receiver`'s descriptor for a call of `name`. A revoked object throws here
/// (`rule:classes/revocable-objects`), as `call_erased_unchecked`'s does.
///
/// # Errors
///
/// [`descriptor_of`]'s, and the error of a revoked object.
fn live_descriptor_of<'v>(
    receiver: &'v Value,
    what: &str,
    name: &str,
) -> Result<&'v ClassDesc, Fault> {
    let desc = descriptor_of(*receiver, what, name)?;
    #[expect(
        unsafe_code,
        reason = "`descriptor_of` answers only a non-null descriptor, which \
                  outlives every instance, so it is live for the borrow of `receiver`"
    )]
    let desc = unsafe { &*desc };
    if desc.is_revocable() {
        crate::revoke::revoked_use(receiver)?;
    }
    Ok(desc)
}

/// Whether a caller that knows only a method's name may pass `count` arguments
/// to `row`: the row is `static` as `is_static` says, has that many parameters,
/// and none of them is `inout`.
pub(crate) fn row_fits(row: &crate::MethodRow, count: usize, is_static: bool) -> bool {
    row.is_static == is_static && !row.by_reference && row.arity as usize == count
}

/// Calls the compiled method `row` of `desc` with `args` past `receiver`, after
/// it compared the row with the call. The caller chose the method by its name
/// alone, and a compiled callee reads each slot at its declared type.
///
/// It allocates nothing for a call that passes. It costs three compares, one
/// search of the methods that return a `secret`, which is empty for most
/// classes, and one tag test per argument, with a class walk for a parameter of
/// a class type.
///
/// # Errors
///
/// [`Fault::Thrown`] carrying [`crate::ThrownClass::Logic`] where the row does
/// not fit ([`row_fits`]), where it returns a `secret`, which the caller would
/// read as an ordinary value, and where a parameter does not admit its
/// argument. [`Fault::Pending`] when the method throws.
fn call_row(
    ctx: &mut Ctx,
    receiver: Value,
    desc: &ClassDesc,
    row: &crate::MethodRow,
    args: &[Value],
    is_static: bool,
) -> Result<Value, Fault> {
    let name = &*row.name;
    let callee = Callee {
        class: desc.name(),
        name,
    };
    if !row_fits(row, args.len(), is_static) {
        let kind = if is_static {
            "a `static`"
        } else {
            "an instance"
        };
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!(
                "{callee} cannot be called here. It must be {kind} method with {} parameter(s), \
                 and none of them may be `inout`",
                args.len()
            ),
        ));
    }
    if desc.method_returns_secret(name) {
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!("{callee} returns a secret value, so it cannot be called here"),
        ));
    }
    let mut inline = [Value::null(); MAX_INLINE_ARGS + 1];
    let mut spilled;
    let slots: &mut [Value] = if let Some(room) = inline.get_mut(..=args.len()) {
        room
    } else {
        spilled = vec![Value::null(); args.len() + 1];
        &mut spilled
    };
    slots[0] = receiver;
    slots[1..].copy_from_slice(args);
    crate::callable::check_param_tags(&callee, row.param_tags, &mut slots[1..])?;
    check_param_types(&callee, row, &slots[1..], TypeArguments::Unknown)?;
    #[expect(
        unsafe_code,
        reason = "the row was compared with the count above, no parameter is `inout`, \
                  and both checks admitted each argument. The caller keeps each value \
                  live, and `call_slots` takes the references that the target releases"
    )]
    unsafe {
        call_slots(ctx, row.code, slots)
    }
}

/// The `static` method `label` — a `Class::method` string — names, called with
/// `args`, or `None` where this program declares no such class or no such
/// method on it.
///
/// `rule:tooling/commands-are-compiled`'s
/// dispatch is the caller: a `#[Command]` handler is named by a string the
/// compiler put in the table and reached from a native member, which is the one
/// shape the receiver-keyed [`call_method`] above cannot serve — there is no
/// instance to key on. The route is the one the *program's* own
/// `Class::method()` call site takes: `nvs_types::layout::ClassLayout::methods`
/// lists every method with a body, `static` ones included, so the class
/// descriptor's method table already holds the address and nothing new has to
/// be installed beside the table for a handler to be reachable.
///
/// Slot 0 is the **called class**, per [`Value::class_desc`] — late static
/// binding's whole mechanism, and the reason this fills it from the descriptor
/// it just looked the address up in rather than leaving it `null`.
///
/// The row is compared with [`row_fits`]. The types of the arguments are the
/// caller's to give, because [`call_row`] refuses a method with more than
/// [`MAX_INLINE_ARGS`] parameters, which a command may have.
///
/// # Safety
///
/// Each entry of `args` is a live value of the type that the parameter at its
/// position declares.
///
/// # Errors
///
/// [`Fault::Fatal`] where the row does not fit, and [`Fault::Pending`] when the
/// method throws, carrying that call's own status so the exception reaches the
/// request unchanged.
#[expect(
    unsafe_code,
    reason = "a signature cannot say that the arguments fit the method"
)]
pub unsafe fn call_static(
    ctx: &mut Ctx,
    label: &str,
    args: &[Value],
) -> Result<Option<Value>, Fault> {
    let Some((class, method)) = label.rsplit_once("::") else {
        return Ok(None);
    };
    let Some(desc) = ctx.class_desc(class) else {
        return Ok(None);
    };
    #[expect(
        unsafe_code,
        reason = "`Ctx::class_desc` answers out of the compiled unit's own class \
                  table, which the context shares ownership of for its whole life"
    )]
    let class = unsafe { &*desc };
    let Some(row) = class.method_row(method) else {
        return Ok(None);
    };
    if !row_fits(row, args.len(), true) {
        return Err(misfit(class, row, args.len()));
    }
    #[expect(
        unsafe_code,
        reason = "the row was compared with the count, slot 0 is the called class, and \
                  the caller gives live arguments of the declared types"
    )]
    unsafe { call_at(ctx, Value::class_desc(desc), row.code, args) }.map(Some)
}

/// The `static` method `name` of a class whose descriptor the caller **already
/// holds**, or `None` where that class declares no method `name`.
///
/// The method was chosen by its name alone, so [`call_row`] compares its
/// declaration with `args` before the call. [`call_static`]'s callers pass what
/// the compiler compared with the handler or with `Parses`.
///
/// The label form above exists because its caller has a string and nothing
/// else. A native member that reached a class through a call site's own type
/// argument — `nvs_stdlib::db::row`'s hydration, which takes the descriptor
/// `queryAs<T>` wrote — has the table in hand, and rendering its name to look
/// it up again would make the call depend on a second resolution of a question
/// already answered.
///
/// Slot 0 is the **called class**, per [`Value::class_desc`], exactly as above.
///
/// # Safety
///
/// `desc` must refer to a live descriptor whose method table `nvs-codegen` has
/// filled. The arguments need no more than any borrowed [`Value`] does (its
/// *Ownership* section), because [`call_row`] compares their types.
///
/// # Errors
///
/// [`call_row`]'s, and [`Fault::Pending`] when the method throws, carrying that
/// call's own status so the exception reaches the request unchanged.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
pub unsafe fn call_static_on(
    ctx: &mut Ctx,
    desc: *const ClassDesc,
    name: &str,
    args: &[Value],
) -> Result<Option<Value>, Fault> {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the descriptor is live for this read"
    )]
    let class = unsafe { &*desc };
    let Some(row) = class.method_row(name) else {
        return Ok(None);
    };
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the descriptor is live for the call, which is as \
                  long as the callee keeps its called class"
    )]
    let called = unsafe { Value::class_desc(desc) };
    call_row(ctx, called, class, row, args, true).map(Some)
}

/// [`call_static`], for arguments that came out of a **program's own map** —
/// `rule:security/isolate-shares-nothing`'s
/// method entry, called with `arguments:`'s entries already bound to its parameters
/// positionally by `nvs_stdlib::script`.
///
/// The target is the same and the route is the same; what differs is who wrote
/// the argument list. [`call_static`]'s own caller builds one from a table the
/// compiler filled, so arity and each parameter's representation are settled
/// before the call exists. Here the list is as long as the map the program
/// passed and holds whatever that map held, and a compiled callee reads its
/// slots without asking — so both questions are asked *here*, through
/// [`crate::callable`]'s `check_param_tags`, which is the one implementation
/// `rule:types/conversion`'s `int`-into-`float` widening lives in and which `callable`
/// and an erased method call already share. Another copy of that comparison is
/// exactly what the shared helper exists to prevent.
///
/// A **native** row is refused rather than called: a `Core`-owned member
/// borrows argument 0 where a compiled method owns its parameters
/// ([`crate::MethodRow::native`]), and no signature for one ever reached this
/// crate. `nvs_types` resolves the entry against the program's own classes, so
/// this is a shape only a mismatched class table can produce.
///
/// # Errors
///
/// [`Fault::Thrown`] carrying [`crate::ThrownClass::Logic`] for an argument
/// count the entry does not declare, for a native row, for a method that is
/// not `static` or takes an `inout` parameter, and for an argument the
/// parameter's declared type does not admit ([`check_param_types`]) — every one
/// of them the ordinary
/// named-argument error `rule:security/isolate-shares-nothing` says a bad `arguments:` map is, raised at the
/// spawn. [`Fault::Pending`] when the entry itself throws.
pub fn call_static_bound(
    ctx: &mut Ctx,
    label: &str,
    args: &mut [Value],
) -> Result<Option<Value>, Fault> {
    let Some((class, method)) = label.rsplit_once("::") else {
        return Ok(None);
    };
    let Some(desc) = ctx.class_desc(class) else {
        return Ok(None);
    };
    #[expect(
        unsafe_code,
        reason = "`Ctx::class_desc` answers out of the compiled unit's own class \
                  table, which the context shares ownership of for its whole life"
    )]
    let Some(row) = (unsafe { &*desc }).method_row(method) else {
        return Ok(None);
    };
    let (code, arity, param_tags) = (row.code, row.arity as usize, row.param_tags);
    if row.native {
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!("`{label}` is a `Core`-owned member and cannot be an isolate's entry"),
        ));
    }
    if !row.is_static {
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!("`{label}` is not a `static` method, so it cannot be an isolate's entry"),
        ));
    }
    if row.by_reference {
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!(
                "`{label}` takes an `inout` parameter, so it cannot be an isolate's entry: \
                 nothing can receive the value it writes back"
            ),
        ));
    }
    if args.len() != arity {
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!(
                "`{label}` declares {arity} parameter(s) and was called with {}",
                args.len()
            ),
        ));
    }
    crate::callable::check_param_tags(&label, param_tags, args)?;
    check_param_types(&label, row, args, TypeArguments::Unknown)?;
    #[expect(
        unsafe_code,
        reason = "the row was compared with the count above, no parameter is `inout`, \
                  both checks admitted each argument, and somebody holds the reference \
                  each was copied from (`Value`'s Ownership section). The context's \
                  table keeps `desc`, which is the called class"
    )]
    unsafe { call_at(ctx, Value::class_desc(desc), code, args) }.map(Some)
}

/// The class step and the rest-of-type step for each argument a call by name
/// passes, after [`crate::callable`]'s `check_param_tags` ran the tag step:
/// [`crate::object::check_declared`] against [`crate::MethodRow::param_classes`]
/// and [`crate::MethodRow::param_checks`]. A row nothing told checks nothing
/// here. `arguments` says whether the checker compared the type arguments of
/// the objects passed.
///
/// An argument that passes allocates nothing. The sentence is formatted only
/// for an argument that does not.
///
/// # Errors
///
/// [`Fault::Thrown`] carrying [`crate::ThrownClass::Logic`], naming `callee`,
/// the argument's position, the parameter's declared type as the row spells it
/// and what was given.
pub(crate) fn check_param_types(
    callee: &dyn std::fmt::Display,
    row: &crate::MethodRow,
    args: &[Value],
    arguments: TypeArguments,
) -> Result<(), Fault> {
    for (i, &arg) in args.iter().enumerate() {
        let classes = row.param_classes.get(i).and_then(Option::as_deref);
        let check = row.param_checks.get(i).and_then(Option::as_ref);
        if classes.is_none() && check.is_none() {
            continue;
        }
        let written = match crate::object::check_declared(None, classes, check, arg, arguments) {
            Ok(()) => continue,
            Err(
                crate::object::Mismatch::Class(written) | crate::object::Mismatch::Rest(written),
            ) => written,
            // No tag is passed, so this arm describes the value as the others do.
            Err(crate::object::Mismatch::Tag { .. }) => crate::object::describe_value(arg),
        };
        // A callable's `invoke` row carries no type spellings, so its sentence
        // names the value alone.
        let message = match row.param_types.get(i).filter(|ty| !ty.is_empty()) {
            Some(ty) => format!(
                "argument {} to {callee} must be of type `{ty}`, {written} given",
                i + 1
            ),
            None => format!("argument {} to {callee} does not accept {written}", i + 1),
        };
        return Err(Fault::thrown_as(crate::ThrownClass::Logic, message));
    }
    Ok(())
}

/// `$m->name(...)` on a **`mixed`** receiver — `nvs_ir::Helper::CallErasedMethod`'s
/// whole answer, and the one dispatch here that a *program* reaches.
///
/// `rule:types/erased-member-access` defers
/// which class is behind the handle and whether there is one at all, so every
/// question a checker would have answered is answered here instead, from the
/// receiver's own [`ClassDesc`]: its [`crate::MethodRow`] carries the callee's
/// arity and the tag each parameter requires, and
/// [`crate::callable`]'s `check_param_tags` judges the arguments against them
/// through the one implementation this path and `callable`'s share.
/// `rule:types/erased-member-access` owns the convention and why it is a
/// descriptor row rather than a per-method thunk.
///
/// Nothing is marshalled in either direction: `rule:errors/propagation` makes one calling
/// convention normative, so the tagged values this site holds are already the
/// slots a compiled callee reads, and its return arrives tagged for the
/// `mixed` the call's own type is.
///
/// Ownership is [`call_at`]'s: the receiver and every argument passed are
/// retained here and released by the callee's own exit sweep, so the caller
/// keeps owning exactly what it lowered and the [`Value`] handed back is a
/// fresh reference.
///
/// # Errors
///
/// Every refusal below is a **catchable** throw, a `mixed` receiver being a
/// mistake a program can write rather than one a compiler can make
/// (`rule:errors/propagation`):
///
/// - a receiver whose tag is not an object at all, worded as `rule:types/erased-member-access` says
///   the erased property fetch words its own;
/// - a class whose table has no such member;
/// - a member that is not `public` — the one visibility question this site can
///   ask, since a `mixed` receiver is outside every class by construction;
/// - a `Core`-owned member ([`crate::MethodRow::native`]), whose native
///   convention *borrows* argument 0 where a compiled method owns its
///   parameters, and for which no signature reached this crate at all;
/// - too few arguments for the arity the row records, which is
///   [`crate::callable`]'s own wording for a `callable`;
/// - an argument whose tag is not the one the parameter requires, and which
///   `rule:types/conversion`'s `int`-into-`float` widening does not reconcile;
/// - an argument the parameter's declared type does not admit: an object of
///   another class, an array with a wrong element, an enum value no case has.
///   This tests what `$x is T` tests ([`check_param_types`]);
/// - a `static` method, which has no object to be called on;
/// - a method with an `inout` parameter, which has no variable at a call by
///   name to write back to.
///
/// A variadic parameter receives one array, and each of its elements is checked
/// against the declared element type. A `covariant` parameter is checked by the
/// method's own entry test.
///
/// **What it costs:** one class walk per class-typed argument and one element
/// walk per typed-array argument. A call whose receiver has a static type
/// pays nothing.
///
/// Plus [`Fault::Pending`] when the member itself throws, carrying that call's
/// own status so the exception reaches the request unchanged.
pub fn call_erased_method(
    ctx: &mut Ctx,
    receiver: Value,
    name: &str,
    args: &[Value],
) -> Result<Value, Fault> {
    call_erased_method_from(ctx, receiver, name, args, None)
}

/// [`call_erased_method`], with the class the call is written inside named —
/// `rule:security/reflection-enforces-visibility`'s check asked from somewhere
/// rather than from nowhere.
///
/// `site` is `None` for every erased call a program writes, which is what the
/// entry point above passes: a `mixed` receiver is outside every class by
/// construction, and that is the whole of what the visibility question can be
/// asked against there. It is `Some` for one caller — `Core\Reflect\ClassInfo`'s
/// acting members, which the compiler hands their own call site through
/// `nvs_stdlib::registry::CALL_SITE_MEMBERS`.
///
/// Which sites a non-`public` member is then reachable from is
/// [`crate::Ctx::method_is_visible_from`]'s question rather than this
/// function's, and it is the hierarchy walk `nvs_types::signatures`'s
/// `is_visible_from` makes where a receiver's class is written down: a
/// `private` method answers to the class it belongs to and a `protected` one
/// to every class in that hierarchy declaring it. A site naming a class
/// outside it is refused the way the anonymous one is.
///
/// # Errors
///
/// [`call_erased_method`]'s, whose doc comment lists them.
pub fn call_erased_method_from(
    ctx: &mut Ctx,
    receiver: Value,
    name: &str,
    args: &[Value],
    site: Option<&str>,
) -> Result<Value, Fault> {
    // `rule:classes/constructor-is-a-method-named-constructor`: a constructor
    // runs through `new` and `parent::constructor(...)` alone. The checker
    // refuses a written `->constructor(...)` (`E0885`), and this is the same
    // refusal for a name only known at run time. A second run would rewrite
    // `readonly` properties under types a test of one already narrowed.
    // [`construct_erased_from`] runs the constructor of the object it just
    // made, through [`call_erased_unchecked`].
    if name == crate::object::CONSTRUCTOR {
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            "`constructor` cannot be called on an object that already exists: create a new \
             object with `new`"
                .to_owned(),
        ));
    }
    call_erased_unchecked(ctx, receiver, name, args, site)
}

/// [`call_erased_method_from`] without its refusal of `constructor`.
fn call_erased_unchecked(
    ctx: &mut Ctx,
    receiver: Value,
    name: &str,
    args: &[Value],
    site: Option<&str>,
) -> Result<Value, Fault> {
    let Some(ptr) = receiver.obj_ptr() else {
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!(
                "cannot call `{}()` on {}, which is not an object",
                crate::quoted(name),
                receiver
                    .tag()
                    .map_or("a value of no representation", crate::Tag::describe)
            ),
        ));
    };
    #[expect(
        unsafe_code,
        reason = "an object `Value` refers to an allocation its holder keeps a \
                  reference to for this call, so its header is readable"
    )]
    let desc: *const ClassDesc = unsafe { NvsObj::class_of(ptr) };
    if desc.is_null() {
        return Err(Fault::fatal(
            "internal error: a call through a `mixed` receiver was handed an object with no \
             class descriptor"
                .to_owned(),
        ));
    }
    #[expect(
        unsafe_code,
        reason = "just checked the descriptor is non-null, and it outlives every \
                  instance. The caller keeps `receiver` until this returns"
    )]
    let desc = unsafe { &*desc };
    let class = desc.name();
    // `rule:classes/revocable-objects`: `revoke()` and `isRevoked()` have no
    // compiled body, so a call by name runs the functions a written call runs.
    // A name only known at run time has no site blob, so the error a later use
    // throws names the class and not the line.
    if desc.is_revocable() && args.is_empty() && matches!(name, "revoke" | "isRevoked") {
        #[expect(
            unsafe_code,
            reason = "the caller owns a reference to this object, and its class \
                      is revocable, so it has the hidden slot"
        )]
        return Ok(unsafe {
            if name == "revoke" {
                crate::revoke::revoke(ptr, std::ptr::null());
                Value::null()
            } else {
                Value::bool(crate::revoke::is_revoked(ptr))
            }
        });
    }
    // Every other call of a revoked object throws, a `Stringable` or a
    // `Comparable` call a helper makes included.
    if desc.is_revocable() {
        crate::revoke::revoked_use(&receiver)?;
    }
    let Some(row) = desc.method_row(name) else {
        // A `Core`-owned class has no *compiled* method table at all — only
        // the engine-protocol rows `nvs_stdlib::instance` puts there — so
        // "has no method" would be a plausible answer and a wrong one for a
        // member its published signature plainly gives it. `Core` is a reserved namespace
        // (`rule:core-api/reserved-namespace`), which is what makes the name enough to tell, and
        // this only runs on the failing edge.
        if class.starts_with("Core\\") {
            return Err(Fault::thrown_as(
                crate::ThrownClass::Logic,
                format!(
                    "`{class}::{}` cannot be called through a `mixed` receiver: a `Core` \
                     member borrows its receiver where a compiled method owns its parameters, \
                     and no signature for one reaches the runtime — convert the receiver to \
                     `{class}` first",
                    crate::quoted(name)
                ),
            ));
        }
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!("`{class}` has no method `{}()`", crate::quoted(name)),
        ));
    };
    // Formatted only by a refusal, so a call that succeeds builds no string.
    let callee = Callee { class, name };
    if !ctx.method_is_visible_from(desc, row, site) {
        let outside = site.map_or_else(
            || "a `mixed` receiver is outside every class".to_owned(),
            |site| format!("the call is written inside `{site}`"),
        );
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!("{callee} is not public, and {outside}"),
        ));
    }
    // `rule:security/secret-sinks-refuse`'s erased call: the call answers
    // `mixed`, which carries no `secret`, so a method whose declared return
    // carries it is not called at all.
    if desc.method_returns_secret(name) {
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!(
                "{callee} returns a secret value. It cannot be called through `mixed` or \
                 `Core\\Reflect`. Call it through a variable of its class."
            ),
        ));
    }
    if row.native {
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!(
                "{callee} cannot be called through a `mixed` receiver. Convert the value to \
                 `{class}` first, or use it in a `foreach`"
            ),
        ));
    }
    if row.is_static {
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!("{callee} is a `static` method, so it cannot be called on an object"),
        ));
    }
    if row.by_reference {
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!(
                "{callee} takes an `inout` parameter, so it cannot be called by name: nothing \
                 can receive the value it writes back"
            ),
        ));
    }
    let arity = row.arity as usize;
    if args.len() < arity {
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!(
                "too few arguments to {callee}: it declares {arity} parameter(s), {} given",
                args.len()
            ),
        ));
    }
    // Over this frame's own copy rather than the caller's slice, because the
    // check both refuses and *converts*: a widened `int` must reach the callee
    // as a `float` while the caller keeps owning the `int` it passed. Trimmed
    // to the declared arity first, exactly as a callable call trims — a site
    // that wrote more than the callee takes is PHP's own answer for a
    // userland call, and an argument nothing declares has no tag to check.
    // The receiver and the arguments sit in this frame's own array, so a call
    // that succeeds allocates nothing. Past `MAX_INLINE_ARGS` the tag step
    // refuses the call anyway, and only that refusal takes a heap vector.
    let mut inline = [Value::null(); MAX_INLINE_ARGS + 1];
    let mut spilled;
    let slots: &mut [Value] = if let Some(room) = inline.get_mut(..=arity) {
        room
    } else {
        spilled = vec![Value::null(); arity + 1];
        &mut spilled
    };
    slots[0] = receiver;
    slots[1..].copy_from_slice(&args[..arity]);
    crate::callable::check_param_tags(&callee, row.param_tags, &mut slots[1..])?;
    check_param_types(&callee, row, &slots[1..], TypeArguments::Unknown)?;
    #[expect(
        unsafe_code,
        reason = "the slots were cut to the row's own count, no parameter is `inout`, \
                  and both checks admitted each argument. The caller keeps each value \
                  live, and `call_slots` takes the references that the target releases"
    )]
    unsafe {
        call_slots(ctx, row.code, slots)
    }
}

/// How many arguments a call by name passes from a stack array. It is the
/// number of parameters a row's tag word records, so a longer call is refused.
/// **What it spends:** 17 slots, 272 bytes of stack, per call by name.
pub const MAX_INLINE_ARGS: usize = 16;

/// A method named in a refusal, as `` `Class::name` ``. It is formatted only
/// when a refusal's sentence is built.
struct Callee<'a> {
    class: &'a str,
    name: &'a str,
}

impl std::fmt::Display for Callee<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "`{}::{}`", self.class, self.name)
    }
}

/// Runs `body` over the live entries of the array at `array`, in slot order,
/// with the keys left out. Up to [`MAX_INLINE_ARGS`] entries are read into a
/// stack array, so a call by name with an argument list allocates nothing.
/// A longer list takes a heap vector, which is asked of the memory limit first.
///
/// # Errors
///
/// The `FATAL` of the memory limit for a list it has no room for, and whatever
/// `body` returns.
///
/// # Safety
///
/// `array` is a live array the caller owns a reference to for the whole call,
/// and nothing writes the array through that reference while `body` runs. A
/// write through another reference copies the array first. The entries are
/// borrowed from the array, and nothing here retains or releases them. So a
/// `body` that runs program code takes a reference to each entry it reads
/// afterwards.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of an array no signature can express"
)]
pub unsafe fn with_array_entries<R>(
    array: *mut crate::array::ArrayHeader,
    body: impl FnOnce(&[Value]) -> Result<R, Fault>,
) -> Result<R, Fault> {
    // SAFETY: the caller owns a reference to this live array. The handle only
    // reads it and must not run its own drop.
    let source = std::mem::ManuallyDrop::new(unsafe { crate::array::NvsArray::from_raw(array) });
    let mut inline = [Value::null(); MAX_INLINE_ARGS];
    let mut count = 0;
    let mut from = 0;
    while count < MAX_INLINE_ARGS {
        let Some(slot) = source.next_slot(from) else {
            break;
        };
        from = slot + 1;
        inline[count] = source.value_at(slot).expect("next_slot names a live entry");
        count += 1;
    }
    if source.next_slot(from).is_none() {
        return body(&inline[..count]);
    }
    let total = source.count();
    crate::affordable(total.checked_mul(size_of::<Value>()), "a call by name")?;
    let mut spilled = Vec::with_capacity(total);
    spilled.extend_from_slice(&inline);
    while let Some(slot) = source.next_slot(from) {
        from = slot + 1;
        spilled.push(source.value_at(slot).expect("next_slot names a live entry"));
    }
    body(&spilled)
}

/// A fresh instance of `class`, built by running its own
/// [`crate::object::CONSTRUCTOR`] with `args` under the visibility check code
/// written inside `site` would face — `Core\Reflect\ClassInfo`'s constructing
/// member, and nothing else reaches this.
///
/// **The check is [`call_erased_method_from`]'s**, not a second one written
/// here, because a constructor is a method of the class and
/// `rule:security/reflection-enforces-visibility` asks for the *same* check
/// rather than one that agrees: a `private` constructor is reached from its own
/// class's bodies, which is what leaves a singleton's own `load()` working, and
/// refused from every other site the way the `new` written there is refused.
/// The argument list is judged against the constructor's declared parameters by
/// that same path, so `$arguments` meets one arity rule and one tag rule across
/// both doors. A refusal therefore arrives in that path's own words, including
/// its reading of a `None` site: the erased door has one sentence for a call
/// that is outside every class, and a second one written for this caller would
/// be the second visibility rule this reuse exists to avoid.
///
/// Before anything is allocated, the class is asked
/// [`ClassDesc::refusal`] for [`crate::Door::Construct`], so this makes only a
/// class the program declares and `new` could make. A `Core` class, a class
/// the compiler made, an anonymous object's class, an `abstract` class and an
/// interface are refused, and a refused call allocates nothing.
///
/// The visibility check runs after the allocation, which costs one object on
/// the refusing edge and buys the single check: every failing path below
/// releases the one reference this frame holds, so nothing is abandoned. A
/// class declaring no constructor carries no row for one — `nvs_ir` lowers
/// such a `new` with no target — so the allocation with its armed defaults
/// *is* the instance, and there is no member whose visibility could be asked
/// about.
///
/// **What it spends:** one call that reads a few flags, and one branch, per
/// construction.
///
/// # Errors
///
/// [`Fault::Thrown`] carrying [`crate::ThrownClass::Logic`] when the class may
/// not be made by name, with the refusal's sentence. Otherwise
/// [`call_erased_method`]'s, whose doc comment lists them, raised against the
/// constructor as the callee.
///
/// # Safety
///
/// `class` must refer to a live descriptor whose method table `nvs-codegen`
/// has already filled, and which outlives every reference to the instance. The
/// entries of `args` are borrowed as [`Value`]'s *Ownership* section says, and
/// their types are compared here.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
pub unsafe fn construct_erased_from(
    ctx: &mut Ctx,
    class: *const ClassDesc,
    args: &[Value],
    site: Option<&str>,
) -> Result<Value, Fault> {
    #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
    let desc = unsafe { &*class };
    if let Some(refusal) = desc.refusal(crate::Door::Construct) {
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!("{}, so it cannot be constructed", refusal.sentence()),
        ));
    }
    #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
    let receiver = Value::object(unsafe { NvsObj::new(class) });
    if desc.method_row(crate::object::CONSTRUCTOR).is_none() {
        return Ok(receiver);
    }
    match call_erased_unchecked(ctx, receiver, crate::object::CONSTRUCTOR, args, site) {
        Ok(returned) => {
            #[expect(
                unsafe_code,
                reason = "a constructor returns `void`, so this is the `null` the \
                          call handed back as a fresh reference nothing will read"
            )]
            unsafe {
                returned.release();
            }
            Ok(receiver)
        }
        Err(fault) => {
            #[expect(
                unsafe_code,
                reason = "this frame owns the reference the allocation was made \
                          with and does not read the instance again. A \
                          constructor that kept `$this` has a reference of its own"
            )]
            unsafe {
                receiver.release();
            }
            Err(fault)
        }
    }
}

/// Renders `receiver` through the **native** renderer its class carries, or
/// answers `None` when its class carries none — which is every class a program
/// declares.
///
/// Ownership is the opposite of [`call_method`]'s, and that is the whole
/// reason the address sits in its own descriptor field rather than in the
/// method table ([`ClassDesc::renderer`]): a native `Core` member is a
/// `rule:errors/helper-abi` helper, so it *borrows* argument 0, and this neither retains on the
/// way in nor releases on the way out. The `string` it answers with carries
/// the one reference every helper's result does.
///
/// # Errors
///
/// [`descriptor_of`]'s engine faults, plus [`Fault::Pending`] when the
/// renderer itself faults.
pub fn call_render(ctx: &mut Ctx, receiver: Value, what: &str) -> Result<Option<Value>, Fault> {
    let desc = descriptor_of(receiver, what, "a renderer")?;
    #[expect(
        unsafe_code,
        reason = "`descriptor_of` answers only a non-null descriptor, which \
                  outlives every instance, and the caller holds `receiver`"
    )]
    let Some(target) = (unsafe { &*desc }).renderer() else {
        return Ok(None);
    };
    #[expect(
        unsafe_code,
        reason = "the address came out of `ClassTable::set_render`, which \
                  `nvs-stdlib` calls only with a registered `Core` member's \
                  own address, and every one of those has this signature"
    )]
    let target: NvsFn = unsafe { std::mem::transmute::<*const u8, NvsFn>(target) };
    #[expect(
        unsafe_code,
        reason = "a renderer reads its receiver's slot alone, the one slot given"
    )]
    // SAFETY: `ClassTable::set_render` records only a `Core` member that takes
    // no argument past its receiver, so it reads exactly this one slot.
    let result = unsafe { crate::abi::call_unchecked(target, ctx, &[receiver]) };
    result.map(Some).map_err(|status| {
        debug_assert_ne!(status, OK, "call reports Err only for a non-OK status");
        Fault::Pending(status)
    })
}

/// Orders `left` against `right` through `rule:classes/comparable`'s
/// `compareTo`, whichever of the two conventions `left`'s class answers it
/// under — or `None` when it answers it under neither.
///
/// The one entry point for ordering two objects, because the two conventions
/// are the thing a caller must not have to choose between. A class a program
/// declares carries the member on its method table and is called through
/// [`call_method`], which transfers a reference per slot. A `Core` class
/// carries it on [`crate::ClassDesc::comparer`] instead, because a native
/// member is an `rule:errors/propagation` helper that **borrows** its
/// arguments — so this neither retains on the way in nor releases on the way
/// out, exactly as [`call_render`] does not. The `int` it answers with carries
/// the one reference either call's result does.
///
/// The descriptor is asked first: a `Core` class has no method row to find, and
/// no class carries both.
///
/// # Errors
///
/// [`descriptor_of`]'s engine faults, plus [`Fault::Pending`] when the
/// comparison itself throws.
pub fn call_compare_to(
    ctx: &mut Ctx,
    left: Value,
    right: Value,
    what: &str,
) -> Result<Option<OwnedValue>, Fault> {
    let desc = descriptor_of(left, what, crate::object::COMPARE_TO)?;
    #[expect(
        unsafe_code,
        reason = "`descriptor_of` answers only a non-null descriptor, which \
                  outlives every instance, and the caller holds `left`"
    )]
    let Some(target) = (unsafe { &*desc }).comparer() else {
        let verdict = call_method(ctx, left, crate::object::COMPARE_TO, &[right], what)?;
        #[expect(
            unsafe_code,
            reason = "a called method gives its caller one reference to its result"
        )]
        return Ok(verdict.map(|verdict| unsafe { OwnedValue::from_raw(verdict) }));
    };
    #[expect(
        unsafe_code,
        reason = "the address came out of `ClassTable::set_compare`, which \
                  `nvs-stdlib` calls only with a registered `Core` member's \
                  own address, and every one of those has this signature"
    )]
    let target: NvsFn = unsafe { std::mem::transmute::<*const u8, NvsFn>(target) };
    #[expect(
        unsafe_code,
        reason = "a comparer reads its receiver and one argument, the two slots given"
    )]
    // SAFETY: `ClassTable::set_compare` records only a `Core` `compareTo`,
    // whose slots are the receiver and the one value it compares against.
    let result = unsafe { crate::abi::call_unchecked(target, ctx, &[left, right]) };
    let verdict = result.map_err(|status| {
        debug_assert_ne!(status, OK, "call reports Err only for a non-OK status");
        Fault::Pending(status)
    })?;
    #[expect(
        unsafe_code,
        reason = "a member gives its caller one reference to its result"
    )]
    let verdict = unsafe { OwnedValue::from_raw(verdict) };
    Ok(Some(verdict))
}

crate::nvs_helper! {
    /// The floor of a compiled call of `Comparable::compareTo` — what
    /// [`crate::object::bodiless_floor`] names for it — and so what a `Core`
    /// receiver reaches, since its `compareTo` is native and never a method
    /// row.
    ///
    /// The call site transferred the receiver and the operand, as every
    /// late-bound call does, so this calls the native member under its own
    /// borrowing convention and then releases both.
    unsafe fn nvs_core_compare_to(ctx, args: [2]) {
        interface_floor(ctx, args, crate::object::COMPARE_TO, ClassDesc::comparer)
    }
}

crate::nvs_helper! {
    /// The floor of a compiled call of `Parses::format`, on
    /// [`nvs_core_compare_to()`]'s terms: a `Core` receiver's `format` is
    /// native, so the call finds no row and reaches this. It calls the
    /// native member borrowing the receiver, then releases the receiver the
    /// call transferred.
    unsafe fn nvs_core_format(ctx, args: [1]) {
        interface_floor(ctx, args, crate::object::FORMAT, ClassDesc::formatter)
    }
}

/// The two floors' one body: calls the native member `native` reads off the
/// receiver's descriptor with `args` borrowed, then releases every one of
/// `args`, which the late-bound call transferred to its callee.
///
/// A receiver whose descriptor carries no native member is the engine fault
/// [`crate::nvs_abstract_method`] reports. The checker lets no such call
/// compile, so it never reaches a behaving program.
fn interface_floor(
    ctx: &mut Ctx,
    args: &[Value],
    member: &str,
    native: fn(&ClassDesc) -> Option<*const u8>,
) -> Result<Value, Fault> {
    let target = args
        .first()
        .and_then(|receiver| descriptor_of(*receiver, "a bodiless method's floor", member).ok())
        .and_then(|desc| {
            #[expect(
                unsafe_code,
                reason = "`descriptor_of` answers only a non-null descriptor, which \
                          outlives every instance, and the receiver is released \
                          only below"
            )]
            native(unsafe { &*desc })
        });
    let result = match target {
        Some(target) => {
            #[expect(
                unsafe_code,
                reason = "the address came out of `ClassTable::set_compare` or \
                          `ClassTable::set_format`, which `nvs-stdlib` calls only with \
                          a registered `Core` member's own address, and every one of \
                          those has this signature"
            )]
            let target: NvsFn = unsafe { std::mem::transmute::<*const u8, NvsFn>(target) };
            #[expect(
                unsafe_code,
                reason = "the floor passes on the slots its own helper read, which match the \
                          native member's"
            )]
            // SAFETY: the floor helpers `nvs_core_compare_to` and
            // `nvs_core_format` read the same slots as the native `compareTo`
            // and `format` they forward to, so `args` covers what the target
            // reads.
            let result = unsafe { crate::abi::call_unchecked(target, ctx, args) };
            result.map_err(|status| {
                debug_assert_ne!(status, OK, "call reports Err only for a non-OK status");
                Fault::Pending(status)
            })
        }
        None => Err(crate::object::abstract_method_fault()),
    };
    for value in args {
        #[expect(
            unsafe_code,
            reason = "the late-bound call transferred each argument's reference to \
                      this callee, so this frame owes exactly one release for it"
        )]
        unsafe {
            value.release();
        }
    }
    result
}

/// Resumes the dying generator `receiver` into its unwind entry point, at the
/// address its class carries ([`crate::ClassDesc::unwind_entry`]).
///
/// Ownership is [`call_render`]'s rather than [`call_at`]'s, and for the same
/// reason stated the other way round: `gen#unwind` is the one *compiled*
/// method that **borrows** argument 0, because its caller is a release that
/// has no reference left to hand over. `nvs_ir::lower::generator`'s
/// `lower_generator_unwind` argues that inversion in full; here it means this
/// neither retains on the way in nor releases on the way out.
///
/// # Errors
///
/// [`Fault::Pending`] when a `finally` the unwind ran threw — which
/// [`crate::object::dismantle`] reports through the escalation ladder rather
/// than propagating, [`crate::Ctx::with_pending_set_aside`] owning why.
///
/// # Safety
///
/// `receiver` is a live generator, and `target` is the
/// [`crate::ClassDesc::unwind_entry`] of its own class.
#[expect(
    unsafe_code,
    reason = "a signature cannot say that the address is the receiver's own"
)]
pub(crate) unsafe fn call_unwind(
    ctx: &mut Ctx,
    receiver: Value,
    target: *const u8,
) -> Result<Value, Fault> {
    #[expect(
        unsafe_code,
        reason = "the address came out of a live descriptor's own method table, \
                  which `nvs-codegen` fills only with compiled functions of \
                  exactly this signature"
    )]
    let target: NvsFn = unsafe { std::mem::transmute::<*const u8, NvsFn>(target) };
    #[expect(
        unsafe_code,
        reason = "an unwind member reads its receiver's slot alone, the one slot given"
    )]
    // SAFETY: the unwind member takes no parameter, so the compiled function
    // reads only the receiver's slot.
    let result = unsafe { crate::abi::call_unchecked(target, ctx, &[receiver]) };
    result.map_err(|status| {
        debug_assert_ne!(status, OK, "call reports Err only for a non-OK status");
        Fault::Pending(status)
    })
}

/// `rule:testing/fixtures`'s
/// fixtures, built once and owned until the class they belong to is done with.
///
/// It exists to put the **ownership** of a built fixture in one place. A
/// fixture is a value the runner holds across many calls — every test of the
/// class borrows it, and a compiled callee releases its parameters — so
/// somebody has to hold exactly one reference per built value and drop it at
/// the end. That somebody is this type rather than the runner, because
/// `nvs-cli` forbids `unsafe` outright and a released [`Value`] has no safe
/// spelling.
///
/// The order values are built in is the *checker's*: `nvs_types::testing`
/// resolved each parameter to the fixture supplying it and refused a cycle
/// (`nvs_diagnostics::code::E_FIXTURE_CYCLE`), so a caller walking
/// dependencies before dependants always finds what [`Self::build`] asks for
/// already here.
///
/// **Built once here and copied into each test**, which is `rule:testing/fixtures`'s own bargain:
/// the expensive half runs once per class, and what a test is handed is
/// [`CrossedFixtures`] — its own graph copy, sharing no mutable state with
/// this set or with the test before it. A test that mutates what it was given
/// therefore mutates a copy, and `rule:testing/isolate-per-test`'s isolation holds over a fixture as it
/// does over a static.
///
/// **Memory:** one handle on the unit's class table, 16 bytes, freed with the
/// set.
#[derive(Debug, Default)]
pub struct Fixtures {
    built: Vec<(String, Value)>,
    /// The class table of the instances in `built`. An instance points at its
    /// class, and this set may be dropped after the context and the unit.
    classes: Option<crate::ErrorClass>,
}

impl Fixtures {
    /// An empty set — one class's worth, built as its tests are reached.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Calls the `static` fixture method compiled at `target`, with the
    /// already-built values `needs` names, and keeps the result under `name`.
    ///
    /// `receiver` is the **called class**, which is what a `static` method's
    /// slot 0 carries (`rule:statements/static-is-a-member-modifier`'s late static binding, [`Value::class_desc`]) —
    /// a caller that left it `null` would hand the body a descriptor of zero
    /// for any `static::` inside it.
    ///
    /// Each argument is **retained** on the way in, because a compiled Novis
    /// function releases its parameters ([`call_at`] reconciles the same way):
    /// this set keeps its own reference and hands the callee one of its own.
    /// The receiver slot is not one: a descriptor is not an Novis value and
    /// carries no reference at all.
    ///
    /// # Errors
    ///
    /// The status of the call — [`crate::THROWN`] for a fixture whose body
    /// threw, with its message on `ctx`, or [`crate::EXITED`] for one that
    /// called `exit`. Nothing is recorded for a call that failed, so a caller
    /// that reports and carries on is asking for a value that is not here
    /// rather than one that is half-built.
    ///
    /// # Safety
    ///
    /// `target` must be a compiled `static` method whose code stays placed for
    /// the call, and `receiver` the class value of a live descriptor that is
    /// its declaring class or a subclass. `needs` must name one fixture per
    /// declared parameter, in order, each built by a method that returns the
    /// parameter's type. No parameter is `inout`, because a slot holds the
    /// fixture's value and no reference to a variable. `ctx` must be armed for the unit `target` belongs to,
    /// and every call on one set must be for the same unit, because the set
    /// keeps one class table for all its values.
    #[expect(
        unsafe_code,
        reason = "what a compiled function's slots must have is the caller's obligation and \
                  cannot be expressed in the signature"
    )]
    pub unsafe fn build(
        &mut self,
        ctx: &mut Ctx,
        name: &str,
        target: NvsFn,
        receiver: Value,
        needs: &[String],
    ) -> Result<(), i32> {
        let Some(args) = self.values(needs) else {
            return Err(crate::abi::record_fault(
                ctx,
                Fault::fatal(format!(
                    "internal error: `{name}` was built before a fixture it declares"
                )),
            ));
        };
        #[expect(
            unsafe_code,
            reason = "every value here is one this set already owns a reference \
                      to, so each payload is live for the length of this call"
        )]
        unsafe {
            for arg in &args {
                arg.retain();
            }
        }
        let mut slots = Vec::with_capacity(args.len() + 1);
        slots.push(receiver);
        slots.extend_from_slice(&args);
        #[expect(
            unsafe_code,
            reason = "the caller guarantees that `needs` is the fixture's own parameter list, \
                      so `slots` is the receiver and one value of the declared type for each \
                      parameter; each argument was retained above for the callee to release"
        )]
        // SAFETY: as the reason says, and the caller vouches for `target`,
        // `receiver` and `ctx`.
        let value = unsafe { crate::abi::call_unchecked(target, ctx, &slots) }?;
        if self.classes.is_none() {
            self.classes = ctx.class_table();
        }
        self.built.push((name.to_owned(), value));
        Ok(())
    }

    /// The values `needs` names, in that order — the argument list a test
    /// method or a fixture is called with — or `None` when one has not been
    /// built, which is an internal inconsistency for a roster that came out of
    /// the same compile.
    ///
    /// The values are **borrowed**: this set keeps its references, and the
    /// call the caller makes retains its own.
    #[must_use]
    pub fn values(&self, needs: &[String]) -> Option<Vec<Value>> {
        needs
            .iter()
            .map(|name| {
                self.built
                    .iter()
                    .find(|(built, _)| built == name)
                    .map(|(_, value)| *value)
            })
            .collect()
    }
}

impl Drop for Fixtures {
    fn drop(&mut self) {
        #[expect(
            unsafe_code,
            reason = "this set holds exactly one reference per built value, \
                      handed over by the call that produced it, nothing else \
                      reads them after this, and `classes` keeps each \
                      instance's class until after this"
        )]
        unsafe {
            for (_, value) in self.built.drain(..) {
                value.release();
            }
        }
    }
}

/// `rule:testing/data-rows`'s
/// data row, materialized into the values one call takes.
///
/// It sits beside [`Fixtures`] for that type's own reason: a row's `string` is
/// a fresh allocation somebody has to release, `nvs-cli` forbids `unsafe`
/// outright, and a released [`Value`] has no safe spelling. So the runner asks
/// for a constant by the shape the checker folded it to and is handed back a
/// [`Value`] it may pass but never owns.
///
/// Where `Fixtures` is a **per-class** owner, this is a **per-call** one, and
/// that is `rule:testing/data-rows`'s own rule rather than a convenience: each row is its own case,
/// so its values are built where the call is made and released when it
/// returns, and no two cases ever share one. A row holds only the constants
/// `nvs_types::defaults::literal_default` folds — the scalars and a
/// `string` — which is why there is one method per shape and no general
/// [`Value`] way in: the one reference each carries is this type's, and a
/// caller that could hand one over could hand over a second.
///
/// The values are **borrowed** by the call, exactly as a built fixture is:
/// [`call_at`] retains what it passes, so the callee releases its own
/// reference and this set still holds the one it made.
#[derive(Debug, Default)]
pub struct RowValues {
    built: Vec<Value>,
}

impl RowValues {
    /// An empty row — one call's worth, filled as the argument list is built.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `nvs_types::ConstArg::Bool`.
    pub fn bool(&mut self, value: bool) -> Value {
        self.keep(Value::bool(value))
    }

    /// `nvs_types::ConstArg::Int`.
    pub fn int(&mut self, value: i64) -> Value {
        self.keep(Value::int(value))
    }

    /// `nvs_types::ConstArg::Uint`.
    pub fn uint(&mut self, value: u64) -> Value {
        self.keep(Value::uint(value))
    }

    /// `nvs_types::ConstArg::Float`.
    pub fn float(&mut self, value: f64) -> Value {
        self.keep(Value::float(value))
    }

    /// `nvs_types::ConstArg::Str`, already cooked by the checker. Each call
    /// makes one fresh allocation.
    pub fn str(&mut self, text: &str) -> Value {
        self.keep(Value::text(text))
    }

    /// Records the one reference `value` carries and hands back a borrow of
    /// it — the single place this set takes ownership, so the count it keeps
    /// and the count [`Drop`] releases cannot disagree.
    fn keep(&mut self, value: Value) -> Value {
        self.built.push(value);
        value
    }
}

impl Drop for RowValues {
    fn drop(&mut self) {
        #[expect(
            unsafe_code,
            reason = "this row holds exactly one reference per materialized                       value, made here, and the call that borrowed them has                       returned"
        )]
        unsafe {
            for value in self.built.drain(..) {
                value.release();
            }
        }
    }
}

/// `rule:testing/property-testing`'s generated inputs, built into the values one call of a
/// `#[Property]` method takes.
///
/// It is [`RowValues`]' shape over a richer source, and it is here for that type's reason: each
/// value carries one reference somebody has to release, `nvs-cli` forbids `unsafe`, and a
/// released [`Value`] has no safe spelling. It is a **per-call** owner too: one call's inputs
/// are built just before the call and released when this set is dropped after it.
///
/// Values are built **bottom up** and named by [`Input`] handles rather than by [`Value`]s, so
/// a list, shape or constructor call can only be built from values this set made and still
/// owns. Each composite retains its parts, so the set holds exactly one reference per value it
/// built, whether or not that value is also inside another one.
///
/// A `tainted` string or `bytes` is built as a plain one: the qualifier is checked at compile
/// time and erased (`rule:security/tainted-qualifier`), so no value carries it.
///
/// **Memory:** one [`Value`] per generated value of the call in flight, plus a `Vec` slot each,
/// all freed when the call has returned. `nvs_types::property::generate` bounds the count. An
/// instance also has one handle on its class table, 16 bytes, freed with the set.
#[derive(Debug, Default)]
pub struct InputValues {
    built: Vec<Value>,
    /// The class tables of the instances in `built`. An instance points at its class, and the
    /// context that made it may be dropped before this set.
    classes: Vec<crate::ErrorClass>,
}

/// One value an [`InputValues`] built, by its place in that set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input(usize);

impl InputValues {
    /// An empty set: one call's worth, filled as the inputs are built.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The value `input` names, borrowed from this set. `null` for a handle this set did not
    /// make.
    #[must_use]
    pub fn get(&self, input: Input) -> Value {
        self.built.get(input.0).copied().unwrap_or_else(Value::null)
    }

    /// `null`.
    pub fn null(&mut self) -> Input {
        self.keep(Value::null())
    }

    /// A `bool`.
    pub fn bool(&mut self, value: bool) -> Input {
        self.keep(Value::bool(value))
    }

    /// An `int`.
    pub fn int(&mut self, value: i64) -> Input {
        self.keep(Value::int(value))
    }

    /// A `uint`.
    pub fn uint(&mut self, value: u64) -> Input {
        self.keep(Value::uint(value))
    }

    /// A `float`.
    pub fn float(&mut self, value: f64) -> Input {
        self.keep(Value::float(value))
    }

    /// A `decimal` read from its digits, such as `-12.5`, or `None` where `digits` is not an
    /// exact decimal literal.
    pub fn decimal(&mut self, digits: &str) -> Option<Input> {
        let value = crate::decimal::Decimal::parse(digits)?;
        Some(self.keep(Value::decimal(value)))
    }

    /// A `string`, `tainted` or not. Each call makes one fresh allocation.
    pub fn str(&mut self, text: &str) -> Input {
        self.keep(Value::text(text))
    }

    /// A `bytes` value, `tainted` or not. Each call makes one fresh allocation.
    pub fn bytes(&mut self, raw: &[u8]) -> Input {
        self.keep(Value::bytes(crate::string::NvsStr::new(raw)))
    }

    /// A case of an `int`-backed enum, by its backing value.
    pub fn enum_int(&mut self, value: i64) -> Input {
        self.keep(Value::enum_int(value))
    }

    /// A case of a `uint`-backed enum, by its backing value.
    pub fn enum_uint(&mut self, value: u64) -> Input {
        self.keep(Value::enum_uint(value))
    }

    /// An `array<T>` of `items`, in order, keyed from `0`. Each item is retained.
    pub fn list(&mut self, items: &[Input]) -> Input {
        let mut array = crate::array::NvsArray::with_capacity(items.len());
        for item in items {
            array.append(self.retained(*item));
        }
        self.keep(Value::array(array))
    }

    /// An instance of the anonymous-object class `label`, each of `fields` written to the slot
    /// of its name and every other slot left unwritten, as an absent optional field is. Each
    /// value is retained.
    ///
    /// `None` where the running program has no shape class `label`, or the class has no slot
    /// for one of the names ([`Ctx::new_shape`]).
    pub fn shape(&mut self, ctx: &Ctx, label: &str, fields: &[(&str, Input)]) -> Option<Input> {
        let fields: Vec<(String, Value)> = fields
            .iter()
            .map(|(name, input)| ((*name).to_owned(), self.retained(*input)))
            .collect();
        let shape = ctx.new_shape(label, fields)?;
        self.classes.extend(ctx.class_table());
        Some(self.keep(shape))
    }

    /// `new <class>(...args)`, so the constructor runs as `new` runs it, from outside every
    /// class. The arguments are borrowed by the call.
    ///
    /// # Errors
    ///
    /// `None` where the running program declares no class `class`. `Some(status)` where the
    /// constructor failed, with what it threw left on `ctx` as any failed call leaves it.
    pub fn object(
        &mut self,
        ctx: &mut Ctx,
        class: &str,
        args: &[Input],
    ) -> Result<Input, Option<i32>> {
        let desc = ctx.class_desc(class).ok_or(None)?;
        let args: Vec<Value> = args.iter().map(|input| self.get(*input)).collect();
        #[expect(
            unsafe_code,
            reason = "`Ctx::class_desc` returns a descriptor of the program's table or of \
                      `Core`'s, which is never freed. `self.classes` keeps the program's \
                      table below, so the class outlives the instance too. Each argument \
                      is a value this set keeps live"
        )]
        let built = unsafe { construct_erased_from(ctx, desc, &args, None) };
        match built {
            Ok(object) => {
                self.classes.extend(ctx.class_table());
                Ok(self.keep(object))
            }
            Err(fault) => Err(Some(crate::abi::record_fault(ctx, fault))),
        }
    }

    /// A second reference to the value `input` names, for a composite to take over.
    fn retained(&self, input: Input) -> Value {
        let value = self.get(input);
        #[expect(
            unsafe_code,
            reason = "this set holds a reference to the value for its whole life, so the \
                      payload is live while a second one is taken"
        )]
        unsafe {
            value.retain();
        }
        value
    }

    /// Records the one reference `value` carries and names it: the single place this set takes
    /// ownership, so the count it keeps and the count [`Drop`] releases cannot disagree.
    fn keep(&mut self, value: Value) -> Input {
        self.built.push(value);
        Input(self.built.len() - 1)
    }
}

impl Drop for InputValues {
    fn drop(&mut self) {
        #[expect(
            unsafe_code,
            reason = "this set holds exactly one reference per value it built, the call \
                      that borrowed them has returned, and `classes` keeps each \
                      instance's class until after this"
        )]
        unsafe {
            for value in self.built.drain(..) {
                value.release();
            }
        }
    }
}

/// One test isolate's own copies of the fixtures it asked for — `rule:testing/fixtures`'s
/// "built once in the parent, copied into each test", which is
/// `rule:classes/graph-copy`'s graph copy and nothing else.
///
/// It is [`RowValues`]'s shape over a different source, and it is here for that
/// type's reason: the copy carries one reference each and somebody has to
/// release it once the call has returned, which `nvs-cli` cannot spell. Where
/// `Fixtures` is the **per-class** owner, this is the **per-test** one, and
/// that split is `rule:testing/isolate-per-test` rather than a convenience — the set outlives the class's
/// last test, a copy does not outlive the isolate it was made for.
///
/// A copy points at the classes of the program and does not keep their table
/// alive. So the compiled unit must outlive the set. The test runner's isolate
/// takes the set by value and borrows the unit for its whole run.
///
/// The copy is made on the **parent's** stack, before the isolate exists, and
/// is moved into it. That is the same ordering `nvs_host::Isolate::start`
/// gives its argument, and for the same reason `rule:security/arena-is-an-ownership-root` gives: an arena is
/// an ownership root and not an address range, so where the walk runs decides
/// nothing and who releases the result decides everything.
#[derive(Debug, Default)]
pub struct CrossedFixtures {
    built: Vec<Value>,
}

impl CrossedFixtures {
    /// Copies the values `needs` names out of `from`, in that order.
    ///
    /// `None` when one of them was never built, which is the same internal
    /// inconsistency [`Fixtures::values`] answers `None` for.
    ///
    /// # Errors
    ///
    /// [`crate::GraphError`] naming the fixture value that has no meaning on
    /// the other side — a callable, or an object holding a host handle. That is
    /// the **parent's** fault in `nvs_host::Isolate`'s own sense: the value was
    /// built before any test isolate existed, so nothing has run yet and the
    /// caller reports it against the test that asked for it.
    pub fn copy(
        from: &Fixtures,
        needs: &[String],
        receiving: &crate::Receiving<'_>,
    ) -> Option<Result<Self, crate::GraphError>> {
        let borrowed = from.values(needs)?;
        let mut built = Vec::with_capacity(borrowed.len());
        for value in borrowed {
            #[expect(
                unsafe_code,
                reason = "`from` holds a reference to each of these for the whole \
                          of this call, so the retain the walk then consumes is \
                          made against a live payload — and the source is left \
                          with the one it started with, which is what keeps the \
                          copy a copy rather than an adoption"
            )]
            unsafe {
                value.retain();
            }
            match crate::graph::copy_graph_to(value, receiving) {
                Ok(crossed) => built.push(crossed),
                // Whatever crossed already is this type's, so the partial copy
                // is dropped rather than leaked: `built` is moved into a `Self`
                // that releases it.
                Err(refused) => {
                    drop(Self { built });
                    return Some(Err(refused));
                }
            }
        }
        Some(Ok(Self { built }))
    }

    /// The values `needs` names out of `from`, each as [`crate::graph::encode`]'s
    /// bytes, in that order: the half of [`Self::copy`] that runs on the
    /// parent's core when the test runs on another one.
    ///
    /// `None` and the error mean what they mean for [`Self::copy`]. The source
    /// keeps the reference it started with.
    ///
    /// # Errors
    ///
    /// [`crate::GraphError`] naming the value that cannot cross.
    pub fn encode(
        from: &Fixtures,
        needs: &[String],
    ) -> Option<Result<Vec<Vec<u8>>, crate::GraphError>> {
        let borrowed = from.values(needs)?;
        let mut encoded = Vec::with_capacity(borrowed.len());
        for value in borrowed {
            #[expect(
                unsafe_code,
                reason = "`from` holds a reference to each of these for the whole \
                          of this call, so the retain the encode then consumes is \
                          made against a live payload, and the source is left \
                          with the one it started with"
            )]
            unsafe {
                value.retain();
            }
            match crate::graph::encode(value) {
                Ok(bytes) => encoded.push(bytes),
                Err(refused) => return Some(Err(refused)),
            }
        }
        Some(Ok(encoded))
    }

    /// [`Self::encode`]'s bytes read back into this thread's arena, against
    /// `receiving`, the context the test runs under ([`crate::Ctx::receiving`]):
    /// the half of [`Self::copy`] that runs on the core the test runs on.
    ///
    /// # Errors
    ///
    /// [`crate::GraphError`] for bytes that name a class `receiving` does not
    /// hold. What decoded before it is released.
    pub fn decode(
        encoded: &[Vec<u8>],
        receiving: &crate::Receiving<'_>,
    ) -> Result<Self, crate::GraphError> {
        let mut built = Vec::with_capacity(encoded.len());
        for bytes in encoded {
            match crate::graph::decode(bytes, receiving) {
                Ok(value) => built.push(value),
                Err(refused) => {
                    drop(Self { built });
                    return Err(refused);
                }
            }
        }
        Ok(Self { built })
    }

    /// The copies, in the order `needs` named them — **borrowed**, exactly as
    /// [`Fixtures::values`] is: the call retains its own.
    #[must_use]
    pub fn values(&self) -> &[Value] {
        &self.built
    }
}

impl Drop for CrossedFixtures {
    fn drop(&mut self) {
        #[expect(
            unsafe_code,
            reason = "this set holds exactly one reference per copy, made by \
                      `copy` or by `decode`, and the call that borrowed them has \
                      returned. The unit that has the copies' classes outlives \
                      the set, as the type's documentation says"
        )]
        unsafe {
            for value in self.built.drain(..) {
                value.release();
            }
        }
    }
}

/// What [`construct_and_call`] calls once the test method has returned: the
/// context, the instance (borrowed) and the method's status.
pub type AfterTest<'a> = dyn FnMut(&mut Ctx, Value, Result<(), i32>) + 'a;

/// `rule:testing/runner-is-strict`'s
/// one test: a fresh instance of `class`, its `method` called on that instance
/// with `args` — `rule:testing/fixtures`'s fixtures, in the order the checker resolved them — then
/// `after`, and the instance released.
///
/// `after` is `rule:testing/after-each-test`'s seam: it receives the instance,
/// borrowed, and the method's status, with any message still on `ctx`, and
/// runs before the instance is released, so an `#[AfterEachTest]` hook runs on
/// the object its test ran on ([`call_hook`]). It runs only when the method was
/// called: a constructor that threw left no object to clean up after.
///
/// **One instance per call** is the whole of what a runner buys from this
/// entry point — `rule:testing/isolate-per-test`'s isolation begins at "no test observes another's
/// receiver", and an instance shared across two methods would lose that before
/// the isolates that finish it exist. The constructor is `rule:testing/constructor-is-setup`'s `setUp` and is
/// run where the class declares one; a class that declares none carries no
/// `constructor` row at all (`nvs_ir` lowers such a `new` with no target), so
/// the allocation and its armed defaults are the whole of construction.
///
/// The status is answered rather than a [`Fault`], because there is no helper
/// frame around this call to translate one: the runner is the outermost caller
/// and `ctx` is where the detail is left, exactly as [`crate::abi::call`]
/// leaves it for `nvs run`.
///
/// # Errors
///
/// The status of whichever call failed, with its message on `ctx`:
///
/// - [`crate::THROWN`] when the constructor or the method threw, which is the
///   test failing — a failed assertion arrives here as `rule:testing/failure-ledger`'s
///   `Core\Test\Failure` like any other throw;
/// - [`crate::THROWN`] for a constructor that declares parameters, which
///   nothing supplies: `rule:testing/constructor-is-setup` makes the constructor `setUp` and
///   `rule:testing/fixtures` injects into
///   the *test method's* parameters, so there is no roster a constructor
///   argument could come out of. A throw rather than a [`crate::FATAL`]: it is
///   a limit of this runner, so the suite reports that test and carries on;
/// - [`crate::FATAL`] when the class declares no such method, which is an
///   internal inconsistency for a roster that came out of the same compile;
/// - [`crate::EXITED`] when the test called `exit`.
///
/// # Safety
///
/// `class` must refer to a live descriptor whose method table `nvs-codegen`
/// has already filled, and which outlives every reference to the instance: a
/// test may keep `$this` in a static of `ctx`. Each entry of `args` is a live
/// value of the type that the parameter of `method` at its position declares,
/// and none is `inout`.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor and the types of the \
              arguments, which no signature can express"
)]
pub unsafe fn construct_and_call(
    ctx: &mut Ctx,
    class: *const ClassDesc,
    method: &str,
    args: &[Value],
    after: &mut AfterTest<'_>,
) -> Result<(), i32> {
    #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
    let desc = unsafe { &*class };
    // Checked **before** anything is constructed rather than trusted from the
    // roster: the checker resolved one fixture per declared parameter, so a
    // disagreement is an internal inconsistency, and a call made at the wrong
    // arity reads slots the callee's frame does not own. Ahead of construction
    // because a bail-out after it would abandon the instance.
    if let Some(row) = desc.method_row(method)
        && usize::try_from(row.arity).unwrap_or(usize::MAX) != args.len()
    {
        return Err(crate::abi::record_fault(
            ctx,
            Fault::fatal(format!(
                "internal error: `{}`'s `{method}()` declares {} parameter(s) and the test \
                 runner supplied {}",
                desc.name(),
                row.arity,
                args.len()
            )),
        ));
    }
    let receiver = match desc.method_row(crate::object::CONSTRUCTOR) {
        Some(row) if row.arity > 0 => {
            return Err(crate::abi::record_fault(
                ctx,
                Fault::thrown(format!(
                    "`{}`'s constructor declares {} parameter(s), and the test runner gives \
                     it none. The constructor is the test's set-up, and fixtures go into the \
                     parameters of each test method",
                    desc.name(),
                    row.arity
                )),
            ));
        }
        Some(_) =>
        {
            #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
            match unsafe { crate::object::construct(ctx, class, &[]) } {
                Ok(value) => value,
                Err(fault) => return Err(crate::abi::record_fault(ctx, fault)),
            }
        }
        // No `constructor` row at all: `rule:classes/definite-property-initialization` gives such a class nothing
        // to run, so the allocation with its armed defaults *is* the instance.
        None => {
            #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
            let object = unsafe { NvsObj::new(class) };
            Value::object(object)
        }
    };

    #[expect(
        unsafe_code,
        reason = "this frame keeps its own reference to the receiver over the call, and \
                  the caller gives live arguments of the types the method declares"
    )]
    let outcome = unsafe { call_typed_method(ctx, receiver, method, args, "the test runner") };
    let called = !matches!(outcome, Ok(None));
    let status = test_status(ctx, desc, method, outcome);
    if called {
        after(ctx, receiver, status);
    }
    #[expect(
        unsafe_code,
        reason = "this frame holds the one reference construction handed it; \
                  `call_typed_method` retained its own for the callee to release"
    )]
    unsafe {
        receiver.release();
    }
    status
}

/// The status of a test method's call, its returned value released.
fn test_status(
    ctx: &mut Ctx,
    desc: &ClassDesc,
    method: &str,
    outcome: Result<Option<Value>, Fault>,
) -> Result<(), i32> {
    match outcome {
        // A `#[Test]` method returns `void` (`code::E_TEST_METHOD_SHAPE`), so
        // the value is `null` — released anyway rather than trusting that
        // check from here, this being the runtime and not the checker.
        Ok(Some(value)) => {
            #[expect(
                unsafe_code,
                reason = "a returned value is a fresh reference this frame owns \
                          and nothing else will read"
            )]
            unsafe {
                value.release();
            }
            Ok(())
        }
        Ok(None) => Err(crate::abi::record_fault(
            ctx,
            Fault::fatal(format!(
                "internal error: `{}` declares no `{method}()` for the test runner to call",
                desc.name()
            )),
        )),
        Err(fault) => Err(crate::abi::record_fault(ctx, fault)),
    }
}

/// Calls the hook `method` on `receiver` with `argument`, if any —
/// `rule:testing/after-each-test`'s call, made from inside
/// [`construct_and_call`]'s `after`.
///
/// `receiver` is borrowed, and `argument` is released when this returns.
/// [`call_method`] compares the hook's declaration with `argument`, so nothing
/// about the types is the caller's to promise.
///
/// # Errors
///
/// The hook's status, with its message left on `ctx`, and [`crate::FATAL`]
/// when the class declares no such method.
pub fn call_hook(
    ctx: &mut Ctx,
    receiver: Value,
    method: &str,
    argument: Option<OwnedValue>,
) -> Result<(), i32> {
    let args: Vec<Value> = argument.iter().map(OwnedValue::get).collect();
    let outcome = call_method(ctx, receiver, method, &args, "the test runner");
    drop(argument);
    match outcome {
        Ok(Some(value)) => {
            #[expect(
                unsafe_code,
                reason = "a returned value is a fresh reference this frame owns \
                          and nothing else will read"
            )]
            unsafe {
                value.release();
            }
            Ok(())
        }
        Ok(None) => Err(crate::abi::record_fault(
            ctx,
            Fault::fatal(format!(
                "internal error: the test hook `{method}()` is not declared on its class"
            )),
        )),
        Err(fault) => Err(crate::abi::record_fault(ctx, fault)),
    }
}

/// Calls the member at the address `target` on `receiver`, with `args` past the
/// receiver, returning whatever it produced.
///
/// # Safety
///
/// [`call_slots`]'s, over `receiver` and then `args`.
///
/// # Errors
///
/// [`Fault::Pending`] when the member throws, carrying that call's own status
/// so the exception reaches the request unchanged.
#[expect(unsafe_code, reason = "a signature cannot say what the address reads")]
pub(crate) unsafe fn call_at(
    ctx: &mut Ctx,
    receiver: Value,
    target: *const u8,
    args: &[Value],
) -> Result<Value, Fault> {
    // Up to `MAX_INLINE_ARGS` arguments sit in this frame, so the call
    // allocates nothing. Only a longer list takes a heap vector.
    let mut inline = [Value::null(); MAX_INLINE_ARGS + 1];
    let mut spilled;
    let slots: &mut [Value] = if let Some(room) = inline.get_mut(..=args.len()) {
        room
    } else {
        spilled = vec![Value::null(); args.len() + 1];
        &mut spilled
    };
    slots[0] = receiver;
    slots[1..].copy_from_slice(args);
    #[expect(unsafe_code, reason = "forwarding the caller's own contract")]
    unsafe {
        call_slots(ctx, target, slots)
    }
}

/// [`call_at`] over slots already built: the receiver first, then the
/// arguments. Each slot is retained here and released by the callee.
///
/// # Safety
///
/// - `target` is the address of an [`NvsFn`] that releases each slot it is
///   given. A row of a live [`ClassDesc`] has only such addresses: `nvs-codegen`
///   writes compiled methods and hooks, and `nvs-stdlib` writes the members of
///   its cursors and of its test doubles, which release their slots too.
/// - `slots` has as many entries as that function reads, and each is a live
///   value of the type the function reads at its position.
#[expect(unsafe_code, reason = "a signature cannot say what the address reads")]
unsafe fn call_slots(ctx: &mut Ctx, target: *const u8, slots: &[Value]) -> Result<Value, Fault> {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees that the address is a function of exactly \
                  this signature"
    )]
    let target: NvsFn = unsafe { std::mem::transmute::<*const u8, NvsFn>(target) };
    #[expect(unsafe_code, reason = "the caller guarantees that every slot is live")]
    unsafe {
        for slot in slots {
            slot.retain();
        }
    }

    #[expect(
        unsafe_code,
        reason = "the caller guarantees that the function reads no more slots than these"
    )]
    // SAFETY: the count and the types of the slots are this function's own
    // contract, which its caller keeps.
    let result = unsafe { crate::abi::call_unchecked(target, ctx, slots) };
    result.map_err(|status| {
        debug_assert_ne!(status, OK, "call reports Err only for a non-OK status");
        Fault::Pending(status)
    })
}

crate::nvs_helper! {
    /// `nvs_ir::Helper::CallErasedMethod` — compiled code's own way into
    /// [`call_erased_method`], which is `rule:types/erased-member-access`'s deferral for a call.
    ///
    /// `args[0]` is the receiver, still **tagged**: nothing proved it holds an
    /// object, so the test is made below rather than here. `args[1]` is the
    /// member name, an immortal `string` constant in the calling unit's data
    /// section rather than an allocation per call. `args[2]` is **one array**
    /// holding every argument in written order, which is why this is a
    /// fixed-arity helper at all: a site's own count is not the fact the call
    /// turns on — a `...` argument's count is its subject's own length, and
    /// what the arguments are judged against is a callee chosen when this
    /// runs. `nvs_ir::Helper::CallCallableArray` is the same shape for the same
    /// reason.
    ///
    /// The entries are **borrowed** from an array the caller owns for the
    /// length of this call, exactly as [`crate::callable::nvs_call_callable_array()`]'s
    /// are; [`call_at`] retains each one it actually passes.
    fn nvs_call_erased_method(ctx, args: [3]) {
        let name = args[1]
            .as_text()
            .ok_or_else(|| crate::helpers::wrong_tag("nvs_call_erased_method", crate::Tag::Str, args[1]))?;
        let array = args[2].array_ptr().ok_or_else(|| {
            crate::helpers::wrong_tag("nvs_call_erased_method", crate::Tag::Array, args[2])
        })?;
        // The caller's reference is the caller's, and the entries are read
        // without taking it over.
        let receiver = args[0];
        #[expect(
            unsafe_code,
            reason = "a Tag::Array argument is a live array that the caller keeps a \
                      reference to for this call. The compiled site made it for the \
                      call alone, so nothing writes it before the call returns"
        )]
        unsafe {
            with_array_entries(array, |entries| {
                call_erased_method(ctx, receiver, name, entries)
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClassTable, ErrorClass};
    use std::sync::{Arc, Weak};

    /// A fixture body: a fresh instance of the called class in slot 0.
    #[expect(
        unsafe_code,
        reason = "the call hands this slot 0 and a place for the result"
    )]
    unsafe extern "C" fn fresh(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        #[expect(
            unsafe_code,
            reason = "slot 0 is the class value the test gives, and `out` is the caller's"
        )]
        unsafe {
            let class = (*args).as_class_desc().expect("slot 0 is the called class");
            out.write(Value::object(NvsObj::new(class)));
        }
        OK
    }

    /// A context armed with a table of one class, and a weak handle that says
    /// whether anything still keeps the table.
    fn armed() -> (Ctx, Weak<ClassTable>) {
        let mut table = ClassTable::new();
        let id = table.define("Spot", &["x"], &[]);
        let table = Arc::new(table);
        let kept = Arc::downgrade(&table);
        let mut ctx = Ctx::buffered();
        ctx.set_runtime_error_class(ErrorClass::new(table, id));
        (ctx, kept)
    }

    /// A call by name reads the whole argument list, so a list longer than the
    /// stack array is counted against the memory limit before it is copied.
    #[test]
    #[cfg_attr(miri, ignore = "it reads 1,048,576 entries many times")]
    fn a_long_argument_list_of_a_call_by_name_stops_at_the_memory_limit() {
        let mut long = crate::NvsArray::new();
        for value in 0..1_i64 << 20 {
            long.append(Value::int(value));
        }
        let long = crate::OwnedValue::from(long);
        let name = crate::OwnedValue::text("draw");
        let mut most = 0;
        for limit in (1..=16).map(|step: usize| step << 20) {
            let mut ctx = Ctx::buffered();
            ctx.set_memory_limit(limit);
            let called = crate::call(
                nvs_call_erased_method::HELPER,
                &mut ctx,
                &[Value::int(1), name.get(), long.get()],
            );
            assert!(called.is_err(), "an `int` has no method");
            most = most.max(ctx.memory_peak().saturating_sub(limit));
        }
        assert!(most < 256 << 10, "bytes past the limit: {most}");
    }

    #[test]
    fn a_fixture_set_keeps_the_class_table_of_its_instances() {
        let (mut ctx, kept) = armed();
        let class = ctx.class_desc("Spot").expect("the table declares it");
        let mut fixtures = Fixtures::new();
        #[expect(
            unsafe_code,
            reason = "`fresh` reads slot 0 alone, and the context keeps the class for the call"
        )]
        let built =
            unsafe { fixtures.build(&mut ctx, "spot", fresh, Value::class_desc(class), &[]) };
        assert_eq!(built, Ok(()));
        drop(ctx);
        assert!(
            kept.upgrade().is_some(),
            "the instance still points at its class"
        );
        drop(fixtures);
        assert!(kept.upgrade().is_none(), "the set was the last owner");
    }

    #[test]
    fn a_set_of_generated_inputs_keeps_the_class_table_of_its_instances() {
        let (mut ctx, kept) = armed();
        let mut inputs = InputValues::new();
        let built = inputs.object(&mut ctx, "Spot", &[]);
        assert!(built.is_ok(), "{built:?}");
        drop(ctx);
        assert!(
            kept.upgrade().is_some(),
            "the instance still points at its class"
        );
        drop(inputs);
        assert!(kept.upgrade().is_none(), "the set was the last owner");
    }
}
