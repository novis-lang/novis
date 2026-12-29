//! Expression lowering — [`Lowering::lower_expr`]'s dispatch itself, and the
//! shapes with nowhere more specific to be: member access, the nullsafe chain,
//! `match`, the literals and the array forms.
//!
//! Two neighbouring areas are modules of their own, reached the way `lower_expr`
//! reaches any other: `rule:types/conversion`'s conversions and `rule:expressions/truthy-positions`'s truthiness are
//! [`super::convert`], and `rule:types/arithmetic`'s operator table is [`super::operator`].
//!
//! Part of [`super`]'s one `impl Lowering`, split across this directory so a
//! session editing one area does not carry the rest in context. The methods
//! are `pub(crate)` so they reach across these modules and no further.

use super::convert::{SingleValueAtom, single_value_constant};
use super::*;

/// What [`Lowering::lower_class_property_read`] reads: the facts of an
/// `ExprInfo::Property` or `ExprInfo::HookedProperty` record.
struct ClassPropertyRead<'t> {
    /// The class label the slot is read under, which is the record's class.
    class: std::sync::Arc<str>,
    /// The property's name, the checker's record's shared one.
    name: &'t std::sync::Arc<str>,
    ty: nvs_types::TypeId,
    /// A `get` hook's label, where the property has one.
    get: Option<std::sync::Arc<str>>,
    observer: Option<Box<nvs_types::expr_table::ObserverCalls>>,
    narrowed: Option<nvs_types::TypeId>,
}

/// What `nvs_types::expr_table::ExprInfo::ShapeProperty` resolved for one
/// `$shape->field` access, read or write, carried as one argument because its
/// parts are only ever used together — see
/// [`Lowering::lower_shape_property_access`] and
/// [`Lowering::lower_shape_property_assign`].
pub(crate) struct ShapeField {
    /// The field's own name, `$`-sigil not included: what `rule:types/erased-member-access`'s
    /// fetch is keyed on.
    pub(crate) name: String,
    /// Its position in the *receiver's* sorted shape — the runtime's hint,
    /// and not the answer through a widened view.
    pub(crate) slot: u32,
    /// Its declared type, still in `nvs_types`' interner.
    pub(crate) ty: TypeId,
    /// Whether the receiver's static type does not list the field, which
    /// `nvs_types::expr_table::ExprInfo::ShapeProperty::erased` owns.
    pub(crate) erased: bool,
    /// The access's own span, under which the checker records the
    /// restricted-act list a `[[restrict]]` table gives it.
    pub(crate) span: Span,
}

impl<'a> Lowering<'a> {
    /// The one entry point for lowering an expression, in every position.
    ///
    /// `cur` is redirected to whichever block the expression's own evaluation
    /// ends in -- unchanged unless the expression branched. That is why it is
    /// a `&mut`: `&&`, `||`, `!`, a ternary and `??` each lower to a
    /// branch/merge, and a caller that could not learn the merge block would
    /// go on emitting into a block control has already left. One entry point
    /// rather than a "top-level only" one beside it is what makes every
    /// position compose: `echo "x=" . ($a ?? "d")` lowers by exactly the route
    /// `string $s = $a ?? "d";` does.
    ///
    /// `expected` is the representation the position wants where it has one.
    /// It steers a literal (`rule:types/arithmetic`'s `int`/`uint` choice) and nothing
    /// else -- reconciling a mismatch is [`Self::coerce`]'s job, at the
    /// boundary that owns the declared type.
    pub(crate) fn lower_expr(
        &mut self,
        expr: &Expr,
        expected: Option<Ty>,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        // An assignment target's address, already lowered once by
        // `Self::lower_read_modify_write` — answered before the kind is looked
        // at, so `Box::make()->count += 1` runs `make()` once however many
        // times the `$t = $t ⊕ e` rewrite writes the receiver down. See
        // `Self::staged_targets`.
        if let Some((v, ty)) = self.staged(expr.span) {
            return (v, ty);
        }
        // `rule:errors/a-use-of-deprecated-code-may-log-or-throw`'s check at a
        // use, before the expression runs. Empty for nearly every expression.
        let exprs = self.exprs;
        let checks = exprs.deprecation_checks(expr.span);
        if !checks.is_empty() {
            self.emit_deprecation_checks(*cur, checks, env);
        }
        // `rule:security/optional-capability-degrades`'s guard: a call whose
        // optional capability its namespace was not granted throws here,
        // before its arguments run. None for nearly every expression.
        if let Some(guard) = exprs.capability_guard(expr.span) {
            self.lower_capability_guard(&guard.message, env, cur);
        }
        // A value the checker accepted at a union naming `float` only through
        // the `int` → `float` row. Such a union is tagged, so the position's
        // own `Self::coerce` would tag the integer as an integer; the
        // conversion happens here instead, for every position at once.
        // The checked build's test runs on the value as it was read, before
        // the widening below, since the read's own type is what it is tested
        // against.
        let read = self.lower_expr_kind(expr, expected, env, cur);
        self.check_read(expr, read, env, cur);
        if self.exprs.widens_to_float(expr.span) {
            return self.widen_marked_to_float(read.0, read.1, env, *cur);
        }
        read
    }

    /// The `int` or `uint` value `v` converted to a `float`, for a value
    /// [`Self::lower_expr`] found marked by
    /// `nvs_types::expr_table::ExprTypeTable::widens_to_float`. A static
    /// integer takes [`Self::coerce`]'s own row, which throws above 2^53. A
    /// [`Ty::Tagged`] value, from a union such as `?int`, takes
    /// [`Helper::TaggedWidenToFloat`], which converts an integer tag the same
    /// way and returns every other value unchanged, with the same reference.
    /// Anything else is returned as it is.
    fn widen_marked_to_float(
        &mut self,
        v: ValueId,
        ty: Ty,
        env: &mut Env,
        cur: BlockId,
    ) -> (ValueId, Ty) {
        match ty {
            Ty::Int | Ty::Uint => (self.coerce(cur, v, ty, Ty::Float, env), Ty::Float),
            Ty::Tagged => self.emit_fallible(
                cur,
                Ty::Tagged,
                InstKind::HelperCall {
                    helper: Helper::TaggedWidenToFloat,
                    args: crate::ir::Args::from([v]),
                },
                env,
            ),
            _ => (v, ty),
        }
    }

    /// [`Self::widen_marked_to_float`] for a binding that stores a value with
    /// no expression of its own: a `foreach` value binding and a
    /// destructuring leaf, marked at the binding's span. An unmarked binding
    /// returns `v` and `ty` unchanged.
    pub(crate) fn widen_marked_binding(
        &mut self,
        span: Span,
        v: ValueId,
        ty: Ty,
        env: &mut Env,
        cur: BlockId,
    ) -> (ValueId, Ty) {
        if self.exprs.widens_to_float(span) {
            self.widen_marked_to_float(v, ty, env, cur)
        } else {
            (v, ty)
        }
    }

    /// [`Self::lower_expr`]'s dispatch on the expression's kind.
    fn lower_expr_kind(
        &mut self,
        expr: &Expr,
        expected: Option<Ty>,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        match &expr.kind {
            // `(expr)` is fully transparent — `nvs_types::expr::check_expr`'s
            // own `ExprKind::Paren` arm just recurses with the same
            // `expected`, and this does the same for lowering. Needed for
            // `!($a && $b)`-shaped input at all: `!` binds tighter than
            // `&&`/`||` in the grammar, so writing "not (a and b)" requires
            // the explicit parens, which the parser keeps as their own node
            // rather than discarding.
            ExprKind::Paren(inner) => self.lower_expr(inner, expected, env, cur),
            // The shapes that branch. They sit here, in the one
            // expression-lowering entry point, rather than in a second
            // "top-level only" one — a split that leaves `echo "x=" . ($a ??
            // "d")` with no route while `string $s = $a ?? "d";` has one.
            // `cur` is redirected to whichever block the expression's own
            // control flow ends in, so every caller composes with them for
            // free.
            // A mutant may swap the two (`rule:testing/mutation-testing`).
            ExprKind::Binary {
                op: op @ (BinaryOp::And | BinaryOp::Or),
                operands,
            } => {
                let (lhs, rhs) = (&operands.lhs, &operands.rhs);
                match self.mutated_connector(expr, *op, env) {
                    (BinaryOp::And, switch) => {
                        (self.lower_and(lhs, rhs, switch, env, cur), Ty::Bool)
                    }
                    (_, switch) => (self.lower_or(lhs, rhs, switch, env, cur), Ty::Bool),
                }
            }
            ExprKind::Binary {
                op: BinaryOp::Coalesce,
                operands,
            } => self.lower_coalesce(expr, &operands.lhs, &operands.rhs, env, cur),
            ExprKind::Ternary(parts) => {
                let (cond, then, else_) = (&parts.cond, &parts.then, &parts.else_);
                self.lower_ternary(cond, then.as_ref(), else_, expected, env, cur)
            }
            ExprKind::Match { subject, arms } => {
                // `rule:expressions/a-match-over-an-enum-covers-every-case`: the
                // checker proved that one of the labels matches.
                let keyword = nvs_types::expr::cover::match_keyword_span(expr.span);
                let covers = matches!(
                    self.exprs.lookup(keyword),
                    Some(ExprInfo::MatchCoversEveryCase)
                );
                self.lower_match(subject, arms, covers, expected, env, cur)
            }
            // `rule:expressions/catch-lowers-to-block-form`: the expression `catch` lowers to the block form —
            // one protected region over the guarded expression, a landing pad
            // dispatching the arms, and a phi joining the values every side
            // produces. `Self::lower_catch` owns it.
            ExprKind::Catch { guarded, arms } => {
                self.lower_catch(guarded, arms, expected, env, cur)
            }
            ExprKind::Bool(b) => self.lower_bool_literal(expr.span, *b, *cur),
            // The literal `null`. Its own type, not a tagged one -- see
            // `Ty::Null`; `Self::coerce` widens it wherever the position it
            // lands in declares `?T`.
            ExprKind::Null => self.emit(*cur, Ty::Null, InstKind::ConstNull),
            ExprKind::Int(span) => self.lower_int_literal(*span, expr, expected, cur),
            ExprKind::Float(span) => self.lower_float_literal(*span, expr, expected, cur),
            ExprKind::Duration(span) => self.lower_duration(*span, cur),
            // A fresh `Ty::Str` value with exactly one natural owner — see
            // `Self::bind_local`'s doc comment for why a value produced here
            // never needs a retain of its own, only whatever consumes it.
            // A relative path at a path parameter is the absolute path the
            // checker joined it to (`rule:programs/relative-paths-resolve-from-their-file`):
            // the same constant, with different bytes, and nothing at run time.
            ExprKind::Str(span) => {
                // A zone written as text at a `Zone` parameter is the zone,
                // built while compiling (`rule:core-classes/a-time-class-builds-its-own-values`).
                if let Some(id) = self.exprs.written_zone(*span) {
                    return self.emit(*cur, Ty::Object, InstKind::ConstZone(id.to_owned()));
                }
                let s = match self.exprs.written_path(*span) {
                    Some(path) => path.to_owned(),
                    None => cook_str_literal(self.src, *span),
                };
                self.emit(*cur, Ty::Str, InstKind::ConstStr(s))
            }
            // A double-quoted- or heredoc-sourced `Interpolated` both lower
            // to the same `InstKind::Concat` chain a written-out `.`
            // expression already does — see `Self::lower_interpolated_parts`'s
            // own doc comment for the one subtlety plain N-ary `.`-folding
            // wouldn't force into the open on its own, and for how a heredoc's
            // own flexible-indentation strip fits into that fold. Never a
            // nowdoc: `nvs_syntax::parser::collapse_string_parts` only ever
            // reaches `Interpolated` when at least one interpolation site
            // was used, which a nowdoc's body can never contain.
            ExprKind::Interpolated(parts) => {
                let raw = span_text(self.src, expr.span);
                assert!(
                    raw.starts_with('"') || raw.starts_with("<<<"),
                    "nvs-ir only lowers a double-quoted or heredoc-sourced Interpolated string — \
                     got {raw:?}; see the crate docs' known gaps"
                );
                self.lower_interpolated_parts(parts, expr.span, env, cur)
            }
            // The same parts under a different rule: `rule:core-classes/html-template`
            // trusts every segment and escapes every hole, and what it denotes
            // is a carrier rather than a `string`. It reaches here whatever its
            // body holds, a hole-free one included — `nvs_syntax`'s parser
            // deliberately skips `collapse_string_parts` for this node, since
            // the node and not the part count is what says
            // `Core\Html\Markup`.
            ExprKind::HtmlTemplate(parts) => self.lower_html_template(parts, env, cur),
            ExprKind::Variable(span) => {
                let name = strip_sigil(span_text(self.src, *span));
                let &(v, ty) = env.get(name).unwrap_or_else(|| {
                    panic!(
                        "nvs-ir: undeclared local `${name}` — lower_method trusts its input \
                         already passed nvs_types::check_program"
                    )
                });
                // An `inout $x` parameter binds an address, not a value: reading it
                // is a load out of the caller-staged slot, at the declared
                // (pointee) type `Self::ref_locals` remembers. See `Ty::Ref`.
                let (v, ty) = if ty == Ty::Ref {
                    let pointee = self.pointee_of(name);
                    self.emit(*cur, pointee, InstKind::RefLoad { slot: v })
                } else {
                    (v, ty)
                };
                // A `?T` local the checker narrowed is read at what it proved,
                // not at the tagged slot it lives in — `Self::untag_narrowed`
                // owns why that happens here and nowhere else.
                self.untag_narrowed(expr.span, v, ty, *cur)
            }
            // `!` always produces `Ty::Bool` via `rule:expressions/truthy-positions`'s truthy table,
            // regardless of `inner`'s own type — a separate arm from the plain
            // arithmetic/bitwise unary operators below, which just pass their
            // operand's own type straight through.
            ExprKind::Unary {
                op: AstUnaryOp::Not,
                expr: inner,
            } => (self.lower_not(inner, env, cur), Ty::Bool),
            ExprKind::Unary { op, expr: inner } => {
                self.lower_unary(*op, inner, expected, env, cur)
            }
            ExprKind::Binary {
                op: BinaryOp::Concat,
                operands,
            } => self.lower_concat(&operands.lhs, &operands.rhs, env, cur),
            // `rule:classes/ordering-lowers-to-compare-to`: ordering two objects is a `Comparable::compareTo`
            // call, never a comparison of the values themselves — there is no
            // property-walk fallback and nothing else an object `<` could
            // mean. Split out ahead of the general arm below, which would
            // otherwise compare two heap pointers as integers.
            ExprKind::Binary {
                op:
                    op @ (BinaryOp::Lt
                    | BinaryOp::LtEq
                    | BinaryOp::Gt
                    | BinaryOp::GtEq
                    | BinaryOp::Cmp),
                operands,
            }
                // The discriminator is the recorded `compareTo` target, not
                // the operands' representations: deciding those would mean
                // lowering each operand to find out, and an operand is lowered
                // exactly once.
                if matches!(self.exprs.lookup(expr.span), Some(ExprInfo::Call(_))) =>
            {
                self.lower_object_comparison(*op, expr, &operands.lhs, &operands.rhs, env, cur)
            }
            ExprKind::Binary {
                op: op @ (BinaryOp::Eq | BinaryOp::NotEq),
                operands,
            } if matches!(operands.lhs.kind, ExprKind::Null)
                != matches!(operands.rhs.kind, ExprKind::Null) =>
            {
                self.lower_null_identity(*op, &operands.lhs, &operands.rhs, env, cur)
            }
            ExprKind::Binary { op, operands } => {
                let (lhs, rhs) = (&operands.lhs, &operands.rhs);
                if let Some(lowered) = self.lower_case_compared(*op, lhs, rhs, expr.span, env, cur)
                {
                    return lowered;
                }
                match self.lower_count_of_filter(*op, lhs, rhs, expr.span, env, cur) {
                    Some(lowered) => lowered,
                    None => self.lower_binary(expr, expected, env, cur),
                }
            }
            ExprKind::Fn(fn_expr) => self.lower_anon_fn_expr(fn_expr, expr, env, cur),
            ExprKind::New { target, args, .. } => mutate::in_call(
                self,
                |_| mutate::is_thrown(expr.span),
                |this| this.lower_new(target, args, expr, env, cur),
            ),
            ExprKind::MethodCall {
                object,
                nullsafe,
                args,
                ..
            } => mutate::in_call(
                self,
                |_| false,
                |this| this.lower_method_call(&object.expr(), *nullsafe, args, expr, env, cur),
            ),
            // `rule:attributes/retrieval-folds-while-checking`'s retrieval is resolved in `nvs check` and recorded
            // here as an ordinary compile-time constant, so what is lowered is
            // the answer rather than the call — `nvs_stdlib::attributes`
            // registers two symbols whose body aborts precisely so a call that
            // slipped past this is loud rather than plausible.
            ExprKind::StaticCall { class, args, .. } => {
                if let Some(ExprInfo::CoreConst { value }) = self.exprs.lookup(expr.span) {
                    let value = value.clone();
                    return self.emit_const_arg(&value, None, env, *cur);
                }
                // `rule:testing/interaction-after-the-fact`'s `Mailer::send`
                // at a `Core\Test` argument, which the checker folded to the
                // method's name and recorded as a class constant.
                if let Some(ExprInfo::ClassConst { value, .. }) = self.exprs.lookup(expr.span) {
                    let value = value.clone();
                    return self.emit_const_arg(&value, None, env, *cur);
                }
                // `Core\Path::thisFile` and `thisDirectory`, which the checker
                // replaced with the path of the file that wrote them, under
                // the call's span in the table a path given as a string literal uses
                // (`rule:programs/relative-paths-resolve-from-their-file`).
                if let Some(path) = self.exprs.written_path(expr.span) {
                    return self.emit(*cur, Ty::Str, InstKind::ConstStr(path.to_owned()));
                }
                // `Core\Reflect::thisMethod`, which the checker replaced with
                // the name of the method that contains it
                // (`rule:classes/this-method-names-the-method-that-contains-it`).
                if let Some(name) = self.exprs.this_method(expr.span) {
                    return self.emit(*cur, Ty::Str, InstKind::ConstStr(name.to_owned()));
                }
                // `Zone::of` or `Zone::fixed` with a written argument, which
                // the checker resolved to the zone's id.
                if let Some(id) = self.exprs.written_zone(expr.span) {
                    return self.emit(*cur, Ty::Object, InstKind::ConstZone(id.to_owned()));
                }
                // `rule:programs/classes`' query without `withAttribute`: the
                // rows are one constant array, read with one count and no `new`.
                if let Some(ExprInfo::ProgramClasses {
                    classes,
                    attribute: None,
                    ..
                }) = self.exprs.lookup(expr.span)
                {
                    let recipe = found_rows(classes);
                    return self.emit(
                        *cur,
                        Ty::Array,
                        InstKind::ConstArray {
                            recipe: Box::new(recipe),
                        },
                    );
                }
                // With `withAttribute`, a payload is a writable anonymous
                // object, so the rows are built at each evaluation.
                if let Some(ExprInfo::ProgramClasses {
                    classes,
                    attribute: Some(_),
                    matches,
                    ..
                }) = self.exprs.lookup(expr.span)
                {
                    let classes: Vec<String> = classes.iter().map(ToString::to_string).collect();
                    let matches = matches.clone();
                    return self.lower_found_rows_with(&classes, &matches, env, cur);
                }
                // `rule:routing/link-target-and-params-are-checked`'s link, resolved in
                // `nvs check` against `rule:routing/table-is-opt-in`'s finished table and
                // recorded as the named route's path, already split by
                // `rule:routing/path-grammar`. The call still happens — a
                // link percent-encodes runtime values and is not a constant —
                // so what changes is which implementation answers and what
                // argument 0 is. See `nvs_stdlib::router::link`.
                if let Some(ExprInfo::RouteLink { link: facts, .. }) =
                    self.exprs.lookup(expr.span)
                {
                    let prepared = nvs_types::UrlPiece::prepared(&facts.pieces, &facts.spellings);
                    let link = RouteLink {
                        absolute: facts.absolute,
                        signed: facts.signed.clone(),
                        params_at: facts.params_at,
                        settings_at: facts.settings_at,
                        handler: facts.handler.clone(),
                    };
                    return self.lower_route_link(&prepared, link, args, env, cur);
                }
                mutate::in_call(
                    self,
                    |this| this.is_glue_call(expr.span),
                    |this| this.lower_static_call(&class.expr(), args, expr, env, cur),
                )
            }
            ExprKind::PropertyAccess {
                object,
                nullsafe,
                property,
            } => self.lower_property_access(&object.expr(), property, *nullsafe, expr, env, cur),
            ExprKind::ArrayLiteral(items) => self.lower_array_literal(items, env, cur),
            ExprKind::AnonObject(fields) => self.lower_anon_object(fields, env, cur),
            ExprKind::Index { base, index } => {
                self.lower_index(base, index.as_deref(), expr, env, cur)
            }
            // `rule:types/type-test`'s `$x is T` and `$x is $cls` — the one
            // type test, against a written type or against the descriptor a
            // class reference carries. See `Self::lower_type_test`.
            ExprKind::TypeTest {
                expr: inner,
                against,
            } => self.lower_type_test(inner, against, expr, env, cur),
            ExprKind::Clone(inner) => self.lower_clone_expr(inner, env, cur),
            // Everything that wears this syntax is an inlined constant.
            // `rule:enums/no-class-machinery` makes `EnumName::CaseName` "an integer constant,
            // inlined at every use site"; `rule:classes/no-free-functions-or-constants`'s `Core\Math::PI` is the
            // same rule for a class constant. So each lowers to exactly the
            // constant a literal would, with no storage, no descriptor and no
            // allocation. `nvs_types` resolved the value — the enum's
            // auto-increment rule for one, `nvs_stdlib::registry`'s own row
            // for the other, `nvs_types::signatures::ConstSig` for a
            // user-declared class's — into
            // `ExprInfo::EnumCase`/`ExprInfo::ClassConst`.
            ExprKind::ClassConstAccess { .. } => match self.exprs.lookup(expr.span) {
                Some(ExprInfo::EnumCase { value, .. }) => match value {
                    nvs_types::EnumValue::Int(n) => {
                        self.emit(*cur, Ty::Enum(EnumRepr::Int), InstKind::ConstInt(*n))
                    }
                    nvs_types::EnumValue::Uint(n) => {
                        self.emit(*cur, Ty::Enum(EnumRepr::Uint), InstKind::ConstUint(*n))
                    }
                },
                // The same `ConstArg` an omitted parameter default is
                // materialized from, through the same emitter — a constant is
                // a constant whichever side of the call it was written on. The
                // class and the name the entry carries beside it are the
                // editor's question, not this one's.
                // An enum-typed constant's value is its case's integer, and
                // the position is what emits that integer as the enum.
                Some(ExprInfo::ClassConst {
                    value,
                    enum_backing,
                    ..
                }) => {
                    let value = value.clone();
                    let position = enum_backing.map(|backing| {
                        Ty::Enum(match backing {
                            nvs_types::EnumBacking::Int => EnumRepr::Int,
                            nvs_types::EnumBacking::Uint => EnumRepr::Uint,
                        })
                    });
                    self.emit_const_arg(&value, position, env, *cur)
                }
                // `static::NAME` — `rule:statements/static-is-a-member-modifier`'s
                // late-bound read, and the one constant that is not inlined.
                // The class is the frame's called class, so the value is read
                // off that descriptor's own constant table at run time, and the
                // load is typed by the declaring class's declared type. The
                // helper answers a tagged value, so a union reads it whole and
                // a scalar unpacks it; `E0833` keeps every redeclaration's
                // kind inside that type. The name is a fresh string with
                // exactly one use, staged as a borrowed temporary the way
                // [`Self::emit_const_arg`]'s `Core` arguments are, so it is
                // released on both edges of the call.
                //
                // Where no class below the declaring one declares the name
                // again, every called class reads the declaring class's value,
                // so it is emitted as the arm above emits it (row
                // `static-member` of `crate::forms`). An enum-typed constant
                // takes its enum position from the declared type, as there.
                Some(ExprInfo::ClassConstLate {
                    redeclared: false,
                    value,
                    ty,
                    ..
                }) if cheaper_forms_on() => {
                    let value = value.clone();
                    let declared = erase_checked_ty(*ty, self.checked_types);
                    let position = matches!(declared, Ty::Enum(_)).then_some(declared);
                    self.emit_const_arg(&value, position, env, *cur)
                }
                Some(ExprInfo::ClassConstLate { name, ty, .. }) => {
                    let ty = erase_checked_ty(*ty, self.checked_types);
                    let name = name.clone();
                    let desc = self.lsb();
                    let mark = self.temporaries_mark();
                    let (name_v, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr(name));
                    self.account_for_arg(name_v, Ty::Str, ArgOwnership::Borrowed, false, *cur);
                    let read = self.emit_fallible(
                        *cur,
                        ty,
                        InstKind::HelperCall {
                            helper: Helper::ClassConstant,
                            args: crate::ir::Args::from([desc, name_v]),
                        },
                        env,
                    );
                    self.release_temporaries_since(mark, *cur);
                    read
                }
                // Unreachable: a read of a constant whose declaration folds to
                // no value is `E0792` in `nvs_types::expr::members`, refused
                // at the span the author can act on, and a unit that failed to
                // check never reaches lowering. Kept as a panic
                // rather than deleted because the arm is what makes that
                // refusal load-bearing — if it is ever removed, this is where
                // the missing value surfaces.
                _ => panic!(
                    "nvs-ir: a `Class::CONST` at {:?} with no value recorded in the \
                     typed-expression table — `nvs_types` refuses that read with \
                     `E0792` before lowering, so this is a checker that did not run \
                     or a value it recorded under a different span",
                    expr.span
                ),
            },
            // `Foo::class` — the class's own fully qualified name, and a
            // `Ty::Str` constant with no storage behind it, exactly like the
            // constants one arm above. The *name* is resolved by
            // `nvs_types::expr::members::check_class_name_const` and travels
            // in the same `ExprInfo::CoreConst` a `Core` class constant does,
            // for two reasons that point the same way: a constant is inlined
            // at its use site whichever spelling it wears, and this crate
            // cannot name a `nvs_hir::QName` to do the resolution itself.
            //
            // `static::class` and `$obj::class` are the two sides that have no
            // name until the call runs; they take the `ClassNameOf` arm below
            // and read one off a descriptor the frame already holds.
            ExprKind::ClassNameConst { class } => match self.exprs.lookup(expr.span) {
                Some(ExprInfo::CoreConst { value }) => {
                    let value = value.clone();
                    self.emit_const_arg(&value, None, env, *cur)
                }
                // `static::class` and `$obj::class` — the two sides that name
                // a class only the run time knows. The checker recorded
                // `ClassNameOf` for exactly these (see its own doc comment for
                // why one entry covers both), and which descriptor to read is
                // read back off the class side's own shape here rather than
                // carried in the entry: `nvs-ir` already has both instructions
                // and neither needs anything `nvs_types` resolved.
                Some(ExprInfo::ClassNameOf) => {
                    let desc = if matches!(class, nvs_syntax::ast::ClassTarget::StaticTy(_)) {
                        // Late static binding's own class — parameter 0 in a
                        // `static` method, `$this`'s descriptor in an instance
                        // one. `Self::lsb` owns that split and caches the
                        // value, so a method reading `static::` twice loads
                        // once.
                        self.lsb()
                    } else {
                        // One load at `nvs_runtime::OBJ_CLASS_OFFSET`, which
                        // answers the class the receiver *is* rather than the
                        // one its variable was declared as — the reason this
                        // is not folded even where the declared type resolved.
                        // The receiver is read through and not kept, so a fresh
                        // one is released once its class is read. Its
                        // representation is a [`Ty::Object`] by construction —
                        // the checker records `ClassNameOf` for no other — so
                        // this asserts nothing, the way every other
                        // [`InstKind::ClassDescOf`] emitter does not.
                        let (object, object_ty) = self.lower_expr(&class.expr(), None, env, cur);
                        let (desc, _) =
                            self.emit(*cur, Ty::ClassDesc, InstKind::ClassDescOf { object });
                        if object_ty.is_refcounted() && !self.sole_operand_borrowed(&class.expr()) {
                            self.emit_release(*cur, object);
                        }
                        desc
                    };
                    self.emit_fallible(
                        *cur,
                        Ty::Str,
                        InstKind::HelperCall {
                            helper: Helper::ClassDescName,
                            args: crate::ir::Args::from([desc]),
                        },
                        env,
                    )
                }
                // A written `::class` at a `class<T>` place is the descriptor
                // itself (`rule:types/class-reference`). The checker tested the
                // class against `T`, so nothing is tested here and no name
                // string is built.
                Some(ExprInfo::ClassRefConst { class }) => {
                    let class = class.shared();
                    self.emit(*cur, Ty::ClassDesc, InstKind::ClassDescConst { class })
                }
                Some(ExprInfo::ClassRefOf) => {
                    if matches!(class, nvs_syntax::ast::ClassTarget::StaticTy(_)) {
                        (self.lsb(), Ty::ClassDesc)
                    } else {
                        // The object is only read, so a fresh one is released
                        // once its class is known, as under `ClassNameOf`.
                        let (object, object_ty) = self.lower_expr(&class.expr(), None, env, cur);
                        let desc = self.emit(*cur, Ty::ClassDesc, InstKind::ClassDescOf { object });
                        if object_ty.is_refcounted() && !self.sole_operand_borrowed(&class.expr()) {
                            self.emit_release(*cur, object);
                        }
                        desc
                    }
                }
                // Only reachable in a compilation that has already aborted:
                // the checker records one of the two entries above for every
                // `::class` it accepts and reports `E0702` for every side it
                // does not. The empty string keeps that a fact about the
                // checker rather than a claim in a panic message.
                _ => self.emit(*cur, Ty::Str, InstKind::ConstStr(String::new())),
            },
            // PHP 8's `throw` in expression position — `$n ?? throw new
            // LogicError("…")`. The same `Self::lower_throw` the statement
            // form goes through, which seals `*cur` with `Terminator::Throw`;
            // what this adds is the fresh block every caller then writes into
            // and the `never`-typed value it hands back, both unreachable by
            // construction and both required because this dispatch is total
            // in `(ValueId, Ty)`. `Self::lower_exit` one arm below is the same
            // shape for the same reason.
            ExprKind::Throw(inner) => {
                self.lower_throw(inner, env, cur);
                *cur = self.new_block();
                self.emit(*cur, Ty::Int, InstKind::ConstInt(0))
            }
            ExprKind::Conversion { expr: inner, ty, .. } => {
                self.lower_conversion(inner, ty, expr.span, env, cur)
            }
            // `rule:types/arithmetic`'s `± 1` *as a value*. Both spellings run the same
            // read-modify-write the statement form and `$x += 1;` already go
            // through — so the target's address is computed exactly once here
            // too — and differ only in which of its two values they hand back:
            // the prefix form the one just written, the postfix form the one
            // that was there.
            //
            // Neither owes a retain. Every target that reaches lowering is
            // numeric (`nvs_types`' `E0474` refuses the rest), and
            // `Self::emit_const_one` names the four representations that
            // leaves — `int`, `uint`, `float`, `decimal` — none of which is
            // [`Ty::is_refcounted`].
            ExprKind::PreIncDec { op, expr: target } => {
                let (_, _, new, new_ty) = self.lower_incdec(expr, *op, target, env, cur);
                (new, new_ty)
            }
            ExprKind::PostIncDec { op, expr: target } => {
                let (old, old_ty, _, _) = self.lower_incdec(expr, *op, target, env, cur);
                (old, old_ty)
            }
            // `rule:types/conversion`'s assignment *as a value* — `int $b = ($a = 2);`,
            // and the chain `$a = $b = 0;` that is the same thing written
            // right-associatively. See `Self::lower_assign_expr` for what it
            // answers and the one retain it owes; `$a = &$b` is not lowered
            // in any position and falls through to the panic below.
            ExprKind::Assign {
                op,
                sides,
                by_ref: false,
            } => self.lower_assign_expr(expr, *op, &sides.target, &sides.value, env, cur),
            // PHP's one expression-valued output construct — see
            // `Self::lower_print` for why its answer is always `1`.
            ExprKind::Print(operand) => self.lower_print(operand, env, cur),
            // `rule:classes/unset-is-refused-on-a-property`'s `isset($x)` is `$x != null`, and a list of them
            // is the conjunction — see `Self::lower_isset`.
            ExprKind::Isset(operands) => (self.lower_isset(operands, env, cur), Ty::Bool),
            ExprKind::IsInit(operand) => self.lower_isinit(operand, env, cur),
            // `empty($x)` is `!$x` — `rule:expressions/truthy-table`'s truthy table negated — so
            // it *is* `Self::lower_not`, down to the release a fresh operand
            // owes. `nvs_types::expr::presence` marks its subscripts guarded,
            // which is what makes `empty($a["nope"])` answer `true`.
            ExprKind::Empty(operand) => (self.lower_not(operand, env, cur), Ty::Bool),
            // `Class::$prop` — one load out of the request's own static slot.
            // The written class expression (`self`, `static`, `parent` or a
            // name) is never looked at here: the checker already resolved it
            // to the *declaring* class, which is the storage's identity, and
            // recorded the pair — see `InstKind::StaticGet`.
            ExprKind::StaticPropertyAccess { .. } => self.lower_static_property(expr, cur),
            // `exit`/`exit(...)` — one helper call, see `Self::lower_exit`.
            // The construct is typed `never`, so the value handed back here is
            // unreachable by construction; it exists because this dispatch is
            // total in `(ValueId, Ty)`.
            ExprKind::Exit(arg) => self.lower_exit(arg.as_deref(), env, cur),
            // `$fn(...)` — a callable called through the variable holding it,
            // which is one `Helper::CallCallable` and not a lowered `Call`:
            // there is no resolved target to name, whether or not the callee's
            // type named its parameters. Which of the two callable-call helpers
            // it is — and so whether the runtime still checks a tag per
            // argument — is the checker's record on this expression's own span,
            // read in `Self::lower_callable_call`.
            ExprKind::Call { callee, args } => mutate::in_call(
                self,
                |_| false,
                |this| this.lower_callable_call(expr, callee, args, env, cur),
            ),
            // `rule:types/anonymous-function-self-name`'s self-name — `fact` inside
            // `fn fact(int $n): int => … fact($n - 1)`. The callable it names is
            // the frame's own receiver, which `anon_fn::lower_anon_fn` bound
            // under `FN_SELF` at entry, so this is a lookup and never a load:
            // the self-name is not a slot and the environment class holds no field
            // for it. Every *other* bare name is `E0319` — see the roster
            // below — which is why the guard is the checker's own record and
            // not the syntax.
            ExprKind::ConstFetch(_)
                if matches!(self.exprs.lookup(expr.span), Some(ExprInfo::AnonFnSelf)) =>
            {
                *env.get(anon_fn::FN_SELF).unwrap_or_else(|| {
                    panic!(
                        "nvs-ir: `ExprInfo::AnonFnSelf` outside an anonymous function's body — \
                         nvs_types::expr::calls::check_anon_fn binds `rule:types/anonymous-function-self-name`'s \
                         self-name for one body, whose invoke binds `FN_SELF` at entry"
                    )
                })
            }
            // `rule:statements/a-require-expression-is-mixed`'s **value** form — `$c = require 'config.nvs';`.
            // The same call to the target's own script frame the statement
            // form emits (`Self::lower_expr_stmt`, which owns the reasoning
            // about the frame and about running every time the site is
            // reached); the only difference is which end of it is kept. That
            // frame's return type is `Ty::Tagged` by construction, so the
            // value arrives here needing no conversion, and it is a fresh
            // producer — nothing else holds a reference to what the callee
            // returned — so the consumer owns it and `Self::sole_operand_borrowed`
            // answers `false` for this shape, as it does for a call.
            //
            // A path with no recorded target is a literal in a source with no
            // folder, and no file was compiled for it: the site throws (`Self::lower_unloaded_require`), and the tagged
            // `1` after it sits on a block nothing reaches, as an
            // expression-position `throw`'s dead value does.
            ExprKind::Require { path } => {
                if let Some(target) = self.exprs.require_target(path.span).cloned() {
                    self.emit_fallible(
                        *cur,
                        Ty::Tagged,
                        InstKind::Call {
                            target,
                            receiver: None,
                            args: crate::ir::Args::new(),
                        },
                        env,
                    )
                } else {
                    self.lower_unloaded_require(path, env, cur);
                    let (one, _) = self.emit(*cur, Ty::Int, InstKind::ConstInt(1));
                    (self.coerce(*cur, one, Ty::Int, Ty::Tagged, env), Ty::Tagged)
                }
            }
            ExprKind::SpawnScript { path, options } => {
                self.lower_spawn_script(path, options, env, cur)
            }
            ExprKind::Await(operand) => self.lower_await(operand, env, cur),
            // Nothing the checker accepts reaches this arm, and the proof is
            // the roster rather than the message below it. The arms above
            // cover every `ExprKind` variant that has a lowering, plus one of
            // `Assign`'s `inout` shapes. Of the variants with no arm, and that
            // other `Assign` shape:
            //
            // * `Error` is a parse error already reported, and does not
            //   survive to a compilation that lowers.
            // * a bare `NAME` (`ConstFetch`) is `E0319` — `rule:statements/storage-that-outlives-a-call` gives
            //   a constant no home but a class — and `self`/`static`/`parent`
            //   used as a *value* are `E0321`, both from `nvs_hir::members`.
            //   Each still appears as the class *side* of a `::`, which is
            //   not this dispatch's business: `walk_class_side` skips them and
            //   the arms above read the checker's own resolution instead.
            // * `$a = &$b` is `E0701`: `rule:types/implicit-capture` leaves by-reference
            //   capture out of the language, so there is no owner for the `&`.
            // * every `yield` shape is `E0448` where it has no lowering — a
            //   key half, a `yield from`, a missing value, and one used as a
            //   *value*, `rule:iteration/one-way-only` giving a generator
            //   no `send()` for it to answer with. The statement form goes
            //   through `Self::lower_yield` one file over, reached from
            //   `nvs_types::expr::check_expr_stmt`'s matching split.
            //
            // That subtraction is the proof; the message below is not.
            other => panic!(
                "nvs-ir: unreachable — `ExprKind::{other:?}` reached the expression lowering \
                 dispatch; see this arm's own comment for the roster it subtracts"
            ),
        }
    }
    /// `echo $a, $b;` — writes each operand's bytes to standard output in
    /// order, with no separator and no escaping:
    /// `rule:core-classes/html-auto-escape`'s auto-escaping sink is the HTTP *response*
    /// write, not this one.
    ///
    /// A scalar or [`Ty::Str`] operand is converted by
    /// [`Self::convert_operand`] — the same shared path `.` concatenation
    /// uses, so it goes through its own [`Helper`] conversion — and handed to
    /// one [`Helper::EchoStr`] [`InstKind::HelperCall`]. A [`Ty::Object`] or
    /// [`Ty::Tagged`] operand is handed **unconverted** to
    /// [`Helper::EchoValue`] instead, because `rule:tooling/terminal-output-is-a-sink`'s one raw path is
    /// the *type* `Core\Cli\Text` and a conversion in front of the sink would
    /// have thrown that away; that helper's own doc comment owns the rule and
    /// [`Self::convert_operand`]'s rows still describe what it renders. Either
    /// way the write itself is [`Self::emit_write`]'s.
    ///
    /// A ``html`…` `` operand takes neither path and becomes no value at all:
    /// `rule:core-classes/html-template`'s sink position is a write per piece,
    /// which is [`Self::echo_html_template_parts`].
    ///
    /// An operand `concat_operand` reports as non-aliasing (a literal, a
    /// nested `Concat`'s own result, or a freshly converted `HelperCall`
    /// result) is released right after the write reads it, since nothing
    /// else ever will — the same "release a fresh value once its one and
    /// only use is done" policy the [`ExprKind::Binary`] concatenation arm
    /// already applies. It goes through [`Self::owned_temporaries`] to get
    /// there, so the write's own failure edge drops it too. No safepoint is
    /// emitted: `echo` is neither of the two reserved sites (function entry,
    /// a loop's back edge).
    pub(crate) fn lower_echo(&mut self, operands: &[Expr], cur: &mut BlockId, env: &mut Env) {
        for operand in operands {
            // An html template written straight at a sink is the one operand
            // that never becomes a value at all — see
            // [`Self::echo_html_template_parts`].
            if let ExprKind::HtmlTemplate(parts) = &operand.kind {
                self.echo_html_template_parts(parts, env, cur);
                continue;
            }
            let mark = self.temporaries_mark();
            // The sink substitutes everything except its own carrier, and a
            // carrier is a *class* — `rule:tooling/terminal-output-is-a-sink`'s one raw path is the type
            // `Core\Cli\Text`, so it can only be recognised while the operand
            // still has a type. `Ty::Object` and `Ty::Tagged` are the two it
            // can arrive under, and both go to `Helper::EchoValue` with no
            // conversion in front: that helper renders through the same
            // `stringify` `Self::convert_operand` would have called, after
            // asking the class. Everything else is converted here and takes
            // `Helper::EchoStr`, which no carrier can reach.
            let (v, ty) = self.lower_expr(operand, None, env, cur);
            let (v, aliasing, helper) = match ty {
                Ty::Object | Ty::Tagged => {
                    (v, self.sole_operand_borrowed(operand), Helper::EchoValue)
                }
                scalar => {
                    let (sv, aliasing) = self.convert_operand(operand, v, scalar, env, cur);
                    (sv, aliasing, Helper::EchoStr)
                }
            };
            if !aliasing {
                self.own_temporary(v);
            }
            self.emit_write(helper, v, env, *cur);
            self.release_temporaries_since(mark, *cur);
        }
    }
    /// One operand's write to the request's output — the tail every spelling
    /// of `echo` ends in.
    ///
    /// The one conversion-free helper that can genuinely *throw*, so it
    /// carries the failure edge [`Self::landing_block`] hands out; the
    /// scalar-to-string conversions in front of it carry one too, for the
    /// reason every status-returning instruction does (see [`Inst::on_error`]).
    /// The call defines no value, which is why it is pushed rather than
    /// emitted through [`Self::emit`].
    fn emit_write(&mut self, helper: Helper, v: ValueId, env: &mut Env, cur: BlockId) {
        let landing = self.landing_block(env);
        self.blocks[cur.index() as usize].insts.push(Inst {
            result: None,
            ty: None,
            kind: InstKind::HelperCall {
                helper,
                args: crate::ir::Args::from([v]),
            },
            on_error: Some(landing),
            raise_site: None,
        });
    }
    /// `echo html`…`;` — `rule:core-classes/html-template`'s **sink** position,
    /// which is a run of writes with no carrier built at all.
    ///
    /// Each piece is written as it is produced: a segment's bytes, then a
    /// hole's escaped ones, then the next segment's. Nothing joins them and
    /// nothing wraps the join, because a carrier born and consumed at one sink
    /// is unobservable — the same erasure `rule:security/tainted-qualifier`
    /// performs for the qualifier, and what makes the most-written line in a
    /// web program cost no allocation at all.
    ///
    /// **The write span is the piece, not the statement**, which is the one
    /// thing a reader can tell apart from the value-position lowering: a
    /// bidirectional isolate opened in a segment and closed after a hole is two
    /// unterminated controls to `rule:security/bidi-predicate`, where the joined
    /// bytes would have been one balanced pair. Splitting a write can only ever
    /// neutralize *more* — a control unterminated in the whole text is
    /// unterminated in its own piece too — so this is the safe direction of the
    /// difference, and it is the granularity `echo $a, $b;` already has.
    fn echo_html_template_parts(&mut self, parts: &[StringPart], env: &mut Env, cur: &mut BlockId) {
        for part in parts {
            let mark = self.temporaries_mark();
            let piece = match part {
                StringPart::Text(span) => {
                    let s = nvs_types::string_lit::cook_html_template_text(self.src, *span).0;
                    self.emit(*cur, Ty::Str, InstKind::ConstStr(s)).0
                }
                StringPart::Expr(e) => {
                    // Each piece is written before the next one is lowered, so
                    // no piece is read after a later one runs.
                    let earlier = (&mut [][..], &mut None);
                    let (part, fresh) =
                        self.lower_html_template_hole(e, Later::NONE, earlier, env, cur);
                    if part.kind != PartKind::Str && fresh {
                        self.own_temporary(part.value);
                    }
                    self.html_hole_bytes(part, env, cur)
                }
            };
            // Every piece is fresh and has exactly one use, the write below,
            // which writes it as the `Markup` it would have been part of.
            self.own_temporary(piece);
            self.emit_write(Helper::EchoMarkup, piece, env, *cur);
            self.release_temporaries_since(mark, *cur);
        }
    }
    /// A run of literal text between `?>` and the next `<?nvs` — written to the
    /// output verbatim (`docs/reference/lang/10-programs.md` § *Code mode and
    /// HTML mode*, `rule:tooling/shebang-opens-code-mode`).
    ///
    /// The span points straight at the source bytes, so there is nothing to
    /// cook: unlike a string literal it carries no quotes and no escape
    /// sequences, and it is never converted on the way out.
    /// `nvs_syntax::Lexer::lex_code` already swallowed the one newline
    /// immediately after `?>`, and `lex_html` pushes no token at all for an
    /// empty run, so the text this receives is exactly what the page owes and
    /// never the empty string.
    ///
    /// **It is written as a `Core\Html\Markup` nobody built**, the same
    /// [`Helper::EchoMarkup`] write an html template's segment takes at `echo`
    /// ([`Self::echo_html_template_parts`]): the text is exactly what the
    /// developer wrote, which is the trust `rule:core-classes/html-auto-escape`
    /// gives a string literal lifted with `as Markup`. So under the HTTP sink
    /// the page's own tags go out as tags while a `<?= ?>` hole, which is an
    /// ordinary `echo`, is still escaped; under every other sink the helper
    /// substitutes exactly as [`Helper::EchoStr`] would, so a command-line
    /// program prints what it always printed. One helper call either way,
    /// carrying the failure edge [`Self::landing_block`] hands out. The
    /// [`InstKind::ConstStr`] is a fresh value with exactly one use, so it
    /// goes on [`Self::owned_temporaries`] and is released on both edges.
    ///
    /// Nothing here is file-scope-specific: `?>`/`<?nvs` reopen and reclose
    /// code mode anywhere a statement is expected (`nvs_syntax::ast::StmtKind::InlineHtml`),
    /// and a run inside a loop body lowers into that body like any other
    /// statement.
    pub(crate) fn lower_inline_html(&mut self, span: Span, cur: &mut BlockId, env: &mut Env) {
        let text = span_text(self.src, span).to_owned();
        let mark = self.temporaries_mark();
        let (v, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr(text));
        self.own_temporary(v);
        self.emit_write(Helper::EchoMarkup, v, env, *cur);
        self.release_temporaries_since(mark, *cur);
    }
    /// `print $x` — one operand written exactly as [`Self::lower_echo`]
    /// writes it, answering the `1` PHP answers.
    ///
    /// PHP's own difference between `print` and `echo` is that `print` is an
    /// *expression*: it takes one operand rather than a list, and its value is
    /// always the integer `1`, which is what makes `$ok && print "…"` and
    /// `$n = print "…"` legal there. `nvs_types::expr` already types it
    /// `int`, so the whole of it here is the write plus that constant — no
    /// second output path, and the same [`Helper::EchoStr`] failure edge.
    ///
    /// A statement-position `print "…";` is this same lowering with the `1`
    /// discarded, which costs one dead [`InstKind::ConstInt`] rather than a
    /// second entry point; `Ty::Int` is not [`Ty::is_refcounted`], so there is
    /// nothing to release either way.
    pub(crate) fn lower_print(
        &mut self,
        operand: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        self.lower_echo(std::slice::from_ref(operand), cur, env);
        let (one, _) = self.emit(*cur, Ty::Int, InstKind::ConstInt(1));
        (one, Ty::Int)
    }
    /// `exit;` and `exit(...)` — `rule:errors/propagation`'s status vocabulary, plus one.
    ///
    /// The whole construct is a single [`Helper::Exit`] call whose *success*
    /// is `nvs_runtime::EXITED`: the ordinary status check `nvs-codegen`
    /// emits after it takes this site's error edge, so the frame's live
    /// locals are released in its landing block and the status travels on
    /// through every caller's own check. No `catch` sees it and **no
    /// `finally` runs** — [`crate::ir::Terminator::Catch`] admits only
    /// `THROWN`, and every copy of a `finally` body lives behind it. Both are
    /// PHP's own behaviour, checked against `php -r` rather than assumed;
    /// `rule:statements/exit-stops-the-program-where-it-stands` owns the
    /// decision.
    ///
    /// The operand carries PHP's two spellings at once: an `int` is the
    /// process status, and a `string` is a message written first, after which
    /// the status is `0`. `nvs_types::expr` refuses everything else, so the
    /// branch here is on the operand's already-checked representation and
    /// needs no third case.
    ///
    /// What follows the call is dead by construction — the helper never
    /// returns `OK` — but is still lowered, because a `never`-typed
    /// expression has to hand a value back to whatever dispatched to it.
    pub(crate) fn lower_exit(
        &mut self,
        arg: Option<&Expr>,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let mark = self.temporaries_mark();
        let code = match arg {
            None => self.emit(*cur, Ty::Int, InstKind::ConstInt(0)).0,
            Some(operand) => {
                let (v, ty) = self.lower_expr(operand, None, env, cur);
                if matches!(ty, Ty::Str) {
                    // PHP's `exit("…")`: the message is written exactly the
                    // way `echo` writes it, and the status is `0`.
                    if !self.sole_operand_borrowed(operand) {
                        self.own_temporary(v);
                    }
                    let landing = self.landing_block(env);
                    self.blocks[cur.index() as usize].insts.push(Inst {
                        result: None,
                        ty: None,
                        kind: InstKind::HelperCall {
                            helper: Helper::EchoStr,
                            args: crate::ir::Args::from([v]),
                        },
                        on_error: Some(landing),
                        raise_site: None,
                    });
                    self.emit(*cur, Ty::Int, InstKind::ConstInt(0)).0
                } else {
                    v
                }
            }
        };
        let landing = self.landing_block(env);
        self.blocks[cur.index() as usize].insts.push(Inst {
            result: None,
            ty: None,
            kind: InstKind::HelperCall {
                helper: Helper::Exit,
                args: crate::ir::Args::from([code]),
            },
            on_error: Some(landing),
            raise_site: None,
        });
        self.release_temporaries_since(mark, *cur);
        let (zero, _) = self.emit(*cur, Ty::Int, InstKind::ConstInt(0));
        (zero, Ty::Int)
    }

    /// Lowers one `.` operand and, if it isn't already [`Ty::Str`], converts
    /// it through a new [`InstKind::HelperCall`] — `nvs_types::expr::
    /// check_expr`'s own `require_stringable` already accepts a scalar or a
    /// `Stringable`-implementing object on either side of `.` (PHP-style
    /// implicit stringification); this crate can express the scalar half
    /// today — statically, and through [`Helper::TaggedToString`] for a union
    /// operand whose row only its runtime tag names — and an object operand
    /// through the `toString()` that check itself resolved and recorded for
    /// this very span ([`Self::lower_to_string_call`]).
    ///
    /// Returns the resulting `Ty::Str` value together with whether it
    /// [`is_aliasing_read`] of storage a durable slot still owns. A scalar
    /// conversion is never an aliasing read regardless of where the scalar
    /// itself came from — the `Ty::Str` `HelperCall` produces is always a
    /// brand new buffer with exactly one owner, the conversion result
    /// itself, same as a literal or a call's own result.
    pub(crate) fn concat_operand(
        &mut self,
        expr: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, bool) {
        let (v, ty) = self.lower_expr(expr, None, env, cur);
        self.convert_operand(expr, v, ty, env, cur)
    }
    /// [`Self::concat_operand`]'s conversion half, over an operand the caller
    /// has already lowered.
    ///
    /// Split out for [`Self::lower_echo`], which has to see the operand's
    /// [`Ty`] *before* deciding whether to convert it at all: `rule:tooling/terminal-output-is-a-sink`'s
    /// raw path is a class, so the sink recognises it from the static type and
    /// then does its own rendering. `.` concatenation reaches the rows below
    /// through `concat_operand` instead.
    pub(crate) fn convert_operand(
        &mut self,
        expr: &Expr,
        v: ValueId,
        ty: Ty,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, bool) {
        match ty {
            Ty::Str => (v, self.sole_operand_borrowed(expr)),
            Ty::Bool | Ty::Int | Ty::Uint | Ty::Float | Ty::Decimal => {
                let helper = match ty {
                    Ty::Bool => Helper::BoolToString,
                    Ty::Int => Helper::IntToString,
                    Ty::Uint => Helper::UintToString,
                    Ty::Float => Helper::FloatToString,
                    Ty::Decimal => Helper::DecimalToString,
                    Ty::Str
                    | Ty::Bytes
                    | Ty::Void
                    | Ty::Null
                    | Ty::Object
                    | Ty::Array
                    | Ty::Tagged
                    | Ty::Enum(_)
                    | Ty::ClassDesc
                    | Ty::Ref => {
                        unreachable!("matched above")
                    }
                };
                let (sv, _) = self.emit_fallible(
                    *cur,
                    Ty::Str,
                    InstKind::HelperCall {
                        helper,
                        args: crate::ir::Args::from([v]),
                    },
                    env,
                );
                (sv, false)
            }
            // `rule:types/conversion`'s row for `null`, which PHP answers with the empty
            // string and which `Helper::TaggedToString` already answers that
            // way for the `?string` holding one. A *statically* `null`
            // operand is the same value one type earlier, so it renders the
            // same rather than being refused a phase up — the checker's
            // `require_stringable` names the types that are refused, and
            // this is not one of them. The operand itself is lowered for its
            // effects and then unused; `Ty::Null` is not refcounted, so there
            // is nothing to release.
            Ty::Null => {
                let (sv, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr(String::new()));
                (sv, false)
            }
            // A union operand — `mixed`, a `?T`, a `Core` member's
            // `int|float`. The row is picked at runtime from the tag the
            // value already carries, and it can fail, so this is the one
            // conversion here that carries an error edge. The operand itself
            // is refcounted: it is released once the helper has read it,
            // unless a durable slot still owns it.
            Ty::Tagged => {
                let (sv, _) = self.emit_reading(
                    expr,
                    (v, ty),
                    *cur,
                    Ty::Str,
                    InstKind::HelperCall {
                        helper: Helper::TaggedToString,
                        args: crate::ir::Args::from([v]),
                    },
                    env,
                );
                (sv, false)
            }
            // `rule:classes/stringable`'s implicit stringification. The call's own result
            // is a fresh `string` with one owner, so it is never an aliasing
            // read — the same answer every scalar row above gives.
            Ty::Object => match self.lower_to_string_call(expr, v, env, *cur) {
                Some(s) => (s, false),
                // No resolved `toString`: an erased `object` (`rule:types/erased-member-access`), or
                // a `Core`-owned class, which is where `rule:security/capture-answers-the-carrier`'s sink
                // carrier arrives. Both are decided by the value's *runtime*
                // class rather than its static one, so this is the same
                // dispatched conversion a `Ty::Tagged` operand takes —
                // `nvs_runtime::stringify` calls the class's own `toString`
                // where it has one, renders a carrier where it is one, and
                // throws otherwise.
                None => {
                    let (sv, _) = self.emit_reading(
                        expr,
                        (v, ty),
                        *cur,
                        Ty::Str,
                        InstKind::HelperCall {
                            helper: Helper::TaggedToString,
                            args: crate::ir::Args::from([v]),
                        },
                        env,
                    );
                    (sv, false)
                }
            },
            // [`crate::ty::Ty`]'s whole roster is accounted for and this arm
            // has no reachable target left. The rows above take `Ty::Str`,
            // each scalar through its own helper, `Ty::Null` as the empty
            // string, `Ty::Tagged` through the runtime tag and `Ty::Object`
            // through `rule:classes/stringable`'s `toString`.
            //
            // The rest a source expression can have are refused a phase up by
            // `nvs_types::expr::operators::require_stringable`, the one check
            // every implicit site goes through, each naming the spelling that
            // says what was meant: `Ty::Bytes` (`rule:types/conversion` grants
            // `as string` and nothing implicit), `Ty::Array` (PHP prints
            // `"Array"` and a notice; Novis names `Core\Json::encode`),
            // `Ty::Enum` (`rule:enums/no-class-machinery`'s named integer, `$case as int`),
            // `Ty::Void` (a call with no value at all) and `Ty::ClassDesc`, the
            // representation of a `class<T>` value (`$c as string` is its
            // name). A `callable` lowers to `Ty::Object` and is refused there
            // by its own static type.
            //
            // What is left is no type a *source expression* ever has.
            // `Ty::Ref` is produced only by `InstKind::RefSlot`
            // staging an `inout $x` argument, which goes straight to the callee.
            // That subtraction is the proof; the message below is not.
            other => panic!(
                "nvs-ir: unreachable — a `{other:?}` operand reached the implicit `string` \
                 conversion; see this arm's own comment for the roster it subtracts"
            ),
        }
    }

    /// `rule:classes/stringable`'s implicit `toString()`, for an operand that lowered to a
    /// [`Ty::Object`]. `.`, an interpolated piece, `echo`/`print` and
    /// `as string` all reach it, because
    /// `nvs_types::expr::operators::require_stringable` is the single check
    /// every one of them goes through — so it is also the single place that
    /// records the resolved target, under the operand's own span.
    ///
    /// `None` when nothing was recorded there, which both callers answer the
    /// same way: `Helper::TaggedToString` over the receiver, which dispatches
    /// `toString` on its *runtime* class. The checker records a target wherever
    /// the operand's static type names a class to resolve against, so a missing
    /// one means it named none — an erased `object` (`rule:types/erased-member-access`) or a union
    /// — or that it named `rule:security/capture-answers-the-carrier`'s sink carrier, the one rendering class
    /// with no `toString` member at all, whose bytes `nvs_runtime::stringify`
    /// hands back as they are.
    ///
    /// The *user-declared* call is ordinary in every respect, exactly as
    /// [`Self::lower_object_comparison`]'s `compareTo` is: `rule:errors/propagation`'s error
    /// edge, since a `toString` body may throw like any other, and the same
    /// ownership convention [`Self::lower_call_args`] applies to a receiver —
    /// an aliasing operand is retained here because the callee releases every
    /// refcounted parameter at scope exit, and a fresh one (`echo new Name()`)
    /// transfers the reference it already has. It dispatches on the
    /// receiver's runtime class, so a `toString` overridden in a subclass wins
    /// over the one the static type names.
    pub(crate) fn lower_to_string_call(
        &mut self,
        expr: &Expr,
        receiver: ValueId,
        env: &mut Env,
        cur: BlockId,
    ) -> Option<ValueId> {
        let call = self.exprs.to_string_call(expr.span)?;
        // A `Core`-owned class renders through a native symbol rather than an
        // entry in a compiled method table, so the dispatch below would find
        // nothing to call — the same `InstKind::CoreCall`
        // [`Self::lower_method_call`] emits for `$uri->toString()` written out,
        // with the receiver in argument slot 0 and **borrowed** there, which is
        // why the ownership rule inverts: an aliasing receiver needs no retain,
        // and a fresh one (`echo Core\Uuid::v4()`) is this frame's to release
        // on both edges. Nothing is dispatched on the runtime class because a
        // `Core` class is final by construction: the registry's row is the only
        // `toString` it can have.
        if let Some(symbol) = nvs_types::core_symbol_of(&call.class, &call.method) {
            let mark = self.temporaries_mark();
            if !self.sole_operand_borrowed(expr) {
                self.own_temporary(receiver);
            }
            let (s, _) = self.emit_fallible(
                cur,
                Ty::Str,
                InstKind::CoreCall {
                    symbol,
                    args: crate::ir::Args::from([receiver]),
                    subject: None,
                    proven: 0,
                    plain: 0,
                },
                env,
            );
            self.release_temporaries_since(mark, cur);
            return Some(s);
        }
        let fallback = call.has_body.then(|| call.label().clone());
        let method = call.method.clone();
        // `rule:classes/revocable-objects`: a conversion of a revoked object
        // throws before `toString()` runs. A fresh receiver is this frame's
        // until the call takes it, so the throw releases it.
        let borrowed = self.sole_operand_borrowed(expr);
        let mark = self.temporaries_mark();
        if !borrowed {
            self.own_temporary(receiver);
        }
        self.emit_revoked_check(cur, receiver, Ty::Object, call.class.as_str(), env);
        self.forget_temporaries_since(mark);
        if borrowed {
            self.emit_retain(cur, receiver);
        }
        let (desc, _) = self.emit(
            cur,
            Ty::ClassDesc,
            InstKind::ClassDescOf { object: receiver },
        );
        let (s, _) = self.emit_fallible(
            cur,
            Ty::Str,
            InstKind::CallVirtual {
                lsb: desc,
                method: method.clone(),
                fallback,
                receiver: Some(receiver),
                args: crate::ir::Args::from([]),
            },
            env,
        );
        Some(s)
    }
    /// `$a ?? $b` — the right operand is evaluated only when the left one is
    /// `null`, which is one [`InstKind::IsNull`] and the same branch/phi shape
    /// [`Self::lower_ternary`] uses.
    ///
    /// Both types come from the checker's own `ExprInfo::Coalesce` entry, and
    /// have to: the left operand's representation is [`Ty::Tagged`] by the
    /// time it is lowered, so nothing here could work out on its own which
    /// representation the non-`null` arm holds. That variant's doc comment
    /// owns why.
    ///
    /// # Ownership
    ///
    /// The non-`null` arm's [`InstKind::Untag`] *transfers* whatever the
    /// tagged value owned, so a left operand this expression built needs no
    /// release on either arm — on the `null` arm it owns nothing by
    /// definition, and on the other the narrowed value has taken it over. A
    /// left operand read out of storage someone else owns
    /// ([`is_aliasing_read`]) is retained on the non-`null` arm, exactly as
    /// [`Self::lower_ternary`] retains an aliasing branch value.
    ///
    /// # Panics
    ///
    /// Panics if the checker recorded no `ExprInfo::Coalesce` for this
    /// expression, which would mean it was checked with a different table.
    /// Opens the `null` guard `?->` needs, having first lowered the receiver
    /// itself — the shared front half of a nullsafe method call and a
    /// nullsafe property read, closed again by [`Self::close_nullsafe`].
    ///
    /// Returns the value the member access should use as its receiver, that
    /// value's representation, and the guard to close — with `cur` left
    /// pointing at the block the member access must be emitted into.
    ///
    /// A receiver whose representation is not [`Ty::Tagged`] cannot hold
    /// `null` at runtime, so no guard is opened at all and `?->` lowers to
    /// exactly what `->` does: the same short-circuit
    /// [`Self::lower_coalesce`] applies to a left operand that cannot be
    /// `null`, and the reason `nvs_types` gives such an access no `null` in
    /// its type either.
    ///
    /// The narrowing [`InstKind::Untag`] cannot fail — the branch above it
    /// already ruled the `null` tag out, and a receiver's only other shape is
    /// an object. Ownership rides along with it (see [`Self::coerce`]), so
    /// the member access's own aliasing retain still applies exactly once, to
    /// the untagged value it now sees.
    ///
    /// That last paragraph is what `proof` selects. A
    /// [`ReceiverProof::Erased`] receiver has no proven tag at all — it is a
    /// `mixed`, `rule:types/conversion`'s one unchecked position — so no `Untag` is
    /// emitted for it and the *tagged* value is handed back for
    /// [`InstKind::SlotGet`] to check at run time. Ownership is unchanged
    /// either way: a tagged value is refcounted ([`Ty::is_refcounted`]) and
    /// its release is the same release, tag-dispatched.
    pub(crate) fn open_nullsafe(
        &mut self,
        object: &Expr,
        nullsafe: bool,
        proof: ReceiverProof,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty, Option<NullsafeGuard>) {
        let (object_v, object_ty) = self.lower_expr(object, None, env, cur);
        if object_ty != Ty::Tagged {
            return (object_v, object_ty, None);
        }
        if !nullsafe {
            let (v, ty) = match proof {
                ReceiverProof::Proven => self.untag_receiver(object_v, object_ty, *cur),
                ReceiverProof::Case(repr) => self.untag_case(object_v, repr, *cur),
                ReceiverProof::Erased => (object_v, object_ty),
            };
            return (v, ty, None);
        }
        let is_null = self
            .emit(*cur, Ty::Bool, InstKind::IsNull { operand: object_v })
            .0;
        let null_block = self.new_block();
        let member_block = self.new_block();
        let merge_block = self.new_block();
        let null_edge = self.ids.next_edge(object.span);
        let member_edge = self.ids.next_edge(object.span);
        self.seal(
            *cur,
            Terminator::Branch {
                cond: is_null,
                then_block: null_block,
                then_edge: null_edge,
                else_block: member_block,
                else_edge: member_edge,
            },
        );
        *cur = member_block;
        let (receiver, receiver_ty) = match proof {
            ReceiverProof::Proven => (
                self.emit(
                    member_block,
                    Ty::Object,
                    InstKind::Untag { operand: object_v },
                )
                .0,
                Ty::Object,
            ),
            ReceiverProof::Case(repr) => self.untag_case(object_v, repr, member_block),
            ReceiverProof::Erased => (object_v, Ty::Tagged),
        };
        (
            receiver,
            receiver_ty,
            Some(NullsafeGuard {
                null_block,
                merge_block,
                pre_env: self.fork_env(env),
            }),
        )
    }
    /// The receiver a plain `->` reaches a member through, when its slot
    /// holds a [`Ty::Tagged`] value.
    ///
    /// A `?T` local is one slot wide whatever a condition later proves about
    /// it, so `if ($m !== null) { $m->text(); }` reads a tagged value and
    /// hands it to a call that wants an object. The [`InstKind::Untag`] here
    /// is what makes that the object again, and it is **unchecked on
    /// purpose**: `nvs_types::locals`' narrowing is what proves the tag, the
    /// same way the `?->` branch above proves it with a test. Reaching here
    /// with an un-narrowed receiver is impossible — the checker either
    /// refuses it (`E0459`) or records no resolved target at all, and the
    /// member arms panic on the missing entry before this is called.
    ///
    /// Ownership is unchanged, exactly as in the `?->` arm: the untagged
    /// value owns the reference the tagged one owned, and the aliasing retain
    /// each member access already emits applies to it once.
    pub(crate) fn untag_receiver(&mut self, v: ValueId, ty: Ty, cur: BlockId) -> (ValueId, Ty) {
        if ty != Ty::Tagged {
            return (v, ty);
        }
        (
            self.emit(cur, Ty::Object, InstKind::Untag { operand: v }).0,
            Ty::Object,
        )
    }

    /// [`Self::untag_receiver`] for an enum's case: the payload is the case's
    /// number, so the receiver is an [`Ty::Enum`] and nothing retains it.
    fn untag_case(&mut self, v: ValueId, repr: EnumRepr, cur: BlockId) -> (ValueId, Ty) {
        self.emit(cur, Ty::Enum(repr), InstKind::Untag { operand: v })
    }

    /// What `nvs_types` proved about the receiver of `call`: a case where the
    /// receiver's type is an enum, and an object for every other type.
    fn receiver_proof(&self, call: &ResolvedCall) -> ReceiverProof {
        match self
            .enums
            .get(call.receiver_class())
            .map(|info| enum_repr(info.backing))
        {
            Some(Ty::Enum(repr)) => ReceiverProof::Case(repr),
            _ => ReceiverProof::Proven,
        }
    }

    /// Narrows a read of a `?T` local a dominating `!= null` test proved
    /// non-`null`, down to the representation of what it proved.
    ///
    /// A `?T` local is one [`Ty::Tagged`] slot wide whatever the checker later
    /// proves about it, so *every* consumer of such a read — a subscript base,
    /// a `foreach` subject, an array-write root, a call argument, a receiver —
    /// would otherwise have to narrow for itself, and one forgotten site is a
    /// cranelift rejection rather than a panic. `nvs_types` therefore records
    /// the narrowing on the read's own span
    /// (`nvs_types::expr_table::ExprInfo::NarrowedRead`) and it is discharged
    /// **once, here**, where the value is produced — which is what leaves no
    /// site to forget. [`Self::untag_receiver`] is the same move written for a
    /// member access's own receiver, and is a no-op once this has run.
    ///
    /// The [`InstKind::Untag`] is unchecked for [`Self::untag_receiver`]'s
    /// reason, and transfers ownership unchanged — so a borrowed slot read
    /// stays a borrow, and [`Self::sole_operand_borrowed`], which answers on the
    /// *syntax* rather than on the representation, still decides the one
    /// retain a consumer owes.
    ///
    /// A residue that erases to [`Ty::Tagged`] itself (a `?(A|B)` narrowed to
    /// `A|B`) is left alone: there is no representation to change, exactly as
    /// `nvs-codegen`'s own `Untag`-to-tagged identity has it.
    pub(crate) fn untag_narrowed(
        &mut self,
        span: Span,
        v: ValueId,
        ty: Ty,
        cur: BlockId,
    ) -> (ValueId, Ty) {
        if ty != Ty::Tagged {
            return (v, ty);
        }
        let Some(ExprInfo::NarrowedRead { to }) = self.exprs.lookup(span) else {
            return (v, ty);
        };
        let to = super::erase_checked_ty(*to, self.checked_types);
        if to == Ty::Tagged {
            return (v, ty);
        }
        (self.emit(cur, to, InstKind::Untag { operand: v }).0, to)
    }

    /// Closes the guard [`Self::open_nullsafe`] opened, merging the member's
    /// own value with the `null` the short-circuiting arm answers.
    ///
    /// The merged value is always [`Ty::Tagged`], which is what `?T` erases
    /// to and what `nvs_types` typed the whole access as. `value`/`ty` are
    /// whatever the member access produced in `*cur` — which need not be the
    /// block [`Self::open_nullsafe`] handed back, since an argument may
    /// itself have branched.
    ///
    /// A `void` member has nothing to merge: both arms simply rejoin, and the
    /// value handed back is the unusable one the call produced — the same
    /// reason `nvs_types` unions no `null` into a `void` member's type.
    pub(crate) fn close_nullsafe(
        &mut self,
        guard: Option<NullsafeGuard>,
        value: ValueId,
        ty: Ty,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let Some(NullsafeGuard {
            null_block,
            merge_block,
            pre_env,
        }) = guard
        else {
            return (value, ty);
        };
        if ty == Ty::Void {
            let member_end = *cur;
            self.seal(member_end, Terminator::Jump(merge_block));
            self.seal(null_block, Terminator::Jump(merge_block));
            self.merge_into(
                merge_block,
                vec![(member_end, std::mem::take(env)), (null_block, pre_env)],
                &Env::default(),
                env,
            );
            *cur = merge_block;
            return (value, ty);
        }
        let member_end = *cur;
        let member_v = self.coerce(member_end, value, ty, Ty::Tagged, env);
        self.seal(member_end, Terminator::Jump(merge_block));
        let null_v = self.emit(null_block, Ty::Null, InstKind::ConstNull).0;
        let null_v = self.coerce(null_block, null_v, Ty::Null, Ty::Tagged, env);
        self.seal(null_block, Terminator::Jump(merge_block));
        self.merge_into(
            merge_block,
            vec![(member_end, std::mem::take(env)), (null_block, pre_env)],
            &Env::default(),
            env,
        );
        let (merged, _) = self.emit(
            merge_block,
            Ty::Tagged,
            InstKind::Phi {
                incoming: vec![(member_end, member_v), (null_block, null_v)],
            },
        );
        *cur = merge_block;
        (merged, Ty::Tagged)
    }
    pub(crate) fn lower_coalesce(
        &mut self,
        whole: &Expr,
        lhs: &Expr,
        rhs: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let (non_null, result) = match self.exprs.lookup(whole.span) {
            Some(ExprInfo::Coalesce { non_null, result }) => (*non_null, *result),
            _ => panic!(
                "nvs-ir: a `??` at {:?} has no recorded result type — either it wasn't checked \
                 with the same table, or `nvs_types::expr` stopped recording one",
                whole.span
            ),
        };
        let non_null_repr = erase_checked_ty(non_null, self.checked_types);
        let result_repr = erase_checked_ty(result, self.checked_types);

        let (lhs_v, lhs_ty) = self.lower_expr(lhs, None, env, cur);
        let lhs_is_alias = self.sole_operand_borrowed(lhs);

        // A left operand whose representation is not tagged cannot be `null`
        // at runtime, so `??` is the left operand and the right one is never
        // evaluated — which is what short-circuiting already means. The
        // mirror case, a statically `null` left operand, is the right one.
        // `rule:types/class-reference`'s `?class<T>` is the exception to the paragraph below:
        // it is not tagged and it can still be `null`, so it takes the same
        // branch/merge shape the tagged path takes, with the null test written
        // on the word ([`Ty::ClassDesc`] owns why) and no untagging, retain or
        // release — a descriptor is immortal and outside the refcount
        // discipline. A non-nullable `class<T>` left operand takes this path
        // too and is simply never zero.
        if lhs_ty == Ty::ClassDesc {
            let word = self.class_desc_word(lhs_v, lhs_ty, *cur);
            let (zero, _) = self.emit(*cur, Ty::Int, InstKind::ConstInt(0));
            let (is_null, _) = self.emit(
                *cur,
                Ty::Bool,
                InstKind::BinOp {
                    op: BinOp::Eq,
                    lhs: word,
                    rhs: zero,
                },
            );
            let pre_block = *cur;
            let null_block = self.new_block();
            let value_block = self.new_block();
            let merge_block = self.new_block();
            let null_edge = self.ids.next_edge(rhs.span);
            let value_edge = self.ids.next_edge(lhs.span);
            self.seal(
                pre_block,
                Terminator::Branch {
                    cond: is_null,
                    then_block: null_block,
                    then_edge: null_edge,
                    else_block: value_block,
                    else_edge: value_edge,
                },
            );
            let value_v = self.coerce(value_block, lhs_v, lhs_ty, result_repr, env);
            self.seal(value_block, Terminator::Jump(merge_block));

            let mut null_env = self.fork_env(env);
            let mut rhs_cur = null_block;
            let (rv, rty) = self.lower_expr(rhs, Some(result_repr), &mut null_env, &mut rhs_cur);
            if rty.is_refcounted() && self.sole_operand_borrowed(rhs) {
                self.emit_retain(rhs_cur, rv);
            }
            let null_v = self.coerce(rhs_cur, rv, rty, result_repr, &mut null_env);
            self.seal(rhs_cur, Terminator::Jump(merge_block));
            let pre_env = std::mem::take(env);
            self.merge_into(
                merge_block,
                vec![(value_block, pre_env), (rhs_cur, null_env)],
                &Env::default(),
                env,
            );
            let (value, _) = self.emit(
                merge_block,
                result_repr,
                InstKind::Phi {
                    incoming: vec![(value_block, value_v), (rhs_cur, null_v)],
                },
            );
            *cur = merge_block;
            return (value, result_repr);
        }
        if lhs_ty != Ty::Tagged {
            if lhs_ty == Ty::Null {
                let mut rhs_cur = *cur;
                let (rv, rty) = self.lower_expr(rhs, Some(result_repr), env, &mut rhs_cur);
                if rty.is_refcounted() && self.sole_operand_borrowed(rhs) {
                    self.emit_retain(rhs_cur, rv);
                }
                let rv = self.coerce(rhs_cur, rv, rty, result_repr, env);
                *cur = rhs_cur;
                return (rv, result_repr);
            }
            if lhs_ty.is_refcounted() && lhs_is_alias {
                self.emit_retain(*cur, lhs_v);
            }
            let v = self.coerce(*cur, lhs_v, lhs_ty, result_repr, env);
            return (v, result_repr);
        }

        let is_null = self
            .emit(*cur, Ty::Bool, InstKind::IsNull { operand: lhs_v })
            .0;
        let pre_block = *cur;
        let null_block = self.new_block();
        let value_block = self.new_block();
        let merge_block = self.new_block();
        let null_edge = self.ids.next_edge(rhs.span);
        let value_edge = self.ids.next_edge(lhs.span);
        self.seal(
            pre_block,
            Terminator::Branch {
                cond: is_null,
                then_block: null_block,
                then_edge: null_edge,
                else_block: value_block,
                else_edge: value_edge,
            },
        );

        let untagged = self
            .emit(
                value_block,
                non_null_repr,
                InstKind::Untag { operand: lhs_v },
            )
            .0;
        if non_null_repr.is_refcounted() && lhs_is_alias {
            self.emit_retain(value_block, untagged);
        }
        let value_v = self.coerce(value_block, untagged, non_null_repr, result_repr, env);
        self.seal(value_block, Terminator::Jump(merge_block));

        // The default runs only on the `null` edge, so it rebinds into its own
        // copy — `$a ?? $x++` — and the two edges meet at `Self::merge_envs`.
        let mut null_env = self.fork_env(env);
        let mut rhs_cur = null_block;
        let (rv, rty) = self.lower_expr(rhs, Some(result_repr), &mut null_env, &mut rhs_cur);
        if rty.is_refcounted() && self.sole_operand_borrowed(rhs) {
            self.emit_retain(rhs_cur, rv);
        }
        let null_v = self.coerce(rhs_cur, rv, rty, result_repr, &mut null_env);
        self.seal(rhs_cur, Terminator::Jump(merge_block));
        let pre_env = std::mem::take(env);
        self.merge_into(
            merge_block,
            vec![(value_block, pre_env), (rhs_cur, null_env)],
            &Env::default(),
            env,
        );

        let (value, _) = self.emit(
            merge_block,
            result_repr,
            InstKind::Phi {
                incoming: vec![(value_block, value_v), (rhs_cur, null_v)],
            },
        );
        *cur = merge_block;
        (value, result_repr)
    }
    /// `isset($a, $b, …)` — `rule:classes/unset-is-refused-on-a-property`: each operand is `!= null`, and the
    /// list is their conjunction, evaluated left to right and **short-circuit**
    /// exactly as PHP's is. That is observable rather than an optimisation:
    /// `isset($a, $b[$i++])` leaves `$i` alone when `$a` is `null`, so the
    /// tail is lowered on one edge only, in the same branch/merge shape
    /// [`Self::lower_and`] uses, and the recursion is over the tail rather
    /// than a fold so a three-operand `isset` short-circuits at either point.
    ///
    /// No operand can *throw* on absence: `nvs_types::expr::presence` marks
    /// every subscript level under an `isset` in `Env::coalesce_guarded`, the
    /// same set `??` fills, so `rule:types/absent-storage-is-never-a-zero-value`'s throw is off for exactly
    /// the reads this construct exists to ask about.
    pub(crate) fn lower_isset(
        &mut self,
        operands: &[Expr],
        env: &mut Env,
        cur: &mut BlockId,
    ) -> ValueId {
        let (first, rest) = operands
            .split_first()
            .expect("nvs-ir: `nvs_syntax`'s `parse_isset` always parses at least one operand");
        let first_v = self.lower_isset_operand(first, env, cur);
        if rest.is_empty() {
            return first_v;
        }
        let first_end = *cur;
        let short_v = self.emit(first_end, Ty::Bool, InstKind::ConstBool(false)).0;

        let rest_block = self.new_block();
        let merge_block = self.new_block();
        let rest_edge = self.ids.next_edge(rest[0].span);
        let short_edge = self.ids.next_edge(first.span);
        self.seal(
            first_end,
            Terminator::Branch {
                cond: first_v,
                then_block: rest_block,
                then_edge: rest_edge,
                else_block: merge_block,
                else_edge: short_edge,
            },
        );

        // The tail runs on one edge only, so it rebinds into its own copy and
        // the two edges are reconciled at the merge — [`Self::lower_and`]'s own
        // rule, and what `isset($a, $b[$i++])` needs to write `$i` exactly
        // where PHP writes it.
        let mut rest_env = self.fork_env(env);
        let mut rest_cur = rest_block;
        let rest_v = self.lower_isset(rest, &mut rest_env, &mut rest_cur);
        let rest_end = rest_cur;
        self.seal(rest_end, Terminator::Jump(merge_block));
        let pre_env = std::mem::take(env);
        self.merge_into(
            merge_block,
            vec![(first_end, pre_env), (rest_end, rest_env)],
            &Env::default(),
            env,
        );

        let (result, _) = self.emit(
            merge_block,
            Ty::Bool,
            InstKind::Phi {
                incoming: vec![(first_end, short_v), (rest_end, rest_v)],
            },
        );
        *cur = merge_block;
        result
    }
    /// One `isset` operand's own answer: `!= null`, decided by the operand's
    /// *representation* wherever that already settles it.
    ///
    /// Only a [`Ty::Tagged`] operand can hold `null` at run time, so every
    /// other one is a constant — `true` for a value that exists by its own
    /// declaration (`rule:classes/definite-property-initialization` makes a declared property definitely initialised,
    /// `rule:types/declaration` a local), `false` for the literal `null`'s own
    /// [`Ty::Null`]. That is the same short-circuit on representation
    /// [`Self::lower_coalesce`] takes, and it is why `isset` costs nothing at
    /// all on a non-nullable operand.
    fn lower_isset_operand(&mut self, operand: &Expr, env: &mut Env, cur: &mut BlockId) -> ValueId {
        let (v, ty) = self.lower_expr(operand, None, env, cur);
        let present = match ty {
            Ty::Null => self.emit(*cur, Ty::Bool, InstKind::ConstBool(false)).0,
            // `rule:types/class-reference`'s `?class<T>` — the one non-tagged representation
            // the paragraph above is not the whole rule for. See
            // [`Ty::ClassDesc`]; the test is the word against zero, and a
            // non-nullable `class<T>` takes it too and always answers `true`.
            Ty::ClassDesc => {
                let word = self.class_desc_word(v, ty, *cur);
                let (zero, _) = self.emit(*cur, Ty::Int, InstKind::ConstInt(0));
                self.emit(
                    *cur,
                    Ty::Bool,
                    InstKind::BinOp {
                        op: BinOp::NotEq,
                        lhs: word,
                        rhs: zero,
                    },
                )
                .0
            }
            Ty::Tagged => {
                let is_null = self.emit(*cur, Ty::Bool, InstKind::IsNull { operand: v }).0;
                self.emit(
                    *cur,
                    Ty::Bool,
                    InstKind::UnOp {
                        op: UnOp::Not,
                        operand: is_null,
                    },
                )
                .0
            }
            _ => self.emit(*cur, Ty::Bool, InstKind::ConstBool(true)).0,
        };
        // The operand is only read, so a fresh one nothing else owns — an
        // element read off a temporary, a `get` hook's return — is released
        // once the test has read it. Same rule [`Self::lower_type_test`]
        // applies to its own subject, and the answer being a [`Ty::Bool`] is
        // what makes "right after" safe.
        if !self.sole_operand_borrowed(operand) && ty.is_refcounted() {
            self.emit_release(*cur, v);
        }
        present
    }
    /// `cond ? then : else` (`then` is `None` for elvis, `cond ?: else`) —
    /// [`Self::lower_if`]'s branch/merge shape again, this time joining the
    /// expression's own value via a [`InstKind::Phi`] rather than merging
    /// named locals.
    ///
    /// `cond` is converted through [`Self::truthy_convert`] directly, not
    /// [`Self::lower_truthy_cond`]/[`Self::truthy_value`]: elvis's truthy
    /// path reuses `cond`'s own value (PHP evaluates a `?:` condition exactly
    /// once), so releasing it as part of the truthy test — the usual rule
    /// every other truthy-tested position wants — would use-after-free that
    /// reuse. Instead: a refcounted, non-aliasing `cond` is released once
    /// `then` is given (nothing left to reuse it for), or retained once more
    /// when `then` is omitted and `cond` *is* an aliasing read (its value is
    /// about to gain a second, independent owner — the ternary's own
    /// result) — the same [`is_aliasing_read`]-keyed retain
    /// [`Self::bind_local`]/[`Self::lower_call_args`] already apply at their
    /// own ownership-transfer boundaries. A fresh, non-aliasing `cond`
    /// reused by elvis already has exactly one owner, which becomes the
    /// ternary's result on the truthy edge. The falsy edge has no use for it,
    /// so it is released there before `else` runs.
    ///
    /// The same retain question applies to every `then`/`else` branch, not
    /// just elvis's reused `cond`: every consumer of this method's own result
    /// ([`Self::bind_local`], `return`) treats it as an ordinary fresh value —
    /// [`is_aliasing_read`] never lists [`nvs_syntax::ast::ExprKind::Ternary`]
    /// — so this method has to guarantee that itself. A branch whose own
    /// expression [`is_aliasing_read`] (a bare variable, a compile-time-known
    /// property or array-element read) is retained right there, converting a
    /// still-slot-owned reference into the ternary's own independent one,
    /// exactly like [`Self::lower_interpolated_parts`]' own "single-part
    /// alias" case; a branch that's already fresh (a literal, `new`, a call
    /// result, or a nested `&&`/`||`/`!`/ternary — the last already guarantees
    /// its own freshness by this same rule) needs no retain, since ownership
    /// just transfers.
    ///
    /// Two branches that lower to two different representations join at
    /// [`Ty::Tagged`], which is what the checker's own union of their static
    /// types already erases to — see [`Self::join_representations`], which
    /// performs it, for why that is an erasure rather than a promotion.
    ///
    /// Each arm is lowered under `expected`, the whole expression's own
    /// expected type, because the checker infers each arm under it
    /// (`nvs_types::expr::infer`'s `Ternary` arm). A number literal arm is
    /// placed there: `uint $u = $c ? 1 : 2;` checks both arms as `uint`, so
    /// both lower as [`Ty::Uint`] and join at it.
    ///
    /// # Panics
    ///
    /// See [`Self::truthy_convert`]'s own panic doc for `cond`'s restriction.
    pub(crate) fn lower_ternary(
        &mut self,
        cond: &Expr,
        then: Option<&Expr>,
        else_: &Expr,
        expected: Option<Ty>,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let (cond_v, cond_ty) = self.lower_expr(cond, None, env, cur);
        let cond_is_alias = self.sole_operand_borrowed(cond);
        let truthy_v = self.truthy_convert(cond_v, cond_ty, *cur, env);
        let pre_block = *cur;
        if then.is_some() && cond_ty.is_refcounted() && !cond_is_alias {
            self.emit_release(pre_block, cond_v);
        }

        let then_block = self.new_block();
        let else_block = self.new_block();
        let merge_block = self.new_block();
        let then_edge = self.ids.next_edge(then.map_or(cond.span, |t| t.span));
        let else_edge = self.ids.next_edge(else_.span);
        self.seal(
            pre_block,
            Terminator::Branch {
                cond: truthy_v,
                then_block,
                then_edge,
                else_block,
                else_edge,
            },
        );

        // Each branch rebinds into its own copy — `$c ? $x++ : $y` writes `$x`
        // on one edge only — and the two are reconciled at the merge below by
        // the same `Self::merge_envs` an `if` uses. See `Self::branch_env`.
        let mut then_env = self.fork_env(env);
        let (then_v, then_ty, then_end) = match then {
            Some(then_expr) => {
                let mut then_cur = then_block;
                let (v, ty) = self.lower_expr(then_expr, expected, &mut then_env, &mut then_cur);
                if ty.is_refcounted() && self.sole_operand_borrowed(then_expr) {
                    self.emit_retain(then_cur, v);
                }
                (v, ty, then_cur)
            }
            None => {
                if cond_ty.is_refcounted() && cond_is_alias {
                    self.emit_retain(then_block, cond_v);
                }
                (cond_v, cond_ty, then_block)
            }
        };

        let mut else_env = self.fork_env(env);
        let mut else_cur = else_block;
        if then.is_none() && cond_ty.is_refcounted() && !cond_is_alias {
            self.emit_release(else_cur, cond_v);
        }
        let (else_v, else_ty) = self.lower_expr(else_, expected, &mut else_env, &mut else_cur);
        if else_ty.is_refcounted() && self.sole_operand_borrowed(else_) {
            self.emit_retain(else_cur, else_v);
        }

        // Neither branch is sealed until both have been lowered: the
        // representation they join at is not known until the second one has a
        // type, and the instruction that widens a branch into it belongs in
        // that branch's own block, ahead of its jump.
        let mut branches = [(then_end, then_v, then_ty), (else_cur, else_v, else_ty)];
        let ty = self.join_representations(&mut branches, env);
        self.seal(then_end, Terminator::Jump(merge_block));
        self.seal(else_cur, Terminator::Jump(merge_block));
        self.merge_into(
            merge_block,
            vec![(then_end, then_env), (else_cur, else_env)],
            &Env::default(),
            env,
        );

        let (result, _) = self.emit(
            merge_block,
            ty,
            InstKind::Phi {
                incoming: branches.iter().map(|&(b, v, _)| (b, v)).collect(),
            },
        );
        *cur = merge_block;
        (result, ty)
    }
    /// The one representation a value-producing join — a ternary's two
    /// branches, a `match`'s arms — hands to its [`InstKind::Phi`], with
    /// every branch widened into it in its own block.
    ///
    /// Branches that already share a representation cost nothing: no
    /// instruction is emitted and the representation is returned unchanged.
    /// A mismatched set joins at [`Ty::Tagged`], and that is not a choice
    /// made here — the checker has already typed the whole expression as the
    /// *union* of its branches (`nvs_types::expr::check_expr`'s `Ternary` arm
    /// interns one), and `erase_checked_ty` erases a union whose members do
    /// not share a representation to exactly [`Ty::Tagged`]. This performs
    /// that erasure rather than inventing a type the rest of the crate would
    /// then disagree with.
    ///
    /// So it deliberately does **not** reach for [`Self::widen_to_float`].
    /// `rule:types/arithmetic`'s promotion rows belong to an *operator*, whose result
    /// type that table fixes outright, and `rule:types/implicit-widening`'s `int`/`uint` →
    /// `float` widening happens at a **`float` position** — a binding, a
    /// parameter, a `return`. A branch of a ternary is neither, so
    /// `$c ? 1 : 2.5` keeps PHP's answer on its truthy path (an `int`, not
    /// `1.0`), and `float $x = $c ? 1 : 2.5;` widens exactly once, at the
    /// binding, through [`Self::coerce`]'s own `(Ty::Tagged, Ty::Float)` row.
    /// That is the same line integer `/` already draws: widen where the
    /// declared type is, never at the expression that produced the union.
    ///
    /// Ownership is unchanged in either direction. [`InstKind::Tag`]
    /// transfers its operand's reference to its result, so a branch that
    /// retained an aliasing read still owns exactly one afterwards, and a
    /// tagged non-refcounted payload is a no-op for the runtime's own
    /// tag-dispatched release.
    ///
    /// An empty set has no value and so no representation; every caller
    /// refuses that shape before it reaches here — a ternary always has two
    /// branches, an arm-less `match` is refused in [`Self::lower_match`], and
    /// a `catch` expression's guard is a branch of its own whatever its arms
    /// do ([`Self::lower_catch`]).
    pub(crate) fn join_representations(
        &mut self,
        branches: &mut [(BlockId, ValueId, Ty)],
        env: &mut Env,
    ) -> Ty {
        let Some(&(_, _, first)) = branches.first() else {
            return Ty::Void;
        };
        if branches.iter().all(|&(_, _, ty)| ty == first) {
            return first;
        }
        for branch in branches.iter_mut() {
            branch.1 = self.coerce(branch.0, branch.1, branch.2, Ty::Tagged, env);
            branch.2 = Ty::Tagged;
        }
        Ty::Tagged
    }
    /// `match (subject) { a, b => x, default => y }` — [`Self::lower_switch`]'s
    /// equality chain producing a **value** instead of running statements.
    ///
    /// What it shares with `switch`: one evaluation of the subject, one
    /// [`BinOp::Eq`] per label in source order, and `default` as the chain's
    /// fall-off wherever it is written. What is its own:
    ///
    /// * **An arm is an expression, and the arms join in a phi**, the way
    ///   [`Self::lower_ternary`]'s two branches do — including its retain
    ///   rule, since every consumer of this method's result treats it as an
    ///   ordinary fresh value: an arm body that [`is_aliasing_read`]s a slot
    ///   is retained right there, one that is already fresh is not.
    /// * **There is no fallthrough**, so each arm body block is entered only
    ///   from its own labels and leaves straight for the merge.
    /// * **No arm matching throws.** PHP raises `UnhandledMatchError`;
    ///   `nvs_hir::errors`' tree is closed and has no such entry, so this
    ///   raises the entry that already means "a bug in the program",
    ///   `LogicError`. The message names
    ///   the construct rather than the unmatched value: rendering an arbitrary
    ///   subject would need the `Stringable`/`mixed` rendering this crate does
    ///   not have, and the carrier `Self::throw_source` hands the raise already
    ///   puts the file and line on the exception.
    ///
    /// The subject's reference is not parked in the [`Env`] the way
    /// [`Self::lower_switch`] parks its own — an expression has no name to
    /// park it under. Instead a *fresh* subject (one no slot owns) is
    /// released at the top of every block the chain can leave for:
    /// each arm body and the throw block. Those are disjoint paths, so the
    /// release runs exactly once.
    ///
    /// Two arms whose bodies lower to different representations join at
    /// [`Ty::Tagged`], [`Self::lower_ternary`]'s rule applied to N branches
    /// rather than two — [`Self::join_representations`] owns it.
    ///
    /// Every comparison in the chain is [`Self::emit_equality`], the one
    /// equality lowering a written `==` over the same pair takes
    /// (`rule:expressions/switch-match-equality`). So a subject whose static
    /// type names no representation of its own — a `mixed`, a union — compares
    /// through [`Helper::Identical`], where the tags decide it at run time,
    /// and a label at a representation the subject does not share takes that
    /// pair's own row. The label is unchanged by either, being written at its
    /// own representation whatever the subject's is.
    ///
    /// An **enum** subject goes the other way and is compared one
    /// representation *down*, on the integer `rule:enums/no-class-machinery` makes its cases:
    /// [`Self::reinterpret_enum_to_backing`] relabels the subject once above
    /// the chain and each label as it is lowered, exactly as
    /// [`Self::lower_binary`] relabels a written `==` between two cases and
    /// `Self::lower_single_value_membership` `rule:types/single-value-types`'s chain — `nvs-codegen`'s
    /// `BinOp` table is `Ty::Int`/`Ty::Uint`/`Ty::Bool` and carries no
    /// `Ty::Enum` row at all. The relabelling is free (no machine instruction)
    /// and feeds the comparisons alone: the subject's own value is what the
    /// arm-entry release reads, and a label still lowers at the subject's
    /// *declared* representation so that `Mode::Read` resolves as the case it
    /// names.
    ///
    /// # Panics
    ///
    /// Panics — as an engine invariant, not a refusal — for a `match` with no
    /// arms at all, which `nvs_types` refuses as `E0476` before this crate
    /// ever sees it. A pair no single value inhabits is
    /// [`Self::emit_equality`]'s `E0466` guard instead, the checker having
    /// refused it at the arm that wrote it.
    ///
    /// `covers` is the checker's verdict that the labels name every value the
    /// subject can have (`rule:expressions/a-match-over-an-enum-covers-every-case`).
    /// Then the last label is not compared: it is the only value left, so the
    /// chain ends in a jump to its arm, and no fallback throw is lowered.
    pub(crate) fn lower_match(
        &mut self,
        subject: &Expr,
        arms: &[MatchArm],
        covers: bool,
        expected: Option<Ty>,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        assert!(
            !arms.is_empty(),
            "an arm-less `match` reached lowering — this is a bug in nvs-types, whose \
             `E0476` refuses one where it is written precisely so that this crate never \
             has to invent a value for a merge phi with no incoming edge"
        );
        self.shield_literal(subject);
        let (subj_v, subj_ty) = self.lower_expr(subject, None, env, cur);
        // A fresh subject is this expression's to free; an aliasing one stays
        // the slot's, exactly the split `Self::lower_ternary` applies to its
        // own reused condition. A label can replace the slot a borrowed subject
        // was read from, so `Self::hold_borrowed` judges it against every
        // label, and a held subject is owed like a fresh one.
        let labels: Vec<&Expr> = arms
            .iter()
            .filter_map(|arm| arm.conditions.as_ref())
            .flatten()
            .collect();
        let site = OperandSite::MatchSubject;
        let owed = subj_ty.is_refcounted()
            && self.borrowed_operand(site, subject, (subj_v, subj_ty), (&labels).into(), *cur)
                != OperandOwner::Slot;
        // It is in flight for the whole label chain, and every comparison in
        // that chain can throw — a label is an arbitrary expression, and a
        // tagged pair goes through the fallible `Helper::Identical`. So it
        // rides `Self::owned_temporaries` until the chain is behind us, which
        // is what makes a throw out of a label drop it. The releases below are
        // *not* replaced by that: the subject has one exit per arm plus the
        // no-arm throw, and the stack releases at one point, so the staging
        // ends with a `forget` and each exit keeps releasing by hand.
        let subject_mark = self.temporaries_mark();
        if owed {
            self.own_temporary(subj_v);
        }
        // An enum subject is compared one representation down, on the integer
        // its cases *are* — the free `Reinterpret` of `rule:types/conversion` row 1,
        // which `Self::lower_binary` already makes for a written `==` between
        // two cases and `Self::lower_single_value_membership` for `rule:types/single-value-types`'s
        // chain, `nvs-codegen`'s `BinOp` table carrying no `Ty::Enum` row.
        // It is made once, above the chain, and feeds the comparisons alone:
        // `subj_v` stays the value the release below reads, and each label
        // still lowers at the subject's *declared* representation so that
        // `Mode::Read` resolves as the case it names.
        let label_expect = subj_ty;
        let (cmp_subj_v, cmp_subj_ty) = self.reinterpret_enum_to_backing(subj_v, subj_ty, cur);

        let arm_blocks: Vec<BlockId> = arms.iter().map(|_| self.new_block()).collect();
        let merge_block = self.new_block();
        let default_index = arms.iter().position(|a| a.conditions.is_none());

        // The env each arm body is entered with is the label chain's as of the
        // label that jumped there — the same bookkeeping `Self::lower_switch`
        // keeps, and needed for the same reason: a label or an arm body may
        // rebind a local (`match ($x) { 1 => $c++, default => 0 }`).
        let pre_env = self.fork_env(env);
        let mut entry_edges: Vec<Vec<(BlockId, Env)>> = vec![Vec::new(); arms.len()];
        let mut test_cur = *cur;
        let last_label = arms
            .iter()
            .rposition(|a| a.conditions.as_ref().is_some_and(|c| !c.is_empty()))
            .filter(|_| covers && default_index.is_none());
        let mut chain_ended = false;
        for (i, arm) in arms.iter().enumerate() {
            let Some(conditions) = &arm.conditions else {
                continue;
            };
            for (j, cond) in conditions.iter().enumerate() {
                if last_label == Some(i) && j + 1 == conditions.len() {
                    // Every other value was compared above, so this label is
                    // the subject's value: a case is a constant, and its arm is
                    // entered with no comparison.
                    self.seal(test_cur, Terminator::Jump(arm_blocks[i]));
                    entry_edges[i].push((test_cur, self.fork_env(env)));
                    chain_ended = true;
                    break;
                }
                // The label is in flight for its own comparison, which is the
                // one thing that can throw between building it and releasing
                // it — the subject's case exactly, one value along.
                let label_mark = self.temporaries_mark();
                let (cond_v, cond_ty) =
                    self.lower_expr(cond, Some(label_expect), env, &mut test_cur);
                if cond_ty.is_refcounted() && !self.sole_operand_borrowed(cond) {
                    self.own_temporary(cond_v);
                }
                // The label takes the subject's own move, for the subject's
                // own reason. `cond_v` is what the release below reads, so
                // only the comparison sees the relabelled pair.
                let (cmp_cond_v, cmp_cond_ty) =
                    self.reinterpret_enum_to_backing(cond_v, cond_ty, &mut test_cur);
                // An arm is the one comparison the language has, written
                // without the operator
                // (`rule:expressions/switch-match-equality`), so it is the
                // lowering a written `==` over the pair takes:
                // `rule:expressions/mixed-equality`'s runtime row where either
                // side's representation is a tag, and the pair's own row where
                // the arm is written at a representation the subject does not
                // share. An arm is written at its own representation whatever
                // the subject's is — a digit run beside a `mixed` is still a
                // `ConstInt` — and needs no widening to get there,
                // `nvs-codegen`'s helper convention storing every argument as a
                // 16-byte tagged `Value` already.
                let eq_v = self.emit_equality(
                    BinaryOp::Eq,
                    (cmp_subj_v, cmp_subj_ty),
                    (cmp_cond_v, cmp_cond_ty),
                    cond.span,
                    env,
                    &mut test_cur,
                );
                self.forget_temporaries_since(label_mark);
                if cond_ty.is_refcounted() && !self.sole_operand_borrowed(cond) {
                    self.emit_release(test_cur, cond_v);
                }
                let next = self.new_block();
                let hit_edge = self.ids.next_edge(arm.span);
                let miss_edge = self.ids.next_edge(cond.span);
                self.seal(
                    test_cur,
                    Terminator::Branch {
                        cond: eq_v,
                        then_block: arm_blocks[i],
                        then_edge: hit_edge,
                        else_block: next,
                        else_edge: miss_edge,
                    },
                );
                entry_edges[i].push((test_cur, self.fork_env(env)));
                test_cur = next;
            }
        }
        // Past every comparison, so the subject is back to being accounted for
        // by hand: each arm entry and the no-arm throw below release it, and a
        // stack entry surviving into either would release it twice.
        self.forget_temporaries_since(subject_mark);
        match default_index {
            _ if chain_ended => {}
            Some(i) => {
                self.seal(test_cur, Terminator::Jump(arm_blocks[i]));
                entry_edges[i].push((test_cur, self.fork_env(env)));
            }
            None => {
                if owed {
                    self.emit_release(test_cur, subj_v);
                }
                let (message, _) = self.emit(
                    test_cur,
                    Ty::Str,
                    InstKind::ConstStr("no `match` arm matched the subject".to_owned()),
                );
                // Argument 2 is the `{previous}` bag, flattened: this throw
                // chains to nothing, so it is the option's own `null` default,
                // widened into the `Ty::Tagged` slot the option's
                // `Throwable|null` erases to. `lower_call_args` does the same
                // for a written `new`; this site builds the list by hand and
                // so has to say it.
                let (absent, _) = self.emit(test_cur, Ty::Null, InstKind::ConstNull);
                let absent = self.coerce(test_cur, absent, Ty::Null, Ty::Tagged, env);
                let (exception, _) = self.emit_fallible(
                    test_cur,
                    Ty::Object,
                    InstKind::New {
                        class: "LogicError".into(),
                        ctor: Some(THROWABLE_CTOR.into()),
                        args: crate::ir::Args::from([message, absent]),
                    },
                    env,
                );
                let source = self.throw_source(test_cur);
                let landing = self.landing_block(env);
                self.seal(
                    test_cur,
                    Terminator::Throw {
                        value: exception,
                        source,
                        landing,
                    },
                );
            }
        }

        let mut branches: Vec<(BlockId, ValueId, Ty)> = Vec::with_capacity(arms.len());
        let mut arm_envs: Vec<(BlockId, Env)> = Vec::with_capacity(arms.len());
        for (i, arm) in arms.iter().enumerate() {
            let mut arm_cur = arm_blocks[i];
            let mut arm_env =
                self.merge_envs(arm_cur, std::mem::take(&mut entry_edges[i]), &pre_env);
            if owed {
                self.emit_release(arm_cur, subj_v);
            }
            let (v, ty) = self.lower_expr(&arm.body, expected, &mut arm_env, &mut arm_cur);
            if ty.is_refcounted() && self.sole_operand_borrowed(&arm.body) {
                self.emit_retain(arm_cur, v);
            }
            branches.push((arm_cur, v, ty));
            arm_envs.push((arm_cur, arm_env));
        }
        // No arm is sealed inside the loop above: an arm that has to widen
        // into the representation the whole `match` joins at needs the
        // widening in its own block, and which representation that is is not
        // known until the last arm has a type. `Self::join_representations`
        // owns the rule, and it is the ternary's rule exactly — a `match` is
        // a ternary with more than two branches.
        let ty = self.join_representations(&mut branches, env);
        for &(block, _, _) in &branches {
            self.seal(block, Terminator::Jump(merge_block));
        }
        self.merge_into(merge_block, arm_envs, &pre_env, env);
        let (result, _) = self.emit(
            merge_block,
            ty,
            InstKind::Phi {
                incoming: branches.iter().map(|&(b, v, _)| (b, v)).collect(),
            },
        );
        *cur = merge_block;
        (result, ty)
    }
    /// Lowers `ExprKind::Interpolated`'s parts into the single [`Ty::Str`]
    /// value they denote — one n-ary [`InstKind::Concat`] over every piece,
    /// reusing [`Self::concat_operand`] per `StringPart::Expr` piece exactly
    /// the way `.`-concatenation's own arm does (a
    /// `Stringable`-object piece hits the identical "needs a resolved
    /// `toString`" panic that method's own doc comment already names as a
    /// shared, not-yet-lowerable case — this is not primarily a new gap, just
    /// the same one reached from a second syntax). A `StringPart::Text` piece
    /// cooks straight to a fresh [`InstKind::ConstStr`] via
    /// [`nvs_types::string_lit::cook_double_quoted_text`] — the same routine
    /// [`cook_str_literal`] delegates to for a plain double-quoted `Str`,
    /// since a `Text` run's escape grammar is identical either way (see that
    /// function's own doc comment) — unless `whole_span` opens with `<<<`
    /// (a heredoc; never a nowdoc, see this function's caller), in which
    /// case each `Text` run first goes through
    /// [`nvs_types::string_lit::dedent_heredoc_run`] against the one
    /// [`nvs_types::string_lit::heredoc_shape`] computed for the whole
    /// literal, exactly the way [`cook_heredoc_str`] dedents a `Str`-collapsed
    /// heredoc's own single run — `body_start` is true only for `parts`'
    /// own first entry, and `is_last_run` only for the last `StringPart::Text`
    /// entry (never an `Expr`: the body always ends in literal text, at
    /// minimum the one newline before the closing marker).
    ///
    /// The one shape a written-out `.` expression wouldn't otherwise force
    /// into the open: an `Interpolated` with exactly one part that is itself an
    /// aliasing read (`"$x"` alone, no literal text around it and nothing
    /// else to concatenate against) never emits an `InstKind::Concat` at
    /// all, so nothing along the way copies `$x`'s value into a fresh
    /// buffer. Returning `$x`'s own `ValueId` unchanged would hand the
    /// caller a second durable owner of a slot's existing storage with no
    /// retain behind it — exactly the free-turns-into-a-dangling-reference
    /// bug [`Self::bind_local`]'s own retain-on-aliasing-source rule exists
    /// to avoid. `is_aliasing_read` deliberately does not list
    /// `ExprKind::Interpolated` at all (mirroring `ExprKind::Binary { op:
    /// Concat, .. }`, which never lists it either, since two or more parts
    /// always produce a real `Concat`'s fresh buffer) — so this function,
    /// not `Self::bind_local`, is the one place that single-part degenerate
    /// case has to convert a borrowed reference into an owned one, by
    /// retaining it directly before handing it back as though it were as
    /// fresh as every other shape this function can return.
    pub(crate) fn lower_interpolated_parts(
        &mut self,
        parts: &[StringPart],
        whole_span: nvs_diagnostics::Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let mark = self.temporaries_mark();
        let joined = parts.len() > 1;
        let (pieces, leading) = self.interpolated_pieces(parts, whole_span, joined, env, cur);
        self.join_pieces(&pieces, mark, leading, *cur)
    }

    /// The pieces of an interpolated string, in order, before any join.
    ///
    /// Each piece is a part and whether nothing is staged for it, as
    /// [`Self::join_pieces`] takes them. Every fresh piece is staged on
    /// [`Self::owned_temporaries`], and `leading` is the mark before the
    /// first piece when that piece is fresh. When `joined`, an `int` or `uint`
    /// hole is a number part, which writes its digits with no string between.
    /// [`Self::lower_interpolated_parts`] joins the pieces, and an append
    /// writes them into its target (`Self::append_parts`).
    pub(crate) fn interpolated_pieces(
        &mut self,
        parts: &[StringPart],
        whole_span: nvs_diagnostics::Span,
        joined: bool,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (Vec<(ConcatPart, bool)>, Option<usize>) {
        assert!(
            !parts.is_empty(),
            "nvs-syntax's collapse_string_parts only ever produces ExprKind::Interpolated for a \
             non-empty parts vec"
        );
        let is_heredoc = span_text(self.src, whole_span).starts_with("<<<");
        // A hole is read by the join after the last one, so each is judged
        // against the holes that follow it.
        let indent = if is_heredoc {
            nvs_types::string_lit::heredoc_shape(self.src, whole_span)
                .0
                .indent
        } else {
            String::new()
        };
        let last_text_idx = is_heredoc
            .then(|| parts.iter().rposition(|p| matches!(p, StringPart::Text(_))))
            .flatten();
        // Every piece is in flight for as long as the pieces after it are
        // still being lowered — and one of those can be a call that throws. So
        // each lives on [`Self::owned_temporaries`], and only the finished
        // string leaves it ([`Self::forget_temporaries_since`]).
        let mut pieces: Vec<(ConcatPart, bool)> = Vec::with_capacity(parts.len());
        let mut leading = None;
        for (i, part) in parts.iter().enumerate() {
            let piece = match part {
                StringPart::Text(span) => {
                    let s = if is_heredoc {
                        let mut issues = Vec::new(); // discarded: nvs_types::check_program already reported these
                        let dedented = nvs_types::string_lit::dedent_heredoc_run(
                            self.src,
                            &indent,
                            *span,
                            i == 0,
                            Some(i) == last_text_idx,
                            &mut issues,
                        );
                        nvs_types::string_lit::cook_double_quoted_text_str(&dedented, *span).0
                    } else {
                        nvs_types::string_lit::cook_double_quoted_text(self.src, *span).0
                    };
                    let (v, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr(s));
                    (ConcatPart::str(v), false)
                }
                StringPart::Expr(e) => {
                    let later = Self::later_holes(parts, i + 1);
                    let earlier = (&mut pieces[..], &mut leading);
                    self.interpolated_hole(e, joined, later, earlier, env, cur)
                }
            };
            if !piece.1 {
                if pieces.is_empty() {
                    leading = Some(self.temporaries_mark());
                }
                self.own_temporary(piece.0.value);
            }
            pieces.push(piece);
        }
        (pieces, leading)
    }

    /// One hole of an interpolated string, as a piece of its join, and whether
    /// nothing is left for this frame to release once the join has read it.
    ///
    /// An `int` hole is a [`PartKind::Int`] piece when `joined`, and a `uint`
    /// hole a [`PartKind::Uint`] piece, so the join writes its digits into the
    /// result and no string of digits is made. A hole alone in its string is
    /// not joined, so it converts as every other hole does, through
    /// [`Self::convert_operand`].
    ///
    /// `later` is the holes after this one. A borrowed hole one of them can
    /// free is held ([`Self::hold_borrowed`]) and reported as fresh.
    /// `earlier` is the pieces before this one and the join's leading slot. A
    /// conversion that can call a `toString` holds them first
    /// ([`Self::hold_earlier_pieces`]).
    fn interpolated_hole(
        &mut self,
        e: &Expr,
        joined: bool,
        later: Later<'_>,
        (earlier, leading): (&mut [(ConcatPart, bool)], &mut Option<usize>),
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ConcatPart, bool) {
        let (v, ty) = self.lower_expr(e, None, env, cur);
        if self.conversion_runs_code(e, ty) {
            self.hold_earlier_pieces(earlier, leading, *cur);
        }
        if let Some(part) = Self::number_part(joined, v, ty) {
            return (part, true);
        }
        let (text, aliasing) = self.convert_operand(e, v, ty, env, cur);
        let aliasing =
            aliasing && self.hold_borrowed(OperandSite::StringHole, e, text, later, *cur);
        (ConcatPart::str(text), aliasing)
    }

    /// `v` as a number part, when `joined` and `ty` is `int` or `uint`. The
    /// join or the append writes its digits, so no string of digits is made.
    fn number_part(joined: bool, v: ValueId, ty: Ty) -> Option<ConcatPart> {
        let kind = match ty {
            Ty::Int => PartKind::Int,
            Ty::Uint => PartKind::Uint,
            _ => return None,
        };
        joined.then_some(ConcatPart { kind, value: v })
    }

    /// Joins the pieces [`Self::lower_interpolated_parts`] and
    /// [`Self::lower_format_pieces`] lowered into one fresh `string`.
    ///
    /// Each piece is a part and whether nothing is staged for it: it aliases
    /// storage a durable slot still owns, or it is an `int`. Every fresh piece
    /// is staged since `mark`, and `leading` is the mark before the first
    /// piece when that piece is fresh. A [`PartKind::Str`] piece alone is the
    /// result. A typed piece alone is joined, because it is not a string yet.
    fn join_pieces(
        &mut self,
        pieces: &[(ConcatPart, bool)],
        mark: usize,
        leading: Option<usize>,
        cur: BlockId,
    ) -> (ValueId, Ty) {
        let (v, alias) = match pieces[..] {
            [(only, alias)] if only.kind == PartKind::Str => (only.value, alias),
            _ => {
                let ids = pieces.iter().map(|(part, _)| *part).collect();
                let result = self.emit_concat(cur, ids, leading);
                // Every piece is read here, and whichever of them were fresh
                // are on the stack — so this releases exactly what the
                // `if !alias` guard above staged, less the leading piece, whose
                // reference `emit_concat` has just handed to the instruction.
                self.release_temporaries_since(mark, cur);
                self.own_temporary(result);
                (result, false)
            }
        };
        // From here the value is the caller's, not this expression's.
        self.forget_temporaries_since(mark);
        if alias {
            // The single-part-alias degenerate case: no `Concat` ran, so `v`
            // is still someone else's storage; retain it to become this
            // expression's own single fresh owner.
            self.emit_retain(cur, v);
        }
        (v, Ty::Str)
    }

    /// Lowers a `Core\Str::format` call to the concatenation of `pieces`,
    /// which the checker recorded for it (`nvs_types::expr_table::FormatPiece`
    /// owns when it does).
    ///
    /// The template is a constant, so it is not evaluated. Each argument is
    /// lowered in written order and converted by [`Self::interpolated_hole`],
    /// as an interpolated string converts its holes, so a bare `int` argument
    /// is a [`PartKind::Int`] piece, and a bare `uint` a [`PartKind::Uint`]. A
    /// [`nvs_types::expr_table::FormatPiece::Integer`] argument is a
    /// [`PartKind::Format`] piece, which the join writes with no string in
    /// between. A [`nvs_types::expr_table::FormatPiece::Converted`] argument
    /// is rendered by one call to `nvs_stdlib::format`'s per-placeholder
    /// helper. The result is one [`InstKind::Concat`]: one allocation for the
    /// whole call and one per converted placeholder, where the member
    /// allocates an argument list and the result.
    pub(crate) fn lower_format_pieces(
        &mut self,
        pieces: &[nvs_types::expr_table::FormatPiece],
        args: &[nvs_syntax::ast::Arg],
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let mark = self.temporaries_mark();
        let mut lowered: Vec<(ConcatPart, bool)> = Vec::with_capacity(pieces.len());
        let mut leading = None;
        for (k, piece) in pieces.iter().enumerate() {
            let piece = match piece {
                nvs_types::expr_table::FormatPiece::Text(text) => (
                    ConcatPart::str(self.emit(*cur, Ty::Str, InstKind::ConstStr(text.clone())).0),
                    false,
                ),
                nvs_types::expr_table::FormatPiece::Argument(index) => {
                    let arg = args.get(*index).unwrap_or_else(|| {
                        panic!(
                            "nvs-ir: a `Core\\Str::format` piece reads argument {index}, and \
                             the call has {} — nvs_types records an index into the written list",
                            args.len()
                        )
                    });
                    // An `int` is a `PartKind::Int` piece even alone, so the
                    // join writes its digits and no string of digits is made.
                    let later = Self::later_format_arguments(&pieces[k + 1..], args);
                    let earlier = (&mut lowered[..], &mut leading);
                    self.interpolated_hole(&arg.value, true, (&later).into(), earlier, env, cur)
                }
                nvs_types::expr_table::FormatPiece::Integer { argument, kind } => {
                    let arg = args.get(*argument).unwrap_or_else(|| {
                        panic!(
                            "nvs-ir: a `Core\\Str::format` piece reads argument {argument}, and \
                             the call has {} — nvs_types records an index into the written list",
                            args.len()
                        )
                    });
                    let (v, ty) = self.lower_expr(&arg.value, None, env, cur);
                    assert!(
                        matches!(ty, Ty::Int | Ty::Uint),
                        "nvs-ir: a `Core\\Str::format` integer placeholder reads a {ty:?} — \
                         nvs_types records one over an `int` or a `uint` alone"
                    );
                    let part = ConcatPart {
                        kind: PartKind::Format(*kind),
                        value: v,
                    };
                    (part, true)
                }
                nvs_types::expr_table::FormatPiece::Converted { argument, spec } => {
                    let arg = args.get(*argument).unwrap_or_else(|| {
                        panic!(
                            "nvs-ir: a `Core\\Str::format` piece reads argument {argument}, and \
                             the call has {} — nvs_types records an index into the written list",
                            args.len()
                        )
                    });
                    (
                        ConcatPart::str(self.lower_format_placeholder(spec, &arg.value, env, cur)),
                        false,
                    )
                }
                nvs_types::expr_table::FormatPiece::Rendered { .. } => panic!(
                    "nvs-ir: a `Core\\Str::format` piece list mixes a rendered piece with an \
                     argument read in place — nvs_types records either form whole, and \
                     `Self::lower_rendered_format` lowers the rendered one"
                ),
            };
            if !piece.1 {
                if lowered.is_empty() {
                    leading = Some(self.temporaries_mark());
                }
                self.own_temporary(piece.0.value);
            }
            lowered.push(piece);
        }
        self.join_pieces(&lowered, mark, leading, *cur)
    }

    /// Lowers a `Core\Str::format` call whose recorded pieces are
    /// [`nvs_types::expr_table::FormatPiece::Rendered`]: every argument after
    /// the template first, in written order, as the call evaluates them, and
    /// then each placeholder rendered from its argument by
    /// [`Self::render_format_placeholder`], in written order.
    ///
    /// Each argument is lowered and accounted as a helper's borrowed argument,
    /// so a fresh one is staged and released once the result is joined, and a
    /// placeholder that throws releases it on the way out. A borrowed argument
    /// is held against the arguments after it, and every borrowed argument is
    /// held before the rendering when an argument's rendering can run
    /// `toString` ([`Self::conversion_runs_code`]). The template is a
    /// constant and argument 0, the `at` of `Core\Str::format`'s intrinsic
    /// row, so it is not evaluated. The result is one
    /// [`InstKind::Concat`] over one allocation per placeholder.
    fn lower_rendered_format(
        &mut self,
        pieces: &[nvs_types::expr_table::FormatPiece],
        args: &[nvs_syntax::ast::Arg],
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let arguments = self.temporaries_mark();
        let written = args.get(1..).unwrap_or_default();
        let mut values = Vec::with_capacity(args.len());
        let mut borrowed = Vec::with_capacity(args.len());
        let mut renders_code = false;
        for (i, e) in written.iter().map(|arg| &arg.value).enumerate() {
            let (v, ty) = self.lower_expr(e, None, env, cur);
            let later = Later::args(&written[i + 1..]);
            let site = OperandSite::Argument;
            let borrowed_ownership = ArgOwnership::Borrowed;
            let aliasing = self.borrowed_arg(site, e, (v, ty), borrowed_ownership, later, *cur);
            self.account_for_arg(v, ty, ArgOwnership::Borrowed, aliasing, *cur);
            renders_code |= self.conversion_runs_code(e, ty);
            if aliasing && ty.is_refcounted() {
                borrowed.push(v);
            }
            values.push(v);
        }
        // Rendering an `object` or a union argument can run `toString`, and
        // that code can free the storage any borrowed argument was read from.
        // Each one is held, so the rendering reads what the call read.
        if renders_code {
            for v in borrowed {
                self.emit_retain(*cur, v);
                self.own_temporary(v);
            }
        }
        let mark = self.temporaries_mark();
        let mut lowered: Vec<(ConcatPart, bool)> = Vec::with_capacity(pieces.len());
        let mut leading = None;
        for piece in pieces {
            let v = match piece {
                nvs_types::expr_table::FormatPiece::Text(text) => {
                    self.emit(*cur, Ty::Str, InstKind::ConstStr(text.clone())).0
                }
                nvs_types::expr_table::FormatPiece::Rendered { argument, spec } => {
                    let value = argument
                        .checked_sub(1)
                        .and_then(|at| values.get(at))
                        .copied()
                        .unwrap_or_else(|| {
                            panic!(
                                "nvs-ir: a `Core\\Str::format` piece reads argument {argument}, \
                                 and the call has {} — nvs_types records an index into the \
                                 written list, after the template",
                                args.len()
                            )
                        });
                    self.render_format_placeholder(spec, value, env, cur)
                }
                nvs_types::expr_table::FormatPiece::Argument(_)
                | nvs_types::expr_table::FormatPiece::Integer { .. }
                | nvs_types::expr_table::FormatPiece::Converted { .. } => panic!(
                    "nvs-ir: a `Core\\Str::format` piece list mixes a rendered piece with an \
                     argument read in place — nvs_types records either form whole"
                ),
            };
            if lowered.is_empty() {
                leading = Some(self.temporaries_mark());
            }
            self.own_temporary(v);
            lowered.push((ConcatPart::str(v), false));
        }
        let result = self.join_pieces(&lowered, mark, leading, *cur);
        self.release_temporaries_since(arguments, *cur);
        result
    }

    /// One converted placeholder of a literal `Core\Str::format` template: the
    /// argument, rendered as `spec` by `nvs_types::CORE_STR_FORMAT_PIECE`.
    ///
    /// The helper borrows both of its arguments, so a fresh `string` argument
    /// is staged and released once the helper returns. The result is fresh.
    fn lower_format_placeholder(
        &mut self,
        spec: &str,
        value: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> ValueId {
        let inner = self.temporaries_mark();
        let (v, ty) = self.lower_expr(value, None, env, cur);
        if ty == Ty::Str && !self.sole_operand_borrowed(value) {
            self.own_temporary(v);
        }
        let rendered = self.render_format_placeholder(spec, v, env, cur);
        self.release_temporaries_since(inner, *cur);
        rendered
    }

    /// `value`, already lowered, rendered as the placeholder `spec` by
    /// `nvs_types::CORE_STR_FORMAT_PIECE`. The helper borrows `value`, so the
    /// caller still owns it. The result is fresh.
    fn render_format_placeholder(
        &mut self,
        spec: &str,
        v: ValueId,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> ValueId {
        let inner = self.temporaries_mark();
        let (spec, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr(spec.to_owned()));
        self.own_temporary(spec);
        let (rendered, _) = self.emit_fallible(
            *cur,
            Ty::Str,
            InstKind::CoreCall {
                symbol: nvs_types::CORE_STR_FORMAT_PIECE,
                args: crate::ir::Args::from([spec, v]),
                subject: None,
                proven: 0,
                plain: 0,
            },
            env,
        );
        self.release_temporaries_since(inner, *cur);
        rendered
    }

    /// Lowers `ExprKind::HtmlTemplate`'s parts into the one `Core\Html\Markup` they
    /// denote — `rule:core-classes/html-template`'s **value** position, which is
    /// the literal assigned, returned or put in an array rather than written
    /// straight to a sink.
    ///
    /// **A literal with no hole is a constant.** Its bytes are known while it
    /// is being compiled, so it lowers to one [`InstKind::ConstMarkup`] — an
    /// immortal instance in the unit's own data section — and allocates nothing
    /// per execution, which is what that rule's *What it costs to run* promises
    /// of this shape where it promises one object of the next.
    ///
    /// **One carrier, however many pieces**, for a literal that has holes. Each
    /// piece becomes bytes first — a
    /// segment cooked by `nvs_types::string_lit::cook_html_template_text`, a hole by
    /// [`Self::lower_html_template_hole`] — and the join is the same n-ary
    /// [`InstKind::Concat`] an interpolated string's parts fold to. Only the
    /// join is lifted, through the identical `nvs_types::CORE_HTML_MARKUP` call
    /// [`Self::lower_markup_lift`] emits for `as Core\Html\Markup`. Escaping
    /// each hole into a carrier of its own and composing those with
    /// `Markup + Markup` would answer the same bytes for an object allocation
    /// per hole, where that rule's *What it costs to run* promises one object
    /// for the whole literal.
    ///
    /// **Ownership is [`Self::lower_interpolated_parts`]'.** Every piece is in
    /// flight for as long as the pieces after it are still being lowered, and
    /// one of those can throw, so each lives on [`Self::owned_temporaries`]
    /// until the `Concat` has read it. The lift borrows its own argument and
    /// takes the reference its slot keeps, so the joined bytes are released
    /// here too and the carrier leaves with exactly one owner — the same pair
    /// [`Self::lower_markup_lift`] leaves.
    pub(crate) fn lower_html_template(
        &mut self,
        parts: &[StringPart],
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        if parts.iter().all(|part| matches!(part, StringPart::Text(_))) {
            let mut text = String::new();
            for part in parts {
                if let StringPart::Text(span) = part {
                    // The issues are discarded for the reason the pieces below
                    // discard theirs: `nvs_types::check_program` has already
                    // reported them against this same span.
                    text.push_str(
                        &nvs_types::string_lit::cook_html_template_text(self.src, *span).0,
                    );
                }
            }
            return self.emit(*cur, Ty::Object, InstKind::ConstMarkup(text));
        }
        let mark = self.temporaries_mark();
        // Each piece, and whether nothing is staged for it.
        let mut held: Vec<(ConcatPart, bool)> = Vec::with_capacity(parts.len());
        let mut leading = None;
        for (i, part) in parts.iter().enumerate() {
            let (piece, staged) = match part {
                StringPart::Text(span) => {
                    // The issues are discarded: `nvs_types::check_program` has
                    // already reported them against this same span.
                    let s = nvs_types::string_lit::cook_html_template_text(self.src, *span).0;
                    let (v, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr(s));
                    (ConcatPart::str(v), true)
                }
                StringPart::Expr(e) => {
                    let later = Self::later_holes(parts, i + 1);
                    let earlier = (&mut held[..], &mut leading);
                    self.lower_html_template_hole(e, later, earlier, env, cur)
                }
            };
            if staged {
                if held.is_empty() {
                    leading = Some(self.temporaries_mark());
                }
                self.own_temporary(piece.value);
            }
            held.push((piece, !staged));
        }
        let pieces: Vec<ConcatPart> = held.into_iter().map(|(part, _)| part).collect();
        let bytes = match pieces[..] {
            // ``html`` ``, whose body has nothing in it at all — the one shape
            // that reaches here with no parts, a body of plain text arriving as
            // a single `StringPart::Text`.
            [] => {
                let (empty, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr(String::new()));
                self.own_temporary(empty);
                empty
            }
            // A segment or a spliced carrier alone, which is already the
            // bytes. A hole alone that is escaped or an `int` still needs the
            // join below to write it.
            [only] if only.kind == PartKind::Str => only.value,
            _ => {
                // A join of strings alone hands the leading piece's reference
                // to the instruction, and `emit_concat` drops its entry here.
                let joined = self.emit_concat(*cur, pieces.clone(), leading);
                // Every piece is read here, so this releases exactly what the
                // loop above staged and the hand-off left.
                self.release_temporaries_since(mark, *cur);
                self.own_temporary(joined);
                joined
            }
        };
        let carrier = self.emit_fallible(
            *cur,
            Ty::Object,
            InstKind::CoreCall {
                symbol: nvs_types::CORE_HTML_MARKUP,
                args: crate::ir::Args::from([bytes]),
                subject: None,
                proven: 0,
                plain: 0,
            },
            env,
        );
        self.release_temporaries_since(mark, *cur);
        carrier
    }
    /// Lowers one of an html template's holes to the bytes it contributes.
    ///
    /// **A hole already holding a `Core\Html\Markup` is spliced raw and every
    /// other hole is escaped** (`rule:core-classes/html-template`), which is the
    /// one question here. It cannot be asked of the [`Ty`]s: a carrier and a
    /// `rule:classes/stringable` object both erase to [`Ty::Object`]. So
    /// `nvs_types::expr::literals::infer_html_template` records the hole's
    /// checked type at the hole's own span and [`Self::hole_is_carrier`] reads
    /// it back.
    ///
    /// A carrier's raw splice is not a [`Helper`] row, for
    /// [`Self::lower_markup_lift`]'s reason: it reads a `Core` class's slot,
    /// which belongs to the crate that owns that layout. The call borrows the
    /// carrier, so a fresh one is staged and released once the call has read
    /// it, and the answer is a fresh [`PartKind::Str`] piece.
    ///
    /// An escaped hole is a [`PartKind::HtmlText`] piece over the `string`
    /// [`Self::convert_operand`] makes of it, which is the same row
    /// `.`-concatenation gives a scalar, a union or a `toString`. The join
    /// escapes it while it writes the result, so no escaped copy is made. An
    /// `int` hole is a [`PartKind::Int`] piece, because its digits are the same
    /// bytes escaped or not.
    ///
    /// The second answer is whether the piece is fresh, so the literal stages
    /// it and releases it once the join has read it. `later` and `earlier`
    /// are the holes after this one and the pieces before it, held as
    /// [`Self::interpolated_hole`] holds them.
    fn lower_html_template_hole(
        &mut self,
        e: &Expr,
        later: Later<'_>,
        (earlier, leading): (&mut [(ConcatPart, bool)], &mut Option<usize>),
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ConcatPart, bool) {
        let mark = self.temporaries_mark();
        let (v, ty) = self.lower_expr(e, None, env, cur);
        if !self.hole_is_carrier(e.span) && self.conversion_runs_code(e, ty) {
            self.hold_earlier_pieces(earlier, leading, *cur);
        }
        if self.hole_is_carrier(e.span) {
            let aliasing = self.sole_operand_borrowed(e);
            self.account_for_arg(v, Ty::Object, ArgOwnership::Borrowed, aliasing, *cur);
            let (bytes, _) = self.emit_fallible(
                *cur,
                Ty::Str,
                InstKind::CoreCall {
                    symbol: nvs_types::CORE_HTML_MARKUP_TEXT,
                    args: crate::ir::Args::from([v]),
                    subject: None,
                    proven: 0,
                    plain: 0,
                },
                env,
            );
            self.release_temporaries_since(mark, *cur);
            return (ConcatPart::str(bytes), true);
        }
        if ty == Ty::Int {
            let part = ConcatPart {
                kind: PartKind::Int,
                value: v,
            };
            return (part, false);
        }
        let (text, aliasing) = self.convert_operand(e, v, ty, env, cur);
        let aliasing =
            aliasing && self.hold_borrowed(OperandSite::StringHole, e, text, later, *cur);
        let part = ConcatPart {
            kind: PartKind::HtmlText,
            value: text,
        };
        (part, !aliasing)
    }
    /// The bytes an html template's hole writes, as a fresh `string`, for an
    /// `echo` that writes each piece on its own.
    ///
    /// A [`PartKind::Str`] piece is already those bytes. An `int` is converted
    /// to its digits, and html text goes through the escape `Core\Html::escape`
    /// runs. Both calls borrow the piece, so the caller still owns it.
    fn html_hole_bytes(&mut self, part: ConcatPart, env: &mut Env, cur: &mut BlockId) -> ValueId {
        let kind = match part.kind {
            PartKind::Str => return part.value,
            PartKind::Int => InstKind::HelperCall {
                helper: Helper::IntToString,
                args: crate::ir::Args::from([part.value]),
            },
            PartKind::Uint => InstKind::HelperCall {
                helper: Helper::UintToString,
                args: crate::ir::Args::from([part.value]),
            },
            PartKind::HtmlText => InstKind::CoreCall {
                symbol: nvs_types::CORE_HTML_ESCAPE_TEXT,
                args: crate::ir::Args::from([part.value]),
                subject: None,
                proven: 0,
                plain: 0,
            },
            PartKind::Format(_) => panic!(
                "nvs-ir: an html template hole lowered to a `Core\\Str::format` placeholder — \
                 only `Self::lower_format_pieces` makes one"
            ),
        };
        self.emit_fallible(*cur, Ty::Str, kind, env).0
    }
    /// Whether the markup hole at `span` already holds a `Core\Html\Markup`.
    ///
    /// `Self::markup_target` answers the same question about an `as`
    /// conversion's written target and reads the same table; what differs is
    /// that this key is an expression's span rather than a type node's, which
    /// is how the checker's answer about a *value* survives into a phase where
    /// classes no longer do.
    fn hole_is_carrier(&self, span: nvs_diagnostics::Span) -> bool {
        let Some(id) = self.exprs.declared_ty(span) else {
            return false;
        };
        matches!(self.checked_types.get(id), CheckedTy::Class(qname, _)
            if qname.as_str() == nvs_types::CORE_HTML_MARKUP_CLASS)
    }
    /// Lowers `expr` — an `ExprKind::Index`'s subscript — to a key operand
    /// for [`ir::InstKind::ArrayGet`]/[`ir::InstKind::ArraySet`], in
    /// whichever of the two representations the crate docs' *an array key is
    /// a `string`, and an `int` subscript no longer spells it* allows.
    ///
    /// `rule:types/arrays` holds throughout: every key *is* a `string` and
    /// `$a[8]` is `$a["8"]`. What an `int` subscript buys is reaching that
    /// key without rendering the decimal. A [`Ty::Int`] subscript is handed
    /// to the instruction as the `int` it is, and `nvs-codegen` calls
    /// `nvs_array_get_index`/`nvs_array_set_index`, which answer from the
    /// packed form with nothing rendered and nothing allocated and
    /// synthesize a key only where the array is already `Hashed` — exactly
    /// the case that builds one anyway (`nvs_runtime::array`'s module
    /// doc, *the ABI was the part that expired*).
    ///
    /// A [`Ty::Uint`] subscript takes that path where its value fits: that
    /// ABI's index is an `i64`, and a `uint` above `i64::MAX` has no `i64`
    /// spelling naming the same key, so passing one would silently read a
    /// different element. So the key branches on its value
    /// ([`Self::lower_uint_array_key`]): at or under `i64::MAX` it is the
    /// same machine word relabelled as an `int`, and only above it is it
    /// rendered by the exact [`Helper::UintToString`] [`Self::concat_operand`]
    /// gives `.`'s scalar operand. The two arms join as a [`Ty::Tagged`]
    /// key, whose tag every runtime read already tells apart and whose tag
    /// `nvs-codegen` branches on for an [`ir::InstKind::ArraySet`].
    /// [`Self::lower_rendered_array_key`] is this function for the one caller
    /// that still needs a `Ty::Str` whatever the subscript was.
    ///
    /// Also used, identically, for an array literal's explicit `key =>`
    /// element (see [`ir::InstKind::ArrayNew`]'s own doc comment). A
    /// `float`, `bool`, or `null` key is a compile-time rejection
    /// `nvs_types::expr::check_array_key_type` enforces at both call
    /// sites (an `Index` subscript and an array-literal explicit key alike),
    /// so the `other` arm below is an internal-invariant panic — unreachable
    /// for anything that already passed `nvs_types::check_program` — rather
    /// than a live known gap.
    ///
    /// A [`Ty::Tagged`] key is the one shape that check never sees, because
    /// `mixed` is `rule:types/unions-and-mixed`'s unchecked position and the
    /// checker says so where it refuses the other four: the value's own tag
    /// is what decides, so the key goes to [`Helper::ValueToArrayKey`] and
    /// arrives here as the `Ty::Str` every array is keyed by, or throws.
    /// That is the same deferral [`Self::lower_erased_method_call`] makes for
    /// a receiver, one slot along.
    ///
    /// Returns the key value, **the representation it is in** — `Ty::Str`,
    /// `Ty::Int` or, for a `uint`, `Ty::Tagged`, which is what every caller's
    /// refcount decision turns on, since an `int` owns nothing to retain or
    /// release and a tagged key owns what its tag says — and whether it
    /// [`is_aliasing_read`]s storage a durable slot still owns, exactly the
    /// same second half [`Self::concat_operand`] returns and for the same
    /// reason: a plain `string` subscript passed through unchanged may still
    /// be a bare local/property/array read, while a freshly converted key is
    /// always a brand new buffer with exactly one owner.
    pub(crate) fn lower_array_key(
        &mut self,
        expr: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty, bool) {
        self.lower_array_key_as(expr, false, env, cur)
    }

    /// [`Self::lower_array_key`], with a `uint` key rendered whatever its
    /// value where `render_uint` is set.
    fn lower_array_key_as(
        &mut self,
        expr: &Expr,
        render_uint: bool,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty, bool) {
        let (v, ty) = self.lower_expr(expr, None, env, cur);
        // A key of an `array<E, T>` is a case, stored under its backing
        // integer as `$case as int` would store it. The relabel emits no
        // machine instruction.
        let (v, ty) = self.reinterpret_enum_to_backing(v, ty, cur);
        match ty {
            Ty::Str => (v, Ty::Str, self.sole_operand_borrowed(expr)),
            Ty::Int => (v, Ty::Int, false),
            Ty::Uint if !render_uint => (
                self.lower_uint_array_key(v, expr.span, env, cur),
                Ty::Tagged,
                false,
            ),
            Ty::Uint => {
                let (sv, _) = self.emit_fallible(
                    *cur,
                    Ty::Str,
                    InstKind::HelperCall {
                        helper: Helper::UintToString,
                        args: crate::ir::Args::from([v]),
                    },
                    env,
                );
                (sv, Ty::Str, false)
            }
            Ty::Tagged => {
                // The helper gives the key a reference of its own, so a fresh
                // operand is released on both edges.
                let (sv, _) = self.emit_reading(
                    expr,
                    (v, ty),
                    *cur,
                    Ty::Str,
                    InstKind::HelperCall {
                        helper: Helper::ValueToArrayKey,
                        args: crate::ir::Args::from([v]),
                    },
                    env,
                );
                (sv, Ty::Str, false)
            }
            other => panic!(
                "nvs-ir: an array key lowered to {other:?} — nvs_types::check_program is trusted \
                 to have already rejected a float/bool/null key (`rule:types/arrays`) at both the \
                 subscript and array-literal explicit-key sites, so this should be unreachable"
            ),
        }
    }

    /// A `uint` key `v` as the [`Ty::Tagged`] key [`Self::lower_array_key`]
    /// returns for it: an `int`-tagged word where `v` is at or under
    /// `i64::MAX`, and a fresh rendered `string` above it.
    ///
    /// The `int` arm costs a compare and a branch and allocates nothing; the
    /// other arm costs what every `uint` key cost before. The joined key owns
    /// exactly what its arm made: nothing, or the one reference to the
    /// rendered string, so it is a fresh value either way.
    fn lower_uint_array_key(
        &mut self,
        v: ValueId,
        span: nvs_diagnostics::Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> ValueId {
        // A `uint` at or under `i64::MAX` is the same word read as an `int`
        // that is not negative.
        let (word, _) = self.emit(*cur, Ty::Int, InstKind::Reinterpret { operand: v });
        let (zero, _) = self.emit(*cur, Ty::Int, InstKind::ConstInt(0));
        let (fits, _) = self.emit(
            *cur,
            Ty::Bool,
            InstKind::BinOp {
                op: BinOp::GtEq,
                lhs: word,
                rhs: zero,
            },
        );
        let index_block = self.new_block();
        let render_block = self.new_block();
        let merge_block = self.new_block();
        let index_edge = self.ids.next_edge(span);
        let render_edge = self.ids.next_edge(span);
        self.seal(
            *cur,
            Terminator::Branch {
                cond: fits,
                then_block: index_block,
                then_edge: index_edge,
                else_block: render_block,
                else_edge: render_edge,
            },
        );

        let (index_key, _) = self.emit(index_block, Ty::Tagged, InstKind::Tag { operand: word });
        self.seal(index_block, Terminator::Jump(merge_block));

        let render_end = render_block;
        let (rendered, _) = self.emit_fallible(
            render_end,
            Ty::Str,
            InstKind::HelperCall {
                helper: Helper::UintToString,
                args: crate::ir::Args::from([v]),
            },
            env,
        );
        let (render_key, _) =
            self.emit(render_end, Ty::Tagged, InstKind::Tag { operand: rendered });
        self.seal(render_end, Terminator::Jump(merge_block));

        let (key, _) = self.emit(
            merge_block,
            Ty::Tagged,
            InstKind::Phi {
                incoming: vec![(index_block, index_key), (render_end, render_key)],
            },
        );
        *cur = merge_block;
        key
    }

    /// [`Self::lower_array_key`], forced all the way to a [`Ty::Str`] key.
    ///
    /// [`ir::InstKind::ArrayUnset`] is the one key-taking array instruction
    /// with no index-shaped runtime primitive beside it — `nvs-runtime`
    /// carries `nvs_array_get_index` and `nvs_array_set_index` and no third —
    /// so `unset($a[$i])` renders the decimal here rather than having
    /// codegen discover it cannot. Widening the runtime ABI to close that
    /// is a separate decision, not a side effect of this one: `rule:packaging/an-artifact-is-one-immutable-content-addressed-file`'s
    /// artifacts are compiled against that surface.
    pub(crate) fn lower_rendered_array_key(
        &mut self,
        expr: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, bool) {
        let (v, ty, aliasing) = self.lower_array_key_as(expr, true, env, cur);
        if ty != Ty::Int {
            return (v, aliasing);
        }
        let (sv, _) = self.emit_fallible(
            *cur,
            Ty::Str,
            InstKind::HelperCall {
                helper: Helper::IntToString,
                args: crate::ir::Args::from([v]),
            },
            env,
        );
        (sv, false)
    }

    /// `rule:types/arithmetic`, mirroring the checker's own rule: a bare integer
    /// literal means `uint` where that's the expected type or where the
    /// digits leave no other reading, `int` otherwise.
    /// `nvs_types::expr::literals::infer_int_literal` enforces
    /// `rule:types/arithmetic`'s magnitude rule at check time — too large for
    /// `int` is only legal where `uint` is expected, and too large even for
    /// `uint`'s full `u64` range is a diagnostic regardless — so
    /// `lower_method`'s usual "trusts its input already passed
    /// `nvs_types::check_program`" contract (see the crate docs) covers this
    /// too, and the `unwrap_or_else` panics below are unreachable for anything
    /// the checker accepted, the same defensive-invariant shape as `Env::get`'s
    /// own panic on an undeclared local just above.
    ///
    /// **The expected type is a hint here rather than the answer**, because a
    /// site that has one does not always pass it down: an element of an
    /// `array<uint>` literal arrives with `None`. So the magnitude is read as
    /// well, and digits the checker could only have accepted as a `uint` lower
    /// as one.
    fn lower_int_literal(
        &mut self,
        span: Span,
        expr: &Expr,
        expected: Option<Ty>,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let (radix, digits) = int_literal_digits(self.src, span);
        if expected == Some(Ty::Decimal) || self.placed_at_decimal(expr.span) {
            // `rule:types/numeric-literal-placement`'s placing rule, integer half: an integer
            // literal is scale 0 by construction, so only the mantissa
            // can overflow — and `nvs_types` has already reported that
            // if it did.
            let mantissa = u128::from_str_radix(&digits, radix).unwrap_or_else(|_| {
                panic!("nvs-ir: integer literal `{digits}` doesn't fit a `decimal`")
            });
            return self.emit(
                *cur,
                Ty::Decimal,
                InstKind::ConstDecimal {
                    negative: false,
                    mantissa,
                    scale: 0,
                },
            );
        }
        // A `?uint` position arrives as `Ty::Tagged`, so the checker records
        // the literal's `uint` placement at its span.
        let placed_at_uint = self
            .exprs
            .declared_ty(expr.span)
            .is_some_and(|id| matches!(self.checked_types.get(id), CheckedTy::Uint));
        if expected == Some(Ty::Uint) || placed_at_uint {
            let n: u64 = u64::from_str_radix(&digits, radix).unwrap_or_else(|_| {
                panic!("nvs-ir: integer literal `{digits}` doesn't fit a `uint`")
            });
            return self.emit(*cur, Ty::Uint, InstKind::ConstUint(n));
        }
        // No expected type reached here, and not every site that has one passes
        // it down: an element of an `array<uint>` literal arrives with `None`,
        // because `Self::lower_array_literal` lowers its items as ordinary
        // expressions. The checker has already applied the magnitude rule above,
        // so digits too large for an `int` are digits it accepted as a `uint` —
        // and answering `Ty::Uint` here is what the caller then builds the array
        // out of. The `u64` parse is the same defensive invariant as the branch
        // above: the checker refuses what fits neither.
        match i64::from_str_radix(&digits, radix) {
            Ok(n) => self.emit(*cur, Ty::Int, InstKind::ConstInt(n)),
            Err(_) => {
                let n: u64 = u64::from_str_radix(&digits, radix).unwrap_or_else(|_| {
                    panic!("nvs-ir: integer literal `{digits}` fits neither an `int` nor a `uint`")
                });
                self.emit(*cur, Ty::Uint, InstKind::ConstUint(n))
            }
        }
    }

    fn lower_float_literal(
        &mut self,
        span: Span,
        expr: &Expr,
        expected: Option<Ty>,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let digits = clean_digits(self.src, span);
        // `rule:types/numeric-literal-placement`: a fractional literal is untyped until placed,
        // and `decimal` is one of the two types that may place it —
        // read from the *text*, so the full 29 significant digits
        // survive rather than being rounded through an `f64` first.
        if expected == Some(Ty::Decimal) || self.placed_at_decimal(expr.span) {
            let (mantissa, scale) = decimal_literal_parts(&digits).unwrap_or_else(|| {
                panic!("nvs-ir: float literal `{digits}` doesn't fit a `decimal`")
            });
            return self.emit(
                *cur,
                Ty::Decimal,
                InstKind::ConstDecimal {
                    negative: false,
                    mantissa,
                    scale,
                },
            );
        }
        let n: f64 = digits
            .parse()
            .unwrap_or_else(|_| panic!("nvs-ir: float literal `{digits}` failed to parse"));
        self.emit(*cur, Ty::Float, InstKind::ConstFloat(n))
    }

    /// `rule:types/duration`: the grammar is resolved while compiling, so what
    /// reaches the IR is one folded nanosecond count, as one
    /// [`InstKind::ConstDuration`]. Its slot is the count
    /// `Duration::nanoseconds($n)` stores, so a literal and a computed count
    /// mean the same thing, and the literal allocates nothing.
    fn lower_duration(&mut self, span: Span, cur: &mut BlockId) -> (ValueId, Ty) {
        let text = span_text(self.src, span);
        let nanos = nvs_syntax::duration::parse(text).unwrap_or_else(|err| {
            panic!(
                "nvs-ir: the duration `{text}` does not parse ({}) — the lexer \
                 produces this token for text that does, and for a mis-cased \
                 unit no compile path continues past the error it reports",
                err.message()
            )
        });
        self.emit(*cur, Ty::Object, InstKind::ConstDuration(nanos))
    }

    /// `.` concatenation is not `InstKind::BinOp` — it allocates a
    /// fresh buffer rather than computing a native scalar result, so
    /// it gets its own arm (and its own `InstKind::Concat`) ahead of
    /// the scalar-operator table below. Each operand goes through
    /// `Self::concat_operand` first, which converts a scalar through
    /// a new `InstKind::HelperCall` when it isn't already `Ty::Str`,
    /// and a `Stringable`-object operand through the `toString()`
    /// `nvs_types::expr::operators::require_stringable` resolved for
    /// it. `concat_operand` also reports
    /// whether the value it hands back aliases storage a durable slot
    /// still owns; an operand that doesn't (a literal, a nested
    /// `Concat`'s own result, or a freshly converted `HelperCall`
    /// result) is released right after this `Concat` reads it, since
    /// nothing else ever will — the same "release a fresh value once
    /// its one and only use is done" precedent `Self::lower_expr_stmt`
    /// already sets for a bare call/`new` statement.
    ///
    /// **The whole `.` spine is one instruction.** `.` is left-associative, so
    /// `"a" . $i . "b"` parses as `("a" . $i) . "b"`; lowering the nested
    /// `Binary` on its own would emit a `Concat` per operator, each allocating
    /// a buffer for the accumulation so far. [`Self::flatten_concat`] collects
    /// the operands instead, and one `InstKind::Concat` carries all of them —
    /// that instruction's own doc comment owns why. Evaluation order is
    /// unchanged: the flatten is a left-to-right walk of the same tree, and
    /// concatenation's intermediate results are not observable.
    ///
    /// Each operand is staged on [`Self::owned_temporaries`] *before* the next
    /// one is lowered, which is what makes `"x" . $obj` — where the
    /// `toString()` throws — release the `"x"` rather than leak it.
    fn lower_concat(
        &mut self,
        lhs: &Expr,
        rhs: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let mut operands = Vec::new();
        Self::flatten_concat(lhs, &mut operands);
        Self::flatten_concat(rhs, &mut operands);
        let mark = self.temporaries_mark();
        let (pieces, leading) = self.concat_pieces(&operands, false, env, cur);
        let pieces = pieces.into_iter().map(|(part, _)| part).collect();
        let result = self.emit_concat(*cur, pieces, leading);
        self.release_temporaries_since(mark, *cur);
        (result, Ty::Str)
    }

    /// The pieces of a flattened `.` spine, in order, before any join, as
    /// [`Self::interpolated_pieces`] gives an interpolation's.
    ///
    /// When `numbers`, an `int` or `uint` operand is a number part. The
    /// join keeps every piece a string, so it can write into its leading
    /// piece, and an append takes number parts (`Self::append_parts`).
    pub(crate) fn concat_pieces(
        &mut self,
        operands: &[&Expr],
        numbers: bool,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (Vec<(ConcatPart, bool)>, Option<usize>) {
        let mut pieces: Vec<(ConcatPart, bool)> = Vec::with_capacity(operands.len());
        let mut leading = None;
        for (i, operand) in operands.iter().enumerate() {
            let (v, ty) = self.lower_expr(operand, None, env, cur);
            if let Some(part) = Self::number_part(numbers, v, ty) {
                pieces.push((part, true));
                continue;
            }
            // A `toString` this conversion calls can free an earlier piece.
            if self.conversion_runs_code(operand, ty) {
                self.hold_earlier_pieces(&mut pieces, &mut leading, *cur);
            }
            let (v, aliasing) = self.convert_operand(operand, v, ty, env, cur);
            let aliasing = aliasing
                && self.hold_borrowed(
                    OperandSite::Concat,
                    operand,
                    v,
                    Later::exprs(&operands[i + 1..]),
                    *cur,
                );
            if !aliasing {
                if pieces.is_empty() {
                    leading = Some(self.temporaries_mark());
                }
                self.own_temporary(v);
            }
            pieces.push((ConcatPart::str(v), aliasing));
        }
        (pieces, leading)
    }

    /// Emits the [`InstKind::Concat`] over `pieces`, handing it the one
    /// reference to `pieces[0]` that it consumes — the choice between the two
    /// ways a `.` expression supplies that reference, and the one home for it.
    ///
    /// `leading` is where the leading piece sits on
    /// [`Self::owned_temporaries`], when this frame is what owns it. The entry
    /// is dropped rather than released, and that *is* the hand-off: the release
    /// the sweep after this instruction would have emitted is exactly the
    /// reference `Concat` takes, so a literal-led concatenation pays nothing
    /// for the protocol. A piece a durable slot owns has no such entry, so it
    /// is retained instead and the slot keeps its own.
    ///
    /// The retain sits immediately before the instruction, once every operand
    /// has been lowered, so nothing that can throw runs between the two and no
    /// unwinding edge ever sees a reference this frame holds and nothing names.
    /// It is sound because a leading piece reaches it unstaged only when
    /// [`Self::hold_borrowed`] found that no later operand can free it. A
    /// leading piece a later operand can free was retained when it was read,
    /// and is staged like any fresh piece.
    /// [`InstKind::Concat`]'s own doc comment owns the protocol itself.
    ///
    /// A join led by a piece that is not a [`PartKind::Str`] consumes nothing,
    /// so it hands nothing over and retains nothing: a staged leading piece
    /// stays staged, and the caller's sweep releases it with the rest.
    pub(crate) fn emit_concat(
        &mut self,
        cur: BlockId,
        pieces: Vec<ConcatPart>,
        leading: Option<usize>,
    ) -> ValueId {
        if ConcatPart::leads_with_str(&pieces) {
            match leading {
                Some(slot) => self.forget_temporary(slot),
                None => self.emit_retain(cur, pieces[0].value),
            }
        }
        self.emit(cur, Ty::Str, InstKind::Concat { pieces }).0
    }

    /// Appends `expr`'s concatenation operands to `out`, in evaluation order —
    /// descending through any nested `.` so the whole spine reaches one
    /// `InstKind::Concat`.
    ///
    /// Both sides are descended, not just the left one: `.` only ever
    /// associates left, but `$a . ($b . $c)` is written with parentheses often
    /// enough to be worth the one extra arm, and it is the same flattening —
    /// operand order, and therefore evaluation order, is identical either way.
    pub(crate) fn flatten_concat<'e>(expr: &'e Expr, out: &mut Vec<&'e Expr>) {
        if let ExprKind::Binary {
            op: BinaryOp::Concat,
            operands,
        } = &expr.kind
        {
            Self::flatten_concat(&operands.lhs, out);
            Self::flatten_concat(&operands.rhs, out);
        } else {
            out.push(expr);
        }
    }

    /// `new Target(...)` — the constructed class and its resolved
    /// constructor (if any) come from `self.exprs`, not from `target`
    /// itself: `target` may be `self`/`static`/`parent`, which this
    /// crate has no enclosing-class context to resolve on its own
    /// (see `lower_decl_type`'s doc comment).
    /// `rule:types/anonymous-function`'s anonymous function. Evaluating one allocates its
    /// captured-environment object and stores a snapshot of every
    /// captured binding into it — "by value at the point the anonymous
    /// function is evaluated" (`rule:types/implicit-capture`), which is exactly what a field
    /// store at this program point is. The body itself becomes that
    /// class's one method, lowered later; see `lower_anon_fn`, which
    /// owns the whole representation.
    fn lower_anon_fn_expr(
        &mut self,
        fn_expr: &std::sync::Arc<FnExpr>,
        expr: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let Some(ExprInfo::AnonFn {
            class,
            captures,
            return_ty,
        }) = self.exprs.lookup(expr.span)
        else {
            panic!(
                "nvs-ir: the anonymous function at {:?} has no resolved callable recorded in \
                 the typed-expression table — did this program pass \
                 nvs_types::check_program with the same table?",
                expr.span
            );
        };
        let class = class.clone();
        let ret = erase_checked_ty(*return_ty, self.checked_types);
        let plain = nvs_types::holds_no_object(*return_ty, self.checked_types);
        let names: Vec<String> = captures.iter().map(|(n, _)| n.clone()).collect();
        // The class a rebind's new `$this` is tested against — see
        // `PendingAnonFn::this_class`.
        let this_class = captures
            .iter()
            .find(|(n, _)| n == "this")
            .and_then(|(_, ty)| match self.checked_types.get(*ty) {
                CheckedTy::Class(name, _) => Some(name.to_string()),
                _ => None,
            });
        let (obj, _) = self.emit_fallible(
            *cur,
            Ty::Object,
            InstKind::New {
                class: class.as_str().into(),
                ctor: None,
                args: crate::ir::Args::new(),
            },
            env,
        );
        if plain {
            self.plain_callables.insert(obj);
        }
        let arity = i64::try_from(fn_expr.params.len()).expect("a parameter list fits an i64");
        let (arity_v, _) = self.emit(*cur, Ty::Int, InstKind::ConstInt(arity));
        self.emit_field_set(*cur, obj, class.as_str().into(), FN_ARITY.into(), arity_v);
        // The declared parameter types are readable here and nowhere below
        // this crate — `callable` carries no parameter list for a call site to
        // compare against (`rule:types/anonymous-function`), so the object is what carries them
        // to the one caller that can act on them. See `FN_PARAM_TAGS`.
        let tags = param_tags_word(fn_expr, self.exprs, self.checked_types);
        let (tags_v, _) = self.emit(*cur, Ty::Int, InstKind::ConstInt(tags));
        self.emit_field_set(
            *cur,
            obj,
            class.as_str().into(),
            FN_PARAM_TAGS.into(),
            tags_v,
        );
        let mut captured = Vec::with_capacity(names.len());
        for name in names {
            let &(v, ty) = env.get(name.as_str()).unwrap_or_else(|| {
                panic!(
                    "nvs-ir: the anonymous function at {:?} captures `${name}`, which is not bound \
                     in the enclosing frame — nvs_types records a capture only for a \
                     name its own scope resolved",
                    expr.span
                )
            });
            // An `inout $x` parameter binds an address, not a value, and `rule:types/implicit-capture`
            // captures by value — so the field takes a snapshot of the cell's
            // value here, which is the same `RefLoad` at the declared (pointee)
            // type that reading `$x` anywhere else lowers to. That is also what
            // makes the callable safe to outlive the call that staged the cell:
            // it holds a copy, and the retain below gives the copy its own
            // reference exactly as it does for any other captured value.
            let (v, ty) = if ty == Ty::Ref {
                let pointee = self.pointee_of(&name);
                self.emit(*cur, pointee, InstKind::RefLoad { slot: v })
            } else {
                (v, ty)
            };
            if ty.is_refcounted() {
                self.emit_retain(*cur, v);
            }
            self.emit_field_set(*cur, obj, class.as_str().into(), name.as_str().into(), v);
            captured.push((name, ty));
        }
        // A comparator row's `by` function: its own class, with this
        // comparator's captures as its fields, and no object made of it here.
        if self
            .by_twin
            .as_ref()
            .is_some_and(|(span, ..)| *span == expr.span)
            && let Some((_, by, by_ret)) = self.by_twin.take()
        {
            let twin = format!("{class}$by");
            let tags_word = param_tags_word(&by, self.exprs, self.checked_types);
            self.twin_made = Some(crate::ir::ByTwin {
                class: twin.clone(),
                object: obj,
                arity: arity_v,
                tags: tags_v,
                tags_word,
                plain: !crate::effects::may_be_an_object(Some(&by_ret), false),
                slots: (0, 0),
                desc: None,
            });
            self.add_anon_fn(PendingAnonFn {
                class: twin,
                fn_expr: std::sync::Arc::new(by),
                captures: captured.clone(),
                ret: by_ret,
                this_class: this_class.clone(),
                span: expr.span,
            });
        }
        self.add_anon_fn(PendingAnonFn {
            class,
            fn_expr: std::sync::Arc::clone(fn_expr),
            captures: captured,
            ret,
            this_class,
            span: expr.span,
        });
        (obj, Ty::Object)
    }

    /// Adds an anonymous function to the ones awaiting a body, once per label.
    ///
    /// One in a `finally` is met again in each copy of the block
    /// ([`Self::run_pending_finallys`]). The label names the literal, so every
    /// copy makes an object of the same class and one body serves them all.
    ///
    /// # Panics
    ///
    /// When two copies capture values of different types. The one class would
    /// then describe the fields of only one of them. A variable's slot keeps
    /// its declared type on every path, so no program does this.
    fn add_anon_fn(&mut self, next: PendingAnonFn) {
        let Some(met) = self.anon_fns.iter().find(|met| met.class == next.class) else {
            self.anon_fns.push(next);
            return;
        };
        assert!(
            met.captures == next.captures && met.ret == next.ret,
            "nvs-ir: two copies of `{}` capture different types",
            next.class
        );
    }

    /// `rule:types/callable-values`'s `Class::method` / `$obj->method(...)`, which *names* the
    /// resolved member rather than calling it and whose value is a callable
    /// over it.
    ///
    /// The object this builds is byte-for-byte the one an anonymous function builds
    /// — [`FN_ARITY`], [`FN_PARAM_TAGS`], and an `invoke` in the method table
    /// — because `rule:types/anonymous-function` makes `callable` the one type of every callable value, so a
    /// native `Core` member handed one of these cannot tell it apart from a
    /// written anonymous function and has nothing new to learn. The body behind that
    /// `invoke` is the forwarding thunk `lower_callable` builds, which owns
    /// the representation and the one divergence it carries.
    ///
    /// `receiver` is the receiver to store, its representation and whether a
    /// local or a field still owns it. *Which* spelling was written does not
    /// decide whether one is stored: `ResolvedCall::is_static` does, exactly
    /// as it does for a call, so `self::helper` over a non-`static` member
    /// captures this frame's own `$this`, and a `static` one gives `None`.
    ///
    /// The arity written into the object is the target's **whole** parameter
    /// list. A member with a trailing default is therefore reachable through
    /// its own name and not through a `callable` that omits the argument:
    /// `callable` carries no parameter list for a call site to read (`rule:types/callable-is-the-only-function-type`), so the defaults a caller would materialize are ones no caller
    /// can see. That is a refusal at run time by `nvs_runtime::call_callable`,
    /// where every other arity mismatch through a `callable` is reported.
    fn lower_method_ref(
        &mut self,
        call: &ResolvedCall,
        receiver: Option<(ValueId, Ty, bool)>,
        expr: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        // The enclosing frame's label plus this site's index. `$` cannot start
        // an Novis identifier, so no declaration can collide with it — the
        // same guarantee `shape_class_label` relies on.
        let class = format!("{}$fcc{}", self.fn_label, self.callables.len());
        let (params, names) = self.forwarded_params(call);
        let obj = self.emit_thunk_object(&class, &params, names, env, cur);
        if nvs_types::holds_no_object(call.return_ty, self.checked_types) {
            self.plain_callables.insert(obj);
        }
        let takes_receiver = !call.is_static;
        if let Some((recv, ty, aliasing)) = receiver {
            // `rule:types/implicit-capture`'s "by value at the point the anonymous function is
            // evaluated", which for a method reference is the receiver —
            // and the answer PHP's own `(...)` gives.
            // The object owns one reference for as long as it lives. A
            // receiver read out of a local or a field is that binding's, so
            // this is a second one; a freshly built one has no other owner
            // and this store is what takes it over.
            if ty.is_refcounted() && aliasing {
                self.emit_retain(*cur, recv);
            }
            self.emit_field_set(*cur, obj, class.as_str().into(), FCC_RECV.into(), recv);
        }
        self.callables.push(PendingCallable {
            class,
            target: ThunkTarget::Forward {
                call: call.clone(),
                takes_receiver,
                through_class_reference: false,
            },
            params,
            span: expr.span,
        });
        (obj, Ty::Object)
    }

    /// `$obj->method(...)`, and `$obj?->method(...)`, which is `null` where the
    /// receiver is (`rule:expressions/method-reference`).
    ///
    /// The receiver is lowered before the callable is made, inside the guard,
    /// so no callable ever stores a `null` the method would run on. One that is
    /// a temporary is staged until the callable owns it, because making the
    /// callable can throw. A `static` target stores no receiver, and a
    /// temporary one is then released here.
    fn lower_object_method_ref(
        &mut self,
        call: &ResolvedCall,
        (object, nullsafe): (&Expr, bool),
        expr: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let mark = self.temporaries_mark();
        let (object_v, receiver_ty, guard) =
            self.open_nullsafe(object, nullsafe, self.receiver_proof(call), env, cur);
        let aliasing = self.sole_operand_borrowed(object);
        if receiver_ty.is_refcounted() && !aliasing {
            if call.is_static {
                self.own_temporary(object_v);
            } else {
                self.own_transferred_temporary(object_v);
            }
        }
        let receiver = (!call.is_static).then_some((object_v, receiver_ty, aliasing));
        let (v, ty) = self.lower_method_ref(call, receiver, expr, env, cur);
        if call.is_static {
            self.release_temporaries_since(mark, *cur);
        } else {
            self.forget_transferred_since(mark);
        }
        self.close_nullsafe(guard, v, ty, env, cur)
    }

    /// `rule:expressions/method-reference`'s `$cls::f` over a `class<T>`
    /// class side: [`Self::lower_method_ref`]'s object, with the descriptor
    /// `$cls` holds when the reference is made stored in [`FCC_DESC`].
    /// `static::f` over a static `f` is the same object, with this
    /// frame's called class as `desc`.
    ///
    /// The thunk dispatches on that descriptor with `call`'s label as the
    /// fallback, the same [`InstKind::CallVirtual`]
    /// [`Self::lower_static_call_on_a_class_reference`] emits for the direct
    /// call, so the callable runs the implementor's override. The target is
    /// always `static`, for that function's reason, so nothing else is stored.
    /// It costs one word in the callable object, and a descriptor needs no
    /// retain.
    fn lower_method_ref_on_a_class_reference(
        &mut self,
        call: &ResolvedCall,
        desc: ValueId,
        expr: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let class = format!("{}$fcc{}", self.fn_label, self.callables.len());
        let (params, names) = self.forwarded_params(call);
        let obj = self.emit_thunk_object(&class, &params, names, env, cur);
        self.emit_field_set(*cur, obj, class.as_str().into(), FCC_DESC.into(), desc);
        self.callables.push(PendingCallable {
            class,
            target: ThunkTarget::Forward {
                call: call.clone(),
                takes_receiver: false,
                through_class_reference: true,
            },
            params,
            span: expr.span,
        });
        (obj, Ty::Object)
    }

    /// The parameters a forwarding thunk for `call` takes, erased, and their
    /// names: every one [`nvs_types::method_ref_arity`] counts. A `Core`
    /// options bag and everything past it are left out, and
    /// [`super::anon_fn::lower_callable`] passes their defaults.
    fn forwarded_params(&self, call: &ResolvedCall) -> (Vec<Ty>, String) {
        let arity = nvs_types::method_ref_arity(&call.param_tys, self.checked_types);
        let params = call.param_tys[..arity]
            .iter()
            .map(|&id| erase_checked_ty(id, self.checked_types))
            .collect();
        (params, call.param_names[..arity].join(","))
    }

    /// The object every [`PendingCallable`] is: a new instance of `class` with
    /// [`FN_ARITY`], [`FN_PARAM_TAGS`] and [`FN_PARAM_NAMES`] written, which is
    /// what a native caller reads off any callable.
    fn emit_thunk_object(
        &mut self,
        class: &str,
        params: &[Ty],
        names: String,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> ValueId {
        let (obj, _) = self.emit_fallible(
            *cur,
            Ty::Object,
            InstKind::New {
                class: class.into(),
                ctor: None,
                args: crate::ir::Args::new(),
            },
            env,
        );
        let arity = i64::try_from(params.len()).expect("a parameter list fits an i64");
        let (arity_v, _) = self.emit(*cur, Ty::Int, InstKind::ConstInt(arity));
        self.emit_field_set(*cur, obj, class.into(), FN_ARITY.into(), arity_v);
        // The declared parameter types are readable here and nowhere below
        // this crate, exactly as they are at an anonymous function — the target's,
        // this time, rather than the anonymous function's own. See `FN_PARAM_TAGS`.
        let tags = pack_param_tags(params.iter().copied());
        let (tags_v, _) = self.emit(
            *cur,
            Ty::Int,
            InstKind::ConstInt(i64::from_ne_bytes(tags.to_ne_bytes())),
        );
        self.emit_field_set(*cur, obj, class.into(), FN_PARAM_TAGS.into(), tags_v);
        // The target's parameter *names*, which only a resolved call knows and
        // only this crate is still holding — `rule:security/isolate-shares-nothing` binds an
        // isolate's `arguments:` by them, and `Core\Socket::upgrade(Chat::run)`
        // is such an entry with no constant beside it to carry them. See
        // `FN_PARAM_NAMES` for why the sibling anonymous function gets no such field.
        let (names_v, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr(names));
        self.emit_field_set(*cur, obj, class.into(), FN_PARAM_NAMES.into(), names_v);
        obj
    }

    fn lower_new(
        &mut self,
        target: &NewTarget,
        args: &CallArgs,
        expr: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        // `rule:types/class-reference-sites`'s `new $cls(...)` is the other entry this span can
        // carry, and it is a different lowering rather than a different label:
        // the class to allocate is a value in hand, not a name.
        if let Some(ExprInfo::NewDynamic { ctor, .. }) = self.exprs.lookup(expr.span) {
            return self.lower_new_through_a_class_reference(
                target,
                args,
                ctor.as_deref(),
                env,
                cur,
            );
        }
        let Some(ExprInfo::New {
            class,
            ctor,
            keying,
            ..
        }) = self.exprs.lookup(expr.span)
        else {
            panic!(
                "nvs-ir: `new` at {:?} has no resolved class recorded in the \
                 typed-expression table — did this program pass \
                 nvs_types::check_program with the same table?",
                expr.span
            );
        };
        let target_label = class.shared();
        // The declaring class, not the constructed one: `new Dog(...)`
        // on a `Dog` with no `constructor` of its own invokes
        // `Animal::constructor`. Only `nvs_types` resolved that, so
        // the label is carried rather than re-derived downstream.
        let ctor_label = ctor.as_ref().map(|call| call.label().clone());
        // A `Core`-owned class is built by a native helper rather than by an
        // `InstKind::New`: nothing below this crate holds a descriptor for
        // one, because a `Core` class is in no program's class list.
        // `nvs_stdlib::instance`'s module docs own that decision; here it is
        // the same `InstKind::CoreCall` a static `Core` member lowers to,
        // with the same **borrowed** arguments — which is why this branch
        // lowers them itself rather than sharing the transferred ones below.
        // `nvs_stdlib::registry::CONSTRUCTORS` is what gives it a signature to
        // check them against: `new Core\Heap<T>($by)` carries one. The keying
        // the checker recorded picks a collection's constructor, so
        // `new Core\ObjectMap<string, V>()` builds a map keyed by the string.
        if let Some(symbol) = nvs_types::core_constructor_symbol(&target_label, *keying) {
            let mark = self.temporaries_mark();
            let values = match ctor {
                Some(call) => {
                    let sig = ArgSig::of_helper(call);
                    let checked_types = self.checked_types;
                    self.lower_call_args(
                        args,
                        &sig,
                        checked_types,
                        ArgOwnership::Borrowed,
                        env,
                        cur,
                    )
                    .values
                }
                None => crate::ir::Args::new(),
            };
            let built = self.emit_fallible(
                *cur,
                Ty::Object,
                InstKind::CoreCall {
                    symbol,
                    args: values,
                    subject: None,
                    proven: 0,
                    plain: 0,
                },
                env,
            );
            self.release_temporaries_since(mark, *cur);
            return built;
        }
        // Each argument is transferred to the constructor, which owns it only
        // once the `New` below exists — so this site brackets them with
        // `Lowering::forget_transferred_since` for the window in which an
        // argument that throws is what abandons them.
        let mark = self.temporaries_mark();
        // A constructor may declare `inout $x` like any other method, so this site
        // owns its own staging window — see `Lowering::pending_refs`.
        let staged_refs = self.pending_refs_mark();
        let arg_values = match ctor {
            Some(call) => {
                let sig = ArgSig::of(call);
                let checked_types = self.checked_types;
                self.lower_call_args(
                    args,
                    &sig,
                    checked_types,
                    ArgOwnership::Transferred,
                    env,
                    cur,
                )
                .values
            }
            None => {
                let CallArgs::List(list) = args else {
                    panic!(
                        "nvs-ir: `new {target_label}(...)` has no resolved constructor \
                         but wasn't called with a plain argument list — {args:?}"
                    );
                };
                assert!(
                    list.is_empty(),
                    "nvs-ir: `new {target_label}(...)` has no resolved constructor but \
                     was called with arguments — nvs_types doesn't yet enforce a \
                     zero-arity check here (see its own known gaps), so this crate \
                     cannot trust it was rejected upstream"
                );
                crate::ir::Args::new()
            }
        };
        // `new static()` is correct by construction: the class comes
        // from this frame's called class rather than from the label
        // `nvs_types` resolved, which is the enclosing class and so
        // would allocate the *base* through two levels of
        // inheritance. `new self()`/`new parent()`/`new Foo()` all
        // name a fixed class and keep the constant form.
        let kind = if matches!(target, NewTarget::StaticTy) {
            let desc = self.lsb();
            InstKind::NewDynamic {
                desc,
                ctor: ctor_label,
                args: arg_values,
            }
        } else {
            InstKind::New {
                class: target_label,
                ctor: ctor_label,
                args: arg_values,
            }
        };
        // From the instruction below onward the callee owns every transferred
        // argument — its own exit sweep releases them on its throwing edge as
        // much as on its normal one — so they leave the stack *before* the
        // call's own fault edge is built, and after every fallible
        // instruction that evaluated them.
        self.forget_transferred_since(mark);
        let built = self.emit_fallible(*cur, Ty::Object, kind, env);
        self.flush_ref_writebacks(staged_refs, built, env, cur);
        built
    }

    /// `rule:types/class-reference-sites`'s `new $cls(...)` — [`Self::lower_new`]'s dynamic half.
    ///
    /// The same [`InstKind::NewDynamic`] `new static()` lowers to, reached with
    /// a different descriptor: there it is [`Self::lsb`], the class this frame
    /// was called on, and here it is whatever the `class<T>` operand holds. The
    /// constructor label carried is `T`'s, and it is a **fallback** in both
    /// cases — the instruction asks the allocated class first, so a subclass's
    /// own constructor wins. That is what makes checking the arguments against
    /// `T`'s signature the right check rather than an optimistic one, together
    /// with `rule:classes/constructor-compatibility`, which refuses at this site any implementor of `T`
    /// whose constructor would not accept what `T`'s accepts.
    ///
    /// The operand is evaluated before the arguments, which is the order it is
    /// written in. It needs no lifecycle of its own: a descriptor is immortal
    /// and process-wide, so [`Ty::ClassDesc`] is not refcounted.
    fn lower_new_through_a_class_reference(
        &mut self,
        target: &NewTarget,
        args: &CallArgs,
        ctor: Option<&ResolvedCall>,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let NewTarget::Expr(operand) = target else {
            panic!(
                "nvs-ir: an `ExprInfo::NewDynamic` entry on a `new` whose target is a \
                 written class name — only `nvs_types::expr::calls`'s `NewTarget::Expr` \
                 arm records one, so this is two crates disagreeing about the table"
            );
        };
        let (desc, _) = self.lower_expr(operand, Some(Ty::ClassDesc), env, cur);
        let ctor_label = ctor.map(|call| call.label().clone());
        // [`Self::lower_new`]'s bracket, for its reason: the callee owns every
        // transferred argument only from the instruction onward, and until then
        // an argument that throws is what abandons them.
        let mark = self.temporaries_mark();
        let staged_refs = self.pending_refs_mark();
        let arg_values = match ctor {
            Some(call) => {
                let sig = ArgSig::of(call);
                let checked_types = self.checked_types;
                self.lower_call_args(
                    args,
                    &sig,
                    checked_types,
                    ArgOwnership::Transferred,
                    env,
                    cur,
                )
                .values
            }
            None => {
                let CallArgs::List(list) = args else {
                    panic!(
                        "nvs-ir: `new $cls(...)` has no resolved constructor but wasn't \
                         called with a plain argument list — {args:?}"
                    );
                };
                assert!(
                    list.is_empty(),
                    "nvs-ir: `new $cls(...)` has no resolved constructor but was called \
                     with arguments — `Self::lower_new`'s own note owns why this crate \
                     cannot trust that was rejected upstream"
                );
                crate::ir::Args::new()
            }
        };
        self.forget_transferred_since(mark);
        let built = self.emit_fallible(
            *cur,
            Ty::Object,
            InstKind::NewDynamic {
                desc,
                ctor: ctor_label,
                args: arg_values,
            },
            env,
        );
        self.flush_ref_writebacks(staged_refs, built, env, cur);
        built
    }

    /// Opens the array an enumeration of the program's classes fills: an
    /// empty `InstKind::ArrayNew`, staged as this frame's temporary at the
    /// slot it returns, so a constructor that throws releases it and every
    /// row it already holds.
    ///
    /// Each row goes into the array as soon as it is built
    /// ([`Self::put_enumerated_row`]), so a landing block releases the array
    /// and the one row in flight. Staging every row until one `ArrayNew` took
    /// them gave the `n`th constructor a landing block that released the
    /// `n - 1` rows before it, so the function grew with the classes squared.
    /// At run time it is the same work: an `ArrayNew` with entries writes each
    /// one with its own call too.
    fn open_enumerated_array(&mut self, cur: BlockId) -> (ValueId, usize) {
        let (array, _) = self.emit(
            cur,
            Ty::Array,
            InstKind::ArrayNew {
                entries: Vec::new(),
            },
        );
        let slot = self.temporaries_mark();
        self.own_temporary(array);
        (array, slot)
    }

    /// Writes `row` at the integer `key` of the array staged at `slot`, and
    /// returns the array the write yields, which the slot now names. The row
    /// is a fresh producer whose one reference the array takes.
    fn put_enumerated_row(
        &mut self,
        cur: BlockId,
        slot: usize,
        array: ValueId,
        key: i64,
        row: ValueId,
    ) -> ValueId {
        let (key, _) = self.emit(cur, Ty::Int, InstKind::ConstInt(key));
        let array = self.emit_array_set(cur, array, key, row);
        self.retarget_temporary(slot, array);
        array
    }

    /// `Core\Program::classes` with `withAttribute` — `rule:programs/classes`'
    /// rows built at each evaluation: one `Core\Program\FoundClass` per listed
    /// class, whose `matches` is one `{attribute, member, target}` shape row
    /// per place the attribute is written, in the checker's order.
    ///
    /// A payload is an anonymous object a program can write to, so no row is
    /// shared between evaluations. Every value is staged until the object that
    /// takes it exists, and each row goes into its array as it is built
    /// ([`Self::open_enumerated_array`]), so an allocation that fails releases
    /// what was built before it.
    ///
    /// It spends, per evaluation and charged to the request: one row, one name
    /// and one `matches` array per listed class, and one shape row, two
    /// strings and one payload object per match. All are freed with the array.
    fn lower_found_rows_with(
        &mut self,
        classes: &[String],
        matches: &[Vec<nvs_types::FoundMatch>],
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let fields = vec![
            "attribute".to_owned(),
            "member".to_owned(),
            "target".to_owned(),
        ];
        let label = super::shape_class_label(&fields);
        let found: std::sync::Arc<str> = nvs_stdlib::FOUND_CLASS_NAME.into();
        let (mut array, slot) = self.open_enumerated_array(*cur);
        for ((index, class), key) in classes.iter().enumerate().zip(0_i64..) {
            let row_mark = self.temporaries_mark();
            let (mut list, list_slot) = self.open_enumerated_array(*cur);
            let places = matches.get(index).map_or(&[][..], Vec::as_slice);
            for (place, at) in places.iter().zip(0_i64..) {
                let place_mark = self.temporaries_mark();
                let (member, _) =
                    self.emit(*cur, Ty::Str, InstKind::ConstStr(place.member.clone()));
                self.own_transferred_temporary(member);
                let (target, _) = self.emit(
                    *cur,
                    Ty::Str,
                    InstKind::ConstStr(place.target.as_str().to_owned()),
                );
                self.own_transferred_temporary(target);
                let (payload, payload_ty) = self.emit_const_arg(&place.payload, None, env, *cur);
                if payload_ty.is_refcounted() {
                    self.own_transferred_temporary(payload);
                }
                let (entry, _) = self.emit_fallible(
                    *cur,
                    Ty::Object,
                    InstKind::New {
                        class: label.as_str().into(),
                        ctor: None,
                        args: crate::ir::Args::new(),
                    },
                    env,
                );
                self.forget_transferred_since(place_mark);
                self.emit_field_set(
                    *cur,
                    entry,
                    label.as_str().into(),
                    "attribute".into(),
                    payload,
                );
                self.emit_field_set(*cur, entry, label.as_str().into(), "member".into(), member);
                self.emit_field_set(*cur, entry, label.as_str().into(), "target".into(), target);
                self.record_shape_class(
                    label.clone(),
                    fields.clone(),
                    vec![payload_ty, Ty::Str, Ty::Str],
                );
                list = self.put_enumerated_row(*cur, list_slot, list, at, entry);
            }
            let (name, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr(class.clone()));
            self.own_transferred_temporary(name);
            let (desc, _) = self.emit(
                *cur,
                Ty::ClassDesc,
                InstKind::ClassDescConst {
                    class: class.as_str().into(),
                },
            );
            let (row, _) = self.emit_fallible(
                *cur,
                Ty::Object,
                InstKind::New {
                    class: found.clone(),
                    ctor: None,
                    args: crate::ir::Args::new(),
                },
                env,
            );
            self.forget_temporary(list_slot);
            self.forget_transferred_since(row_mark);
            self.emit_field_set(*cur, row, found.clone(), "name".into(), name);
            self.emit_field_set(*cur, row, found.clone(), "matches".into(), list);
            self.emit_field_set(*cur, row, found.clone(), "class".into(), desc);
            array = self.put_enumerated_row(*cur, slot, array, key, row);
        }
        self.forget_temporary(slot);
        (array, Ty::Array)
    }

    /// `Core\Router::url`/`::urlAbsolute` over a route name
    /// `nvs_types::links` resolved — `rule:routing/link-target-and-params-are-checked`
    /// 's link.
    ///
    /// Two arguments in and two out, and only the first is different: the
    /// written name is replaced by the *prepared path* the checker resolved it
    /// to, and `$params` is lowered exactly as `lower_static_call`'s `Core`
    /// branch would have lowered it. So this is not a fold — the call is still
    /// made, because percent-encoding a run-time value is run-time work — it is
    /// `rule:expressions/intrinsic-constant-arguments`'s *preparation*, with the lookup and the path's grammar
    /// paid once at compile time.
    ///
    /// `$params` is borrowed like every other `Core` argument
    /// (`InstKind::CoreCall`), and the prepared string is a temporary this
    /// frame owns, which is why the release below covers the whole run. Both
    /// go through [`Self::account_for_arg`] to get there: this arm builds its
    /// argument vector by hand rather than through
    /// [`Self::lower_call_args`](crate::lower::Lowering::lower_call_args), and
    /// a value lowered but never *staged* is one `release_temporaries_since`
    /// cannot see — without both lines below, `Core\Router::url(Users::show,
    /// ["id" => 7])` leaks its literal array once per call.
    /// `spawn script <path> with(…)` — `rule:security/isolate-shares-nothing`'s isolate spawn,
    /// as one [`InstKind::CoreCall`] answering a `Core\Script\Handle`.
    ///
    /// A `CoreCall` and not an `InstKind` of its own, which is the decision
    /// this arm records: a spawn is a call into native code that can throw,
    /// takes three values and answers one, and that is exactly what
    /// `nvs-codegen` already emits for a `Core` member — a variant of its own
    /// would buy a second shape in the backend for no behaviour. The symbol
    /// carries no registry row (`nvs_stdlib::script`'s module doc owns why),
    /// so nothing but this arm can reach it, which is what keeps `spawn
    /// script` syntax rather than a member with a keyword in front of it.
    ///
    /// Six arguments in a fixed order — the path, the `arguments:` value, the
    /// `output:` spelling, the `on:` placement, the `limits:` sub-cap and the
    /// `grants:` list — with the options the program omitted materialized to
    /// `null`, `"capture"` and `"here"`, the same way
    /// [`Self::lower_options_arg`] materializes an `rule:core-api/shape-rules` R2 bag's defaults.
    /// Every option the language accepts is carried, because one that is
    /// checked where it is written and then dropped is a narrowing the program
    /// asked for and did not get — `rule:security/isolate-budget-is-the-trees`.
    ///
    /// The `arguments:` value is **transferred**, alone among the three, because it
    /// is the one the isolate keeps: it crosses the boundary into the child's
    /// ownership root and this frame may not release it afterwards. The path
    /// and the output spelling are borrowed like every other `Core` argument.
    ///
    /// **Two symbols, one argument list.** `rule:security/isolate-shares-nothing`'s method entry
    /// takes `nvs_types::CORE_SCRIPT_SPAWN_METHOD` and differs in argument 0
    /// alone: a constant `Class::method` label instead of a lowered path
    /// expression, since what the child runs is a method of *this* unit and
    /// there is nothing for a resolver to compile. `nvs_stdlib::script`'s
    /// `SPAWN_METHOD_SYMBOL` owns why the fork is a second symbol rather than a
    /// fourth argument, and [`Self::spawn_method_entry`] is the fork itself.
    /// The method symbol does take a **last** argument the path form has no use
    /// for — the entry's parameter names, for `rule:security/isolate-shares-nothing`'s `arguments:`
    /// binding — and that one is a value the child needs rather than a branch
    /// this module already took.
    fn lower_spawn_script(
        &mut self,
        path: &Expr,
        options: &[SpawnOption],
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        // Starting the child is code that runs after every operand, so each
        // borrowed one is held until the start returns: `Later::then_code`.
        let mark = self.temporaries_mark();
        // `rule:security/isolate-shares-nothing`'s two entry forms, told apart by the operand's
        // own shape exactly as `nvs_types`' `check_entry` tells them apart —
        // and lowered to two symbols, because what differs is what the first
        // argument *means*: a path the child's resolver compiles, or a label
        // naming a method of the unit this frame is already running.
        let method = self.spawn_method_entry(path);
        let written = |key: SpawnOptionKey| options.iter().find(|opt| opt.key == key);
        // The option values in the order they lower, which is not the order
        // they were written: what each earlier operand is read after.
        let lowered_options: Vec<&Expr> = [
            SpawnOptionKey::Arguments,
            SpawnOptionKey::Output,
            SpawnOptionKey::On,
            SpawnOptionKey::Limits,
            SpawnOptionKey::Grants,
        ]
        .into_iter()
        .filter_map(|key| written(key).map(|opt| &opt.value))
        .collect();
        let after = |key: SpawnOptionKey| -> Vec<&Expr> {
            match written(key) {
                Some(opt) => lowered_options
                    .iter()
                    .skip_while(|e| !std::ptr::eq(**e, &opt.value))
                    .skip(1)
                    .copied()
                    .collect(),
                None => Vec::new(),
            }
        };
        let (path_v, path_ty) = match &method {
            // A constant, not the operand: a method reference
            // lowered as an expression would build a `callable` value, which is
            // the one thing `rule:security/isolate-shares-nothing` refuses to let cross a boundary. The label
            // is `nvs_runtime::call_static`'s own spelling.
            Some((label, _)) => self.emit(*cur, Ty::Str, InstKind::ConstStr(label.clone())),
            None => self.lower_expr(path, Some(Ty::Str), env, cur),
        };
        let aliasing = method.is_none()
            && self.borrowed_arg(
                OperandSite::Argument,
                path,
                (path_v, path_ty),
                ArgOwnership::Borrowed,
                Later::exprs(&lowered_options).then_code(true),
                *cur,
            );
        self.account_for_arg(path_v, path_ty, ArgOwnership::Borrowed, aliasing, *cur);

        let args_v = match written(SpawnOptionKey::Arguments) {
            Some(opt) => {
                let (v, ty) = self.lower_expr(&opt.value, Some(Ty::Tagged), env, cur);
                // Transferred, so it is retained at its read and needs no hold.
                let aliasing = self.borrowed_arg(
                    OperandSite::Argument,
                    &opt.value,
                    (v, ty),
                    ArgOwnership::Transferred,
                    Later::NONE,
                    *cur,
                );
                let v = self.coerce(*cur, v, ty, Ty::Tagged, env);
                // The one transferred argument. A value the frame still owns
                // is retained first, so the reference the child consumes is a
                // second one rather than this frame's only one.
                self.account_for_arg(v, Ty::Tagged, ArgOwnership::Transferred, aliasing, *cur);
                v
            }
            // A child that was passed nothing reads `null` from
            // `Core\Script::arguments()`, which is what a missing option means and
            // not an empty array: the two are distinguishable and a program
            // that passed `[]` said something different.
            None => {
                let (v, _) = self.emit(*cur, Ty::Null, InstKind::ConstNull);
                self.coerce(*cur, v, Ty::Null, Ty::Tagged, env)
            }
        };
        let output_v = match written(SpawnOptionKey::Output) {
            Some(opt) => {
                let (v, ty) = self.lower_expr(&opt.value, Some(Ty::Str), env, cur);
                let later = after(SpawnOptionKey::Output);
                let aliasing = self.borrowed_arg(
                    OperandSite::Argument,
                    &opt.value,
                    (v, ty),
                    ArgOwnership::Borrowed,
                    Later::exprs(&later).then_code(true),
                    *cur,
                );
                self.account_for_arg(v, ty, ArgOwnership::Borrowed, aliasing, *cur);
                v
            }
            // `rule:security/isolate-output-is-captured`, spelled here rather
            // than defaulted in the helper so that the default is visible in
            // the IR a reader dumps.
            None => {
                let (v, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr("capture".to_owned()));
                self.account_for_arg(v, Ty::Str, ArgOwnership::Borrowed, false, *cur);
                v
            }
        };
        let on_v = match written(SpawnOptionKey::On) {
            // Always one of two words: `nvs_types`' `check_placement` refuses
            // every other spelling, and every expression that is not a literal
            // at all, where it is written (`E0818`). So what crosses is the
            // word, and the seam on the other side has two of them to tell
            // apart rather than a core to be told about.
            Some(opt) => {
                let (v, ty) = self.lower_expr(&opt.value, Some(Ty::Str), env, cur);
                let later = after(SpawnOptionKey::On);
                let aliasing = self.borrowed_arg(
                    OperandSite::Argument,
                    &opt.value,
                    (v, ty),
                    ArgOwnership::Borrowed,
                    Later::exprs(&later).then_code(true),
                    *cur,
                );
                self.account_for_arg(v, ty, ArgOwnership::Borrowed, aliasing, *cur);
                v
            }
            // `rule:concurrency/on-worker-runs-the-child-on-another-core`'s
            // parent's core, spelled here for the `output:` default's reason:
            // the placement a reader dumps is the placement the child gets.
            None => {
                let (v, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr("here".to_owned()));
                self.account_for_arg(v, Ty::Str, ArgOwnership::Borrowed, false, *cur);
                v
            }
        };

        // The two narrowings, carried as the values the program wrote and read
        // on the other side of the seam (`nvs_stdlib::script`'s `limits_of` and
        // `grants_of`). Borrowed, where `arguments:` is transferred: neither value
        // crosses into the child, only the narrowing decoded from it — which is
        // also why they are lowered here rather than folded to constants, since
        // a sub-cap may be any expression of the shape's type.
        let limits_later = after(SpawnOptionKey::Limits);
        let limits_v = self.lower_spawn_narrowing(
            written(SpawnOptionKey::Limits),
            Later::exprs(&limits_later).then_code(true),
            env,
            cur,
        );
        let grants_v = self.lower_spawn_narrowing(
            written(SpawnOptionKey::Grants),
            Later::NONE.then_code(true),
            env,
            cur,
        );

        // `rule:security/isolate-shares-nothing` binds `arguments:`'s entries to the entry's own
        // parameters **by name**, which is a question only the declaration
        // answers — so the names travel with the label, as a fourth argument
        // the method symbol alone takes. Comma-separated in declaration order,
        // empty for an entry that declares none: a `ConstStr` costs the child
        // no parse of the unit it is about to call into, and
        // `nvs_runtime::MethodRow` cannot answer this at all (it has arity and
        // parameter tags, never names). It goes **last**, after the two
        // narrowings above, so that the argument the method form alone takes
        // stays the one at the end of the list.
        let mut call_args =
            crate::ir::Args::from([path_v, args_v, output_v, on_v, limits_v, grants_v]);
        if let Some((_, names)) = &method {
            let (names_v, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr(names.join(",")));
            self.account_for_arg(names_v, Ty::Str, ArgOwnership::Borrowed, false, *cur);
            call_args.push(names_v);
        }

        // No `Lowering::forget_transferred_since` here, and the omission is the
        // decision: `arguments:` is transferred to a *child that may never start*,
        // so this site's fault edge is built with the temporary still on the
        // stack and the landing block releases it. Every refusal on the way in
        // — a path no resolver answers, one the `script.spawn` grant does not
        // cover, an argument that may not cross — comes back as an `Err` from
        // the helper with nothing having taken the reference, which is the
        // opposite of an ordinary call, whose callee owns its arguments on its
        // throwing edge as much as on its normal one. `nvs_runtime::host`'s
        // `Host::start_isolate` is written to that rule and says so.
        let result = self.emit_fallible(
            *cur,
            Ty::Object,
            InstKind::CoreCall {
                symbol: if method.is_some() {
                    nvs_types::CORE_SCRIPT_SPAWN_METHOD
                } else {
                    nvs_types::CORE_SCRIPT_SPAWN
                },
                args: call_args,
                subject: None,
                proven: 0,
                plain: 0,
            },
            env,
        );
        self.release_temporaries_since(mark, *cur);
        result
    }

    /// One of `spawn script`'s two narrowing options — `limits:` or `grants:` —
    /// as the value the program wrote, and `null` for one it did not write.
    ///
    /// Borrowed rather than transferred, which is the difference from `arguments:`:
    /// what reaches the child is the sub-cap and the grant list decoded out of
    /// these, and the values themselves are read on the parent's side before any
    /// child exists.
    ///
    /// `null` for an option nobody wrote, and not an empty shape or an empty
    /// array, for the reason `arguments:` defaults to `null`: the two say different
    /// things. `grants: []` is a child that may ask for no capability at all,
    /// where no `grants:` at all leaves the parent's set as it stands.
    fn lower_spawn_narrowing(
        &mut self,
        written: Option<&SpawnOption>,
        later: Later<'_>,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> ValueId {
        let (v, ty, aliasing) = match written {
            Some(opt) => {
                let (v, ty) = self.lower_expr(&opt.value, Some(Ty::Tagged), env, cur);
                let aliasing = self.borrowed_arg(
                    OperandSite::Argument,
                    &opt.value,
                    (v, ty),
                    ArgOwnership::Borrowed,
                    later,
                    *cur,
                );
                (v, ty, aliasing)
            }
            None => {
                let (v, _) = self.emit(*cur, Ty::Null, InstKind::ConstNull);
                (v, Ty::Null, false)
            }
        };
        let v = self.coerce(*cur, v, ty, Ty::Tagged, env);
        self.account_for_arg(v, Ty::Tagged, ArgOwnership::Borrowed, aliasing, *cur);
        v
    }

    /// `Class::method` and the entry's parameter names, for a `spawn script`
    /// operand written as a method reference — and `None` for
    /// every other operand.
    ///
    /// The label is the *declaring* class and the method's own name — the
    /// spelling `nvs_runtime::call_static` looks a descriptor up by, and the one
    /// [`Self::lower_static_call`] builds for a direct call to the same target,
    /// so a method entry and an ordinary call reach one address by one route.
    ///
    /// The resolved call is read back out of the typed-expression table rather
    /// than re-derived from the syntax: a bare `Reports` in the operand resolves
    /// against the active namespace and imports, which is context only
    /// `nvs_types` and `nvs-hir` have (`nvs_types::expr_table`'s module docs).
    /// The **names** ride out of the same entry for the same reason: they are
    /// the resolved declaration's, and this frame holds a call site rather
    /// than a signature table.
    fn spawn_method_entry(&self, path: &Expr) -> Option<(String, Vec<String>)> {
        if !matches!(
            &path.kind,
            ExprKind::StaticCall {
                args: CallArgs::MethodRef,
                ..
            }
        ) {
            return None;
        }
        let Some(ExprInfo::CallableRef(call)) = self.exprs.lookup(path.span) else {
            panic!(
                "nvs-ir: a `spawn script` operand at {:?} is written as a static-method \
                 reference and has no resolved target recorded in the typed-expression table \
                 — did this program pass nvs_types::check_program with the same table? \
                 `nvs_types::expr::isolate`'s `check_entry` is what records one",
                path.span
            );
        };
        Some((call.label().to_string(), call.param_names.to_vec()))
    }

    /// `await <handle>` — the other half, as the second of the two symbols.
    ///
    /// The handle is **borrowed**, exactly as a `Core` member's receiver is:
    /// what the helper consumes is the request's table entry for the started
    /// isolate, not the object the program is holding, so the frame that wrote
    /// `$job` still owns `$job` afterwards. Awaiting one twice is therefore a
    /// throw from the helper rather than anything this arm can see.
    ///
    /// The answer is an `rule:types/object-top` shape value, which is an ordinary object with
    /// slots, so `$result->ok` on the next line lowers to the `SlotGet` a
    /// written anonymous object's read already lowers to — `nvs-ir` learns
    /// nothing here about where the shape came from.
    fn lower_await(&mut self, operand: &Expr, env: &mut Env, cur: &mut BlockId) -> (ValueId, Ty) {
        let mark = self.temporaries_mark();
        let (handle, ty) = self.lower_expr(operand, Some(Ty::Object), env, cur);
        let aliasing = self.sole_operand_borrowed(operand);
        self.account_for_arg(handle, ty, ArgOwnership::Borrowed, aliasing, *cur);
        let result = self.emit_fallible(
            *cur,
            Ty::Object,
            InstKind::CoreCall {
                symbol: nvs_types::CORE_SCRIPT_AWAIT,
                args: crate::ir::Args::from([handle]),
                subject: None,
                proven: 0,
                plain: 0,
            },
            env,
        );
        self.release_temporaries_since(mark, *cur);
        result
    }

    /// One resolved link call, as the prepared path plus whatever else its
    /// member takes.
    ///
    /// `signed` is `urlSigned`'s declared path pattern and `None` for the other
    /// two. It is a second constant argument rather than read back out of
    /// `prepared` because the prepared path has its enum spellings folded in,
    /// and the signature is over the pattern as declared
    /// (`rule:core-classes/router-signed-url`). A signing call also carries the
    /// `{keys, until}` shape, flattened here into one argument per declared
    /// field — `rule:core-api/shape-flattens-at-the-abi`'s ABI, reached by hand
    /// because this arm builds its argument vector by hand.
    fn lower_route_link(
        &mut self,
        prepared: &str,
        link: RouteLink,
        args: &CallArgs,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let RouteLink {
            absolute,
            signed,
            params_at,
            settings_at,
            handler,
        } = link;
        let mark = self.temporaries_mark();
        let (template, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr(prepared.to_owned()));
        // Not an aliasing read of anything: the prepared path is this frame's
        // own constant. Its header is immortal, so the release this stages is
        // a no-op at run time — it is here because the *rule* is that every
        // argument is accounted for, and an exception is what the next hand-
        // rolled argument list would copy.
        self.account_for_arg(template, Ty::Str, ArgOwnership::Borrowed, false, *cur);
        // The arity is the member's own and was checked in `nvs_types`, which
        // also recorded where `$params` and the signing settings were written.
        // A `name:` may write them in either order. They are evaluated in
        // written order and passed in parameter order.
        let CallArgs::List(list) = args else {
            panic!("nvs-ir: a resolved route link has a written argument list")
        };
        let mut lowered = crate::ir::Args::from([template]);
        // A route of another module: the handler follows the path, and the
        // server picks the mount that serves it.
        if let Some(handler) = &handler {
            let (handler, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr(handler.clone()));
            self.account_for_arg(handler, Ty::Str, ArgOwnership::Borrowed, false, *cur);
            lowered.push(handler);
        }
        if let Some(name) = &signed {
            let (name, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr(name.clone()));
            self.account_for_arg(name, Ty::Str, ArgOwnership::Borrowed, false, *cur);
            lowered.push(name);
        }
        // Building the link reads the parameters after everything here is
        // lowered, and an object among them can run code: `Later::then_code`.
        let mut settings = Vec::new();
        // An omitted `$params` is `[]`, evaluated after everything written, so
        // the settings, if any, come first.
        let settings_first = settings_at.filter(|at| params_at.is_none_or(|params| *at < params));
        let settings_last = settings_at.filter(|at| params_at.is_some_and(|params| *at > params));
        let params_expr = params_at.map(|at| &list[at].value);
        if let Some(at) = settings_first {
            let after: Vec<&Expr> = params_expr.into_iter().collect();
            self.lower_signing_settings(
                &list[at].value,
                Later::exprs(&after).then_code(true),
                env,
                cur,
                &mut settings,
            );
        }
        let params = match params_expr {
            Some(written) => {
                let (params, params_ty) = self.lower_expr(written, None, env, cur);
                let later = settings_last
                    .map(|at| Self::signing_fields(self.src, &list[at].value).to_vec())
                    .unwrap_or_default();
                let aliasing = self.borrowed_arg(
                    OperandSite::Argument,
                    written,
                    (params, params_ty),
                    ArgOwnership::Borrowed,
                    Later::exprs(&later).then_code(true),
                    *cur,
                );
                self.account_for_arg(params, params_ty, ArgOwnership::Borrowed, aliasing, *cur);
                params
            }
            None => {
                // The instruction a written `[]` lowers to. This frame owns
                // the one reference, and the call borrows it.
                let (params, _) = self.emit(
                    *cur,
                    Ty::Array,
                    InstKind::ArrayNew {
                        entries: Vec::new(),
                    },
                );
                self.account_for_arg(params, Ty::Array, ArgOwnership::Borrowed, false, *cur);
                params
            }
        };
        lowered.push(params);
        if let Some(at) = settings_last {
            let after = Later::NONE.then_code(true);
            self.lower_signing_settings(&list[at].value, after, env, cur, &mut settings);
        }
        lowered.extend(settings);
        let symbol = match (signed.is_some(), handler.is_some(), absolute) {
            (true, _, _) => nvs_types::CORE_ROUTE_LINK_SIGNED,
            (false, true, true) => nvs_types::CORE_ROUTE_LINK_MODULE_ABSOLUTE,
            (false, true, false) => nvs_types::CORE_ROUTE_LINK_MODULE,
            (false, false, true) => nvs_types::CORE_ROUTE_LINK_ABSOLUTE,
            (false, false, false) => nvs_types::CORE_ROUTE_LINK,
        };
        let result = self.emit_fallible(
            *cur,
            Ty::Str,
            InstKind::CoreCall {
                symbol,
                args: lowered,
                subject: None,
                proven: 0,
                plain: 0,
            },
            env,
        );
        self.release_temporaries_since(mark, *cur);
        result
    }

    /// `urlSigned`'s `{keys, until}` argument, as the two ABI arguments
    /// `rule:core-api/shape-flattens-at-the-abi` makes it.
    ///
    /// The names and their order are `nvs_stdlib::signature::SIGNING`'s, which
    /// is the one place the shape is declared; both fields are required
    /// (`rule:core-api/a-lifetime-is-written` is why `until` has no default),
    /// so there is no omission to materialize and nothing here reads a default.
    /// Each is lowered with no expectation and borrowed, which is what
    /// `Self::lower_fixed_arg` does for any `Core` parameter with no single IR
    /// representation: a helper's slot is a whole `Value` that `nvs-codegen`
    /// writes from the argument's own representation.
    ///
    /// # Panics
    ///
    /// Panics for an argument that is not an anonymous object, or one missing
    /// either field: `nvs_types::check_program` reports `E_OPTIONS_NOT_AN_ANON_OBJECT`
    /// for the first and a shape mismatch for the second, exactly as
    /// [`Self::lower_options_arg`] trusts it to.
    fn lower_signing_settings(
        &mut self,
        written: &Expr,
        after: Later<'_>,
        env: &mut Env,
        cur: &mut BlockId,
        out: &mut Vec<ValueId>,
    ) {
        let [keys, until] = Self::signing_fields(self.src, written);
        // Each field is read after the fields that follow it and after the
        // arguments lowered once the settings are done.
        let keys_later: Vec<&Expr> = std::iter::once(until).chain(after.iter()).collect();
        let keys_later = Later::exprs(&keys_later).then_code(after.runs_code());
        for (value, later) in [(keys, keys_later), (until, after)] {
            let (v, ty) = self.lower_expr(value, None, env, cur);
            let aliasing = self.borrowed_arg(
                OperandSite::Argument,
                value,
                (v, ty),
                ArgOwnership::Borrowed,
                later,
                *cur,
            );
            self.account_for_arg(v, ty, ArgOwnership::Borrowed, aliasing, *cur);
            out.push(v);
        }
    }

    /// The `keys` and `until` field values of `urlSigned`'s settings, in the
    /// order they lower. See [`Self::lower_signing_settings`] for its panics.
    fn signing_fields<'e>(src: &nvs_diagnostics::SourceFile, written: &'e Expr) -> [&'e Expr; 2] {
        let ExprKind::AnonObject(fields) = &written.kind else {
            panic!(
                "nvs-ir: `Core\\Router::urlSigned`'s settings lowered from something that is not \
                 an anonymous object — nvs_types::check_program is trusted to have reported \
                 E_OPTIONS_NOT_AN_ANON_OBJECT"
            )
        };
        ["keys", "until"].map(|name| {
            let field = fields
                .iter()
                .find(|field| span_text(src, field.name) == name)
                .unwrap_or_else(|| {
                    panic!(
                        "nvs-ir: `Core\\Router::urlSigned`'s settings omitted `{name}`, which \
                         nvs_stdlib::signature::SIGNING declares with no default"
                    )
                });
            &field.value
        })
    }

    /// `$match->is(Shop::show)` with the reference folded to `handler`: the
    /// receiver and the label, passed to `nvs_types::CORE_ROUTE_IS`. Both are
    /// borrowed, as every argument to a `Core` member is.
    /// `$class->create(...)` on a `Core\Program\FoundClass` row —
    /// `rule:programs/classes`' `create()`.
    ///
    /// The row's hidden `class` slot is the listed class's descriptor, and the
    /// call is a virtual call of that class's static `create` method for `C`
    /// ([`super::found_create_method`]), which the link made for every class a
    /// query with this `C` lists. The descriptor is read before any argument
    /// runs, so a fresh row is released at once. The arguments are transferred,
    /// as to any compiled method.
    ///
    /// It costs the `new` the method runs, one slot read, one method lookup by
    /// name and one indirect call.
    fn lower_found_create_call(
        &mut self,
        object: &Expr,
        nullsafe: bool,
        params: std::sync::Arc<[TypeId]>,
        args: &CallArgs,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let method: std::sync::Arc<str> =
            super::found_create_method(&params, self.checked_types).into();
        let sig = ArgSig::of_params(params);
        let checked_types = self.checked_types;
        let mark = self.temporaries_mark();
        let (row, row_ty, guard) =
            self.open_nullsafe(object, nullsafe, ReceiverProof::Proven, env, cur);
        let (lsb, _) = self.emit(
            *cur,
            Ty::ClassDesc,
            InstKind::FieldGet {
                object: row,
                class: nvs_stdlib::FOUND_CLASS_NAME.into(),
                field: "class".into(),
            },
        );
        if row_ty.is_refcounted() && !self.sole_operand_borrowed(object) {
            self.emit_release(*cur, row);
        }
        let values = self
            .lower_call_args(
                args,
                &sig,
                checked_types,
                ArgOwnership::Transferred,
                env,
                cur,
            )
            .values;
        self.forget_transferred_since(mark);
        let (v, ty) = self.emit_fallible(
            *cur,
            Ty::Object,
            InstKind::CallVirtual {
                lsb,
                method,
                fallback: None,
                receiver: None,
                args: values,
            },
            env,
        );
        self.release_temporaries_since(mark, *cur);
        self.close_nullsafe(guard, v, ty, env, cur)
    }

    fn lower_route_is(
        &mut self,
        object: &Expr,
        nullsafe: bool,
        handler: &str,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let mark = self.temporaries_mark();
        let (object_v, receiver_ty, guard) =
            self.open_nullsafe(object, nullsafe, ReceiverProof::Proven, env, cur);
        if receiver_ty.is_refcounted() && !self.sole_operand_borrowed(object) {
            self.own_temporary(object_v);
        }
        let (label, _) = self.emit(*cur, Ty::Str, InstKind::ConstStr(handler.to_owned()));
        // The label's header is immortal, so this release is a no-op at run
        // time; see `Self::lower_route_link`.
        self.account_for_arg(label, Ty::Str, ArgOwnership::Borrowed, false, *cur);
        let (v, ty) = self.emit_fallible(
            *cur,
            Ty::Bool,
            InstKind::CoreCall {
                symbol: nvs_types::CORE_ROUTE_IS,
                args: crate::ir::Args::from([object_v, label]),
                subject: None,
                proven: 0,
                plain: 0,
            },
            env,
        );
        self.release_temporaries_since(mark, *cur);
        self.close_nullsafe(guard, v, ty, env, cur)
    }

    /// `$obj->method(...)`/`$this->method(...)` — the receiver is
    /// lowered like any other expression (for `$this`, that's just an
    /// `Env` lookup, since `lower_method` already seeded it as the
    /// implicit parameter 0); the resolved target itself still comes
    /// from `self.exprs`, exactly like a static call/`new` below.
    fn lower_method_call(
        &mut self,
        object: &Expr,
        nullsafe: bool,
        args: &CallArgs,
        expr: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        // `rule:types/erased-member-access`'s deferral: a `mixed` receiver resolved to no
        // signature at all and was recorded as the name alone, so the call is
        // dispatched on the value rather than on a class this frame could
        // name. Taken before the resolved arm because it is the *absence* of a
        // resolution that selects it.
        if let Some(ExprInfo::ErasedCall { name }) = self.exprs.lookup(expr.span) {
            let name = name.clone();
            return self.lower_erased_method_call(
                object,
                nullsafe,
                (&name, expr.span),
                args,
                env,
                cur,
            );
        }
        // `rule:types/callable-is-the-only-function-type`'s `bind`, `bindTo` and `call`,
        // which no class declares, so no `ExprInfo::Call` names them.
        if let Some(ExprInfo::CallableRebind { call }) = self.exprs.lookup(expr.span) {
            let call = *call;
            return self.lower_callable_rebind(object, nullsafe, call, args, env, cur);
        }
        // `rule:types/callable-values`'s `$obj->method(...)`, which names the member rather
        // than calling it. Taken before the resolved arm for the erased one's
        // reason: it is the *variant* that selects it, and both carry the
        // same `ResolvedCall`.
        if let Some(ExprInfo::CallableRef(call)) = self.member_record(expr.span) {
            let call = call.clone();
            return self.lower_object_method_ref(&call, (object, nullsafe), expr, env, cur);
        }
        // `rule:programs/classes`' `create()`, which calls the `create` method
        // of the class the row holds.
        if let Some(ExprInfo::FoundCreate { params, .. }) = self.exprs.lookup(expr.span) {
            let params = params.clone();
            return self.lower_found_create_call(object, nullsafe, params, args, env, cur);
        }
        // `Core\Router\Match::is` over a written method reference, folded in
        // `nvs check` to the method's label. The reference is not lowered, so
        // an instance method needs no object.
        if let Some(ExprInfo::RouteIs { handler, .. }) = self.exprs.lookup(expr.span) {
            let handler = handler.clone();
            return self.lower_route_is(object, nullsafe, &handler, env, cur);
        }
        // `rule:types/a-member-every-class-of-a-union-declares`: one branch per
        // class, each the call that class alone makes, `$u->m(...)` included.
        if let Some(ExprInfo::UnionMember { arms }) = self.member_record(expr.span) {
            return self.lower_union_member(
                object,
                nullsafe,
                arms,
                false,
                expr,
                env,
                cur,
                |this, env, cur| this.lower_method_call(object, false, args, expr, env, cur),
            );
        }
        let Some(ExprInfo::Call(call)) = self.member_record(expr.span) else {
            panic!(
                "nvs-ir: an instance method call at {:?} has no resolved target \
                 recorded in the typed-expression table — did this program pass \
                 nvs_types::check_program with the same table? Every receiver naming \
                 no class is either refused where it is written (`E0477`) or, for the \
                 `mixed` `rule:types/conversion` makes the one unchecked position, recorded as \
                 `ExprInfo::ErasedCall` and lowered above; a receiver that does name \
                 a class and calls a member it has not got is `E0405` there too, \
                 `Core` included, since the registry is the whole roster of `Core` \
                 (`nvs_types::core_lib`). `rule:types/callable-values`'s \
                 `$obj->method(...)` records `ExprInfo::CallableRef` instead, because \
                 it names the member rather than calling it, and is answered by \
                 `Lowering::lower_method_ref` above",
                expr.span
            );
        };
        // Row `property-getter` of `crate::forms`: a direct call whose one
        // body is `return $this->p;` is the read that body makes, observer and
        // unset test included. Under the debug switch the call stays, so the
        // body keeps its statement probe. A call is a fresh producer, so no
        // consumer retains its result: where the receiver is durable the slot
        // read borrows, and it takes the reference the body's `return` would
        // have taken. A receiver that is itself a temporary, and an observer,
        // already make the read its own (`Self::lower_class_property_read`).
        if cheaper_forms_on()
            && self.debug.is_none()
            && !self.exprs.makes_classes_at_run_time()
            && let Some(read) = &call.reads_property
        {
            let facts = ClassPropertyRead {
                class: read.class.shared(),
                name: &read.name,
                ty: read.ty,
                get: None,
                observer: read.observer.clone(),
                narrowed: None,
            };
            // A read that holds its receiver across `initProperty` gives its
            // own reference too.
            let initializes = self.exprs.read_may_find_unset(&facts.class, &read.name)
                && self.init_can_free(object);
            let borrowed =
                read.observer.is_none() && !initializes && self.sole_operand_borrowed(object);
            let (v, ty) =
                self.lower_class_property_read(object, nullsafe, facts, expr.span, env, cur);
            if borrowed && ty.is_refcounted() {
                self.emit_retain(*cur, v);
            }
            return (v, ty);
        }
        // A member of a `Core`-owned class is native Rust behind a
        // helper symbol, exactly as a static `Core` member is — the
        // same `InstKind::CoreCall`, the same borrowed arguments, with
        // the receiver in argument slot 0. Resolved through the
        // identical `ResolvedCall` up to this point, which is why
        // `nvs_types` seeds a signature table rather than special-
        // casing `Core`; see `nvs_stdlib::registry::CoreTy::Instance`.
        if let Some(symbol) = nvs_types::core_symbol_of(&call.class, &call.method) {
            let sig = ArgSig::of_helper(call);
            let return_ty = erase_checked_ty(call.return_ty, self.checked_types);
            // A member answering a shape hands back an object of the class
            // that shape's field names name, so the result's own per-slot
            // representations belong on it — see
            // `Lowering::record_core_result_shape`.
            self.record_core_result_shape(call.return_ty);
            let checked_types = self.checked_types;
            // A member on `nvs_stdlib::registry::WRITTEN_CLASS_MEMBERS` is
            // handed what its call site wrote as a type argument — and that
            // block of three goes *ahead of the receiver*, which is the order
            // that roster's docs state and the one
            // `Lowering::lower_method_ref` already emits.
            // `Lowering::written_type_constants` owns the block, including why
            // it is emitted before the receiver is opened.
            let written_class =
                nvs_types::core_takes_written_class(call.class.as_str(), &call.method)
                    .then(|| self.written_type_constants(*cur, call));
            // A member on `nvs_stdlib::registry::SOURCE_MEMBERS` is handed
            // where it was called, as argument 0 — `Lowering::producer_source`
            // owns the position and why it is emitted here.
            let source = nvs_types::core_takes_source(call.class.as_str(), &call.method)
                .then(|| self.producer_source(*cur));
            // A member on `nvs_stdlib::registry::CALL_SITE_MEMBERS` is handed
            // the class this call is written inside, as its *last* argument —
            // that roster owns the position and `Lowering::call_site` the
            // constant. Emitted here with the block above, before the receiver
            // is opened, and pushed last below.
            let site = nvs_types::core_takes_call_site(call.class.as_str(), &call.method)
                .then(|| self.call_site(*cur, expr.span));
            // A `Core\Db` member that sends a statement, and every member on
            // `nvs_stdlib::registry::RECORDED_SITE_MEMBERS`, is handed its call
            // site's id as its last argument — `nvs_stdlib::registry::QUERY_SITE_MEMBERS`
            // owns the position and `Lowering::query_site_constant` the constant.
            let query_site = nvs_types::core_records_site(call.class.as_str(), &call.method)
                .then(|| self.query_site_constant(*cur, expr.span));
            // A member on `nvs_stdlib::registry::PREPARED_MEMBERS` is handed
            // what the checker prepared out of its written literal, as argument
            // 0 — `Lowering::prepared_constant` owns the position, the lookup
            // and why the slot is written for a call that prepared nothing.
            let prepared = nvs_types::core_takes_prepared(call.class.as_str(), &call.method)
                .then(|| self.prepared_constant(*cur, expr.span));
            let mark = self.temporaries_mark();
            let (object_v, receiver_ty, guard) =
                self.open_nullsafe(object, nullsafe, ReceiverProof::Proven, env, cur);
            // The receiver is borrowed like every other argument to a
            // `Core` member, so a *freshly built* one — a nested
            // call's own result — has no other owner and this frame
            // owes its release. A receiver read out of a local or a
            // field is that binding's to release, unless an argument or the
            // member's own run can free it: `Self::borrowed_arg` then retains
            // it and it is staged as a fresh one. Staged *before* the
            // arguments, since it is already in flight while they are
            // evaluated and an argument that throws has to drop it.
            let later = Self::call_arg_exprs(args).then_code(sig.runs_code);
            if receiver_ty.is_refcounted()
                && !self.borrowed_arg(
                    OperandSite::Receiver,
                    object,
                    (object_v, receiver_ty),
                    ArgOwnership::Borrowed,
                    later,
                    *cur,
                )
            {
                self.own_temporary(object_v);
            }
            // A member on `nvs_stdlib::registry::WRITTEN_ENUM_MEMBERS` is
            // handed the enum its call site wrote, by name, as argument 0 —
            // `Lowering::written_enum_constant` owns why it is staged here,
            // inside the guard, rather than with the constants above.
            let written_enum =
                nvs_types::core_takes_written_enum(call.class.as_str(), &call.method)
                    .then(|| self.written_enum_constant(*cur, call));
            // A member on `nvs_stdlib::registry::ROUTE_ATTRIBUTE_MEMBERS` is
            // handed the payloads its call site folded, as argument 0, staged
            // where the enum name above is and for its reason.
            let route_attributes =
                nvs_types::core_takes_route_attributes(call.class.as_str(), &call.method)
                    .then(|| self.route_attributes_constant(*cur, call, env));
            let LoweredArgs { values, .. } =
                self.lower_call_args(args, &sig, checked_types, ArgOwnership::Borrowed, env, cur);
            let mut arg_values = crate::ir::Args::new();
            arg_values.extend(prepared);
            arg_values.extend(source);
            arg_values.extend(written_class.into_iter().flatten());
            arg_values.extend(written_enum);
            arg_values.extend(route_attributes);
            arg_values.push(object_v);
            // The first declared parameter's slot, after the receiver and every
            // prepared argument. `crate::ownership` reads it.
            let subject = (!values.is_empty())
                .then(|| u32::try_from(arg_values.len()).expect("an argument count fits u32"));
            arg_values.extend(values);
            arg_values.extend(site);
            arg_values.extend(query_site);
            let (v, ty) = self.emit_fallible(
                *cur,
                return_ty,
                InstKind::CoreCall {
                    symbol,
                    args: arg_values,
                    subject,
                    proven: 0,
                    plain: 0,
                },
                env,
            );
            self.release_temporaries_since(mark, *cur);
            return self.close_nullsafe(guard, v, ty, env, cur);
        }
        // Row `named-method-call` of `crate::forms`: one body at or below the
        // receiver's static class is called by its own label. A program that
        // makes a class while it runs keeps every call virtual
        // (`ExprTypeTable::makes_classes_at_run_time`).
        let direct = call
            .direct
            .clone()
            .filter(|_| cheaper_forms_on() && !self.exprs.makes_classes_at_run_time());
        // The resolved call's own label, built once across every lowering of
        // the file, unless the direct body is on another class.
        let target_label = match &direct {
            Some(class) if *class != call.class => class.member_shared(&call.method),
            _ => std::sync::Arc::clone(call.label()),
        };
        let sig = ArgSig::of(call);
        let return_ty = erase_checked_ty(call.return_ty, self.checked_types);
        let checked_types = self.checked_types;
        let is_static = call.is_static;
        // The receiver and every argument are transferred, and the callee owns
        // them only from the `Call` below — see
        // `Lowering::forget_transferred_since`. Taken before the receiver, for
        // the reason `Lowering::temporaries_mark` gives.
        let mark = self.temporaries_mark();
        // `?->` guards everything below on the receiver not being
        // `null`; `->` opens no guard at all.
        let (object_v, receiver_ty, guard) =
            self.open_nullsafe(object, nullsafe, self.receiver_proof(call), env, cur);
        // A `static` method reached through an instance
        // (`$obj->staticMethod()`, which PHP allows) takes no
        // receiver: its parameter 0 is the *called* class, which here
        // is the receiver's own — see `nvs_runtime::object`'s module
        // docs. Nothing is retained for it; a descriptor is not
        // refcounted. A fresh receiver has no other reader, so it is released
        // once its class is read, or on the edge the check throws on.
        let class_mark = self.temporaries_mark();
        if is_static {
            let borrowed = self.sole_operand_borrowed(object);
            self.account_for_arg(
                object_v,
                receiver_ty,
                ArgOwnership::Borrowed,
                borrowed,
                *cur,
            );
        }
        // An enum's static method and a static method an `extend` block adds
        // take a `0` in slot 0 (`super::lower_method_of`).
        let receiver_v =
            if is_static && (call.added_to().is_some() || self.enums.get(&call.class).is_some()) {
                // An enum's static method, reached through a case: slot 0 takes
                // the `0` every call of one passes (`lower_method_of`).
                self.emit(*cur, Ty::Int, InstKind::ConstInt(0)).0
            } else if is_static {
                // `rule:classes/revocable-objects`: the call uses the object to
                // find its class, and that is a use, so a revoked one throws.
                self.emit_revoked_check(*cur, object_v, receiver_ty, call.class.as_str(), env);
                let (v, _) = self.emit(
                    *cur,
                    Ty::ClassDesc,
                    InstKind::ClassDescOf { object: object_v },
                );
                v
            } else {
                // The receiver is parameter 0, so it is an ordinary
                // argument for ownership purposes: Novis's convention is
                // that the caller retains an aliasing argument and the
                // callee releases every refcounted parameter at scope exit
                // (see `Self::release_all_locals`). `$this->m()` and
                // `$obj->m()` both read an existing slot, so both need the
                // retain `Self::lower_call_args` already inserts for one.
                let aliasing = self.sole_operand_borrowed(object);
                self.account_for_arg(
                    object_v,
                    receiver_ty,
                    ArgOwnership::Transferred,
                    aliasing,
                    *cur,
                );
                object_v
            };
        if is_static {
            self.release_temporaries_since(class_mark, *cur);
        }
        // `rule:classes/revocable-objects`: a call of a revoked object throws
        // before its arguments run. `revoke()` and `isRevoked()` compile no
        // check, and the receiver is staged above, so a throw releases it.
        let intrinsic =
            call.class.as_str() == "Revocable" && matches!(&*call.method, "revoke" | "isRevoked");
        if !is_static && !intrinsic {
            let class = call.receiver_class().as_str();
            self.emit_revoked_check(*cur, object_v, receiver_ty, class, env);
        }
        // Every `inout $x` this call stages is written back below, in the block the
        // call returns into — inside the `?->` guard when there is one, since
        // a receiver that was `null` ran no callee and wrote nothing back. See
        // `Lowering::pending_refs`.
        let staged_refs = self.pending_refs_mark();
        let arg_values = self
            .lower_call_args(
                args,
                &sig,
                checked_types,
                ArgOwnership::Transferred,
                env,
                cur,
            )
            .values;
        // `rule:classes/revocable-objects`: `revoke()` and `isRevoked()` are run
        // by the runtime, not by a compiled body, and a call of either compiles
        // no revoked check. The receiver was transferred as a callee's would
        // be, so it is released here, where a callee would release it.
        if !is_static && intrinsic {
            self.forget_transferred_since(mark);
            let (v, ty) = if &*call.method == "revoke" {
                let site = self.call_site(*cur, expr.span);
                self.emit(
                    *cur,
                    Ty::Void,
                    InstKind::Revoke {
                        object: object_v,
                        site,
                    },
                )
            } else {
                self.emit(*cur, Ty::Bool, InstKind::IsRevoked { object: object_v })
            };
            self.emit_release(*cur, object_v);
            self.flush_ref_writebacks(staged_refs, (v, ty), env, cur);
            return self.close_nullsafe(guard, v, ty, env, cur);
        }
        // `rule:classes/comparable-is-same-class-only`: a call that resolved to
        // `Comparable::compareTo` itself may hold a receiver and an argument of
        // different classes, and the implementor's `compareTo(self $other)`
        // would read the argument as its own class. So the two run-time classes
        // are compared first, as an ordering does
        // ([`Self::lower_object_comparison`]). The receiver and the argument
        // are still this frame's temporaries here, so the throw releases them.
        if &*call.method == "compareTo"
            && !is_static
            && call.class.as_str() == "Comparable"
            && let [other] = arg_values[..]
        {
            self.emit_same_class_check(object_v, other, "`compareTo`", expr.span, env, cur);
        }
        // Two shapes have no static answer, and both take the
        // receiver's own class instead.
        //
        // A resolved declaration with **no body** names no compiled
        // function at all — an `abstract` method, or the interface
        // method an interface *default* body calls back into
        // (`$this->name()` inside `Greets::greet`).
        //
        // A resolved declaration some subtype **overrides** names the
        // wrong one: `$base->m()` on a value that is really a `Child`
        // must run `Child::m`. `nvs_types` answers that whole-program
        // question once (`ResolvedCall::overridden`), so the ordinary
        // case — a method nothing overrides — still binds straight to
        // a label and pays nothing. A `static` method reached through
        // an instance binds the same way, to the object's class
        // (`rule:statements/static-is-a-member-modifier`), and its slot 0
        // carries that class's descriptor rather than a receiver.
        let late_bound = direct.is_none() && (!call.has_body || call.overridden);
        let kind = if late_bound {
            let lsb = if is_static {
                receiver_v
            } else {
                self.emit(
                    *cur,
                    Ty::ClassDesc,
                    InstKind::ClassDescOf { object: object_v },
                )
                .0
            };
            InstKind::CallVirtual {
                lsb,
                method: call.method.clone(),
                fallback: call.has_body.then_some(target_label),
                receiver: if is_static { None } else { Some(receiver_v) },
                args: arg_values,
            }
        } else {
            InstKind::Call {
                target: target_label,
                receiver: Some(receiver_v),
                args: arg_values,
            }
        };
        // From the instruction below onward the callee owns every transferred
        // argument — its own exit sweep releases them on its throwing edge as
        // much as on its normal one — so they leave the stack *before* the
        // call's own fault edge is built, and after every fallible
        // instruction that evaluated them.
        self.forget_transferred_since(mark);
        let (v, ty) = self.emit_fallible(*cur, return_ty, kind, env);
        self.flush_ref_writebacks(staged_refs, (v, ty), env, cur);
        self.close_nullsafe(guard, v, ty, env, cur)
    }

    /// `parent::method`/`self::method`/`Class::method`.
    ///
    /// Written like a static call, but *not* necessarily one: PHP's
    /// `parent::constructor(...)` and `self::helper()` invoke an
    /// instance method on the enclosing `$this` whenever the resolved
    /// target is not declared `static`. So the receiver is decided by
    /// `ResolvedCall::is_static` rather than by the `::` in the source
    /// — passing `null` to a method that reads `$this` would be a
    /// null-pointer write into a field slot, not a diagnostic.
    ///
    /// The `::`'s left-hand side decides the *called* class the callee
    /// sees (`nvs_runtime::object`'s late-static-binding decision):
    /// `Foo::m()` sets it to `Foo`, `self::`/`parent::` forward this
    /// frame's, and `static::m()` additionally resolves the target
    /// itself at run time through `InstKind::CallVirtual`.
    fn lower_static_call(
        &mut self,
        class: &Expr,
        args: &CallArgs,
        expr: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        // `rule:types/callable-values`'s `Class::method` — as for an instance call, the
        // variant is what selects this and the resolved facts are the same.
        if let Some(ExprInfo::CallableRef(call)) = self.exprs.lookup(expr.span) {
            let call = call.clone();
            if !nvs_types::is_written_class_side(class) {
                // The class side is written first and evaluated first, as at the call.
                let (desc, _) = self.lower_expr(class, Some(Ty::ClassDesc), env, cur);
                return self.lower_method_ref_on_a_class_reference(&call, desc, expr, env, cur);
            }
            // `static::m` over a static `m` binds late, as `static::m()`
            // does: the callable keeps this frame's called class and runs that
            // class's `m` (`rule:types/callable-values`).
            if matches!(class.kind, ExprKind::StaticExpr) && call.is_static {
                let desc = self.lsb();
                return self.lower_method_ref_on_a_class_reference(&call, desc, expr, env, cur);
            }
            let receiver = (!call.is_static).then(|| {
                let &(v, ty) = env.get("this").unwrap_or_else(|| {
                    panic!(
                        "nvs-ir: `{}::{}` is named as a callable at {:?} and is not \
                         static, from a frame with no `$this` — nvs_types is expected \
                         to have refused that, as it does for the call spelling",
                        call.class, call.method, expr.span
                    )
                });
                (v, ty, true)
            });
            return self.lower_method_ref(&call, receiver, expr, env, cur);
        }
        // `rule:types/class-reference-sites`'s `$cls::f`, which is the same resolved call
        // reached through a value rather than a name — see
        // [`Self::lower_static_call_on_a_class_reference`].
        if let Some(ExprInfo::ClassRefCall(call)) = self.exprs.lookup(expr.span) {
            return self.lower_static_call_on_a_class_reference(class, args, call, env, cur);
        }
        let Some(ExprInfo::Call(call)) = self.exprs.lookup(expr.span) else {
            panic!(
                "nvs-ir: a static call at {:?} has no resolved target recorded in the \
                 typed-expression table — did this program pass \
                 nvs_types::check_program with the same table? `rule:types/callable-values`'s \
                 `Class::method` records `ExprInfo::CallableRef` rather than \
                 `Call` — it names the member rather than calling it, and is answered \
                 by `Lowering::lower_method_ref` above",
                expr.span
            );
        };
        // A Tier 0 `Core` member is native Rust behind a helper
        // symbol, not a compiled Novis function, so it takes a
        // different instruction and a different argument-ownership
        // rule — see `InstKind::CoreCall`, which owns both. Resolved
        // through the identical `ResolvedCall` up to this point,
        // which is the whole reason `nvs_types` seeds a signature
        // table rather than special-casing `Core` at each call site.
        if let Some(symbol) = nvs_types::core_symbol_of(&call.class, &call.method) {
            // `Core\Script::finish()` carries a row so the checker can resolve
            // and type it, and is the one row no site ever calls: its symbol is
            // the label the raise is recognised by, and `Self::lower_finish`
            // seals the block with the throw that ends the script instead.
            // `nvs_stdlib::script`'s own symbol doc is the home of why the
            // helper behind that address exists at all.
            if symbol == nvs_types::CORE_SCRIPT_FINISH {
                return self.lower_finish(env, cur);
            }
            // `Core\Math::quotient` is no call at all: it is `BinOp::IntDiv`,
            // which `nvs-codegen` emits inline with the helper's two throws.
            if symbol == nvs_types::CORE_MATH_INT_DIV {
                let sig = ArgSig::of_helper(call);
                let checked_types = self.checked_types;
                let lowered = self.lower_call_args(
                    args,
                    &sig,
                    checked_types,
                    ArgOwnership::Borrowed,
                    env,
                    cur,
                );
                if let [lhs, rhs] = lowered.values[..] {
                    return self.emit_raising(
                        *cur,
                        Ty::Int,
                        InstKind::BinOp {
                            op: BinOp::IntDiv,
                            lhs,
                            rhs,
                        },
                        env,
                    );
                }
                panic!(
                    "nvs-ir: `Core\\Math::quotient` lowered {} arguments — its registry row \
                     declares two `int`s",
                    lowered.values.len()
                );
            }
            // A `Core\Str::format` call the checker took apart is no call at
            // all — `Self::lower_format_pieces`.
            if let Some(pieces) = self.exprs.format_pieces(expr.span)
                && let nvs_syntax::ast::CallArgs::List(list) = args
            {
                let pieces = pieces.to_vec();
                if pieces.iter().any(|piece| {
                    matches!(piece, nvs_types::expr_table::FormatPiece::Rendered { .. })
                }) {
                    return self.lower_rendered_format(&pieces, list, env, cur);
                }
                return self.lower_format_pieces(&pieces, list, env, cur);
            }
            if cheaper_forms_on()
                && let Some(set) = crate::forms::filter_contains(expr, self.exprs, self.src)
                && let Some(lowered) = self.lower_set_form(call, set, env, cur)
            {
                let text = format!(
                    r"Core\Arr::{}({}, {})",
                    set.method,
                    span_text(self.src, set.a.span),
                    span_text(self.src, set.b.span)
                );
                self.form_infos.push(crate::forms::Recorded::info(
                    expr.span,
                    "filter-contains",
                    text,
                ));
                return lowered;
            }
            // Rows `first-of-filter`, `first-key-of-filter` and
            // `any-of-filter`: emitted as written and recorded, and
            // `crate::forms::run` decides from the callback. Under the debug
            // switch the callback runs for every entry, as written.
            if cheaper_forms_on()
                && self.debug.is_none()
                && let Some(filter) = crate::forms::of_filter(expr, self.exprs)
                && let Some(fast) = nvs_types::core_symbol_of(&call.class, filter.fast)
            {
                let text = filter.text(self.src, filter.negated);
                let lowered = self.lower_core_call(call, symbol, args, None, expr.span, env, cur);
                self.form_candidates.push(crate::ir::FormCandidate {
                    span: expr.span,
                    row: filter.row,
                    result: lowered.0,
                    fast,
                    negated: filter.negated,
                    text,
                    by: None,
                });
                return lowered;
            }
            // Rows `comparator-by` and `comparator-by-desc`: the call is
            // emitted as written, the `by` function is lowered beside the
            // comparator, and `crate::forms::run` decides from the callback.
            if cheaper_forms_on()
                && self.debug.is_none()
                && let Some(form) =
                    crate::forms::comparator_by(expr, self.exprs, self.src, self.checked_types)
            {
                self.by_twin = Some((form.comparator.span, form.by, form.ret));
                let lowered = self.lower_core_call(call, symbol, args, None, expr.span, env, cur);
                self.by_twin = None;
                if let Some(mut twin) = self.twin_made.take() {
                    twin.slots = form.slots;
                    twin.desc = form.desc;
                    self.form_candidates.push(crate::ir::FormCandidate {
                        span: expr.span,
                        row: form.row,
                        result: lowered.0,
                        fast: symbol,
                        negated: false,
                        text: form.text,
                        by: Some(twin),
                    });
                }
                return lowered;
            }
            // Rows `contains-of-keys` and `contains-of-values`. The fast call
            // is over `m` and the written needle, so its argument list is a
            // copy of those two written arguments. While compiling, that
            // spends one clone of each argument's tree per matched call.
            if cheaper_forms_on()
                && let Some(contains) =
                    crate::forms::contains_over_keys_or_values(expr, self.exprs, self.checked_types)
            {
                let fast_args =
                    CallArgs::List(vec![contains.subject.clone(), contains.needle.clone()]);
                let form = crate::forms::CoreForm {
                    method: contains.method,
                    args: &fast_args,
                    arity: None,
                    returns: None,
                };
                let text = format!(
                    r"Core\Arr::{}({}, {})",
                    contains.method,
                    span_text(self.src, contains.subject.span),
                    span_text(self.src, contains.needle.span)
                );
                let row = if contains.method == "hasKey" {
                    "contains-of-keys"
                } else {
                    "contains-of-values"
                };
                self.form_infos
                    .push(crate::forms::Recorded::info(expr.span, row, text));
                return self.lower_core_call(call, symbol, args, Some(form), expr.span, env, cur);
            }
            let form = if cheaper_forms_on() {
                crate::forms::over_keys_or_values(expr, self.exprs)
            } else {
                None
            };
            if let Some(form) = form
                && let CallArgs::List(list) = form.args
                && let [arg] = list.as_slice()
            {
                let text = format!(
                    r"Core\Arr::{}({})",
                    form.method,
                    span_text(self.src, arg.span)
                );
                let row = if form.method == "count" {
                    "count-of-keys-or-values"
                } else {
                    "first-of-keys-or-values"
                };
                self.form_infos
                    .push(crate::forms::Recorded::info(expr.span, row, text));
            }
            return self.lower_core_call(call, symbol, args, form, expr.span, env, cur);
        }
        // A loaded extension's method is its export's trampoline, which borrows its arguments
        // as a `Core` member does. See `InstKind::ExtensionCall`.
        if call.extension {
            let sig = ArgSig::of(call);
            let (class, method) = (call.class.to_string(), call.method.clone());
            self.record_extension_result_shapes(call.return_ty);
            let return_ty = erase_checked_ty(call.return_ty, self.checked_types);
            let checked_types = self.checked_types;
            let mark = self.temporaries_mark();
            let args = self
                .lower_call_args(args, &sig, checked_types, ArgOwnership::Borrowed, env, cur)
                .values;
            let result = self.emit_fallible(
                *cur,
                return_ty,
                InstKind::ExtensionCall {
                    class,
                    method: method.to_string(),
                    args,
                },
                env,
            );
            self.release_temporaries_since(mark, *cur);
            return result;
        }
        let target_label = call.label().clone();
        let method = call.method.clone();
        let sig = ArgSig::of(call);
        let is_static = call.is_static;
        let has_body = call.has_body;
        // A shared name: its text is copied only where a static call names its class.
        let named_class = call.static_class.clone();
        let return_ty = erase_checked_ty(call.return_ty, self.checked_types);
        let checked_types = self.checked_types;
        // `static::m()` has a compile-time target only where no class in the
        // program overrides `m` (row `static-member` of `crate::forms`, the
        // fact an instance call reads); otherwise it binds to the called
        // class. A resolved declaration with no body has no target either,
        // for a different reason — see `InstKind::CallVirtual::fallback`.
        // An enum's method is never overridden and the enum has no descriptor,
        // so its call is always direct, and a static one passes `0` in slot 0
        // (`lower_method_of`).
        // An `extend` block's method is never late-bound, and its static
        // method takes a `0` in slot 0, as an enum's does.
        let on_enum = call.added_to().is_some() || self.enums.get(&call.class).is_some();
        let late_bound = !on_enum
            && ((matches!(class.kind, ExprKind::StaticExpr)
                && (call.overridden || !cheaper_forms_on()))
                || !has_body);
        // As for an instance call: the receiver and the arguments are the
        // callee's from the `Call` below and this frame's until then. See
        // `Lowering::forget_transferred_since`.
        let mark = self.temporaries_mark();
        let receiver = if is_static && on_enum {
            Some(self.emit(*cur, Ty::Int, InstKind::ConstInt(0)).0)
        } else if is_static {
            // A static callee has no `$this`, so its receiver slot
            // carries the *called* class instead — an explicitly named
            // one sets it, `self::`/`parent::`/`static::` forward this
            // frame's. See `nvs_runtime::object`'s module docs.
            Some(match &named_class {
                Some(label) => {
                    let (v, _) = self.emit(
                        *cur,
                        Ty::ClassDesc,
                        InstKind::ClassDescConst {
                            class: label.shared(),
                        },
                    );
                    v
                }
                None => self.lsb(),
            })
        } else {
            // The enclosing frame's own `$this`, retained the same way
            // an explicit `$obj->m()` receiver is — the callee will
            // release it. A file-scope frame has none, which the
            // checker has already refused for a non-static target.
            let &(this_v, this_ty) = env.get("this").unwrap_or_else(|| {
                panic!(
                    "nvs-ir: `{target_label}` is not static but is reached from a frame \
                     with no `$this` — nvs_types is expected to have refused that"
                )
            });
            // `$this` is a read of this frame's own slot, so it is the
            // aliasing column of `Lowering::account_for_arg` exactly.
            self.account_for_arg(this_v, this_ty, ArgOwnership::Transferred, true, *cur);
            Some(this_v)
        };
        // As for an instance call: this site's own staging window, flushed
        // below once the call has returned. See `Lowering::pending_refs`.
        let staged_refs = self.pending_refs_mark();
        let arg_values = self
            .lower_call_args(
                args,
                &sig,
                checked_types,
                ArgOwnership::Transferred,
                env,
                cur,
            )
            .values;
        let kind = if late_bound {
            // `static::m()` — the target is whichever class this frame
            // was *called* on, which is only known at run time. A static
            // target dispatches on the called class its receiver slot
            // already holds, which is the named class where the site set one.
            let lsb = match receiver {
                Some(called) if is_static => called,
                _ => self.lsb(),
            };
            InstKind::CallVirtual {
                lsb,
                method: method.clone(),
                fallback: has_body.then_some(target_label),
                // A static target's slot 0 already holds `lsb`, so the
                // dispatch value and the receiver are the same value;
                // saying it once keeps `emit_invoke`'s slot rule
                // identical to `InstKind::Call`'s.
                receiver: if is_static { None } else { receiver },
                args: arg_values,
            }
        } else {
            InstKind::Call {
                target: target_label,
                receiver,
                args: arg_values,
            }
        };
        // From the instruction below onward the callee owns every transferred
        // argument — its own exit sweep releases them on its throwing edge as
        // much as on its normal one — so they leave the stack *before* the
        // call's own fault edge is built, and after every fallible
        // instruction that evaluated them.
        self.forget_transferred_since(mark);
        let result = self.emit_fallible(*cur, return_ty, kind, env);
        self.flush_ref_writebacks(staged_refs, result, env, cur);
        result
    }

    /// Row `match-null-test` of `crate::forms`: the null test of a
    /// `Core\Regex::match` call with no `from` option is `matches`, negated
    /// where the test is for `null`. `None` where the row does not hold or the
    /// table is off, and the test is lowered as written.
    ///
    /// `test` is the whole null test, which the row's `I1001` info replaces.
    pub(crate) fn lower_null_tested_match(
        &mut self,
        operand: &Expr,
        test: Span,
        is_null: bool,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> Option<(ValueId, Ty)> {
        if !cheaper_forms_on() {
            return None;
        }
        let form = crate::forms::null_tested_match(operand, self.exprs)?;
        let Some(ExprInfo::Call(call)) = self.exprs.lookup(operand.span) else {
            return None;
        };
        let symbol = nvs_types::core_symbol_of(&call.class, &call.method)?;
        if let CallArgs::List(list) = form.args
            && let [s, p] = list.as_slice()
        {
            let text = format!(
                r"{}Core\Regex::matches({}, {})",
                if is_null { "!" } else { "" },
                span_text(self.src, s.span),
                span_text(self.src, p.span)
            );
            self.form_infos
                .push(crate::forms::Recorded::info(test, "match-null-test", text));
        }
        let (found, _) =
            self.lower_core_call(call, symbol, form.args, Some(form), operand.span, env, cur);
        if !is_null {
            return Some((found, Ty::Bool));
        }
        Some(self.emit(
            *cur,
            Ty::Bool,
            InstKind::UnOp {
                op: UnOp::Not,
                operand: found,
            },
        ))
    }

    /// `Core\Arr::hasKey($a, $k)` written with two positional arguments: one
    /// [`InstKind::ArrayHasKey`] and no `Core` helper call
    /// (`rule:core-api/the-first-call-is-the-best-one`). The key goes through
    /// [`Self::lower_array_key`], so an `int` key on a list reads its slot with
    /// no decimal and no hash.
    ///
    /// Ownership is [`Self::lower_index`]'s for a subscript read: a subject that
    /// is a fresh value, or a borrowed one the key could free, and a rendered
    /// key are staged as temporaries and released after the read. The result
    /// is a `bool`, so nothing is retained.
    pub(crate) fn lower_has_key(
        &mut self,
        subject: &Expr,
        key: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let mark = self.temporaries_mark();
        let (array_v, array_ty) = self.lower_expr(subject, None, env, cur);
        let subject_is_temporary = array_ty.is_refcounted()
            && self.borrowed_operand(
                OperandSite::IndexBase,
                subject,
                (array_v, array_ty),
                Later::exprs(&[key]),
                *cur,
            ) != OperandOwner::Slot;
        if subject_is_temporary {
            self.own_temporary(array_v);
        }
        let (key_v, key_ty, key_aliasing) = self.lower_array_key(key, env, cur);
        let key_is_temporary = key_ty.is_refcounted() && !key_aliasing;
        if key_is_temporary {
            self.own_temporary(key_v);
        }
        // It never throws. The error edge is the one every helper call
        // carries, for an uncatchable fault, as `ArrayGet` under
        // `AbsentKey::Null` carries it.
        let result = self.emit_fallible(
            *cur,
            Ty::Bool,
            InstKind::ArrayHasKey {
                array: array_v,
                key: key_v,
            },
            env,
        );
        if subject_is_temporary || key_is_temporary {
            self.release_temporaries_since(mark, *cur);
        }
        result
    }

    /// A `Core` member's call: its arguments borrowed, the prepared and
    /// trailing constants its rosters name, and one `InstKind::CoreCall`.
    ///
    /// `form` is a row of `crate::forms` the site matched: the call is then
    /// the fast member of the same class over the arguments the form names,
    /// and the rosters are read for that member.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lower_core_call(
        &mut self,
        call: &ResolvedCall,
        symbol: &'static str,
        args: &CallArgs,
        form: Option<crate::forms::CoreForm<'_>>,
        span: Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let (method, symbol, args) = match form {
            Some(form) => (
                form.method,
                nvs_types::core_symbol_of(&call.class, form.method).unwrap_or_else(|| {
                    panic!(
                        "nvs-ir: the fast form `{}::{}` names no `Core` member: crate::forms names only members of the written call's class",
                        call.class, form.method
                    )
                }),
                form.args,
            ),
            None => (&*call.method, symbol, args),
        };
        if symbol == "nvs_core_arr_has_key"
            && let CallArgs::List(list) = args
            && let [subject, key] = list.as_slice()
            && [subject, key]
                .iter()
                .all(|arg| arg.name.is_none() && !arg.spread && !arg.inout)
        {
            return self.lower_has_key(&subject.value, &key.value, env, cur);
        }
        let class = call.class.as_str();
        let sig = ArgSig::of_helper(call);
        let return_ty = form
            .and_then(|form| form.returns)
            .unwrap_or_else(|| erase_checked_ty(call.return_ty, self.checked_types));
        // `rule:concurrency/all-answers-a-typed-shape`'s `Core\Task::all`
        // is the member this is here for: its result is an object of the
        // class its argument's field names name, and the tags that class
        // promises have to admit what each field's callable *answers*
        // rather than the callable itself — see
        // `Lowering::record_core_result_shape`.
        self.record_core_result_shape(call.return_ty);
        let checked_types = self.checked_types;
        // A member on `nvs_stdlib::registry::WRITTEN_CLASS_MEMBERS` is
        // handed what its call site wrote as a type argument, as arguments
        // 0 to 2 — that roster owns the ABI and
        // `Lowering::written_type_constants` emits it.
        let written_class = nvs_types::core_takes_written_class(class, method)
            .then(|| self.written_type_constants(*cur, call));
        // A member on `nvs_stdlib::registry::SOURCE_MEMBERS` is handed
        // where it was called, as argument 0 — `Lowering::producer_source`
        // owns the position.
        let source =
            nvs_types::core_takes_source(class, method).then(|| self.producer_source(*cur));
        // `nvs_stdlib::registry::CALL_SITE_MEMBERS`' trailing constant,
        // which that roster owns — the same ABI a static member gets as an
        // instance one, so a member joining the roster needs nothing
        // decided about which of the two paths reached it.
        let site =
            nvs_types::core_takes_call_site(class, method).then(|| self.call_site(*cur, span));
        // `nvs_stdlib::registry::QUERY_SITE_MEMBERS`' trailing id, which
        // that roster owns, emitted the way the instance path emits it, and
        // `RECORDED_SITE_MEMBERS`' the same way.
        let query_site = nvs_types::core_records_site(class, method)
            .then(|| self.query_site_constant(*cur, span));
        // `nvs_stdlib::registry::PREPARED_MEMBERS`' leading constant, which
        // that roster owns — `Core\Regex::compile("…")` is the shape it is
        // here for, and `Lowering::prepared_constant` owns the lookup.
        let prepared = nvs_types::core_takes_prepared(class, method)
            .then(|| self.prepared_constant(*cur, span));
        let mark = self.temporaries_mark();
        // `nvs_stdlib::registry::WRITTEN_ENUM_MEMBERS`' leading `string`,
        // staged after the mark — `Lowering::written_enum_constant` owns it.
        let written_enum = nvs_types::core_takes_written_enum(class, method)
            .then(|| self.written_enum_constant(*cur, call));
        let mut lowered =
            self.lower_call_args(args, &sig, checked_types, ArgOwnership::Borrowed, env, cur);
        // The written member's own trailing defaults, which the fast member
        // does not take. Each is a constant, so nothing is released.
        if let Some(arity) = form.and_then(|form| form.arity) {
            lowered.values.truncate(arity);
        }
        // `nvs_stdlib::registry::PATH_GRAPH_MEMBERS`' trailing string —
        // `Lowering::path_graph_constant` owns it.
        let path_graph = nvs_types::core_takes_path_graph(class, method)
            .then(|| self.path_graph_constant(*cur, call.written().path_graph.as_deref()));
        // `nvs_stdlib::registry::ANSWERED_COUNT_MEMBERS`' trailing string —
        // `Lowering::answered_counts_constant` owns it.
        let answered = nvs_types::core_takes_answered_counts(class, method)
            .then(|| self.answered_counts_constant(*cur, call));
        let mut arg_values: crate::ir::Args = prepared
            .into_iter()
            .chain(source)
            .chain(written_class.into_iter().flatten())
            .chain(written_enum)
            .collect();
        // The first declared parameter's slot, after every prepared
        // argument. `crate::ownership` reads it.
        let subject = (!lowered.values.is_empty())
            .then(|| u32::try_from(arg_values.len()).expect("an argument count fits u32"));
        arg_values.extend(lowered.values);
        arg_values.extend(path_graph);
        arg_values.extend(answered);
        arg_values.extend(site);
        arg_values.extend(query_site);
        // A proven callback is marked only for `Core\Arr`, whose members call
        // a callback during the call and keep no reference to it.
        let proven = if class == "Core\\Arr" {
            proven_bits(&arg_values, &lowered.proven)
        } else {
            0
        };
        let plain = proven_bits(&arg_values, &lowered.plain)
            | marked_bits(&arg_values, |arg| self.plain_callables.contains(&arg));
        let result = self.emit_fallible(
            *cur,
            return_ty,
            InstKind::CoreCall {
                symbol,
                args: arg_values,
                subject,
                proven,
                plain,
            },
            env,
        );
        // A `Core` member borrows, so a freshly built argument —
        // an anonymous function, a nested `Core` call's own result — has
        // no other owner and would leak without this.
        self.release_temporaries_since(mark, *cur);
        // A key the member gave back from an `array<E, T>` is a `string` at run
        // time and `E` to the checker, so it becomes the case here
        // (`nvs_stdlib::arr::GIVES_KEYS_BACK`).
        if nvs_stdlib::arr::GIVES_KEYS_BACK.contains(&symbol)
            && let Some(repr) = returned_enum_key(call.return_ty, self.checked_types)
        {
            let unsigned = i64::from(repr == EnumRepr::Uint);
            let (flag, _) = self.emit(*cur, Ty::Int, InstKind::ConstInt(unsigned));
            let converted = self.emit_fallible(
                *cur,
                result.1,
                InstKind::HelperCall {
                    helper: Helper::KeyAsCase,
                    args: crate::ir::Args::from([result.0, flag]),
                },
                env,
            );
            self.emit_release(*cur, result.0);
            return converted;
        }
        result
    }

    /// Rows `lower-compared`, `fold-compared` and `literal-compared` of
    /// `crate::forms`: `lower(a) == lower(b)`, its `fold` form and a mapped
    /// call against a literal its mapping keeps are one `Core\Str::equals`
    /// call over `a` and `b`, with the option that names the same mapping, and
    /// negated for `!=`. `None` where the row does not hold, an operand is
    /// `secret` or the table is off, and the comparison is lowered as written.
    ///
    /// **What it spends:** while compiling, one clone of each operand's tree
    /// per matched comparison. At run time, nothing: the two mapped copies the
    /// written form builds are not built.
    pub(crate) fn lower_case_compared(
        &mut self,
        op: BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
        span: Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> Option<(ValueId, Ty)> {
        if !cheaper_forms_on()
            || !matches!(op, BinaryOp::Eq | BinaryOp::NotEq)
            || self.exprs.compares_secret(span)
        {
            return None;
        }
        let form = crate::forms::case_mapped_compared(lhs, rhs, self.exprs, self.src)?;
        let Some(ExprInfo::Call(call)) = self.exprs.lookup(form.call.span) else {
            return None;
        };
        let string = *call.param_tys.first()?;
        let symbol = nvs_types::core_symbol_of(&call.class, "equals")?;
        let negated = op == BinaryOp::NotEq;
        let recorded = crate::forms::Recorded::info(span, form.row, form.text(self.src, negated));
        self.form_infos.push(if form.fixable(self.src, span) {
            recorded
        } else {
            recorded.without_fix()
        });
        let sig = ArgSig {
            param_tys: [string, string].into(),
            inout: [false, false].into(),
            variadic: false,
            defaults: [None, None].into(),
            arg_slots: [
                nvs_types::expr_table::ArgSlot::Param(0),
                nvs_types::expr_table::ArgSlot::Param(1),
            ]
            .into(),
            helper: true,
            // The symbol is `Core\Str::equals`, which is a plain member.
            runs_code: false,
        };
        let arg = |value: &Expr| nvs_syntax::ast::Arg {
            name: None,
            spread: false,
            inout: false,
            value: value.clone(),
            span: value.span,
        };
        let args = CallArgs::List(vec![arg(form.a), arg(form.b)]);
        let checked_types = self.checked_types;
        let mark = self.temporaries_mark();
        let mut lowered =
            self.lower_call_args(&args, &sig, checked_types, ArgOwnership::Borrowed, env, cur);
        // `ignoreCase`, then `ignoreCaseByLetter`, as `equals` declares them.
        for option in [form.folds(), !form.folds()] {
            let (v, ty) = self.emit_const_arg(&nvs_types::ConstArg::Bool(option), None, env, *cur);
            self.account_for_arg(v, ty, ArgOwnership::Borrowed, false, *cur);
            lowered.values.push(v);
        }
        let (equal, _) = self.emit_fallible(
            *cur,
            Ty::Bool,
            InstKind::CoreCall {
                symbol,
                args: lowered.values,
                subject: Some(0),
                proven: 0,
                plain: 0,
            },
            env,
        );
        self.release_temporaries_since(mark, *cur);
        if !negated {
            return Some((equal, Ty::Bool));
        }
        Some(self.emit(
            *cur,
            Ty::Bool,
            InstKind::UnOp {
                op: crate::ir::UnOp::Not,
                operand: equal,
            },
        ))
    }

    /// Row `any-of-filter` for a count of a filter compared with `0`
    /// ([`crate::forms::count_of_filter_compared`]): the count is lowered as
    /// `isEmpty` of the same filter, negated where the test is for some entry,
    /// and recorded for `crate::forms::run`. `None` leaves the comparison as
    /// written.
    pub(crate) fn lower_count_of_filter(
        &mut self,
        op: BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
        span: Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> Option<(ValueId, Ty)> {
        if !cheaper_forms_on() || self.debug.is_some() {
            return None;
        }
        let (count, none, filter) =
            crate::forms::count_of_filter_compared(op, lhs, rhs, self.exprs, self.src)?;
        let Some(ExprInfo::Call(call)) = self.exprs.lookup(count.span) else {
            return None;
        };
        let ExprKind::StaticCall { args, .. } = &count.kind else {
            return None;
        };
        let symbol = nvs_types::core_symbol_of(&call.class, "count")?;
        let fast = nvs_types::core_symbol_of(&call.class, filter.fast)?;
        let form = crate::forms::CoreForm {
            method: "isEmpty",
            args,
            arity: None,
            returns: Some(Ty::Bool),
        };
        let (empty, _) = self.lower_core_call(call, symbol, args, Some(form), count.span, env, cur);
        self.form_candidates.push(crate::ir::FormCandidate {
            span,
            row: filter.row,
            result: empty,
            fast,
            negated: true,
            text: filter.text(self.src, none),
            by: None,
        });
        if none {
            return Some((empty, Ty::Bool));
        }
        let (some, _) = self.emit(
            *cur,
            Ty::Bool,
            InstKind::UnOp {
                op: crate::ir::UnOp::Not,
                operand: empty,
            },
        );
        Some((some, Ty::Bool))
    }

    /// Row `filter-contains` of `crate::forms`: the written `Core\Arr::filter`
    /// call `call` as `diff(a, b)` or `intersect(a, b)`, with the fast member's
    /// options at their defaults. `None` leaves the call as written.
    ///
    /// The callback's parameter must be declared a type whose every value is
    /// a scalar, a string, bytes or an enum case: an element that can be an
    /// array or an object keeps the form as written.
    pub(crate) fn lower_set_form(
        &mut self,
        call: &ResolvedCall,
        form: crate::forms::SetForm<'_>,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> Option<(ValueId, Ty)> {
        let element = self.exprs.declared_ty(form.param_ty.span)?;
        if !compared_by_value(element, self.checked_types) {
            return None;
        }
        let symbol = nvs_types::core_symbol_of(&call.class, form.method)?;
        let member = nvs_stdlib::registry::class(call.class.as_str())?
            .members()
            .find(|member| member.name == form.method)?;
        let array = *call.param_tys.first()?;
        let sig = ArgSig {
            param_tys: [array, array].into(),
            inout: [false, false].into(),
            variadic: false,
            defaults: [None, None].into(),
            arg_slots: [
                nvs_types::expr_table::ArgSlot::Param(0),
                nvs_types::expr_table::ArgSlot::Param(1),
            ]
            .into(),
            helper: true,
            runs_code: nvs_types::core_runs_code(call.class.as_str(), form.method),
        };
        let args = CallArgs::List(vec![
            form.a.clone(),
            nvs_syntax::ast::Arg {
                name: None,
                spread: false,
                inout: false,
                value: form.b.clone(),
                span: form.b.span,
            },
        ]);
        let return_ty = erase_checked_ty(call.return_ty, self.checked_types);
        let checked_types = self.checked_types;
        let mark = self.temporaries_mark();
        let mut lowered =
            self.lower_call_args(&args, &sig, checked_types, ArgOwnership::Borrowed, env, cur);
        for option in member.options().unwrap_or_default() {
            let default = nvs_types::core_const_arg(&option.default);
            let (v, ty) = self.emit_const_arg(&default, None, env, *cur);
            self.account_for_arg(v, ty, ArgOwnership::Borrowed, false, *cur);
            lowered.values.push(v);
        }
        let result = self.emit_fallible(
            *cur,
            return_ty,
            InstKind::CoreCall {
                symbol,
                args: lowered.values,
                subject: Some(0),
                proven: 0,
                plain: 0,
            },
            env,
        );
        self.release_temporaries_since(mark, *cur);
        Some(result)
    }

    /// `rule:types/class-reference-sites`'s `$cls::f` — [`Self::lower_static_call`]'s class-reference
    /// half.
    ///
    /// One [`InstKind::CallVirtual`], and **always** virtual: the class side is
    /// a descriptor, and a class reference exists to hold an implementor of its
    /// bound, so the whole question at this site is which class's `f` runs. The
    /// resolved label goes in as `fallback`, which is what a bound whose own
    /// declaration has a body still needs when the descriptor's class declares
    /// no `f` of its own.
    ///
    /// `receiver` is `None`, so the callee's slot 0 carries the dispatch
    /// descriptor — the arrangement `static::f()` already uses, and the reason
    /// late static binding inside `f` sees the implementor rather than the
    /// bound. That is sound because the target is always `static`:
    /// `nvs_types::expr_table::ExprInfo::ClassRefCall` owns why an instance one
    /// cannot be reached here at all.
    fn lower_static_call_on_a_class_reference(
        &mut self,
        class: &Expr,
        args: &CallArgs,
        call: &ResolvedCall,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let target_label = call.label().clone();
        let method = call.method.clone();
        let sig = ArgSig::of(call);
        let has_body = call.has_body;
        let return_ty = erase_checked_ty(call.return_ty, self.checked_types);
        let checked_types = self.checked_types;
        // [`Self::lower_static_call`]'s window, for its reason.
        let mark = self.temporaries_mark();
        // The class side is written first and evaluated first. It needs no
        // lifecycle: [`Ty::ClassDesc`] is not refcounted.
        let (desc, _) = self.lower_expr(class, Some(Ty::ClassDesc), env, cur);
        let staged_refs = self.pending_refs_mark();
        let arg_values = self
            .lower_call_args(
                args,
                &sig,
                checked_types,
                ArgOwnership::Transferred,
                env,
                cur,
            )
            .values;
        self.forget_transferred_since(mark);
        let result = self.emit_fallible(
            *cur,
            return_ty,
            InstKind::CallVirtual {
                lsb: desc,
                method: method.clone(),
                fallback: has_body.then_some(target_label),
                receiver: None,
                args: arg_values,
            },
            env,
        );
        self.flush_ref_writebacks(staged_refs, result, env, cur);
        result
    }

    /// `Class::$prop` — one [`InstKind::StaticGet`] against the slot the
    /// checker's resolved `(declaring class, name)` pair names.
    ///
    /// No receiver is lowered and the written class expression is not looked
    /// at: `self`, `static`, `parent` and a spelled-out name all resolve to
    /// the same declaring class, and late static binding has nothing to say
    /// about storage that is not per-instance. That is why this is a read with
    /// no base to release, unlike [`Self::lower_property_access`].
    ///
    /// # Panics
    ///
    /// Panics when the typed-expression table has no
    /// `ExprInfo::StaticProperty` for this access — the same
    /// internal-consistency check a property access makes, and reachable only
    /// from a body checked against a different table.
    pub(crate) fn lower_static_property(
        &mut self,
        expr: &Expr,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let (class, name, ty) = self.static_property_of(expr);
        self.emit(*cur, ty, InstKind::StaticGet { class, name })
    }

    /// The resolved `(declaring class label, property name, representation)`
    /// behind a `Class::$prop` access — the one place the read side and
    /// `Lowering::lower_store`'s write side agree on what a static names.
    ///
    /// # Panics
    ///
    /// See [`Self::lower_static_property`].
    pub(crate) fn static_property_of(
        &self,
        expr: &Expr,
    ) -> (std::sync::Arc<str>, std::sync::Arc<str>, Ty) {
        let Some(ExprInfo::StaticProperty { class, name, ty }) = self.exprs.lookup(expr.span)
        else {
            panic!(
                "nvs-ir: a static property access at {:?} has no resolved declaring class \
                 recorded in the typed-expression table — it wasn't checked with the same table",
                expr.span
            );
        };
        (
            class.shared(),
            name.clone(),
            erase_checked_ty(*ty, self.checked_types),
        )
    }

    /// `$obj->prop` — the receiver's declaring class comes from
    /// `self.exprs`, exactly like a call's resolved target. Every receiver
    /// with **no** declaring class to resolve — a shape (naming one of its
    /// own fields or not), a plain `object`, and a `mixed` — records
    /// `ExprInfo::ShapeProperty` instead and is handed to
    /// [`Self::lower_shape_property_access`], which is `rule:types/erased-member-access`'s
    /// name-keyed fetch.
    ///
    /// # Panics
    ///
    /// Panics when the typed-expression table holds neither entry for this
    /// access. That is an internal-consistency check with no reachable
    /// target rather than a hole:
    /// `nvs_types::expr::members::check_property_member` records an entry for
    /// every access it returns from and refuses the rest, and its own doc
    /// comment is that proof's only home. `lower_store`'s `PropertyAccess`
    /// arm asserts the same thing from the write side.
    /// `rule:classes/property-observer-pipeline`'s second step: `$receiver->onPropertyGet($name, $value)`,
    /// or its `onPropertySet` twin, emitted after the first step has settled
    /// what the read produced or the write committed.
    ///
    /// **It dispatches on the receiver's runtime class**, exactly as
    /// [`Self::lower_object_comparison`]'s `Comparable::compareTo` does and for
    /// the same reason: a subclass may override the observer, and the interface
    /// declaration itself has no body to name. `fallback` is the statically
    /// resolved label `nvs_types` recorded, `None` when that resolution is
    /// bodiless.
    ///
    /// It carries `rule:errors/propagation`'s error edge because
    /// `rule:classes/property-observer-pipeline` says so outright — an
    /// observer that throws still fails the access it was reporting, even
    /// though the value had already been resolved.
    ///
    /// Ownership is the ordinary argument convention with nothing special in
    /// it: [`InstKind::CallVirtual`] transfers the receiver and every argument,
    /// so both the receiver and the observed value are retained here first —
    /// this frame keeps its own claim on each, the value's because the caller
    /// of a read still receives it and a write's slot still holds it. The name
    /// is a fresh [`InstKind::ConstStr`] with exactly one use and transfers as
    /// it stands. The value is widened to `mixed` *after* its retain, since
    /// [`Self::coerce`]'s `Tag` transfers rather than duplicates.
    #[expect(
        clippy::too_many_arguments,
        reason = "the receiver and its representation, the observed property's \
                  name, the settled value and its representation, and which \
                  half of the observer pipeline this is — every one of them differs \
                  between the read site and the write site"
    )]
    pub(crate) fn emit_observer_call(
        &mut self,
        cur: BlockId,
        object_v: ValueId,
        receiver_ty: Ty,
        name: &str,
        value: ValueId,
        value_ty: Ty,
        method: &str,
        fallback: Option<&str>,
        env: &mut Env,
    ) {
        if receiver_ty.is_refcounted() {
            self.emit_retain(cur, object_v);
        }
        if value_ty.is_refcounted() {
            self.emit_retain(cur, value);
        }
        let (name_v, _) = self.emit(cur, Ty::Str, InstKind::ConstStr(name.to_owned()));
        let tagged = self.coerce(cur, value, value_ty, Ty::Tagged, env);
        let (desc, _) = self.emit(
            cur,
            Ty::ClassDesc,
            InstKind::ClassDescOf { object: object_v },
        );
        self.emit_fallible(
            cur,
            Ty::Void,
            InstKind::CallVirtual {
                lsb: desc,
                method: method.into(),
                fallback: fallback.map(std::sync::Arc::from),
                receiver: Some(object_v),
                args: crate::ir::Args::from([name_v, tagged]),
            },
            env,
        );
    }

    /// The `PropertyGuard` check before a write:
    /// `$receiver->beforePropertySet($name, $value, $keys)`, or
    /// `beforePropertyUnset($name, $keys)` when `value` is `None`. It
    /// dispatches on the receiver's runtime class, as
    /// [`Self::emit_observer_call`] does, and carries an error edge: a throw
    /// stops the write, because nothing has been stored yet.
    ///
    /// `keys` is a fresh array the call takes over, or `None` for a whole
    /// write, which passes `[]`. `value` is `(value, representation, fresh)`.
    /// A fresh value is this frame's own reference and nothing else can find
    /// it, so it sits on [`Self::owned_temporaries`] while the guard runs: a
    /// throw releases it on the landing edge. The receiver and the value are
    /// retained for the call, which takes over both.
    #[expect(
        clippy::too_many_arguments,
        reason = "the receiver and its representation, the property's name, the \
                  value with its representation, the key path, and the fallback \
                  label all differ between a whole write, an element write and \
                  an unset"
    )]
    pub(crate) fn emit_guard_call(
        &mut self,
        cur: BlockId,
        object_v: ValueId,
        receiver_ty: Ty,
        name: &str,
        value: Option<(ValueId, Ty, bool)>,
        keys: Option<ValueId>,
        fallback: Option<&str>,
        env: &mut Env,
    ) {
        let mark = self.temporaries_mark();
        if receiver_ty.is_refcounted() {
            self.emit_retain(cur, object_v);
        }
        let (name_v, _) = self.emit(cur, Ty::Str, InstKind::ConstStr(name.to_owned()));
        let mut args = crate::ir::Args::from([name_v]);
        let method = match value {
            Some((v, ty, fresh)) => {
                if ty.is_refcounted() {
                    if fresh {
                        self.own_temporary(v);
                    }
                    self.emit_retain(cur, v);
                }
                args.push(self.coerce(cur, v, ty, Ty::Tagged, env));
                "beforePropertySet"
            }
            None => "beforePropertyUnset",
        };
        let keys = keys.unwrap_or_else(|| {
            self.emit(
                cur,
                Ty::Array,
                InstKind::ArrayNew {
                    entries: Vec::new(),
                },
            )
            .0
        });
        args.push(keys);
        let (desc, _) = self.emit(
            cur,
            Ty::ClassDesc,
            InstKind::ClassDescOf { object: object_v },
        );
        self.emit_fallible(
            cur,
            Ty::Void,
            InstKind::CallVirtual {
                lsb: desc,
                method: method.into(),
                fallback: fallback.map(std::sync::Arc::from),
                receiver: Some(object_v),
                args,
            },
            env,
        );
        self.forget_temporaries_since(mark);
    }

    /// Holds the receiver and the value of an observed write, each as this
    /// frame's temporary, from the store until its observers have run. The
    /// caller releases both after [`Self::emit_after_write`].
    ///
    /// The old value is released between the two. That release can run the
    /// `finally` of a generator nothing reads any more, and the `finally` can
    /// replace the variable the receiver was read from or the property itself.
    /// The observers would then read freed memory. `None` is an operand this
    /// frame already owns.
    ///
    /// **What it spends:** one retain and one release of each, in an observed
    /// element write and in an observed property write whose old value can hold
    /// an object. An observer that writes the same array by element copies it
    /// once, because this frame still has it.
    pub(crate) fn hold_observed_write(
        &mut self,
        receiver: Option<(ValueId, Ty)>,
        value: Option<(ValueId, Ty)>,
        cur: BlockId,
    ) {
        for (held, ty) in [receiver, value].into_iter().flatten() {
            if ty.is_refcounted() {
                self.emit_retain(cur, held);
                self.own_temporary(held);
            }
        }
    }

    /// The steps after a committed write: `onPropertySet`, then
    /// `onPropertyChanged` where the [`Ty::Bool`] beside its call is `true`
    /// (`rule:classes/property-observer-pipeline`).
    ///
    /// `onPropertySet` is program code. It can write the property again or drop
    /// the last reference to the receiver, so where both calls exist this frame
    /// holds the receiver and the value across the first one. **What it
    /// spends:** one retain and one release of each, in a class that implements
    /// both interfaces and nowhere else.
    #[expect(
        clippy::too_many_arguments,
        reason = "the receiver, the property's name and the committed value with \
                  their representations, the two steps, and the span, env and \
                  block every lowering threads"
    )]
    pub(crate) fn emit_after_write(
        &mut self,
        (object_v, receiver_ty): (ValueId, Ty),
        name: &str,
        (value, value_ty): (ValueId, Ty),
        observer: Option<&ObserverCalls>,
        change: Option<(&ChangeCall, ValueId)>,
        span: Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        let mark = self.temporaries_mark();
        if let Some(calls) = observer {
            if change.is_some() {
                for (held, ty) in [(object_v, receiver_ty), (value, value_ty)] {
                    if ty.is_refcounted() {
                        self.emit_retain(*cur, held);
                        self.own_temporary(held);
                    }
                }
            }
            self.emit_observer_call(
                *cur,
                object_v,
                receiver_ty,
                name,
                value,
                value_ty,
                "onPropertySet",
                calls.set.as_deref(),
                env,
            );
        }
        if let Some((call, changed)) = change {
            let tell = self.new_block();
            let done = self.new_block();
            let tell_edge = self.ids.next_edge(span);
            let done_edge = self.ids.next_edge(span);
            self.seal(
                *cur,
                Terminator::Branch {
                    cond: changed,
                    then_block: tell,
                    then_edge: tell_edge,
                    else_block: done,
                    else_edge: done_edge,
                },
            );
            let open = UnlessPlain {
                check: *cur,
                done,
                pre_env: self.fork_env(env),
            };
            *cur = tell;
            self.emit_observer_call(
                *cur,
                object_v,
                receiver_ty,
                name,
                value,
                value_ty,
                "onPropertyChanged",
                call.changed.as_deref(),
                env,
            );
            self.close_unless_plain(open, env, cur);
        }
        self.release_temporaries_since(mark, *cur);
    }

    /// Whether a write changes the slot's value, as a [`Ty::Bool`]. `before` is
    /// the slot before the write and `after` is it once the write is done, each
    /// as [`Self::emit_slot_state`] gives it: the value, and a [`Ty::Bool`] that
    /// is `false` while the slot has no value, or `None` where it always has one.
    ///
    /// A slot with no value after the write did not change. A slot with none
    /// before it did, and its payload is zero, so it is never compared.
    #[expect(
        clippy::too_many_arguments,
        reason = "the two states, the representation and row they compare under, \
                  and the span, env and block every lowering threads"
    )]
    pub(crate) fn emit_slot_changed(
        &mut self,
        before: (ValueId, Option<ValueId>),
        after: (ValueId, Option<ValueId>),
        ty: Ty,
        equality: ChangeEquality,
        span: Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> ValueId {
        let mut settled = Vec::new();
        let join = self.new_block();
        for (is_init, otherwise) in [(after.1, false), (before.1, true)] {
            let Some(is_init) = is_init else { continue };
            let (answer, _) = self.emit(*cur, Ty::Bool, InstKind::ConstBool(otherwise));
            let next = self.new_block();
            let next_edge = self.ids.next_edge(span);
            let join_edge = self.ids.next_edge(span);
            self.seal(
                *cur,
                Terminator::Branch {
                    cond: is_init,
                    then_block: next,
                    then_edge: next_edge,
                    else_block: join,
                    else_edge: join_edge,
                },
            );
            settled.push((*cur, answer));
            *cur = next;
        }
        let compared = if ty == Ty::Null {
            self.emit(*cur, Ty::Bool, InstKind::ConstBool(false)).0
        } else {
            self.emit_value_changed(before.0, after.0, ty, equality, env, cur)
        };
        settled.push((*cur, compared));
        self.seal(*cur, Terminator::Jump(join));
        *cur = join;
        self.emit(join, Ty::Bool, InstKind::Phi { incoming: settled })
            .0
    }

    /// The slot `field` of `object` as [`Self::emit_slot_changed`] takes it: its
    /// value, and whether it has one where a write can find the slot empty
    /// (`nvs_types::ExprTypeTable::read_may_find_unset`). The value is the
    /// slot's own reference, so it is a borrow.
    pub(crate) fn emit_slot_state(
        &mut self,
        object: ValueId,
        class: &std::sync::Arc<str>,
        field: &std::sync::Arc<str>,
        ty: Ty,
        cur: BlockId,
    ) -> (ValueId, Option<ValueId>) {
        let is_init = self.exprs.read_may_find_unset(class, field).then(|| {
            self.emit(
                cur,
                Ty::Bool,
                InstKind::FieldIsInit {
                    object,
                    class: class.clone(),
                    field: field.clone(),
                },
            )
            .0
        });
        let (value, _) = self.emit(
            cur,
            ty,
            InstKind::FieldGet {
                object,
                class: class.clone(),
                field: field.clone(),
            },
        );
        (value, is_init)
    }

    /// Opens the test that skips `onPropertySet` for a plain write
    /// (`rule:classes/late-init-initializes-on-the-first-read`): a write that
    /// initializes a `lateinit` property while an `initProperty` call runs in
    /// this context. `was_init` is [`InstKind::FieldIsInit`] taken before the
    /// store. This leaves `cur` on the block the observer call goes in, and
    /// [`Self::close_unless_plain`] joins it.
    ///
    /// Only an observed `lateinit` write carries it, so every other write is
    /// unchanged. A write to a property that already had a value is not plain
    /// and pays one branch.
    pub(crate) fn open_unless_plain(
        &mut self,
        was_init: ValueId,
        span: Span,
        env: &Env,
        cur: &mut BlockId,
    ) -> UnlessPlain {
        let check = self.new_block();
        let observe = self.new_block();
        let done = self.new_block();
        let observe_edge = self.ids.next_edge(span);
        let check_edge = self.ids.next_edge(span);
        self.seal(
            *cur,
            Terminator::Branch {
                cond: was_init,
                then_block: observe,
                then_edge: observe_edge,
                else_block: check,
                else_edge: check_edge,
            },
        );
        let (running, _) = self.emit_fallible(
            check,
            Ty::Bool,
            InstKind::HelperCall {
                helper: Helper::LateInitRunning,
                args: crate::ir::Args::new(),
            },
            env,
        );
        let done_edge = self.ids.next_edge(span);
        let observe_edge = self.ids.next_edge(span);
        self.seal(
            check,
            Terminator::Branch {
                cond: running,
                then_block: done,
                then_edge: done_edge,
                else_block: observe,
                else_edge: observe_edge,
            },
        );
        *cur = observe;
        UnlessPlain {
            check,
            done,
            pre_env: self.fork_env(env),
        }
    }

    /// Joins the observer block [`Self::open_unless_plain`] opened with the
    /// plain write's edge, and leaves `cur` on the joined block.
    pub(crate) fn close_unless_plain(
        &mut self,
        open: UnlessPlain,
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        self.seal(*cur, Terminator::Jump(open.done));
        self.merge_into(
            open.done,
            vec![(open.check, open.pre_env), (*cur, std::mem::take(env))],
            &Env::default(),
            env,
        );
        *cur = open.done;
    }

    /// The same test as [`Self::open_unless_plain`], for a write whose plain
    /// form does work of its own: a `set` hook on a `lateinit` property, which
    /// a plain write skips for a store into the backing slot. This leaves
    /// `cur` on the ordinary write's block and returns the plain write's
    /// block, which nothing has sealed. The caller emits into both and joins
    /// them with [`Self::close_plain_split`].
    pub(crate) fn open_plain_split(
        &mut self,
        was_init: ValueId,
        span: Span,
        env: &Env,
        cur: &mut BlockId,
    ) -> PlainSplit {
        let check = self.new_block();
        let ordinary = self.new_block();
        let plain = self.new_block();
        let ordinary_edge = self.ids.next_edge(span);
        let check_edge = self.ids.next_edge(span);
        self.seal(
            *cur,
            Terminator::Branch {
                cond: was_init,
                then_block: ordinary,
                then_edge: ordinary_edge,
                else_block: check,
                else_edge: check_edge,
            },
        );
        let (running, _) = self.emit_fallible(
            check,
            Ty::Bool,
            InstKind::HelperCall {
                helper: Helper::LateInitRunning,
                args: crate::ir::Args::new(),
            },
            env,
        );
        let plain_edge = self.ids.next_edge(span);
        let ordinary_edge = self.ids.next_edge(span);
        self.seal(
            check,
            Terminator::Branch {
                cond: running,
                then_block: plain,
                then_edge: plain_edge,
                else_block: ordinary,
                else_edge: ordinary_edge,
            },
        );
        *cur = ordinary;
        PlainSplit {
            plain,
            pre_env: self.fork_env(env),
        }
    }

    /// Joins the ordinary write's block, `cur`, with the plain write's block
    /// [`Self::open_plain_split`] returned, and leaves `cur` on the joined
    /// block. Nothing in the plain block may change a binding.
    pub(crate) fn close_plain_split(
        &mut self,
        split: PlainSplit,
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        let done = self.new_block();
        self.seal(*cur, Terminator::Jump(done));
        self.seal(split.plain, Terminator::Jump(done));
        self.merge_into(
            done,
            vec![(split.plain, split.pre_env), (*cur, std::mem::take(env))],
            &Env::default(),
            env,
        );
        *cur = done;
    }

    /// A property read, a write or a method call through a union of classes
    /// that all share the member (`rule:types/a-member-every-class-of-a-union-declares`).
    ///
    /// The receiver is lowered once and staged under its own span, so each
    /// arm reads it from [`Self::staged_targets`] and runs nothing twice. Every
    /// class but the last is one [`InstKind::ClassTest`] and a branch. The last
    /// is the fall-through, because the checker proved the receiver is one of
    /// these classes. Each arm is `lower_arm`, the lowering of the same access
    /// through that one class, with [`Self::union_arm`] answering that class's
    /// record for `expr`. So a plain property is one `FieldGet`, a hooked one
    /// calls its hook, and a method call is the call that class makes.
    ///
    /// Ownership is the one-class access's, made the same on every arm. The
    /// staged receiver is a borrow, and a receiver that is a fresh producer is
    /// owned here and released after the join. A `read` whose result is a
    /// fresh producer on some arm (a `get` hook) or whose receiver dies here
    /// retains a plain arm's borrowed slot value, and [`Self::sole_operand_borrowed`]
    /// then reports the access as fresh.
    ///
    /// Costs `n - 1` class tests for `n` classes and one copy of the access per
    /// class in the compiled code. Nothing is looked up by name at run time.
    #[expect(
        clippy::too_many_arguments,
        reason = "the receiver and its `?->`, the arms and whether they read, the \
                  access, the env and block every lowering threads, and the arm's \
                  own lowering"
    )]
    pub(crate) fn lower_union_member<C: std::fmt::Display>(
        &mut self,
        object: &Expr,
        nullsafe: bool,
        arms: &'a [(C, ExprInfo)],
        read: bool,
        expr: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
        mut lower_arm: impl FnMut(&mut Self, &mut Env, &mut BlockId) -> (ValueId, Ty),
    ) -> (ValueId, Ty) {
        let mark = self.temporaries_mark();
        let (object_v, receiver_ty, guard) =
            self.open_nullsafe(object, nullsafe, ReceiverProof::Proven, env, cur);
        // `initProperty` on one arm can free the receiver every arm reads
        // from the stage, so it is held here for all of them.
        let init_frees = read
            && receiver_ty.is_refcounted()
            && self.finds_unset(expr)
            && self.init_can_free(object);
        if init_frees {
            self.emit_retain(*cur, object_v);
        }
        let base_is_temporary =
            init_frees || (receiver_ty.is_refcounted() && !self.sole_operand_borrowed(object));
        if base_is_temporary {
            self.own_temporary(object_v);
        }
        let own_plain_reads = read
            && (base_is_temporary
                || arms
                    .iter()
                    .any(|(_, arm)| self.owned_property_read(arm, expr.span)));
        let staged = self.staged_mark();
        self.stage(object.span, object_v, receiver_ty);
        let outer = self.union_arm;
        let pre_env = self.fork_env(env);
        let done = self.new_block();
        let mut ends: Vec<(BlockId, Env)> = Vec::with_capacity(arms.len());
        let mut values: Vec<(BlockId, ValueId)> = Vec::with_capacity(arms.len());
        let mut result_ty = Ty::Void;
        for (index, (class, record)) in arms.iter().enumerate() {
            let mut block = if index + 1 < arms.len() {
                let (is_class, _) = self.emit(
                    *cur,
                    Ty::Bool,
                    InstKind::ClassTest {
                        value: object_v,
                        class: TestedClass::Named(class.to_string()),
                    },
                );
                let this_class = self.new_block();
                let next = self.new_block();
                let this_edge = self.ids.next_edge(expr.span);
                let next_edge = self.ids.next_edge(expr.span);
                self.seal(
                    *cur,
                    Terminator::Branch {
                        cond: is_class,
                        then_block: this_class,
                        then_edge: this_edge,
                        else_block: next,
                        else_edge: next_edge,
                    },
                );
                *cur = next;
                this_class
            } else {
                *cur
            };
            let mut arm_env = self.fork_env(&pre_env);
            self.union_arm = Some((expr.span, record));
            let (v, ty) = lower_arm(self, &mut arm_env, &mut block);
            self.union_arm = outer;
            if own_plain_reads && ty.is_refcounted() && !self.owned_property_read(record, expr.span)
            {
                self.emit_retain(block, v);
            }
            self.seal(block, Terminator::Jump(done));
            ends.push((block, arm_env));
            values.push((block, v));
            result_ty = ty;
        }
        self.unstage_to(staged);
        self.merge_into(done, ends, &pre_env, env);
        *cur = done;
        let v = if result_ty == Ty::Void {
            values[0].1
        } else {
            self.emit(done, result_ty, InstKind::Phi { incoming: values })
                .0
        };
        if base_is_temporary {
            self.release_temporaries_since(mark, *cur);
        }
        self.close_nullsafe(guard, v, result_ty, env, cur)
    }

    fn lower_property_access(
        &mut self,
        object: &Expr,
        property: &MemberName,
        nullsafe: bool,
        expr: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        if let Some(ExprInfo::UnionMember { arms }) = self.member_record(expr.span) {
            return self.lower_union_member(
                object,
                nullsafe,
                arms,
                true,
                expr,
                env,
                cur,
                |this, env, cur| {
                    this.lower_property_access(object, property, false, expr, env, cur)
                },
            );
        }
        // `rule:classes/property-hooks`: a read of a property that declares a `get`
        // hook is a call to that hook's compiled function, with the
        // receiver in the ordinary parameter-0 slot — see
        // `lower_property_hook`. A property with only a `set` hook
        // still reads its own slot, since Novis's hooked properties are
        // always backed (`nvs_types::signatures::PropertyHooks` owns
        // that decision), so both shapes recover the same fields
        // and only the `get` label decides between them.
        // An `rule:types/erased-member-access` shape receiver naming one of its own fields is the
        // one access with no class to resolve: the slot index is already in
        // the table, so this reads it and is done. Everything below — the
        // hook question, the declaring class, the label — is a class
        // receiver's problem and none of it applies.
        // `ExprInfo::ShapeProperty::guarded` is an `AbsentKey` at this end.
        // The checker marks a read it found under a `??`, an `isset` or an
        // `empty` and typed `?T`; that read takes the `null`-answering entry
        // point, and every other one throws on a name the concrete class does
        // not carry.
        if let Some(ExprInfo::ShapeProperty {
            name,
            slot,
            ty,
            guarded,
            erased,
        }) = self.exprs.lookup(expr.span)
        {
            let absent = if self.read_is_guarded(*guarded, expr.span) {
                AbsentKey::Null
            } else {
                AbsentKey::Throws
            };
            let field = ShapeField {
                name: name.clone(),
                slot: *slot,
                ty: *ty,
                erased: *erased,
                span: expr.span,
            };
            return self.lower_shape_property_access(object, &field, absent, nullsafe, env, cur);
        }
        // `rule:types/property-key-access`'s `$obj->$key`, the one access whose member name is not
        // in this table at all: it arrives as a value when the statement runs,
        // so none of the three facts below — the declaring class, the hook, the
        // label — is a question this site can ask. `rule:types/property-key-access` lowers it to `rule:types/erased-member-access`'s erased access with the name taken from the key, which is
        // `InstKind::KeyGet`.
        if let Some(ExprInfo::KeyedProperty { ty, .. }) = self.exprs.lookup(expr.span) {
            let ty = *ty;
            return self.lower_keyed_property_access(object, property, ty, nullsafe, env, cur);
        }
        let (class, name, ty, get, observer, narrowed) = match self.member_record(expr.span) {
            Some(ExprInfo::Property {
                class,
                name,
                ty,
                observer,
                narrowed,
                ..
            }) => (class, name, *ty, None, observer.clone(), *narrowed),
            Some(ExprInfo::HookedProperty {
                class,
                name,
                ty,
                get,
                observer,
                ..
            }) => (
                class,
                name,
                *ty,
                get.as_deref().map(std::sync::Arc::from),
                observer.clone(),
                None,
            ),
            // Every shape a `PropertyAccess` takes is handled above,
            // `rule:types/property-key-access`'s keyed one included, so this arm is the
            // consistency claim it reads as and not a lowering still owed.
            _ => panic!(
                "nvs-ir: a property access at {:?} has neither a resolved declaring class \
                  nor an `rule:types/erased-member-access` erased entry nor an `rule:types/property-key-access` keyed entry recorded \
                  in the typed-expression table, so it was not checked with the same table — \
                  `nvs_types::expr::members::check_property_member` records one for every \
                  access it returns from and refuses the rest, and its own doc comment \
                  carries that proof",
                expr.span
            ),
        };
        let facts = ClassPropertyRead {
            class: class.shared(),
            name,
            ty,
            get,
            observer,
            narrowed,
        };
        self.lower_class_property_read(object, nullsafe, facts, expr.span, env, cur)
    }

    /// The read of a class property through `object`, from the facts the
    /// checker recorded for it: a `get` hook's call or the slot's read, then
    /// the observer. A `PropertyAccess` reads through it, and so does a
    /// direct call whose one body is `return $this->p;`
    /// (`nvs_types::expr_table::ResolvedCall::reads_property`). `span` is the
    /// expression's own, which the unset test reports and the silenced
    /// observer set is keyed by.
    fn lower_class_property_read(
        &mut self,
        object: &Expr,
        nullsafe: bool,
        facts: ClassPropertyRead<'_>,
        span: Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let ClassPropertyRead {
            class: class_label,
            name,
            ty,
            get,
            observer,
            narrowed,
        } = facts;
        let field_ty = erase_checked_ty(ty, self.checked_types);
        // `rule:classes/an-unwritten-property-read-throws`'s never-written state, asked of the *declaring* class,
        // which is what the table recorded. A `get` hook answers with its own
        // body rather than with the slot, so there is nothing to guard there.
        let never_written = get.is_none() && self.exprs.read_may_find_unset(&class_label, name);
        // See the `MethodCall` arm above: `?->` guards the access on
        // the receiver not being `null`, `->` opens no guard.
        let mark = self.temporaries_mark();
        let (object_v, receiver_ty, guard) =
            self.open_nullsafe(object, nullsafe, ReceiverProof::Proven, env, cur);
        // A base that is itself a fresh producer — `$m->make()->name` — has
        // no other owner, so this frame owes its release. Staged before the
        // read so a throw on the way drops it too, exactly like the
        // `Core`-call arm's receiver.
        let reports = observer.is_some() && !self.silenced_gets.contains(&span);
        // A receiver `initProperty` can replace is held as a fresh one is, so
        // the slot is still there when its value is read. **What it spends:**
        // one retain and one release per read of a slot that may be unset
        // through a property, a static property or an element of one, and the
        // same for its value.
        let init_frees = never_written && receiver_ty.is_refcounted() && self.init_can_free(object);
        if init_frees {
            self.emit_retain(*cur, object_v);
        }
        let base_is_fresh =
            init_frees || (receiver_ty.is_refcounted() && !self.sole_operand_borrowed(object));
        if base_is_fresh {
            self.own_temporary(object_v);
        }
        let hooked = get.is_some();
        let base_is_temporary = !hooked && base_is_fresh;
        self.emit_revoked_check(*cur, object_v, receiver_ty, &class_label, env);
        let (v, ty) = match get {
            Some(label) => {
                // The receiver is parameter 0, so it is an ordinary
                // argument for ownership purposes — the same retain
                // an explicit `$obj->m()` inserts, for the same reason
                // (the callee releases every refcounted parameter at
                // scope exit). A fresh receiver transfers the reference it
                // has. The observer below reads the receiver after the hook,
                // which can release every other reference to it, so an
                // observed read keeps one of its own until then. **What it
                // spends:** one retain and one release per observed read of a
                // hooked property.
                if receiver_ty.is_refcounted() {
                    if reports {
                        if !base_is_fresh {
                            self.emit_retain(*cur, object_v);
                            self.own_temporary(object_v);
                        }
                        self.emit_retain(*cur, object_v);
                    } else if base_is_fresh {
                        self.forget_temporaries_since(mark);
                    } else {
                        self.emit_retain(*cur, object_v);
                    }
                }
                self.emit_fallible(
                    *cur,
                    field_ty,
                    InstKind::Call {
                        target: label,
                        receiver: Some(object_v),
                        args: crate::ir::Args::new(),
                    },
                    env,
                )
            }
            None => {
                if never_written {
                    self.emit_never_written_guard(
                        object_v,
                        &class_label,
                        name,
                        field_ty,
                        span,
                        env,
                        cur,
                    );
                }
                let read = self.emit(
                    *cur,
                    field_ty,
                    InstKind::FieldGet {
                        object: object_v,
                        class: class_label.clone(),
                        field: std::sync::Arc::clone(name),
                    },
                );
                match narrowed {
                    Some(to) => {
                        self.checked_narrowed_read(read, to, &class_label, name, span, env, cur)
                    }
                    None => read,
                }
            }
        };
        // `rule:classes/property-observer-pipeline`'s second step, on the read side: the value is settled
        // first — by the `get` hook above or by the slot — and *that* value is
        // what the observer is told about, never anything it answers, since
        // `onPropertyGet` returns `void`. Emitted before the temporaries are
        // released so a throw out of the observer body drops the base too,
        // and before the fresh-producer retain below so the observer's own
        // reference is accounted separately from the caller's. The root of an
        // element write reports nothing here: its write-back reports the
        // whole array instead (`Self::silenced_gets`).
        if let Some(calls) = observer
            && reports
        {
            // A hook's answer is this frame's own. A slot's value takes a
            // reference here, because the observer can replace the property
            // and free it. So a throw out of the observer releases it, and
            // the consumer owns it (`Self::owned_property_read`). **What it
            // spends:** one retain and one release per observed read of a
            // refcounted slot.
            let answer_mark = self.temporaries_mark();
            if ty.is_refcounted() {
                if !hooked {
                    self.emit_retain(*cur, v);
                }
                self.own_temporary(v);
            }
            self.emit_observer_call(
                *cur,
                object_v,
                receiver_ty,
                name,
                v,
                ty,
                "onPropertyGet",
                calls.get.as_deref(),
                env,
            );
            self.forget_temporaries_since(answer_mark);
            if hooked {
                self.release_temporaries_since(mark, *cur);
            }
        }
        if base_is_temporary {
            // The slot's reference dies with the base, so the value read out
            // of it needs one of its own first — `FieldGet` borrows, and
            // releasing the object underneath a borrowed result is a
            // use-after-free rather than a leak. That makes this whole
            // expression a *fresh producer*, which is why
            // `Lowering::sole_operand_borrowed` reports a property read off a
            // temporary as non-aliasing: the consumer must not retain it a
            // second time.
            // An observed read already took it.
            if ty.is_refcounted() && !reports {
                self.emit_retain(*cur, v);
            }
            self.release_temporaries_since(mark, *cur);
        }
        self.close_nullsafe(guard, v, ty, env, cur)
    }

    /// The test before the compiled read of `object`'s `lateinit` property
    /// `$field`, emitted before its `FieldGet`. It leaves `cur` on a block
    /// where the slot has a value.
    ///
    /// **The test is the tag, not the payload** ([`InstKind::FieldIsInit`]).
    /// A `lateinit` property takes every type (`rule:classes/lateinit-restrictions`), so a zero
    /// payload is a real `0`, `false` or `null`. Only the tag byte tells the
    /// unset state apart, at one load and one compare. Only a `lateinit` read
    /// and a read of a slot a constructor may leave unset while an observer, a
    /// guard or a hook runs carry the test
    /// (`nvs_types::ExprTypeTable::read_may_find_unset`), so every other
    /// property read stays one load.
    ///
    /// **The unset branch is the erased read** ([`InstKind::SlotGet`]), so
    /// the compiled and the erased read share one runtime path.
    /// `nvs_runtime`'s `initialize_late` calls `initProperty` where the
    /// object's class implements `LateInit`
    /// (`rule:classes/late-init-initializes-on-the-first-read`), and throws
    /// the `LogicError` of `rule:classes/an-unwritten-property-read-throws`
    /// where it does not. The value it returns is owned and not used, so it
    /// is released at once: the caller's `FieldGet` reads the slot again on
    /// the joined block.
    #[expect(
        clippy::too_many_arguments,
        reason = "the receiver, the two names the slot is found by, the field's \
                  representation, and the span, env and block every guard threads"
    )]
    pub(crate) fn emit_never_written_guard(
        &mut self,
        object: ValueId,
        class: &str,
        field: &str,
        ty: Ty,
        span: Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        let (is_init, _) = self.emit(
            *cur,
            Ty::Bool,
            InstKind::FieldIsInit {
                object,
                class: class.into(),
                field: field.into(),
            },
        );
        let unset = self.new_block();
        let written = self.new_block();
        let set = self.new_block();
        let written_edge = self.ids.next_edge(span);
        let unset_edge = self.ids.next_edge(span);
        self.seal(
            *cur,
            Terminator::Branch {
                cond: is_init,
                then_block: written,
                then_edge: written_edge,
                else_block: unset,
                else_edge: unset_edge,
            },
        );
        let (initialized, read_ty) = self.emit_fallible(
            unset,
            ty,
            InstKind::SlotGet {
                object,
                field: field.to_owned(),
                slot: 0,
                absent: AbsentKey::Throws,
            },
            env,
        );
        if read_ty.is_refcounted() {
            self.emit_release(unset, initialized);
        }
        self.seal(unset, Terminator::Jump(set));
        self.seal(written, Terminator::Jump(set));
        // Both edges carry `env` unchanged, so the join keeps it as it is: no phi and no
        // release.
        *cur = set;
    }

    /// `isinit($obj->prop)` (`rule:classes/isinit-reads-nothing`): the receiver is evaluated,
    /// and then [`InstKind::FieldIsInit`] tests the slot's tag. The property
    /// is not read, so no `get` hook, observer or guard runs, and on a hooked
    /// property the test is of its backing slot. The checker admitted only a
    /// `->` read of a `lateinit` property on a known class.
    fn lower_isinit(&mut self, operand: &Expr, env: &mut Env, cur: &mut BlockId) -> (ValueId, Ty) {
        let ExprKind::PropertyAccess { object, .. } = &operand.kind else {
            panic!(
                "nvs-ir: `isinit` at {:?} has an operand that is not a property access, which \
                 `nvs_types::expr::presence::check_isinit_operand` refuses",
                operand.span
            );
        };
        let (class, field) = match self.exprs.lookup(operand.span) {
            Some(
                ExprInfo::Property { class, name, .. }
                | ExprInfo::HookedProperty { class, name, .. },
            ) => (class.shared(), name.clone()),
            _ => panic!(
                "nvs-ir: `isinit` at {:?} names no resolved property, which \
                 `nvs_types::expr::presence::check_isinit_operand` refuses",
                operand.span
            ),
        };
        let mark = self.temporaries_mark();
        let (object_v, receiver_ty, guard) =
            self.open_nullsafe(&object.expr(), false, ReceiverProof::Proven, env, cur);
        if receiver_ty.is_refcounted() && !self.sole_operand_borrowed(&object.expr()) {
            self.own_temporary(object_v);
        }
        // `rule:classes/revocable-objects`: `isinit` reads the object's slot,
        // and that is a use, so a revoked object throws.
        self.emit_revoked_check(*cur, object_v, receiver_ty, &class, env);
        let (is_init, _) = self.emit(
            *cur,
            Ty::Bool,
            InstKind::FieldIsInit {
                object: object_v,
                class,
                field,
            },
        );
        self.release_temporaries_since(mark, *cur);
        self.close_nullsafe(guard, is_init, Ty::Bool, env, cur)
    }

    /// A read of a `readonly` property a dominating test narrowed
    /// (`nvs_types::expr_table::ExprInfo::Property`'s `narrowed`), from the
    /// slot value `read` to the representation of `to`.
    ///
    /// **The read keeps a null check**, which a narrowed variable read does
    /// not ([`Self::untag_narrowed`]). The checker drops a path's narrowing on
    /// every write it can see, and `readonly` is written once, so the check
    /// never fails in a program the checker passed. It is there so that a write
    /// path the checker missed throws a `LogicError` naming the property, and
    /// never reads a `null` as an object. It reuses
    /// [`Self::emit_never_written_guard`]'s throw, and borrows for the same
    /// reason. A slot that cannot hold `null` needs no check, and a `to` that
    /// is still [`Ty::Tagged`] needs no untag.
    #[expect(
        clippy::too_many_arguments,
        reason = "the read and its proved type, the two names the message \
                  carries, and the span, env and block every guard threads"
    )]
    fn checked_narrowed_read(
        &mut self,
        read: (ValueId, Ty),
        to: nvs_types::ty::TypeId,
        class: &str,
        field: &str,
        span: Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let (value, field_ty) = read;
        if field_ty != Ty::Tagged {
            return read;
        }
        let message = format!(
            "`{class}`'s `readonly` property `${field}` is `null`, but a test before this read \
             found that it was not `null`"
        );
        self.emit_null_guard(value, message, span, env, cur);
        let to = erase_checked_ty(to, self.checked_types);
        if to == Ty::Tagged {
            return read;
        }
        (
            self.emit(*cur, to, InstKind::Untag { operand: value }).0,
            to,
        )
    }

    /// Tests `value` for `null` and throws a `LogicError` carrying `message`
    /// where it is, leaving `cur` on the block where it is not. It borrows
    /// `value`, as [`Self::emit_never_written_guard`] describes.
    fn emit_null_guard(
        &mut self,
        value: ValueId,
        message: String,
        span: Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        let (is_null, _) = self.emit(*cur, Ty::Bool, InstKind::IsNull { operand: value });
        self.emit_logic_error_when(is_null, true, message, span, env, cur);
    }

    /// Throws a `LogicError` carrying `message` where `cond` equals
    /// `throws_on`, and leaves `cur` on the block where it does not.
    pub(crate) fn emit_logic_error_when(
        &mut self,
        cond: ValueId,
        throws_on: bool,
        message: String,
        span: Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        let unset = self.new_block();
        let written = self.new_block();
        let unset_edge = self.ids.next_edge(span);
        let written_edge = self.ids.next_edge(span);
        let ((then_block, then_edge), (else_block, else_edge)) = if throws_on {
            ((unset, unset_edge), (written, written_edge))
        } else {
            ((written, written_edge), (unset, unset_edge))
        };
        self.seal(
            *cur,
            Terminator::Branch {
                cond,
                then_block,
                then_edge,
                else_block,
                else_edge,
            },
        );
        let (message, _) = self.emit(unset, Ty::Str, InstKind::ConstStr(message));
        // Argument 2 is the `{previous}` bag flattened to its own `null`
        // default, widened into the `Ty::Tagged` slot the option's
        // `Throwable|null` erases to — the list `Self::lower_match`'s own
        // throw builds by hand, for the same reason.
        let (absent, _) = self.emit(unset, Ty::Null, InstKind::ConstNull);
        let absent = self.coerce(unset, absent, Ty::Null, Ty::Tagged, env);
        let (exception, _) = self.emit_fallible(
            unset,
            Ty::Object,
            InstKind::New {
                class: "LogicError".into(),
                ctor: Some(THROWABLE_CTOR.into()),
                args: crate::ir::Args::from([message, absent]),
            },
            env,
        );
        let source = self.throw_source(unset);
        let landing = self.landing_block(env);
        self.seal(
            unset,
            Terminator::Throw {
                value: exception,
                source,
                landing,
            },
        );
        *cur = written;
    }

    /// `{ x: 1, y: 2 }` — `rule:types/anonymous-object`'s anonymous object, which is an ordinary instance of a
    /// class this function invents: one [`InstKind::New`] with no constructor,
    /// then one [`InstKind::FieldSet`] per field.
    ///
    /// **The class is per *shape*, not per site** — [`shape_class_label`]
    /// renders the sorted field-name list into the label, so every occurrence
    /// of `{ x: …, y: … }` anywhere in the unit names the same synthesized
    /// class and the table carries one copy of it ([`super::lower_file`]
    /// dedups). Sorted because that is the order
    /// `nvs_types::ty::TypeInterner::shape` interns a shape's fields in, and
    /// therefore the order [`InstKind::SlotGet`]'s index counts through: the
    /// read side resolved its slot number from the checker's field list, so
    /// the write side has to lay the slots out the same way. That agreement
    /// is the whole reason a shape needs no layout table.
    ///
    /// Nothing else is synthesized. The class is methodless, conforms to
    /// nothing and declares no constructor — the literal assigns every field
    /// itself, which is `rule:classes/definite-property-initialization`'s definite-assignment obligation
    /// discharged by construction — so `nvs-codegen` defines it through
    /// `Classes::define` like any other class and no codegen knows a shape
    /// exists.
    ///
    /// The field values are lowered in **source** order, whatever the sorted
    /// slot order is: a field initializer can call, and a call can have
    /// effects. Each is written by name, so the two orders never have to meet.
    /// A value that is an aliasing read is retained before the slot durably
    /// owns it, exactly as [`Self::lower_array_literal`]'s elements are; the
    /// object under construction is not on the owned-temporaries stack, so a
    /// throw from a later field's initializer abandons it — the identical
    /// edge a keyed array literal already has, and closed for both at once or
    /// not at all.
    ///
    /// # Panics
    ///
    /// The assert on a literal that writes one field name twice is an
    /// internal-consistency check rather than a gap: a shape's fields are a
    /// set, so `nvs_types::expr::literals::check_anon_object` refuses the
    /// repeat where it is written as `E0494` and nothing that reaches here
    /// carries one. It stays because the disagreement it would otherwise hide
    /// is silent — the interned shape reads the first of the pair and the
    /// class below carries one slot per name.
    fn lower_anon_object(
        &mut self,
        fields: &[AnonObjectField],
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let names: Vec<String> = fields
            .iter()
            .map(|field| span_text(self.src, field.name).to_owned())
            .collect();
        let mut sorted = names.clone();
        sorted.sort();
        sorted.dedup();
        assert!(
            sorted.len() == names.len(),
            "an anonymous object writing one field name twice reached lowering: a shape's \
             fields are a set, so `nvs_types::expr::literals::check_anon_object` refuses \
             the repeat where it is written, as `E0494` — the interned shape reads the \
             first of the pair while this class carries one slot per name, and there is no \
             layout the two sides agree on"
        );
        let class = shape_class_label(&sorted);
        let (obj, _) = self.emit_fallible(
            *cur,
            Ty::Object,
            InstKind::New {
                class: class.as_str().into(),
                ctor: None,
                args: crate::ir::Args::new(),
            },
            env,
        );
        // The object owns the fields stored so far, and no local names it, so it
        // is staged while a later field's value runs and can throw.
        let slot = self.temporaries_mark();
        self.own_temporary(obj);
        // What each field stores, keyed by name so the
        // list handed to `record_shape_class` is in the class's own sorted
        // slot order rather than the literal's written one. This is the only
        // record of a shape field's type that survives to run time, and
        // `InstKind::SlotSet` is its one reader.
        let mut reprs: FxHashMap<&str, Ty> = FxHashMap::default();
        for (field, name) in fields.iter().zip(&names) {
            // A field the checker gave its declared type, when the literal sits
            // at a declared shape (`nvs_types::expr::literals::check_anon_object`),
            // is converted to that type here and its slot has that type: `{ w: 2 }`
            // at `{ w: float }` stores `2.0` in a `float` slot. Any other field
            // stores its value as the value lowered.
            let declared = self
                .exprs
                .declared_ty(field.name)
                .map(|id| erase_checked_ty(id, self.checked_types));
            let (v, ty) = self.lower_expr(&field.value, declared, env, cur);
            if ty.is_refcounted() && self.sole_operand_borrowed(&field.value) {
                self.emit_retain(*cur, v);
            }
            let (v, ty) = match declared {
                Some(want) => (self.coerce(*cur, v, ty, want, env), want),
                None => (v, ty),
            };
            reprs.insert(name.as_str(), ty);
            self.emit_field_set(*cur, obj, class.as_str().into(), name.as_str().into(), v);
        }
        self.forget_temporary(slot);
        let reprs = sorted
            .iter()
            .map(|name| reprs[name.as_str()])
            .collect::<Vec<_>>();
        self.record_shape_class(class, sorted, reprs);
        (obj, Ty::Object)
    }

    /// `$issue->path` — the shape half of [`Self::lower_property_access`]
    /// (`rule:types/erased-member-access`). A shape value is anonymous and methodless, so there is
    /// no declaring class, no hook question and no label; what `nvs_types`
    /// resolved is the field's *name* plus its position in the receiver's own
    /// sorted field list, and `InstKind::SlotGet` keys on the first and takes
    /// the second as a hint — see that variant's docs for why a widened view
    /// makes the position unusable on its own.
    ///
    /// Emitted through [`Self::emit_fallible`], because `rule:types/erased-member-access`
    /// makes a name the
    /// concrete class does not carry a catchable throw. Nothing the checker
    /// records a `ShapeProperty` for can reach that edge — a field the
    /// receiver's shape lists is proven present — so the landing block is the
    /// price of the rule's erased half being expressible at all.
    ///
    /// `InstKind::SlotGet` gives a reference the consumer owns, whether a slot
    /// or a `get` hook gave the value, so the read is a fresh producer
    /// (`Self::aliasing_read`). A base that is itself a fresh producer, such
    /// as `$e->issues["0"]->path`, is released right after the read.
    fn lower_shape_property_access(
        &mut self,
        object: &Expr,
        field: &ShapeField,
        absent: AbsentKey,
        nullsafe: bool,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        // A guarded read has no declared type to answer with, the field being
        // the one the shape does not prove present, so it takes the
        // representation the guarded subscript takes — and that is the `?T`
        // the checker has already given the expression.
        let field_ty = match absent {
            AbsentKey::Throws => erase_checked_ty(field.ty, self.checked_types),
            AbsentKey::Null => Ty::Tagged,
        };
        let mark = self.temporaries_mark();
        let (object_v, receiver_ty, guard) =
            self.open_nullsafe(object, nullsafe, ReceiverProof::Erased, env, cur);
        let base_is_temporary = receiver_ty.is_refcounted() && !self.sole_operand_borrowed(object);
        if base_is_temporary {
            self.own_temporary(object_v);
        }
        self.restricted_erased_act(*cur, field.span, object_v, &field.name, 1, env);
        let (v, ty) = self.emit_fallible(
            *cur,
            field_ty,
            InstKind::SlotGet {
                object: object_v,
                field: field.name.clone(),
                slot: field.slot,
                absent,
            },
            env,
        );
        if base_is_temporary {
            self.release_temporaries_since(mark, *cur);
        }
        self.close_nullsafe(guard, v, ty, env, cur)
    }

    /// `$obj->$key` — `rule:types/property-key-access`'s keyed read, which is
    /// [`Self::lower_shape_property_access`] with the name lowered rather than
    /// carried. [`InstKind::KeyGet`] owns why `rule:types/property-key-access` takes the erased access over
    /// a closed-set chain.
    ///
    /// Two temporaries can be staged here where the erased read stages one: the
    /// receiver, on the same fresh-producer rule, and the **key**, because
    /// `$obj->{$prefix . $field}` builds a string this frame then owns and
    /// [`InstKind::KeyGet`] only borrows. Both are released on whichever edge
    /// the read takes. The result is a reference the consumer owns, as
    /// [`Self::lower_shape_property_access`]'s is.
    fn lower_keyed_property_access(
        &mut self,
        object: &Expr,
        property: &MemberName,
        ty: TypeId,
        nullsafe: bool,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let field_ty = erase_checked_ty(ty, self.checked_types);
        let mark = self.temporaries_mark();
        let (object_v, receiver_ty, guard) =
            self.open_nullsafe(object, nullsafe, ReceiverProof::Erased, env, cur);
        // A borrowed receiver is held while a computed name runs code that
        // can free it, and is then staged as a fresh one.
        let name: Vec<&Expr> = match property {
            MemberName::Variable(e) | MemberName::Expr(e) => vec![e.as_ref()],
            _ => Vec::new(),
        };
        let mut staged = receiver_ty.is_refcounted()
            && !self.borrowed_arg(
                OperandSite::KeyedReceiver,
                object,
                (object_v, receiver_ty),
                ArgOwnership::Borrowed,
                Later::exprs(&name),
                *cur,
            );
        if staged {
            self.own_temporary(object_v);
        }
        let key_v = self.lower_key_name(property, env, cur, &mut staged);
        let (v, ty) = self.emit_fallible(
            *cur,
            field_ty,
            InstKind::KeyGet {
                object: object_v,
                key: key_v,
            },
            env,
        );
        if staged {
            self.release_temporaries_since(mark, *cur);
        }
        self.close_nullsafe(guard, v, ty, env, cur)
    }

    /// The member name of an `rule:types/property-key-access` keyed access, lowered as the ordinary
    /// expression it is: a `property<T>` erases to [`Ty::Str`], so the operand's
    /// own value *is* the name and there is nothing to convert.
    ///
    /// Sets `staged` when the key is a fresh producer this frame now owns, so
    /// the caller knows a `release_temporaries_since` is owed — it is left as an
    /// out-parameter rather than returned because the receiver contributes to
    /// the same one answer.
    fn lower_key_name(
        &mut self,
        property: &MemberName,
        env: &mut Env,
        cur: &mut BlockId,
        staged: &mut bool,
    ) -> ValueId {
        let name = match property {
            MemberName::Variable(e) | MemberName::Expr(e) => e.as_ref(),
            // `nvs_types::expr::members::check_property_member` sends only the
            // two computed forms to `check_keyed_property`, and it is the only
            // thing that records the entry this is reached through. The arm is
            // a catch-all rather than `MemberName::Ident` alone because that
            // enum is `#[non_exhaustive]`.
            other => panic!(
                "nvs-ir: an `rule:types/property-key-access` keyed property entry over the member name {other:?}, \
                 which `nvs_types::expr::members::check_keyed_property` never records one for — \
                 it is reached from the two computed forms and nothing else"
            ),
        };
        let (key_v, key_ty) = self.lower_expr(name, Some(Ty::Str), env, cur);
        if key_ty.is_refcounted() && !self.sole_operand_borrowed(name) {
            self.own_temporary(key_v);
            *staged = true;
        }
        key_v
    }

    /// `$obj->$key = v;` — `rule:types/property-key-access`'s checked erased store, which is
    /// [`Self::lower_shape_property_assign`] with the name lowered rather than
    /// carried, and every ownership rule that function states for the reasons
    /// [`InstKind::KeySet`] restates.
    #[expect(
        clippy::too_many_arguments,
        reason = "`Self::lower_shape_property_assign`'s list, plus the member \
                  name the key arrives as — which is the whole difference \
                  between the two"
    )]
    pub(crate) fn lower_keyed_property_assign(
        &mut self,
        object: &Expr,
        property: &MemberName,
        ty: TypeId,
        value: &Stored<'_>,
        extra_owner: bool,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let field_ty = erase_checked_ty(ty, self.checked_types);
        let mark = self.temporaries_mark();
        // The receiver is taken as it is found and never untagged, exactly as
        // `Self::lower_shape_property_assign` takes its own: `InstKind::KeySet`
        // checks the tag where it checks the name.
        let (object_v, receiver_ty) = self.lower_expr(object, None, env, cur);
        // The name and the value run after the receiver, and the name runs
        // before the value: a borrow either can free is held.
        let name = match property {
            MemberName::Variable(e) | MemberName::Expr(e) => Some(e.as_ref()),
            _ => None,
        };
        let mut later: Vec<&Expr> = name.into_iter().collect();
        later.extend_from_slice(value.later());
        let owner = self.borrowed_operand(
            OperandSite::StoreReceiver,
            object,
            (object_v, receiver_ty),
            Later::exprs(&later),
            *cur,
        );
        if receiver_ty.is_refcounted() && owner != OperandOwner::Slot {
            self.own_temporary(object_v);
        }
        let mut staged = false;
        let key_v = self.lower_key_name(property, env, cur, &mut staged);
        if let Some(name) = name
            && !staged
        {
            let aliasing = self.sole_operand_borrowed(name);
            // `KeySet` only reads the key, so the answer has no reader here.
            let _ = self.hold_store_key(
                name,
                (key_v, Ty::Str, aliasing),
                Later::exprs(value.later()),
                *cur,
            );
        }
        let (v, vty, aliasing) = self.lower_stored(value, Some(field_ty), env, cur);
        let v = self.coerce(*cur, v, vty, field_ty, env);
        self.own_erased_value((v, field_ty, aliasing), extra_owner, *cur);
        self.emit_fallible(
            *cur,
            Ty::Void,
            InstKind::KeySet {
                object: object_v,
                key: key_v,
                value: v,
            },
            env,
        );
        if field_ty.is_refcounted() && extra_owner {
            self.emit_retain(*cur, v);
        }
        self.release_temporaries_since(mark, *cur);
        (v, field_ty)
    }

    /// Stages the value `v` of an erased store while the store runs.
    ///
    /// The store borrows its value, so a fresh one is this frame's to release.
    /// With `extra_owner` the assignment's own value is read after the store,
    /// and the store may run a `set` hook that frees a borrowed one, so that
    /// one is held too: one retain and one release per such assignment.
    fn own_erased_value(
        &mut self,
        (v, ty, aliasing): (ValueId, Ty, bool),
        extra_owner: bool,
        cur: BlockId,
    ) {
        if !ty.is_refcounted() || (aliasing && !extra_owner) {
            return;
        }
        if aliasing {
            self.emit_retain(cur, v);
        }
        self.own_temporary(v);
    }

    /// `$issue->path = "x";` — [`Self::lower_shape_property_access`]'s write
    /// half (`rule:types/erased-member-access`), and the same three facts about the field: no
    /// declaring class, no hook, the name plus the receiver's own slot index.
    ///
    /// [`InstKind::SlotSet`] owns why this is one fallible call rather than
    /// the `FieldGet`/`Release`/`FieldSet` sequence a named class's property
    /// write lowers to. Two consequences show up here:
    ///
    /// * **Nothing is read back.** The runtime releases what the slot held,
    ///   because the field's concrete type — and so whether it is refcounted
    ///   at all — is not a fact this site has.
    /// * **The value is borrowed, not transferred.** The runtime retains what
    ///   it stores, so a value this expression *built* is staged as an
    ///   ordinary owned temporary and swept on whichever edge is taken. That
    ///   is the mirror image of the receiver's own accounting, and of the
    ///   retain-if-aliasing the named-class write in `crate::lower::stmt`
    ///   does: this instruction can throw after both operands are in hand,
    ///   and a transferred reference on that edge would have no owner left.
    pub(crate) fn lower_shape_property_assign(
        &mut self,
        object: &Expr,
        field: &ShapeField,
        value: &Stored<'_>,
        extra_owner: bool,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let field_ty = erase_checked_ty(field.ty, self.checked_types);
        let mark = self.temporaries_mark();
        // A narrowed `?{...}` receiver arrives tagged, and so does a `mixed`
        // one — and neither is untagged here. [`InstKind::SlotSet`] takes the
        // receiver as it finds it and checks the tag where it checks the
        // name, which is [`ReceiverProof::Erased`] on the read side and the
        // same rule for the same reason: an unchecked untag over a `mixed`
        // holding an `int` is a pointer the runtime would then store through.
        let (object_v, receiver_ty) = self.lower_expr(object, None, env, cur);
        let owner = self.borrowed_operand(
            OperandSite::StoreReceiver,
            object,
            (object_v, receiver_ty),
            Later::exprs(value.later()),
            *cur,
        );
        if receiver_ty.is_refcounted() && owner != OperandOwner::Slot {
            self.own_temporary(object_v);
        }
        self.restricted_erased_act(*cur, field.span, object_v, &field.name, 1, env);
        let (v, vty, aliasing) = self.lower_stored(value, Some(field_ty), env, cur);
        let v = self.coerce(*cur, v, vty, field_ty, env);
        self.own_erased_value((v, field_ty, aliasing), extra_owner, *cur);
        self.emit_fallible(
            *cur,
            Ty::Void,
            InstKind::SlotSet {
                object: object_v,
                field: field.name.clone(),
                slot: field.slot,
                value: v,
                erased: field.erased,
            },
            env,
        );
        // While this frame still holds a reference of its own: the slot owns
        // one too by now, but the release below is what ends *ours*.
        if field_ty.is_refcounted() && extra_owner {
            self.emit_retain(*cur, v);
        }
        self.release_temporaries_since(mark, *cur);
        (v, field_ty)
    }

    /// `[...]`/legacy `array(...)` — see `InstKind::ArrayNew`'s own
    /// doc comment for the full policy this mirrors and its known
    /// gaps. A *purely positional* literal (no element has an
    /// explicit `key =>`, and none is a `...spread`) takes the
    /// single-`ArrayNew` shape: each element's key is simply
    /// its index, auto-numbered from `0` exactly like PHP's own
    /// `[$a, $b]` shorthand, computed at lowering time with no runtime
    /// key instruction at all. A literal whose keys are all different string
    /// or integer literals takes it too, with those keys
    /// ([`crate::forms::constant_keys`]). Anything else instead builds an empty
    /// array first and writes one element at a time into it in source
    /// order — seeing `crate::ir::InstKind::ArrayNew`'s own doc
    /// comment for why that's the only shape general enough to give an
    /// explicit key's (possibly runtime-computed) value a place to
    /// live. Each value that's itself `Ty::is_refcounted` and
    /// `is_aliasing_read` is retained before the array durably owns
    /// it, the same policy `Self::lower_call_args` already applies at
    /// a call-argument boundary; an explicit key gets the identical
    /// treatment via `Self::lower_array_key`'s own aliasing flag. The
    /// array literal's own result needs no retain — a fresh producer,
    /// same as `new`/a call's result.
    ///
    /// **A `...spread` element is one [`InstKind::ArraySpread`]**, which
    /// copies the subject's entries in and owns which of their keys survive
    /// (`rule:types/arrays`). The subject is *borrowed*, so a freshly-built one is
    /// staged as this frame's temporary and released on whichever edge the
    /// copy takes, rather than transferred the way a written-out element is.
    ///
    /// **A keyless element of the element-at-a-time shape is an
    /// [`InstKind::ArrayAppend`]**, so it takes the array's own next integer
    /// key: one past the highest integer key so far, whether an explicit key
    /// or a spread put it there (`rule:types/arrays`). `[1 => "a", "b"]` is
    /// `[1 => "a", 2 => "b"]`, the same array `$a[] = "b"` builds.
    ///
    /// The array under construction is itself staged as an owned temporary
    /// while it is being filled, and re-pointed after every write. Both an
    /// element's own expression and the spread copy can throw, and the
    /// half-built array is named by no local and no other temporary, so
    /// without this the landing block would have nothing to release.
    fn lower_array_literal(
        &mut self,
        items: &[ArrayItem],
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        // `&value` never arrives here, at any depth: `nvs_types` refuses it as
        // `E0483`, because `rule:types/implicit-capture` and `rule:classes/two-copy-depths` between them leave an
        // aliasing element no owner, so it is a shape the language does not
        // have rather than one this function has not learned.
        let spread = items.iter().any(|item| item.spread);
        let positional = !spread && items.iter().all(|item| item.key.is_none());
        // Row `constant-key-literal`: keys that are all different literals
        // take the one-`ArrayNew` path too, each at the key it is stored at.
        let keys = (!positional && cheaper_forms_on())
            .then(|| crate::forms::constant_keys(items, self.src, self.exprs))
            .flatten();
        if positional || keys.is_some() {
            // Every element is evaluated before the one `ArrayNew` that takes
            // them all, so a later element that throws leaves the earlier ones
            // owned by nobody. Each is staged as a transferred temporary: the
            // landing block releases it, and the stack forgets it just before
            // `ArrayNew`, which cannot throw, takes the reference.
            let mark = self.temporaries_mark();
            let start = (*cur, self.blocks[cur.index() as usize].insts.len());
            let mut entries = Vec::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                let (v, ty) = self.lower_array_element(&item.value, env, cur);
                if ty.is_refcounted() {
                    if self.sole_operand_borrowed(&item.value) {
                        self.emit_retain(*cur, v);
                    }
                    self.own_transferred_temporary(v);
                }
                let key = keys
                    .as_ref()
                    .map_or_else(|| i.to_string(), |keys| keys[i].clone());
                entries.push((key, v));
            }
            self.forget_transferred_since(mark);
            if let Some(recipe) = self.constant_literal(start, *cur, &entries) {
                return self.emit(
                    *cur,
                    Ty::Array,
                    InstKind::ConstArray {
                        recipe: Box::new(recipe),
                    },
                );
            }
            self.emit(*cur, Ty::Array, InstKind::ArrayNew { entries })
        } else {
            let array = self.emit(
                *cur,
                Ty::Array,
                InstKind::ArrayNew {
                    entries: Vec::new(),
                },
            );
            // Each write yields the array the next one writes into —
            // the same pointer every time here, since a literal under
            // construction is solely owned, but threaded rather than
            // assumed so the one protocol has no exception.
            let mut array_v = array.0;
            let slot = self.temporaries_mark();
            self.own_temporary(array_v);
            for (index, item) in items.iter().enumerate() {
                if item.spread {
                    let mark = self.temporaries_mark();
                    let (subject, subject_ty) = self.lower_expr(&item.value, None, env, cur);
                    // An entry with no key has an integer key, which no
                    // spread writes again.
                    let replaces = items[..index]
                        .iter()
                        .any(|earlier| earlier.spread || earlier.key.is_some());
                    self.stage_spread_subject(&item.value, (subject, subject_ty), replaces, *cur);
                    array_v = self
                        .emit_fallible(
                            *cur,
                            Ty::Array,
                            InstKind::ArraySpread {
                                array: array_v,
                                subject,
                                owned: false,
                            },
                            env,
                        )
                        .0;
                    self.retarget_temporary(slot, array_v);
                    self.release_temporaries_since(mark, *cur);
                    continue;
                }
                // A positional element has no key and appends. The key is this
                // frame's until the store takes it, so it is staged while the
                // value runs.
                let key_slot = self.temporaries_mark();
                let key_v = item.key.as_ref().map(|key| {
                    let (key_v, key_ty, key_aliasing) = self.lower_array_key(key, env, cur);
                    if key_aliasing {
                        self.emit_retain(*cur, key_v);
                    }
                    if key_ty.is_refcounted() {
                        self.own_temporary(key_v);
                    }
                    key_v
                });
                let (v, ty) = self.lower_array_element(&item.value, env, cur);
                if ty.is_refcounted() && self.sole_operand_borrowed(&item.value) {
                    self.emit_retain(*cur, v);
                }
                self.forget_temporaries_since(key_slot);
                array_v = match key_v {
                    Some(key_v) => self.emit_array_set(*cur, array_v, key_v, v),
                    None => self.emit_array_append(*cur, array_v, v, env),
                };
                self.retarget_temporary(slot, array_v);
            }
            self.forget_temporary(slot);
            (array_v, Ty::Array)
        }
    }

    /// The recipe of an array literal whose entries are all constants, with
    /// the constant instructions its entries emitted taken back out, or `None`
    /// where one entry is anything else.
    ///
    /// `start` is the block and the instruction count before the first entry
    /// was lowered. The literal is constant only when every instruction since
    /// then, in the same block, is a constant that one entry is. An empty
    /// literal stays an `ArrayNew`, which allocates nothing.
    /// `rule:classes/a-constant-value-is-folded-when-the-program-compiles`
    /// builds the array once per core instead ([`InstKind::ConstArray`]).
    fn constant_literal(
        &mut self,
        (block, len): (BlockId, usize),
        cur: BlockId,
        entries: &[(String, ValueId)],
    ) -> Option<nvs_types::FieldDefault> {
        use nvs_types::FieldDefault;

        if block != cur || entries.is_empty() {
            return None;
        }
        let insts = &self.blocks[cur.index() as usize].insts[len..];
        if insts.len() != entries.len() {
            return None;
        }
        let mut recipe = Vec::with_capacity(entries.len());
        for (inst, (key, value)) in insts.iter().zip(entries) {
            if inst.result != Some(*value) {
                return None;
            }
            let entry = match (&inst.kind, inst.ty) {
                (InstKind::ConstBool(b), _) => FieldDefault::Bool(*b),
                (InstKind::ConstInt(n), Some(Ty::Enum(_))) => FieldDefault::EnumInt(*n),
                (InstKind::ConstInt(n), _) => FieldDefault::Int(*n),
                (InstKind::ConstUint(n), Some(Ty::Enum(_))) => FieldDefault::EnumUint(*n),
                (InstKind::ConstUint(n), _) => FieldDefault::Uint(*n),
                (InstKind::ConstFloat(x), _) => FieldDefault::Float(*x),
                (
                    InstKind::ConstDecimal {
                        negative,
                        mantissa,
                        scale,
                    },
                    _,
                ) => FieldDefault::decimal(*negative, *mantissa, *scale)?,
                (InstKind::ConstNull, _) => FieldDefault::Null,
                (InstKind::ConstStr(text), Some(Ty::Str)) => FieldDefault::Str(text.clone()),
                (InstKind::ArrayNew { entries }, _) if entries.is_empty() => {
                    FieldDefault::EmptyArray
                }
                (InstKind::ConstArray { recipe }, _) => (**recipe).clone(),
                _ => return None,
            };
            recipe.push((key.clone(), entry));
        }
        self.blocks[cur.index() as usize].insts.truncate(len);
        Some(FieldDefault::Array(recipe))
    }

    /// One element of an array literal, stored at the literal's `float`
    /// element type where the checker recorded one
    /// (`nvs_types::expr::literals::check_array_literal`). A number literal is
    /// lowered as a `float`, and an `int` or `uint` value is converted, so
    /// `[1, $count]` at `array<float>` stores two floats. Every other element
    /// is stored as it was lowered, because only a `float` element is read
    /// back without a tag.
    fn lower_array_element(
        &mut self,
        value: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let want = self
            .exprs
            .declared_ty(value.span)
            .map(|id| erase_checked_ty(id, self.checked_types))
            .filter(|ty| *ty == Ty::Float);
        let (v, ty) = self.lower_expr(value, want, env, cur);
        match want {
            Some(want) => (self.coerce(*cur, v, ty, want, env), want),
            None => (v, ty),
        }
    }
    /// `$arr[$i]` — the element's declared type comes from
    /// `self.exprs`, exactly like a property access's declaring
    /// class: a base that declares no element type has no
    /// `ExprInfo::Index` entry at all, and `nvs_types` refuses one as
    /// `E0482` where it is written, so the panic here is an invariant
    /// check rather than a gap.
    ///
    /// **A [`Ty::Tagged`] base is the one that declares nothing and is not
    /// refused**, because it is `rule:types/conversion`'s unchecked position: a `mixed`
    /// defers whether there is an array here at all, which is `rule:types/erased-member-access`'s
    /// deferral one storage kind along from a member access, so the read goes
    /// to [`Helper::ValueIndexGet`] (or [`Helper::ValueIndexOptionalGet`]
    /// under a `??`) and the tag answers. The choice is made off the base's
    /// *representation* rather than off the recorded entry, exactly as
    /// [`Self::lower_type_test`] reads its own subject's.
    ///
    /// `base[]` (`index`
    /// is `None`) has no meaning as a read at all — it is PHP's
    /// append syntax, assignment-target-only — and `nvs_types`
    /// refuses it as `E0481` where it is written, so the arm here is
    /// an invariant check that no source file can reach.
    ///
    /// A read the checker marked **coalesce-guarded** — any level of the
    /// subscript chain under a `??`, so a guarded read's own base may be
    /// another one and may therefore be `null` at run time, which
    /// `nvs_array_optional_get` answers with `null` again — takes
    /// [`AbsentKey::Null`] instead of the throwing answer
    /// `rule:types/absent-storage-is-never-a-zero-value` gives every other read, and is therefore infallible and
    /// [`Ty::Tagged`]. That representation is not a widening for its own sake:
    /// `??` tests its left operand for `null` and needs a tag to test, and
    /// `Self::lower_coalesce` short-circuits away any operand that has none.
    fn lower_index(
        &mut self,
        base: &Expr,
        index: Option<&Expr>,
        expr: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let Some(index) = index else {
            panic!(
                "nvs-ir reached `$a[]` as a read expression — append syntax (`index` \
                 is `None`) is assignment-target-only and `nvs_types` refuses every \
                 other position as `E0481`, so this body was not checked"
            );
        };
        let Some(ExprInfo::Index { elem_ty, guarded }) = self.exprs.lookup(expr.span) else {
            panic!(
                "nvs-ir: an array-index read at {:?} has no resolved element type \
                 recorded in the typed-expression table — `nvs_types` refuses a base \
                 that declares none as `E0482`, so this body was not checked with the \
                 same table",
                expr.span
            );
        };
        let guarded = self.read_is_guarded(*guarded, expr.span);
        let absent = if guarded {
            AbsentKey::Null
        } else {
            AbsentKey::Throws
        };
        // Exactly `Self::lower_property_access`'s rule, one storage kind
        // along: a base that is itself a fresh producer — `$m->rows()["0"]` —
        // has no other owner, so this frame owes its release, and the element
        // read out of it needs a reference of its own first because
        // `ArrayGet` borrows. Staged on the owned-temporaries stack before the
        // read, so a throw on the way out of the key drops it too.
        //
        // A borrowed base whose key can free it is held while the key runs,
        // and from then on it is a temporary like a fresh one:
        // `$this->rows[$this->reload()]` keeps the array it read even when
        // `reload()` replaces `$this->rows`. `Self::sole_operand_borrowed` reads the
        // same judgment, so it calls that element read a fresh producer.
        let mark = self.temporaries_mark();
        let (array_v, base_ty) = self.lower_expr(base, None, env, cur);
        let site = OperandSite::IndexBase;
        let base_is_temporary = base_ty.is_refcounted()
            && self.borrowed_operand(site, base, (array_v, base_ty), Later::exprs(&[index]), *cur)
                != OperandOwner::Slot;
        if base_is_temporary {
            self.own_temporary(array_v);
        }
        let (key_v, key_ty, key_aliasing) = self.lower_array_key(index, env, cur);
        // Only a rendered key is a reference this frame owns; an unrendered
        // `int` subscript owns nothing at all. It is staged rather than
        // released inline because the read below can throw: an absent key
        // leaves through the landing block, which releases the stack this
        // mark opened and would otherwise leave the rendered key behind.
        let key_is_temporary = key_ty.is_refcounted() && !key_aliasing;
        if key_is_temporary {
            self.own_temporary(key_v);
        }
        // A tagged base has no declared element type to answer with — the
        // element is whatever the array turns out to hold — so it takes the
        // representation the guarded read already takes, and
        // `Lowering::coerce` absorbs it into a declared type by the rows it
        // absorbs integer `/`'s union with.
        let result_ty = if base_ty == Ty::Tagged {
            Ty::Tagged
        } else {
            match absent {
                AbsentKey::Throws => erase_checked_ty(*elem_ty, self.checked_types),
                AbsentKey::Null => Ty::Tagged,
            }
        };
        // `rule:types/erased-member-access`'s deferral, one storage kind along from a member
        // access: a base whose representation is a tag has not yet answered
        // *whether there is an array here*, so the read goes to the helper
        // pair that asks the tag rather than to the instruction, whose base
        // is an `array<T>` by declaration. `nvs_types` records the same
        // `ExprInfo::Index` either way — it is the base's own representation
        // that picks here, exactly as it does for a class test's subject.
        let kind = if base_ty == Ty::Tagged {
            let helper = if guarded {
                Helper::ValueIndexOptionalGet
            } else {
                Helper::ValueIndexGet
            };
            InstKind::HelperCall {
                helper,
                args: crate::ir::Args::from([array_v, key_v]),
            }
        } else {
            InstKind::ArrayGet {
                array: array_v,
                key: key_v,
                absent,
            }
        };
        // Both shapes take an error edge, and for different reasons: the
        // throwing one because an absent key is `rule:errors/propagation`'s own failure, the
        // `null`-answering one because the primitive still returns a status
        // and an uncatchable one has to leave the frame swept — see
        // `Inst::on_error`.
        let result = self.emit_fallible(*cur, result_ty, kind, env);
        if base_is_temporary {
            // That makes the whole expression a *fresh producer*, which is why
            // `Lowering::sole_operand_borrowed` reports an index read off a temporary
            // as non-aliasing: the consumer must not retain it a second time.
            // The retain goes first, since the release below drops the base
            // this borrowed element lives inside.
            if result_ty.is_refcounted() {
                self.emit_retain(*cur, result.0);
            }
        }
        if base_is_temporary || key_is_temporary {
            self.release_temporaries_since(mark, *cur);
        }
        result
    }

    /// Whether the subscript or property read at `span` answers `null` for an
    /// absent key or field: `recorded` is the `guarded` bit its own entry
    /// carries for a read under a `??`, an `isset` or an `empty`, and a level
    /// of a `??=` target is guarded too while that operator reads it — see
    /// [`Self::reading_guarded_target`].
    fn read_is_guarded(&self, recorded: bool, span: Span) -> bool {
        recorded || (self.reading_guarded_target && self.exprs.is_guarded_target_read(span))
    }

    /// `rule:types/type-test`'s `$x is T` — `bool` for every subject, and
    /// never a throw.
    ///
    /// **The checker's record says which of four shapes this is**, and reading
    /// it is not optional: `nvs_types::expr_table::ExprInfo::TypeTest` carries
    /// the interned right-hand side and means the answer is a run-time `bool`,
    /// `ExprInfo::ClassRefTest` means the value arm, whose class arrives as the
    /// descriptor the operand evaluates to, `ExprInfo::CalledClassTest` means
    /// `is static` or `is ?static`, tested against the frame's called class
    /// ([`Self::lsb`]), and `ExprInfo::SettledTypeTest` carries the constant
    /// the checker folded to. The fold cannot be
    /// re-derived here, which is why it travels as a record — two settled tests
    /// can share both representations and fold opposite ways (`?int $x; $x is
    /// int|null` against `$x is string|float`), so the erasures this crate
    /// holds do not distinguish them. A folded test still **runs its subject**:
    /// `f() is int` calls `f`.
    ///
    /// **What the test costs is [`TestShape`]'s question, not this one's**: a
    /// tag comparison, or the descriptor walk `as C` already
    /// emit. Against a tag row, a subject that is not a [`Ty::Tagged`] carries
    /// exactly one tag, so its answer is a constant — and always `false`,
    /// since a subject whose representation *is* the tested one folded at the
    /// checker. The arm is written as the comparison rather than as that
    /// constant because the comparison is the reason, and `int $n; $n is
    /// float` reaches it: the two types are not disjoint, so neither fold
    /// fires, and an `int` still does not carry a `float`'s tag.
    ///
    /// The subject is only read, so a fresh one nothing else owns —
    /// `(new Dog()) is Animal`, a call's return, a field read off a temporary —
    /// is released once the test has read it. Same rule
    /// [`Self::lower_clone_expr`] applies to its own operand, and the result
    /// being a [`Ty::Bool`] is what makes "right after" safe. It is staged
    /// until then, so a throw out of the class side or of a field's `get` hook
    /// releases it. A borrowed subject that either can replace, or that another
    /// task can replace while the elements of an array are tested, is held the
    /// same way ([`Self::stage_test_subject`]).
    fn lower_type_test(
        &mut self,
        inner: &Expr,
        against: &TestOperand,
        expr: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let plan = match self.exprs.lookup(expr.span) {
            Some(&ExprInfo::TypeTest { tested }) => TypeTestPlan::AtRunTime(tested),
            Some(&ExprInfo::SettledTypeTest { answer }) => TypeTestPlan::Settled(answer),
            Some(&ExprInfo::ClassRefTest { base }) => TypeTestPlan::AgainstDescriptor(base),
            Some(&ExprInfo::CalledClassTest { nullable, .. }) => {
                TypeTestPlan::AgainstCalledClass(nullable)
            }
            _ => panic!(
                "nvs-ir: an `is` at {:?} with no tested type, no class reference and no settled \
                 answer recorded in the typed-expression table — `nvs_types::expr::type_test` \
                 records one of the three for every test it accepts, so this is a checker that \
                 did not run or a record under a different span",
                expr.span
            ),
        };
        if let TestOperand::Type(tested) = against
            && matches!(tested.kind, TypeKind::Atom(TypeAtom::Null))
            && let Some(found) = self.lower_null_tested_match(inner, expr.span, true, env, cur)
        {
            return found;
        }
        let mark = self.temporaries_mark();
        let (value, subject) = self.lower_expr(inner, None, env, cur);
        let result = match plan {
            TypeTestPlan::Settled(answer) => {
                self.stage_test_subject(inner, (value, subject), Later::NONE, *cur);
                self.emit(*cur, Ty::Bool, InstKind::ConstBool(answer))
            }
            // The subject is written first and evaluated first; the class side
            // is second, and needs no lifecycle of its own — [`Ty::ClassDesc`]
            // is not refcounted, the same reason
            // [`Self::lower_static_call_on_a_class_reference`] lowers its own
            // and moves on.
            TypeTestPlan::AgainstDescriptor(base) => {
                let TestOperand::Value(operand) = against else {
                    panic!(
                        "nvs-ir: an `is` at {:?} recorded a class-reference test over a written \
                         type — the checker records that entry only for the value arm, whose \
                         right-hand side the parser reaches through a `$`",
                        expr.span
                    );
                };
                let later: [&Expr; 1] = [operand];
                let later = Later::exprs(&later);
                self.stage_test_subject(inner, (value, subject), later, *cur);
                let (desc, _) = self.lower_expr(operand, Some(Ty::ClassDesc), env, cur);
                // A `class<Iterable<mixed>>` can name the interface itself,
                // which each class that implements it passes.
                if matches!(subject, Ty::Object | Ty::Tagged)
                    && let Some(walk) = erased_walk(base, self.checked_types)
                {
                    self.refuse_secret_walk(value, walk, env, *cur);
                }
                self.emit(
                    *cur,
                    Ty::Bool,
                    InstKind::ClassTest {
                        value,
                        class: TestedClass::Descriptor(desc),
                    },
                )
            }
            TypeTestPlan::AtRunTime(tested) => {
                let Some(shape) = test_shape(tested, self.exprs, self.checked_types, self.enums)
                else {
                    panic!(
                        "nvs-ir: `is {:?}` reached lowering with no run-time row, and every \
                         type [`test_shape`] answers `None` for is one the front end holds \
                         back — a qualifier (`E0813`), `void` or `never` (`E0811`), `mixed`, \
                         which the checker settles instead, a compiler-owned type no source \
                         spelling produces, or a written signature `nvs_types::check` \
                         resolved no marker class for. So this is a checker that did not run",
                        self.checked_types.get(tested)
                    );
                };
                let later = Later::NONE.then_code(shape.runs_other_code());
                self.stage_test_subject(inner, (value, subject), later, *cur);
                self.emit_test_shape(shape, value, subject, expr.span, env, cur)
            }
            TypeTestPlan::AgainstCalledClass(nullable) => {
                let shape = match nullable {
                    true => TestShape::Any(vec![TestShape::Tag(Ty::Null), TestShape::CalledClass]),
                    false => TestShape::CalledClass,
                };
                self.stage_test_subject(inner, (value, subject), Later::NONE, *cur);
                self.emit_test_shape(shape, value, subject, expr.span, env, cur)
            }
        };
        self.release_temporaries_since(mark, *cur);
        result
    }

    /// Emits [`Helper::RefuseSecretWalk`] for `value`, which is about to become
    /// the iteration interface numbered `walk` ([`erased_walk`]).
    pub(super) fn refuse_secret_walk(
        &mut self,
        value: ValueId,
        walk: u64,
        env: &mut Env,
        cur: BlockId,
    ) {
        let (walk, _) = self.emit(cur, Ty::Uint, InstKind::ConstUint(walk));
        let landing = self.landing_block(env);
        self.blocks[cur.index() as usize].insts.push(Inst {
            result: None,
            ty: None,
            kind: InstKind::HelperCall {
                helper: Helper::RefuseSecretWalk,
                args: crate::ir::Args::from([value, walk]),
            },
            on_error: Some(landing),
            raise_site: None,
        });
    }

    /// Emits [`Helper::WidenShape`] for `value`, an object that passed every
    /// field of a shape ([`TestShape::Widened`]).
    fn widen_shape(&mut self, value: ValueId, env: &mut Env, cur: BlockId) {
        let landing = self.landing_block(env);
        self.blocks[cur.index() as usize].insts.push(Inst {
            result: None,
            ty: None,
            kind: InstKind::HelperCall {
                helper: Helper::WidenShape,
                args: crate::ir::Args::from([value]),
            },
            on_error: Some(landing),
            raise_site: None,
        });
    }

    /// Stages the subject `e` of a type test, lowered to `(v, ty)`, while the
    /// code in `later` runs, and says who owns it: a fresh one, and a borrowed
    /// one that code can free. The caller releases what is staged once the
    /// test is done.
    pub(super) fn stage_test_subject(
        &mut self,
        e: &Expr,
        (v, ty): (ValueId, Ty),
        later: Later<'_>,
        cur: BlockId,
    ) -> OperandOwner {
        let owner = self.borrowed_operand(OperandSite::TypeTest, e, (v, ty), later, cur);
        if ty.is_refcounted() && owner != OperandOwner::Slot {
            self.own_temporary(v);
        }
        owner
    }

    /// `$x is Shape`'s field walk for a caller that is not an `is`:
    /// `rule:types/conversion`'s shape row
    /// (`Self::lower_shape_conversion`), which throws where this answers
    /// `false`. The subject is borrowed, as [`Self::emit_test_shape`] borrows
    /// it, and `*cur` moves to the block the answer is read in.
    pub(super) fn emit_shape_walk(
        &mut self,
        shape: TypeId,
        value: ValueId,
        subject: Ty,
        span: Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> ValueId {
        let Some(walk) = test_shape(shape, self.exprs, self.checked_types, self.enums) else {
            panic!(
                "nvs-ir: `as {:?}` reached lowering with no run-time row — `nvs_types` records \
                 a shape conversion only for a shape with no `secret` field, and every \
                 other field type has one",
                self.checked_types.get(shape)
            );
        };
        self.emit_test_shape(walk, value, subject, span, env, cur).0
    }

    /// One [`TestShape`]'s comparison, over a subject already lowered and read
    /// by nobody else — [`Self::lower_type_test`]'s arms, reachable a second
    /// time because a union's and an intersection's rows are their members'.
    ///
    /// A shape's field is read through its `get` hook, which is program code.
    /// So where [`TestShape::reads_fields`] holds, the caller keeps the subject
    /// alive for the whole walk and stages a fresh one.
    ///
    /// The subject is only read here and released by the caller once, however
    /// many members read it, so nothing in this walk retains it. A row that
    /// retains something of its own releases it in the block it emitted it
    /// into, which is what lets a chain branch away between two members.
    pub(super) fn emit_test_shape(
        &mut self,
        shape: TestShape,
        value: ValueId,
        subject: Ty,
        span: Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        match shape {
            TestShape::Tag(repr) if subject == Ty::Tagged => self.emit(
                *cur,
                Ty::Bool,
                InstKind::TagIs {
                    operand: value,
                    repr,
                },
            ),
            // `rule:types/class-reference`'s `?class<T>` is not tagged and can
            // still be `null`, which is the word zero ([`Ty::ClassDesc`]). A
            // `class<T>` that cannot be `null` is never zero.
            TestShape::Tag(Ty::Null) if subject == Ty::ClassDesc => {
                let word = self.class_desc_word(value, subject, *cur);
                let (zero, _) = self.emit(*cur, Ty::Int, InstKind::ConstInt(0));
                self.emit(
                    *cur,
                    Ty::Bool,
                    InstKind::BinOp {
                        op: BinOp::Eq,
                        lhs: word,
                        rhs: zero,
                    },
                )
            }
            TestShape::Tag(repr) => self.emit(*cur, Ty::Bool, InstKind::ConstBool(subject == repr)),
            // A single-value type is two comparisons rather than one: the tag says
            // the payload word may be read at this representation, and the
            // payload says whether it holds the one value the type is. They
            // are `&&`-shaped and not folded together because the second must
            // not run where the first missed — a `string` literal's compare is
            // `nvs_str_eq` through two pointers, and the payload of a value
            // tagged anything else is not one.
            TestShape::Literal { repr, atom } if subject == Ty::Tagged => {
                let tagged = *cur;
                let (carries, _) = self.emit(
                    tagged,
                    Ty::Bool,
                    InstKind::TagIs {
                        operand: value,
                        repr,
                    },
                );
                let (missed, _) = self.emit(tagged, Ty::Bool, InstKind::ConstBool(false));
                let payload = self.new_block();
                let merge = self.new_block();
                let payload_edge = self.ids.next_edge(span);
                let missed_edge = self.ids.next_edge(span);
                self.seal(
                    tagged,
                    Terminator::Branch {
                        cond: carries,
                        then_block: payload,
                        then_edge: payload_edge,
                        else_block: merge,
                        else_edge: missed_edge,
                    },
                );
                // The unchecked narrowing [`InstKind::Untag`] is for, with the
                // branch above as the proof — and the proof holds on this edge
                // alone, which is the whole reason for the block. Nothing is
                // merged but the answer: both edges assign nothing, so there
                // is no `Env` to reconcile, exactly as
                // [`Self::lower_single_value_membership`]'s chain has none.
                let (narrowed, _) = self.emit(
                    payload,
                    payload_repr(repr),
                    InstKind::Untag { operand: value },
                );
                let (equal, _) = self.single_value_payload_eq(payload, narrowed, &atom);
                self.seal(payload, Terminator::Jump(merge));
                let answer = self.emit(
                    merge,
                    Ty::Bool,
                    InstKind::Phi {
                        incoming: vec![(tagged, missed), (payload, equal)],
                    },
                );
                *cur = merge;
                answer
            }
            // A subject carrying exactly one tag has answered the first
            // comparison already, so the payload one stands alone: `int $n; $n
            // is 5` is one machine compare, and no fold at the checker could
            // have settled it — the two types are not disjoint and neither
            // contains the other.
            TestShape::Literal { repr, atom } if subject == repr => {
                // The reinterpret is an enum case's, for the reason
                // [`Self::reinterpret_enum_to_backing`] gives; every other atom
                // already arrives at the representation it compares at, where
                // that call is the identity.
                let (narrowed, _) = self.reinterpret_enum_to_backing(value, subject, cur);
                self.single_value_payload_eq(*cur, narrowed, &atom)
            }
            // Every other representation carries a tag this literal's is not,
            // which is the class and element rows' constant reached for the
            // same reason.
            TestShape::Literal { .. } => self.emit(*cur, Ty::Bool, InstKind::ConstBool(false)),
            // The descriptor walk `as C` already emits, on the two
            // representations that can reach a descriptor at all. Every other
            // subject holds no object, so the answer is a constant — a `mixed`
            // is the [`Ty::Tagged`] arm and a scalar's disjointness folded at
            // the checker, which leaves this branch reachable only if a fold is
            // ever weakened.
            TestShape::Class(name) if matches!(subject, Ty::Object | Ty::Tagged) => self.emit(
                *cur,
                Ty::Bool,
                InstKind::ClassTest {
                    value,
                    class: TestedClass::Named(name),
                },
            ),
            TestShape::Class(_) => self.emit(*cur, Ty::Bool, InstKind::ConstBool(false)),
            // The same walk behind the refusal of a class that gives secret
            // values, because the true edge reads each value as `mixed`.
            TestShape::ErasedWalk { name, walk } => {
                if matches!(subject, Ty::Object | Ty::Tagged) {
                    self.refuse_secret_walk(value, walk, env, *cur);
                }
                self.emit_test_shape(TestShape::Class(name), value, subject, span, env, cur)
            }
            // The value arm's walk, against the frame's called class.
            TestShape::CalledClass if matches!(subject, Ty::Object | Ty::Tagged) => {
                let desc = self.lsb();
                self.emit(
                    *cur,
                    Ty::Bool,
                    InstKind::ClassTest {
                        value,
                        class: TestedClass::Descriptor(desc),
                    },
                )
            }
            TestShape::CalledClass => self.emit(*cur, Ty::Bool, InstKind::ConstBool(false)),
            // The checked build's row, which [`super::checked`] puts where a
            // class row was. Only the label differs.
            TestShape::IfDeclared(name) if matches!(subject, Ty::Object | Ty::Tagged) => self.emit(
                *cur,
                Ty::Bool,
                InstKind::ClassTest {
                    value,
                    class: TestedClass::IfDeclared(name),
                },
            ),
            TestShape::IfDeclared(_) => self.emit(*cur, Ty::Bool, InstKind::ConstBool(false)),
            // A class nothing is an instance of answers without reading the
            // subject at all, which is the one class row that reaches no
            // descriptor.
            TestShape::Never => self.emit(*cur, Ty::Bool, InstKind::ConstBool(false)),
            // `as ?array<T>` is the walk that answers rather than throws, so
            // this is that lowering with the value thrown away and its absence
            // read as the answer — one `Helper::ToArrayOfOrNull` and no second
            // walk anywhere in the tree. The result carries a reference of its
            // own (`nvs_runtime::helpers`' `to_array_of` retains), so it is
            // released as soon as the tag has been read; releasing the `null`
            // it answers with on the false edge is the no-op every other `?T`
            // consumer relies on.
            TestShape::ArrayOf(tags) if matches!(subject, Ty::Array | Ty::Tagged) => {
                let (word, _) = self.emit(*cur, Ty::Uint, InstKind::ConstUint(tags));
                let (walked, _) = self.emit_fallible(
                    *cur,
                    Ty::Tagged,
                    InstKind::HelperCall {
                        helper: Helper::ToArrayOfOrNull,
                        args: crate::ir::Args::from([value, word]),
                    },
                    env,
                );
                let (absent, _) = self.emit(*cur, Ty::Bool, InstKind::IsNull { operand: walked });
                self.emit_release(*cur, walked);
                self.emit(
                    *cur,
                    Ty::Bool,
                    InstKind::UnOp {
                        op: UnOp::Not,
                        operand: absent,
                    },
                )
            }
            // Nothing else holds an array, so the walk would answer one
            // constant — see the class row above, which reaches its own for the
            // same reason.
            TestShape::ArrayOf(_) => self.emit(*cur, Ty::Bool, InstKind::ConstBool(false)),
            // The same walk with the element's own row inside it instead of a
            // tag nibble, lowered because no helper can be handed a
            // [`TestShape`] across the ABI.
            TestShape::Every(element) if matches!(subject, Ty::Array | Ty::Tagged) => {
                self.emit_every_element(*element, value, subject, span, env, cur)
            }
            TestShape::Every(_) => self.emit(*cur, Ty::Bool, InstKind::ConstBool(false)),
            // `rule:types/shape-type`'s walk, one field at a time: the probe
            // asks whether the subject carries the key, and only the proven
            // edge reads it — which is what makes that read's error edge
            // unreachable (`InstKind::SlotProbe`). An absent key is the
            // *field's* own answer rather than the shape's, since `{ a?: int }`
            // accepts a subject without one, so the two edges merge on a phi
            // instead of the chain's early branch deciding for them.
            //
            // The read is at [`Ty::Tagged`] and not at what the shape declares:
            // the question is what the subject's own class put in the slot. It
            // borrows, so nothing here releases it and the caller's single
            // release still covers the subject.
            TestShape::Field {
                name,
                slot,
                required,
                value: field,
            } if matches!(subject, Ty::Object | Ty::Tagged) => {
                let probed = *cur;
                let (present, _) = self.emit(
                    probed,
                    Ty::Bool,
                    InstKind::SlotProbe {
                        object: value,
                        field: name.clone(),
                        slot,
                    },
                );
                let (missing, _) = self.emit(probed, Ty::Bool, InstKind::ConstBool(!required));
                let read = self.new_block();
                let merge = self.new_block();
                let read_edge = self.ids.next_edge(span);
                let missing_edge = self.ids.next_edge(span);
                self.seal(
                    probed,
                    Terminator::Branch {
                        cond: present,
                        then_block: read,
                        then_edge: read_edge,
                        else_block: merge,
                        else_edge: missing_edge,
                    },
                );
                // The read gives an owned reference, which is staged while the
                // field's own test runs and released once it ends.
                let mark = self.temporaries_mark();
                let (held, _) = self.emit_fallible(
                    read,
                    Ty::Tagged,
                    InstKind::SlotGet {
                        object: value,
                        field: name,
                        slot,
                        absent: AbsentKey::Throws,
                    },
                    env,
                );
                self.own_temporary(held);
                let mut tested = read;
                let (answer, _) =
                    self.emit_test_shape(*field, held, Ty::Tagged, span, env, &mut tested);
                self.release_temporaries_since(mark, tested);
                self.seal(tested, Terminator::Jump(merge));
                let phi = self.emit(
                    merge,
                    Ty::Bool,
                    InstKind::Phi {
                        incoming: vec![(probed, missing), (tested, answer)],
                    },
                );
                *cur = merge;
                phi
            }
            // Nothing else holds an object, so no field of it could be there —
            // the class row's constant, reached for the same reason.
            TestShape::Field { .. } => self.emit(*cur, Ty::Bool, InstKind::ConstBool(false)),
            TestShape::Widened => {
                if matches!(subject, Ty::Object | Ty::Tagged) {
                    self.widen_shape(value, env, *cur);
                }
                self.emit(*cur, Ty::Bool, InstKind::ConstBool(true))
            }
            TestShape::Any(members) => self.emit_test_chain(
                members,
                true,
                TestSubject {
                    value,
                    repr: subject,
                    span,
                },
                env,
                cur,
            ),
            TestShape::All(members) => self.emit_test_chain(
                members,
                false,
                TestSubject {
                    value,
                    repr: subject,
                    span,
                },
                env,
                cur,
            ),
        }
    }

    /// [`TestShape::Every`]'s walk: whether every element of an array answers
    /// one row, as a lowered loop over the cursor `foreach` steps.
    ///
    /// Three exits, and the loop is the middle one: a subject that carries no
    /// array declines before a slot is read, a drained array answers `true`
    /// having found no element that declined, and the first element that
    /// declines answers `false` without reading the rest. An empty array is the
    /// second of those, which is what makes the row vacuously true — the same
    /// answer `as array<T>` gives one.
    ///
    /// **Nothing is retained here.** [`InstKind::ArrayValueAt`] borrows and the
    /// element's row only reads. The caller holds a subject that another task
    /// can replace at the poll ([`TestShape::runs_other_code`]), and that one
    /// reference covers everything this touches, a nested array included. The
    /// untag of a [`Ty::Tagged`] subject is the same reference read one
    /// representation down, not a second one, and sits on the edge the tag
    /// compare proved.
    ///
    /// The back edge carries a safepoint poll ([`InstKind::Safepoint`]) like
    /// every other loop this crate lowers: the array is the request's, so its
    /// length is the request's too, and a walk that cannot be preempted is
    /// `rule:programs/memory-priority`'s first priority spent for nothing.
    fn emit_every_element(
        &mut self,
        element: TestShape,
        value: ValueId,
        subject: Ty,
        span: Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let (answer, _) =
            self.emit_every_element_with(element, value, subject, false, span, env, cur);
        (answer, Ty::Bool)
    }

    /// [`Self::emit_every_element`], and with `witness` also the first
    /// element that declined, as a borrowed [`Ty::Tagged`] that is `null` on
    /// every other exit. A `covariant` variadic parameter's error names it
    /// (`rule:classes/a-covariant-type-is-checked-where-a-value-enters`).
    #[expect(
        clippy::too_many_arguments,
        reason = "the walk's own operands, the witness switch, and the env and \
                  block every emitted test threads"
    )]
    pub(super) fn emit_every_element_with(
        &mut self,
        element: TestShape,
        value: ValueId,
        subject: Ty,
        witness: bool,
        span: Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Option<ValueId>) {
        let merge = self.new_block();
        let mut incoming = Vec::new();
        let mut witnesses = Vec::new();
        // A `Ty::Array` subject is the array; a `Ty::Tagged` one is it only
        // where the tag says so, and the untag is unchecked
        // ([`InstKind::Untag`]), so it goes after the branch rather than before.
        let (array, entry) = if subject == Ty::Tagged {
            let (carries, _) = self.emit(
                *cur,
                Ty::Bool,
                InstKind::TagIs {
                    operand: value,
                    repr: Ty::Array,
                },
            );
            let (missed, _) = self.emit(*cur, Ty::Bool, InstKind::ConstBool(false));
            incoming.push((*cur, missed));
            if witness {
                let none = self.emit_tagged_null(*cur, env);
                witnesses.push((*cur, none));
            }
            let enter = self.new_block();
            let enter_edge = self.ids.next_edge(span);
            let missed_edge = self.ids.next_edge(span);
            self.seal(
                *cur,
                Terminator::Branch {
                    cond: carries,
                    then_block: enter,
                    then_edge: enter_edge,
                    else_block: merge,
                    else_edge: missed_edge,
                },
            );
            let (array, _) = self.emit(enter, Ty::Array, InstKind::Untag { operand: value });
            (array, enter)
        } else {
            (value, *cur)
        };
        let (start, _) = self.emit(entry, Ty::Int, InstKind::ConstInt(0));
        let header = self.new_block();
        self.seal(entry, Terminator::Jump(header));

        // The cursor's phi is written by hand and patched from the back edge
        // below, `Self::lower_while`'s way: the value it carries round the loop
        // is defined by the body, which cannot exist yet.
        let cursor = self.ids.next_value();
        let cursor_phi = self.blocks[header.index() as usize].insts.len();
        self.blocks[header.index() as usize].insts.push(Inst {
            result: Some(cursor),
            ty: Some(Ty::Int),
            kind: InstKind::Phi {
                incoming: vec![(entry, start)],
            },
            on_error: None,
            raise_site: None,
        });
        let (slot, _) = self.emit(
            header,
            Ty::Int,
            InstKind::ArrayNextSlot {
                array,
                from: cursor,
            },
        );
        let (exhausted_at, _) = self.emit(header, Ty::Int, InstKind::ConstInt(0));
        let (more, _) = self.emit(
            header,
            Ty::Bool,
            InstKind::BinOp {
                op: BinOp::GtEq,
                lhs: slot,
                rhs: exhausted_at,
            },
        );
        let (drained, _) = self.emit(header, Ty::Bool, InstKind::ConstBool(true));
        incoming.push((header, drained));
        if witness {
            let none = self.emit_tagged_null(header, env);
            witnesses.push((header, none));
        }
        let body = self.new_block();
        let body_edge = self.ids.next_edge(span);
        let drained_edge = self.ids.next_edge(span);
        self.seal(
            header,
            Terminator::Branch {
                cond: more,
                then_block: body,
                then_edge: body_edge,
                else_block: merge,
                else_edge: drained_edge,
            },
        );

        // The element is read at `Ty::Tagged` because that is what an array
        // slot holds: the subject's own declared element type is not what is
        // being asked about, and against a `mixed` subject there is none.
        let mut body_cur = body;
        let (held, _) = self.emit(body, Ty::Tagged, InstKind::ArrayValueAt { array, slot });
        let (answer, _) = self.emit_test_shape(element, held, Ty::Tagged, span, env, &mut body_cur);
        let (one, _) = self.emit(body_cur, Ty::Int, InstKind::ConstInt(1));
        // A slot index cannot reach `i64::MAX`, so this add never throws, and
        // the landing block it carries is on an edge no run takes —
        // `Self::lower_foreach`'s own cursor step says the rest.
        let (next, _) = self.emit_fallible(
            body_cur,
            Ty::Int,
            InstKind::BinOp {
                op: BinOp::Add,
                lhs: slot,
                rhs: one,
            },
            env,
        );
        let (declined, _) = self.emit(body_cur, Ty::Bool, InstKind::ConstBool(false));
        incoming.push((body_cur, declined));
        if witness {
            witnesses.push((body_cur, held));
        }
        self.emit_safepoint(body_cur, env);
        let inst = &mut self.blocks[header.index() as usize].insts[cursor_phi];
        let InstKind::Phi {
            incoming: carried, ..
        } = &mut inst.kind
        else {
            unreachable!("the instruction this index names is the cursor phi written just above");
        };
        carried.push((body_cur, next));
        let again_edge = self.ids.next_edge(span);
        let declined_edge = self.ids.next_edge(span);
        self.seal(
            body_cur,
            Terminator::Branch {
                cond: answer,
                then_block: header,
                then_edge: again_edge,
                else_block: merge,
                else_edge: declined_edge,
            },
        );
        *cur = merge;
        let (answer, _) = self.emit(merge, Ty::Bool, InstKind::Phi { incoming });
        let witness = witness.then(|| {
            let incoming = witnesses;
            self.emit(merge, Ty::Tagged, InstKind::Phi { incoming }).0
        });
        (answer, witness)
    }

    /// A `null` at [`Ty::Tagged`], emitted into `block`.
    fn emit_tagged_null(&mut self, block: BlockId, env: &mut Env) -> ValueId {
        let (null, _) = self.emit(block, Ty::Null, InstKind::ConstNull);
        self.coerce(block, null, Ty::Null, Ty::Tagged, env)
    }

    /// `rule:types/type-test`'s union and intersection rows: each member's own
    /// test in turn, stopping at the first one that decides the answer.
    ///
    /// `decided` is what stopping early answers with — `true` for a union,
    /// whose first `true` is the whole answer, and `false` for an
    /// intersection, whose first `false` is. That single parameter is the only
    /// difference between the two, which is why there is one chain and not
    /// two: they are the same walk with the branch's edges swapped, and a
    /// second copy is the one that eventually disagrees.
    ///
    /// The shape is [`Self::lower_or`]'s and [`Self::lower_and`]'s, with the
    /// operands already in hand instead of lowered per edge, and no `Env` is
    /// merged: a member test binds nothing, so the early edges carry only the
    /// constant they decided on — [`Self::lower_single_value_membership`]'s chain
    /// has no environment to reconcile for the same reason.
    ///
    /// Each member reads the subject and owns none of it, so a chain holds
    /// nothing across an edge and the caller's single release still covers it.
    fn emit_test_chain(
        &mut self,
        members: Vec<TestShape>,
        decided: bool,
        subject: TestSubject,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        // An empty chain is the identity of the operation it chains: nothing
        // to answer `true` makes a [`TestShape::Any`] `false`, and nothing to
        // answer `false` makes a [`TestShape::All`] `true`. A union or an
        // intersection never arrives empty —
        // `nvs_types::ty::TypeInterner::make_union` collapses a one-member
        // union to that member and interns no empty one. Two rows build an
        // empty chain on purpose: an enum declaring no cases, whose set of
        // values is empty and which therefore holds no value at all, and a
        // shape's `mixed` field, which every value satisfies.
        if members.is_empty() {
            return self.emit(*cur, Ty::Bool, InstKind::ConstBool(!decided));
        }
        let merge = self.new_block();
        let last = members.len().saturating_sub(1);
        let mut incoming = Vec::with_capacity(members.len());
        for (index, member) in members.into_iter().enumerate() {
            let (answer, _) =
                self.emit_test_shape(member, subject.value, subject.repr, subject.span, env, cur);
            // The last member is not a branch: whatever it answered is the
            // chain's answer, every earlier one having declined to stop.
            if index == last {
                incoming.push((*cur, answer));
                self.seal(*cur, Terminator::Jump(merge));
                break;
            }
            let (early, _) = self.emit(*cur, Ty::Bool, InstKind::ConstBool(decided));
            incoming.push((*cur, early));
            let next = self.new_block();
            let early_edge = self.ids.next_edge(subject.span);
            let next_edge = self.ids.next_edge(subject.span);
            let (then_block, then_edge, else_block, else_edge) = if decided {
                (merge, early_edge, next, next_edge)
            } else {
                (next, next_edge, merge, early_edge)
            };
            self.seal(
                *cur,
                Terminator::Branch {
                    cond: answer,
                    then_block,
                    then_edge,
                    else_block,
                    else_edge,
                },
            );
            *cur = next;
        }
        *cur = merge;
        self.emit(merge, Ty::Bool, InstKind::Phi { incoming })
    }

    /// The payload half of `rule:types/type-test`'s literal row: a value
    /// already at the representation its tag names, against the one constant
    /// the single-value type is.
    ///
    /// [`Self::lower_single_value_membership`]'s arm without the chain — one atom
    /// rather than a set, and an answer rather than a branch to a throw —
    /// over the same [`super::convert::single_value_constant`] table, so `$x as
    /// 'yay'` and `$x is 'yay'` compare the identical way.
    fn single_value_payload_eq(
        &mut self,
        block: BlockId,
        value: ValueId,
        atom: &SingleValueAtom,
    ) -> (ValueId, Ty) {
        let (kind, ty) = single_value_constant(atom);
        let (wanted, _) = self.emit(block, ty, kind);
        let equal = self.emit(
            block,
            Ty::Bool,
            InstKind::BinOp {
                op: BinOp::Eq,
                lhs: value,
                rhs: wanted,
            },
        );
        // The constant is fresh and this comparison is its one and only use —
        // the policy [`Self::lower_single_value_membership`] applies to its own.
        if ty.is_refcounted() {
            self.emit_release(block, wanted);
        }
        equal
    }

    /// `rule:classes/clone-is-shallow`: PHP's shallow, same-heap, single-level copy, with
    /// no `__clone` hook to run — so the whole operation is one
    /// instruction, and the result is a fresh object with exactly one
    /// owner, the same as `new`.
    ///
    /// # A tagged operand
    ///
    /// A [`Ty::Tagged`] operand arrives here on purpose. `nvs_types`'
    /// `expr::members::reject_non_object_clone` refuses a type that can hold no
    /// object and passes `mixed`, `object` and every union — `?Foo` among them —
    /// because a value that is one at run time names the class to instantiate.
    /// [`Self::guard_cloneable`] asks the one question that leaves, and the copy
    /// itself is then the same single instruction either way.
    ///
    /// # Panics
    ///
    /// Panics naming the operand's representation if it is neither
    /// [`Ty::Object`] nor [`Ty::Tagged`]. Those two are what
    /// `reject_non_object_clone`'s `can_hold_an_object` predicate lets past, so
    /// a third is a bug in this crate and not a shape a program can write.
    fn lower_clone_expr(
        &mut self,
        inner: &Expr,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty) {
        let (v, ty) = self.lower_expr(inner, None, env, cur);
        assert!(
            matches!(ty, Ty::Object | Ty::Tagged),
            "`clone`'s operand is a `Ty::Object` or a `Ty::Tagged`, the pair \
             `nvs_types::expr::members::reject_non_object_clone` admits — representation \
             {ty:?} means this is a bug in nvs-ir"
        );
        let borrowed = self.sole_operand_borrowed(inner);
        let object = self.guard_cloneable(v, ty, borrowed, inner.span, env, cur);
        // A generator is an object, and `rule:iteration/generator-stays-in-one-isolate`
        // still refuses to copy it. Asked of every operand, because a generator
        // types as `Iterator<T>` and a program's own classes do too. A fresh
        // operand is staged for the guard's error edge.
        let mark = self.temporaries_mark();
        if !borrowed {
            self.own_temporary(object);
        }
        let landing = self.landing_block(env);
        self.forget_temporaries_since(mark);
        self.blocks[cur.index() as usize].insts.push(Inst {
            result: None,
            ty: None,
            kind: InstKind::HelperCall {
                helper: Helper::CloneGuard,
                args: crate::ir::Args::from([object]),
            },
            on_error: Some(landing),
            raise_site: None,
        });
        let result = self.emit(*cur, Ty::Object, InstKind::Clone { object });
        // The operand is only *read* — see `InstKind::Clone`. A fresh
        // one nothing else owns is released right after, the same
        // "release a fresh value once its one and only use is done"
        // rule `Self::concat_operand`'s caller applies, and a tagged one is
        // released through the object [`InstKind::Untag`] carried the
        // reference onto.
        if !borrowed {
            self.emit_release(*cur, object);
        }
        result
    }

    /// The tag question a [`Ty::Tagged`] `clone` operand's type did not settle,
    /// asked in front of the copy: whether there is an object to copy at all.
    /// `cur` is left on the block where there is, and the value handed back is
    /// that object. A [`Ty::Object`] operand is handed straight back, its class
    /// being the checker's own answer.
    ///
    /// **The wording is PHP's, word for word**, and it is rendered in
    /// `nvs_runtime`'s `nvs_clone_not_an_object` rather than here because PHP
    /// names the type it was given, which is a tag the operand carries and not
    /// a type this crate holds.
    ///
    /// That helper never returns, so it takes the operand's reference with it
    /// and a borrowed operand is retained in front of the call: an instruction
    /// emitted after a call that never returns sits in a block only an `Ok`
    /// would reach, which is the same inversion [`Helper::SingleValueMismatch`]
    /// carries for its own rendered argument.
    ///
    /// **What it spends** (`rule:programs/memory-priority`): the one tag compare
    /// [`Self::split_on_object_tag`] states, and no allocation on the path where
    /// the tag holds.
    fn guard_cloneable(
        &mut self,
        v: ValueId,
        ty: Ty,
        borrowed: bool,
        span: Span,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> ValueId {
        if ty != Ty::Tagged {
            return v;
        }
        let (object, not_an_object) = self.split_on_object_tag(v, span, cur);
        if borrowed {
            self.emit_retain(not_an_object, v);
        }
        let landing = self.landing_block(env);
        self.blocks[not_an_object.index() as usize]
            .insts
            .push(Inst {
                result: None,
                ty: None,
                kind: InstKind::HelperCall {
                    helper: Helper::CloneOperandNotAnObject,
                    args: crate::ir::Args::from([v]),
                },
                on_error: Some(landing),
                raise_site: None,
            });
        // `Helper::CloneOperandNotAnObject` never returns normally, so this jump
        // is unreachable — written anyway because a block still owes a
        // terminator, and the block where the tag held is where control would
        // have gone.
        self.seal(not_an_object, Terminator::Jump(*cur));
        object
    }
}

/// What [`Lowering::open_nullsafe`] is allowed to assume about the tag of a
/// [`Ty::Tagged`] receiver — the one question a member access asks that
/// nothing else in this file does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ReceiverProof {
    /// `nvs_types` proved the tag before this ever ran: a narrowed `?T`, the
    /// non-`null` arm of a `?->`, a receiver whose declared type is a class.
    /// The tagged slot is one [`InstKind::Untag`] away from the object, and
    /// that untag is unchecked on purpose — see [`Lowering::untag_receiver`].
    Proven,
    /// `nvs_types` proved the tag, and the receiver is an enum's case. Its
    /// payload is a number and not a pointer, so untagging it to an object
    /// would make the call's retain write through that number.
    Case(EnumRepr),
    /// Nothing proved it: the receiver is a `mixed`, `rule:types/conversion`'s one
    /// unchecked position, so the value reaching the member may hold any tag
    /// at all. No `Untag` is emitted — an unchecked one over an `int` payload
    /// is a pointer this frame would then dereference — and the tagged value
    /// travels to [`InstKind::SlotGet`], which checks the tag where it
    /// already checks the name (`rule:types/erased-member-access`).
    Erased,
}

/// What [`Lowering::lower_route_link`] reads off a resolved link besides its
/// path: the facts of `nvs_types::ExprInfo::RouteLink`, copied out so the
/// record is not borrowed while lowering runs.
struct RouteLink {
    /// `true` for `urlAbsolute`.
    absolute: bool,
    /// The route's declared path pattern, for `urlSigned` alone.
    signed: Option<String>,
    /// The written position of the argument that fills `$params`, and `None`
    /// where the call left it out.
    params_at: Option<usize>,
    /// The written position of the argument that fills `urlSigned`'s signing
    /// settings.
    settings_at: Option<usize>,
    /// The route's handler, for a link to another module. It is passed after
    /// the path, and the call goes to `nvs_types::CORE_ROUTE_LINK_MODULE`.
    handler: Option<String>,
}

/// The one value every member of an [`TestShape::Any`]/[`TestShape::All`] chain
/// reads, carried as one argument because a chain hands all three parts back
/// down to [`Lowering::emit_test_shape`] unchanged.
#[derive(Clone, Copy)]
struct TestSubject {
    /// The lowered subject itself, owned by [`Lowering::lower_type_test`] and
    /// by no member that reads it.
    value: ValueId,
    /// The representation it arrived at, which is what decides a tag row and
    /// which of a literal row's two halves runs.
    repr: Ty,
    /// The `is` expression's own span, for the edges a chain seals.
    span: Span,
}

/// Which of `rule:types/type-test`'s two shapes one `$x is T` is, read off the
/// checker's own record before the subject is lowered — see
/// [`Lowering::lower_type_test`], whose `&mut self` is why the record cannot
/// simply be matched in place.
enum TypeTestPlan {
    /// The answer is a run-time `bool`, tested against this interned type.
    AtRunTime(TypeId),
    /// The value arm: the class arrives as the descriptor the right-hand side
    /// evaluates to. The type is the `T` of its `class<T>`, which the subject
    /// narrows to.
    AgainstDescriptor(TypeId),
    /// `is static` or, with `true`, `is ?static`: tested against the frame's
    /// called class, [`Lowering::lsb`].
    AgainstCalledClass(bool),
    /// The checker settled the answer. The subject still runs.
    Settled(bool),
}

/// What one `$x is T` costs at run time, which is the whole of what
/// [`Lowering::lower_type_test`] decides — see `rule:types/type-test`'s own
/// table, which states these costs because a reader has to see them before
/// writing a test inside a loop.
pub(super) enum TestShape {
    /// One tag comparison, against the tag this representation carries.
    Tag(Ty),
    /// The descriptor walk [`InstKind::ClassTest`] performs, against this
    /// class or interface label. Never a second walk of its own.
    Class(String),
    /// [`Self::Class`] for an iteration interface with `mixed` for each
    /// argument, such as `Iterable<mixed>`: [`Helper::RefuseSecretWalk`] runs in
    /// front of the walk, so the test throws for a class whose iteration gives
    /// secret values.
    ErasedWalk {
        /// The interface's label.
        name: String,
        /// Its number for the helper ([`erased_walk`]).
        walk: u64,
    },
    /// [`Self::Class`] for the checked build, which [`super::checked`] puts in
    /// its place: [`TestedClass::IfDeclared`]'s test, which passes a class
    /// with no descriptor.
    IfDeclared(String),
    /// [`Self::Class`]'s walk against the frame's called class, read once per
    /// frame by [`Lowering::lsb`]: `rule:statements/static-is-a-member-modifier`'s
    /// `is static`. The walk `$x is $cls` pays, and no more.
    CalledClass,
    /// A class no value is ever an instance of, which is a `Core` namespace
    /// class and nothing else (`nvs_types::expr::testable_core_class`): the
    /// answer is `false` with the subject unread, and there is no descriptor
    /// for [`Self::Class`]'s walk to compare against.
    ///
    /// A test whose *whole* type is one of these never arrives here — the
    /// checker settles it (`rule:types/type-test`), so the row exists for the
    /// positions a fold cannot reach, where only that member is settled: a
    /// union member beside a live one, an array element, a shape field. `[] is
    /// array<Core\Str>` is `true` through this row, an empty array having no
    /// element to fail it.
    Never,
    /// The O(n) element walk `as array<T>` already pays for, against
    /// [`super::array_element_tags`]' word — one tag nibble per level of `T`.
    /// Never a second walk of its own either: the spelling that *answers*
    /// instead of throwing is `as ?array<T>`'s, over the same helper.
    ///
    /// This is the row for every `T` that word can say, and [`Self::Every`] is
    /// the row for the rest. The split is a latency one: the helper walks the
    /// whole array inside the runtime, while [`Self::Every`] pays two calls and
    /// a branch per element for the generality of asking a whole [`TestShape`]
    /// of each one.
    ArrayOf(u64),
    /// The same O(n) element walk, lowered here instead, against one
    /// [`TestShape`] per element — `is array<Foo>`, and every other element
    /// type [`super::array_element_tags`]' word has no room for: a shape, a
    /// union, an enum case, a literal, a `callable`, an array nested past
    /// [`super::ARRAY_ELEMENT_TAG_LEVELS`].
    ///
    /// A tag word cannot carry a class label, so the alternative was a second
    /// runtime walk per element kind. This is the walk `rule:types/type-test`
    /// already owes, over the cursor `foreach` steps
    /// ([`InstKind::ArrayNextSlot`]), with the element read at [`Ty::Tagged`] —
    /// what an array slot holds — and handed to the element's own row. Every
    /// row therefore composes: `is array<{ a: int }>` is this over
    /// [`Self::Field`], and `is array<array<Foo>>` is this over itself.
    ///
    /// There is no `as` spelling to share, because `rule:types/type-test` keeps
    /// `as array<Foo>` refused where it is written (`E0711`) while `is` has to
    /// answer — so this is one implementation of one question, not a second
    /// copy of [`Self::ArrayOf`]'s.
    Every(Box<TestShape>),
    /// The last row of a shape's [`Self::All`], which is there where a field
    /// type may be wider than the subject's own ([`Self::proves_the_type`]).
    /// It tests nothing and answers `true`. The subject passed every field, so
    /// the program now has a view of it, and [`Helper::WidenShape`] flags it.
    Widened,
    /// One field of `rule:types/shape-type`'s shape row: the name is looked up
    /// on the subject's *concrete* class, and where it is there, what it holds
    /// is tested against the field's own row.
    ///
    /// A shape is [`Self::All`] over one of these per field, behind a
    /// [`Self::Tag`] of [`Ty::Object`] — the chain that gives
    /// `rule:types/type-test` its stated O(n): one lookup per field, nothing
    /// allocated, and a subject holding no object declining before any field is
    /// read. That the type is structural and width-subtyped is why the walk is
    /// only over the fields the *shape* names: a subject carrying more than
    /// they ask for still answers `true`.
    Field {
        /// The key, as the shape writes it.
        name: String,
        /// Its position in the *tested* shape's sorted field list — the hint
        /// `InstKind::SlotProbe` and `InstKind::SlotGet` both take, and right
        /// exactly where the subject's own class lays its slots out the same
        /// way.
        slot: u32,
        /// Whether the subject has to carry the key at all —
        /// `nvs_types::ShapeField::required`, in its polarity. A `{ a?: int }`
        /// the subject does not carry answers `true` here with nothing read; a
        /// `{ a: int }` it does not carry answers `false`.
        required: bool,
        /// What the value has to be where the key is there. Tested at
        /// [`Ty::Tagged`]: the class the subject actually is need not be the
        /// shape it was tested against, so nothing static says what its slot
        /// holds.
        value: Box<TestShape>,
    },
    /// A union: each member's own row in turn, stopping at the first that
    /// answers `true`. Never a cost of its own — `$x is int|string` is the two
    /// tag comparisons its members are, and a member expensive on its own is
    /// expensive here for exactly the reason it is alone.
    Any(Vec<TestShape>),
    /// An intersection: [`Self::Any`]'s mirror, stopping at the first member
    /// that answers `false`. `$x is Countable&Traversable` is therefore two
    /// descriptor walks at worst and one whenever the first declines.
    All(Vec<TestShape>),
    /// One tag comparison, and a payload compare behind it. A single-value type
    /// names a single value, so the tag only says the payload word is
    /// readable at this representation and the compare says whether it is
    /// that value — `rule:types/single-value-types`' two halves, over the atom
    /// `as` already reduces the same type to.
    ///
    /// `rule:types/enum-case-type`'s case is this row too, one representation
    /// down: `rule:enums/representation` makes a case its backing integer, so
    /// the tag is that integer's and the compare is against the constant the
    /// run's enum table holds. That rule's own stated consequence rides along
    /// — a value that reached `mixed` is not distinguishable there from its
    /// backing integer, so a `mixed` holding `1` answers `is Rank::Silver`
    /// exactly as one holding `Rank::Silver` does, and the reserved enum tag
    /// is what would separate them.
    Literal {
        /// The representation whose tag the payload compare needs proved
        /// first, and — through [`payload_repr`] — the one the payload is
        /// then read at.
        repr: Ty,
        /// The value that payload has to hold.
        atom: SingleValueAtom,
    },
}

impl TestShape {
    /// Whether a value that passes this row proves the type of the slot it is
    /// in, so that every other value the row admits fits the slot too. A
    /// scalar does. A union, a class and an array do not: a slot of `string`
    /// passes `string|int`, a slot of `Dog` passes `Animal`, and an empty
    /// `array<int>` passes `array<string>`.
    fn proves_the_type(&self) -> bool {
        match self {
            Self::Tag(repr) => !matches!(repr, Ty::Object | Ty::Array | Ty::ClassDesc | Ty::Tagged),
            Self::Literal { .. } => true,
            // An enum is one literal per case, all of one representation.
            Self::Any(members) => {
                let mut kinds = members.iter().map(|member| match member {
                    Self::Literal { repr, .. } => Some(*repr),
                    _ => None,
                });
                match kinds.next() {
                    None => true,
                    Some(first) => first.is_some() && kinds.all(|kind| kind == first),
                }
            }
            _ => false,
        }
    }

    /// Whether other code of the request can run before the test has read its
    /// whole subject: the `get` hook of a property it reads, or another task
    /// at the poll of [`Self::Every`]'s walk. Either can replace the slot the
    /// subject is borrowed from, so the caller holds the subject.
    pub(super) fn runs_other_code(&self) -> bool {
        match self {
            Self::Field { .. } | Self::Every(_) => true,
            Self::Any(members) | Self::All(members) => members.iter().any(Self::runs_other_code),
            Self::Tag(_)
            | Self::Class(_)
            | Self::ErasedWalk { .. }
            | Self::IfDeclared(_)
            | Self::CalledClass
            | Self::Never
            | Self::ArrayOf(_)
            | Self::Widened
            | Self::Literal { .. } => false,
        }
    }
}

/// Which shape `$x is T` takes, or `None` for a row that has none.
///
/// The tag rows are the ones that cost one comparison: a scalar, `null`, plain
/// `object` and a bare `array`. The class row is the descriptor walk, the
/// element row is the array walk, and the literal row — an enum case included
/// — is one tag comparison with a payload compare behind it. A union, an
/// intersection and `iterable` are their members' rows chained, so none of the
/// three is a cost of its own. `callable` is the class row against the one
/// label every callable's environment class conforms to
/// ([`CALLABLE_MARKER`](super::CALLABLE_MARKER)), and
/// `rule:types/callable-signature`'s written signature is that same row one
/// step more specific, against the marker class `nvs_types::callables`
/// resolved for that signature — which is what `exprs` is read for here.
///
/// An enum is `rule:types/enum-case-type`'s row asked of every case at once,
/// and its own arm below owns why the backing tag alone is not the answer.
///
/// # Why the `None`s are unreachable
///
/// `nvs_types::ty::Ty` is `#[non_exhaustive]`, so the walk ends in a wildcard
/// the compiler requires here and no checked program reaches — which is what
/// [`Lowering::lower_type_test`]'s panic states, rather than a gap. Each type
/// falling to it is held back earlier: `rule:types/type-test`'s two refusals
/// are a qualifier (`E0813`) and `void` or `never` (`E0811`), each pinned to a
/// conformance case expecting the code; `mixed`
/// holds every value, so the checker settles that test to `true` instead of
/// lowering it; and `ClassRef`, `PropertyKey`, `ShapeOfCallables` and
/// `CoreShape` are compiler-owned types no source spelling produces.
///
/// The one `None` inside the walk rather than at its end is a written
/// signature the checker recorded no marker for. No checked program produces
/// one either — `nvs_types::check` resolves that table for every unit, and its
/// `collect_signatures` takes every tested signature from the same places this
/// function recurses into: a union member, an intersection member, an array
/// element, a shape field. The `None` keeps it that way rather than a fallback
/// to [`CALLABLE_MARKER`](super::CALLABLE_MARKER), which would answer `true` for
/// a callable of any signature at all.
pub(super) fn test_shape(
    tested: TypeId,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
) -> Option<TestShape> {
    // `QName` is destructured rather than named, for
    // `super::anon_fn::declared_class`'s reason: `nvs-hir` is a
    // dev-dependency of this crate.
    if let CheckedTy::Class(qname, _) = checked_types.get(tested) {
        // A `Core` interface has no descriptor, since no value is an instance
        // of the interface itself. The test is one class test per implementor.
        if let Some(implementors) = nvs_types::core_interface_implementors(qname) {
            return Some(TestShape::Any(
                implementors
                    .iter()
                    .map(|name| TestShape::Class((*name).to_owned()))
                    .collect(),
            ));
        }
        // A `Core` name off `nvs_types::expr::testable_core_class`'s roster is
        // a namespace class: nothing is an instance of one, and the process
        // publishes no descriptor a walk could compare against. The constant
        // row is the answer, and the checker has already folded away every
        // test this one would have decided on its own.
        if qname.is_core() && !nvs_types::expr::testable_core_class(qname) {
            return Some(TestShape::Never);
        }
        let walk = erased_walk(tested, checked_types);
        return Some(class_or_core_implementor(qname.to_string(), walk));
    }
    // A union and an intersection are their members' own rows and add no test
    // of their own; `crate::lower` chains them, answering at the first member
    // that decides. Canonicalization has already flattened and deduplicated
    // the members (`nvs_types::ty::TypeInterner::make_union`), so the chain is
    // as short as the written type allows. One member with no row of its own
    // makes the whole type `None`, which keeps `is array<Foo>|int` a single
    // known gap rather than a chain half of which lowers.
    match checked_types.get(tested) {
        CheckedTy::Union(members) => {
            return members
                .iter()
                .map(|member| test_shape(*member, exprs, checked_types, enums))
                .collect::<Option<Vec<_>>>()
                .map(TestShape::Any);
        }
        CheckedTy::Intersection(members) => {
            return members
                .iter()
                .map(|member| test_shape(*member, exprs, checked_types, enums))
                .collect::<Option<Vec<_>>>()
                .map(TestShape::All);
        }
        // `iterable` holds exactly what `rule:iteration/foreach-subjects`
        // accepts, and each of those is a row that already exists — so this is
        // a chain too, and adds no test of its own. The array tag goes first
        // because it is the one member that reaches no descriptor, then
        // `rule:iteration/two-interfaces`' two interfaces through the walk
        // a class test already emits. Both labels are spelled rather than named
        // for `super::anon_fn::declared_class`'s reason, and a descriptor for
        // each is in every program's class table whether or not the file
        // implements one (`super::lower_program`).
        CheckedTy::Iterable => {
            return Some(TestShape::Any(vec![
                TestShape::Tag(Ty::Array),
                class_or_core_implementor("Iterable".to_owned(), None),
                class_or_core_implementor("Iterator".to_owned(), None),
            ]));
        }
        // `rule:types/callable-values`: a callable object satisfies `callable`
        // and no other value does, so the question is whether the subject is an
        // object of one of the environment classes `super::anon_fn`
        // synthesizes — which is what the marker edge on each of them says.
        // That makes this the descriptor walk a class test already emits, with
        // no field read, no tag of its own and no second table.
        CheckedTy::Callable => {
            return Some(TestShape::Class(super::CALLABLE_MARKER.to_owned()));
        }
        // A written signature asks what a callable's parameters and return type
        // are, and a callable carries neither at run time — the object holds a
        // parameter count and one tag nibble each, for the dynamic call path.
        // What names a signature exactly is the class synthesized per literal,
        // so the answer is the row above one step more specific: a marker
        // supertype per tested signature, conformed to by every literal whose
        // own signature is assignable to it. `nvs_types::callables` owns that
        // relation and why it cannot be computed here; `super::lower_program`
        // emits the descriptor and `super::anon_fn` the edges.
        CheckedTy::CallableSig { .. } => {
            return exprs
                .callable_sig_marker(tested)
                .map(|marker| TestShape::Class(marker.to_owned()));
        }
        // `rule:types/shape-type` makes a shape compile-time-only and
        // structural with width subtyping, so what is left to ask at run time
        // is whether *this object* carries the named fields at the named
        // types: one [`TestShape::Field`] each, chained by [`TestShape::All`]
        // behind the object tag so a subject holding no object declines before
        // any field is read. A field whose own type has no row makes the whole
        // shape `None`, which keeps `is { a: array<Foo> }` a single known gap
        // rather than a walk half of which lowers.
        // `rule:enums/representation` makes a case its backing integer and
        // nothing else, so the enum *itself* is the disjunction of its cases:
        // one [`TestShape::Literal`] per case, chained by [`TestShape::Any`],
        // which is `rule:types/enum-case-type`'s row asked of every case at
        // once. Anything weaker — the backing type's tag alone — would answer
        // `true` for an integer that names no case of this enum while every
        // `is Enum::Case` over that same value answered `false`, and an
        // operator whose whole-type row disagrees with its own case rows is
        // not answering one question. `as EnumName` tests the same closed set
        // and throws where this answers `false`, so both walk
        // [`super::convert::sorted_enum_cases`]. Two cases may carry one value
        // (`rule:enums/declaration`) and the second compare would decide
        // nothing the first did not, so the set is deduplicated — which the
        // sort makes one adjacent pass.
        //
        // What it spends (`rule:programs/memory-priority`): one integer
        // compare per distinct case at worst, allocating nothing, and none at
        // all where the subject's declared type let the checker settle the
        // test. An enum with no cases is inhabited by nothing, so its chain is
        // empty and answers the constant `false` [`Lowering::emit_test_chain`]
        // gives it.
        CheckedTy::Enum(qname, backing) => {
            let info = enums.get(qname).unwrap_or_else(|| {
                panic!(
                    "nvs-ir: `{qname}` is an interned enum type with no entry in the run's enum \
                     table — `nvs_types` interns one only for an enum it resolved, so the two \
                     tables disagree"
                )
            });
            let repr = enum_repr(*backing);
            let mut cases = super::convert::sorted_enum_cases(info);
            cases.dedup_by_key(|(_, value)| *value);
            return Some(TestShape::Any(
                cases
                    .into_iter()
                    .map(|(_, value)| TestShape::Literal {
                        repr,
                        atom: SingleValueAtom::EnumCase(value),
                    })
                    .collect(),
            ));
        }
        CheckedTy::Shape(fields) => {
            let mut rows = Vec::with_capacity(fields.len() + 1);
            rows.push(TestShape::Tag(Ty::Object));
            for (slot, field) in fields.iter().enumerate() {
                rows.push(TestShape::Field {
                    name: field.name.clone(),
                    // A hint, so a shape wider than a `u32` counts loses only
                    // the first comparison of the runtime's scan.
                    slot: u32::try_from(slot).unwrap_or(0),
                    required: field.required,
                    // A `mixed` field holds whatever the key holds, so once
                    // the key is there the field passes: the empty
                    // [`TestShape::All`], which answers `true`. `mixed` has no
                    // row of its own because the checker settles every test
                    // whose whole type it is.
                    value: Box::new(
                        if matches!(
                            checked_types.get(field.ty),
                            CheckedTy::Mixed | CheckedTy::SecretMixed
                        ) {
                            TestShape::All(Vec::new())
                        } else {
                            test_shape(field.ty, exprs, checked_types, enums)?
                        },
                    ),
                });
            }
            // An optional key passes where it is missing, so it proves nothing.
            let proven = rows.iter().skip(1).all(|row| {
                matches!(row, TestShape::Field { required: true, value, .. }
                    if value.proves_the_type())
            });
            if !proven {
                rows.push(TestShape::Widened);
            }
            return Some(TestShape::All(rows));
        }
        _ => {}
    }
    // A single-value type carries its own value, so its atom is built here — all
    // but the enum case's, which `rule:types/enum-case-type` deliberately
    // keeps out of the type and which the run's own enum table holds
    // instead.
    let literal = match checked_types.get(tested) {
        CheckedTy::SingleValueString(text) => {
            Some((Ty::Str, SingleValueAtom::Str(text.to_string())))
        }
        CheckedTy::SingleValueInt(value) => Some((Ty::Int, SingleValueAtom::Int(*value))),
        // `rule:types/grammar`'s two `bool` singletons, which are types here
        // and not values: `$x is true` is this row, `$x == true` is not.
        CheckedTy::True => Some((Ty::Bool, SingleValueAtom::Bool(true))),
        CheckedTy::False => Some((Ty::Bool, SingleValueAtom::Bool(false))),
        CheckedTy::EnumCase(qname, backing, case) => {
            let value = enums.case(qname, case).unwrap_or_else(|| {
                panic!(
                    "nvs-ir: `{qname}::{case}` is an interned enum-case type with no entry in \
                     the run's enum table — `nvs_types` interns one only for a case it \
                     resolved, so the two tables disagree"
                )
            });
            Some((enum_repr(*backing), SingleValueAtom::EnumCase(value)))
        }
        _ => None,
    };
    if let Some((repr, atom)) = literal {
        return Some(TestShape::Literal { repr, atom });
    }
    Some(TestShape::Tag(match checked_types.get(tested) {
        CheckedTy::Bool => Ty::Bool,
        CheckedTy::Int => Ty::Int,
        CheckedTy::Uint => Ty::Uint,
        CheckedTy::Float => Ty::Float,
        CheckedTy::Decimal => Ty::Decimal,
        // A qualifier is erased here like everywhere below the checker. The
        // checker puts the subject's qualifiers on the tested type
        // (`rule:types/type-test`): `$m is string` over a `mixed` records
        // `tainted string`, `$s is string` over a `?secret string` records
        // `secret string`, and `as tainted {…}` tests its fields.
        CheckedTy::String
        | CheckedTy::TaintedString
        | CheckedTy::SecretString
        | CheckedTy::SecretTaintedString => Ty::Str,
        CheckedTy::Bytes
        | CheckedTy::TaintedBytes
        | CheckedTy::SecretBytes
        | CheckedTy::SecretTaintedBytes => Ty::Bytes,
        CheckedTy::Null => Ty::Null,
        // Plain `object` and nothing narrower: `rule:types/grammar`'s opaque
        // top of every class type is exactly "carries `Tag::Object`", while a
        // `Class` erases to the same representation and still owes the
        // descriptor walk.
        CheckedTy::Object => Ty::Object,
        // A bare `array` is `array<mixed>` (`nvs_types::lower::lower_type`),
        // and every value carrying `Tag::Array` holds one.
        CheckedTy::Array(element, _)
            if matches!(
                checked_types.get(*element),
                CheckedTy::Mixed | CheckedTy::SecretMixed
            ) =>
        {
            Ty::Array
        }
        // A named element type is the walk instead. Where one tag word says the
        // whole of `T`, that word is all the shared helper takes; where it does
        // not — a class, a shape, a `callable`, an enum, a literal, a union —
        // the same walk is lowered here over the element's own row, which is
        // what `as array<T>` has no need of, refusing each of those where it is
        // written (`E0711`) while `rule:types/type-test` makes `is` answer.
        CheckedTy::Array(element, _) => {
            if let Some(tags) = array_element_tags(tested, checked_types) {
                return Some(TestShape::ArrayOf(tags));
            }
            return Some(TestShape::Every(Box::new(test_shape(
                *element,
                exprs,
                checked_types,
                enums,
            )?)));
        }
        // A qualified atom never reaches here: `is tainted string` is `E0813`,
        // there being no run-time bit to read.
        _ => return None,
    }))
}

/// The recipe of a class query's rows (`rule:programs/classes`): one
/// `Core\Program\FoundClass` row per listed class, keyed `0` upward in the
/// checker's order, each named by its class's full name. `nvs-codegen` links
/// each row to the immortal row it builds once per unit.
fn found_rows(classes: &[impl ToString]) -> nvs_types::FieldDefault {
    nvs_types::FieldDefault::Array(
        classes
            .iter()
            .enumerate()
            .map(|(at, class)| {
                (
                    at.to_string(),
                    nvs_types::FieldDefault::Found(nvs_types::FoundRow {
                        name: class.to_string(),
                        built: None,
                    }),
                )
            })
            .collect(),
    )
}

/// The test for `label`, and for each `Core` class the checker reads as
/// implementing it.
///
/// `rule:iteration/keyed-interfaces`: a `Core` class has no `implements`
/// clause. `nvs_types::core_lib` seeds its edge to `Iterable` and
/// `KeyedIterable` from `nvs_stdlib::registry::ITERABLES` and
/// `KEYED_ITERABLES`. A `Core` class's descriptor is the process's, and the
/// interface's descriptor is this unit's, so the descriptor cannot list the
/// interface. Each such class is therefore one more class test in the chain,
/// and `is Iterable<T>` holds for a `Core\ObjectMap` as the checker says it
/// does. `Iterator` and `KeyedIterator` take the classes that `iterate()` and
/// `iterateKeyed()` return (`nvs_stdlib::walk_classes`), for the same reason.
/// The rosters are read directly, so no class is recorded as used. Any other
/// label is its own class test, and costs nothing more.
///
/// Known gap: the checker reads `Core\Uuid` as a `Parses` and accepts it for
/// a `Parses` parameter, but no roster here covers `Parses`, so
/// `$x is Parses` is false for a `Core\Uuid`.
///
/// With `walk`, the row for `label` is [`TestShape::ErasedWalk`]. A `Core` class
/// needs no such row: its type arguments say `secret`, and the checker refuses
/// it where it becomes an `object`.
fn class_or_core_implementor(label: String, walk: Option<u64>) -> TestShape {
    let core: Vec<&'static str> = match label.as_str() {
        "Iterable" => nvs_stdlib::registry::ITERABLES
            .iter()
            .map(|(name, _)| *name)
            .collect(),
        "KeyedIterable" => nvs_stdlib::registry::KEYED_ITERABLES
            .iter()
            .map(|(name, _, _)| *name)
            .collect(),
        "Iterator" => nvs_stdlib::walk_classes(false).collect(),
        "KeyedIterator" => nvs_stdlib::walk_classes(true).collect(),
        _ => Vec::new(),
    };
    let core: Vec<&str> = core
        .into_iter()
        .filter(|name| nvs_stdlib::class_has_descriptor(name))
        .collect();
    let own = match walk {
        Some(walk) => TestShape::ErasedWalk { name: label, walk },
        None => TestShape::Class(label),
    };
    if core.is_empty() {
        return own;
    }
    let mut rows = vec![own];
    rows.extend(
        core.into_iter()
            .map(|name| TestShape::Class(name.to_owned())),
    );
    TestShape::Any(rows)
}

/// The number [`Helper::RefuseSecretWalk`] takes for type `id`, where it is an
/// iteration interface with `mixed` for each argument. `None` for every other
/// type: the checker proved the arguments of an `Iterator<secret string>`, so
/// its reader knows that each value is `secret`.
pub(super) fn erased_walk(id: TypeId, checked_types: &TypeInterner) -> Option<u64> {
    let CheckedTy::Class(qname, args) = checked_types.get(id) else {
        return None;
    };
    let only_mixed = args
        .iter()
        .all(|&arg| matches!(checked_types.get(arg), CheckedTy::Mixed));
    if !only_mixed {
        return None;
    }
    match qname.as_str() {
        "Iterable" => Some(0),
        "Iterator" => Some(1),
        "KeyedIterable" => Some(2),
        "KeyedIterator" => Some(3),
        _ => None,
    }
}

/// The representation a value of an enum with this backing type carries.
///
/// [`Ty::Enum`] and not the backing scalar itself, because the two are the
/// same word and different types: `nvs_codegen::ty::tag_of` answers an enum
/// with an enum tag of its own (`rule:enums/representation`), so the tag test
/// tells a case from an integer, while [`payload_repr`] is what steps down to
/// the scalar where a payload is actually compared.
pub(super) fn enum_repr(backing: nvs_types::EnumBacking) -> Ty {
    match backing {
        nvs_types::EnumBacking::Int => Ty::Enum(EnumRepr::Int),
        nvs_types::EnumBacking::Uint => Ty::Enum(EnumRepr::Uint),
    }
}

/// The representation of `E` where the checked type `id` is `?E` or
/// `array<E>`, the two forms a `Core\Arr` member on
/// `nvs_stdlib::arr::GIVES_KEYS_BACK` returns an enum key in. `None` for every
/// other type, such as the `?string` of a string-keyed subject.
fn returned_enum_key(id: TypeId, checked_types: &TypeInterner) -> Option<EnumRepr> {
    let id = match checked_types.get(id) {
        CheckedTy::Union(members) => *members
            .iter()
            .find(|member| !matches!(checked_types.get(**member), CheckedTy::Null))?,
        CheckedTy::Array(element, None) => *element,
        _ => id,
    };
    match checked_types.get(id) {
        CheckedTy::Enum(_, nvs_types::EnumBacking::Int) => Some(EnumRepr::Int),
        CheckedTy::Enum(_, nvs_types::EnumBacking::Uint) => Some(EnumRepr::Uint),
        _ => None,
    }
}

/// The representation one [`TestShape::Literal`]'s payload compare happens at,
/// which is the tested representation itself for every atom but an enum
/// case's.
///
/// A case compares one representation down for
/// [`Lowering::reinterpret_enum_to_backing`]'s reason — `nvs-codegen`'s binary
/// operator table carries no [`Ty::Enum`] row. The tag test before it still
/// reads the enum's own tag.
/// An [`InstKind::CoreCall`] mask for `args`, `proven` or `plain`: bit `i` is
/// set when `args[i]` is one of `proven`. A position past the mask's 32 bits
/// stays unmarked, so it keeps its check and counts as holding an object.
fn proven_bits(args: &[ValueId], proven: &[ValueId]) -> u32 {
    marked_bits(args, |arg| proven.contains(&arg))
}

/// Bit `i` for each `args[i]` that `marked` accepts, for the first 32.
fn marked_bits(args: &[ValueId], marked: impl Fn(ValueId) -> bool) -> u32 {
    args.iter()
        .enumerate()
        .filter(|&(_, &arg)| marked(arg))
        .filter_map(|(at, _)| u32::try_from(at).ok().and_then(|at| 1u32.checked_shl(at)))
        .fold(0, |mask, bit| mask | bit)
}

fn payload_repr(repr: Ty) -> Ty {
    match repr {
        Ty::Enum(EnumRepr::Int) => Ty::Int,
        Ty::Enum(EnumRepr::Uint) => Ty::Uint,
        other => other,
    }
}

/// Whether every value of the checked type `id` is a scalar, a string, bytes,
/// an enum case or `null`. [`Lowering::lower_set_form`] asks it: `difference` and
/// `contains` are shown to agree on those, and an array or an object element
/// keeps the form as written.
fn compared_by_value(id: TypeId, checked_types: &TypeInterner) -> bool {
    match checked_types.get(id) {
        CheckedTy::Null
        | CheckedTy::Bool
        | CheckedTy::True
        | CheckedTy::False
        | CheckedTy::Int
        | CheckedTy::Uint
        | CheckedTy::Float
        | CheckedTy::Decimal
        | CheckedTy::String
        | CheckedTy::Bytes
        | CheckedTy::TaintedString
        | CheckedTy::TaintedBytes
        | CheckedTy::SecretString
        | CheckedTy::SecretBytes
        | CheckedTy::SecretTaintedString
        | CheckedTy::SecretTaintedBytes
        | CheckedTy::SingleValueString(_)
        | CheckedTy::SingleValueInt(_)
        | CheckedTy::EnumCase(..) => true,
        CheckedTy::Union(members) => members
            .iter()
            .all(|member| compared_by_value(*member, checked_types)),
        _ => false,
    }
}

/// What [`Lowering::open_unless_plain`] opened and
/// [`Lowering::close_unless_plain`] joins.
pub(crate) struct UnlessPlain {
    /// The block that asks whether an `initProperty` call is running, and
    /// jumps past the observer when one is.
    check: BlockId,
    /// Where the observed and the plain write rejoin.
    done: BlockId,
    /// The bindings at the test. Nothing on the plain edge changes them.
    pre_env: Env,
}

/// What [`Lowering::open_plain_split`] opened and
/// [`Lowering::close_plain_split`] joins.
pub(crate) struct PlainSplit {
    /// The plain write's block, reached when an `initProperty` call is
    /// running and the property had no value.
    pub(crate) plain: BlockId,
    /// The bindings at the test. Nothing on the plain write changes them.
    pre_env: Env,
}

pub(crate) struct NullsafeGuard {
    /// Where control lands when the receiver was `null` and the member never
    /// ran; ends holding the `null` the whole access answers with.
    null_block: BlockId,
    /// Where both arms rejoin, holding the merged value.
    merge_block: BlockId,
    /// The bindings as of the receiver test — the `null` edge's own
    /// environment, since nothing on that edge runs. Everything the member
    /// arm evaluates (`$o?->m($x++)`) is conditional on the receiver, so the
    /// two are reconciled at [`Lowering::close_nullsafe`] by the same
    /// [`Lowering::merge_envs`] every other join uses.
    pre_env: Env,
}
