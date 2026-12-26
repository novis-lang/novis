//! `rule:security/optional-capability-degrades`
//! 's `Core\Cap::has`, and the one thing about it that is decided while
//! compiling: the name it asks about has to be a capability.
//!
//! The member itself runs, because the operator's grant is the request's and is
//! not known here. What is known here is the namespace's own grant line, and
//! the grant pass ([`judge`]) hands the member that as a prepared word.
//!
//! # Why a misspelling cannot be left to run time
//!
//! `has` answers a `bool`, and a name outside the roster
//! (`rule:security/capability-roster-is-closed`) answers `false` —
//! the only safe answer, since nothing grants a capability that does not exist.
//! But *not granted* is what a correct spelling answers too, on every
//! deployment that did not grant it. So `Core\Cap::has("fs.delete")` is a
//! branch that never runs, on every machine, and there is no state anywhere at
//! run time from which the two could be told apart. That is exactly `E0798`'s
//! argument for checking a written `$member` at an attribute retrieval, and it
//! applies here for the same reason: the wrong answer and the right one are the
//! same value.
//!
//! Only a **written** name is refused. `rule:expressions/intrinsic-constant-arguments`'s rule — nothing is refused
//! for being dynamic — leaves a computed argument to run time, where
//! `nvs_stdlib::cap`'s helper answers `false` for it.
//!
//! # Both spellings come from `nvs-stdlib`
//!
//! Which member this is, and which names are capabilities, are
//! [`nvs_stdlib::cap::is_query`] and [`nvs_stdlib::cap::is_capability`]. The
//! latter reads `nvs_config::capability::Cap` — the same roster a `[grants]`
//! line is read against — so a capability added there is one this refusal
//! accepts in the same edit, and the checker holds no copy of a name. That
//! matters more than usual here: a stale copy would refuse a capability the
//! configuration grants, which is a compile error nobody can work around.
//!
//! # A call holds its namespace's grant line
//!
//! [`reject_ungranted_call`] is `rule:security/authority-is-the-enclosing-namespace`
//! at a call site: a `Core` member that needs a capability compiles only where
//! the namespace enclosing the call has it on its `[grants]` line, or has no
//! line at all (`rule:security/an-unmatched-namespace-holds-the-application`).
//! The namespace is [`Ctx::namespace`], which is lexical, so file-scope code is
//! held like a method body, an anonymous function keeps the namespace it was
//! written in, and a `use` import changes nothing. A method reference is held
//! where it is written, as a call is, so a reference cannot carry a member out
//! of a namespace that may not call it.
//!
//! # The verdict is a pass of its own
//!
//! The body check reads no grant. At each call that needs a capability, each
//! `Core\Cap::has` and `Core\Db::open`, and each `Core\Config::set` or
//! `restore`, it records a
//! [`CapSite`]: the span, the enclosing namespace, and what the verdict
//! reads, such as the capabilities the call needs and the literal path of a
//! read. The sites are part of the file's output and its record. [`judge`]
//! decides them after the fold, on every file of every check, a file whose
//! output came from its record included. So a file's record holds under any
//! `[grants]` table, and an edit to the table checks no body again. A site in
//! the global namespace holds the application's authority under every table,
//! and is decided where it is written.
//!
//! This is the namespace's half of the question. The operator's half, the
//! `nvs.toml` grant and its scope, stays at the door when the call runs
//! (`rule:security/no-runtime-grant`), so a call holds the intersection of the
//! two. Cost: one table lookup per `Core` call site while compiling, and none
//! when the table is empty. Nothing runs on the request path.
//!
//! # An extension is asked like a `Core` class
//!
//! A call to a loaded extension's class needs the capabilities its manifest's
//! `requests` imply, for every method alike
//! ([`crate::ext_lib::implied_capabilities`],
//! `rule:security/extension-grants-are-an-intersection`). A manifest that
//! requests nothing needs no line.
//!
//! The Novis source a third-party `.nvsx` carries is a package. Where no line
//! matches its namespace, [`authority_of`] returns [`Authority::Implied`], an
//! empty line, also where the application has no grant table at all. A
//! built-in component's source keeps the application's authority, because only
//! Novis declares under `Novis\`
//! (`rule:packaging/an-extension-package-carries-two-payloads`). Cost: one
//! compare per loaded third-party extension per lookup while compiling.
//!
//! # An optional capability compiles to a guard
//!
//! A capability the call's package lists under `[capabilities] optional`
//! compiles where its grant line does not list it
//! (`rule:security/optional-capability-degrades`). The grant pass records a
//! [`CapabilityGuard`] at the call instead of reporting it, and `nvs-ir`
//! throws a `RuntimeError` there before the call runs. The grant line is
//! compile-time input and is in the unit's key and in each lowered part's
//! key, so the guard is decided here
//! and the program carries no branch: a granted call has no guard at all, and
//! an ungranted one always throws when it is reached. The package is the one
//! [`crate::package::check`] placed the call's file in, so a file of the
//! application never has a guard.
//!
//! # A package reads its own files with no grant
//!
//! Code in a package's namespace may read the files its package carries and
//! downloads with no `fs.read` on its line
//! (`rule:packaging/a-package-carries-only-its-source-and-what-it-lists`).
//! [`own_file_word`] allows exactly one shape: a member on
//! [`nvs_stdlib::registry::OWN_FILE_READS`], whose first argument is a string
//! literal, whose path canonicalizes to a file inside the package's folder
//! that `vendor/package-files.toml` lists for it
//! ([`nvs_config::package::Package::files`]). A path built at run time, a
//! write, a listing, a file the set does not list and another package's file
//! all still need the grant. `..` and a symlink are resolved before the
//! comparison, so neither leaves the set.
//!
//! The approved call also carries [`PreparedFact::OwnFile`], the
//! [`nvs_config::capability::own_file_word`] of the file, because the
//! operator's `fs.read` scope may leave `vendor/` out. The door resolves the
//! path again when it runs and passes `fs.read` only when the words match, so
//! a run-time path to the same file still meets the scope. The fact is filed
//! whether or not the line lists `fs.read`, since the scope is asked either
//! way. Cost: one `canonicalize` and one hash per such call site in a package
//! while compiling; at run time, one resolution and one hash for a read the
//! scope refuses.

use std::path::{Path, PathBuf};

use nvs_config::Cap;
use nvs_diagnostics::{Diagnostic, Span, code};
use nvs_hir::QName;
use nvs_syntax::ast::{CallArgs, ExprKind, StringPart};

use crate::defaults::ConstArg;
use crate::expr_table::{ArgSlot, CapabilityGuard, ExprInfo, Prepared, PreparedFact};
use crate::ty::Ty;
use crate::{Ctx, Env};

/// Refuses a `Core\Cap::has` whose written capability is not one, and passes
/// everything else through untouched.
///
/// The hook `crate::expr::calls` reaches after the target has resolved, beside
/// the other refusals over a `Core` call's own arguments. Static-only, because
/// the member is: there is no receiver a shape of this could arrive through.
pub(crate) fn reject_unknown_capability(
    owner: &QName,
    member: &str,
    args: &CallArgs,
    env: &mut Env<'_>,
) {
    if !nvs_stdlib::cap::is_query(owner.as_str(), member) {
        return;
    }
    let CallArgs::List(list) = args else {
        return;
    };
    // A `name:` argument still fills the one parameter this member has, so it
    // is read like a positional one; a `...` spread is not a written name at
    // all and falls to the dynamic case below with everything else.
    let Some(arg) = list.iter().find(|arg| !arg.spread) else {
        return;
    };
    let declared = env.interner.intern(Ty::String);
    let Some(ConstArg::Str(name)) = crate::defaults::literal_default(&arg.value, declared, env)
    else {
        return;
    };
    if nvs_stdlib::cap::is_capability(&name) {
        return;
    }
    env.diags.report(
        Diagnostic::error(
            code::E_NOT_A_CAPABILITY,
            format!("`{name}` is not a capability"),
        )
        .with_primary(arg.value.span, "no `nvs.toml` grant can name this")
        .with_help(format!(
            "this call would return `false` on every server. A capability that is not granted \
             also returns `false`, so a misspelled name is found only here. The capabilities are: {}",
            nvs_stdlib::cap::roster()
        )),
    );
}

/// Records the site of a `Core\Config::set` or `restore` for the grant pass,
/// with the verdict on its written name as the application's and as a
/// package's. The pass picks one by the namespace's authority ([`judge`]).
///
/// The application's call carries [`PreparedFact::ApplicationCall`]. A package
/// sets a `[limits]` key alone, lowers it and never raises it, and restores
/// only what a package set
/// (`rule:security/package-authority-is-granted-one-line-at-a-time`). The
/// member cannot see its caller's namespace. So the fact is the word that lets
/// a call act as the application's, and a call without it acts as a
/// package's. A method reference lowers to a thunk that carries no word, so it
/// acts as a package's wherever it was written.
///
/// The written name is judged by [`unsettable`]. Cost: two segment compares
/// per static call named `set` or `restore`, and for a `Core\Config` one, two
/// scans of the settable list and one site while compiling.
pub(crate) fn record_config_set(
    owner: &QName,
    member: &str,
    span: Span,
    args: &CallArgs,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    if !matches!(member, "set" | "restore") || owner.as_str() != "Core\\Config" {
        return;
    }
    let form = config_name(args, env);
    let verdict = |package| {
        form.as_ref()
            .and_then(|form| unsettable(form, member, package))
    };
    let kind = SiteKind::ConfigSet {
        as_application: verdict(false),
        as_package: verdict(true),
    };
    record_site(span, kind, ctx, env);
}

/// Records the site of a call to a member
/// [`nvs_stdlib::cap::takes_application`] names, for the grant pass. The
/// application's call carries [`PreparedFact::ApplicationCall`], and the member
/// throws without it outside `nvs test`. The call of a package still compiles,
/// because the package's own tests make it. A method reference carries no
/// word, so it throws too. Cost: one site per such call while compiling.
pub(crate) fn record_application_call(
    owner: &QName,
    member: &str,
    span: Span,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    if nvs_stdlib::cap::takes_application(owner.as_str(), member) {
        record_site(span, SiteKind::ApplicationOnly, ctx, env);
    }
}

/// The written name of a `Core\Config::set` or `restore`, with its span.
enum NameForm {
    /// A string literal, cooked.
    Literal(String, Span),
    /// A template: each fixed text is `Some`, each hole `None`.
    Template(Vec<Option<String>>, Span),
}

/// The name argument of a `set` or `restore` call, or `None` when it is not
/// written as a literal or a template: a variable, a call, a concatenation, a
/// spread or a heredoc.
fn config_name(args: &CallArgs, env: &mut Env<'_>) -> Option<NameForm> {
    let CallArgs::List(list) = args else {
        return None;
    };
    let src = env.src;
    let arg = list
        .iter()
        .find(|arg| !arg.spread && arg.name.is_some_and(|n| src.span_text(n) == Some("name")))
        .or_else(|| list.first().filter(|arg| !arg.spread && arg.name.is_none()))?;
    if let ExprKind::Interpolated(parts) = &arg.value.kind {
        if src
            .span_text(arg.value.span)
            .unwrap_or_default()
            .starts_with("<<<")
        {
            return None;
        }
        let pieces = parts
            .iter()
            .map(|part| match part {
                StringPart::Text(span) => {
                    Some(nvs_syntax::string_lit::cook_double_quoted_text(src, *span).0)
                }
                StringPart::Expr(_) => None,
            })
            .collect::<Vec<_>>();
        return Some(NameForm::Template(pieces, arg.value.span));
    }
    let declared = env.interner.intern(Ty::String);
    match crate::defaults::literal_default(&arg.value, declared, env) {
        Some(ConstArg::Str(name)) => Some(NameForm::Literal(name, arg.value.span)),
        _ => None,
    }
}

/// The diagnostic of a `set` or `restore` whose written name no request may
/// change, or whose template can fit no such key, in a package's namespace
/// when `package` is set (`rule:config/set-changes-only-listed-keys`).
///
/// `get` is never asked: it reads every key. The keys a request may change are
/// [`nvs_config::settable::SETTABLE`]'s, and in a package's namespace only its
/// `limits.*` rows ([`nvs_config::settable::package_may_change`]), so the
/// checker holds no copy of the list.
///
/// - A string literal no row lists is `E0667`: the call changes nothing on
///   every server.
/// - A template no row fits, whatever its holes contain, is `W1037`. Each hole
///   fits one or more characters that are not a dot, and a template with no
///   dot fits a bare limit name.
fn unsettable(form: &NameForm, member: &str, package: bool) -> Option<Diagnostic> {
    let may_change = |key: &str| {
        if package {
            nvs_config::settable::package_may_change(key)
        } else {
            nvs_config::settable::how(key).is_some()
        }
    };
    let help = || {
        let scope = if package {
            "code in a package may change only the `limits` settings. "
        } else {
            ""
        };
        let these = if package { "The" } else { "the" };
        format!(
            "{scope}{these} settings a program may change are: {}",
            nvs_config::settable::by_block()
        )
    };
    match form {
        NameForm::Template(pieces, span) => {
            if template_fits_a_key(pieces, package) {
                return None;
            }
            Some(
                Diagnostic::warning(
                    code::W_SET_NEVER_FITS,
                    format!("no setting a program may change has a name of this form, so `{member}` changes nothing"),
                )
                .with_primary(*span, "no setting fits this name")
                .with_help(help()),
            )
        }
        NameForm::Literal(name, span) => {
            if may_change(name) {
                return None;
            }
            let label = if package && nvs_config::settable::how(name).is_some() {
                "code in a package may not change this setting"
            } else {
                "only `nvs.toml` sets this"
            };
            Some(
                Diagnostic::error(
                    code::E_NOT_SETTABLE,
                    format!("a program cannot change the setting `{name}`"),
                )
                .with_primary(*span, label)
                .with_help(help()),
            )
        }
    }
}

/// Whether some key a request may change fits the template `pieces`: a fixed
/// text is `Some`, a hole is `None` and fits one or more characters that are
/// not a dot. A template that writes no dot may be a bare limit name, so it is
/// also tried against each `limits.*` key's last segment. `package` keeps the
/// `limits.*` keys alone.
fn template_fits_a_key(pieces: &[Option<String>], package: bool) -> bool {
    let dotted = pieces.iter().flatten().any(|text| text.contains('.'));
    nvs_config::settable::SETTABLE
        .iter()
        .filter(|row| !package || row.key.starts_with("limits."))
        .any(|row| {
            glob_fits(pieces, row.key)
                || (!dotted
                    && row
                        .key
                        .strip_prefix("limits.")
                        .is_some_and(|bare| glob_fits(pieces, bare)))
        })
}

/// Whether `key` is exactly what `pieces` can spell: each `Some` text in turn,
/// and each `None` hole one or more characters that are not a dot.
fn glob_fits(pieces: &[Option<String>], key: &str) -> bool {
    match pieces.split_first() {
        None => key.is_empty(),
        Some((Some(text), rest)) => key
            .strip_prefix(text.as_str())
            .is_some_and(|tail| glob_fits(rest, tail)),
        Some((None, rest)) => {
            let run = key.find('.').unwrap_or(key.len());
            (1..=run).any(|taken| glob_fits(rest, &key[taken..]))
        }
    }
}

/// Records the site of a call to a member [`nvs_stdlib::cap::takes_grants`]
/// names, `Core\Cap::has` or `Core\Db::open`, for the grant pass. The pass files
/// [`PreparedFact::CapGrants`] there: the capabilities its namespace's
/// `[grants]` line lists, or every capability where no line matches. `has`
/// answers `true`, and `open` opens a SQLite file for writing, only for a
/// capability in the word that the operator also granted. A method reference
/// carries no word wherever it was written, so `has` answers `false` and the
/// file opens read-only: both fail closed, as `Core\Config::set`'s does. Cost:
/// one site per such call while compiling.
pub(crate) fn prepare_grants(
    owner: &QName,
    member: &str,
    span: Span,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    if !nvs_stdlib::cap::takes_grants(owner.as_str(), member) {
        return;
    }
    record_site(span, SiteKind::Grants, ctx, env);
}

/// Records the site of a call to `owner::member` that needs a capability, as
/// [`nvs_stdlib::cap::needs`] gives them, for the grant pass. The pass refuses
/// it where the enclosing namespace's `[grants]` line does not list one of
/// them. A namespace with no line, and the global namespace, hold the
/// application's authority and pass.
///
/// A missing capability that the call's package lists as `optional` is not
/// refused: it records a [`CapabilityGuard`], and the call throws when it runs.
/// A missing `fs.read` is not refused for a read of the package's own file
/// ([`own_file_word`]), so the site keeps the path such a read names.
///
/// Each option of the call that needs a capability of its own is a site beside
/// it ([`note_option`]), so a refusal names the option. The guard of an
/// optional one is on the call, which throws when it runs.
///
/// The hook `crate::expr::calls` reaches once a call or a method reference has
/// resolved, on the instance and the static path alike. `args` and `slots` are
/// the call's written arguments and the parameter each fills.
pub(crate) fn reject_ungranted_call(
    owner: &QName,
    member: &str,
    span: Span,
    (args, slots): (&CallArgs, &[ArgSlot]),
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    // The name is borrowed, so a call that needs nothing allocates nothing.
    let class = owner.as_str();
    if !env.capability_options.is_empty() {
        for arg in crate::expr::args::call_list(args) {
            let Some(options) = env.capability_options.get(&arg.value.span).cloned() else {
                continue;
            };
            for (option, cap) in options {
                let what = format!("the option `{option}` of `{class}::{member}`");
                reject_ungranted(&[cap], &what, span, ctx, env);
            }
        }
    }
    // A loaded extension's class has no registry row: its needs are what its
    // manifest requests, for every method alike.
    let needs = nvs_stdlib::cap::needs(class, member)
        .chain(env.signatures.extension_requests(owner).iter().copied())
        .collect::<Vec<_>>();
    if needs.is_empty() {
        return;
    }
    let own_file = own_file_path(class, member, args, slots, env);
    let what = format!("`{class}::{member}`");
    record_site(
        span,
        SiteKind::Needs {
            what,
            needs,
            own_file,
        },
        ctx,
        env,
    );
}

/// Records the site of the construct at `span`, named by `what`, that needs
/// each of `needs`, for the grant pass: `spawn script`, or an option of a call
/// that needs a capability of its own.
pub(crate) fn reject_ungranted(
    needs: &[Cap],
    what: &str,
    span: Span,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    let kind = SiteKind::Needs {
        what: what.to_owned(),
        needs: needs.to_vec(),
        own_file: None,
    };
    record_site(span, kind, ctx, env);
}

/// Records in [`Env::capability_options`] that the bag or the settings at `bag`
/// write `option` with a value that needs a capability of its own
/// ([`nvs_stdlib::registry::OPTION_CAPABILITIES`]). It is called once `value`
/// is typed.
///
/// A value that is not a literal needs the capability, because what it is at
/// run time is not known here. The door asks only the operator's grant, so a
/// namespace that passed such a value would otherwise use the application's
/// authority. An enum case is free only where the case itself is written, so a
/// class constant that contains one needs the capability too.
///
/// Cost: one scan of a seven-row table per written option while compiling.
pub(crate) fn note_option(
    bag: Span,
    option: &crate::ty::CoreShapeField,
    value: &nvs_syntax::ast::Expr,
    env: &mut Env<'_>,
) {
    use nvs_stdlib::registry::{FreeValue, OPTION_CAPABILITIES};
    let Some(&(name, free, cap)) = OPTION_CAPABILITIES
        .iter()
        .find(|(name, ..)| *name == option.name)
    else {
        return;
    };
    let written = &value.unparenthesized().kind;
    let needs = match free {
        FreeValue::Absent => !matches!(written, ExprKind::Null),
        FreeValue::Bool(free) => !matches!(written, ExprKind::Bool(is) if *is == free),
        FreeValue::Case(owner, case) => {
            matches!(env.interner.get(option.ty), Ty::Enum(is, ..) if is.as_str() == owner)
                && !matches!(
                    env.exprs.lookup(value.unparenthesized().span),
                    Some(ExprInfo::EnumCase { enum_, case: found, .. })
                        if enum_.as_str() == owner && found == case
                )
        }
    };
    if !needs {
        return;
    }
    let noted = env.capability_options.entry(bag).or_default();
    // A bag typed twice, such as one in a call whose arguments are inferred
    // again, is noted once.
    if !noted.contains(&(name, cap)) {
        noted.push((name, cap));
    }
}

/// A place in a body whose verdict depends on the namespace grants
/// (`rule:security/grants-are-keyed-on-a-namespace`). The body check records
/// it with no grant in it, and [`judge`] decides it on every start, so a
/// file's check record holds in any `[grants]` table.
///
/// Memory: one site per call that needs a capability outside the global
/// namespace, with its namespace's text and its member's name. It is kept in
/// the file's output and its record, per program and per call site.
#[derive(Clone, Debug)]
pub(crate) struct CapSite {
    span: Span,
    /// The enclosing namespace, its segments joined with `\`. Never empty: a
    /// site in the global namespace is decided where it is written.
    namespace: String,
    /// Whether the namespace is at or under a loaded third-party extension's
    /// own. The extension set is in the record's key.
    extension_source: bool,
    kind: SiteKind,
}

/// What a [`CapSite`] is, with what the pass reads of it.
#[derive(Clone, Debug)]
pub(crate) enum SiteKind {
    /// A call or a construct, named by `what`, that needs each of `needs`.
    /// `own_file` is the absolute path a read on
    /// [`nvs_stdlib::registry::OWN_FILE_READS`] names as a literal.
    Needs {
        what: String,
        needs: Vec<Cap>,
        own_file: Option<String>,
    },
    /// A call that is handed its namespace's capabilities ([`prepare_grants`]).
    Grants,
    /// A `Core\Config::set` or `restore`, with the diagnostic of its written
    /// name as the application's call and as a package's.
    ConfigSet {
        as_application: Option<Diagnostic>,
        as_package: Option<Diagnostic>,
    },
    /// A call to a member only the application may make
    /// ([`record_application_call`]).
    ApplicationOnly,
}

crate::record::codec_struct!(CapSite {
    span,
    namespace,
    extension_source,
    kind,
});
crate::record::codec_enum!(SiteKind {
    0 => Needs { what, needs, own_file },
    1 => Grants,
    2 => ConfigSet { as_application, as_package },
    3 => ApplicationOnly,
});

/// Records `kind` at `span` for the grant pass. A site in the global
/// namespace holds the application's authority under every table, so it is
/// decided here and nothing is recorded.
fn record_site(span: Span, kind: SiteKind, ctx: &Ctx<'_>, env: &mut Env<'_>) {
    let site = CapSite {
        span,
        namespace: ctx.namespace.join("\\"),
        extension_source: false,
        kind,
    };
    if site.namespace.is_empty() {
        apply(
            &site,
            &Authority::Application,
            None,
            None,
            env.exprs,
            env.diags,
        );
        return;
    }
    let extension_source = env.signatures.is_third_party_source(&site.namespace);
    env.cap_sites.push(CapSite {
        extension_source,
        ..site
    });
}

/// The grant pass: decides every site of one file's check under the
/// application's `[grants]` table `grants` and the packages `packages`. It
/// reports `E0658`, and files each guard and each prepared fact the lowering
/// reads into `exprs`, as the body check did when it read the table itself.
///
/// It runs after the fold on every file of every check, a file whose output
/// came from its record included. Cost: one table lookup per site per check,
/// and for a read of a package's own file one `canonicalize` and one hash.
/// Nothing runs on the request path.
pub(crate) fn judge(
    sites: &[CapSite],
    grants: &nvs_config::grants::Grants,
    packages: Option<&crate::package::Packages>,
    exprs: &mut crate::expr_table::ExprTypeTable,
    diags: &mut nvs_diagnostics::Diagnostics,
) {
    for site in sites {
        let authority = match grants.lookup(&site.namespace) {
            Some(line) => Authority::Line(line),
            None if site.extension_source => Authority::Implied,
            None => Authority::Application,
        };
        apply(site, &authority, grants.file(), packages, exprs, diags);
    }
}

/// The grant digest of each of `files`, in order, which its lowered part's key
/// folds: [`nvs_config::grants::Grants::file_digest`] over the namespaces the
/// file declares.
///
/// [`judge`] reads a line only through a site's enclosing namespace, which is
/// lexical, so a file's sites read the lines its `namespace` declarations
/// match and nothing else of the table's lines. A site in the global
/// namespace reads no line. So a file whose digest holds is judged alike, and
/// lowers alike. The digest is known before the check, so a caller that finds
/// the lowered parts before the walk gets the keys the lowering uses. Cost: one
/// pass over the file's top-level statements and one lookup per declared
/// namespace, per lowering.
#[must_use]
pub fn grant_digests(
    files: &[crate::ProgramFile<'_>],
    grants: &nvs_config::grants::Grants,
) -> Vec<[u8; 32]> {
    files
        .iter()
        .map(|file| {
            let mut namespaces = Vec::new();
            declared_namespaces(file.stmts, file.src, &mut namespaces);
            grants.file_digest(namespaces)
        })
        .collect()
}

/// Pushes the name of each `namespace` declaration in `stmts` onto `out`, in
/// order, without its leading `\`. A block's own declarations follow it.
fn declared_namespaces<'s>(
    stmts: &[nvs_syntax::ast::Stmt],
    src: &'s nvs_diagnostics::SourceFile,
    out: &mut Vec<&'s str>,
) {
    for stmt in stmts {
        let nvs_syntax::ast::StmtKind::NamespaceDecl(decl) = &stmt.kind else {
            continue;
        };
        if let Some(name) = &decl.name {
            let text = src.span_text(name.span).unwrap_or_default();
            out.push(text.strip_prefix('\\').unwrap_or(text));
        }
        if let Some(block) = &decl.body {
            declared_namespaces(&block.stmts, src, out);
        }
    }
}

/// Files [`PreparedFact::ApplicationCall`] at `span` where `authority` is the
/// application's, and returns whether it is.
fn prepare_application(
    span: Span,
    authority: &Authority<'_>,
    exprs: &mut crate::expr_table::ExprTypeTable,
) -> bool {
    let application = matches!(authority, Authority::Application);
    if application {
        exprs.record_prepared(
            span,
            Prepared {
                literal: span,
                fact: PreparedFact::ApplicationCall,
            },
        );
    }
    application
}

/// Decides `site` under `authority`. `file` is the `package.toml` the table
/// was read from, which a refusal names.
fn apply(
    site: &CapSite,
    authority: &Authority<'_>,
    file: Option<&Path>,
    packages: Option<&crate::package::Packages>,
    exprs: &mut crate::expr_table::ExprTypeTable,
    diags: &mut nvs_diagnostics::Diagnostics,
) {
    let span = site.span;
    match &site.kind {
        SiteKind::Grants => {
            let held = authority.caps().unwrap_or(Cap::ALL).iter().copied();
            let mask = nvs_stdlib::cap::grants_mask(held);
            exprs.record_prepared(
                span,
                Prepared {
                    literal: span,
                    fact: PreparedFact::CapGrants(mask),
                },
            );
        }
        SiteKind::ConfigSet {
            as_application,
            as_package,
        } => {
            let verdict = if prepare_application(span, authority, exprs) {
                as_application
            } else {
                as_package
            };
            if let Some(diagnostic) = verdict {
                diags.report(diagnostic.clone());
            }
        }
        SiteKind::ApplicationOnly => {
            prepare_application(span, authority, exprs);
        }
        SiteKind::Needs {
            what,
            needs,
            own_file,
        } => {
            let Some(held) = authority.caps() else {
                return;
            };
            let own = own_file
                .as_deref()
                .and_then(|path| own_file_word(path, span, packages));
            if let Some(word) = own {
                exprs.record_prepared(
                    span,
                    Prepared {
                        literal: span,
                        fact: PreparedFact::OwnFile(word),
                    },
                );
            }
            let needs = needs
                .iter()
                .copied()
                .filter(|cap| own.is_none() || *cap != Cap::FsRead)
                .collect::<Vec<_>>();
            let at = Refused {
                what,
                span,
                namespace: &site.namespace,
                authority,
                held,
                file,
            };
            refuse(&needs, &at, packages, exprs, diags);
        }
    }
}

/// Whose authority the code at a call site holds
/// (`rule:security/authority-is-the-enclosing-namespace`).
pub(crate) enum Authority<'g> {
    /// The application's own: the global namespace, a namespace no `[grants]`
    /// line matches, or any namespace where the table is empty
    /// (`rule:security/an-unmatched-namespace-holds-the-application`).
    Application,
    /// The `[grants]` line that matches the enclosing namespace.
    Line(&'g nvs_config::grants::Grant),
    /// An empty line no file writes: the namespace is at or under a loaded
    /// third-party extension's own, and no `[grants]` line matches it
    /// (`rule:packaging/an-extension-package-carries-two-payloads`).
    Implied,
}

impl Authority<'_> {
    /// The capabilities this authority holds by its line: none for an implied
    /// line, and `None` for the application, which holds every one.
    fn caps(&self) -> Option<&[Cap]> {
        match self {
            Self::Application => None,
            Self::Line(line) => Some(line.caps()),
            Self::Implied => Some(&[]),
        }
    }
}

/// A site the grant pass holds to a line: what it is, where, and the line.
struct Refused<'a, 'g> {
    what: &'a str,
    span: Span,
    namespace: &'a str,
    authority: &'a Authority<'g>,
    held: &'a [Cap],
    file: Option<&'a Path>,
}

/// Refuses the construct `at` names where its namespace's line does not list
/// each of `needs`. A missing capability the call's package lists as
/// `optional` records a [`CapabilityGuard`] instead, and the construct throws
/// when it runs.
fn refuse(
    needs: &[Cap],
    at: &Refused<'_, '_>,
    packages: Option<&crate::package::Packages>,
    exprs: &mut crate::expr_table::ExprTypeTable,
    diags: &mut nvs_diagnostics::Diagnostics,
) {
    let Refused {
        what,
        span,
        namespace,
        authority,
        held,
        file,
    } = *at;
    let mut missing: Vec<Cap> = needs
        .iter()
        .copied()
        .filter(|cap| !held.contains(cap))
        .collect();
    if missing.is_empty() {
        return;
    }
    missing.dedup();
    let names = |caps: &[Cap], quote: &str| {
        caps.iter()
            .map(|cap| format!("{quote}{}{quote}", cap.name()))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let file = file.map_or_else(
        || "package.toml".to_owned(),
        |path| path.display().to_string(),
    );
    // A written line is named by its key. An implied one has no key yet, so
    // the text names the line to write.
    let key = match authority {
        Authority::Line(line) => line.key(),
        Authority::Implied | Authority::Application => namespace.to_owned(),
    };
    let optional = packages
        .and_then(|packages| packages.of(span.file))
        .map_or(&[][..], nvs_config::package::Package::optional);
    if missing.iter().all(|cap| optional.contains(cap)) {
        let fix = match authority {
            Authority::Line(_) => format!(
                "Add {} to the line '{key}' in `{file}` to allow it.",
                names(&missing, "\""),
            ),
            Authority::Implied | Authority::Application => format!(
                "Add the line '{key}' = [{}] to `[grants]` in `{file}` to allow it.",
                names(&missing, "\""),
            ),
        };
        exprs.record_capability_guard(
            span,
            CapabilityGuard {
                message: format!(
                    "{what} needs {}. The namespace `{namespace}` does not have it. {fix}",
                    names(&missing, "`"),
                ),
            },
        );
        return;
    }
    missing.retain(|cap| !optional.contains(cap));
    let (note, help) = match authority {
        Authority::Line(_) => (
            format!(
                "this line in `{file}` gives the capabilities of `{namespace}`: '{key}' = [{}]",
                names(held, "\"")
            ),
            format!(
                "add {} to that line if this code should have it",
                names(&missing, "\"")
            ),
        ),
        Authority::Implied | Authority::Application => (
            format!(
                "`{namespace}` is the namespace of an extension's own code. It has no capabilities until a line in `[grants]` names it"
            ),
            format!(
                "add this line to `[grants]` in `{file}` if this code should have it: '{key}' = [{}]",
                names(&missing, "\"")
            ),
        ),
    };
    diags.report(
        Diagnostic::error(
            code::E_CAPABILITY_NOT_GRANTED,
            format!(
                "the namespace `{namespace}` does not have the capability {}",
                names(&missing, "`")
            ),
        )
        .with_primary(span, format!("{what} needs {}", names(&missing, "`")))
        .with_note(note)
        .with_help(help),
    );
}

/// The absolute path the call `class::member` reads, when the member is on
/// [`nvs_stdlib::registry::OWN_FILE_READS`] and the argument that fills its
/// first parameter is a string literal. `None` for every other call.
fn own_file_path(
    class: &str,
    member: &str,
    args: &CallArgs,
    slots: &[ArgSlot],
    env: &Env<'_>,
) -> Option<String> {
    if !nvs_stdlib::registry::OWN_FILE_READS
        .iter()
        .any(|&(owner, name)| owner == class && name == member)
    {
        return None;
    }
    let CallArgs::List(list) = args else {
        return None;
    };
    let arg = list
        .iter()
        .zip(slots)
        .find_map(|(arg, slot)| matches!(slot, ArgSlot::Param(0)).then_some(arg))?;
    let ExprKind::Str(literal) = arg.value.unparenthesized().kind else {
        return None;
    };
    // A relative literal was joined to its file's folder by `crate::paths`; an
    // absolute one is its own text.
    let path = env.exprs.written_path(literal).map_or_else(
        || nvs_syntax::string_lit::cook_string_literal(env.src, literal),
        str::to_owned,
    );
    Path::new(&path).is_absolute().then_some(path)
}

/// The own-file word of a read of `path` at `span` when the read is in a
/// package and `path` is a file of the package's own set, so it needs no
/// `fs.read` grant: its canonical path is inside the package's folder and
/// listed in its set. `None` for every other read.
fn own_file_word(
    path: &str,
    span: Span,
    packages: Option<&crate::package::Packages>,
) -> Option<i64> {
    let package = packages.and_then(|packages| packages.of(span.file))?;
    let path = PathBuf::from(path);
    let listed = nvs_hir::requires::canonicalize(&path)
        .and_then(|real| relative_in(&real, package.dir()))
        .is_some_and(|relative| package.lists(&relative));
    // The word is of the path as the door resolves it, so both sides hash
    // one spelling.
    listed
        .then(|| nvs_config::capability::resolved(&path, &nvs_config::resolve::Disk))
        .flatten()
        .map(|at| nvs_config::capability::own_file_word(&at))
}

/// `path` relative to `dir`, its parts joined with `/`, or `None` when it is
/// not inside `dir` or a part is not UTF-8. Both paths are canonical.
fn relative_in(path: &Path, dir: &Path) -> Option<String> {
    let parts = path
        .strip_prefix(dir)
        .ok()?
        .components()
        .map(|part| part.as_os_str().to_str())
        .collect::<Option<Vec<_>>>()?;
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// [`reject_unsettable_name`]: which `Core\Config::set` and `restore` names
/// compile, which warn, and which are left alone.
#[cfg(test)]
mod config_set_names {
    use nvs_diagnostics::{Code, Diagnostics, SourceMap, code};
    use nvs_hir::resolve_file;
    use nvs_syntax::parse_file;

    use crate::expr_table::ExprTypeTable;
    use crate::ty::TypeInterner;

    /// The diagnostics of `src`, checked under the `[grants]` table `grants`.
    fn check(src: &str, grants: &str) -> Diagnostics {
        let mut map = SourceMap::new();
        let table = nvs_config::grants::Grants::parse(&mut map, "package.toml", grants)
            .expect("the grants table parses");
        let file = map.add("t.nvs", src);
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(file), &mut diags);
        assert!(!diags.has_errors(), "fixture failed to parse: {diags:?}");
        let module = resolve_file(&stmts, map.file(file), &mut diags);
        assert!(!diags.has_errors(), "fixture failed to resolve: {diags:?}");
        crate::check::check_program_loaded(
            &[crate::ProgramFile {
                src: map.file(file),
                stmts: &stmts,
            }],
            &module,
            None,
            nvs_config::regex::Backtracking::Allow,
            &table,
            None,
            &[],
            &mut TypeInterner::new(),
            &mut ExprTypeTable::new(),
            &mut diags,
        );
        diags
    }

    /// How many diagnostics of `src`, checked as the application's, carry `code`.
    fn count(src: &str, code: Code) -> usize {
        check(src, "")
            .iter()
            .filter(|d| d.code == Some(code))
            .count()
    }

    #[test]
    fn a_literal_name_set_cannot_change_does_not_compile() {
        let src = "<?nvs\n\
                   Core\\Config::set('opcache.file_cache_dir', '/tmp');\n\
                   Core\\Config::restore('server.listen');\n\
                   Core\\Config::set(value: '1', name: 'my.own.setting');\n";
        assert_eq!(count(src, code::E_NOT_SETTABLE), 3);

        let listed = "<?nvs\n\
                      Core\\Config::set('memory', '512M');\n\
                      Core\\Config::set('limits.wall_time', '5s');\n\
                      Core\\Config::set('debug.inline', 'false');\n\
                      Core\\Config::restore('http.cors.origins');\n";
        let diags = check(listed, "");
        assert!(!diags.has_errors(), "{diags:?}");
    }

    #[test]
    fn a_template_no_settable_key_fits_warns() {
        let never = "<?nvs\n$k = 'x';\n\
                     Core\\Config::set(\"db.{$k}.driver\", 'mysql');\n\
                     Core\\Config::restore(\"limits.{$k}.extra\");\n";
        assert_eq!(count(never, code::W_SET_NEVER_FITS), 2);

        let fits = "<?nvs\n$k = 'x';\n\
                    Core\\Config::set(\"limits.{$k}\", '1');\n\
                    Core\\Config::set(\"http.{$k}.origins\", '*');\n\
                    Core\\Config::set(\"{$k}\", '1');\n\
                    Core\\Config::restore(\"debug.{$k}\");\n";
        assert_eq!(count(fits, code::W_SET_NEVER_FITS), 0);
    }

    #[test]
    fn a_plain_variable_name_gets_no_diagnostic() {
        let src = "<?nvs\nclass Keys { public static function key(): string { return 'server.listen'; } }\n\
                   $k = 'server.listen';\n\
                   Core\\Config::set($k, '1');\n\
                   Core\\Config::set('server.' . 'listen', '1');\n\
                   Core\\Config::restore(Keys::key());\n\
                   $v = Core\\Config::get('server.listen');\n";
        let diags = check(src, "");
        let named = diags
            .iter()
            .filter(|d| {
                d.code == Some(code::E_NOT_SETTABLE) || d.code == Some(code::W_SET_NEVER_FITS)
            })
            .count();
        assert_eq!(named, 0, "{diags:?}");
    }

    #[test]
    fn a_package_literal_outside_limits_does_not_compile() {
        let grants = "[grants]\n'Acme' = ['net.connect']\n";
        let src = "<?nvs\nnamespace Acme;\n\
                   Core\\Config::set('log.level', 'debug');\n\
                   Core\\Config::set('memory', '64M');\n";
        let diags = check(src, grants);
        let refused = diags
            .iter()
            .filter(|d| d.code == Some(code::E_NOT_SETTABLE))
            .count();
        assert_eq!(refused, 1, "{diags:?}");
    }
}

/// [`judge`]: a file's output records each site with no grant in it, and the
/// pass gives on a reused output the verdict a check that read the table in
/// the body gives.
#[cfg(test)]
mod the_grant_pass {
    use nvs_diagnostics::{Code, Diagnostics, SourceMap, code};
    use nvs_hir::resolve_file;
    use nvs_syntax::parse_file;
    use rustc_hash::FxHashSet;

    use crate::expr_table::ExprTypeTable;
    use crate::ty::TypeInterner;

    /// A `[grants]` table, a file, and how many diagnostics of each code.
    type Case = (&'static str, &'static str, &'static [(Code, usize)]);

    /// Every case: a `[grants]` table, a file, and how many diagnostics of
    /// each code a check of it reports. The counts are the verdicts of the
    /// check that read the table inside each body.
    const CASES: &[Case] = &[
        // A line that does not list the capability refuses the call.
        (
            "[grants]\n'Shop' = []\n",
            "<?nvs\nnamespace Shop;\n$t = Core\\IO::readText('/srv/a.txt');\n",
            &[(code::E_CAPABILITY_NOT_GRANTED, 1)],
        ),
        // A line that lists it passes.
        (
            "[grants]\n'Shop' = ['fs.read']\n",
            "<?nvs\nnamespace Shop;\n$t = Core\\IO::readText('/srv/a.txt');\n",
            &[(code::E_CAPABILITY_NOT_GRANTED, 0)],
        ),
        // A namespace no line matches holds the application's authority.
        (
            "[grants]\n'Shop' = []\n",
            "<?nvs\nnamespace Blog;\n$t = Core\\IO::readText('/srv/a.txt');\n",
            &[(code::E_CAPABILITY_NOT_GRANTED, 0)],
        ),
        // The global namespace too.
        (
            "[grants]\n'Shop' = []\n",
            "<?nvs\n$t = Core\\IO::readText('/srv/a.txt');\n",
            &[(code::E_CAPABILITY_NOT_GRANTED, 0)],
        ),
        // A subtree line holds a namespace below it.
        (
            "[grants]\n'Shop\\*' = ['net.connect']\n",
            "<?nvs\nnamespace Shop\\Cart;\n$t = Core\\IO::readText('/srv/a.txt');\n\
             $h = Core\\Cap::has('fs.read');\n",
            &[(code::E_CAPABILITY_NOT_GRANTED, 1)],
        ),
        // `Core\Cap::has` compiles under every table.
        (
            "[grants]\n'Shop' = ['fs.read']\n",
            "<?nvs\nnamespace Shop;\n$h = Core\\Cap::has('fs.read');\n",
            &[(code::E_CAPABILITY_NOT_GRANTED, 0)],
        ),
        // A package may change a `limits` setting alone.
        (
            "[grants]\n'Shop' = []\n",
            "<?nvs\nnamespace Shop;\nCore\\Config::set('log.level', 'debug');\n\
             Core\\Config::set('memory', '64M');\n",
            &[(code::E_NOT_SETTABLE, 1)],
        ),
        // The application may change both.
        (
            "",
            "<?nvs\nnamespace Shop;\nCore\\Config::set('log.level', 'debug');\n\
             Core\\Config::set('memory', '64M');\n",
            &[(code::E_NOT_SETTABLE, 0)],
        ),
        // A name no request may change is refused for both.
        (
            "[grants]\n'Shop' = []\n",
            "<?nvs\nnamespace Shop;\n$k = 'x';\nCore\\Config::set('server.listen', '1');\n\
             Core\\Config::set(\"db.{$k}.driver\", 'mysql');\n",
            &[(code::E_NOT_SETTABLE, 1), (code::W_SET_NEVER_FITS, 1)],
        ),
    ];

    /// One parsed and resolved file with its table.
    struct Fixture {
        map: SourceMap,
        table: nvs_config::grants::Grants,
        file: nvs_diagnostics::SourceId,
        stmts: Vec<nvs_syntax::ast::Stmt>,
        module: nvs_hir::Module,
    }

    fn fixture(grants: &str, src: &str) -> Fixture {
        let mut map = SourceMap::new();
        let table = nvs_config::grants::Grants::parse(&mut map, "package.toml", grants)
            .expect("the grants table parses");
        let file = map.add("t.nvs", src);
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(file), &mut diags);
        let module = resolve_file(&stmts, map.file(file), &mut diags);
        assert!(!diags.has_errors(), "the fixture resolves: {diags:?}");
        Fixture {
            map,
            table,
            file,
            stmts,
            module,
        }
    }

    /// What a check reports, as text in a fixed order, and the prepared fact
    /// and guard it filed at each of `spans`.
    fn verdict(
        diags: &Diagnostics,
        exprs: &ExprTypeTable,
        spans: &[nvs_diagnostics::Span],
    ) -> Vec<String> {
        let mut out = diags.iter().map(|d| format!("{d:?}")).collect::<Vec<_>>();
        out.sort();
        for span in spans {
            out.push(format!(
                "{:?} {:?}",
                exprs.prepared(*span),
                exprs.capability_guard(*span)
            ));
        }
        out
    }

    /// Checks `fx` whole under its table, the way a check read the table in each body.
    fn whole(fx: &Fixture, spans: &[nvs_diagnostics::Span]) -> Vec<String> {
        let mut diags = Diagnostics::new();
        let mut exprs = ExprTypeTable::new();
        crate::check::check_program_loaded(
            &[crate::ProgramFile {
                src: fx.map.file(fx.file),
                stmts: &fx.stmts,
            }],
            &fx.module,
            None,
            nvs_config::regex::Backtracking::Allow,
            &fx.table,
            None,
            &[],
            &mut TypeInterner::new(),
            &mut exprs,
            &mut diags,
        );
        verdict(&diags, &exprs, spans)
    }

    /// Checks `fx` into `cache` under `table`. The first call walks the file,
    /// and a later one takes the output the cache kept.
    fn partial(
        fx: &Fixture,
        table: &nvs_config::grants::Grants,
        cache: &mut crate::CheckCache,
        interner: &mut TypeInterner,
    ) -> (Diagnostics, ExprTypeTable) {
        let mut diags = Diagnostics::new();
        let mut exprs = ExprTypeTable::new();
        crate::check::check_program_partial(
            &[crate::ProgramFile {
                src: fx.map.file(fx.file),
                stmts: &fx.stmts,
            }],
            &fx.module,
            None,
            nvs_config::regex::Backtracking::Allow,
            table,
            None,
            &[],
            &FxHashSet::default(),
            &FxHashSet::default(),
            cache,
            interner,
            &mut exprs,
            &mut diags,
            None,
        );
        (diags, exprs)
    }

    #[test]
    fn the_grant_pass_gives_the_verdict_the_body_check_gave_on_every_site() {
        for (grants, src, counts) in CASES {
            let fx = fixture(grants, src);
            let mut cache = crate::CheckCache::default();
            let mut interner = TypeInterner::new();
            // The output is walked under no grant, as a record another table wrote.
            let _ = partial(&fx, &nvs_config::grants::EMPTY, &mut cache, &mut interner);
            assert_eq!(cache.walked, 1, "{src}");
            let spans = cache.outputs[&fx.file]
                .cap_sites
                .iter()
                .map(|site| site.span)
                .collect::<Vec<_>>();
            let (diags, exprs) = partial(&fx, &fx.table, &mut cache, &mut interner);
            assert_eq!(cache.walked, 1, "the second check reuses the output: {src}");
            for (code, count) in *counts {
                let found = diags.iter().filter(|d| d.code == Some(*code)).count();
                assert_eq!(found, *count, "{code:?} in {src}: {diags:?}");
            }
            assert_eq!(
                verdict(&diags, &exprs, &spans),
                whole(&fx, &spans),
                "the pass over a reused output gives a whole check's verdict: {src}"
            );
        }
    }

    #[test]
    fn a_checked_files_record_names_no_grant() {
        for (grants, src, _) in CASES {
            let fx = fixture(grants, src);
            let record = |table: &nvs_config::grants::Grants| {
                let mut cache = crate::CheckCache::default();
                cache.set_keep_records(true);
                let _ = partial(&fx, table, &mut cache, &mut TypeInterner::new());
                let (parts, _) = cache
                    .take_kept_record(fx.file)
                    .expect("the walk kept a record");
                format!("{parts:?}")
            };
            assert_eq!(
                record(&fx.table),
                record(&nvs_config::grants::EMPTY),
                "a file's record is the same under any grant table: {src}"
            );
        }
    }
}
