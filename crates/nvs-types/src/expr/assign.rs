//! Where a value must fit a declared type: `rule:types/unions-and-mixed`'s assignability
//! relation, and the three positions that apply it.
//!
//! [`is_assignable`] is the relation itself, and the one place `rule:types/unions-and-mixed`'s
//! table is written down. It carries two amendments: every class or shape type is
//! `<: object` (`rule:types/object-top`), and a shape target is checked
//! structurally by width subtyping plus ordinary field assignability
//! (`rule:types/shape-type`, [`shape_satisfied`]) rather than nominally — Novis's
//! one deliberate exception to otherwise fully nominal typing. **`array<T>` is
//! covariant in its element type**, and it is the only generic name in the
//! language that is;
//! [`is_assignable`]'s own doc comment owns that rule and why `rule:types/arrays`'s
//! copy-on-write value semantics make it sound where an aliasing language
//! could not. A qualifier widens but never narrows across it — see
//! [`super::quals`]. `rule:types/single-value-types` adds the last amendment: a single-value type, an
//! enum-case type, and any union of them widen to their base for free, which
//! [`is_assignable`] answers by one recursion through
//! [`TypeInterner::single_value_base`] rather than by four table rows of its own.
//! `rule:types/callable-signature` adds the last, and the first relation here
//! that is not invariant: a written signature satisfies bare `callable`, and
//! two signatures compare by `rule:types/callable-arity`'s prefix match with
//! `rule:types/callable-variance`'s contravariant parameters and covariant
//! return.
//!
//! The positions are [`check_assign`] (`$x = e`, and the reads a target is
//! made of), [`check_compound_assign`] (`$x ⊕= e`, typed as the `$x = $x ⊕ e`
//! it means) and [`check_return`].
//!
//! Part of [`super`]'s one expression checker, split across this directory so
//! a session editing one rule does not carry the rest in context. Every item
//! moved here unchanged; an item is `pub(crate)` where it reaches across these
//! modules, which is the reach it had when `expr` was a single file.

use super::*;

/// Whether a value of type `from` may be used where `to` is declared —
/// `to == mixed` always accepts; `from == mixed` never implicitly satisfies
/// a non-`mixed` target (`rule:types/unions-and-mixed`: "`mixed` never absorbs implicitly in
/// the other direction"); otherwise `from` must equal `to`, or `to` must be
/// a union `from` is (or, if `from` is itself a union, every member is) a
/// member of. `rule:types/object-top` amends this with real `object` subtyping (every
/// class or shape is `<: object`), and `rule:types/shape-type` with a shape target's structural
/// check (see [`shape_satisfied`]) — two amendments to
/// `rule:types/unions-and-mixed`'s table, needing `graph`/`signatures` only to resolve a
/// class receiver's own property types against a shape target. `rule:security/taint-propagation`
/// and `rule:security/secret-propagation` add one more: a same-base `string`/`bytes` value widens
/// freely on its `tainted`/`secret` axes (see the qualifier check just above
/// [`shape_satisfied`]'s call), never narrows. `rule:types/single-value-types` adds the last:
/// `"a" → string`, `Mode::Read → Mode`, and each of those over a union, are
/// free — see the widening step below for why one recursion states all four
/// rows and why the reverse direction needs no rule to refuse it. `rule:types/conversion`'s own amendment is the last: `int`/`uint` widen into a `float`
/// position, that being the one implicit conversion the language has, and a
/// union source is therefore satisfied member-wise against any target —
/// which is how `rule:types/arithmetic`'s `int|float` quotient reaches a
/// declared `float`.
///
/// Takes the interner by `&mut` for that one step: asking whether `from`
/// widens to `to` means naming the type it widens *to*, and naming a type in
/// this crate is interning it. Every caller already holds `Env::interner`
/// mutably, so no call site changes shape.
#[must_use]
pub(crate) fn is_assignable(
    from: TypeId,
    to: TypeId,
    interner: &mut TypeInterner,
    graph: &ClassGraph,
    signatures: &SignatureTable,
) -> bool {
    // A `void` call has no value, so not even `mixed` takes one. Only here,
    // where a value is stored: a callable signature's return compares through
    // [`assignable`], where a `void` callback still fills a `mixed` return.
    if from != to && matches!(interner.get(from), Ty::Void) {
        return false;
    }
    assignable(from, to, Widening::Converts, interner, graph, signatures)
}

/// Whether the `int`/`uint` → `float` row of [`is_assignable`] applies.
///
/// The row is a conversion: lowering turns the `int` into a `float` where it
/// is stored. That works for a value that is copied into the position, and it
/// does not work for the field of a shape value or object that already exists,
/// because that value is shared and its field keeps the representation it was
/// built with. [`shape_satisfied`] compares fields with [`Widening::InPlace`],
/// at every depth of the field type, so a `{ w: int }` value never satisfies
/// `{ w: float }`, `{ w: ?float }` or `{ w: array<float> }`. An array's elements are
/// compared the same way, for the same reason: the elements of an array that
/// already exists keep the representation they were stored with, so an
/// `array<int>` never satisfies `array<float>`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Widening {
    /// The value is converted where it is stored, so `int` fills a `float`.
    Converts,
    /// The value is read where it is, so `int` does not fill a `float`.
    InPlace,
}

/// Marks `value` for conversion to `float` where it is stored, when a storing
/// position accepted it at `to` only through [`is_assignable`]'s `int`/`uint`
/// → `float` row inside a union.
///
/// That is a `to` that is a union naming `float`, and a value whose integer
/// type the union does not name: `3` at `?float` or `float|string`, or a
/// `?int` at `?float`. Such a union erases to a tagged value, so `nvs-ir`
/// cannot tell from the representation that the integer must become a
/// `float`. It reads the mark instead
/// ([`crate::expr_table::ExprTypeTable::widens_to_float`]). A union source
/// converts by its run-time tag, so it is marked only when the target names
/// neither of its integer members: the conversion applies to both tags. A
/// plain `float` target is not marked, because its erased type already
/// converts.
///
/// Called by every position that stores a value at a declared type, after
/// that position has accepted it.
pub(crate) fn note_float_widening(value: &Expr, from: TypeId, to: TypeId, env: &mut Env<'_>) {
    note_float_widening_at(value.unparenthesized().span, from, to, env);
}

/// `rule:concurrency/all-answers-a-typed-shape`'s zero-argument fields, at
/// the field: a `Core\Task::all` shape written at the call, one of whose
/// functions declares a parameter, is `E0878` at that field's value.
///
/// [`is_assignable`] refuses the same shape wherever it comes from, so a shape
/// held in a variable still gets the plain mismatch. This only moves the error
/// to the field when the field is in sight. Returns whether it reported, so
/// the generic call's argument check adds no second mismatch for the whole
/// argument.
pub(crate) fn report_task_fields_with_parameters(
    expr: &Expr,
    actual: TypeId,
    env: &mut Env<'_>,
) -> bool {
    let ExprKind::AnonObject(written) = &expr.unparenthesized().kind else {
        return false;
    };
    let Ty::Shape(fields) = env.interner.get(actual).clone() else {
        return false;
    };
    let mut reported = false;
    for field in written {
        let name = span_text(env.src, field.name);
        let Some(declared) = fields.iter().find(|f| f.name == name) else {
            continue;
        };
        let Ty::CallableSig { params, .. } = env.interner.get(declared.ty) else {
            continue;
        };
        if params.is_empty() {
            continue;
        }
        let count = params.len();
        env.diags.report(
            Diagnostic::error(
                code::E_TASK_FIELD_TAKES_PARAMETERS,
                format!("the function in field `{name}` has {count} parameter(s)"),
            )
            .with_primary(
                field.value.span,
                "`Core\\Task::all` calls this with no arguments",
            )
            .with_help(
                "remove the parameters. The function can read a variable from the code around \
                 it, so a value it needs can come from there",
            ),
        );
        reported = true;
    }
    reported
}

/// [`note_float_widening`] for a value with no expression of its own: the
/// result of `$x ??= e`, which `nvs-ir` lowers as the `$x ?? e` it means, at
/// the assignment's span.
pub(crate) fn note_float_widening_at(span: Span, from: TypeId, to: TypeId, env: &mut Env<'_>) {
    let Ty::Union(members) = env.interner.get(to) else {
        return;
    };
    // Interned types are unique, so a member that is `float` is the `float`
    // singleton. The list is copied only for a union that has it.
    if !members
        .iter()
        .any(|member| matches!(env.interner.get(*member), Ty::Float))
    {
        return;
    }
    let members = members.clone();
    let from = env.interner.single_value_base(from);
    let integer = |ty: &TypeId| matches!(env.interner.get(*ty), Ty::Int | Ty::Uint);
    let widens = match env.interner.get(from) {
        Ty::Union(from_members) => {
            let mut integers = from_members.iter().filter(|member| integer(member));
            integers.clone().next().is_some() && integers.all(|member| !members.contains(member))
        }
        _ => integer(&from) && !members.contains(&from),
    };
    if widens {
        env.exprs.record_float_widening(span);
    }
}

/// Whether a callback written at a `Core` member's `callable(...)` parameter
/// takes every argument the member passes exactly as it is passed, so the
/// runtime check of each call could only agree
/// (`nvs_runtime::callable::TagCheck::Proven`).
///
/// `declared` is the member's parameter with its type variables bound, and
/// `actual` the signature the anonymous function written there declares. Each
/// parameter the callback declares must take what the member passes in
/// place: no `int` into `float`, which the runtime check would convert. What
/// the member passes must have one representation: `mixed`, a union, a type
/// variable nothing bound and an array of any of those keep the check, because
/// the static type then says nothing about the tag a value has at run time.
pub(crate) fn callback_is_proven(declared: TypeId, actual: TypeId, env: &mut Env<'_>) -> bool {
    let (Ty::CallableSig { params: passed, .. }, Ty::CallableSig { params: taken, .. }) = (
        env.interner.get(declared).clone(),
        env.interner.get(actual).clone(),
    ) else {
        return false;
    };
    taken.len() <= passed.len()
        && passed.iter().zip(taken.iter()).all(|(&passed, &taken)| {
            has_one_representation(passed, env.interner)
                && !env.interner.is_error(taken)
                && assignable(
                    passed,
                    taken,
                    Widening::InPlace,
                    env.interner,
                    env.graph,
                    env.signatures,
                )
        })
}

/// Whether every value of `ty` carries the same tag at run time and the
/// static type says all the runtime check of a callback argument tests.
fn has_one_representation(ty: TypeId, interner: &TypeInterner) -> bool {
    match interner.get(ty) {
        Ty::Null
        | Ty::Bool
        | Ty::True
        | Ty::False
        | Ty::Int
        | Ty::Uint
        | Ty::Float
        | Ty::Decimal
        | Ty::String
        | Ty::Bytes
        | Ty::TaintedString
        | Ty::TaintedBytes
        | Ty::SecretString
        | Ty::SecretBytes
        | Ty::SecretTaintedString
        | Ty::SecretTaintedBytes
        | Ty::SingleValueString(_)
        | Ty::SingleValueInt(_)
        | Ty::Class(..)
        | Ty::Enum(..)
        | Ty::EnumCase(..) => true,
        Ty::Array(element, _) => has_one_representation(*element, interner),
        _ => false,
    }
}

/// The most union members [`Members`] keeps on the stack.
const INLINE_MEMBERS: usize = 8;

/// A union's members, copied out of the interner so a check can take the
/// interner mutably while it walks them. A union of at most
/// [`INLINE_MEMBERS`] members is copied onto the stack, so the copy allocates
/// nothing; a wider one is a list of its own.
enum Members {
    Inline([TypeId; INLINE_MEMBERS], usize),
    Heap(Vec<TypeId>),
}

impl Members {
    /// A copy of `members`, which is never empty: a union has at least two.
    fn of(members: &[TypeId]) -> Self {
        match members.first() {
            Some(&first) if members.len() <= INLINE_MEMBERS => {
                let mut kept = [first; INLINE_MEMBERS];
                kept[..members.len()].copy_from_slice(members);
                Self::Inline(kept, members.len())
            }
            _ => Self::Heap(members.to_vec()),
        }
    }

    fn as_slice(&self) -> &[TypeId] {
        match self {
            Self::Inline(kept, len) => &kept[..*len],
            Self::Heap(kept) => kept,
        }
    }
}

/// [`is_assignable`] with the `int` → `float` row on or off — see [`Widening`].
///
/// Two nested types are compared once per pair in one comparison, and
/// [`crate::ty::Compared`] says why.
fn assignable(
    from: TypeId,
    to: TypeId,
    widen: Widening,
    interner: &mut TypeInterner,
    graph: &ClassGraph,
    signatures: &SignatureTable,
) -> bool {
    if from == to {
        return true;
    }
    if !matches!(
        interner.get(to),
        Ty::Shape(_) | Ty::Array(..) | Ty::CallableSig { .. } | Ty::Union(_)
    ) {
        return compare(from, to, widen, interner, graph, signatures);
    }
    // The outermost pair cannot come up again inside itself, so a comparison
    // with nothing nested in it keeps no answer and allocates nothing.
    if !interner.compared.running {
        interner.compared.running = true;
        let fits = compare(from, to, widen, interner, graph, signatures);
        interner.compared.running = false;
        interner.compared.answers.clear();
        return fits;
    }
    let pair = (from, to, widen == Widening::Converts);
    if let Some(&fits) = interner.compared.answers.get(&pair) {
        return fits;
    }
    let fits = compare(from, to, widen, interner, graph, signatures);
    interner.compared.answers.insert(pair, fits);
    fits
}

/// The comparison itself, for two types that are not the same one.
fn compare(
    from: TypeId,
    to: TypeId,
    widen: Widening,
    interner: &mut TypeInterner,
    graph: &ClassGraph,
    signatures: &SignatureTable,
) -> bool {
    // A place that already reported fits everywhere, and everything fits it
    // (`rule:types/one-mistake-reports-once`).
    if interner.is_error(from) || interner.is_error(to) {
        return true;
    }
    // A union with a `mixed` member accepts what `mixed` does. `?T` substituted
    // with `T = mixed` is the union `null|mixed`, and that is where it is met.
    //
    // `rule:security/secret-qualifier`: `secret mixed` accepts every value,
    // and plain `mixed` every value with no `secret` in it. A `secret` value
    // at a `mixed` target goes on to the member-wise check below, so a union
    // that names the value's own qualified type still takes it.
    let unchecked_member = |member: TypeId, interner: &TypeInterner| match interner.get(member) {
        Ty::Mixed => Some(false),
        Ty::SecretMixed => Some(true),
        _ => None,
    };
    let mixed_target = match interner.get(to) {
        Ty::Union(members) => members
            .iter()
            .filter_map(|&member| unchecked_member(member, interner))
            .max(),
        _ => unchecked_member(to, interner),
    };
    match mixed_target {
        Some(true) => return true,
        Some(false) if !super::quals::contains_secret(from, interner) => return true,
        _ => {}
    }
    if matches!(interner.get(from), Ty::Mixed | Ty::SecretMixed) {
        return false;
    }
    // `rule:types/single-value-types`'s first four rows, all at once. `single_value_base` widens a
    // single-value atom to its base, an enum-case atom to its enum, and a union
    // member-wise — so `"a"|"b" → string` and `Mode::Read|Mode::Write → Mode`
    // fall out of the same call the two atom rows do, and the recursion then
    // composes each with every rule below it (`"a"` into `string|null`, into
    // `tainted string`, into a `Stringable` target). `single_value_base` is
    // idempotent, so the recursion is one level deep.
    //
    // The reverse direction — `string → "a"` — needs no rule to refuse it:
    // nothing below widens a base type *down*, and the same rule's last three
    // rows make that direction a checked `as`, never an assignment.
    let widened = interner.single_value_base(from);
    if widened != from && assignable(widened, to, widen, interner, graph, signatures) {
        return true;
    }
    // A union target is satisfied member-wise, and **membership is checked
    // first because it is the common case** — a union built out of the same
    // interned ids answers with one `contains` and no recursion at all.
    //
    // The recursion behind it is what makes every *other* rule in this
    // function apply inside a union, and it is not a special case for one
    // caller: `?Animal` refusing a `Dog` was the same hole as
    // `array<T>|Iterable<T>|Iterator<T>` (`nvs_stdlib::registry::CoreTy::Iterated`)
    // refusing a class that implements `Iterable<int>`, since neither the
    // nominal rule nor the shape rule nor the widening rule was ever reached
    // for a member. Unions are flattened and canonicalised, so a member is
    // never itself a union and the recursion is one level deep.
    if let Ty::Union(members) = interner.get(to) {
        // A union's members are never unions, so a `from` that is one of
        // them is a single type, and the union takes it.
        if members.contains(&from) {
            return true;
        }
        let members = Members::of(members);
        let members = members.as_slice();
        let satisfies = |from: TypeId, interner: &mut TypeInterner| {
            members.contains(&from)
                || members
                    .iter()
                    .any(|member| assignable(from, *member, widen, interner, graph, signatures))
        };
        return match interner.get(from) {
            Ty::Union(from_members) => Members::of(from_members)
                .as_slice()
                .iter()
                .all(|&member| satisfies(member, interner)),
            _ => satisfies(from, interner),
        };
    }
    // `rule:types/conversion`'s implicit conversion, and the whole of it: "Implicit
    // conversion happens in exactly one place: **`int` or `uint` widening into
    // a `float` position**, which is the one coercion PHP's own
    // `strict_types` permits, and it throws above 2^53 rather than rounding."
    // The throw is `nvs_ir::lower::Lowering::coerce`'s half; here it is only
    // the accepting.
    //
    // A *union* source is checked member-wise against a non-union target for
    // this row's sake rather than as a rule of its own — `rule:types/arithmetic`'s
    // `int|float` quotient reaching a declared `float` is the one shape that
    // needs it, and it is that rule's own worked example (`float $avg = $sum /
    // $n;`). Written as a general member-wise check because that is what the
    // relation means, and because narrowing the rule to the quotient's exact
    // two unions would make `is_assignable` name an operator.
    if let Ty::Union(from_members) = interner.get(from) {
        let from_members = from_members.clone();
        return from_members
            .iter()
            .all(|&member| assignable(member, to, widen, interner, graph, signatures));
    }
    if widen == Widening::Converts
        && matches!(interner.get(to), Ty::Float)
        && matches!(interner.get(from), Ty::Int | Ty::Uint)
    {
        return true;
    }
    // An `object` has no fields to its type, and an anonymous object has no mark
    // at run time, so a `secret` field would be read back as plain text
    // (`rule:security/secret-qualifier`). A class keeps its own declaration.
    if matches!(interner.get(to), Ty::Object) {
        match interner.get(from) {
            // A collection's type arguments are what it contains, and an
            // `object` has none.
            Ty::Class(..) | Ty::Shape(_) => {
                return !super::quals::contains_secret(from, interner);
            }
            _ => {}
        }
    }
    if let (Ty::Class(from_q, from_args), Ty::Class(to_q, to_args)) =
        (interner.get(from), interner.get(to))
    {
        let (from_q, from_args) = (from_q.clone(), from_args.clone());
        let (to_q, to_args) = (to_q.clone(), to_args.clone());
        return class_satisfied(
            &from_q, &from_args, &to_q, &to_args, interner, graph, signatures,
        );
    }
    if let Ty::Shape(to_fields) = interner.get(to) {
        let to_fields = to_fields.clone();
        return shape_satisfied(from, &to_fields, interner, graph, signatures);
    }
    // **`array<T>` is covariant in its element type**, and it is the one
    // generic name in the language that is — see [`class_satisfied`] for why
    // `Iterator<T>` stays invariant beside it.
    //
    // The usual objection does not apply: covariant arrays are unsound in a
    // language where the target *aliases* the source, because a write through
    // the widened view lands in storage the narrow view still reads. `rule:types/arrays` makes an Novis array a copy-on-write **value** instead, so the widened
    // binding is a separate array the moment anything writes to it, and the
    // narrow one can never observe the write. What covariance buys is every
    // `Core` signature written over a union — `Core\Arr::sum`'s
    // `array<int|float|decimal>` takes an `array<int>`, which is what a caller
    // means by it — and `Core\Arr::flip`'s `array<T>` binding a `T` it could
    // not otherwise reach.
    //
    // The elements are compared with [`Widening::InPlace`]: an array that
    // already exists keeps the representation its elements were stored with,
    // so an `array<int>` is not an `array<float>` at any depth. `as
    // array<float>` is the conversion, and it builds a new array. An array
    // *literal* at `array<float>` is not compared here at all: its elements
    // are checked one by one against `float`, and lowering stores each one
    // converted (`super::literals::check_array_literal`).
    //
    // The key type is invariant between two enum-keyed arrays, and an
    // `array<E, T>` is read wherever an `array<T>` is expected: its keys are
    // stored as the same decimal strings any array key is. The other way has no
    // row, because a string key need not be a case of `E`; `as array<E, T>` is
    // the checked conversion.
    if let (Ty::Array(from_elem, from_key), Ty::Array(to_elem, to_key)) =
        (interner.get(from), interner.get(to))
    {
        let (from_elem, to_elem) = (*from_elem, *to_elem);
        // `array<tainted string, T>` takes every array, and is taken only where
        // the keys read back tainted (`rule:security/taint-propagation`): at
        // the same type, or at an element type that shows it.
        let from_outside = from_key.is_some_and(|key| interner.is_outside_key(key));
        let fits = match to_key {
            Some(key) if interner.is_any_key(*key) || interner.is_outside_key(*key) => true,
            Some(_) => from_key == to_key,
            None => !from_outside || super::quals::shows_outside_keys(to_elem, interner),
        };
        if !fits {
            return false;
        }
        return assignable(
            from_elem,
            to_elem,
            Widening::InPlace,
            interner,
            graph,
            signatures,
        );
    }
    // `rule:types/class-reference-variance`: **`class<T>` is covariant in its argument, and only
    // upward** — `class<Dog>` widens to `class<Animal>` wherever `Dog` widens
    // to `Animal`, and a narrowing is written `as class<Dog>` and checked
    // against the descriptor at run time.
    //
    // The paragraph above earns `array<T>`'s covariance with copy-on-write.
    // Nothing of that argument is needed here, because the trap it answers
    // cannot be set: a class descriptor has no write side, so the argument is a
    // pure output position and there is nothing a widened view could store for
    // the narrow one to read back.
    if let (Ty::ClassRef(from_arg), Ty::ClassRef(to_arg)) = (interner.get(from), interner.get(to)) {
        let (from_arg, to_arg) = (*from_arg, *to_arg);
        return assignable(from_arg, to_arg, widen, interner, graph, signatures);
    }
    // `rule:types/property-key-variance`: **`property<T>` is contravariant in its
    // argument.** A subclass adds properties, so every name of `Animal`'s is a
    // name a `Dog` has, and `property<Animal>` widens to `property<Dog>`.
    if let (Ty::PropertyKey(from_arg), Ty::PropertyKey(to_arg)) =
        (interner.get(from), interner.get(to))
    {
        let (from_arg, to_arg) = (*from_arg, *to_arg);
        return assignable(to_arg, from_arg, widen, interner, graph, signatures);
    }
    // `rule:types/property-path`: `propertyPath<T>` follows the key's
    // contravariance, for the same reason.
    if let (Ty::PropertyPath(from_arg), Ty::PropertyPath(to_arg)) =
        (interner.get(from), interner.get(to))
    {
        let (from_arg, to_arg) = (*from_arg, *to_arg);
        return assignable(to_arg, from_arg, widen, interner, graph, signatures);
    }
    // `rule:types/string-holes`: a string with holes widens as its holes do,
    // and an untainted one is accepted where a `tainted` one is wanted, never
    // the reverse.
    if let (
        Ty::StringHoles {
            key: from_key,
            tainted: from_tainted,
        },
        Ty::StringHoles {
            key: to_key,
            tainted: to_tainted,
        },
    ) = (interner.get(from), interner.get(to))
    {
        let (from_key, to_key) = (*from_key, *to_key);
        if *from_tainted && !*to_tainted {
            return false;
        }
        return assignable(from_key, to_key, widen, interner, graph, signatures);
    }
    // **Bare `callable` is the top of `rule:types/callable-signature`'s
    // lattice**, so a written signature always satisfies it. The reverse is
    // refused by falling through: a value whose signature is unknown cannot
    // fill a position that promises one, and that refusal is the whole of what
    // writing the annotation buys.
    //
    // The one exception is a result that contains a `secret`. A call through a
    // bare `callable` gives `mixed`, which does not keep the mark
    // (`rule:security/secret-qualifier`).
    if matches!(interner.get(to), Ty::Callable)
        && matches!(interner.get(from), Ty::CallableSig { .. })
    {
        return !super::quals::contains_secret(from, interner);
    }
    // `rule:concurrency/all-answers-a-typed-shape`'s one parameter, and the
    // whole of what it accepts: a shape, every field of which is a `callable`.
    // Width subtyping does not enter it — the argument's field names are the
    // answer's field names, so every field is read and none is surplus.
    //
    // Checked here rather than at the binding pass because it is a question
    // about the argument's *type*, which is what `rule:types/callable-signature`
    // put within reach: a field is refused for declaring no callable at all,
    // never for being written somewhere other than at the call. Each field is
    // called with no arguments, so a signature with a parameter is refused too,
    // and [`report_task_fields_with_parameters`] names the field when the
    // shape is written at the call.
    if let Ty::ShapeOfCallables(_) = interner.get(to) {
        let Ty::Shape(fields) = interner.get(from) else {
            return false;
        };
        return fields.iter().all(|field| match interner.get(field.ty) {
            Ty::Callable => true,
            Ty::CallableSig { params, .. } => params.is_empty(),
            _ => false,
        });
    }
    // `rule:types/callable-arity` and `rule:types/callable-variance` are one
    // comparison. Arity is a **prefix** match — `n ≤ m`, only the first `n`
    // parameters compared — which describes `nvs_runtime::callable`'s own
    // behaviour rather than overruling it, since a callee is already handed
    // just the arguments it declares. Parameters are then contravariant and the
    // return type covariant, each refusing the one unsound direction: the slot
    // may be handed any `User`, and its caller was promised a `string`.
    //
    // The variance here is free for a reason `rule:types/arrays`' covariance
    // has to argue for: the widening that costs an O(n) restamp is `as
    // array<U>`, and a callable conversion restamps nothing, copies nothing
    // and emits nothing at all.
    if let (
        Ty::CallableSig {
            params: from_params,
            ret: from_ret,
        },
        Ty::CallableSig {
            params: to_params,
            ret: to_ret,
        },
    ) = (interner.get(from), interner.get(to))
    {
        let (from_params, from_ret) = (from_params.clone(), *from_ret);
        let (to_params, to_ret) = (to_params.clone(), *to_ret);
        if from_params.len() > to_params.len() {
            return false;
        }
        let params_ok = from_params
            .iter()
            .zip(to_params.iter())
            .all(|(from_p, to_p)| assignable(*to_p, *from_p, widen, interner, graph, signatures));
        // `never` is the bottom of the return position and the one place the
        // relation meets it: `rule:types/grammar` makes the atom return-only,
        // and a body that never comes back satisfies whatever its caller was
        // promised because the caller never reads it.
        let ret_ok = matches!(interner.get(from_ret), Ty::Never)
            || assignable(from_ret, to_ret, widen, interner, graph, signatures);
        return params_ok && ret_ok;
    }
    // `rule:security/taint-propagation` / `rule:security/secret-propagation`: `tainted` and `secret` are two independent
    // bits on the same `string`/`bytes` base, and each may only ever widen
    // through ordinary assignment — a plain value is always a safe
    // over-approximation of "may be tainted"/"may be secret," but never the
    // reverse. `from` is assignable to a same-base `to` exactly when every
    // qualifier bit `from` carries, `to` carries too (a strict superset is
    // fine; a missing bit is this whole mechanism's point).
    if let (Some(from_is_bytes), Some(to_is_bytes)) = (
        qualifiable_base(from, interner),
        qualifiable_base(to, interner),
    ) {
        let tainted_ok = !is_tainted(from, interner) || is_tainted(to, interner);
        let secret_ok = !is_secret(from, interner) || is_secret(to, interner);
        if from_is_bytes == to_is_bytes && tainted_ok && secret_ok {
            return true;
        }
    }
    false
}

/// Whether a value of class `from_q` may be used where the class or
/// interface `to_q` (at `to_args`) is declared — Novis's one nominal subtyping
/// rule, and deliberately the whole of it.
///
/// `from_q` satisfies `to_q` when it reaches it through `extends`/
/// `implements`; the two [`QName`]s being equal is already handled by
/// [`is_assignable`]'s interning check, since a class type is interned
/// structurally. There is **no variance**: a generic target (`rule:iteration/concrete-generic-implements`'s
/// `Iterable<T>`/`Iterator<T>`, which are the only generic names user code
/// can write) additionally requires the arguments `from_q` fixed for it to
/// equal `to_args` exactly, so `Iterator<int>` never satisfies
/// `Iterator<mixed>`. Widening a cursor's element type is not obviously
/// sound in either direction — `current()` returns `T` while a future
/// `Sink<T>` would consume one — and nothing on `rule:iteration/two-interfaces`'s path needs it, so
/// the invariant rule is what is committed to here rather than a covariant
/// one that would be expensive to take back.
pub(crate) fn class_satisfied(
    from_q: &QName,
    from_args: &[TypeId],
    to_q: &QName,
    to_args: &[TypeId],
    interner: &mut TypeInterner,
    graph: &ClassGraph,
    signatures: &SignatureTable,
) -> bool {
    // **Two rosters answer "does this class implement that interface", and a
    // `Core` class is only in the second.** `nvs_hir`'s graph holds what a
    // *program* declared; the one thing a `Core` class says about a hierarchy
    // is seeded straight into the signature table (`crate::core_lib`'s `seed`,
    // off `nvs_stdlib::registry::ITERABLES`), so it reaches `implements` and
    // never the graph. Gating on the graph alone is what made
    // `Core\Arr::from($set)` an `E0401` for a set `foreach` walks.
    let fixed = crate::signatures::resolve_interface_args(from_q, to_q, signatures, graph);
    if !crate::above::implements_interface(from_q, to_q, signatures, graph) && fixed.is_none() {
        return false;
    }
    if to_args.is_empty() {
        return true;
    }
    // Invariant in the argument, as ever — but the arguments compared are the
    // ones the *receiver* fixed, since what a class wrote for an interface is
    // written in its own type variables. `crate::generics::with_class_args`
    // owns that step and its two other callers.
    fixed.is_some_and(|fixed| {
        fixed.len() == to_args.len()
            && fixed.into_iter().zip(to_args).all(|(arg, want)| {
                crate::generics::with_class_args(from_q, from_args, arg, interner) == *want
            })
    })
}

/// `rule:types/shape-type`'s structural check for a shape target: `from` must have at
/// least every field `to_fields` names (width subtyping, so an extra field on
/// `from` is never a problem). Each field is compared by [`field_fits`], which
/// is [`is_assignable`] without the `int` → `float` row, because `from` is
/// shared and its fields are not converted.
///
/// **A shape source's field types are invariant**: each must fit the target's
/// field in both directions. A shape value is aliased, and an anonymous
/// object's slot carries a tag and no declared type, so a write through a wider
/// view would store a value the narrower view reads at the wrong type. `{pet:
/// Dog}` therefore does not satisfy `{pet: Animal}`, and `{a: int}` does not
/// satisfy `{ a: ?int }`. A class source stays covariant: its field types come
/// from [`resolve_property`], the same ancestor walk an ordinary `$obj->prop`
/// access uses, and a write through the view is checked at run time against
/// the class's own declared type. Any other `from` (a scalar, `object`, a
/// mismatched shape) never satisfies a shape target.
///
/// A field the target marks optional ([`ShapeField::required`] false) relaxes
/// exactly one half of that: the key may be **absent** from `from`. When it is
/// present it is checked like any other, so `{ a?: int }` still refuses a source
/// whose `a` is a `string`. The relaxation does not run the other way — a
/// source whose own `a` is optional is not proven to carry one, so it fills a
/// required `a` no better than a source with no `a` at all, and only another
/// optional field accepts it.
pub(crate) fn shape_satisfied(
    from: TypeId,
    to_fields: &[ShapeField],
    interner: &mut TypeInterner,
    graph: &ClassGraph,
    signatures: &SignatureTable,
) -> bool {
    // Cloned rather than borrowed: [`is_assignable`] needs the interner
    // mutably for `rule:types/single-value-types`'s widening step, and a shape's field list is
    // read while it recurses. A shape type is a handful of fields and this
    // path runs once per shape-typed assignment.
    match interner.get(from).clone() {
        // A `secret` field that the target does not name would lose its mark, and
        // the value still has it: an encoder of the narrower type writes it out.
        Ty::Shape(from_fields)
            if from_fields.iter().any(|from| {
                super::quals::contains_secret(from.ty, interner)
                    && !to_fields.iter().any(|to| to.name == from.name)
            }) =>
        {
            false
        }
        Ty::Shape(from_fields) => to_fields.iter().all(|to_field| {
            match from_fields.iter().find(|from| from.name == to_field.name) {
                Some(from) => {
                    (from.required || !to_field.required)
                        && field_fits(from.ty, to_field.ty, interner, graph, signatures)
                        && field_fits(to_field.ty, from.ty, interner, graph, signatures)
                }
                None => !to_field.required,
            }
        }),
        // A declared property is always present, so nothing here asks about
        // `from.required`: a class satisfies an optional field by carrying it
        // at an assignable type, and by not carrying it at all.
        Ty::Class(qname, _) => to_fields.iter().all(|to_field| {
            match resolve_property(&qname, &to_field.name, signatures, graph) {
                Some(from_field_ty) => {
                    field_fits(from_field_ty, to_field.ty, interner, graph, signatures)
                }
                None => !to_field.required,
            }
        }),
        _ => false,
    }
}

/// Whether a field of type `from` that already exists satisfies a field
/// declared `to`: [`is_assignable`] without the `int` → `float` row, at any
/// depth of `to` — see [`Widening`].
pub(crate) fn field_fits(
    from: TypeId,
    to: TypeId,
    interner: &mut TypeInterner,
    graph: &ClassGraph,
    signatures: &SignatureTable,
) -> bool {
    assignable(from, to, Widening::InPlace, interner, graph, signatures)
}

/// Whether an attribute payload of type `from` fits a shape `to`. The payload
/// is folded into a new constant at each place that reads it, so nothing else
/// holds it, and a write through `to` cannot reach a narrower view. So a
/// shape's field types are compared covariantly here, at every depth of nested
/// shapes, where [`shape_satisfied`] compares them invariantly. Every other
/// field type is compared by [`field_fits`], because the fold stores each
/// value as it is written and converts none of them.
pub(crate) fn built_fits(
    from: TypeId,
    to: TypeId,
    interner: &mut TypeInterner,
    graph: &ClassGraph,
    signatures: &SignatureTable,
) -> bool {
    let (Ty::Shape(from_fields), Ty::Shape(to_fields)) =
        (interner.get(from).clone(), interner.get(to).clone())
    else {
        if let Ty::Union(members) = interner.get(to).clone()
            && matches!(interner.get(from), Ty::Shape(_))
        {
            return members
                .iter()
                .any(|&member| built_fits(from, member, interner, graph, signatures));
        }
        return field_fits(from, to, interner, graph, signatures);
    };
    to_fields.iter().all(|to_field| {
        match from_fields.iter().find(|from| from.name == to_field.name) {
            Some(from) => {
                (from.required || !to_field.required)
                    && built_fits(from.ty, to_field.ty, interner, graph, signatures)
            }
            None => !to_field.required,
        }
    })
}

/// The help for a `secret` value at a `mixed` position
/// (`rule:security/secret-qualifier`): `mixed` keeps no `secret`, and
/// `secret mixed` is the type that does. `None` for every other mismatch.
fn secret_into_mixed_help(
    expected: TypeId,
    actual: TypeId,
    position: super::quals::ErasingPosition,
    env: &Env<'_>,
) -> Option<&'static str> {
    debug_assert_eq!(position, super::quals::ErasingPosition::Widening);
    let applies = super::quals::contains_secret(actual, env.interner)
        && super::quals::declares_mixed(expected, env.interner)
        && !super::quals::contains_secret(expected, env.interner);
    applies.then_some(
        "`mixed` cannot contain a `secret` value. Declare the type as `secret mixed`, or \
         reveal the value with `Core\\Secret::reveal($value, \"reason\")`",
    )
}

/// The help for a callable with a `secret` result where a bare `callable` is
/// expected, and for a collection of `secret` values where an `object` is
/// (`rule:security/secret-qualifier`): the type that keeps the mark is the
/// value's own. `None` for every other mismatch.
fn secret_loses_type_help(expected: TypeId, actual: TypeId, env: &Env<'_>) -> Option<String> {
    if super::quals::contains_secret(expected, env.interner) {
        return None;
    }
    let wants = |want: fn(&Ty) -> bool| {
        env.interner
            .union_members(&expected)
            .iter()
            .any(|&member| want(env.interner.get(member)))
    };
    let lost = env
        .interner
        .union_members(&actual)
        .iter()
        .copied()
        .find(|&member| {
            super::quals::contains_secret(member, env.interner)
                && match env.interner.get(member) {
                    Ty::CallableSig { .. } => wants(|ty| matches!(ty, Ty::Callable)),
                    Ty::Class(..) => wants(|ty| matches!(ty, Ty::Object)),
                    _ => false,
                }
        })?;
    let lost = env.interner.describe(lost);
    Some(format!(
        "the value would stop being `secret` there. Write the full type, `{lost}`"
    ))
}

/// The help for a `string` where one `class<T>` is expected: the conversion
/// that makes a class reference from a name (`rule:types/class-reference`).
/// A written `::class` is placed there without `as`
/// ([`super::members::check_class_name_const`]), so this is reached by a
/// string literal, a class constant, a concatenation and a variable, which
/// are data and need `as`.
fn string_at_class_reference_help(
    expected: TypeId,
    actual: TypeId,
    env: &Env<'_>,
) -> Option<String> {
    let is_string = matches!(
        env.interner.get(actual),
        Ty::String
            | Ty::TaintedString
            | Ty::SecretString
            | Ty::SecretTaintedString
            | Ty::SingleValueString(_)
    );
    if !is_string {
        return None;
    }
    let [target] = super::members::class_reference_targets(expected, env)?
        .try_into()
        .ok()?;
    let target = env.interner.describe(target);
    Some(format!(
        "a `string` is a class name, not a class reference. Convert it with \
         `$name as class<{target}>`. The conversion throws an error when the name is not a \
         `{target}`"
    ))
}

pub(crate) fn report_mismatch(span: Span, expected: TypeId, actual: TypeId, env: &mut Env<'_>) {
    if let Some(diag) = mismatch(span, expected, actual, env) {
        env.diags.report(diag);
    }
}

/// The help of an array that fits but for its keys, which can come from outside
/// the program (`rule:security/taint-propagation`): the type that says so, and
/// the call that leaves the keys out. `None` for any other mismatch.
fn outside_keys_help(expected: TypeId, actual: TypeId, env: &mut Env<'_>) -> Option<String> {
    let outside = env.interner.tainted_string();
    let keyed = super::quals::with_plain_keys_as(expected, outside, env.interner);
    if keyed == expected || !is_assignable(actual, keyed, env.interner, env.graph, env.signatures) {
        return None;
    }
    let keyed = env.interner.describe(keyed);
    Some(format!(
        "The keys of this array can come from outside the program. Write the type as `{keyed}`. \
         If you need only the values, use `Core\\Arr::values($array)`, which numbers them from 0."
    ))
}

/// [`report_mismatch`]'s diagnostic, built and not yet reported — for the one
/// caller that has something to add to it.
///
/// `None` when either side is the error type: that place already reported its
/// mistake, and a mismatch against it would be the same mistake reported again
/// (`rule:types/one-mistake-reports-once`). [`type_mismatch`] is where that skip
/// is written.
///
/// The wording is the same either way on purpose: a mismatch that reads
/// differently depending on which pass noticed it is two diagnostics for one
/// mistake. What a caller adds is a `help:`, which is the part of a diagnostic
/// that is allowed to know more than the types do —
/// `crate::expr::args::check_shape_field` knows the refused key is a sink and
/// can therefore name the way through.
///
/// A shape target adds its own help here rather than at a caller, for that same
/// reason and one more: [`missing_required_keys`] answers the question the
/// reader actually has — which key is absent — and *every* position that
/// assigns into a shape asks it, so a caller that had to opt in would leave a
/// `return`, an attribute payload and a `foreach` binding printing both shapes
/// whole for the reader to diff. It stays [`code::E_TYPE_MISMATCH`] because it
/// is the same mistake, a value that does not fit its declared type; a code of
/// its own would fire on this one arm and say nothing the help line does not.
pub(crate) fn mismatch(
    span: Span,
    expected: TypeId,
    actual: TypeId,
    env: &mut Env<'_>,
) -> Option<Diagnostic> {
    // An array literal's element widened for a `secret` value names the type
    // it was declared as when the value is not `secret` ([`Env::widened_element`]).
    let expected = match env.widened_element {
        Some((widened, declared))
            if widened == expected && !super::quals::contains_secret(actual, env.interner) =>
        {
            declared
        }
        _ => expected,
    };
    let expected_desc = env.interner.describe(expected);
    let actual_desc = env.interner.describe(actual);
    let diag = type_mismatch(
        &[expected, actual],
        format!("expected `{expected_desc}`, found `{actual_desc}`"),
        env,
    )?
    .with_primary(span, format!("this is `{actual_desc}`"));
    if let Some(help) = secret_loses_type_help(expected, actual, env) {
        return Some(diag.with_help(help));
    }
    if let Some(help) = secret_into_mixed_help(
        expected,
        actual,
        super::quals::ErasingPosition::Widening,
        env,
    ) {
        return Some(diag.with_help(help));
    }
    if let Some(help) = string_at_class_reference_help(expected, actual, env) {
        return Some(diag.with_help(help));
    }
    if let Some(help) = outside_keys_help(expected, actual, env) {
        return Some(diag.with_help(help));
    }
    Some(
        match missing_required_keys(expected, actual, env).as_slice() {
            [] => match unconverted_field(expected, actual, env) {
                Some((name, from, to)) => {
                    let (from, to) = (env.interner.describe(from), env.interner.describe(to));
                    diag.with_help(format!(
                        "the field `{name}` is `{from}` in this value, and a value that already \
                     exists keeps its field types, so it is not converted to `{to}`. Build a new \
                     value instead: `{{{name}: $value->{name}}}`"
                    ))
                }
                None => match null_help(expected, actual, env)
                    .or_else(|| unconverted_array_help(expected, actual, env))
                    .or_else(|| uncalled_method_help(span, expected, env))
                {
                    Some(help) => diag.with_help(help),
                    None => diag,
                },
            },
            [one] => diag.with_help(format!(
                "`{one}` is required here, and this value does not supply it"
            )),
            several => {
                let names: Vec<String> = several.iter().map(|name| format!("`{name}`")).collect();
                diag.with_help(format!(
                    "these keys are required here, and this value supplies none of them: {}",
                    names.join(", ")
                ))
            }
        },
    )
}

/// An [`code::E_TYPE_MISMATCH`] headed `message`, or `None` when any of `types`
/// is the error type (`rule:types/one-mistake-reports-once`). Every `E0401` is
/// built here, [`mismatch`]'s and the ones that word their own headline, so the
/// skip is written once. `types` is every type the message names.
pub(crate) fn type_mismatch(
    types: &[TypeId],
    message: String,
    env: &Env<'_>,
) -> Option<Diagnostic> {
    if types.iter().any(|&ty| env.interner.is_error(ty)) {
        return None;
    }
    Some(Diagnostic::error(code::E_TYPE_MISMATCH, message))
}

/// The keys `expected`'s shape requires that `actual` does not supply, in the
/// shape's own declaration order. Empty whenever `expected` is not a shape, and
/// empty when the source carries every required key — a mismatch on a field's
/// *type* has both shapes printed and no key to name.
///
/// "Does not supply" is [`shape_satisfied`]'s test rather than a weaker one, so
/// the two cannot disagree about which key is at fault: a source field that is
/// itself optional is not proven to carry a value, fills a required key no
/// better than an absent one, and is named here. That asymmetry, and the one
/// that lets a class answer presence alone, are [`shape_satisfied`]'s to own.
fn missing_required_keys(expected: TypeId, actual: TypeId, env: &mut Env<'_>) -> Vec<String> {
    let (signatures, graph) = (env.signatures, env.graph);
    let Ty::Shape(to_fields) = env.interner.get(expected).clone() else {
        return Vec::new();
    };
    let required = to_fields.iter().filter(|field| field.required);
    match env.interner.get(actual).clone() {
        Ty::Shape(from_fields) => required
            .filter(|to| {
                !from_fields
                    .iter()
                    .any(|from| from.name == to.name && from.required)
            })
            .map(|to| to.name.clone())
            .collect(),
        Ty::Class(qname, _) => required
            .filter(|to| resolve_property(&qname, &to.name, signatures, graph).is_none())
            .map(|to| to.name.clone())
            .collect(),
        _ => Vec::new(),
    }
}

/// The first field `expected`'s shape declares that `actual` fails only
/// because [`field_fits`] leaves out the `int` → `float` row: an `int` or
/// `uint` field that [`is_assignable`] accepts and [`field_fits`] does not.
/// Building a new value converts that field. Gives the field's
/// name, its type in `actual` and its declared type. `None` when `expected` is
/// not a shape or no field fails that way.
fn unconverted_field(
    expected: TypeId,
    actual: TypeId,
    env: &mut Env<'_>,
) -> Option<(String, TypeId, TypeId)> {
    let (signatures, graph) = (env.signatures, env.graph);
    let Ty::Shape(to_fields) = env.interner.get(expected).clone() else {
        return None;
    };
    let from_fields: Vec<(String, TypeId)> = match env.interner.get(actual).clone() {
        Ty::Shape(from_fields) => from_fields
            .iter()
            .map(|field| (field.name.clone(), field.ty))
            .collect(),
        Ty::Class(qname, _) => to_fields
            .iter()
            .filter_map(|to| {
                resolve_property(&qname, &to.name, signatures, graph)
                    .map(|ty| (to.name.clone(), ty))
            })
            .collect(),
        _ => return None,
    };
    to_fields.iter().find_map(|to| {
        let (_, from_ty) = from_fields.iter().find(|(name, _)| *name == to.name)?;
        let scalar = matches!(env.interner.get(*from_ty), Ty::Int | Ty::Uint);
        let converts = scalar && is_assignable(*from_ty, to.ty, env.interner, graph, signatures);
        let fits = field_fits(*from_ty, to.ty, env.interner, graph, signatures);
        (converts && !fits).then(|| (to.name.clone(), *from_ty, to.ty))
    })
}

/// The help line for a bare `Class::method` written where a type that is not
/// `callable` is expected: the author most likely forgot the call, which is
/// the trap the bare form opens (`rule:expressions/method-reference`). The
/// same fix the parser offers a dropped reference. `None` for every other
/// mismatch, and for `$obj->method(...)`, which says it is a reference.
fn uncalled_method_help(span: Span, expected: TypeId, env: &Env<'_>) -> Option<String> {
    if matches!(
        env.interner.get(expected),
        Ty::Callable | Ty::CallableSig { .. }
    ) || !matches!(env.exprs.lookup(span), Some(ExprInfo::CallableRef(_)))
    {
        return None;
    }
    let text = span_text(env.src, span);
    (!text.ends_with(')'))
        .then(|| format!("`{text}` is a reference to the method. To call it, write `{text}()`"))
}

/// The help line for a value whose only problem is that it can be `null`:
/// `actual` is nullable, `expected` is not, and `actual` without `null` fits
/// `expected`. Where the type has an empty value a program usually means by
/// `null` — `[]`, `''`, `0`, `0.0`, `false` — the help writes the `??` that
/// supplies it, so `Core\Arr::count($a)` over a `?array<int>` is told to
/// write `$a ?? []`. Any other type is told to test for `null` first. `None`
/// for every other mismatch.
fn null_help(expected: TypeId, actual: TypeId, env: &mut Env<'_>) -> Option<String> {
    let (signatures, graph) = (env.signatures, env.graph);
    if !env.interner.is_nullable(actual) || env.interner.is_nullable(expected) {
        return None;
    }
    let present = env.interner.without_null(actual);
    if !is_assignable(present, expected, env.interner, graph, signatures) {
        return None;
    }
    let present_desc = env.interner.describe(present);
    let empty = match env.interner.get(present) {
        Ty::Array(..) => Some("[]"),
        Ty::String => Some("''"),
        Ty::Int | Ty::Uint => Some("0"),
        Ty::Float => Some("0.0"),
        Ty::Bool => Some("false"),
        _ => None,
    };
    Some(match empty {
        Some(empty) => format!(
            "this value can be `null`, and `null` is not allowed here. To use `{empty}` when \
             it is `null`, write `$value ?? {empty}`"
        ),
        None => format!(
            "this value can be `null`, and `null` is not allowed here. Test it with \
             `if ($value != null)` first. Inside that `if`, it is `{present_desc}`"
        ),
    })
}

/// The help line for an `array<int>` or `array<uint>` that fails an
/// `array<float>` target only because [`field_fits`] leaves out the `int` →
/// `float` row for its elements, at any depth of nesting and under a `?`.
/// `as` is the conversion, so the help names it with the target type. `None`
/// for every other mismatch.
fn unconverted_array_help(expected: TypeId, actual: TypeId, env: &mut Env<'_>) -> Option<String> {
    let (signatures, graph) = (env.signatures, env.graph);
    let target = env.interner.without_null(expected);
    let (mut from, mut to) = (actual, target);
    let mut nested = false;
    while let (Ty::Array(from_elem, _), Ty::Array(to_elem, _)) =
        (env.interner.get(from), env.interner.get(to))
    {
        (from, to) = (*from_elem, *to_elem);
        nested = true;
    }
    let scalar = matches!(env.interner.get(from), Ty::Int | Ty::Uint);
    let converts = scalar && is_assignable(from, to, env.interner, graph, signatures);
    if !nested || !converts || field_fits(from, to, env.interner, graph, signatures) {
        return None;
    }
    let (actual, target) = (env.interner.describe(actual), env.interner.describe(target));
    Some(format!(
        "an `{actual}` that already exists keeps the type of its elements, so it is not \
         converted to `{target}`. Convert it with `as`, which builds a new array: \
         `$value as {target}`"
    ))
}

/// Checks a `return expr;`'s value against the method's declared return
/// type, reporting `E_BAD_RETURN_TYPE` — distinct wording from the generic
/// `E_TYPE_MISMATCH` [`check_expr`] itself reports, for what is structurally
/// the same assignability question.
pub(crate) fn check_return(
    expr: &Expr,
    return_ty: TypeId,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    // `rule:iteration/one-way-only`: a generator is a lazy sequence and nothing more, so a
    // bare `return;` (stop here) is the only form its body may write. Its own
    // diagnostic rather than the mismatch below, which would report the
    // `void` `crate::check::check_method` checks a generator body against and
    // never mention why.
    if ctx.generator_elem.is_some() {
        infer(expr, None, live, scope, ctx, env);
        env.diags.report(
            Diagnostic::error(
                code::E_GENERATOR_RETURNS_A_VALUE,
                "a generator cannot return a value",
            )
            .with_primary(expr.span, "this value has nowhere to go")
            .with_help("write `return;` to stop the generator, or `yield` this value"),
        );
        return;
    }
    // A value that already reported an error inside it is one mistake, not
    // two: its type is a stand-in, often with `mixed` in it, and a second
    // `E_BAD_RETURN_TYPE` about that stand-in names no mistake of its own.
    let errors_before = env.diags.error_count();
    let actual = infer(expr, Some(return_ty), live, scope, ctx, env);
    if env.diags.error_count() != errors_before {
        return;
    }
    if !is_assignable(actual, return_ty, env.interner, env.graph, env.signatures) {
        let expected_desc = env.interner.describe(return_ty);
        let actual_desc = env.interner.describe(actual);
        let diag = Diagnostic::error(
            code::E_BAD_RETURN_TYPE,
            format!("this method declares `{expected_desc}` but returns `{actual_desc}`"),
        )
        .with_primary(expr.span, format!("this is `{actual_desc}`"));
        let help = secret_into_mixed_help(
            return_ty,
            actual,
            super::quals::ErasingPosition::Widening,
            env,
        )
        .map(str::to_owned)
        .or_else(|| unconverted_array_help(return_ty, actual, env));
        let diag = match help {
            Some(help) => diag.with_help(help),
            None => diag,
        };
        env.diags.report(diag);
    } else {
        note_float_widening(expr, actual, return_ty, env);
    }
}

/// `E0701` — `$a = &$b;`, refused rather than lowered. The diagnostic is
/// [`nvs_syntax::by_reference_assignment`], which the parser reports for the
/// declaration spelling, `int $a = &$b;`.
pub(crate) fn report_by_reference_assignment(span: Span, value: Span, env: &mut Env<'_>) {
    let value_text = span_text(env.src, value).to_owned();
    env.diags
        .report(nvs_syntax::by_reference_assignment(span, &value_text));
}

#[expect(
    clippy::too_many_arguments,
    reason = "the same context [`check_compound_assign`] states, with the \n              assignment operator in place of the binary one it maps to"
)]
pub(crate) fn check_assign(
    op: AssignOp,
    span: Span,
    target: &Expr,
    value: &Expr,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    if reject_this_write(target, env) {
        return infer(value, None, live, scope, ctx, env);
    }
    // A write into a local whose declared type binds `static`, at any `[...]`
    // depth and by any operator, takes only a value on E0741's list. The
    // value's reads are recorded as it is checked, so it is judged after.
    let static_local = scope.static_local_root(target, env);
    let ty = check_assign_typed(op, span, target, value, live, scope, ctx, env);
    if let Some(declared) = static_local {
        crate::check::check_static_local_write(value, declared, scope, ctx, env);
    }
    ty
}

#[expect(
    clippy::too_many_arguments,
    reason = "the context [`check_assign`] states"
)]
fn check_assign_typed(
    op: AssignOp,
    span: Span,
    target: &Expr,
    value: &Expr,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    if let Some(binop) = op.binary_op() {
        return check_compound_assign(
            binop,
            op.defaults(),
            span,
            target,
            value,
            live,
            scope,
            ctx,
            env,
        );
    }
    if let (AssignOp::Assign, ExprKind::Variable(span)) = (op, &target.kind) {
        let name = strip_sigil(span_text(env.src, *span)).to_owned();
        // `overwrite`, not `declared_ty`: a write is checked against what the
        // binding was *declared* as, and drops whatever a `!== null` test
        // narrowed it to — see `crate::locals`' narrowing docs.
        let declared = scope.overwrite(&name);
        let before = env.diags.len();
        let value_ty = check_expr(value, declared, live, scope, ctx, env);
        match declared {
            Some(ty) => {
                name_the_var_line(before, target, value, ty, value_ty, scope, env);
                live.insert(&name);
                ty
            }
            None => {
                env.diags.report(
                    Diagnostic::error(
                        code::E_UNDEFINED_VARIABLE,
                        format!("`${name}` is assigned to but was never declared"),
                    )
                    .with_primary(target.span, "this variable has no declaration")
                    .with_help(format!(
                        "declare `${name}` with its type or with `var` the first time you \
                         assign it, such as `var ${name} = ...;`"
                    )),
                );
                value_ty
            }
        }
    } else {
        note_write(target, scope, env);
        mark_write_target_levels(target, true, env);
        let target_ty = check_expr(target, None, live, scope, ctx, env);
        check_write_target(target, ctx, env);
        let before = env.diags.len();
        let value_ty = check_expr(value, Some(target_ty), live, scope, ctx, env);
        // `rule:security/secret-qualifier`'s container axis at `$a["k"] =
        // $secret`, guarded on the diagnostic count for the reason
        // [`super::literals::check_array_literal`]'s element is: a value that
        // already failed against the element type is one mistake.
        if env.diags.len() == before {
            if !reject_qualified_write_through_key(
                target,
                value.span,
                KeyedStore::Value(value_ty),
                env,
            ) && !reject_qualified_erased_write(target, value.span, value_ty, env)
            {
                reject_secret_element_write(target, target_ty, value, value_ty, env);
            }
        } else {
            name_the_var_line(before, target, value, target_ty, value_ty, scope, env);
        }
        target_ty
    }
}

/// `rule:types/erased-member-access`'s write, asked for the qualifier: a value
/// that carries `tainted`, `secret` or text out of `mixed` is not written to a
/// property through `mixed`, `object` or a shape that does not list the name.
/// The run-time check tests the property's declared type and not a qualifier,
/// so a plain `string` property would take the value as trusted text. Answers
/// whether it reported.
fn reject_qualified_erased_write(
    target: &Expr,
    value_span: Span,
    value_ty: TypeId,
    env: &mut Env<'_>,
) -> bool {
    let root = target.unparenthesized();
    if !matches!(
        env.exprs.lookup(root.span),
        Some(ExprInfo::ShapeProperty { erased: true, .. })
    ) {
        return false;
    }
    super::quals::reject_qualified_untyped_value(
        value_ty,
        value_span,
        super::quals::UntypedTarget::ErasedWrite,
        env,
    )
}

/// `rule:classes/this-is-not-assignable`: `$this = …` and `$this ⊕= …` are
/// `E0875` at the target. Answers whether it reported, and the caller then
/// checks the value alone, so nothing rebinds the receiver.
fn reject_this_write(target: &Expr, env: &mut Env<'_>) -> bool {
    let ExprKind::Variable(name) = &target.unparenthesized().kind else {
        return false;
    };
    if strip_sigil(span_text(env.src, *name)) != "this" {
        return false;
    }
    env.diags.report(
        Diagnostic::error(code::E_THIS_ASSIGNED, "`$this` cannot be assigned")
            .with_primary(target.span, "this is the object the method was called on")
            .with_help("to work with another object, declare a new variable for it"),
    );
    true
}

/// `rule:types/var-inference`: a write that does not fit a local whose type
/// `var` took from its initializer is reported again with that line beside it,
/// and with the declaration that would accept the value.
///
/// The mismatch is the one [`mismatch`] builds, so the message is the same as
/// for a written type; only the label on the `var` line and the help are
/// added. `before` is the diagnostic count before `value` was checked, and the
/// one diagnostic after it must be that mismatch, at `value` itself — a value
/// whose own parts failed is left as it was reported. Through a subscript the
/// help widens the element type at the depth that was written, so
/// `$grid[0][] = 1.5` on an `array<array<int>>` names `array<array<int|float>>`.
fn name_the_var_line(
    before: usize,
    target: &Expr,
    value: &Expr,
    expected: TypeId,
    actual: TypeId,
    scope: &LocalScope,
    env: &mut Env<'_>,
) {
    let reported = env.diags.iter().skip(before).collect::<Vec<_>>();
    let [only] = reported.as_slice() else {
        return;
    };
    if only.code != Some(code::E_TYPE_MISMATCH) || only.primary_span() != Some(value.span) {
        return;
    }
    let mut root = target.unparenthesized();
    let mut depth = 0;
    while let ExprKind::Index { base, .. } = &root.kind {
        root = base.unparenthesized();
        depth += 1;
    }
    let ExprKind::Variable(span) = root.kind else {
        return;
    };
    let name = strip_sigil(span_text(env.src, span)).to_owned();
    let Some((declared, at, init)) = scope.var_initializer(&name) else {
        return;
    };
    let mut element = declared;
    for _ in 0..depth {
        let Ty::Array(inner, _) = env.interner.get(element) else {
            return;
        };
        element = *inner;
    }
    let mut distinct = env.interner.union_members(&element).to_vec();
    for &member in env.interner.union_members(&actual) {
        if !distinct.contains(&member) {
            distinct.push(member);
        }
    }
    let widened = format!(
        "{}{}{}",
        "array<".repeat(depth),
        crate::locals::written_element_type(&distinct, env),
        ">".repeat(depth)
    );
    let text = span_text(env.src, init);
    let shown = if text.len() <= 40 && !text.contains('\n') {
        text
    } else {
        "..."
    };
    let help = format!("to accept this value, write the type: `{widened} ${name} = {shown};`");
    let declared = env.interner.describe(declared);
    env.diags.truncate(before);
    let Some(diag) = mismatch(value.span, expected, actual, env) else {
        return;
    };
    let diag = diag
        .with_secondary(
            at,
            format!("`var` gave `${name}` the type `{declared}` here"),
        )
        .with_help(help);
    env.diags.report(diag);
}

/// Records every `$a[]` level of a plain `=`'s target as a legal append, so
/// that [`super::check_expr`]'s `ExprKind::Index` arm can report `E0481` for
/// every *other* `index: None` it meets.
///
/// PHP's `[]` names the key one past the highest integer key, which is an
/// answer only where a value is being put there: PHP refuses `echo $a[];`
/// with *"Cannot use [] for reading"* and `unset($a[])` with *"for
/// unsetting"*, and Novis refuses `$a[] .= "x"` alongside them, which is
/// `rule:types/absent-storage-is-never-a-zero-value` — PHP appends there only because the element that is not
/// there yet reads as `""`. Marking the legal spans is therefore the whole
/// rule, and this walk is where they all are:
/// the target chain of a plain assignment, every level of it, since
/// `$a[][0] = 1` appends a fresh row and writes into it (`rule:types/arrays`'s
/// separation applies at each level, and `nvs_ir::lower::stmt`'s flatten
/// walks the same chain).
///
/// Called **before** the target is checked, unlike [`check_write_target`],
/// because the arm it speaks to is inside that check. A subscript's own
/// *index* expression is not walked — `$a[$b[]] = 1` reads `$b[]`, and is
/// refused for it.
///
/// The marks are read a second time, by `super`'s own
/// `refused_as_a_write_target`, which is why all four write
/// spellings call this and not just the one that has a `$a[]` to legalise:
/// `plain` is `false` for a compound assignment, an increment and an
/// `unset()`, none of which may append, and the *presence* of the mark is
/// what tells a subscript that the refusal its holder is about to take is
/// the one mistake to report.
pub(crate) fn mark_write_target_levels(target: &Expr, plain: bool, env: &mut Env<'_>) {
    let mut level = target.unparenthesized();
    while let ExprKind::Index { base, .. } = &level.kind {
        env.write_target_levels.insert(level.span, plain);
        level = base.unparenthesized();
    }
}

/// The four assignment targets that have nowhere to write to, refused where
/// they are written rather than lowered into something that quietly drops the
/// write. The first two match PHP, which refuses the same two spellings.
///
/// A **nullsafe** target (`$a?->b = v`) is refused for the operator's own
/// reason: `?->` yields `null` where the receiver is `null`, and `null` is not
/// a place. PHP says "can't use nullsafe operator in write context"; the
/// alternative is an assignment that silently does nothing on one path.
///
/// An **element write through an `rule:classes/property-hooks` hooked property**
/// (`$obj->hooked[0] = v`) is refused because a hooked property is a pair of
/// accessors and not a slot. `rule:types/arrays` separates the array the `get` hook
/// answered with, and no rule pushes the separated copy back through `set` —
/// PHP raises "indirect modification of overloaded property" and discards the
/// write, so refusing *is* the PHP-compatible answer rather than a divergence.
/// Read the array into a local, write the element, assign it back.
///
/// An **element write through an erased property** — an `rule:types/object-top` shape's
/// field, or any property of `rule:types/grammar`'s plain `object` — is refused
/// because `rule:types/erased-member-access` resolves one by *name* at run time and stopped there:
/// a read needs only the name, a write needs a slot for the separated array to
/// land in. This is the write half of the question `E0477` answers for a
/// method call, and the answer is the same one — narrow the receiver. It is
/// the one of the three PHP would have allowed (on a `stdClass`), and it is
/// refused for the language's own reason rather than PHP's: the property reads
/// as `mixed`, and `mixed` is not indexable anywhere else either.
///
/// A root that is not a **place** at all — `$h->rows()["a"] = "y"`,
/// `[1, 2]["0"] = "z"` — is the fourth and the widest, `E0700`. It is the same
/// missing slot the two above are about, arrived at from the other side: those
/// two name a holder that turns out not to be storage, this one names no
/// holder in the first place. [`is_a_place`] is the test, and it is exactly
/// the set of roots `nvs_ir::lower::Lowering::write_back_array` can re-point.
/// This is the one of the four PHP does *not* refuse — 8.5 lowers the write
/// into the temporary and discards it, silently — so it is a deliberate
/// divergence, `rule:types/an-element-write-needs-storage-to-write-back-into`, taken because the only statement it costs
/// is one that could never have done anything.
///
/// Called *after* the target is checked, because the hooked half reads the
/// [`ExprInfo::HookedProperty`] entry [`super::members`] records while
/// checking the access. All four spellings that write through a target go
/// through it — a plain `=`, a compound `⊕=`, `$x++`/`--$x`, which
/// `nvs_ir::lower` desugars into the same `$x = $x ± 1` a compound assignment
/// becomes and which therefore has exactly the same nowhere to write to, and
/// `unset($a[$k])`, which `rule:types/arrays` separates the array for exactly as a
/// write does (`super::members`' `check_unset_target`). All four give the
/// same answer on the same target and each takes exactly one diagnostic for
/// it, which
/// `tests/conformance/lang/every-write-spelling-agrees-on-a-refused-element-target.nvst`
/// asks of all four at once — a spelling that grew its own answer, or a
/// second diagnostic for the subscript the refused holder made unreadable,
/// fails there while still reading right on its own line.
/// Only the root of a subscript chain is examined:
/// `nvs_ir::lower::Lowering::lower_reassignment` flattens a nested element
/// write down to its root holder and writes every level back through that, so
/// the root is the only level with a holder at all — which is also why
/// `$obj->hooked[0][1] = v` is this same refusal and not a deeper one.
pub(crate) fn check_write_target(target: &Expr, ctx: &Ctx<'_>, env: &mut Env<'_>) {
    let mut root = target.unparenthesized();
    let mut through_subscript = false;
    while let ExprKind::Index { base, .. } = &root.kind {
        root = base.unparenthesized();
        through_subscript = true;
    }
    if reject_union_write(root, env) || reject_readonly_write(root, ctx, env) {
        return;
    }
    if matches!(root.kind, ExprKind::PropertyAccess { nullsafe: true, .. }) {
        env.diags.report(
            Diagnostic::error(
                code::E_NULLSAFE_WRITE_TARGET,
                "`?->` cannot be written through",
            )
            .with_primary(root.span, "this yields `null` when the receiver is `null`")
            .with_help(
                "test the receiver for `null` first, then assign to it: \
                 `if ($x != null) { $x->p = …; }`",
            ),
        );
        return;
    }
    if !through_subscript {
        reject_get_only_hook_write(root, ctx, env);
        record_covariant_write(root, env);
        return;
    }
    if !is_a_place(&root.kind) {
        env.diags.report(
            Diagnostic::error(
                code::E_ELEMENT_WRITE_ROOT_NOT_A_PLACE,
                "an array element cannot be written through a temporary",
            )
            .with_primary(root.span, "this value is not stored anywhere")
            .with_help(
                "this value is not in a variable or a property, so the write would be lost. \
                 Assign the value to a variable first, and write the element there",
            ),
        );
        return;
    }
    // A union where one class hooks the property is refused as that class is.
    let root_record = env
        .exprs
        .hooked_property(root.span)
        .or_else(|| env.exprs.lookup(root.span));
    match root_record {
        Some(ExprInfo::HookedProperty { class, name, .. })
            if crate::signatures::resolve_property_owned(
                class,
                name,
                env.signatures,
                env.graph,
            )
            .is_none() =>
        {
            // A property an `extend` block adds is read and written through
            // two calls. An element write would copy the whole array on each
            // write, so it is refused for both kinds of added property.
            let name = name.clone();
            env.diags.report(
                Diagnostic::error(
                    code::E_ELEMENT_WRITE_THROUGH_HOOK,
                    format!(
                        "an array element cannot be written through the added property `{name}`"
                    ),
                )
                .with_primary(root.span, "an `extend` block adds this property")
                .with_help(
                    "read the property into a variable, write the element there, and assign \
                     the variable back to the property",
                ),
            );
        }
        Some(ExprInfo::HookedProperty { name, .. }) => {
            let name = name.clone();
            env.diags.report(
                Diagnostic::error(
                    code::E_ELEMENT_WRITE_THROUGH_HOOK,
                    format!(
                        "an array element cannot be written through the hooked property `{name}`"
                    ),
                )
                .with_primary(root.span, "reading this runs its `get` hook")
                .with_help(
                    "a property with hooks is read and written through its hooks. Read it into \
                     a variable, write the element there, and assign the variable back to the \
                     property",
                ),
            );
        }
        Some(ExprInfo::ShapeProperty { name, .. }) => {
            let name = name.clone();
            env.diags.report(
                Diagnostic::error(
                    code::E_ELEMENT_WRITE_THROUGH_ERASED_PROPERTY,
                    format!(
                        "an array element cannot be written through the erased property `{name}`"
                    ),
                )
                .with_primary(root.span, "this receiver is a shape or a plain `object`")
                .with_help(
                    "this property is found by its name when the program runs. Test the value \
                     with `$x is ClassName` first. Or read the property into a variable, write the \
                     element there, and assign the variable back",
                ),
            );
        }
        _ => {}
    }
}

/// Records the property write at `root` as one that tests its value, when a
/// subclass of the class the write resolved to declares the property again
/// at a type the resolved one does not fit
/// (`rule:classes/a-covariant-type-is-checked-where-a-value-enters`).
///
/// The checker has already held the value to the resolved class's type, so
/// a write through the narrowing class itself, or below it, is not tested.
/// A write through a union of classes is tested when any of its classes
/// would be. The walk runs only for a name some class declares `covariant`.
fn record_covariant_write(root: &Expr, env: &mut Env<'_>) {
    if !matches!(root.kind, ExprKind::PropertyAccess { .. }) {
        return;
    }
    let resolved = |info: &ExprInfo| match info {
        ExprInfo::Property {
            class, name, ty, ..
        }
        | ExprInfo::HookedProperty {
            class, name, ty, ..
        } => Some((class.clone(), name.clone(), *ty)),
        _ => None,
    };
    let writes: Vec<(QName, std::sync::Arc<str>, TypeId)> = match env.exprs.lookup(root.span) {
        Some(ExprInfo::UnionMember { arms }) => {
            arms.iter().filter_map(|(_, arm)| resolved(arm)).collect()
        }
        Some(info) => resolved(info).into_iter().collect(),
        None => return,
    };
    let tested = writes
        .into_iter()
        .any(|(class, name, ty)| narrowed_below(&class, &name, ty, env));
    if tested {
        env.exprs.record_covariant_write(root.span);
    }
}

/// [`record_covariant_write`] for each promoted parameter of `class`'s
/// constructor `m`, whose store into its property is a write through `$this`
/// that no source line spells. A subclass's constructor reaches it with
/// `parent::constructor(...)`.
pub(crate) fn record_promoted_covariant_writes(
    m: &nvs_syntax::ast::MethodMember,
    class: &QName,
    env: &mut Env<'_>,
) {
    for p in m.params.iter().filter(|p| p.is_promoted()) {
        let name = strip_sigil(span_text(env.src, p.name)).to_owned();
        let Some(ty) = env
            .signatures
            .get(class)
            .and_then(|sig| sig.properties.get(name.as_str()))
            .copied()
        else {
            continue;
        };
        if narrowed_below(class, &name, ty, env) {
            env.exprs.record_covariant_write(p.name);
        }
    }
}

/// Whether a class below `class` declares the property `name` again at a
/// type that `ty`, the type `class` gives it, does not fit.
fn narrowed_below(class: &QName, name: &str, ty: TypeId, env: &mut Env<'_>) -> bool {
    if !env.signatures.is_narrowed_below(class, name) {
        return false;
    }
    let below: Vec<TypeId> = env
        .signatures
        .iter()
        .filter(|(other, _)| *other != class && extends_class(other, class, env.graph))
        .filter_map(|(_, sig)| sig.properties.get(name).copied())
        .collect();
    below
        .into_iter()
        .any(|narrowed| !field_fits(ty, narrowed, env.interner, env.graph, env.signatures))
}

/// Whether `class` has `ancestor` on its superclass chain.
fn extends_class(class: &QName, ancestor: &QName, graph: &ClassGraph) -> bool {
    let mut seen = FxHashSet::default();
    let mut next = graph
        .get(class)
        .and_then(|links| links.extends.first().cloned());
    while let Some(parent) = next {
        if parent == *ancestor {
            return true;
        }
        if !seen.insert(parent.clone()) {
            return false;
        }
        next = graph
            .get(&parent)
            .and_then(|links| links.extends.first().cloned());
    }
    false
}

/// `rule:types/a-member-every-class-of-a-union-declares`'s write: a property
/// written through a union of classes must be writable in every class. A
/// class where it is `readonly`, or has a `get` hook and no `set` hook, is
/// `E_UNION_MEMBER_NOT_SHARED`, and so are two classes whose `(set)` halves
/// differ. The read already proved the one type, so the value is checked once
/// against it. Answers whether it reported, as [`reject_readonly_write`] does.
///
/// A `readonly` property is refused in every class, the declaring class's own
/// constructor included: that constructor writes through `$this`, whose type
/// is one class and never a union.
fn reject_union_write(root: &Expr, env: &mut Env<'_>) -> bool {
    let Some(ExprInfo::UnionMember { arms }) = env.exprs.lookup(root.span) else {
        return false;
    };
    let arms = arms.clone();
    let described = arms
        .iter()
        .map(|(qname, _)| qname.to_string())
        .collect::<Vec<_>>()
        .join("|");
    let mut first_set: Option<(QName, Option<nvs_syntax::ast::Visibility>)> = None;
    for (qname, arm) in &arms {
        let (name, no_set_hook) = match arm {
            ExprInfo::Property { name, .. } => (name, false),
            ExprInfo::HookedProperty { name, set, .. } => (name, set.is_none()),
            _ => continue,
        };
        let Some((owner, _)) =
            crate::signatures::resolve_property_owned(qname, name, env.signatures, env.graph)
        else {
            continue;
        };
        let problem = if crate::signatures::property_is_readonly(&owner, name, env.signatures) {
            Some(format!(
                "`{owner}::${name}` is `readonly`, so it cannot be written here"
            ))
        } else if no_set_hook {
            Some(format!(
                "`{owner}::${name}` has a `get` hook and no `set` hook, so it cannot be written"
            ))
        } else {
            let set = crate::signatures::property_set_visibility(&owner, name, env.signatures);
            match &first_set {
                Some((first, first_level)) if *first_level != set => {
                    let word = |level: Option<nvs_syntax::ast::Visibility>| {
                        level.map_or("no `(set)` visibility".to_owned(), |level| {
                            format!("`{}(set)`", super::members::visibility_word(level))
                        })
                    };
                    Some(format!(
                        "`{first}::${name}` has {}, and `{owner}::${name}` has {}, so the \
                         property cannot be written through the union",
                        word(*first_level),
                        word(set)
                    ))
                }
                Some(_) => None,
                None => {
                    first_set = Some((owner.clone(), set));
                    None
                }
            }
        };
        if let Some(message) = problem {
            super::members::report_union_member_not_shared(root.span, &described, message, env);
            return true;
        }
    }
    false
}

/// `rule:classes/lateinit-restrictions`'s contract for `readonly`, at the one place it can be broken:
/// a write to such a property from anywhere but the declaring class's own
/// `constructor` is `E0782`. Answers whether it reported, so its caller stops
/// rather than adding a second diagnostic about the same target.
///
/// The **root** of the write is what is examined, so an element write
/// (`$w->tags[0] = "x"`) is refused alongside the plain one: `rule:types/arrays`
/// separates the array and `nvs_ir::lower` writes the separated copy back
/// through the property, which is a write to the property whatever the
/// spelling suggests. All four write spellings reach this through
/// [`check_write_target`], so `$w->id++` and `unset($w->id)` answer here too.
///
/// Three conditions, not one: the write must be inside the constructor, inside
/// the class that declared the property, *and* through `$this`. A subclass
/// constructor writing an inherited `readonly` property is refused for the same
/// reason PHP refuses it — the declaring class's own constructor is the one that
/// promised the value, and a second writer is a second chance to write. A write
/// through another receiver of the same class (`$other->id = 1`) is refused even
/// there, because that object finished its own construction already.
///
/// A hooked property is not reachable here: it records
/// [`ExprInfo::HookedProperty`] instead, and a hook's `set` accessor is the
/// write. An erased receiver records [`ExprInfo::ShapeProperty`] and names no
/// declaring class, so nothing can be asked of it — the same gap every other
/// rule stated over a class has there. A *keyed* access
/// ([`ExprInfo::KeyedProperty`]) does name a class, so it can be asked, and
/// [`reject_readonly_write_through_key`] asks it ahead of this.
fn reject_readonly_write(root: &Expr, ctx: &Ctx<'_>, env: &mut Env<'_>) -> bool {
    if reject_readonly_write_through_key(root, env) {
        return true;
    }
    let Some(ExprInfo::Property { class, name, .. }) = env.exprs.lookup(root.span) else {
        return false;
    };
    let (class, name) = (class.clone(), name.clone());
    let Some((owner, _)) =
        crate::signatures::resolve_property_owned(&class, &name, env.signatures, env.graph)
    else {
        return false;
    };
    if !crate::signatures::property_is_readonly(&owner, &name, env.signatures) {
        return false;
    }
    let in_declaring_constructor = ctx.in_constructor && ctx.current_class == Some(&owner);
    let through_this = matches!(
        &root.kind,
        ExprKind::PropertyAccess { object, .. } if is_this_receiver(&object.expr(), env.src)
    );
    if in_declaring_constructor && through_this {
        return false;
    }
    let label = if in_declaring_constructor {
        "this write goes through another object, not `$this`"
    } else {
        "this write happens after construction"
    };
    env.diags.report(
        Diagnostic::error(
            code::E_READONLY_WRITE_AFTER_CONSTRUCTION,
            format!("`{owner}::${name}` is `readonly`, so only `{owner}`'s constructor writes it"),
        )
        .with_primary(root.span, label)
        .with_help(
            "a `readonly` property is assigned once, in the constructor. Assign it there, or \
             make it a constructor parameter (`public readonly T $x`). If the property must \
             change, remove `readonly`",
        ),
    );
    true
}

/// `rule:types/property-key-access`'s last paragraph: a write *through a property key* is refused
/// where `T`'s public set holds a `readonly` property, naming it. The code and
/// the headline are [`reject_readonly_write`]'s, because it is the same rule of
/// `rule:classes/lateinit-restrictions` being broken — only the question is asked one step less
/// specifically.
///
/// The question is asked of the **set** rather than of one resolved property
/// because *which* name the key holds is exactly what the access does not know
/// (`rule:types/property-key-access`). One `readonly` member is therefore enough to refuse: the
/// write might name it. The same rule decides that this is compile-time rather than
/// a `readonly` bit on `ClassDesc` and a throw the program has to reach —
/// where a request-controlled name selects the field to write, the earlier
/// report is the direction security points in.
///
/// It sits here, off the recorded [`ExprInfo::KeyedProperty`], rather than in
/// the [`super::members`] checker that records that entry, because this is the
/// one place the access is known to be a **write**: inference sees the same
/// `$obj->$key` either way, and all four write spellings reach this through
/// [`check_write_target`], so `$obj->$key++` and `$obj->$key[0] = v` answer
/// here for free. `unset($obj->$key)` cannot be diagnosed twice either — it is
/// refused where it is written and records no entry at all.
///
/// There is deliberately no constructor exemption, unlike the declared write
/// above. That exemption is stated over the one property the constructor
/// promised, and a key names no one property: a keyed write inside `T`'s own
/// constructor could write the `readonly` member a second time, which is the
/// promise itself rather than the place it is kept. The fix the diagnostic
/// prints — write the property out — is the spelling such a constructor wanted.
fn reject_readonly_write_through_key(root: &Expr, env: &mut Env<'_>) -> bool {
    let Some(ExprInfo::KeyedProperty { class, .. }) = env.exprs.lookup(root.span) else {
        return false;
    };
    let key_class = QName::parse(class);
    let refused = public_property_names(&key_class, env)
        .into_iter()
        .find_map(|name| {
            let (owner, _) = crate::signatures::resolve_property_owned(
                &key_class,
                &name,
                env.signatures,
                env.graph,
            )?;
            crate::signatures::property_is_readonly(&owner, &name, env.signatures)
                .then_some((owner, name))
        });
    let Some((owner, name)) = refused else {
        return false;
    };
    env.diags.report(
        Diagnostic::error(
            code::E_READONLY_WRITE_AFTER_CONSTRUCTION,
            format!("`{owner}::${name}` is `readonly`, so only `{owner}`'s constructor writes it"),
        )
        .with_primary(
            root.span,
            format!(
                "a `property<{key_class}>` may name any of {key_class}'s public properties, and \
                 this write cannot know which one it holds"
            ),
        )
        .with_help(
            "write the property out to name a different one, or drop the modifier if the property \
             is meant to be assignable",
        ),
    );
    true
}

/// What a write through a key stores, for [`reject_qualified_write_through_key`].
#[derive(Clone, Copy)]
pub(crate) enum KeyedStore {
    /// `=` and `??=`, which store the value as it is.
    Value(TypeId),
    /// `.=` and `??.=`, which store the property's own text with this value
    /// appended.
    Appended(TypeId),
}

/// `rule:types/property-key-access`: a write through a key whose value carries
/// `tainted` or `secret` must fit **every** public property of `T`, and is
/// `E0401` at the first one it does not fit.
///
/// The recorded [`ExprInfo::KeyedProperty`] type is the union of the set, which
/// is right for a read and too wide for a write: `string|tainted string`
/// accepts a `tainted string`, and the key may name the plain `string`. The
/// run-time store checks only the representation, and neither qualifier has
/// one, so the static check here is the only place the qualifier is kept. A
/// value with no qualifier keeps the union check alone, because the run-time
/// store already refuses a representation the named property does not hold —
/// which is what lets `$stock->$key = 12` write the `int` member of a
/// `string|int` set.
///
/// Every write spelling that can add a qualifier reaches this: the plain `=`
/// and `??=` with the value, `.=` and `??.=` with the text the operator builds
/// out of each property's own type. `++` and the arithmetic compounds build a
/// number, which has no qualifier. An `inout` argument through a key is refused
/// outright by `super::args`' `check_inout_arg`. An element write
/// (`$obj->$key[0] = v`) needs nothing here: only an `array<T>` can be
/// subscripted, and a union of two different types is not one (`E0482`), so a
/// subscript through a key compiles only where every property has the same
/// type and the union check is already exact.
pub(crate) fn reject_qualified_write_through_key(
    target: &Expr,
    value_span: Span,
    store: KeyedStore,
    env: &mut Env<'_>,
) -> bool {
    let root = target.unparenthesized();
    let Some(ExprInfo::KeyedProperty { class, .. }) = env.exprs.lookup(root.span) else {
        return false;
    };
    let key_class = QName::parse(class);
    let (operand, appended) = match store {
        KeyedStore::Value(ty) => (ty, false),
        KeyedStore::Appended(ty) => (ty, true),
    };
    let qualified = carries_qualifier(operand, env.interner)
        || (appended && carries_unchecked(operand, env.interner));
    if !qualified {
        return false;
    }
    for name in public_property_names(&key_class, env) {
        let Some((owner, declared)) =
            crate::signatures::resolve_property_owned(&key_class, &name, env.signatures, env.graph)
        else {
            continue;
        };
        let stored = if appended {
            let read = env.interner.without_null(declared);
            concat_result(read, operand, env.interner)
        } else {
            operand
        };
        if is_assignable(stored, declared, env.interner, env.graph, env.signatures) {
            continue;
        }
        let (declared_desc, got) = (
            env.interner.describe(declared),
            env.interner.describe(stored),
        );
        let operand_desc = env.interner.describe(operand);
        let Some(diag) = type_mismatch(
            &[declared, stored, operand],
            format!("expected `{declared_desc}`, found `{got}`"),
            env,
        ) else {
            continue;
        };
        env.diags.report(
            diag.with_primary(
                root.span,
                format!("the key may name `{owner}::${name}`, which is `{declared_desc}`"),
            )
            .with_secondary(value_span, format!("this is `{operand_desc}`"))
            .with_help(format!(
                "A `property<{key_class}>` key can name any public property of `{key_class}`. \
                 A value written through the key must be valid for each of them. To set only \
                 `{name}`, write the property name out."
            )),
        );
        return true;
    }
    false
}

/// Refuses a write to a property that declares a `get` hook and no `set`
/// hook, from outside the class that declares it
/// (`E_GET_ONLY_HOOK_WRITE`).
///
/// The hook half of the question is the [`ExprInfo::HookedProperty`] entry
/// [`super::members`] already recorded: its `set` label is `None` exactly
/// when no `set` hook has a body, and a hook block is the only thing that
/// records the entry at all. Two exemptions come free with reading that
/// rather than the signature table. A write **inside that property's own
/// hooks** is the backing slot and records a plain [`ExprInfo::Property`]
/// instead (that variant's own docs own why), so a `set` hook storing
/// through `$this->p` is untouched. And a property with only a `set` hook is
/// a write with somewhere to go, so `get.is_none()` passes it through.
///
/// **The declaring class writes it; the world outside reads it.** Novis
/// keeps a slot for every hooked property, backed or not
/// ([`crate::signatures::PropertyHooks`]' docs own why), so `$this->p = v`
/// inside the declaring class stores into that slot and a `get` hook reading
/// `$this->p` sees it — which is how a `get`-only property is armed at all,
/// and refusing it would leave the shape with no way to hold a value. From
/// outside, the accessors *are* the property: a class that declared only a
/// `get` said what it offers, and a write that reached past it into storage
/// the `get` may never read is a value lost in silence. Inheritance follows
/// the same reach `protected` does, since it is the same question about the
/// same declaration.
///
/// **This refuses one shape PHP 8.4 accepts.** PHP splits hooked properties
/// into backed and virtual and lets an outside write through to a *backed*
/// one's slot; Novis has no virtual property to tell it from, so the
/// scope-shaped rule above answers instead, and the fix in either language
/// is a `set` hook naming what the write commits.
fn reject_get_only_hook_write(root: &Expr, ctx: &Ctx<'_>, env: &mut Env<'_>) {
    let Some(ExprInfo::HookedProperty {
        class,
        name,
        get,
        set,
        ..
    }) = env.exprs.lookup(root.span)
    else {
        return;
    };
    if set.is_some() || get.is_none() {
        return;
    }
    let (class, name, get) = (class.clone(), name.clone(), get.clone());
    let Some((owner, _)) =
        crate::signatures::resolve_property_owned(&class, &name, env.signatures, env.graph)
    else {
        // A computed property an `extend` block adds has no stored value, so
        // nothing writes it, inside its block or out.
        if let Some(block) = get.as_deref().and_then(crate::signatures::hook_label_class) {
            env.diags.report(
                Diagnostic::error(
                    code::E_GET_ONLY_HOOK_WRITE,
                    format!(
                        "`{block}::${name}` is an added property with only a `get` hook, so it \
                         cannot be written"
                    ),
                )
                .with_primary(root.span, "this property computes its value on each read")
                .with_help(
                    "write a method in the `extend` block that changes the object instead"
                        .to_owned(),
                ),
            );
        }
        return;
    };
    let inside = ctx.current_class.is_some_and(|current| {
        *current == owner
            || crate::above::implements_interface(current, &owner, env.signatures, env.graph)
    });
    if inside {
        return;
    }
    env.diags.report(
        Diagnostic::error(
            code::E_GET_ONLY_HOOK_WRITE,
            format!(
                "`{owner}::${name}` declares a `get` hook and no `set` hook, so only `{owner}` \
                 writes it"
            ),
        )
        .with_primary(root.span, "there is no `set` hook for this write to run")
        .with_help(format!(
            "give `${name}` a `set` hook that commits the value — a write from out here has no \
             accessor behind it and would store into a slot the `get` hook may never read, \
             which is a value lost in silence rather than a value stored. Drop the hook block \
             if `${name}` is plain storage after all"
        )),
    );
}

/// Whether `kind` is a **place**: storage a separated array can be written
/// back into, rather than a value dropped at the end of the statement.
///
/// The three that are, are the three
/// `nvs_ir::lower::Lowering::write_back_array` can re-point — a local (an `inout $x`
/// parameter's slot included), a property of a receiver whose class is known
/// at compile time, and a static property, whose slot the request owns. A
/// property of a *temporary* receiver (`(new H)->rows["a"] = "y"`) is a place
/// too and deliberately so: the field belongs to a heap object with reference
/// semantics, so the write lands in real storage whatever happens to the
/// handle afterwards. That is the one place this rule is *wider* than PHP's —
/// 8.5.9 refuses a `new` in a write context outright (*"Cannot use temporary
/// expression in write context"*), while accepting the same write through a
/// call-returning receiver (`make()->rows["a"] = "y"`) — and
/// `rule:types/an-element-write-needs-storage-to-write-back-into` states it: accepting where PHP refuses loses no program that ran, and
/// the storage the separated array goes back into is real either way.
///
/// `ExprKind::Error` is here so a parse error takes one diagnostic rather than
/// two. Parentheses never reach it, [`Expr::unparenthesized`] having peeled
/// them at every walk that calls this.
pub(crate) fn is_a_place(kind: &ExprKind) -> bool {
    matches!(
        kind,
        ExprKind::Variable(_)
            | ExprKind::PropertyAccess { .. }
            | ExprKind::StaticPropertyAccess { .. }
            | ExprKind::Error(_)
    )
}

/// `$x ⊕= e`, typed as the `$x = $x ⊕ e` it means — [`AssignOp::binary_op`]
/// is the one place that pairing is written down, and `nvs_ir::lower`
/// desugars through the same answer.
///
/// The target is read first, then the value is checked *against the target's
/// own type*, so the bare `1` in `uint $u = 0; $u += 1;` takes `uint` from
/// the position rather than defaulting to `int` and colliding with it
/// (`rule:types/numeric-literal-placement`). The operator's result must then be assignable
/// back to the target: `int $i = 0; $i .= "x";` is a mismatch reported at the
/// assignment, never a silent re-typing of `$i` — `rule:types/var-inference` fixes a local's
/// type at its declaration. `.=` demands a `Stringable` operand exactly the
/// way the plain `.` does.
///
/// **`??=` is the one operator whose read differs from its write, and the one
/// whose value differs from its target** (`rule:expressions/defaulting-assignment`).
/// Its read is the guarded one `??` makes of its left operand, so every level
/// of the target is marked for `nvs-ir` by
/// [`presence::mark_guarded_target_reads`]; the target is still *checked* as
/// the write it also is, so a nullable row under it stays `E0482`. Its value is
/// the one written: the target's type without `null` when the value's type has
/// no `null` in it, and the target's type when it does. Nothing is narrowed on
/// the next line — that is `note_write`'s, as for every write.
///
/// **`??+=`, `??-=` and `??.=` (`defaults`) are `$a = ($a ?? d) ⊕ e`.** The
/// target is read guarded, as under `??=`, and [`defaulted_read`] types the
/// `$a ?? d` the operator is then applied to, so every refusal is the one the
/// written-out form meets. The value is the operator's result, which is
/// never `null`, so it is typed as the target's type without `null`.
#[expect(
    clippy::too_many_arguments,
    reason = "the five-parameter checking context every expression walker in \n              this module carries, plus the operator, whether it defaults, the \n              assignment's span and its two operand expressions"
)]
pub(crate) fn check_compound_assign(
    op: BinaryOp,
    defaults: bool,
    span: Span,
    target: &Expr,
    value: &Expr,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    note_write(target, scope, env);
    mark_write_target_levels(target, false, env);
    if op == BinaryOp::Coalesce || defaults {
        presence::mark_guarded_target_reads(target, env);
    }
    let target_ty = check_expr(target, None, live, scope, ctx, env);
    check_write_target(target, ctx, env);
    let read_ty = if defaults {
        defaulted_read(op, target_ty, target.span, value.span, env)
    } else {
        target_ty
    };
    // [`infer`] rather than [`check_expr`]: the target's type is a *hint* for
    // an untyped literal here, not a position the value has to satisfy — the
    // operator decides that, and it is the operator's result this function
    // checks below. Handing the value to `check_expr` instead would report
    // `$i .= "x"` twice, once for a `string` where the `int` target sits and
    // once for the concatenation that is the actual mistake.
    let value_ty = infer(value, Some(read_ty), live, scope, ctx, env);
    if op == BinaryOp::Concat {
        require_stringable(read_ty, target.span, env);
        require_stringable(value_ty, value.span, env);
        // `rule:core-classes/html-escape-answers-markup`, for `.`'s compound spelling — the same row is missing
        // on both sides of it.
        reject_carrier_as_text(read_ty, target.span, env);
        reject_carrier_as_text(value_ty, value.span, env);
    }
    let result = binary_result(op, read_ty, value_ty, span, env);
    if !is_assignable(result, target_ty, env.interner, env.graph, env.signatures) {
        report_mismatch(span, target_ty, result, env);
        return target_ty;
    }
    note_float_widening_at(span, result, target_ty, env);
    // Through a key, the union `target_ty` is too wide for what is stored:
    // [`reject_qualified_write_through_key`] asks it of every property.
    let keyed = match op {
        BinaryOp::Concat => Some(KeyedStore::Appended(value_ty)),
        BinaryOp::Coalesce if !defaults => Some(KeyedStore::Value(value_ty)),
        _ => None,
    };
    if let Some(store) = keyed
        && reject_qualified_write_through_key(target, value.span, store, env)
    {
        return target_ty;
    }
    // The operator's *result* is what lands in the element, and `.=` over a
    // `secret` operand produces a `secret` one (`rule:security/secret-propagation`),
    // so this spelling of the write owes the same refusal the plain one does.
    reject_secret_element_write(target, target_ty, value, result, env);
    if defaults {
        return env.interner.without_null(target_ty);
    }
    let value_may_be_null = env.interner.is_nullable(value_ty)
        || matches!(env.interner.get(value_ty), Ty::Mixed | Ty::Error);
    if op == BinaryOp::Coalesce && !value_may_be_null {
        return env.interner.without_null(target_ty);
    }
    target_ty
}

/// The `$a ?? d` a defaulting assignment applies its operator to
/// (`rule:expressions/defaulting-assignment`), typed and recorded as that
/// `??` is, under [`AssignOp::defaulted_read_span`], where `nvs-ir` finds it.
///
/// `d` has the target's own type without `null`, so `?uint` reads as a `uint`,
/// a `tainted string` keeps its qualifier, and a type with no zero (a `bool`,
/// an array) meets the operator's own refusal exactly as the plain `+=` or
/// `.=` does. A union is joined with the `int` `0`, or with the `string` `""`
/// under `.`, and the operator judges that union by its runtime tag.
fn defaulted_read(
    op: BinaryOp,
    target_ty: TypeId,
    target: Span,
    value: Span,
    env: &mut Env<'_>,
) -> TypeId {
    let base = env.interner.without_null(target_ty);
    let zero = match env.interner.get(base) {
        Ty::Union(_) if op == BinaryOp::Concat => env.interner.string(),
        Ty::Union(_) => env.interner.int(),
        _ => base,
    };
    binary_result(
        BinaryOp::Coalesce,
        target_ty,
        zero,
        AssignOp::defaulted_read_span(target, value),
        env,
    )
}

pub(crate) fn check_read(
    name: &str,
    span: Span,
    live: &Live,
    scope: &LocalScope,
    env: &mut Env<'_>,
) -> TypeId {
    match scope.declared_ty(name) {
        Some(ty) if live.contains(name) => ty,
        Some(_) => {
            env.diags.report(
                Diagnostic::error(
                    code::E_UNDEFINED_VARIABLE,
                    format!("`${name}` is read before any assignment reaches it"),
                )
                .with_primary(span, "not definitely assigned here"),
            );
            env.interner.mixed()
        }
        // `$this` is never declared by anything a program writes, so the
        // undeclared-name wording below would send the reader looking for a
        // declaration to add. `crate::check` seeds it for a non-`static`
        // method and for a property hook; arriving here means the body has no
        // receiver, which `rule:statements/static-is-a-member-modifier` makes an ordinary consequence of
        // `static` rather than a mistake in the name.
        None if name == "this" => {
            env.diags.report(
                Diagnostic::error(
                    code::E_THIS_WITHOUT_A_RECEIVER,
                    "`$this` names the receiver of an instance method, and this body has none",
                )
                .with_primary(span, "no `$this` in scope here")
                .with_help(
                    "a `static` method is entered through the class and not through a value: \
                     drop `static`, or take what it needs as a parameter",
                ),
            );
            env.interner.mixed()
        }
        None => {
            env.diags.report(
                Diagnostic::error(
                    code::E_UNDEFINED_VARIABLE,
                    format!("`${name}` is not declared"),
                )
                .with_primary(span, "no declaration for this name"),
            );
            env.interner.mixed()
        }
    }
}

/// Drops whatever a dominating test proved about `expr` — the call every write
/// path in this module owes, listed in `crate::locals`' narrowing docs.
///
/// A plain local is overwritten. A write through a property, or through an
/// element of one, drops the narrowing of that property's path and of every
/// path below it — the one write a `readonly` path can meet, inside the
/// constructor, before its first write. Which key a target drops is
/// [`crate::locals::write_key`]'s, the function a loop's scan for writes reads
/// too.
pub(crate) fn note_write(expr: &Expr, scope: &LocalScope, env: &Env<'_>) {
    let Some(key) = crate::locals::write_key(expr, env) else {
        return;
    };
    if matches!(expr.unparenthesized().kind, ExprKind::Variable(_)) {
        scope.overwrite(&key);
    } else {
        scope.drop_narrowing(&key);
    }
}

/// The callable lattice alone, asked of [`is_assignable`] directly — the rest
/// of the relation is exercised through compiled programs under
/// `crates/nvs-types/tests/`, but a signature is not yet a type any expression
/// *has* (`rule:types/anonymous-function-parameter-inference` is what gives a `fn` literal
/// one), so these rows have no source spelling to reach them by.
#[cfg(test)]
mod tests {
    use super::is_assignable;
    use crate::signatures::SignatureTable;
    use crate::ty::TypeInterner;
    use nvs_hir::hierarchy::ClassGraph;

    /// `(from, to)` through the relation, with an empty hierarchy and no
    /// signatures: nothing here names a class.
    fn assignable(
        interner: &mut TypeInterner,
        from: crate::ty::TypeId,
        to: crate::ty::TypeId,
    ) -> bool {
        is_assignable(
            from,
            to,
            interner,
            &ClassGraph::default(),
            &SignatureTable::default(),
        )
    }

    /// `rule:types/callable-signature`: bare `callable` is the top, so the
    /// lattice is one-way. The refused direction is what the annotation buys —
    /// a value whose signature is unknown does not fill a position promising
    /// one.
    #[test]
    fn a_signature_satisfies_bare_callable_and_never_the_reverse() {
        let mut i = TypeInterner::new();
        let int = i.int();
        let string = i.string();
        let sig = i.callable_sig(vec![int], string);
        let top = i.callable();
        assert!(assignable(&mut i, sig, top));
        assert!(!assignable(&mut i, top, sig));
    }

    /// `rule:types/callable-arity`: `n ≤ m`, comparing the first `n`. A callable
    /// declaring fewer parameters than the slot offers is the ordinary case,
    /// and one declaring more has no arguments to read.
    #[test]
    fn arity_is_a_prefix_match() {
        let mut i = TypeInterner::new();
        let int = i.int();
        let string = i.string();
        let two = i.callable_sig(vec![int, string], string);
        let one = i.callable_sig(vec![int], string);
        let none = i.callable_sig(Vec::new(), string);
        assert!(assignable(&mut i, one, two));
        assert!(assignable(&mut i, none, two));
        assert!(!assignable(&mut i, two, one));
        // The prefix compared is still compared: a first parameter that does
        // not accept what the slot passes is refused at any arity.
        let wrong = i.callable_sig(vec![string], string);
        assert!(!assignable(&mut i, wrong, two));
    }

    /// `rule:types/callable-variance`: the two accepted directions and the two
    /// refused ones, asked as one, since a member that got a single direction
    /// backwards still answers plausibly on either half alone.
    #[test]
    fn parameters_are_contravariant_and_the_return_covariant() {
        let mut i = TypeInterner::new();
        let int = i.int();
        let string = i.string();
        let mixed = i.mixed();
        let never = i.never();
        let slot = i.callable_sig(vec![int], string);
        let wider_param = i.callable_sig(vec![mixed], string);
        let narrower_return = i.callable_sig(vec![int], never);
        let wider_return = i.callable_sig(vec![int], mixed);
        assert!(assignable(&mut i, wider_param, slot));
        assert!(assignable(&mut i, narrower_return, slot));
        assert!(!assignable(&mut i, wider_return, slot));
        // And the narrower parameter, which is the other unsound direction:
        // the slot may be handed any `int`, not only the literal `1`.
        let one = i.single_value_int(1);
        let narrower_param = i.callable_sig(vec![one], string);
        assert!(!assignable(&mut i, narrower_param, slot));
    }
}
