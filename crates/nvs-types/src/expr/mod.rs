//! A minimal bidirectional expression checker: the dispatch, and the modules
//! each rule lives in.
//!
//! [`check_expr`] takes an optional expected type: an
//! [`nvs_syntax::ast::ExprKind::ArrayLiteral`] checked against an `array<T>`
//! target checks every element directly against `T` (`rule:types/arrays` — "never
//! inferred and then compared"); anything else infers its type bottom-up and,
//! when an expected type was given, reports `E_TYPE_MISMATCH` on a mismatch
//! via [`is_assignable`].
//!
//! # This file is the dispatch, and the rules live elsewhere
//!
//! [`infer`] is one arm per AST expression variant. An arm that is a couple of
//! lines stays inline; an arm carrying a rule of its own is one call into the
//! module that owns that rule. **That is this file's whole charter**, and it
//! is what the directory exists to hold: `expr.rs` reached 3.5k lines by
//! growing every new rule into the same file, and a `mod.rs` that accepts
//! "just this one helper" is that file again within a week.
//!
//! | module | owns |
//! |---|---|
//! | [`args`] | a call's arguments, its options bag, its type arguments |
//! | [`assign`] | `rule:types/unions-and-mixed`'s assignability, and the positions applying it |
//! | [`calls`] | which member a call resolves to; `rule:types/callable-values`'s `callable` |
//! | [`cover`] | `rule:expressions/a-match-over-an-enum-covers-every-case`: which cases a `match` names |
//! | [`isolate`] | `rule:security/isolate-shares-nothing`'s `spawn script` and `await`, and what each types as |
//! | [`iteration`] | `rule:iteration/two-interfaces`'s `foreach` sources and `yield` forms |
//! | [`literals`] | how a literal takes its type from its position |
//! | [`members`] | a property, class constant or enum case, and who diagnoses it |
//! | [`operators`] | `rule:types/arithmetic`'s result table and the refusals layered on it |
//! | [`presence`] | `rule:classes/unset-is-refused-on-a-property`'s `isset(...)`, and what its operands may be |
//! | [`quals`] | `rule:security/tainted-qualifier`'s `tainted`, `rule:security/secret-qualifier`'s `secret`, and their sinks |
//! | [`type_test`] | `rule:types/type-test`'s `is`: what it answers, what it folds, and the two right-hand sides it refuses |
//!
//! Two fallbacks are deliberate and belong to no module. A method/static call
//! not statically resolvable to a known signature — an unresolved receiver, a
//! dynamic member name, a `Core`-namespaced target with no modeled stdlib
//! signature — types as `mixed` with no diagnostic, the same way this checker
//! only ever reports what it can be sure of. `empty(...)` is the other: its
//! operand is still left entirely unchecked, which is [`presence`]'s next
//! slice rather than a decision — `isset(...)`'s operands are checked there
//! now, and PHP's "an unset operand is tolerated" is answered by `rule:types/declaration` instead, every local being declared before it can be named at all.

use nvs_diagnostics::{Diagnostic, SourceFile, Span, code};
use nvs_hir::{ClassGraph, QName, SymbolKind};
use nvs_syntax::ast::{
    AnonObjectField, Arg, ArrayItem, AssignOp, BinaryOp, CallArgs, CatchArm, ClassTarget, Expr,
    ExprKind, FnBody, FnExpr, ForeachBinding, ForeachBindingTy, MemberName, NewTarget, StringPart,
    Type, TypeKind, UnaryOp,
};
use rustc_hash::FxHashSet;

use crate::expr_table::{ArgSlot, ExprInfo, ForeachDrive, ResolvedCall};
use crate::locals::{Captures, Live, LocalScope, check_block};
use crate::lower::{lower_optional_type, lower_type};
use crate::signatures::{
    MethodSig, SignatureTable, resolve_method, resolve_method_ref, resolve_property,
    resolve_property_owned,
};
use crate::ty::{ShapeField, Ty, TypeId, TypeInterner};
use crate::{Ctx, Env, FnSelf, span_text, strip_sigil};

// One expression checker split across this directory — see each module's own
// header for what it owns. A rule reaches its neighbours as `pub(crate)`,
// which is the reach it had when `expr` was a single file, and no further.
pub(crate) mod args;
pub(crate) mod assign;
pub(crate) mod calls;
pub mod cover;
pub(crate) mod isolate;
pub(crate) mod iteration;
pub(crate) mod literals;
pub(crate) mod members;
pub(crate) mod operators;
pub(crate) mod presence;
pub mod quals;
pub(crate) mod type_arguments;
pub(crate) mod type_test;

use self::{
    args::*, assign::*, calls::*, iteration::*, literals::*, members::*, operators::*, quals::*,
    type_test::*,
};

// What the rest of the crate reaches through `crate::expr::…`, unchanged by
// the split: the same names, at the same path, whichever module now holds
// them.
pub(crate) use self::{
    assign::{
        built_fits, check_return, field_fits, is_assignable, note_float_widening_at,
        report_mismatch,
    },
    iteration::{
        check_foreach_inout, check_foreach_key, check_foreach_value, foreach_key_ty, foreach_source,
    },
    literals::{
        NoArrayType, check_anon_object, check_array_key_type, int_literal_digits,
        synthesize_array_literal,
    },
    members::{
        can_hold_an_object, check_unset_target, is_this_receiver, reject_finish_marker_arm,
        reject_uncatchable_arm, resolve_class, resolve_class_expr,
    },
    operators::{
        record_secret_equality, record_value_equality, reject_carrier_as_text,
        reject_disjoint_equality, reject_second_default, require_stringable,
    },
    quals::{reject_secret_attribute_constant, reject_secret_output},
};

/// Public because `nvs-ir` asks the same roster this crate does: a `Core` class
/// name a downcast and an anonymous function parameter's entry check can test a value
/// against is exactly the one `is` accepts, and one predicate answering
/// both is what keeps the two passes from disagreeing about which names have a
/// descriptor.
pub use self::members::testable_core_class;

/// Whether `ty` carries `rule:security/secret-qualifier`
/// 's `secret` qualifier — the one thing outside this crate a *declared*
/// type is asked, and asked at the one end that knows.
///
/// `rule:errors/record-transformations`'s redaction row is two halves of one rule about one record,
/// and neither half can be decided from a value: `secret` is a qualifier on a
/// declared type, erased everywhere below the checker. The call-site half is
/// [`quals::reject_secret_debug_argument`], made here; the property half is a
/// bit per field slot, carried down through `nvs_ir::ir::Class::secret_fields`
/// to `nvs_runtime::ClassDesc` so `nvs_stdlib::debug`'s walk can answer it
/// from an instance. This is what that lowering reads.
pub fn type_is_secret(ty: TypeId, interner: &TypeInterner) -> bool {
    quals::is_secret(ty, interner)
}

/// Whether a value of type `ty` may contain a `secret` anywhere: the atom, a
/// nullable or union member, an element or a shape field. [`type_is_secret`]
/// asks only the atom. The erased read and the erased call ask this wider
/// question, because `?secret string` is still a secret when it is not `null`.
pub fn type_contains_secret(ty: TypeId, interner: &TypeInterner) -> bool {
    quals::contains_secret(ty, interner)
}

/// Checks `expr`, optionally against `expected`, returning the type it was
/// found (or, for an array literal checked against a target, declared) to
/// have. Reports `E_TYPE_MISMATCH` when `expected` is given and not
/// satisfied.
///
/// A parenthesised group reports nothing of its own: [`infer`]'s `Paren` arm
/// re-enters here with the same `expected`, so by the time this returns the
/// group's inner expression has already had the whole of this function applied
/// to it — the refusal below, and the callable one above it — at its own,
/// narrower span. Repeating either here is one mistake reported twice, a column
/// apart, which is what `Door::a(({ name: "x" }))` used to print.
///
/// An expression that contains a node the parser already refused reports
/// neither: its type is a stand-in, and the parser's error is the real one
/// ([`Env::refused_exprs`]). That covers the refused argument itself and a call
/// whose result type was inferred from it.
///
/// An expression that reported an error of its own while it was checked
/// reports neither either, for the same reason: its type is a stand-in, often
/// with `mixed` in it, so `float $f = $box->top;` over a nullable `$box` is the
/// one `E0459` and not a second mismatch about the `mixed` it recovered with.
pub(crate) fn check_expr(
    expr: &Expr,
    expected: Option<TypeId>,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    let refused_before = env.refused_exprs;
    let errors_before = env.diags.error_count();
    let actual = infer(expr, expected, live, scope, ctx, env);
    if let Some(expected_id) = expected
        && !matches!(expr.kind, ExprKind::Paren(_))
        && env.refused_exprs == refused_before
        && env.diags.error_count() == errors_before
    {
        // A written signature is a callable position like the bare type is
        // (`rule:types/callable-signature`), so a value that is not a callable
        // at all gets `rule:types/callable-values`'s own refusal at
        // either spelling rather than a bare mismatch at one of them.
        let wants_callable = matches!(
            env.interner.get(expected_id),
            Ty::Callable | Ty::CallableSig { .. }
        );
        if wants_callable && report_non_callable_value_if_applicable(expr, env) {
            return actual;
        }
        if is_assignable(actual, expected_id, env.interner, env.graph, env.signatures) {
            assign::note_float_widening(expr, actual, expected_id, env);
        } else {
            report_mismatch(expr.span, expected_id, actual, env);
        }
    }
    actual
}

/// [`check_expr`] for an expression used as a **condition**, and the one site
/// in this crate that asks what a condition's type is.
///
/// `rule:expressions/truthy-positions` makes a condition the one place a value is tested without `as`, so
/// there is nothing to check here in the ordinary sense — its truthy table has
/// a row for every type. What it does not have is a row for a value that is
/// not one, which is [`reject_void_condition`]'s whole subject. Every position
/// that tests a value without an operator goes through here — `if`, `while`,
/// `do`/`while`, a `for` header's middle clause and a ternary's condition —
/// while `!` and `empty()` report the same thing at their own arms, having
/// already inferred their operand for a reason of their own.
///
/// `&&`, `||` and `??` are deliberately *not* here: they are `rule:types/arithmetic`'s
/// operands and keep `E0718` through
/// [`operators::reject_void_operand`](reject_void_operand). See
/// [`code::E_VOID_IS_NOT_A_CONDITION`] for where that line is drawn and why.
pub(crate) fn check_condition(
    cond: &Expr,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    let ty = check_expr(cond, None, live, scope, ctx, env);
    reject_void_condition(ty, cond.span, env);
    operators::warn_nullable_condition(ty, cond.span, env);
    ty
}

/// [`check_expr`] for an expression used as its own **statement**.
///
/// Two shapes mean something in that position and nothing anywhere else, so
/// this is where they are told apart rather than by threading a flag through
/// the whole dispatch. Both mirror `nvs_ir::lower::Lowering::lower_expr_stmt`
/// exactly, and both look through parentheses for its reason: `(require 'a');`
/// is the same statement, `nvs_syntax::ast::Expr::unparenthesized` being what
/// finds the root there too.
///
/// * `yield $v;` — `rule:iteration/generators`'s suspension point, whose value nothing
///   consumes. [`infer`]'s own arm refuses every *other* position (`E0448`),
///   so this call is the one path that reaches [`infer_yield`].
/// * `require '…';` — `rule:statements/require-is-the-only-inclusion-construct`'s statement form, lowered to nothing because
///   the graph is resolved at compile time. Only the path expression is
///   checked; [`infer`]'s arm refuses the value form (`E0704`).
///
/// Everything else is an ordinary expression and goes straight to
/// [`check_expr`] with no expectation. One whose type is `never` is recorded
/// ([`crate::expr_table::ExprTypeTable::is_never_stmt`]), because
/// `crate::returns` counts that statement as an exit. A method call that some
/// subtype overrides is not recorded: nothing yet checks an override's return
/// type against the one it replaces, so the code that runs may return. A call
/// whose result must be used is refused here too, by [`reject_unused_result`],
/// because a statement is the one position that throws a result away.
pub(crate) fn check_expr_stmt(
    expr: &Expr,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    let inner = expr.unparenthesized();
    match &inner.kind {
        ExprKind::Yield { key, value } => {
            infer_yield(
                inner,
                key.as_deref(),
                value.as_deref(),
                live,
                scope,
                ctx,
                env,
            );
        }
        ExprKind::Require { path } => {
            check_expr(path, None, live, scope, ctx, env);
        }
        _ => {
            let ty = check_expr(expr, None, live, scope, ctx, env);
            let dispatched = matches!(
                env.exprs.lookup(inner.span),
                Some(ExprInfo::Call(call) | ExprInfo::ClassRefCall(call)) if call.overridden
            );
            if matches!(env.interner.get(ty), Ty::Never) && !dispatched {
                env.exprs.record_never_stmt(expr.span);
            }
            reject_unused_result(inner, env);
        }
    }
}

/// `E_RESULT_NOT_USED`: a call to a member on
/// `nvs_stdlib::registry::MUST_USE_MEMBERS`, written as a statement of its
/// own, so nothing can ever read its result.
///
/// It reads the call [`check_expr`] has just recorded on the span, so an
/// imported class name and parentheses reach the same declaring class and
/// member as the full name does. A call nested inside a larger statement, such
/// as `Core\Process::spawn(…)->wait();`, is the receiver of that statement's
/// own call and is never looked at here.
fn reject_unused_result(inner: &Expr, env: &mut Env<'_>) {
    let Some(ExprInfo::Call(call) | ExprInfo::ClassRefCall(call)) = env.exprs.lookup(inner.span)
    else {
        return;
    };
    let Some(help) = nvs_stdlib::registry::must_use_help(call.class.as_str(), &call.method) else {
        return;
    };
    let member = call.label();
    env.diags.report(
        Diagnostic::error(
            code::E_RESULT_NOT_USED,
            format!("the result of `{member}` is not used"),
        )
        .with_primary(inner.span, "this result is not kept in a variable")
        .with_help(help),
    );
}

/// The dispatch: one arm per AST expression variant, each either a couple of
/// lines or a single call into the module that owns its rule.
///
/// `pub(crate)` for one caller: [`super::operators::infer_conversion`] needs
/// the *placing* walk rather than [`check_expr`]'s conforming one, so a numeric
/// literal written directly under an `as` takes the target as its expectation
/// (`rule:types/numeric-literal-placement`).
///
/// Every expression is noted for [`crate::provenance`] once its type is
/// known, which records nothing unless the editor asked for it. Text written
/// where a `secret` is expected is noted for [`crate::redaction`].
pub(crate) fn infer(
    expr: &Expr,
    expected: Option<TypeId>,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    if let Some(expected) = expected {
        crate::redaction::note_secret_text(expr, expected, env);
    }
    let mut ty = infer_kind(expr, expected, live, scope, ctx, env);
    if env.interner.is_too_large(ty) {
        report_type_too_large(expr, env);
        ty = env.interner.error();
    }
    crate::provenance::note(expr, ty, scope, env);
    ty
}

/// Reports that the type of `expr` is past the bound of
/// [`crate::ty::TypeInterner::is_too_large`]. The caller then gives the
/// expression the error type, so a use of it is not reported too.
#[cold]
fn report_type_too_large(expr: &Expr, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::error(
            code::E_INFERRED_TYPE_TOO_LARGE,
            format!(
                "the type of this value has more than {} parts or {} levels",
                nvs_hir::aliases::MAX_PARTS,
                nvs_hir::aliases::MAX_LEVELS
            ),
        )
        .with_primary(expr.span, "this type is too large")
        .with_help("use a class for a part of the value"),
    );
}

#[expect(
    clippy::too_many_lines,
    reason = "one match arm per AST expression variant, each a couple of lines"
)]
fn infer_kind(
    expr: &Expr,
    expected: Option<TypeId>,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    match &expr.kind {
        ExprKind::Null => env.interner.null(),
        ExprKind::Bool(value) => infer_bool_literal(*value, expected, env),
        ExprKind::Int(span) => infer_int_literal(*span, expr.span, expected, env),
        ExprKind::Float(span) => infer_float_literal(*span, expr.span, expected, env),
        // `rule:types/duration`: a duration like `1h30m` is `Core\Time\Duration` and nothing
        // places it — the suffix *is* the type, unlike `rule:types/decimal`'s fractional
        // literal just above. The lexer has already run the grammar and
        // reported anything wrong, so there is nothing left to check here.
        ExprKind::Duration(_) => env
            .interner
            .class(QName::parse(nvs_stdlib::time::DURATION_NAME)),
        ExprKind::Str(span) => infer_str_literal(*span, expected, env),
        ExprKind::Interpolated(parts) => infer_interpolated(expr, parts, live, scope, ctx, env),
        ExprKind::HtmlTemplate(parts) => infer_html_template(parts, live, scope, ctx, env),
        ExprKind::Variable(span) => {
            // The name is borrowed from the source, which outlives `env`'s
            // borrow, so a read copies no name.
            let src = env.src;
            let name = strip_sigil(span_text(src, *span));
            let ty = check_read(name, expr.span, live, scope, env);
            // A narrowing is only usable below the checker if the read that
            // benefits from it says so — `ExprInfo::NarrowedRead` owns why the
            // fact belongs here rather than at each consumer. The equality is
            // what keeps an *unnarrowed* read (and a `check_read` that
            // recovered with `mixed` after reporting) from recording one.
            if scope.narrowed_ty(name) == Some(ty) {
                env.exprs
                    .record(expr.span, ExprInfo::NarrowedRead { to: ty });
            }
            // A read under `is static`'s true edge is on E0741's list, which
            // is asked after the walk: `crate::check::yields_the_called_class`.
            // A local declared with a type that binds `static` takes only
            // values on that list, so each read of it is on the list too.
            if scope.carries_called_class(name) || scope.static_local(name).is_some() {
                scope.note_called_class_read(expr.span);
            }
            ty
        }
        ExprKind::ConstFetch(_) => env.interner.mixed(),
        ExprKind::SelfExpr | ExprKind::StaticExpr => class_of_ctx(ctx, env),
        ExprKind::ParentExpr => env.interner.mixed(),
        ExprKind::ArrayLiteral(items) => {
            check_array_literal(expr.span, items, expected, live, scope, ctx, env)
        }
        ExprKind::AnonObject(fields) => {
            check_anon_object(expr.span, fields, expected, live, scope, ctx, env)
        }
        ExprKind::Unary { op, expr: inner } => {
            // `infer`, not `check_expr`: the operand inherits an *expectation*
            // rather than a position it has to satisfy, so a `-$n` under a
            // `-1` target is still an ordinary mismatch reported once, at the
            // negation, rather than twice.
            let hint = negated_literal_expectation(*op, inner, expected, env.interner);
            let inner_ty = infer(inner, hint, live, scope, ctx, env);
            match op {
                // `!` is `rule:expressions/truthy-positions`'s truthy test written out rather than one of
                // `rule:types/arithmetic`'s rows, so its `void` operand is the condition
                // refusal and not the arithmetic one below it.
                UnaryOp::Not => {
                    reject_void_condition(inner_ty, expr.span, env);
                    env.interner.bool_ty()
                }
                UnaryOp::Neg | UnaryOp::Plus | UnaryOp::BitNot => {
                    reject_unary_arith_operand(*op, inner_ty, expr.span, env);
                    negated_literal_result(*op, inner_ty, env.interner)
                }
                // `UnaryOp::Suppress` is not a row here and never will be: the
                // parser refuses `@` where it is written (`E0236`), so nothing
                // this function can be handed carries it. The wildcard is the
                // `#[non_exhaustive]` enum's, not that operator's.
                _ => inner_ty,
            }
        }
        ExprKind::PreIncDec { expr: inner, .. } | ExprKind::PostIncDec { expr: inner, .. } => {
            note_write(inner, scope, env);
            // An increment is `rule:types/arithmetic`'s `± 1` and produces the target's
            // own type — the write does not widen it, exactly as `$x += 1`
            // does not. `reject_increment_on_non_numeric` owns which targets
            // that table leaves nothing to lower for.
            //
            // It is also a *write*, which is the half this arm used to leave
            // out: `nvs_ir::lower` desugars `$x++` into the same `$x = $x + 1`
            // a compound assignment becomes, so the three targets
            // [`check_write_target`] refuses have no more of a place to put
            // `± 1` than they had to put an assigned value. Marking the
            // subscript levels first is what lets `refused_as_a_write_target`
            // hold `E0482` back for `$maybe?->rows["0"]++`, whose nullable
            // base is a symptom of the `?->` the next call names properly;
            // `false` because `$a[]++` names no element and stays
            // `E_APPEND_IN_READ_POSITION`.
            mark_write_target_levels(inner, false, env);
            let inner_ty = check_expr(inner, None, live, scope, ctx, env);
            let before = env.diags.len();
            check_write_target(inner, ctx, env);
            // A target with nowhere to write to is one mistake, not two: the
            // `?int` a refused `$maybe?->n` reads as would otherwise take a
            // second, narrower diagnostic for a nullability the first one is
            // already about.
            if env.diags.len() == before {
                reject_increment_on_non_numeric(inner_ty, expr.span, env);
            }
            inner_ty
        }
        ExprKind::Binary { op, operands } => {
            let (lhs, rhs) = (&operands.lhs, &operands.rhs);
            // PHP's `??` is "absent or `null`, without the warning", so no read
            // under one takes `rule:types/absent-storage-is-never-a-zero-value`'s throw — and that
            // is the whole chain, not only the outermost level: PHP reads
            // `$a["k"]["j"] ?? "d"` as "`"d"` unless every level is there".
            // `presence::mark_guarded_places` is the walk, shared with `isset`
            // and `empty` so the three cannot drift apart, and it runs before
            // the operand is checked because the arms that read the mark are
            // inside that check — see `Env::coalesce_guarded`.
            if *op == BinaryOp::Coalesce {
                presence::mark_guarded_places(lhs, env);
            }
            // The literal side is checked *second*, so the type it takes its
            // placement from is already in hand — see
            // [`uint_operand_expectation`] for why `uint` is the only type
            // that placement changes anything for. When both sides are digit
            // runs neither places the other and the source order stands, which
            // is also the order every diagnostic below is reported in.
            //
            // `&&` and `||` are always checked left first, because their right
            // operand runs on one edge of the left alone and is therefore a
            // branch (`rule:types/narrowing`). It is checked under what
            // `crate::locals::narrow` installs for the left's true edge after
            // `&&` and its false edge after `||`, exactly as an `if`'s
            // then-block and `else` block would be, and the narrowing is taken
            // off again before the result is typed.
            //
            // `??`'s right operand is a value of the whole expression, so it is
            // inferred under the whole expression's expectation, or under the
            // left operand's type where it is an array literal and the
            // position names none ([`value_arm_expectation`]). `infer`, not
            // `check_expr`: the whole expression is checked against its
            // position once, by its caller, so a wrong default is reported
            // there with that position's own code, and only once. The operand
            // is inferred inside its parentheses for the same reason: a
            // parenthesised expression checks what it contains against its
            // expectation, and the caller's check can be wider than that one.
            // An argument takes a `tainted bytes` for a `bytes` parameter, so
            // `Core\Bytes::length($b ?? ("" as tainted bytes))` compiles.
            let short_circuits = matches!(op, BinaryOp::And | BinaryOp::Or);
            let (lhs_ty, rhs_ty) = if !short_circuits
                && matches!(lhs.kind, ExprKind::Int(_))
                && !matches!(rhs.kind, ExprKind::Int(_))
            {
                let rhs_ty = check_expr(rhs, None, live, scope, ctx, env);
                let placed = uint_operand_expectation(lhs, rhs_ty, env.interner);
                (check_expr(lhs, placed, live, scope, ctx, env), rhs_ty)
            } else {
                let lhs_ty = check_expr(lhs, None, live, scope, ctx, env);
                let narrowed = if short_circuits {
                    crate::locals::narrow(lhs, *op == BinaryOp::And, scope, env)
                } else {
                    crate::locals::Narrowing::default()
                };
                let placed = uint_operand_expectation(rhs, lhs_ty, env.interner);
                let rhs_ty = if *op == BinaryOp::Coalesce {
                    let hint = placed.or_else(|| value_arm_expectation(expected, rhs, lhs_ty, env));
                    infer(rhs.unparenthesized(), hint, live, scope, ctx, env)
                } else {
                    check_expr(rhs, placed, live, scope, ctx, env)
                };
                narrowed.restore(scope);
                (lhs_ty, rhs_ty)
            };
            if *op == BinaryOp::Concat {
                require_stringable(lhs_ty, lhs.span, env);
                require_stringable(rhs_ty, rhs.span, env);
                // `rule:core-classes/html-escape-answers-markup`: `.` has no row for the HTML carrier, which is
                // the refusal that makes `+` the composition operator rather
                // than one of two.
                reject_carrier_as_text(lhs_ty, lhs.span, env);
                reject_carrier_as_text(rhs_ty, rhs.span, env);
            }
            let before = env.diags.len();
            let ty = binary_result(*op, lhs_ty, rhs_ty, expr.span, env);
            if matches!(op, BinaryOp::Eq | BinaryOp::NotEq) {
                crate::case_options::check_mapped_literal(
                    lhs,
                    rhs,
                    matches!(op, BinaryOp::NotEq),
                    ctx,
                    env,
                );
            }
            regroup_bitwise_over_comparison(*op, lhs, rhs, expr.span, before, env);
            ty
        }
        ExprKind::Assign { op, by_ref, sides } => {
            let (target, value) = (&sides.target, &sides.value);
            // `$a = &$b;` — refused here rather than left to `check_assign`,
            // whose whole job is the type on either side of a `=` and which
            // has nothing to say about the `&`. Reported and then checked
            // anyway, so a reference assignment that is *also* a type error
            // says both things in one run.
            if *by_ref {
                report_by_reference_assignment(expr.span, value.span, env);
            }
            check_assign(*op, expr.span, target, value, live, scope, ctx, env)
        }
        ExprKind::Ternary(parts) => {
            let (cond, then, else_) = (&parts.cond, &parts.then, &parts.else_);
            let cond_ty = check_condition(cond, live, scope, ctx, env);
            // `rule:types/narrowing`: the two arms are branches, so each is
            // checked under exactly what `crate::locals::narrow` installs for
            // an `if`'s then-block and its `else` block, and each narrowing is
            // taken off again before anything after the arm is checked.
            // `$a ?: $b` (`then` omitted) evaluates to `$a` itself on the
            // truthy path — its type joins the union the same way an
            // explicit `then` branch would, and its `else` arm is the same
            // false edge as the long form's.
            //
            // Each arm is a value of the whole expression, so it is inferred
            // under the whole expression's own expectation: `[]` in
            // `return $c ? $a : [];` is the declared `array<float>`. It is
            // `infer` for `??`'s reason in the `Binary` arm above. `$a ?: []`'s
            // else arm takes `$a`'s type where the position names none, as
            // `??`'s right operand does ([`value_arm_expectation`]).
            let then_ty = match then {
                Some(then) => {
                    let narrowed = crate::locals::narrow(cond, true, scope, env);
                    let ty = infer(then.unparenthesized(), expected, live, scope, ctx, env);
                    narrowed.restore(scope);
                    ty
                }
                None => cond_ty,
            };
            let else_hint = if then.is_none() {
                value_arm_expectation(expected, else_, cond_ty, env)
            } else {
                expected
            };
            let narrowed = crate::locals::narrow(cond, false, scope, env);
            let else_ty = infer(else_.unparenthesized(), else_hint, live, scope, ctx, env);
            narrowed.restore(scope);
            // A branch is the ternary's value, so a `void` call in one is the
            // operand with no value `E0718` names, used or not.
            if let Some(then) = then
                && matches!(env.interner.get(then_ty), Ty::Void)
            {
                operators::report_void_operand(then.span, env);
            }
            if matches!(env.interner.get(else_ty), Ty::Void) {
                operators::report_void_operand(else_.span, env);
            }
            env.interner.make_union([then_ty, else_ty])
        }
        ExprKind::Conversion {
            expr: inner,
            ty,
            legacy,
        } => infer_conversion(expr, inner, ty, *legacy, live, scope, ctx, env),
        ExprKind::TypeTest {
            expr: inner,
            against,
        } => infer_type_test(expr, inner, against, live, scope, ctx, env),
        ExprKind::Call { callee, args } => {
            // `rule:types/anonymous-function-self-name`'s self-name, resolved before the callee is checked
            // as an expression: it is a name this anonymous function's body binds and not
            // a value, so `check_expr` has nothing to say about it and would
            // answer `mixed` for an unknown constant instead.
            // `calls::check_anon_fn` owns the rule.
            if let ExprKind::ConstFetch(name) = &callee.kind
                && let Some(fn_self) = &env.fn_self
                && fn_self.name == span_text(env.src, name.span)
            {
                let ret = fn_self.ret;
                env.exprs.record(callee.span, ExprInfo::AnonFnSelf);
                // The anonymous function being written is its own signature, so the
                // arguments are held to its parameter list here rather than to
                // `nvs_runtime::callable`'s tag at a time
                // (`calls::check_self_name_args`). The three argument shapes it
                // hands back are the ones with no parameter to be checked
                // against, and they take the ordinary walk below.
                if check_self_name_args(expr, args, live, scope, ctx, env).is_none() {
                    let types = check_args(args, live, scope, ctx, env);
                    if let CallArgs::List(list) = args
                        && let Some(fn_self) = &env.fn_self
                    {
                        let params = fn_self.params.clone();
                        calls::reject_qualified_spreads(list, &types, &params, env);
                    }
                }
                report_args_with_no_parameter_list(args, &[], NoParameterList::Callable, env);
                if matches!(args, CallArgs::MethodRef) {
                    return env.interner.callable();
                }
                return ret;
            }
            let callee_ty = check_expr(callee, None, live, scope, ctx, env);
            // A `callable(static)` parameter of this method: a call through it
            // is proven when each `static` argument is the called class
            // (`calls::check_call_through_static_callback`).
            if let Some(ret) = calls::check_call_through_static_callback(
                expr, callee, callee_ty, args, live, scope, ctx, env,
            ) {
                return ret;
            }
            // `rule:types/callable-signature`: where the callee's type names
            // its parameters, the arguments are proven here rather than a tag
            // at a time in `nvs_runtime::callable`. Ahead of `check_args`
            // because each argument is checked against the parameter it fills,
            // which is also where an anonymous function argument takes its own
            // parameter types from (`calls::check_call_through_signature`).
            if let Some(ret) =
                check_call_through_signature(expr, callee_ty, args, live, scope, ctx, env)
            {
                return ret;
            }
            let types = check_args(args, live, scope, ctx, env);
            // A callee that is not callable at all reports that instead
            // (`rule:types/one-mistake-reports-once`). So does a bare name that
            // names no function: it was reported as `E0320` and answers
            // `mixed`, but it is not a value a program could have called.
            let unresolved_name = matches!(callee.kind, ExprKind::ConstFetch(_))
                && matches!(env.interner.get(callee_ty), Ty::Mixed);
            let dynamic = !unresolved_name
                && matches!(
                    env.interner.get(callee_ty),
                    Ty::Callable | Ty::Mixed | Ty::SecretMixed
                );
            let types = if dynamic { types } else { Vec::new() };
            report_args_with_no_parameter_list(args, &types, NoParameterList::Callable, env);
            if matches!(args, CallArgs::MethodRef) {
                return env.interner.callable();
            }
            report_call_on_non_callable(callee_ty, expr.span, env);
            env.interner.mixed()
        }
        ExprKind::MethodCall {
            object,
            method,
            nullsafe,
            type_args,
            args,
        } => infer_method_call(
            expr,
            expected,
            &object.expr(),
            method,
            *nullsafe,
            type_args,
            args,
            live,
            scope,
            ctx,
            env,
        ),
        ExprKind::StaticCall {
            class,
            method,
            type_args,
            args,
        } => infer_static_call(
            expr,
            &class.expr(),
            method,
            type_args,
            args,
            live,
            scope,
            ctx,
            env,
        ),
        ExprKind::PropertyAccess {
            object,
            property,
            nullsafe,
        } => check_property_access(
            expr.span,
            &object.expr(),
            property,
            *nullsafe,
            false,
            live,
            scope,
            ctx,
            env,
        ),
        ExprKind::StaticPropertyAccess { class, name } => {
            let class = class.expr();
            let class: &Expr = &class;
            check_expr(class, None, live, scope, ctx, env);
            reject_class_side_outside_class(class, ctx, env);
            // `$o::$mode` is `$o::f()`'s mistake written on storage, and not one
            // of `rule:types/class-reference-sites`'s three sites: a static
            // property's storage is resolved where the access is written, so
            // no value on the class side has a storage to name. Left
            // unreported, the arm below records nothing and `nvs-ir` panics
            // naming the table — see `members::reject_dynamic_class_name`.
            if !members::is_written_class_side(class) {
                env.diags.report(
                    Diagnostic::error(
                        code::E_DYNAMIC_CLASS_NAME,
                        "the class side of a `::` static property must be a written class name",
                    )
                    .with_primary(class.span, "not a class name")
                    .with_help(
                        "write the class name, such as `App::$mode`, or `self::$mode` inside the \
                         class. A `class<T>` value works with `new`, a `::` call and `is`, but \
                         not with a static property",
                    ),
                );
                return env.interner.mixed();
            }
            // A static property's storage is resolved where the access is
            // written, so `static::` — which PHP re-resolves against the
            // *called* class — has no honest answer here. See
            // `code::E_STATIC_PROPERTY_LATE_BOUND`, which owns the rule.
            if matches!(class.kind, ExprKind::StaticExpr) {
                env.diags.report(
                    Diagnostic::error(
                        code::E_STATIC_PROPERTY_LATE_BOUND,
                        "`static::` does not resolve a static property",
                    )
                    .with_primary(class.span, "the called class is only known at run time")
                    .with_help(
                        "write `self::` for the class this is declared in, or name the class \
                         whose storage is meant",
                    ),
                );
            }
            let text = span_text(env.src, *name);
            let prop_name = strip_sigil(text).to_owned();
            // Resolved through the *owning* class so `rule:core-api/written-visibility`'s level test
            // reaches the static spelling too — `Foo::$secret` is the same
            // access as `$foo->secret` with the receiver written as a name.
            let qname = resolve_class_expr(class, ctx, env);
            // A `Core` class declares no static property, and `nvs-hir`'s member
            // check passes every `Core` name on to this phase, so `E0309` is
            // reported here. Left unreported, `Core\Path::$m()` reaches `nvs-ir`
            // with nothing recorded and panics there.
            if let Some(core) = qname.as_ref().filter(|q| q.is_core()) {
                env.diags.report(
                    Diagnostic::error(
                        code::E_UNDEFINED_MEMBER,
                        format!("`{core}` has no static property named `{prop_name}`"),
                    )
                    .with_primary(class.span, "referenced here"),
                );
                return env.interner.error();
            }
            let resolved = qname.and_then(|qname| {
                resolve_property_owned(&qname, &prop_name, env.signatures, env.graph)
            });
            match resolved {
                Some((owner, ty)) => {
                    check_member_visibility(
                        expr.span,
                        &owner,
                        format_args!("${prop_name}"),
                        crate::signatures::property_visibility(&owner, &prop_name, env.signatures),
                        ctx,
                        env,
                    );
                    // Keyed by the *declaring* class, which is the storage's
                    // identity — see `ExprInfo::StaticProperty`. Recorded for
                    // a write exactly as for a read: `check_assign`'s general
                    // arm routes an assignment target back through this same
                    // path, so both are keyed by this expression's own span.
                    env.exprs.record(
                        expr.span,
                        ExprInfo::StaticProperty {
                            class: owner,
                            name: prop_name.into(),
                            ty,
                        },
                    );
                    ty
                }
                // `nvs_hir::members` has reported the class side's `E0303` or
                // the property's `E0309` (`rule:types/one-mistake-reports-once`).
                None => env.interner.error(),
            }
        }
        ExprKind::ClassConstAccess { class, name } => {
            infer_class_const(expr, &class.expr(), *name, expected, live, scope, ctx, env)
        }
        // `Foo::class` — the class's own fully qualified name, as a `string`
        // constant folded here. PHP resolves it against the file's imports and
        // namespace with no runtime step at all, and so does this: the class
        // side is never *checked* as a value (that would be `E0319`/`E0321` on
        // every `Foo::` in the program), it is resolved the same way a static
        // call's is. A class side that is not statically known is `E0702`.
        // Where `expected` is a `class<T>`, it is a class reference instead.
        ExprKind::ClassNameConst { class } => {
            members::check_class_name_const(expr, &class.expr(), expected, live, scope, ctx, env)
        }
        // `nvs-ir` needs the element's declared type to lower an eventual
        // indexed read/write instruction — see `crate::expr_table`'s own
        // module docs. Recorded only when `base_ty` statically resolved to a
        // known `Ty::Array` element type, never when it erased to `mixed`
        // (an untyped/unresolved array) — the same "nothing compile-time-
        // known to read" split `check_property_access` already draws for a
        // shape/plain-`object` receiver. `check_assign`'s general (non-plain-
        // local) arm routes an assignment target back through this same
        // function, so a write records exactly the entry a read would, keyed
        // by this `Index` expression's own span either way.
        ExprKind::Index { base, index } => {
            // A base that reported its own error already answered `mixed` as
            // *recovery*, and `report_unsubscriptable` below would then blame
            // the subscript for it — `$nope["0"]` is one mistake, not two.
            let before = env.diags.len();
            let base_ty = check_expr(base, None, live, scope, ctx, env);
            let base_reported = env.diags.len() != before;
            let mut written_key = None;
            // The enum `E` of an `array<E, T>` base, or of a `?array<E, T>`
            // one under a `??`: each key must be a case of it, and `[]` has no
            // next key to append under.
            let unwrapped = env.interner.without_null(base_ty);
            let key_expected = env.interner.array_enum_key(unwrapped);
            match index {
                Some(index) => {
                    let index_ty = check_expr(index, None, live, scope, ctx, env);
                    // `$map[$k]` on an object is one mistake, which
                    // `report_unsubscriptable` names below.
                    if !matches!(env.interner.get(unwrapped), Ty::Class(..)) {
                        check_array_key_type(index_ty, key_expected, index.span, env);
                    }
                    if env.write_target_levels.contains_key(&expr.span) && !env.unset_target {
                        written_key = Some((index.span, index_ty));
                    }
                }
                // `$a[]` names the key one past the highest integer key,
                // which is an answer only where a value is being put there.
                // `assign::mark_append_targets` recorded the spans where it
                // is — every level of a plain `=`'s target chain — so any
                // other one reaching here is a read, exactly as PHP's own
                // "Cannot use [] for reading" decides it.
                None if env.write_target_levels.get(&expr.span) != Some(&true) => {
                    env.diags.report(
                        Diagnostic::error(
                            code::E_APPEND_IN_READ_POSITION,
                            "`[]` can only be assigned to",
                        )
                        .with_primary(expr.span, "append syntax names no existing element")
                        .with_help(
                            "`$a[] = …;` adds an element, and that is the one position `[]` \
                             has a meaning in — everywhere else, name the element you mean \
                             (`$a[\"0\"]`, or `Core\\Arr::last($a)`)",
                        ),
                    );
                }
                None => {
                    if let Some(key) = key_expected {
                        literals::report_enum_keyed_append(
                            expr.span,
                            key,
                            literals::KeyedAppend::Subscript,
                            env,
                        );
                    }
                }
            }
            let guarded = env.coalesce_guarded.contains(&expr.span);
            // A guarded level's *base* may itself be a guarded read, and one of
            // those answers `?array<T>` — so under a `??`, and only there, the
            // `null` is dropped before the element type is read off the base.
            // That is not the narrowing `E0482` asks an untested nullable for:
            // a `null` base under a `??` has an answer (`null`, and then the
            // right operand), which is exactly what PHP does with the whole
            // chain. `nvs_array_optional_get` is where the runtime half of it
            // lives.
            let base_ty = if guarded {
                env.interner.without_null(base_ty)
            } else {
                base_ty
            };
            if let Some((key, key_ty)) = written_key {
                quals::check_key_qualifier(key, key_ty, base_ty, quals::ErasingPosition::Key, env);
            }
            // A `mixed` base is `rule:types/conversion`'s one unchecked position, so
            // `rule:types/erased-member-access`'s deferral applies to a subscript exactly as it
            // does to a member access: the base defers not only which array
            // is behind the handle but whether there is one at all, and the
            // *tag* answers both below (`nvs_ir::Helper::ValueIndexGet`).
            // The element is then `mixed` too — an array behind a `mixed`
            // carries no declared element type either.
            //
            // A **write** target is deliberately not part of this: an element
            // write through an erased base has `rule:types/arrays`'s copy-on-write
            // separation to write back through a holder that is only a tag,
            // and until that exists `E0482` refuses it where it is written
            // rather than leaving `nvs-ir` to panic.
            //
            // An error-type base already reported, so a read or a write
            // through it reports nothing and its element is the error type
            // too (`rule:types/one-mistake-reports-once`).
            let deferred_to_the_tag =
                matches!(env.interner.get(base_ty), Ty::Mixed | Ty::SecretMixed)
                    && !env.write_target_levels.contains_key(&expr.span);
            let mixed = env.interner.mixed();
            let secret_mixed = env.interner.secret_mixed();
            let error = env.interner.error();
            // A read out of `secret mixed` is `secret mixed` too
            // (`rule:security/secret-propagation`).
            let elem_ty = match env.interner.get(base_ty) {
                Ty::Array(elem, _) => Some(*elem),
                Ty::Error => Some(error),
                Ty::Mixed if deferred_to_the_tag => Some(mixed),
                Ty::SecretMixed if deferred_to_the_tag => Some(secret_mixed),
                _ => None,
            };
            match elem_ty {
                Some(elem_ty) => {
                    // A guarded read answers `?elem_ty`, and that is the whole
                    // mechanism: `binary_result`'s `Coalesce` arm strips the
                    // `null` back off for the non-null branch, and the `null`
                    // it leaves in the operand's type is what keeps `nvs-ir`'s
                    // `lower_coalesce` from short-circuiting a `??` whose left
                    // operand looked statically non-nullable.
                    env.exprs
                        .record(expr.span, ExprInfo::Index { elem_ty, guarded });
                    if guarded {
                        let null = env.interner.null();
                        env.interner.make_union([elem_ty, null])
                    } else {
                        elem_ty
                    }
                }
                None => {
                    if !base_reported && !refused_as_a_write_target(expr, base, env) {
                        report_unsubscriptable(base, base_ty, env);
                    }
                    env.interner.mixed()
                }
            }
        }
        ExprKind::New {
            target,
            type_args,
            args,
        } => infer_new(expr, target, type_args, args, live, scope, ctx, env),
        // `rule:classes/clone-is-shallow`'s operand rule and
        // `rule:iteration/generator-stays-in-one-isolate`'s generator refusal, then the operand's
        // own type unchanged: a clone is a new instance of the same class. See
        // [`members::reject_non_object_clone`] for why the first refusal is asked
        // of what provably cannot be an object rather than of what is, and
        // [`members::reject_generator_clone`] for what proves a generator.
        ExprKind::Clone(inner) => {
            let ty = check_expr(inner, None, live, scope, ctx, env);
            reject_non_object_clone(ty, inner.span, env);
            members::reject_generator_clone(inner, env);
            ty
        }
        ExprKind::Fn(fn_expr) => check_anon_fn(expr, fn_expr, expected, live, scope, ctx, env),
        ExprKind::Match { subject, arms } => {
            let subject_ty = check_expr(subject, None, live, scope, ctx, env);
            operators::reject_second_default(
                arms.iter()
                    .filter(|a| a.conditions.is_none())
                    .map(|a| a.span),
                env,
            );
            // `rule:types/unions-and-mixed`'s fourth narrowing spelling: under `match (true)` a
            // label is a condition rather than a value, so the arm body is
            // checked under exactly what `crate::locals::narrow` installs for
            // it — see [`crate::locals::is_true_literal`] for why only the
            // written literal counts and why a `default` or comma-separated
            // arm gets nothing.
            let labels_are_conditions = crate::locals::is_true_literal(subject);
            let mut arm_types = Vec::with_capacity(arms.len());
            let mut conditions = Vec::new();
            for arm in arms {
                let mut narrowed = crate::locals::Narrowing::default();
                if let Some(conds) = &arm.conditions {
                    for c in conds {
                        // `rule:expressions/switch-match-equality`: an arm is compared against the subject
                        // by the one equality rule, so a disjoint arm is
                        // `rule:expressions/disjoint-comparison-refused`'s refusal
                        // written without the operator. `match (true)`
                        // is unaffected — every arm there is a `bool` too.
                        let cond_ty = check_expr(c, None, live, scope, ctx, env);
                        reject_disjoint_equality(subject_ty, cond_ty, c.span, env);
                        record_value_equality(subject_ty, cond_ty, c.span, env);
                        record_secret_equality(subject_ty, cond_ty, c.span, env);
                        conditions.push((c.span, cond_ty));
                    }
                    if labels_are_conditions && let [only] = &conds[..] {
                        narrowed = crate::locals::narrow(only, true, scope, env);
                    }
                }
                let arm_ty = check_expr(&arm.body, None, live, scope, ctx, env);
                // `rule:expressions/a-match-has-at-least-one-arm`: an arm is
                // the `match`'s value, and a `void` call has none.
                if matches!(env.interner.get(arm_ty), Ty::Void) {
                    env.diags.report(
                        Diagnostic::error(
                            code::E_VOID_MATCH_ARM,
                            "this `match` arm calls a function that returns `void`",
                        )
                        .with_primary(arm.body.span, "this call has no value")
                        .with_help(
                            "every arm of a `match` gives a value. Use an `if` or a `switch` to \
                             run a statement for each case",
                        ),
                    );
                }
                arm_types.push(arm_ty);
                narrowed.restore(scope);
            }
            if !arm_types.is_empty() {
                cover::check_match_covers(expr.span, subject_ty, arms, &conditions, env);
            }
            if arm_types.is_empty() {
                // A `match` is an expression, so an arm-less one has no value
                // for the position it sits in — every path through it throws.
                // PHP agrees on the behaviour (`UnhandledMatchError`, on every
                // evaluation) and only disagrees on when it is said; refusing
                // it here loses no program that ran, and it is what keeps
                // `nvs_ir::lower::Lowering::lower_match` from having to invent
                // a value for a phi with no incoming edge.
                env.diags.report(
                    Diagnostic::error(
                        code::E_MATCH_NO_ARMS,
                        "a `match` with no arms has no value".to_owned(),
                    )
                    .with_primary(expr.span, "every path through this `match` throws")
                    .with_help(
                        "write the arms of the `match`. To always stop with an error, write \
                         `throw` instead",
                    ),
                );
                env.interner.mixed()
            } else {
                env.interner.make_union(arm_types)
            }
        }
        // `rule:iteration/generators` first: a `yield` written where there is no generator
        // body to suspend is `E0445` wherever it stands, and that rule is
        // reported by [`infer_yield`] — an anonymous function inside a generator is the
        // case that makes the order matter, since its body is an expression
        // *and* is not the generator's own. The position question below is
        // only asked once there is a generator to ask it about.
        ExprKind::Yield { key, value } if ctx.generator_elem.is_none() => infer_yield(
            expr,
            key.as_deref(),
            value.as_deref(),
            live,
            scope,
            ctx,
            env,
        ),
        // `rule:iteration/generators`'s suspension point, reached *inside* another
        // expression. `check_expr_stmt` is what a `yield;` of its own goes
        // through, so arriving here is the proof this one was written where a
        // value is consumed — and `rule:iteration/one-way-only` gives a
        // generator no `send()`, so there
        // is nothing for `yield` to produce. Same code as the two spellings
        // beside it: this is one more shape of `yield` the language does not
        // have.
        ExprKind::Yield { .. } => {
            env.diags.report(
                Diagnostic::error(
                    code::E_YIELD_FORM_UNSUPPORTED,
                    "a `yield` is a statement, not a value",
                )
                .with_primary(expr.span, "nothing is produced here")
                .with_help(
                    "a generator cannot receive values, so `yield` returns nothing. Write \
                     `yield $v;` as a statement of its own",
                ),
            );
            env.interner.mixed()
        }
        ExprKind::YieldFrom(inner) => infer_yield_from(expr, inner, live, scope, ctx, env),
        ExprKind::Print(inner) => {
            let ty = check_expr(inner, None, live, scope, ctx, env);
            // The same sink `echo` reaches, and refused on the same terms —
            // see [`quals::reject_secret_output`]. `print` differs from `echo`
            // only in being an expression with a value, which is nothing the
            // qualifier cares about.
            if !reject_secret_output(ty, inner.span, "`print`", env) {
                require_stringable(ty, inner.span, env);
            }
            env.interner.int()
        }
        // `never` whatever the operand is — the expression does not complete,
        // which is what `rule:expressions/catch-arm-is-an-expression`'s arm relies on. The operand is still
        // held to the `Core\Error` tree: `nvs_ir::lower::exception` builds a
        // landing pad against it and lowers no other shape.
        ExprKind::Throw(inner) => {
            let ty = check_expr(inner, None, live, scope, ctx, env);
            reject_unthrowable(ty, inner.span, env);
            env.interner.never()
        }
        // `rule:classes/unset-is-refused-on-a-property`: `isset($x)` is `$x != null`, and a list of operands
        // is the conjunction — so every one of them is checked, and every
        // subscript and shape-property level under one is a guarded read.
        // `presence` owns both rules.
        ExprKind::Isset(operands) => {
            for operand in operands {
                presence::check_isset_operand(operand, live, scope, ctx, env);
            }
            env.interner.bool_ty()
        }
        // `isinit($obj->prop)` tests a `lateinit` slot without reading it.
        // `presence` owns its two refusals.
        ExprKind::IsInit(operand) => {
            presence::check_isinit_operand(operand, live, scope, ctx, env);
            env.interner.bool_ty()
        }
        // `empty($x)` is `!$x` — `rule:expressions/truthy-table`'s table negated — over any
        // expression at all, so it shares `isset`'s guarded-read rule and
        // none of its shape check. `presence` owns both.
        ExprKind::Empty(operand) => {
            let operand_ty = presence::check_empty_operand(operand, live, scope, ctx, env);
            // `empty($x)` is `!$x`, so it takes `!`'s refusal too.
            reject_void_condition(operand_ty, operand.span, env);
            env.interner.bool_ty()
        }
        ExprKind::Exit(opt) => {
            if let Some(e) = opt {
                // PHP's `exit` takes either spelling: an `int` is the process
                // status, a `string` is a message written before the program
                // stops. `rule:types/conversion` has no implicit conversion to offer for
                // anything else, so anything else is a mismatch here rather
                // than a silent `as`.
                let actual = check_expr(e, None, live, scope, ctx, env);
                let int_ty = env.interner.int();
                let string_ty = env.interner.string();
                let never_ty = env.interner.never();
                if actual != never_ty
                    && !is_assignable(actual, int_ty, env.interner, env.graph, env.signatures)
                    && !is_assignable(actual, string_ty, env.interner, env.graph, env.signatures)
                {
                    let actual_desc = env.interner.describe(actual);
                    if let Some(diag) = assign::type_mismatch(
                        &[actual],
                        format!("expected `int` or `string`, found `{actual_desc}`"),
                        env,
                    ) {
                        env.diags.report(diag.with_primary(
                            e.span,
                            "`exit` takes an `int` process status or a `string` message".to_owned(),
                        ));
                    }
                }
            }
            env.interner.never()
        }
        // `rule:security/isolate-shares-nothing`'s two constructs, both of which carry a rule of their own:
        // what each is typed as, and why the handle and the result are
        // answered by opposite mechanisms. [`isolate`] owns it.
        ExprKind::SpawnScript { path, options } => {
            isolate::check_spawn_script(expr.span, path, options, live, scope, ctx, env)
        }
        ExprKind::Await(inner) => isolate::check_await(inner, live, scope, ctx, env),
        // `rule:statements/a-require-expression-is-mixed`'s **value** form. The statement form never reaches here
        // — `crate::locals::check_stmt` checks only the path for one, matching
        // `nvs_ir::lower::Lowering::lower_expr_stmt` — so arriving at all is
        // the proof this `require` was used for its value.
        //
        // The rule types that boundary `mixed` and gives exactly one reason: what a
        // `return`-ing target hands back cannot be known statically, and
        // `mixed` is `rule:types/conversion`'s one unchecked position. There is nothing
        // to check here beyond the path, and nothing narrower to answer — a
        // typed binding takes the same `as` any other `mixed` boundary needs.
        ExprKind::Require { path } => {
            check_expr(path, None, live, scope, ctx, env);
            env.interner.mixed()
        }
        // `rule:expressions/catch-result-type` and `rule:expressions/bare-throwable-arm-warns`. The result is the union of the guarded expression's
        // type and every arm's, through the same `make_union` the
        // `ExprKind::Match` arm above reaches for — it is the same rule, so
        // neither side is checked against the other and both are checked
        // against nothing but the position the whole expression sits in.
        ExprKind::Catch { guarded, arms } => {
            // An arm is checked from the **pre-guard** definite-assignment
            // state, as a block clause is, because an arm runs precisely when
            // the guard did not complete — so a local the guard assigned cannot
            // be assumed assigned inside one. What is live afterwards is the
            // join across the ways the expression can produce a value, the same
            // shape `crate::locals`' `StmtKind::Try` arm builds.
            let mark = live.mark();
            let never = env.interner.never();
            let guard_ty = check_expr(guarded, None, live, scope, ctx, env);
            let mut types = vec![refuse_void_catch_part(
                guard_ty,
                guarded,
                "before `catch`",
                env,
            )];
            let mut joins: Vec<Vec<std::sync::Arc<str>>> = vec![live.rewind(mark)];
            for arm in arms {
                let ty = lower_type(&arm.ty, ctx, env);
                reject_finish_marker_arm(ty, arm.ty.span, env);
                reject_uncatchable_arm(ty, arm.ty.span, env);
                let mut binding = None;
                let mut fresh = None;
                match arm.var {
                    Some(var) => {
                        let name = strip_sigil(span_text(env.src, var)).to_owned();
                        binding = Some(crate::locals::bind_catch_arm(scope, &name, ty, var, env));
                        // A name the guard could not have assigned is the
                        // arm's alone, so it leaves with the arm; one that was
                        // already live reused an existing binding and stays.
                        if !live.contains(&name) {
                            fresh = Some(name.clone());
                        }
                        live.insert(&name);
                    }
                    None => warn_discarding_throwable_arm(arm, ty, env),
                }
                let arm_ty = check_expr(&arm.body, None, live, scope, ctx, env);
                if let Some(binding) = binding {
                    binding.release(scope);
                }
                let mut arm_added = live.rewind(mark);
                if let Some(name) = fresh {
                    arm_added.retain(|n| **n != *name);
                }
                // `rule:expressions/catch-arm-is-an-expression`: a `throw` arm is
                // typed `never`, so it produces no value
                // — it contributes nothing to the union and is not a way the
                // expression finishes, exactly as a terminating clause is left
                // out of the block form's own join.
                if arm_ty != never {
                    types.push(refuse_void_catch_part(
                        arm_ty,
                        &arm.body,
                        "in this arm",
                        env,
                    ));
                    joins.push(arm_added);
                }
            }
            live.extend(crate::live::assigned_on_every_way(joins).unwrap_or_default());
            env.interner.make_union(types)
        }
        ExprKind::Paren(inner) => check_expr(inner, expected, live, scope, ctx, env),
        ExprKind::Error(_) => {
            env.refused_exprs += 1;
            env.interner.mixed()
        }
        _ => env.interner.mixed(),
    }
}

/// Gives `E0706` its help and its fix when the `bool` operand of `&`, `|` or
/// `^` is a comparison written without parentheses: `$flags & 4 == 4` is
/// `$flags & (4 == 4)`, because a comparison binds tighter than a bitwise
/// operator, and the fix writes `($flags & 4) == 4`.
///
/// `before` is how many diagnostics were held before [`binary_result`] ran, so
/// only an `E0706` it has just reported for this node is amended. The amended
/// copy replaces it, which keeps one diagnostic for one mistake, and its help
/// replaces the general one about converting the operand. The fix is the
/// only reading of the line that compiles, so it is not an alternative. A
/// node whose two operands are both comparisons has no single reading, and
/// keeps the plain error.
fn regroup_bitwise_over_comparison(
    op: BinaryOp,
    lhs: &Expr,
    rhs: &Expr,
    span: Span,
    before: usize,
    env: &mut Env<'_>,
) {
    if !matches!(op, BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor) {
        return;
    }
    let comparison = |e: &Expr| match &e.kind {
        ExprKind::Binary {
            op:
                BinaryOp::Eq
                | BinaryOp::NotEq
                | BinaryOp::Lt
                | BinaryOp::LtEq
                | BinaryOp::Gt
                | BinaryOp::GtEq,
            operands,
        } => Some((operands.lhs.span, operands.rhs.span)),
        _ => None,
    };
    // Where the opening and the closing parenthesis go.
    let (open, close) = match (comparison(lhs), comparison(rhs)) {
        (None, Some((compared, _))) => (span.start, compared.end),
        (Some((_, compared)), None) => (compared.start, span.end),
        _ => return,
    };
    if env.diags.len() != before + 1
        || env.diags.iter().last().and_then(|d| d.code) != Some(code::E_BITWISE_NOT_INTEGER)
    {
        return;
    }
    let text = |start, end| span_text(env.src, Span::new(span.file, start, end));
    let regrouped = format!(
        "{}({}){}",
        text(span.start, open),
        text(open, close),
        text(close, span.end)
    );
    if text(span.start, span.end).is_empty() {
        return;
    }
    let Some(mut reported) = env.diags.iter().last().cloned() else {
        return;
    };
    // The general help names a conversion, which is not this line's mistake.
    reported.notes.clear();
    env.diags.truncate(before);
    env.diags.report(
        reported
            .with_help(
                "a comparison is applied before `&`, `|` and `^`, so this operand is a `bool`. \
                 Add parentheses around the bitwise part",
            )
            .with_unsafe_fix(span, regrouped.clone(), format!("write `{regrouped}`")),
    );
}

/// `rule:expressions/bare-throwable-arm-warns`'s warning: an arm naming `Throwable` itself, binding nothing,
/// over a body that is not a `throw`.
///
/// All three conditions carry weight. Bound, the value is carried and the site
/// can do something with it; over a `throw`, the failure leaves; and naming a
/// class below the root is a site saying which failure it anticipated. Only
/// the three together spell *discard every failure, including the ones this
/// site never anticipated* — the suppression operator Novis does not have,
/// regrown as a one-liner. `nvs_diagnostics::code::W_CATCH_ARM_DISCARDS_EVERY_FAILURE`
/// says why it is a warning and not a refusal.
fn warn_discarding_throwable_arm(arm: &CatchArm, ty: TypeId, env: &mut Env<'_>) {
    if matches!(arm.body.kind, ExprKind::Throw(_)) {
        return;
    }
    // The root by name, not by reachability: every class in the tree "is a"
    // `Throwable`, and an arm naming `IOError` is the honest spelling this
    // warning asks for rather than another instance of the shape it refuses.
    if class_qname_of(ty, env.interner) != Some(QName::parse(nvs_hir::errors::ROOT)) {
        return;
    }
    env.diags.report(
        Diagnostic::warning(
            code::W_CATCH_ARM_DISCARDS_EVERY_FAILURE,
            "this `catch` arm discards every failure",
        )
        .with_primary(
            arm.span,
            "`Throwable` matches every class, and nothing here carries the value",
        )
        .with_help(
            "name the class this site expects, or bind the value and carry it — \
             `catch (Throwable $e) => report($e)`",
        ),
    );
}

/// `rule:expressions/catch-result-type`: the guarded expression and every arm
/// body that completes are the `catch` expression's value, and a `void` call
/// has none, so either is `E1020` where it is written. That holds in statement
/// position too, as `E0868` holds for a `match` arm.
///
/// A refused part comes back as the error type, so the union is the error
/// type and the position the expression sits in reports nothing more
/// (`rule:types/one-mistake-reports-once`). Lowering never sees the `void`
/// operand, which no phi can carry. `place` finishes the label: "before
/// `catch`" or "in this arm".
fn refuse_void_catch_part(ty: TypeId, part: &Expr, place: &str, env: &mut Env<'_>) -> TypeId {
    if !matches!(env.interner.get(ty), Ty::Void) {
        return ty;
    }
    env.diags.report(
        Diagnostic::error(
            code::E_VOID_IN_CATCH_EXPRESSION,
            "this `catch` expression uses a call that returns `void`",
        )
        .with_primary(part.span, format!("this call {place} has no value"))
        .with_help(
            "a `catch` expression gives a value. To catch an error from a call that returns \
             `void`, write a `try` block: `try { ... } catch (Error $e) { ... }`",
        ),
    );
    env.interner.error()
}

/// `self`/`static`/`$this`'s type, resolved against the enclosing
/// declaration. `rule:enums/no-class-machinery`: an enum has no methods to reach this from in a
/// well-formed program, but the parser still recovers a member it rejected
/// with `E_ENUM_MEMBER_UNSUPPORTED` (see `nvs-syntax::parser::parse_enum_body`)
/// and hands it to this checker anyway — so this must resolve the same way
/// [`crate::lower::lower_type`]'s `self`/`static` atom already does, an
/// enum-declared `qname` interning to `Ty::Enum` rather than `Ty::Class`.
/// Whether this subscript is a level of an assignment target whose chain
/// root `assign::check_write_target` is about to refuse by name — a nullsafe
/// receiver (`E0479`), a hooked property (`E0478`) or an erased one
/// (`E0480`).
///
/// All three make the property read as `mixed` or as `?array<T>`, so
/// [`report_unsubscriptable`] would otherwise fire first and blame the
/// subscript for a receiver problem the next call states properly. It is
/// gated on the target chain because the *read* `echo $erased->rows["0"];`
/// has no second diagnostic coming and `E0482` is the only thing standing
/// between it and a panic in `nvs-ir`. All four write spellings mark that
/// chain — `unset($erased->rows["0"])` is a write for this purpose as much
/// as for [`assign::check_write_target`]'s, and used to take both
/// diagnostics because it was the one that did not.
///
/// Walks to the root for the same reason `check_write_target` does:
/// `$erased->rows["0"]["1"] = v` is one holder and two levels.
fn refused_as_a_write_target(expr: &Expr, base: &Expr, env: &Env<'_>) -> bool {
    if !env.write_target_levels.contains_key(&expr.span) {
        return false;
    }
    let mut root = base.unparenthesized();
    while let ExprKind::Index { base, .. } = &root.kind {
        root = base.unparenthesized();
    }
    if matches!(root.kind, ExprKind::PropertyAccess { nullsafe: true, .. }) {
        return true;
    }
    // A root that is no place at all takes `E0700` at the write, and that is
    // one mistake however the level below it reads — `$h->maybeRows()["a"] = v`
    // is not additionally a nullable subscript.
    if !is_a_place(&root.kind) {
        return true;
    }
    matches!(
        env.exprs.lookup(root.span),
        Some(ExprInfo::HookedProperty { .. } | ExprInfo::ShapeProperty { .. })
    )
}

/// `$x[…]` where `$x` is not an `array<T>`, refused where it is written.
///
/// `rule:types/arrays` keys an element read on the array's *declared* element type,
/// which is the entry [`ExprInfo::Index`] carries and the only thing
/// `nvs_ir::lower::Lowering::lower_index` has to lower against. A base with
/// no element type therefore has nothing to read, and every one of these
/// used to reach `nvs-ir` and panic there instead — a subscripted `mixed`,
/// a subscripted scalar, and an *untested* `?array<T>`.
///
/// The help splits three ways because the three have different answers, and
/// naming the wrong one costs a session: `mixed` needs the binding declared
/// as what it holds, a `string` needs `rule:types/string-is-utf8`'s grapheme indexing said
/// out loud as `Core\Str::slice`, and a nullable array needs the `!= null`
/// test `rule:expressions/nullable-conversion` already gives it — [`narrow`](crate::locals) drops the
/// `null` and the subscript is then an ordinary one.
fn report_unsubscriptable(base: &Expr, base_ty: TypeId, env: &mut Env<'_>) {
    let residue = env.interner.without_null(base_ty);
    let nullable_array = residue != base_ty && matches!(env.interner.get(residue), Ty::Array(..));
    let help = if nullable_array {
        "a nullable array has no elements until it is known not to be `null` — put the \
         subscript inside an `if ($x != null) { … }`, which narrows the binding to its \
         `array<T>` for the whole branch. Only a *binding* narrows, so a nullable array \
         that came straight out of a call has to be bound to one first"
    } else if matches!(
        env.interner.get(base_ty),
        Ty::String
            | Ty::Bytes
            | Ty::TaintedString
            | Ty::TaintedBytes
            | Ty::SecretString
            | Ty::SecretBytes
            | Ty::SecretTaintedString
            | Ty::SecretTaintedBytes
    ) {
        "a `string` has no `[]`. Use `Core\\Str::slice($s, $i, 1)` for one character, or \
         `Core\\Bytes::slice` for a byte offset"
    } else {
        "only an `array<T>` has elements. If the value is an array, declare the variable \
         with its `array<T>` type"
    };
    let desc = env.interner.describe(base_ty);
    env.diags.report(
        Diagnostic::error(
            code::E_SUBSCRIPT_ON_NON_ARRAY,
            format!("`{desc}` cannot be subscripted"),
        )
        .with_primary(base.span, format!("this is `{desc}`"))
        .with_help(help),
    );
}

/// `self::`, `static::` or `parent::` written where no class encloses it —
/// the expressions chapter's *Refused in expression position* entry for the
/// three class keywords.
///
/// Asked at each of the three `::` sites that resolve a class side rather than
/// once inside [`check_expr`], because `nvs_hir::members` splits the same way:
/// a bare `self` in *value* position is already its `E0321`, and a class side
/// reaches this instead. One site is deliberately not here — `Foo::class`
/// never resolves its class side as a value and answers with
/// [`code::E_CLASS_NAME_CONST_NOT_STATIC`]. A *type* position, `self $x`,
/// carries this same message from `crate::lower::resolve_special`.
///
/// Reported rather than erased to `mixed`, for the reason
/// [`super::calls::check_new_target`]'s undeclared-class arm gives: a class
/// side that resolves to nothing records nothing in the typed-expression
/// table, and `nvs-ir` then panics naming the table it found no entry in,
/// which is an internal message for an ordinary mistake.
pub(crate) fn reject_class_side_outside_class(class: &Expr, ctx: &Ctx<'_>, env: &mut Env<'_>) {
    let keyword = match &class.kind {
        ExprKind::SelfExpr => "self",
        ExprKind::StaticExpr => "static",
        ExprKind::ParentExpr => "parent",
        _ => return,
    };
    report_class_keyword_outside_class(keyword, class.span, ctx, env);
}

/// [`reject_class_side_outside_class`]'s report, reached by `new self()` too —
/// a `NewTarget` names its keyword in the target rather than in an expression,
/// so it has no `Expr` to read one off.
pub(crate) fn report_class_keyword_outside_class(
    keyword: &str,
    span: Span,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    // `static` inside an anonymous function's body: the enclosing class exists,
    // and still nothing in the function's own frame names the class the call was made on
    // — `nvs_ir::lower`'s `Lowering::lsb` panics on the spelling — so it is
    // refused here, at every site that asks this question. `self` and `parent`
    // name a class without that frame: a constant or `::class` read is folded,
    // and a `self::m()`/`parent::m()` call sets the called class to the class
    // the anonymous function is written in (`calls::called_class_set_at`).
    if keyword == "static" && ctx.in_anon_fn {
        env.diags.report(
            Diagnostic::error(
                code::E_STATIC_IN_ANON_FN,
                "`static::` names no class inside an anonymous function",
            )
            .with_primary(span, "inside an anonymous function")
            .with_help(
                "an anonymous function does not know which class the method was called on. \
                 Read the value into a variable before the anonymous function, and use that \
                 variable inside it",
            ),
        );
        return;
    }
    if ctx.current_class.is_some() {
        return;
    }
    env.diags.report(
        Diagnostic::error(
            code::E_UNDEFINED_CLASS,
            format!("`{keyword}` used outside any class"),
        )
        .with_primary(span, "no enclosing class")
        .with_help(
            "`self`, `static` and `parent` each name a class through the declaration they are \
             written in — name the class itself, or move this inside one",
        ),
    );
}

pub(crate) fn class_of_ctx(ctx: &Ctx<'_>, env: &mut Env<'_>) -> TypeId {
    match ctx.current_class {
        Some(qname) => match env.symbols.get(qname) {
            Some(sym) if sym.kind == SymbolKind::Enum => {
                let backing = env.enums.backing_of(qname);
                env.interner.enum_(qname.clone(), backing)
            }
            // A `Core` enum has no symbol, and an `extend` block's body can
            // name one.
            None if qname.is_core() && env.enums.get(qname).is_some() => {
                let backing = env.enums.backing_of(qname);
                env.interner.enum_(qname.clone(), backing)
            }
            // In a block on a generic `Core` class, `$this` has the block's
            // own type variables as its arguments.
            _ if env.extend_block.is_some() && !env.extend_type_params.is_empty() => {
                let args = env
                    .extend_type_params
                    .clone()
                    .into_iter()
                    .map(|param| env.interner.type_var(param))
                    .collect();
                env.interner.generic_class(qname.clone(), args)
            }
            _ => env.interner.class(qname.clone()),
        },
        None => env.interner.mixed(),
    }
}
