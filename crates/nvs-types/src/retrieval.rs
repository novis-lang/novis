//! `rule:attributes/a-retrieval-matches-the-declaration-it-names` and `rule:attributes/retrieval-folds-while-checking`: `Core\Attributes::get<T>` and `::all<T>`, answered here rather than
//! at run time.
//!
//! `rule:attributes/retrieval-folds-while-checking` is what makes this a checker
//! pass at all. A declaration's attached attributes are fixed by its source, and
//! [`crate::attributes`] has already proved every payload value is a
//! compile-time constant (`rule:attributes/payload-is-a-compile-time-constant`), so the whole
//! question — *which attribute payloads are written under the declaration `T`* — has an
//! answer before the program starts. The call is therefore **replaced** with
//! that answer: a compiled-in `null` where nothing matches, the matched
//! literal itself where exactly one does, and a compile-time diagnostic
//! (`E0728`) where `get` finds more than one, naming `::all<T>` as the fix. There is
//! no runtime lookup, no reflection table in the compiled unit, and
//! `nvs_stdlib::attributes`' two symbols name a body that aborts if it is ever
//! reached.
//!
//! # By declaration, never by shape
//!
//! `T` names an `attribute` declaration, resolved by
//! [`crate::attributes::lower_retrieval_arg`], and anything else there is
//! `E1008`. A payload is an answer exactly when the name written at its site
//! resolves to that same declaration, read in the file and scope the site was
//! written in ([`matching`]). Its fields play no part, so two declarations with
//! the same fields never answer each other's retrievals. The fields were
//! checked where the payload is written, so a payload that answers has the
//! shape `T`'s fields describe.
//!
//! # Which declaration `$target` names
//!
//! `rule:attributes/a-retrieval-matches-the-declaration-it-names` fixes four spellings and this pass
//! inspects them **syntactically**, exactly as `rule:security/secret-sinks-refuse`'s
//! sinks inspect a literal argument: the reference
//! is never evaluated, so `Foo::bar` here is a written name rather than a
//! callable value. A method is its own method reference; a class
//! is its `constructor`'s; a parameter is its method's reference plus
//! `$member`; a property is its class's `constructor` reference plus
//! `$member`.
//!
//! The last two overlap, and deliberately: `constructor` plus a `$member` is
//! both "the property named `$member`" and "the constructor parameter named
//! `$member`", which are the *same declaration* for an `rule:classes/delegation-by-property` promoted
//! parameter. So both rosters are consulted and their attributes joined, which
//! is the one arrangement that reads a promoted parameter's attribute once and
//! an unpromoted one's at all.
//!
//! A *written* `$member` is checked against the target's real declarations
//! ([`declares_member`]) and a name reaching neither roster is `E0798`. It has
//! to be: the answer a misspelling would otherwise fold to — `null`, or the
//! empty array — is the very answer a correct retrieval of an absent attribute
//! gives, so nothing downstream could ever tell the two apart. A `$member`
//! that is not a string literal has no name to check, and the same rule already
//! fixes that case as an empty result rather than a diagnostic: `get` folds to
//! `null` and `all` to the empty array.
//!
//! # What a matched payload has to be
//!
//! `rule:attributes/retrieval-folds-while-checking` replaces the call with the
//! payload, so every value in a *matched* payload needs a constant form
//! ([`ConstArg`]), and **every shape `rule:attributes/payload-is-a-compile-time-constant`
//! admits has one** — a class constant and `Foo::class` through
//! [`crate::signatures::resolve_const`], which is the same entry a *read* of
//! the name inlines, and an enum case through [`crate::enums`].
//!
//! What that costs is a [`Scope`] per attach site, and it is not optional: a
//! payload's `Mode::Fast` is resolved through the namespace and the `use` table
//! of the file it was **written** in, which is the declaration's, while the
//! retrieval asking for it may sit in another file importing another `Mode`.
//! The same scope types the payload in [`matching`], so what a name meant when
//! it was checked and what it folds to here cannot come apart.
//!
//! `E0731` is what is left over: a class constant whose *own* declaration
//! folded to no value (`E0792`'s gap, one position along) has nothing to
//! compile in. It is reported at the retrieval and never where the attribute is
//! *attached*, because that rule admits the spelling and an attribute nobody
//! retrieves costs nothing.

use nvs_diagnostics::{Diagnostic, SourceFile, code};
use nvs_hir::QName;
use nvs_syntax::ast::{
    AnonObjectField, Attribute, AttributeGroup, CallArgs, ClassDecl, ClassMember, ClassMemberKind,
    Expr, ExprKind, MemberName, StmtKind, Type,
};
use rustc_hash::FxHashMap;

use crate::defaults::ConstArg;
use crate::expr::{check_expr, field_fits, resolve_class};
use crate::expr_table::{ExprInfo, FoundTarget};
use crate::locals::{Live, LocalScope};
use crate::signatures::{resolve_method_ref, resolve_property};
use crate::ty::{Ty, TypeId};
use crate::{Ctx, Env, span_text};

/// The class `rule:attributes/a-retrieval-matches-the-declaration-it-names`'s two members live on, spelled as
/// [`nvs_hir::QName`] renders it.
const OWNER: &str = "Core\\Attributes";

/// One attached attribute, with the file it was written in — a payload's own
/// field names and string literals are read out of *that* source rather than
/// out of whichever file the retrieval was written in.
#[derive(Clone, Copy)]
pub(crate) struct Site<'a> {
    src: &'a SourceFile,
    attr: &'a Attribute,
    /// Which [`Scope`] in [`AttributeTable::scopes`] this was written under.
    ///
    /// An index rather than a reference because the scope is *owned* by the
    /// table and the sites are copied out of it, and a whole scope per site
    /// would be one clone of the file's `use` table per attached attribute.
    scope: usize,
}

/// The namespace, `use` table and enclosing class one attach site was written
/// under — everything a class name inside its payload resolves through.
///
/// The retrieval's own scope cannot answer that: `#[{ mode: Mode::Fast }]` is
/// written in the file that declares the class, and the `Core\Attributes` call
/// asking for it may be in another file, in another namespace, importing
/// another `Mode`. Kept per class declaration rather than per site, since every
/// attribute on a class and on its members shares one.
pub(crate) struct Scope {
    /// The namespace, shared with the scope before it when the two are the same.
    namespace: std::sync::Arc<[String]>,
    /// The file's own map at the declaration, shared, so a scope copies no import.
    imports: std::sync::Arc<nvs_hir::UseMap>,
    class: QName,
}

/// The scope a site was written under, as the [`Ctx`] every resolver takes.
///
/// `current_class` is the declaration the attribute is attached to, so a
/// payload may write `self::MAX`; the three body-only fields are what a
/// payload has no notion of — an attribute is not inside a hook, a constructor
/// or a generator.
pub(crate) fn site_ctx(scope: &Scope) -> Ctx<'_> {
    Ctx {
        namespace: &scope.namespace,
        imports: &scope.imports,
        current_class: Some(&scope.class),
        current_hook: None,
        in_constructor: false,
        in_anon_fn: false,
        in_test_code: false,
        generator_elem: None,
    }
}

/// Every attach site in the program, indexed by the declaration `rule:attributes/a-retrieval-matches-the-declaration-it-names`'s
/// `$target` spellings name.
///
/// Built once, before any body is checked, for the reason
/// [`crate::consts::build_const_table`] is: a retrieval may be written above
/// the declaration it asks about, in the same file or in another one, so a
/// table filled as the walk descends would answer differently depending on
/// source order.
///
/// Only a class that carries an attribute, on itself or on a member, takes a
/// row. [`Self::class_decl`] finds any other class's declaration through the
/// module's symbols when it is called. The language server builds this table
/// once per index part, so a row per class of the program was a copy per part.
#[derive(Default)]
pub(crate) struct AttributeTable<'a> {
    classes: FxHashMap<QName, ClassAttrs<'a>>,
    /// The [`Scope`] of each class in [`Self::classes`], indexed by [`Site::scope`].
    scopes: Vec<Scope>,
    /// The files the table was built from, which [`Self::class_decl`] searches.
    files: &'a [crate::ProgramFile<'a>],
    /// The module those files resolved into. `None` for an empty table.
    module: Option<&'a nvs_hir::Module>,
}

/// Each read records the rows whose attributes it answers from, while a file's walk records reads
/// of this table ([`nvs_hir::uses::record_read`]): the class's header for its own attributes, a
/// method's row for its attributes and its parameters', a property's row for its own, and
/// `Owner::#` for the list of a class's members that carry one, since a member that has none yet
/// is a name no read named. A `Core` class is not recorded, because the binary fixes it.
/// **Cost:** one thread-local read and one compare per read.
impl<'a> AttributeTable<'a> {
    /// Runs `record` on the reads this thread records for this table, unless `class` is a `Core`
    /// class.
    fn record(&self, class: &QName, record: impl FnOnce(&mut nvs_hir::Uses)) {
        if !class.is_core() {
            nvs_hir::uses::record_read(nvs_hir::uses::Table::Attributes, self, record);
        }
    }

    /// The attributes written on `class` itself.
    fn on_class(&self, class: &QName) -> &[Site<'a>] {
        self.record(class, |uses| uses.class(class));
        self.classes.get(class).map_or(&[], |entry| &entry.own)
    }

    /// The attributes written on `class`'s own method `method`.
    fn on_method(&self, class: &QName, method: &str) -> &[Site<'a>] {
        self.record(class, |uses| uses.member(class, method));
        self.classes
            .get(class)
            .and_then(|entry| entry.methods.get(method))
            .map_or(&[], Vec::as_slice)
    }

    /// The attributes written on `class`'s own property `name`, which has no `$` sigil.
    fn on_property(&self, class: &QName, name: &str) -> &[Site<'a>] {
        self.record(class, |uses| {
            nvs_hir::qname::with_joined(["$", name].into_iter(), |name| uses.member(class, name));
        });
        self.classes
            .get(class)
            .and_then(|entry| entry.properties.get(name))
            .map_or(&[], Vec::as_slice)
    }

    /// The attributes written on the parameter `name` of `class`'s own method `method`. They are
    /// in the method's row.
    fn on_param(&self, class: &QName, method: &str, name: &str) -> &[Site<'a>] {
        self.record(class, |uses| uses.member(class, method));
        self.classes
            .get(class)
            .and_then(|entry| entry.params.get(&(method.to_owned(), name.to_owned())))
            .map_or(&[], Vec::as_slice)
    }

    /// Every attribute written on `class` and on its own members, for a read of which members
    /// carry one. `None` for a class with no attribute anywhere.
    fn carried_by(&self, class: &QName) -> Option<&ClassAttrs<'a>> {
        self.record(class, |uses| uses.attributes(class));
        self.classes.get(class)
    }

    /// Every method that carries an attribute, with its class and its sites, in no fixed order.
    fn every_method(&self) -> impl Iterator<Item = (&QName, &str, &[Site<'a>])> {
        nvs_hir::uses::record_read(
            nvs_hir::uses::Table::Attributes,
            self,
            nvs_hir::Uses::method_attributes,
        );
        self.classes.iter().flat_map(|(class, entry)| {
            entry
                .methods
                .iter()
                .map(move |(method, sites)| (class, method.as_str(), sites.as_slice()))
        })
    }

    /// The scope `site` was written under. The site came from a read that recorded its row.
    fn scope_of(&self, site: &Site<'_>) -> &Scope {
        &self.scopes[site.scope]
    }

    /// `class`'s declaration, the file it is written in, and the scope its
    /// names resolve through. `None` for a class with no source, such as a
    /// `Core` class.
    ///
    /// The symbol table names the file and the span of the declared name, and
    /// that one file is walked to find the declaration. Only `crate::derive`
    /// calls this, for each parent of a class that derives a codec. It records
    /// the class's list of members and each method and property, a promoted
    /// one included, since the declaration has all of them.
    pub(crate) fn class_decl(
        &self,
        class: &QName,
    ) -> Option<(&'a ClassDecl, &'a SourceFile, Scope)> {
        let found = self.find_class_decl(class)?;
        let (decl, src, _) = &found;
        self.record(class, |uses| {
            uses.members(class);
            for member in &decl.members {
                match &member.kind {
                    ClassMemberKind::Method(m) => {
                        uses.member(class, span_text(src, m.name));
                        for param in m.params.iter().filter(|param| param.is_promoted()) {
                            uses.member(class, span_text(src, param.name));
                        }
                    }
                    ClassMemberKind::Property(p) => uses.member(class, span_text(src, p.name)),
                    _ => {}
                }
            }
        });
        Some(found)
    }

    /// [`Self::class_decl`]'s search, which records only the symbol it looks up.
    fn find_class_decl(&self, class: &QName) -> Option<(&'a ClassDecl, &'a SourceFile, Scope)> {
        let module = self.module?;
        let symbol = module.symbols.get(class)?;
        let at = symbol.decl_span;
        let file = self.files.iter().find(|file| file.src.id() == at.file)?;
        let mut found = None;
        crate::deprecated::each_declaration(
            std::slice::from_ref(file),
            module,
            |stmt, src, ns, imports| {
                if let StmtKind::ClassDecl(decl) = &stmt.kind
                    && found.is_none()
                    && decl.name.span == at
                {
                    let scope = Scope {
                        namespace: std::sync::Arc::from(ns),
                        imports: std::sync::Arc::clone(imports),
                        class: class.clone(),
                    };
                    found = Some((&**decl, src, scope));
                }
            },
        );
        found
    }

    /// Whether `class`'s own method `method` carries the compiler-recognized
    /// attribute `want`, each attribute resolved in the file and scope it was
    /// written in. `crate::test_inherit` asks it of an ancestor that another
    /// file may declare.
    pub(crate) fn method_carries(&self, class: &QName, method: &str, want: &str) -> bool {
        self.on_method(class, method).iter().any(|site| {
            site.attr.member.is_none()
                && site.attr.name.as_ref().is_some_and(|name| {
                    let ctx = site_ctx(self.scope_of(site));
                    crate::derive::resolves_to(span_text(site.src, name.span), want, &ctx)
                })
        })
    }
}

#[derive(Default)]
struct ClassAttrs<'a> {
    /// The declaration's own `#[...]` groups.
    own: Vec<Site<'a>>,
    /// Each method's own groups, by method name. A method with no attribute has
    /// no entry.
    methods: FxHashMap<String, Vec<Site<'a>>>,
    /// Each declared property's groups, by name with no `$` sigil. A property
    /// with no attribute has no entry.
    properties: FxHashMap<String, Vec<Site<'a>>>,
    /// Each parameter's groups, keyed by its method's name and its own, with
    /// no `$` sigil. A parameter with no attribute has no entry.
    params: FxHashMap<(String, String), Vec<Site<'a>>>,
}

/// Collects every attach site in the program, through
/// [`crate::deprecated::each_declaration`]. See [`AttributeTable`].
pub(crate) fn build_attribute_table<'a>(
    files: &'a [crate::ProgramFile<'a>],
    module: &'a nvs_hir::Module,
) -> AttributeTable<'a> {
    let mut table = AttributeTable {
        files,
        module: Some(module),
        ..AttributeTable::default()
    };
    crate::deprecated::each_declaration(files, module, |stmt, src, current_ns, current_imports| {
        let (name, attributes, members) = match &stmt.kind {
            StmtKind::ClassDecl(decl) => (&decl.name, &decl.attributes, &decl.members),
            StmtKind::InterfaceDecl(decl) => (&decl.name, &decl.attributes, &decl.members),
            _ => return,
        };
        // A class with no attribute on it or on any member takes no entry, since a missing
        // entry and an empty one give every reader the same answer.
        if !carried(attributes) && !members_carry(members) {
            return;
        }
        let qname = QName::join(current_ns, span_text(src, name.span));
        let scope = push_scope(
            &mut table.scopes,
            current_ns,
            current_imports,
            qname.clone(),
        );
        let entry = table.classes.entry(qname).or_default();
        push(&mut entry.own, attributes, src, scope);
        collect_members(entry, members, src, scope);
    });
    table
}

/// Adds the scope of `class`, declared in `current_ns` under `current_imports`,
/// and returns its index. The namespace is shared with the scope before it
/// when the two are the same.
fn push_scope(
    scopes: &mut Vec<Scope>,
    current_ns: &[String],
    current_imports: &std::sync::Arc<nvs_hir::UseMap>,
    class: QName,
) -> usize {
    let namespace = match scopes.last() {
        Some(last) if *last.namespace == *current_ns => std::sync::Arc::clone(&last.namespace),
        _ => std::sync::Arc::from(current_ns),
    };
    scopes.push(Scope {
        namespace,
        imports: std::sync::Arc::clone(current_imports),
        class,
    });
    scopes.len() - 1
}

/// Whether `groups` holds at least one attribute.
fn carried(groups: &[AttributeGroup]) -> bool {
    groups.iter().any(|group| !group.attributes.is_empty())
}

/// Whether a property, a method or a method's parameter among `members` carries an attribute.
fn members_carry(members: &[ClassMember]) -> bool {
    members.iter().any(|member| match &member.kind {
        ClassMemberKind::Property(p) => carried(&p.attributes),
        ClassMemberKind::Method(m) => {
            carried(&m.attributes) || m.params.iter().any(|param| carried(&param.attributes))
        }
        _ => false,
    })
}

fn collect_members<'a>(
    entry: &mut ClassAttrs<'a>,
    members: &'a [ClassMember],
    src: &'a SourceFile,
    scope: usize,
) {
    for member in members {
        match &member.kind {
            ClassMemberKind::Property(p) if carried(&p.attributes) => {
                let name = crate::strip_sigil(span_text(src, p.name)).to_owned();
                push(
                    entry.properties.entry(name).or_default(),
                    &p.attributes,
                    src,
                    scope,
                );
            }
            ClassMemberKind::Method(m) => {
                let method = span_text(src, m.name);
                if carried(&m.attributes) {
                    push(
                        entry.methods.entry(method.to_owned()).or_default(),
                        &m.attributes,
                        src,
                        scope,
                    );
                }
                for param in m.params.iter().filter(|param| carried(&param.attributes)) {
                    let name = crate::strip_sigil(span_text(src, param.name)).to_owned();
                    push(
                        entry.params.entry((method.to_owned(), name)).or_default(),
                        &param.attributes,
                        src,
                        scope,
                    );
                }
            }
            _ => {}
        }
    }
}

fn push<'a>(
    out: &mut Vec<Site<'a>>,
    groups: &'a [AttributeGroup],
    src: &'a SourceFile,
    scope: usize,
) {
    for group in groups {
        for attr in &group.attributes {
            out.push(Site { src, attr, scope });
        }
    }
}

/// Whether `owner::member` is one of `rule:attributes/a-retrieval-matches-the-declaration-it-names`'s two retrievals — the cheap
/// test [`crate::expr::calls`] makes before reaching for anything here.
pub(crate) fn is_retrieval(owner: &QName, member: &str) -> bool {
    owner.as_str() == OWNER && matches!(member, "get" | "all")
}

/// Resolves one retrieval and records its folded answer against the call's own
/// span, as the [`ExprInfo::CoreConst`] `nvs-ir` materializes any other
/// compile-time constant from.
///
/// Records nothing where the call is refused: a diagnostic has been reported,
/// and `nvs-ir` never reaches a unit that failed to check.
pub(crate) fn fold_retrieval(
    call: &Expr,
    member: &str,
    written: &[TypeId],
    type_args: &[Type],
    args: &CallArgs,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    let CallArgs::List(list) = args else {
        return;
    };
    let Some(want) = written.first().copied() else {
        // The type-argument count is `check_written_type_args`' refusal and
        // has already been made; a second one names the same mistake twice.
        return;
    };
    // A type argument that did not resolve has reported already
    // (`rule:types/one-mistake-reports-once`).
    if env.interner.is_error(want) {
        return;
    }
    // `T` names an attribute declaration, lowered to its fields, and anything
    // else has been reported as `E1008` already
    // ([`crate::attributes::lower_retrieval_arg`]).
    if !matches!(env.interner.get(want), Ty::Shape(_)) {
        return;
    }
    let Some(declared) = type_args
        .first()
        .and_then(|ty| crate::attributes::declaration_of(ty, ctx, env))
    else {
        return;
    };
    let Some(target) = list.first().map(|arg| &arg.value) else {
        // A missing argument is the arity check's refusal, already made.
        return;
    };
    let Some((class, method)) = target_declaration(target, ctx, env) else {
        env.diags.report(
            Diagnostic::error(
                code::E_ATTRIBUTE_TARGET_NOT_A_DECLARATION,
                "a `Core\\Attributes` retrieval names no declaration",
            )
            .with_primary(target.span, "this is not a declaration reference")
            .with_help(
                "write a method reference: `Foo::bar` for a method, or \
                 `Foo::constructor` for the class itself. A property or parameter name in \
                 quotes can follow it",
            ),
        );
        return;
    };
    let member_arg = list.get(1).map(|arg| &arg.value);
    let member_name = member_arg.and_then(|value| match &value.kind {
        ExprKind::Str(span) => Some((
            value.span,
            crate::string_lit::cook_string_literal(env.src, *span),
        )),
        _ => None,
    });
    // A `$member` written as anything but a string literal names no roster to
    // select, and the module doc above fixes that case as the empty result. It
    // is not the same as no second argument at all, which selects the target's
    // own roster, so the two are told apart here rather than by `sites_for`.
    let computed_member = member_arg.is_some() && member_name.is_none();
    if let Some((span, name)) = &member_name
        && !declares_member(&class, &method, name, env)
    {
        env.diags.report(
            Diagnostic::error(
                code::E_ATTRIBUTE_MEMBER_NOT_DECLARED,
                format!(
                    "a `Core\\Attributes` retrieval names `${name}`, which `{class}` does not \
                     declare"
                ),
            )
            .with_primary(*span, "no parameter or property of that name")
            .with_help(
                "a misspelled name would give `null` or an empty array. A correct name with no \
                 attribute gives the same result, so the name is checked here. Correct the name",
            ),
        );
        return;
    }
    let sites = if computed_member {
        Vec::new()
    } else {
        sites_for(
            env,
            &class,
            &method,
            member_name.as_ref().map(|(_, name)| name.as_str()),
        )
    };
    let matched = matching(&sites, &declared, env);
    let value = match (member, matched.len()) {
        ("get", 0) => ConstArg::Null,
        ("get", 1) => match fold_payload(matched[0], env) {
            Some(value) => value,
            None => return,
        },
        ("get", _) => {
            env.diags.report(
                Diagnostic::error(
                    code::E_ATTRIBUTE_RETRIEVAL_AMBIGUOUS,
                    format!(
                        "`{class}::{method}` has {} `{}` attributes",
                        matched.len(),
                        declared
                    ),
                )
                .with_primary(call.span, "`get` returns at most one")
                .with_help("write `Core\\Attributes::all<T>(…)`, which returns every match"),
            );
            return;
        }
        _ => {
            let mut entries = Vec::with_capacity(matched.len());
            for (index, site) in matched.iter().enumerate() {
                let Some(value) = fold_payload(*site, env) else {
                    return;
                };
                entries.push((index.to_string(), value));
            }
            ConstArg::Array(entries)
        }
    };
    env.exprs.record(call.span, ExprInfo::CoreConst { value });
}

/// What `static` in a retrieval's type argument names
/// (`rule:attributes/a-declaration-names-its-class-with-static`): the class
/// the first argument names, read as [`target_declaration`] reads it. A call
/// that is not `get` or `all` keeps the binding it has, and so does a target
/// that names no declaration, which [`fold_retrieval`] reports.
pub(crate) fn static_binding(
    label: Option<(&QName, &str)>,
    args: &CallArgs,
    ctx: &Ctx<'_>,
    env: &Env<'_>,
) -> crate::lower::AttributeStatic {
    let keep = env.attribute_static.clone();
    let (Some((owner, member)), CallArgs::List(list)) = (label, args) else {
        return keep;
    };
    if !is_retrieval(owner, member) {
        return keep;
    }
    list.first()
        .and_then(|arg| target_declaration(&arg.value, ctx, env))
        .map_or(keep, |(class, _)| {
            crate::lower::AttributeStatic::Class(class)
        })
}

/// `rule:attributes/a-retrieval-matches-the-declaration-it-names`'s `$target` spelling, read syntactically: the class it names
/// and the method whose reference was written.
fn target_declaration(target: &Expr, ctx: &Ctx<'_>, env: &Env<'_>) -> Option<(QName, String)> {
    let ExprKind::StaticCall {
        class,
        method: MemberName::Ident(name),
        args: CallArgs::MethodRef,
        ..
    } = &target.kind
    else {
        return None;
    };
    let qname = resolve_class(class, ctx, env)?;
    Some((qname, span_text(env.src, *name).to_owned()))
}

/// Whether `member` names a real declaration of the target —
/// `rule:attributes/a-retrieval-matches-the-declaration-it-names`'s validation
/// of a *written* member name, and the whole of what `E0798` reports on.
///
/// Asked of [`crate::signatures`] rather than of [`AttributeTable`], which
/// carries the same two rosters: a declaration is real whether or not anything
/// is attached to it, and one inherited from an ancestor is as real as an own
/// one, neither of which the attach table can answer. Both rosters are
/// consulted for the same reason [`sites_for`] consults both — `constructor`
/// plus a name is both a property and a constructor parameter, and for a
/// promoted parameter (`rule:classes/promotion-is-constructor-only`) it is one
/// declaration reached two ways.
///
/// [`MethodSig::param_names`] is read directly rather than through
/// [`MethodSig::param_index`]: a variadic tail is a parameter that can carry an
/// attribute even though no call may fill it *by name*, which is the one thing
/// that index excludes.
///
/// [`MethodSig::param_names`]: crate::signatures::MethodSig::param_names
/// [`MethodSig::param_index`]: crate::signatures::MethodSig::param_index
pub(crate) fn declares_member(class: &QName, method: &str, member: &str, env: &Env<'_>) -> bool {
    if let Some((_, sig)) = resolve_method_ref(class, method, env.signatures, env.graph)
        && sig.param_names.iter().any(|name| name == member)
    {
        return true;
    }
    method == "constructor" && resolve_property(class, member, env.signatures, env.graph).is_some()
}

/// The attach sites `$target` plus `$member` names, joined where
/// `rule:attributes/a-retrieval-matches-the-declaration-it-names`'s two spellings overlap — see this module's own docs.
///
/// A method other than `constructor` is read where it is declared: one `class`
/// inherits without overriding is its ancestor's declaration, found by the same
/// walk a call makes. `constructor` reads `class` alone, so a class never
/// answers with its parent's attributes.
pub(crate) fn sites_for<'a>(
    env: &Env<'a>,
    class: &QName,
    method: &str,
    member: Option<&str>,
) -> Vec<Site<'a>> {
    let class = if method == "constructor" {
        class
    } else {
        resolve_method_ref(class, method, env.signatures, env.graph)
            .map_or(class, |(owner, _)| owner)
    };
    let table = env.attributes;
    let Some(member) = member.filter(|name| !name.is_empty()) else {
        return if method == "constructor" {
            // A class with no written `constructor` still names itself this
            // way — `rule:classes/definite-property-initialization` synthesizes
            // one, so `rule:attributes/a-retrieval-matches-the-declaration-it-names` uses the spelling for
            // every class rather than only for the ones that declare it, and
            // a class that *does* write one may carry attributes on both.
            let mut sites = table.on_class(class).to_vec();
            sites.extend_from_slice(table.on_method(class, method));
            sites
        } else {
            table.on_method(class, method).to_vec()
        };
    };
    let mut sites = Vec::new();
    if method == "constructor" {
        sites.extend_from_slice(table.on_property(class, member));
    }
    sites.extend_from_slice(table.on_param(class, method, member));
    sites
}

/// One place the attribute declaration a query names is written on a listed
/// class: `rule:programs/classes`' `matches` entry, before its payload is
/// folded.
pub(crate) struct Place<'a> {
    /// The method or property name, and `''` for the class itself.
    pub member: String,
    /// Which kind of place it is.
    pub target: FoundTarget,
    /// The attach site, which [`fold_payload`] reads.
    pub site: Site<'a>,
}

/// Every place the attribute declaration `want` is written on `class` itself,
/// on one of its methods or on one of its properties — `rule:programs/classes`'
/// `withAttribute` filter and its `matches`. A class with none is not listed.
///
/// Each place is read as `Core\Attributes::get<want>` reads it for `class`
/// ([`sites_for`]): an inherited method is read where it is declared, a
/// property and a promoted constructor parameter on `class` alone, and a
/// parent's own attributes do not count. Only names that carry an attribute
/// somewhere in `class`'s `extends` chain are asked, so a class with no
/// attribute anywhere costs one lookup per ancestor.
///
/// The order is the rule's: the class first, then the places on members
/// `class` declares, then the places on members each parent declares, nearest
/// parent first. Within one class the places are in the order written.
pub(crate) fn places_on_class<'a>(
    class: &QName,
    want: &QName,
    env: &mut Env<'a>,
) -> Vec<Place<'a>> {
    let table = env.attributes;
    // Each group of sites with its place: the class's depth in the `extends`
    // chain that declares it, the member and the target. `0` is the class.
    let mut groups: Vec<(usize, String, FoundTarget, Vec<Site<'a>>)> = vec![(
        0,
        String::new(),
        FoundTarget::Class,
        sites_for(env, class, "constructor", None),
    )];
    if let Some(entry) = table.carried_by(class) {
        for name in entry.properties.keys() {
            let sites = sites_for(env, class, "constructor", Some(name));
            groups.push((1, name.clone(), FoundTarget::Property, sites));
        }
        for (method, name) in entry.params.keys() {
            if method == "constructor"
                && !entry.properties.contains_key(name)
                && resolve_property(class, name, env.signatures, env.graph).is_some()
            {
                let sites = sites_for(env, class, "constructor", Some(name));
                groups.push((1, name.clone(), FoundTarget::Property, sites));
            }
        }
    }
    let mut asked: Vec<&str> = Vec::new();
    let mut at = Some(class.clone());
    // A cycle in `extends` has been reported already, and the walk stops at it.
    let mut walked: Vec<QName> = Vec::new();
    while let Some(current) = at {
        if walked.contains(&current) {
            break;
        }
        walked.push(current.clone());
        if let Some(entry) = table.carried_by(&current) {
            for method in entry.methods.keys() {
                if method != "constructor" && !asked.contains(&method.as_str()) {
                    asked.push(method);
                    let sites = sites_for(env, class, method, None);
                    groups.push((0, method.clone(), FoundTarget::Method, sites));
                }
            }
        }
        at = env
            .graph
            .get(&current)
            .and_then(|links| links.extends.first().cloned());
    }
    let mut places: Vec<(usize, nvs_diagnostics::BytePos, Place<'a>)> = Vec::new();
    for (depth, member, target, sites) in groups {
        // A method is placed with the class that declares it, which is where
        // [`sites_for`] read it.
        let depth = match target {
            FoundTarget::Method => {
                let owner = resolve_method_ref(class, &member, env.signatures, env.graph)
                    .map(|(owner, _)| owner.clone());
                1 + owner
                    .and_then(|owner| walked.iter().position(|class| *class == owner))
                    .unwrap_or(0)
            }
            _ => depth,
        };
        for site in matching(&sites, want, env) {
            let place = Place {
                member: member.clone(),
                target,
                site,
            };
            places.push((depth, site.attr.span.start, place));
        }
    }
    places.sort_by_key(|(depth, start, _)| (*depth, *start));
    places.into_iter().map(|(_, _, place)| place).collect()
}

/// Every method that carries a `#[Route]`, as its class, its name and its own
/// attach sites, sorted by class and then by method.
///
/// `#[Route]` is recognised under each site's own [`Scope`], the way
/// `crate::routes::check_class_routes` recognises it where the method is
/// declared, so a `use Core\Route;` in the declaring file is honoured whatever
/// the asking file imports. The order is fixed so a diagnostic and the folded
/// array come out the same on every run.
pub(crate) fn routed_methods<'a>(env: &mut Env<'a>) -> Vec<(QName, String, Vec<Site<'a>>)> {
    let outer = env.src;
    let table = env.attributes;
    let mut found = Vec::new();
    for (class, method, sites) in table.every_method() {
        let routed = sites.iter().any(|site| {
            env.src = site.src;
            let written = site_ctx(table.scope_of(site));
            crate::derive::attribute_is(site.attr, crate::derive::ROUTE, &written, env)
        });
        if routed {
            found.push((class.clone(), method.to_owned(), sites.to_vec()));
        }
    }
    env.src = outer;
    found.sort_by(|a, b| {
        a.0.to_string()
            .cmp(&b.0.to_string())
            .then_with(|| a.1.cmp(&b.1))
    });
    found
}

/// The sites written under the declaration `want`, in attach order.
///
/// Each site's name is resolved under **its own** file's source and its own
/// [`Scope`], as it was when the site was checked: the retrieval's file and
/// imports have no bearing on which declaration a use names. The payload's
/// shape plays no part, so two declarations with the same fields never find
/// each other's payloads.
pub(crate) fn matching<'a>(sites: &[Site<'a>], want: &QName, env: &mut Env<'a>) -> Vec<Site<'a>> {
    let outer = env.src;
    let table = env.attributes;
    let mut matched = Vec::new();
    for site in sites {
        env.src = site.src;
        let written = site_ctx(table.scope_of(site));
        if crate::attributes::declaration_at(site.attr, &written, env).as_ref() == Some(want) {
            matched.push(*site);
        }
    }
    env.src = outer;
    matched
}

/// `actual`, the payload's inferred shape, with each field retyped to what its
/// literal is when read at the type `want` requests for that field.
///
/// [`check_anon_object`] has no expectation here, so every literal has its
/// base type: `'clear'` is a `string`, `Mode::Off` a `Mode`, and an array
/// literal an `array<mixed>`. None of those satisfies a requested `'clear'|'keep'`,
/// `Mode::Off|Mode::On` or `array<Mode>`, though the constant written still
/// names a value of it. [`literal_type`] reads each field against its request,
/// the way an assignment of the same literal to that shape reads it
/// (`rule:types/single-value-types`).
///
/// The fields were already checked once by [`check_anon_object`], so the
/// diagnostics this second check reports are withdrawn.
///
/// [`crate::attributes`] calls it too, against the alias a named payload is
/// checked against, so a payload is accepted where it is written exactly when a
/// retrieval of that alias finds it.
pub(crate) fn with_requested_literals(
    fields: &[AnonObjectField],
    actual: TypeId,
    want: TypeId,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    let want = env.interner.without_null(want);
    let Ty::Shape(requested) = env.interner.get(want).clone() else {
        return actual;
    };
    let Ty::Shape(inferred) = env.interner.get(actual) else {
        return actual;
    };
    let mut inferred = inferred.to_vec();
    let before = env.diags.len();
    let mut retyped = false;
    for field in fields {
        let name = span_text(env.src, field.name).to_owned();
        let Some(target) = requested.iter().find(|f| f.name == name).map(|f| f.ty) else {
            continue;
        };
        let Some(slot) = inferred.iter_mut().find(|f| f.name == name) else {
            continue;
        };
        if field_fits(slot.ty, target, env.interner, env.graph, env.signatures) {
            continue;
        }
        let read = literal_type(&field.value, target, live, scope, ctx, env);
        if read != slot.ty {
            slot.ty = read;
            retyped = true;
        }
    }
    env.diags.truncate(before);
    if retyped {
        env.interner.shape(inferred)
    } else {
        actual
    }
}

/// The type of the payload constant `value` read at `want`, or its own
/// inferred type where it is not a value of `want`.
///
/// - An array literal at an `array<T>` is `want` when each element read at `T`
///   fits `T`, nested literals included. A spread fits nothing, since a payload
///   has no binding to spread.
/// - An anonymous object at a shape is its own shape with each field read the
///   same way, by [`with_requested_literals`].
/// - Any other constant is placed at `want` the way an assignment places it,
///   and that placement is kept only when it is a single-value type: `'clear'`
///   at `'clear'|'keep'` is `'clear'`, and `Mode::Off` at `Mode::Off|Mode::On`
///   is `Mode::Off`. A placement into a base type is not kept, because
///   [`fold_payload`] stores each constant as written and converts none of
///   them: `2` at a `float` stays an `int`, and [`field_fits`] has no `int` →
///   `float` row.
fn literal_type(
    value: &Expr,
    want: TypeId,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    let own = check_expr(value, None, live, scope, ctx, env);
    if field_fits(own, want, env.interner, env.graph, env.signatures) {
        return own;
    }
    // A string literal at a `property<C>` or `propertyPath<C>` field is a key,
    // read as a literal at a key parameter is (`rule:types/property-key`). A
    // wrong name is reported once by [`report_payload_keys`], so it is the
    // key type here too, and the payload is not a mismatch a second time.
    if let ExprKind::Str(_) = value.kind
        && let Some((key, _, _)) = crate::expr::members::key_parameter_class(want, env)
    {
        return key;
    }
    let base = env.interner.without_null(want);
    match (&value.kind, env.interner.get(base).clone()) {
        (ExprKind::ArrayLiteral(items), Ty::Array(element, _)) => {
            let fits = items.iter().all(|item| {
                if item.spread || item.by_ref {
                    return false;
                }
                let read = literal_type(&item.value, element, live, scope, ctx, env);
                field_fits(read, element, env.interner, env.graph, env.signatures)
            });
            if fits { want } else { own }
        }
        (ExprKind::AnonObject(fields), Ty::Shape(_)) => {
            with_requested_literals(fields, own, base, live, scope, ctx, env)
        }
        _ => {
            let placed = check_expr(value, Some(want), live, scope, ctx, env);
            if env.interner.single_value_base(placed) == placed {
                own
            } else {
                placed
            }
        }
    }
}

/// Reports each string literal in a payload value at a `property<C>` or
/// `propertyPath<C>` type that names no public property of `C`, at the
/// literal (`rule:attributes/a-declaration-names-its-class-with-static`). It
/// walks an array literal at an `array<T>` and an anonymous object at a shape
/// the way [`literal_type`] does. The attach check calls it once per payload,
/// so a wrong name is reported once. It also records `C`'s names for the
/// editor, once per class.
pub(crate) fn report_payload_keys(value: &Expr, want: TypeId, env: &mut Env<'_>) {
    if let ExprKind::Str(text) = value.kind
        && let Some((_, qname, kind)) = crate::expr::members::key_parameter_class(want, env)
    {
        crate::expr::members::record_property_keys(&qname, env);
        if kind == crate::expr::members::KeyKind::Path {
            crate::expr::members::report_unwritten_property_path(&qname, text, value.span, env);
        } else {
            let roster = crate::expr::members::public_property_names(&qname, env);
            crate::expr::operators::report_unwritten_property_key(
                &qname,
                &roster,
                text,
                value.span,
                "this name is checked here",
                env,
            );
        }
        return;
    }
    let base = env.interner.without_null(want);
    match (&value.kind, env.interner.get(base).clone()) {
        (ExprKind::ArrayLiteral(items), Ty::Array(element, _)) => {
            for item in items.iter().filter(|item| !item.spread && !item.by_ref) {
                report_payload_keys(&item.value, element, env);
            }
        }
        (ExprKind::AnonObject(fields), Ty::Shape(requested)) => {
            for field in fields {
                let name = span_text(env.src, field.name);
                if let Some(target) = requested.iter().find(|f| f.name == name) {
                    report_payload_keys(&field.value, target.ty, env);
                }
            }
        }
        _ => {}
    }
}

/// One matched payload as the constant `rule:attributes/retrieval-folds-while-checking`
/// replaces the call with, or `None` after reporting `E0731` for a value with no
/// constant form.
pub(crate) fn fold_payload<'a>(site: Site<'a>, env: &mut Env<'a>) -> Option<ConstArg> {
    let outer = env.src;
    env.src = site.src;
    let written = site_ctx(env.attributes.scope_of(&site));
    let mut fields = Vec::with_capacity(site.attr.fields.len());
    let mut ok = true;
    for field in &site.attr.fields {
        let name = span_text(env.src, field.name).to_owned();
        match crate::defaults::fold_constant_value(&field.value, Some(&written), env) {
            Some(value) => fields.push((name, value)),
            None => {
                report_unfoldable(&field.value, env);
                ok = false;
            }
        }
    }
    env.src = outer;
    ok.then_some(ConstArg::Shape(fields))
}

/// The `E0731` half of [`fold_payload`], which owns why.
fn report_unfoldable(value: &Expr, env: &mut Env<'_>) {
    env.diags.report(
        Diagnostic::error(
            code::E_ATTRIBUTE_PAYLOAD_UNFOLDABLE,
            "this attribute has a value that the compiler cannot compute",
        )
        .with_primary(value.span, "no constant form")
        .with_help(
            "the compiler replaces the call with the attribute's value, so every part of the \
             value must be a constant. A constant here has no value the compiler can compute \
             (`E0792`). Write the value here, or give that constant a literal value",
        ),
    );
}

#[cfg(test)]
pub(crate) mod tests {
    use nvs_diagnostics::{Diagnostics, SourceMap, Span};

    use crate::defaults::ConstArg;
    use crate::expr_table::ExprInfo;
    use crate::{ClassLayoutTable, ExprTypeTable};

    /// A program with a payload and class constants of every kind the scoped
    /// folder reads: an enum case, another class's constant, `Foo::class`, an
    /// array, an object, a `uint`, a `decimal` and a class reference. The
    /// namespace makes each name resolve through the file's scope.
    pub(crate) const FIXTURE: &str = "<?nvs
namespace App;

enum Mode: int {
    Fast = 1,
    Slow = 2,
}

class Limits {
    public const int MAX = 9;
    public const array<int> ROWS = [1, 2];
}

class Target {}

class Holder {
    public const int LIMIT = Limits::MAX;
    public const Mode MODE = Mode::Slow;
    public const array<int> TABLE = Limits::ROWS;
    public const uint BIG = 3;
    public const decimal VAT = 0.19;
    public const class<Target> KIND = Target::class;
}

attribute Plan on class { mode: Mode, limit: int, target: string, steps: array<int>, extra: { on: bool } }

#[Plan(mode: Mode::Fast, limit: Limits::MAX, target: Target::class, steps: [1, 2], extra: { on: true })]
class Job {}

var $plan = Core\\Attributes::get<Plan>(Job::constructor);
";

    /// Checks `source` as one file, and returns its expression table, its
    /// layouts, and the span of the first occurrence of `text` in it.
    pub(crate) fn checked(source: &str, text: &str) -> (ExprTypeTable, ClassLayoutTable, Span) {
        let mut map = SourceMap::new();
        let id = map.add("t.nvs", source);
        let src = map.file(id);
        let mut diags = Diagnostics::new();
        let stmts = nvs_syntax::parse_file(src, &mut diags);
        let module = nvs_hir::resolve_file(&stmts, src, &mut diags);
        let mut interner = crate::TypeInterner::new();
        let mut exprs = ExprTypeTable::new();
        let files = [crate::ProgramFile { src, stmts: &stmts }];
        crate::check_program(&files, &module, &mut interner, &mut exprs, &mut diags);
        assert!(
            !diags.has_errors(),
            "the fixture does not type-check: {:?}",
            diags.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
        );
        let layouts = crate::build_class_layouts(&files, &module.graph);
        let start = source.find(text).expect("the fixture has the text");
        let span = Span::new(
            id,
            u32::try_from(start).expect("the fixture is small"),
            u32::try_from(start + text.len()).expect("the fixture is small"),
        );
        (exprs, layouts, span)
    }

    // covers: Core\Reflect\AttributeInfo::fields
    #[test]
    fn a_payload_row_folds_with_the_retrievals_folder() {
        let call = "Core\\Attributes::get<Plan>(Job::constructor)";
        let (exprs, layouts, call) = checked(FIXTURE, call);
        let row = &layouts
            .get("App\\Job")
            .expect("Job has a layout")
            .attributes[0];
        assert!(
            row.fields.iter().all(|(_, value)| value.is_none()),
            "the layout pass leaves each value to the checker"
        );
        let reflected = exprs
            .reflected_value(row.span)
            .expect("the checker folded the payload");
        let Some(ExprInfo::CoreConst { value: retrieved }) = exprs.lookup(call) else {
            panic!("the retrieval folded to a constant");
        };
        assert_eq!(
            reflected, retrieved,
            "the two readers fold the same payload"
        );
        let ConstArg::Shape(fields) = reflected else {
            panic!("a payload folds to an object, not {reflected:?}");
        };
        let expected = [
            ("mode", ConstArg::EnumInt(1)),
            ("limit", ConstArg::Int(9)),
            ("target", ConstArg::Str("App\\Target".to_owned())),
            (
                "steps",
                ConstArg::Array(vec![
                    ("0".to_owned(), ConstArg::Int(1)),
                    ("1".to_owned(), ConstArg::Int(2)),
                ]),
            ),
            (
                "extra",
                ConstArg::Shape(vec![("on".to_owned(), ConstArg::Bool(true))]),
            ),
        ];
        let expected: Vec<_> = expected
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect();
        assert_eq!(fields, &expected);
    }
}
