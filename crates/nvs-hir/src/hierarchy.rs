//! The class hierarchy graph: `extends`/`implements` resolved to real
//! [`crate::Symbol`]s.
//!
//! There is no trait-use flattening or `insteadof` collision resolution here:
//! `rule:classes/no-traits`
//! leaves the language no `trait` at all, offering instead an
//! interface default/private method (shared behavior) and `implements
//! Interface by $field;` delegation (shared state). Neither of those is this
//! module's business either: a default method's body and a private one's visibility are
//! `nvs_types`', and the `by $field` forwards of `rule:classes/delegation-by-property`
//! are resolved in
//! `nvs_types::conformance` and emitted in `nvs_ir::lower`, both of which need
//! the signature table this pass runs before. This module's own share is the
//! edge — the resolved `implements` target the delegation clause hangs off.
//!
//! Built in the same two-pass shape as [`crate::resolve`]: [`HierarchyResolver::collect_links`]
//! walks a file's declarations, recording each one's raw `extends`/
//! `implements` references together with the namespace and `use` imports
//! active at that point (an unqualified reference needs both to resolve the
//! same way PHP would). [`HierarchyResolver::resolve`] then checks every
//! reference against the already-built [`SymbolTable`] in a second pass, so
//! a forward reference to a not-yet-declared parent works the same way a
//! `use` import already does.
//!
//! The graph answers in two directions. [`implements_interface`] asks it
//! downward — does this one name reach that one — and every member lookup in
//! `nvs-types` rides on that. [`implementors`] asks it upward — which names
//! reach *this* one — which is `rule:programs/classes`'s `Core\Program::classes<T>()`
//! and, through the same enumeration, `rule:routing/routes-are-compiled-not-registered`'s route table. The upward
//! question is why a link record carries [`ClassLinks::concrete`]: it is the
//! only one whose answer excludes an abstract class.
//!
//! [`crate::errors`]' exception tree is seeded into every [`ClassGraph`] this
//! module builds, before a single declared link is resolved — see
//! [`seed_exception_tree`] for why that is the graph's job rather than each
//! consumer's.
//!
//! **A target under `Core` ([`QName::is_core`]) is resolved against a roster
//! the caller hands in**, so every link error still comes from this one pass.
//! The roster arrives as a [`CoreRoster`] rather than being read here because
//! this crate depends on `nvs-diagnostics` and `nvs-syntax` and nothing else,
//! which is the graph position that makes a class link resolvable before the
//! stdlib exists. `nvs_stdlib::registry::link_targets` is what the front ends
//! build one from, and that function owns the bound on which names are in it;
//! a caller with no stdlib in hand passes [`CoreRoster::Trusted`], never an
//! empty slice.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use nvs_diagnostics::{Diagnostic, Diagnostics, SourceFile, SourceId, Span, code};
use nvs_syntax::ast::{Modifier, Name, NamespaceDecl, Stmt, StmtKind};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::imports::{self, ImportSite};
use crate::qname::QName;
use crate::resolve::name_text;
use crate::symbol::{SymbolKind, SymbolTable};
use crate::use_maps::{UseMap, UseMaps};
use crate::uses::{Table, Uses};

/// Which names the `Core` namespace declares, as the link pass is told them.
///
/// `Core` is compiler-owned (`rule:core-api/reserved-namespace`), so no source
/// file declares a name under it and the [`SymbolTable`] this pass checks
/// against can never hold one. A roster is therefore the only authority there
/// is, and it arrives from the caller rather than from `nvs_stdlib::registry`
/// directly: this crate depends on `nvs-diagnostics` and `nvs-syntax` and
/// nothing else, which is the graph position that makes a class link
/// resolvable before the stdlib exists.
///
/// **There are two cases and no third, because an empty roster is a real
/// answer.** A caller holding the stdlib passes [`Self::Names`], and a link
/// naming something outside it is refused; a caller with no stdlib in hand —
/// [`crate::resolve::resolve_file`] and every fixture helper that resolves a
/// file on its own — passes [`Self::Trusted`], and every `Core` name is taken
/// on faith the way a `use` import is. A bare slice could not tell those
/// apart: `&[]` would mean "the `Core` namespace declares nothing" and refuse
/// every link in those fixtures.
#[derive(Clone, Copy, Debug, Default)]
pub enum CoreRoster<'a> {
    /// Every name under `Core` exists. What a caller that cannot see the
    /// stdlib's roster is asking for, and never a claim that the roster is
    /// empty.
    #[default]
    Trusted,
    /// Exactly these names exist, fully qualified and spelled as source writes
    /// them (`Core\Arr`).
    Names {
        /// The names a link clause may resolve to.
        /// `nvs_stdlib::registry::link_targets` builds it.
        links: &'a [&'a str],
        /// The `Core` interfaces that exist but that only `Core` classes
        /// implement. A link naming one gets
        /// [`code::E_CORE_INTERFACE_NOT_IMPLEMENTABLE`] instead of the
        /// "no such class" a name in neither list gets.
        /// `nvs_stdlib::registry::closed_interfaces` builds it.
        closed: &'a [&'a str],
        /// The `Core` classes. Each is also in `links`, because a fix may
        /// offer to import one, but a link naming one gets
        /// [`code::E_CORE_CLASS_NOT_EXTENDABLE`]
        /// (`rule:core-api/core-classes-are-sealed`).
        /// `nvs_stdlib::registry::sealed_classes` builds it.
        sealed: &'a [&'a str],
        /// Every name a `use` may import from `Core`: each class, interface
        /// and enum, each `Core` exception and each compiler attribute. A
        /// `use` naming one of them, or a namespace one of them is under,
        /// resolves. `nvs_types::core_lib::importable` builds it.
        imports: &'a [&'a str],
    },
}

impl CoreRoster<'_> {
    /// The names this roster holds, spelled as source writes them, and empty
    /// for [`Self::Trusted`]: a roster that takes every name on faith can
    /// list none, which is the right answer for a reader offering one of
    /// them — a fixture with no stdlib in hand has no `Core\Request` to
    /// import.
    #[must_use]
    pub const fn names(&self) -> &[&str] {
        match self {
            Self::Trusted => &[],
            Self::Names { links, .. } => links,
        }
    }

    /// Whether `qname` is one of [`Self::Names`]'s `closed` interfaces, matched
    /// the way [`Self::holds`] matches. Always `false` for [`Self::Trusted`],
    /// which holds every name already.
    #[must_use]
    pub fn closes(&self, qname: &QName) -> bool {
        match self {
            Self::Trusted => false,
            Self::Names { closed, .. } => {
                let written = qname.as_str();
                closed.iter().any(|name| name.eq_ignore_ascii_case(written))
            }
        }
    }

    /// Whether `qname` is a `Core` class no link may name
    /// (`rule:core-api/core-classes-are-sealed`): one of [`Self::Names`]'s
    /// `sealed` classes, or an entry of [`crate::errors::TREE`] under `Core`.
    /// The second half is asked of every roster, [`Self::Trusted`] included,
    /// because the tree is data this crate carries. Matched the way
    /// [`Self::holds`] matches. An entry equal to `qname` without regard to
    /// case is under `Core` exactly when `qname` is, so no entry is parsed and
    /// no name is built.
    #[must_use]
    pub fn seals(&self, qname: &QName) -> bool {
        if !qname.is_core() {
            return false;
        }
        let written = qname.as_str();
        let sealed: &[&str] = match self {
            Self::Trusted => &[],
            Self::Names { sealed, .. } => sealed,
        };
        sealed
            .iter()
            .chain(crate::errors::TREE.iter().map(|(name, _)| name))
            .any(|name| name.eq_ignore_ascii_case(written))
    }

    /// Whether this roster says `qname` exists. Matched without regard to
    /// ASCII case, the same comparison [`QName::is_core`] makes on the first
    /// segment, so one roster answers every spelling of a name.
    #[must_use]
    pub fn holds(&self, qname: &QName) -> bool {
        match self {
            Self::Trusted => true,
            Self::Names { links, .. } => {
                let written = qname.as_str();
                if qname.is_core() {
                    nvs_footprint::class(written);
                }
                links.iter().any(|name| name.eq_ignore_ascii_case(written))
            }
        }
    }

    /// Whether `qname` is one of [`Self::Names`]' `imports` itself, and not
    /// only a namespace one of them is under. Matched as [`Self::holds`]
    /// matches, and always `true` for [`Self::Trusted`].
    #[must_use]
    pub fn imports_exactly(&self, qname: &QName) -> bool {
        match self {
            Self::Trusted => true,
            Self::Names { imports, .. } => {
                let written = qname.as_str();
                imports
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(written))
            }
        }
    }

    /// Whether a `use` may import `qname` from `Core`: it is one of
    /// [`Self::Names`]'s `imports`, or a namespace one of them is under, so
    /// `use Core\Db;` resolves because `Core\Db\Connection` exists. Matched
    /// without regard to ASCII case, as [`Self::holds`] matches. Always `true`
    /// for [`Self::Trusted`].
    #[must_use]
    pub fn imports(&self, qname: &QName) -> bool {
        match self {
            Self::Trusted => true,
            Self::Names { imports, .. } => {
                let written = qname.as_str();
                imports.iter().any(|name| {
                    name.eq_ignore_ascii_case(written)
                        || name.len() > written.len()
                            && name.as_bytes()[written.len()] == b'\\'
                            && name[..written.len()].eq_ignore_ascii_case(written)
                })
            }
        }
    }
}

/// One class/interface's resolved links to other declarations. Never built
/// for an enum: `rule:enums/no-class-machinery` already rejects `implements` on an enum at
/// parse time, and an enum has no `extends` grammar at all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClassLinks {
    /// The superclass (a class has at most one) or the extended interfaces
    /// (an interface may list several) — both live in the same field, since
    /// only the owning [`SymbolKind`] tells them apart, and every consumer
    /// needs the same "walk the parents" operation either way.
    pub extends: Vec<QName>,
    /// The implemented interfaces (class only).
    pub implements: Vec<QName>,
    /// Whether this is a class the program can instantiate — a `class`
    /// declaration carrying no `abstract` modifier. An interface is never
    /// one.
    ///
    /// It lives on the edge record rather than on [`crate::Symbol`] because
    /// the one question that asks it — [`implementors`], `rule:programs/classes`'s
    /// "an abstract class is never listed" — is already walking this
    /// graph for the `implements` half of the same answer, and a second
    /// table consulted per candidate would be a second place for the two to
    /// disagree.
    pub concrete: bool,
}

/// Every declaration's resolved [`ClassLinks`], keyed by its [`QName`].
///
/// Two graphs are equal when they hold the same links and blocks. A fold of
/// signature parts compares the graph it was folded over with the current one
/// (`nvs_types`'s `partial` module), one compare per declaration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClassGraph {
    links: FxHashMap<QName, ClassLinks>,
    /// Each `extend` block whose target resolved, keyed by the block's name
    /// (`rule:classes/an-extend-block-adds-members-to-a-type`). A block is no
    /// link of its target: the target's [`ClassLinks`] never change.
    blocks: FxHashMap<QName, QName>,
}

/// Every public read of the graph that answers about a declaration records
/// it while a file's walk records reads of this graph
/// ([`crate::uses::record_read`]): a lookup of one name records that class's
/// header, which has its kind, its modifiers, its `extends` and its
/// `implements`, or a block's target, and a view of every entry records every
/// class. A `Core` name is not recorded, because the binary fixes it. The
/// walks in this module read the map itself, and their callers record.
/// **Cost:** one thread-local read and one compare per read.
impl ClassGraph {
    /// The type an `extend` block adds members to, if `block` names one whose
    /// target resolved.
    #[must_use]
    pub fn block_target(&self, block: &QName) -> Option<&QName> {
        self.record_class(block);
        self.blocks.get(block)
    }

    /// Every `extend` block whose target resolved, with that target, in no
    /// particular order.
    pub fn blocks(&self) -> impl Iterator<Item = (&QName, &QName)> {
        self.record_every_class();
        self.blocks.iter()
    }

    /// The resolved links for one declared class/interface, if it was one of
    /// those kinds (an enum has no entry).
    #[must_use]
    pub fn get(&self, qname: &QName) -> Option<&ClassLinks> {
        self.record_class(qname);
        self.links.get(qname)
    }

    /// [`Self::get`] by the text of the name, so a caller that has only the
    /// text builds no name to ask.
    #[must_use]
    pub fn get_text(&self, name: &str) -> Option<&ClassLinks> {
        let found = self.links.get_key_value(name);
        crate::uses::record_read(Table::Graph, self, |uses| {
            if !QName::text_is_core(name) {
                match found {
                    Some((qname, _)) => uses.class(qname),
                    None => uses.class_text(name),
                }
            }
        });
        found.map(|(_, links)| links)
    }

    /// Records a read of `qname`'s header, unless it is a `Core` name.
    fn record_class(&self, qname: &QName) {
        crate::uses::record_read(Table::Graph, self, |uses| {
            if !qname.is_core() {
                uses.class(qname);
            }
        });
    }

    /// Records a read of every class the program declares.
    fn record_every_class(&self) {
        crate::uses::record_read(Table::Graph, self, Uses::every_class);
    }

    /// Records one name's links, replacing any already there.
    ///
    /// Exists for links no [`HierarchyResolver::resolve`] produced:
    /// [`crate::errors::TREE`]'s, which have no source text and are seeded by
    /// [`seed_exception_tree`] before the first declared link is resolved, and
    /// an editor's copy of the graph widened by [`HierarchyResolver::written`]
    /// with a class the program has not loaded.
    pub fn insert(&mut self, qname: QName, links: ClassLinks) {
        self.links.insert(qname, links);
    }

    /// How many declarations have a links entry.
    #[must_use]
    pub fn len(&self) -> usize {
        self.record_every_class();
        self.links.len()
    }

    /// Whether nothing has been resolved.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.record_every_class();
        self.links.is_empty()
    }
}

/// A name as written at some reference site — kept as text plus a span
/// rather than resolved immediately, since resolution needs the whole
/// [`SymbolTable`] and a reference may point forward to a declaration not
/// collected yet.
#[derive(Clone, Debug)]
struct RawRef {
    text: String,
    span: Span,
}

/// One class/interface's raw, not-yet-resolved links, plus the namespace and
/// imports active where it was declared.
#[derive(Debug)]
struct PendingLinks {
    qname: QName,
    /// Whether this is a class or interface declaration — decides which
    /// [`SymbolKind`] an `extends` reference is allowed to name (a class's
    /// superclass must itself be a class; an interface's parents must
    /// themselves be interfaces).
    own_kind: SymbolKind,
    /// [`ClassLinks::concrete`], read off the declaration's own modifiers
    /// here because this is the last pass holding them.
    concrete: bool,
    namespace: Vec<String>,
    imports: Arc<UseMap>,
    /// Where a `use` line goes for a name this declaration's clauses write,
    /// read while the file's statements were still in hand
    /// (`crate::imports::site_in`): the undeclared-name diagnostic a clause
    /// can raise carries the import that would resolve it, and by the time
    /// [`HierarchyResolver::resolve`] raises one the statements are gone.
    import_site: Option<ImportSite>,
    extends: Vec<RawRef>,
    implements: Vec<RawRef>,
}

impl PendingLinks {
    fn new(
        qname: QName,
        own_kind: SymbolKind,
        concrete: bool,
        namespace: Vec<String>,
        imports: Arc<UseMap>,
        import_site: Option<ImportSite>,
    ) -> Self {
        Self {
            qname,
            own_kind,
            concrete,
            namespace,
            imports,
            import_site,
            extends: Vec::new(),
            implements: Vec::new(),
        }
    }
}

/// Resolves `extends`/`implements` across one or more parsed files into a
/// [`ClassGraph`]. Call [`Self::collect_links`] once per file, then a single
/// closing [`Self::resolve`] once every file sharing the target
/// [`SymbolTable`] has been collected — the same two-step shape as
/// [`crate::resolve::Resolver`], for the same reason: a reference may name a
/// declaration from another file.
#[derive(Debug, Default)]
pub struct HierarchyResolver<'a> {
    pending: Vec<PendingLinks>,
    /// Every `extend` block's target, as written, with the block's own
    /// name, namespace and imports in [`PendingLinks`]' shape. Its `extends`
    /// holds the one target and its `implements` is empty.
    blocks: Vec<PendingLinks>,
    /// Each file that declared a class, an interface or a block, in the order
    /// it was collected, with its declarations in `pending` and `blocks`.
    files: Vec<FilePart>,
    core: CoreRoster<'a>,
}

/// One file's part of what [`HierarchyResolver`] collected.
#[derive(Debug)]
struct FilePart {
    file: SourceId,
    classes: Range<usize>,
    blocks: Range<usize>,
    /// Whether any declaration of the file names a parent, an interface or a
    /// block target. Only such a file records what it looked up.
    refs: bool,
}

impl<'a> HierarchyResolver<'a> {
    /// A resolver with nothing collected yet, holding the roster every link
    /// under `Core` is resolved against. See [`CoreRoster`] for what a caller
    /// with no stdlib in hand passes.
    #[must_use]
    pub fn new(core: CoreRoster<'a>) -> Self {
        Self {
            pending: Vec::new(),
            blocks: Vec::new(),
            files: Vec::new(),
            core,
        }
    }

    /// Walks `stmts`, recording every class/interface's raw
    /// `extends`/`implements` references. Recurses into `namespace { ... }`
    /// blocks; a `namespace Name;` statement changes the namespace and
    /// resets the tracked imports for the rest of this call's statement
    /// sequence, matching [`crate::resolve::Resolver::collect_declarations`].
    pub fn collect_links(&mut self, stmts: &[Stmt], src: &SourceFile) {
        self.collect_links_with(stmts, src, &UseMaps::of(stmts, src), None);
    }

    /// [`Self::collect_links`] with the file's `use` maps already built, as the
    /// resolver builds them, so no `use` line is parsed again and each class
    /// shares the map in force at it. `symbols`, when the resolver has
    /// declared the file's names in it, gives each class its declared name.
    pub fn collect_links_with(
        &mut self,
        stmts: &[Stmt],
        src: &SourceFile,
        uses: &UseMaps,
        symbols: Option<&SymbolTable>,
    ) {
        let (classes, blocks) = (self.pending.len(), self.blocks.len());
        self.collect_in(stmts, src, &[], false, uses, symbols);
        let classes = classes..self.pending.len();
        let blocks = blocks..self.blocks.len();
        if classes.is_empty() && blocks.is_empty() {
            return;
        }
        let refs = self.pending[classes.clone()]
            .iter()
            .chain(&self.blocks[blocks.clone()])
            .any(|links| !links.extends.is_empty() || !links.implements.is_empty());
        self.files.push(FilePart {
            file: src.id(),
            classes,
            blocks,
            refs,
        });
    }

    /// `bracketed` says whether `stmts` is the block of a `namespace Name {}`
    /// rather than the file, which is what decides where a `use` line for a
    /// clause's undeclared name would go (`crate::imports::site_in`).
    fn collect_in(
        &mut self,
        stmts: &[Stmt],
        src: &SourceFile,
        namespace: &[String],
        bracketed: bool,
        uses: &UseMaps,
        symbols: Option<&SymbolTable>,
    ) {
        let mut current_ns: Cow<'_, [String]> = Cow::Borrowed(namespace);
        let mut above = imports::SitesAbove::default();

        for stmt in stmts {
            match &stmt.kind {
                StmtKind::NamespaceDecl(NamespaceDecl { body, .. }) => {
                    let new_ns = uses.namespace_of(stmt, src);
                    match body {
                        Some(block) => {
                            self.collect_in(&block.stmts, src, &new_ns, true, uses, symbols);
                        }
                        None => current_ns = new_ns,
                    }
                }
                StmtKind::ClassDecl(decl) => {
                    let mut pending = PendingLinks::new(
                        SymbolTable::declared_name(
                            symbols,
                            &current_ns,
                            name_text(src, &decl.name),
                        ),
                        SymbolKind::Class,
                        !decl.modifiers.contains(&Modifier::Abstract),
                        current_ns.to_vec(),
                        uses.shared_before(stmt),
                        above.site(src, stmt.span.start, bracketed),
                    );
                    if let Some(base) = &decl.extends {
                        pending.extends.push(raw_ref(src, base));
                    }
                    for iface in &decl.implements {
                        pending.implements.push(raw_ref(src, &iface.name));
                    }
                    self.pending.push(pending);
                }
                StmtKind::InterfaceDecl(decl) => {
                    let mut pending = PendingLinks::new(
                        SymbolTable::declared_name(
                            symbols,
                            &current_ns,
                            name_text(src, &decl.name),
                        ),
                        SymbolKind::Interface,
                        false,
                        current_ns.to_vec(),
                        uses.shared_before(stmt),
                        above.site(src, stmt.span.start, bracketed),
                    );
                    for parent in &decl.extends {
                        pending.extends.push(raw_ref(src, parent));
                    }
                    self.pending.push(pending);
                }
                StmtKind::ExtendDecl(decl) => {
                    let mut pending = PendingLinks::new(
                        SymbolTable::declared_name(
                            symbols,
                            &current_ns,
                            name_text(src, &decl.name),
                        ),
                        SymbolKind::Extend,
                        false,
                        current_ns.to_vec(),
                        uses.shared_before(stmt),
                        above.site(src, stmt.span.start, bracketed),
                    );
                    pending.extends.push(raw_ref(src, &decl.target));
                    self.blocks.push(pending);
                }
                _ => {}
            }
            above.pass(stmt);
        }
    }

    /// Checks every reference collected so far against `symbols`, reporting
    /// `E_UNDEFINED_CLASS` for one that names nothing declared or the wrong
    /// kind of declaration and `E_CIRCULAR_INHERITANCE` for an `extends`
    /// cycle. Call once, after every file sharing this `SymbolTable` has run
    /// [`Self::collect_links`].
    #[must_use]
    pub fn resolve(self, symbols: &SymbolTable, diags: &mut Diagnostics) -> ClassGraph {
        self.resolve_recording(symbols, diags, &mut crate::uses::FileUses::off())
    }

    /// [`Self::resolve`], recording into `uses` each parent and interface a
    /// link names, or the name it failed to find, under the file of the class
    /// that wrote the link.
    #[must_use]
    pub fn resolve_recording(
        self,
        symbols: &SymbolTable,
        diags: &mut Diagnostics,
        uses: &mut crate::uses::FileUses,
    ) -> ClassGraph {
        self.resolve_kept(symbols, diags, uses, None)
    }

    /// [`Self::resolve_recording`], keeping each file's part of the graph in
    /// `kept` for the next call. A file whose part still holds is not
    /// resolved again ([`KeptLinks`] says when a part holds), and when every
    /// part holds and the files are the ones the kept graph was folded from,
    /// that graph is the result.
    #[must_use]
    pub fn resolve_kept(
        self,
        symbols: &SymbolTable,
        diags: &mut Diagnostics,
        uses: &mut crate::uses::FileUses,
        mut kept: Option<&mut KeptLinks>,
    ) -> ClassGraph {
        let core = self.core;
        let order: Vec<SourceId> = self.files.iter().map(|part| part.file).collect();
        let mut fresh: Vec<Option<Fresh>> = Vec::with_capacity(self.files.len());
        for part in &self.files {
            let classes = &self.pending[part.classes.clone()];
            let blocks = &self.blocks[part.blocks.clone()];
            let holds = kept
                .as_deref()
                .and_then(|kept| kept.parts.get(&part.file))
                .is_some_and(|held| held.holds(classes, blocks, symbols, core));
            if holds {
                fresh.push(None);
                continue;
            }
            if let Some(kept) = kept.as_deref_mut() {
                kept.resolved += 1;
            }
            fresh.push(Some(Fresh::classes(
                classes,
                symbols,
                core,
                uses.is_on(),
                diags,
            )));
        }

        if let Some(kept) = kept.as_deref()
            && fresh.iter().all(Option::is_none)
            && let Some((folded_from, graph)) = &kept.fold
            && *folded_from == order
        {
            let recording = uses.is_on();
            for part in self.files.iter().filter(|part| part.refs && recording) {
                if let Some(held) = kept.parts.get(&part.file) {
                    uses.at(part.file).absorb(held.uses.clone());
                }
            }
            return graph.clone();
        }

        let mut graph = ClassGraph::default();
        seed_exception_tree(&mut graph);
        for (part, made) in self.files.iter().zip(&fresh) {
            match made {
                Some(made) => {
                    for (qname, links) in &made.links {
                        graph.links.insert(qname.clone(), links.clone());
                    }
                }
                None => {
                    if let Some(held) = kept.as_deref().and_then(|kept| kept.parts.get(&part.file))
                    {
                        for decl in &held.classes {
                            graph.links.insert(decl.qname.clone(), decl.links());
                        }
                    }
                }
            }
        }

        let before = diags.len();
        for made in fresh.iter().flatten() {
            for (class, span) in &made.below_root {
                report_revocable_below_root(class, *span, &graph, diags);
            }
        }
        detect_cycles(&graph, symbols, diags);
        let mut clean = diags.len() == before;

        for (part, made) in self.files.iter().zip(&mut fresh) {
            match made {
                Some(made) => {
                    made.blocks(&self.blocks[part.blocks.clone()], symbols, core, diags);
                    for (block, target) in &made.kept_blocks {
                        graph.blocks.insert(block.clone(), target.0.clone());
                    }
                    clean &= made.clean;
                }
                None => {
                    if let Some(held) = kept.as_deref().and_then(|kept| kept.parts.get(&part.file))
                    {
                        for (block, target) in &held.blocks {
                            graph.blocks.insert(block.clone(), target.0.clone());
                        }
                    }
                }
            }
        }

        for (part, made) in self.files.iter().zip(&fresh) {
            if !part.refs || !uses.is_on() {
                continue;
            }
            let own = match made {
                Some(made) => made.uses.clone(),
                None => match kept.as_deref().and_then(|kept| kept.parts.get(&part.file)) {
                    Some(held) => held.uses.clone(),
                    None => continue,
                },
            };
            uses.at(part.file).absorb(own);
        }

        if let Some(kept) = kept {
            kept.folds += 1;
            for (part, made) in self.files.iter().zip(fresh) {
                let Some(made) = made else {
                    continue;
                };
                if made.clean {
                    kept.parts.insert(
                        part.file,
                        LinkPart {
                            classes: made.decls,
                            blocks: made.kept_blocks,
                            uses: made.uses,
                        },
                    );
                } else {
                    kept.parts.remove(&part.file);
                }
            }
            kept.fold = clean.then(|| (order, graph.clone()));
        }
        graph
    }

    /// Every declaration collected so far, with each `extends`/`implements`
    /// name resolved by [`resolve_ref`] alone.
    ///
    /// This is the half of [`Self::resolve`] that needs no [`SymbolTable`]: a
    /// name is not checked against anything, so a name nothing declares, or a
    /// parent of the wrong kind, is kept as written, and no diagnostic is
    /// raised. It is for an editor that reads a file the program has not
    /// loaded and asks what that file's class would be a subtype of. The
    /// checker reports anything wrong with the links once the program loads it.
    #[must_use]
    pub fn written(&self) -> Vec<(QName, SymbolKind, ClassLinks)> {
        self.pending
            .iter()
            .map(|pending| {
                let resolve = |refs: &[RawRef]| -> Vec<QName> {
                    refs.iter()
                        .map(|raw| resolve_ref(&raw.text, &pending.namespace, &pending.imports))
                        .collect()
                };
                let links = ClassLinks {
                    extends: resolve(&pending.extends),
                    implements: resolve(&pending.implements),
                    concrete: pending.concrete,
                };
                (pending.qname.clone(), pending.own_kind, links)
            })
            .collect()
    }

    /// Every `extend` block collected so far, with the type it adds members
    /// to resolved by [`resolve_ref`] alone, on [`Self::written`]'s terms: a
    /// target nothing declares is kept as written. It is for an editor that
    /// offers what a block the program has not loaded adds
    /// (`rule:classes/an-extend-block-adds-members-to-a-type`).
    #[must_use]
    pub fn written_blocks(&self) -> Vec<(QName, QName)> {
        self.blocks
            .iter()
            .filter_map(|block| {
                let raw = block.extends.first()?;
                let target = resolve_ref(&raw.text, &block.namespace, &block.imports);
                Some((block.qname.clone(), target))
            })
            .collect()
    }
}

/// Each file's part of the class graph, kept from one walk to the next, and
/// the graph the last walk folded from the parts.
///
/// A file's part is the links of the classes, interfaces and `extend` blocks
/// it declares. Its reads are what each link's name resolved to and what the
/// symbol table or the `Core` roster says of that name: whether it is
/// declared, and as which kind. The next walk collects the file's links
/// again, because a link's span moves with any edit above it. The part holds
/// when every declaration has the same name, kind and modifiers, and each of
/// its links resolves to the same name with the same answer. Then the part
/// is not resolved again. A body edit and an edit to another member keep
/// every part.
///
/// When every part holds and the walk collected the files the kept graph was
/// folded from, in the same order, the kept graph is the result, and nothing
/// is folded. Otherwise the parts are folded again in file order, and the
/// passes over the whole graph run again: the cycle check and the check of a
/// revocable interface below a root class.
///
/// A part that reported a diagnostic is not kept, and neither is a fold
/// that did, because a diagnostic holds a span. Both are resolved again by
/// the next walk.
///
/// # What it costs
///
/// Per file that declares a class: each declaration's name and links, one
/// small answer per link, and the names its links looked up. One graph of
/// the last program's links. A walk compares each part with one lookup per
/// link, where resolving it costs the same lookup and the diagnostics.
#[derive(Debug, Default)]
pub struct KeptLinks {
    parts: FxHashMap<SourceId, LinkPart>,
    fold: Option<(Vec<SourceId>, ClassGraph)>,
    resolved: usize,
    folds: usize,
}

impl KeptLinks {
    /// Nothing kept yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many files' parts were resolved since this was made.
    #[must_use]
    pub const fn resolved(&self) -> usize {
        self.resolved
    }

    /// How many times the parts were folded into a graph since this was made.
    #[must_use]
    pub const fn folds(&self) -> usize {
        self.folds
    }

    /// Whether the kept part of `src`, whose statements are `stmts` now,
    /// still holds against `symbols`: the file declares the same classes with
    /// the same links, and each link resolves as before. `Some` when it holds,
    /// with what the part's links looked up where the walk records it for the
    /// file, and `None` when the part does not hold or was not kept. A file
    /// that declares no class, no interface and no block holds where no part
    /// is kept for it. **Cost:** one collection of the file's links, and one
    /// lookup per link.
    #[must_use]
    pub(crate) fn holds_for(
        &self,
        (stmts, src, maps): (&[Stmt], &SourceFile, &UseMaps),
        symbols: &SymbolTable,
        core: CoreRoster<'_>,
    ) -> Option<Option<crate::uses::Uses>> {
        let mut fresh = HierarchyResolver::new(core);
        fresh.collect_links_with(stmts, src, maps, Some(symbols));
        let held = self.parts.get(&src.id());
        let Some(part) = fresh.files.first() else {
            return held.is_none().then_some(None);
        };
        let held = held?;
        let classes = &fresh.pending[part.classes.clone()];
        let blocks = &fresh.blocks[part.blocks.clone()];
        held.holds(classes, blocks, symbols, core)
            .then(|| part.refs.then(|| held.uses.clone()))
    }

    /// Keeps only the parts of the files `keep` returns `true` for. A fold
    /// that read a deleted part is deleted too.
    pub fn retain(&mut self, mut keep: impl FnMut(SourceId) -> bool) {
        self.parts.retain(|id, _| keep(*id));
        let parts = &self.parts;
        if self
            .fold
            .as_ref()
            .is_some_and(|(order, _)| order.iter().any(|id| !parts.contains_key(id)))
        {
            self.fold = None;
        }
    }
}

/// One file's kept part of the class graph.
#[derive(Debug)]
struct LinkPart {
    classes: Vec<KeptDecl>,
    /// Each `extend` block's name, its target and the target's answer.
    blocks: Vec<(QName, (QName, Answer))>,
    /// What the part's links looked up.
    uses: crate::uses::Uses,
}

impl LinkPart {
    /// Whether `classes` and `blocks`, as one walk collected them, resolve to
    /// this part.
    fn holds(
        &self,
        classes: &[PendingLinks],
        blocks: &[PendingLinks],
        symbols: &SymbolTable,
        core: CoreRoster<'_>,
    ) -> bool {
        let same = |raw: &RawRef, at: &PendingLinks, (qname, answer): (&QName, &Answer)| {
            let now = resolve_ref(&raw.text, &at.namespace, &at.imports);
            now == *qname && Answer::of(&now, symbols, core) == *answer
        };
        let decls_hold = self.classes.len() == classes.len()
            && self.classes.iter().zip(classes).all(|(decl, pending)| {
                decl.qname == pending.qname
                    && decl.own_kind == pending.own_kind
                    && decl.links.concrete == pending.concrete
                    && decl.links.extends.len() == pending.extends.len()
                    && decl.links.implements.len() == pending.implements.len()
                    && pending
                        .extends
                        .iter()
                        .chain(&pending.implements)
                        .zip(decl.links.extends.iter().chain(&decl.links.implements))
                        .zip(&decl.answers)
                        .all(|((raw, qname), answer)| same(raw, pending, (qname, answer)))
            });
        if !decls_hold {
            return false;
        }
        let mut written = blocks
            .iter()
            .filter_map(|block| Some((block, block.extends.first()?)));
        let mut held = self.blocks.iter();
        loop {
            match (written.next(), held.next()) {
                (None, None) => return true,
                (Some((block, raw)), Some((name, (target, answer)))) => {
                    if block.qname != *name || !same(raw, block, (target, answer)) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
    }
}

/// One kept class or interface: its name, kind, links, and the answer each
/// link's name had, `extends` first.
#[derive(Debug)]
struct KeptDecl {
    qname: QName,
    own_kind: SymbolKind,
    links: ClassLinks,
    answers: Vec<Answer>,
}

impl KeptDecl {
    fn links(&self) -> ClassLinks {
        self.links.clone()
    }
}

/// What resolving a link read of the name it resolved to. Two equal answers
/// for one name resolve the link the same way and record the same uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    /// A `Core` name, as the roster lists it.
    Core {
        seals: bool,
        holds: bool,
        closes: bool,
        imports: bool,
    },
    /// A reserved global class or interface, the same in every program.
    Reserved,
    /// Any other name, as the symbol table has it.
    Declared {
        kind: Option<SymbolKind>,
        present: bool,
    },
}

impl Answer {
    fn of(qname: &QName, symbols: &SymbolTable, core: CoreRoster<'_>) -> Self {
        if qname.is_core() {
            Self::Core {
                seals: core.seals(qname),
                holds: core.holds(qname),
                closes: core.closes(qname),
                imports: core.imports_exactly(qname),
            }
        } else if qname.is_reserved_global_interface() || qname.is_reserved_global_class() {
            Self::Reserved
        } else {
            Self::Declared {
                kind: symbols.get(qname).map(|sym| sym.kind),
                present: symbols.contains(qname),
            }
        }
    }
}

/// What resolving one file's part made in one walk.
struct Fresh {
    links: Vec<(QName, ClassLinks)>,
    decls: Vec<KeptDecl>,
    below_root: Vec<(QName, Span)>,
    kept_blocks: Vec<(QName, (QName, Answer))>,
    uses: crate::uses::Uses,
    /// Whether the part reported no diagnostic and dropped no link.
    clean: bool,
}

impl Fresh {
    /// Resolves the links of the classes and interfaces of one file.
    fn classes(
        classes: &[PendingLinks],
        symbols: &SymbolTable,
        core: CoreRoster<'_>,
        recording: bool,
        diags: &mut Diagnostics,
    ) -> Self {
        let before = diags.len();
        // A name equals `Revocable` when its text does, so no name is built.
        let revocable = crate::interfaces::REVOCABLE;
        let mut uses = if recording {
            crate::uses::Uses::recording()
        } else {
            crate::uses::Uses::off()
        };
        let mut links_out = Vec::with_capacity(classes.len());
        let mut decls = Vec::with_capacity(classes.len());
        let mut below_root: Vec<(QName, Span)> = Vec::new();
        let mut dropped = false;

        for pending in classes {
            let mut links = ClassLinks {
                concrete: pending.concrete,
                ..ClassLinks::default()
            };
            let mut answers = Vec::new();

            let extends_kinds = [pending.own_kind];
            for raw in &pending.extends {
                let Some(qname) = resolve_supertype(
                    raw,
                    pending,
                    symbols,
                    core,
                    ("extend", &extends_kinds),
                    &mut uses,
                    diags,
                ) else {
                    dropped = true;
                    continue;
                };
                if qname.as_str() == revocable {
                    report_revocable_interface(raw.span, diags);
                    continue;
                }
                answers.push(Answer::of(&qname, symbols, core));
                links.extends.push(qname);
            }

            let implements_kinds = [SymbolKind::Interface];
            for raw in &pending.implements {
                let Some(qname) = resolve_supertype(
                    raw,
                    pending,
                    symbols,
                    core,
                    ("implement", &implements_kinds),
                    &mut uses,
                    diags,
                ) else {
                    dropped = true;
                    continue;
                };
                if qname.as_str() == revocable && !pending.extends.is_empty() {
                    below_root.push((pending.qname.clone(), raw.span));
                    continue;
                }
                answers.push(Answer::of(&qname, symbols, core));
                links.implements.push(qname);
            }

            links_out.push((pending.qname.clone(), links.clone()));
            decls.push(KeptDecl {
                qname: pending.qname.clone(),
                own_kind: pending.own_kind,
                links,
                answers,
            });
        }

        let clean = !dropped && below_root.is_empty() && diags.len() == before;
        Self {
            links: links_out,
            decls,
            below_root,
            kept_blocks: Vec::new(),
            uses,
            clean,
        }
    }

    /// Resolves the targets of the `extend` blocks of the same file.
    fn blocks(
        &mut self,
        blocks: &[PendingLinks],
        symbols: &SymbolTable,
        core: CoreRoster<'_>,
        diags: &mut Diagnostics,
    ) {
        let before = diags.len();
        for block in blocks {
            let Some(raw) = block.extends.first() else {
                continue;
            };
            match resolve_extend_target(raw, block, symbols, core, &mut self.uses, diags) {
                Some(target) => {
                    let answer = Answer::of(&target, symbols, core);
                    self.kept_blocks
                        .push((block.qname.clone(), (target, answer)));
                }
                None => self.clean = false,
            }
        }
        self.clean &= diags.len() == before;
    }
}

/// Puts [`crate::errors::TREE`]'s own `extends` links into `graph` before any
/// declared one, so `resolve_method`/`resolve_property` walk from a user class
/// through `LogicError` to `Throwable` with the ordinary parent walk and no
/// special case anywhere above this line.
///
/// Seeded here rather than left to each consumer because the graph is what
/// every one of them already asks; see [`crate::errors`] for why the tree has
/// no source declaration to collect from instead.
pub fn seed_exception_tree(graph: &mut ClassGraph) {
    for (name, parent) in crate::errors::TREE {
        let links = ClassLinks {
            extends: parent.iter().map(|p| QName::parse(p)).collect(),
            implements: Vec::new(),
            // Every exception-tree entry is a class a program throws, so every one of
            // them is instantiable; the tree holds no abstract shape.
            concrete: true,
        };
        graph.insert(QName::parse(name), links);
    }
}

fn raw_ref(src: &SourceFile, name: &Name) -> RawRef {
    RawRef {
        text: name_text(src, name).to_owned(),
        span: name.span,
    }
}

/// Resolves a written reference to the name it means, per
/// `rule:statements/a-qualified-name-is-absolute`:
/// **a name with a separator in it is absolute** and is returned as written,
/// consulting neither `namespace` nor `imports`; a name without one is a
/// short name, looked up in `imports` and failing that joined onto
/// `namespace`. There is no third step — a short name in neither does not
/// fall back to the root, because `rule:classes/no-free-functions-or-constants` removed the free functions and
/// constants PHP's fallback existed for
/// (`rule:statements/no-fallback-to-the-root-namespace`).
///
/// This is deliberately **not** PHP's rule, which read a qualified name as
/// relative to the current namespace and gave a leading `\` the job of
/// escaping that. The leading `\` does not parse at all
/// ([`nvs_diagnostics::code::E_LEADING_BACKSLASH_UNSUPPORTED`]), so a name
/// arriving here has none to strip, and
/// [`relative_spelling`] is what turns the one construct whose meaning
/// changed into a diagnostic that names its replacement.
///
/// Exported (rather than `pub(crate)`) so `nvs-types` can resolve a type
/// atom's `Name` the same way every resolver in this crate already resolves
/// an `extends`/`implements`/alias reference, instead of duplicating this
/// logic. **Keep it the only place that decides what a name means** — a
/// second one is the state `rule:statements/one-function-resolves-every-name` exists to prevent.
pub fn resolve_ref(text: &str, namespace: &[String], imports: &FxHashMap<String, QName>) -> QName {
    if text.contains('\\') {
        return QName::parse(text);
    }
    if let Some(target) = imports.get(text) {
        return target.clone();
    }
    QName::join(namespace, text)
}

/// [`resolve_ref`]'s name, shared with `symbols`' declaration of it where
/// there is one. A declared class's name is a reference-count increment, and
/// only a name nothing declares is built. The text is joined on the stack to
/// look it up.
#[must_use]
pub fn resolve_ref_in(
    text: &str,
    namespace: &[String],
    imports: &FxHashMap<String, QName>,
    symbols: &crate::SymbolTable,
) -> QName {
    if !text.contains('\\')
        && let Some(target) = imports.get(text)
    {
        return target.clone();
    }
    // The name has the same text whether or not it is declared, so it records no read.
    with_resolved(text, namespace, imports, |name| symbols.name_of(name))
}

/// Calls `f` with the text of [`resolve_ref`]'s name, and builds no name: a
/// qualified `text` is passed as written, an imported one as its target's
/// text, and any other one is joined to `namespace` on the stack.
pub fn with_resolved<R>(
    text: &str,
    namespace: &[String],
    imports: &FxHashMap<String, QName>,
    f: impl FnOnce(&str) -> R,
) -> R {
    if text.contains('\\') {
        return f(text);
    }
    if let Some(target) = imports.get(text) {
        return f(target.as_str());
    }
    let parts = namespace
        .iter()
        .flat_map(|segment| [segment.as_str(), "\\"])
        .chain([text]);
    crate::qname::with_joined(parts, f)
}

/// Whether `text` resolves to the name `want`, as [`resolve_ref`] resolves it,
/// with no name built: a qualified `text` is compared as written, an imported
/// one by its target, and any other one against `namespace` and `text` in turn.
#[must_use]
pub fn resolves_to(
    text: &str,
    namespace: &[String],
    imports: &FxHashMap<String, QName>,
    want: &str,
) -> bool {
    if text.contains('\\') {
        return text == want;
    }
    if let Some(target) = imports.get(text) {
        return target.as_str() == want;
    }
    let mut rest = want;
    for segment in namespace {
        let Some(after) = rest
            .strip_prefix(segment.as_str())
            .and_then(|after| after.strip_prefix('\\'))
        else {
            return false;
        };
        rest = after;
    }
    rest == text
}

/// The name PHP's rule would have reached for a reference [`resolve_ref`] has
/// just failed to resolve — `Models\User` inside `namespace App;` meaning
/// `App\Models\User`. `None` unless the reference is qualified and the
/// namespace is non-empty, which is exactly the case `rule:statements/a-qualified-name-is-absolute` changes the
/// meaning of.
///
/// Callers use it to upgrade an undeclared-name error into
/// [`nvs_diagnostics::code::E_RELATIVE_QUALIFIED_NAME`], which names the
/// absolute spelling instead of leaving a generic "not declared" to be worked
/// backwards from — `rule:statements/a-qualified-name-is-absolute`.
#[must_use]
pub fn relative_spelling(text: &str, namespace: &[String]) -> Option<QName> {
    if namespace.is_empty() || !text.contains('\\') {
        return None;
    }
    let mut joined = namespace.join("\\");
    joined.push('\\');
    joined.push_str(text);
    Some(QName::parse(&joined))
}

/// The diagnostic for a class/interface/enum reference that resolved to
/// nothing — built here, once, so that every site reporting it makes the same
/// `rule:statements/a-qualified-name-is-absolute` distinction rather than a copy per site drifting apart.
///
/// A class/interface/enum reference that resolved to nothing, and what the
/// diagnostic for it needs to carry the fix.
///
/// The statements and the source are the file the name was written in, which
/// is where its `use` line would go (`crate::imports::import_site`); a caller
/// that has the site in hand already, or has none to give, reaches
/// [`undeclared_name_at`] directly.
#[derive(Clone, Copy, Debug)]
pub struct Undeclared<'a> {
    /// What the reference resolved to, and failed to find.
    pub qname: &'a QName,
    /// The reference as source wrote it.
    pub text: &'a str,
    /// Where it was written.
    pub span: Span,
    /// The namespace in force there.
    pub namespace: &'a [String],
    /// The `use` imports in force there.
    pub imports: &'a FxHashMap<String, QName>,
    /// The top-level statements of the file it was written in.
    pub stmts: &'a [Stmt],
    /// That file.
    pub src: &'a SourceFile,
}

/// The diagnostic for a class/interface/enum reference that resolved to
/// nothing, with the `use` line that would resolve it where one is known.
///
/// `core` is every `Core` type a caller can name — `nvs_stdlib::registry`'s
/// roster where the caller holds the stdlib, and nothing where it does not —
/// and is what lets `Request` offer `use Core\Request;`.
///
/// [`undeclared_name_at`] is the rest of this function, given the site.
#[must_use]
pub fn undeclared_name(
    at: Undeclared<'_>,
    symbols: &SymbolTable,
    core: &[&str],
) -> Option<Diagnostic> {
    undeclared_name_at(
        at.qname,
        at.text,
        at.span,
        (at.namespace, at.imports),
        symbols,
        core,
        imports::import_site(at.stmts, at.src, at.span.start),
    )
}

/// Whether `text` is a short name that a `use` brought in, and that `use`
/// was reported for resolving to nothing. Its one error is at the `use` line
/// (`rule:types/one-mistake-reports-once`).
fn through_unresolved_import(
    qname: &QName,
    text: &str,
    imports: &FxHashMap<String, QName>,
    symbols: &SymbolTable,
) -> bool {
    !text.contains('\\') && imports.get(text) == Some(qname) && symbols.is_unresolved_import(qname)
}

/// Ordinarily [`nvs_diagnostics::code::E_UNDEFINED_CLASS`]. Where the
/// reference is the one construct `rule:statements/a-qualified-name-is-absolute` changed the meaning of — a
/// qualified name inside a namespace, which PHP read as relative — **and**
/// that relative reading names something that *is* declared, it is
/// [`nvs_diagnostics::code::E_RELATIVE_QUALIFIED_NAME`] instead, naming the
/// absolute spelling. A converted PHP file hits this on its first such name
/// and is told what to write, rather than being told a class it can see is
/// missing.
///
/// **An unqualified name that resolved through the namespace alone carries a
/// fix per type it could have meant**: every class, interface or enum in
/// `symbols` or `core` whose last segment is the written name
/// ([`crate::imports::candidates`]), each as the `use` line inserted at
/// `site` (`rule:ide/an-undeclared-name-offers-its-import`). One candidate is
/// a machine-applicable fix; several are each offered for a person to choose
/// between, because the checker cannot. A qualified name is absolute
/// (`rule:statements/a-qualified-name-is-absolute`) and no import changes what
/// it means; a short name an existing `use` already resolves to something
/// undeclared is that import's mistake, and a second `use` of the same short
/// name would not compile — so neither is offered one. With no site there is
/// no fix, and the diagnostic is what it was.
///
/// **A short name an unresolved `use` brought in gives `None`.** Its `use`
/// line has its `E_UNRESOLVED_IMPORT`, and the caller recovers as it does
/// after a report (`rule:types/one-mistake-reports-once`).
#[must_use]
pub fn undeclared_name_at(
    qname: &QName,
    text: &str,
    span: Span,
    (namespace, imports): (&[String], &FxHashMap<String, QName>),
    symbols: &SymbolTable,
    core: &[&str],
    site: Option<ImportSite>,
) -> Option<Diagnostic> {
    if through_unresolved_import(qname, text, imports, symbols) {
        return None;
    }
    if let Some(relative) = relative_spelling(text, namespace)
        && symbols.contains(&relative)
    {
        return Some(
            Diagnostic::error(
                code::E_RELATIVE_QUALIFIED_NAME,
                format!("`{qname}` is not declared"),
            )
            .with_primary(span, "a qualified name is read from the root")
            .with_help(format!(
                "`{relative}` is declared. A name that contains a `\\` always starts at the root. \
             Write `{relative}`, or write `use {relative};` and then `{}`",
                relative.short_name()
            )),
        );
    }
    let mut diagnostic = not_declared(qname, span);
    let through_namespace = !text.contains('\\') && QName::join(namespace, text) == *qname;
    if let Some(site) = site.filter(|_| through_namespace) {
        let candidates = imports::candidates(text, symbols, core.iter().copied());
        let unique = candidates.len() == 1;
        for candidate in &candidates {
            let message = format!("import `{candidate}`");
            let line = site.use_line(candidate);
            diagnostic = if unique {
                diagnostic.with_fix(site.span(span.file), line, message)
            } else {
                diagnostic.with_unsafe_fix(site.span(span.file), line, message)
            };
        }
    }
    Some(diagnostic)
}

/// The end of [`undeclared_name_at`]'s headline, after the quoted name.
const NOT_DECLARED: &str = " is not declared";

/// The `E0303` that says `qname`, written at `span`, is not declared, with no
/// help and no fix. [`undeclared_name_at`] builds on it, and so does a checker
/// that finds a `Core` class nothing declares, such as `Core\Missing::Case`.
/// [`undeclared_subject`] reads its headline back.
#[must_use]
pub fn not_declared(qname: &QName, span: Span) -> Diagnostic {
    Diagnostic::error(code::E_UNDEFINED_CLASS, format!("`{qname}`{NOT_DECLARED}"))
        .with_primary(span, "no matching declaration")
}

/// The name an [`undeclared_name_at`] diagnostic says is not declared, read
/// back off its headline, and `None` for any other diagnostic.
///
/// A pass that runs after the checker and knows something the checker did not,
/// such as [`crate::AutoloadMap::note_searched_roots`], finds its diagnostics
/// through this. The headline is written and read here, in one file, so the two
/// cannot drift apart.
#[must_use]
pub fn undeclared_subject(diagnostic: &Diagnostic) -> Option<QName> {
    if diagnostic.code != Some(code::E_UNDEFINED_CLASS) {
        return None;
    }
    let name = diagnostic
        .message
        .strip_prefix('`')?
        .strip_suffix(NOT_DECLARED)?
        .strip_suffix('`')?;
    (!name.is_empty() && !name.contains('`')).then(|| QName::parse(name))
}

fn describe_kinds(kinds: &[SymbolKind]) -> String {
    kinds
        .iter()
        .map(|k| k.describe())
        .collect::<Vec<_>>()
        .join(" or ")
}

/// `E_REVOCABLE_NOT_A_CLASS` for an interface that extends `Revocable`
/// (`rule:classes/revocable-objects`). The link is dropped, so nothing else
/// reports the interface as revocable.
fn report_revocable_interface(span: Span, diags: &mut Diagnostics) {
    diags.report(
        Diagnostic::error(
            code::E_REVOCABLE_NOT_A_CLASS,
            "Only a class can implement `Revocable`.",
        )
        .with_primary(span, "an interface cannot extend it"),
    );
}

/// `E_REVOCABLE_BELOW_ROOT` for `class`, which has a parent and writes
/// `implements Revocable` at `span` (`rule:classes/revocable-objects`).
///
/// Asked once every link is in `graph`, so the walk to the root class sees a
/// parent declared in a later file. The walk stops at a class it has seen,
/// because [`detect_cycles`] reports a cycle after this. A parent that did not
/// resolve already has its own error, and gets no second one here.
fn report_revocable_below_root(
    class: &QName,
    span: Span,
    graph: &ClassGraph,
    diags: &mut Diagnostics,
) {
    let parent_of = |q: &QName| graph.links.get(q).and_then(|l| l.extends.first().cloned());
    let Some(parent) = parent_of(class) else {
        return;
    };
    let mut root = parent.clone();
    let mut seen = FxHashSet::default();
    while let Some(next) = parent_of(&root) {
        if !seen.insert(root.clone()) {
            break;
        }
        root = next;
    }
    diags.report(
        Diagnostic::error(
            code::E_REVOCABLE_BELOW_ROOT,
            format!(
                "`{class}` cannot implement `Revocable`, because its parent class `{parent}` does not."
            ),
        )
        .with_primary(span, "only a class with no parent can implement it")
        .with_help(format!(
            "Write `implements Revocable` on `{root}`, the class with no parent. `{class}` then gets it too."
        )),
    );
}

fn resolve_supertype(
    raw: &RawRef,
    pending: &PendingLinks,
    symbols: &SymbolTable,
    core: CoreRoster<'_>,
    (verb, expected): (&str, &[SymbolKind]),
    uses: &mut crate::uses::Uses,
    diags: &mut Diagnostics,
) -> Option<QName> {
    let qname = resolve_ref(&raw.text, &pending.namespace, &pending.imports);
    // A `Core` name and a reserved global one are the same in every program,
    // so an edit never changes what they resolve to.
    if uses.is_on() && !qname.is_core() {
        if symbols.contains(&qname) {
            uses.class(&qname);
        } else if !qname.is_reserved_global_interface() && !qname.is_reserved_global_class() {
            uses.missed_class(&qname);
        }
    }
    // A name under `Core` is asked of the roster, since `symbols` cannot hold
    // one. The two reserved global rosters keep their spelling test instead:
    // `crate::interfaces::RESERVED` and `crate::errors::TREE` are data this
    // crate already carries, so nothing has to be handed in for them.
    if qname.is_core() {
        // Asked before `holds`, which also lists every sealed class.
        if core.seals(&qname) {
            diags.report(
                Diagnostic::error(
                    code::E_CORE_CLASS_NOT_EXTENDABLE,
                    format!("`{qname}` is a `Core` class, and your code cannot {verb} it"),
                )
                .with_primary(raw.span, "a `Core` class")
                .with_help(format!(
                    "write `extend {qname} as Name {{ … }}` to add members to it"
                )),
            );
            return None;
        }
        if core.holds(&qname) {
            return Some(qname);
        }
        if core.closes(&qname) {
            diags.report(
                Diagnostic::error(
                    code::E_CORE_INTERFACE_NOT_IMPLEMENTABLE,
                    format!("`{qname}` is implemented only by `Core` classes"),
                )
                .with_primary(raw.span, "a program's class cannot implement it"),
            );
            return None;
        }
        diags.report(
            Diagnostic::error(
                code::E_UNDEFINED_CLASS,
                format!("`{qname}` is not a class the `Core` namespace declares"),
            )
            .with_primary(raw.span, "no such `Core` class"),
        );
        return None;
    }
    // A reserved name is checked for its kind like a declared one, so
    // `implements RuntimeError` is the same error `implements` of a user class is.
    let kind = if qname.is_reserved_global_interface() {
        Some(SymbolKind::Interface)
    } else if qname.is_reserved_global_class() {
        Some(SymbolKind::Class)
    } else {
        symbols.get(&qname).map(|sym| sym.kind)
    };
    match kind {
        Some(kind) if expected.contains(&kind) => Some(qname),
        Some(kind) => {
            diags.report(
                Diagnostic::error(
                    code::E_UNDEFINED_CLASS,
                    format!(
                        "`{qname}` is {}, not {}",
                        kind.describe(),
                        describe_kinds(expected)
                    ),
                )
                .with_primary(raw.span, "wrong kind of declaration"),
            );
            None
        }
        None => {
            if let Some(diagnostic) = undeclared_name_at(
                &qname,
                &raw.text,
                raw.span,
                (&pending.namespace, &pending.imports),
                symbols,
                core.names(),
                pending.import_site,
            ) {
                diags.report(diagnostic);
            }
            None
        }
    }
}

/// The type an `extend` block's target names
/// (`rule:classes/an-extend-block-adds-members-to-a-type`), resolved as a link
/// clause's name is.
///
/// It differs from [`resolve_supertype`] in two places. **A sealed `Core`
/// class is a target**, because a block gives it no layout of its own, so
/// [`CoreRoster::seals`] is never asked. A `Core` name is taken when the
/// roster holds it as a link target, a closed interface or an importable
/// name. Which kind of `Core` type it is, and so whether it is a class, an
/// interface or an enum, is `nvs-types`' check, which holds the registry.
/// **A declared name of any other kind** — a `type` alias, an attribute or
/// another block — is [`code::E_EXTEND_TARGET_NOT_A_TYPE`]. A name nothing
/// declares is the ordinary undeclared-name error, with its `use` fix.
fn resolve_extend_target(
    raw: &RawRef,
    block: &PendingLinks,
    symbols: &SymbolTable,
    core: CoreRoster<'_>,
    uses: &mut crate::uses::Uses,
    diags: &mut Diagnostics,
) -> Option<QName> {
    let qname = resolve_ref(&raw.text, &block.namespace, &block.imports);
    if uses.is_on() && !qname.is_core() {
        if symbols.contains(&qname) {
            uses.class(&qname);
        } else if !qname.is_reserved_global_interface() && !qname.is_reserved_global_class() {
            uses.missed_class(&qname);
        }
    }
    if qname.is_core() {
        if core.holds(&qname) || core.closes(&qname) || core.imports_exactly(&qname) {
            return Some(qname);
        }
        diags.report(
            Diagnostic::error(
                code::E_UNDEFINED_CLASS,
                format!("`{qname}` is not a type the `Core` namespace declares"),
            )
            .with_primary(raw.span, "no such `Core` type"),
        );
        return None;
    }
    if qname.is_reserved_global_interface() || qname.is_reserved_global_class() {
        return Some(qname);
    }
    match symbols.get(&qname).map(|sym| sym.kind) {
        Some(SymbolKind::Class | SymbolKind::Interface | SymbolKind::Enum) => Some(qname),
        Some(kind) => {
            diags.report(
                Diagnostic::error(
                    code::E_EXTEND_TARGET_NOT_A_TYPE,
                    format!(
                        "`{qname}` is {}, and an `extend` block extends a class, an interface \
                         or an enum",
                        kind.describe()
                    ),
                )
                .with_primary(raw.span, "not a class, an interface or an enum"),
            );
            None
        }
        // A class a loaded extension declares has no `Symbol`, and is a class.
        None if symbols.contains(&qname) => Some(qname),
        None => {
            if let Some(diagnostic) = undeclared_name_at(
                &qname,
                &raw.text,
                raw.span,
                (&block.namespace, &block.imports),
                symbols,
                core.names(),
                block.import_site,
            ) {
                diags.report(diagnostic);
            }
            None
        }
    }
}

/// Whether `qname` is provably known to satisfy `target` — walking every
/// `extends`/`implements` ancestor, the same shape
/// [`crate::members::member_declared`] and every `nvs-types` signature
/// lookup already walk, generalised here to a plain reachability question
/// rather than a member lookup. `target` itself need not have a
/// [`ClassGraph`] entry — a reserved global interface like `rule:classes/comparable`'s
/// `Comparable` never does, since equality against it is checked before ever
/// calling [`ClassGraph::get`] on it.
///
/// **Reflexive:** a name satisfies itself, in zero steps. That is the answer
/// every caller wants — `is_throwable_shaped`, `is_visible_from` and
/// `classes_are_unrelated` spell it for themselves before calling (the last
/// returns early on equal names), and
/// `nvs_types::expr::operators::require_stringable` leans on it here so that
/// `echo $s` on a `Stringable $s` is accepted: a value typed at the
/// interface provably has the member the interface declares, which is the
/// whole of what this predicate is asked. The name still reads
/// `implements_interface` because "does `qname` reach `target`'s members" is
/// what every caller means by it; the zero-step case is simply the
/// shortest walk, not a different question.
#[must_use]
pub fn implements_interface(qname: &QName, target: &QName, graph: &ClassGraph) -> bool {
    implements_interface_named(qname, target.as_str(), graph)
}

/// [`implements_interface`] for a target written as text, such as one of
/// [`crate::interfaces`]' constants, so the caller builds no name.
#[must_use]
pub fn implements_interface_named(qname: &QName, target: &str, graph: &ClassGraph) -> bool {
    if qname.as_str() == target {
        return true;
    }
    // `start` is not `target`, so the first visit that is `target` is a parent's.
    find_in_ancestors(qname, graph, |class| {
        (class.as_str() == target).then_some(())
    })
    .is_some()
}

/// The first answer `visit` gives for `start` or one of its ancestors, or
/// `None` when it gives none.
///
/// The walk is depth first: `start`, then each `extends` target and then each
/// `implements` target, in declaration order, with each one's own ancestors
/// before the next. A name is visited once, so a cycle ends the walk rather
/// than looping. This is the one ancestor walk every member lookup in
/// `nvs-types` and [`implements_interface`] share.
///
/// The names it visits are borrowed from `start` and from `graph`, so a walk
/// copies no name. A walk that visits at most [`SEEN_NEAR`] names allocates
/// nothing ([`Seen`]).
pub fn find_in_ancestors<'a, T>(
    start: &'a QName,
    graph: &'a ClassGraph,
    mut visit: impl FnMut(&'a QName) -> Option<T>,
) -> Option<T> {
    let mut seen = Seen::default();
    find_in_ancestors_rec(start, graph, &mut seen, &mut visit)
}

/// How many visited names an ancestor walk keeps in place before it moves to
/// a hash set. Most classes have fewer ancestors than this.
const SEEN_NEAR: usize = 8;

/// The names an ancestor walk has visited. The first [`SEEN_NEAR`] are kept in
/// place and compared one by one, and the rest go to a hash set, which
/// allocates only once it is used. Every member lookup walks the ancestors,
/// so a set allocated per walk would be one allocation per lookup.
///
/// Every walk over a class's ancestors uses this set or another one, and never
/// searches a list of them: a search per ancestor makes a chain of `n` classes
/// cost the cube of `n`, because each class walks its own ancestors.
#[derive(Default, Debug)]
pub struct Seen<'a> {
    near: [Option<&'a QName>; SEEN_NEAR],
    len: usize,
    far: FxHashSet<&'a QName>,
}

impl<'a> Seen<'a> {
    /// Adds `qname`, and returns whether it was not visited before.
    pub fn insert(&mut self, qname: &'a QName) -> bool {
        if self.near[..self.len]
            .iter()
            .flatten()
            .any(|seen| *seen == qname)
            || self.far.contains(qname)
        {
            return false;
        }
        if self.len < SEEN_NEAR {
            self.near[self.len] = Some(qname);
            self.len += 1;
        } else {
            self.far.insert(qname);
        }
        true
    }
}

fn find_in_ancestors_rec<'a, T>(
    qname: &'a QName,
    graph: &'a ClassGraph,
    seen: &mut Seen<'a>,
    visit: &mut impl FnMut(&'a QName) -> Option<T>,
) -> Option<T> {
    if !seen.insert(qname) {
        return None;
    }
    if let Some(found) = visit(qname) {
        return Some(found);
    }
    // The map itself: the caller records the read the answer depends on.
    let links = graph.links.get(qname)?;
    links
        .extends
        .iter()
        .chain(links.implements.iter())
        .find_map(|parent| find_in_ancestors_rec(parent, graph, seen, visit))
}

/// Every non-abstract class in `graph` that satisfies `target`, sorted by
/// fully-qualified name — the membership of `rule:programs/classes`'s query:
/// `Core\Program::classes<T>()` gives one row per entry, before its filters.
///
/// The sort is what `rule:programs/classes` asks for by name: the order must not depend on
/// filesystem enumeration, since the same program compiled on two machines
/// otherwise runs its modules in two orders. It compares segments rather
/// than the rendered string, matching [`crate::AutoloadMap::render`]'s own
/// ordering, so `Acme\App` sorts against `AcmeApp` the same way in both.
///
/// `target` may be an interface or a class, and [`implements_interface`]
/// walks `extends` and `implements` alike, so a class lists its descendants.
/// The walk is reflexive and the filter is [`ClassLinks::concrete`], so
/// `target` is in its own answer exactly when it is a non-abstract class: an
/// interface or an abstract class carries `concrete` `false`. A class that
/// reaches `target` only through an abstract intermediate is listed — the
/// intermediate is filtered, not the walk through it.
///
/// The answer is over the declarations the graph *holds*. What makes that
/// "every class the program declares" rather than "every class something
/// required" is the discovery scan (`rule:programs/autoload`): [`crate::AutoloadMap::enumerate`] names the
/// files, `crate::requires` loads them, and this runs over the graph that
/// results.
#[must_use]
pub fn implementors(target: &QName, graph: &ClassGraph) -> Vec<QName> {
    let mut found: Vec<QName> = graph
        .links
        .iter()
        .filter(|(qname, links)| links.concrete && implements_interface(qname, target, graph))
        .map(|(qname, _)| qname.clone())
        .collect();
    found.sort_by(QName::cmp_segments);
    found
}

/// Every non-abstract class in `graph` outside `Core`, sorted as
/// [`implementors`] sorts. It is `rule:programs/classes`' list for a query
/// that names no type. The `Core` exception tree is in the graph and is not
/// a class the program declares, so it is left out.
#[must_use]
pub fn concrete_classes(graph: &ClassGraph) -> Vec<QName> {
    let mut found: Vec<QName> = graph
        .links
        .iter()
        .filter(|(qname, links)| links.concrete && !qname.is_core())
        .map(|(qname, _)| qname.clone())
        .collect();
    found.sort_by(QName::cmp_segments);
    found
}

/// Every declaration in `graph` that has `target` above it, at any distance,
/// sorted. `target` itself is not one.
#[must_use]
pub fn descendants(target: &QName, graph: &ClassGraph) -> Vec<QName> {
    let mut found: Vec<QName> = graph
        .links
        .keys()
        .filter(|qname| *qname != target && implements_interface(qname, target, graph))
        .cloned()
        .collect();
    found.sort_by(QName::cmp_segments);
    found
}

/// Walks every `extends` edge looking for a cycle, reporting
/// `E_CIRCULAR_INHERITANCE` at the first back-edge found per traversal.
pub(crate) fn detect_cycles(graph: &ClassGraph, symbols: &SymbolTable, diags: &mut Diagnostics) {
    let mut done: FxHashSet<QName> = FxHashSet::default();
    let mut stack: Vec<QName> = Vec::new();

    for qname in graph.links.keys() {
        if !done.contains(qname) {
            visit(qname, graph, symbols, &mut done, &mut stack, diags);
        }
    }
}

fn visit(
    qname: &QName,
    graph: &ClassGraph,
    symbols: &SymbolTable,
    done: &mut FxHashSet<QName>,
    stack: &mut Vec<QName>,
    diags: &mut Diagnostics,
) {
    if done.contains(qname) {
        return;
    }
    if stack.contains(qname) {
        let start = stack.iter().position(|q| q == qname).unwrap_or(0);
        let mut chain: Vec<String> = stack[start..].iter().map(ToString::to_string).collect();
        chain.push(qname.to_string());
        if let Some(sym) = symbols.get(qname) {
            diags.report(
                Diagnostic::error(
                    code::E_CIRCULAR_INHERITANCE,
                    format!("circular inheritance: {}", chain.join(" -> ")),
                )
                .with_primary(sym.decl_span, "part of this cycle"),
            );
        }
        return;
    }

    stack.push(qname.clone());
    if let Some(links) = graph.links.get(qname) {
        for parent in &links.extends {
            visit(parent, graph, symbols, done, stack, diags);
        }
    }
    stack.pop();
    done.insert(qname.clone());
}

#[cfg(test)]
mod tests {
    use nvs_diagnostics::SourceMap;
    use nvs_syntax::parse_file;

    use super::*;
    use crate::resolve::{Resolver, resolve_file};

    #[test]
    fn resolve_ref_allocates_at_most_its_result() {
        let namespace = vec!["App".to_owned(), "Shop".to_owned()];
        let mut imports = FxHashMap::default();
        imports.insert("Cart".to_owned(), QName::parse("Store\\Cart"));
        let made = |text: &str| {
            let before = nvs_runtime::budget::allocations();
            let name = resolve_ref(text, &namespace, &imports);
            (nvs_runtime::budget::allocations() - before, name)
        };
        assert_eq!(made("Cart"), (0, QName::parse("Store\\Cart")));
        assert_eq!(made("Order"), (1, QName::parse("App\\Shop\\Order")));
        assert_eq!(made("Billing\\Order"), (1, QName::parse("Billing\\Order")));

        let before = nvs_runtime::budget::allocations();
        assert!(resolves_to("Cart", &namespace, &imports, "Store\\Cart"));
        assert!(resolves_to(
            "Order",
            &namespace,
            &imports,
            "App\\Shop\\Order"
        ));
        assert!(!resolves_to("Order", &namespace, &imports, "App\\Order"));
        assert!(!resolves_to(
            "Order",
            &namespace,
            &imports,
            "App\\ShopX\\Order"
        ));
        assert!(resolves_to(
            "Core\\Program",
            &namespace,
            &imports,
            "Core\\Program"
        ));
        assert_eq!(nvs_runtime::budget::allocations() - before, 0);
    }

    fn resolve(src: &str) -> (ClassGraph, Diagnostics) {
        let mut map = SourceMap::new();
        let file = map.add("t.nvs", src);
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(file), &mut diags);
        assert!(!diags.has_errors(), "fixture failed to parse: {diags:?}");
        let module = resolve_file(&stmts, map.file(file), &mut diags);
        (module.graph, diags)
    }

    /// [`resolve`] with the roster named at the call, which
    /// [`resolve_file`] cannot do: that door trusts `Core` by construction.
    fn links(core: CoreRoster<'_>, src: &str) -> (ClassGraph, Diagnostics) {
        links_files(core, &[src])
    }

    /// [`links`] over several files, one namespace each, with `Core` trusted.
    fn resolve_files(srcs: &[&str]) -> (ClassGraph, Diagnostics) {
        links_files(CoreRoster::Trusted, srcs)
    }

    fn links_files(core: CoreRoster<'_>, srcs: &[&str]) -> (ClassGraph, Diagnostics) {
        let mut map = SourceMap::new();
        let files: Vec<_> = srcs
            .iter()
            .enumerate()
            .map(|(i, src)| map.add(format!("t{i}.nvs"), *src))
            .collect();
        let mut diags = Diagnostics::new();
        let parsed: Vec<_> = files
            .iter()
            .map(|&file| parse_file(map.file(file), &mut diags))
            .collect();
        assert!(!diags.has_errors(), "fixture failed to parse: {diags:?}");
        let mut resolver = Resolver::new();
        for (stmts, &file) in parsed.iter().zip(&files) {
            resolver.collect_declarations(stmts, map.file(file), &mut diags);
        }
        resolver.resolve_imports(core, &mut diags);
        let mut hierarchy = HierarchyResolver::new(core);
        for (stmts, &file) in parsed.iter().zip(&files) {
            hierarchy.collect_links(stmts, map.file(file));
        }
        let module = resolver.into_module();
        let graph = hierarchy.resolve(&module.symbols, &mut diags);
        (graph, diags)
    }

    /// `rule:core-api/reserved-namespace` makes `Core` compiler-owned, so no
    /// declaration can put a name there and the [`SymbolTable`] can never
    /// answer for one. The roster the caller hands in is therefore the whole
    /// authority: a link naming something on it resolves into the graph, and
    /// one naming anything else is `E_UNDEFINED_CLASS` from this pass rather
    /// than a spelling silently trusted.
    ///
    /// The third case is what a bare slice could not express. The same source
    /// the roster refuses is accepted under [`CoreRoster::Trusted`], so a
    /// caller with no stdlib in hand is not reading an empty roster as "the
    /// `Core` namespace declares nothing".
    #[test]
    fn a_core_name_the_roster_lacks_is_refused_by_the_link_pass() {
        const ROSTER: CoreRoster<'static> = CoreRoster::Names {
            links: &[r"Core\Arr"],
            closed: &[],
            sealed: &[],
            imports: &[r"Core\Arr"],
        };
        let listed = "<?nvs\nclass Listish implements Core\\Arr {}\n";
        let missing = "<?nvs\nclass Listish implements Core\\Arrr {}\n";
        let declared = QName::parse("Listish");

        let (graph, diags) = links(ROSTER, listed);
        assert!(!diags.has_errors(), "a rostered name resolves: {diags:?}");
        assert_eq!(
            graph
                .get(&declared)
                .expect("the class has links")
                .implements,
            vec![QName::parse(r"Core\Arr")]
        );

        let (graph, diags) = links(ROSTER, missing);
        assert!(
            diags.iter().any(
                |d| d.code == Some(code::E_UNDEFINED_CLASS) && d.message.contains(r"Core\Arrr")
            ),
            "a name the roster lacks is refused: {diags:?}"
        );
        assert!(
            graph
                .get(&declared)
                .expect("the class has links")
                .implements
                .is_empty(),
            "a refused link is left out of the graph"
        );

        let (_graph, diags) = links(CoreRoster::Trusted, missing);
        assert!(
            !diags.has_errors(),
            "`Trusted` is not an empty roster: {diags:?}"
        );
    }

    /// A `use` of a `Core` name is checked against the roster's `imports`. A
    /// name on it resolves, and so does a namespace a name on it is under. Any
    /// other name is `E_UNRESOLVED_IMPORT` at the import, and
    /// [`CoreRoster::Trusted`] still takes every name.
    #[test]
    fn a_core_import_the_roster_lacks_is_refused() {
        const ROSTER: CoreRoster<'static> = CoreRoster::Names {
            links: &[],
            closed: &[],
            sealed: &[],
            imports: &[r"Core\Db\Connection"],
        };
        for written in [r"Core\Db\Connection", r"core\db\connection", r"Core\Db"] {
            let source = format!("<?nvs\nuse {written};\n");
            let (_graph, diags) = links(ROSTER, &source);
            assert!(!diags.has_errors(), "`{written}` resolves: {diags:?}");
        }
        for written in [r"Core\Nope", r"Core\Db\Conn", r"Core\Db\Connection\More"] {
            let source = format!("<?nvs\nuse {written};\n");
            let (_graph, diags) = links(ROSTER, &source);
            assert!(
                diags
                    .iter()
                    .any(|d| d.code == Some(code::E_UNRESOLVED_IMPORT)
                        && d.message.contains(written)),
                "`{written}` is refused: {diags:?}"
            );
            let (_graph, diags) = links(CoreRoster::Trusted, &source);
            assert!(
                !diags.has_errors(),
                "`Trusted` takes `{written}`: {diags:?}"
            );
        }
    }

    /// A `Core` interface on the roster's `closed` list exists, so a link
    /// naming it gets `E_CORE_INTERFACE_NOT_IMPLEMENTABLE` and not the
    /// "no such class" of `E_UNDEFINED_CLASS`, and the link stays out of the
    /// graph either way.
    #[test]
    fn a_closed_core_interface_is_refused_as_closed_not_as_missing() {
        let roster = CoreRoster::Names {
            links: &[r"Core\Arr"],
            closed: &[r"Core\Db\Queryable"],
            sealed: &[],
            imports: &[r"Core\Arr", r"Core\Db\Queryable"],
        };
        let source = "<?nvs\nclass Fake implements Core\\Db\\Queryable {}\n";
        let (graph, diags) = links(roster, source);
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_CORE_INTERFACE_NOT_IMPLEMENTABLE)
                    && d.message.contains(r"Core\Db\Queryable")),
            "a closed interface names its own code: {diags:?}"
        );
        assert!(
            !diags
                .iter()
                .any(|d| d.code == Some(code::E_UNDEFINED_CLASS)),
            "a closed interface is not reported as missing: {diags:?}"
        );
        assert!(
            graph
                .get(&QName::parse("Fake"))
                .expect("the class has links")
                .implements
                .is_empty(),
            "a refused link is left out of the graph"
        );
    }

    /// `rule:core-api/core-classes-are-sealed`: a `Core` class on the roster's
    /// `sealed` list is `E_CORE_CLASS_NOT_EXTENDABLE` in an `extends` clause,
    /// in an `implements` clause and in an interface's `extends`, although the
    /// same name is also in `links`. An exception class under `Core` is
    /// refused the same way under every roster, `Trusted` included, while a
    /// global exception class stays a parent a program may name.
    #[test]
    fn a_core_class_is_refused_in_every_link_clause() {
        let roster = CoreRoster::Names {
            links: &[r"Core\Test\Response", r"Core\Router\Gate"],
            closed: &[],
            sealed: &[r"Core\Test\Response"],
            imports: &[r"Core\Test\Response", r"Core\Router\Gate"],
        };
        for source in [
            "<?nvs\nclass Forged extends Core\\Test\\Response {}\n",
            "<?nvs\nclass Forged implements Core\\Test\\Response {}\n",
            "<?nvs\ninterface Wider extends core\\test\\response {}\n",
        ] {
            let (_graph, diags) = links(roster, source);
            assert!(
                diags
                    .iter()
                    .any(|d| d.code == Some(code::E_CORE_CLASS_NOT_EXTENDABLE)),
                "a sealed class is refused in `{source}`: {diags:?}"
            );
            assert_eq!(
                diags.error_count(),
                1,
                "one error and no cascade: {diags:?}"
            );
        }

        let gate = "<?nvs\nclass Shop implements Core\\Router\\Gate {}\n";
        let (_graph, diags) = links(roster, gate);
        assert!(
            !diags.has_errors(),
            "a contract stays implementable: {diags:?}"
        );

        for roster in [roster, CoreRoster::Trusted] {
            let (_graph, diags) = links(roster, "<?nvs\nclass Mine extends Core\\Db\\DbError {}\n");
            assert!(
                diags
                    .iter()
                    .any(|d| d.code == Some(code::E_CORE_CLASS_NOT_EXTENDABLE)),
                "an exception under `Core` is sealed: {diags:?}"
            );
            let (graph, diags) = links(roster, "<?nvs\nclass Mine extends RuntimeError {}\n");
            assert!(
                !diags.has_errors(),
                "a global exception is a parent: {diags:?}"
            );
            assert_eq!(
                graph.get(&QName::parse("Mine")).expect("links").extends,
                vec![QName::parse("RuntimeError")]
            );
        }
    }

    /// `rule:statements/a-qualified-name-is-absolute`, as the cases the rule has and nothing between
    /// them. A name with a separator is returned as written no matter what
    /// namespace or imports surround it — the case PHP resolved relative, and
    /// the whole of what this rule changes. A name without one is looked up in
    /// the imports first and the enclosing namespace second. Asserted with a
    /// namespace *and* an import in force at every call, so a rule that
    /// consulted either one for a qualified name would have to be wrong in
    /// two directions at once to pass.
    #[test]
    fn a_qualified_name_is_absolute_and_a_short_name_is_not() {
        let ns = vec!["App".to_owned()];
        let mut imports = FxHashMap::default();
        imports.insert("User".to_owned(), QName::parse(r"Vendor\Lib\User"));

        // Qualified: neither the namespace nor the import is consulted, and
        // the first segment colliding with an import name changes nothing.
        assert_eq!(
            resolve_ref(r"Models\User", &ns, &imports),
            QName::parse(r"Models\User")
        );
        assert_eq!(
            resolve_ref(r"User\Inner", &ns, &imports),
            QName::parse(r"User\Inner")
        );
        assert_eq!(
            resolve_ref(r"App\Models\User", &ns, &imports),
            QName::parse(r"App\Models\User")
        );

        // Short: the import wins where there is one.
        assert_eq!(
            resolve_ref("User", &ns, &imports),
            QName::parse(r"Vendor\Lib\User")
        );
        // …and the enclosing namespace where there is not. No third step
        // (`rule:statements/no-fallback-to-the-root-namespace`),
        // so a root-level `Throwable` is `App\Throwable` here and reaching the
        // real one takes a `use`.
        assert_eq!(
            resolve_ref("Post", &ns, &imports),
            QName::parse(r"App\Post")
        );
        assert_eq!(
            resolve_ref("Throwable", &ns, &imports),
            QName::parse(r"App\Throwable")
        );
        // At the root namespace a short name is already the whole name.
        assert_eq!(
            resolve_ref("Throwable", &[], &imports),
            QName::parse("Throwable")
        );
    }

    /// The migration diagnostic's input (`rule:statements/a-qualified-name-is-absolute`): what PHP's rule would
    /// have reached, offered only for the construct whose meaning changed.
    #[test]
    fn a_relative_spelling_exists_only_for_a_qualified_name_inside_a_namespace() {
        let ns = vec!["App".to_owned()];
        assert_eq!(
            relative_spelling(r"Models\User", &ns),
            Some(QName::parse(r"App\Models\User"))
        );
        // A short name is not the changed construct — it still resolves
        // against the namespace, so there is nothing to suggest.
        assert_eq!(relative_spelling("User", &ns), None);
        // At the root there is no relative reading to have meant.
        assert_eq!(relative_spelling(r"Models\User", &[]), None);
    }

    /// `rule:statements/a-qualified-name-is-absolute`'s migration diagnostic. `Models\Module` inside
    /// `namespace App;` is the one construct that rule changed the meaning of, and
    /// the thing it named in PHP *is* declared here — so the report names
    /// `App\Models\Module` rather than saying a class the author can see is
    /// missing. The second half is what keeps the distinction honest: a
    /// qualified name that resolves neither way is the ordinary `E0303`, so
    /// the new code cannot become a synonym for "unresolved".
    #[test]
    fn a_relative_qualified_name_is_told_its_absolute_spelling() {
        let (_, diags) = resolve_files(&[
            "<?nvs\nnamespace App\\Models;\ninterface Module {}\n",
            "<?nvs\nnamespace App;\nclass Thing implements Models\\Module {}\n",
        ]);
        let relative: Vec<_> = diags
            .iter()
            .filter(|d| d.code == Some(code::E_RELATIVE_QUALIFIED_NAME))
            .collect();
        assert_eq!(relative.len(), 1, "expected the E0322 report: {diags:?}");
        assert!(
            relative[0]
                .notes
                .iter()
                .any(|n| n.contains(r"App\Models\Module")),
            "the help names the absolute spelling: {:?}",
            relative[0].notes
        );

        // Neither reading names anything: the ordinary undeclared-class error.
        let (_, diags) = resolve(concat!(
            "<?nvs\n",
            "namespace App;\n",
            "class Thing implements Models\\Missing {}\n",
        ));
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_UNDEFINED_CLASS)),
            "expected the ordinary error: {diags:?}"
        );
        assert!(
            !diags
                .iter()
                .any(|d| d.code == Some(code::E_RELATIVE_QUALIFIED_NAME)),
            "nothing to suggest, so nothing suggested: {diags:?}"
        );
    }

    /// `rule:statements/no-fallback-to-the-root-namespace`: a short name resolves through the imports then the
    /// enclosing namespace and stops, so the reserved exception tree is
    /// reached from inside a namespace by importing it — and only by
    /// importing it. Both halves are asserted, because that rule's price is only
    /// paid honestly if the import is what buys the name.
    #[test]
    fn a_root_level_name_needs_an_import_from_inside_a_namespace() {
        let (_, diags) = resolve(concat!(
            "<?nvs\n",
            "namespace App;\n",
            "use Throwable;\n",
            "class Boom extends Throwable {}\n",
        ));
        assert!(!diags.has_errors(), "the import reaches it: {diags:?}");

        let (_, diags) = resolve(concat!(
            "<?nvs\n",
            "namespace App;\n",
            "class Boom extends Throwable {}\n",
        ));
        assert!(
            diags.has_errors(),
            "without the import the short name is `App\\Throwable`: {diags:?}"
        );
    }

    /// `rule:programs/classes`'s membership, one assertion each: never
    /// abstract, a class, and `is` a `T`. The fixture declares one of everything
    /// the filter has to drop — an abstract implementor, the interface
    /// itself, an unrelated class — and the answer is asserted whole rather
    /// than by membership, so a filter that lets one through fails here.
    #[test]
    fn implementors_are_the_non_abstract_classes_that_reach_the_interface() {
        let (graph, diags) = resolve(concat!(
            "<?nvs\n",
            "interface Module {}\n",
            "class Zebra implements Module {}\n",
            "abstract class Partial implements Module {}\n",
            "class Alpha extends Partial {}\n",
            "class Loose {}\n",
        ));
        assert!(!diags.has_errors(), "{diags:?}");
        assert_eq!(
            implementors(&QName::parse("Module"), &graph),
            vec![QName::parse("Alpha"), QName::parse("Zebra")],
        );
    }

    /// The sort is `rule:programs/classes`'s own requirement and not a convenience: the
    /// order must not depend on filesystem enumeration, and a `FxHashMap`
    /// iteration order is exactly the kind of thing that varies. Declaration
    /// order here is the reverse of the answer's, so an implementation that
    /// forgot to sort would have to be wrong in the same direction twice to
    /// pass.
    #[test]
    fn implementors_sort_by_fully_qualified_name_across_namespaces() {
        let (graph, diags) = resolve_files(&[
            "<?nvs\nnamespace Vendor;\ninterface Module {}\nclass Widget implements Module {}\n",
            concat!(
                "<?nvs\n",
                "namespace Acme;\n",
                "class Thing implements Vendor\\Module {}\n",
                "class Gadget implements Vendor\\Module {}\n",
            ),
        ]);
        assert!(!diags.has_errors(), "{diags:?}");
        assert_eq!(
            implementors(&QName::parse(r"Vendor\Module"), &graph),
            vec![
                QName::parse(r"Acme\Gadget"),
                QName::parse(r"Acme\Thing"),
                QName::parse(r"Vendor\Widget"),
            ],
        );
    }

    /// The key is the name's *segments*, and that is a different order from
    /// the one its rendered text sorts under — not a spelling of the same
    /// one. `\` is byte 0x5C, above every upper-case letter, so a sort over
    /// rendered strings puts `App\SubA` ahead of `App\Sub\A` while a sort
    /// over segments compares `Sub` against `SubA` and answers the other
    /// way. The cross-namespace case above cannot pin this: every pair in it
    /// sorts identically under either key, so both implementations pass it.
    /// `rule:programs/classes` orders by the full class name so that the order
    /// never depends on filesystem enumeration; which of the two candidate
    /// orders that name gives is decided here, on the ground that a qualified name is a path and a
    /// path orders by segment.
    #[test]
    fn an_interface_enumeration_is_sorted_by_qualified_name() {
        let (graph, diags) = resolve_files(&[
            concat!(
                "<?nvs\n",
                "namespace App;\n",
                "interface Module {}\n",
                "class SubA implements Module {}\n",
                "class Beta implements Module {}\n",
            ),
            "<?nvs\nnamespace App\\Sub;\nclass A implements App\\Module {}\n",
        ]);
        assert!(!diags.has_errors(), "{diags:?}");
        assert_eq!(
            implementors(&QName::parse(r"App\Module"), &graph),
            vec![
                QName::parse(r"App\Beta"),
                QName::parse(r"App\Sub\A"),
                QName::parse(r"App\SubA"),
            ],
        );
    }

    /// `abstract` is asked at the candidate and nowhere else on the walk:
    /// `Leaf` reaches `Module` only through two abstract intermediates and is
    /// still the whole answer, while the intermediates themselves are
    /// dropped. The [`ClassLinks::concrete`] flags are asserted beside the
    /// enumeration because they are what the filter reads, so a graph that
    /// recorded `abstract` wrongly fails here on the field rather than on the
    /// answer three steps later. A row of `rule:programs/classes`'s query can
    /// `create()` its class, which is why an abstract class in the answer is
    /// a program that cannot run.
    #[test]
    fn an_abstract_class_is_not_enumerated() {
        let (graph, diags) = resolve(concat!(
            "<?nvs\n",
            "interface Module {}\n",
            "abstract class Base implements Module {}\n",
            "abstract class Middle extends Base {}\n",
            "class Leaf extends Middle {}\n",
        ));
        assert!(!diags.has_errors(), "{diags:?}");
        assert_eq!(
            implementors(&QName::parse("Module"), &graph),
            vec![QName::parse("Leaf")],
        );
        for (name, concrete) in [
            ("Module", false),
            ("Base", false),
            ("Middle", false),
            ("Leaf", true),
        ] {
            assert_eq!(
                graph
                    .get(&QName::parse(name))
                    .expect("every declaration has links")
                    .concrete,
                concrete,
                "{name}",
            );
        }
    }

    /// [`implements_interface`] is reflexive, so the interface would list
    /// itself if `concrete` were not asked — and a program cannot `new` an
    /// interface.
    #[test]
    fn an_interface_is_never_its_own_implementor() {
        let (graph, diags) = resolve(concat!(
            "<?nvs\n",
            "interface Module {}\n",
            "class Only implements Module {}\n",
        ));
        assert!(!diags.has_errors(), "{diags:?}");
        assert_eq!(
            implementors(&QName::parse("Module"), &graph),
            vec![QName::parse("Only")],
        );
    }

    /// `rule:programs/classes` over an abstract class: the class itself
    /// and the abstract class below it are dropped, and the concrete class
    /// reached only through that abstract one is listed. The answer is
    /// asserted whole, so a walk that stopped at the abstract intermediate
    /// fails here.
    #[test]
    fn implementors_of_an_abstract_class_are_its_concrete_subclasses() {
        let (graph, diags) = resolve(concat!(
            "<?nvs\n",
            "abstract class Exporter {}\n",
            "class Csv extends Exporter {}\n",
            "abstract class Partial extends Exporter {}\n",
            "class Wide extends Partial {}\n",
            "class Loose {}\n",
        ));
        assert!(!diags.has_errors(), "{diags:?}");
        assert_eq!(
            implementors(&QName::parse("Exporter"), &graph),
            vec![QName::parse("Csv"), QName::parse("Wide")],
        );
    }

    /// `rule:programs/classes`: a concrete `T` is in its own list,
    /// beside its subclasses, and a class with no subclasses lists itself
    /// alone.
    #[test]
    fn implementors_of_a_concrete_class_include_the_class_itself() {
        let (graph, diags) = resolve(concat!(
            "<?nvs\n",
            "class Sender {}\n",
            "class Mail extends Sender {}\n",
            "class Only {}\n",
        ));
        assert!(!diags.has_errors(), "{diags:?}");
        assert_eq!(
            implementors(&QName::parse("Sender"), &graph),
            vec![QName::parse("Mail"), QName::parse("Sender")],
        );
        assert_eq!(
            implementors(&QName::parse("Only"), &graph),
            vec![QName::parse("Only")],
        );
    }

    #[test]
    fn a_class_extends_a_declared_class() {
        let (graph, diags) = resolve("<?nvs\nclass Base {}\nclass Sub extends Base {}\n");
        assert!(!diags.has_errors(), "{diags:?}");
        let links = graph.get(&QName::parse("Sub")).unwrap();
        assert_eq!(links.extends, vec![QName::parse("Base")]);
    }

    #[test]
    fn extending_an_undeclared_class_is_diagnosed() {
        let (_graph, diags) = resolve("<?nvs\nclass Sub extends Missing {}\n");
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_UNDEFINED_CLASS))
        );
    }

    #[test]
    fn extending_an_interface_from_a_class_is_diagnosed() {
        let (_graph, diags) = resolve("<?nvs\ninterface Shape {}\nclass Sub extends Shape {}\n");
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_UNDEFINED_CLASS))
        );
    }

    #[test]
    fn a_class_implements_a_declared_interface() {
        let (graph, diags) = resolve("<?nvs\ninterface Shape {}\nclass Sub implements Shape {}\n");
        assert!(!diags.has_errors(), "{diags:?}");
        let links = graph.get(&QName::parse("Sub")).unwrap();
        assert_eq!(links.implements, vec![QName::parse("Shape")]);
    }

    #[test]
    fn a_forward_reference_to_a_later_declaration_resolves() {
        let (graph, diags) = resolve("<?nvs\nclass Sub extends Base {}\nclass Base {}\n");
        assert!(!diags.has_errors(), "{diags:?}");
        let links = graph.get(&QName::parse("Sub")).unwrap();
        assert_eq!(links.extends, vec![QName::parse("Base")]);
    }

    #[test]
    fn a_use_import_resolves_an_unqualified_extends() {
        let (graph, diags) = resolve_files(&[
            "<?nvs\nnamespace App;\nclass Base {}\n",
            "<?nvs\nnamespace App\\Http;\nuse App\\Base;\nclass Sub extends Base {}\n",
        ]);
        assert!(!diags.has_errors(), "{diags:?}");
        let links = graph.get(&QName::parse("App\\Http\\Sub")).unwrap();
        assert_eq!(links.extends, vec![QName::parse("App\\Base")]);
    }

    #[test]
    fn a_two_class_extends_cycle_is_diagnosed() {
        let (_graph, diags) = resolve("<?nvs\nclass A extends B {}\nclass B extends A {}\n");
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_CIRCULAR_INHERITANCE))
        );
    }

    #[test]
    fn implementing_the_reserved_comparable_interface_needs_no_declaration() {
        let (graph, diags) = resolve("<?nvs\nclass Money implements Comparable {}\n");
        assert!(!diags.has_errors(), "{diags:?}");
        let links = graph.get(&QName::parse("Money")).unwrap();
        assert_eq!(links.implements, vec![QName::parse("Comparable")]);
    }

    #[test]
    fn implements_interface_finds_a_directly_implemented_interface() {
        let (graph, diags) = resolve("<?nvs\nclass Money implements Comparable {}\n");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(implements_interface(
            &QName::parse("Money"),
            &QName::parse("Comparable"),
            &graph
        ));
    }

    #[test]
    fn implements_interface_walks_up_a_superclass() {
        let (graph, diags) =
            resolve("<?nvs\nclass Money implements Comparable {}\nclass Cents extends Money {}\n");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(implements_interface(
            &QName::parse("Cents"),
            &QName::parse("Comparable"),
            &graph
        ));
    }

    #[test]
    fn implements_interface_walks_an_interface_extends_chain() {
        let (graph, diags) = resolve(
            "<?nvs\ninterface Shape extends Comparable {}\nclass Box implements Shape {}\n",
        );
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(implements_interface(
            &QName::parse("Box"),
            &QName::parse("Comparable"),
            &graph
        ));
    }

    #[test]
    fn a_class_extending_the_reserved_global_exception_resolves_with_no_declaration() {
        // `Throwable` is a global class with no `nvs-hir`
        // declaration of its own — trusted the same way `Core`'s classes are.
        let (graph, diags) = resolve("<?nvs\nclass MyError extends Throwable {}\n");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(implements_interface(
            &QName::parse("MyError"),
            &QName::parse("Throwable"),
            &graph
        ));
    }

    #[test]
    fn the_exception_tree_s_own_links_are_in_the_graph_with_nothing_declared() {
        // A user class reaches the root through the seeded links, with the
        // ordinary parent walk and no special case — which is why every
        // consumer can just ask the graph.
        let (graph, diags) = resolve("<?nvs\nclass MyError extends TimeoutError {}\n");
        assert!(!diags.has_errors(), "{diags:?}");
        for ancestor in ["TimeoutError", "RuntimeError", "Throwable"] {
            assert!(
                implements_interface(&QName::parse("MyError"), &QName::parse(ancestor), &graph),
                "MyError should reach {ancestor}"
            );
        }
    }

    #[test]
    fn implements_interface_is_false_when_unrelated() {
        let (graph, diags) = resolve("<?nvs\nclass Plain {}\n");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(!implements_interface(
            &QName::parse("Plain"),
            &QName::parse("Comparable"),
            &graph
        ));
    }
}
