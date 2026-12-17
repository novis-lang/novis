//! A parameter's default value — the constant a call site materializes when
//! it leaves that parameter out.
//!
//! # Why a constant, and not the expression
//!
//! PHP evaluates a parameter default *in the callee*, once per call, from an
//! arbitrary constant expression. Novis evaluates it **here, once, at signature
//! collection**, and records the resulting [`ConstArg`] in
//! [`MethodSig::defaults`](crate::signatures::MethodSig::defaults) so the
//! *caller* can emit it as an ordinary literal argument. Three things fall out
//! of that, all of them the reason to do it this way:
//!
//! * **The callee needs no second entry point.** Every compiled function keeps
//!   exactly one arity, so nothing in `nvs-ir`, `nvs-codegen` or the `rule:errors/propagation`
//!   call ABI learns about defaults at all — `nvs_ir::lower::lower_call_args`
//!   pushes one more `ConstInt`/`ConstStr` and stops.
//! * **A default cannot observe anything.** It is a constant, so it cannot
//!   read a global (there are none — `rule:statements/static-is-a-member-modifier`), call a function, or differ
//!   between two calls that both omitted it.
//! * **A `Core` member's default and a user-declared one are one mechanism.**
//!   `nvs_stdlib::registry` states a `Core` default as data
//!   (`nvs_stdlib::registry::Const`); [`crate::core_lib`] translates it into
//!   the same [`ConstArg`] this module evaluates a written `= expr` into, the
//!   same way it already translates `CoreTy` into [`crate::ty::Ty`].
//!
//! # What a default may be
//!
//! A literal of the parameter's own declared type — `bool`, `int`, `uint`,
//! `float`, `string` — optionally negated (`= -1`), a `null` where the
//! declared type admits one, and the two *named* constants
//! `rule:attributes/payload-is-a-compile-time-constant`
//! puts beside a literal: an enum case (`Mode $m = Mode::Fast`) and another
//! class's `const`. Anything else is `E_PARAM_DEFAULT_NOT_LITERAL`, naming what
//! is accepted.
//!
//! # A *property*'s default is the same decoder, one position along
//!
//! [`eval_property_default`] evaluates `public int $n = 4;` with exactly the
//! same literal grammar, plus `= []` and plus the two *named* constants
//! `rule:attributes/payload-is-a-compile-time-constant`
//! puts in the compile-time constant set beside a literal — another class's
//! `const` and an enum case ([`const_reference_default`]) — and reports
//! `E_PROPERTY_DEFAULT_NOT_LITERAL` instead. Where it *goes* is the whole
//! difference: a parameter default is emitted by the caller, while a property
//! default is copied onto `nvs_runtime::ClassDesc` and written into every
//! fresh instance's slot by `nvs_runtime::NvsObj::new`. `nvs_ir` emits no
//! instruction for it at all — `nvs_ir::ir::InstKind::New` carries the
//! constructor call, so there is no site between allocation and construction
//! for an initializer to be spliced into, and a constructor prologue would run
//! the *declaring* class's defaults rather than the instantiated class's.
//!
//! **A written `= null` is accepted exactly where the declared type admits
//! one** — `?int $rank = null` at a property and at a parameter alike, as
//! [`ConstArg::Null`] over `nvs_ir::ir::InstKind::ConstNull`. The decoder asks
//! [`crate::ty::TypeInterner::is_nullable`] rather than naming a shape, so `?T`,
//! `T|null` and a bare `null` are one rule and a type that admits no `null`
//! refuses it with every other constant of the wrong type. This is the same
//! constant [`crate::core_lib`] reaches for a `Core` member's own
//! `?int $length = null`, so a written default and a registered one are one
//! mechanism here too.
//!
//! **A named constant is accepted at both positions, and the emitter carrying
//! the position's own IR type is what makes the parameter half work.** The
//! fold is [`const_reference_default`] either way; where the two differ is
//! where the constant lands. An enum case folds to [`ConstArg::EnumInt`] or
//! [`ConstArg::EnumUint`] in both, so the constant itself says it is a case. A
//! property default becomes a `nvs_runtime::FieldDefault` of the same kind,
//! written straight into a slot under the enum tag. A parameter default is
//! emitted at every omitting call site by `nvs_ir::lower::emit_const_arg`
//! under `nvs_ir::ty::Ty::Enum` — the type a written `Mode::Fast` already
//! lowers to, so no value in the IR carries a plain `int` where the program
//! wrote a case.
//!
//! A class constant is also only as wide as [`crate::consts`] folds it: an
//! integer whose magnitude no `int` holds has no folded value at all
//! (`rule:types/single-value-types`), so `uint $n = Limits::MAX;` above `i64::MAX` is refused
//! here even though the literal `= 18446744073709551615` is accepted.
//!
//! **A `decimal` literal folds to [`ConstArg::Decimal`]** at a parameter
//! default, a property default and a class constant, read from its digits by
//! [`decimal_literal_parts`], so `decimal $vat = 0.19` is exactly `0.19`. A
//! property's becomes `nvs_runtime::FieldDefault::Decimal`, written into every
//! fresh instance's slot.

use nvs_diagnostics::{Diagnostic, Span, code};
use nvs_syntax::ast::{ArrayItem, ClassTarget, Expr, ExprKind, UnaryOp};

pub use crate::expr::literals::decimal_literal_parts;
use crate::ty::{Ty, TypeId};
use crate::{Ctx, Env};

// The record's codec of a constant (`crate::record`). A changed variant moves
// `crate::record::FORMAT`.
crate::record::codec_enum!(ConstArg {
    0 => Null,
    1 => NeverWritten,
    2 => Bool(value),
    3 => Int(value),
    4 => Uint(value),
    5 => EnumInt(value),
    6 => EnumUint(value),
    7 => Float(value),
    8 => Decimal { negative, mantissa, scale },
    9 => Str(value),
    10 => ClassRef(name),
    11 => Bytes(value),
    12 => EmptyArray,
    13 => Options(fields),
    14 => RequiredShape(fields),
    15 => Built { symbol, args },
    16 => Shape(fields),
    17 => Array(items),
});

/// A parameter default's already-evaluated value, in the parameter's own
/// declared type.
///
/// Deliberately one variant per `nvs_ir::ir::InstKind` constant rather than a
/// general value: this exists to be *emitted*, and a shape with no instruction
/// under it could be recorded here and then fail at lowering, which is exactly
/// the class of failure `nvs_stdlib::registry::CoreTy`'s own docs give as the
/// reason that enum is closed too.
#[derive(Clone, Debug, PartialEq)]
pub enum ConstArg {
    /// `null` — what an **absent** argument is.
    ///
    /// Produced by [`crate::core_lib`], from
    /// `nvs_stdlib::registry::Const::Null`, for an `rule:core-api/shape-rules` R2
    /// option whose spec signature gives it no "not given" spelling of its
    /// own — `Core\Arr::sort`'s `by` and `comparator` are the first two — and
    /// by a written `= null` at any declared type that admits one, which
    /// [`literal_default`] decides by asking
    /// [`crate::ty::TypeInterner::is_nullable`] rather than by naming a shape.
    Null,
    /// **Not a value**: the never-written marker an omitting call site
    /// materializes for a **nullable** option or shape field —
    /// `rule:core-api/a-nullable-field-omits-as-the-never-written-marker`.
    ///
    /// Produced only by [`crate::core_lib`], from
    /// `nvs_stdlib::registry::Const::NeverWritten`, and lowered to
    /// `nvs_ir::ir::InstKind::ConstUnset`, which is `nvs_runtime::Tag::Unset`
    /// under a zero payload. It is the one constant here that has no type and
    /// that no program can write, which is exactly what lets the helper tell
    /// an omitted key from a written `null`
    /// (`rule:core-api/omission-is-not-a-written-null`).
    NeverWritten,
    /// `bool`
    Bool(bool),
    /// `int`
    Int(i64),
    /// `uint`
    Uint(u64),
    /// A case of an `int`-backed enum, as its backing value —
    /// `rule:enums/representation`.
    ///
    /// Kept apart from [`Self::Int`] because the two materialize under
    /// different runtime tags (`nvs_runtime::Tag::EnumInt` and `Tag::Int`): a
    /// case stored where the tag is the only type left — an array element, a
    /// shape field, a property slot read back as `mixed` — has to answer `is`
    /// for its enum and stay truthy at `0`. Produced by the two folds of a
    /// written case, [`const_reference_default`] and [`fold_const_reference`].
    EnumInt(i64),
    /// A case of a `uint`-backed enum, as its backing value: [`Self::EnumInt`]'s
    /// unsigned half.
    EnumUint(u64),
    /// `float`
    Float(f64),
    /// `decimal`, as `nvs_ir::ir::InstKind::ConstDecimal`'s own three parts —
    /// read from the literal's text by [`decimal_literal_parts`], never
    /// through an `f64`.
    Decimal {
        /// The sign; a zero mantissa is never negative.
        negative: bool,
        /// The unsigned mantissa, at most 96 bits.
        mantissa: u128,
        /// Digits after the point, at most 28.
        scale: u8,
    },
    /// `string`, already cooked — escapes resolved by
    /// [`crate::string_lit::cook_string_literal`], the same routine every
    /// other string literal in the program goes through, so a default is never
    /// a second escape grammar.
    Str(String),
    /// A class reference: `= Foo::class` at a parameter declared `class<T>`
    /// (`rule:types/class-reference`). The class is already tested against `T`,
    /// and the call site emits its descriptor constant, with no name string.
    ClassRef(nvs_hir::QName),
    /// `bytes`, as the octets themselves.
    ///
    /// Produced only by [`crate::core_lib`], from
    /// `nvs_stdlib::registry::Const::Bytes`: there is no `bytes` literal in
    /// the language (`rule:types/bytes`), so no *written* default can reach this variant, and
    /// [`literal_default`] does not produce it. It is kept apart from
    /// [`Self::Str`] because the two materialize under different runtime tags,
    /// which is the whole difference between the types.
    Bytes(Vec<u8>),
    /// The empty array, `[]`.
    ///
    /// Produced by [`crate::core_lib`], from
    /// `nvs_stdlib::registry::Const::EmptyArray`, which owns why the *only*
    /// array constant is the empty one — and by [`eval_property_default`],
    /// which is the one written position that accepts it. A *parameter*
    /// default of `= []` is still refused: it would have to be materialized
    /// afresh at every call site that omitted it, which is a cost the caller
    /// cannot see, whereas a property default is written once into a slot the
    /// instance already owns.
    EmptyArray,
    /// `rule:core-api/shape-rules` R2's options bag, wholly omitted at the call site: one entry
    /// per declared option, in the bag's own declared order, each holding that
    /// option's default.
    ///
    /// The one variant with no single `nvs_ir::ir::InstKind` constant under
    /// it, and deliberately so — a bag has no runtime representation at all.
    /// `nvs_ir::lower::lower_call_args` expands it into one ordinary constant
    /// per entry, which is why the "one variant per instruction" rule above
    /// still holds one level down. Never produced by
    /// [`eval_param_default`]: user code cannot declare a bag, so this only
    /// ever comes from [`crate::core_lib`].
    Options(Vec<(String, ConstArg)>),
    /// `rule:core-api/shape-flattens-at-the-abi`'s fill list for a **required** shape parameter: one entry per field
    /// of the merged arm list, in the order that list flattens, holding what
    /// the call site passes for a key the written literal does not carry — the
    /// field's own default where it has one, [`Self::Null`] for a field
    /// belonging to an arm the caller did not write.
    ///
    /// The one variant that is **not a default for its parameter**, and the
    /// distinction is the whole reason it is a second variant rather than an
    /// [`Self::Options`] entry: a shape parameter is written at every call
    /// site, so recording its fills the way a bag records its own would make
    /// [`crate::signatures::MethodSig::required`] count the parameter as
    /// optional and let a call omit it entirely. `required` skips this entry
    /// for exactly that reason, and it is the one reader of `defaults` that
    /// asks the optionality question. An optional shape parameter, which no
    /// registry row declares yet, would record `Options` instead — the
    /// variants split on *omittable or not*, not on which registry spelling
    /// produced them.
    ///
    /// Like [`Self::Options`] it has no single `nvs_ir::ir::InstKind` constant
    /// under it: `nvs_ir::lower::Lowering::lower_options_arg` expands it into
    /// one ordinary constant per slot. Never produced by [`eval_param_default`]
    /// — user code cannot declare a shape parameter, so this only ever comes
    /// from [`crate::core_lib`].
    RequiredShape(Vec<(String, ConstArg)>),
    /// A `Core`-owned instance, named by the symbol that builds it and the
    /// constant arguments that symbol takes —
    /// `nvs_stdlib::registry::Const::Built`, which owns the rule that this is
    /// a class *constant*'s value and never a default.
    ///
    /// The second variant with no single `nvs_ir::ir::InstKind` constant under
    /// it, and unlike [`Self::Options`] it does reach `nvs-ir`: an instance
    /// has no constant form at all, so what is inlined at the use site is the
    /// call, which is the same `InstKind::CoreCall` a written
    /// `Zone::of("UTC")` lowers to. Never produced by [`eval_param_default`],
    /// for the same reason [`Self::Options`] is not: user code cannot declare
    /// one.
    Built {
        /// The `Core` symbol that builds the value.
        symbol: &'static str,
        /// Its arguments, positional.
        args: Vec<ConstArg>,
    },
    /// An `rule:types/anonymous-object`
    /// shape value, its fields in the order they were written.
    ///
    /// Produced only by [`crate::attributes`], for
    /// `rule:attributes/retrieval-folds-while-checking`'s fold: a retrieval's
    /// answer *is* an attribute's payload object, and the fold replaces the call
    /// with that value rather than looking one up. There is no written
    /// position that reaches this — an anonymous object is an expression with a
    /// lowering of its own, so nothing else needs a constant form of one.
    Shape(Vec<(String, ConstArg)>),
    /// An `array<T>` value, each entry as its own already-resolved `string`
    /// key (`rule:types/arrays`:
    /// every key is a `string`) and its constant value.
    ///
    /// Produced only by [`crate::attributes`], beside [`Self::Shape`] and for
    /// the same reason. The keys are resolved *here* rather than left implicit
    /// because everything in a folded payload is constant, so an array
    /// literal's auto-index run has one answer and this is the last place it
    /// is cheap to compute. [`Self::EmptyArray`] stays the spelling of `[]`
    /// wherever a default reaches one.
    Array(Vec<(String, ConstArg)>),
}

/// Hashes a [`Self::Float`] by its bits, so `0.0` and `-0.0` hash apart. They
/// compare equal, so a map keyed by a `ConstArg` would see two keys. Nothing keys
/// a map by one: the hash is for a digest of a class's facts, where the two
/// zeros are two defaults (`nvs-codegen`'s `class_digest`).
impl std::hash::Hash for ConstArg {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Null | Self::NeverWritten | Self::EmptyArray => {}
            Self::Bool(value) => value.hash(state),
            Self::Int(value) | Self::EnumInt(value) => value.hash(state),
            Self::Uint(value) | Self::EnumUint(value) => value.hash(state),
            Self::Float(value) => value.to_bits().hash(state),
            Self::Decimal {
                negative,
                mantissa,
                scale,
            } => (negative, mantissa, scale).hash(state),
            Self::Str(text) => text.hash(state),
            Self::ClassRef(name) => name.hash(state),
            Self::Bytes(bytes) => bytes.hash(state),
            Self::Options(fields)
            | Self::RequiredShape(fields)
            | Self::Shape(fields)
            | Self::Array(fields) => fields.hash(state),
            Self::Built { symbol, args } => (symbol, args).hash(state),
        }
    }
}

impl ConstArg {
    /// One enum case, under the variant its backing type gives it.
    #[must_use]
    pub const fn enum_case(case: crate::enums::EnumValue) -> Self {
        match case {
            crate::enums::EnumValue::Int(value) => Self::EnumInt(value),
            crate::enums::EnumValue::Uint(value) => Self::EnumUint(value),
        }
    }
}

/// Evaluates a written `= expr` parameter default against the parameter's own
/// declared type `declared`, reporting `E_PARAM_DEFAULT_NOT_LITERAL` and
/// returning `None` for anything this module does not accept (see its docs).
///
/// The declared type drives the decoding rather than the literal's own shape,
/// which is what makes `uint $n = 3` and `float $f = 1` work without a
/// widening rule of their own: the digits are read once, into the type the
/// parameter actually holds.
///
/// A *named* constant — an enum case, another class's `const` — is folded by
/// the same [`const_reference_default`] a property default reaches, so the two
/// positions accept one constant set. What the name resolves to is the whole
/// of what crosses: a case folds to [`ConstArg::EnumInt`] or
/// [`ConstArg::EnumUint`], which the call site emits under `Ty::Enum`
/// (`nvs_ir::lower::emit_const_arg`), so `Mode $m = Mode::Fast` materializes
/// the case as that enum rather than as an `int`.
pub(crate) fn eval_param_default(
    expr: &Expr,
    declared: TypeId,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> Option<ConstArg> {
    // A declared type that did not resolve has reported already. `null` keeps
    // the parameter optional, so a call that leaves it out reports nothing
    // either, and a program with an error never runs to emit it
    // (`rule:types/one-mistake-reports-once`).
    if env.interner.is_error(declared) {
        return Some(ConstArg::Null);
    }
    let mut reported = false;
    let value = if matches!(&expr.kind, ExprKind::ClassConstAccess { .. }) {
        const_reference_default(expr, declared, ctx, Some(&mut reported), env)
    } else if matches!(&expr.kind, ExprKind::ClassNameConst { .. }) {
        class_reference_default(expr, declared, ctx, Some(&mut reported), env)
    } else {
        literal_default(expr, declared, env)
    };
    if value.is_none() && !reported {
        let want = env.interner.describe(declared);
        let report = Diagnostic::error(
            code::E_PARAM_DEFAULT_NOT_LITERAL,
            format!("a parameter default must be a `{want}` constant"),
        )
        .with_primary(expr.span, "not a constant of the declared type")
        .with_help(
            "a default is evaluated once, at the call site that omits it — write a \
             `bool`/`int`/`uint`/`float`/`decimal`/`string` value directly in the code, optionally \
             negated, an enum case or another class's `const`",
        );
        let report = with_class_name_help(report, declared, env);
        env.diags.report(report);
    }
    value
}

/// Adds the one help line a `class<T>` default needs to a default's refusal:
/// the written `Foo::class` that [`class_reference_default`] accepts there.
/// Every other declared type gets the diagnostic unchanged, so the help
/// appears only where a class name is a constant of the declared type.
fn with_class_name_help(report: Diagnostic, declared: TypeId, env: &Env<'_>) -> Diagnostic {
    if crate::expr::members::class_reference_targets(declared, env).is_none() {
        return report;
    }
    report.with_help(
        "the type is a class reference. Write a class name such as `Foo::class`. \
         `static::class` and `$obj::class` are not constants",
    )
}

/// [`eval_param_default`]'s constant, reporting nothing: for a pass that reads
/// a parameter default a second time, over an expression whose diagnostics
/// [`crate::signatures`] already made. `crate::derive` is the one caller, and
/// it needs the named constants as well as the literals, so a derived decoder
/// fills `Mode $m = Mode::Fast` with the case.
pub(crate) fn quiet_param_default(
    expr: &Expr,
    declared: TypeId,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> Option<ConstArg> {
    if matches!(&expr.kind, ExprKind::ClassConstAccess { .. }) {
        const_reference_default(expr, declared, ctx, None, env)
    } else if matches!(&expr.kind, ExprKind::ClassNameConst { .. }) {
        class_reference_default(expr, declared, ctx, None, env)
    } else {
        literal_default(expr, declared, env)
    }
}

/// `= Foo::class` at a parameter declared `class<T>` or `?class<T>`
/// (`rule:types/class-reference`): the class reference, tested against `T`
/// while compiling as the same expression is in a call's argument.
///
/// `Foo::class`, `self::class` and `parent::class` name a class the compiler
/// resolves. `static::class` and `$obj::class` are read while the call runs, so
/// they are no constant and give `None`, which the caller reports as a default
/// that is not a constant. A class outside a single `T` is
/// [`code::E_NO_CONVERSION`] and sets `reported`. `None` for `reported` reports
/// nothing, for [`quiet_param_default`]'s reason.
///
/// A property default takes the same class reference
/// ([`eval_property_default`]). The run time writes it into the slot as the
/// descriptor, `nvs_runtime::FieldDefault::Class`.
fn class_reference_default(
    expr: &Expr,
    declared: TypeId,
    ctx: &Ctx<'_>,
    reported: Option<&mut bool>,
    env: &mut Env<'_>,
) -> Option<ConstArg> {
    let ExprKind::ClassNameConst { class } = &expr.kind else {
        return None;
    };
    if !matches!(
        class,
        ClassTarget::Name(_) | ClassTarget::SelfTy(_) | ClassTarget::ParentTy(_)
    ) {
        return None;
    }
    let targets = crate::expr::members::class_reference_targets(declared, env)?;
    let qname = crate::expr::resolve_class(class, ctx, env)?;
    let declared_class = env.symbols.get(&qname).is_some()
        || qname.is_core()
        || qname.is_reserved_global_class()
        || qname.is_reserved_global_interface();
    if !declared_class {
        return None;
    }
    let admitted = match (targets.as_slice(), reported) {
        ([target], Some(reported)) => {
            let admitted = crate::expr::operators::admit_class_reference(
                &qname,
                target,
                expr.span,
                "a `class<…>` is expected here",
                env,
            );
            *reported = !admitted;
            admitted
        }
        (targets, _) => {
            !crate::expr::members::names_an_enum(&qname, env)
                && targets.iter().any(|target| {
                    qname == *target
                        || crate::above::implements_interface(
                            &qname,
                            target,
                            env.signatures,
                            env.graph,
                        )
                })
        }
    };
    admitted.then_some(ConstArg::ClassRef(qname))
}

/// Evaluates a written `= expr` **property** default against the property's
/// own declared type `declared`, reporting `E_PROPERTY_DEFAULT_NOT_LITERAL`
/// and returning `None` for anything this module does not accept.
///
/// The same decoder [`eval_param_default`] uses, plus two shapes a parameter
/// has no use for. `= []` becomes [`ConstArg::EmptyArray`]: a property is the
/// position where the empty array is worth having — `rule:classes/definite-property-initialization` obliges a
/// constructor to assign every non-defaulted property, so without it a class
/// accumulating into an `array<T>` has to write the assignment by hand in
/// every constructor it declares. And a *named* constant — `Mode::Fast`,
/// `Limits::MAX` — is folded by [`const_reference_default`], which is `rule:attributes/payload-is-a-compile-time-constant`'s constant set arriving one position along from the attribute payload
/// it was written for. Every other shape takes a class constant's fold,
/// [`eval_const_value`], so a non-empty array, a table of enum cases and keys
/// written `Priority::High as int` are a default too.
///
/// Unlike a parameter default, this constant is never emitted at a *call
/// site*: it is copied onto the class descriptor and written into the fresh
/// instance's slot by `nvs_runtime::NvsObj::new`, which is why an array
/// constant is reachable here at all. A folded array is
/// `nvs_runtime::FieldDefault::Array`, built afresh for each instance. A folded enum case reaches the slot as
/// `nvs_runtime::FieldDefault::EnumInt` or `EnumUint`, under the enum tag a
/// written case carries. A written `Foo::class` at a `class<T>` property is
/// [`class_reference_default`]'s, as it is at a parameter.
pub(crate) fn eval_property_default(
    expr: &Expr,
    declared: TypeId,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> Option<ConstArg> {
    // [`eval_param_default`]'s reason: `null` stands for a default that cannot
    // be judged against a type that did not resolve.
    if env.interner.is_error(declared) {
        return Some(ConstArg::Null);
    }
    // `rule:classes/this-method-names-the-method-that-contains-it`: a default
    // value is not inside a method, so this call has its own error.
    if crate::this_method::refuse_written(expr, ctx, env) {
        return None;
    }
    let empty_array = matches!(&expr.kind, ExprKind::ArrayLiteral(items) if items.is_empty())
        && matches!(env.interner.get(declared), Ty::Array(..));
    let mut reported = false;
    let value = if empty_array {
        Some(ConstArg::EmptyArray)
    } else if matches!(&expr.kind, ExprKind::ClassConstAccess { .. }) {
        const_reference_default(expr, declared, ctx, Some(&mut reported), env)
    } else if matches!(&expr.kind, ExprKind::ClassNameConst { .. }) {
        class_reference_default(expr, declared, ctx, Some(&mut reported), env)
    } else {
        // A literal, and a table such as `[Priority::High, Priority::Low]`: the
        // fold a class constant takes, in the property's class.
        eval_const_value(expr, declared, Some(ctx), env)
    };
    if value.is_none() && !reported {
        let want = env.interner.describe(declared);
        let report = Diagnostic::error(
            code::E_PROPERTY_DEFAULT_NOT_LITERAL,
            format!("a property default must be a `{want}` constant"),
        )
        .with_primary(expr.span, "not a constant of the declared type")
        .with_help(
            "a property default is computed once, when the program compiles, and copied into \
             every new object. Write a value such as `0` or `'text'`, an enum case, another \
             class's `const`, `Foo::class` or an array of these. Set any other value in \
             `constructor`",
        );
        let report = with_class_name_help(report, declared, env);
        env.diags.report(report);
    }
    value
}

/// `Mode::Fast` or `Limits::MAX` at a property default — the two *named*
/// members of `rule:attributes/payload-is-a-compile-time-constant`'s compile-time constant set, folded to the same
/// [`ConstArg`] a written literal produces.
///
/// Three sources, in the order the name can mean them, and each already
/// resolved once by a pass that runs before this one: [`crate::enums`] holds
/// every case's integer (a `Core` enum's included, seeded from
/// `nvs_stdlib::registry::ENUMS`), [`crate::core_lib::constant`] holds a
/// `Core` class constant as a `ConstArg` already, and [`crate::consts`] holds
/// every declared class constant this crate folds. Nothing is evaluated here
/// that was not evaluated there — `rule:attributes/payload-is-a-compile-time-constant`'s reason for a closed list is
/// exactly that a second constant evaluator is what it refuses to grow.
///
/// The declared type still decides, as it does for a literal: a case is
/// accepted where the property declares that enum, an `int` constant widens
/// into a `float` property under `rule:types/conversion`'s one implicit conversion, and
/// nothing else crosses. A `secret` constant (`rule:security/secret-qualifier`
/// ) is refused into a non-`secret` slot with its own `E_TYPE_MISMATCH`,
/// which is what the qualifier would otherwise be laundered by: the declared
/// type is the only thing carrying it, and a folded value has already lost it.
/// `reported` is set when that refusal or the `static::` one spoke, so the
/// caller does not add a second, vaguer one. `None` reports nothing at all:
/// that is [`quiet_param_default`], reading an expression whose diagnostics
/// [`eval_param_default`] already made.
fn const_reference_default(
    expr: &Expr,
    declared: TypeId,
    ctx: &Ctx<'_>,
    reported: Option<&mut bool>,
    env: &mut Env<'_>,
) -> Option<ConstArg> {
    let ExprKind::ClassConstAccess { class, name } = &expr.kind else {
        return None;
    };
    if matches!(class, ClassTarget::StaticTy(_)) {
        if let Some(reported) = reported {
            report_static_in_constant_expression(expr.span, env);
            *reported = true;
        }
        return None;
    }
    let qname = crate::expr::resolve_class(class, ctx, env)?;
    let member = crate::span_text(env.src, *name).to_owned();
    if let Some(case) = env.enums.case(&qname, &member) {
        env.uses.member(&qname, &member);
        let names_it = match env.interner.get(declared) {
            Ty::Enum(declared_enum, _) => *declared_enum == qname,
            Ty::EnumCase(declared_enum, _, declared_case) => {
                *declared_enum == qname && **declared_case == *member
            }
            _ => false,
        };
        if !names_it {
            return None;
        }
        return Some(ConstArg::enum_case(case));
    }
    let folded = if qname.is_core() {
        crate::core_lib::constant(&qname, &member, env.interner).map(|(_, value)| value)
    } else {
        if env
            .consts
            .is_secret(&qname, &member, env.signatures, env.graph)
            && !crate::expr::type_is_secret(declared, env.interner)
        {
            let reported = reported?;
            let want = env.interner.describe(declared);
            // An error type was reported where it was written, so the slot
            // counts as reported whether or not this builds a diagnostic.
            *reported = true;
            if let Some(diag) = crate::expr::assign::type_mismatch(
                &[declared],
                format!("`{qname}::{member}` is `secret`, and `{want}` is not"),
                env,
            ) {
                env.diags.report(
                    diag.with_primary(expr.span, "a `secret` constant in a non-`secret` slot")
                        .with_help(
                            "declare the property `secret` too. Then the value stays `secret` \
                             after it is stored in the property",
                        ),
                );
            }
            return None;
        }
        // The value is inlined, so the constant is a use wherever it is read.
        let consts = env.consts;
        match consts.declaring(&qname, &member, env.signatures, env.graph) {
            Some(owner) => env.uses.member_through(&qname, owner, &member),
            None => env.uses.missed_member(Some(&qname), &member),
        }
        match env.consts.get(&qname, &member, env.signatures, env.graph) {
            Some(crate::consts::ConstValue::Bool(value)) => Some(ConstArg::Bool(*value)),
            Some(crate::consts::ConstValue::Int(value)) => Some(ConstArg::Int(*value)),
            Some(crate::consts::ConstValue::Float(value)) => Some(ConstArg::Float(*value)),
            Some(&crate::consts::ConstValue::Decimal {
                negative,
                mantissa,
                scale,
            }) => Some(ConstArg::Decimal {
                negative,
                mantissa,
                scale,
            }),
            Some(crate::consts::ConstValue::Str(value)) => Some(ConstArg::Str(value.clone())),
            Some(crate::consts::ConstValue::Ineligible) | None => None,
        }
    }?;
    place_const(folded, declared, env)
}

/// `E0831`: `static::NAME` where a constant expression is folded. The two
/// folders above share it: a constant expression has no frame, and
/// `rule:statements/static-is-a-member-modifier` makes the read a run-time
/// one, so there is no class to fold it against — and folding it as
/// `self::NAME`, which is what happened before, answered the declaring
/// class's value where a subclass's was meant.
fn report_static_in_constant_expression(span: Span, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::error(
            code::E_STATIC_CONST_IN_CONSTANT_EXPRESSION,
            "`static::` has no class in a constant expression",
        )
        .with_primary(span, "folded once, with no call to bind `static` to")
        .with_help(
            "a `static::` constant is read when a method runs. A default value or an attribute \
             value is fixed before that. Write `self::NAME` or the class name here, and read \
             `static::NAME` in a method body",
        ),
    );
}

/// `Mode::Fast`, `Limits::MAX` or `Foo::class` as the value each already
/// resolved to elsewhere — `rule:attributes/payload-is-a-compile-time-constant`'s
/// three *named* constants, folded for the payload
/// `rule:attributes/retrieval-folds-while-checking` has to compile one in.
///
/// [`const_reference_default`] is the sibling, and which table each reads is
/// the whole of the difference. That one runs while signatures are still being
/// collected, so it asks [`crate::consts`], built early and folding no array;
/// this one runs in the checking pass, where
/// [`crate::signatures::resolve_const`] holds the same constant with its whole
/// value — the very entry a *read* of `Foo::CONST` inlines
/// ([`crate::expr::members`]), which is what makes a payload and a read agree
/// on what the name means. A constant whose own declaration folded to nothing
/// is `None` here, and that residue is the whole of what `E0731` still reports.
///
/// There is no `secret` gate, because there is nothing left to launder:
/// `rule:security/secret-sinks-refuse`'s attribute-payload sink already refused a `secret` constant where the
/// attribute was *written* ([`crate::attributes`]), one whole pass earlier.
pub(crate) fn fold_const_reference(
    expr: &Expr,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> Option<ConstArg> {
    match &expr.kind {
        // `static::class` would resolve here to the *declaring* class, which
        // `rule:statements/static-is-a-member-modifier`'s late static binding makes the wrong answer: `rule:types/class-constant`
        // reads it off the frame's called class instead, and a constant
        // initializer has no frame to read. Left unfolded rather than answered
        // differently in two places — the read then takes `E0792`, the same
        // code every other constant with no compile-time form takes.
        ExprKind::ClassNameConst { class } if !matches!(class, ClassTarget::StaticTy(_)) => {
            let qname = crate::expr::resolve_class(class, ctx, env)?;
            Some(ConstArg::Str(qname.to_string()))
        }
        ExprKind::ClassConstAccess { class, name } => {
            if matches!(class, ClassTarget::StaticTy(_)) {
                report_static_in_constant_expression(expr.span, env);
                return None;
            }
            let qname = crate::expr::resolve_class(class, ctx, env)?;
            let member = crate::span_text(env.src, *name).to_owned();
            if let Some(case) = env.enums.case(&qname, &member) {
                return Some(ConstArg::enum_case(case));
            }
            if qname.is_core() {
                return crate::core_lib::constant(&qname, &member, env.interner)
                    .map(|(_, value)| value);
            }
            crate::signatures::resolve_const(&qname, &member, env.signatures, env.graph)
                .and_then(|sig| sig.value.clone())
        }
        _ => None,
    }
}

/// Records `expr`, a property or parameter default, in the expression table as a body's read of
/// the same constant records it: [`ExprInfo::EnumCase`] for a case and [`ExprInfo::ClassConst`]
/// for a class constant. Called inside the member's [`crate::deprecated::window`], so a default
/// is a use for the restriction, deprecation and test code checks, as a body is. A default is
/// folded in the signatures pass, before those checks are built, which is why it is recorded a
/// second time here. Reports nothing: the signatures pass already reported what is wrong, and a
/// default that does not fold records nothing. `static::NAME` has no compile-time value and was
/// refused there. A class constant's value is recorded the same way. Each key and element of an
/// array literal and the operand of an `as` are recorded too, at any depth, since the folder reads
/// a case or a constant there (`rule:enums/representation`). So rename, references and highlight
/// reach a case written inside a constant table. Memory: one table entry per named default,
/// per check, never per request.
///
/// [`ExprInfo::EnumCase`]: crate::expr_table::ExprInfo::EnumCase
/// [`ExprInfo::ClassConst`]: crate::expr_table::ExprInfo::ClassConst
pub(crate) fn record_default_use(expr: &Expr, ctx: &Ctx<'_>, env: &mut Env<'_>) {
    use crate::expr_table::ExprInfo;
    let (class, name) = match &expr.kind {
        ExprKind::ClassConstAccess { class, name } => (class, name),
        ExprKind::ArrayLiteral(items) => {
            for item in items {
                if let Some(key) = &item.key {
                    record_default_use(key, ctx, env);
                }
                record_default_use(&item.value, ctx, env);
            }
            return;
        }
        ExprKind::Conversion { expr, .. } => {
            record_default_use(expr, ctx, env);
            return;
        }
        _ => return,
    };
    if matches!(class, ClassTarget::StaticTy(_)) {
        return;
    }
    let Some(qname) = crate::expr::resolve_class(class, ctx, env) else {
        return;
    };
    let member = crate::span_text(env.src, *name).to_owned();
    if let Some(value) = env.enums.case(&qname, &member) {
        let info = ExprInfo::EnumCase {
            value,
            enum_: qname,
            case: member,
        };
        env.exprs.record(expr.span, info);
        return;
    }
    let found = if qname.is_core() {
        crate::core_lib::constant(&qname, &member, env.interner)
            .map(|(ty, value)| (qname, ty, value))
    } else {
        crate::signatures::resolve_const_owned(&qname, &member, env.signatures, env.graph)
            .and_then(|(owner, sig)| Some((owner, sig.ty, sig.value.clone()?)))
    };
    let Some((class, ty, value)) = found else {
        return;
    };
    let enum_backing = crate::expr::members::enum_backing(ty, env);
    let info = ExprInfo::ClassConst {
        class,
        name: member,
        value,
        enum_backing,
    };
    env.exprs.record(expr.span, info);
}

/// One already-folded constant against the property's own declared type —
/// [`literal_default`]'s grid, with the literal's syntax already gone.
///
/// The `int`-into-`float` row is the same widening `rule:types/conversion` allows at any
/// ordinary assignment and [`literal_default`] already applies to a written
/// integer literal in a `float` position; every other pairing is refused
/// rather than converted, because `as` is the only conversion spelling and a
/// default has nowhere to write one.
fn place_const(value: ConstArg, declared: TypeId, env: &Env<'_>) -> Option<ConstArg> {
    match (env.interner.get(declared), &value) {
        (Ty::Bool, ConstArg::Bool(_))
        | (Ty::Int, ConstArg::Int(_))
        | (Ty::Uint, ConstArg::Uint(_))
        | (Ty::Float, ConstArg::Float(_))
        | (Ty::Decimal, ConstArg::Decimal { .. })
        | (
            Ty::String | Ty::TaintedString | Ty::SecretString | Ty::SecretTaintedString,
            ConstArg::Str(_),
        ) => Some(value),
        (Ty::Uint, ConstArg::Int(n)) => u64::try_from(*n).ok().map(ConstArg::Uint),
        (Ty::Float, ConstArg::Int(n)) => {
            #[expect(
                clippy::cast_precision_loss,
                reason = "the same widening `rule:types/conversion` already allows at an \
                          ordinary int-to-float assignment, applied to a constant \
                          the author wrote by hand"
            )]
            let widened = *n as f64;
            Some(ConstArg::Float(widened))
        }
        _ => None,
    }
}

/// A [`ConstArg::Decimal`] from its parts, with a zero never negative.
fn decimal_const(negated: bool, mantissa: u128, scale: u8) -> ConstArg {
    ConstArg::Decimal {
        negative: negated && mantissa != 0,
        mantissa,
        scale,
    }
}

/// The shared literal decoder behind both entry points above: the value, or
/// `None` for a shape neither accepts. Reports nothing — each caller names its
/// own position in its own diagnostic.
///
/// **A union is read one level deep**, because a default is an ordinary
/// assignment written in a declaration and `rule:types/single-value-types`'s
/// placement rule already reads one there: `?string $label = "plain"` places
/// the literal against the `string` member, and `"read"|"write" $mode = "read"`
/// against the member that is that very word. The atom grid is asked about the
/// whole declared type first, so a `null` against `?int` and every type naming
/// no union at all take the path they always did, and then about each member in
/// turn. Each member is tried twice over: one the literal already *is* wins
/// over one it would have to widen into, so `int|float $n = 3` holds an `int`
/// rather than answering to the order the union happened to be written in.
pub(crate) fn literal_default(
    expr: &Expr,
    declared: TypeId,
    env: &mut Env<'_>,
) -> Option<ConstArg> {
    if let Some(value) = atom_default(expr, declared, env, true) {
        return Some(value);
    }
    let Ty::Union(members) = env.interner.get(declared).clone() else {
        return None;
    };
    for widen in [false, true] {
        for member in members.iter() {
            if let Some(value) = atom_default(expr, *member, env, widen) {
                return Some(value);
            }
        }
    }
    None
}

/// One atom of [`literal_default`]'s type-directed grid, for a `declared` that
/// names a single type rather than a union of them.
///
/// `widen` admits the one cross-type spelling in the grid — an integer literal
/// at a `float` — and is `false` while a union is looking for the member the
/// literal already is.
fn atom_default(expr: &Expr, declared: TypeId, env: &mut Env<'_>, widen: bool) -> Option<ConstArg> {
    let (negated, inner) = match &expr.kind {
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: inner,
        } => (true, &**inner),
        ExprKind::Unary {
            op: UnaryOp::Plus,
            expr: inner,
        } => (false, &**inner),
        _ => (false, expr),
    };
    match (env.interner.get(declared).clone(), &inner.kind) {
        (Ty::Bool, ExprKind::Bool(b)) if !negated => Some(ConstArg::Bool(*b)),
        (Ty::Int, ExprKind::Int(span)) => int_magnitude(*span, env)
            .and_then(|m| {
                if negated {
                    negate_int(m)
                } else {
                    i64::try_from(m).ok()
                }
            })
            .map(ConstArg::Int),
        (Ty::Uint, ExprKind::Int(span)) if !negated => {
            int_magnitude(*span, env).map(ConstArg::Uint)
        }
        (Ty::Float, ExprKind::Float(span)) => {
            float_value(*span, env.src).map(|f| ConstArg::Float(if negated { -f } else { f }))
        }
        // An integer literal in a `float` position is the one cross-type
        // spelling accepted, for `rule:types/arithmetic`'s reason: `int` widens to
        // `float` at any ordinary assignment, and a default is one.
        (Ty::Float, ExprKind::Int(span)) if widen => int_magnitude(*span, env).map(|m| {
            #[expect(
                clippy::cast_precision_loss,
                reason = "the same widening `rule:types/arithmetic` already allows at an \
                          ordinary int-to-float assignment, and the literal is \
                          written by hand"
            )]
            let f = m as f64;
            ConstArg::Float(if negated { -f } else { f })
        }),
        // `rule:types/numeric-literal-placement`: `decimal` places a fractional
        // literal and an integer one alike, and both are read from the text.
        (Ty::Decimal, ExprKind::Float(span)) => {
            let (mantissa, scale) = decimal_literal_parts(crate::span_text(env.src, *span))?;
            Some(decimal_const(negated, mantissa, scale))
        }
        (Ty::Decimal, ExprKind::Int(span)) => {
            int_magnitude(*span, env).map(|m| decimal_const(negated, u128::from(m), 0))
        }
        (
            Ty::String | Ty::TaintedString | Ty::SecretString | Ty::SecretTaintedString,
            ExprKind::Str(span),
        ) if !negated => Some(ConstArg::Str(crate::string_lit::cook_string_literal(
            env.src, *span,
        ))),
        // A single-value type is the one value it names, so the literal that is that
        // value is the only constant it has — `rule:types/single-value-types`. What
        // the slot receives is the base type's constant, since a single-value type
        // has no representation of its own.
        (Ty::SingleValueString(want), ExprKind::Str(span)) if !negated => {
            let value = crate::string_lit::cook_string_literal(env.src, *span);
            (*value == *want).then_some(ConstArg::Str(value))
        }
        (Ty::SingleValueInt(want), ExprKind::Int(span)) => int_magnitude(*span, env)
            .and_then(|m| {
                if negated {
                    negate_int(m)
                } else {
                    i64::try_from(m).ok()
                }
            })
            .filter(|value| *value == want)
            .map(ConstArg::Int),
        (Ty::True, ExprKind::Bool(true)) if !negated => Some(ConstArg::Bool(true)),
        (Ty::False, ExprKind::Bool(false)) if !negated => Some(ConstArg::Bool(false)),
        // A written `null` against a type that admits one. The guard asks
        // [`crate::ty::TypeInterner::is_nullable`] rather than matching `Ty::Union`
        // here, because `?T`, `A|B|null` and a bare `null` are three spellings
        // of the same admission and that question already has one answer.
        (_, ExprKind::Null) if !negated && env.interner.is_nullable(declared) => {
            Some(ConstArg::Null)
        }
        _ => None,
    }
}

/// A **class constant**'s written value, folded to the [`ConstArg`] `rule:classes/no-free-functions-or-constants`'s
/// inlining rule needs: [`literal_default`]'s type-directed grid first, and an
/// array literal where that grid has nothing to say.
///
/// The extra shape is here rather than in [`literal_default`] because the
/// position is what makes it affordable. A class constant is inlined at its use
/// sites, exactly as `nvs_ir::lower::emit_const_arg` already materializes
/// [`ConstArg::Array`] for `rule:attributes/retrieval-folds-while-checking`'s folded retrieval — while a *parameter*
/// default of `= [1, 2]` would be built afresh at every call site that omitted
/// it, which is [`ConstArg::EmptyArray`]'s own doc's reason for refusing even
/// the empty one there.
///
/// **The declared type still drives the decoding**, one level at a time: an
/// `array<float>` constant written `[1, 2]` folds to two [`ConstArg::Float`]s,
/// because each element is placed by the same [`literal_default`] the whole
/// value would have been, and an `array<array<float>>` recurses through here
/// rather than falling to a decoder with no type left to place against. Nothing
/// is accepted at a *wrong* type on the way: an element the grid refuses is the
/// whole constant refused, since a half-folded array has no value to inline.
///
/// `ctx` is the class the constant is declared in. With it, a **named** value
/// folds too, alone and as an array element at any depth ([`named_const_value`]):
/// an enum case, `Priority::High as int`, another class's constant whose value
/// is a literal, and `Foo::class`. `None` is a position with no class, the
/// options of a test attribute, where only literals fold.
///
/// `None` for a value with no constant form, which the *read* refuses with
/// `E0792` — [`crate::expr::members`] owns why that is the position rather than
/// this one. Three shapes reach it: another class's constant that is itself an
/// array or an enum case, since [`crate::consts`] folds literals alone and runs
/// before this pass; `static::class`, which has no class before a method runs;
/// and a shape-typed constant, whose fields would each need placing against the
/// declared shape's own. A cycle between two constants is the first of these.
pub(crate) fn eval_const_value(
    expr: &Expr,
    declared: TypeId,
    ctx: Option<&Ctx<'_>>,
    env: &mut Env<'_>,
) -> Option<ConstArg> {
    if let Some(value) = literal_default(expr, declared, env) {
        return Some(value);
    }
    if let Some(ctx) = ctx
        && let Some(value) = named_const_value(expr, declared, ctx, env)
    {
        return Some(value);
    }
    let Ty::Array(element, _) = *env.interner.get(declared) else {
        return None;
    };
    let ExprKind::ArrayLiteral(items) = &expr.kind else {
        return None;
    };
    if items.is_empty() {
        // `[]` keeps its one spelling wherever a constant reaches one — see
        // [`ConstArg::EmptyArray`]. Both lower to the same empty
        // `nvs_ir::ir::InstKind::ArrayNew`.
        return Some(ConstArg::EmptyArray);
    }
    fold_const_array(items, Some(element), ctx, env)
}

/// A named value at a constant's declared type: an enum case, `$case as int`,
/// another class's constant and `Foo::class`. [`eval_const_value`]'s second
/// try, after the literal grid.
///
/// Each is placed against `declared` as a written literal is. A case folds only
/// where `declared` is its own enum, so an element of `array<Priority>` is a
/// case under the enum's tag ([`ConstArg::EnumInt`]). `Foo::class` is a class
/// reference at a `class<T>` type and the class's name at a `string` one, as the
/// expression is in a method body. Reports nothing: the read reports `E0792` for
/// a value that does not fold. Costs check time only, and nothing at run time,
/// because the value is inlined like any constant.
fn named_const_value(
    expr: &Expr,
    declared: TypeId,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> Option<ConstArg> {
    match &expr.kind {
        ExprKind::Paren(inner) => named_const_value(inner, declared, ctx, env),
        ExprKind::ClassConstAccess { .. } => {
            const_reference_default(expr, declared, ctx, None, env)
        }
        ExprKind::ClassNameConst { class } => {
            if crate::expr::members::class_reference_targets(declared, env).is_some() {
                return class_reference_default(expr, declared, ctx, None, env);
            }
            if matches!(class, ClassTarget::StaticTy(_)) {
                return None;
            }
            let qname = crate::expr::resolve_class(class, ctx, env)?;
            place_const(ConstArg::Str(qname.to_string()), declared, env)
        }
        ExprKind::Conversion {
            expr: inner,
            ty,
            legacy: false,
        } => {
            let value = case_as_integer(inner, ty, ctx, env)?;
            place_const(value, declared, env)
        }
        _ => None,
    }
}

/// `Priority::High as int` or `as uint`: the case's backing integer, where the
/// target is the enum's own backing type. Any other conversion has no constant
/// form here, and `None` leaves it to the read's `E0792`.
fn case_as_integer(
    expr: &Expr,
    target: &nvs_syntax::ast::Type,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> Option<ConstArg> {
    let mut expr = expr;
    while let ExprKind::Paren(inner) = &expr.kind {
        expr = inner;
    }
    let ExprKind::ClassConstAccess { class, name } = &expr.kind else {
        return None;
    };
    if matches!(class, ClassTarget::StaticTy(_)) {
        return None;
    }
    let qname = crate::expr::resolve_class(class, ctx, env)?;
    let member = crate::span_text(env.src, *name).to_owned();
    let case = env.enums.case(&qname, &member)?;
    env.uses.member(&qname, &member);
    match (crate::span_text(env.src, target.span), case) {
        ("int", crate::enums::EnumValue::Int(value)) => Some(ConstArg::Int(value)),
        ("uint", crate::enums::EnumValue::Uint(value)) => Some(ConstArg::Uint(value)),
        _ => None,
    }
}

/// One array literal's entries under the `string` keys `rule:types/arrays` gives them,
/// with a keyless run taking its position in that run — every value here is
/// constant, so the auto-index has one answer and this is the last place it is
/// cheap to compute.
///
/// `element` is the declared element type where the position has one, and each
/// value is placed in it; `None` is the untyped fold `rule:attributes/retrieval-folds-while-checking`'s payload
/// takes. A spread is refused rather than expanded: `...$rows` names a binding,
/// and `...[1, 2]` inside a constant is a shape nothing writes.
fn fold_const_array(
    items: &[ArrayItem],
    element: Option<TypeId>,
    ctx: Option<&Ctx<'_>>,
    env: &mut Env<'_>,
) -> Option<ConstArg> {
    let mut out = Vec::with_capacity(items.len());
    let mut next = 0_u64;
    for ArrayItem {
        key, value, spread, ..
    } in items
    {
        if *spread {
            return None;
        }
        let key = match key {
            Some(key) => match fold_constant_value(key, ctx, env)? {
                ConstArg::Str(s) => s,
                ConstArg::Int(n) | ConstArg::EnumInt(n) => n.to_string(),
                ConstArg::Uint(n) | ConstArg::EnumUint(n) => n.to_string(),
                _ => return None,
            },
            None => {
                let key = next.to_string();
                next += 1;
                key
            }
        };
        let value = match element {
            Some(element) => eval_const_value(value, element, ctx, env)?,
            None => fold_constant_value(value, ctx, env)?,
        };
        out.push((key, value));
    }
    Some(ConstArg::Array(out))
}

/// One constant value with **no position to place it in**: the decoder `rule:attributes/retrieval-folds-while-checking`'s payload fold reaches, an attribute's payload object being checked structurally
/// rather than declared. Reports nothing — each caller names its own position in
/// its own diagnostic.
///
/// [`literal_default`] is the type-directed sibling and is preferred wherever a
/// declared type exists, because that is what makes `uint`, `float` and the
/// three qualified `string`s reachable at all. Here the value's own shape is the
/// whole of the evidence: an integer is an `int` where one holds it and a `uint`
/// above that, which is the same order a written annotation would have narrowed
/// it in.
///
/// `ctx` is the scope a **named** constant in this value resolves through, and
/// `None` says the caller has none to offer. A class constant's fold
/// ([`eval_const_value`]) hands its class for the keys of an array, where a case
/// and `Priority::High as int` fold; a user class's constant does not fold there,
/// since that pass runs before the table that holds it. `rule:attributes/retrieval-folds-while-checking`'s payload fold
/// is the caller that does have one — the attach site's own, never the
/// retrieval's — and [`fold_const_reference`] is what it buys.
pub(crate) fn fold_constant_value(
    expr: &Expr,
    ctx: Option<&Ctx<'_>>,
    env: &mut Env<'_>,
) -> Option<ConstArg> {
    let mut negated = false;
    let mut inner = expr;
    loop {
        match &inner.kind {
            ExprKind::Paren(next) => inner = next,
            ExprKind::Unary {
                op: UnaryOp::Neg,
                expr: next,
            } => {
                negated = !negated;
                inner = next;
            }
            ExprKind::Unary {
                op: UnaryOp::Plus,
                expr: next,
            } => inner = next,
            _ => break,
        }
    }
    match &inner.kind {
        ExprKind::Null if !negated => Some(ConstArg::Null),
        ExprKind::Bool(b) if !negated => Some(ConstArg::Bool(*b)),
        ExprKind::Str(span) if !negated => Some(ConstArg::Str(
            crate::string_lit::cook_string_literal(env.src, *span),
        )),
        ExprKind::Float(span) => {
            float_value(*span, env.src).map(|f| ConstArg::Float(if negated { -f } else { f }))
        }
        ExprKind::Int(span) => {
            let magnitude = int_magnitude(*span, env)?;
            if negated {
                i64::try_from(magnitude)
                    .ok()
                    .map(|v| ConstArg::Int(-v))
                    .or_else(|| (magnitude == 1 << 63).then_some(ConstArg::Int(i64::MIN)))
            } else {
                Some(i64::try_from(magnitude).map_or(ConstArg::Uint(magnitude), ConstArg::Int))
            }
        }
        ExprKind::ArrayLiteral(items) if !negated => fold_const_array(items, None, ctx, env),
        ExprKind::AnonObject(fields) if !negated => {
            let mut out = Vec::with_capacity(fields.len());
            for field in fields {
                out.push((
                    crate::span_text(env.src, field.name).to_owned(),
                    fold_constant_value(&field.value, ctx, env)?,
                ));
            }
            Some(ConstArg::Shape(out))
        }
        // `Mode::Fast`, `Limits::MAX` and `Foo::class`, for a caller that
        // carries the scope they were written in. A negated one is not folded:
        // `-Foo::MAX` is a spelling no position admits today, and inventing an
        // answer here would be the second constant evaluator `rule:attributes/payload-is-a-compile-time-constant`
        // exists to refuse.
        ExprKind::ClassConstAccess { .. } | ExprKind::ClassNameConst { .. } if !negated => {
            fold_const_reference(inner, ctx?, env)
        }
        // `Priority::High as int`, such as a key of a constant table.
        ExprKind::Conversion {
            expr: operand,
            ty,
            legacy: false,
        } if !negated => case_as_integer(operand, ty, ctx?, env),
        _ => None,
    }
}

/// An integer literal's magnitude, in whatever radix it was written —
/// [`crate::expr::int_literal_digits`]'s job, reused so a default never grows
/// a second integer grammar. `None` for a magnitude that does not fit `u64`,
/// which the caller reports as "not a literal of the declared type" along with
/// every other rejection: an out-of-range default is the same authoring
/// mistake, at the same span.
pub(crate) fn int_magnitude(span: Span, env: &Env<'_>) -> Option<u64> {
    let (radix, digits) = crate::expr::int_literal_digits(env.src, span);
    u64::from_str_radix(&digits, radix).ok()
}

/// `-magnitude` as an `i64`, or `None` when the magnitude is too large to
/// negate — `i64::MIN`'s own magnitude included, which `i64::try_from` alone
/// would refuse.
fn negate_int(magnitude: u64) -> Option<i64> {
    if magnitude == (i64::MAX as u64) + 1 {
        return Some(i64::MIN);
    }
    i64::try_from(magnitude).ok().and_then(i64::checked_neg)
}

/// A float literal's value. PHP's own `strtod`-shaped grammar is a superset of
/// Rust's, but every spelling the *lexer* produces a `Float` token for parses
/// here; a `_` digit separator is stripped first, exactly as
/// [`crate::expr::int_literal_digits`] strips one.
pub(crate) fn float_value(span: Span, src: &nvs_diagnostics::SourceFile) -> Option<f64> {
    crate::span_text(src, span).replace('_', "").parse().ok()
}
