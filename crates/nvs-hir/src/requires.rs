//! `require`'s static resolution.
//!
//! `rule:statements/require-is-the-only-inclusion-construct`
//! keeps `require` as the only same-frame inclusion construct: no isolation
//! at all, so a required file's declarations must be visible to name
//! resolution exactly as if it had been pasted in at the `require` site.
//! [`resolve_program`] is the entry point that makes that happen for a
//! `require` whose path is statically known. A path that is not (a variable,
//! a call, an interpolated string, and the other shapes the paragraph *A
//! statically known path* lists below) is `code::E_REQUIRE_PATH_NOT_STATIC` at
//! the path, and nothing is collected for it. The file graph closes while
//! compiling (`rule:programs/no-runtime-autoload`), so no file could ever be
//! loaded for such a path, and the site could only throw where it is reached.
//! A literal in a file with no on-disk path is the one `require` that reaches
//! `nvs_ir`'s lowering with no target, and that site throws a `RuntimeError`,
//! which is `rule:statements/require-is-the-only-inclusion-construct`'s
//! missing target.
//!
//! The mechanism is the multi-file shape [`crate::resolve::Resolver`],
//! [`crate::hierarchy::HierarchyResolver`], [`crate::members::MemberResolver`]
//! and [`crate::aliases::AliasResolver`] all support — an explicit
//! worklist walks the require graph starting at one entry file: each literal
//! target is resolved relative to the requiring file's own directory,
//! loaded and parsed the first time its canonicalized path is named, fed
//! through every resolver's `collect_*` pass, and then walked for its own
//! `require` statements the same way. Once every reachable file has been
//! collected, the same closing passes `resolve_file` runs for one file
//! (`resolve_imports`, `hierarchy.resolve`, `members.check`, `aliases.resolve`)
//! run once over the whole graph.
//!
//! The walk hands its files back alongside the [`Module`], as a [`Loaded`]
//! per file in entry-first load order. Every phase after name resolution —
//! type-checking, layout, lowering — needs each file's statements again, and
//! this is the only place they were ever parsed, so dropping them here would
//! force the caller to re-read the graph to find out what was in it.
//!
//! The same worklist runs
//! `rule:programs/autoload`'s autoload resolution, as a fixpoint rather than a second pass. Each
//! file's walk harvests more than its `require` targets: its `autoload`
//! declarations too, and every name it uses where a class, interface,
//! enum or `type` alias is meant. When the `require` graph is drained the
//! declarations become an [`crate::autoload::AutoloadMap`] — that module owns
//! the map's own rules — and the first harvested name that is still
//! undeclared and that the map can place is loaded, parsed, checked against
//! `rule:programs/one-declaration-per-autoloaded-file`, and pushed back onto the worklist,
//! where its own requires and names are harvested in turn. The loop ends when
//! no undeclared name resolves to a file nothing has loaded, so a program
//! that never writes an `autoload` pays one empty-map check and nothing else.
//!
//! **The map is fixed the moment it is first consulted.** Every `autoload`
//! declaration found after that — in an autoloaded file, or in a file one of
//! them required — is `code::E_AUTOLOAD_IN_AUTOLOADED_FILE`, because a map
//! that grows as it is consulted is exactly the self-dependence `rule:programs/autoload` forbids,
//! and it is what would make the answer depend on resolution order.
//!
//! A literal path whose spelling differs from the on-disk entry's only in
//! case is `code::E_REQUIRE_PATH_CASE_MISMATCH` — see [`check_path_case`],
//! which is what stops a `require` from compiling on Windows/macOS and then
//! failing on Linux (`rule:programs/path-case`). A literal path that resolves to nothing loadable is
//! `code::E_REQUIRE_TARGET_NOT_FOUND`. A literal path that leads back to a
//! file already on the current chain is `code::E_CIRCULAR_REQUIRE` rather
//! than infinite recursion — the same cycle-to-diagnostic treatment
//! [`crate::hierarchy::detect_cycles`] and [`crate::aliases`] both already
//! give their own kind of cycle. A file reachable by more than one path
//! through the graph (a diamond, not a cycle — `A` requires `B` and `C`,
//! both of which require `D`) is loaded and collected exactly once, keyed by
//! its canonicalized path, so `D`'s declarations don't collide with
//! themselves under `E_DUPLICATE_DECLARATION`.
//!
//! **A file with no on-disk path resolves no relative `require`.** Every other
//! test fixture in this crate is built with [`nvs_diagnostics::SourceMap::add`]
//! rather than [`nvs_diagnostics::SourceMap::load`], so it has no directory to
//! resolve against, and a literal `require` written inside one reports nothing
//! here and throws where it is reached. The path is static, and only the folder
//! is missing. That is inherent to running from a source with no path — a REPL
//! line, `stdin` — rather than a limitation to fix.
//!
//! **The name harvest is an over-approximation, and every AST variant it
//! walks is named.** Each `match` over an `nvs_syntax::ast` enum here — types
//! and type atoms, statements, class members, destructuring elements, `new`
//! targets, member names and expressions — lists every variant that enum
//! declares, so a position holding nothing to harvest says so rather than
//! falling off the end of the walk, and a position that nests a type or an
//! expression is reached. The wildcard arm each of those matches still
//! carries is what `#[non_exhaustive]` requires of a cross-crate `match`, and
//! a variant added to the AST lands there until it is named: that is the one
//! way a name can still be missed. The cost of missing one is a class that
//! fails to autoload (`rule:programs/autoload`), so the direction to widen in
//! is always "harvest more", never "filter harder".
//!
//! **A statically known path is literal text, class constants, and `.` between
//! them.** [`require_path_segments`] cooks a plain `'...'`/`"..."` token into
//! literal text, reads a `Class::CONST` as the constant standing there, and
//! folds a `.` between two halves that are themselves segments, so
//! `require 'lib/' . 'db.nvs';` and `require Paths::LIB . 'db.nvs';` are
//! resolved and bundled exactly as the one-literal spelling is. Everything
//! else is `code::E_REQUIRE_PATH_NOT_STATIC`: a heredoc/nowdoc token, an
//! interpolation, an `as` conversion, a call, a variable.
//!
//! **The constant folder runs ahead of the walk, and sees the files the walk
//! has already read.** A class constant is the only constant Novis has
//! (`rule:classes/no-free-functions-or-constants`), so reading one means
//! resolving a class, and the symbol table that answers that is the one this
//! walk is building — out of files a `require` it has not folded yet may be
//! what loads. So [`collect_consts`] is a pass of its own, over declaration
//! positions alone, filling a [`ConstTable`] from each file the moment the walk
//! reaches it, and each `require` target is folded against that table as it
//! stands rather than in one batch taken up front. **That is the bound, and it
//! is the order a running program would see it in:** a file's own constants are
//! there before any of its own paths are folded, and so are the constants of a
//! file an *earlier* `require` in it loaded, while a constant declared in a
//! file this walk reaches later — or reaches only through an `autoload` probe —
//! makes the path `code::E_REQUIRE_PATH_NOT_STATIC` rather than being chased,
//! and so does a constant nothing declares. The class side of
//! `Class::CONST` is a written name, never `self`, a variable or an expression.
//! Nothing here checks that the class exists or that the constant is visible
//! from the `require`: the checker reports both, against the same expression.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nvs_diagnostics::{Diagnostic, Diagnostics, SourceFile, SourceId, SourceMap, Span, code};
use nvs_syntax::ast::{
    Arg, ArrayItem, AttributeGroup, AutoloadDecl, BinaryOp, Block, CallArgs, ClassMember,
    ClassMemberKind, ClassTarget, ConstMember, DestructureElement, DestructureTarget, Expr,
    ExprKind, FnBody, ImplementsClause, MemberName, MethodMember, Name, NamespaceDecl, NewTarget,
    Param, PropertyHook, PropertyHookBody, Stmt, StmtKind, StringPart, TestOperand, Type, TypeAtom,
    TypeKind,
};
use nvs_syntax::{check_declarations, parse_file};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::aliases::AliasResolver;
use crate::autoload::{self, AutoloadMap, Site};
use crate::hierarchy::{CoreRoster, HierarchyResolver};
use crate::lenders::Lent;
use crate::members::MemberResolver;
use crate::qname::QName;
use crate::resolve::{Module, Resolver};
use crate::symbol::ExtensionClass;
use crate::use_maps::UseMaps;

/// One file pulled into the require graph, with the statements it parsed to.
///
/// [`resolve_program`] keeps these (rather than dropping each after its
/// `collect_*` pass) because [`crate::members::MemberResolver::check`] needs
/// every file's statements again, after every file has been collected — and
/// then hands the whole vector back, because every later phase needs the same
/// set: `nvs-types` type-checks each file's own top-level statements, and
/// `nvs-ir` lowers each file's declarations. The entry file's statements are
/// in here too, which is what makes the vector a complete description of the
/// program rather than "the files the entry pulled in".
///
/// A clone shares the statements, so it copies only the list of `require`
/// edges.
#[derive(Clone, Debug)]
pub struct Loaded {
    /// The file, as [`nvs_diagnostics::SourceMap`] knows it.
    pub id: SourceId,
    /// Its whole parsed body, parsed once and never re-parsed.
    ///
    /// Shared, because an editor keeps one parse of a file across analyses
    /// ([`Parses`]). No pass after the walk changes a file's statements, so
    /// nothing here calls `Arc::make_mut`.
    pub stmts: Arc<Vec<Stmt>>,
    /// Every `require` written *in this file* whose literal path this walk
    /// resolved, as the span of the path expression paired with the file it
    /// named.
    ///
    /// This walk is the only place that edge exists: it joins the base
    /// directory, canonicalizes, and decides whether the target had already
    /// been loaded, so a later phase holding only the literal text would have
    /// to re-derive all three — a second copy of the rule, and one that would
    /// disagree the moment [`check_path_case`] or the cycle check changed.
    /// `nvs-ir` needs exactly this to call a required file's own script frame
    /// at the `require` site, and its span key is
    /// what survives both the `Stmt` move above and the crate boundary.
    ///
    /// A path that is not statically known, that resolves to nothing
    /// loadable, or that closes a cycle contributes no entry, because each is
    /// already a diagnostic. Nor does a literal in a file with no on-disk
    /// path, whose site throws when it is reached. A path
    /// naming a file some *other* file already required does contribute one:
    /// the file is loaded once, and both sites name it.
    pub requires: Vec<(Span, SourceId)>,
}

/// Where the walk gets each file it loads parsed.
///
/// [`parse`](Self::parse) parses `src`, runs `nvs_syntax::check_declarations`
/// over it, and reports what both found into `diags`. A batch compile passes
/// no `Parses`, and the walk then does exactly that itself. An editor passes a
/// cache that returns its earlier parse of a file whose text did not change,
/// and reports that parse's diagnostics again. The statements' spans must name
/// `src`'s own id.
pub trait Parses {
    /// The statements of `src`, with its parse and declaration diagnostics
    /// reported into `diags`.
    fn parse(&mut self, src: &SourceFile, diags: &mut Diagnostics) -> Arc<Vec<Stmt>>;

    /// Each file's part of the class graph, kept from the last walk, so a
    /// part that holds is not resolved again. A cache that keeps none returns
    /// `None`, and the walk resolves every part.
    fn kept_links(&mut self) -> Option<&mut crate::hierarchy::KeptLinks> {
        None
    }

    /// The names earlier walks declared, so a walk that declares one again
    /// takes the same shared text ([`crate::qname::DeclaredNames`]). A cache
    /// that keeps none returns `None`, and every walk makes its own.
    fn declared_names(&mut self) -> Option<&mut crate::qname::DeclaredNames> {
        None
    }
}

/// One file waiting on the walk's stack: its id, its statements, its depth in
/// the load tree and its canonical path.
type Queued = (SourceId, Arc<Vec<Stmt>>, usize, Option<PathBuf>);

/// What a link reads of `name`, the class of the autoloaded file `file`, when
/// its folder has `links` and no `routes`: this program compiles the class, and
/// another program serves its routes (`rule:routing/a-link-reaches-another-module`).
/// `None` for every other folder.
fn read_served_elsewhere(
    features: &autoload::FileFeatures,
    stmts: &[Stmt],
    map: &SourceMap,
    file: SourceId,
    name: &QName,
    path: &Path,
) -> Option<crate::link_targets::LinkTarget> {
    let has = features.of(file);
    (has.has(autoload::Feature::Links) && !has.has(autoload::Feature::Routes))
        .then(|| crate::link_targets::read(stmts, map.file(file), name, file, path.to_path_buf()))
}

/// `src` parsed through `parses`, or parsed and checked here when the caller
/// handed in none.
fn parse_fresh(
    parses: &mut Option<&mut dyn Parses>,
    src: &SourceFile,
    diags: &mut Diagnostics,
) -> Arc<Vec<Stmt>> {
    if let Some(parses) = parses {
        return parses.parse(src, diags);
    }
    let stmts = parse_file(src, diags);
    check_declarations(&stmts, src, diags);
    Arc::new(stmts)
}

/// Resolves the `require` graph reachable from one entry file into a single
/// [`Module`], the same way [`crate::resolve::resolve_file`] resolves one
/// self-contained file — see the module docs for the mechanism.
///
/// `entry_stmts` is consumed rather than borrowed, matching every file
/// discovered by a `require` along the way: this function owns every file's
/// statements for as long as the graph walk needs them, since a later file
/// can't be loaded while an earlier one's `&SourceFile` is still borrowed
/// from `map`. They come back out in the [`Loaded`] vector, because the
/// caller's next phase needs them and nothing else in the pipeline is willing
/// to re-parse a file this one already read.
///
/// **The order is the entry file first, then load order** — the order the
/// walk finished collecting each file, which is a deterministic function of
/// the graph and each file's own `require` order. A caller that must run a
/// per-file phase in a stable sequence (a diagnostic's file order, a codegen
/// unit's) can take this vector as given rather than sorting it. `rule:programs/no-runtime-autoload`'s
/// program id is the strictest reader of that contract: it hashes each file's
/// content digest in this order, so a walk that returned the same files in
/// another one would rename a program nobody had edited.
///
/// The third element is the [`AutoloadMap`] the walk consulted, handed back
/// rather than dropped so `nvs check --autoload-map` can print it (`rule:programs/autoload`). It is complete for any program that reached the first probe — which
/// is every program, since the walk consults the map once the `require` graph
/// drains, whether or not a name is still waiting on it.
///
/// `core` is which names the `Core` namespace declares — a question no
/// [`crate::SymbolTable`] can answer, because no source file may declare one.
/// A caller holding the stdlib passes [`CoreRoster::Names`] and a link naming
/// something outside it is refused; one with no stdlib in hand passes
/// [`CoreRoster::Trusted`].
#[must_use]
pub fn resolve_program(
    entry_id: SourceId,
    entry_stmts: Vec<Stmt>,
    map: &mut SourceMap,
    core: CoreRoster<'_>,
    diags: &mut Diagnostics,
) -> (Module, Vec<Loaded>, AutoloadMap) {
    walk(
        entry_id,
        Arc::new(entry_stmts),
        map,
        core,
        diags,
        Asked::default(),
        &[],
        &Lent::default(),
        &[],
        None,
        Reach::Program,
        None,
    )
}

/// [`resolve_program`] with `rule:tooling/strict-docs`'s lint in front of it —
/// the same walk, reporting a public member with no doc comment as it goes.
///
/// `asked` is what the caller asks of the walk beyond the program ([`Asked`]):
/// `rule:tooling/strict-docs`'s lint and a scan no call in the program names.
///
/// `borrowed` is what [`resolve_program_borrowing`] takes, and `nvs check`
/// passes it when the file it checks is one a program autoloads or requires
/// ([`crate::lenders`]). It is empty for a file a program starts from.
///
/// `lent` is the other files of a plain file's test folder, by the names they
/// declare ([`Lent`]). A name the file's own declarations and its map leave
/// undeclared loads the file of `lent` that declares it. It is empty for every
/// file but a plain one `nvs check` or the editor analyses.
///
/// `extensions` is the configuration's loaded extension set, declared ahead of
/// the entry the way [`crate::resolve_file_with_extensions`] declares it, so a
/// reference to one of its classes resolves like a class a file declares
/// (`rule:packaging/extension-calls-are-statically-typed`).
///
/// `parses` is where every file after the entry is parsed. `nvs check` passes
/// `None`, and an editor passes its cache ([`Parses`]).
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "one parameter per question the walk's callers answer differently; a struct would be a second spelling of `walk`'s own list"
)]
pub fn resolve_program_linted(
    entry_id: SourceId,
    entry_stmts: impl Into<Arc<Vec<Stmt>>>,
    map: &mut SourceMap,
    core: CoreRoster<'_>,
    diags: &mut Diagnostics,
    asked: Asked,
    borrowed: &[Site],
    lent: &Lent,
    extensions: &[ExtensionClass],
    parses: Option<&mut dyn Parses>,
) -> (Module, Vec<Loaded>, AutoloadMap) {
    walk(
        entry_id,
        entry_stmts.into(),
        map,
        core,
        diags,
        asked,
        borrowed,
        lent,
        extensions,
        parses,
        Reach::Program,
        None,
    )
}

/// The files the walk read and each file's [`WalkShape`], by id. A file that
/// declares an `autoload` has no shape, so it is not here.
pub type Shapes = FxHashMap<SourceId, WalkShape>;

/// [`resolve_program_linted`], which also gives each file's [`WalkShape`] from
/// the walk's own pass over it. A kept resolution keeps the shapes
/// ([`crate::KeptWalk`]). **Cost:** one name per class reference, one path per
/// `require` and each foldable constant, per file.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "the parameters of `resolve_program_linted`, which it passes on"
)]
pub fn resolve_program_kept(
    entry_id: SourceId,
    entry_stmts: impl Into<Arc<Vec<Stmt>>>,
    map: &mut SourceMap,
    core: CoreRoster<'_>,
    diags: &mut Diagnostics,
    asked: Asked,
    borrowed: &[Site],
    lent: &Lent,
    extensions: &[ExtensionClass],
    parses: Option<&mut dyn Parses>,
) -> (Module, Vec<Loaded>, AutoloadMap, Shapes) {
    let mut shapes = Shapes::default();
    let (module, loaded, autoload) = walk(
        entry_id,
        entry_stmts.into(),
        map,
        core,
        diags,
        asked,
        borrowed,
        lent,
        extensions,
        parses,
        Reach::Program,
        Some(&mut shapes),
    );
    (module, loaded, autoload, shapes)
}

/// [`resolve_program`] for an entry that is not where its program starts —
/// the same walk, with `borrowed` behind whatever `autoload` the entry's own
/// `require` chain writes.
///
/// An editor analyses the file that is open, and a file a program autoloads
/// can never carry the map that reached it: `rule:programs/autoload` makes an
/// `autoload` inside one an error. `borrowed` is that program's declarations,
/// each still resolving against the directory of the file that wrote it, so
/// the open file's names land on the files the real build lands them on.
/// [`AutoloadMap::build_borrowing`] is what keeps a borrowed site from
/// reporting anything. [`crate::lenders`] says which program lends, and
/// [`resolve_program_linted`] takes the same input for `nvs check`, and
/// `parses` is its argument too.
#[must_use]
pub fn resolve_program_borrowing(
    entry_id: SourceId,
    entry_stmts: impl Into<Arc<Vec<Stmt>>>,
    map: &mut SourceMap,
    core: CoreRoster<'_>,
    diags: &mut Diagnostics,
    borrowed: &[Site],
    parses: Option<&mut dyn Parses>,
) -> (Module, Vec<Loaded>, AutoloadMap) {
    walk(
        entry_id,
        entry_stmts.into(),
        map,
        core,
        diags,
        Asked::default(),
        borrowed,
        &Lent::default(),
        &[],
        parses,
        Reach::Program,
        None,
    )
}

/// The `require` chain of the program `entry_id` starts, and the `autoload`
/// map it declares, with no file the map places loaded. A lender's walk reads
/// this ([`crate::lenders::Lender::walk`]).
///
/// The map is whole once the chain is collected: a declaration in an
/// autoloaded file, or in a file one of them requires, is an error and joins
/// no map (`rule:programs/autoload`). So the map is the program's, and only
/// the chain's files are loaded. Names the chain uses and the map places stay
/// unresolved in the module, and the caller drops those diagnostics.
#[must_use]
pub(crate) fn resolve_chain(
    entry_id: SourceId,
    entry_stmts: Arc<Vec<Stmt>>,
    map: &mut SourceMap,
    diags: &mut Diagnostics,
    parses: Option<&mut dyn Parses>,
) -> (Module, Vec<Loaded>, AutoloadMap) {
    walk(
        entry_id,
        entry_stmts,
        map,
        CoreRoster::Trusted,
        diags,
        Asked::default(),
        &[],
        &Lent::default(),
        &[],
        parses,
        Reach::Chain,
        None,
    )
}

/// How far a walk loads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// Every file the program reaches: the `require` chain, then each file
    /// the `autoload` map places for a name the program uses.
    Program,
    /// The `require` chain alone, which is where the map comes from.
    Chain,
}

/// What a caller asks of the walk beyond resolving the program, for
/// [`resolve_program_linted`]. The default asks nothing more.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    /// `rule:tooling/strict-docs`'s lint: a public member with no doc comment
    /// is reported. Only `nvs check --strict-docs` asks. It reaches every file
    /// the walk loaded, not the entry point alone, since the program is what a
    /// package publishes.
    pub strict_docs: bool,
    /// The discovery scan (`rule:programs/autoload`), whether or not a call in the
    /// program asks for it. `nvs test` asks, because the tests it runs are the
    /// `#[Test]` methods of the folders with `tests`, and no call in the
    /// program names them. It costs the program the directory listing.
    pub scan: bool,
}

/// The walk behind every `resolve_program` entry point.
#[expect(
    clippy::too_many_arguments,
    reason = "one parameter per question the entry points answer differently"
)]
fn walk(
    entry_id: SourceId,
    entry_stmts: Arc<Vec<Stmt>>,
    map: &mut SourceMap,
    core: CoreRoster<'_>,
    diags: &mut Diagnostics,
    asked: Asked,
    borrowed: &[Site],
    lent: &Lent,
    extensions: &[ExtensionClass],
    mut parses: Option<&mut dyn Parses>,
    reach: Reach,
    mut shapes: Option<&mut Shapes>,
) -> (Module, Vec<Loaded>, AutoloadMap) {
    let mut resolver = Resolver::new();
    if let Some(names) = parses.as_mut().and_then(|parses| parses.declared_names()) {
        resolver.lend_names(std::mem::take(names));
    }
    resolver.declare_extensions(extensions);
    let mut hierarchy = HierarchyResolver::new(core);
    let mut members = MemberResolver::with_core(core);
    for class in extensions {
        members.declare_extension(class);
    }
    let mut aliases = AliasResolver::new();

    let mut loaded: Vec<Loaded> = Vec::new();
    let mut done: FxHashSet<PathBuf> = FxHashSet::default();
    let entry_path: Option<PathBuf> = canonical_path(map.file(entry_id));
    // `done` answers "has this path been walked"; `by_path` answers "as which
    // file", which is what a `require` naming an already-loaded path needs to
    // record its own edge. They are two maps rather than one because a path
    // can be marked done and then fail to load, and an entry with no id is
    // exactly what such a `require` must not be handed.
    let mut by_path: FxHashMap<PathBuf, SourceId> = FxHashMap::default();
    // The features of each file loaded out of an `autoload` folder. A file a
    // `require` names, and the entry, are never here, so they have every one.
    let mut features = crate::autoload::FileFeatures::default();
    // The entry's path, where another program's lines are borrowed: the map
    // gives it its folder's `routePath` once it is built.
    let mut lent_entry = if borrowed.is_empty() {
        None
    } else {
        entry_path.clone()
    };
    if let Some(path) = &entry_path {
        done.insert(path.clone());
        by_path.insert(path.clone(), entry_id);
    }
    // The constant folder's table: every foldable constant the files walked so
    // far declare, which is what a `require` path naming one is resolved
    // against. Keyed by declaring class, because
    // `rule:classes/no-free-functions-or-constants` leaves a class constant as
    // the only constant a path can name.
    let mut consts = ConstTable::default();

    // Each file on `work` carries its depth in the load tree and its own
    // canonical path, rather than a copy of the chain that loaded it. `work` is
    // a stack, so a file's whole subtree is walked before anything pushed
    // beneath it: when a file at depth `d` is popped, `chain`'s first `d`
    // entries are exactly its ancestors, and truncating to `d` is all it takes
    // to make that true. `on_chain` is the same paths as a set, so a cycle
    // check costs one probe however deep the chain is. A root — the entry, a
    // scanned or an autoloaded file — is depth 0 and starts a chain of its own.
    let mut work: Vec<Queued> = vec![(entry_id, entry_stmts, 0, entry_path)];
    let mut chain: Vec<Option<PathBuf>> = Vec::new();
    let mut on_chain: FxHashSet<PathBuf> = FxHashSet::default();

    // `rule:programs/no-runtime-autoload`'s accumulators: every `autoload` declaration the
    // bootstrap chain wrote, every name that might need one, and the names
    // already probed, so a miss costs one probe rather than one per mention.
    let mut sites: Vec<Site> = Vec::new();
    let mut wanted: Vec<(QName, Span)> = Vec::new();
    // `rule:programs/classes`'s opt-in: the first call site that asks for the
    // scan seen, such as `Core\Program::classes<T>()`, and `None` once the scan it asked for has run. A program writing no
    // such call leaves it `None` for the whole walk and never lists a
    // directory, unless the caller asked for the scan, which starts at the
    // entry.
    let mut scan: Option<Span> = asked.scan.then(|| Span::at(entry_id, 0));
    let mut probed: FxHashSet<QName> = FxHashSet::default();
    // Every name the walk built for a class nothing had declared yet, by its
    // text, so a class named in many files is built once (`Harvest::built`).
    let mut built: FxHashSet<QName> = FxHashSet::default();
    let mut autoload_map: Option<AutoloadMap> = None;
    // The classes a link names in a folder with `links` and no `code`, each read for
    // its routes and never queued (`crate::link_targets`).
    let mut link_targets = crate::link_targets::LinkTargets::default();
    let mut carried = carried_source(extensions);
    let components = component_namespaces(extensions);

    'walk: loop {
        while let Some((id, stmts, depth, path)) = work.pop() {
            debug_assert!(depth <= chain.len(), "a file is popped below its parent");
            for left in chain.drain(depth..).flatten() {
                on_chain.remove(&left);
            }
            if let Some(path) = &path {
                on_chain.insert(path.clone());
            }
            chain.push(path);
            {
                let src = map.file(id);
                resolver.collect_declarations(&stmts, src, diags);
                // The `use` maps the resolver just built, read by every pass below.
                let uses = resolver.module().use_maps(src, &stmts);
                let symbols = Some(&resolver.module().symbols);
                hierarchy.collect_links_with(&stmts, src, &uses, symbols);
                members.collect_members_with(&stmts, src, &uses, symbols);
                aliases.collect_aliases_with(&stmts, src, &uses);
                // Before this file's own `require` paths are folded below, so
                // a constant it declares is one of them however far down the
                // file it is written.
                collect_consts(&stmts, src, &uses, &mut consts);
            }

            let uses = resolver.module().use_maps(map.file(id), &stmts);
            let mut harvest = Harvest {
                symbols: Some(&resolver.module().symbols),
                uses: Some(&uses),
                built: std::mem::take(&mut built),
                ..Harvest::default()
            };
            find_in_file(&stmts, map.file(id), &mut harvest);
            built = std::mem::take(&mut harvest.built);
            if let Some(shapes) = shapes.as_deref_mut()
                && harvest.autoloads.is_empty()
            {
                let mut own = ConstTable::default();
                collect_consts(&stmts, map.file(id), &uses, &mut own);
                shapes.insert(id, WalkShape::of(&harvest, own));
            }
            for (name, _) in &harvest.names {
                record_component(name, &components);
            }
            wanted.append(&mut harvest.names);
            scan = scan.or_else(|| harvest.scans.first().copied());
            let targets = std::mem::take(&mut harvest.requires);
            for span in std::mem::take(&mut harvest.dynamic) {
                report_not_static(span, diags);
            }
            let base_dir = map
                .file(id)
                .path()
                .and_then(|p| p.parent().map(Path::to_path_buf));

            let mut file_requires: Vec<(Span, SourceId)> = Vec::new();
            if let Some(base_dir) = base_dir {
                let file_sites: Vec<Site> = harvest
                    .autoloads
                    .into_iter()
                    .map(|site| Site {
                        base_dir: base_dir.clone(),
                        ..site
                    })
                    .collect();
                // The map is fixed the moment it is first consulted. A
                // declaration found after that is one the map's own answer led
                // to, which is the self-dependence `rule:programs/autoload`
                // exists to stop — so the
                // rule reaches the whole autoloaded sub-graph, not only the
                // autoloaded file itself.
                if autoload_map.is_some() {
                    autoload::reject_declarations(&file_sites, diags);
                } else {
                    sites.extend(file_sites);
                }

                // Canonicalized once per file rather than once per `require`, so
                // `check_path_case` can line its simulated walk up positionally
                // against each target's own canonical path. An entry file named
                // on the command line as `tests/main.nvs` has a relative,
                // as-typed parent; every other file in the graph was already
                // loaded by its canonical path. Resolved at the first target
                // that resolves, so a file that requires nothing resolves no
                // directory.
                let mut canonical_base: Option<Option<PathBuf>> = None;
                for (segments, span) in targets {
                    // Folded one target at a time rather than all of them
                    // before the loop: a constant declared in the file a
                    // previous target loaded is in the table by now. A
                    // constant nothing walked so far declares makes the path
                    // not statically known.
                    let Some(literal) = resolve_segments(&segments, &consts) else {
                        report_not_static(span, diags);
                        continue;
                    };
                    let target = base_dir.join(&literal);
                    let Some(canonical) = canonicalize(&target) else {
                        map.note_missing(&target);
                        diags.report(
                            Diagnostic::error(
                                code::E_REQUIRE_TARGET_NOT_FOUND,
                                format!("`{}` cannot be loaded", target.display()),
                            )
                            .with_primary(span, "no file found at this path"),
                        );
                        continue;
                    };
                    map.note_link(&target, &canonical);
                    if let Some(base) =
                        canonical_base.get_or_insert_with(|| canonicalize(&base_dir))
                    {
                        check_path_case(base, &literal, &canonical, span, diags);
                    }
                    if on_chain.contains(&canonical) {
                        let mut names: Vec<String> = chain
                            .iter()
                            .flatten()
                            .map(|p| p.display().to_string())
                            .collect();
                        names.push(canonical.display().to_string());
                        diags.report(
                            Diagnostic::error(
                                code::E_CIRCULAR_REQUIRE,
                                format!("circular require: {}", names.join(" -> ")),
                            )
                            .with_primary(span, "part of this cycle"),
                        );
                        continue;
                    }
                    if done.contains(&canonical) {
                        // Loaded once, named twice: the second site still owns
                        // an edge to it, because it is still a `require` that
                        // runs that file's frame.
                        if let Some(&already) = by_path.get(&canonical) {
                            file_requires.push((span, already));
                            features.named_directly(already);
                        }
                        continue;
                    }
                    done.insert(canonical.clone());
                    let Ok(new_id) = map.load_keyed(&canonical) else {
                        diags.report(
                            Diagnostic::error(
                                code::E_REQUIRE_TARGET_NOT_FOUND,
                                format!("`{}` cannot be loaded", canonical.display()),
                            )
                            .with_primary(span, "not valid UTF-8, or too large to load"),
                        );
                        continue;
                    };
                    by_path.insert(canonical.clone(), new_id);
                    file_requires.push((span, new_id));
                    let new_stmts = parse_fresh(&mut parses, map.file(new_id), diags);
                    // Read here rather than when this file is popped off
                    // `work`, so the next target of the file being walked can
                    // name a constant this one just loaded.
                    let src = map.file(new_id);
                    collect_consts(&new_stmts, src, &UseMaps::of(&new_stmts, src), &mut consts);
                    work.push((new_id, new_stmts, depth + 1, Some(canonical)));
                }
            }

            nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Loaded);
            loaded.push(Loaded {
                id,
                stmts,
                requires: file_requires,
            });
        }

        // Every file the `require` chain can reach is collected, so the map is
        // complete and this is the first moment it can be consulted.
        let built = autoload_map
            .get_or_insert_with(|| AutoloadMap::build_borrowing(&sites, borrowed, diags));
        // An entry another program autoloads takes its folder's `routePath`
        // from that program's lines, as it would if that program loaded it.
        if let Some(path) = lent_entry.take() {
            features.lent_entry(entry_id, built, &path);
        }
        if reach == Reach::Chain || (built.is_empty() && carried.is_empty() && lent.is_empty()) {
            break;
        }

        // The discovery scan (`rule:programs/autoload`): for a program that asked
        // for it — `Core\Program::classes<T>()`
        // or an `rule:routing/table-is-opt-in` router link — every
        // name the roots declare becomes a file to load, whether or not
        // anything mentions it — the one place resolution is not lazy. It
        // runs once, after the `require` chain has drained, because that is
        // when the map is complete; the files it queues are drained by the
        // loop above on the next turn, and any `autoload` they write is
        // refused the same way an autoloaded file's is.
        //
        // Each file arrives under the name `AutoloadMap::resolve` would have
        // found it by, so `check_file_shape` holds a scanned file to exactly
        // the rule a probed one already answers to. The scan records every
        // directory it listed, for the reason the resolve below records what it
        // probed: a module added to one of them changes the program.
        if let Some(site) = scan.take() {
            for (name, path) in built.enumerate_recording() {
                if !done.insert(path.clone()) {
                    continue;
                }
                let Ok(new_id) = map.load_keyed(&path) else {
                    continue;
                };
                by_path.insert(path.clone(), new_id);
                features.set(new_id, built, &path);
                let new_stmts = parse_fresh(&mut parses, map.file(new_id), diags);
                autoload::check_file_shape(&new_stmts, map.file(new_id), &name, site, diags);
                if let Some(target) =
                    read_served_elsewhere(&features, &new_stmts, map, new_id, &name, &path)
                {
                    link_targets.insert_served_elsewhere(name, target);
                }
                work.push((new_id, new_stmts, 0, Some(path)));
            }
            continue;
        }

        let mut next: Option<(QName, Span, PathBuf)> = None;
        while let Some((name, span)) = wanted.pop() {
            if resolver.module().symbols.contains(&name) || !probed.insert(name.clone()) {
                continue;
            }
            // `rule:packaging/autoload-probes-fold-into-the-cache-key` keys a unit on the whole probe trace,
            // misses included, so that adding a file which *shadows* one already
            // resolved invalidates it. Resolving through `resolve_recording`
            // rather than `resolve` is what keeps that trace: it rides back out
            // inside the `AutoloadMap`, which is where the key reads it from.
            // A loaded extension's source answers ahead of every root: it is
            // pinned with the component, so no line a program writes moves it.
            if let Some((display, text)) = carried.remove(&name) {
                let new_id = map.add(display, &*text);
                let new_stmts = parse_fresh(&mut parses, map.file(new_id), diags);
                autoload::check_file_shape(&new_stmts, map.file(new_id), &name, span, diags);
                work.push((new_id, new_stmts, 0, None));
                continue 'walk;
            }
            if let Some(path) = built.resolve_recording(&name) {
                next = Some((name, span, path));
                break;
            }
            // A name the map leaves undeclared may be one another plain file of
            // the test folder declares. That file is a root of its own, and its
            // shape is not an autoloaded file's: it may declare several classes.
            if let Some(path) = lent.file_of(&name)
                && done.insert(path.to_path_buf())
                && let Ok(new_id) = map.load_keyed(path)
            {
                by_path.insert(path.to_path_buf(), new_id);
                let new_stmts = parse_fresh(&mut parses, map.file(new_id), diags);
                let src = map.file(new_id);
                collect_consts(&new_stmts, src, &UseMaps::of(&new_stmts, src), &mut consts);
                work.push((new_id, new_stmts, 0, Some(path.to_path_buf())));
                continue 'walk;
            }
            // A name no ordinary root places may be one a links root does.
            // Its file is loaded into the map, so its text joins the unit's
            // revalidation set, and read for its routes. It never joins
            // `work`, so nothing in it is collected or compiled.
            if let Some(path) = built.resolve_link_recording(&name) {
                let new_id = match by_path.get(&path) {
                    Some(&id) => Some(id),
                    None => map.load_keyed(&path).ok(),
                };
                let Some(new_id) = new_id else {
                    continue;
                };
                let new_stmts = parse_fresh(&mut parses, map.file(new_id), diags);
                let target =
                    crate::link_targets::read(&new_stmts, map.file(new_id), &name, new_id, path);
                link_targets.insert(name, target);
            }
        }
        let Some((name, span, path)) = next else {
            break;
        };
        if !done.insert(path.clone()) {
            continue;
        }
        // An entry that canonicalized but will not load is not valid UTF-8; the
        // name then stays undeclared and the checker reports it as any other
        // unknown class, which is a better place to say so than here.
        let Ok(new_id) = map.load_keyed(&path) else {
            continue;
        };
        // An autoloaded file is reachable by a written `require` too, and such
        // a site owns the same edge a first-loading one does.
        by_path.insert(path.clone(), new_id);
        features.set(new_id, built, &path);
        let new_stmts = parse_fresh(&mut parses, map.file(new_id), diags);
        autoload::check_file_shape(&new_stmts, map.file(new_id), &name, span, diags);
        if let Some(target) =
            read_served_elsewhere(&features, &new_stmts, map, new_id, &name, &path)
        {
            link_targets.insert_served_elsewhere(name, target);
        }
        work.push((new_id, new_stmts, 0, Some(path)));
    }

    resolver.resolve_imports_linking(core, &link_targets, diags);
    if let Some(names) = resolver.take_names()
        && let Some(kept) = parses.as_mut().and_then(|parses| parses.declared_names())
    {
        *kept = names;
    }
    let mut module = resolver.into_module();
    // Only the language server passes a parse cache, and only it reads what
    // each file used (`crate::uses`).
    let (mut uses, mut doc_targets) = if parses.is_some() {
        (
            crate::uses::FileUses::recording(),
            crate::doc_targets::DocTargets::recording(),
        )
    } else {
        (
            crate::uses::FileUses::off(),
            crate::doc_targets::DocTargets::off(),
        )
    };
    let kept = parses.as_mut().and_then(|parses| parses.kept_links());
    module.graph = hierarchy.resolve_kept(&module.symbols, diags, &mut uses, kept);

    members.link_to(&link_targets);
    for file in &loaded {
        members.check_recording(
            &file.stmts,
            map.file(file.id),
            (
                &module.symbols,
                &module.graph,
                &module.use_maps(map.file(file.id), &file.stmts),
            ),
            asked.strict_docs,
            (uses.at(file.id), &mut doc_targets),
            diags,
        );
    }
    module.uses = uses;
    module.doc_targets = doc_targets;
    module.features = features;
    module.members = members.into_table();
    module.aliases = aliases.resolve(diags);
    link_targets.mark_links_only(diags);
    module.link_targets = link_targets;

    (module, loaded, autoload_map.unwrap_or_default())
}

/// The source files `extensions` carry, keyed by the name each declares: the
/// extension's namespace, then the path's directories, then its file name
/// without `.nvs`. The value is the name a diagnostic prints, the class and
/// the path, and the text, shared with the class and copied only into the
/// source map of a file that is loaded.
fn carried_source(
    extensions: &[ExtensionClass],
) -> FxHashMap<QName, (String, std::sync::Arc<str>)> {
    let mut carried = FxHashMap::default();
    for class in extensions {
        let namespace = class.name.namespace();
        for file in &class.source {
            let Some(stem) = file.path.strip_suffix(".nvs") else {
                continue;
            };
            let mut name = String::with_capacity(namespace.len() + 1 + stem.len());
            if !namespace.is_empty() {
                name.push_str(namespace);
                name.push('\\');
            }
            name.extend(stem.chars().map(|c| if c == '/' { '\\' } else { c }));
            carried.insert(
                QName::parse(&name),
                (format!("{}:{}", class.name, file.path), file.text.clone()),
            );
        }
    }
    carried
}

/// The namespace of each class a built-in component declares, with that
/// component's name: the class's name minus its last segment.
fn component_namespaces(extensions: &[ExtensionClass]) -> Vec<(&str, &str)> {
    extensions
        .iter()
        .filter_map(|class| {
            let component = class.component.as_deref()?;
            Some((class.name.namespace(), component))
        })
        .collect()
}

/// Records the built-in component whose namespace `name` is under, found or
/// not: a name its source does not declare today is one a change to that
/// source can declare.
fn record_component(name: &QName, components: &[(&str, &str)]) {
    if !nvs_footprint::enabled() {
        return;
    }
    for (namespace, component) in components {
        if !namespace.is_empty() && name.is_under(namespace) {
            nvs_footprint::component(component);
        }
    }
}

/// `src`'s canonical path. A file the map read from the disk keeps the key it
/// was loaded under, which is this path, so it is not resolved again.
fn canonical_path(src: &SourceFile) -> Option<PathBuf> {
    if let Some(key) = src.disk_key()
        && !nvs_diagnostics::embedded::is_active()
    {
        return Some(key.to_path_buf());
    }
    src.path().and_then(canonicalize)
}

/// The canonical form of a path the graph walk is about to key a file on, and
/// the one [`crate::autoload`] probes with for the same reason.
///
/// One function rather than a bare `Path::canonicalize` because a bundled
/// executable has no filesystem to canonicalize against: its payload *is* the
/// closed world (`rule:packaging/a-bundle-is-found-by-its-footer-before-argv-is-read`
/// ), so `nvs_diagnostics::embedded` answers first and a path it does not
/// carry is exactly as unloadable as a missing file — which is
/// `rule:packaging/a-bundled-require-resolves-at-build-time`, and
/// it arrives here as the same `E_REQUIRE_TARGET_NOT_FOUND` an ordinary run
/// would report. Outside a bundle the table is empty and this is the plain
/// syscall.
pub fn canonicalize(path: &Path) -> Option<PathBuf> {
    if nvs_diagnostics::embedded::is_active() {
        return nvs_diagnostics::embedded::canonicalize(path);
    }
    nvs_footprint::exists(path);
    nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Resolved);
    let found = path.canonicalize().ok();
    if found.is_none() {
        return planned(path).or_else(|| through_planned(path));
    }
    found
}

/// `path` found through a planned directory that a `..` leaves again, when
/// [`with_planned`] holds one.
///
/// A file moved into a new directory keeps a `require '../x.nvs'` that names
/// a file outside it. Until the move is written, that directory does not
/// exist, and on Linux and macOS the kernel cannot resolve `new/..`, where
/// Windows removes the `..` before it looks. So a `..` is removed here by its
/// text, and only directly after a directory that does not exist and that a
/// planned path lies in. That directory will be a plain directory once the
/// move is written, so its `..` is its parent. Every other `..` is left for
/// the kernel, which follows a symbolic link before it. Outside a planned
/// check this costs one look at an empty list.
fn through_planned(path: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let in_plan = |dir: &Path| {
        if nvs_diagnostics::work::lstat(dir).is_ok() {
            return false;
        }
        let Some(key) = planned_key(dir) else {
            return false;
        };
        PLANNED.with(|planned| planned.borrow().iter().any(|path| path.starts_with(&key)))
    };
    if PLANNED.with(|planned| planned.borrow().is_empty()) {
        return None;
    }
    let mut out = PathBuf::new();
    let mut changed = false;
    for part in path.components() {
        if part == Component::ParentDir && in_plan(&out) {
            out.pop();
            changed = true;
        } else {
            out.push(part);
        }
    }
    if !changed {
        return None;
    }
    out.canonicalize().ok().or_else(|| planned(&out))
}

thread_local! {
    /// The paths [`with_planned`] says exist, each as its [`planned_key`].
    /// Empty outside a call of it.
    static PLANNED: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `run`, with each of `paths` found by [`canonicalize`] as if it were on
/// disk, on this thread only.
///
/// A refactoring that moves a file checks its edit by analysing the program
/// with the moved text overlaid at the new path
/// (`rule:ide/a-refactoring-checks-its-edit-before-it-writes`). The file is
/// not there yet, so an `autoload` probe for the new name would miss it and
/// refuse a correct edit. Each path is its [`planned_key`], the key the
/// overlay uses. A missing path costs one look at
/// an empty list, and nothing is kept after `run` returns.
pub fn with_planned<T>(paths: Vec<PathBuf>, run: impl FnOnce() -> T) -> T {
    struct Restore(Vec<PathBuf>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = std::mem::take(&mut self.0);
            PLANNED.with(|planned| *planned.borrow_mut() = previous);
        }
    }
    let previous = PLANNED.with(|planned| std::mem::replace(&mut *planned.borrow_mut(), paths));
    let _restore = Restore(previous);
    run()
}

/// `path` as a planned path names it, when [`with_planned`] holds it.
fn planned(path: &Path) -> Option<PathBuf> {
    PLANNED.with(|planned| {
        let planned = planned.borrow();
        if planned.is_empty() {
            return None;
        }
        let key = planned_key(path)?;
        planned.contains(&key).then_some(key)
    })
}

/// The key a path that may not exist yet is compared under: its nearest
/// ancestor that exists in its canonical form, joined with the parts below it.
///
/// A refactoring that moves a type to another namespace may move its file into
/// a directory that does not exist yet
/// (`rule:ide/a-type-moves-with-its-namespace`), so the parent alone is not
/// enough. A `.` or `..` part below the existing ancestor gives `None`, so the
/// key never leads out of that ancestor.
#[must_use]
pub fn planned_key(path: &Path) -> Option<PathBuf> {
    let mut below = Vec::new();
    let mut at = path;
    loop {
        let name = at.file_name()?;
        below.push(name);
        at = at.parent()?;
        if let Ok(mut key) = at.canonicalize() {
            key.extend(below.iter().rev());
            return Some(key);
        }
    }
}

/// Reports a `require` whose literal path resolved only because the
/// filesystem folds case — `rule:programs/path-case`, extending
/// `rule:programs/autoload`'s exact-name rule from `autoload` to `require`.
///
/// The comparison is free of extra syscalls: `canonicalize` on Windows and
/// macOS already hands back the entry's true on-disk spelling, so this is a
/// component-wise string compare of a path both sides already hold. On a
/// case-sensitive filesystem it can only ever pass — a mis-cased path failed
/// to resolve at all and was reported as `E_REQUIRE_TARGET_NOT_FOUND` one
/// branch earlier.
///
/// `base` must be canonical. The literal's components are replayed onto it —
/// `.` skipped, `..` popped — which reproduces exactly what `canonicalize`
/// did, *unless* a symlink was crossed or the literal was absolute. Both show
/// up as a length or shape mismatch against `canonical`, and both mean the
/// positional alignment this relies on is gone, so the check is skipped
/// rather than guessed at: this diagnostic only ever fires on a difference
/// that is purely one of case.
fn check_path_case(
    base: &Path,
    literal: &str,
    canonical: &Path,
    span: Span,
    diags: &mut Diagnostics,
) {
    if Path::new(literal).is_absolute() {
        return;
    }
    // `true` marks a component the literal wrote, and so the only kind this
    // may report on: `base`'s own components are canonical already, and a
    // mismatch there would be about how the *entry* file was named.
    let mut walked: Vec<(String, bool)> = base
        .components()
        .map(|c| (c.as_os_str().to_string_lossy().into_owned(), false))
        .collect();
    for component in Path::new(literal).components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if walked.pop().is_none() {
                    return;
                }
            }
            std::path::Component::Normal(name) => {
                walked.push((name.to_string_lossy().into_owned(), true));
            }
            std::path::Component::Prefix(_) | std::path::Component::RootDir => return,
        }
    }

    let actual: Vec<String> = canonical
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if actual.len() != walked.len() {
        return;
    }
    for ((written, from_literal), on_disk) in walked.iter().zip(&actual) {
        if written == on_disk {
            continue;
        }
        if !*from_literal || !written.eq_ignore_ascii_case(on_disk) {
            return;
        }
        diags.report(
            Diagnostic::error(
                code::E_REQUIRE_PATH_CASE_MISMATCH,
                format!("`{written}` is spelled `{on_disk}` on disk"),
            )
            .with_primary(
                span,
                "this path resolves only on a case-insensitive filesystem",
            ),
        );
        return;
    }
}

/// What the program walk reads from one file besides its declarations and
/// its `use` lines, with every span left out: the names it uses where a class
/// is meant, in the order written, its `require` paths as written, and how
/// many `require` paths are not static and how many calls ask for the scan.
/// It also has each foldable constant the file declares, with its value,
/// since another file's `require` path may fold one.
///
/// A kept resolution holds for a file whose text moved only where this shape
/// is the same, and its surface rows are too: then the walk loads the same
/// files, probes the same names and folds the same `require` targets, and
/// only the file's own spans moved. A file that declares an `autoload` has no
/// shape ([`walk_shape`]), so an edit of it always walks the program again.
///
/// **Cost:** one name per class reference the file writes, one path per
/// `require` and each foldable constant, per file a kept resolution keeps.
#[derive(Debug, PartialEq, Eq)]
pub struct WalkShape {
    names: Vec<QName>,
    requires: Vec<Vec<Segment>>,
    dynamic: usize,
    scans: usize,
    consts: ConstTable,
}

impl WalkShape {
    /// The shape of what `harvest` found in one file, whose own constants are
    /// `consts`.
    fn of(harvest: &Harvest<'_>, consts: ConstTable) -> Self {
        Self {
            names: harvest.names.iter().map(|(name, _)| name.clone()).collect(),
            requires: harvest
                .requires
                .iter()
                .map(|(segments, _)| segments.clone())
                .collect(),
            dynamic: harvest.dynamic.len(),
            scans: harvest.scans.len(),
            consts,
        }
    }
}

/// The [`WalkShape`] of `src`, whose statements are `stmts`, or `None` when
/// the file declares an `autoload`. The walk reads the same parts of the file
/// ([`find_in_file`]), with no symbol table, which changes no name.
#[must_use]
pub fn walk_shape(stmts: &[Stmt], src: &SourceFile) -> Option<WalkShape> {
    walk_shape_spans(stmts, src).map(|(shape, _)| shape)
}

/// [`walk_shape`], with the span of each static `require` path, in the order
/// the walk folds them.
pub(crate) fn walk_shape_spans(stmts: &[Stmt], src: &SourceFile) -> Option<(WalkShape, Vec<Span>)> {
    let maps = UseMaps::of(stmts, src);
    let mut harvest = Harvest {
        uses: Some(&maps),
        ..Harvest::default()
    };
    find_in_file(stmts, src, &mut harvest);
    if !harvest.autoloads.is_empty() {
        return None;
    }
    let mut consts = ConstTable::default();
    collect_consts(stmts, src, &maps, &mut consts);
    let spans = harvest.requires.iter().map(|(_, span)| *span).collect();
    Some((WalkShape::of(&harvest, consts), spans))
}

/// Everything one file's walk yields. The lists answer the questions the graph
/// walk asks of a file: what does it pull in, what does it say about where
/// *other* names live, which names does it use that something will have to
/// declare, and does it ask for the scan.
///
/// The namespace and imports are carried here rather than threaded as a
/// parameter because a `namespace`/`use` declaration only ever appears in a
/// file's own top-level statement sequence: every nested walk below inherits
/// what the enclosing sequence set and can never change it, so a field the
/// sequence writes as it goes is the same thing a parameter would be, minus a
/// parameter on every walk function's signature.
#[derive(Default)]
struct Harvest<'s> {
    /// The names declared so far, so a written name that is one of them
    /// shares its declaration's name and builds none.
    symbols: Option<&'s crate::SymbolTable>,
    /// Each name an earlier file's walk built because nothing had declared it
    /// yet, so a later file that names the same class shares it. It lives for
    /// the whole `require` walk: one entry per distinct undeclared class name.
    built: FxHashSet<QName>,
    /// Each statically-known `require` target's path, as the segments it is
    /// built out of, and its span. Segments rather than one cooked string
    /// because a constant in the path cannot be answered where it is read —
    /// see [`Segment`].
    requires: Vec<(Vec<Segment>, Span)>,
    /// The span of each `require` path that is not statically known, which is
    /// `code::E_REQUIRE_PATH_NOT_STATIC`.
    dynamic: Vec<Span>,
    /// Each `autoload` declaration, cooked, still needing the declaring
    /// file's own directory bound to it — [`autoload::Site`]'s `base_dir`.
    /// That field is a placeholder until then.
    autoloads: Vec<Site>,
    /// Every name used where a class, interface, enum or `type` alias is
    /// meant, already resolved through the namespace and imports in force
    /// where it was written.
    ///
    /// Deliberately an over-approximation: a name nothing declares and no
    /// autoload prefix matches costs one failed map lookup and no
    /// diagnostic, while a name this walk *misses* is a program that does
    /// not compile. `Core`'s own names are dropped, since nothing on disk
    /// declares them.
    names: Vec<(QName, Span)>,
    /// Every call site written in this file that asks for the scan — see
    /// [`is_program_scan`] for which those are. `rule:programs/classes`'s opt-in lives
    /// here rather than in the checker
    /// because the scan has to happen while the walk can still load files —
    /// by the time `nvs-types` reaches the call, the graph it expands
    /// against is already closed.
    scans: Vec<Span>,
    /// The file's `use` maps, built once by the resolver. With them, a `use`
    /// line builds no entry and a `namespace` line splits no name: the walk
    /// borrows both from here.
    uses: Option<&'s UseMaps>,
    /// The namespace in force at the statement being walked.
    namespace: Cow<'s, [String]>,
    /// The `use` map in force at the top-level statement being walked, taken
    /// from `uses`.
    shared: Option<&'s crate::use_maps::UseMap>,
    /// The `use` imports in force at the statement being walked, keyed by
    /// the short name each binds, for a walk with no `uses`.
    imports: FxHashMap<String, QName>,
}

impl Harvest<'_> {
    /// The `use` imports in force at the statement being walked.
    fn imports(&self) -> &FxHashMap<String, QName> {
        self.shared.unwrap_or(&self.imports)
    }
}

/// Records one written name against the namespace and imports in force,
/// exactly as [`crate::hierarchy::resolve_ref`] resolves an
/// `extends`/`implements` reference — the same answer, reached the same way,
/// so an autoload lookup can never disagree with the resolver that will
/// later look the name up in the symbol table. A `Core` name is judged on
/// its text, so no name is built for one. A name the symbol table does not
/// have yet is built once per walk and shared from [`Harvest::built`].
fn record_name(name: &Name, src: &SourceFile, out: &mut Harvest<'_>) {
    let Some(text) = src.span_text(name.span) else {
        return;
    };
    let qname = match out.symbols {
        Some(symbols) => {
            let imports = out.shared.unwrap_or(&out.imports);
            if !text.contains('\\')
                && let Some(target) = imports.get(text)
            {
                if target.is_core() {
                    return;
                }
                out.names.push((target.clone(), name.span));
                return;
            }
            let built = &mut out.built;
            let found = crate::hierarchy::with_resolved(text, &out.namespace, imports, |name| {
                if QName::text_is_core(name) {
                    return None;
                }
                if let Some(symbol) = symbols.get_text(name) {
                    return Some(symbol.qname.clone());
                }
                if let Some(shared) = built.get(name) {
                    return Some(shared.clone());
                }
                let fresh = QName::parse(name);
                built.insert(fresh.clone());
                Some(fresh)
            });
            let Some(qname) = found else {
                return;
            };
            qname
        }
        None => crate::hierarchy::resolve_ref(text, &out.namespace, out.imports()),
    };
    if qname.is_core() {
        return;
    }
    out.names.push((qname, name.span));
}

/// Records the class a string literal under `as class<T>` or `as ?class<T>`
/// names, so the literal loads its class while compiling the way `X::class`
/// does (`rule:types/class-reference`). The text is the class's whole name
/// ([`QName::from_literal`]): the namespace and imports in force do not apply.
///
/// Only a literal written as the operand itself. A class constant, a
/// concatenation and a variable are values built at run time, and nothing is
/// loaded for them (`rule:programs/no-runtime-autoload`).
fn record_written_class_name(operand: &Expr, ty: &Type, src: &SourceFile, out: &mut Harvest<'_>) {
    let target = match &ty.kind {
        TypeKind::Nullable(inner) => &inner.kind,
        kind => kind,
    };
    if !matches!(target, TypeKind::Atom(TypeAtom::ClassRef(_))) {
        return;
    }
    let ExprKind::Str(span) = operand.unparenthesized().kind else {
        return;
    };
    let text = nvs_syntax::string_lit::cook_string_literal(src, span);
    if let Some(qname) = QName::from_literal(&text).filter(|qname| !qname.is_core()) {
        out.names.push((qname, span));
    }
}

/// `rule:programs/classes`'s opt-in, spelled out: the calls whose appearance
/// anywhere in the program turn every autoload root's whole tree into files
/// to load.
///
/// Four classes ask for the same scan. `Core\Program::classes` is the
/// enumeration's own query. `Core\Router`'s and `Core\Request`'s route readers
/// need the compile-time route table, which `rule:routing/table-is-opt-in`
/// builds by filtering *this* enumeration by a `#[Core\Route]` attribute
/// rather than by an implemented interface. `Core\Command::run` needs the
/// command table, which is the same enumeration filtered by `#[Core\Command]`.
/// That is why all four are member
/// lists here and not separate walks: a program calling any of them pays the
/// directory-listing dependency
/// (`rule:packaging/autoload-probes-fold-into-the-cache-key`) once, and a program
/// calling none of them
/// performs no scan.
const PROGRAM_CLASS: &str = r"Core\Program";
/// The `Core\Program` member that lists classes, and so needs every class the
/// autoload roots declare: the class query, `rule:programs/classes`.
const PROGRAM_SCAN_MEMBERS: &[&str] = &["classes"];
const ROUTER_CLASS: &str = r"Core\Router";
/// The `Core\Router` members whose answer comes from the route table, and so
/// need the scan that builds it: the three link builders resolve a route name
/// against it, `match` and `methodsFor` walk it, and `signedRoute` verifies
/// against the match the door took from it. With no table that match is
/// always absent and every signed link is refused. `dispatch` calls the
/// handler of the match the door took, and its handlers are the classes an
/// entry that only calls `dispatch` never names.
const ROUTER_SCAN_MEMBERS: &[&str] = &[
    "url",
    "urlAbsolute",
    "urlSigned",
    "match",
    "methodsFor",
    "signedRoute",
    "dispatch",
];
const REQUEST_CLASS: &str = r"Core\Request";
/// The `Core\Request` members whose answer comes from the route table. `route`
/// returns the match the door took from it, and is the only one: `mount`
/// comes from the server's mount table, and every `Core\Router\Match` reader
/// is an instance method reached through `route`, `match` or `signedRoute`.
const REQUEST_SCAN_MEMBERS: &[&str] = &["route"];
const COMMAND_CLASS: &str = r"Core\Command";
/// The `Core\Command` members that read the command table. `run` matches the
/// process's arguments against it, and its commands are the `#[Command]`
/// methods of the folders with `commands`, which an entry that only calls
/// `run` never names.
const COMMAND_SCAN_MEMBERS: &[&str] = &["run"];

/// Whether this static call opts a program into the scan: a
/// [`PROGRAM_SCAN_MEMBERS`], [`ROUTER_SCAN_MEMBERS`],
/// [`REQUEST_SCAN_MEMBERS`] or [`COMMAND_SCAN_MEMBERS`] call.
///
/// Matched nominally against the *resolved* class name, so a `use Core;` plus
/// `Program::classes<Module>()` is the same call as the fully written
/// one and a userland class named `Program` is not any of them. The member
/// name is compared as written: a computed `::{$m}()` is not this call, and
/// treating it as one would mean scanning the tree for a program that may
/// never make it.
fn is_program_scan(
    class: &ClassTarget,
    method: &MemberName,
    src: &SourceFile,
    out: &Harvest<'_>,
) -> bool {
    let ClassTarget::Name(name) = class else {
        return false;
    };
    let MemberName::Ident(member) = method else {
        return false;
    };
    let (Some(class_text), Some(member_text)) = (src.span_text(name.span), src.span_text(*member))
    else {
        return false;
    };
    let is = |want| crate::hierarchy::resolves_to(class_text, &out.namespace, out.imports(), want);
    let members = if is(PROGRAM_CLASS) {
        PROGRAM_SCAN_MEMBERS
    } else if is(ROUTER_CLASS) {
        ROUTER_SCAN_MEMBERS
    } else if is(REQUEST_CLASS) {
        REQUEST_SCAN_MEMBERS
    } else if is(COMMAND_CLASS) {
        COMMAND_SCAN_MEMBERS
    } else {
        return false;
    };
    members.contains(&member_text)
}

/// Records every name a type expression mentions. A shape type's fields, a
/// union's members and an `array<T>`'s argument all nest types, and any of
/// them may be the one class reference that pulls a file in.
fn walk_type(ty: &Type, src: &SourceFile, out: &mut Harvest<'_>) {
    match &ty.kind {
        TypeKind::Nullable(inner) | TypeKind::Paren(inner) => walk_type(inner, src, out),
        TypeKind::Union(members) | TypeKind::Intersection(members) => {
            for member in members {
                walk_type(member, src, out);
            }
        }
        TypeKind::Atom(atom) => match atom {
            TypeAtom::Array(Some(inner), key) => {
                if let Some(key) = key {
                    walk_type(key, src, out);
                }
                walk_type(inner, src, out);
            }
            TypeAtom::ClassRef(inner)
            | TypeAtom::PropertyKey(inner)
            | TypeAtom::PropertyPath(inner)
            | TypeAtom::StringHoles { key: inner, .. } => {
                walk_type(inner, src, out);
            }
            TypeAtom::Shape(fields) => {
                for field in fields {
                    walk_type(&field.ty, src, out);
                }
            }
            // `rule:types/callable-signature`: every position inside a written
            // signature is an ordinary type position, so a class named only
            // there — `callable(User): Row` — is a reference that pulls its
            // file in exactly as a shape field's is.
            TypeAtom::CallableSig { params, ret } => {
                for param in params {
                    walk_type(param, src, out);
                }
                walk_type(ret, src, out);
            }
            TypeAtom::Member(name, _) | TypeAtom::MemberCase(name, ..) => {
                record_name(name, src, out);
            }
            TypeAtom::Name(name, args) => {
                record_name(name, src, out);
                for arg in args {
                    walk_type(arg, src, out);
                }
            }
            // Every remaining atom is a keyword or a literal: it nests no
            // type and spells no name, so there is nothing under it to reach.
            TypeAtom::Null
            | TypeAtom::Bool
            | TypeAtom::Int
            | TypeAtom::Uint
            | TypeAtom::Float
            | TypeAtom::Decimal
            | TypeAtom::String
            | TypeAtom::Bytes
            | TypeAtom::TaintedString
            | TypeAtom::TaintedBytes
            | TypeAtom::SecretString
            | TypeAtom::SecretBytes
            | TypeAtom::SecretTaintedString
            | TypeAtom::SecretTaintedBytes
            | TypeAtom::Array(None, _)
            | TypeAtom::Object
            | TypeAtom::Mixed
            | TypeAtom::SecretMixed
            | TypeAtom::Void
            | TypeAtom::Never
            | TypeAtom::True
            | TypeAtom::False
            | TypeAtom::SingleValueString(_)
            | TypeAtom::SingleValueInt(_)
            | TypeAtom::Iterable
            | TypeAtom::Callable
            | TypeAtom::SelfTy
            | TypeAtom::StaticTy
            | TypeAtom::Parent => {}
            // `TypeAtom` is `#[non_exhaustive]`, so this arm is what the
            // compiler requires of a cross-crate `match`, not an atom the
            // walk declines: one added in `nvs-syntax` lands here until it is
            // named above.
            _ => {}
        },
        // Every `TypeKind` is named above; this is the same `#[non_exhaustive]`
        // arm.
        _ => {}
    }
}

fn walk_types(types: &[Type], src: &SourceFile, out: &mut Harvest<'_>) {
    for ty in types {
        walk_type(ty, src, out);
    }
}

fn record_names(names: &[Name], src: &SourceFile, out: &mut Harvest<'_>) {
    for name in names {
        record_name(name, src, out);
    }
}

fn record_implements(clauses: &[ImplementsClause], src: &SourceFile, out: &mut Harvest<'_>) {
    for clause in clauses {
        record_name(&clause.name, src, out);
        walk_types(&clause.type_args, src, out);
    }
}

/// Walks `stmts` looking for every `require` expression, appending each
/// statically known path's segments and span to `out.requires` and the span of
/// every other path (a variable, a call, an interpolated string) to
/// `out.dynamic`.
///
/// The same walk harvests `rule:programs/no-runtime-autoload`'s other inputs — every `autoload`
/// declaration, and every name that might need one — because they are found
/// in the same places by the same recursion, and a second walker over the
/// whole AST would be a second walker to keep in step with the first.
fn find_written_requires(stmts: &[Stmt], src: &SourceFile, out: &mut Harvest<'_>) {
    for stmt in stmts {
        walk_stmt(stmt, src, out);
    }
}

/// [`find_written_requires`] over a file's top-level statements, or a braced
/// `namespace` block's: each statement reads the `use` map in force before it
/// from the file's `use` maps, when the walk has them.
fn find_in_file<'s>(stmts: &[Stmt], src: &SourceFile, out: &mut Harvest<'s>) {
    for stmt in stmts {
        if let Some(uses) = out.uses {
            out.shared = Some(uses.before(stmt));
        }
        walk_stmt(stmt, src, out);
    }
}

fn walk_stmt(stmt: &Stmt, src: &SourceFile, out: &mut Harvest<'_>) {
    macro_rules! e {
        ($expr:expr) => {
            walk_expr($expr, src, out)
        };
    }
    macro_rules! s {
        ($stmt:expr) => {
            walk_stmt($stmt, src, out)
        };
    }

    match &stmt.kind {
        StmtKind::Expr(x) => e!(x),
        StmtKind::Return(Some(x)) | StmtKind::Break(Some(x)) | StmtKind::Continue(Some(x)) => {
            e!(x);
        }
        StmtKind::Block(b) => find_written_requires(&b.stmts, src, out),
        StmtKind::If { arms, else_ } => {
            for arm in arms {
                e!(&arm.cond);
                s!(&arm.then);
            }
            if let Some(else_) = else_ {
                s!(else_);
            }
        }
        StmtKind::While { cond, body } => {
            e!(cond);
            s!(body);
        }
        StmtKind::DoWhile { body, cond } => {
            s!(body);
            e!(cond);
        }
        StmtKind::For {
            init,
            cond,
            step,
            body,
        } => {
            // `rule:iteration/for-init-clause`: an init clause may be a declaration, whose type
            // and initializer both need harvesting.
            if let Some(decl) = init.decl() {
                s!(decl);
            }
            for x in init.exprs().iter().chain(cond).chain(step) {
                e!(x);
            }
            s!(body);
        }
        StmtKind::Foreach {
            subject,
            key,
            value,
            body,
            ..
        } => {
            e!(subject);
            for binding in key.iter().chain(std::iter::once(value)) {
                if let Some(ty) = binding.written_ty() {
                    walk_type(ty, src, out);
                }
            }
            s!(body);
        }
        StmtKind::Switch { subject, cases } => {
            e!(subject);
            for case in cases {
                if let Some(cond) = &case.cond {
                    e!(cond);
                }
                find_written_requires(&case.body, src, out);
            }
        }
        StmtKind::Try {
            body,
            catches,
            finally,
        } => {
            find_written_requires(&body.stmts, src, out);
            for catch in catches {
                walk_type(&catch.ty, src, out);
                find_written_requires(&catch.body.stmts, src, out);
            }
            if let Some(finally) = finally {
                find_written_requires(&finally.stmts, src, out);
            }
        }
        StmtKind::Echo(xs) | StmtKind::Unset(xs) => {
            for x in xs {
                e!(x);
            }
        }
        StmtKind::LocalDecl { ty, value, .. } => {
            if let Some(ty) = ty {
                walk_type(ty, src, out);
            }
            if let Some(value) = value {
                e!(value);
            }
        }
        StmtKind::Destructure { target, value } => {
            walk_destructure_target(target, src, out);
            e!(value);
        }
        StmtKind::StaticLocal { vars, .. } => {
            for var in vars {
                if let Some(default) = &var.default {
                    e!(default);
                }
            }
        }
        StmtKind::ClassDecl(decl) => {
            walk_attributes(&decl.attributes, src, out);
            if let Some(extends) = &decl.extends {
                record_name(extends, src, out);
            }
            record_implements(&decl.implements, src, out);
            walk_class_members(&decl.members, src, out);
        }
        StmtKind::InterfaceDecl(decl) => {
            walk_attributes(&decl.attributes, src, out);
            record_names(&decl.extends, src, out);
            walk_class_members(&decl.members, src, out);
        }
        StmtKind::EnumDecl(decl) => {
            walk_attributes(&decl.attributes, src, out);
            record_names(&decl.implements, src, out);
            for case in &decl.cases {
                walk_attributes(&case.attributes, src, out);
                if let Some(value) = &case.value {
                    e!(value);
                }
            }
            walk_class_members(&decl.members, src, out);
        }
        // The target is a name the program needs before the block means
        // anything, so it loads as a parent does.
        StmtKind::ExtendDecl(decl) => {
            walk_attributes(&decl.attributes, src, out);
            record_names(std::slice::from_ref(&decl.target), src, out);
            for ty in &decl.type_params {
                walk_type(ty, src, out);
            }
            walk_class_members(&decl.members, src, out);
        }
        StmtKind::TypeAliasDecl(decl) => walk_type(&decl.ty, src, out),
        StmtKind::AttributeDecl(decl) => {
            for field in &decl.fields {
                walk_type(&field.ty, src, out);
            }
        }
        StmtKind::NamespaceDecl(NamespaceDecl { name, body, .. }) => {
            let namespace = match out.uses {
                Some(uses) => uses.namespace_of(stmt, src),
                None => Cow::Owned(
                    name.as_ref()
                        .and_then(|n| src.span_text(n.span))
                        .map(QName::split_segments)
                        .unwrap_or_default(),
                ),
            };
            let outer_ns = std::mem::replace(&mut out.namespace, namespace);
            let outer_imports = std::mem::take(&mut out.imports);
            let outer_shared = out.shared;
            // A `namespace Name { ... }` block scopes its own imports and
            // hands the enclosing sequence back what it had; a bare
            // `namespace Name;` changes both for the rest of the file, which
            // is what *not* restoring them does. With the file's `use` maps,
            // the next statement reads its own map, so neither is kept here.
            if let Some(block) = body {
                find_in_file(&block.stmts, src, out);
                out.namespace = outer_ns;
                out.imports = outer_imports;
                out.shared = outer_shared;
            }
        }
        StmtKind::UseDecl(use_decl) => {
            let Some(text) = src.span_text(use_decl.path.span) else {
                return;
            };
            let target = match out.symbols {
                Some(symbols) => symbols.name_of(text),
                None => QName::parse(text),
            };
            if out.uses.is_none() {
                out.imports
                    .insert(target.short_name().to_owned(), target.clone());
            }
            if !target.is_core() {
                out.names.push((target, use_decl.path.span));
            }
        }
        StmtKind::AutoloadDecl(decl) => record_autoload(decl, src, out),
        // `rule:classes/no-free-functions-or-constants` refuses both of these
        // and the parser keeps what it refused, so a name written inside one
        // is still a name this file uses and is harvested exactly as the
        // class-body form is.
        StmtKind::TopLevelFunction(method) => walk_method(method, src, out),
        StmtKind::TopLevelConst(constants) => {
            for constant in constants {
                walk_const(constant, src, out);
            }
        }
        // Nothing under these spells a name: a bare `;`, the literal text
        // between `?>` and `<?nvs`, `global`'s and `goto`'s bare identifiers,
        // a valueless `return`/`break`/`continue`, and a recovery placeholder.
        StmtKind::Empty
        | StmtKind::InlineHtml(_)
        | StmtKind::Global(_)
        | StmtKind::Goto(_)
        | StmtKind::Return(None)
        | StmtKind::Break(None)
        | StmtKind::Continue(None)
        | StmtKind::Error => {}
        // `StmtKind` is `#[non_exhaustive]`, so this arm is what the compiler
        // requires of a cross-crate `match`, not a statement the walk
        // declines.
        _ => {}
    }
}

/// Cooks one `autoload` declaration's spans into an [`autoload::Site`].
///
/// The parser records spans rather than values — `ExprKind::Str`'s own shape
/// — so this is where a prefix, its paths and its keys become strings, through
/// the same [`cook_quoted`] a `require` path goes through. A literal that will
/// not cook (a heredoc) is dropped: the parser already reported
/// `E_AUTOLOAD_PATH_NOT_WRITTEN_DIRECTLY` for every value not written directly.
///
/// A path with a `*` makes the line a glob. Every other path is a folder of
/// the `prefix`, or of no prefix, which `AutoloadMap::build` reports. The
/// keyword form gets one key per feature it meant, at the whole line.
fn record_autoload(decl: &AutoloadDecl, src: &SourceFile, out: &mut Harvest<'_>) {
    let cook = |span: Span| cook_quoted(src, span);
    let paths: Vec<(String, Span)> = decl
        .paths
        .iter()
        .filter_map(|literal| Some((cook(*literal)?, *literal)))
        .collect();
    let Some(first) = paths.first() else {
        return;
    };
    let prefix = match decl.prefix {
        None => None,
        Some(written) => {
            let Some(prefix) = cook(written) else {
                return;
            };
            Some((prefix, written))
        }
    };
    let kind = if let Some((glob, literal)) = paths.iter().find(|(path, _)| path.contains('*')) {
        autoload::SiteKind::Discover {
            prefix,
            glob: glob.clone(),
            literal: *literal,
        }
    } else if let Some((prefix, literal)) = prefix {
        autoload::SiteKind::Prefix {
            prefix,
            literal,
            roots: paths,
        }
    } else {
        autoload::SiteKind::NoPrefix { literal: first.1 }
    };
    let keys = decl
        .keys
        .iter()
        .map(|key| autoload::Key {
            name: src.span_text(key.name).unwrap_or_default().to_owned(),
            span: key.span,
            removal: key_removal(src.text(), key.span),
            value: key.value,
        })
        .collect();
    let route_path = decl.route_path.and_then(|key| {
        Some(autoload::RoutePathKey {
            text: cook(key.value)?,
            value: key.value,
            span: key.span,
            removal: key_removal(src.text(), key.span),
        })
    });
    out.autoloads.push(Site {
        base_dir: PathBuf::new(),
        kind,
        span: decl.span,
        keys,
        listed: decl.listed,
        route_path,
    });
}

/// The text a fix deletes to take the bag key at `span` out: the key, and the
/// comma and spaces after it, or, for the last key, the comma and spaces
/// before it. A key that is the only one in its bag is deleted alone.
fn key_removal(text: &str, span: Span) -> Span {
    let bytes = text.as_bytes();
    let (start, end) = (span.start as usize, span.end as usize);
    let mut after = end;
    while bytes
        .get(after)
        .is_some_and(|byte| *byte == b' ' || *byte == b'\t')
    {
        after += 1;
    }
    if bytes.get(after) == Some(&b',') {
        after += 1;
        while bytes.get(after).is_some_and(u8::is_ascii_whitespace) {
            after += 1;
        }
        // The next thing is a key, so the comma was a separator, not a
        // trailing one.
        if bytes.get(after).is_some_and(|byte| *byte != b'}') {
            return Span {
                end: u32::try_from(after).unwrap_or(span.end),
                ..span
            };
        }
    }
    let mut before = start;
    while before > 0 && bytes[before - 1].is_ascii_whitespace() {
        before -= 1;
    }
    if before > 0 && bytes[before - 1] == b',' {
        return Span {
            start: u32::try_from(before - 1).unwrap_or(span.start),
            ..span
        };
    }
    span
}

/// Records every name a method declaration mentions: its attribute groups,
/// its parameters, its return type and its body.
///
/// A rejected top-level `function` is this same [`MethodMember`], so the
/// declaration inside a class body and the one at file scope are harvested by
/// one walk rather than by two that can drift apart.
fn walk_method(method: &MethodMember, src: &SourceFile, out: &mut Harvest<'_>) {
    walk_attributes(&method.attributes, src, out);
    walk_params(&method.params, src, out);
    if let Some(ty) = &method.return_type {
        walk_type(ty, src, out);
    }
    if let Some(body) = &method.body {
        find_written_requires(&body.stmts, src, out);
    }
}

/// Records every name a constant declaration mentions: its attribute groups,
/// its written type and its value. A rejected top-level `const` is this same
/// [`ConstMember`], for the reason [`walk_method`] gives.
fn walk_const(constant: &ConstMember, src: &SourceFile, out: &mut Harvest<'_>) {
    walk_attributes(&constant.attributes, src, out);
    if let Some(ty) = &constant.ty {
        walk_type(ty, src, out);
    }
    walk_expr(&constant.value, src, out);
}

fn walk_class_members(members: &[ClassMember], src: &SourceFile, out: &mut Harvest<'_>) {
    for member in members {
        match &member.kind {
            ClassMemberKind::Method(m) => walk_method(m, src, out),
            ClassMemberKind::Const(c) => walk_const(c, src, out),
            ClassMemberKind::Property(p) => {
                walk_attributes(&p.attributes, src, out);
                walk_type(&p.ty, src, out);
                if let Some(default) = &p.default {
                    walk_expr(default, src, out);
                }
                for hook in p.hooks.iter().flatten() {
                    walk_property_hook(hook, src, out);
                }
            }
            // An enum in a class body names what a file-scope one does
            // (`rule:enums/class-scoped-enum`).
            ClassMemberKind::Enum(decl) => {
                walk_attributes(&decl.attributes, src, out);
                for case in &decl.cases {
                    walk_attributes(&case.attributes, src, out);
                    if let Some(value) = &case.value {
                        walk_expr(value, src, out);
                    }
                }
                walk_class_members(&decl.members, src, out);
            }
            // A recovery placeholder stands in for a member that was refused
            // or never written, and carries nothing to walk.
            ClassMemberKind::Error => {}
            // `ClassMemberKind` is `#[non_exhaustive]`, so this arm is what
            // the compiler requires of a cross-crate `match`, not a member
            // the walk declines.
            _ => {}
        }
    }
}

fn walk_block(block: &Block, src: &SourceFile, out: &mut Harvest<'_>) {
    find_written_requires(&block.stmts, src, out);
}

fn walk_params(params: &[Param], src: &SourceFile, out: &mut Harvest<'_>) {
    for param in params {
        walk_attributes(&param.attributes, src, out);
        if let Some(ty) = &param.ty {
            walk_type(ty, src, out);
        }
        if let Some(default) = &param.default {
            walk_expr(default, src, out);
        }
    }
}

fn walk_property_hook(hook: &PropertyHook, src: &SourceFile, out: &mut Harvest<'_>) {
    walk_attributes(&hook.attributes, src, out);
    if let Some(param) = &hook.param {
        walk_params(std::slice::from_ref(param), src, out);
    }
    match &hook.body {
        Some(PropertyHookBody::Expr(expr)) => walk_expr(expr, src, out),
        Some(PropertyHookBody::Block(block)) => walk_block(block, src, out),
        None => {}
    }
}

fn walk_destructure_target(target: &DestructureTarget, src: &SourceFile, out: &mut Harvest<'_>) {
    for element in &target.elements {
        match element {
            // A leaf's declared type is an ordinary type position, and it is
            // the only place `[Framework\Row $row] = $pair;` writes `Row` —
            // so both halves of a leaf are walked, not just its key.
            DestructureElement::Leaf { key, ty, .. } => {
                if let Some(key) = key {
                    walk_expr(key, src, out);
                }
                if let Some(ty) = ty {
                    walk_type(ty, src, out);
                }
            }
            DestructureElement::Nested { key, target, .. } => {
                if let Some(key) = key {
                    walk_expr(key, src, out);
                }
                walk_destructure_target(target, src, out);
            }
            // An empty slot binds nothing.
            DestructureElement::Skip => {}
            // `DestructureElement` is `#[non_exhaustive]`, so this arm is what
            // the compiler requires of a cross-crate `match`, not an element
            // the walk declines.
            _ => {}
        }
    }
}

fn walk_member_name(member: &MemberName, src: &SourceFile, out: &mut Harvest<'_>) {
    match member {
        MemberName::Variable(e) | MemberName::Expr(e) => walk_expr(e, src, out),
        // A written identifier and one the parser invented in its place are
        // both plain member names, and neither can name a class.
        MemberName::Ident(_) | MemberName::Missing(_) => {}
        // `MemberName` is `#[non_exhaustive]`, so this arm is what the
        // compiler requires of a cross-crate `match`, not a spelling the walk
        // declines.
        _ => {}
    }
}

/// Records every name an `#[...]` group mentions: the attribute class itself,
/// and whatever its argument expressions name.
///
/// An attribute is a class reference like any other — `rule:programs/autoload` places it
/// by prefix the same way — but it is the one such reference that reaches no
/// type position and no expression, so without this the file declaring
/// `#[Route(...)]`'s `Route` is never pulled in. Every declaration site that
/// carries a `Vec<AttributeGroup>` is fed through here by the walk that
/// already visits it.
fn walk_attributes(groups: &[AttributeGroup], src: &SourceFile, out: &mut Harvest<'_>) {
    for group in groups {
        for attr in &group.attributes {
            if let Some(name) = &attr.name {
                record_name(name, src, out);
            }
            for field in &attr.fields {
                walk_expr(&field.value, src, out);
            }
        }
    }
}

fn walk_args(args: &CallArgs, src: &SourceFile, out: &mut Harvest<'_>) {
    let CallArgs::List(list) = args else {
        return;
    };
    for Arg { value, .. } in list {
        walk_expr(value, src, out);
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one match arm per AST expression variant, each a couple of lines \
              (mirrors crate::members's own walker)"
)]
fn walk_expr(expr: &Expr, src: &SourceFile, out: &mut Harvest<'_>) {
    macro_rules! e {
        ($expr:expr) => {
            walk_expr($expr, src, out)
        };
    }

    match &expr.kind {
        ExprKind::Require { path } => {
            if let Some(segments) = require_path_segments(path, src, &out.namespace, out.imports())
            {
                out.requires.push((segments, path.span));
            } else {
                out.dynamic.push(path.span);
            }
        }
        // `rule:core-classes/html-template`'s html template carries the same
        // parts an interpolated string does, and a hole in either is an
        // ordinary expression.
        ExprKind::Interpolated(parts) | ExprKind::HtmlTemplate(parts) => {
            for part in parts {
                if let StringPart::Expr(x) = part {
                    e!(x);
                }
            }
        }
        ExprKind::ArrayLiteral(items) => {
            for ArrayItem { key, value, .. } in items {
                if let Some(key) = key {
                    e!(key);
                }
                e!(value);
            }
        }
        ExprKind::Unary { expr, .. }
        | ExprKind::PreIncDec { expr, .. }
        | ExprKind::PostIncDec { expr, .. }
        | ExprKind::Clone(expr)
        | ExprKind::YieldFrom(expr)
        | ExprKind::Print(expr)
        | ExprKind::Throw(expr)
        | ExprKind::Empty(expr)
        | ExprKind::IsInit(expr)
        | ExprKind::Paren(expr) => e!(expr),
        ExprKind::Binary { operands, .. } => {
            e!(&operands.lhs);
            e!(&operands.rhs);
        }
        ExprKind::Assign { sides, .. } => {
            let (target, value) = (&sides.target, &sides.value);
            e!(target);
            e!(value);
        }
        ExprKind::Ternary(parts) => {
            let (cond, then, else_) = (&parts.cond, &parts.then, &parts.else_);
            e!(cond);
            if let Some(then) = then {
                e!(then);
            }
            e!(else_);
        }
        ExprKind::Conversion { expr, ty, .. } => {
            record_written_class_name(expr, ty, src, out);
            e!(expr);
            walk_type(ty, src, out);
        }
        ExprKind::TypeTest { expr, against } => {
            e!(expr);
            match against {
                TestOperand::Type(ty) => walk_type(ty, src, out),
                TestOperand::Value(operand) => e!(operand),
            }
        }
        ExprKind::ConstFetch(name) => record_name(name, src, out),
        ExprKind::Call { callee, args } => {
            e!(callee);
            walk_args(args, src, out);
        }
        ExprKind::MethodCall {
            object,
            method,
            type_args,
            args,
            ..
        } => {
            e!(&object.expr());
            walk_member_name(method, src, out);
            walk_types(type_args, src, out);
            walk_args(args, src, out);
        }
        ExprKind::StaticCall {
            class,
            method,
            type_args,
            args,
        } => {
            if is_program_scan(class, method, src, out) {
                out.scans.push(expr.span);
            }
            e!(&class.expr());
            walk_member_name(method, src, out);
            walk_types(type_args, src, out);
            walk_args(args, src, out);
        }
        ExprKind::PropertyAccess {
            object, property, ..
        } => {
            e!(&object.expr());
            walk_member_name(property, src, out);
        }
        ExprKind::StaticPropertyAccess { class, .. } => e!(&class.expr()),
        ExprKind::ClassConstAccess { class, .. } => e!(&class.expr()),
        ExprKind::ClassNameConst { class } => e!(&class.expr()),
        ExprKind::Index { base, index } => {
            e!(base);
            if let Some(index) = index {
                e!(index);
            }
        }
        ExprKind::New {
            target,
            type_args,
            args,
        } => {
            match target {
                NewTarget::Name(name) => record_name(name, src, out),
                NewTarget::Expr(expr) => e!(expr),
                NewTarget::AnonClass(decl) => {
                    if let Some(extends) = &decl.extends {
                        record_name(extends, src, out);
                    }
                    record_names(&decl.implements, src, out);
                    walk_class_members(&decl.members, src, out);
                }
                // `self`, `static` and `parent` each name the enclosing
                // class, which the file that wrote them already declares.
                NewTarget::SelfTy | NewTarget::StaticTy | NewTarget::ParentTy => {}
                // `NewTarget` is `#[non_exhaustive]`, so this arm is what the
                // compiler requires of a cross-crate `match`, not a target
                // the walk declines.
                _ => {}
            }
            walk_types(type_args, src, out);
            walk_args(args, src, out);
        }
        ExprKind::Fn(fn_expr) => {
            walk_params(&fn_expr.params, src, out);
            if let Some(ty) = &fn_expr.return_type {
                walk_type(ty, src, out);
            }
            match &fn_expr.body {
                FnBody::Block(block) => walk_block(block, src, out),
                FnBody::Expr(body) => e!(body),
            }
        }
        ExprKind::Catch { guarded, arms } => {
            e!(guarded);
            for arm in arms {
                walk_type(&arm.ty, src, out);
                e!(&arm.body);
            }
        }
        ExprKind::Match { subject, arms } => {
            e!(subject);
            for arm in arms {
                if let Some(conds) = &arm.conditions {
                    for cond in conds {
                        e!(cond);
                    }
                }
                e!(&arm.body);
            }
        }
        ExprKind::Yield { key, value } => {
            if let Some(key) = key {
                e!(key);
            }
            if let Some(value) = value {
                e!(value);
            }
        }
        ExprKind::Exit(Some(x)) => e!(x),
        ExprKind::Isset(xs) => {
            for x in xs {
                e!(x);
            }
        }
        ExprKind::SpawnScript { path, options } => {
            e!(path);
            for option in options {
                e!(&option.value);
            }
        }
        ExprKind::Await(inner) => e!(inner),
        ExprKind::AnonObject(fields) => {
            for field in fields {
                e!(&field.value);
            }
        }
        // A scalar literal, a variable, the three class keywords, a valueless
        // `exit` and a recovery placeholder each name nothing.
        ExprKind::Null
        | ExprKind::Bool(_)
        | ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Duration(_)
        | ExprKind::Str(_)
        | ExprKind::Variable(_)
        | ExprKind::SelfExpr
        | ExprKind::StaticExpr
        | ExprKind::ParentExpr
        | ExprKind::Exit(None)
        | ExprKind::Error(_) => {}
        // `ExprKind` is `#[non_exhaustive]`, so this arm is what the compiler
        // requires of a cross-crate `match`, not an expression the walk
        // declines.
        _ => {}
    }
}

/// One piece of a statically known `require` path: literal text, or the class
/// constant whose value stands there.
///
/// A path is kept as segments rather than as a finished string because the
/// constant half cannot be answered where the path is read: the class
/// declaring it may live in a file a `require` earlier in this same file
/// loads. So the read records what it saw, and [`resolve_segments`] answers it
/// against the [`ConstTable`] as it stands when that path's own target is
/// resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Segment {
    /// Cooked literal text, escapes and all.
    Text(String),
    /// `Class::CONST`, as the resolved class and the constant's written name.
    Const(QName, String),
}

/// The constants a `require` path may name, keyed by the class declaring them:
/// `Paths::LIB` is `table[Paths]["LIB"]`.
///
/// Only the ones that fold are in here. A constant whose value is not literal
/// text — an `int`, an array, an interpolation, a call — is not a path segment
/// at all, so leaving it out is what makes a missing entry mean "this path is
/// not statically known" and nothing narrower.
type ConstTable = FxHashMap<QName, FxHashMap<String, String>>;

/// Fills `out` with every foldable constant one file declares, in declaration
/// order — so a constant naming one declared above it resolves, and one naming
/// a constant below it does not.
///
/// A pass of its own rather than part of [`find_written_requires`], because it
/// reads declaration positions alone: the `namespace`/`use` sequence a class
/// name resolves through, the class and interface declarations, and their
/// `const` members. That is what lets a whole file's constants be in the table
/// before the first of its `require` paths is folded. An `enum`'s members are
/// not read, because `rule:enums/no-class-machinery` refuses a constant on one.
/// The file's `use` maps are the ones the resolver built when it collected it.
fn collect_consts(stmts: &[Stmt], src: &SourceFile, uses: &UseMaps, out: &mut ConstTable) {
    let mut namespace: Cow<'_, [String]> = Cow::Borrowed(&[]);
    collect_consts_in(stmts, src, &mut namespace, uses, out);
}

/// [`collect_consts`] over one statement sequence, carrying the namespace in
/// force through it the way [`Harvest`] carries it for the name walk. The
/// imports in force at each statement are `uses`' map before it, and a
/// `namespace` line's segments are the ones `uses` split.
fn collect_consts_in<'a>(
    stmts: &[Stmt],
    src: &SourceFile,
    namespace: &mut Cow<'a, [String]>,
    uses: &'a UseMaps,
    out: &mut ConstTable,
) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::NamespaceDecl(NamespaceDecl { body, .. }) => {
                let outer_ns = std::mem::replace(namespace, uses.namespace_of(stmt, src));
                // A `namespace Name { ... }` block hands the enclosing
                // sequence back its namespace; a bare `namespace Name;`
                // changes it for the rest of the file, which is what *not*
                // restoring it does.
                if let Some(block) = body {
                    collect_consts_in(&block.stmts, src, namespace, uses, out);
                    *namespace = outer_ns;
                }
            }
            StmtKind::ClassDecl(decl) => {
                let imports = uses.before(stmt);
                collect_class_consts(&decl.name, &decl.members, src, namespace, imports, out);
            }
            StmtKind::InterfaceDecl(decl) => {
                let imports = uses.before(stmt);
                collect_class_consts(&decl.name, &decl.members, src, namespace, imports, out);
            }
            // Nothing else declares a constant a path can name. A statement
            // that *nests* a declaration is not read either: a class written
            // inside a block is not the shape this folder answers for, and a
            // path naming its constant stays dynamic.
            _ => {}
        }
    }
}

/// Records the foldable constants of one class or interface declaration under
/// the [`QName`] it declares, the same name [`crate::resolve`] enters in the
/// symbol table.
///
/// Each value is folded against `out` as it stands, which is what keeps the
/// declaration order above meaningful and makes a constant naming itself, or a
/// pair naming each other, terminate with no entry rather than recursing.
fn collect_class_consts(
    declared: &Name,
    members: &[ClassMember],
    src: &SourceFile,
    namespace: &[String],
    imports: &FxHashMap<String, QName>,
    out: &mut ConstTable,
) {
    let Some(text) = src.span_text(declared.span) else {
        return;
    };
    // The class's name is built at its first foldable constant, so a class
    // with none builds no name.
    let mut class: Option<QName> = None;
    for member in members {
        let ClassMemberKind::Const(constant) = &member.kind else {
            continue;
        };
        let Some(name) = src.span_text(constant.name) else {
            continue;
        };
        let Some(segments) = require_path_segments(&constant.value, src, namespace, imports) else {
            continue;
        };
        let Some(value) = resolve_segments(&segments, out) else {
            continue;
        };
        let class = class.get_or_insert_with(|| QName::join(namespace, text));
        out.entry(class.clone())
            .or_default()
            .insert(name.to_owned(), value);
    }
}

/// Reports a `require` whose path is not statically known at that path.
fn report_not_static(span: Span, diags: &mut Diagnostics) {
    diags.report(
        Diagnostic::error(
            code::E_REQUIRE_PATH_NOT_STATIC,
            "the path of this `require` is not known while compiling",
        )
        .with_primary(span, "no file can be loaded for this path")
        .with_help(
            "write the path as text, such as `require './autoload.nvs';`. A relative path starts \
             from the folder of the file that contains the `require`",
        ),
    );
}

/// Joins a path's segments into the one path text they denote, or `None` when a
/// constant among them is not in `consts`, which makes the path not statically
/// known, as a variable in it does.
fn resolve_segments(segments: &[Segment], consts: &ConstTable) -> Option<String> {
    let mut path = String::new();
    for segment in segments {
        match segment {
            Segment::Text(text) => path.push_str(text),
            Segment::Const(class, name) => path.push_str(consts.get(class)?.get(name.as_str())?),
        }
    }
    Some(path)
}

/// Reads the segments a `require` path is built out of, if every one of them is
/// statically known — unwrapping any surrounding `(...)` first, so
/// `require ('config.nvs');` resolves the same as `require 'config.nvs';`.
///
/// Three spellings are a segment and nothing else is. A plain `'...'`/`"..."`
/// token is literal text. A `Class::CONST` whose class side is a written name
/// is that constant, resolved through the namespace and imports in force here
/// exactly as [`record_name`] resolves any other written name. And a `.`
/// between two halves that are themselves segments is their concatenation:
/// `require __DIR__` is not the spelling Novis has, so a program building a
/// path out of a prefix writes the prefix as a literal or a constant and
/// concatenates, and folding the operator here is what keeps that program's
/// target statically known. A chain of any length resolves, and one dynamic
/// operand anywhere in it makes the whole path not statically known.
fn require_path_segments(
    expr: &Expr,
    src: &SourceFile,
    namespace: &[String],
    imports: &FxHashMap<String, QName>,
) -> Option<Vec<Segment>> {
    let mut inner = expr;
    while let ExprKind::Paren(next) = &inner.kind {
        inner = next;
    }
    match &inner.kind {
        ExprKind::Str(span) => Some(vec![Segment::Text(cook_quoted(src, *span)?)]),
        ExprKind::ClassConstAccess { class, name } => {
            let ClassTarget::Name(written) = class else {
                return None;
            };
            let class =
                crate::hierarchy::resolve_ref(src.span_text(written.span)?, namespace, imports);
            Some(vec![Segment::Const(
                class,
                src.span_text(*name)?.to_owned(),
            )])
        }
        ExprKind::Binary {
            op: BinaryOp::Concat,
            operands,
        } => {
            let mut folded = require_path_segments(&operands.lhs, src, namespace, imports)?;
            folded.extend(require_path_segments(
                &operands.rhs,
                src,
                namespace,
                imports,
            )?);
            Some(folded)
        }
        _ => None,
    }
}

/// Cooks a lexed string token into its value, for the two spellings a
/// `require` resolves statically.
///
/// The cooking itself is [`nvs_syntax::string_lit::cook_string_literal`] — the
/// front end's one escape grammar, so a path and an ordinary string literal
/// written the same way denote the same bytes, octal, hex and `\u{...}`
/// escapes included. What this adds is the *spelling* filter: a heredoc/nowdoc
/// token's raw text starts with `<`, and that falls through to `None`, which is
/// not a statically known path.
///
/// A literal whose escapes do not fully cook — a `\u{...}` past the Unicode
/// ceiling, a byte escape that is not valid UTF-8 — still yields a value here,
/// the same best-effort one the checker keeps checking against; the escape's
/// own diagnostic belongs to `nvs_types::expr`'s `ExprKind::Str` arm, and a
/// best-effort path that names no file is already
/// `code::E_REQUIRE_TARGET_NOT_FOUND`'s case.
pub(crate) fn cook_quoted(src: &SourceFile, span: Span) -> Option<String> {
    let raw = src.span_text(span)?;
    let quote = raw.chars().next()?;
    if quote != '\'' && quote != '"' || raw.len() < 2 || !raw.ends_with(quote) {
        return None;
    }
    Some(nvs_syntax::string_lit::cook_string_literal(src, span))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use nvs_diagnostics::SourceMap;

    use super::*;

    struct TempDir {
        path: nvs_repo::Scratch,
    }

    impl TempDir {
        fn new(name: &str) -> Self {
            Self {
                path: nvs_repo::scratch(&format!("hir-requires-{name}")),
            }
        }

        fn write(&self, name: &str, contents: &str) -> PathBuf {
            let path = self.path.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create fixture directory");
            }
            fs::write(&path, contents).expect("write fixture");
            path
        }
    }

    fn resolve_entry(dir: &TempDir, entry_name: &str) -> (Module, Diagnostics) {
        let (module, _loaded, _map, diags) = resolve_entry_loaded(dir, entry_name);
        (module, diags)
    }

    /// The same walk, keeping what `resolve_entry` throws away: the files it
    /// loaded, and the [`SourceMap`] their [`SourceId`]s index into.
    fn resolve_entry_loaded(
        dir: &TempDir,
        entry_name: &str,
    ) -> (Module, Vec<Loaded>, SourceMap, Diagnostics) {
        let mut map = SourceMap::new();
        let entry_path = dir.path.join(entry_name);
        let entry_id = map.load(&entry_path).expect("load entry fixture");
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(entry_id), &mut diags);
        let (module, loaded, _autoload) =
            resolve_program(entry_id, stmts, &mut map, CoreRoster::Trusted, &mut diags);
        (module, loaded, map, diags)
    }

    /// A [`Parses`] that keeps every parse it made by path, with the
    /// diagnostics it reported, and counts the files it parsed.
    #[derive(Default)]
    struct Recorder {
        kept: FxHashMap<PathBuf, (Arc<Vec<Stmt>>, Vec<Diagnostic>)>,
        parsed: usize,
    }

    impl Parses for Recorder {
        fn parse(&mut self, src: &SourceFile, diags: &mut Diagnostics) -> Arc<Vec<Stmt>> {
            let key = src.path().expect("a fixture is on disk").to_path_buf();
            if let Some((stmts, reported)) = self.kept.get(&key) {
                for diagnostic in reported {
                    diags.report(diagnostic.clone());
                }
                return Arc::clone(stmts);
            }
            self.parsed += 1;
            let mut own = Diagnostics::new();
            let stmts = Arc::new(parse_file(src, &mut own));
            check_declarations(&stmts, src, &mut own);
            for diagnostic in own.iter() {
                diags.report(diagnostic.clone());
            }
            self.kept
                .insert(key, (Arc::clone(&stmts), own.iter().cloned().collect()));
            stmts
        }
    }

    /// The walk from `entry_name`, in a new map, with every file after the
    /// entry parsed by `parses`.
    fn walk_with(
        dir: &TempDir,
        entry_name: &str,
        parses: &mut Recorder,
    ) -> (Module, Vec<Loaded>, Diagnostics) {
        let mut map = SourceMap::new();
        let entry_id = map
            .load(dir.path.join(entry_name))
            .expect("load entry fixture");
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(entry_id), &mut diags);
        let (module, loaded, _autoload) = resolve_program_linted(
            entry_id,
            stmts,
            &mut map,
            CoreRoster::Trusted,
            &mut diags,
            Asked::default(),
            &[],
            &Lent::default(),
            &[],
            Some(parses),
        );
        (module, loaded, diags)
    }

    /// The editor's parse cache, as the walk sees it: a second walk over the
    /// same graph takes every file after the entry from the cache, parses
    /// none, and resolves the same program.
    #[test]
    fn a_walk_takes_a_cached_parse_and_parses_no_file_it_was_given() {
        let dir = TempDir::new("cached-parse");
        dir.write("shared.nvs", "<?nvs\nclass Shared {}\n");
        dir.write(
            "a.nvs",
            "<?nvs\nrequire 'shared.nvs';\nclass A extends Shared {}\n",
        );
        dir.write(
            "main.nvs",
            "<?nvs\nrequire 'a.nvs';\nrequire 'shared.nvs';\nA $a = new A();\n",
        );
        let mut parses = Recorder::default();

        let (first, first_loaded, first_diags) = walk_with(&dir, "main.nvs", &mut parses);
        assert!(!first_diags.has_errors(), "the fixture is clean");
        assert_eq!(first_loaded.len(), 3, "main, a and shared");
        assert_eq!(
            parses.parsed, 2,
            "the walk parsed the two files after the entry"
        );

        let (second, second_loaded, second_diags) = walk_with(&dir, "main.nvs", &mut parses);
        assert_eq!(
            parses.parsed, 2,
            "the second walk parsed no file it was given"
        );
        assert!(!second_diags.has_errors());
        for file in second_loaded.iter().skip(1) {
            assert!(
                parses
                    .kept
                    .values()
                    .any(|(kept, _)| Arc::ptr_eq(kept, &file.stmts)),
                "a loaded file's statements are the cached ones"
            );
        }
        for name in ["A", "Shared"] {
            let name = QName::parse(name);
            assert_eq!(
                first.symbols.contains(&name),
                second.symbols.contains(&name),
                "both walks resolve `{name:?}` the same way"
            );
            assert!(second.symbols.contains(&name));
        }
    }

    /// A cached parse reports what its parse reported, so an editor shows a
    /// required file's syntax error after a keystroke in another file.
    #[test]
    fn a_cached_parse_replays_its_parse_diagnostics() {
        let dir = TempDir::new("cached-diagnostics");
        dir.write("broken.nvs", "<?nvs\nclass Broken {\n");
        dir.write("main.nvs", "<?nvs\nrequire 'broken.nvs';\necho 1;\n");
        let mut parses = Recorder::default();
        let codes = |diags: &Diagnostics| -> Vec<String> {
            diags
                .iter()
                .map(|diag| format!("{:?} {}", diag.code, diag.message))
                .collect()
        };

        let (_, _, first) = walk_with(&dir, "main.nvs", &mut parses);
        assert!(first.has_errors(), "the required file does not parse");
        let (_, _, second) = walk_with(&dir, "main.nvs", &mut parses);
        assert_eq!(parses.parsed, 1, "the second walk took the cached parse");
        assert_eq!(
            codes(&second),
            codes(&first),
            "the cached parse reports the same"
        );
    }

    /// The edge `nvs-ir` cannot re-derive: which file a written `require`
    /// actually named. Two files require the same target, so one of those
    /// edges is recorded from the already-loaded branch rather than
    /// from the load itself, and both must still name the one `SourceId`
    /// that file was loaded as — the whole point of keeping `by_path`
    /// beside `done`. The target that does not exist contributes none.
    #[test]
    fn every_resolved_require_records_the_file_it_named() {
        let dir = TempDir::new("edges");
        dir.write("shared.nvs", "<?nvs\nclass Shared {}\n");
        dir.write("a.nvs", "<?nvs\nrequire 'shared.nvs';\nclass A {}\n");
        dir.write("b.nvs", "<?nvs\nrequire 'shared.nvs';\nclass B {}\n");
        dir.write(
            "main.nvs",
            "<?nvs
require 'a.nvs';
require 'b.nvs';
require 'nope.nvs';
",
        );

        let (_, loaded, map, _diags) = resolve_entry_loaded(&dir, "main.nvs");
        let name_of = |id: SourceId| -> String {
            map.file(id)
                .path()
                .and_then(Path::file_name)
                .expect("every fixture was loaded from disk")
                .to_string_lossy()
                .into_owned()
        };

        let mut edges: Vec<(String, String)> = Vec::new();
        for file in &loaded {
            for &(span, target) in &file.requires {
                // The span is the key `nvs-ir` will look this up by, so it
                // has to belong to the file that wrote the `require`.
                assert_eq!(span.file, file.id, "a require's span is its own file's");
                edges.push((name_of(file.id), name_of(target)));
            }
        }
        edges.sort();

        assert_eq!(
            edges,
            [
                ("a.nvs".to_owned(), "shared.nvs".to_owned()),
                ("b.nvs".to_owned(), "shared.nvs".to_owned()),
                ("main.nvs".to_owned(), "a.nvs".to_owned()),
                ("main.nvs".to_owned(), "b.nvs".to_owned()),
            ]
        );
    }

    /// `rule:programs/path-case`'s whole point, stated as the invariant that holds on
    /// every OS: a mis-cased `require` never compiles clean. *Which*
    /// diagnostic it gets is the filesystem's business — Linux never finds
    /// the file at all, Windows/macOS find it and reject the spelling.
    #[test]
    fn a_mis_cased_require_never_compiles_clean() {
        let dir = TempDir::new("case");
        dir.write(
            "Lib.nvs",
            "<?nvs
class Helper {}
",
        );
        dir.write(
            "main.nvs",
            "<?nvs
require 'lib.nvs';
",
        );

        let (_, diags) = resolve_entry(&dir, "main.nvs");
        let codes: Vec<_> = diags.iter().filter_map(|d| d.code).collect();
        assert!(
            codes.contains(&code::E_REQUIRE_PATH_CASE_MISMATCH)
                || codes.contains(&code::E_REQUIRE_TARGET_NOT_FOUND),
            "expected a case-mismatch or not-found diagnostic, got {diags:?}"
        );
    }

    #[test]
    fn an_exactly_spelled_require_in_a_subdirectory_is_clean() {
        let dir = TempDir::new("subdir");
        fs::create_dir_all(dir.path.join("Lib")).expect("create subdir");
        dir.write(
            "Lib/Helper.nvs",
            "<?nvs
class Helper {}
",
        );
        dir.write(
            "main.nvs",
            "<?nvs
require './Lib/Helper.nvs';
",
        );

        let (module, diags) = resolve_entry(&dir, "main.nvs");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(
            module
                .symbols
                .contains(&crate::qname::QName::parse("Helper"))
        );
    }

    /// A `require` path is a string literal, so it denotes exactly what the
    /// front end's one escape grammar says a string literal denotes
    /// ([`nvs_syntax::string_lit`], the routine the checker diagnoses through
    /// and the lowering emits from). Asserted as agreement on both sides of
    /// the grammar rather than on one decoded byte: the target is named with
    /// the three escapes only the full cooker decodes — hex, octal and
    /// `\u{...}` — and a single-quoted literal, which has exactly two escapes,
    /// still leaves `\x61` the four characters written.
    #[test]
    fn a_require_path_decodes_every_escape_its_string_does() {
        let dir = TempDir::new("escapes");
        dir.write(
            "esc-aBé.nvs",
            "<?nvs
class Escaped {}
",
        );
        dir.write(
            "main.nvs",
            r#"<?nvs
require "esc-\x61\102\u{e9}.nvs";
"#,
        );

        let (module, diags) = resolve_entry(&dir, "main.nvs");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(
            module
                .symbols
                .contains(&crate::qname::QName::parse("Escaped")),
            "the hex/octal/unicode-escaped path named no file"
        );

        let single = TempDir::new("escapes-single");
        single.write(
            "esc-a.nvs",
            "<?nvs
class Unreached {}
",
        );
        single.write("main.nvs", "<?nvs\nrequire 'esc-\\x61.nvs';\n");

        let (module, diags) = resolve_entry(&single, "main.nvs");
        assert!(diags.has_errors(), "a single-quoted `\\x61` cooked");
        assert!(
            !module
                .symbols
                .contains(&crate::qname::QName::parse("Unreached"))
        );
    }

    /// `check_path_case` drives off two paths it is handed, so its whole
    /// decision table is testable without a case-insensitive filesystem to
    /// run on.
    #[test]
    fn check_path_case_only_fires_on_a_pure_case_difference() {
        fn run(base: &str, literal: &str, canonical: &str) -> bool {
            let mut map = SourceMap::new();
            let id = map.add("case.nvs", "");
            let mut diags = Diagnostics::new();
            check_path_case(
                Path::new(base),
                literal,
                Path::new(canonical),
                Span::new(id, 0, 0),
                &mut diags,
            );
            diags.has_errors()
        }

        // The case this check exists for, at the file and at a directory.
        assert!(run("/app", "lib.nvs", "/app/Lib.nvs"));
        assert!(run("/app", "lib/helper.nvs", "/app/Lib/helper.nvs"));
        // `.` and `..` are replayed, not compared.
        assert!(run("/app/src", "../lib.nvs", "/app/Lib.nvs"));
        assert!(!run("/app/src", "./lib.nvs", "/app/src/lib.nvs"));
        // An exact spelling, and a difference that is not one of case (a
        // symlink resolved elsewhere), are both silent.
        assert!(!run("/app", "Lib.nvs", "/app/Lib.nvs"));
        assert!(!run("/app", "lib.nvs", "/app/other.nvs"));
        assert!(!run("/app", "lib.nvs", "/elsewhere/deeper/Lib.nvs"));
        // A component `base` contributed is never reported: how the entry
        // file was spelled on the command line is not this diagnostic's
        // business.
        assert!(!run("/App", "lib.nvs", "/app/lib.nvs"));
    }

    #[test]
    fn a_literal_require_merges_the_target_files_declarations() {
        let dir = TempDir::new("merge");
        dir.write("lib.nvs", "<?nvs\nclass Helper {}\n");
        dir.write("main.nvs", "<?nvs\nrequire 'lib.nvs';\nclass App {}\n");

        let (module, diags) = resolve_entry(&dir, "main.nvs");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(
            module
                .symbols
                .contains(&crate::qname::QName::parse("Helper"))
        );
        assert!(module.symbols.contains(&crate::qname::QName::parse("App")));
    }

    #[test]
    fn a_concatenated_literal_require_resolves_like_one_literal() {
        let dir = TempDir::new("concat");
        dir.write("lib/db.nvs", "<?nvs\nclass Db {}\n");
        dir.write("main.nvs", "<?nvs\nrequire 'lib/' . 'db' . '.nvs';\n");

        let (module, diags) = resolve_entry(&dir, "main.nvs");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(module.symbols.contains(&crate::qname::QName::parse("Db")));
    }

    #[test]
    fn a_concatenation_with_a_dynamic_half_is_not_static() {
        let dir = TempDir::new("concat-dynamic");
        dir.write("lib/db.nvs", "<?nvs\nclass Db {}\n");
        dir.write(
            "main.nvs",
            "<?nvs\n$name = 'db';\nrequire 'lib/' . $name . '.nvs';\n",
        );

        let (module, diags) = resolve_entry(&dir, "main.nvs");
        assert_not_static(&diags);
        assert!(
            !module.symbols.contains(&crate::qname::QName::parse("Db")),
            "a dynamic operand makes the whole path not statically known"
        );
    }

    #[test]
    fn a_require_path_folds_a_const_and_a_literal_concatenation() {
        let dir = TempDir::new("concat-const");
        dir.write("lib/db.nvs", "<?nvs\nclass Db {}\n");
        dir.write(
            "main.nvs",
            "<?nvs\nclass Paths { public const string LIB = 'lib/'; }\nrequire Paths::LIB . 'db.nvs';\n",
        );

        let (module, diags) = resolve_entry(&dir, "main.nvs");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(
            module.symbols.contains(&crate::qname::QName::parse("Db")),
            "a constant the file declares folds like the literal it holds"
        );
    }

    #[test]
    fn a_const_an_earlier_require_loaded_folds_the_next_path() {
        let dir = TempDir::new("concat-const-earlier");
        dir.write(
            "paths.nvs",
            "<?nvs\nclass Paths { public const string LIB = 'lib/'; }\n",
        );
        dir.write("lib/db.nvs", "<?nvs\nclass Db {}\n");
        dir.write(
            "main.nvs",
            "<?nvs\nrequire 'paths.nvs';\nrequire Paths::LIB . 'db.nvs';\n",
        );

        let (module, diags) = resolve_entry(&dir, "main.nvs");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(
            module.symbols.contains(&crate::qname::QName::parse("Db")),
            "the folder reads each file as the walk reaches it, in target order"
        );
    }

    #[test]
    fn a_require_path_naming_an_undeclared_const_is_not_static() {
        let dir = TempDir::new("concat-const-unknown");
        dir.write("lib/db.nvs", "<?nvs\nclass Db {}\n");
        dir.write("main.nvs", "<?nvs\nrequire Paths::LIB . 'db.nvs';\n");

        // `Paths` itself is `E0303` beside it, at the class name.
        let (module, diags) = resolve_entry(&dir, "main.nvs");
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_REQUIRE_PATH_NOT_STATIC)),
            "{diags:?}"
        );
        assert!(
            !module.symbols.contains(&crate::qname::QName::parse("Db")),
            "a constant no file walked declares loads nothing"
        );
    }

    #[test]
    fn a_required_class_is_visible_to_member_resolution() {
        let dir = TempDir::new("members");
        dir.write(
            "lib.nvs",
            "<?nvs\nclass Helper { public static function go(): void {} }\n",
        );
        dir.write(
            "main.nvs",
            "<?nvs\nrequire 'lib.nvs';\nclass App { function run(): void { Helper::go(); } }\n",
        );

        let (_module, diags) = resolve_entry(&dir, "main.nvs");
        assert!(!diags.has_errors(), "{diags:?}");
    }

    #[test]
    fn a_missing_require_target_is_diagnosed() {
        let dir = TempDir::new("missing");
        dir.write("main.nvs", "<?nvs\nrequire 'nope.nvs';\n");

        let (_module, diags) = resolve_entry(&dir, "main.nvs");
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_REQUIRE_TARGET_NOT_FOUND)),
            "{diags:?}"
        );
    }

    #[test]
    fn a_direct_require_cycle_is_diagnosed_not_looped() {
        let dir = TempDir::new("cycle");
        dir.write("a.nvs", "<?nvs\nrequire 'b.nvs';\n");
        dir.write("b.nvs", "<?nvs\nrequire 'a.nvs';\n");

        let (_module, diags) = resolve_entry(&dir, "a.nvs");
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_CIRCULAR_REQUIRE)),
            "{diags:?}"
        );
    }

    #[test]
    fn a_diamond_require_collects_the_shared_target_once() {
        let dir = TempDir::new("diamond");
        dir.write("d.nvs", "<?nvs\nclass Shared {}\n");
        dir.write("b.nvs", "<?nvs\nrequire 'd.nvs';\nclass B {}\n");
        dir.write("c.nvs", "<?nvs\nrequire 'd.nvs';\nclass C {}\n");
        dir.write(
            "main.nvs",
            "<?nvs\nrequire 'b.nvs';\nrequire 'c.nvs';\nclass App {}\n",
        );

        let (module, diags) = resolve_entry(&dir, "main.nvs");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(
            module
                .symbols
                .contains(&crate::qname::QName::parse("Shared"))
        );
    }

    /// The contract [`resolve_program`]'s callers rely on: the entry file is
    /// first, every file in the graph is there exactly once, and each carries
    /// its own parsed statements. The order of the rest is the walk's and is
    /// deterministic, but only the entry's position is a promise — a caller
    /// that needs more than "entry first" should say so here.
    #[test]
    fn the_walk_hands_back_every_file_it_loaded_entry_first() {
        let dir = TempDir::new("loaded");
        dir.write("d.nvs", "<?nvs\nclass Shared {}\n");
        dir.write("b.nvs", "<?nvs\nrequire 'd.nvs';\nclass B {}\n");
        dir.write("c.nvs", "<?nvs\nrequire 'd.nvs';\nclass C {}\n");
        dir.write(
            "main.nvs",
            "<?nvs\nrequire 'b.nvs';\nrequire 'c.nvs';\nclass App {}\n",
        );

        let (_module, loaded, map, diags) = resolve_entry_loaded(&dir, "main.nvs");
        assert!(!diags.has_errors(), "{diags:?}");

        let names: Vec<String> = loaded
            .iter()
            .map(|file| {
                assert!(!file.stmts.is_empty(), "a loaded file kept no statements");
                map.file(file.id)
                    .path()
                    .and_then(|p| p.file_name())
                    .expect("every fixture has an on-disk name")
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();

        assert_eq!(
            names[0], "main.nvs",
            "the entry file comes first: {names:?}"
        );
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(sorted, ["b.nvs", "c.nvs", "d.nvs", "main.nvs"], "{names:?}");
    }

    #[test]
    fn a_require_of_a_variable_is_not_static() {
        let dir = TempDir::new("dynamic");
        dir.write(
            "main.nvs",
            "<?nvs\nstring $path = 'lib.nvs';\nrequire $path;\n",
        );

        let (_module, diags) = resolve_entry(&dir, "main.nvs");
        assert_not_static(&diags);
    }

    #[test]
    fn a_require_of_a_call_joined_with_a_literal_is_not_static() {
        let dir = TempDir::new("dynamic-call");
        dir.write("autoload.nvs", "<?nvs\n");
        dir.write(
            "main.nvs",
            "<?nvs\nrequire Core\\Path::thisDirectory() . '/autoload.nvs';\n",
        );

        let (_module, diags) = resolve_entry(&dir, "main.nvs");
        assert_not_static(&diags);
    }

    /// One `E_REQUIRE_PATH_NOT_STATIC`, and no other error from the walk.
    fn assert_not_static(diags: &Diagnostics) {
        let codes: Vec<_> = diags.iter().filter_map(|d| d.code).collect();
        assert_eq!(codes, [code::E_REQUIRE_PATH_NOT_STATIC], "{diags:?}");
    }

    #[test]
    fn a_require_with_no_on_disk_path_reports_nothing_and_throws_when_reached() {
        let mut map = SourceMap::new();
        let id = map.add("virtual.nvs", "<?nvs\nrequire 'lib.nvs';\n");
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(id), &mut diags);
        let (_module, _loaded, _autoload) =
            resolve_program(id, stmts, &mut map, CoreRoster::Trusted, &mut diags);
        assert!(!diags.has_errors(), "{diags:?}");
    }

    /// `rule:packaging/an-extension-package-carries-two-payloads`: the class
    /// `Shop\Ledger` carries `Ledger/Receipt.nvs`, so `Shop\Ledger\Receipt`
    /// resolves with no `autoload` line, and only once the program names it.
    #[test]
    fn an_extension_namespace_resolves_through_autoload_with_no_line_written() {
        let ledger = |text: &str| ExtensionClass {
            name: QName::parse("Shop\\Ledger"),
            methods: vec!["echoString".to_owned()],
            consts: Vec::new(),
            source: vec![crate::symbol::ExtensionFile {
                path: "Ledger/Receipt.nvs".to_owned(),
                text: text.into(),
            }],
            component: None,
        };
        let resolve = |entry: &str, class: ExtensionClass| {
            let mut map = SourceMap::new();
            let id = map.add("main.nvs", entry);
            let mut diags = Diagnostics::new();
            let stmts = parse_file(map.file(id), &mut diags);
            let (module, loaded, _) = resolve_program_linted(
                id,
                stmts,
                &mut map,
                CoreRoster::Trusted,
                &mut diags,
                Asked::default(),
                &[],
                &Lent::default(),
                &[class],
                None,
            );
            (module, loaded.len(), diags)
        };
        let receipt = "<?nvs\nnamespace Shop\\Ledger;\n\nclass Receipt {\n    public static function line(): string {\n        return \"\";\n    }\n}\n";
        let receipt_name = QName::parse("Shop\\Ledger\\Receipt");

        let (module, files, diags) = resolve(
            "<?nvs\necho Shop\\Ledger\\Receipt::line();\n",
            ledger(receipt),
        );
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(module.symbols.contains(&receipt_name));
        assert_eq!(files, 2);

        let (module, files, diags) = resolve("<?nvs\necho 1;\n", ledger(receipt));
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(!module.symbols.contains(&receipt_name));
        assert_eq!(files, 1, "a file nothing names is never read");

        let (_, _, diags) = resolve(
            "<?nvs\necho Shop\\Ledger\\Receipt::line();\n",
            ledger("<?nvs\nnamespace Shop\\Ledger;\n\nclass Note {}\n"),
        );
        assert!(
            diags.has_errors(),
            "a carried file is held to the name its path gives it"
        );
    }

    /// A program that names anything under a built-in component's namespace
    /// records that component, whether or not the name is declared, and a
    /// program that names nothing there records none.
    #[test]
    fn a_name_under_a_built_in_namespace_records_its_component() {
        let ledger = ExtensionClass {
            name: QName::parse("Shop\\Ledger"),
            methods: vec!["total".to_owned()],
            consts: Vec::new(),
            source: Vec::new(),
            component: Some("ledger".to_owned()),
        };
        let resolve = |entry: &str| {
            let mut map = SourceMap::new();
            let id = map.add("main.nvs", entry);
            let mut diags = Diagnostics::new();
            let stmts = parse_file(map.file(id), &mut diags);
            let ((), lines) = nvs_footprint::capture(|| {
                drop(resolve_program_linted(
                    id,
                    stmts,
                    &mut map,
                    CoreRoster::Trusted,
                    &mut diags,
                    Asked::default(),
                    &[],
                    &Lent::default(),
                    std::slice::from_ref(&ledger),
                    None,
                ));
            });
            lines
        };
        let component = |lines: &[String]| lines.iter().any(|l| l == "component\tledger");

        assert!(component(&resolve("<?nvs\necho Shop\\Ledger::total();\n")));
        assert!(component(&resolve(
            "<?nvs\necho Shop\\Ledger\\Missing::line();\n"
        )));
        assert!(!component(&resolve("<?nvs\necho 1;\n")));
    }

    // --- `rule:programs/no-runtime-autoload`: the autoload map ----------------------------------------

    /// A [`Site`] over `dir` that adds every feature, with one throwaway span
    /// for the declaration and each of its literals: every assertion below is
    /// about which file was found, never about where the declaration sat.
    fn site(dir: &TempDir, id: SourceId, kind: impl FnOnce(Span) -> autoload::SiteKind) -> Site {
        line(dir, id, &autoload::Feature::ALL, kind)
    }

    /// A [`Site`] over `dir` whose bag adds `features`, each a key written
    /// `true` at the line's span.
    fn line(
        dir: &TempDir,
        id: SourceId,
        features: &[autoload::Feature],
        kind: impl FnOnce(Span) -> autoload::SiteKind,
    ) -> Site {
        let span = Span::at(id, 0);
        Site {
            base_dir: dir.path.to_path_buf(),
            kind: kind(span),
            span,
            keys: features
                .iter()
                .map(|feature| autoload::Key {
                    name: feature.key().to_owned(),
                    span,
                    removal: span,
                    value: true,
                })
                .collect(),
            listed: false,
            route_path: None,
        }
    }

    fn prefix(prefix: &str, roots: &[&str]) -> impl FnOnce(Span) -> autoload::SiteKind {
        let prefix = prefix.to_owned();
        let roots: Vec<String> = roots.iter().map(|r| (*r).to_owned()).collect();
        move |span| autoload::SiteKind::Prefix {
            prefix,
            literal: span,
            roots: roots.into_iter().map(|root| (root, span)).collect(),
        }
    }

    /// A path with a `*`, behind `prefix` when one is given.
    fn glob(prefix: Option<&str>, glob: &str) -> impl FnOnce(Span) -> autoload::SiteKind {
        let prefix = prefix.map(str::to_owned);
        let glob = glob.to_owned();
        move |literal| autoload::SiteKind::Discover {
            prefix: prefix.map(|prefix| (prefix, literal)),
            glob,
            literal,
        }
    }

    fn scratch_id(map: &mut SourceMap) -> SourceId {
        map.add("autoload.nvs", "")
    }

    /// `AutoloadMap::loads_file` answers off the path alone, the way
    /// `resolve` would land the name: under the longest prefix, at one of its
    /// roots, never through a links root, and through a `discover` root too
    /// (`rule:programs/autoload`).
    #[test]
    fn the_map_says_which_indexed_file_it_loads() {
        let dir = TempDir::new("autoload-loads-file");
        for file in [
            "fw/Kernel.nvs",
            "fw/Http/Request.nvs",
            "http/Request.nvs",
            "other/Kernel.nvs",
            "blog/Post.nvs",
            "mods/Shop/src/Cart.nvs",
        ] {
            dir.write(file, "<?nvs\n");
        }
        let at = |relative: &str| dir.path.join(relative).canonicalize().expect("fixture");

        let mut map = SourceMap::new();
        let id = scratch_id(&mut map);
        let mut diags = Diagnostics::new();
        let built = AutoloadMap::build(
            &[
                site(&dir, id, prefix("Framework", &["./fw"])),
                site(&dir, id, prefix(r"Framework\Http", &["./http"])),
                line(
                    &dir,
                    id,
                    &[autoload::Feature::Links],
                    prefix("Blog", &["./blog"]),
                ),
                site(&dir, id, glob(None, "./mods/*/src")),
            ],
            &mut diags,
        );
        assert!(!diags.has_errors(), "{diags:?}");
        let loads =
            |name: &str, relative: &str| built.loads_file(&QName::parse(name), &at(relative));

        // A hit.
        assert!(loads(r"Framework\Kernel", "fw/Kernel.nvs"));
        // The same name, in a file under no root of its prefix.
        assert!(!loads(r"Framework\Kernel", "other/Kernel.nvs"));
        // The longer prefix wins, so the shorter one's file is not loaded.
        assert!(loads(r"Framework\Http\Request", "http/Request.nvs"));
        assert!(!loads(r"Framework\Http\Request", "fw/Http/Request.nvs"));
        // A links root loads nothing.
        assert!(!loads(r"Blog\Post", "blog/Post.nvs"));
        // A `discover` root loads what its folder's name prefixes.
        assert!(loads(r"Shop\Cart", "mods/Shop/src/Cart.nvs"));
        assert!(!built.loads_nothing());

        let mut diags = Diagnostics::new();
        let only_links = AutoloadMap::build(
            &[line(
                &dir,
                id,
                &[autoload::Feature::Links],
                prefix("Blog", &["./blog"]),
            )],
            &mut diags,
        );
        assert!(only_links.loads_nothing());
        assert!(!only_links.is_empty());
    }

    /// `rule:programs/autoload` end to end: a class nothing `require`s, reached only by
    /// name through a prefix the bootstrap file declared.
    #[test]
    fn a_class_reached_only_through_autoload_is_collected() {
        let dir = TempDir::new("autoload-hit");
        fs::create_dir_all(dir.path.join("src")).expect("create root");
        dir.write(
            "Bootstrap.nvs",
            "<?nvs\nautoload('./src', {prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n",
        );
        dir.write(
            "src/Core.nvs",
            "<?nvs\nnamespace Framework;\nclass Core {}\n",
        );
        dir.write(
            "main.nvs",
            "<?nvs\nrequire './Bootstrap.nvs';\nvar $app = new Framework\\Core();\n",
        );

        let (module, diags) = resolve_entry(&dir, "main.nvs");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(module.symbols.contains(&QName::parse(r"Framework\Core")));
    }

    /// `rule:types/class-reference`: a string literal under `as class<T>` or
    /// `as ?class<T>` loads its class while compiling, as `X::class` does, and
    /// the literal is the whole name even inside a namespace. A concatenation
    /// is a value built at run time and loads nothing.
    #[test]
    fn a_written_class_name_conversion_loads_its_class() {
        let dir = TempDir::new("autoload-written-class-name");
        fs::create_dir_all(dir.path.join("src")).expect("create root");
        dir.write("Bootstrap.nvs", "<?nvs\nautoload('./src', {prefix: 'Shop', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n");
        dir.write(
            "src/Animal.nvs",
            "<?nvs\nnamespace Shop;\ninterface Animal {}\n",
        );
        dir.write(
            "src/Dog.nvs",
            "<?nvs\nnamespace Shop;\nclass Dog implements Animal {}\n",
        );
        dir.write(
            "src/Cat.nvs",
            "<?nvs\nnamespace Shop;\nclass Cat implements Animal {}\n",
        );
        dir.write(
            "src/Bird.nvs",
            "<?nvs\nnamespace Shop;\nclass Bird implements Animal {}\n",
        );
        dir.write(
            "main.nvs",
            "<?nvs\nnamespace Blog;\nrequire './Bootstrap.nvs';\n\
             var $dog = 'Shop\\Dog' as class<Shop\\Animal>;\n\
             var $cat = ('Shop\\Cat') as ?class<Shop\\Animal>;\n\
             var $bird = ('Shop\\\\' . 'Bird') as ?class<Shop\\Animal>;\n",
        );

        let (module, diags) = resolve_entry(&dir, "main.nvs");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(module.symbols.contains(&QName::parse(r"Shop\Dog")));
        assert!(module.symbols.contains(&QName::parse(r"Shop\Cat")));
        assert!(!module.symbols.contains(&QName::parse(r"Shop\Bird")));
    }

    /// The name a destructuring leaf's declared type writes is a class
    /// reference like any other, and a pattern is the one place it can be the
    /// *only* mention in the file — `$pair` says nothing about what is in it.
    #[test]
    fn a_destructuring_leafs_declared_type_is_autoloaded() {
        let dir = TempDir::new("autoload-destructure-leaf");
        fs::create_dir_all(dir.path.join("src")).expect("create root");
        dir.write(
            "Bootstrap.nvs",
            "<?nvs\nautoload('./src', {prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n",
        );
        dir.write("src/Row.nvs", "<?nvs\nnamespace Framework;\nclass Row {}\n");
        dir.write(
            "main.nvs",
            "<?nvs\nrequire './Bootstrap.nvs';\nvar $pair = [];\n[Framework\\Row $row] = $pair;\n",
        );

        let (module, _diags) = resolve_entry(&dir, "main.nvs");
        assert!(module.symbols.contains(&QName::parse(r"Framework\Row")));
    }

    /// `rule:packaging/autoload-probes-fold-into-the-cache-key`'s shadowing
    /// edge, which is the whole reason a trace keeps its misses. Between the
    /// two resolutions here, every file the first one hashed is byte-for-byte
    /// what it was — so nothing *but* the recorded miss could tell the two
    /// units apart, and a cache keyed on the compiled files alone would serve
    /// the stale one.
    #[test]
    fn a_file_created_where_autoload_probed_invalidates_the_unit() {
        let dir = TempDir::new("autoload-shadowing");
        fs::create_dir_all(dir.path.join("src")).expect("create src root");
        fs::create_dir_all(dir.path.join("vendor")).expect("create vendor root");
        dir.write(
            "Bootstrap.nvs",
            "<?nvs\nautoload(['./src', './vendor'], {prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n",
        );
        dir.write(
            "vendor/Core.nvs",
            "<?nvs\nnamespace Framework;\nclass Core {}\n",
        );
        dir.write(
            "main.nvs",
            "<?nvs\nrequire './Bootstrap.nvs';\nvar $app = new Framework\\Core();\n",
        );

        let walk = |dir: &TempDir| -> Vec<PathBuf> {
            let mut map = SourceMap::new();
            let entry_id = map
                .load(dir.path.join("main.nvs"))
                .expect("load entry fixture");
            let mut diags = Diagnostics::new();
            let stmts = parse_file(map.file(entry_id), &mut diags);
            let (_module, _loaded, autoload) =
                resolve_program(entry_id, stmts, &mut map, CoreRoster::Trusted, &mut diags);
            assert!(!diags.has_errors(), "{diags:?}");
            autoload.probe_trace().probed().to_vec()
        };

        let before = walk(&dir);
        assert_eq!(
            before.len(),
            2,
            "probed {before:?}, not `src` then `vendor`"
        );
        assert!(
            before[0].ends_with(Path::new("src/Core.nvs")) && !before[0].exists(),
            "{:?} is not a recorded miss under `./src`",
            before[0]
        );
        assert!(
            before[1].ends_with(Path::new("vendor/Core.nvs")),
            "the hit came from {:?}, not `./vendor`",
            before[1]
        );

        // The one edit: a file written exactly where the first resolution
        // probed and found nothing. `Bootstrap.nvs`, `main.nvs` and
        // `vendor/Core.nvs` are untouched.
        dir.write(
            "src/Core.nvs",
            "<?nvs\nnamespace Framework;\nclass Core {}\n",
        );

        let after = walk(&dir);
        assert_ne!(
            before, after,
            "the trace did not notice the file written where it probed"
        );
        assert_eq!(
            after,
            before[..1].to_vec(),
            "`./src` now hits, so the probe stops there"
        );
    }

    /// `rule:programs/autoload`'s output rather than its effect: the name resolves to a
    /// *file*, and the [`AutoloadMap`] the fixpoint hands back is what says
    /// which one. [`a_class_reached_only_through_autoload_is_collected`]
    /// above asserts the symbol arrived; this asserts where from, and that
    /// the walk loaded that file rather than only computing its path.
    #[test]
    fn an_autoload_declaration_resolves_a_name_to_its_file() {
        let dir = TempDir::new("autoload-name-to-file");
        fs::create_dir_all(dir.path.join("src")).expect("create root");
        dir.write(
            "Bootstrap.nvs",
            "<?nvs\nautoload('./src', {prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n",
        );
        dir.write(
            "src/Core.nvs",
            "<?nvs\nnamespace Framework;\nclass Core {}\n",
        );
        dir.write(
            "main.nvs",
            "<?nvs\nrequire './Bootstrap.nvs';\nvar $app = new Framework\\Core();\n",
        );

        let mut map = SourceMap::new();
        let entry_id = map
            .load(dir.path.join("main.nvs"))
            .expect("load entry fixture");
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(entry_id), &mut diags);
        let (module, loaded, autoload) =
            resolve_program(entry_id, stmts, &mut map, CoreRoster::Trusted, &mut diags);
        assert!(!diags.has_errors(), "{diags:?}");

        let name = QName::parse(r"Framework\Core");
        let probe = autoload.resolve(&name);
        let hit = probe.hit.as_ref().unwrap_or_else(|| {
            panic!(
                "`Framework\\Core` resolved to no file; probed {:?}",
                probe.tried
            )
        });

        // Compared by shape and not by string: a probe hit is canonicalized,
        // which on Windows carries a `\\?\` prefix and on macOS resolves the
        // temp directory's own symlink.
        assert_eq!(
            hit.file_name().and_then(|n| n.to_str()),
            Some("Core.nvs"),
            "{hit:?}"
        );
        assert_eq!(
            hit.parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str()),
            Some("src"),
            "{hit:?}"
        );

        assert!(
            loaded.iter().any(|file| map
                .file(file.id)
                .path()
                .and_then(|p| p.file_name())
                .is_some_and(|found| found == "Core.nvs")),
            "the file the map named is not one the walk loaded",
        );
        assert!(module.symbols.contains(&name));
    }

    /// `rule:programs/autoload`'s Composer rule: roots are probed in declaration order and the
    /// first hit wins, which is what makes an override root work. The probe
    /// trace records the misses that got there — the cache input of
    /// `rule:packaging/autoload-probes-fold-into-the-cache-key`.
    #[test]
    fn roots_are_probed_in_declaration_order_and_the_first_hit_wins() {
        let dir = TempDir::new("autoload-order");
        for root in ["override", "vendor"] {
            fs::create_dir_all(dir.path.join(root)).expect("create root");
        }
        dir.write(
            "override/Thing.nvs",
            "<?nvs\nnamespace Acme;\nclass Thing {}\n",
        );
        dir.write(
            "vendor/Thing.nvs",
            "<?nvs\nnamespace Acme;\nclass Thing {}\n",
        );
        dir.write("vendor/Only.nvs", "<?nvs\nnamespace Acme;\nclass Only {}\n");

        let mut map = SourceMap::new();
        let id = scratch_id(&mut map);
        let mut diags = Diagnostics::new();
        let built = AutoloadMap::build(
            &[site(&dir, id, prefix("Acme", &["./override", "./vendor"]))],
            &mut diags,
        );
        assert!(!diags.has_errors(), "{diags:?}");

        let first = built.resolve(&QName::parse(r"Acme\Thing"));
        assert_eq!(first.tried.len(), 1, "{first:?}");
        assert!(
            first
                .hit
                .expect("override hit")
                .ends_with(Path::new("override").join("Thing.nvs"))
        );

        let second = built.resolve(&QName::parse(r"Acme\Only"));
        assert_eq!(second.tried.len(), 2, "the miss is recorded: {second:?}");
        assert!(second.hit.is_some());

        let absent = built.resolve(&QName::parse(r"Acme\Absent"));
        assert!(absent.hit.is_none());
        assert_eq!(absent.tried.len(), 2);
    }

    /// `rule:programs/autoload`'s "one prefix has one home".
    #[test]
    fn two_explicit_declarations_of_one_prefix_are_diagnosed() {
        let dir = TempDir::new("autoload-dup");
        let mut map = SourceMap::new();
        let id = scratch_id(&mut map);
        let mut diags = Diagnostics::new();
        let _ = AutoloadMap::build(
            &[
                site(&dir, id, prefix("Acme", &["./a"])),
                site(&dir, id, prefix("Acme", &["./b"])),
            ],
            &mut diags,
        );
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_DUPLICATE_AUTOLOAD_PREFIX)),
            "{diags:?}"
        );
    }

    /// Two entry files of one application that autoload a prefix from the same
    /// directory are one home, written twice, and say nothing.
    #[test]
    fn two_declarations_of_one_prefix_with_the_same_roots_are_one_home() {
        let dir = TempDir::new("autoload-same");
        dir.write("src/Thing.nvs", "<?nvs\nnamespace Acme;\nclass Thing {}\n");
        dir.write("jobs/daily.nvs", "<?nvs\n");
        let mut map = SourceMap::new();
        let id = scratch_id(&mut map);
        let mut diags = Diagnostics::new();
        let _ = AutoloadMap::build(
            &[
                site(&dir, id, prefix("Acme", &["./src"])),
                site(&dir, id, prefix("Acme", &["./jobs/../src"])),
            ],
            &mut diags,
        );
        assert!(diags.is_empty(), "{diags:?}");
    }

    /// A borrowed declaration sits behind the program's own and never reports:
    /// a prefix both declare is the program's, a borrowed glob with nothing to
    /// scan says nothing, and only the program's own roots say which files it
    /// autoloads.
    #[test]
    fn a_borrowed_declaration_yields_to_the_programs_own_and_is_silent() {
        let dir = TempDir::new("autoload-borrowed");
        for root in ["own", "lent", "other"] {
            fs::create_dir_all(dir.path.join(root)).expect("create root");
        }
        dir.write("own/Thing.nvs", "<?nvs\nnamespace Acme;\nclass Thing {}\n");
        dir.write("lent/Thing.nvs", "<?nvs\nnamespace Acme;\nclass Thing {}\n");
        dir.write("other/Part.nvs", "<?nvs\nnamespace Other;\nclass Part {}\n");
        let mut map = SourceMap::new();
        let id = scratch_id(&mut map);
        let mut diags = Diagnostics::new();
        let built = AutoloadMap::build_borrowing(
            &[site(&dir, id, prefix("Acme", &["./own"]))],
            &[
                site(&dir, id, prefix("Acme", &["./lent"])),
                site(&dir, id, prefix("Other", &["./other"])),
                site(&dir, id, glob(None, "./missing/*/src")),
            ],
            &mut diags,
        );

        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(built.sites().len(), 1);
        let thing = built.resolve(&QName::parse("Acme\\Thing")).hit;
        assert_eq!(
            thing,
            canonicalize(&dir.path.join("own/Thing.nvs")),
            "the program's own root is probed, not the borrowed one"
        );
        assert!(built.resolve(&QName::parse("Other\\Part")).hit.is_some());
        assert!(built.claims(&dir.path.join("own/Thing.nvs")));
        assert!(!built.claims(&dir.path.join("other/Part.nvs")));
    }

    /// `autoload('./*/src', {prefix: 'Framework', ..})` maps `Shop/src` to
    /// `Framework\Shop`, and the bare directory name maps nothing.
    #[test]
    fn discover_puts_its_prefix_in_front_of_each_folder() {
        let dir = TempDir::new("autoload-discover-prefix");
        dir.write(
            "Shop/src/View/Index.nvs",
            "<?nvs\nnamespace Framework\\Shop\\View;\nclass Index {}\n",
        );

        let mut map = SourceMap::new();
        let id = scratch_id(&mut map);
        let mut diags = Diagnostics::new();
        let built = AutoloadMap::build(
            &[site(&dir, id, glob(Some("Framework"), "./*/src"))],
            &mut diags,
        );
        assert!(!diags.has_errors(), "{diags:?}");

        let hit = built
            .resolve(&QName::parse(r"Framework\Shop\View\Index"))
            .hit
            .expect("the prefixed module resolves");
        assert!(hit.ends_with(Path::new("Shop").join("src").join("View").join("Index.nvs")));
        assert!(
            built
                .resolve(&QName::parse(r"Shop\View\Index"))
                .tried
                .is_empty()
        );

        // The fixed prefix is held to the shape an explicit one is.
        let mut diags = Diagnostics::new();
        let _ = AutoloadMap::build(
            &[site(&dir, id, glob(Some("App\\*"), "./*/src"))],
            &mut diags,
        );
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_AUTOLOAD_PREFIX_SHAPE)),
            "{diags:?}"
        );
    }

    /// A links glob over every module and a line with every feature for one
    /// of them add up at that folder. A folder with only `links` never
    /// resolves or lists a name, and two links lines of one prefix with
    /// different folders collide.
    #[test]
    fn a_links_only_folder_loads_nothing_and_adds_up_with_a_code_line() {
        let dir = TempDir::new("autoload-links-beaten");
        for module in ["Blog", "Shop"] {
            dir.write(
                &format!("{module}/src/Page.nvs"),
                &format!("<?nvs\nnamespace Framework\\{module};\nclass Page {{}}\n"),
            );
        }

        let mut map = SourceMap::new();
        let id = scratch_id(&mut map);
        let mut diags = Diagnostics::new();
        let built = AutoloadMap::build(
            &[
                line(
                    &dir,
                    id,
                    &[autoload::Feature::Links],
                    glob(Some("Framework"), "./*/src"),
                ),
                site(&dir, id, prefix(r"Framework\Blog", &["./Blog/src"])),
            ],
            &mut diags,
        );
        assert!(!diags.has_errors(), "{diags:?}");

        // The ordinary root resolves, and the links root does not.
        assert!(
            built
                .resolve(&QName::parse(r"Framework\Blog\Page"))
                .hit
                .is_some()
        );
        assert!(
            built
                .resolve(&QName::parse(r"Framework\Shop\Page"))
                .tried
                .is_empty()
        );
        assert!(
            built
                .enumerate()
                .iter()
                .all(|(name, _)| !name.to_string().contains("Shop"))
        );

        let mut diags = Diagnostics::new();
        let _ = AutoloadMap::build(
            &[
                line(
                    &dir,
                    id,
                    &[autoload::Feature::Links],
                    prefix(r"Framework\Shop", &["./Shop/src"]),
                ),
                line(
                    &dir,
                    id,
                    &[autoload::Feature::Links],
                    prefix(r"Framework\Shop", &["./Blog/src"]),
                ),
            ],
            &mut diags,
        );
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_DUPLICATE_AUTOLOAD_PREFIX)),
            "{diags:?}"
        );
    }

    /// `rule:programs/autoload`'s exact-name rule: a case-insensitive filesystem must not accept
    /// `thing.nvs` for `Thing` and then fail on Linux. Both legs answer
    /// "miss" — Linux never finds it, Windows finds it and refuses the
    /// spelling — so this asserts the answer rather than the mechanism.
    #[test]
    fn a_mis_cased_entry_is_a_miss_on_every_filesystem() {
        let dir = TempDir::new("autoload-case");
        fs::create_dir_all(dir.path.join("src")).expect("create root");
        dir.write("src/thing.nvs", "<?nvs\nnamespace Acme;\nclass thing {}\n");

        let mut map = SourceMap::new();
        let id = scratch_id(&mut map);
        let mut diags = Diagnostics::new();
        let built = AutoloadMap::build(&[site(&dir, id, prefix("Acme", &["./src"]))], &mut diags);
        assert!(built.resolve(&QName::parse(r"Acme\Thing")).hit.is_none());
    }

    /// `rule:programs/autoload`: an `autoload` inside a file the map itself found would let the
    /// map depend on its own answers.
    #[test]
    fn an_autoload_inside_an_autoloaded_file_is_diagnosed() {
        let dir = TempDir::new("autoload-nested");
        fs::create_dir_all(dir.path.join("src")).expect("create root");
        dir.write(
            "Bootstrap.nvs",
            "<?nvs\nautoload('./src', {prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n",
        );
        dir.write(
            "src/Core.nvs",
            "<?nvs\nnamespace Framework;\nautoload('./more', {prefix: 'Extra', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\nclass Core {}\n",
        );
        dir.write(
            "main.nvs",
            "<?nvs\nrequire './Bootstrap.nvs';\nvar $app = new Framework\\Core();\n",
        );

        let (_module, diags) = resolve_entry(&dir, "main.nvs");
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_AUTOLOAD_IN_AUTOLOADED_FILE)),
            "{diags:?}"
        );
    }

    /// `rule:programs/one-declaration-per-autoloaded-file`: a file reached through an autoload
    /// root declares exactly one
    /// thing, named after it.
    #[test]
    fn an_autoloaded_file_declaring_a_second_thing_is_diagnosed() {
        let dir = TempDir::new("autoload-shape");
        fs::create_dir_all(dir.path.join("src")).expect("create root");
        dir.write(
            "Bootstrap.nvs",
            "<?nvs\nautoload('./src', {prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n",
        );
        dir.write(
            "src/Core.nvs",
            "<?nvs\nnamespace Framework;\nclass Core {}\nclass Helper {}\n",
        );
        dir.write(
            "main.nvs",
            "<?nvs\nrequire './Bootstrap.nvs';\nvar $app = new Framework\\Core();\n",
        );

        let (_module, diags) = resolve_entry(&dir, "main.nvs");
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_AUTOLOAD_FILE_SHAPE)),
            "{diags:?}"
        );
    }

    /// [`Site::directories`], which an editor's link reads: each written path
    /// of a declaration and the directory it resolves to, where there is one.
    #[test]
    fn each_written_autoload_path_names_the_directory_it_resolves_to() {
        let dir = TempDir::new("autoload-literals");
        dir.write("src/Thing.nvs", "<?nvs\n");
        dir.write("modules/Shop/src/Cart.nvs", "<?nvs\n");
        let mut map = SourceMap::new();
        let id = scratch_id(&mut map);
        let canonical = |relative: &str| {
            dir.path
                .join(relative)
                .canonicalize()
                .expect("fixture directory")
        };
        let at = |start: u32, end: u32| Span::new(id, start, end);

        // A root that exists names its directory under its own literal's span.
        // A missing root is allowed and names nothing. The prefix names the
        // first root that exists.
        let roots = Site {
            base_dir: dir.path.to_path_buf(),
            kind: autoload::SiteKind::Prefix {
                prefix: "App".to_owned(),
                literal: at(9, 14),
                roots: vec![
                    ("./gone".to_owned(), at(20, 28)),
                    ("./src".to_owned(), at(30, 37)),
                ],
            },
            span: at(0, 38),
            keys: Vec::new(),
            listed: false,
            route_path: None,
        };
        assert_eq!(
            roots.directories(),
            vec![
                (at(9, 14), canonical("src")),
                (at(30, 37), canonical("src"))
            ]
        );
        // `roots` keeps the missing root, in probe order.
        let probed: Vec<(Span, String, bool)> = roots
            .roots()
            .into_iter()
            .map(|root| (root.literal, root.shown, root.exists))
            .collect();
        assert_eq!(
            probed,
            vec![
                (at(20, 28), "gone".to_owned(), false),
                (at(30, 37), "src".to_owned(), true)
            ]
        );
        assert_eq!(roots.namespace(), Some(vec!["App".to_owned()]));

        // A `{..}` segment is the name of the directory its steps reach.
        let braced = Site {
            base_dir: canonical("modules/Shop/src"),
            kind: autoload::SiteKind::Prefix {
                prefix: "App\\{..}".to_owned(),
                literal: at(9, 19),
                roots: vec![(".".to_owned(), at(25, 28))],
            },
            span: at(0, 29),
            keys: Vec::new(),
            listed: false,
            route_path: None,
        };
        assert_eq!(
            braced.namespace(),
            Some(vec!["App".to_owned(), "Shop".to_owned()])
        );

        // A glob names the directory it lists, the part before its `*`.
        let modules = site(&dir, id, glob(None, "./modules/*/src"));
        assert_eq!(
            modules.directories(),
            vec![(Span::at(id, 0), canonical("modules"))]
        );

        // A glob of the wrong shape lists nothing, so it names nothing.
        let malformed = site(&dir, id, glob(None, "./modules/src"));
        assert_eq!(malformed.directories(), Vec::new());
        let missing = site(&dir, id, glob(None, "./gone/*"));
        assert_eq!(missing.directories(), Vec::new());
    }

    /// An `autoload` glob has to be one `*` occupying a whole segment, and one
    /// that silently discovers nothing is the outcome worth diagnosing.
    #[test]
    fn a_malformed_discovery_glob_is_diagnosed() {
        let dir = TempDir::new("autoload-glob");
        let mut map = SourceMap::new();
        let id = scratch_id(&mut map);
        let mut diags = Diagnostics::new();
        let _ = AutoloadMap::build(&[site(&dir, id, glob(None, "./src"))], &mut diags);
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_AUTOLOAD_GLOB_SHAPE)),
            "{diags:?}"
        );
    }

    /// The discovery scan (`rule:programs/autoload`), asserted whole: every name the roots declare, in
    /// one fully-qualified order, with a nested directory becoming a
    /// namespace segment the same way [`AutoloadMap::resolve`] turns one back
    /// into a directory. The fixture holds every entry the walk must pass
    /// over in silence — a directory that cannot name a segment, a file that
    /// is not a `.nvs`, a stem that is not `PascalCase` — because that half
    /// is the reason `rule:programs/autoload` refuses to diagnose what a glob sweeps.
    #[test]
    fn the_scan_enumerates_every_name_the_roots_declare() {
        let dir = TempDir::new("autoload-enumerate");
        for sub in ["src", "src/Http", "src/.git", "vendor"] {
            fs::create_dir_all(dir.path.join(sub)).expect("create root");
        }
        dir.write(
            "src/Core.nvs",
            "<?nvs\nnamespace Framework;\nclass Core {}\n",
        );
        dir.write("src/Http/Router.nvs", "<?nvs\n");
        dir.write("src/.git/Head.nvs", "<?nvs\n");
        dir.write("src/README.md", "not a declaration\n");
        dir.write("src/lowercase.nvs", "<?nvs\n");
        dir.write("vendor/Compat.nvs", "<?nvs\n");

        let mut map = SourceMap::new();
        let id = scratch_id(&mut map);
        let mut diags = Diagnostics::new();
        let autoload = AutoloadMap::build(
            &[site(&dir, id, prefix("Framework", &["./src", "./vendor"]))],
            &mut diags,
        );
        assert!(!diags.has_errors(), "{diags:?}");

        let names: Vec<String> = autoload
            .enumerate()
            .into_iter()
            .map(|(qname, _path)| qname.to_string())
            .collect();
        assert_eq!(
            names,
            vec![
                r"Framework\Compat".to_owned(),
                r"Framework\Core".to_owned(),
                r"Framework\Http\Router".to_owned(),
            ],
        );
    }

    /// `rule:packaging/autoload-probes-fold-into-the-cache-key`'s discovery
    /// half: the recording scan keeps every directory it listed, each with the
    /// names it could act on, and the plain scan keeps nothing.
    #[test]
    fn the_recording_scan_keeps_every_directory_it_listed() {
        let dir = TempDir::new("autoload-enumerate-listed");
        for sub in ["src/Http", "src/.git"] {
            fs::create_dir_all(dir.path.join(sub)).expect("create root");
        }
        dir.write("src/Core.nvs", "<?nvs\n");
        dir.write("src/README.md", "not a declaration\n");
        dir.write("src/Http/Router.nvs", "<?nvs\n");

        let mut map = SourceMap::new();
        let id = scratch_id(&mut map);
        let mut diags = Diagnostics::new();
        let mut autoload = AutoloadMap::build(
            &[site(&dir, id, prefix("Framework", &["./src", "./gone"]))],
            &mut diags,
        );
        assert!(!diags.has_errors(), "{diags:?}");

        let _ = autoload.enumerate();
        assert!(autoload.probe_trace().listed().is_empty());

        let _ = autoload.enumerate_recording();
        let listed: Vec<(String, Option<Vec<String>>)> = autoload
            .probe_trace()
            .listed()
            .iter()
            .map(|listing| {
                let name = listing.dir.file_name().unwrap_or_default();
                (name.to_string_lossy().into_owned(), listing.names.clone())
            })
            .collect();
        let names = |names: &[&str]| Some(names.iter().map(|n| (*n).to_owned()).collect());
        assert_eq!(
            listed,
            vec![
                ("src".to_owned(), names(&["Core.nvs", "Http"])),
                ("Http".to_owned(), names(&["Router.nvs"])),
                ("gone".to_owned(), None),
            ],
        );
        for listing in autoload.probe_trace().listed() {
            assert_eq!(
                crate::autoload::listed_names(&listing.dir),
                listing.names,
                "a listing taken again through the same filter agrees",
            );
        }
    }

    /// `rule:programs/classes`'s opt-in, asserted as the difference it makes: one
    /// program writes `Core\Program::classes<T>()` and collects a class nothing
    /// requires and nothing names, and the other differs only by not writing
    /// the call and never sees that class at all. Asserted as a pair because
    /// either half alone is satisfied by a walk that always scans, or by one
    /// that never does.
    #[test]
    fn only_a_program_that_asks_for_the_enumeration_scans_the_roots() {
        let dir = TempDir::new("autoload-scan");
        fs::create_dir_all(dir.path.join("src")).expect("create root");
        dir.write(
            "Bootstrap.nvs",
            "<?nvs\nautoload('./src', {prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n",
        );
        dir.write(
            "src/Mailer.nvs",
            "<?nvs\nnamespace Framework;\nclass Mailer {}\n",
        );
        dir.write(
            "scanning.nvs",
            concat!(
                "<?nvs\n",
                "require './Bootstrap.nvs';\n",
                "interface Module {}\n",
                "var $modules = Core\\Program::classes<Module>();\n",
            ),
        );
        dir.write(
            "quiet.nvs",
            concat!(
                "<?nvs\n",
                "require './Bootstrap.nvs';\n",
                "interface Module {}\n",
            ),
        );

        let mailer = QName::parse(r"Framework\Mailer");

        let (scanned, diags) = resolve_entry(&dir, "scanning.nvs");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(scanned.symbols.contains(&mailer));

        let (quiet, diags) = resolve_entry(&dir, "quiet.nvs");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(!quiet.symbols.contains(&mailer));
    }

    /// `rule:programs/classes`' query lists from the same scan, so it opts
    /// the program in on its own, with no type argument and no filter
    /// written. A class nothing names is loaded only by the scan.
    #[test]
    fn a_program_that_queries_classes_alone_opts_into_the_scan() {
        let dir = TempDir::new("autoload-scan-classes");
        fs::create_dir_all(dir.path.join("src")).expect("create root");
        dir.write(
            "Bootstrap.nvs",
            "<?nvs\nautoload('./src', {prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n",
        );
        dir.write(
            "src/Mailer.nvs",
            "<?nvs\nnamespace Framework;\nclass Mailer {}\n",
        );
        dir.write(
            "list.nvs",
            concat!(
                "<?nvs\n",
                "require './Bootstrap.nvs';\n",
                "var $found = Core\\Program::classes();\n",
            ),
        );

        let (module, diags) = resolve_entry(&dir, "list.nvs");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(module.symbols.contains(&QName::parse(r"Framework\Mailer")));
    }

    /// `rule:routing/table-is-opt-in`'s opt-in is `rule:programs/classes`'s, reused: every
    /// `Core\Router` or `Core\Request` member whose answer comes from the route
    /// table needs the scan, and the table is built from this same
    /// enumeration. Each member is asserted alone, because a member list is the
    /// kind of list that ships with one entry missing. The negatives are other
    /// `Core` static calls rather than no call at all, one of them on
    /// `Core\Request` itself. The pair above already pins that half, and what
    /// could go wrong *here* is a rule that scans for any `Core::` call it walks
    /// past, or for any member of a class it lists.
    #[test]
    fn a_router_link_asks_for_the_same_enumeration() {
        let dir = TempDir::new("autoload-scan-router");
        fs::create_dir_all(dir.path.join("src")).expect("create root");
        dir.write(
            "Bootstrap.nvs",
            "<?nvs\nautoload('./src', {prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\nclass Users { public static function show(): void {} }\n",
        );
        dir.write(
            "src/Mailer.nvs",
            "<?nvs\nnamespace Framework;\nclass Mailer {}\n",
        );
        for (file, call) in [
            ("url.nvs", r"Core\Router::url(Users::show)"),
            ("absolute.nvs", r"Core\Router::urlAbsolute(Users::show)"),
            (
                "match.nvs",
                r"Core\Router::match(Core\Http\Method::Get, '/')",
            ),
            ("methods.nvs", r"Core\Router::methodsFor('/')"),
            ("signed.nvs", r"Core\Router::signedRoute([])"),
            ("dispatch.nvs", r"Core\Router::dispatch(null)"),
            ("route.nvs", r"Core\Request::route()"),
            ("other.nvs", r"Core\Str::length('Users::show')"),
            ("path.nvs", r"Core\Request::path()"),
        ] {
            dir.write(
                file,
                &format!("<?nvs\nrequire './Bootstrap.nvs';\nvar $x = {call};\n"),
            );
        }

        let mailer = QName::parse(r"Framework\Mailer");

        for file in [
            "url.nvs",
            "absolute.nvs",
            "match.nvs",
            "methods.nvs",
            "signed.nvs",
            "dispatch.nvs",
            "route.nvs",
        ] {
            let (module, diags) = resolve_entry(&dir, file);
            assert!(!diags.has_errors(), "{file}: {diags:?}");
            assert!(module.symbols.contains(&mailer), "{file} did not scan");
        }

        for file in ["other.nvs", "path.nvs"] {
            let (quiet, diags) = resolve_entry(&dir, file);
            assert!(!diags.has_errors(), "{file}: {diags:?}");
            assert!(!quiet.symbols.contains(&mailer), "{file} scanned");
        }
    }

    /// The two directions have to agree about which file declares a name, or
    /// a `rule:programs/classes` row's `create()` would instantiate a class the
    /// rest of the compiler
    /// resolves somewhere else. A name under two roots of one prefix is the
    /// case where they could part: `resolve` probes in declaration order and
    /// takes the first hit, so the scan lists that same file once.
    #[test]
    fn a_name_under_two_roots_is_enumerated_at_the_file_resolve_would_pick() {
        let dir = TempDir::new("autoload-enumerate-shadow");
        for sub in ["override", "src"] {
            fs::create_dir_all(dir.path.join(sub)).expect("create root");
        }
        dir.write("override/Core.nvs", "<?nvs\n");
        dir.write("src/Core.nvs", "<?nvs\n");

        let mut map = SourceMap::new();
        let id = scratch_id(&mut map);
        let mut diags = Diagnostics::new();
        let autoload = AutoloadMap::build(
            &[site(
                &dir,
                id,
                prefix("Framework", &["./override", "./src"]),
            )],
            &mut diags,
        );
        assert!(!diags.has_errors(), "{diags:?}");

        let found = autoload.enumerate();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, QName::parse(r"Framework\Core"));
        assert_eq!(
            found[0].1,
            autoload
                .resolve(&QName::parse(r"Framework\Core"))
                .hit
                .expect("the name resolves to a file"),
        );
    }

    /// A program with no `autoload` declaration pays for nothing: the map is
    /// never built past the empty check, and a name nothing declares is left
    /// for the checker to report.
    #[test]
    fn a_name_with_no_matching_prefix_is_left_alone() {
        let dir = TempDir::new("autoload-none");
        dir.write("main.nvs", "<?nvs\nvar $app = new Framework\\Core();\n");

        let (module, diags) = resolve_entry(&dir, "main.nvs");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(!module.symbols.contains(&QName::parse(r"Framework\Core")));
    }

    /// `rule:programs/autoload`'s call form and its bag: what each line adds,
    /// how the lines that reach a folder add up, and the error each wrong line
    /// is. Each case writes a bootstrap file and walks the program from
    /// `main.nvs`, so the parser, the cooking and the map run as a compile
    /// runs them.
    mod autoload_features {
        use super::*;

        /// Walks `main.nvs`, which requires `Bootstrap.nvs` holding `lines`,
        /// and hands back the map, the files and the diagnostics.
        fn walk_lines(dir: &TempDir, lines: &str) -> (Module, AutoloadMap, SourceMap, Diagnostics) {
            dir.write("Bootstrap.nvs", &format!("<?nvs\n{lines}\n"));
            if !dir.path.join("main.nvs").exists() {
                dir.write("main.nvs", "<?nvs\nrequire './Bootstrap.nvs';\n");
            }
            let mut map = SourceMap::new();
            let entry_id = map.load(dir.path.join("main.nvs")).expect("load entry");
            let mut diags = Diagnostics::new();
            let stmts = parse_file(map.file(entry_id), &mut diags);
            let (module, _loaded, autoload) =
                resolve_program(entry_id, stmts, &mut map, CoreRoster::Trusted, &mut diags);
            (module, autoload, map, diags)
        }

        /// The diagnostics of `code`, each with the text of every label.
        fn reported(
            map: &SourceMap,
            diags: &Diagnostics,
            code: nvs_diagnostics::Code,
        ) -> Vec<Vec<String>> {
            diags
                .iter()
                .filter(|d| d.code == Some(code))
                .map(|d| {
                    d.labels
                        .iter()
                        .map(|label| {
                            map.get(label.span.file)
                                .and_then(|file| file.span_text(label.span))
                                .unwrap_or_default()
                                .to_owned()
                        })
                        .collect()
                })
                .collect()
        }

        fn only(diags: &Diagnostics, code: nvs_diagnostics::Code) -> bool {
            diags.iter().count() > 0 && diags.iter().all(|d| d.code == Some(code))
        }

        #[test]
        fn a_line_with_no_feature_does_not_compile() {
            let dir = TempDir::new("features-none");
            fs::create_dir_all(dir.path.join("src")).expect("create root");
            let (_, built, map, diags) = walk_lines(&dir, "autoload('./src', {prefix: 'App'});");
            assert!(only(&diags, code::E_AUTOLOAD_NO_FEATURE), "{diags:?}");
            let found = reported(&map, &diags, code::E_AUTOLOAD_NO_FEATURE);
            assert_eq!(found[0][0], "autoload('./src', {prefix: 'App'});");
            assert!(built.is_empty());
        }

        #[test]
        fn a_false_feature_does_not_compile() {
            let dir = TempDir::new("features-false");
            fs::create_dir_all(dir.path.join("src")).expect("create root");
            let (_, _, map, diags) = walk_lines(
                &dir,
                "autoload('./src', {prefix: 'App', code: true, routes: false});",
            );
            assert!(only(&diags, code::E_AUTOLOAD_FALSE_FEATURE), "{diags:?}");
            assert_eq!(
                reported(&map, &diags, code::E_AUTOLOAD_FALSE_FEATURE),
                [["routes: false"]]
            );
            let help: String = diags
                .iter()
                .flat_map(|d| d.notes.clone())
                .filter(|n| n.starts_with("help:"))
                .collect();
            assert!(help.contains("delete `routes: false`"), "{help}");
        }

        #[test]
        fn an_unknown_feature_does_not_compile() {
            let dir = TempDir::new("features-unknown");
            fs::create_dir_all(dir.path.join("src")).expect("create root");
            let (_, _, map, diags) = walk_lines(
                &dir,
                "autoload('./src', {prefix: 'App', code: true, rotes: true});\n\
                 autoload('./src', {prefix: 'App', code: true, code: true, prefix: 'App'});",
            );
            assert!(only(&diags, code::E_AUTOLOAD_UNKNOWN_KEY), "{diags:?}");
            assert_eq!(
                reported(&map, &diags, code::E_AUTOLOAD_UNKNOWN_KEY),
                [["rotes: true"], ["code: true"], ["prefix: 'App'"]]
            );
            let help: String = diags
                .iter()
                .flat_map(|d| d.notes.clone())
                .filter(|n| n.starts_with("help:"))
                .collect();
            assert!(help.contains("`routes`"), "{help}");
        }

        #[test]
        fn a_feature_value_not_written_directly_does_not_compile() {
            let dir = TempDir::new("features-not-written");
            fs::create_dir_all(dir.path.join("src")).expect("create root");
            let (_, _, map, diags) = walk_lines(
                &dir,
                "autoload('./src', {prefix: 'App', code: 1, links: true});",
            );
            assert!(
                only(&diags, code::E_AUTOLOAD_PATH_NOT_WRITTEN_DIRECTLY),
                "{diags:?}"
            );
            assert_eq!(
                reported(&map, &diags, code::E_AUTOLOAD_PATH_NOT_WRITTEN_DIRECTLY),
                [["1"]]
            );
        }

        /// `routes` alone does not compile, and it does once another line
        /// adds `code` to the same folder or to a folder above it. The error
        /// names every line that reaches the folder.
        #[test]
        fn a_feature_that_needs_code_is_checked_on_the_added_features() {
            let dir = TempDir::new("features-needs-code");
            fs::create_dir_all(dir.path.join("src/Blog")).expect("create root");
            let (_, _, map, diags) = walk_lines(
                &dir,
                "autoload('./src', {prefix: 'App', routes: true});\n\
                 autoload('./src', {prefix: 'App', tests: true});",
            );
            assert!(
                only(&diags, code::E_AUTOLOAD_FEATURE_NEEDS_CODE),
                "{diags:?}"
            );
            assert_eq!(
                reported(&map, &diags, code::E_AUTOLOAD_FEATURE_NEEDS_CODE),
                [[
                    "routes: true",
                    "tests: true",
                    "autoload('./src', {prefix: 'App', tests: true});"
                ]]
            );

            let (_, _, _, diags) = walk_lines(
                &dir,
                "autoload('./src', {prefix: 'App', routes: true});\n\
                 autoload('./src', {prefix: 'App', code: true});\n\
                 autoload('./src/Blog', {prefix: 'Blog', discoverable: true});",
            );
            assert!(!diags.has_errors(), "{diags:?}");
        }

        /// Two lines of one prefix and one folder are one home with the
        /// features of both, and a line for a folder below it gets them too.
        #[test]
        fn two_lines_that_reach_one_folder_add_their_features() {
            let dir = TempDir::new("features-add-up");
            fs::create_dir_all(dir.path.join("src/Blog")).expect("create root");
            dir.write("src/Thing.nvs", "<?nvs\nnamespace App;\nclass Thing {}\n");
            let (_, built, _, diags) = walk_lines(
                &dir,
                "autoload('./src', {prefix: 'App', code: true});\n\
                 autoload('./src', {prefix: 'App', routes: true, links: true});\n\
                 autoload('./src/Blog', {prefix: 'Blog', tests: true});",
            );
            assert!(!diags.has_errors(), "{diags:?}");
            assert_eq!(
                built.render(&dir.path),
                concat!(
                    "prefixes (2)\n",
                    "  App   src       code, links, routes\n",
                    "  Blog  src/Blog  code, links, routes, tests\n",
                    "skipped (0)\n",
                    "missing (0)\n",
                )
            );
            assert!(built.resolve(&QName::parse(r"App\Thing")).hit.is_some());
        }

        /// A glob and a path that give one prefix two folders do not compile,
        /// and the error names both lines. Neither line wins.
        #[test]
        fn one_prefix_on_two_folders_does_not_compile() {
            let dir = TempDir::new("features-one-home");
            fs::create_dir_all(dir.path.join("Acme/src")).expect("create module");
            fs::create_dir_all(dir.path.join("override")).expect("create override");
            let (_, _, map, diags) = walk_lines(
                &dir,
                "autoload('./override', {prefix: 'Acme', code: true});\n\
                 autoload('./*/src', {code: true});",
            );
            assert!(only(&diags, code::E_DUPLICATE_AUTOLOAD_PREFIX), "{diags:?}");
            assert_eq!(
                reported(&map, &diags, code::E_DUPLICATE_AUTOLOAD_PREFIX),
                [[
                    "autoload('./*/src', {code: true});",
                    "autoload('./override', {prefix: 'Acme', code: true});"
                ]]
            );
        }

        #[test]
        fn a_path_without_a_star_needs_a_prefix() {
            let dir = TempDir::new("features-needs-prefix");
            fs::create_dir_all(dir.path.join("src")).expect("create root");
            let (_, built, map, diags) = walk_lines(&dir, "autoload('./src', {code: true});");
            assert!(
                only(&diags, code::E_AUTOLOAD_PATH_NEEDS_PREFIX),
                "{diags:?}"
            );
            assert_eq!(
                reported(&map, &diags, code::E_AUTOLOAD_PATH_NEEDS_PREFIX),
                [["'./src'"]]
            );
            assert!(built.is_empty());
        }

        /// Each folder a glob matches names its own prefix, behind `prefix`
        /// when the line writes one. A glob in a list does not compile.
        #[test]
        fn a_star_in_the_path_names_each_folder() {
            let dir = TempDir::new("features-glob");
            dir.write(
                "Shop/src/Cart.nvs",
                "<?nvs\nnamespace Shop;\nclass Cart {}\n",
            );
            dir.write(
                "main.nvs",
                "<?nvs\nrequire './Bootstrap.nvs';\nvar $cart = new Shop\\Cart();\n",
            );
            let (module, _, _, diags) = walk_lines(&dir, "autoload('./*/src', {code: true});");
            assert!(!diags.has_errors(), "{diags:?}");
            assert!(module.symbols.contains(&QName::parse(r"Shop\Cart")));

            let (_, built, _, diags) = walk_lines(
                &dir,
                "autoload('./*/src', {prefix: 'Framework', code: true});",
            );
            assert!(!diags.has_errors(), "{diags:?}");
            assert!(
                built
                    .resolve(&QName::parse(r"Framework\Shop\Cart"))
                    .hit
                    .is_some()
            );

            let (_, _, map, diags) = walk_lines(
                &dir,
                "autoload(['./lib', './*/src'], {prefix: 'App', code: true});",
            );
            assert_eq!(
                reported(&map, &diags, code::E_AUTOLOAD_GLOB_SHAPE),
                [["'./*/src'"]]
            );
        }

        /// The folders of a list are probed in the order written, and the
        /// first that has the file wins.
        #[test]
        fn a_list_of_paths_probes_in_order() {
            let dir = TempDir::new("features-list");
            dir.write(
                "override/Thing.nvs",
                "<?nvs\nnamespace App;\nclass Thing {}\n",
            );
            dir.write("src/Thing.nvs", "<?nvs\nnamespace App;\nclass Thing {}\n");
            dir.write("src/Other.nvs", "<?nvs\nnamespace App;\nclass Other {}\n");
            let (_, built, _, diags) = walk_lines(
                &dir,
                "autoload(['./override', './src'], {prefix: 'App', code: true});",
            );
            assert!(!diags.has_errors(), "{diags:?}");
            let thing = built.resolve(&QName::parse(r"App\Thing"));
            assert!(
                thing
                    .hit
                    .expect("the first folder wins")
                    .ends_with(Path::new("override").join("Thing.nvs"))
            );
            let other = built.resolve(&QName::parse(r"App\Other"));
            assert_eq!(other.tried.len(), 2);
            assert!(other.hit.is_some());
        }

        /// `nvs check --autoload-map` prints each folder with its features,
        /// then what a glob skipped and what is missing.
        #[test]
        fn the_autoload_map_prints_each_folders_features() {
            let dir = TempDir::new("features-render");
            for module in ["Blog/src", "Shop/src", ".git", "vendor", "lib"] {
                fs::create_dir_all(dir.path.join(module)).expect("create module");
            }
            let (_, built, _, diags) = walk_lines(
                &dir,
                "autoload('./*/src', {code: true, routes: true});\n\
                 autoload('./lib', {prefix: 'Lib', code: true});\n\
                 autoload('./gone', {prefix: 'Gone', links: true});",
            );
            assert!(!diags.has_errors(), "{diags:?}");
            assert_eq!(
                built.render(&dir.path),
                concat!(
                    "prefixes (4)\n",
                    "  Blog  Blog/src  code, routes\n",
                    "  Gone  gone      links\n",
                    "  Lib   lib       code\n",
                    "  Shop  Shop/src  code, routes\n",
                    "skipped (3)\n",
                    "  .git    not a PascalCase namespace segment\n",
                    "  lib     not a PascalCase namespace segment\n",
                    "  vendor  not a PascalCase namespace segment\n",
                    "missing (1)\n",
                    "  Gone  gone\n",
                )
            );
        }

        /// A prefix that starts with `Core` is `E0327` at the prefix. A prefix
        /// with `Core` further in is allowed.
        // covers: lang:programs/autoload-find-a-class-by-its-namespace
        #[test]
        fn a_prefix_under_core_is_an_error_at_the_line() {
            let dir = TempDir::new("prefix-under-core");
            fs::create_dir_all(dir.path.join("src")).expect("create root");
            let (_, built, map, diags) = walk_lines(
                &dir,
                "autoload('./src', {prefix: 'Core', code: true});\n\
                 autoload('./src', {prefix: 'Core\\Extra', links: true});\n\
                 autoload('./src', {prefix: 'App\\Core', code: true});",
            );
            assert!(only(&diags, code::E_AUTOLOAD_PREFIX_SHAPE), "{diags:?}");
            assert_eq!(
                reported(&map, &diags, code::E_AUTOLOAD_PREFIX_SHAPE),
                [
                    ["autoload('./src', {prefix: 'Core', code: true});"],
                    ["autoload('./src', {prefix: 'Core\\Extra', links: true});"]
                ]
            );
            let labels: String = diags
                .iter()
                .flat_map(|d| d.labels.clone())
                .map(|label| label.message)
                .collect();
            assert!(labels.contains("belongs to Novis"), "{labels}");
            assert_eq!(built.prefixes().len(), 1);
        }
    }

    /// The discovery scan (`rule:programs/autoload`) lists only the folders with
    /// `routes`, `commands`, `tests` or `discoverable`. Each case writes a
    /// bootstrap file with its lines and a route, and an entry whose router
    /// call asks for the scan.
    mod autoload_scan {
        use super::*;
        use crate::autoload::{Feature, Features};

        /// Walks `main.nvs`, which requires `Bootstrap.nvs` holding `lines`
        /// and calls `Core\Router::url`, which asks for the scan.
        fn scan_with(dir: &TempDir, lines: &str) -> (Module, AutoloadMap, SourceMap, Diagnostics) {
            dir.write(
                "Bootstrap.nvs",
                &format!(
                    "<?nvs\n{lines}\nclass Users {{ public static function show(): void {{}} }}\n"
                ),
            );
            dir.write(
                "main.nvs",
                "<?nvs\nrequire './Bootstrap.nvs';\nvar $x = Core\\Router::url(Users::show);\n",
            );
            let mut map = SourceMap::new();
            let entry_id = map.load(dir.path.join("main.nvs")).expect("load entry");
            let mut diags = Diagnostics::new();
            let stmts = parse_file(map.file(entry_id), &mut diags);
            let (module, _loaded, autoload) =
                resolve_program(entry_id, stmts, &mut map, CoreRoster::Trusted, &mut diags);
            (module, autoload, map, diags)
        }

        /// The features of the loaded file whose path ends with `tail`.
        fn features_of(module: &Module, map: &SourceMap, tail: &str) -> Features {
            let id = map
                .files()
                .find(|file| file.path().is_some_and(|path| path.ends_with(tail)))
                .map(nvs_diagnostics::SourceFile::id)
                .unwrap_or_else(|| panic!("{tail} was not loaded"));
            module.features.of(id)
        }

        fn mailer(dir: &TempDir) {
            fs::create_dir_all(dir.path.join("src")).expect("create root");
            dir.write(
                "src/Mailer.nvs",
                "<?nvs\nnamespace Framework;\nclass Mailer {}\n",
            );
        }

        #[test]
        fn a_code_only_folder_is_never_listed() {
            let dir = TempDir::new("scan-code-only");
            mailer(&dir);
            let (module, built, _, diags) = scan_with(
                &dir,
                "autoload('./src', {prefix: 'Framework', code: true});",
            );
            assert!(!diags.has_errors(), "{diags:?}");
            assert!(!module.symbols.contains(&QName::parse(r"Framework\Mailer")));
            assert!(built.probe_trace().listed().is_empty());
            assert!(built.enumerate_listed().is_empty());
            assert_eq!(built.enumerate().len(), 1);
        }

        #[test]
        fn a_links_only_folder_is_never_listed() {
            let dir = TempDir::new("scan-links-only");
            mailer(&dir);
            let (module, built, _, diags) = scan_with(
                &dir,
                "autoload('./src', {prefix: 'Framework', links: true});",
            );
            assert!(!diags.has_errors(), "{diags:?}");
            assert!(!module.symbols.contains(&QName::parse(r"Framework\Mailer")));
            assert!(built.probe_trace().listed().is_empty());
            assert!(built.enumerate().is_empty());
        }

        /// A folder with `routes` is listed, and the file the scan loaded has
        /// the features of its folder and no other.
        #[test]
        fn a_folder_with_routes_is_listed_by_a_router_call() {
            let dir = TempDir::new("scan-routes");
            mailer(&dir);
            let (module, built, map, diags) = scan_with(
                &dir,
                "autoload('./src', {prefix: 'Framework', code: true, routes: true});",
            );
            assert!(!diags.has_errors(), "{diags:?}");
            assert!(module.symbols.contains(&QName::parse(r"Framework\Mailer")));
            assert_eq!(built.probe_trace().listed().len(), 1);
            assert_eq!(
                features_of(&module, &map, "Mailer.nvs"),
                Features::NONE.with(Feature::Code).with(Feature::Routes)
            );
            assert_eq!(
                features_of(&module, &map, "Bootstrap.nvs"),
                Features::every()
            );
        }

        /// The line `nvs pkg fetch` writes into `vendor/packages.nvs`, as
        /// `fetch::autoloads` spells it: the package's classes load by name,
        /// with `code` alone, and its folder is never listed.
        #[test]
        fn a_fetched_package_line_adds_code_only() {
            let dir = TempDir::new("scan-fetched-package");
            fs::create_dir_all(dir.path.join("vendor/acme/http/src")).expect("create root");
            dir.write(
                "vendor/acme/http/src/Client.nvs",
                "<?nvs\nnamespace Acme\\Http;\nclass Client {}\n",
            );
            dir.write(
                "vendor/packages.nvs",
                "<?nvs\nautoload('./acme/http/src', { prefix: 'Acme\\Http', code: true });\n",
            );
            let (module, built, map, diags) = scan_with(
                &dir,
                "require './vendor/packages.nvs';\nvar $client = new Acme\\Http\\Client();",
            );
            assert!(!diags.has_errors(), "{diags:?}");
            assert!(module.symbols.contains(&QName::parse(r"Acme\Http\Client")));
            assert_eq!(
                features_of(&module, &map, "Client.nvs"),
                Features::NONE.with(Feature::Code)
            );
            assert!(built.probe_trace().listed().is_empty());
        }
    }

    /// The walk shape of `text`, parsed as one file.
    fn shape_of(text: &str) -> Option<WalkShape> {
        let mut map = SourceMap::new();
        let id = map.add("shape.nvs", text);
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(id), &mut diags);
        walk_shape(&stmts, map.file(id))
    }

    /// A class whose `total` method returns `body`, and which requires `lib.nvs`.
    fn shop(body: &str) -> String {
        format!(
            "<?nvs\nnamespace Shop;\nrequire 'lib.nvs';\n\nclass Cart {{\n    public static function total(): int {{\n{body}\n    }}\n}}\n"
        )
    }

    #[test]
    fn a_body_edit_that_moves_every_line_keeps_the_walk_shape() {
        let before = shape_of(&shop("        return Price::of(1);"));
        let after = shape_of(&shop(
            "\n\n        // two lines more\n        return Price::of(2);",
        ));
        assert!(before.is_some());
        assert_eq!(before, after);
    }

    #[test]
    fn a_new_class_name_a_new_require_or_a_scan_moves_the_walk_shape() {
        let before = shape_of(&shop("        return Price::of(1);"));
        for edited in [
            shop("        return Tax::of(1);"),
            shop("        return Price::of(Tax::of(1));"),
            shop("        require 'more.nvs';\n        return Price::of(1);"),
        ] {
            assert_ne!(before, shape_of(&edited), "{edited}");
        }
    }

    #[test]
    fn a_file_that_declares_an_autoload_has_no_walk_shape() {
        assert_eq!(
            shape_of("<?nvs\nautoload('./src', {prefix: 'Shop', code: true});\n"),
            None
        );
    }
}
