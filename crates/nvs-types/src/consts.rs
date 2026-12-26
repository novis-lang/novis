//! Every declared class's **class constants**, folded to the compile-time
//! values `rule:types/constant-in-type-position` needs — the fourth thing this
//! crate resolves once and publishes, alongside [`crate::enums`],
//! `crate::expr_table` and `crate::layout`.
//!
//! The rule makes `Foo::TYPE_A` in *type* position sugar for the constant's own
//! single-value type, "exactly as long as that value is a `string` or `int`
//! compile-time constant". That is a question about the *value*, so it has to
//! be answered before the first annotation is interned — which is why this is
//! a pass of its own, running where [`crate::enums::build_enum_table`] runs
//! and for the same reason: [`crate::signatures::build_signatures`] interns
//! every declared annotation in the file, and one of them may be a folded
//! constant.
//!
//! A class constant's *declared type* at an expression site is
//! [`crate::signatures::ConstSig`]'s, not this table's, and the split is the
//! ordering above rather than a preference: interning an annotation needs an
//! interner, and this pass runs before the first annotation is interned. This
//! holds values, and a value is all the rule asks for.
//!
//! **A second reader asks for the value and not the type**, which is why the
//! fold is one row wider than the rule's own single-value types.
//! [`crate::defaults`] resolves `public bool $on = Config::DEBUG;` through here —
//! `rule:attributes/payload-is-a-compile-time-constant`'s constant set at a
//! property default — and a `bool` or a `float` is as much a compile-time
//! constant there as an `int` is, while neither is a *literal type* the rule
//! could make an annotation out of. So both are folded and both are
//! [`crate::lower`]'s `E_SINGLE_VALUE_TYPE_NOT_CONST` in type position, which is
//! exactly what they were when they were [`ConstValue::Ineligible`].
//!
//! The one exception is a single **bit**, and that gap is why it is here.
//! `rule:security/secret-sinks-refuse`
//! 's attribute-payload sink has to know whether a constant's declared type
//! carries `secret`, and that sink runs over the written payload expression,
//! where the class name has no resolved `QName` to ask
//! [`crate::signatures::resolve_const`] with. So [`ConstEntry::secret`] is
//! read off the annotation *here*, in the walk that already has every
//! `ConstMember` in hand, and nowhere else. It is a bit rather than the type,
//! because a bit is all the sink asks for.
//!
//! **Ineligible is recorded, not dropped.** An `array` or object constant is
//! a real declaration that simply has no single-value type to fold to,
//! and telling that apart from a name nothing declares is what lets
//! [`crate::lower`] report the right one of `rule:types/constant-in-type-position`'s two mistakes.

use nvs_diagnostics::SourceFile;
use nvs_hir::QName;
use nvs_syntax::ast::{
    ClassDecl, ClassMemberKind, ConstMember, Expr, ExprKind, NamespaceDecl, Stmt, StmtKind, Type,
    TypeAtom, TypeKind, UnaryOp,
};
use rustc_hash::FxHashMap;

use crate::{Ctx, Env, span_text};

/// One class constant's folded value, as far as `rule:types/constant-in-type-position` and
/// [`crate::defaults`] between them care.
///
/// Not [`Eq`]: [`Self::Float`] holds an `f64`, and this is compared for what
/// two folded constants *are* rather than for a key.
#[derive(Clone, PartialEq, Debug)]
pub enum ConstValue {
    /// A `string` compile-time constant, already cooked by
    /// [`crate::string_lit::cook_string_literal`] — the value
    /// [`crate::ty::Ty::SingleValueString`] holds.
    Str(String),
    /// An `int` compile-time constant, in `int`'s own range.
    Int(i64),
    /// A `bool` compile-time constant.
    ///
    /// Not one of `rule:types/constant-in-type-position`'s two single-value types, so it is `mixed` in type
    /// position exactly as [`Self::Ineligible`] is — it is folded because a
    /// *value* is what [`crate::defaults`] asks this table for, and `= true`
    /// is as much a compile-time constant there as `= 1` is.
    Bool(bool),
    /// A `float` compile-time constant, negation included.
    ///
    /// Folded for [`Self::Bool`]'s reason, and `mixed` in type position for
    /// the same one: `rule:types/constant-in-type-position` names `string` and `int` and stops.
    Float(f64),
    /// A constant declared `decimal`, as the literal's own digits — the parts
    /// [`crate::defaults::ConstArg::Decimal`] carries.
    ///
    /// The one value folded by its *declared* type: [`fold_const`] reads the
    /// annotation, because a fractional literal is untyped until placed
    /// (`rule:types/numeric-literal-placement`), and folding `0.20` as a
    /// `float` would round the digits a `decimal` keeps.
    Decimal {
        /// The sign; a zero mantissa is never negative.
        negative: bool,
        /// The unsigned mantissa, at most 96 bits.
        mantissa: u128,
        /// Digits after the point, at most 28.
        scale: u8,
    },
    /// Declared, but not one of the five above: `Foo::ROWS = [1, 2]`,
    /// `Foo::WHEN = Core\Time\Instant::now()`, or an integer whose magnitude
    /// no `int` holds.
    ///
    /// Kept rather than dropped so a use in type position can say *which*
    /// mistake was made — see this module's own docs.
    Ineligible,
}

crate::record::codec_enum!(ConstValue {
    0 => Str(text),
    1 => Int(number),
    2 => Bool(bit),
    3 => Float(number),
    4 => Decimal { negative, mantissa, scale },
    5 => Ineligible,
});

/// One class constant, as much of it as this table holds: `rule:types/constant-in-type-position`'s
/// folded value, and beside it the one bit `rule:security/secret-sinks-refuse`'s attribute-payload
/// sink needs.
///
/// The bit rides here rather than being asked of the constant's type at the
/// sink, because at the sink there is no resolved name to ask with: `rule:attributes/payload-is-a-compile-time-constant`'s payload is folded over the written expression, before any class
/// expression in it has been resolved, so `crate::signatures::ConstSig`'s
/// declared type — which is where the qualifier lives everywhere else — is
/// not reachable from there. This walk is keyed by the same resolved name, so
/// it is the place that reads it.
#[derive(Clone, Debug)]
struct ConstEntry {
    /// What `rule:types/constant-in-type-position` folds the declaration's right-hand side to.
    value: ConstValue,
    /// Whether the declaration's own annotation carries `rule:security/secret-qualifier`'s
    /// `secret`.
    secret: bool,
}

/// Every class constant declared in the files walked, by its class's resolved
/// name.
#[derive(Debug, Default)]
pub struct ConstTable {
    by_class: FxHashMap<QName, FxHashMap<String, ConstEntry>>,
}

impl ConstTable {
    /// The folded value of `qname::name`, looked up on `qname` itself and then
    /// on its ancestors, or `None` if no declaration in that chain declares it.
    ///
    /// The ancestor walk is `graph`'s `extends` **and** `implements` links,
    /// because a constant may be declared on an interface and a class reaches
    /// it by either edge. The class's own declaration wins outright — an
    /// ineligible constant that shadows an eligible parent's is still the one
    /// the name means.
    #[must_use]
    pub fn get(
        &self,
        qname: &QName,
        name: &str,
        signatures: &crate::SignatureTable,
        graph: &nvs_hir::ClassGraph,
    ) -> Option<&ConstValue> {
        self.lookup(qname, name, signatures, graph)
            .map(|(_, entry)| &entry.value)
    }

    /// Whether `qname::name`'s own declaration annotates it with `rule:security/secret-qualifier`
    /// 's `secret` — the question `rule:security/secret-sinks-refuse`'s attribute-payload sink
    /// asks, and the one [`crate::expr::quals`] cannot answer from an
    /// inferred type. `false` for a name no declaration in the chain has, the
    /// undeclared name being someone else's diagnostic.
    #[must_use]
    pub fn is_secret(
        &self,
        qname: &QName,
        name: &str,
        signatures: &crate::SignatureTable,
        graph: &nvs_hir::ClassGraph,
    ) -> bool {
        self.lookup(qname, name, signatures, graph)
            .is_some_and(|(_, entry)| entry.secret)
    }

    /// The class whose declaration `qname::name` means: `qname` or the
    /// ancestor [`Self::get`] finds it on.
    #[must_use]
    pub fn declaring(
        &self,
        qname: &QName,
        name: &str,
        signatures: &crate::SignatureTable,
        graph: &nvs_hir::ClassGraph,
    ) -> Option<&QName> {
        self.lookup(qname, name, signatures, graph)
            .map(|(class, _)| class)
    }

    /// The one ancestor walk both public questions are asked through, so they
    /// cannot disagree about *which* declaration a name means. It records the
    /// lookup the way `signatures` records a member lookup: the constant it
    /// found and every read its value was folded from, or a miss on `qname`.
    /// A file's walk then reads a constant again when its value, or the class
    /// that declares it, changes.
    fn lookup(
        &self,
        qname: &QName,
        name: &str,
        signatures: &crate::SignatureTable,
        graph: &nvs_hir::ClassGraph,
    ) -> Option<(&QName, &ConstEntry)> {
        let found = self.walk(qname, name, graph);
        signatures.note_lookup(qname, found.map(|(class, _)| class), "", name);
        found
    }

    /// The walk of [`Self::lookup`], which records only the headers it reads.
    fn walk(
        &self,
        qname: &QName,
        name: &str,
        graph: &nvs_hir::ClassGraph,
    ) -> Option<(&QName, &ConstEntry)> {
        // Bounded by the same depth `crate::lower` bounds an `array<...>` at,
        // for the same reason: a cyclic `extends` is `nvs_hir::hierarchy`'s
        // diagnostic, and this walk must terminate whether or not it fired.
        let mut frontier = vec![qname.clone()];
        for _ in 0..MAX_ANCESTOR_DEPTH {
            let mut next = Vec::new();
            for class in &frontier {
                if let Some((class, entries)) = self.by_class.get_key_value(class)
                    && let Some(entry) = entries.get(name)
                {
                    return Some((class, entry));
                }
                if let Some(links) = graph.get(class) {
                    next.extend(links.extends.iter().cloned());
                    next.extend(links.implements.iter().cloned());
                }
            }
            if next.is_empty() {
                break;
            }
            frontier = next;
        }
        None
    }
}

/// How many `extends`/`implements` hops [`ConstTable::get`] walks before it
/// gives up — the same bound and the same reasoning as `crate::lower`'s
/// `MAX_ARRAY_DEPTH`.
const MAX_ANCESTOR_DEPTH: u32 = 32;

/// Folds every `class`/`interface` constant in every file of the program.
///
/// Reports nothing: an ineligible value is a legal declaration, and only a
/// *use* of it in type position is a mistake — which is where `rule:types/constant-in-type-position`'s
/// diagnostic belongs, since that is the span the author can act on.
///
/// One table spans the whole [`crate::ProgramFile`] slice, for the reason
/// [`crate::enums::build_enum_table`]'s docs give: a constant declared in a
/// `require`d file is named from the file that required it.
pub(crate) fn build_const_table(
    files: &[crate::ProgramFile<'_>],
    module: &nvs_hir::Module,
) -> ConstTable {
    let mut table = ConstTable::default();
    for file in files {
        let uses = module.use_maps(file.src, file.stmts);
        collect(file.stmts, file.src, &[], &uses, &mut table);
    }
    table
}

/// The constants of each class in `stmts`. A `namespace` line's segments are
/// the ones the resolver split, read from `uses`.
fn collect(
    stmts: &[Stmt],
    src: &SourceFile,
    namespace: &[String],
    uses: &nvs_hir::UseMaps,
    table: &mut ConstTable,
) {
    let mut current_ns: std::borrow::Cow<'_, [String]> = std::borrow::Cow::Borrowed(namespace);
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::NamespaceDecl(NamespaceDecl { body, .. }) => {
                let new_ns = uses.namespace_of(stmt, src);
                match body {
                    Some(block) => collect(&block.stmts, src, &new_ns, uses, table),
                    None => current_ns = new_ns,
                }
            }
            StmtKind::ClassDecl(decl) => {
                let consts = fold_class(decl, src);
                // A class with no constant has no entry, so its name is not built.
                if !consts.is_empty() {
                    let qname = QName::join(&current_ns, span_text(src, decl.name.span));
                    table.by_class.insert(qname, consts);
                }
            }
            _ => {}
        }
    }
}

fn fold_class(decl: &ClassDecl, src: &SourceFile) -> FxHashMap<String, ConstEntry> {
    let mut out = FxHashMap::default();
    for member in &decl.members {
        if let ClassMemberKind::Const(c) = &member.kind {
            out.insert(
                span_text(src, c.name).to_owned(),
                ConstEntry {
                    value: fold_const(c, src),
                    secret: c.ty.as_ref().is_some_and(type_carries_secret),
                },
            );
        }
    }
    out
}

/// Whether the type of `qname::name` contains a `secret`, also through an alias,
/// an array or a shape. [`ConstTable::is_secret`] reads only the written words,
/// so a check that has the signatures asks here.
pub(crate) fn constant_contains_secret(qname: &QName, name: &str, env: &Env<'_>) -> bool {
    env.consts.is_secret(qname, name, env.signatures, env.graph)
        || env
            .consts
            .declaring(qname, name, env.signatures, env.graph)
            .and_then(|class| env.signatures.get(class))
            .and_then(|sig| sig.constants.get(name))
            .is_some_and(|sig| crate::expr::type_contains_secret(sig.ty, env.interner))
}

/// Whether a written annotation carries `rule:security/secret-qualifier`'s `secret` anywhere in
/// it.
///
/// [`crate::layout::ClassLayout::constants`] asks the same question of the same
/// annotation, and for the reason that matters most here: a reflective read of
/// a constant hands its value back as `mixed`, which carries no qualifier, so
/// the bit has to travel with the value or the refusal cannot be made.
///
/// Read off the **syntax** rather than off an interned type, because this pass
/// runs before the first annotation is interned — that is the whole reason it
/// is a pass of its own, and giving it an interner would put it after
/// [`crate::signatures::build_signatures`], which needs it. The qualifier is a
/// property of a type *atom* ([`nvs_syntax::ast::TypeAtom`]'s four secret
/// rows), so a composite carries it exactly when one of its members does —
/// `crate::expr::quals::is_secret` reaches the same answer one representation
/// down, and a union answering `secret` for one member is the safe direction
/// for a sink either way.
pub(crate) fn type_carries_secret(ty: &Type) -> bool {
    match &ty.kind {
        TypeKind::Nullable(inner) | TypeKind::Paren(inner) => type_carries_secret(inner),
        TypeKind::Union(members) | TypeKind::Intersection(members) => {
            members.iter().any(type_carries_secret)
        }
        TypeKind::Atom(atom) => matches!(
            atom,
            TypeAtom::SecretString
                | TypeAtom::SecretBytes
                | TypeAtom::SecretTaintedString
                | TypeAtom::SecretTaintedBytes
        ),
        // [`TypeKind`] is `#[non_exhaustive]` in a crate below this one, so
        // the arm is required rather than chosen. A kind this does not name
        // carries no atom of its own — the four rows above are the only place
        // the qualifier is spellable — so a new composite reaches this walk
        // through its members or not at all.
        _ => false,
    }
}

/// One `const T NAME = expr;`, folded for type position.
///
/// `rule:types/constant-in-type-position` is the one reader of this fold, through
/// this table. A reflective read of a constant's value, and of an attribute
/// payload, reads the checker's scoped fold instead
/// ([`record_reflected_value`] and `crate::attributes`), which also resolves a
/// named constant, an enum case, an array and an object. This fold stays
/// literal-only because a type is made of a literal and nothing else.
///
/// A constant declared `decimal` is the one exception to folding the value
/// alone: its literal is read as [`ConstValue::Decimal`], and anything else
/// there is [`ConstValue::Ineligible`].
pub(crate) fn fold_const(c: &ConstMember, src: &SourceFile) -> ConstValue {
    if c.ty
        .as_ref()
        .is_some_and(|ty| matches!(ty.kind, TypeKind::Atom(TypeAtom::Decimal)))
    {
        return fold_decimal(&c.value, src);
    }
    fold_expr(&c.value, src)
}

/// A `decimal` constant's written value: an integer or fractional literal,
/// optionally negated, read from its digits.
fn fold_decimal(value: &Expr, src: &SourceFile) -> ConstValue {
    let (negated, inner) = match &value.kind {
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: inner,
        } => (true, &**inner),
        _ => (false, value),
    };
    let parts = match &inner.kind {
        ExprKind::Float(span) => crate::defaults::decimal_literal_parts(span_text(src, *span)),
        ExprKind::Int(span) => {
            let (radix, digits) = crate::expr::int_literal_digits(src, *span);
            u128::from_str_radix(&digits, radix)
                .ok()
                .filter(|&m| m < 1 << 96)
                .map(|m| (m, 0))
        }
        _ => None,
    };
    parts.map_or(ConstValue::Ineligible, |(mantissa, scale)| {
        ConstValue::Decimal {
            negative: negated && mantissa != 0,
            mantissa,
            scale,
        }
    })
}

/// One written expression, folded to the constant it is.
///
/// The accepted shapes are exactly [`crate::enums::literal_value`]'s, plus
/// the three other literals a written value can be: a bare `int` literal, a
/// negated one (the parser produces `-1` as a unary over the literal, never as
/// part of its digits), a `string`, a `bool` and a `float`. Anything else is
/// [`ConstValue::Ineligible`] rather than
/// const-evaluated — `rule:types/constant-in-type-position` folds a constant that *is* a literal, and a
/// general constant-expression evaluator is a second evaluator in the language
/// for no requirement.
///
/// Reached from a class constant's right-hand side, for
/// `rule:types/constant-in-type-position` alone. Everything that is not one of
/// these literals is [`ConstValue::Ineligible`], which is the same answer this
/// gives a literal too wide to hold.
pub(crate) fn fold_expr(value: &Expr, src: &SourceFile) -> ConstValue {
    let (negated, inner) = match &value.kind {
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: inner,
        } => (true, &**inner),
        _ => (false, value),
    };
    match &inner.kind {
        ExprKind::Str(span) if !negated => {
            ConstValue::Str(crate::string_lit::cook_string_literal(src, *span))
        }
        ExprKind::Int(span) => {
            int_value(*span, negated, src).map_or(ConstValue::Ineligible, ConstValue::Int)
        }
        ExprKind::Bool(value) if !negated => ConstValue::Bool(*value),
        ExprKind::Float(span) => crate::defaults::float_value(*span, src)
            .map_or(ConstValue::Ineligible, |value| {
                ConstValue::Float(if negated { -value } else { value })
            }),
        _ => ConstValue::Ineligible,
    }
}

/// Records the value `Core\Reflect\ClassInfo::constant` returns for `c`, under
/// the span of its name
/// ([`crate::expr_table::ExprTypeTable::record_reflected_value`]). `ctx` is the
/// declaring class's scope.
///
/// The value a read of `Foo::NAME` inlines comes first: the signature's value,
/// placed in the declared type by [`crate::defaults::eval_const_value`], so a
/// `uint`, a `decimal` and a `class<T>` reference keep their own form. Where
/// that has none, because the value reads another class's array or enum-case
/// constant the signatures pass could not see yet, the value is folded again by
/// [`crate::defaults::fold_constant_value`] in the declaring class's scope, the
/// folder `Core\Attributes::get` uses. A value neither folds records nothing,
/// and the reflective read throws.
///
/// The second fold reports nothing: the signatures pass and the read of the
/// constant already report what is wrong with its value, so any diagnostic it
/// adds is taken back.
///
/// **Cost:** check time only, one [`crate::defaults::ConstArg`] per class constant per compiled
/// unit.
pub(crate) fn record_reflected_value(c: &ConstMember, ctx: &Ctx<'_>, env: &mut Env<'_>) {
    let Some(class) = ctx.current_class else {
        return;
    };
    let name = span_text(env.src, c.name);
    let sig = env
        .signatures
        .get(class)
        .and_then(|sig| sig.constants.get(name));
    if sig.is_some_and(|sig| crate::expr::type_contains_secret(sig.ty, env.interner)) {
        env.exprs.record_secret_constant(c.name);
    }
    let declared = sig.and_then(|sig| sig.value.clone());
    let value = declared.or_else(|| {
        let before = env.diags.len();
        let folded = crate::defaults::fold_constant_value(&c.value, Some(ctx), env);
        env.diags.truncate(before);
        folded
    });
    if let Some(value) = value {
        env.exprs.record_reflected_value(c.name, value);
    }
}

/// An integer literal's value as an `int`, in whatever radix it was written —
/// [`crate::expr::int_literal_digits`]'s job, reused so this never grows a
/// second integer grammar. `None` for a magnitude no `int` holds, which the
/// caller records as ineligible: `rule:types/single-value-types`'s atom is an `int` literal, so a
/// value outside `int` has no single-value type to be.
fn int_value(span: nvs_diagnostics::Span, negated: bool, src: &SourceFile) -> Option<i64> {
    let (radix, digits) = crate::expr::int_literal_digits(src, span);
    let magnitude = u64::from_str_radix(&digits, radix).ok()?;
    if negated {
        negate(magnitude)
    } else {
        i64::try_from(magnitude).ok()
    }
}

/// `-magnitude` as an `i64`, `i64::MIN`'s own magnitude included — which
/// `i64::try_from` alone would refuse. The same edge
/// [`crate::defaults::negate_int`] answers, at the one other place a written
/// magnitude is negated.
fn negate(magnitude: u64) -> Option<i64> {
    if magnitude == (i64::MAX as u64) + 1 {
        return Some(i64::MIN);
    }
    i64::try_from(magnitude).ok().and_then(i64::checked_neg)
}

#[cfg(test)]
mod tests {
    use crate::defaults::ConstArg;
    use crate::retrieval::tests::{FIXTURE, checked};

    // covers: Core\Reflect\ClassInfo::constant
    #[test]
    fn a_class_constant_folds_with_its_classs_scope() {
        let (exprs, layouts, _) = checked(FIXTURE, "class Holder");
        let holder = layouts.get("App\\Holder").expect("Holder has a layout");
        let folded = |name: &str| {
            let constant = holder
                .constants
                .iter()
                .find(|c| c.name == name)
                .unwrap_or_else(|| panic!("Holder declares {name}"));
            assert!(
                constant.value.is_none(),
                "the layout pass leaves {name} to the checker"
            );
            let span = constant
                .name_span
                .expect("a declared constant has a name span");
            exprs
                .reflected_value(span)
                .unwrap_or_else(|| panic!("the checker folded {name}"))
                .clone()
        };
        assert_eq!(folded("LIMIT"), ConstArg::Int(9));
        assert_eq!(folded("MODE"), ConstArg::EnumInt(2));
        assert_eq!(
            folded("TABLE"),
            ConstArg::Array(vec![
                ("0".to_owned(), ConstArg::Int(1)),
                ("1".to_owned(), ConstArg::Int(2)),
            ])
        );
        assert_eq!(folded("BIG"), ConstArg::Uint(3));
        assert_eq!(
            folded("VAT"),
            ConstArg::Decimal {
                negative: false,
                mantissa: 19,
                scale: 2,
            }
        );
        let ConstArg::ClassRef(target) = folded("KIND") else {
            panic!("a class<T> constant folds to a class reference");
        };
        assert_eq!(target.to_string(), "App\\Target");
    }
}
