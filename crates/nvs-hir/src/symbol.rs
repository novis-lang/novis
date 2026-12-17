//! The symbol table: one entry per declared class/interface/enum/type alias,
//! keyed by its fully-qualified [`QName`].
//!
//! A class a loaded extension declares has no source text, so it has no
//! [`Symbol`] and no span: [`SymbolTable::declare_extension`] records its name
//! apart, and [`SymbolTable::contains`] answers for both. Every resolver that
//! asks "is this name declared" then reads an extension class as declared,
//! with no extension branch of its own, and every reader that needs a span —
//! a duplicate's secondary label, the editor's go-to-definition — finds none
//! to misuse.

use std::collections::hash_map::Entry;

use nvs_diagnostics::{SourceId, Span};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::qname::QName;
use crate::uses::{Table, Uses, record_read};

/// What kind of declaration a [`Symbol`] names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SymbolKind {
    /// A `class` declaration.
    Class,
    /// An `interface` declaration.
    Interface,
    /// An `enum` declaration (`rule:enums/closed-integer-type`).
    Enum,
    /// A `type Name = TypeExpr;` declaration
    /// (`rule:types/type-alias`).
    TypeAlias,
    /// An `attribute Name on … { … }` declaration at file or namespace
    /// scope (`rule:attributes/an-attribute-is-declared-with-its-sites`). It
    /// is a name of its own kind, not a type: only `#[`, a retrieval's type
    /// argument and a `Core\Program::classes` `withAttribute` value name it.
    Attribute,
    /// An `extend T as Name { … }` block
    /// (`rule:classes/an-extend-block-adds-members-to-a-type`). It is a name of
    /// its own kind, not a type: only a `use` line names it, and no value has
    /// it as its type.
    Extend,
}

impl SymbolKind {
    /// A lower-case noun for this kind, for diagnostic messages.
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::Class => "a class",
            Self::Interface => "an interface",
            Self::Enum => "an enum",
            Self::TypeAlias => "a type alias",
            Self::Attribute => "an attribute",
            Self::Extend => "an `extend` block",
        }
    }
}

/// A class a loaded extension declares, as name resolution sees it: its name
/// and the names of its members. `nvs_types::ext_lib` builds one from each
/// manifest of the loaded set, and its types are that module's business.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionClass {
    /// The class's fully-qualified name.
    pub name: QName,
    /// Its `static` methods.
    pub methods: Vec<String>,
    /// Its `const` members.
    pub consts: Vec<String>,
    /// The Novis source the extension carries, on the manifest's class alone:
    /// each file's path under the extension's namespace, the class's name
    /// minus its last segment, and its text. The graph walk resolves a name
    /// under that namespace to the file its path gives it before it probes
    /// any `autoload` root (`rule:packaging/an-extension-package-carries-two-payloads`).
    pub source: Vec<ExtensionFile>,
    /// The built-in component that declares it, or `None` for an `[[extension]]` entry's class.
    /// A lookup of the class, and of any name under its namespace, records that component for
    /// observed selection (`nvs_footprint::component`).
    pub component: Option<String>,
}

/// One source file an extension carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionFile {
    /// The path under the extension's namespace, `/`-separated, ending in `.nvs`.
    pub path: String,
    /// The file's contents, shared with the manifest it came from.
    pub text: std::sync::Arc<str>,
}

/// One declared class, interface, trait, enum or `type` alias.
#[derive(Clone, Debug)]
pub struct Symbol {
    /// What was declared.
    pub kind: SymbolKind,
    /// Its fully-qualified name.
    pub qname: QName,
    /// Where the declared name itself (not the whole declaration) was
    /// written — the span a duplicate-declaration diagnostic points at.
    pub decl_span: Span,
}

/// Every type-level declaration collected from one compilation, keyed by its
/// fully-qualified name.
///
/// Keying is case-sensitive, matching [`QName`]'s own decided behaviour
/// (`rule:classes/names-resolve-case-sensitively`) — see its
/// docs.
#[derive(Debug, Default)]
pub struct SymbolTable {
    by_name: FxHashMap<QName, Symbol>,
    /// The classes the loaded extension set declares, which have no source, each with the
    /// built-in component that declares it.
    extensions: FxHashMap<String, Option<String>>,
    /// Every name a `use` imports that resolves to nothing, already reported as
    /// `E_UNRESOLVED_IMPORT` at its `use` line. Costs one string per such import,
    /// per check run.
    unresolved_imports: FxHashSet<String>,
    /// Each enum an `extend` block declares, under its key on the extended type,
    /// with the block that declares it. A file names it only through a block it
    /// uses ([`crate::resolve::added_enum_hidden`]). One entry per such enum,
    /// per check run.
    added: FxHashMap<String, QName>,
}

/// Every public read of the table that answers about a declaration records
/// it while a file's walk records reads of this table
/// ([`crate::uses::record_read`]): a lookup of one name records that
/// declaration's header, or its absence, and a view of every entry records
/// every class. A `Core` name is not recorded, because the binary fixes it.
/// **Cost:** one thread-local read and one compare per read.
///
/// A [`Symbol::decl_span`] is in no recorded row, because a row leaves out
/// every span. A file's walk that keeps a position in another file in its
/// diagnostics records that file's text once the walk ends
/// ([`Self::named_in`], [`crate::Uses::text_of`]), so no checker records it.
impl SymbolTable {
    /// An empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a read of `qname`'s header, unless it is a `Core` name.
    fn record_class(&self, qname: &QName) {
        record_read(Table::Symbols, self, |uses| {
            if !qname.is_core() {
                uses.class(qname);
            }
        });
    }

    /// Records a read of the declaration `name` that `found` is, or of its
    /// absence, unless it is a `Core` name.
    fn record_text(&self, name: &str, found: Option<&Symbol>) {
        record_read(Table::Symbols, self, |uses| {
            if !QName::text_is_core(name) {
                match found {
                    Some(symbol) => uses.class(&symbol.qname),
                    None => uses.class_text(name),
                }
            }
        });
    }

    /// Records a read of every declaration.
    fn record_every_class(&self) {
        record_read(Table::Symbols, self, Uses::every_class);
    }

    /// Registers a declaration.
    ///
    /// If `symbol.qname` was already taken, the table is left unchanged (the
    /// first declaration always wins) and the earlier [`Symbol`] is returned
    /// so the caller can report `E_DUPLICATE_DECLARATION` naming it.
    pub fn declare(&mut self, symbol: Symbol) -> Option<&Symbol> {
        match self.by_name.entry(symbol.qname.clone()) {
            Entry::Occupied(entry) => Some(entry.into_mut()),
            Entry::Vacant(entry) => {
                entry.insert(symbol);
                None
            }
        }
    }

    /// Looks up a declaration by its fully-qualified name.
    #[must_use]
    pub fn get(&self, qname: &QName) -> Option<&Symbol> {
        self.record_class(qname);
        self.by_name.get(qname.as_str())
    }

    /// Looks up a declaration by the text of its fully-qualified name, so a
    /// caller that has only the text builds no name to ask.
    #[must_use]
    pub fn get_text(&self, name: &str) -> Option<&Symbol> {
        let found = self.by_name.get(name);
        self.record_text(name, found);
        found
    }

    /// The name written as `text`: the declaration's own name where one is declared, so a
    /// clone of it allocates nothing, and a name parsed from `text` otherwise.
    ///
    /// It records no read: the name has the same text either way, and only
    /// where its text is kept depends on the table.
    #[must_use]
    pub fn name_of(&self, text: &str) -> QName {
        self.by_name
            .get(text)
            .map_or_else(|| QName::parse(text), |symbol| symbol.qname.clone())
    }

    /// [`QName::join`] of `namespace` and `short_name`: the declaration's own name where
    /// one is declared, so it allocates nothing, and a new name otherwise.
    #[must_use]
    pub fn joined_name(&self, namespace: &[String], short_name: &str) -> QName {
        Self::declared_name(Some(self), namespace, short_name)
    }

    /// [`Self::joined_name`] where a pass may have no table: with `None` the
    /// name is built, as [`QName::join`] builds it. It records no read, as
    /// [`Self::name_of`] records none.
    #[must_use]
    pub fn declared_name(symbols: Option<&Self>, namespace: &[String], short_name: &str) -> QName {
        let Some(symbols) = symbols else {
            return QName::join(namespace, short_name);
        };
        let parts = namespace
            .iter()
            .flat_map(|segment| [segment.as_str(), "\\"])
            .chain([short_name]);
        crate::qname::with_joined(parts, |text| {
            symbols.by_name.get(text).map(|symbol| symbol.qname.clone())
        })
        .unwrap_or_else(|| QName::join(namespace, short_name))
    }

    /// Records a class a loaded extension declares. Declared before any source
    /// file is collected, so a source declaration of the same name is the one
    /// refused ([`Self::is_extension`]). `component` is the built-in component
    /// that declares it, if one does.
    pub fn declare_extension(&mut self, qname: &QName, component: Option<&str>) {
        self.extensions
            .insert(qname.to_string(), component.map(str::to_owned));
    }

    /// Whether a loaded extension declares `qname`. A class a built-in
    /// component declares is a use of that component. It records no read:
    /// the loaded extension set is part of every file's key, so a change to
    /// it checks every file again.
    #[must_use]
    pub fn is_extension(&self, qname: &QName) -> bool {
        self.extension(qname.as_str())
    }

    /// [`Self::is_extension`] for the text of a fully-qualified name.
    #[must_use]
    pub fn is_extension_text(&self, name: &str) -> bool {
        self.extension(name)
    }

    /// Whether a declaration exists under this fully-qualified name, in source
    /// or in a loaded extension. It records a read of the name's header.
    #[must_use]
    pub fn contains(&self, qname: &QName) -> bool {
        self.record_class(qname);
        let name = qname.as_str();
        self.by_name.contains_key(name) || self.extension(name)
    }

    /// Whether a loaded extension declares `name`, recording the built-in
    /// component that declares it.
    fn extension(&self, name: &str) -> bool {
        let Some(component) = self.extensions.get(name) else {
            return false;
        };
        if let Some(component) = component {
            nvs_footprint::component(component);
        }
        true
    }

    /// Records that a `use` imports `qname` and that `qname` resolves to
    /// nothing. The caller has reported `E_UNRESOLVED_IMPORT` for it.
    pub fn note_unresolved_import(&mut self, qname: &QName) {
        self.unresolved_imports.insert(qname.to_string());
    }

    /// Whether a `use` imports `qname` and was reported for resolving to
    /// nothing ([`Self::note_unresolved_import`]). A walk asks it of a short
    /// name its own file's `use` line imports, so the line is in the file's
    /// text, and whether `qname` resolves is the read it records.
    #[must_use]
    pub fn is_unresolved_import(&self, qname: &QName) -> bool {
        self.record_class(qname);
        self.unresolved_imports.contains(qname.as_str())
    }

    /// Records that the `extend` block `block` declares the enum `key`.
    pub fn note_added(&mut self, key: &QName, block: &QName) {
        self.added.insert(key.to_string(), block.clone());
    }

    /// The `extend` block that declares the enum `key`, if a block does. It
    /// records a read of `key` and of the block's header.
    #[must_use]
    pub fn added_by(&self, key: &QName) -> Option<&QName> {
        let block = self.added.get(key.as_str());
        self.record_class(key);
        if let Some(block) = block {
            self.record_class(block);
        }
        block
    }

    /// Every declared symbol, in no particular order.
    pub fn iter(&self) -> impl Iterator<Item = &Symbol> {
        self.record_every_class();
        self.by_name.values()
    }

    /// Every declaration written in `file`, in no fixed order. A kept
    /// resolution reads it to splice a file's spans ([`crate::KeptWalk`]),
    /// where nothing records. It records a read of every class, because which
    /// classes a file declares is a question about every class.
    pub(crate) fn declared_in(&self, file: SourceId) -> impl Iterator<Item = &Symbol> {
        self.record_every_class();
        self.written_in(file)
    }

    /// [`Self::declared_in`], recording nothing.
    fn written_in(&self, file: SourceId) -> impl Iterator<Item = &Symbol> {
        self.by_name
            .values()
            .filter(move |symbol| symbol.decl_span.file == file)
    }

    /// The least name of the declarations written in `file`, or `None` for a
    /// file that declares none. A read of `Owner::~` for it reads the file's
    /// whole text ([`crate::Uses::text_of`]). It records no read: the caller
    /// records that one. **Cost:** one pass over the table, made only for a
    /// file another file's diagnostics point into.
    #[must_use]
    pub fn named_in(&self, file: SourceId) -> Option<&QName> {
        self.written_in(file)
            .map(|symbol| &symbol.qname)
            .min_by(|a, b| a.as_str().cmp(b.as_str()))
    }

    /// Moves the declaration `qname` to `span`, a span in the same file. The
    /// name and its kind stay. A name nothing declares is left alone.
    pub(crate) fn set_decl_span(&mut self, qname: &QName, span: Span) {
        if let Some(symbol) = self.by_name.get_mut(qname.as_str()) {
            symbol.decl_span = span;
        }
    }

    /// How many symbols are declared.
    #[must_use]
    pub fn len(&self) -> usize {
        self.record_every_class();
        self.by_name.len()
    }

    /// Whether nothing has been declared.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.record_every_class();
        self.by_name.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use nvs_diagnostics::SourceMap;

    use super::*;

    fn sym(name: &str, kind: SymbolKind) -> Symbol {
        let mut map = SourceMap::new();
        let file = map.add("t.nvs", "x");
        Symbol {
            kind,
            qname: QName::parse(name),
            decl_span: Span::new(file, 0, 1),
        }
    }

    #[test]
    fn a_fresh_declaration_is_accepted() {
        let mut table = SymbolTable::new();
        assert!(table.declare(sym("Foo", SymbolKind::Class)).is_none());
        assert_eq!(table.len(), 1);
        assert!(table.contains(&QName::parse("Foo")));
    }

    #[test]
    fn a_second_declaration_of_the_same_name_is_rejected_and_the_first_kept() {
        let mut table = SymbolTable::new();
        table.declare(sym("Foo", SymbolKind::Class));
        let existing = table
            .declare(sym("Foo", SymbolKind::Interface))
            .expect("duplicate should be reported");
        assert_eq!(existing.kind, SymbolKind::Class, "first declaration wins");
        assert_eq!(table.len(), 1);
        assert_eq!(
            table.get(&QName::parse("Foo")).unwrap().kind,
            SymbolKind::Class
        );
    }

    #[test]
    fn different_namespaces_do_not_collide() {
        let mut table = SymbolTable::new();
        table.declare(sym("App\\User", SymbolKind::Class));
        assert!(
            table
                .declare(sym("Admin\\User", SymbolKind::Class))
                .is_none()
        );
        assert_eq!(table.len(), 2);
    }
}
