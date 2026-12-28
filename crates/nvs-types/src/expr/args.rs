//! A call's arguments: arity, each argument against its parameter, `rule:core-api/shape-rules`
//! R2's trailing options bag, an `inout $x` argument, and the type arguments a call
//! site binds.
//!
//! Which member a call resolves to is [`super::calls`]; this module starts
//! from the [`MethodSig`] it found. Everything here degrades the same way:
//! with no resolved signature, every argument is still *walked* — nested
//! expressions are checked, `mixed` throughout — so a call the checker cannot
//! model never hides a mistake inside its arguments.
//!
//! Two kinds of type argument meet here, and the wall between them is
//! `rule:attributes/call-site-type-argument`'s rule that type variables stay
//! compiler-owned. [`check_written_type_args`] takes the `<...>` a call site
//! wrote and binds it, but only where the registry marks the variable
//! [`Written`](nvs_stdlib::registry::CoreTy::Written); [`check_generic_args`]
//! infers every other one from the arguments themselves, and a call site
//! restating one of those would be a second, unchecked spelling of a fact the
//! arguments already settle.
//!
//! Part of [`super`]'s one expression checker, split across this directory so
//! a session editing one rule does not carry the rest in context. Every item
//! moved here unchanged; an item is `pub(crate)` where it reaches across these
//! modules, which is the reach it had when `expr` was a single file.

use super::*;
use nvs_stdlib::registry::{KeyOrigin, ParamText, Qual};
use std::borrow::Cow;
use std::sync::Arc;

/// Checks a call's arguments against a resolved [`MethodSig`], when one was
/// found: works out which parameter each written argument fills, reports
/// `E_ARITY_MISMATCH` where that leaves a required one unfilled, then checks
/// each argument against its parameter's type the same way an ordinary
/// assignment is checked. Falls back to the old "just walk nested expressions,
/// `mixed` throughout" behaviour when no signature resolved.
///
/// Returns each argument's own checked type, in call order —
/// [`ExprKind::New`]'s arm reads the first one back to feed
/// [`reject_secret_throwable_message`] without a second,
/// diagnostic-duplicating pass over the same expression — and beside it the
/// [`ArgSlot`] mapping, which is the fact no later pass can re-derive and so
/// the one thing this pass has to hand down: a name resolves against
/// [`MethodSig::param_names`], which neither `nvs-ir` nor a pass that knows a
/// member by name holds. [`argument_filling`] is how those passes read it back.
///
/// **The all-positional list is still its own path**, and deliberately: its
/// mapping is the identity and its arity check is one count against another,
/// which is the message every existing call site already gets. [`map_arguments`]
/// is reached only by a call that writes a `name:` or a `...`, where a count is
/// no longer the question — *which* parameter is unfilled is.
pub(crate) fn check_args_typed(
    args: &CallArgs,
    sig: Option<MethodSig>,
    call_span: Span,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> (ArgTypes, Arc<[ArgSlot]>, Option<MethodSig>) {
    let CallArgs::List(list) = args else {
        return (ArgTypes(Vec::new()), positional_slots(0, env), sig);
    };
    // `rule:security/secret-qualifier`'s container refusal steps aside for the
    // whole of an argument list, nested literals included — see
    // [`Env::in_call_argument`], which is set here because this is the one
    // place that knows an expression is an argument at all.
    let outer = std::mem::replace(&mut env.in_call_argument, true);
    let outer_keys = std::mem::take(&mut env.key_options);
    let outer_note = std::mem::replace(&mut env.secret_in_arguments, false);
    let checked = check_arg_list(list, sig, call_span, live, scope, ctx, env);
    for (arg, ty) in list.iter().zip(checked.0.iter()) {
        if super::members::is_plain_array(*ty, env.interner) {
            env.exprs.record_plain_array(arg.value.span);
        }
    }
    // Whether this call's arguments hold a `secret`: one was written inside an
    // argument, or an argument's own type contains one. An inner call's note
    // stays on the outer one, so a nested call only widens it.
    let secret = env.secret_in_arguments
        || checked
            .0
            .iter()
            .any(|ty| super::quals::contains_secret(*ty, env.interner));
    if secret {
        env.secret_argument_calls.insert(call_span);
    }
    env.secret_in_arguments = outer_note || secret;
    env.key_options = outer_keys;
    env.in_call_argument = outer;
    checked
}

/// A checked call's argument types, in call order.
///
/// Its list comes from a pool of the checking thread and goes back to it when
/// this is dropped, so a call checked after the first takes no allocation for
/// its types. Calls nest inside arguments, so the pool keeps a few lists.
/// **Cost:** at most [`ArgTypes::POOLED`] lists of at most
/// [`ArgTypes::ROOM`] types per checking thread, about 1 KB.
pub(crate) struct ArgTypes(Vec<TypeId>);

thread_local! {
    static ARG_TYPE_LISTS: std::cell::RefCell<Vec<Vec<TypeId>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Frees the thread's spare argument type lists.
pub(crate) fn free_spares() {
    ARG_TYPE_LISTS.take();
}

impl ArgTypes {
    /// How many free lists a thread keeps.
    const POOLED: usize = 16;
    /// The most room a list may have to go back to the pool.
    const ROOM: usize = 16;

    /// An empty list with room for `len` types.
    pub(crate) fn with_capacity(len: usize) -> Self {
        let mut list = ARG_TYPE_LISTS
            .with(|lists| lists.borrow_mut().pop())
            .unwrap_or_default();
        list.reserve(len);
        Self(list)
    }

    /// Appends the type of the next argument.
    pub(crate) fn push(&mut self, ty: TypeId) {
        self.0.push(ty);
    }
}

impl std::ops::Deref for ArgTypes {
    type Target = [TypeId];

    fn deref(&self) -> &[TypeId] {
        &self.0
    }
}

impl std::ops::DerefMut for ArgTypes {
    fn deref_mut(&mut self) -> &mut [TypeId] {
        &mut self.0
    }
}

impl Drop for ArgTypes {
    fn drop(&mut self) {
        let mut list = std::mem::take(&mut self.0);
        if list.capacity() == 0 || list.capacity() > Self::ROOM {
            return;
        }
        list.clear();
        // A thread that is ending has no pool to give the list back to.
        let _ = ARG_TYPE_LISTS.try_with(|lists| {
            let mut lists = lists.borrow_mut();
            if lists.len() < Self::POOLED {
                lists.push(list);
            }
        });
    }
}

/// How many lengths of all-positional slot lists the process shares.
const SHARED_SLOT_LENGTHS: usize = 16;

/// The slots `Param(0)` to `Param(len - 1)` of an all-positional list of
/// `len` arguments. A list shorter than [`SHARED_SLOT_LENGTHS`] is one the
/// whole process shares, built once. A longer one is shared with every list of
/// that length the file writes ([`Env::positional_slots`]). **What it spends:**
/// sixteen short lists for the life of the process.
fn positional_slots(len: usize, env: &mut Env<'_>) -> Arc<[ArgSlot]> {
    static SHARED: std::sync::OnceLock<Vec<Arc<[ArgSlot]>>> = std::sync::OnceLock::new();
    if len < SHARED_SLOT_LENGTHS {
        let shared = SHARED.get_or_init(|| {
            (0..SHARED_SLOT_LENGTHS)
                .map(|n| (0..n).map(ArgSlot::Param).collect())
                .collect()
        });
        return Arc::clone(&shared[len]);
    }
    let known = &mut env.positional_slots;
    while known.len() <= len {
        let n = known.len();
        known.push((0..n).map(ArgSlot::Param).collect());
    }
    Arc::clone(&known[len])
}

/// [`check_args_typed`]'s body, once the list is in hand and the argument
/// flag is up — separate only so that flag has one place to be put back.
fn check_arg_list(
    list: &[Arg],
    sig: Option<MethodSig>,
    call_span: Span,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> (ArgTypes, Arc<[ArgSlot]>, Option<MethodSig>) {
    let Some(sig) = sig else {
        let mut types = ArgTypes::with_capacity(list.len());
        for Arg { value, .. } in list {
            types.push(check_expr(value, None, live, scope, ctx, env));
        }
        return (types, positional_slots(0, env), None);
    };
    let slots: Arc<[ArgSlot]> = if list.iter().any(|a| a.name.is_some() || a.spread) {
        map_arguments(list, &sig, call_span, env).into()
    } else {
        check_positional_arity(list.len(), &sig, call_span, env);
        positional_slots(list.len(), env)
    };
    check_inout_markers(list, &slots, &sig, env);
    // `rule:programs/relative-paths-resolve-from-their-file`: a written relative path
    // at a path parameter is recorded as the absolute path it names. It reads
    // only the written text and the slot, so it runs before the argument types
    // are known. See [`crate::paths`].
    crate::paths::resolve_args(list, &slots, &sig, env);
    let reported = env.diags.len();
    if sig.is_generic(env.interner) {
        let (types, sig) = check_generic_args(list, &slots, sig, live, scope, ctx, env);
        if let Some(sig) = &sig
            && env.diags.len() == reported
        {
            check_key_marks(list, &slots, sig, &types, env);
        }
        return (types, slots, sig);
    }
    let mut arg_types = ArgTypes::with_capacity(list.len());
    for (arg, &slot) in list.iter().zip(slots.iter()) {
        let expected = declared_for(slot, &sig, env.interner);
        // A string literal at a `property<T>|string` parameter is where the
        // editor offers `T`'s property names, which it reads off the table.
        if let (ExprKind::Str(_), Some(want)) = (&arg.value.kind, expected) {
            super::members::record_parameter_property_keys(want, env);
        }
        // `rule:security/unclassified-parameter-refuses-tainted`'s admission and `rule:core-classes/secret-reveal`'s, asked at the one position
        // that can answer either — a parameter a registry row classified. The
        // two axes are independent, so the marks are asked separately and a
        // `Qual::Reveal` parameter answers yes to both. Every other argument in
        // the language takes `check_arg`'s path unchanged, including a `...`
        // spread: the qualifier there is on the array rather than on the
        // entries, which is a question this rule does not ask.
        let admitted = match slot {
            ArgSlot::Param(index) => Admitted {
                tainted: admits_tainted_argument_at(&sig, index, env.interner),
                secret: admits_secret_argument(sig.qual_at(index)),
                core: !sig.param_quals.is_empty(),
                everywhere: sig.reads_whole_arguments(),
                launders: sig.qual_at(index) == Some(Qual::Launder),
                neutral: sig.qual_at(index) == Some(Qual::Neutral),
                contagious: sig.qual_at(index) == Some(Qual::Contagious),
            },
            // A `...` hands over a subject's entries rather than the subject,
            // so the qualifier is on the array and not on what fills the
            // parameter — the question this rule does not ask.
            ArgSlot::Spread(_) | ArgSlot::Unresolved => Admitted::NONE,
        };
        // `rule:types/property-key`: a string literal at a parameter typed
        // `property<T>` or `propertyPath<T>` alone is converted here, while
        // compiling, so it needs no `as` and a wrong name is reported at the
        // literal.
        let written_key = match (&arg.value.kind, expected) {
            (ExprKind::Str(text), Some(want)) => {
                super::members::key_parameter_class(want, env).map(|key| (*text, key))
            }
            _ => None,
        };
        // `rule:types/string-holes`: a literal at a `string<K>` parameter has
        // every hole checked here, in the same way.
        let written_holes = match (&arg.value.kind, expected) {
            (ExprKind::Str(text), Some(want)) if written_key.is_none() => {
                super::members::holes_parameter(want, env).map(|holes| (*text, holes))
            }
            _ => None,
        };
        // `rule:core-classes/a-time-class-builds-its-own-values`: a string
        // literal at a `Zone` parameter is that zone, checked here and built
        // while compiling. See [`crate::zones`].
        let written_zone = match (&arg.value.kind, expected) {
            (ExprKind::Str(text), Some(want)) => {
                crate::zones::zone_parameter(want, env).map(|zone| (*text, zone))
            }
            _ => None,
        };
        // `nvs_stdlib::registry::CoreTy::Dispatched`: the argument reaches a
        // member picked by name at run time, so it may carry no qualifier. A
        // literal is judged element by element where it is checked.
        let dispatched = matches!(slot, ArgSlot::Param(index)
            if sig.text_at(index) == nvs_stdlib::registry::ParamText::Dispatched);
        let dispatched_literal = dispatched && matches!(arg.value.kind, ExprKind::ArrayLiteral(_));
        env.dispatched_literal = dispatched_literal;
        let before = env.diags.len();
        let actual = if let Some((text, zone)) = written_zone {
            crate::zones::check_written(text, env);
            zone
        } else if let Some((text, (holes, kind))) = written_holes {
            super::members::report_unwritten_string_holes(&kind, text, arg.value.span, env);
            holes
        } else if let Some((text, (key, qname, kind))) = written_key {
            if kind == super::members::KeyKind::Path {
                super::members::report_unwritten_property_path(&qname, text, arg.value.span, env);
            } else {
                let roster = super::members::public_property_names(&qname, env);
                super::operators::report_unwritten_property_key(
                    &qname,
                    &roster,
                    text,
                    arg.value.span,
                    "this name is checked here",
                    env,
                );
            }
            key
        } else {
            match expected {
                Some(want) if admitted.any(want, env) => {
                    check_arg_admitting_quals(&arg.value, want, admitted, live, scope, ctx, env)
                }
                Some(want)
                    if sink_site(&sig, slot).is_some() || carrier_help(want, env).is_some() =>
                {
                    let site = sink_site(&sig, slot);
                    check_carrier_arg(&arg.value, want, site, live, scope, ctx, env)
                }
                _ => check_arg_of(&arg.value, expected, Some(&sig), live, scope, ctx, env),
            }
        };
        env.dispatched_literal = false;
        if dispatched && !dispatched_literal && env.diags.len() == before {
            super::quals::reject_qualified_untyped_value(
                actual,
                arg.value.span,
                super::quals::UntypedTarget::Dispatched,
                env,
            );
        }
        // Only a whole argument can be written back: a `...` hands over a
        // subject's entries rather than the subject, so there is no one
        // storage location for a by-reference parameter to alias.
        if let ArgSlot::Param(index) = slot
            && sig.is_inout(index)
        {
            note_write(&arg.value, scope, env);
            check_inout_arg(arg, actual, expected, env);
            // The callee's parameter is the declaring class, and the callee
            // may write any value of it.
            if let Some(declared) = scope.static_local_root(&arg.value, env) {
                crate::check::report_static_local_write(
                    arg.value.span,
                    declared,
                    "passed to an `inout` parameter, which may write any value of the class",
                    env,
                );
            }
        }
        // A Novis method's parameter declared bare `callable` or `mixed`: the
        // editor offers the type every caller passes there.
        if let (ArgSlot::Param(index), Some(want)) = (slot, expected)
            && sig.param_quals.is_empty()
            && matches!(env.interner.get(want), Ty::Callable | Ty::Mixed)
        {
            let passed = env.interner.single_value_base(actual);
            env.exprs.record_bare_argument(call_span, index, passed);
        }
        arg_types.push(actual);
    }
    if env.diags.len() == reported {
        check_key_marks(list, &slots, &sig, &arg_types, env);
    }
    (arg_types, slots, Some(sig))
}

/// `nvs_stdlib::registry::CoreTy::Keys`: each argument whose values the member
/// turns into keys of its answer goes through
/// [`super::quals::check_key_qualifier`], with the call's answer as the array
/// the keys enter. So a `secret` value never becomes a key, and a `tainted`
/// one enters only an answer whose keys read back tainted, such as the
/// `array<tainted string>` that `Core\Arr::mapKeys` gives over tainted
/// elements. `Core\Arr::groupCounts` over tainted text gives `array<uint>`, so
/// it does not compile. Called once the whole list is checked, and only when
/// it reported nothing (`rule:types/one-mistake-reports-once`). `sig` is the
/// signature after the call bound its type variables.
///
/// An option marked [`KeyOrigin::Values`] is recorded in [`Env::key_options`]
/// by [`check_options_arg`], where its value's type is known, and checked
/// here. [`KeyOrigin::Cells`] is the option that names a cell of each row of
/// the first argument. When the call writes it, the cells of those rows are
/// the keys, so the rows' element type is checked.
fn check_key_marks(
    list: &[Arg],
    slots: &[ArgSlot],
    sig: &MethodSig,
    types: &[TypeId],
    env: &mut Env<'_>,
) {
    let contagious = carries_contagion(sig, slots, types, env.interner)
        || walk_carries_contagion(sig, slots, types, env)
        || bag_carries_contagion(sig, slots, list, env);
    let answer = match contagious {
        true => super::quals::contagious_result(Some(sig), sig.return_ty, env.interner),
        false => sig.return_ty,
    };
    let options = std::mem::take(&mut env.key_options);
    for (index, (arg, slot)) in list.iter().zip(slots).enumerate() {
        let ArgSlot::Param(param) = *slot else {
            continue;
        };
        if sig.text_at(param) == ParamText::Keys(KeyOrigin::Values)
            && let Some(keys) =
                literal_values(&arg.value, env).or_else(|| key_values(types[index], env.interner))
        {
            // The `by` option gives the keys, so an element out of `mixed` is
            // only what the function reads.
            if !options.is_empty() && !super::quals::contains_secret(keys, env.interner) {
                continue;
            }
            super::quals::check_key_qualifier(
                arg.value.span,
                keys,
                answer,
                super::quals::ErasingPosition::KeyMakingMember,
                env,
            );
        }
    }
    for (span, keys) in options {
        super::quals::check_key_qualifier(
            span,
            keys,
            answer,
            super::quals::ErasingPosition::KeyMakingMember,
            env,
        );
    }
    let Some(options) = options_param(sig, env.interner) else {
        return;
    };
    let Ty::CoreShape(shape) = env.interner.get(sig.params[options]) else {
        return;
    };
    let cells: Vec<String> = shape
        .fields
        .iter()
        .filter(|field| field.text == ParamText::Keys(KeyOrigin::Cells))
        .map(|field| field.name.clone())
        .collect();
    let Some(position) = slots
        .iter()
        .position(|slot| *slot == ArgSlot::Param(options))
    else {
        return;
    };
    let ExprKind::AnonObject(fields) = &list[position].value.kind else {
        return;
    };
    let Some(rows) = slots.iter().position(|slot| *slot == ArgSlot::Param(0)) else {
        return;
    };
    for field in fields {
        if !cells
            .iter()
            .any(|name| name == span_text(env.src, field.name))
        {
            continue;
        }
        let cell =
            key_values(types[rows], env.interner).and_then(|row| key_values(row, env.interner));
        if let Some(cell) = cell {
            super::quals::check_key_qualifier(
                field.span,
                cell,
                answer,
                super::quals::ErasingPosition::KeyMakingMember,
                env,
            );
        }
    }
}

/// The type of the entries of an array literal written as an argument, from
/// [`Env::argument_element_types`]. The literal's own type can be
/// `array<mixed>` where each entry is the program's own text. `None` for any
/// other value and for a literal with a spread, whose type is read instead. An
/// empty literal has no value, which is `never`.
fn literal_values(value: &Expr, env: &mut Env<'_>) -> Option<TypeId> {
    let ExprKind::ArrayLiteral(items) = &value.unparenthesized().kind else {
        return None;
    };
    let types = items
        .iter()
        .map(|item| match item.spread {
            true => None,
            false => env.argument_element_types.get(&item.value.span).copied(),
        })
        .collect::<Option<Vec<TypeId>>>()?;
    if types.is_empty() {
        return Some(env.interner.intern(Ty::Never));
    }
    Some(env.interner.make_union(types))
}

/// The values a [`ParamText::Keys`] argument turns into keys: an array's
/// elements, or what a callable returns. A call through a bare `callable`
/// gives `mixed`, and text out of `mixed` is `tainted`, so its keys are too. A
/// union gives the values of each member. `None` for a type that names no value.
fn key_values(ty: TypeId, interner: &mut TypeInterner) -> Option<TypeId> {
    match interner.get(ty) {
        Ty::Array(elem, _) => Some(*elem),
        Ty::CallableSig { ret, .. } => Some(*ret),
        Ty::Callable => Some(interner.tainted_string()),
        Ty::Union(members) => {
            let members = members.clone();
            let values: Vec<TypeId> = members
                .iter()
                .filter_map(|&member| key_values(member, interner))
                .collect();
            (!values.is_empty()).then(|| interner.make_union(values))
        }
        _ => None,
    }
}

/// `rule:statements/inout-is-written-at-the-call`'s call-site marker, both directions, over whichever mapping
/// [`check_args_typed`] arrived at.
///
/// This is the half a rename could not have bought: `Adder::bump($n)` is
/// otherwise indistinguishable at the point of call from
/// `Adder::sum($a, $b)`, and only one of them writes to the caller's storage.
/// It is checked here rather than beside [`check_inout_arg`] because it is a
/// question about the *marker* and not about the argument's type, so a
/// generic call — which returns before that loop to re-check its arguments
/// against inferred type arguments — owes the same answer.
///
/// A `...` never carries one: its entries fill the variadic parameter rather
/// than the argument itself, so there is no one storage location to write
/// back to, which is [`check_inout_arg`]'s obligation 1 arrived at from the
/// call site's end.
fn check_inout_markers(list: &[Arg], slots: &[ArgSlot], sig: &MethodSig, env: &mut Env<'_>) {
    for (arg, &slot) in list.iter().zip(slots) {
        let declared = matches!(slot, ArgSlot::Param(index) if sig.is_inout(index));
        match (declared, arg.inout) {
            (true, false) => {
                env.diags.report(
                    Diagnostic::error(
                        code::E_INOUT_ARG_MISSING,
                        "this argument binds an `inout` parameter and must say so",
                    )
                    .with_primary(arg.span, "write `inout` before it")
                    .with_help(
                        "the function writes a new value back into this argument. `inout` \
                         at the call shows that to the reader",
                    ),
                );
            }
            (false, true) => {
                let help = if matches!(slot, ArgSlot::Spread(_)) {
                    "`...` passes the elements of the array, so there is no one variable to \
                     write back to. Remove the `inout`"
                } else {
                    "remove the `inout`, or declare the parameter `inout`"
                };
                env.diags.report(
                    Diagnostic::error(
                        code::E_INOUT_ARG_UNEXPECTED,
                        "`inout` here names a by-value parameter",
                    )
                    .with_primary(arg.span, "marked `inout` here")
                    .with_help(help),
                );
            }
            _ => {}
        }
    }
}

/// The arity check for an all-positional argument list: one count against
/// another, reported at the call.
fn check_positional_arity(written: usize, sig: &MethodSig, call_span: Span, env: &mut Env<'_>) {
    let required = sig.required();
    // A variadic tail removes the *upper* bound and nothing else: a call still
    // has to supply every fixed parameter before it, which `required` already
    // stops one short of counting.
    let too_many = !sig.variadic && written > sig.params.len();
    if written >= required && !too_many {
        return;
    }
    let expected = if sig.variadic {
        format!("at least {required}")
    } else if required == sig.params.len() {
        format!("{required}")
    } else {
        format!("{required} to {}", sig.params.len())
    };
    env.diags.report(
        Diagnostic::error(
            code::E_ARITY_MISMATCH,
            format!("expected {expected} argument(s), found {written}"),
        )
        .with_primary(call_span, "called here"),
    );
}

/// What one argument's own value has to be, given the parameter it fills.
///
/// The one thing that is not the parameter's declared type is a spread: it
/// hands over a whole array whose *entries* become arguments, so what it owes
/// is `array<` the parameter's element type `>`. That indirection is the whole
/// of the spread rule — expressing it as an expectation rather than as a
/// comparison afterwards is what makes an `array<int>` spread into a
/// `string ...$rest` an ordinary `E_TYPE_MISMATCH` naming both array types,
/// exactly as an array literal's own `[...$a]` element already is.
///
/// **`E_SPREAD_SUBJECT_NOT_AN_ARRAY` therefore has no call-site twin**, which
/// the array-literal side's own docs predict rather than contradict: that code
/// is what a position with *no* `array<T>` expectation is left with, and a
/// spread only ever reaches a variadic parameter, which always has one. A
/// `string` spread at a call is `expected array<T>, found string` — the same
/// mistake, named better.
fn declared_for(slot: ArgSlot, sig: &MethodSig, interner: &mut TypeInterner) -> Option<TypeId> {
    match slot {
        ArgSlot::Param(index) => sig.param_at(index),
        ArgSlot::Spread(index) => sig.param_at(index).map(|elem| interner.array(elem)),
        ArgSlot::Unresolved => None,
    }
}

/// The written argument that fills parameter `param`, for the passes that know
/// a member by name and have to find one of its arguments —
/// [`crate::intrinsics`], [`crate::links`] and [`crate::reasons`], each of
/// which reads one written literal at an address its own roster names.
///
/// This is [`check_args_typed`]'s mapping read back, and reading it is the
/// whole of what those passes gain: a `name:` fills its parameter as surely as
/// a positional argument does, so `Core\Str::format(template: "%s", $x)` is
/// addressed exactly as the positional spelling is
/// (`rule:core-api/parameters-are-callable-by-name`). A `...` fills no single
/// parameter and so addresses nothing, which is the shape those passes are
/// still silent about.
///
/// A call whose target did not resolve has no mapping — `slots` is empty — and
/// then a position is all there is: an all-positional list is its own mapping,
/// and a list that wrote a `name:` or a `...` is addressed by nothing.
pub(crate) fn argument_filling<'a>(
    param: usize,
    list: &'a [Arg],
    slots: &[ArgSlot],
) -> Option<&'a Arg> {
    if slots.len() == list.len() {
        let at = slots
            .iter()
            .position(|slot| *slot == ArgSlot::Param(param))?;
        return list.get(at);
    }
    match list.iter().any(|arg| arg.name.is_some() || arg.spread) {
        true => None,
        false => list.get(param),
    }
}

/// Which parameter each argument of a call that writes a `name:` or a `...`
/// fills — and every refusal working that out can produce.
///
/// Four rules, and PHP refuses on three of the four for its own reasons:
///
/// 1. A positional argument may not follow a `name:` or `...` one, because
///    which parameter it fills *is* its position and neither of those leaves
///    one defined (`E_POSITIONAL_AFTER_NAMED`).
/// 2. The name must reach a parameter a call can fill by name, which excludes
///    a `...$rest` tail: Novis builds that array at the call site out of the
///    arguments written into it, so a name has nowhere to be recorded
///    (`E_UNKNOWN_ARG_NAME`). This is the one rule PHP does not share — it
///    collects an unmatched name into the variadic as a string key. Every
///    signature has names ([`MethodSig::param_names`]), so this is the only
///    thing a `name:` at a resolved target can be refused for.
/// 3. No parameter may be filled twice (`E_DUPLICATE_ARG`).
/// 4. A `...` must land wholly in a variadic tail, every fixed parameter
///    already filled (`E_SPREAD_ARG_NOT_VARIADIC`). How many entries an array
///    holds is a run-time fact, so a spread that could fill fixed parameters
///    would leave the call's arity uncheckable — which is the one thing this
///    whole mapping exists to keep.
///
/// Then the arity check, which here is not a count: with names in play, *which*
/// required parameter went unfilled is both knowable and the useful message.
fn map_arguments(
    list: &[Arg],
    sig: &MethodSig,
    call_span: Span,
    env: &mut Env<'_>,
) -> Vec<ArgSlot> {
    // Indices below this are the fixed parameters — the ones a call fills with
    // one argument each, at most once. A variadic tail is neither.
    let fixed = match sig.variadic {
        true => sig.params.len().saturating_sub(1),
        false => sig.params.len(),
    };
    let mut filled = vec![false; fixed];
    let mut slots = Vec::with_capacity(list.len());
    let mut next = 0_usize;
    let mut positional_ends: Option<Span> = None;
    for arg in list {
        let slot = if let Some(name) = arg.name {
            positional_ends.get_or_insert(arg.span);
            named_slot(name, sig, env)
        } else if arg.spread {
            positional_ends.get_or_insert(arg.span);
            spread_slot(arg, sig, fixed, &filled, env)
        } else if let Some(first) = positional_ends {
            report_positional_after_named(arg, first, env);
            ArgSlot::Unresolved
        } else {
            let index = next;
            next += 1;
            ArgSlot::Param(index)
        };
        slots.push(match slot {
            ArgSlot::Param(index) if index < fixed => {
                match std::mem::replace(&mut filled[index], true) {
                    true => {
                        report_duplicate_arg(arg, index, sig, env);
                        ArgSlot::Unresolved
                    }
                    false => ArgSlot::Param(index),
                }
            }
            // Past the last parameter of a signature with no variadic tail:
            // one report per extra argument, at the argument rather than at
            // the call, since the call itself is no longer the whole story.
            ArgSlot::Param(_) if !sig.variadic => {
                env.diags.report(
                    Diagnostic::error(
                        code::E_ARITY_MISMATCH,
                        format!(
                            "this call's target declares {} parameter(s)",
                            sig.params.len()
                        ),
                    )
                    .with_primary(arg.span, "no parameter left for this argument"),
                );
                ArgSlot::Unresolved
            }
            other => other,
        });
    }
    // One mistake is one diagnostic: an argument that reached no parameter is
    // exactly why some parameter has none, so reporting the arity behind it
    // would name the same mistake a second time and from further away.
    if slots.iter().all(|slot| *slot != ArgSlot::Unresolved) {
        report_unfilled(&filled, sig, call_span, env);
    }
    slots
}

/// Rule 1 of [`map_arguments`], and the one rule of the five that survives
/// having no signature at all: which parameter a positional argument fills is
/// its own place in the list either way, so [`super::calls`] reports it for a
/// call through a `callable` too.
pub(crate) fn report_positional_after_named(arg: &Arg, first: Span, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::error(
            code::E_POSITIONAL_AFTER_NAMED,
            "a positional argument cannot follow a `name:` or `...` argument",
        )
        .with_primary(arg.span, "no position left for this argument")
        .with_secondary(first, "the list stops being positional here")
        .with_help(
            "which parameter a positional argument fills is its own place in the list, so write \
             every positional argument before the first `name:` or `...` one",
        ),
    );
}

/// Rule 2 of [`map_arguments`]: the parameter a `name:` argument fills.
fn named_slot(name_span: Span, sig: &MethodSig, env: &mut Env<'_>) -> ArgSlot {
    let name = span_text(env.src, name_span).to_owned();
    if let Some(index) = sig.param_index(&name) {
        return ArgSlot::Param(index);
    }
    let is_variadic_tail = sig.variadic && sig.param_names.last().is_some_and(|last| *last == name);
    let help = if is_variadic_tail {
        format!(
            "`...${name}` is one array built out of the arguments written into it, so there is \
             nothing for a name to key — write them out positionally"
        )
    } else {
        format!("the parameters are: {}", parameter_names(sig))
    };
    env.diags.report(
        Diagnostic::error(
            code::E_UNKNOWN_ARG_NAME,
            format!("no parameter of this call can be filled by the name `{name}`"),
        )
        .with_primary(name_span, "no such parameter")
        .with_help(help),
    );
    ArgSlot::Unresolved
}

/// Rule 4 of [`map_arguments`]: the variadic tail a `...` argument lands in.
fn spread_slot(
    arg: &Arg,
    sig: &MethodSig,
    fixed: usize,
    filled: &[bool],
    env: &mut Env<'_>,
) -> ArgSlot {
    if sig.variadic && filled.iter().all(|f| *f) {
        return ArgSlot::Spread(fixed);
    }
    let (label, help) = match sig.variadic {
        true => (
            "this call's fixed parameters still need arguments",
            "how many entries an array holds is a run-time fact, so a spread that could fill a \
             fixed parameter would leave the call's arity uncheckable — write those arguments \
             out and let the spread supply the tail",
        ),
        false => (
            "this call's target declares no `...` parameter",
            "a `...` only ever supplies a `...$rest` tail, because how many entries an array \
             holds is a run-time fact and a fixed parameter list has to be counted — write the \
             arguments out",
        ),
    };
    env.diags.report(
        Diagnostic::error(
            code::E_SPREAD_ARG_NOT_VARIADIC,
            "a `...` argument has no variadic parameter to spread into",
        )
        .with_primary(arg.span, label)
        .with_help(help),
    );
    ArgSlot::Unresolved
}

/// Rule 3 of [`map_arguments`].
fn report_duplicate_arg(arg: &Arg, index: usize, sig: &MethodSig, env: &mut Env<'_>) {
    let parameter = match sig.param_names.get(index) {
        Some(name) => format!("`${name}`"),
        None => format!("at position {}", index + 1),
    };
    env.diags.report(
        Diagnostic::error(
            code::E_DUPLICATE_ARG,
            format!("the parameter {parameter} is given an argument twice"),
        )
        .with_primary(arg.span, "already filled by an earlier argument"),
    );
}

/// The arity check for a call that writes a `name:` or a `...`: every required
/// parameter the mapping left unfilled, named.
fn report_unfilled(filled: &[bool], sig: &MethodSig, call_span: Span, env: &mut Env<'_>) {
    let missing: Vec<String> = (0..sig.required())
        .filter(|index| !filled.get(*index).copied().unwrap_or(true))
        .map(|index| match sig.param_names.get(index) {
            Some(name) => format!("`${name}`"),
            None => format!("position {}", index + 1),
        })
        .collect();
    if missing.is_empty() {
        return;
    }
    env.diags.report(
        Diagnostic::error(
            code::E_ARITY_MISMATCH,
            format!("no argument for the parameter(s) {}", missing.join(", ")),
        )
        .with_primary(call_span, "called here"),
    );
}

/// A signature's parameter names as a call site would write them, for a
/// diagnostic's help line.
fn parameter_names(sig: &MethodSig) -> String {
    let fixed = match sig.variadic {
        true => sig.params.len().saturating_sub(1),
        false => sig.params.len(),
    };
    match sig.param_names.get(..fixed).unwrap_or(&sig.param_names) {
        [] => "none — this member takes no named argument".to_owned(),
        names => names
            .iter()
            .map(|name| format!("`{name}:`"))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// One argument against its parameter's declared type — [`check_expr`] for
/// every position but `rule:core-api/shape-rules` R2's trailing options bag, which is checked by
/// [`check_options_arg`] instead.
///
/// The fork exists because a bag is a *type* with no assignability rule: an
/// `rule:types/object-top` anonymous object infers to a [`Ty::Shape`], and a shape is never
/// assignable to a [`Ty::CoreShape`] — deliberately, since the two are checked
/// by opposite rules (width subtyping accepts an unnamed extra field, an
/// options bag refuses one). Routing the argument here rather than teaching
/// [`is_assignable`] about bags keeps that asymmetry in one place, and keeps
/// `{...}` in every *other* position meaning exactly what `rule:types/object-top` says.
pub(crate) fn check_arg(
    value: &Expr,
    expected: Option<TypeId>,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    check_arg_of(value, expected, None, live, scope, ctx, env)
}

/// [`check_arg`] with the signature of the call the argument is written in.
/// An options bag reads each option's mark against it ([`check_options_arg`]),
/// and with no signature every option is checked against its declared type
/// alone, which refuses a `tainted` value.
fn check_arg_of(
    value: &Expr,
    expected: Option<TypeId>,
    sig: Option<&MethodSig>,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    if let Some(id) = expected
        && matches!(env.interner.get(id), Ty::CoreShape(_))
    {
        return check_options_arg(value, id, sig, live, scope, ctx, env);
    }
    check_expr(value, expected, live, scope, ctx, env)
}

/// Which qualifier a parameter's classification admits that its declared type
/// does not spell — the two independent axes, answered separately.
///
/// A struct rather than the [`Qual`] itself so that the two questions stay
/// asked where they are answered: `admits_tainted_argument` needs the
/// signature's return type as well as the mark, and folding either answer into
/// the other is how one axis's rule ends up deciding the other's. Both false
/// is the ordinary case and takes [`check_arg`]'s unchanged path.
#[derive(Clone, Copy)]
struct Admitted {
    tainted: bool,
    secret: bool,
    /// The parameter is a `Core` row's, the one kind of signature that
    /// fills [`MethodSig::param_quals`], so [`reads_any_walk`] may widen it.
    core: bool,
    /// The call reads every argument whole ([`MethodSig::reads_whole_arguments`]),
    /// so `tainted` is admitted at every depth of it.
    everywhere: bool,
    /// The parameter is [`Qual::Launder`], so an array literal written there
    /// is checked against the tainted form of its type
    /// ([`check_arg_admitting_quals`]).
    launders: bool,
    /// The parameter is [`Qual::Neutral`], so an array literal written there
    /// is checked against the tainted form of its type when that type is an
    /// `array<…>` ([`check_arg_admitting_quals`]).
    neutral: bool,
    /// The parameter is [`Qual::Contagious`], so an array literal written
    /// there is checked against the tainted form of its type, and its type
    /// keeps `tainted` only where one of its entries has it
    /// ([`check_arg_admitting_quals`]).
    contagious: bool,
}

impl Admitted {
    /// Neither axis — every slot that is not a parameter of a classified row.
    const NONE: Self = Self {
        tainted: false,
        secret: false,
        core: false,
        everywhere: false,
        launders: false,
        neutral: false,
        contagious: false,
    };

    /// Whether the narrowed comparison is worth making at all: a qualifier
    /// to clear, or a `Core` walk to widen.
    fn any(self, want: TypeId, env: &Env<'_>) -> bool {
        self.tainted
            || self.secret
            || (self.core
                && (!walk_params(want, env).is_empty()
                    || declares_mixed(want, env.interner)
                    || matches!(env.interner.get(want), Ty::Callable)))
    }
}

/// [`check_arg`] for an argument at a parameter whose classification admits a
/// qualifier the declared type does not spell — `rule:security/unclassified-parameter-refuses-tainted`'s `tainted`
/// admission ([`admits_tainted_argument`]) or `rule:core-classes/secret-reveal`'s `secret` one
/// ([`admits_secret_argument`]), each cleared only where its own mark says so.
///
/// The argument is inferred against the parameter's declared type exactly as
/// anywhere else, because the expectation is what shapes an array literal and
/// an anonymous function; only the *comparison* is made against the narrowed
/// type. So a genuine mismatch here still reads `expected string, found int`
/// rather than naming a qualified type the member never declared. An argument
/// that contains a node the parser already refused is not compared at all, as
/// in [`check_expr`].
///
/// The inferred type is what comes back either way, qualifiers intact: what a
/// call *answers* is decided from the return type plus [`carries_contagion`],
/// and a caller that read a laundered type here would launder by argument.
///
/// [`check_arg`]'s options-bag fork is deliberately not repeated: a bag is a
/// [`Ty::CoreShape`], never one of the eight qualifiable atoms, so no slot that
/// reaches here is one.
fn check_arg_admitting_quals(
    value: &Expr,
    expected: TypeId,
    admitted: Admitted,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    let refused_before = env.refused_exprs;
    // An array literal takes the type it is checked against, and each element
    // is checked against that type's element. At a laundering parameter, such
    // as `Core\Html::attributes`' map, and at a neutral `array<…>` one, such as
    // `Core\Mail::send`'s recipients, it is checked against the tainted form,
    // so a tainted entry is admitted where it is written. The answer of either
    // carries no qualifier of its argument, so the literal's wider type reaches
    // nothing. Each element's own type stays recorded at its span.
    //
    // A contagious parameter, such as `Core\Html::mergeAttributes`' sets or
    // `Core\Str::join`'s list, takes the literal the same way. Its answer
    // carries the argument's `tainted`, so the literal's type keeps it only
    // when an entry has it, and an untainted literal still gives an untainted
    // answer.
    let literal = match &value.unparenthesized().kind {
        ExprKind::ArrayLiteral(items) => Some(items),
        _ => None,
    };
    let contagious = admitted.contagious && admitted.tainted;
    let neutral_list = admitted.neutral && matches!(env.interner.get(expected), Ty::Array(..));
    let widened = literal.is_some() && (admitted.launders || neutral_list || contagious);
    let expectation = if widened {
        super::quals::tainted_result(expected, env.interner)
    } else {
        expected
    };
    let mut actual = infer(value, Some(expectation), live, scope, ctx, env);
    if env.refused_exprs != refused_before {
        return actual;
    }
    if contagious
        && let Some(items) = literal
        && !literal_entries_carry_taint(items, env)
    {
        actual = super::quals::untainted_toward(actual, expected, env.interner);
    }
    let mut compared = actual;
    if admitted.tainted {
        compared = match admitted.everywhere {
            true => super::quals::untainted_toward(compared, expected, env.interner),
            false => untainted_entries(compared, expected, env.interner),
        };
    }

    if admitted.secret {
        compared = unsecret(compared, env.interner);
    }
    if admitted.core {
        compared = named_callable(compared, expected, env.interner);
    }
    if is_assignable(compared, expected, env.interner, env.graph, env.signatures) {
        note_float_widening(value, compared, expected, env);
        return actual;
    }
    // A walk of tainted elements, such as `Core\Request::bodyStream()`, fixed
    // its element in its own class, so `tainted_walks` taints the declared
    // walk's element instead of clearing the argument's.
    let walks = if admitted.tainted {
        tainted_walks(expected, env.interner)
    } else {
        expected
    };
    let tainted_walk = walks != expected
        && is_assignable(compared, walks, env.interner, env.graph, env.signatures);
    // A `Core` row's `mixed` takes a `secret` value, which plain `mixed` does
    // not (`mixed_admitting_secret` says why).
    let core_secret = admitted.core && {
        let widened = mixed_admitting_secret(expected, env.interner);
        widened != expected
            && is_assignable(compared, widened, env.interner, env.graph, env.signatures)
    };
    if !tainted_walk && !core_secret && !(admitted.core && reads_any_walk(compared, expected, env))
    {
        report_mismatch(value.span, expected, actual, env);
    }
    actual
}

/// The type to compare a callable with at a positional `callable` parameter of
/// a `Core` member. Those parameters name a method, as `Core\Router::url` and
/// `Core\Attributes::get` do, and the member never calls it. So a method with a
/// `secret` result is a bare `callable` there. The options of a `Core` member
/// are called, and [`super::quals::bare_callable_option`] decides those.
/// `crates/nvs-stdlib/tests/security_claims.rs` lists the members, so a new one
/// is read before it ships.
fn named_callable(actual: TypeId, expected: TypeId, interner: &mut TypeInterner) -> TypeId {
    if matches!(interner.get(expected), Ty::Callable)
        && matches!(interner.get(actual), Ty::CallableSig { .. })
    {
        interner.callable()
    } else {
        actual
    }
}

/// Whether an array literal written as an argument has an entry whose type
/// carries `tainted`. Each entry's type is the one
/// `check_array_literal` recorded in [`Env::argument_element_types`]. A nested
/// literal is read entry by entry, because its own type is the one it was
/// checked against. A spread, or an entry with no recorded type, counts as
/// tainted, so a doubt keeps the qualifier.
pub(crate) fn literal_entries_carry_taint(items: &[ArrayItem], env: &Env<'_>) -> bool {
    items.iter().any(|item| {
        if item.spread {
            return true;
        }
        if let ExprKind::ArrayLiteral(nested) = &item.value.unparenthesized().kind {
            return literal_entries_carry_taint(nested, env);
        }
        env.argument_element_types
            .get(&item.value.span)
            .is_none_or(|&ty| carries_tainted(ty, env.interner))
    })
}

/// Whether a `Core` parameter declared as a walk, such as
/// `Core\Json::encodeEach`'s `Iterable<mixed>` or `Core\Json::decodeEach`'s
/// walk of `tainted bytes`, takes `actual`, a walk of a narrower element.
/// `Iterator<T>` is invariant everywhere else ([`super::assign`]'s
/// `class_satisfied` says why), and a generator of `Product`s, or of plain
/// `bytes`, is still the argument a program means. A `Core` member only ever
/// reads a walk's elements through `current()`, so the element is an output
/// position there and widening it stores nothing a narrower reader could see.
/// An array needs no admission: `array<T>` is covariant already.
fn reads_any_walk(actual: TypeId, expected: TypeId, env: &mut Env<'_>) -> bool {
    let Some(element) = walk_element(actual, env) else {
        return false;
    };
    walk_params(expected, env)
        .into_iter()
        .any(|declared| is_assignable(element, declared, env.interner, env.graph, env.signatures))
}

/// The element `ty` gives a `foreach`, when it is an `Iterable<T>`, an
/// `Iterator<T>` or a class that implements one. An array answers `None`.
pub(crate) fn walk_element(ty: TypeId, env: &mut Env<'_>) -> Option<TypeId> {
    let Ty::Class(qname, args) = env.interner.get(ty).clone() else {
        return None;
    };
    // Only the value pair is a walk here: a `Core` member reads a walk through
    // `iterate()` and `current()`, which the keyed pair does not answer
    // (`rule:iteration/keyed-interfaces`).
    if qname.is_reserved_global_interface() {
        let short = qname.short_name();
        return (short == nvs_hir::interfaces::ITERABLE || short == nvs_hir::interfaces::ITERATOR)
            .then(|| args.first().copied())
            .flatten();
    }
    let (_, element) =
        crate::signatures::resolve_iteration_element(&qname, env.signatures, env.graph)?;
    Some(crate::generics::with_class_args(
        &qname,
        &args,
        element,
        env.interner,
    ))
}

/// The element of each `Iterable<T>` or `Iterator<T>` that `declared` is, or
/// is a union of.
fn walk_params(declared: TypeId, env: &Env<'_>) -> Vec<TypeId> {
    match env.interner.get(declared) {
        Ty::Class(q, args) if args.len() == 1 && q.is_reserved_global_interface() => vec![args[0]],
        Ty::Union(members) => members
            .iter()
            .flat_map(|&member| walk_params(member, env))
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether this call's result carries `tainted` — `rule:security/unclassified-parameter-refuses-tainted`'s contagion,
/// asked of the arguments that actually filled a [`Qual::Contagious`]
/// parameter, or a [`Qual::Reveal`] one.
///
/// `Reveal` is here for `Contagious`'s reason and not for [`Qual::Launder`]'s:
/// `rule:core-classes/secret-reveal`'s mark removes `secret`, which says nothing about where the
/// value came from, so `Core\Secret::reveal` over a `tainted secret string`
/// answers a `tainted string`. A `Reveal` that did not carry contagion would
/// launder the other axis for free, which is the one thing an escape hatch on
/// this axis must not do.
///
/// Answered from the slots rather than from the argument list, because which
/// parameter an argument filled is the whole question and a `name:` argument
/// does not fill the one it was written at. A caller reads it before
/// [`resolved_call`] takes the slots by value.
///
/// The argument is asked with [`carries_tainted`] and not [`is_tainted`],
/// because [`check_arg_admitting_quals`] admitted it with [`untainted`]'s
/// reach: an argument admitted as a union or an array whose taint the atom
/// question cannot see would be laundered by the call that took it.
///
/// **An extension's argument is asked with the classifier's full answer**,
/// [`super::quals::may_carry_outside_text`], which steps into a shape, an
/// object's properties and `mixed` (`rule:security/extension-contagion`). An
/// extension's result is a new value its native code builds from everything
/// it was handed, so a shape argument such as the image component's plan,
/// whose `Core\Bytes::Source` may be an upload, makes the result tainted. A
/// `Core` row keeps [`carries_tainted`], because no row writes a shape
/// argument's text into its result ([`MethodSig::reads_whole_arguments`]).
pub(crate) fn carries_contagion(
    sig: &MethodSig,
    slots: &[ArgSlot],
    arg_types: &[TypeId],
    interner: &TypeInterner,
) -> bool {
    let carries = match sig.reads_whole_arguments() {
        true => super::quals::may_carry_outside_text,
        false => carries_tainted,
    };
    slots.iter().zip(arg_types).any(|(slot, &ty)| {
        matches!(
            slot,
            ArgSlot::Param(index)
                if matches!(sig.qual_at(*index), Some(Qual::Contagious | Qual::Reveal))
        ) && carries(ty, interner)
    })
}

/// [`carries_contagion`] for an argument whose walk gives `tainted` values, such
/// as a class of the program that implements `Iterator<tainted bytes>`.
pub(crate) fn walk_carries_contagion(
    sig: &MethodSig,
    slots: &[ArgSlot],
    arg_types: &[TypeId],
    env: &mut Env<'_>,
) -> bool {
    slots.iter().zip(arg_types).any(|(slot, &ty)| {
        matches!(
            slot,
            ArgSlot::Param(index)
                if matches!(sig.qual_at(*index), Some(Qual::Contagious | Qual::Reveal))
        ) && super::quals::walks_tainted(ty, env)
    })
}

/// Whether a contagious option of this call's bag took a `tainted` value, so
/// the call's answer carries `tainted` as it does for a contagious parameter
/// ([`carries_contagion`]). [`check_options_arg`] records the bag in
/// [`Env::contagious_bags`] when it types the option.
pub(crate) fn bag_carries_contagion(
    sig: &MethodSig,
    slots: &[ArgSlot],
    args: &[Arg],
    env: &Env<'_>,
) -> bool {
    let Some(options) = options_param(sig, env.interner) else {
        return false;
    };
    slots.iter().zip(args).any(|(slot, arg)| {
        *slot == ArgSlot::Param(options) && env.contagious_bags.contains(&arg.value.span)
    })
}

/// The arguments of a call, and none for a method reference.
pub(crate) fn call_list(args: &CallArgs) -> &[Arg] {
    match args {
        CallArgs::List(list) => list,
        CallArgs::MethodRef => &[],
    }
}

/// What an option marked `qual` admits, asked as [`check_args`] asks it of a
/// positional parameter. A [`Qual::Contagious`] option admits `tainted` only
/// where the call's answer can carry it back, which is
/// [`admits_tainted_argument_at`]'s rule for a parameter.
fn option_admitted(qual: Option<Qual>, sig: &MethodSig, interner: &mut TypeInterner) -> Admitted {
    let tainted = match (qual, sig.rare().contagious_return) {
        (Some(Qual::Contagious), Some(_)) => true,
        (qual, _) => super::quals::admits_tainted_argument(qual, sig.return_ty, interner),
    };
    Admitted {
        tainted,
        secret: admits_secret_argument(qual),
        core: !sig.param_quals.is_empty(),
        everywhere: sig.reads_whole_arguments(),
        launders: qual == Some(Qual::Launder),
        neutral: qual == Some(Qual::Neutral),
        contagious: qual == Some(Qual::Contagious),
    }
}

/// `rule:core-api/shape-rules` R2's options bag at a call site: it must be written out as an
/// anonymous object (or omitted, which never reaches here), every field must be
/// an option the member declares, and each field's value must be assignable to
/// that option's own declared type.
///
/// **And `rule:core-api/shape-parameter`'s shape parameter, on the same terms.** Both intern to
/// [`Ty::CoreShape`](crate::ty::Ty::CoreShape), so both are checked here; the
/// one rule a bag never reaches is the missing-required-key refusal below,
/// because a bag's every field is optional.
///
/// **Two passes, because the arm `rule:core-api/shape-arms-are-disjoint` selects
/// cannot be chosen before the values are typed.** The first checks each written
/// value against its *merged* slot — the union of what the arms declare for that
/// key — so a value any arm would
/// accept is not refused before its arm is known, and reports the two mistakes
/// the merge does settle: a key no arm declares at all, and a key written
/// twice. [`select_arm`] then picks the arm, and [`report_against_arm`] holds
/// the literal to that one arm. For a bag and for a one-arm shape the arm is
/// the merged list itself, so the second pass is exactly the refusal the first
/// one used to make and nothing about either changed.
///
/// **A bag's option is checked by its mark, as a positional parameter is**
/// (`rule:security/unclassified-parameter-refuses-tainted`). `sig` is the call's
/// signature, and [`option_admitted`] asks it what each mark admits. A
/// contagious option that took a `tainted` value puts the bag in
/// [`Env::contagious_bags`], so the answer carries `tainted`. With no `sig`,
/// and for a shape parameter's field, the declared type alone decides, and a
/// `tainted` value is refused.
///
/// Returns the bag's own type either way, so one malformed bag never also
/// produces an `E_TYPE_MISMATCH` for the same span.
///
/// **Why the literal must be written here.** A bag has no runtime
/// representation at all: `nvs_ir::lower::lower_call_args` flattens it into
/// one ordinary argument per declared option, taking the written value where
/// there is one and the option's default where there is not. A variable
/// holding a shape could not be flattened without a per-call runtime lookup
/// per option, which is the allocation-on-the-common-path that
/// `nvs_stdlib::registry`'s own docs record rejecting.
pub(crate) fn check_options_arg(
    value: &Expr,
    options_ty: TypeId,
    sig: Option<&MethodSig>,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    let Ty::CoreShape(shape) = env.interner.get(options_ty).clone() else {
        return check_expr(value, Some(options_ty), live, scope, ctx, env);
    };
    let shape = &shape;
    let options = &shape.fields;
    let bag_sig = sig.filter(|_| shape.is_options_bag());
    let ExprKind::AnonObject(fields) = &value.kind else {
        // Walked anyway, so a local it reads is still marked live and its own
        // errors are still reported — the argument is wrong, not unwritten.
        infer(value, None, live, scope, ctx, env);
        let names = option_names(options);
        env.diags.report(
            Diagnostic::error(
                code::E_OPTIONS_NOT_AN_ANON_OBJECT,
                "an options argument must be written out as `{...}` at the call site",
            )
            .with_primary(value.span, "not written as `{...}` here")
            .with_help(format!(
                "the options are flattened into one argument each at the call, so they cannot \
                 come from a variable — write the ones you want inline: {names}"
            )),
        );
        return options_ty;
    };
    let mut written: Vec<WrittenKey<'_>> = Vec::with_capacity(fields.len());
    for field in fields {
        let before = env.diags.len();
        let name = span_text(env.src, field.name);
        let slot = options.iter().find(|option| option.name == name);
        let declared = slot.map(|option| option.ty);
        let admitted = match (slot, bag_sig) {
            (Some(option), Some(sig)) => option_admitted(option.qual, sig, env.interner),
            _ => Admitted::NONE,
        };
        let ty = match slot {
            // `rule:core-api/shape-flattens-at-the-abi`'s classification, which is on the field: a sink key
            // is checked here so that its refusal can say what to do about it.
            Some(option) if option.qual == Some(Qual::Sink) => {
                check_shape_field(&field.value, option, live, scope, ctx, env)
            }
            // The option's mark admits a qualifier its declared type does not
            // write, as a positional parameter's does.
            Some(option) if admitted.tainted || admitted.secret => {
                let ty = check_arg_admitting_quals(
                    &field.value,
                    option.ty,
                    admitted,
                    live,
                    scope,
                    ctx,
                    env,
                );
                if matches!(option.qual, Some(Qual::Contagious | Qual::Reveal))
                    && carries_tainted(ty, env.interner)
                {
                    env.contagious_bags.insert(value.span);
                }
                ty
            }
            // A `Core` option declared `mixed` takes a `secret` value, as a
            // `Core` `mixed` parameter does (`mixed_admitting_secret` says
            // why). A sink that reads the option finds it in
            // [`Env::secret_options`].
            _ => {
                let declared = declared.map(|ty| mixed_admitting_secret(ty, env.interner));
                match declared {
                    Some(want) if matches!(env.interner.get(want), Ty::Callable) => {
                        check_callable_option(&field.value, name, want, live, scope, ctx, env)
                    }
                    _ => check_arg(&field.value, declared, live, scope, ctx, env),
                }
            }
        };
        if crate::expr::quals::contains_secret(ty, env.interner) {
            env.secret_options.insert(field.value.span);
        }
        if let Some(option) = slot {
            crate::capability::note_option(value.span, option, &field.value, env);
        }
        // `nvs_stdlib::registry::CoreTy::Keys` on a whole option, such as
        // `Core\Arr::groupCounts`'s `by`: what the callback returns becomes a key.
        // [`check_key_marks`] checks it once the call's answer is known.
        if slot.is_some_and(|option| option.text == ParamText::Keys(KeyOrigin::Values))
            && env.diags.len() == before
            && let Some(keys) = key_values(ty, env.interner)
        {
            env.key_options.push((field.value.span, keys));
        }
        // A path field — `Db\Settings`' `path` — resolves a written relative path
        // as a path parameter does. See [`crate::paths`].
        if slot.is_some_and(|option| option.text == nvs_stdlib::registry::ParamText::Path) {
            crate::paths::resolve_literal(&field.value, env);
        }
        if declared.is_none() {
            let names = option_names(options);
            env.diags.report(
                Diagnostic::error(
                    code::E_UNKNOWN_OPTION,
                    format!("`{name}` is not an option of this member"),
                )
                .with_primary(field.span, "no such option")
                .with_help(format!("the options are: {names}")),
            );
        } else if written.iter().any(|key| key.name == name) {
            env.diags.report(
                Diagnostic::error(
                    code::E_DUPLICATE_DECLARATION,
                    format!("the option `{name}` is given twice"),
                )
                .with_primary(field.span, "already set above"),
            );
        }
        written.push(WrittenKey {
            name,
            span: field.span,
            ty,
        });
    }
    // `rule:core-api/shape-arms-are-disjoint`'s *exactly one arm accepts it*, which is where the rest of
    // the exact-key check lives. One arm is the ordinary case and every bag,
    // and there the arm is the merged list itself — so what follows is the
    // missing-required-key refusal this function has always made, asked of a
    // list that a two-armed shape narrows first.
    let arm = select_arm(shape, &written, env);
    report_against_arm(value, shape, arm, &written, env);
    options_ty
}

/// [`check_arg`] for an option declared `callable`. A function whose result
/// contains a `secret` is taken only where the member does not show the result
/// ([`super::quals::bare_callable_option`]). The type that comes back is the
/// function's own, so a check after the call still sees the `secret`.
fn check_callable_option(
    value: &Expr,
    name: &str,
    want: TypeId,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    let refused_before = env.refused_exprs;
    let actual = infer(value, Some(want), live, scope, ctx, env);
    if env.refused_exprs != refused_before {
        return actual;
    }
    let compared = super::quals::bare_callable_option(actual, name, env.interner);
    if !is_assignable(compared, want, env.interner, env.graph, env.signatures) {
        report_mismatch(value.span, want, actual, env);
    }
    actual
}

/// [`check_arg`] for a shape key `rule:core-api/shape-flattens-at-the-abi` classifies [`Qual::Sink`] —
/// `Db\Settings`'s `host` and its `path`, which are the two the registry
/// declares.
///
/// **The check is the ordinary one and stays so.** The declared type is the
/// plain atom, so [`is_assignable`] refuses a `tainted` value with no help
/// from the mark; what the mark buys is the *diagnostic*. `rule:core-classes/db-capabilities` gives a
/// host no launderer — no string check can establish that an address is safe
/// to send a credential to — so a reader told only "expected `string`, found
/// `tainted string`" has nowhere to go, and `Core\Taint::assertTrusted` is the
/// one way through that exists. A key whose type also accepts a sink's
/// carrier, such as `Ldap\Settings`' `base`, has a launderer, and the help
/// names it instead ([`carrier_help`]).
///
/// **The help is attached here and not at an ordinary sink parameter**, where
/// the same refusal has a different answer: a `tainted` value at
/// `Core\Db::query`'s statement text is a bound parameter's job (`rule:security/sink-predicate`
/// ) and at the HTML sink it is `Core\Html::escape`'s, so naming the escape
/// hatch there would push the wrong fix at every one of them. A parameter
/// that accepts a carrier has a launderer of its own, and
/// [`check_carrier_arg`] names it.
fn check_shape_field(
    value: &Expr,
    field: &crate::ty::CoreShapeField,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    // `infer` rather than `check_expr`, for [`check_arg_admitting_quals`]'
    // reason: the expectation still shapes an array literal or an anonymous function, and
    // the comparison is made here so that exactly one of the two branches
    // below reports the refusal.
    let actual = infer(value, Some(field.ty), live, scope, ctx, env);
    if is_assignable(actual, field.ty, env.interner, env.graph, env.signatures) {
        note_float_widening(value, actual, field.ty, env);
        return actual;
    }
    // Only where the qualifier is the whole objection. A `tainted int` at a
    // `string` key is two mistakes, and `Core\Taint::assertTrusted` fixes
    // neither of them — that one reads as the plain mismatch it is.
    let laundered = untainted(actual, env.interner);
    let qualifier_alone = carries_tainted(actual, env.interner)
        && is_assignable(laundered, field.ty, env.interner, env.graph, env.signatures);
    let Some(mut diag) = mismatch(value.span, field.ty, actual, env) else {
        return actual;
    };
    if qualifier_alone {
        diag = match carrier_help(field.ty, env) {
            Some(carrier) => carrier.attach(diag, value, env),
            None => diag.with_help(format!(
                "`{}` is a sink and no `Core` member launders one for it: the only way \
                 through is `Core\\Taint::assertTrusted($value, $reason)`, which is forbidden \
                 by default, greppable, and carries in the source the reason the value can be \
                 trusted",
                field.name
            )),
        };
    }
    env.diags.report(diag);
    actual
}

/// The help for a `tainted` value at a parameter that accepts a sink's
/// carrier, or `None` for a parameter that accepts none.
///
/// Two sinks have a carrier, and each is answered by its own launderers only:
/// `rule:security/outbound-url-is-a-sink`'s `Core\Http\Target`, which only
/// `Core\Http::allowUrl` returns, and `rule:core-classes/ldap-dn-is-the-launderer`'s
/// `Core\Ldap\Dn`, which `of` and `child` build. Naming them cannot push the
/// wrong fix.
fn carrier_help(expected: TypeId, env: &mut Env<'_>) -> Option<Carrier> {
    // The two names are built once per process, and each check clones them.
    static NAMES: std::sync::LazyLock<[QName; 2]> = std::sync::LazyLock::new(|| {
        [
            QName::parse(r"Core\Http\Target"),
            QName::parse(r"Core\Ldap\Dn"),
        ]
    });
    let [target, dn] = *env.carriers.get_or_insert_with(|| {
        [
            env.interner.class(NAMES[0].clone()),
            env.interner.class(NAMES[1].clone()),
        ]
    });
    let mut admits =
        |carrier| is_assignable(carrier, expected, env.interner, env.graph, env.signatures);
    if admits(target) {
        Some(Carrier {
            help: Cow::Borrowed(
                "a `tainted` URL is a sink: pass it through `Core\\Http::allowUrl($url)` first, \
                 which checks the address and returns the `Core\\Http\\Target` this parameter \
                 accepts",
            ),
            launderer: Some(Cow::Borrowed(r"Core\Http::allowUrl")),
        })
    } else if admits(dn) {
        Some(Carrier {
            help: Cow::Borrowed(
                "a `tainted` DN is a sink: build it with `Core\\Ldap\\Dn::of($attribute, \
                 $value)` or `$dn->child($attribute, $value)`, which escape the value and \
                 return the `Core\\Ldap\\Dn` this parameter accepts",
            ),
            launderer: None,
        })
    } else {
        None
    }
}

/// The launderers of a sink's carrier, as [`carrier_help`] names them, or of
/// a sink parameter, as [`sink_help`] names them.
struct Carrier {
    help: Cow<'static, str>,
    /// The call that takes the refused value as its one argument and returns
    /// the carrier, which is what makes it a fix
    /// (`rule:ide/a-quick-fix-is-a-diagnostics-own-suggestion`). `Dn::of`
    /// also needs an attribute name, which nothing here knows, so the DN has
    /// none.
    launderer: Option<Cow<'static, str>>,
}

/// A [`Qual::Sink`] parameter an argument fills, as its help line reads it:
/// what the parameter's text names, and the `Core` class whose row it is.
#[derive(Clone, Copy)]
struct SinkSite {
    text: ParamText,
    class: Option<&'static str>,
}

/// The [`SinkSite`] of `slot`, or `None` where the parameter is no sink.
fn sink_site(sig: &MethodSig, slot: ArgSlot) -> Option<SinkSite> {
    let ArgSlot::Param(index) = slot else {
        return None;
    };
    matches!(sig.qual_at(index), Some(Qual::Sink)).then(|| SinkSite {
        text: sig.text_at(index),
        class: sig.core_class,
    })
}

/// The help for a `tainted` argument refused at a sink parameter: the
/// launderer of that sink (`rule:security/launderers-are-sink-named`).
///
/// A path is answered by `Core\IO::within`, whichever class takes it. SQL text
/// is answered by a bound parameter, and a table or column name by
/// `Core\Db::quoteIdentifier`. `Core\Html::fromSource`'s source is answered by
/// `sanitize` and `Core\Taint::assertTrusted`. Any other sink is answered by the launderers of
/// its own class ([`crate::core_lib::sink_launderers`]), and a class with none
/// names `Core\Taint::assertTrusted`.
fn sink_help(site: SinkSite) -> Carrier {
    if site.text == ParamText::Path {
        return Carrier {
            help: Cow::Borrowed(
                "a file path cannot be `tainted`. Check it with `Core\\IO::within($base, \
                 $path)`, which returns the path inside `$base` and throws an error for a path \
                 that leaves it",
            ),
            launderer: None,
        };
    }
    let class = site.class.unwrap_or_default();
    if class == r"Core\Db" || class.starts_with(r"Core\Db\") {
        return Carrier {
            help: Cow::Borrowed(
                "SQL text cannot be `tainted`. Write a `?` in the SQL and pass the value as a \
                 bound parameter. A table or column name goes through `Core\\Db::quoteIdentifier`",
            ),
            launderer: None,
        };
    }
    // `Core\Html::fromSource`'s source, the class's one sink. Its launderers
    // return a `Markup` and not text for this parameter, so the help names the
    // two repairs that fit (`rule:core-classes/html-to-source`).
    if class == r"Core\Html" {
        return Carrier {
            help: Cow::Borrowed(
                "this HTML cannot be `tainted`. For HTML from a visitor, `Core\\Html::sanitize` \
                 returns safe markup. If you know who wrote it, write \
                 `Core\\Taint::assertTrusted($value, $reason)` first",
            ),
            launderer: None,
        };
    }
    let launderers = crate::core_lib::sink_launderers(class);
    if launderers.is_empty() {
        return Carrier {
            help: Cow::Borrowed(
                "no `Core` method makes text safe for this parameter. If you know the value is \
                 safe, write `Core\\Taint::assertTrusted($value, $reason)` with the reason",
            ),
            launderer: None,
        };
    }
    let names = launderers
        .iter()
        .map(|launderer| format!("`{}`", launderer.name))
        .collect::<Vec<_>>()
        .join(" or ");
    let launderer = match launderers.as_slice() {
        [only] if only.one_argument => Some(Cow::Owned(only.name.clone())),
        _ => None,
    };
    Carrier {
        help: Cow::Owned(format!(
            "this parameter cannot take `tainted` text. {names} makes the text safe for it"
        )),
        launderer,
    }
}

impl Carrier {
    /// Adds the help to `diag`, and the call that wraps `value` in the
    /// launderer. The wrap is an alternative: the launderer checks the value
    /// at run time and may throw, and it is the author's choice over
    /// declaring the value trusted another way.
    fn attach(&self, diag: Diagnostic, value: &Expr, env: &Env<'_>) -> Diagnostic {
        let diag = diag.with_help(self.help.clone());
        match &self.launderer {
            Some(call) => diag.with_alternative_fix(
                value.span,
                format!("{call}({})", span_text(env.src, value.span)),
                format!("pass it through `{call}`"),
            ),
            None => diag,
        }
    }
}

/// [`check_expr`] for an argument at a parameter that accepts a sink's
/// carrier ([`carrier_help`]) or at a sink parameter (`site`, [`sink_help`]),
/// which names the launderer when `tainted` is the whole objection.
///
/// It is [`check_shape_field`]'s help for an ordinary parameter. The guards
/// are [`check_expr`]'s, and a parenthesised argument is left to it, because
/// its `Paren` arm re-enters there and would report the mismatch a second time.
/// A sink parameter is text, never a callable, so [`check_expr`]'s callable
/// refusal has nothing to add here.
fn check_carrier_arg(
    value: &Expr,
    expected: TypeId,
    site: Option<SinkSite>,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    if matches!(value.kind, ExprKind::Paren(_)) {
        return check_expr(value, Some(expected), live, scope, ctx, env);
    }
    let refused_before = env.refused_exprs;
    let errors_before = env.diags.error_count();
    let actual = infer(value, Some(expected), live, scope, ctx, env);
    if env.refused_exprs != refused_before || env.diags.error_count() != errors_before {
        return actual;
    }
    if is_assignable(actual, expected, env.interner, env.graph, env.signatures) {
        note_float_widening(value, actual, expected, env);
        return actual;
    }
    let laundered = untainted(actual, env.interner);
    let qualifier_alone = carries_tainted(actual, env.interner)
        && is_assignable(laundered, expected, env.interner, env.graph, env.signatures);
    let Some(mut diag) = mismatch(value.span, expected, actual, env) else {
        return actual;
    };
    if qualifier_alone {
        if let Some(carrier) = carrier_help(expected, env) {
            diag = carrier.attach(diag, value, env);
        } else if let Some(site) = site {
            diag = sink_help(site).attach(diag, value, env);
        }
    }
    env.diags.report(diag);
    actual
}

/// Whether the merged slot for this key accepts the value written there — i.e.
/// whether the first pass stayed quiet about it, which is the only thing
/// [`report_against_arm`] asks this.
fn merged_accepts(shape: &crate::ty::CoreShape, key: &WrittenKey<'_>, env: &mut Env<'_>) -> bool {
    shape
        .fields
        .iter()
        .find(|field| field.name == key.name)
        .is_some_and(|field| {
            is_assignable(key.ty, field.ty, env.interner, env.graph, env.signatures)
        })
}

/// One key a call site wrote in an options object or anonymous object: its name, where it
/// was written, and the type its value checked to.
///
/// The type is what `rule:core-api/shape-arms-are-disjoint`'s arm selection needs and the reason the
/// selection cannot happen first — an arm accepts on its keys *and* on its
/// values, so every value is typed against the merged slot before any arm is
/// chosen.
struct WrittenKey<'src> {
    name: &'src str,
    span: Span,
    ty: TypeId,
}

/// `rule:core-api/shape-arms-are-disjoint`'s arm selection: the arm that accepts the written literal, or —
/// where none does, which is the call site's error — the arm it is closest to.
///
/// An arm **accepts** when every written key is one it declares, every key it
/// requires is written, and every written value is assignable to the type it
/// declares for that key. At most one can, since the arms are pairwise disjoint
/// and `nvs_stdlib::registry`'s `a_shapes_arms_are_pairwise_disjoint` refuses a
/// roster where they are not — so this returns the first accepting arm without
/// looking for a second, and two accepting would be a registry bug that test
/// has already failed on.
///
/// Where none accepts, the answer is the arm with the **fewest** mistakes of
/// those three kinds, ties going to declaration order. That is what makes the
/// diagnostic name the form the caller was evidently writing:
/// `{ driver: Driver::Sqlite, path: …, host: … }` misses the SQLite arm by one
/// key and the server arm by five, so it is answered with "`host` is not a key
/// of this form" rather than with the four keys the server arm would want. A
/// wrong *value* counts the same as a wrong key deliberately: weighting the
/// discriminant would be a second, weaker spelling of the disjointness the
/// types already carry, which is the same argument
/// `rule:core-api/shape-arms-are-disjoint` makes against naming a discriminant
/// field at all.
fn select_arm(
    shape: &crate::ty::CoreShape,
    written: &[WrittenKey<'_>],
    env: &mut Env<'_>,
) -> usize {
    let mut best = (0, usize::MAX);
    for (index, arm) in shape.arms.iter().enumerate() {
        let mut mistakes = 0;
        for key in written {
            match arm.iter().find(|field| field.name == key.name) {
                None => mistakes += 1,
                Some(field)
                    if !is_assignable(
                        key.ty,
                        field.ty,
                        env.interner,
                        env.graph,
                        env.signatures,
                    ) =>
                {
                    mistakes += 1;
                }
                Some(_) => {}
            }
        }
        mistakes += arm
            .iter()
            .filter(|field| field.required && !written.iter().any(|key| key.name == field.name))
            .count();
        if mistakes == 0 {
            return index;
        }
        if mistakes < best.1 {
            best = (index, mistakes);
        }
    }
    best.0
}

/// The literal held to the one arm [`select_arm`] chose: a key that arm does
/// not declare, a key it requires that the literal did not carry, and a value
/// its own declaration refuses.
///
/// Reports nothing when the arm accepts, which is every call this function has
/// ever made for a bag or a one-arm shape.
///
/// **Three refusals, and no code of its own for any of them.** A key belonging
/// to another arm is still not a key of *this* call, so it is the
/// `E_UNKNOWN_OPTION` the merged pass reports for a key no arm declares, with
/// the selected arm's keys named instead of the merged list's. A missing
/// required key is an `E_ARITY_MISMATCH` because each key flattens into one ABI
/// argument (`rule:core-api/shape-flattens-at-the-abi`), so a literal short of
/// one is a call one argument short. A value the arm refuses is the ordinary
/// [`report_mismatch`], naming the type that arm declares — which is how
/// `driver: Driver::Sqlite` written against the server arm reads as the four
/// cases it is not.
fn report_against_arm(
    value: &Expr,
    shape: &crate::ty::CoreShape,
    arm: usize,
    written: &[WrittenKey<'_>],
    env: &mut Env<'_>,
) {
    let Some(fields) = shape.arms.get(arm) else {
        return;
    };
    for key in written {
        match fields.iter().find(|field| field.name == key.name) {
            // Reported already, against the merged list, and with the same
            // code: a key no arm declares is a typo and not a wrong form.
            None if !shape.fields.iter().any(|field| field.name == key.name) => {}
            None => {
                let names = option_names(fields);
                env.diags.report(
                    Diagnostic::error(
                        code::E_UNKNOWN_OPTION,
                        format!("`{}` is not a key of the form this object uses", key.name),
                    )
                    .with_primary(key.span, "not a key of this form")
                    .with_help(format!(
                        "the keys of the form the other values select are: {names}"
                    )),
                );
            }
            // Reported already where the *merged* slot refuses it too, since a
            // value no arm accepts is one mistake and reads as one diagnostic.
            // This arm is the value that some other arm would have taken.
            Some(field)
                if !is_assignable(key.ty, field.ty, env.interner, env.graph, env.signatures)
                    && merged_accepts(shape, key, env) =>
            {
                report_mismatch(key.span, field.ty, key.ty, env);
            }
            Some(_) => {}
        }
    }
    let names: Vec<&str> = written.iter().map(|key| key.name).collect();
    for name in missing_required_keys(fields, &names) {
        let required = required_key_names(fields);
        env.diags.report(
            Diagnostic::error(
                code::E_ARITY_MISMATCH,
                format!("this member requires the shape key `{name}`"),
            )
            .with_primary(value.span, format!("`{name}` is not given"))
            .with_help(format!("the keys this member requires are: {required}")),
        );
    }
}

/// The keys the merged field list requires that a written literal does not
/// carry, in the list's own declaration order.
///
/// Pure, and separated from [`check_options_arg`] for that: the rule is
/// testable without a registry row declaring a shape parameter, which no row
/// does yet.
fn missing_required_keys<'a>(
    options: &'a [crate::ty::CoreShapeField],
    written: &[&str],
) -> Vec<&'a str> {
    options
        .iter()
        .filter(|option| option.required && !written.contains(&option.name.as_str()))
        .map(|option| option.name.as_str())
        .collect()
}

/// [`missing_required_keys`]' answer as the list a diagnostic names — the
/// required keys only, where [`option_names`] names every key the member
/// declares.
fn required_key_names(options: &[crate::ty::CoreShapeField]) -> String {
    options
        .iter()
        .filter(|option| option.required)
        .map(|option| option.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// `rule:http-server/a-non-idempotent-retry-needs-an-idempotency-key` at its compile-time half: a request member whose verb repeats
/// an *effect* — `Core\Http\Client::post` — may not ask for retries without an
/// idempotency key.
///
/// **This is reportable at all only because of `rule:core-api/shape-rules` R2.** The verb is the
/// member's own name and the bag has to be written out as a literal at the call
/// site ([`check_options_arg`] is the refusal that makes it so), so both halves
/// of the rule's question are in hand while compiling — which is the payoff R2 was
/// designed for, arriving in a place nobody planned it for. Where the verb is
/// genuinely dynamic, the rule moves the check to the send itself, the
/// `request(Core\Http\Method, …)` member, which throws before the *first* attempt.
///
/// Which members carry the obligation, and the two option names it is written
/// over, are `nvs_stdlib::registry::idempotent_retry_rule`'s — this pass holds
/// no copy of either spelling, so a renamed option cannot leave the rule
/// looking for a name no row writes.
///
/// **Asked of every anonymous object in the call, not of the trailing argument.**
/// A bag written by name (`options: {...}`) is not last, and the alternative —
/// re-deriving which argument filled the [`Ty::CoreShape`] parameter — is the
/// slot mapping this function is deliberately not handed. The overreach that
/// buys is an anonymous object at the *URL* position naming `retryAttempts`,
/// which is an `E_TYPE_MISMATCH` in the same breath.
///
/// An omitted `retryAttempts` obliges nothing, and that is the registry's
/// judgement rather than this pass's leniency: `IdempotentRetry::asks` owns
/// why.
pub(crate) fn reject_keyless_retry(
    qname: &QName,
    member: &str,
    args: &CallArgs,
    env: &mut Env<'_>,
) {
    let Some(rule) = nvs_stdlib::registry::idempotent_retry_rule(qname.as_str(), member) else {
        return;
    };
    let CallArgs::List(list) = args else {
        return;
    };
    for arg in list {
        let ExprKind::AnonObject(fields) = &arg.value.kind else {
            continue;
        };
        let Some(asked) = fields
            .iter()
            .find(|field| span_text(env.src, field.name) == rule.asks)
        else {
            continue;
        };
        if fields
            .iter()
            .any(|field| span_text(env.src, field.name) == rule.key)
        {
            return;
        }
        env.diags.report(
            Diagnostic::error(
                code::E_RETRY_WITHOUT_IDEMPOTENCY_KEY,
                format!(
                    "`{qname}::{member}` asks for retries without `{}`",
                    rule.key
                ),
            )
            .with_primary(asked.span, "retries asked for here")
            .with_help(format!(
                "a repeated `{}` is a second effect rather than a second question, so an attempt \
                 needs an identity the server can recognise: add `{}: \"...\"` to the same bag, \
                 sent as `Idempotency-Key` and identical across attempts",
                member.to_uppercase(),
                rule.key
            )),
        );
        return;
    }
}

/// The body keys as a sentence reads them — `` `a`, `b` and `c` `` — for
/// [`reject_ill_formed_body`]'s help text, which names the whole roster rather
/// than the one key at fault. The conjunction is the caller's, because the two
/// refusals mean opposite things by the list: one of them may be written, or a
/// body was written under one of them.
fn spelled_keys(keys: &[&str], conjunction: &str) -> String {
    let quoted: Vec<String> = keys.iter().map(|key| format!("`{key}`")).collect();
    match quoted.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} {conjunction} {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// `rule:http-server/an-outbound-request-carries-one-body` at its compile-time
/// half: a request member carries at most one body, a verb that carries none
/// refuses every key, and `contentType` types octets that have to be there.
///
/// **Reportable for [`reject_keyless_retry`]'s reason, and asked the same way.**
/// The verb is the member's own name and `rule:core-api/shape-rules` R2 makes the bag a literal at
/// the call site, so both halves are in hand while compiling; and the question
/// is put to every anonymous object in the call rather than to the trailing
/// argument, because a bag written by name is not last and re-deriving which
/// argument filled the [`Ty::CoreShape`] parameter is a slot mapping this
/// function is deliberately not handed.
///
/// Which keys those are, and which verbs carry no body, are
/// `nvs_stdlib::registry::request_body_rule`'s — the rows and the refusal read
/// one set of spellings, so a renamed key cannot leave this looking for a name
/// no row writes.
pub(crate) fn reject_ill_formed_body(
    qname: &QName,
    member: &str,
    args: &CallArgs,
    env: &mut Env<'_>,
) {
    let Some(rule) = nvs_stdlib::registry::request_body_rule(qname.as_str(), member) else {
        return;
    };
    let CallArgs::List(list) = args else {
        return;
    };
    for arg in list {
        let ExprKind::AnonObject(fields) = &arg.value.kind else {
            continue;
        };
        let mut bodies = Vec::new();
        let mut content_type = None;
        for field in fields {
            let name = span_text(env.src, field.name);
            if rule.keys.contains(&name) {
                bodies.push((name, field.span));
            } else if name == rule.content_type {
                content_type = Some(field.span);
            }
        }
        if bodies.is_empty() && content_type.is_none() {
            continue;
        }
        if rule.bodyless {
            if let Some((name, span)) = bodies.first() {
                env.diags.report(
                    Diagnostic::error(
                        code::E_BODY_ON_A_BODYLESS_VERB,
                        format!("`{qname}::{member}` sends no body, and `{name}` is one"),
                    )
                    .with_primary(*span, "this verb carries no body")
                    .with_help(format!(
                        "a `{}` asks a question rather than carrying one, and a server reads no \
                         body off it: put the value in the URL's query, or send it with the \
                         member whose verb takes a body",
                        member.to_uppercase()
                    )),
                );
            }
        } else if let [(first, _), (second, span), ..] = bodies.as_slice() {
            env.diags.report(
                Diagnostic::error(
                    code::E_TWO_REQUEST_BODIES,
                    format!("`{qname}::{member}` is given two bodies, `{first}` and `{second}`"),
                )
                .with_primary(*span, "a second body")
                .with_help(format!(
                    "which key a body is written under is what says how it is sent, so exactly \
                     one of {} may be written: keep the one whose encoding the server expects",
                    spelled_keys(rule.keys, "and")
                )),
            );
        }
        if let Some(span) = content_type
            && !bodies.iter().any(|(name, _)| *name == rule.raw)
        {
            env.diags.report(
                Diagnostic::error(
                    code::E_CONTENT_TYPE_WITHOUT_A_BODY,
                    format!("`{}` is written without `{}`", rule.content_type, rule.raw),
                )
                .with_primary(span, "there are no octets for it to type")
                .with_help(format!(
                    "`{}` names the media type `{}`'s octets are sent under: write the octets, or \
                     drop it — a {} body already carries the type its own key named",
                    rule.content_type,
                    rule.raw,
                    spelled_keys(
                        &rule
                            .keys
                            .iter()
                            .copied()
                            .filter(|key| *key != rule.raw)
                            .collect::<Vec<_>>(),
                        "or"
                    )
                )),
            );
        }
        return;
    }
}

/// The declared option names, comma-separated — the help text every
/// [`check_options_arg`] diagnostic ends with, so a typo is answered with the
/// list rather than with a type spelling nobody wrote.
pub(crate) fn option_names(options: &[crate::ty::CoreShapeField]) -> String {
    options
        .iter()
        .map(|option| option.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The two extra obligations an argument at an `inout $x` parameter position
/// carries, beyond the assignability [`check_args_typed`] already checked for
/// every argument.
///
/// 1. **It must be a writable place.** The callee writes back through the
///    reference, so the argument has to name storage that survives the call.
///    Two shapes do: a bare local, and a compile-time-known property. Those
///    are exactly the two `nvs_ir::lower::Lowering::write_back_ref` can
///    re-point, and the same two `nvs_ir::lower::is_aliasing_read` already
///    recognises as durable storage.
///
///    **An array element is not one of them, and that is permanent.**
///    `rule:types/arrays`'s copy-on-write leaves an element no
///    address that survives a call, so the only way to accept
///    `M::bump(inout $a["k"])` is to copy the element into a temporary at the
///    call site and copy it back afterwards. That is a reference only for as
///    long as the callee does not reach the same array: where it does, the
///    write-back lands after the callee's own writes and silently discards
///    them, and where it does not, the two are identical. Novis does not
///    offer a reference that is sometimes not one (`rule:types/arrays`'s separation is what keeps it memory-safe), so the refusal names the
///    rewrite instead — the same copy, written where the reader can see it.
///    `an_array_element_passed_by_reference_is_diagnosed` in
///    `crates/nvs-types/tests/by_reference.rs` holds it.
/// 2. **Its type must be exactly the parameter's.** An ordinary argument may
///    widen on the way in (`int` into a `float` parameter); a by-reference one
///    may not, because the callee writes back at the *declared* type and the
///    caller's storage would then have to narrow on the way out — silently,
///    and lossily. `rule:types/declaration`'s "no type ever changes by itself" leaves no
///    room for that, so the two sides must agree exactly.
///
/// Obligation 2 is only reported when the argument would otherwise have been
/// accepted: a type that is not assignable at all already produced
/// `E_TYPE_MISMATCH` at the same span, and saying it twice helps nobody.
pub(crate) fn check_inout_arg(
    arg: &Arg,
    actual: TypeId,
    expected: Option<TypeId>,
    env: &mut Env<'_>,
) {
    // `rule:classes/property-hooks` makes a hooked property's read a call and its write a
    // second one, so it has no address to hand out — and no rule for what a
    // callee writing through one would even mean. Checked before the shape
    // match so `$obj->hooked` is refused for the right reason.
    let hooked = env.exprs.hooked_property(arg.value.span).is_some();
    if hooked {
        env.diags.report(
            Diagnostic::error(
                code::E_INOUT_ARG_NOT_A_PLACE,
                "a property with hooks cannot be passed to an `inout` parameter",
            )
            .with_primary(arg.value.span, "passed by reference here")
            .with_help(
                "reading it runs its `get` hook, and writing it runs its `set` hook. Read it \
                 into a variable, pass the variable, and assign the result back",
            ),
        );
        return;
    }
    // The write-back runs no step of `rule:classes/property-observer-pipeline`,
    // so a guard would not check the value and an observer would not see it.
    if env.exprs.property_write_runs_code(arg.value.span) {
        env.diags.report(
            Diagnostic::error(
                code::E_INOUT_ARG_NOT_A_PLACE,
                "a property of a class with a guard or an observer cannot be passed to an \
                 `inout` parameter",
            )
            .with_primary(arg.value.span, "passed by reference here")
            .with_help(
                "The class implements `PropertyGuard`, `PropertyObserver` or \
                 `PropertyChangeObserver`, so a write of this property calls a method. Read the \
                 property into a variable and pass the variable. Then assign the variable to the \
                 property.",
            ),
        );
        return;
    }
    // A key names no one property, so there is no declaring class for the
    // reference to point into (`nvs_ir::lower::Lowering::write_back_ref` needs
    // one), and the callee could store a value only one of the key's properties
    // accepts (`rule:types/property-key-access`).
    let keyed = matches!(
        env.exprs.lookup(arg.value.span),
        Some(ExprInfo::KeyedProperty { .. })
    );
    if keyed {
        env.diags.report(
            Diagnostic::error(
                code::E_INOUT_ARG_NOT_A_PLACE,
                "a property named by a key cannot be passed to an `inout` parameter",
            )
            .with_primary(arg.value.span, "passed by reference here")
            .with_help(
                "Read the property into a variable and pass the variable. Then write the \
                 variable back through the key.",
            ),
        );
        return;
    }
    // A `mixed`, an `object` and an anonymous object have no declaring class
    // either. Their property is found by name at run time
    // (`rule:types/erased-member-access`).
    let classless = matches!(
        env.exprs.lookup(arg.value.span),
        Some(ExprInfo::ShapeProperty { .. })
    );
    if classless {
        env.diags.report(
            Diagnostic::error(
                code::E_INOUT_ARG_NOT_A_PLACE,
                "a property of a value with no declared class cannot be passed to an `inout` \
                 parameter",
            )
            .with_primary(arg.value.span, "passed by reference here")
            .with_help(
                "Read the property into a variable and pass the variable. Then assign the \
                 variable to the property.",
            ),
        );
        return;
    }
    match &arg.value.kind {
        ExprKind::Variable(_) => {}
        ExprKind::PropertyAccess { nullsafe, .. } if !nullsafe => {}
        ExprKind::Index { .. } => {
            env.diags.report(
                Diagnostic::error(
                    code::E_INOUT_ARG_NOT_A_PLACE,
                    "an array element cannot be passed to an `inout` parameter",
                )
                .with_primary(arg.value.span, "passed by reference here")
                .with_help(
                    "read the element into a variable and pass the variable. Then write the \
                     variable back into the array",
                ),
            );
        }
        _ => {
            env.diags.report(
                Diagnostic::error(
                    code::E_INOUT_ARG_NOT_A_PLACE,
                    "only a variable or a property can be passed to an `inout` parameter",
                )
                .with_primary(arg.value.span, "passed by reference here")
                .with_help(
                    "the callee writes back through the reference, so this argument has to \
                     name storage that outlives the call",
                ),
            );
        }
    }
    // A side that did not resolve has reported already
    // (`rule:types/one-mistake-reports-once`).
    if let Some(declared) = expected
        && declared != actual
        && !env.interner.is_error(declared)
        && !env.interner.is_error(actual)
        && is_assignable(actual, declared, env.interner, env.graph, env.signatures)
    {
        let (want, got) = (
            env.interner.describe(declared),
            env.interner.describe(actual),
        );
        env.diags.report(
            Diagnostic::error(
                code::E_INOUT_ARG_TYPE_NOT_EXACT,
                format!("an `inout` parameter declared `{want}` needs an argument of exactly that type, not `{got}`"),
            )
            .with_primary(arg.value.span, format!("this is `{got}`"))
            .with_help(
                "a by-reference argument is written back at the parameter's declared type, so \
                 widening on the way in would mean narrowing on the way out",
            ),
        );
    }
}

/// The array key's variable name ([`nvs_stdlib::registry::KEY_VAR`]), made once per
/// process and shared, so each generic call binds it with no copy. It costs one
/// allocation of a few bytes for the process's life.
fn key_var() -> std::sync::Arc<str> {
    static KEY: std::sync::LazyLock<std::sync::Arc<str>> =
        std::sync::LazyLock::new(|| std::sync::Arc::from(nvs_stdlib::registry::KEY_VAR));
    KEY.clone()
}

/// [`check_args_typed`] for a signature that mentions a type variable, which
/// today means a `Core` member and nothing else ([`crate::generics`] owns
/// why).
///
/// The ordering is the whole content: a variable's value *is* an argument's
/// type, so there is nothing to check an argument against until every
/// argument has been inferred. An argument at a position whose declared type
/// is still open is therefore checked with no expectation first -- which is
/// also the honest expectation for such a position -- then the bindings are
/// read off, the signature is rewritten concrete, and only then is each
/// argument checked for assignability against its now-known parameter type.
/// One pass over the arguments, so nothing is diagnosed twice.
///
/// **A position whose declared type mentions no variable is already known**,
/// so it is checked against it in that first pass, exactly as
/// [`check_args_typed`] would. That is not an optimization: an expected type
/// is what tells an integer literal it is a `uint` (`rule:types/arithmetic`'s rule, in
/// the [`ExprKind::Int`] arm of [`check_expr`]), so without it
/// `Core\Arr::padStart($a, 4, "-")` would report `expected uint, found int`
/// for a literal that is plainly in range -- while `Core\Str::padStart`, whose
/// signature happens to mention no variable and so never reaches this
/// function, accepted the same spelling. Substitution cannot change such a
/// position's type, and [`crate::generics::bind`] reads nothing out of it, so
/// knowing it early is free.
///
/// **A literal at a position only the bindings close is *placed* against the
/// substituted type, not compared to it.**
/// The alternative, admitting the literal to the binding pass on the strength
/// of the type it reports with nothing to be placed against, is the wrong one
/// in both directions: `Core\Test::assertSame($u, 2)` binds `T` to `uint` and
/// then compares an `int` against it, and `assertSame(2, $u)` binds `T` to
/// `int` and fails the `uint` instead. Placement is what an expected type
/// *does* for a literal (`rule:types/conversion`, "untyped until placed"), so the third
/// pass checks such an argument a second time against the now-known parameter
/// type rather than testing it for assignability, and
/// [`super::literals::is_unplaced_literal`] bounds which arguments are worth
/// that. It runs only where the first pass reported nothing about the
/// literal's own text, which is what keeps the promise above that nothing is
/// diagnosed twice.
///
/// The binding pass runs in two rounds for the same reason: a literal's
/// reported type is evidence about a variable only where nothing written
/// binds it. `Core\Arr::of(1, 2, 3)` still gets `T = int` out of the second
/// round, because there the literals are all there is.
///
/// Two arguments are left out of that first pass. An
/// `rule:core-api/shape-rules` R2 options bag is checked entirely in the last
/// one: it is always the last parameter, so nothing it could bind is ever
/// needed by an earlier one; and its own option types may mention a variable
/// the earlier arguments bind, so checking it first would check a field
/// against an unsubstituted `T`.
///
/// A `fn` literal at a parameter written in variables is the other, and it is
/// checked inside the binding pass, in a round of its own, because it is the
/// one argument that both *takes* a binding and *gives* one.
/// `rule:types/anonymous-function-parameter-inference` types `$u` in
/// `Core\Arr::map($users, fn($u) => $u->name)` from the substituted parameter,
/// so that check cannot run until `T` is bound; the signature the literal then
/// reports is what binds `U`, so it has to run before
/// [`MethodSig::substituted`], which is where a variable nothing bound becomes
/// `mixed` and stops being bindable at all. Its round sits between the two:
/// after everything written, whose types are evidence it needs, and before the
/// untyped literals, because a parameter the author *annotated* is better
/// evidence about a variable than the type an unplaced literal takes with
/// nothing to be placed against.
pub(crate) fn check_generic_args(
    list: &[Arg],
    slots: &[ArgSlot],
    sig: MethodSig,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> (ArgTypes, Option<MethodSig>) {
    // The bag is identified by the *parameter* it fills, not by where it was
    // written: with a `name:` or a `...` in the list those two differ.
    let deferred = options_param(&sig, env.interner).map(ArgSlot::Param);
    let mut arg_types = ArgTypes::with_capacity(list.len());
    // The literals still waiting for a position, by argument index. Their
    // entry in `arg_types` is the type they take with nothing to be placed
    // against, which is what the second round of binding may fall back on;
    // the third pass places them properly.
    let mut unplaced = vec![false; list.len()];
    // The anonymous functions whose parameter types only the bindings can give,
    // by argument index. Their entry in `arg_types` is a placeholder too, and
    // the pass between the binding and the substitution below is where they
    // are checked.
    let mut deferred_fn = vec![false; list.len()];
    // The arguments that contain a node the parser already refused, by
    // argument index. Their type is a stand-in, so the last pass reports no
    // mismatch for them ([`Env::refused_exprs`]).
    let mut refused = vec![false; list.len()];
    for (index, Arg { value, .. }) in list.iter().enumerate() {
        // A placeholder for the bag: overwritten in the second pass below,
        // and never read in between — `crate::generics::bind` is skipped for
        // this index too.
        if deferred == Some(slots[index]) {
            arg_types.push(env.interner.mixed());
            continue;
        }
        // Only a position still open is checked with no expectation; see this
        // function's own docs for what an expected type carries that
        // assignability alone does not.
        let declared = declared_for(slots[index], &sig, env.interner);
        // A `fn` literal at a parameter still written in variables is left for
        // the pass below: `rule:types/anonymous-function-parameter-inference` gives its
        // unannotated parameters the types of the position it stands in, and
        // that position says `callable(T, string): U` until the other
        // arguments have bound `T`. Checked here it would take those types
        // from an unsubstituted variable — or, with none to take, report
        // `E0808` for a parameter the call site does describe.
        if defers_to_bindings(value, declared, env.interner) {
            deferred_fn[index] = true;
            arg_types.push(env.interner.mixed());
            continue;
        }
        let open = declared.is_some_and(|id| crate::generics::mentions_type_var(id, env.interner));
        let expected = if open {
            super::literals::unplaced_expectation(value, env)
        } else {
            declared
        };
        // Every diagnostic and not just the errors: a warning repeated is as
        // much a second report as an error repeated.
        let reported = env.diags.iter().len();
        let refused_before = env.refused_exprs;
        // A closed position at a classified parameter admits its qualifier here
        // as on the ordinary path, so `Core\Arr::hasKey`'s neutral key takes a
        // `tainted string` although `array<T>` makes the call generic.
        let admitted = match slots[index] {
            ArgSlot::Param(param) if !open => Admitted {
                tainted: admits_tainted_argument_at(&sig, param, env.interner),
                secret: admits_secret_argument(sig.qual_at(param)),
                core: !sig.param_quals.is_empty(),
                everywhere: sig.reads_whole_arguments(),
                launders: sig.qual_at(param) == Some(Qual::Launder),
                neutral: sig.qual_at(param) == Some(Qual::Neutral),
                contagious: sig.qual_at(param) == Some(Qual::Contagious),
            },
            _ => Admitted::NONE,
        };
        arg_types.push(match expected {
            Some(want) if admitted.any(want, env) => {
                check_arg_admitting_quals(value, want, admitted, live, scope, ctx, env)
            }
            _ => check_expr(value, expected, live, scope, ctx, env),
        });
        refused[index] = env.refused_exprs != refused_before;
        // A literal that reported anything is left where it is: it has said
        // its piece already, and checking it again would repeat that.
        // `unplaced_expectation` is what keeps the one run of digits that
        // would otherwise land here out of it.
        unplaced[index] = open
            && super::literals::is_unplaced_literal(value)
            && env.diags.iter().len() == reported;
    }

    let mut bindings = crate::generics::Bindings::default();
    // Inside an `extend` block on a generic `Core` class, the block's own
    // names stay themselves: they are the body's types, not a call's unknowns.
    for param in env.extend_type_params.clone() {
        let var = env.interner.type_var(param.as_str());
        bindings.insert(param.into(), var);
    }
    // An array key a member answers or hands its callback is bound first, so
    // a callback is checked against it and no callback's own `string $k` binds
    // it. It is `tainted string` when an argument's keys can come from outside,
    // as a `foreach` key is. `nvs_stdlib::registry::CoreTy::Key` owns why. A
    // signature that writes no key never reads the binding.
    let from_outside = (0..arg_types.len())
        .filter(|index| !unplaced[*index] && !deferred_fn[*index])
        .filter(|index| deferred != Some(slots[*index]))
        .any(|index| keys_from_outside(arg_types[index], env.interner));
    // A subject that is an `array<E, T>` gives its keys as `E` instead, which
    // no request can taint: every key of it is a case. Only a `Core\Arr`
    // member whose subject `core_lib` keyed binds it, and
    // `nvs_stdlib::arr::ENUM_KEYS` owns why that is sound.
    let enum_key = (0..arg_types.len())
        .filter(|index| !unplaced[*index] && !deferred_fn[*index])
        .filter(|index| slots[*index] == ArgSlot::Param(0))
        .find_map(|index| {
            let declared = declared_for(slots[index], &sig, env.interner)?;
            crate::core_lib::enum_key_of_subject(declared, arg_types[index], env.interner)
        });
    let key = if let Some(enum_key) = enum_key {
        enum_key
    } else if from_outside {
        env.interner.tainted_string()
    } else {
        env.interner.string()
    };
    bindings.insert(key_var(), key);
    // The key of a result that copies an argument's keys. An enum is not kept
    // at `COPIED_KEY_VAR`, and `nvs_stdlib::arr::KEEPS_KEYS` says why.
    if from_outside {
        let outside = env.interner.tainted_string();
        bindings.insert(nvs_stdlib::registry::COPIED_KEY_VAR.into(), outside);
        if enum_key.is_none() {
            bindings.insert(nvs_stdlib::registry::ARRAY_KEY_VAR.into(), outside);
        }
    }
    // Two rounds, the literals second — this function's docs own why. One
    // iterator over indexes rather than a nested loop, so the body below is
    // the single pass it reads as, and `or_insert` is what makes the second
    // round a fallback rather than a second opinion.
    let order = (0..arg_types.len())
        .filter(|index| !unplaced[*index] && !deferred_fn[*index])
        .chain((0..arg_types.len()).filter(|index| deferred_fn[*index]))
        .chain((0..arg_types.len()).filter(|index| unplaced[*index]));
    for index in order {
        // The bag alone: `arg_types` holds a placeholder for it until the last
        // pass, and binding a variable against that would bind it to `mixed`.
        if deferred == Some(slots[index]) {
            continue;
        }
        // A spread binds through `array<T>` against the subject's own array
        // type, which is the same rule one entry at a time — so `T` comes out
        // of `Core\Arr::of(...$xs)` exactly as it does out of a written-out
        // element.
        let Some(declared) = declared_for(slots[index], &sig, env.interner) else {
            continue;
        };
        // The deferred literal, checked in its own round: the expected type is
        // its parameter with the bindings so far put in, which is what types an
        // unannotated parameter, and the signature it answers with is then
        // bound below like any other argument's type. Before the substitution,
        // because [`crate::generics::substitute`] collapses a variable nothing
        // bound to `mixed` on the way past — including the one in the return
        // position, which is the one this check was run to learn.
        //
        // [`infer`] rather than [`check_expr`], so the expectation places the
        // literal's parameters without also *reporting* against it: a variable
        // still open here is one a later round may yet bind, and the pass below
        // asks the same question of the substituted type. That is where a
        // mismatched callback is reported, once.
        if deferred_fn[index] {
            // A variable that keeps only an enum is its bound in the
            // expectation, so the literal is placed as the row wrote it.
            let mut placed = bindings.clone();
            for (name, bound) in &sig.rare().type_bounds {
                if crate::core_lib::binds_only_an_enum(name) {
                    placed.entry(name.clone()).or_insert(*bound);
                }
            }
            let expected = crate::generics::substitute(declared, &placed, env.interner);
            let value = &list[index].value;
            arg_types[index] = infer(value, Some(expected), live, scope, ctx, env);
        }
        let actual = arg_types[index];
        crate::generics::bind(
            declared,
            actual,
            env.interner,
            env.graph,
            env.signatures,
            &mut bindings,
        );
    }
    // A bounded variable that bound outside its bound, or bound nothing, is the
    // bound itself: the parameter then reads as the bound, so the pass below
    // reports an argument that does not fit with the ordinary mismatch. A
    // variable that keeps only an enum (`nvs_stdlib::arr::CASE_KEYS`) is its
    // bound for any other binding, an enum inside a union too.
    for (name, bound) in &sig.rare().type_bounds {
        let fits = bindings.get(name).is_some_and(|bound_to| {
            if crate::core_lib::binds_only_an_enum(name) {
                matches!(env.interner.get(*bound_to), Ty::Enum(..))
            } else {
                is_assignable(*bound_to, *bound, env.interner, env.graph, env.signatures)
            }
        });
        if !fits {
            bindings.insert(name.clone(), *bound);
        }
    }
    // Inside an `extend` block, a copy of an `array<V>` is an `array<V>`: the
    // key needs no mark that the subject's own type does not have.
    if from_outside && !env.extend_type_params.is_empty() {
        let result = crate::generics::substitute(sig.return_ty, &bindings, env.interner);
        let sources = (0..arg_types.len())
            .filter(|index| keys_from_outside(arg_types[*index], env.interner))
            .all(|index| {
                super::quals::result_shows_keys_of(arg_types[index], result, env.interner)
            });
        if sources {
            bindings.remove(nvs_stdlib::registry::COPIED_KEY_VAR);
            if enum_key.is_none() {
                bindings.remove(nvs_stdlib::registry::ARRAY_KEY_VAR);
            }
        }
    }
    // The parameters the member declares as callbacks, before the bindings go
    // in. `Core\Arr::fill(3, fn() => 1)` binds `T` to a signature, and that
    // value is stored, not called, so it is never a proven callback.
    let callbacks: Vec<bool> = (0..list.len())
        .map(|index| {
            declared_for(slots[index], &sig, env.interner)
                .is_some_and(|id| matches!(env.interner.get(id), Ty::CallableSig { .. }))
        })
        .collect();
    let sig = sig.substituted(&bindings, env.interner);

    for (index, arg) in list.iter().enumerate() {
        let Some(declared) = declared_for(slots[index], &sig, env.interner) else {
            continue;
        };
        if deferred == Some(slots[index]) {
            arg_types[index] = check_arg_of(
                &arg.value,
                Some(declared),
                Some(&sig),
                live,
                scope,
                ctx,
                env,
            );
            continue;
        }
        // `rule:types/conversion`'s untyped literal, finally placeable: the bindings
        // have produced the type the first pass had none of. Checked rather
        // than compared, and returning rather than falling into the
        // assignability test below, for the bag's reason one arm up —
        // `check_arg` reports its own mismatch. A variable the call left
        // unbound is the one case where there is still nothing to place
        // against, and the ordinary path handles it.
        if unplaced[index] && !crate::generics::mentions_type_var(declared, env.interner) {
            arg_types[index] = check_arg_of(
                &arg.value,
                Some(declared),
                Some(&sig),
                live,
                scope,
                ctx,
                env,
            );
            continue;
        }
        let actual = arg_types[index];
        if refused[index] {
            continue;
        }
        // A classified parameter admits a qualifier here as on the ordinary
        // path (`check_arg_admitting_quals`): `Core\Str::parts`' `string<K>`
        // is generic and contagious at once.
        let mut compared = actual;
        // The declared type with its elements `tainted`, where the parameter
        // admits them. A set of `Core\Html::mergeAttributes` has a list in a
        // union, which `untainted_entries` does not reach.
        let mut walks = declared;
        if let ArgSlot::Param(param) = slots[index] {
            if admits_tainted_argument_at(&sig, param, env.interner) {
                compared = untainted_entries(compared, declared, env.interner);
                walks = tainted_walks(declared, env.interner);
            }
            if admits_secret_argument(sig.qual_at(param)) {
                compared = unsecret(compared, env.interner);
            }
            if !sig.param_quals.is_empty() {
                compared = named_callable(compared, declared, env.interner);
            }
        }
        if matches!(env.interner.get(declared), Ty::ShapeOfCallables(_))
            && super::assign::report_task_fields_with_parameters(&arg.value, actual, env)
        {
            continue;
        }
        if is_assignable(compared, declared, env.interner, env.graph, env.signatures) {
            note_float_widening(&arg.value, compared, declared, env);
            // An anonymous function written here has exactly the signature
            // it declares, so a proof against the member's bound callback
            // type holds for every call the member makes. A callable held in
            // a variable may be any callable its type admits, so it keeps the
            // check.
            let written = arg.value.unparenthesized();
            if callbacks[index]
                && matches!(written.kind, ExprKind::Fn(_))
                && super::assign::callback_is_proven(declared, actual, env)
            {
                env.exprs.record_proven_callback(written.span);
            }
        } else if walks == declared
            || !is_assignable(compared, walks, env.interner, env.graph, env.signatures)
        {
            report_mismatch(arg.value.span, declared, actual, env);
        }
    }
    (arg_types, Some(sig))
}

/// Whether this argument is an anonymous function the bindings have to reach
/// before it can be checked: a `fn` written at a `rule:types/callable-signature`
/// parameter that still mentions a variable.
///
/// Narrow on purpose, in both halves. A written signature is the only expected
/// type that names a parameter position at all, so a literal anywhere else has
/// nothing to gain by waiting and would lose the binding it already makes. And
/// a parameter mentioning no variable
/// is its own final type in the first pass, so deferring it would only move
/// the same check later.
fn defers_to_bindings(value: &Expr, declared: Option<TypeId>, interner: &TypeInterner) -> bool {
    let Some(declared) = declared else {
        return false;
    };
    matches!(value.kind, ExprKind::Fn(_))
        && matches!(interner.get(declared), Ty::CallableSig { .. })
        && crate::generics::mentions_type_var(declared, interner)
}

/// The index of `sig`'s trailing options-bag parameter, if it has one —
/// `rule:core-api/options-bag` puts at most one, and always last, which `nvs_stdlib::registry`'s
/// own `an_options_bag_is_last_and_never_empty` holds mechanically.
pub(crate) fn options_param(sig: &MethodSig, interner: &TypeInterner) -> Option<usize> {
    let last = sig.params.len().checked_sub(1)?;
    matches!(interner.get(sig.params[last]), Ty::CoreShape(_)).then_some(last)
}

/// The `<...>` list written between a member name and its `(`, checked
/// against what the resolved member actually declares and bound into `sig`.
///
/// Two spellings of the same wall, both already coded for their type-position
/// twins in [`crate::lower`]: a member declaring no type parameter refuses a
/// written list (`E_TYPE_ARGS_NOT_GENERIC`), and one that declares some
/// requires exactly that many (`E_TYPE_ARG_COUNT`, "including none at all").
/// `rule:attributes/call-site-type-argument` is what draws the line —
/// user-declared generics stay parked, and a call site may write the argument
/// only where the compiler owns the declaration.
///
/// Only a variable the registry marks
/// [`Written`](nvs_stdlib::registry::CoreTy::Written) is writable. An
/// *inferred* one is bound from an argument's type by [`check_generic_args`]
/// below, and letting a call site restate it would be a second, unchecked
/// spelling of a fact the arguments already settle — `Core\Arr::first<string>`
/// over an `array<int>` has no honest answer.
///
/// Every written argument is lowered whichever way this goes, so an unknown
/// class named inside one is reported even when the list itself is refused.
/// A wrong count is recovered from by binding what *was* written, positionally;
/// [`crate::generics`] substitutes any variable left over to `mixed`.
/// Returns the checked signature alongside **what was written**, positional:
/// the bindings are erased into the signature, and one consumer needs the
/// written types themselves — see [`crate::expr_table::WrittenTypeArg::written_class`].
pub(crate) fn check_written_type_args(
    type_args: &[Type],
    sig: Option<MethodSig>,
    label: Option<(&QName, &str)>,
    call_span: Span,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> (Option<MethodSig>, Vec<TypeId>) {
    // A retrieval's type argument names an attribute declaration, which is
    // not a type, so it is resolved as one and lowered to its fields.
    let declared = label.and_then(|(owner, name)| crate::attributes::declaration_arg(owner, name));
    let written: Vec<TypeId> = type_args
        .iter()
        .enumerate()
        .map(|(index, ty)| {
            if declared == Some(index) {
                crate::attributes::lower_retrieval_arg(ty, ctx, env)
            } else {
                lower_type(ty, ctx, env)
            }
        })
        .collect();
    let Some(sig) = sig else {
        return (None, written);
    };
    // The member's name is written only into a diagnostic, so it is built
    // only where one is reported.
    let member = || {
        label.map_or_else(
            || "this member".to_owned(),
            |(owner, name)| format!("{owner}::{name}"),
        )
    };
    let Some(span) = type_args
        .first()
        .map(|first| first.span.to(type_args[type_args.len() - 1].span))
    else {
        // Nothing written. Only a member that *requires* one has anything to
        // say about that; every other call takes this path and is unchanged.
        if !sig.rare().type_params.is_empty() && !crate::program::optional_type_args(label) {
            report_type_arg_count(&sig, &member(), call_span, env);
        }
        return (Some(sig), written);
    };
    if sig.rare().type_params.is_empty() {
        env.diags.report(
            Diagnostic::error(
                code::E_TYPE_ARGS_NOT_GENERIC,
                format!("`{}` takes no type arguments", member()),
            )
            .with_primary(span, "type arguments written here")
            .with_help(
                "this method gets every type it needs from its arguments. Remove the type \
                 arguments",
            ),
        );
        return (Some(sig), written);
    }
    let short =
        written.len() < sig.rare().type_params.len() && crate::program::optional_type_args(label);
    if written.len() != sig.rare().type_params.len() && !short {
        report_type_arg_count(&sig, &member(), span, env);
    }
    let bindings: crate::generics::Bindings = sig
        .rare()
        .type_params
        .iter()
        .cloned()
        .zip(written.iter().copied())
        .collect();
    (Some(sig.substituted(&bindings, env.interner)), written)
}

/// What a call site wrote in that position: a declared class, or an inline
/// shape that names its own fields.
///
/// Two variants rather than one label, because the two are recorded on
/// different fields of [`crate::expr_table::ResolvedCall`] and reach `nvs-ir`
/// carrying different amounts: a class is a [`QName`] whose descriptor and
/// codec are both already filed under it, while a shape's descriptor is
/// labelled `$shape{…}` — which no name can be — and its wire contract is
/// filed under the call site instead, since the label cannot tell two shapes
/// with one field set apart.
pub(crate) enum WrittenTarget {
    /// A declared class, `Core\Json::decodeAs<User>`.
    Class(QName),
    /// `static`, as in `$db->queryAs<static>(...)` in a method of a class that
    /// is not `final`: the class the method was called on
    /// (`rule:statements/static-is-a-member-modifier`). The [`QName`] is the
    /// declaring class, which every called class is or extends, and which the
    /// call was checked against. `nvs-ir` builds the frame's called class.
    CalledClass(QName),
    /// An inline shape, `Core\Arr::shapeAs<{ n: int }>`.
    Shape(crate::expr_table::WrittenShape),
    /// `mixed`, which only [`MIXED_MEMBER`] takes.
    Mixed,
}

/// The one written-class member that takes `mixed`: `Core\Json::decodeEach`
/// reads each element as `Core\Json::decode` would. `Core\Json::decodeAs<mixed>`
/// stays an error, because `Core\Json::decode` is that call.
const MIXED_MEMBER: (&str, &str) = ("Core\\Json", "decodeEach");

impl WrittenTarget {
    /// Writes this target onto the call record, with the list flag both halves
    /// share.
    ///
    /// One method rather than a `match` at each of the two sites that build a
    /// [`crate::expr_table::ResolvedCall`], so the instance and static halves
    /// of the same roster cannot drift apart.
    pub(crate) fn record_on(self, call: &mut crate::expr_table::ResolvedCall, list: bool) {
        let written = call.written_mut();
        match self {
            Self::Class(class) => written.written_class = Some(class),
            Self::CalledClass(class) => {
                written.written_class = Some(class);
                written.written_called_class = true;
            }
            Self::Shape(shape) => written.written_shape = Some(shape),
            Self::Mixed => written.written_mixed = true,
        }
        written.written_class_is_list = list;
    }
}

/// Whether a written-class member's type argument is `static` or
/// `array<static>`, so the member builds the class the method was called on
/// (`rule:statements/static-is-a-member-modifier`), the way a `static` return
/// type names it. `$db->queryAs<static>(...)` in `Model::find`, called as
/// `Item::find(...)`, builds `Item` rows.
///
/// The checker types the call with the declaring class, as it types every
/// `static` inside a body, and [`crate::check::yields_the_called_class`]
/// accepts the call's value where a `static` return or local needs one.
/// `false` in a `final` class, where `static` is the declaring class. Inside an
/// anonymous function no frame holds the called class, so the argument is
/// `E0834` there, as `is static` is.
fn names_the_called_class(type_args: &[Type], ctx: &Ctx<'_>, env: &mut Env<'_>) -> bool {
    fn written_static(ty: &Type) -> Option<Span> {
        match &ty.kind {
            TypeKind::Paren(inner) => written_static(inner),
            TypeKind::Atom(nvs_syntax::ast::TypeAtom::StaticTy) => Some(ty.span),
            TypeKind::Atom(nvs_syntax::ast::TypeAtom::Array(Some(inner), _)) => {
                written_static(inner)
            }
            _ => None,
        }
    }
    let Some(at) = type_args.first().and_then(written_static) else {
        return false;
    };
    let Some(class) = ctx.current_class else {
        return false;
    };
    if ctx.in_anon_fn {
        env.diags.report(
            Diagnostic::error(
                code::E_STATIC_IN_ANON_FN,
                "a `static` type argument names no class inside an anonymous function",
            )
            .with_primary(at, "inside an anonymous function")
            .with_help(
                "inside an anonymous function, `static` is not the class the method was called \
                 on. Make the call outside the anonymous function, or write the class name",
            ),
        );
        return false;
    }
    !crate::signatures::class_is_final(class, env.signatures)
}

/// The class or inline shape a member on
/// `nvs_stdlib::registry::WRITTEN_CLASS_MEMBERS` was asked to build and whether
/// it was written as a **list** of one, reporting `E_TYPE_ARG_NOT_A_CLASS` when
/// what was written is neither.
///
/// `array<C>` records `C` with `true`: a list decode is the same decode run
/// once per element, so what the native member needs is the element's and the
/// flag is the whole of what distinguishes the two shapes. Nesting stops
/// there — `array<array<C>>` is not a document shape `rule:core-api/required-optional-and-nullable` gives a
/// field, so it is refused here rather than recorded as a class it is not.
///
/// A shape leaves **two** records where a class leaves one: the label goes back
/// to the caller on [`WrittenTarget::Shape`], and the per-field wire contract
/// [`crate::derive::shape_codec`] reads off the type goes onto the expression
/// table under the type argument's own span. It cannot ride the label —
/// `{ n: int }` and `{ n: string }` are one `$shape{n}` — and it cannot ride
/// [`crate::expr_table::ResolvedCall`], which `nvs-ir` reads by span anyway.
///
/// `subject_outside` is [`super::quals::converts_outside_text`]'s answer for
/// the call: `Core\Arr::shapeAs` fills its fields from whatever array it is
/// handed, so where that array came from is the argument's question and not
/// the owner's.
///
/// `None` for every member not on that roster, which is all but one of them —
/// so this is a table lookup on the ordinary path and nothing more.
///
/// A class written `static` is [`WrittenTarget::CalledClass`]
/// ([`names_the_called_class`]). Its sites are recorded for the declaring
/// class, which is what `static` lowers to.
#[expect(
    clippy::too_many_arguments,
    reason = "the call's owner, member and written types, the two spans it \
              reports at, and the checking context `static` is read in"
)]
pub(crate) fn written_class_of(
    owner: &QName,
    method: &str,
    written: &[TypeId],
    subject_outside: bool,
    type_args: &[Type],
    call_span: Span,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> Option<(WrittenTarget, bool)> {
    if !nvs_stdlib::registry::takes_written_class(owner.as_str(), method) {
        return None;
    }
    let called = names_the_called_class(type_args, ctx, env);
    let class_target = |qname: QName| {
        if called {
            WrittenTarget::CalledClass(qname)
        } else {
            WrittenTarget::Class(qname)
        }
    };
    let first = *written.first()?;
    let (element, list) = match env.interner.get(first) {
        Ty::Array(element, _) => (*element, true),
        _ => (first, false),
    };
    let owner_name = owner.as_str();
    // A row is outside text as well: `rule:security/tainted-sources` makes a
    // value read back from a database `tainted`, which closes stored injection.
    let row = crate::derive::hydrates_a_row(owner_name);
    let outside = subject_outside || row || crate::derive::reads_a_peers_octets(owner_name);
    if let Ty::Class(qname, _) = env.interner.get(element) {
        let qname = qname.clone();
        // Two questions about the whole program, so both are only *recorded*
        // here — this is the one place a written class and the member that
        // asked for it are both in hand — and answered after the walk. Which
        // ones a call records is the **owner's** question and never the
        // spelling of the member: `crate::derive::hydrates_a_row` and
        // `crate::derive::reads_a_peers_octets` are the two rosters, and they
        // are what the shape branch below reads as well, so a class target and
        // a shape target cannot come to disagree about where a document came
        // from.
        let span = type_args.first().map_or(call_span, |ty| ty.span);
        // `rule:security/derived-codec-qualifiers`'s qualifier, asked of the
        // fields that receive the octets — see
        // [`crate::derive::check_decode_sites`].
        // A member that stands in for the class rather than building one
        // records nothing at all: there are no octets behind the door and no
        // fields being filled, so every question the three rosters below defer
        // is a question about a hydration that is not happening —
        // `crate::derive::stands_in_for_a_class` owns the reading.
        if crate::derive::stands_in_for_a_class(owner_name) {
            return Some((class_target(qname), list));
        }
        if outside {
            let format = if row {
                crate::derive::Format::Db
            } else {
                crate::derive::Format::Json
            };
            env.decode_sites.push(crate::derive::DecodeSite::new(
                format!("{owner}::{method}"),
                qname.clone(),
                format,
                span,
            ));
        }
        if row {
            // Both of `Core\Db`'s hydrating members, because the question is the
            // class's and not the statement's:
            // `rule:core-classes/db-column-types`'s map is read over the same
            // `#[Db\Derive]` mapping whether the rows were buffered or walked,
            // so a `streamAs<T>` that recorded no site would take at run time
            // the refusal its sibling takes while compiling.
            env.row_sites.push(crate::derive::RowSite::new(
                format!("{owner}::{method}"),
                qname.clone(),
                list,
                span,
            ));
        } else {
            // Every other written class is built out of a document, and every
            // one of those doors runs `nvs_stdlib::json`'s decoder over the
            // same derived codec — so what that decoder cannot build is asked
            // once here rather than once per member. See
            // [`crate::derive::check_json_sites`].
            env.json_sites.push(crate::derive::JsonSite::new(
                format!("{owner}::{method}"),
                qname.clone(),
                span,
            ));
        }
        return Some((class_target(qname), list));
    }
    // An inline shape declares its own fields, so every whole-program question
    // a class raises is already answered where it is written: there is no
    // declaration further down the file to find a deriving attribute on, no
    // property list to look a column type up in later, and no constructor a
    // contract could fill less than all of — `crate::derive::shape_codec` gives
    // a shape one parameter per field. The qualifier question for its own
    // fields is answered here, against the fields in hand. A class one of its
    // fields reaches is a declaration like any other, so that class records
    // the deferred sites below. What the shape records itself is the contract,
    // read straight off the type.
    if let Ty::Shape(fields) = env.interner.get(element) {
        let names: Vec<String> = fields.iter().map(|field| field.name.clone()).collect();
        let label = crate::derive::shape_class_label(&names);
        let span = type_args.first().map_or(call_span, |ty| ty.span);
        // Asked here rather than recorded, against the same roster the class
        // branch reads: what a shape asks is whether these octets came from
        // outside, which is the owner's answer and not the member's, so
        // `crate::derive::reads_a_peers_octets` is the one home for it and the
        // two branches cannot come to disagree.
        if outside {
            crate::derive::check_shape_decode_site(
                element,
                &format!("{owner}::{method}"),
                span,
                env.interner,
                env.diags,
            );
        }
        // A class a shape's field reaches, through another shape, an array or
        // a nullable at any depth, is built out of the same document, so it
        // records the sites a class at the root records
        // (`rule:security/derived-codec-qualifiers`). A row has no column for
        // a class, and that is refused by the column map, so only a document
        // decoder records them.
        if !row && !crate::derive::stands_in_for_a_class(owner_name) {
            let mut reached = Vec::new();
            crate::derive::classes_reached(element, env.interner, &mut reached);
            let member = format!("{owner}::{method}");
            // A `Core` value type that crosses as text is read from that text,
            // so it needs no codec and records no site.
            reached.retain(|class| !crate::derive::JSON_TEXT_CLASSES.contains(&class.as_str()));
            for class in reached {
                if outside {
                    env.decode_sites.push(crate::derive::DecodeSite::new(
                        member.clone(),
                        class.clone(),
                        crate::derive::Format::Json,
                        span,
                    ));
                }
                env.json_sites
                    .push(crate::derive::JsonSite::new(member.clone(), class, span));
            }
        }
        if let Some(codec) = crate::derive::shape_codec(element, env.interner, env.enums) {
            env.exprs.record_shape_codec(span, codec);
        }
        let shape = crate::expr_table::WrittenShape { label, codec: span };
        return Some((WrittenTarget::Shape(shape), list));
    }
    // `mixed` builds no class, so it records none of the deferred sites: each
    // element is a plain decoded value, tainted as `Core\Json::decode`'s are.
    if !list
        && matches!(env.interner.get(element), Ty::Mixed)
        && (owner_name, method) == MIXED_MEMBER
    {
        return Some((WrittenTarget::Mixed, false));
    }
    let found = env.interner.describe(first);
    let span = type_args.first().map_or(call_span, |ty| ty.span);
    env.diags.report(
        Diagnostic::error(
            code::E_TYPE_ARG_NOT_A_CLASS,
            format!(
                "`{owner}::{method}` builds a class or an inline shape, or a list of one, and \
                 `{found}` is none of those"
            ),
        )
        .with_primary(span, format!("`{found}` written here"))
        .with_help(
            "the type argument is what the method builds. It is a class with the attribute \
             its format needs, or a shape such as `{ id: uint, name: string }`. Write `array<…>` \
             around either one when the source is a list",
        ),
    );
    None
}

/// The enum a member on `nvs_stdlib::registry::WRITTEN_ENUM_MEMBERS` was written
/// with, reporting `E_TYPE_ARG_NOT_AN_ENUM` when what was written is not one.
///
/// A class, a shape, a scalar and an `array<...>` are all refused, and so is a
/// class whose constants a route's `allow:` may name: the member answers a
/// *case*, and only an enum has cases the runtime can look up by name. A
/// missing type argument was already reported by [`check_written_type_args`],
/// so it records nothing more here.
///
/// `None` for every member off that roster, which is a table lookup and nothing
/// more on the ordinary path.
pub(crate) fn written_enum_of(
    owner: &QName,
    method: &str,
    written: &[TypeId],
    type_args: &[Type],
    call_span: Span,
    env: &mut Env<'_>,
) -> Option<QName> {
    if !nvs_stdlib::registry::takes_written_enum(owner.as_str(), method) {
        return None;
    }
    let first = *written.first()?;
    if let Ty::Enum(qname, _) = env.interner.get(first) {
        return Some(qname.clone());
    }
    let found = env.interner.describe(first);
    let span = type_args.first().map_or(call_span, |ty| ty.span);
    env.diags.report(
        Diagnostic::error(
            code::E_TYPE_ARG_NOT_AN_ENUM,
            format!("`{owner}::{method}` returns a case of an enum, and `{found}` is not an enum"),
        )
        .with_primary(span, format!("`{found}` written here"))
        .with_help(
            "write the enum whose cases the route's `allow:` names, such as \
             `accessAs<Core\\Audience>()` or `accessAs<App\\Role>()`. A route whose `allow:` \
             names a class constant has no enum, and `access()` returns its name as a `string`",
        ),
    );
    None
}

/// `E_TYPE_ARG_COUNT` for a call site, from both places [`check_written_type_args`]
/// reports it: a list of the wrong length, and no list at all.
pub(crate) fn report_type_arg_count(sig: &MethodSig, member: &str, span: Span, env: &mut Env<'_>) {
    let names = sig.rare().type_params.join(", ");
    let expected = sig.rare().type_params.len();
    env.diags.report(
        Diagnostic::error(
            code::E_TYPE_ARG_COUNT,
            format!("`{member}` takes {expected} type argument(s)"),
        )
        .with_primary(span, format!("write `{member}<{names}>(…)`")),
    );
}

/// `sig` with the receiver's own type arguments substituted in — the
/// receiver-driven half of [`crate::generics`]' two binding sites.
///
/// `$cursor->current()` on a receiver typed `Iterator<int>` resolves to
/// `current(): T`, and there is no argument list to read `T` out of: the
/// binding is the receiver's. So the declaring interface's parameter names
/// (from [`nvs_hir::interfaces`], the one roster) are zipped against the
/// receiver's written arguments and the signature is rewritten concrete
/// before a single argument is checked — the same guarantee the argument-side
/// path already gives, that a type variable never survives a call site.
///
/// Everything else is returned untouched, which is every call in a program
/// that does not name one of `rule:iteration/concrete-generic-implements`'s two interfaces: `owner` must be
/// exactly the class the receiver is typed as, so an inherited member reached
/// through an implementing class is deliberately *not* substituted here.
/// Fixing `Counter`'s `T` from its `implements Iterable<int>` clause needs
/// [`crate::signatures::ClassSignature::implements`], and is the iteration
/// lowering's own work rather than this call site's.
pub(crate) fn substitute_receiver_args(
    receiver: TypeId,
    owner: &QName,
    sig: &MethodSig,
    env: &mut Env<'_>,
) -> MethodSig {
    let Ty::Class(qname, args) = env.interner.get(receiver).clone() else {
        return sig.clone();
    };
    // A member an `extend` block adds to a generic `Core` class: the block's
    // own names for the class's parameters take the receiver's arguments.
    if let Some(block) = env.signatures.get(owner)
        && block.added_to.as_ref() == Some(&qname)
        && !block.added_params.is_empty()
        && block.added_params.len() == args.len()
    {
        let bindings: crate::generics::Bindings = block
            .added_params
            .iter()
            .map(|name| std::sync::Arc::from(name.as_str()))
            .zip(args.iter().copied())
            .collect();
        return sig.clone().substituted(&bindings, env.interner);
    }
    if args.is_empty() || &qname != owner {
        return sig.clone();
    }
    // Two rosters, one question. `rule:iteration/concrete-generic-implements`'s interfaces are named by their
    // short name because a program writes `Iterator<int>` unqualified; a
    // `Core`-owned generic class is named in full, because `Core\ObjectSet` is
    // the only spelling there is. Neither can answer for the other's names, so
    // the fallback is a fallback rather than a merged table.
    let Some(params) = nvs_hir::interfaces::type_params(qname.short_name())
        .or_else(|| nvs_stdlib::registry::class_type_params(qname.as_str()))
    else {
        return sig.clone();
    };
    let bindings: crate::generics::Bindings = params
        .iter()
        .map(|name| std::sync::Arc::from(*name))
        .zip(args.iter().copied())
        .collect();
    sig.clone().substituted(&bindings, env.interner)
}

/// The call a [`help_function_for_a_subclass`] reads: the class that declares
/// the method, its name, the class the call named where it binds `static`,
/// and whether the call is written `Class::name(...)`.
pub(crate) struct NamedCall<'a> {
    pub owner: &'a QName,
    pub name: &'a str,
    pub called: Option<QName>,
    pub static_call: bool,
}

/// `rule:statements/static-is-a-member-modifier`'s help on the `E0401` that an
/// argument reported since `before`, when the argument is a function whose
/// parameter is a class strictly below the class the callable parameter
/// takes. Only a user declaration gets it; a `Core` or extension row keeps the
/// plain message.
///
/// Where the parameter wrote the declaring class or `self`, the help names
/// `callable(static)`. Where it wrote `static` and the call named a class
/// above the function's, the help names the class to call the method on. It
/// runs only after an argument was refused, so a call that checks costs
/// nothing more.
pub(crate) fn help_function_for_a_subclass(
    before: usize,
    args: &CallArgs,
    slots: &[ArgSlot],
    arg_types: &[TypeId],
    sig: Option<&MethodSig>,
    call: &NamedCall<'_>,
    env: &mut Env<'_>,
) {
    let (CallArgs::List(list), Some(sig)) = (args, sig) else {
        return;
    };
    if env.diags.len() == before || sig.core_class.is_some() || !sig.param_quals.is_empty() {
        return;
    }
    for ((arg, slot), &actual) in list.iter().zip(slots).zip(arg_types) {
        let ArgSlot::Param(index) = *slot else {
            continue;
        };
        let Some(&declared) = sig.params.get(index) else {
            continue;
        };
        let binds = sig
            .rare()
            .params_bind_static
            .get(index)
            .copied()
            .unwrap_or(false);
        let Some((taken, narrower)) = narrower_class_param(declared, actual, env) else {
            continue;
        };
        let wanted = match binds {
            false => call.owner,
            true => match &call.called {
                Some(called) => called,
                None => continue,
            },
        };
        if &taken != wanted {
            continue;
        }
        let only = env.interner.describe(narrower);
        let help = match (binds, call.static_call) {
            (false, _) => format!(
                "This function takes only `{only}`. Declare the parameter as `callable(static)`. \
                 Then a call on `{only}` takes a function for `{only}`."
            ),
            (true, true) => format!(
                "This function takes only `{only}`. Call the method on `{only}`, for example \
                 `{only}::{}(...)`.",
                call.name
            ),
            (true, false) => {
                format!("This function takes only `{only}`. Call the method on `{only}`.")
            }
        };
        let span = arg.value.span;
        let found = env.diags.iter_mut().skip(before).find(|d| {
            d.code == Some(code::E_TYPE_MISMATCH)
                && d.primary_span().is_some_and(|p| {
                    p.file == span.file && p.start >= span.start && p.end <= span.end
                })
        });
        if let Some(diag) = found {
            diag.notes.push(format!("help: {help}"));
        }
    }
}

/// The class a callable parameter's slot takes and the narrower class the
/// passed function takes at the same position, at the first position where the
/// function takes a class strictly below the slot's. `null` is set aside on
/// both sides.
fn narrower_class_param(
    declared: TypeId,
    actual: TypeId,
    env: &mut Env<'_>,
) -> Option<(QName, TypeId)> {
    let declared = env.interner.without_null(declared);
    let actual = env.interner.without_null(actual);
    let (Ty::CallableSig { params: slot, .. }, Ty::CallableSig { params: given, .. }) = (
        env.interner.get(declared).clone(),
        env.interner.get(actual).clone(),
    ) else {
        return None;
    };
    slot.iter().zip(given.iter()).find_map(|(&s, &g)| {
        let (Ty::Class(taken, _), Ty::Class(narrow, _)) =
            (env.interner.get(s).clone(), env.interner.get(g).clone())
        else {
            return None;
        };
        (taken != narrow && is_assignable(g, s, env.interner, env.graph, env.signatures))
            .then_some((taken, g))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ty::CoreShapeField;

    /// `rule:core-api/shape-flattens-at-the-abi`'s required half, asked of the rule itself: no registry row
    /// declares a shape parameter yet, so the call-site case that reports this
    /// arrives with `Core\Db::open` and this is what holds the rule until then.
    /// Both directions in one test on purpose — a bag is the all-optional
    /// special case, so a rule that reported a missing key correctly and also
    /// reported one for every bag would look right on either half alone.
    #[test]
    fn a_required_key_is_missing_only_when_the_literal_omits_it() {
        let mut interner = crate::ty::TypeInterner::new();
        let ty = interner.mixed();
        let key = |name: &str, required: bool| CoreShapeField {
            name: name.to_owned(),
            ty,
            required,
            qual: None,
            text: nvs_stdlib::registry::ParamText::Plain,
        };
        let shape = [key("driver", true), key("host", true), key("port", false)];

        assert_eq!(
            missing_required_keys(&shape, &["driver"]),
            ["host"],
            "an optional key is never missing, and a written one is not either",
        );
        assert_eq!(
            missing_required_keys(&shape, &["port"]),
            ["driver", "host"],
            "reported in the merged list's own order, not the literal's",
        );
        assert!(missing_required_keys(&shape, &["host", "driver"]).is_empty());
        assert_eq!(required_key_names(&shape), "driver, host");

        // `rule:core-api/shape-rules` R2's bag: every field optional, so this rule has nothing to
        // say about one however little the call site wrote.
        let bag = [key("by", false), key("comparator", false)];
        assert!(missing_required_keys(&bag, &[]).is_empty());
        assert_eq!(required_key_names(&bag), "");
    }
}
