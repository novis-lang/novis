//! Type alias substitution. See the crate's module docs for where this sits
//! beside the other resolvers.
//!
//! [`crate::resolve::Resolver`] collects each `type` alias's own
//! declaration into the [`crate::symbol::SymbolTable`] and rejects the
//! single-bare-class shape (`rule:types/alias-is-never-a-bare-class`). This module answers *what an alias expands to*: `rule:types/type-alias` says a `type`
//! alias is "fully transparent" — every occurrence of its name, including
//! inside another alias's own expansion, resolves to the same fully-expanded
//! [`Type`] before anything downstream ever sees the alias's name at all.
//! This module builds that expansion.
//!
//! An alias is written at either of two sites, and they share everything but
//! the key they are filed under: at file or namespace scope, under its own
//! [`QName`], and as a member of a class, interface or enum body, under that
//! owner plus the member's own name. A bare `Name` inside a member's expansion
//! means the owner's own alias before it means the namespace's, and
//! `Owner::Name` reaches one from anywhere; nothing is inherited.
//!
//! Same two-pass shape as [`crate::hierarchy::HierarchyResolver`]:
//! [`AliasResolver::collect_aliases`] walks a file's `type` declarations,
//! recording each one's raw expansion together with the namespace/`use`
//! imports active where it was declared — needed to resolve an unqualified
//! name inside it the same way [`crate::hierarchy::resolve_ref`] already does
//! for `extends`/`implements`. [`AliasResolver::resolve`] then substitutes
//! every alias's expansion in one closing pass: an atom that resolves to
//! another alias is replaced by that alias's own (already-substituted)
//! expansion, recursively and memoized so a name referenced from several
//! places is only computed once; an atom that resolves to a class,
//! interface or enum — or isn't a name atom at all, like a scalar or
//! `array<...>`'s own shape — is left exactly as written.
//!
//! A cycle (`type A = B; type B = A;`, or any longer chain) is diagnosed
//! (`E_TYPE_ALIAS_CYCLE`, `rule:types/type-alias`/7) rather than looped forever or silently bottomed out at `mixed`;
//! every alias name that took part in the cycle still gets an entry in the
//! resulting [`AliasTable`], expanding to `mixed`, so a lookup miss keeps
//! meaning "not an alias" rather than colliding with "an alias that turned
//! out to be broken."
//!
//! **An atom that resolves to nothing declared at all is diagnosed in
//! `nvs-types`, not here.** Whether a name names *something* real is a general
//! type-atom question the type checker owns, and its type lowering reports
//! `E_UNDEFINED_CLASS` for one wherever it is written; this module concerns
//! itself with the alias-substitution question `rule:types/type-alias` asks,
//! the same narrowing [`crate::members`] already applies to `Class::member`
//! references.
//!
//! **An `attribute` declaration is collected here too**
//! (`rule:attributes/an-attribute-is-declared-with-its-sites`). Its body is a
//! shape's field list, so it is filed beside the aliases under a key of its own
//! and substituted by the same pass: an alias named in a field expands there,
//! and the body's names are read in the scope it was written in
//! ([`AliasTable::site`]). The key is the declaration's [`QName`], and an owned
//! one's is [`QName::member`] of its owner. No alias lookup ever reaches an
//! attribute's key, so an attribute's name is never a type.
//! [`AliasTable::attribute`] returns the declaration with its sites,
//! `repeatable` and its substituted body.

use nvs_diagnostics::{Diagnostic, Diagnostics, SourceFile, Span, code};
use nvs_syntax::ast::{
    AttributeDecl, AttributeSiteWord, ClassMember, ClassMemberKind, EnumCase, NamespaceDecl, Stmt,
    StmtKind, Type, TypeAliasDecl, TypeAtom, TypeKind,
};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::hierarchy::resolve_ref;
use crate::qname::QName;
use std::borrow::Cow;
use std::sync::Arc;

/// The `use` imports in force at a declaration, keyed by the short name each
/// binds. Every alias and attribute written under the same imports shares
/// one table, so recording one costs a reference count, not a copy.
pub type Imports = Arc<FxHashMap<String, QName>>;
use crate::resolve::name_text;
use crate::use_maps::UseMaps;
use crate::uses::{Table, Uses, record_read};

/// What one alias is filed under — the two sites `rule:types/type-alias` lets
/// a `type` declaration be written at.
///
/// A member is keyed by its owner *plus* its own name rather than by a
/// synthetic `Ns\Order\Meta` path, because that path is also the spelling of a
/// class `Meta` declared in namespace `Ns\Order`, and the two must not share a
/// key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum AliasKey {
    /// A file- or namespace-scope alias, under its own fully qualified name.
    Name(QName),
    /// A class, interface or enum member, under its owner and the member name.
    Member(QName, String),
    /// An `attribute` declaration's body, under the declaration's name: its
    /// own [`QName`], or [`QName::member`] of its owner.
    Attribute(QName),
}

impl std::fmt::Display for AliasKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Name(qname) | Self::Attribute(qname) => write!(f, "{qname}"),
            Self::Member(owner, name) => write!(f, "{owner}::{name}"),
        }
    }
}

/// Every `type` alias's fully-substituted expansion: the file-scope ones by
/// [`QName`], and the members a body owns by their owner and their own name.
///
/// An expansion is the declared [`Type`] tree, so its spans point into the
/// file that declares the alias, and an alias named inside another one brings
/// a subtree from its own declaration. [`Self::site`] says, for the root of
/// each such subtree, which scope its names are read in.
#[derive(Debug, Default)]
pub struct AliasTable {
    by_name: FxHashMap<QName, Type>,
    by_owner: FxHashMap<QName, FxHashMap<String, Type>>,
    sites: FxHashMap<Span, AliasSite>,
    attributes: FxHashMap<QName, AttributeDef>,
    /// Every other alias name each alias's or attribute's expansion asked
    /// for while it was substituted, by the declaration's name as
    /// [`AliasKey`] writes it: each alias it passed through, at any depth,
    /// and each name it found no alias under. A lookup records these with
    /// the declaration itself, so a check that used `Money` is checked again
    /// when `Price`, which `Money` expands through, changes. A declaration
    /// that asked for no name has no entry. **What it spends:** one string
    /// per name asked, per declaration, for the life of the table.
    reads: FxHashMap<Box<str>, Box<[Box<str>]>>,
}

/// One `attribute` declaration
/// (`rule:attributes/an-attribute-is-declared-with-its-sites`), with its body
/// substituted as an alias's right-hand side is.
#[derive(Clone, Debug)]
pub struct AttributeDef {
    /// The declaration's full name: its own [`QName`] at namespace level, or
    /// [`QName::member`] of its owner, `Shop\Storable::Index`.
    pub name: QName,
    /// The class or interface whose body declares it, if one does. For one an
    /// `extend` block declares, the type the block extends.
    pub owner: Option<QName>,
    /// The `extend` block that declares it, if one does. A file uses it only
    /// through a block it uses.
    pub block: Option<QName>,
    /// The declared name as written.
    pub name_span: Span,
    /// Whether `repeatable` is written.
    pub repeatable: bool,
    /// The site words after `on`, as written.
    pub sites: Vec<AttributeSiteWord>,
    /// The body as a shape type, aliases substituted. Its span is the body's,
    /// which [`AliasTable::site`] knows, so it is lowered in its own scope.
    pub shape: Type,
}

impl AttributeDef {
    /// The declared name alone, `Index` for `Shop\Storable::Index`.
    #[must_use]
    pub fn short_name(&self) -> &str {
        self.name
            .as_member()
            .map_or_else(|| self.name.short_name(), |(_, name)| name)
    }
}

/// Where one alias's right-hand side is written: the namespace and `use`
/// imports active at its declaration, and the body that owns it when it is a
/// member. Its spans carry the declaring file, so the source text comes from
/// [`Span::file`].
#[derive(Debug)]
pub struct AliasSite {
    /// The namespace the declaration is written in.
    pub namespace: Vec<String>,
    /// The `use` imports active at the declaration.
    pub imports: Imports,
    /// The class, interface or enum that declares the alias as a member, which
    /// is what `self` and a bare member alias name mean inside it.
    pub owner: Option<QName>,
    /// Whether this is an `attribute` declaration's body, where `static` names
    /// the class the attribute is used on and `self` and `parent` name nothing
    /// (`rule:attributes/a-declaration-names-its-class-with-static`).
    pub attribute: bool,
}

/// Every public read of the table that answers about a declaration records
/// it while a file's walk records reads of this table
/// ([`crate::uses::record_read`]): a lookup of one alias or attribute records
/// its header row, which is the whole declaration, or its absence, with each
/// name its expansion asked for while it was substituted, and a view
/// of every entry records every class. A `Core` name is not recorded, because
/// the binary fixes it. **Cost:** one thread-local read and one compare per
/// read.
impl AliasTable {
    /// An empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `file` declares an alias or an attribute this table has. Each
    /// declaration's body has a site, so the sites name every such file. It
    /// records a read of every class, because the answer depends on every
    /// file's declarations.
    #[must_use]
    pub fn names_file(&self, file: nvs_diagnostics::SourceId) -> bool {
        self.record_every_class();
        self.sites.keys().any(|span| span.file == file)
            || self
                .attributes
                .values()
                .any(|attribute| attribute.name_span.file == file)
    }

    /// Records a read of the declaration `name`, and of every name its
    /// expansion asked for, unless it is a `Core` name.
    fn record_name(&self, name: &str) {
        record_read(Table::Aliases, self, |uses| {
            if !QName::text_is_core(name) {
                uses.class_text(name);
            }
            self.record_expansion(name, uses);
        });
    }

    /// Records each name the expansion of the declaration `name` asked for
    /// ([`Self::reads`]), but a `Core` one.
    fn record_expansion(&self, name: &str, uses: &mut Uses) {
        for read in self.reads.get(name).into_iter().flatten() {
            if !QName::text_is_core(read) {
                uses.class_text(read);
            }
        }
    }

    /// Records a read of every declaration.
    fn record_every_class(&self) {
        record_read(Table::Aliases, self, Uses::every_class);
    }

    /// The fully-substituted expansion for one file-scope alias, if this name
    /// is one.
    #[must_use]
    pub fn get(&self, qname: &QName) -> Option<&Type> {
        record_read(Table::Aliases, self, |uses| {
            if !qname.is_core() {
                uses.class(qname);
            }
            self.record_expansion(qname.as_str(), uses);
        });
        self.by_name.get(qname)
    }

    /// [`Self::get`] by the text of the name, so a caller that has only the
    /// text builds no name to ask.
    #[must_use]
    pub fn get_text(&self, name: &str) -> Option<&Type> {
        self.record_name(name);
        self.by_name.get(name)
    }

    /// The fully-substituted expansion for `Owner::Name`, if that owner
    /// declares an alias by that name. Nothing is inherited: an owner answers
    /// for the aliases written in its own body and no others
    /// (`rule:types/type-alias`).
    #[must_use]
    pub fn get_member(&self, owner: &QName, name: &str) -> Option<&Type> {
        crate::qname::with_joined([owner.as_str(), "::", name].into_iter(), |key| {
            self.record_name(key);
        });
        self.by_owner.get(owner)?.get(name)
    }

    /// The declaration whose right-hand side is exactly `span`, if one is. A
    /// node of an expansion with this span, and everything below it down to
    /// the next node that has a site of its own, is read in this scope and in
    /// this declaration's file, never in the scope of the file using it.
    ///
    /// It records no read: `span` is a node of an expansion that a recorded
    /// lookup returned, and that lookup recorded every alias the expansion
    /// passed through, whose row this site is part of.
    #[must_use]
    pub fn site(&self, span: Span) -> Option<&AliasSite> {
        self.sites.get(&span)
    }

    /// The `attribute` declaration named `qname`: a namespace-level one by its
    /// own name, an owned one by [`QName::member`] of its owner.
    #[must_use]
    pub fn attribute(&self, qname: &QName) -> Option<&AttributeDef> {
        self.record_name(qname.as_str());
        self.attributes.get(qname)
    }

    /// Every `attribute` declaration, in no fixed order.
    pub fn attributes(&self) -> impl Iterator<Item = &AttributeDef> {
        self.record_every_class();
        self.attributes.values()
    }

    /// How many aliases were resolved, both sites together.
    #[must_use]
    pub fn len(&self) -> usize {
        self.record_every_class();
        self.by_name.len() + self.by_owner.values().map(FxHashMap::len).sum::<usize>()
    }

    /// Whether nothing was resolved.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// One `type` alias's raw expansion, plus the namespace/imports active where
/// it was declared.
#[derive(Debug)]
struct PendingAlias {
    ty: Type,
    decl_span: Span,
    namespace: Vec<String>,
    imports: Imports,
    /// The body this alias is a member of, if it is one — what a bare `Name`
    /// inside the expansion is looked up against before the namespace.
    owner: Option<QName>,
}

/// Collects a [`AliasTable`] from one or more files' `type` alias
/// declarations, then substitutes every alias's expansion in one closing
/// call. Two calls, same shape as [`crate::hierarchy::HierarchyResolver`],
/// for the same reason: an alias may reference one declared in a file
/// collected later.
#[derive(Debug, Default)]
pub struct AliasResolver {
    pending: FxHashMap<AliasKey, PendingAlias>,
    /// Declaration order, so the top-level resolve loop (and any diagnostics
    /// it produces) doesn't depend on hash-map iteration order.
    order: Vec<AliasKey>,
    /// Every type-atom `Name`'s extracted source text, by its span — recorded
    /// at collection time so resolution needs no [`SourceFile`] afterward,
    /// the same trick [`crate::hierarchy::HierarchyResolver`] uses for a
    /// single name, generalised to a whole type tree.
    names: FxHashMap<Span, String>,
    /// One body's name collisions, found while collecting: an alias sharing a
    /// name with a constant or an enum case. Collection is handed no
    /// [`Diagnostics`], so they wait here for [`AliasResolver::resolve`].
    collisions: Vec<Diagnostic>,
    /// Every `attribute` declaration, its body still to substitute, filed in
    /// [`Self::pending`] under [`AliasKey::Attribute`] of its name.
    attributes: Vec<AttributeDef>,
    /// The `extend` block whose body is being collected, which
    /// [`AttributeDef::block`] records.
    block: Option<QName>,
}

impl AliasResolver {
    /// A resolver with nothing collected yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Walks `stmts`, recording every `type` alias's raw expansion. Recurses
    /// into `namespace { ... }` blocks; a `namespace Name;` statement changes
    /// the namespace and resets the tracked imports for the rest of this
    /// call's statement sequence, matching
    /// [`crate::resolve::Resolver::collect_declarations`].
    pub fn collect_aliases(&mut self, stmts: &[Stmt], src: &SourceFile) {
        self.collect_aliases_with(stmts, src, &UseMaps::of(stmts, src));
    }

    /// [`Self::collect_aliases`] with the file's `use` maps already built, as the
    /// resolver builds them, so no `use` line is parsed again.
    pub fn collect_aliases_with(&mut self, stmts: &[Stmt], src: &SourceFile, uses: &UseMaps) {
        self.collect_in(stmts, src, &[], uses);
    }

    fn collect_in(
        &mut self,
        stmts: &[Stmt],
        src: &SourceFile,
        namespace: &[String],
        uses: &UseMaps,
    ) {
        let mut current_ns: Cow<'_, [String]> = Cow::Borrowed(namespace);

        for stmt in stmts {
            match &stmt.kind {
                StmtKind::NamespaceDecl(NamespaceDecl { body, .. }) => {
                    let new_ns = uses.namespace_of(stmt, src);
                    match body {
                        Some(block) => self.collect_in(&block.stmts, src, &new_ns, uses),
                        None => current_ns = new_ns,
                    }
                }
                StmtKind::TypeAliasDecl(decl) => {
                    let imports = uses.shared_before(stmt);
                    let qname = QName::join(&current_ns, name_text(src, &decl.name));
                    self.record(
                        AliasKey::Name(qname),
                        decl,
                        src,
                        &current_ns,
                        &imports,
                        None,
                    );
                    // A second declaration of the same name is already
                    // diagnosed as `E_DUPLICATE_DECLARATION` by the symbol
                    // table; the first one wins here too, for consistency.
                }
                StmtKind::AttributeDecl(decl) => {
                    let imports = uses.shared_before(stmt);
                    let qname = QName::join(&current_ns, name_text(src, &decl.name));
                    self.record_attribute(qname, None, decl, src, &current_ns, &imports);
                }
                // A body's own aliases, keyed by the body that owns them. Every
                // body that has a class-shaped name takes them, and takes them
                // the same way.
                StmtKind::ClassDecl(decl) => {
                    let imports = uses.shared_before(stmt);
                    self.record_members(&decl.members, &[], decl.name, src, &current_ns, &imports);
                }
                StmtKind::InterfaceDecl(decl) => {
                    let imports = uses.shared_before(stmt);
                    self.record_members(&decl.members, &[], decl.name, src, &current_ns, &imports);
                }
                StmtKind::EnumDecl(decl) => {
                    let imports = uses.shared_before(stmt);
                    self.record_members(
                        &decl.members,
                        &decl.cases,
                        decl.name,
                        src,
                        &current_ns,
                        &imports,
                    );
                }
                // A block's nested attributes and enums are the extended
                // type's, `<Type>::<Name>`, and its body sees the block.
                StmtKind::ExtendDecl(decl) => {
                    let imports = uses.before(stmt);
                    let block = QName::join(&current_ns, name_text(src, &decl.name));
                    let target = resolve_ref(name_text(src, &decl.target), &current_ns, imports);
                    let mut inner = FxHashMap::clone(imports);
                    inner.insert(block.short_name().to_owned(), block.clone());
                    let inner = Arc::new(inner);
                    let outer = self.block.replace(block);
                    self.record_owned(&decl.members, &[], &target, src, &current_ns, &inner);
                    self.block = outer;
                }
                _ => {}
            }
        }
    }

    /// Every `type` member of one body, under the owner that declares them.
    /// `cases` is an enum's own cases and is empty for a class or an
    /// interface; they are the other half of what
    /// [`Self::check_name_collisions`] compares an alias's name against.
    fn record_members(
        &mut self,
        members: &[ClassMember],
        cases: &[EnumCase],
        owner_name: nvs_syntax::ast::Name,
        src: &SourceFile,
        namespace: &[String],
        imports: &Imports,
    ) {
        // A body with no alias, attribute or enum records nothing and has no collision to
        // report, so most classes build no owner name here.
        let records = members.iter().any(|member| {
            matches!(
                member.kind,
                ClassMemberKind::TypeAlias(_)
                    | ClassMemberKind::Attribute(_)
                    | ClassMemberKind::Enum(_)
            )
        });
        if !records {
            return;
        }
        let owner = QName::join(namespace, name_text(src, &owner_name));
        self.record_owned(members, cases, &owner, src, namespace, imports);
    }

    /// [`Self::record_members`] under an owner already resolved — which an
    /// enum in a class body's own aliases need, keyed under
    /// [`QName::member`] (`rule:enums/class-scoped-enum`).
    fn record_owned(
        &mut self,
        members: &[ClassMember],
        cases: &[EnumCase],
        owner: &QName,
        src: &SourceFile,
        namespace: &[String],
        imports: &Imports,
    ) {
        self.check_name_collisions(members, cases, owner, src);
        for member in members {
            match &member.kind {
                ClassMemberKind::TypeAlias(alias) => {
                    let key =
                        AliasKey::Member(owner.clone(), name_text(src, &alias.name).to_owned());
                    self.record(key, alias, src, namespace, imports, Some(owner.clone()));
                }
                ClassMemberKind::Attribute(decl) => {
                    let qname = QName::member(owner, name_text(src, &decl.name));
                    self.record_attribute(
                        qname,
                        Some(owner.clone()),
                        decl,
                        src,
                        namespace,
                        imports,
                    );
                }
                ClassMemberKind::Enum(decl) => {
                    let enum_key = QName::member(owner, name_text(src, &decl.name));
                    self.record_owned(
                        &decl.members,
                        &decl.cases,
                        &enum_key,
                        src,
                        namespace,
                        imports,
                    );
                }
                _ => {}
            }
        }
    }

    /// An alias, an owned enum, an enum case and a constant are all spelled
    /// `Owner::Name`, so one body declaring two of them under one name is
    /// refused where the later of the two is written — `rule:types/type-alias`
    /// and `rule:enums/class-scoped-enum`, which are
    /// `rule:statements/nothing-gets-a-second-name` for a member. The
    /// resolution order at `Owner::Name` therefore decides nothing a
    /// compiling program can observe.
    ///
    /// Only a collision an alias or an owned enum takes part in is reported
    /// here: two constants or two cases under one name are
    /// [`crate::members`]'s to report, and two enums the symbol table's. The
    /// alias is still recorded, so a reference to it resolves to its expansion
    /// instead of drawing a second, unrelated error.
    fn check_name_collisions(
        &mut self,
        members: &[ClassMember],
        cases: &[EnumCase],
        owner: &QName,
        src: &SourceFile,
    ) {
        const CASE: &str = "an enum case";
        const CONST: &str = "a class constant";
        const ALIAS: &str = "a `type` alias";
        const ENUM: &str = "an enum";
        let mut declared: Vec<(&str, Span, &str)> = Vec::new();
        for case in cases {
            declared.push((name_text(src, &case.name), case.name.span, CASE));
        }
        for member in members {
            match &member.kind {
                ClassMemberKind::Const(konst) => declared.push((
                    src.span_text(konst.name).unwrap_or_default(),
                    konst.name,
                    CONST,
                )),
                ClassMemberKind::TypeAlias(alias) => {
                    declared.push((name_text(src, &alias.name), alias.name.span, ALIAS));
                }
                ClassMemberKind::Enum(decl) => {
                    declared.push((name_text(src, &decl.name), decl.name.span, ENUM));
                }
                _ => {}
            }
        }
        // Source order, because the diagnostic points at the second
        // declaration and the AST keeps an enum's cases beside its members
        // rather than interleaved with them.
        declared.sort_by_key(|(_, span, _)| span.start);
        for (index, (name, span, kind)) in declared.iter().enumerate() {
            let Some((_, first_span, first_kind)) = declared[..index]
                .iter()
                .find(|(earlier, _, _)| earlier == name)
            else {
                continue;
            };
            // An alias or an owned enum takes part. Two of the same kind
            // otherwise are the symbol table's or `crate::members`'s to report.
            let reported_here = |k: &str| k == ALIAS || k == ENUM;
            if !(reported_here(kind) || reported_here(first_kind))
                || (*kind == ENUM && *first_kind == ENUM)
            {
                continue;
            }
            self.collisions.push(
                Diagnostic::error(
                    code::E_DUPLICATE_DECLARATION,
                    format!("`{owner}::{name}` is already declared as {first_kind}"),
                )
                .with_primary(*span, "duplicate declaration")
                .with_secondary(*first_span, "previously declared here")
                .with_help(
                    "in a type, `Owner::Name` can mean only one thing. Rename the alias, the \
                     enum, the constant or the case",
                ),
            );
        }
    }

    /// One alias's raw expansion under `key`, with the scope it was written in.
    /// The first declaration under a key wins; a second is a duplicate the
    /// symbol table already reports.
    fn record(
        &mut self,
        key: AliasKey,
        decl: &TypeAliasDecl,
        src: &SourceFile,
        namespace: &[String],
        imports: &Imports,
        owner: Option<QName>,
    ) {
        record_names(&decl.ty, src, &mut self.names);
        if let std::collections::hash_map::Entry::Vacant(entry) = self.pending.entry(key.clone()) {
            entry.insert(PendingAlias {
                ty: decl.ty.clone(),
                decl_span: decl.name.span,
                namespace: namespace.to_vec(),
                imports: imports.clone(),
                owner,
            });
            self.order.push(key);
        }
    }

    /// One `attribute` declaration, its body filed as an alias's right-hand
    /// side is so the same pass substitutes it. The first declaration of a name
    /// wins, and a second is the symbol table's duplicate to report.
    fn record_attribute(
        &mut self,
        qname: QName,
        owner: Option<QName>,
        decl: &AttributeDecl,
        src: &SourceFile,
        namespace: &[String],
        imports: &Imports,
    ) {
        let shape = Type {
            kind: TypeKind::Atom(TypeAtom::Shape(decl.fields.clone())),
            span: decl.body,
        };
        record_names(&shape, src, &mut self.names);
        let key = AliasKey::Attribute(qname.clone());
        let std::collections::hash_map::Entry::Vacant(entry) = self.pending.entry(key.clone())
        else {
            return;
        };
        entry.insert(PendingAlias {
            ty: shape.clone(),
            decl_span: decl.name.span,
            namespace: namespace.to_vec(),
            imports: imports.clone(),
            owner: owner.clone(),
        });
        self.order.push(key);
        self.attributes.push(AttributeDef {
            name: qname,
            owner,
            block: self.block.clone(),
            name_span: decl.name.span,
            repeatable: decl.repeatable.is_some(),
            sites: decl.sites.clone(),
            shape,
        });
    }

    /// Substitutes every collected alias's expansion, reporting
    /// `E_TYPE_ALIAS_CYCLE` for a name that, directly or through some chain,
    /// expands back to itself, together with every name collision collection
    /// found ([`Self::check_name_collisions`]). Call once, after every file
    /// sharing this resolver has run [`Self::collect_aliases`].
    #[must_use]
    pub fn resolve(self, diags: &mut Diagnostics) -> AliasTable {
        for collision in self.collisions {
            diags.report(collision);
        }
        let mut ctx = ResolveCtx {
            pending: &self.pending,
            names: &self.names,
            resolved: FxHashMap::default(),
            errored: FxHashSet::default(),
            stack: Vec::new(),
            reading: Vec::new(),
            reads: FxHashMap::default(),
            growing: Vec::new(),
            extents: FxHashMap::default(),
            diags,
        };
        for key in &self.order {
            check_alias_is_not_a_bare_class(&self.pending[key], &mut ctx);
            resolve_one(key, &mut ctx);
        }
        let resolved = ctx.resolved;
        let mut table = AliasTable::new();
        for (key, read) in ctx.reads {
            if !read.is_empty() {
                let read = read.iter().map(|name| name.to_string().into()).collect();
                table.reads.insert(key.to_string().into(), read);
            }
        }
        for (key, pending) in self.pending {
            table.sites.insert(
                pending.ty.span,
                AliasSite {
                    namespace: pending.namespace,
                    imports: pending.imports,
                    owner: pending.owner,
                    attribute: matches!(key, AliasKey::Attribute(_)),
                },
            );
        }
        let mut bodies: FxHashMap<QName, Type> = FxHashMap::default();
        for (key, ty) in resolved {
            match key {
                AliasKey::Name(qname) => {
                    table.by_name.insert(qname, ty);
                }
                AliasKey::Member(owner, name) => {
                    table.by_owner.entry(owner).or_default().insert(name, ty);
                }
                AliasKey::Attribute(qname) => {
                    bodies.insert(qname, ty);
                }
            }
        }
        for mut def in self.attributes {
            if let Some(body) = bodies.remove(&def.name) {
                def.shape = body;
            }
            table.attributes.insert(def.name.clone(), def);
        }
        table
    }
}

/// Walks a type expression looking for `TypeAtom::Name` leaves, recording
/// each one's source text by its span.
fn record_names(ty: &Type, src: &SourceFile, out: &mut FxHashMap<Span, String>) {
    match &ty.kind {
        TypeKind::Nullable(inner) | TypeKind::Paren(inner) => record_names(inner, src, out),
        TypeKind::Union(items) | TypeKind::Intersection(items) => {
            for item in items {
                record_names(item, src, out);
            }
        }
        TypeKind::Atom(TypeAtom::Array(Some(inner), key)) => {
            if let Some(key) = key {
                record_names(key, src, out);
            }
            record_names(inner, src, out);
        }
        TypeKind::Atom(
            TypeAtom::ClassRef(inner)
            | TypeAtom::PropertyKey(inner)
            | TypeAtom::PropertyPath(inner)
            | TypeAtom::StringHoles { key: inner, .. },
        ) => {
            record_names(inner, src, out);
        }
        TypeKind::Atom(TypeAtom::Shape(fields)) => {
            for field in fields {
                record_names(&field.ty, src, out);
            }
        }
        TypeKind::Atom(TypeAtom::CallableSig { params, ret }) => {
            for param in params {
                record_names(param, src, out);
            }
            record_names(ret, src, out);
        }
        TypeKind::Atom(TypeAtom::Name(name, args)) => {
            out.insert(name.span, name_text(src, name).to_owned());
            for arg in args {
                record_names(arg, src, out);
            }
        }
        // `Owner::Name`, which is an alias reference when the owner declares
        // one by that name — and a class constant or an enum case otherwise.
        // Both halves are recorded, since which it is takes the owner resolved.
        TypeKind::Atom(TypeAtom::Member(owner, member)) => {
            out.insert(owner.span, name_text(src, owner).to_owned());
            out.insert(
                *member,
                src.span_text(*member).unwrap_or_default().to_owned(),
            );
        }
        _ => {}
    }
}

/// The read-only tables, the in-progress memo/cycle state, and the
/// diagnostics sink [`resolve_one`]/[`substitute`] need, threaded through one
/// argument instead of several.
struct ResolveCtx<'a> {
    pending: &'a FxHashMap<AliasKey, PendingAlias>,
    names: &'a FxHashMap<Span, String>,
    resolved: FxHashMap<AliasKey, Type>,
    /// Every name that took part in a detected cycle — resolves to `mixed`
    /// from here on, without being recomputed or re-diagnosed.
    errored: FxHashSet<AliasKey>,
    /// The chain of aliases currently being expanded, root to leaf — a name
    /// already on this stack when reached again is the cycle.
    stack: Vec<AliasKey>,
    /// The names each expansion on [`Self::stack`] has asked for so far, in
    /// the same order ([`note_read`]).
    reading: Vec<FxHashSet<AliasKey>>,
    /// The names each substituted expansion asked for, at any depth.
    reads: FxHashMap<AliasKey, Vec<AliasKey>>,
    /// How large each expansion on [`Self::stack`] is so far, in the same
    /// order.
    growing: Vec<Growth>,
    /// The size of each substituted expansion.
    extents: FxHashMap<AliasKey, Extent>,
    diags: &'a mut Diagnostics,
}

/// The most parts an alias's expansion may have. Each use of an alias copies
/// its expansion, so a line that uses the one before it twice doubles the type,
/// and forty such lines would be a type of a million million parts.
pub const MAX_PARTS: usize = 10_000;

/// The most levels an alias's expansion may have, where an alias inside another
/// one is a level. The passes after this one call themselves once per level.
pub const MAX_LEVELS: usize = 128;

/// The size of a type: its nodes, and how deep they nest.
#[derive(Clone, Copy, Default)]
struct Extent {
    parts: usize,
    levels: usize,
}

/// The size of an expansion that is still being substituted.
#[derive(Default)]
struct Growth {
    extent: Extent,
    /// How many levels are open at the node being substituted.
    depth: usize,
}

impl Growth {
    /// Adds a type of size `added` at the current level, and returns whether
    /// the whole is within [`MAX_PARTS`] and [`MAX_LEVELS`].
    fn takes(&mut self, added: Extent) -> bool {
        self.extent.parts = self.extent.parts.saturating_add(added.parts);
        self.extent.levels = self.extent.levels.max(self.depth + added.levels);
        self.extent.parts <= MAX_PARTS && self.extent.levels <= MAX_LEVELS
    }
}

/// The expansion of the alias `key` for one use of it inside the alias being
/// substituted. Where that one would grow past a bound, the use is `mixed`, so
/// nothing past the bound is copied, and [`resolve_one`] reports it.
fn expansion_of(key: &AliasKey, span: Span, ctx: &mut ResolveCtx<'_>) -> Type {
    resolve_one(key, ctx);
    let extent = ctx.extents.get(key).copied().unwrap_or_default();
    if let Some(open) = ctx.growing.last_mut()
        && !open.takes(extent)
    {
        return mixed_at(span);
    }
    ctx.resolved
        .get(key)
        .cloned()
        .unwrap_or_else(|| mixed_at(span))
}

/// Reports that the alias `key` is past [`MAX_PARTS`] or [`MAX_LEVELS`]. It is
/// `mixed` from here on, so an alias that uses it is not reported too.
fn report_too_large(key: &AliasKey, span: Span, ctx: &mut ResolveCtx<'_>) {
    ctx.diags.report(
        Diagnostic::error(
            code::E_TYPE_ALIAS_TOO_LARGE,
            format!(
                "the full type of the alias `{key}` has more than {MAX_PARTS} parts or \
                 {MAX_LEVELS} levels"
            ),
        )
        .with_primary(span, "this alias is too large")
        .with_help("use a class for a part of the type"),
    );
    mark_mixed(key, span, ctx);
}

/// Notes that the expansion being substituted asked whether `key` is an
/// alias, and, where it is one already substituted, every name that
/// expansion asked for in turn. So the reads of `Money = array<Price>` hold
/// `Price` and each name `Price` asked for, and a lookup of `Money` records
/// them all ([`AliasTable::get`]).
fn note_read(key: &AliasKey, ctx: &mut ResolveCtx<'_>) {
    let ResolveCtx { reading, reads, .. } = ctx;
    let Some(top) = reading.last_mut() else {
        return;
    };
    let nested = reads.get(key).into_iter().flatten();
    for read in std::iter::once(key).chain(nested) {
        if !top.contains(read) {
            top.insert(read.clone());
        }
    }
}

/// Where one alias's expansion is read from: the namespace and imports active
/// at its declaration, and the body that owns it when it is a member. A bare
/// `Name` inside a member's expansion means the owner's own alias first, which
/// is the short spelling `rule:types/type-alias` gives a member inside its own
/// body.
#[derive(Clone, Copy)]
struct Scope<'a> {
    namespace: &'a [String],
    imports: &'a FxHashMap<String, QName>,
    owner: Option<&'a QName>,
}

fn mixed_at(span: Span) -> Type {
    Type {
        kind: TypeKind::Atom(TypeAtom::Mixed),
        span,
    }
}

/// Fills `resolved` for `key`, and reports a cycle through it or an expansion
/// past the bounds.
fn resolve_one(key: &AliasKey, ctx: &mut ResolveCtx<'_>) {
    if ctx.resolved.contains_key(key) {
        return;
    }
    let Some(pending) = ctx.pending.get(key) else {
        unreachable!("resolve_one is only called for a name known to be a pending alias");
    };
    if ctx.errored.contains(key) {
        mark_mixed(key, pending.decl_span, ctx);
        return;
    }
    if let Some(pos) = ctx.stack.iter().position(|q| q == key) {
        let mut chain: Vec<String> = ctx.stack[pos..].iter().map(ToString::to_string).collect();
        chain.push(key.to_string());
        ctx.diags.report(
            Diagnostic::error(
                code::E_TYPE_ALIAS_CYCLE,
                format!(
                    "type alias cycle: {} never bottoms out in a concrete type",
                    chain.join(" -> ")
                ),
            )
            .with_primary(pending.decl_span, "part of this cycle")
            .with_help("a type that contains itself must be a class"),
        );
        // Every name in the cycle, `qname` included, resolves to `mixed` from
        // here on — none of them ever bottoms out in a concrete type, so
        // none of them can be resolved a second, more specific way either.
        let cycle_members: Vec<AliasKey> = ctx.stack[pos..].to_vec();
        for cyclic in &cycle_members {
            let span = ctx
                .pending
                .get(cyclic)
                .map_or(pending.decl_span, |p| p.decl_span);
            mark_mixed(cyclic, span, ctx);
        }
        mark_mixed(key, pending.decl_span, ctx);
        return;
    }
    // Every alias on the stack is a level of the first one, so that one is too
    // large already. Stopping here bounds the calls below this one too.
    if ctx.stack.len() >= MAX_LEVELS {
        report_too_large(key, pending.decl_span, ctx);
        return;
    }

    let scope = Scope {
        namespace: &pending.namespace,
        imports: &pending.imports,
        owner: pending.owner.as_ref(),
    };
    ctx.stack.push(key.clone());
    ctx.reading.push(FxHashSet::default());
    ctx.growing.push(Growth::default());
    let substituted = substitute(&pending.ty, scope, ctx);
    let extent = ctx.growing.pop().unwrap_or_default().extent;
    let read = ctx.reading.pop().unwrap_or_default();
    ctx.reads.insert(key.clone(), read.into_iter().collect());
    ctx.stack.pop();

    if ctx.errored.contains(key) {
        mark_mixed(key, pending.decl_span, ctx);
        return;
    }
    if extent.parts > MAX_PARTS || extent.levels > MAX_LEVELS {
        report_too_large(key, pending.decl_span, ctx);
        return;
    }
    ctx.extents.insert(key.clone(), extent);
    ctx.resolved.insert(key.clone(), substituted);
}

/// `rule:types/alias-is-never-a-bare-class`: a `type` alias may not be nothing
/// but one bare class, interface or enum atom — that shape is `use … as …`
/// wearing the type grammar as a disguise. `?SomeClass`, a union, an
/// intersection and an `array<...>` wrapper are all still fine; only the fully
/// bare atom, with no wrapping construct at all, is refused.
///
/// A bare name that is another alias names no class, so `type A = B;` over an
/// alias `B` is accepted here, and `B` answers for its own right-hand side.
/// That is why the check is made here, where every alias of the program is
/// known, rather than where the declaration is collected.
fn check_alias_is_not_a_bare_class(pending: &PendingAlias, ctx: &mut ResolveCtx<'_>) {
    let TypeKind::Atom(atom) = &pending.ty.kind else {
        return;
    };
    let refused = match atom {
        TypeAtom::SelfTy | TypeAtom::StaticTy | TypeAtom::Parent => true,
        TypeAtom::Name(name, args) => {
            let scope = Scope {
                namespace: &pending.namespace,
                imports: &pending.imports,
                owner: pending.owner.as_ref(),
            };
            let text = ctx.names.get(&name.span).map(String::as_str).unwrap_or("");
            !args.is_empty() || bare_name_key(text, scope, ctx).is_none()
        }
        _ => false,
    };
    if refused {
        ctx.diags.report(
            Diagnostic::error(
                code::E_TYPE_ALIAS_ALIASES_CLASS,
                "a `type` alias may not name a single class, interface or enum on its own",
            )
            .with_primary(pending.ty.span, "aliases exactly one class-shaped atom")
            .with_help(
                "a class already has its own name, so write the class name. An alias can name \
                 a union, an intersection or an `array<...>`",
            ),
        );
    }
}

/// Records `key` as part of a cycle and caches its expansion as `mixed`,
/// so a later lookup sees a real (if degenerate) entry rather than a miss —
/// a miss would otherwise be indistinguishable from "not an alias at all".
fn mark_mixed(key: &AliasKey, span: Span, ctx: &mut ResolveCtx<'_>) {
    ctx.errored.insert(key.clone());
    ctx.resolved.insert(key.clone(), mixed_at(span));
}

/// Rebuilds `ty`, replacing any `TypeAtom::Name` atom that resolves (via
/// [`resolve_ref`], the same lookup [`crate::hierarchy`] uses for
/// `extends`/`implements`) to a pending alias with that alias's own
/// (recursively substituted) expansion. Everything else — a scalar, `self`/
/// `static`/`parent`, a name that resolves to a class/interface/enum instead
/// — is cloned as-is.
fn substitute(ty: &Type, scope: Scope<'_>, ctx: &mut ResolveCtx<'_>) -> Type {
    if let Some(open) = ctx.growing.last_mut() {
        open.takes(Extent {
            parts: 1,
            levels: 1,
        });
        open.depth += 1;
    }
    let substituted = substitute_node(ty, scope, ctx);
    if let Some(open) = ctx.growing.last_mut() {
        open.depth -= 1;
    }
    substituted
}

/// [`substitute`] for one node, whose own size is counted already.
fn substitute_node(ty: &Type, scope: Scope<'_>, ctx: &mut ResolveCtx<'_>) -> Type {
    match &ty.kind {
        TypeKind::Nullable(inner) => Type {
            kind: TypeKind::Nullable(Box::new(substitute(inner, scope, ctx))),
            span: ty.span,
        },
        TypeKind::Union(items) => Type {
            kind: TypeKind::Union(
                items
                    .iter()
                    .map(|item| substitute(item, scope, ctx))
                    .collect(),
            ),
            span: ty.span,
        },
        TypeKind::Intersection(items) => Type {
            kind: TypeKind::Intersection(
                items
                    .iter()
                    .map(|item| substitute(item, scope, ctx))
                    .collect(),
            ),
            span: ty.span,
        },
        TypeKind::Paren(inner) => Type {
            kind: TypeKind::Paren(Box::new(substitute(inner, scope, ctx))),
            span: ty.span,
        },
        TypeKind::Atom(TypeAtom::Array(Some(inner), key)) => Type {
            kind: TypeKind::Atom(TypeAtom::Array(
                Some(Box::new(substitute(inner, scope, ctx))),
                key.as_ref()
                    .map(|key| Box::new(substitute(key, scope, ctx))),
            )),
            span: ty.span,
        },
        // `rule:types/class-reference`'s class reference, whose argument is a name like any
        // other argument position's: an alias standing for a class expands
        // inside it exactly as it does inside `array<T>`.
        TypeKind::Atom(TypeAtom::ClassRef(inner)) => Type {
            kind: TypeKind::Atom(TypeAtom::ClassRef(Box::new(substitute(inner, scope, ctx)))),
            span: ty.span,
        },
        TypeKind::Atom(TypeAtom::PropertyKey(inner)) => Type {
            kind: TypeKind::Atom(TypeAtom::PropertyKey(Box::new(substitute(
                inner, scope, ctx,
            )))),
            span: ty.span,
        },
        TypeKind::Atom(TypeAtom::PropertyPath(inner)) => Type {
            kind: TypeKind::Atom(TypeAtom::PropertyPath(Box::new(substitute(
                inner, scope, ctx,
            )))),
            span: ty.span,
        },
        TypeKind::Atom(TypeAtom::StringHoles { key, tainted }) => Type {
            kind: TypeKind::Atom(TypeAtom::StringHoles {
                key: Box::new(substitute(key, scope, ctx)),
                tainted: *tainted,
            }),
            span: ty.span,
        },
        // `rule:types/shape-type`: a field's type is an ordinary type
        // position, so an alias expands there too, and a shape alias that
        // names itself in a field is a cycle like any other.
        TypeKind::Atom(TypeAtom::Shape(fields)) => Type {
            kind: TypeKind::Atom(TypeAtom::Shape(
                fields
                    .iter()
                    .map(|field| nvs_syntax::ast::ShapeField {
                        name: field.name,
                        ty: substitute(&field.ty, scope, ctx),
                        required: field.required,
                        span: field.span,
                        doc: field.doc.clone(),
                    })
                    .collect(),
            )),
            span: ty.span,
        },
        // `rule:types/callable-signature`: a parameter and a return type are
        // ordinary type positions, so an alias standing for one expands there
        // exactly as it does inside `array<T>`.
        TypeKind::Atom(TypeAtom::CallableSig { params, ret }) => Type {
            kind: TypeKind::Atom(TypeAtom::CallableSig {
                params: params
                    .iter()
                    .map(|param| substitute(param, scope, ctx))
                    .collect(),
                ret: Box::new(substitute(ret, scope, ctx)),
            }),
            span: ty.span,
        },
        TypeKind::Atom(TypeAtom::Name(name, args)) => {
            let text = ctx.names.get(&name.span).map(String::as_str).unwrap_or("");
            // A name *written with* type arguments is never an alias
            // expansion site: `rule:statements/nothing-gets-a-second-name` keeps a `type` alias a synonym for a
            // whole type expression, with no parameters of its own, so
            // `Alias<int>` is an error the checker reports rather than
            // something to expand here. Its arguments still get substituted,
            // so an alias used *as* an argument still expands.
            if !args.is_empty() {
                return Type {
                    kind: TypeKind::Atom(TypeAtom::Name(
                        *name,
                        args.iter().map(|arg| substitute(arg, scope, ctx)).collect(),
                    )),
                    span: ty.span,
                };
            }
            match bare_name_key(text, scope, ctx) {
                Some(key) => {
                    let expansion = expansion_of(&key, ty.span, ctx);
                    note_read(&key, ctx);
                    expansion
                }
                None => {
                    // Both names the lookup asked, so an alias declared later
                    // under either one moves what this expansion is.
                    if let Some(owner) = scope.owner {
                        note_read(&AliasKey::Member(owner.clone(), text.to_owned()), ctx);
                    }
                    let name = resolve_ref(text, scope.namespace, scope.imports);
                    note_read(&AliasKey::Name(name), ctx);
                    ty.clone()
                }
            }
        }
        // `Owner::Name`: an alias the resolved owner declares, or — when it
        // declares none by that name — the class constant or enum case that
        // spelling also means, left as written for the checker to decide.
        TypeKind::Atom(TypeAtom::Member(owner_name, member)) => {
            let owner_text = ctx
                .names
                .get(&owner_name.span)
                .map(String::as_str)
                .unwrap_or("");
            let member_text = ctx.names.get(member).map(String::as_str).unwrap_or("");
            let key = AliasKey::Member(
                resolve_ref(owner_text, scope.namespace, scope.imports),
                member_text.to_owned(),
            );
            let expansion = if ctx.pending.contains_key(&key) {
                expansion_of(&key, ty.span, ctx)
            } else {
                ty.clone()
            };
            note_read(&key, ctx);
            expansion
        }
        _ => ty.clone(),
    }
}

/// Which alias, if any, a bare `Name` written in `scope` means: the owner's own
/// member first, then the file-scope name the namespace and imports resolve it
/// to (`rule:types/type-alias`). Nothing is inherited, so an owner that
/// declares no such member falls straight through to the namespace.
fn bare_name_key(text: &str, scope: Scope<'_>, ctx: &ResolveCtx<'_>) -> Option<AliasKey> {
    if let Some(owner) = scope.owner {
        let member = AliasKey::Member(owner.clone(), text.to_owned());
        if ctx.pending.contains_key(&member) {
            return Some(member);
        }
    }
    let qname = AliasKey::Name(resolve_ref(text, scope.namespace, scope.imports));
    ctx.pending.contains_key(&qname).then_some(qname)
}

#[cfg(test)]
mod tests {
    use nvs_diagnostics::SourceMap;
    use nvs_syntax::parse_file;

    use super::*;

    fn resolve(src: &str) -> (AliasTable, Diagnostics) {
        let mut map = SourceMap::new();
        let file = map.add("t.nvs", src);
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(file), &mut diags);
        assert!(!diags.has_errors(), "fixture failed to parse: {diags:?}");
        let mut resolver = AliasResolver::new();
        resolver.collect_aliases(&stmts, map.file(file));
        let table = resolver.resolve(&mut diags);
        (table, diags)
    }

    fn too_large(diags: &Diagnostics) -> usize {
        let code = Some(code::E_TYPE_ALIAS_TOO_LARGE);
        diags.iter().filter(|d| d.code == code).count()
    }

    // covers: lang:types/type-aliases
    #[cfg_attr(miri, ignore = "it builds types of 10,000 parts")]
    #[test]
    fn an_alias_that_doubles_per_line_is_refused_before_it_is_built() {
        let mut src = "<?nvs\ntype A0 = {a: int};\n".to_owned();
        for i in 1..=40 {
            let last = i - 1;
            src.push_str(&format!("type A{i} = {{a: A{last}, b: A{last}}};\n"));
        }
        let (_, diags) = resolve(&src);
        assert!(too_large(&diags) > 0, "{diags:?}");
    }

    #[cfg_attr(
        miri,
        ignore = "it expands chains of 1,000 aliases, which takes Miri more than half an hour"
    )]
    #[test]
    fn a_long_chain_of_aliases_is_refused_in_either_order() {
        let chain = |len: usize, forward: bool| {
            let mut lines: Vec<String> = (1..=len)
                .map(|i| format!("type A{i} = array<A{}>;\n", i - 1))
                .collect();
            if forward {
                lines.reverse();
            }
            too_large(&resolve(&format!("<?nvs\ntype A0 = int;\n{}", lines.concat())).1)
        };
        for forward in [false, true] {
            assert_eq!(chain(50, forward), 0, "forward: {forward}");
            assert!(chain(1_000, forward) > 0, "forward: {forward}");
        }
    }

    /// [`resolve`] over several files, one namespace each.
    fn resolve_files(srcs: &[&str]) -> (AliasTable, Diagnostics) {
        let mut map = SourceMap::new();
        let mut diags = Diagnostics::new();
        let mut resolver = AliasResolver::new();
        for (i, src) in srcs.iter().enumerate() {
            let file = map.add(format!("t{i}.nvs"), *src);
            let stmts = parse_file(map.file(file), &mut diags);
            assert!(!diags.has_errors(), "fixture failed to parse: {diags:?}");
            resolver.collect_aliases(&stmts, map.file(file));
        }
        let table = resolver.resolve(&mut diags);
        (table, diags)
    }

    fn is_atom(ty: &Type, expected: &TypeAtom) -> bool {
        matches!(&ty.kind, TypeKind::Atom(atom) if atom == expected)
    }

    #[test]
    fn a_scalar_alias_expands_to_the_scalar() {
        let (table, diags) = resolve("<?nvs\ntype UserId = uint;\n");
        assert!(!diags.has_errors(), "{diags:?}");
        let ty = table.get(&QName::parse("UserId")).unwrap();
        assert!(is_atom(ty, &TypeAtom::Uint));
    }

    #[test]
    fn an_alias_of_an_alias_expands_all_the_way_through() {
        let (table, diags) = resolve("<?nvs\ntype Inner = uint;\ntype Outer = array<Inner>;\n");
        assert!(!diags.has_errors(), "{diags:?}");
        let outer = table.get(&QName::parse("Outer")).unwrap();
        let TypeKind::Atom(TypeAtom::Array(Some(inner), None)) = &outer.kind else {
            panic!("expected array<...>, got {outer:?}");
        };
        assert!(is_atom(inner, &TypeAtom::Uint));
    }

    #[test]
    fn a_union_alias_substitutes_every_member() {
        let (table, diags) =
            resolve("<?nvs\ntype Id = uint;\ntype Score = float;\ntype IdOrScore = Id|Score;\n");
        assert!(!diags.has_errors(), "{diags:?}");
        let ty = table.get(&QName::parse("IdOrScore")).unwrap();
        let TypeKind::Union(members) = &ty.kind else {
            panic!("expected a union, got {ty:?}");
        };
        assert!(is_atom(&members[0], &TypeAtom::Uint));
        assert!(is_atom(&members[1], &TypeAtom::Float));
    }

    #[test]
    fn a_class_scoped_alias_is_keyed_by_its_owner_and_not_by_a_namespace_path() {
        let (table, diags) = resolve(
            "<?nvs\nnamespace Ns;\nclass Order { type Meta = decimal; }\ntype Meta = uint;\n",
        );
        assert!(!diags.has_errors(), "{diags:?}");
        let member = table
            .get_member(&QName::parse(r"Ns\Order"), "Meta")
            .expect("the owner-keyed entry");
        assert!(is_atom(member, &TypeAtom::Decimal));
        // The file-scope `Meta` in the same namespace is a different alias, and
        // the path that would collide with a class `Meta` names neither.
        assert!(is_atom(
            table.get(&QName::parse(r"Ns\Meta")).unwrap(),
            &TypeAtom::Uint
        ));
        assert!(table.get(&QName::parse(r"Ns\Order\Meta")).is_none());
    }

    #[test]
    fn every_body_that_takes_an_alias_gets_an_owner_keyed_entry() {
        let (table, diags) = resolve(
            "<?nvs\nclass Order { type Meta = decimal; }\n\
             interface Priced { type Meta = uint; }\n\
             enum Status { type Meta = float; Active }\n",
        );
        assert!(!diags.has_errors(), "{diags:?}");
        assert_eq!(table.len(), 3);
        for (owner, atom) in [
            ("Order", TypeAtom::Decimal),
            ("Priced", TypeAtom::Uint),
            ("Status", TypeAtom::Float),
        ] {
            let ty = table
                .get_member(&QName::parse(owner), "Meta")
                .unwrap_or_else(|| panic!("{owner} declares an alias"));
            assert!(is_atom(ty, &atom), "{owner}: {ty:?}");
        }
    }

    #[test]
    fn a_bare_name_in_a_body_means_the_owners_alias_before_the_namespaces() {
        let (table, diags) = resolve(
            "<?nvs\ntype Meta = uint;\n\
             class Order { type Meta = decimal; type Wrapped = array<Meta>; }\n\
             type Outer = array<Meta>;\n",
        );
        assert!(!diags.has_errors(), "{diags:?}");
        let wrapped = table.get_member(&QName::parse("Order"), "Wrapped").unwrap();
        let TypeKind::Atom(TypeAtom::Array(Some(inner), None)) = &wrapped.kind else {
            panic!("expected array<...>, got {wrapped:?}");
        };
        assert!(is_atom(inner, &TypeAtom::Decimal));
        // Outside the body the same spelling is the file-scope alias.
        let outer = table.get(&QName::parse("Outer")).unwrap();
        let TypeKind::Atom(TypeAtom::Array(Some(inner), None)) = &outer.kind else {
            panic!("expected array<...>, got {outer:?}");
        };
        assert!(is_atom(inner, &TypeAtom::Uint));
    }

    #[test]
    fn a_cycle_through_a_class_scoped_alias_is_refused() {
        // Both spellings of a member reference take part: `B` is the bare form
        // inside the owner, `Order::A` the qualified one.
        let (table, diags) =
            resolve("<?nvs\nclass Order { type A = array<B>; type B = array<Order::A>; }\n");
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_TYPE_ALIAS_CYCLE)),
            "{diags:?}"
        );
        for name in ["A", "B"] {
            let ty = table.get_member(&QName::parse("Order"), name).unwrap();
            assert!(is_atom(ty, &TypeAtom::Mixed), "{name}: {ty:?}");
        }
    }

    #[test]
    fn an_alias_sharing_a_name_with_a_constant_is_refused() {
        let (_, diags) =
            resolve("<?nvs\nclass Holder { public const int ID = 1; type ID = array<uint>; }\n");
        let duplicates: Vec<_> = diags
            .iter()
            .filter(|d| d.code == Some(code::E_DUPLICATE_DECLARATION))
            .collect();
        assert_eq!(duplicates.len(), 1, "{diags:?}");
    }

    #[test]
    fn an_alias_sharing_a_name_with_an_enum_case_is_refused() {
        let (_, diags) = resolve("<?nvs\nenum Colour: int { Red = 1, type Red = array<uint>; }\n");
        let duplicates: Vec<_> = diags
            .iter()
            .filter(|d| d.code == Some(code::E_DUPLICATE_DECLARATION))
            .collect();
        assert_eq!(duplicates.len(), 1, "{diags:?}");
    }

    #[test]
    fn an_alias_and_a_differently_named_constant_are_both_fine() {
        let (table, diags) =
            resolve("<?nvs\nclass Holder { public const int ID = 1; type Ids = array<uint>; }\n");
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(
            table.get_member(&QName::parse("Holder"), "Ids").is_some(),
            "the alias is still recorded"
        );
    }

    #[test]
    fn a_class_shaped_alias_leaves_the_class_name_untouched() {
        let (table, diags) = resolve("<?nvs\nclass Foo {}\ntype MaybeFoo = ?Foo;\n");
        assert!(!diags.has_errors(), "{diags:?}");
        let ty = table.get(&QName::parse("MaybeFoo")).unwrap();
        let TypeKind::Nullable(inner) = &ty.kind else {
            panic!("expected ?Foo, got {ty:?}");
        };
        assert!(matches!(&inner.kind, TypeKind::Atom(TypeAtom::Name(..))));
    }

    #[test]
    fn aliasing_a_single_bare_class_is_rejected() {
        let (_table, diags) = resolve("<?nvs\nclass Foo {}\ntype Id = Foo;\n");
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_TYPE_ALIAS_ALIASES_CLASS))
        );
    }

    /// The refusal is the declaration's, not the site's, so a member is held to
    /// it exactly as a file-scope alias is — `rule:types/alias-is-never-a-bare-class`
    /// has one form and a body does not get a second.
    #[test]
    fn a_class_scoped_alias_of_a_bare_class_is_refused() {
        let (_table, diags) =
            resolve("<?nvs\nclass Foo {}\nclass Order { type Id = Foo; type Ids = array<Foo>; }\n");
        assert_eq!(
            diags
                .iter()
                .filter(|d| d.code == Some(code::E_TYPE_ALIAS_ALIASES_CLASS))
                .count(),
            1,
            "the bare member is refused and the wrapped one is not: {diags:?}"
        );
    }

    #[test]
    fn aliasing_a_shape_around_a_class_is_accepted() {
        let (_table, diags) =
            resolve("<?nvs\nclass Foo {}\ntype MaybeFoo = ?Foo;\ntype Ids = array<Foo>;\n");
        assert!(
            !diags
                .iter()
                .any(|d| d.code == Some(code::E_TYPE_ALIAS_ALIASES_CLASS))
        );
    }

    /// An alias names no class, so one alias standing for another is no
    /// bare-class alias, at file scope or in a body.
    #[test]
    fn an_alias_of_another_alias_is_accepted() {
        let (table, diags) = resolve(
            "<?nvs\ntype Id = int|string;\ntype Key = Id;\nclass Order { type Ref = Key; }\n",
        );
        assert!(diags.is_empty(), "{diags:?}");
        let ty = table.get(&QName::parse("Key")).unwrap();
        assert!(matches!(ty.kind, TypeKind::Union(_)));
    }

    /// One cycle is one diagnostic: the members of a cycle name no class, so
    /// none of them is also refused as a bare-class alias.
    #[test]
    fn a_direct_two_alias_cycle_is_diagnosed() {
        let (_table, diags) = resolve("<?nvs\ntype A = B;\ntype B = A;\n");
        let codes: Vec<_> = diags.iter().map(|d| d.code).collect();
        assert_eq!(codes, [Some(code::E_TYPE_ALIAS_CYCLE)], "{diags:?}");
    }

    /// `rule:types/type-alias`: a shape alias whose field names the alias
    /// itself is a cycle, reported once at the alias.
    #[test]
    fn a_shape_alias_naming_itself_in_a_field_is_a_cycle() {
        let (table, diags) = resolve("<?nvs\ntype Node = {value: int, next: ?Node};\n");
        let codes: Vec<_> = diags.iter().map(|d| d.code).collect();
        assert_eq!(codes, [Some(code::E_TYPE_ALIAS_CYCLE)], "{diags:?}");
        let ty = table.get(&QName::parse("Node")).unwrap();
        assert!(is_atom(ty, &TypeAtom::Mixed));
    }

    /// An alias inside a shape field, a property key or a string's holes
    /// expands where it is written, as one inside `array<T>` does.
    #[test]
    fn an_alias_expands_inside_a_shape_field() {
        let (table, diags) =
            resolve("<?nvs\ntype Id = int|string;\ntype Row = {id: Id, ids: array<Id>};\n");
        assert!(diags.is_empty(), "{diags:?}");
        let ty = table.get(&QName::parse("Row")).unwrap();
        let TypeKind::Atom(TypeAtom::Shape(fields)) = &ty.kind else {
            panic!("a shape: {ty:?}");
        };
        assert!(matches!(fields[0].ty.kind, TypeKind::Union(_)));
    }

    #[test]
    fn a_self_referential_alias_is_a_cycle_of_one() {
        let (_table, diags) = resolve("<?nvs\ntype Loop = array<Loop>;\n");
        assert!(
            diags
                .iter()
                .any(|d| d.code == Some(code::E_TYPE_ALIAS_CYCLE))
        );
    }

    #[test]
    fn a_cycle_still_produces_an_entry_that_expands_to_mixed() {
        let (table, _diags) = resolve("<?nvs\ntype A = B;\ntype B = A;\n");
        let ty = table.get(&QName::parse("A")).unwrap();
        assert!(is_atom(ty, &TypeAtom::Mixed));
    }

    #[test]
    fn an_unrelated_alias_still_resolves_when_another_one_cycles() {
        let (table, diags) = resolve("<?nvs\ntype A = B;\ntype B = A;\ntype Fine = uint;\n");
        assert_eq!(
            diags
                .iter()
                .filter(|d| d.code == Some(code::E_TYPE_ALIAS_CYCLE))
                .count(),
            1,
            "one cycle, one diagnostic: {diags:?}"
        );
        let ty = table.get(&QName::parse("Fine")).unwrap();
        assert!(is_atom(ty, &TypeAtom::Uint));
    }

    #[test]
    fn a_use_import_resolves_an_unqualified_alias_reference() {
        let (table, diags) = resolve_files(&[
            "<?nvs\nnamespace App;\ntype Id = uint;\n",
            "<?nvs\nnamespace App\\Http;\nuse App\\Id;\ntype Row = array<Id>;\n",
        ]);
        assert!(!diags.has_errors(), "{diags:?}");
        let row = table.get(&QName::parse("App\\Http\\Row")).unwrap();
        let TypeKind::Atom(TypeAtom::Array(Some(inner), None)) = &row.kind else {
            panic!("expected array<...>, got {row:?}");
        };
        assert!(is_atom(inner, &TypeAtom::Uint));
    }

    /// A lookup of an alias records each alias its expansion passed through,
    /// at any depth and in another file, and each name it found no alias
    /// under, so a check that used `Money` is checked again when `Price`
    /// changes or an alias `Base` is declared.
    #[test]
    fn a_lookup_records_every_name_its_expansion_asked_for() {
        let (table, diags) = resolve_files(&[
            "<?nvs\nnamespace Shop;\ntype Cents = int;\ntype Price = Cents|float;\n",
            "<?nvs\nnamespace Shop;\ntype Money = array<Price|Base>;\n",
        ]);
        assert!(!diags.has_errors(), "{diags:?}");
        let module = crate::Module {
            aliases: table,
            ..crate::Module::default()
        };
        crate::uses::start_recording(&module, [(crate::uses::Table::Signatures, 1)]);
        assert!(module.aliases.get_text("Shop\\Money").is_some());
        let uses = crate::uses::stop_recording(1).expect("this thread records");
        assert_eq!(
            uses.used_sorted(),
            ["Shop\\Base", "Shop\\Cents", "Shop\\Money", "Shop\\Price"]
        );
    }
}
