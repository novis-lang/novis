//! `rule:attributes/a-deprecation-names-its-replacement-as-code`'s
//! `#[Core\Deprecated]`: the fields its payload takes, the declarations it may
//! be written above, which declarations carry it, and the template its
//! `replace` and `construct` write.
//!
//! The payload's roster is asked by [`crate::attributes`]' recognized-name
//! check, as every roster is. What this module adds is the question that check
//! cannot ask, because it sees one attribute and not where it sits: `construct`
//! is a template for a `new`, so it is a field of a class's deprecation and of
//! nothing else, and a property hook is not a declaration a use ever names, so
//! a deprecation there would have no use to warn at. [`template`] checks the
//! template itself, against the declaration it is written on.
//!
//! [`Deprecations`] is the program's set of deprecated declarations, built
//! before any body is checked: a use may be written above the declaration it
//! names, and a template may name a declaration in a later file.
//!
//! **Where `W1003` is raised.** A body is checked inside a [`window`], which
//! is closed when the body sits in a deprecated declaration or a member of a
//! deprecated class. When the body is done, every entry the expression table
//! recorded for it is mapped to the declarations it names — the template
//! check's own mapping — and each deprecated one warns once per span. A type
//! position warns as it is lowered, and an override as its method is entered.
//! Nothing outside a window warns, so a template, a signature or a later pass
//! that lowers the same annotation again never raises a second warning.
//!
//! Each warning names the template filled in at its use, and carries that
//! text as its fix where [`fix`] can write one.

mod fix;
mod template;

pub(crate) use template::{check_restriction, resolved};

use std::borrow::Cow;
use std::fmt::Write as _;
use std::sync::Arc;

use nvs_diagnostics::{Diagnostic, SourceFile, Span, code};
use nvs_hir::QName;
use nvs_syntax::SyntaxIndex;
use nvs_syntax::ast::{
    Attribute, AttributeGroup, ClassMember, ClassMemberKind, EnumCase, ExprKind, NamespaceDecl,
    Param, Stmt, StmtKind,
};

use crate::expr_table::{ArgSlot, DeprecationCheck, ExprInfo};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::testing::OptionTy;
use crate::{Ctx, Env, ProgramFile, span_text, strip_sigil};

/// The payload's fields, in the order the rule writes them. Every one is a
/// string and every one is optional.
pub(crate) const OPTIONS: &[(&str, OptionTy)] = &[
    ("since", OptionTy::Str),
    ("note", OptionTy::Str),
    (REPLACE, OptionTy::Str),
    (CONSTRUCT, OptionTy::Str),
];

/// The field every deprecation may write: the code a use is rewritten to.
const REPLACE: &str = "replace";

/// The field a class's deprecation alone may write.
const CONSTRUCT: &str = "construct";

/// What a declaration is, as far as `#[Core\Deprecated]` is concerned: a class
/// takes `construct`, and an interface or an enum does not.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decl {
    Class,
    Interface,
    Enum,
}

impl Decl {
    fn site(self) -> &'static str {
        match self {
            Self::Class => "a class",
            Self::Interface => "an interface",
            Self::Enum => "an enum",
        }
    }
}

/// One declaration a deprecation can sit on, named under the class,
/// interface or enum that declares it. [`Member::Type`] is that declaration
/// itself. A property's and a parameter's name carry no `$` sigil.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Member {
    /// The class, interface or enum itself.
    Type,
    /// A method, by name.
    Method(String),
    /// A property, by name.
    Property(String),
    /// A class constant, by name.
    Const(String),
    /// An enum case, by name.
    Case(String),
    /// A method's parameter: the method's name, then the parameter's, with no
    /// `$` sigil.
    Param(String, String),
}

impl Member {
    /// This member as a [`MemberRef`], which borrows its names.
    pub(crate) fn as_ref(&self) -> MemberRef<'_> {
        match self {
            Self::Type => MemberRef::Type,
            Self::Method(name) => MemberRef::Method(name),
            Self::Property(name) => MemberRef::Property(name),
            Self::Const(name) => MemberRef::Const(name),
            Self::Case(name) => MemberRef::Case(name),
            Self::Param(method, name) => MemberRef::Param(method, name),
        }
    }
}

/// A [`Member`] that borrows its names. A read of the table records one, so
/// a read copies no name, and a [`Member`] is built only where one is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MemberRef<'a> {
    /// [`Member::Type`].
    Type,
    /// [`Member::Method`].
    Method(&'a str),
    /// [`Member::Property`].
    Property(&'a str),
    /// [`Member::Const`].
    Const(&'a str),
    /// [`Member::Case`].
    Case(&'a str),
    /// [`Member::Param`].
    Param(&'a str, &'a str),
}

impl MemberRef<'_> {
    /// The [`Member`] this names, with its names copied.
    pub(crate) fn to_member(self) -> Member {
        match self {
            Self::Type => Member::Type,
            Self::Method(name) => Member::Method(name.to_owned()),
            Self::Property(name) => Member::Property(name.to_owned()),
            Self::Const(name) => Member::Const(name.to_owned()),
            Self::Case(name) => Member::Case(name.to_owned()),
            Self::Param(method, name) => Member::Param(method.to_owned(), name.to_owned()),
        }
    }
}

/// Every declaration in the program that carries `#[Core\Deprecated]`, with
/// what its payload wrote.
#[derive(Default)]
pub(crate) struct Deprecations {
    sites: FxHashMap<(QName, Member), Deprecation>,
    /// Every class, interface and enum with a key in `sites`, so a lookup on
    /// any other one builds no key. One shared name per such declaration.
    owners: FxHashSet<QName>,
}

/// The string fields of one `#[Core\Deprecated]`, as their values read, and
/// what its fix reads where the declaration is written. A field that is not
/// written, or not a string, is `None`.
#[derive(Default)]
pub(crate) struct Deprecation {
    since: Option<String>,
    note: Option<String>,
    replace: Option<String>,
    construct: Option<String>,
    /// The parameters the template fills in: the method's, or on a class the
    /// constructor's, which `construct` fills in.
    params: Vec<fix::Param>,
    /// Where the template's names resolve.
    scope: fix::Scope,
}

impl Deprecation {
    fn of(attr: &Attribute, src: &nvs_diagnostics::SourceFile, scope: fix::Scope) -> Self {
        let mut out = Self {
            scope,
            ..Self::default()
        };
        for field in &attr.fields {
            let ExprKind::Str(lit) = field.value.kind else {
                continue;
            };
            let value = Some(nvs_syntax::string_lit::cook_string_literal(src, lit));
            match span_text(src, field.name) {
                "since" => out.since = value,
                "note" => out.note = value,
                REPLACE => out.replace = value,
                CONSTRUCT => out.construct = value,
                _ => {}
            }
        }
        out
    }
}

/// The text one `#[Core\Deprecated]` wrote, for a tool that shows it: an
/// editor's completion item and hover. A field that is not written, or not a
/// string, is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notice {
    /// The version the declaration was deprecated in.
    pub since: Option<String>,
    /// Why, in the author's words.
    pub note: Option<String>,
    /// The template a use is rewritten to.
    pub replace: Option<String>,
    /// On a class, the template a `new` is rewritten to.
    pub construct: Option<String>,
}

/// What [`notices`] returns: each deprecated declaration, keyed by the class,
/// interface or enum that declares it and the member.
pub type Notices = FxHashMap<(QName, Member), Notice>;

/// Every declaration in `files` that carries `#[Core\Deprecated]`, keyed by the
/// class, interface or enum that declares it and the member, with the text its
/// payload wrote.
///
/// The same walk the checker makes before it checks a body, so an attribute
/// name means here what it means to `W1003`. It reads attributes and nothing
/// else, and the map is O(deprecated declarations in the program). Each
/// file's `use` maps are the ones `module` recorded when it resolved the file,
/// and a file it did not resolve builds its own as it is walked.
#[must_use]
pub fn notices(files: &[ProgramFile<'_>], module: &nvs_hir::Module) -> Notices {
    build_table(files, module)
        .sites
        .into_iter()
        .map(|(key, deprecation)| {
            let notice = Notice {
                since: deprecation.since,
                note: deprecation.note,
                replace: deprecation.replace,
                construct: deprecation.construct,
            };
            (key, notice)
        })
        .collect()
}

/// Each read of one declaration records it while a file's walk records reads of this table
/// ([`nvs_hir::uses::record_read`]): a member's row, whose attributes hold its
/// `#[Core\Deprecated]` and its parameters', with its owner's header, or the owner's header for
/// the type itself. [`Self::names_owner`] is asked before the member is built, so it takes the
/// member to record as a [`MemberRef`], which copies no name. A `Core` name is not recorded,
/// because the binary fixes it. **Cost:** one thread-local read and one compare per read.
impl Deprecations {
    /// Records a read of `member` of `owner`.
    fn record(&self, owner: &QName, member: MemberRef<'_>) {
        nvs_hir::uses::record_read(nvs_hir::uses::Table::Deprecations, self, |uses| {
            note_read(uses, owner, member);
        });
    }

    /// Whether `member` of `owner` — the declaring class, never a subclass a
    /// use reached it through — is deprecated.
    pub(crate) fn contains(&self, owner: &QName, member: &Member) -> bool {
        self.record(owner, member.as_ref());
        self.owners.contains(owner) && self.sites.contains_key(&(owner.clone(), member.clone()))
    }

    /// Whether nothing in the program is deprecated.
    fn is_empty(&self) -> bool {
        self.owners.is_empty()
    }

    /// Whether `owner` declares any deprecated member, or is deprecated itself:
    /// the test made before `member`, the one a use names, is built. It records
    /// that member, which a deprecation added to it later moves.
    pub(crate) fn names_owner(&self, owner: &QName, member: MemberRef<'_>) -> bool {
        self.record(owner, member);
        self.owners.contains(owner)
    }

    fn get(&self, owner: &QName, member: &Member) -> Option<&Deprecation> {
        self.record(owner, member.as_ref());
        if !self.owners.contains(owner) {
            return None;
        }
        self.sites.get(&(owner.clone(), member.clone()))
    }

    fn insert(&mut self, owner: &QName, member: Member, deprecation: Deprecation) {
        self.owners.insert(owner.clone());
        self.sites.insert((owner.clone(), member), deprecation);
    }
}

/// Adds to `uses` the row whose attributes say whether `member` of `owner` is deprecated: the
/// member's own, which holds its parameters' too, or the header for the type itself. A `Core`
/// name adds nothing.
fn note_read(uses: &mut nvs_hir::Uses, owner: &QName, member: MemberRef<'_>) {
    if owner.is_core() {
        return;
    }
    match member {
        MemberRef::Type => uses.class(owner),
        MemberRef::Method(name) | MemberRef::Param(name, _) => uses.member(owner, name),
        MemberRef::Property(name) => {
            nvs_hir::qname::with_joined(["$", name].into_iter(), |name| uses.member(owner, name));
        }
        MemberRef::Const(name) | MemberRef::Case(name) => uses.member(owner, name),
    }
}

/// The member a checked body belongs to, by its name in the source. It builds a [`Member`]
/// only where a table keyed on one is read, so a body of a class with no deprecation copies
/// no name.
#[derive(Clone, Copy, Debug)]
pub(crate) enum BodyOf<'a> {
    /// A method's body.
    Method(&'a str),
    /// A property's hooks or default.
    Property(&'a str),
    /// A class constant's value.
    Const(&'a str),
}

impl<'a> BodyOf<'a> {
    /// The method's name, for a method's body.
    pub(crate) fn method(self) -> Option<&'a str> {
        match self {
            Self::Method(name) => Some(name),
            Self::Property(_) | Self::Const(_) => None,
        }
    }

    /// The table key of this member.
    fn member(self) -> MemberRef<'a> {
        match self {
            Self::Method(name) => MemberRef::Method(name),
            Self::Property(name) => MemberRef::Property(name),
            Self::Const(name) => MemberRef::Const(name),
        }
    }
}

/// The uses one body has already warned about, so a span that two table
/// entries describe warns once.
#[derive(Default)]
pub(crate) struct Uses(FxHashSet<(Span, QName, Member)>);

/// Checks one body with `W1003` switched on, unless `owner` is deprecated or
/// `member` of it is: then nothing inside it warns. The table entries the body
/// recorded are warned about when it is done. The same entries are where
/// [`crate::test_code::refuse_calls`] finds a use of test code, and where
/// [`crate::restrict::check_uses`] finds a restricted use. While the body is
/// checked, [`Env::in_production_body`] says whether a type written in it may
/// name a `#[TestOnly]` type. `namespace` is the namespace the body is written
/// in.
pub(crate) fn window<'e, R>(
    namespace: &[String],
    owner: Option<&QName>,
    member: Option<BodyOf<'_>>,
    env: &mut Env<'e>,
    check: impl FnOnce(&mut Env<'e>) -> R,
) -> R {
    let table = env.deprecations;
    let quiet = owner.is_some_and(|owner| {
        let deprecated = |member: MemberRef<'_>| {
            table.names_owner(owner, member) && table.contains(owner, &member.to_member())
        };
        deprecated(MemberRef::Type) || member.is_some_and(|member| deprecated(member.member()))
    });
    let method = member.and_then(BodyOf::method);
    let outer = std::mem::replace(&mut env.deprecated_uses, (!quiet).then(Uses::default));
    let production = !env.test_code.is_test_body(owner, method);
    let outer_production = std::mem::replace(&mut env.in_production_body, production);
    let mark = env.exprs.len();
    let out = check(env);
    env.in_production_body = outer_production;
    if env.deprecated_uses.is_some() {
        warn_uses(mark, env);
    }
    crate::test_code::refuse_calls(owner, method, mark, env);
    // An `extend` body's place is its block, never the type it extends, so a block cannot use a
    // member restricted on its type from inside.
    let block = env.extend_block.clone();
    let place = crate::restrict::Place {
        namespace,
        class: block.as_ref().or(owner),
        method,
    };
    crate::restrict::check_uses(place, mark, env);
    env.deprecated_uses = outer;
    out
}

/// `W1003` at `span`, when `member` of `owner` is deprecated and a window is
/// open.
pub(crate) fn warn(span: Span, owner: &QName, member: Member, env: &mut Env<'_>) {
    report(span, owner, member, false, &mut None, env);
}

/// `W1003` at an override of a deprecated method: `name` is declared by
/// `class`, and one of its ancestors deprecates it. There is no replacement to
/// offer, because the override is a declaration and not a use.
pub(crate) fn warn_override(class: &QName, name: &str, span: Span, env: &mut Env<'_>) {
    // With nothing deprecated there is nothing to override, so the walk builds no list.
    if env.deprecated_uses.is_none() || name == "constructor" || env.deprecations.is_empty() {
        return;
    }
    let table = env.deprecations;
    let member = Member::Method(name.to_owned());
    let mut seen = FxHashSet::default();
    let mut stack = vec![class.clone()];
    while let Some(next) = stack.pop() {
        if !seen.insert(next.clone()) {
            continue;
        }
        if &next != class
            && let Some(deprecation) = table.get(&next, &member)
        {
            let message = format!(
                "`{class}::{name}()` overrides {}",
                message(&template::describe(&next, &member), deprecation, None)
            );
            env.diags.report(
                Diagnostic::warning(code::W_DEPRECATED, message)
                    .with_primary(span, "this overrides a deprecated method"),
            );
            return;
        }
        if let Some(links) = env.graph.get(&next) {
            stack.extend(links.extends.iter().cloned());
            stack.extend(links.implements.iter().cloned());
        }
    }
}

/// `W1003` at `span`, naming the template filled in at this use and carrying
/// it as the fix where [`fix::fill`] writes one. `index` is the file's syntax
/// index, built the first time a fix needs it.
fn report(
    span: Span,
    owner: &QName,
    member: Member,
    at_new: bool,
    index: &mut Option<SyntaxIndex>,
    env: &mut Env<'_>,
) {
    let table = env.deprecations;
    let Some(deprecation) = table.get(owner, &member) else {
        return;
    };
    let Some(uses) = &mut env.deprecated_uses else {
        return;
    };
    if !uses.0.insert((span, owner.clone(), member.clone())) {
        return;
    }
    let template = match at_new && deprecation.construct.is_some() {
        true => deprecation.construct.as_deref(),
        false => deprecation.replace.as_deref(),
    };
    let site = nvs_hir::import_site(env.stmts, env.src, span.start);
    let fill = template
        .and_then(|_| fix::fill(span, owner, &member, at_new, deprecation, index, env))
        .filter(|fill| fill.imports.is_empty() || site.is_some());
    let what = template::describe(owner, &member);
    let shown = fill
        .as_ref()
        .map_or(template, |fill| Some(fill.shown.as_str()));
    let diagnostic = Diagnostic::warning(code::W_DEPRECATED, message(&what, deprecation, shown))
        .with_primary(span, "this is deprecated");
    let diagnostic = attach(diagnostic, fill.as_ref(), template, &member, site, span);
    if at_new || !matches!(member, Member::Type | Member::Method(_)) {
        let message = message(&what, deprecation, shown);
        let (line, _) = env.src.line_col(span.start);
        let at = format!("{}:{}", env.src.name(), line + 1);
        env.exprs
            .record_deprecation_check(span, DeprecationCheck { message, at });
    }
    env.diags.report(diagnostic);
}

/// `diagnostic` with `fill` as its fix, and the `use` line the fix needs, or
/// with `template` as its help where no fix is written.
fn attach(
    mut diagnostic: Diagnostic,
    fill: Option<&fix::Fill>,
    template: Option<&str>,
    member: &Member,
    site: Option<nvs_hir::ImportSite>,
    span: Span,
) -> Diagnostic {
    match (fill, template) {
        (Some(fill), _) => {
            diagnostic = diagnostic.with_fix(
                fill.span,
                fill.text.clone(),
                format!("replace with `{}`", fill.shown),
            );
            if let Some(site) = site.filter(|_| !fill.imports.is_empty()) {
                diagnostic = diagnostic.with_fix(
                    site.span(span.file),
                    site.use_lines(&fill.imports),
                    format!("import `{}`", fill.imports[0]),
                );
            }
        }
        (None, Some(template)) if *member != Member::Type => {
            diagnostic = diagnostic.with_help(format!(
                "write `{template}` here, with the values this use passes in place of its \
                 parameters"
            ));
        }
        (None, _) => {}
    }
    diagnostic
}

/// `rule:packaging/a-restriction-limits-where-a-declaration-is-used`'s fix: a
/// `[[restrict]]` entry's `replace` over the method `name` of `owner`, filled
/// in at the use at `span` exactly as a deprecation's template is. Its names
/// resolve in `namespace`, the namespace of the file the table is in. A
/// parameter's default is not read, so a left-out parameter the template
/// uses leaves no fix, and the help names the template.
pub(crate) fn restriction_fix(
    diagnostic: Diagnostic,
    span: Span,
    owner: &QName,
    name: &str,
    replace: &str,
    namespace: &[String],
    env: &Env<'_>,
) -> Diagnostic {
    let member = Member::Method(name.to_owned());
    let Some((_, sig)) = crate::signatures::resolve_method(owner, name, env.signatures, env.graph)
    else {
        return attach(diagnostic, None, Some(replace), &member, None, span);
    };
    let last = sig.param_names.len();
    let params = sig
        .param_names
        .iter()
        .enumerate()
        .map(|(at, param)| fix::Param::named(param, sig.variadic && at + 1 == last))
        .collect();
    let deprecation = Deprecation {
        replace: Some(replace.to_owned()),
        params,
        scope: fix::Scope::new(namespace, &FxHashMap::default()),
        ..Deprecation::default()
    };
    let site = nvs_hir::import_site(env.stmts, env.src, span.start);
    let fill = fix::fill(span, owner, &member, false, &deprecation, &mut None, env)
        .filter(|fill| fill.imports.is_empty() || site.is_some());
    attach(
        diagnostic,
        fill.as_ref(),
        Some(replace),
        &member,
        site,
        span,
    )
}

/// Records the entry check of method `name` of `class`, declared at `span`,
/// when the method is deprecated. Its message names the template as it is
/// written, because no one use fills it in.
pub(crate) fn record_entry(class: &QName, name: &str, span: Span, env: &mut Env<'_>) {
    // A class with nothing deprecated builds no key.
    if !env.deprecations.names_owner(class, MemberRef::Method(name)) {
        return;
    }
    let member = Member::Method(name.to_owned());
    let Some(deprecation) = env.deprecations.get(class, &member) else {
        return;
    };
    let message = message(
        &template::describe(class, &member),
        deprecation,
        deprecation.replace.as_deref(),
    );
    env.exprs.record_deprecated_entry(
        span,
        DeprecationCheck {
            message,
            at: String::new(),
        },
    );
}

/// The member, then `since`, then `note`, then the replacement.
fn message(what: &str, deprecation: &Deprecation, replacement: Option<&str>) -> String {
    let mut out = format!("{what} is deprecated");
    if let Some(since) = &deprecation.since {
        let _ = write!(out, " since {since}");
    }
    out.push('.');
    if let Some(note) = &deprecation.note {
        let _ = write!(out, " {note}");
    }
    if let Some(replacement) = replacement {
        let _ = write!(out, " Use `{replacement}` instead.");
    }
    out
}

/// Warns about every deprecated declaration the entries recorded after `mark`
/// name, and every deprecated parameter a call among them passed.
///
/// A use whose owner declares nothing deprecated is skipped before its member
/// is built, so a program with no deprecations makes no list here.
fn warn_uses(mark: usize, env: &mut Env<'_>) {
    let table = env.deprecations;
    if table.is_empty() {
        return;
    }
    let mut found = Vec::new();
    for (span, info) in env.exprs.since_at(mark) {
        let at_new = matches!(info, ExprInfo::New { .. } | ExprInfo::NewDynamic { .. });
        // A parameter is filed under the class that declares its method, found
        // as the method itself is found.
        let mut params = Vec::new();
        let named = template::resolved_and_passed(
            info,
            env,
            &|owner, member| table.names_owner(owner, member),
            &mut |owner, call| {
                for slot in call.arg_slots.iter() {
                    let (ArgSlot::Param(index) | ArgSlot::Spread(index)) = *slot else {
                        continue;
                    };
                    let Some(name) = call.param_names.get(index) else {
                        continue;
                    };
                    let member = MemberRef::Param(&call.method, name);
                    if table.names_owner(owner, member) {
                        params.push((span, owner.clone(), member.to_member(), false));
                    }
                }
            },
        );
        for (owner, member, _) in named {
            let at_new = at_new && member == Member::Type;
            found.push((span, owner, member, at_new));
        }
        found.append(&mut params);
    }
    let mut index = None;
    for (span, owner, member, at_new) in found {
        report(span, &owner, member, at_new, &mut index, env);
    }
}

/// Calls `visit` with every statement of `files` that is not a `namespace` or
/// a `use`, with its file, its namespace and the names imported above it.
///
/// A braced `namespace {}` starts with no imports, and an unbraced one
/// replaces the namespace and clears them, as `crate::check::check_stmts`
/// does. What an attribute's name means is a property of the text it was
/// written in, so [`build_table`], `crate::retrieval` and `crate::test_code`
/// read their declarations through this one walk, a whole pass before the
/// check.
pub(crate) fn each_declaration<'a>(
    files: &[ProgramFile<'a>],
    module: &nvs_hir::Module,
    mut visit: impl FnMut(&'a Stmt, &'a SourceFile, &[String], &Arc<nvs_hir::UseMap>),
) {
    for file in files {
        let uses = module.use_maps(file.src, file.stmts);
        in_namespace(file.stmts, file.src, Cow::Borrowed(&[]), &uses, &mut visit);
    }
}

fn in_namespace<'a, 'u, F>(
    stmts: &'a [Stmt],
    src: &'a SourceFile,
    mut namespace: Cow<'u, [String]>,
    uses: &'u nvs_hir::UseMaps,
    visit: &mut F,
) where
    F: FnMut(&'a Stmt, &'a SourceFile, &[String], &Arc<nvs_hir::UseMap>),
{
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::NamespaceDecl(NamespaceDecl { body, .. }) => {
                let new_ns = uses.namespace_of(stmt, src);
                match body {
                    Some(block) => in_namespace(&block.stmts, src, new_ns, uses, visit),
                    None => namespace = new_ns,
                }
            }
            StmtKind::UseDecl(_) => {}
            _ => visit(stmt, src, &namespace, &uses.shared_before(stmt)),
        }
    }
}

/// Collects [`Deprecations`] over every file.
pub(crate) fn build_table(files: &[ProgramFile<'_>], module: &nvs_hir::Module) -> Deprecations {
    let mut table = Deprecations::default();
    each_declaration(files, module, |stmt, src, current_ns, current_imports| {
        collect(stmt, src, current_ns, current_imports, &mut table);
    });
    table
}

fn collect(
    stmt: &Stmt,
    src: &SourceFile,
    current_ns: &[String],
    current_imports: &FxHashMap<String, QName>,
    table: &mut Deprecations,
) {
    let deprecated = |groups: &[AttributeGroup]| {
        groups
            .iter()
            .flat_map(|g| &g.attributes)
            .find(|attr| {
                attr.member.is_none()
                    && attr.name.as_ref().is_some_and(|n| {
                        nvs_hir::resolves_to(
                            span_text(src, n.span),
                            current_ns,
                            current_imports,
                            crate::derive::DEPRECATED,
                        )
                    })
            })
            .map(|attr| Deprecation::of(attr, src, fix::Scope::new(current_ns, current_imports)))
    };
    // A block's added members are keyed under the block, the owner every
    // added call is recorded with. Its nested enum belongs to the type it
    // extends, under the key `nvs_hir` declares it with
    // (`rule:classes/an-extend-block-adds-members-to-a-type`).
    let (name, attributes, members, cases, target) = match &stmt.kind {
        StmtKind::ClassDecl(d) => (&d.name, &d.attributes, &d.members, &[][..], None),
        StmtKind::InterfaceDecl(d) => (&d.name, &d.attributes, &d.members, &[][..], None),
        StmtKind::EnumDecl(d) => (&d.name, &d.attributes, &d.members, &d.cases[..], None),
        StmtKind::ExtendDecl(d) => {
            let target =
                nvs_hir::resolve_ref(span_text(src, d.target.span), current_ns, current_imports);
            (&d.name, &d.attributes, &d.members, &[][..], Some(target))
        }
        _ => return,
    };
    // The owner's name is built only for a type that declares a deprecation
    // or an enum of its own, so a type with neither builds no name.
    let owner = || QName::join(current_ns, span_text(src, name.span));
    let params = |params: &[Param]| params.iter().map(|p| fix::Param::of(p, src)).collect();
    let mut found = Vec::new();
    if let Some(mut d) = deprecated(attributes) {
        let constructor = members.iter().find_map(|member| match &member.kind {
            ClassMemberKind::Method(m) if span_text(src, m.name) == "constructor" => Some(m),
            _ => None,
        });
        if let Some(constructor) = constructor {
            d.params = params(&constructor.params);
        }
        found.push((Member::Type, d));
    }
    for member in members {
        match &member.kind {
            ClassMemberKind::Property(p) => {
                if let Some(d) = deprecated(&p.attributes) {
                    let name = strip_sigil(span_text(src, p.name)).to_owned();
                    found.push((Member::Property(name), d));
                }
            }
            ClassMemberKind::Const(c) => {
                if let Some(d) = deprecated(&c.attributes) {
                    found.push((Member::Const(span_text(src, c.name).to_owned()), d));
                }
            }
            ClassMemberKind::Method(m) => {
                let method = span_text(src, m.name);
                for param in &m.params {
                    if let Some(d) = deprecated(&param.attributes) {
                        let name = strip_sigil(span_text(src, param.name)).to_owned();
                        found.push((Member::Param(method.to_owned(), name), d));
                    }
                }
                if let Some(mut d) = deprecated(&m.attributes) {
                    d.params = params(&m.params);
                    found.push((Member::Method(method.to_owned()), d));
                }
            }
            // An enum in a class body is a type of its own, under its
            // own key (`rule:enums/class-scoped-enum`).
            ClassMemberKind::Enum(decl) => {
                let enum_owner = target.clone().unwrap_or_else(owner);
                collect_owned_enum(&enum_owner, decl, src, &deprecated, table);
            }
            _ => {}
        }
    }
    for case in cases {
        if let Some(d) = deprecated(&case.attributes) {
            found.push((Member::Case(span_text(src, case.name.span).to_owned()), d));
        }
    }
    if found.is_empty() {
        return;
    }
    let owner = owner();
    for (member, d) in found {
        table.insert(&owner, member, d);
    }
}

/// The deprecations of the enum `decl` that `owner`'s body, or a block that
/// extends `owner`, declares: the enum itself and each case, under the enum's
/// own key (`rule:enums/class-scoped-enum`).
fn collect_owned_enum(
    owner: &QName,
    decl: &nvs_syntax::ast::EnumDecl,
    src: &SourceFile,
    deprecated: &impl Fn(&[AttributeGroup]) -> Option<Deprecation>,
    table: &mut Deprecations,
) {
    let key = QName::member(owner, span_text(src, decl.name.span));
    if let Some(d) = deprecated(&decl.attributes) {
        table.insert(&key, Member::Type, d);
    }
    for case in &decl.cases {
        if let Some(d) = deprecated(&case.attributes) {
            let case = Member::Case(span_text(src, case.name.span).to_owned());
            table.insert(&key, case, d);
        }
    }
}

/// Every `#[Core\Deprecated]` under one class, interface or enum body, held to
/// the nine declarations it attaches to, and each template it writes held to
/// the declaration under it. Asked from
/// [`crate::attributes::check_declaration`]'s walk, which visits every attach
/// site of one declaration, beside [`crate::paths::check_marker_sites`].
pub(crate) fn check_sites(
    decl: Decl,
    groups: &[AttributeGroup],
    members: &[ClassMember],
    cases: &[EnumCase],
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    if decl != Decl::Class {
        report_construct(groups, decl.site(), ctx, env);
    }
    for attr in deprecations(groups, ctx, env) {
        template::check(template::Target::Type(decl, members), attr, ctx, env);
    }
    for member in members {
        match &member.kind {
            ClassMemberKind::Property(p) => {
                report_construct(&p.attributes, "a property", ctx, env);
                for attr in deprecations(&p.attributes, ctx, env) {
                    template::check(template::Target::Property(p), attr, ctx, env);
                }
            }
            ClassMemberKind::Const(c) => {
                report_construct(&c.attributes, "a constant", ctx, env);
                for attr in deprecations(&c.attributes, ctx, env) {
                    template::check(template::Target::Const(c), attr, ctx, env);
                }
            }
            ClassMemberKind::Method(m) => {
                report_construct(&m.attributes, "a method", ctx, env);
                for attr in deprecations(&m.attributes, ctx, env) {
                    template::check(template::Target::Method(m), attr, ctx, env);
                }
                check_params(&m.params, ctx, env);
                for param in &m.params {
                    for attr in deprecations(&param.attributes, ctx, env) {
                        template::check(template::Target::Param(m, param), attr, ctx, env);
                    }
                }
            }
            _ => {}
        }
    }
    for case in cases {
        report_construct(&case.attributes, "an enum case", ctx, env);
        for attr in deprecations(&case.attributes, ctx, env) {
            template::check(template::Target::Case, attr, ctx, env);
        }
    }
}

/// Each `#[Core\Deprecated]` among `groups`.
fn deprecations<'g>(
    groups: &'g [AttributeGroup],
    ctx: &Ctx<'_>,
    env: &Env<'_>,
) -> Vec<&'g Attribute> {
    groups
        .iter()
        .flat_map(|group| &group.attributes)
        .filter(|attr| crate::derive::attribute_is(attr, crate::derive::DEPRECATED, ctx, env))
        .collect()
}

fn check_params(params: &[Param], ctx: &Ctx<'_>, env: &mut Env<'_>) {
    for param in params {
        report_construct(&param.attributes, "a parameter", ctx, env);
    }
}

/// `construct` in each `#[Core\Deprecated]` among `groups`, which sit on
/// `site` — a declaration that is not a class, so no `new` ever names it.
fn report_construct(groups: &[AttributeGroup], site: &str, ctx: &Ctx<'_>, env: &mut Env<'_>) {
    for attr in deprecations(groups, ctx, env) {
        for field in &attr.fields {
            if span_text(env.src, field.name) != CONSTRUCT {
                continue;
            }
            env.diags.report(
                Diagnostic::error(
                    code::E_UNKNOWN_OPTION,
                    format!("`construct` is not an option of `#[Core\\Deprecated]` on {site}"),
                )
                .with_primary(field.span, "only a class takes this option")
                .with_help(
                    "`construct` is the code that replaces `new` for a deprecated class. \
                     Use `replace` here instead",
                ),
            );
        }
    }
}
