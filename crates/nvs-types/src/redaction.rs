//! Which bytes of one file are a `secret` value written into the program.
//!
//! The answer is one row of the expression table,
//! [`ExprTypeTable::concealed`], and two readers take it: the language
//! server's `nvs/redactions`, which conceals the ranges in an editor
//! (`rule:ide/redaction-ranges-come-from-the-server`), and the compile path,
//! which hands them to the source map so a diagnostic's snippet prints none of
//! them (`rule:security/redaction-reaches-the-tools-own-renderings`). One row
//! is what keeps the editor and the terminal from disagreeing about which
//! bytes are secret.
//!
//! # Decision: two sources fill the row
//!
//! **The type of the place** ([`note_secret_text`]). Text written where a
//! `secret` type is expected is the secret, whatever the place is: a
//! variable, an argument, a `return`, an array element, a field, a constant,
//! or a default of a parameter or a property. The checker knows that type when
//! it checks the expression, so it notes the text there. The type is followed
//! into the value, so a key of an `array<secret string>` and a plain field
//! beside a `secret` one stay readable.
//!
//! **The binding a value is written into** ([`secret_literals_of_file`]). It
//! is a walk after the check, and it is the fail direction
//! `rule:ide/redaction-ranges-come-from-the-server` names: a declaration that
//! says `secret` conceals its initializer, also where the checker stopped
//! before it reached the value. It alone answers the slots of an
//! interpolation. `"prefix $key suffix"` conceals `$key` even in a statement
//! that does not compile.
//!
//! Both follow a value only through the productions that carry it, such as
//! parentheses, a ternary's branches, `.` and `??`. A literal anywhere else
//! under a `secret` declaration, such as an argument to the call that produced
//! the value, is a byte of the program rather than a byte of the secret.
//! Concealing it would be the over-redaction
//! `rule:ide/redaction-covers-bytes-only` refuses.
//!
//! # Decision: the walk is a projection of the one walk, not a second traversal
//!
//! It reads `nvs_syntax::walk::of_stmts`, whose match is written beside the
//! grammar and is exhaustive, rather than matching [`nvs_syntax::ast`] itself:
//! those enums are `#[non_exhaustive]`, so a match outside `nvs-syntax` needs
//! a wildcard, and a production landing later would conceal nothing and fail
//! no build. A [`Node`] carries everything the walk needs: a literal's span,
//! an interpolation slot's span, and which production contains them.
//!
//! # What it does not reach
//!
//! **A file the checker never reached.** A parse that fails records nothing, so
//! a snippet under a syntax error is printed as written.
//!
//! **Text whose place says nothing about `secret`.** `$key == "text"` compares
//! a `secret` with plain text, and the text stays readable.
//!
//! # What it spends
//!
//! The note is one test per checked expression that has an expected type. The
//! walk is one [`Node`] tree per checked file, dropped with the call, and it
//! runs only over a file whose output has a binding or an access that carries
//! `secret`. The spans are one [`Span`] per concealed range, in each file's
//! record, so a start that reuses a file's record walks nothing.

use nvs_diagnostics::{SourceFile, Span};
use nvs_syntax::ast::{BinaryOp, Expr, ExprKind, Stmt};
use nvs_syntax::walk::{self, Node};
use rustc_hash::FxHashSet;

use crate::expr::quals;
use crate::ty::Ty;
use crate::{Env, ExprInfo, ExprTypeTable, TypeId, TypeInterner, span_text};

/// Notes the text in `expr`, a value written where `ty` is expected, that is a
/// `secret` there.
///
/// `ty` is followed into the value: an array literal's elements take its
/// element type, and an anonymous object's fields take their own. A value of a
/// type with no `secret` in it costs one look at the type.
///
/// The checker infers an expression and then the parts of it, so one text can
/// be noted more than once. [`secret_literals_of_file`] removes the copies.
pub(crate) fn note_secret_text(expr: &Expr, ty: TypeId, env: &mut Env<'_>) {
    match &expr.kind {
        ExprKind::Str(_) | ExprKind::Interpolated(_) => {
            if is_secret_text(ty, env.interner) {
                env.exprs.record_concealed([expr.span]);
            }
        }
        ExprKind::Paren(inner) | ExprKind::Conversion { expr: inner, .. } => {
            note_secret_text(inner, ty, env);
        }
        ExprKind::Binary {
            op: BinaryOp::Concat | BinaryOp::Coalesce,
            operands,
        } => {
            note_secret_text(&operands.lhs, ty, env);
            note_secret_text(&operands.rhs, ty, env);
        }
        ExprKind::Ternary(parts) => {
            // Without a `then`, the condition is the value of the first branch.
            note_secret_text(parts.then.as_ref().unwrap_or(&parts.cond), ty, env);
            note_secret_text(&parts.else_, ty, env);
        }
        ExprKind::Match { arms, .. } => {
            for arm in arms {
                note_secret_text(&arm.body, ty, env);
            }
        }
        ExprKind::Catch { guarded, arms } => {
            note_secret_text(guarded, ty, env);
            for arm in arms {
                note_secret_text(&arm.body, ty, env);
            }
        }
        ExprKind::ArrayLiteral(items) if quals::contains_secret(ty, env.interner) => {
            let elements = part_types(ty, None, env.interner);
            for item in items {
                if item.spread {
                    note_secret_text(&item.value, ty, env);
                } else {
                    for &element in &elements {
                        note_secret_text(&item.value, element, env);
                    }
                }
            }
        }
        ExprKind::AnonObject(fields) if quals::contains_secret(ty, env.interner) => {
            for field in fields {
                let name = span_text(env.src, field.name);
                for part in part_types(ty, Some(name), env.interner) {
                    note_secret_text(&field.value, part, env);
                }
            }
        }
        _ => {}
    }
}

/// Whether text placed at `ty` is a `secret`: the type itself, or a member of
/// a union. An `array<secret string>` is not, because text is no array.
fn is_secret_text(ty: TypeId, interner: &TypeInterner) -> bool {
    quals::is_secret(ty, interner)
        || matches!(interner.get(ty), Ty::Union(members)
            if members.iter().any(|&member| quals::is_secret(member, interner)))
}

/// The types a value of `ty` gives one part of itself: the field `name` of an
/// object, or the element of an array where `name` is `None`. A union gives
/// the part of each member, and a `secret mixed` gives itself.
fn part_types(ty: TypeId, name: Option<&str>, interner: &TypeInterner) -> Vec<TypeId> {
    match (interner.get(ty), name) {
        (Ty::SecretMixed, _) => vec![ty],
        (Ty::Array(element, _), None) => vec![*element],
        (Ty::Shape(fields), Some(name)) => fields
            .iter()
            .filter(|field| field.name == name)
            .map(|field| field.ty)
            .collect(),
        (Ty::CoreShape(shape), Some(name)) => shape
            .fields
            .iter()
            .filter(|field| field.name == name)
            .map(|field| field.ty)
            .collect(),
        (Ty::Union(members) | Ty::Intersection(members), _) => members
            .iter()
            .flat_map(|&member| part_types(member, name, interner))
            .collect(),
        _ => Vec::new(),
    }
}

/// Every range of `file` that is a `secret` value written into the program,
/// in source order. `noted` is the text [`note_secret_text`] found in the
/// file, and `exprs` is the file's own check output.
///
/// The check calls it once per file it walks. A file's answer reads only its
/// own output: a binding is declared in the body that has it, and an access's
/// entry is recorded by the file the access is in. A file whose output has no
/// binding and no access that carries `secret` is not walked.
#[must_use]
pub(crate) fn secret_literals_of_file(
    file: &SourceFile,
    stmts: &[Stmt],
    exprs: &ExprTypeTable,
    noted: Vec<Span>,
    interner: &TypeInterner,
) -> Vec<Span> {
    let declared = secret_bindings(exprs, interner);
    let secret = |ty: TypeId| quals::carries_secret(ty, interner);
    let walks = !declared.is_empty()
        || exprs.infos().any(|info| {
            matches!(
                info,
                ExprInfo::Property { ty, .. }
                    | ExprInfo::StaticProperty { ty, .. }
                    | ExprInfo::HookedProperty { ty, .. }
                    | ExprInfo::ShapeProperty { ty, .. } if secret(*ty)
            )
        });
    let mut spans = if walks {
        let mut concealing = Concealing {
            file,
            exprs,
            interner,
            declared,
            noted: noted.iter().copied().collect(),
            spans: noted,
        };
        for node in &walk::of_stmts(stmts) {
            concealing.node(node, false);
        }
        concealing.spans
    } else {
        noted
    };
    spans.sort_unstable_by_key(|span| (span.file, span.start, span.end));
    spans.dedup();
    spans
}

/// Where every `secret` binding the checker recorded was declared.
///
/// The whole analysis's, not one file's: a [`Span`] names its own file, so
/// containment answers which file a binding was declared in without a filter
/// that would have to be kept true.
fn secret_bindings(exprs: &ExprTypeTable, interner: &TypeInterner) -> Vec<Span> {
    exprs
        .local_scopes()
        .flat_map(|(_, locals)| locals.iter())
        .filter(|local| quals::carries_secret(local.ty, interner))
        .map(|local| local.declared)
        .collect()
}

/// One walk, and what it has decided to conceal so far.
struct Concealing<'a> {
    /// The file being walked, whose text names the variable a node reads.
    file: &'a SourceFile,
    /// What the checker resolved about the program.
    exprs: &'a ExprTypeTable,
    /// The types `exprs` names.
    interner: &'a TypeInterner,
    /// Where each `secret` binding was declared, from [`secret_bindings`].
    declared: Vec<Span>,
    /// The text [`note_secret_text`] found, which the walk asks about by span.
    noted: FxHashSet<Span>,
    /// The ranges concealed: the noted ones, then the ones the walk finds.
    spans: Vec<Span>,
}

impl Concealing<'_> {
    /// Walks one node, `carrying` saying whether the value it produces is
    /// written into a `secret` binding.
    fn node(&mut self, node: &Node, carrying: bool) {
        match node.kind {
            "Str" => {
                if carrying {
                    self.spans.push(node.span);
                }
            }
            "Interpolated" => {
                if carrying || self.noted.contains(&node.span) {
                    // The whole literal, its slots included: they are inside
                    // the range already, and answering them again would be two
                    // decorations over the same bytes.
                    self.spans.push(node.span);
                } else {
                    for slot in &node.children {
                        if self.carries_secret(slot) {
                            self.spans.push(slot.span);
                        }
                    }
                }
                self.children(node, false, 0);
            }
            "LocalDecl" => {
                let secret = self.declares_secret(node.span);
                self.children(node, secret, 0);
            }
            "Assign" => {
                let secret = node
                    .children
                    .first()
                    .is_some_and(|target| self.carries_secret(target));
                // The target names a binding rather than producing a value, so
                // a literal inside it — an index, a computed property name — is
                // never the secret being stored.
                self.children(node, secret, 1);
            }
            _ => {
                let (carries, skip) = carrier(node);
                self.children(node, carrying && carries, skip);
            }
        }
    }

    /// Walks `node`'s children, carrying into all but the first `skip` of them.
    fn children(&mut self, node: &Node, carrying: bool, skip: usize) {
        for (at, child) in node.children.iter().enumerate() {
            self.node(child, carrying && at >= skip);
        }
    }

    /// Whether the statement covering `decl` declares a `secret` binding.
    ///
    /// A binding's declared span is the name it wrote, so it is inside the
    /// declaration that wrote it and inside nothing else at that depth — which
    /// is what lets a statement be asked about a binding the walk cannot see.
    fn declares_secret(&self, decl: Span) -> bool {
        self.declared.iter().any(|declared| {
            declared.file == decl.file && decl.start <= declared.start && declared.end <= decl.end
        })
    }

    /// Whether the value `node` reads carries `secret`.
    ///
    /// A property's type off the entry the checker recorded against the access
    /// itself, and a variable's off the binding it reads. Both end at
    /// [`quals::carries_secret`], so an editor and a compile cannot disagree
    /// about what a value carries, a `?secret string` included.
    fn carries_secret(&self, node: &Node) -> bool {
        let recorded = self.exprs.lookup(node.span).and_then(|info| match info {
            ExprInfo::Property { ty, .. }
            | ExprInfo::StaticProperty { ty, .. }
            | ExprInfo::HookedProperty { ty, .. }
            | ExprInfo::ShapeProperty { ty, .. } => Some(*ty),
            _ => None,
        });
        recorded
            .or_else(|| self.local_ty(node))
            .is_some_and(|ty| quals::carries_secret(ty, self.interner))
    }

    /// The declared type of the binding `node` reads, when it reads one.
    fn local_ty(&self, node: &Node) -> Option<TypeId> {
        if node.kind != "Variable" {
            return None;
        }
        let name = self.file.text().get(node.span.range())?.strip_prefix('$')?;
        self.exprs.local_ty(node.span.file, name, node.span.start)
    }
}

/// Whether `node` passes its children's value through, and how many leading
/// children it does not pass it through.
///
/// The set is the checker's own: `rule:security/secret-qualifier` spreads the
/// qualifier across a concatenation and an interpolation, so a literal on
/// either side of one is part of the value being stored. A ternary's condition
/// is the one skipped child — it decides which branch is stored and is not
/// stored itself.
fn carrier(node: &Node) -> (bool, usize) {
    match node.kind {
        "Paren" => (true, 0),
        "Ternary" => (true, 1),
        "Binary" => (matches!(word(node, "op"), Some("Concat" | "Coalesce")), 0),
        _ => (false, 0),
    }
}

/// The word `node`'s production recorded under `name`, if it recorded one.
fn word(node: &Node, name: &str) -> Option<&'static str> {
    node.fields.word(name)
}
