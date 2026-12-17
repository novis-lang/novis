//! One workspace symbol index, built in one place.
//!
//! `rule:ide/five-features-are-one-reference-index` is this module's whole
//! specification: find-references, occurrence highlight, CodeLens, type
//! hierarchy and unused-member dimming are **five queries against one index**,
//! and none of them gets a walk of its own. What is here is the index, its one
//! construction site and its invalidation; the readers live in their own
//! modules and read it rather than building a second one.
//!
//! # Decision: a symbol is a string, and this module owns the spelling
//!
//! A reader asks about a *name*, and the three things a name can be here are a
//! type, a method and a property. They are spelled `App\User`,
//! `App\User::greet` and `App\User::$name` — the fully-qualified name the
//! checker resolved, then the member as its own source writes it, `$` sigil
//! included for a property because that is what tells it from a method of the
//! same name (`class C { public int $x; public function x(): int … }` is legal).
//! A member an `extend` block adds is spelled after the block, `Shop\BusinessDays::isBusinessDay`,
//! because the checker records a call of it on the block and the declaration
//! is in the block's body (`rule:classes/an-extend-block-adds-members-to-a-type`).
//! A field of an `attribute` declaration is `App\Job::queue`, after the
//! declaration's own name, which is `App\Storable::Index` for one a body owns.
//! A field's declaration is its name in the body, and each key a payload writes
//! for it is a use. A read of the field on a retrieval's result is not a use:
//! the checker types that read against the declaration's fields, which are a
//! shape, and records no link back to the declaration.
//!
//! A string rather than an id because both sides of the index are read *back*
//! from the checker: `crate::definition::target_in` is what turns one
//! recorded expression into the name it resolved to, and it is the same
//! function `definition` and `hover` already answer a cursor with. An id would
//! need a table mapping it to that resolution, which is the same string keyed
//! twice.
//!
//! # Decision: one entry per file, produced by whichever analysis reached it
//!
//! One analysis is one *entry point* and reads a whole `require`/`autoload`
//! graph ([`crate::analyse`]), so a file in three graphs would be indexed three
//! times over. It is indexed once: the first analysis to reach a file owns its
//! entry, and every later one skips it. The order the tree is walked in is the
//! sorted path order the tree selection returns, except that a program that
//! lends its `autoload` map takes its turn before the first file it lends to
//! ([`SymbolIndex::turn_of`]). So which analysis that is depends on the tree
//! alone, never on a hash map's iteration, and a program's one resolution
//! indexes the class files under its roots.
//!
//! # Decision: invalidation follows the read edge, not the `require` edge
//!
//! An entry point records **every file its analysis read**, which is
//! `nvs_lsp::Analysed::files` — the same set [`crate::Documents::record_graph`]
//! keeps for republishing — once, and each file it indexed names that entry
//! point. A `didChange` therefore re-indexes the file that changed and every
//! file whose entry was produced by an analysis that read it, and nothing
//! else, which is what [`SymbolIndex::refresh`] does and what `tests/index.rs`
//! pins. Following the `require` edge instead would need a second graph, kept
//! by hand, that says the same thing.
//!
//! # Decision: only the open documents are analysed before an answer
//!
//! A keystroke re-analyses the open documents among the readers at once,
//! because those are published and a cursor stands in them. Every other reader
//! waits in [`SymbolIndex::pending`], and the server's workers analyse them
//! while it answers ([`SymbolIndex::advance`], [`crate::workers`]). Each
//! result is filed on the server's thread in entry path order, making the
//! serial loop's decision at each entry's turn, so the index is the one
//! [`SymbolIndex::settle_one`] builds alone. The first build is the same
//! queue. So a completion or a hover waits for one analysis of its own
//! document, never for the tree. Its files stay indexed while it waits: their text did not
//! change, so only what a use in them resolved to can be behind. A reader that
//! lists uses across files, such as references, rename and the hierarchies,
//! first settles only the waiting entries whose files use the name it is about
//! ([`SymbolIndex::settle_names`]).
//!
//! An entry is analysed only when it would index a file nobody indexed yet, or
//! re-index files it owns. A library that many programs autoload is one graph
//! that every program and every test reaches, so this skips most of the tree.
//!
//! # Decision: the scope selects the tree, and never the construction site
//!
//! `rule:ide/check-scope-defaults-to-the-workspace` makes `nvs.check.scope` a
//! property of the *query*, and here that is literal: [`CheckScope`] is read by
//! the tree selection, which answers which files are entry points, and by
//! nothing else. The one construction site never sees it at all, so a
//! workspace pass and an open-documents pass produce byte-identical entries for
//! a file they both reach.
//!
//! # Decision: an occurrence is keyed on a name the entry proves, not on the
//! text in front of it
//!
//! `Status::Draft` and `Cart::LIMIT` each write two names against one recorded
//! resolution. The occurrence is the case or the constant, at its own name,
//! because that is what the checker resolved. The qualifier is recorded as a
//! second occurrence only where the entry *proves* what it says — an enum case,
//! since no enum extends another ([`case_qualifier`]) — and never for a class
//! constant, whose entry carries the class that declares it and so cannot say
//! whether `Cart::LIMIT` wrote `Cart` or the `Limits` it inherits from. That
//! keeps a reference list a list of sites that resolved to the symbol asked
//! about rather than a text search for its name.
//!
//! # What it costs
//!
//! An edit re-analyses the open entries whose graph read the changed file
//! before the next answer, and every other such entry when the server is idle.
//! The whole is linear in the readers per edit, and the part a cursor waits for
//! is linear in the open documents. The queue spends one path per waiting
//! entry. Each resolved doc comment tag argument keeps one name and one site,
//! or one path and one site for a file target ([`Mention`], [`Linked`]), for
//! as long as its file is indexed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use lsp_types::Uri;
use nvs_config::cache::{Digest, content_hash};
use nvs_diagnostics::{BytePos, Diagnostics, PositionEncoding, SourceFile, Span, canonical_key};
use nvs_hir::autoload::{Feature, Features, sole_declaration};
use nvs_hir::{Loaded, QName, SymbolKind};
use nvs_syntax::ast::{
    ClassMember, ClassMemberKind, EnumCase, Modifier, NamespaceDecl, Stmt, StmtKind, Type,
    TypeAtom, TypeKind,
};
use nvs_syntax::{Lexer, Token, TokenKind, walk};
use nvs_types::ExprInfo;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::definition::{
    FileScope, Target, attribute_uses, body_of, covers, named_at, paired, supertype_names,
    target_in, text_of, written_types_in,
};
use crate::disk_index::{self, Input, Stamp};
use crate::document::{Analysed, Documents, Entry, Reads, Resolution, Work, analyse_through};
use crate::graph::Carried;
use crate::session::Session;

/// The three visibility levels a [`Declaration`] carries.
///
/// Re-exported rather than restated: `nvs_syntax` is where `private` is spelled
/// once, and a second enum here would be a second answer to what a modifier
/// means.
pub use nvs_syntax::ast::Visibility;

/// Which files the index is built over — the `nvs.check.scope` setting
/// `rule:ide/check-scope-defaults-to-the-workspace` freezes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CheckScope {
    /// The open documents and the graphs they resolve, and nothing else under
    /// the workspace root. The setting for a tree too large to read in full.
    Open,
    /// Every `.nvs` file under the workspace root as well.
    ///
    /// The default, because a name is completed, found and counted out of what
    /// the index holds, and an index of the open documents alone offers a
    /// developer only the classes they already have in front of them. It is
    /// the expensive setting: the tree is walked once per build and a
    /// repository nobody has opened a file in is still read in full. What that
    /// spends is one declaration and occurrence list per file under the root,
    /// held for the life of the session.
    #[default]
    Workspace,
}

/// What a declaration declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeclKind {
    /// A `class`.
    Class,
    /// An `interface`.
    Interface,
    /// An `enum`.
    Enum,
    /// A `type Name = TypeExpr;` alias.
    TypeAlias,
    /// An `attribute Name on … { … }` declaration.
    Attribute,
    /// An `extend T as Name { … }` block.
    Extend,
    /// A method of one of the above.
    Method,
    /// A property of one of the above.
    Property,
    /// A class constant.
    Const,
    /// One `case` of an enum.
    EnumCase,
    /// One field of an `attribute` declaration, spelled `Name::field`.
    Field,
}

impl DeclKind {
    /// The kind for a type-level declaration `nvs_hir` collected.
    #[must_use]
    pub const fn of_symbol(kind: SymbolKind) -> Self {
        match kind {
            SymbolKind::Class => Self::Class,
            SymbolKind::Interface => Self::Interface,
            SymbolKind::Enum => Self::Enum,
            SymbolKind::TypeAlias => Self::TypeAlias,
            SymbolKind::Attribute => Self::Attribute,
            SymbolKind::Extend => Self::Extend,
        }
    }

    /// Whether this kind declares a type-level name, which a namespace holds
    /// and a member does not: the six above [`DeclKind::Method`].
    #[must_use]
    pub const fn is_type(self) -> bool {
        matches!(
            self,
            Self::Class
                | Self::Interface
                | Self::Enum
                | Self::TypeAlias
                | Self::Attribute
                | Self::Extend
        )
    }

    /// A lower-case noun for this kind, on `nvs_hir::SymbolKind::describe`'s
    /// terms.
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::Class => "a class",
            Self::Interface => "an interface",
            Self::Enum => "an enum",
            Self::TypeAlias => "a type alias",
            Self::Attribute => "an attribute",
            Self::Extend => "an `extend` block",
            Self::Method => "a method",
            Self::Property => "a property",
            Self::Const => "a constant",
            Self::EnumCase => "an enum case",
            Self::Field => "a field",
        }
    }
}

/// Where something was written: a file, and the bytes of the name itself.
///
/// A [`nvs_diagnostics::Span`] cannot be kept here. Its `file` is a
/// `SourceId` into the [`nvs_diagnostics::SourceMap`] of one analysis, and
/// every analysis builds its own — so an id outlives the map it means anything
/// in. The path outlives every analysis, which is what an index is for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Site {
    /// The file, under `nvs_diagnostics::canonical_key` — the same key
    /// [`crate::Documents`] holds a graph under, so the two agree about what
    /// "the same file" means. Every site of one file's record shares one
    /// copy, as every site the index file reads back shares its path table's.
    /// That is one allocation per file in place of one per use: about 76 KB
    /// and 1,000 allocations a part of 128 files on `large_program`.
    pub path: Arc<Path>,
    /// First byte of the name.
    pub start: BytePos,
    /// One past its last byte.
    pub end: BytePos,
}

/// One name a file declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    /// The name, spelled the way the module doc's first decision spells it.
    /// A type's is its `QName`'s own string, and the postings share it.
    pub symbol: Arc<str>,
    /// What it declares.
    pub kind: DeclKind,
    /// Where the declared name itself was written — never the whole
    /// declaration, which is what an editor puts a caret on.
    pub site: Site,
    /// The visibility it was written with — `Public` where none was written,
    /// and for everything that is not a class member.
    ///
    /// Unused-member dimming is the only reader
    /// (`rule:ide/five-features-are-one-reference-index`). A public member with
    /// no occurrence in the index is a member *this workspace* does not use,
    /// which is not the same claim and is not one an index of Novis files can
    /// make; a private one with none is unreachable from anywhere by
    /// construction, which is why the tag is only correct there.
    pub visibility: Visibility,
    /// What it directly `extends` or `implements`, spelled as
    /// [`Self::symbol`] is, and empty for everything that is not a class or an
    /// interface.
    ///
    /// The direct edge and never the ancestors: a type hierarchy is expanded a
    /// level at a time by the client asking again
    /// (`rule:ide/five-features-are-one-reference-index`), so an index that
    /// flattened the chain would answer the question nobody asked and lose the
    /// one that was.
    ///
    /// `extends` and `implements` share the field because every reader of it
    /// wants the same "what is above this" step, which is the reason
    /// [`nvs_hir::ClassLinks`] keeps a class's superclass and an interface's
    /// extended interfaces in one field too.
    pub supertypes: Vec<String>,
    /// What a `class` says about `new`, and `None` for everything that is not
    /// a class.
    ///
    /// Completion after `new` is the only reader: it offers the names a
    /// program may construct, and puts the cursor between the parentheses
    /// only where there is an argument to write.
    pub construction: Option<Construction>,
    /// The parameters a method declares, in order, and empty for everything
    /// that is not a method.
    ///
    /// The completion files are the only reader
    /// (`rule:ide/completion-files-offer-values-at-named-parameters`): an
    /// attachment to a parameter the method does not have, or to one that
    /// takes no string, is reported on the file that wrote it.
    pub parameters: Vec<Parameter>,
    /// The routes whose handler this method is, each as its verb in capitals
    /// and its path as written (`GET /users/{id}`), and empty for everything
    /// that is not a route handler.
    ///
    /// Read off the route table of the analysis that indexed the file, which
    /// is the table the server answers with. [`crate::reach`] is the reader.
    pub routes: Vec<String>,
    /// Whether this is a `#[Test]` method, read off the checker's own test
    /// table. [`crate::reach`] is the reader.
    pub test: bool,
    /// What a program does with this method because of its attributes:
    /// `routes` for `#[Core\Route]`, `commands` for `#[Core\Command]` and
    /// `tests` for `#[Core\Test]`, read off the attribute names the checker
    /// resolved. Empty for everything else. Unlike [`Self::routes`] and
    /// [`Self::test`], it does not depend on the features of the method's
    /// folder, so the lens of `crate::server` can say that no program serves
    /// or runs a method. One byte per declaration.
    pub serves: Features,
    /// Whether an attribute is written on the declaration. A `Core`
    /// attribute such as `#[Command]` or `#[Fixture]` makes the runtime call
    /// it with no use in the source, so [`SymbolIndex::unused`] counts any
    /// attributed declaration as used.
    pub attributed: bool,
    /// The bytes of the whole method, its attributes and its body included,
    /// and `None` for everything that is not a method.
    ///
    /// The "used by" lens is the only reader: a test counts when a coverage
    /// report saw it reach a line inside these bytes
    /// ([`crate::reports::Reports`]).
    pub extent: Option<(BytePos, BytePos)>,
}

/// One parameter of a method, as a completion file names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parameter {
    /// Its name, without the `$`.
    pub name: String,
    /// Whether a string argument can reach it. False only where the declared
    /// type says so from its own text: a named type may be an alias of a
    /// string, and the type is not resolved here, so it counts as one.
    pub takes_a_string: bool,
}

/// The two things a class declaration says about `new` on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Construction {
    /// Whether the class is `abstract`, which `new` does not compile on. Its
    /// constructor is still the one a subclass without its own inherits.
    pub is_abstract: bool,
    /// How many parameters its own `constructor` declares, and `None` for a
    /// class that declares none and takes whatever its superclass takes.
    pub parameters: Option<usize>,
}

/// One place a declared name was used, with what it resolved to.
///
/// The span is the **node's**, not the name's: a member name is a property of
/// the access that writes it rather than a node of its own
/// (`nvs_syntax::walk`'s decision), so `$u->name` reports the whole access.
/// Narrowing that is a node per member name and is that module's to give.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Occurrence {
    /// The name this use resolved to. A type's name shares the resolved
    /// `QName`'s text, and every other name is copied once per file
    /// ([`Spelled`]), so a name used many times in one file is one string.
    pub symbol: Arc<str>,
    /// Where it was written.
    pub site: Site,
    /// The method whose body this use is written in, spelled as its
    /// [`Declaration::symbol`] is, and `None` for a use outside every method
    /// body: top-level code, a property's default, a class constant.
    ///
    /// An occurrence that resolved to a method is therefore one edge of the
    /// call graph, from this method to that one
    /// (`rule:ide/used-by-counts-the-routes-and-tests-that-reach-a-method`).
    /// A closure's body belongs to the method that writes it. A method taken
    /// as a callable value is `None` here, because it calls nothing where it
    /// is written; [`SymbolIndex::taken_as_value`] names its taker instead,
    /// and reach follows it with the calls of a callable value. Every use
    /// in one method body shares one copy of the name.
    pub caller: Option<Arc<str>>,
}

impl Occurrence {
    /// The argument count of an entry of [`SymbolIndex::calls_a_value`], and
    /// `None` where the value may take any count.
    #[must_use]
    pub fn value_call_arity(&self) -> Option<usize> {
        self.symbol.strip_prefix(VALUE_CALL)?.parse().ok()
    }
}

/// One `use` import a file writes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Import {
    /// The name it imports, fully qualified.
    pub symbol: String,
    /// Where its path was written.
    pub site: Site,
}

/// One doc comment tag argument that names a declaration: a `@see` class or
/// member target, the class half of a `@see Class::member`, or an `@throws`
/// name.
///
/// Apart from [`Occurrence`] because a doc comment points at a name and uses
/// nothing: *Find References*, highlight and rename read it, and the CodeLens
/// count and unused-member dimming do not
/// (`rule:ide/five-features-are-one-reference-index`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mention {
    /// The name it resolved to, spelled as [`Declaration::symbol`] is.
    pub symbol: String,
    /// The bytes of the name a rename changes: a member's own name, `$`
    /// included for a property, or the whole written class name.
    pub site: Site,
}

/// One doc comment tag argument that names a file: a `@see` file target or an
/// `@example` path.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Linked {
    /// The file it names, under `nvs_diagnostics::canonical_key`.
    pub target: PathBuf,
    /// The bytes of the written path, without a `#` anchor, which a moved
    /// file rewrites.
    pub site: Site,
}

/// The first error the analysis that indexed a file reported in it, by its
/// start. `nvs code` names it beside the file in its warning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstError {
    /// The error's code, such as `E0405`, where it has one.
    pub code: Option<String>,
    /// Where it starts, as a byte offset into the text the analysis read.
    pub start: BytePos,
    /// Its message, on one line: each line break is written as a space.
    pub message: String,
}

impl FirstError {
    /// The first error of `diag`, which starts at `start`.
    pub(crate) fn of(diag: &nvs_diagnostics::Diagnostic, start: BytePos) -> Self {
        Self {
            code: diag.code.map(|code| code.as_str().to_owned()),
            start,
            message: one_line(&diag.message),
        }
    }
}

/// `message` with each line break written as a space, as a warning line and
/// the index file keep it.
pub(crate) fn one_line(message: &str) -> String {
    message.replace("\r\n", " ").replace(['\n', '\r'], " ")
}

/// One end of a declared name, as the wire counts it in each encoding the
/// server can negotiate: the 0-based line, then the column in UTF-8 bytes,
/// UTF-16 code units and `char`s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NamePlace {
    /// The 0-based line.
    pub line: u32,
    /// The column in UTF-8 bytes.
    pub utf8: u32,
    /// The column in UTF-16 code units.
    pub utf16: u32,
    /// The column in `char`s.
    pub utf32: u32,
}

impl NamePlace {
    /// Where `offset` is in `file`, in every encoding.
    fn of(file: &SourceFile, offset: BytePos) -> Self {
        let narrow = |units: usize| u32::try_from(units).unwrap_or(u32::MAX);
        let column = |encoding| narrow(file.line_col_in(offset, encoding).1);
        Self {
            line: narrow(file.line_col_in(offset, PositionEncoding::Utf8).0),
            utf8: column(PositionEncoding::Utf8),
            utf16: column(PositionEncoding::Utf16),
            utf32: column(PositionEncoding::Utf32),
        }
    }

    /// The position the wire carries in `encoding`.
    #[must_use]
    pub fn position(self, encoding: PositionEncoding) -> lsp_types::Position {
        lsp_types::Position {
            line: self.line,
            character: match encoding {
                PositionEncoding::Utf8 => self.utf8,
                PositionEncoding::Utf16 => self.utf16,
                PositionEncoding::Utf32 => self.utf32,
            },
        }
    }
}

/// A file's name table: each declaration's own name ([`own_name`]), folded to
/// lower case once, with the declaration's row in `decls`, sorted by folded
/// name and then by row.
///
/// Every folded name sits in one string, and each row names its range, so a
/// file's table is two allocations, not one per declaration. **What it
/// spends:** the folded names' bytes and 12 bytes a row, for as long as the
/// file is indexed.
#[derive(Debug, Default)]
pub(crate) struct Names {
    text: Box<str>,
    /// Each row: the folded name's start and end in `text`, and its row in `decls`.
    rows: Box<[(u32, u32, u32)]>,
}

impl Names {
    /// Each folded name with its row in `decls`, in the table's order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, u32)> {
        self.rows
            .iter()
            .map(|&(start, end, at)| (&self.text[start as usize..end as usize], at))
    }
}

/// The name table of `decls` ([`Names`]).
pub(crate) fn names_of(decls: &[Declaration]) -> Names {
    let room = decls
        .iter()
        .map(|declared| own_name(&declared.symbol).len())
        .sum();
    let mut text = String::with_capacity(room);
    let mut rows: Vec<(u32, u32, u32)> = Vec::with_capacity(decls.len());
    for (at, declared) in decls.iter().enumerate() {
        let start = text.len();
        let name = own_name(&declared.symbol);
        // A name outside ASCII folds as the query does, through `to_lowercase`,
        // which treats a final sigma as a whole word's.
        if name.is_ascii() {
            text.extend(name.chars().map(|c| c.to_ascii_lowercase()));
        } else {
            text.push_str(&name.to_lowercase());
        }
        let (Ok(start), Ok(end), Ok(at)) = (
            u32::try_from(start),
            u32::try_from(text.len()),
            u32::try_from(at),
        ) else {
            text.truncate(start);
            continue;
        };
        rows.push((start, end, at));
    }
    let slice = |&(start, end, _): &(u32, u32, u32)| &text[start as usize..end as usize];
    rows.sort_by(|left, right| (slice(left), left.2).cmp(&(slice(right), right.2)));
    Names {
        text: text.into_boxed_str(),
        rows: rows.into_boxed_slice(),
    }
}

/// How well `folded` matches `query`, best first: the same name, a name that
/// starts with it, and one that contains it. `None` for no match. It
/// allocates nothing.
///
/// A name with the query's characters in order and others between them is
/// not a match: VS Code matches the list it gets that way itself, and
/// `nvs code find` lists the names that contain the text.
fn rank(folded: &str, query: &str) -> Option<u8> {
    if folded == query {
        Some(0)
    } else if folded.starts_with(query) {
        Some(1)
    } else if folded.contains(query) {
        Some(2)
    } else {
        None
    }
}

/// How many matches `workspace/symbol` gives at most: the default of
/// rust-analyzer, because the picker shows a short list and asks again on
/// every keystroke.
pub const MATCHES: usize = 256;

/// One declaration [`SymbolIndex::matching`] found, with where its name is.
#[derive(Debug)]
pub struct Matched<'a> {
    /// The declaration.
    pub declared: &'a Declaration,
    /// Where its name starts and ends.
    pub place: [NamePlace; 2],
}

/// One file, as the analysis that reached it read it.
///
/// Built by [`analyse_entry`] and filed by [`SymbolIndex::merge`], and read
/// back from disk by [`crate::disk_index::decode`], which restores what an
/// earlier analysis built and analyses nothing.
#[derive(Debug)]
pub(crate) struct Indexed {
    /// Every name declared here, in source order.
    pub(crate) decls: Vec<Declaration>,
    /// Where each declared name starts and ends as the wire counts it, one
    /// pair per row of `decls` and in its order, so `workspace/symbol` gives
    /// a range without loading the file. 32 bytes per declaration.
    pub(crate) places: Vec<[NamePlace; 2]>,
    /// The file's name table ([`names_of`]): one row per declaration, sorted.
    pub(crate) names: Names,
    /// Every resolved use written here, in source order.
    pub(crate) occurrences: Vec<Occurrence>,
    /// Every `use` import written here, in source order.
    pub(crate) imports: Vec<Import>,
    /// Every doc comment tag argument written here that names a declaration,
    /// in source order.
    pub(crate) mentions: Vec<Mention>,
    /// Every doc comment tag argument written here that names a file, in
    /// source order.
    pub(crate) linked: Vec<Linked>,
    /// Each path a `@see` file target or an `@example` written here looked
    /// for, whether a file was there or not (`nvs_hir::DocTargets::reads_in`),
    /// under its [`read_key`] and with what was there when the check read it,
    /// sorted and each once. A tag's diagnostic reads that file, so a change
    /// to it queues this file again ([`SymbolIndex::doc_moved`]), and a load
    /// that finds it moved does too. **Memory:** one path and 33 bytes per
    /// such path, for as long as the file is indexed.
    pub(crate) docs: Vec<(PathBuf, Input)>,
    /// Every `Core\Test::request` written here with a literal method and path
    /// that the route table matched, in source order: the symbol is the
    /// handler of the route it matched, and the site is the path's literal.
    pub(crate) requests: Vec<Occurrence>,
    /// Every call no one resolved method names, in source order, each with
    /// the method it is written in: a method taken as a callable value, by
    /// its symbol, a call by name that the checker did not resolve to one
    /// method, as `::` and the name, a call of a callable value and a callable
    /// value passed to `Core`, as [`VALUE_CALL`] and an argument count where
    /// one is known, and a `Core\Reflect\ClassInfo` `call` or `construct`, as
    /// [`reflected_symbol`] writes it. [`crate::reach::reach`] follows the
    /// caller of each `::` entry to every method of that name, the caller of
    /// a method's own entry and of each [`VALUE_CALL`] entry it fits to it,
    /// and the caller of each [`REFLECTED`] entry to every method it can name.
    ///
    /// **Memory:** one entry per such call, for as long as the file is indexed.
    pub(crate) unfollowed: Vec<Occurrence>,
    /// Every `new` written here whose class declares or inherits a
    /// constructor, in source order: the symbol is that constructor, and the
    /// caller is the method the `new` is written in. A `new $cls(...)` names
    /// its bound's constructor. Apart from [`Self::occurrences`] because a
    /// `new` names the class and not its constructor where it is written: a
    /// reference list shows the class, and the call graph follows the
    /// constructor.
    pub(crate) constructs: Vec<Occurrence>,
    /// Every word a string literal here writes, each once and sorted: each
    /// run of letters, digits and underscores that starts with a letter or an
    /// underscore. [`SymbolIndex::unused`] counts a declaration whose name is
    /// one of them as used, because a name in a string may be read by a tool
    /// the index cannot follow. It costs one shared string per distinct word
    /// per file, for as long as the file is indexed, and the posting of a
    /// word shares it.
    pub(crate) written: Vec<Arc<str>>,
    /// Every call a recorded request can name by line (`nvs_types::core_records_site`), as the
    /// start and end of the call expression, in source order: the sites the recorded lens reads
    /// (`rule:ide/a-query-lens-shows-what-one-recorded-request-ran-at-a-site`).
    pub(crate) queries: Vec<(BytePos, BytePos)>,
    /// The kind of the one type this file declares, when the file has the
    /// shape an autoloaded file must have (`nvs_hir::autoload::sole_declaration`).
    pub(crate) sole: Option<DeclKind>,
    /// Whether the file's parse, declarations or own bodies reported an error
    /// ([`Analysed`]'s `erring`), in which case a use written there may be
    /// missing from the index. An error of a pass over several files does not
    /// count: it hides no use, and an analysis that left files out has only
    /// some of their rows.
    pub(crate) errors: bool,
    /// Whether one of those errors is the lexer's or the parser's, so this
    /// file's text did not parse and its declarations may be missing.
    pub(crate) broken: bool,
    /// The first error the analysis reported in this file, where `errors`
    /// is set and the analysis's diagnostics still name one here. One code
    /// and one offset per erring file.
    pub(crate) first_error: Option<FirstError>,
    /// How many errors of each code the analysis reported in this file, keyed
    /// by the code or, for an error without one, by its message, in key
    /// order. Every error whose position is in the file counts, one of a pass
    /// over several files included. `crate::refactor` compares an edit's
    /// errors with these, so the state before the edit costs no analysis. One
    /// key and one count per distinct error of a file that has any.
    pub(crate) error_counts: Vec<(String, u32)>,
    /// What other files can see of this file, one row per declaration
    /// ([`crate::surface`]). [`SymbolIndex::refresh`] diffs an edited file's
    /// old and new rows, and queues only the entries that own a file the
    /// changed rows reach.
    pub(crate) rows: crate::surface::Rows,
    /// What the file's last check looked up, or `None` where the analysis
    /// that built this record had no recording of it. A file with `None` is
    /// reached by every surface edit to a file its entry read.
    pub(crate) uses: Option<LookedUp>,
    /// The BLAKE3 hash of the text the analysis read. A load from disk
    /// compares it with the file's text now.
    pub(crate) content: Digest,
    /// The file's size and modification time, where they identify that text.
    /// `None` for an open buffer, whose text is not the file's, and for a
    /// file that changed too close to the analysis to tell.
    pub(crate) stamp: Option<Stamp>,
    /// Whether the text was an open buffer's. A mark of the file reads it
    /// from the disk to learn whether it changed
    /// ([`SymbolIndex::unchanged_on_disk`]). One byte per file, and `false`
    /// for a record the index file restored.
    pub(crate) from_buffer: bool,
    /// The entry point that analysis started from, which is what re-indexing
    /// this file costs, and whose reads in [`SymbolIndex::reads`] are the edge
    /// [`SymbolIndex::refresh`] follows.
    pub(crate) entry: PathBuf,
}

/// The names one file's check found and failed to find (`nvs_hir::Uses`),
/// each list sorted.
///
/// Each name is the `Arc<str>` the index posts under its text, or the check's
/// own where none is posted yet ([`SymbolIndex::post`]), so a record copies no name. A
/// table of every name the index knows was declined: it would buy memory
/// alone, the last item of the priority ordering, beside the postings, which
/// already keep one string per distinct name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LookedUp {
    /// Each declaration a lookup found: `App\User`, `App\User::greet`, and
    /// `App\User::$` for the class's property list, which a codec reads.
    pub(crate) used: Vec<Arc<str>>,
    /// Each name a lookup did not find: `App\User`, `App\User::greet` on the
    /// class it was looked up on, and `::greet` on a value of unknown type.
    pub(crate) missed: Vec<Arc<str>>,
}

impl Indexed {
    /// Frees the room every list and string of the record has beyond its
    /// length. A record the index file read back has none, and one an
    /// analysis built keeps what its pushes and `format!` calls grew, about
    /// 7 KB per file on the walk of `bun nv lsp-start --copies 16`. After
    /// this the record's bytes depend on what it holds alone, whichever way
    /// it was made. [`SymbolIndex::compact`] calls it at the long idle.
    fn shrink_to_fit(&mut self) {
        for declared in &mut self.decls {
            shrink_strings(&mut declared.supertypes);
            declared.parameters.shrink_to_fit();
            for parameter in &mut declared.parameters {
                parameter.name.shrink_to_fit();
            }
            shrink_strings(&mut declared.routes);
        }
        self.decls.shrink_to_fit();
        self.places.shrink_to_fit();
        shrink_occurrences(&mut self.occurrences);
        for import in &mut self.imports {
            import.symbol.shrink_to_fit();
        }
        self.imports.shrink_to_fit();
        for mention in &mut self.mentions {
            mention.symbol.shrink_to_fit();
        }
        self.mentions.shrink_to_fit();
        for linked in &mut self.linked {
            linked.target.shrink_to_fit();
        }
        self.linked.shrink_to_fit();
        for (path, _) in &mut self.docs {
            path.shrink_to_fit();
        }
        self.docs.shrink_to_fit();
        shrink_occurrences(&mut self.requests);
        shrink_occurrences(&mut self.unfollowed);
        shrink_occurrences(&mut self.constructs);
        self.written.shrink_to_fit();
        self.queries.shrink_to_fit();
        if let Some(code) = self
            .first_error
            .as_mut()
            .and_then(|first| first.code.as_mut())
        {
            code.shrink_to_fit();
        }
        for (kind, _) in &mut self.error_counts {
            kind.shrink_to_fit();
        }
        self.error_counts.shrink_to_fit();
        self.rows.shrink_to_fit();
        if let Some(uses) = &mut self.uses {
            uses.used.shrink_to_fit();
            uses.missed.shrink_to_fit();
        }
        self.entry.shrink_to_fit();
    }
}

/// The distinct names [`SymbolIndex::compact`] has met, each one copy the
/// index owns. Freed when the compact ends.
#[derive(Default)]
struct SharedNames(rustc_hash::FxHashSet<Arc<str>>);

impl SharedNames {
    /// Makes `name` the one copy of its text. The first copy of a text is
    /// made afresh, so no name the index keeps is shared with a table outside
    /// it, such as a check's, and the index's bytes do not depend on what
    /// else is alive.
    fn one(&mut self, name: &mut Arc<str>) {
        match self.0.get(&**name) {
            Some(one) => {
                if !Arc::ptr_eq(one, name) {
                    *name = Arc::clone(one);
                }
            }
            None => {
                let one: Arc<str> = Arc::from(&**name);
                self.0.insert(Arc::clone(&one));
                *name = one;
            }
        }
    }

    /// Makes every name `indexed` keeps as an `Arc<str>` one copy.
    fn share_record(&mut self, indexed: &mut Indexed) {
        for declared in &mut indexed.decls {
            self.one(&mut declared.symbol);
        }
        for occurrence in indexed
            .occurrences
            .iter_mut()
            .chain(&mut indexed.requests)
            .chain(&mut indexed.unfollowed)
            .chain(&mut indexed.constructs)
        {
            self.one(&mut occurrence.symbol);
            if let Some(caller) = &mut occurrence.caller {
                self.one(caller);
            }
        }
        if let Some(uses) = &mut indexed.uses {
            for name in uses.used.iter_mut().chain(&mut uses.missed) {
                self.one(name);
            }
        }
    }
}

/// Frees the room of `strings` and of each string beyond its length.
fn shrink_strings(strings: &mut Vec<String>) {
    strings.shrink_to_fit();
    for string in strings {
        string.shrink_to_fit();
    }
}

/// Frees the room of `occurrences` beyond its length.
fn shrink_occurrences(occurrences: &mut Vec<Occurrence>) {
    occurrences.shrink_to_fit();
}

impl LookedUp {
    /// The names `uses` recorded, or `None` when it recorded nothing.
    fn of(uses: &nvs_hir::Uses) -> Option<Self> {
        let (on, used, missed) = uses.parts();
        // A set's iterator knows its length, so each list takes exactly its room.
        let sorted = |names: &rustc_hash::FxHashSet<Arc<str>>| {
            let mut out: Vec<Arc<str>> = names.iter().cloned().collect();
            out.sort_unstable();
            out
        };
        on.then(|| Self {
            used: sorted(used),
            missed: sorted(missed),
        })
    }
}

/// The class a member name is written on: `App\User` for `App\User::greet`,
/// and `None` for a class name and for `::greet`.
fn owner_of(name: &str) -> Option<&str> {
    name.split_once("::")
        .map(|(owner, _)| owner)
        .filter(|owner| !owner.is_empty())
}

/// What [`SymbolIndex::unused`] reads besides the index.
#[derive(Debug, Default)]
pub struct Unused {
    /// Whether the project is a package, whose `public` and `protected`
    /// declarations are its API and so are never listed.
    pub api: bool,
    /// Every word the project's `nvs.toml` files write. A declaration whose
    /// own name is one of them is used.
    pub configured: BTreeSet<String>,
}

impl Unused {
    /// What the project at `root` adds: whether it has a `package.toml`, and
    /// the words of each `nvs.toml` at the root or in a folder above an
    /// indexed file, up to the root.
    #[must_use]
    pub fn of_project(root: &Path, index: &SymbolIndex) -> Self {
        let root = canonical_key(root);
        let mut folders = BTreeSet::from([root.clone()]);
        for file in index.files() {
            let mut folder = file.parent();
            while let Some(at) = folder.filter(|at| at.starts_with(&root)) {
                if !folders.insert(at.to_path_buf()) {
                    break;
                }
                folder = at.parent();
            }
        }
        let mut configured = BTreeSet::new();
        for folder in &folders {
            let Ok(text) = std::fs::read_to_string(folder.join("nvs.toml")) else {
                continue;
            };
            configured.extend(
                text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .filter(|word| word.starts_with(|c: char| c.is_alphabetic() || c == '_'))
                    .map(str::to_owned),
            );
        }
        Self {
            api: root.join("package.toml").is_file(),
            configured,
        }
    }
}

/// What one [`SymbolIndex::refresh`] did.
#[derive(Debug)]
pub struct Refreshed {
    /// The files whose entries were dropped, in path order.
    pub dropped: Vec<PathBuf>,
    /// The analysis of each open document the refresh re-analysed as an entry
    /// point, with the document's URI.
    pub analysed: Vec<(Uri, Analysed)>,
}

/// Every name the workspace declares and every place one is used.
///
/// Built once by [`SymbolIndex::build`] and kept warm by
/// [`SymbolIndex::refresh`]; the module doc is the design and
/// `rule:ide/five-features-are-one-reference-index` is the rule.
#[derive(Debug, Default)]
pub struct SymbolIndex {
    /// One entry per file, keyed by `nvs_diagnostics::canonical_key`, ordered
    /// so every answer this index gives is in a stable order.
    files: BTreeMap<PathBuf, Indexed>,
    /// Every file each entry point's analysis read, that entry included, kept
    /// once per entry point that owns at least one file in `files`. Once per
    /// entry and not once per file, because every file one analysis loads
    /// shares the same list, and a copy in each of them grows with the square
    /// of the graph.
    reads: BTreeMap<PathBuf, Vec<PathBuf>>,
    /// The folders of each program in `reads`, with the features each folder
    /// ends up with ([`nvs_hir::AutoloadMap::folders`]). An entry analysed
    /// with another program's `autoload` map is no program and has none, so
    /// it is not here. Kept and dropped with `reads`, one path and one byte
    /// per folder per program. [`programs_reaching`](Self::programs_reaching)
    /// is the reader.
    programs: BTreeMap<PathBuf, Vec<(PathBuf, Features)>>,
    /// Every declaration in `files`, by the name it declares.
    ///
    /// This map and the two below make each lookup by name cost what it
    /// returns, so a lens request over a file of many declarations stays
    /// linear. They spend one path handle and one copy of the name per
    /// declaration, per supertype edge and per occurrence, for as long as the
    /// file is indexed. [`SymbolIndex::post`] and [`SymbolIndex::unpost`] keep
    /// them, and are called where `files` gains and loses an entry.
    by_symbol: Postings,
    /// Every declaration in `files`, by each name it directly extends or
    /// implements.
    by_supertype: Postings,
    /// Every occurrence in `files`, by the name it resolved to.
    by_use: Postings,
    /// Every entry of an indexed file's `requests`, by the handler it reached.
    by_request: Postings,
    /// Every entry of an indexed file's `unfollowed`, by what it names.
    by_unfollowed: Postings,
    /// Every entry of an indexed file's `constructs`, by the constructor.
    by_construct: Postings,
    /// Every entry of an indexed file's `written`, by the word.
    by_written: Postings,
    /// Every name an indexed file's check used ([`LookedUp::used`]), by the
    /// name, and a member's also by its class in `by_used_on`. A refresh reads
    /// them to find the files an edit reaches.
    by_used: Postings,
    by_used_on: Postings,
    /// Every name an indexed file's check missed ([`LookedUp::missed`]), by
    /// the name, and a member's also by its receiver class in `by_missed_on`.
    by_missed: Postings,
    by_missed_on: Postings,
    /// Every name in `by_used` and `by_missed`, by its last segment: `twice`
    /// for `App\Helper::twice` and for `::twice`, `Helper` for `App\Helper`.
    /// A file with no recorded uses is posted under [`UNRECORDED`].
    /// [`settle_names`](Self::settle_names) reads it to find the waiting
    /// files a request about one name reads. One posting per used or missed
    /// name, beside the two maps it shortens.
    by_short: Postings,
    /// Every type-level declaration in `files` ([`DeclKind::is_type`]), by
    /// the name it declares. Completion lists every type for a bare name, and
    /// [`types`](Self::types) reads this table, so a keystroke visits the
    /// project's types and no file's members. One posting per declared type.
    types: Postings,
    /// The entry points whose analysis is waiting, in path order: the tree of
    /// a [`planned`](Self::planned) index, and each entry a
    /// [`refresh`](Self::refresh) found reading the changed file and did not
    /// analyse at once. One path per entry, freed as it is settled.
    pending: BTreeSet<PathBuf>,
    /// The entries in [`pending`](Self::pending) whose turn analyses only some
    /// of the files they own: the files a refresh's edit reaches. An entry
    /// queued whole is not here. One path per reached file, freed at its turn.
    partial: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    /// Each file nobody has open that a [`refresh`](Self::refresh) marked
    /// since the last [`revalidate`](Self::revalidate), with the rows the
    /// index had for it. One path and one copy of its rows per marked file.
    marked: BTreeMap<PathBuf, crate::surface::Rows>,
    /// Each marked file whose owner waits to index it again, with that owner
    /// and the rows the file had before. Once the owner's turn is over, the
    /// readers its moved rows reach wait ([`reach_moved`](Self::reach_moved)).
    /// Until then the file is the owner's, indexed or not, so an open entry's
    /// refresh leaves it out ([`absorb`](Self::absorb)).
    rows_before: BTreeMap<PathBuf, (PathBuf, crate::surface::Rows)>,
    /// The supertypes each file's declarations had when the file was last
    /// taken out of the index, by the file, until the reach of an edit of
    /// the file is decided. A header edit that changes `extends` then reaches
    /// the readers of the classes the file's classes were below
    /// ([`reached_by`](Self::reached_by)). **What it spends:** at most one
    /// list of supertype names per indexed file, the size of its
    /// declarations' own lists.
    unposted_above: BTreeMap<PathBuf, Vec<String>>,
    /// Each changed file that a kept worker result read in rows other than
    /// the ones its waiting reach starts from, with that result's entry and
    /// the digest of the rows it read. A job sent before a change can read
    /// the file after it. Once the owner's turn is over, an entry whose rows
    /// are not the file's rows after waits whole ([`reach_moved`](Self::reach_moved)).
    /// A mark dropped without a turn makes each such entry wait whole too.
    /// One path and 33 bytes per such result, freed at the owner's turn.
    read_ahead: BTreeMap<PathBuf, Vec<(PathBuf, Digest)>>,
    /// Each lent file whose own turn waits in place of its lender's partial
    /// turn, with that lender ([`unlend_parts`](Self::unlend_parts)). The
    /// turn analyses the file alone, and [`merge`](Self::merge) files what it
    /// found under the lender. One pair of paths per such file, freed at its
    /// turn.
    unlent: BTreeMap<PathBuf, PathBuf>,
    /// Whether a [`revalidate`](Self::revalidate) took back every mark and
    /// queued no entry since [`take_unmarked`](Self::take_unmarked) last read
    /// it. One byte.
    unmarked: bool,
    /// The work of every analysis [`absorb`](Self::absorb) ran since the last
    /// [`take_work`](Self::take_work): those of [`refresh`](Self::refresh)
    /// and of [`settle_one`](Self::settle_one) alike, because queued work is
    /// still work a keystroke caused.
    work: Work,
    /// The work of every analysis a reader of a shared index ran, such as a
    /// refactoring's check of its edit ([`count`](Self::count)). It is added
    /// to [`work`](Self::work) when that is read. A mutex and not a cell,
    /// so the index stays `Sync`; it is taken once per such analysis, never
    /// while one runs.
    counted: parking_lot::Mutex<Work>,
    /// How many times `files` gained or lost an entry or an entry's stamp
    /// moved. The server writes the index to disk when this differs from
    /// what it was at the last write ([`generation`](Self::generation)).
    generation: u64,
    /// The workers that analyse waiting entries off the server's thread, when
    /// [`use_workers`](Self::use_workers) asked for them. `None` settles each
    /// entry on the caller's thread.
    workers: Option<crate::workers::Pool>,
    /// How many times [`refresh`](Self::refresh) ran. A job carries the
    /// number from when it was sent.
    change: u64,
    /// Each file a [`refresh`](Self::refresh) was about while a job was in
    /// flight, with the counter it moved to. A result that read one of them
    /// after its job was sent is stale. Cleared once no entry waits.
    changed: FxHashMap<PathBuf, u64>,
    /// Each entry whose job panicked on a worker. Its turn skips it, and it is
    /// never analysed on the server's thread, until a refresh of its own file.
    panicked: BTreeSet<PathBuf>,
    /// The entries that panicked since [`take_panicked`](Self::take_panicked)
    /// last ran, for the server to log.
    panic_log: Vec<PathBuf>,
    /// Every configuration input of the entries' directories
    /// (`crate::tree_cache::inputs`), as it was when the index was planned or
    /// loaded. A directory found later adds its inputs as they are then.
    /// [`save_to`](Self::save_to) writes them, and a load that finds one
    /// changed discards the file. One path and one digest per input, usually
    /// one `nvs.toml` per directory.
    inputs: BTreeMap<PathBuf, Input>,
    /// Every path an indexed file's doc tag looked for ([`Indexed::docs`]),
    /// with the indexed files whose tags looked for it, sorted. A watcher's
    /// change to one queues those files alone ([`doc_moved`](Self::doc_moved)).
    /// **Memory:** one path per such path, and one per file that read it.
    by_doc: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    /// How many times a path joined or left [`by_doc`](Self::by_doc). The
    /// server tells the watcher and the client which paths to watch when it
    /// moved ([`doc_paths`](Self::doc_paths)).
    doc_generation: u64,
    /// What [`dimmed`](Self::dimmed) reads besides the index, from
    /// [`read_project`](Self::read_project) at the last settle. `None` until
    /// then, and for an index with no root. One flag and the words of the
    /// project's `nvs.toml` files, freed with the index.
    project: Option<Unused>,
    /// The lenders the index file stored, where no file the load found
    /// changed could move one ([`lenders_hold`]). `None` otherwise, and for an
    /// index that was not loaded. [`take_lenders`](Self::take_lenders) takes
    /// them, so a caller that does not survey holds them only until then.
    lenders: Option<Vec<nvs_hir::lenders::Lender>>,
    /// Whether [`share_looked_up`](Self::share_looked_up) copies a shared name,
    /// so the heap at rest does not depend on which thread built a record. Only
    /// the language server reads its heap at rest, and it sets this
    /// ([`rests`](Self::rests)). A one-shot command such as `nvs code refs`
    /// leaves it unset and makes no copy.
    rests: bool,
}

/// Where one entry of a file's list is: the file's key and the entry's position
/// in that list. A set of them iterates by path and then position, which is the
/// file and then source order every answer here is given in.
type At = (Arc<Path>, usize);

/// The entries of one kind, by name. Each name's entries are a list sorted by
/// path and then position, each once, so it iterates as a set of them would.
///
/// A list and not a `BTreeSet`: most names have one or two entries, and a
/// B-tree's first node has room for eleven, about 290 bytes. A name's first
/// entry takes exactly its 24 bytes, and a later one is found by a binary
/// search. **Cost:** an insert or a remove in the middle of a long list moves
/// the entries after it. A cold index posts each file's entries after the
/// files before it, so most inserts append.
type Postings = FxHashMap<Arc<str>, Posted>;

/// One name's entries, sorted by path and then position, each once. A name
/// with one entry keeps it in the map's own slot, so it allocates nothing,
/// and a second entry moves both into a list.
///
/// **Cost:** a slot is 32 bytes, 8 more than a list's, for every name. A name
/// with one entry saves its list's 24 bytes and one allocation, and most
/// names have one.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Posted {
    One(At),
    Many(Vec<At>),
}

impl std::ops::Deref for Posted {
    type Target = [At];

    fn deref(&self) -> &[At] {
        match self {
            Posted::One(at) => std::slice::from_ref(at),
            Posted::Many(entries) => entries,
        }
    }
}

impl<'a> IntoIterator for &'a Posted {
    type Item = &'a At;
    type IntoIter = std::slice::Iter<'a, At>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl FromIterator<At> for Posted {
    fn from_iter<I: IntoIterator<Item = At>>(entries: I) -> Self {
        let mut entries: Vec<At> = entries.into_iter().collect();
        if entries.len() == 1 {
            Posted::One(entries.pop().expect("the list has one entry"))
        } else {
            Posted::Many(entries)
        }
    }
}

impl SymbolIndex {
    /// The index over the tree `scope` selects, `root` being the workspace
    /// directory a `Workspace` pass walks.
    ///
    /// A `root` of `None` is a client that named no workspace folder, and
    /// under `Workspace` that leaves the open documents — there is no
    /// directory to widen to, and guessing one from an open file's parent
    /// would index whatever happened to be beside it.
    #[must_use]
    pub fn build(documents: &Documents, scope: CheckScope, root: Option<&Path>) -> Self {
        let mut index = Self::planned(documents, scope, root);
        index.settle(documents);
        index
    }

    /// [`build`](Self::build) with nothing analysed yet: every entry point the
    /// tree selects waits in [`pending`](Self::pending), and
    /// [`settle_one`](Self::settle_one) analyses them one at a time.
    ///
    /// The server holds this one and settles it while no message is waiting,
    /// so the first answer about an open document never waits for the whole
    /// tree. A reader that lists uses across files calls
    /// [`settle_names`](Self::settle_names) first.
    #[must_use]
    pub fn planned(documents: &Documents, scope: CheckScope, root: Option<&Path>) -> Self {
        Self::planned_tree(tree(documents, scope, root))
    }

    /// [`planned`](Self::planned) over a tree [`tree`] already walked.
    pub(crate) fn planned_tree(tree: Vec<(PathBuf, i32)>) -> Self {
        let mut index = Self {
            pending: tree.into_iter().map(|(path, _)| path).collect(),
            ..Self::default()
        };
        add_inputs(
            &mut index.inputs,
            index.pending.iter().map(PathBuf::as_path),
        );
        index
    }

    /// [`planned`](Self::planned), with every entry of the index file at
    /// `path` that is still right taken from it. Only the stale entry points
    /// wait in [`pending`](Self::pending), so a start on a tree the server saw
    /// before analyses the files that changed, and nothing more.
    ///
    /// The whole file is discarded, and the index is the planned one, for a
    /// wrong magic, format version, build stamp, root or checksum, for any
    /// error in its bytes, for a build that cannot identify itself, and for a
    /// `scope` other than `Workspace` or no `root`. Then each entry is checked
    /// against its file:
    ///
    /// - a size and modification time that match are trusted;
    /// - otherwise the file is hashed, and a hash that matches is trusted and
    ///   gets the file's time;
    /// - otherwise the entry point that indexed it waits to index that file
    ///   again, which parses it once. Once its turn is over, the entry points
    ///   that own a file its moved rows reach wait too, as after a refresh;
    /// - a file that is gone leaves the index, and every entry point that read
    ///   it waits.
    ///
    /// An entry point that indexed a file with an error waits as well: the
    /// class a use there could not find may exist now. Every file of the tree
    /// that the index does not hold waits, as it would in a planned index.
    #[must_use]
    pub fn load_from(
        documents: &Documents,
        scope: CheckScope,
        root: Option<&Path>,
        path: &Path,
    ) -> Self {
        let tree = tree(documents, scope, root);
        Self::load_from_tree(documents, scope, root, path, tree)
    }

    /// [`load_from`](Self::load_from) over a tree [`tree`] already walked.
    pub(crate) fn load_from_tree(
        documents: &Documents,
        scope: CheckScope,
        root: Option<&Path>,
        path: &Path,
        tree: Vec<(PathBuf, i32)>,
    ) -> Self {
        match Self::loaded(documents, scope, root, path, &tree) {
            Some(index) => index,
            None => Self::planned_tree(tree),
        }
    }

    /// [`load_from`](Self::load_from), and `None` where it discards the file.
    fn loaded(
        documents: &Documents,
        scope: CheckScope,
        root: Option<&Path>,
        path: &Path,
        tree: &[(PathBuf, i32)],
    ) -> Option<Self> {
        let root = root.filter(|_| scope == CheckScope::Workspace)?;
        let stamp = nvs_config::cache::build_stamp()?;
        let bytes = std::fs::read(path).ok()?;
        let mut saved = disk_index::decode(&bytes, stamp, &canonical_key(root))?;
        drop(bytes);
        let stored_lenders = saved.lenders.take();

        // Every configuration input the saved entries' directories have now
        // must be recorded with the same content. A new include, a new
        // `nvs.toml`, another data folder or an edited `.nvsx` discards the
        // whole file.
        let mut inputs = BTreeMap::new();
        add_inputs(
            &mut inputs,
            saved.reads.iter().map(|(entry, _)| entry.as_path()),
        );
        let recorded: BTreeMap<PathBuf, Input> = saved.inputs.into_iter().collect();
        if inputs
            .iter()
            .any(|(input, now)| recorded.get(input) != Some(now))
        {
            return None;
        }

        let started = SystemTime::now();
        let mut index = Self {
            reads: saved.reads.into_iter().collect(),
            programs: saved.programs.into_iter().collect(),
            inputs,
            ..Self::default()
        };
        let mut stale = BTreeSet::new();
        // The entries that index again only some of the files they own: a
        // changed file's owner for that file, and the readers its moved rows
        // reach for the files they reach. `None` is a whole turn.
        let mut parts: Vec<(PathBuf, Option<BTreeSet<PathBuf>>)> = Vec::new();
        let mut gone = Vec::new();
        // Each file whose text moved, and whether its new text is plain.
        let mut moved = Vec::new();
        let mut restamped = false;
        // The entries of files with errors. A class such a file could not
        // find may be declared by a changed file, whose moved rows reach the
        // file through the names its check missed, or by a file the index
        // does not hold yet, which queues them all below.
        let mut erring = BTreeSet::new();
        let (fresh, read) = freshen(&saved.files, started);
        index.work.files += read;
        // What is at each path a doc tag looked for now, read once however
        // many files' tags named it.
        let mut docs_now: BTreeMap<PathBuf, Input> = BTreeMap::new();
        let mut docs_moved = |indexed: &Indexed| {
            indexed.docs.iter().any(|(path, then)| {
                *docs_now
                    .entry(path.clone())
                    .or_insert_with(|| Input::of(path))
                    != *then
            })
        };
        for ((key, mut indexed), fresh) in saved.files.into_iter().zip(fresh) {
            if matches!(fresh, Freshness::Same | Freshness::Restamped(_)) && docs_moved(&indexed) {
                // A file a doc tag here named moved, so the tag's diagnostic
                // may have: the owner's turn checks this file alone again.
                parts.push((indexed.entry.clone(), Some(BTreeSet::from([key.clone()]))));
            }
            match fresh {
                Freshness::Same => {}
                Freshness::Restamped(stamp) => {
                    indexed.stamp = stamp;
                    restamped = true;
                }
                Freshness::Changed { plain } => {
                    moved.push((key.clone(), plain));
                    // The owner's turn parses the file once, and the readers
                    // its moved rows reach wait once it is over
                    // ([`reach_moved`](Self::reach_moved)).
                    parts.push((indexed.entry.clone(), Some(BTreeSet::from([key.clone()]))));
                    index
                        .rows_before
                        .insert(key.clone(), (indexed.entry.clone(), indexed.rows.clone()));
                }
                Freshness::Gone => {
                    gone.push(key);
                    continue;
                }
            }
            if open_document(documents, &key).is_some() {
                stale.insert(indexed.entry.clone());
            }
            if indexed.errors {
                erring.insert(indexed.entry.clone());
            }
            index.post(&key, &mut indexed);
            index.files.insert(key, indexed);
        }
        for key in &gone {
            stale.extend(index.readers_of(key));
        }
        // An entry point that is gone re-indexes nothing, so the files it
        // indexed leave with it, and the tree below queues those that remain.
        let gone_entries: Vec<PathBuf> = gone
            .iter()
            .filter(|key| index.reads.contains_key(*key))
            .cloned()
            .collect();
        index.drop_owned(&gone_entries);
        for key in &gone {
            stale.remove(key);
        }
        // An entry point the walk no longer selects, such as a file an ignore
        // file now names, indexes nothing in a cold build. The files it
        // indexed leave with it, and every entry point that read one of them
        // waits, so the first of them in path order indexes it again.
        let selected: BTreeSet<&Path> = tree.iter().map(|(entry, _)| entry.as_path()).collect();
        let unselected: Vec<PathBuf> = index
            .reads
            .keys()
            .filter(|entry| !selected.contains(entry.as_path()))
            .cloned()
            .collect();
        let orphaned = index.drop_owned(&unselected);
        for key in &orphaned {
            stale.extend(index.readers_of(key));
        }
        for entry in &unselected {
            stale.remove(entry);
        }
        index.pending = stale;
        let left: BTreeSet<&PathBuf> = gone.iter().chain(&unselected).collect();
        parts.retain(|(entry, _)| !left.contains(entry));
        index.queue_reached(parts);
        let mut added = false;
        for (entry, _) in tree {
            if !index.files.contains_key(entry) {
                index.pending.insert(entry.clone());
                added = true;
            }
        }
        if added {
            index
                .pending
                .extend(erring.into_iter().filter(|entry| !left.contains(entry)));
        }
        index.lenders = stored_lenders.filter(|lenders| {
            !added && gone.is_empty() && unselected.is_empty() && lenders_hold(lenders, &moved)
        });
        add_inputs(
            &mut index.inputs,
            tree.iter().map(|(entry, _)| entry.as_path()),
        );
        // The index now says what the file says, except where a stamp moved
        // or a file left.
        index.generation = u64::from(restamped || !gone.is_empty() || !orphaned.is_empty());
        Some(index)
    }

    /// Writes the index to `path`, as the index of the workspace `root`.
    ///
    /// The bytes go to `<name>.<pid>.<n>.tmp` beside `path`, which is then
    /// renamed over it, so a reader sees the old file or the new one and never
    /// part of one. Two servers on one root each write a whole file, and the
    /// last rename wins. Nothing is synced: a file torn by a crash fails its
    /// checksum and is discarded at the next load.
    ///
    /// # Errors
    ///
    /// When this build cannot identify itself, when a count does not fit the
    /// format, and
    /// when the write or the rename fails, as on Windows while another process
    /// has the file open. Every error deletes the temporary file and leaves
    /// `path` as it was.
    pub fn save_to(&self, path: &Path, root: &Path) -> std::io::Result<()> {
        self.save_with_lenders(path, root, None)
    }

    /// [`save_to`](Self::save_to), with the lenders a survey of the tree found
    /// on disk. A load that finds no changed file could move one keeps them
    /// ([`take_lenders`](Self::take_lenders)), and its caller surveys nothing.
    /// Give only lenders surveyed from the files on disk, never through an
    /// open buffer.
    ///
    /// # Errors
    ///
    /// As [`save_to`](Self::save_to).
    pub fn save_with_lenders(
        &self,
        path: &Path,
        root: &Path,
        lenders: Option<&[nvs_hir::lenders::Lender]>,
    ) -> std::io::Result<()> {
        let refused = |why: &str| std::io::Error::new(std::io::ErrorKind::Unsupported, why);
        let stamp = nvs_config::cache::build_stamp()
            .ok_or_else(|| refused("this build cannot identify itself"))?;
        // An entry whose directory the index found after it was planned
        // records that directory's inputs as they are now.
        let mut inputs = self.inputs.clone();
        add_inputs(&mut inputs, self.reads.keys().map(PathBuf::as_path));
        let encoded = disk_index::encode(
            self.files.iter(),
            self.reads.iter(),
            self.programs.iter(),
            inputs.iter(),
            lenders,
            stamp,
            &canonical_key(root),
        )
        .ok_or_else(|| refused("the index is too large for its file format"))?;
        disk_index::write(path, &encoded.pieces())
    }

    /// The lenders the loaded index file stored, where they still hold, once.
    pub fn take_lenders(&mut self) -> Option<Vec<nvs_hir::lenders::Lender>> {
        self.lenders.take()
    }

    /// A number that changes whenever what [`save_to`](Self::save_to) writes
    /// changes. The server writes the index when it differs from the number
    /// at its last write.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Gives each file a closed library owns to the first program, in path
    /// order, that reads it. The server calls it at the long idle, before
    /// [`compact`](Self::compact).
    ///
    /// An open file is analysed as its own entry and takes the files it is
    /// the first to index, so after a file of a library was opened once the
    /// index keeps that library's reads too. Which library owns which file
    /// then depends on what was opened, and a cold index also gives a
    /// library its own file when its plan came back first. After this, every
    /// file is owned by the first program that reads it, where a program is
    /// an entry with its own `autoload` map ([`programs`](Self::programs))
    /// that no other program reads, and by its own entry where no program
    /// reads it. A library that owns nothing keeps no reads. So the owners,
    /// and the resting heap, are a function of the tree and the open
    /// documents (`rule:programs/memory-comes-back-to-its-baseline`).
    ///
    /// Each record stays as it is. The index takes a file's record from
    /// whichever entry reached it first, and a library is analysed with the
    /// `autoload` map of the program that loads it, so the program's own
    /// analysis gives the same record. An open entry, and every entry while
    /// one waits, are left alone. Costs one pass over the reads per long
    /// idle, and frees one path per file each such library read.
    pub fn return_owned_files(&mut self, documents: &Documents) {
        if !self.pending.is_empty() {
            return;
        }
        // A library opened as its own entry reads the program whose `autoload`
        // map it borrows, so only a program's reads count here.
        let read_by_a_program: BTreeSet<&Path> = self
            .reads
            .iter()
            .filter(|(entry, _)| self.programs.contains_key(*entry))
            .flat_map(|(entry, reads)| {
                reads
                    .iter()
                    .filter(move |read| *read != entry)
                    .map(PathBuf::as_path)
            })
            .collect();
        let (programs, libraries): (Vec<PathBuf>, Vec<PathBuf>) =
            self.reads.keys().cloned().partition(|entry| {
                self.programs.contains_key(entry) && !read_by_a_program.contains(entry.as_path())
            });
        let libraries: Vec<PathBuf> = libraries
            .into_iter()
            .filter(|entry| open_document(documents, entry).is_none())
            .collect();
        let mut moved = false;
        for library in libraries {
            for file in self.owned_by(&library) {
                let program = programs.iter().find(|program| {
                    self.reads
                        .get(*program)
                        .is_some_and(|reads| reads.contains(&file))
                });
                if let (Some(program), Some(indexed)) = (program, self.files.get_mut(&file)) {
                    indexed.entry.clone_from(program);
                    moved = true;
                }
            }
            if self.owned_by(&library).is_empty() {
                self.reads.remove(&library);
                self.programs.remove(&library);
            }
        }
        if moved {
            self.generation += 1;
        }
    }

    /// Makes each record share the rows of the session's parse of its file,
    /// where both are the same rows. A record keeps the rows of the parse its
    /// analysis made. A worker and the server's thread may each parse one
    /// text, and the cache keeps the first parse it holds. So without this,
    /// the rest kept one copy or two, depending on which ended first
    /// (`rule:programs/memory-comes-back-to-its-baseline`). The server calls
    /// it each time it goes quiet. It looks each record's path up in the cache
    /// and compares two hashes, and allocates nothing.
    pub fn share_cached_rows(&mut self, documents: &Documents) {
        documents.share_cached_rows(
            self.files
                .iter_mut()
                .map(|(key, indexed)| (key.as_path(), &mut indexed.rows)),
        );
    }

    /// Builds every map and set of the index again from its contents, and
    /// shares one path handle per file among all the postings. The server
    /// calls it at the long idle.
    ///
    /// A map that gained and lost entries keeps a layout that depends on the
    /// order of those changes: a hash map keeps its capacity, a B-tree keeps
    /// the nodes its inserts split, and each post makes a path handle of its
    /// own. A record an analysis built keeps the room its lists and strings
    /// grew, and one the index file read back keeps none, so each record is
    /// shrunk to its length ([`Indexed::shrink_to_fit`]). Without that, a
    /// warm start's resting heap rose by about 7 KB for each file opened
    /// since the start. Each name a record or a posting keeps as an
    /// `Arc<str>` becomes one copy per distinct name ([`SharedNames::one`]): an
    /// analysis shares a name across the files of one check, and the index
    /// file reads each name as its own copy. After this the index holds the
    /// same bytes as any index with the same contents, so the resting heap is
    /// a function of the tree. Changes nothing a reader sees, and leaves
    /// [`generation`](Self::generation) as it was. Costs one pass over the
    /// index and a set of its distinct names while it runs, once per long
    /// idle.
    pub fn compact(&mut self) {
        let mut names = SharedNames::default();
        for indexed in self.files.values_mut() {
            names.share_record(indexed);
        }
        let mut shared: BTreeSet<Arc<Path>> = BTreeSet::new();
        for postings in self.postings_mut() {
            let entries: Vec<(Arc<str>, Posted)> = std::mem::take(postings)
                .into_iter()
                .map(|(mut name, at)| {
                    names.one(&mut name);
                    let at = at
                        .iter()
                        .map(|(path, row)| {
                            let path: &Path = path;
                            let path = match shared.get(path) {
                                Some(one) => Arc::clone(one),
                                None => {
                                    let one: Arc<Path> = Arc::from(path);
                                    shared.insert(Arc::clone(&one));
                                    one
                                }
                            };
                            (path, *row)
                        })
                        .collect();
                    (name, at)
                })
                .collect();
            *postings = entries.into_iter().collect();
        }
        drop((shared, names));
        rebuild(&mut self.files);
        rebuild(&mut self.reads);
        rebuild(&mut self.programs);
        rebuild(&mut self.partial);
        rebuild(&mut self.marked);
        rebuild(&mut self.rows_before);
        rebuild(&mut self.unlent);
        rebuild(&mut self.inputs);
        rebuild(&mut self.by_doc);
        rebuild_set(&mut self.pending);
        rebuild_set(&mut self.panicked);
        self.changed.shrink_to_fit();
        self.panic_log.shrink_to_fit();
        // A record an analysis built keeps the room its lists grew, and one
        // the index file read back has none.
        for indexed in self.files.values_mut() {
            indexed.shrink_to_fit();
        }
        for read in self.reads.values_mut() {
            shrink_paths(read);
        }
        for folders in self.programs.values_mut() {
            folders.shrink_to_fit();
            for (folder, _) in folders.iter_mut() {
                folder.shrink_to_fit();
            }
        }
        for files in self.partial.values_mut() {
            rebuild_set(files);
        }
        for rows in self.marked.values_mut() {
            rows.shrink_to_fit();
        }
        for (entry, rows) in self.rows_before.values_mut() {
            entry.shrink_to_fit();
            rows.shrink_to_fit();
        }
    }

    /// Gives each postings map the smallest table its names fit in. The server
    /// calls it on each turn at rest, when no entry waits.
    ///
    /// A postings map's table counts the room it has left. A post into a slot
    /// never used spends room, and an unpost seldom gives it back: its slot is
    /// marked deleted, for a later post to reuse. So room runs out after enough
    /// posts and unposts. Then the table is rebuilt at its size when it holds
    /// at most half of what that size takes, and grows to twice the size when
    /// it holds more. How many names it holds at that moment depends on the
    /// order of the turns: a refresh unposts a file, and the file's turn posts
    /// it again when its result comes back from a worker. So the same contents
    /// rested in a table of 16 buckets in one run and of 32 in another. After
    /// this the size of each table depends on its names alone, as
    /// [`compact`](Self::compact) makes the rest of the index at the long
    /// idle.
    ///
    /// Changes nothing a reader sees, and leaves
    /// [`generation`](Self::generation) as it was. **Cost:** one compare per
    /// map when its table already fits. A table that no longer fits is built
    /// again at the smaller size, once per rest, and a later turn that posts
    /// more names than it fits grows it again.
    pub fn fit_postings(&mut self) {
        for postings in self.postings_mut() {
            postings.shrink_to_fit();
        }
    }

    /// Every map of postings by name, in field order.
    fn postings_mut(&mut self) -> [&mut Postings; 13] {
        [
            &mut self.by_symbol,
            &mut self.by_supertype,
            &mut self.by_use,
            &mut self.by_request,
            &mut self.by_unfollowed,
            &mut self.by_construct,
            &mut self.by_written,
            &mut self.by_used,
            &mut self.by_used_on,
            &mut self.by_missed,
            &mut self.by_missed_on,
            &mut self.by_short,
            &mut self.types,
        ]
    }

    /// Re-indexes `changed` and every file whose analysis read it. The open
    /// entries among them are re-analysed now, and every other entry is added
    /// to [`pending`](Self::pending). Returns the files dropped now and the
    /// analyses of the open entries.
    ///
    /// When `changed` is open and its new analysis gives the same
    /// declaration-surface hash ([`crate::surface`]) as before, and read the
    /// same files as its last analysis, no reader is added to `pending`: the
    /// edit was inside a body, and nothing another file resolves against
    /// moved. The open document's own analysis re-indexes it. A body that
    /// names a class no file of the graph named before loads that class's
    /// file, which every reader's graph then reads too, so that edit queues
    /// the readers. Where the hash differs, only the readers that own a file
    /// the changed rows reach wait ([`reached_entries`](Self::reached_entries)):
    /// an entry whose files used nothing that moved keeps its records.
    ///
    /// The dropped set is the answer the test asks for and the one a caller
    /// wants anyway: it is exactly the files whose declarations and
    /// occurrences have just been replaced, so a reader holding an answer
    /// about one of them knows it is stale.
    ///
    /// An open entry is analysed under its document's own path and version,
    /// which is exactly the analysis [`crate::analyse`] makes of that document,
    /// so the server publishes from it instead of running the front end over
    /// the same version a second time.
    ///
    /// A pending entry keeps its files indexed until it is settled. Their own
    /// text did not change, so their declarations and the sites of their
    /// occurrences are still right, and only what a use in them resolved to
    /// may be behind the edit. That is what lets a keystroke cost the open
    /// documents' analyses alone: in a library many programs read, every
    /// program and test is a reader of every file.
    pub fn refresh(&mut self, documents: &Documents, changed: &Path) -> Refreshed {
        // A deleted file is found under the key it had while it existed. A
        // buffer for a file nobody saved keeps the path as its key.
        let key = nvs_diagnostics::resolved_key(changed).unwrap_or_else(|| {
            let gone = nvs_diagnostics::folder_key(changed);
            if self.files.contains_key(&gone) || !self.readers_of(&gone).is_empty() {
                gone
            } else {
                changed.to_path_buf()
            }
        });
        self.change += 1;
        // An entry that panicked on a worker recorded no reads, so it is no
        // reader of its own file. Its file changed, so it waits again.
        if self.panicked.remove(&key) {
            self.queue_whole(key.clone());
        }
        // Only a job in flight compares its reads with this; once none is,
        // the record would outlive every reader of it.
        if self
            .workers
            .as_ref()
            .is_some_and(crate::workers::Pool::has_jobs)
        {
            self.changed.insert(key.clone(), self.change);
        }
        let readers = self.readers_of(&key);
        let mut now: Vec<PathBuf> = readers
            .iter()
            .filter(|entry| open_document(documents, entry).is_some())
            .cloned()
            .collect();
        // A file the index has never seen — one just opened, or one created
        // under a workspace root — is an entry point in its own right, and
        // nothing above found it because nothing had read it yet. An open file
        // that a pending entry owns is re-indexed by its own analysis.
        let reindexed = open_document(documents, &key).is_some();
        if reindexed {
            self.unlent.remove(&key);
            now.push(key.clone());
        }
        now.sort();
        now.dedup();
        let held: Vec<PathBuf> = readers
            .into_iter()
            .filter(|entry| !now.contains(entry))
            .collect();
        let before = self.files.get(&key).map(|indexed| indexed.rows.clone());
        let read_before = self.read_set(&key);

        let mut dropped = self.drop_owned(&now);
        if reindexed && let Some(indexed) = self.files.remove(&key) {
            self.unpost(&key, &indexed);
            dropped.push(key.clone());
        }
        dropped.sort();
        dropped.dedup();
        let mut analysed = Vec::new();
        for entry in now {
            self.unqueue(&entry);
            let Some(document) = open_document(documents, &entry) else {
                continue;
            };
            let Some(path) = document.path() else {
                continue;
            };
            let at = Entry { path, key: &entry };
            let taken = reindexed.then_some(key.as_path());
            if let Some(analysis) = self.absorb(documents, at, document.version(), taken) {
                analysed.push((document.uri().clone(), analysis));
            }
        }
        if reindexed {
            // An entry that owned no file kept no reads, so a graph it did not
            // record is taken to be the same. The `didOpen` before every edit
            // records one.
            let graph_moved = read_before.is_some() && read_before != self.read_set(&key);
            let after = self.files.get(&key).map(|indexed| &indexed.rows);
            match before {
                Some(before) if !graph_moved => {
                    if Some(before.digest()) != after.map(crate::surface::Rows::digest) {
                        let reached = self.reached_entries(&key, &before, after, &held);
                        self.queue_reached(reached);
                    }
                }
                _ => {
                    for entry in held {
                        self.queue_whole(entry);
                    }
                }
            }
            self.unposted_above.remove(&key);
        } else {
            self.mark_closed(documents, key, before, &dropped, held);
        }
        Refreshed { dropped, analysed }
    }

    /// A change to `key`, a file nobody has open, whose rows in the index were
    /// `before`. An open reader that owns the file indexed it again in this
    /// refresh, so the readers its moved rows reach wait now. Otherwise the
    /// file is marked in the change graph, and nothing waits until
    /// [`revalidate`](Self::revalidate). A file the index does not hold has
    /// no owner to index it, so every reader in `held` waits.
    fn mark_closed(
        &mut self,
        documents: &Documents,
        key: PathBuf,
        before: Option<crate::surface::Rows>,
        dropped: &[PathBuf],
        held: Vec<PathBuf>,
    ) {
        match before {
            Some(before) if dropped.contains(&key) => {
                let after = self.files.get(&key).map(|indexed| &indexed.rows);
                let rows = after.cloned();
                if Some(before.digest()) != after.map(crate::surface::Rows::digest) {
                    let reached = self.reached_entries(&key, &before, after, &held);
                    self.queue_reached(reached);
                }
                self.queue_text_readers(&key, &before, rows.as_ref());
                self.unposted_above.remove(&key);
            }
            Some(before) => {
                // A deleted file is forgotten in the change graph, since no
                // request loads it again to clear a mark. The index keeps
                // its own mark, so its readers still wait at revalidation.
                if key.exists() {
                    documents.mark(&key);
                } else {
                    documents.forget(&key);
                }
                self.marked.entry(key).or_insert(before);
            }
            None => {
                // A file nobody has read yet, such as one just created, is
                // read by every program with a folder it lies in, since a
                // program finds its classes by listing those folders.
                let listers: Vec<PathBuf> = self
                    .programs
                    .iter()
                    .filter(|(_, folders)| folders.iter().any(|(root, _)| key.starts_with(root)))
                    .map(|(entry, _)| entry.clone())
                    .collect();
                for entry in held.into_iter().chain(listers) {
                    self.queue_whole(entry);
                }
            }
        }
    }

    /// Queues, for each file a [`refresh`](Self::refresh) marked, the one
    /// turn that indexes it again: its owner's, for that file alone. A file
    /// that is gone sends every entry that read it to the queue, as before
    /// it had an owner. A file opened since was indexed by its own refresh.
    /// Once the owner's turn is over, the readers that its moved rows reach
    /// wait as well ([`reach_moved`](Self::reach_moved)).
    ///
    /// The server calls it on an idle turn and before a request that lists
    /// uses across files, and every settle calls it first. Returns whether an entry
    /// waits. A marked file whose text on disk is the text its record was built
    /// from queues nothing ([`unchanged_on_disk`](Self::unchanged_on_disk)),
    /// and costs one read and one hash. A file whose stamp moved costs one
    /// `metadata` call.
    pub fn revalidate(&mut self, documents: &Documents) -> bool {
        let marked = std::mem::take(&mut self.marked);
        let took_marks = !marked.is_empty();
        for (key, before) in marked {
            if open_document(documents, &key).is_some() {
                continue;
            }
            let owner = self.files.get(&key).map(|indexed| indexed.entry.clone());
            if self.unchanged_on_disk(documents, &key) {
                continue;
            }
            match owner {
                Some(owner) if key.exists() => {
                    self.rows_before
                        .entry(key.clone())
                        .or_insert_with(|| (owner.clone(), before));
                    self.queue_part(owner, BTreeSet::from([key]));
                }
                _ => {
                    for entry in self.readers_of(&key) {
                        self.queue_whole(entry);
                    }
                }
            }
        }
        self.reach_unwaited();
        self.unlend_parts(documents);
        if took_marks && self.pending.is_empty() {
            self.unmarked = true;
        }
        !self.pending.is_empty()
    }

    /// Takes out of each lender's partial turn the files it lends its
    /// `autoload` map to, and queues a turn of each such file in its place.
    ///
    /// A lender's partial turn resolves its whole program again to check a
    /// few files: on the large program, one edited class file read every
    /// file of the tree. The file borrows the lender's map, so its own
    /// analysis resolves only what it reaches. What that turn finds is filed
    /// under the lender ([`unlent`](Self::unlent)), so the lender still owns
    /// the file and the index's entries are the ones a cold build gives,
    /// whatever edits came before. The file keeps its record until its turn
    /// ([`drop_for_turn`](Self::drop_for_turn)), as in the lender's partial
    /// turn, so a request finds the turn that names what it asks about
    /// ([`next_reading`](Self::next_reading)). A file whose turn waits for its
    /// rows to move waits on its own turn now ([`reach_moved`](Self::reach_moved)).
    fn unlend_parts(&mut self, documents: &Documents) {
        let mut lent = Vec::new();
        for (entry, files) in &mut self.partial {
            let (own, taken): (BTreeSet<PathBuf>, BTreeSet<PathBuf>) =
                std::mem::take(files).into_iter().partition(|key| {
                    key == entry
                        || Reads::lender_for(documents, key)
                            .is_none_or(|lender| lender.entry() != entry.as_path())
                });
            *files = own;
            lent.extend(taken.into_iter().map(|key| (entry.clone(), key)));
        }
        for (entry, key) in lent {
            if self.partial.get(&entry).is_some_and(BTreeSet::is_empty) {
                self.unqueue(&entry);
            }
            if let Some((owner, _)) = self.rows_before.get_mut(&key) {
                key.clone_into(owner);
            }
            self.unlent.insert(key.clone(), entry);
            self.queue_whole(key);
        }
    }

    /// Whether the file at `key` has the text its record was built from: a
    /// mark that changed nothing, such as the close of a document that was
    /// never edited, queues no turn and starts no progress run.
    ///
    /// A record an open buffer built is always compared. A record built from
    /// the disk is compared when its stamp still matches the file, or when it
    /// has none because the file was written within `SETTLE` of the read. A
    /// watcher may report such a write after the index read it: FSEvents
    /// reports writes made just before the watch started. A record whose stamp
    /// moved is taken to be changed with no read, since a read here would be a
    /// second read of every file that changed.
    ///
    /// A compared file is read and hashed once, counted in
    /// [`work`](Self::work). Its mark is taken back and the text it read is
    /// kept, changed or not, so the owner's turn and every later analysis take
    /// that text and read no file for it. **Cost:** one `metadata` call per
    /// mark of a record built from the disk, and the kept text of a compared
    /// file until it is marked again.
    /// The hash of the text the record of the file at the canonical `key` was
    /// built from, where that text was read from the disk. `None` for a file
    /// with no record, or one an open buffer built.
    pub(crate) fn disk_content(&self, key: &Path) -> Option<Digest> {
        self.files
            .get(key)
            .filter(|indexed| !indexed.from_buffer)
            .map(|indexed| indexed.content)
    }

    fn unchanged_on_disk(&mut self, documents: &Documents, key: &Path) -> bool {
        let Some(indexed) = self.files.get(key) else {
            return false;
        };
        if !indexed.from_buffer
            && let Some(stamp) = indexed.stamp
            && !std::fs::metadata(key).is_ok_and(|metadata| stamp.matches(&metadata))
        {
            return false;
        }
        let content = indexed.content;
        let before = nvs_diagnostics::work::so_far();
        nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Read);
        let stamp = nvs_diagnostics::Stamp::of(key);
        let text = std::fs::read_to_string(key).ok();
        self.work.files += nvs_diagnostics::work::so_far() - before;
        let Some(text) = text else {
            return false;
        };
        if let Some(stamp) = stamp {
            documents.unmark(key, &text, stamp);
        }
        content_hash(text.as_bytes()) == content
    }

    /// For each marked file whose owner's turn is over, queues the readers
    /// that its moved rows reach, as a refresh of an open file does. A file
    /// the turn did not index again reaches every reader.
    fn reach_moved(&mut self) {
        self.reach_unwaited();
        if self.rows_before.is_empty() {
            return;
        }
        let done: Vec<PathBuf> = self
            .rows_before
            .iter()
            .filter(|(_, (owner, _))| !self.pending.contains(owner))
            .map(|(key, _)| key.clone())
            .collect();
        for key in done {
            let Some((_, before)) = self.rows_before.remove(&key) else {
                continue;
            };
            let after = self.files.get(&key).map(|indexed| &indexed.rows);
            let after_digest = after.map(crate::surface::Rows::digest);
            let rows = after.cloned();
            if after_digest != Some(before.digest()) {
                let readers = self.readers_of(&key);
                let reached = self.reached_entries(&key, &before, after, &readers);
                self.queue_reached(reached);
            }
            self.queue_text_readers(&key, &before, rows.as_ref());
            self.unposted_above.remove(&key);
            for (reader, read) in self.read_ahead.remove(&key).unwrap_or_default() {
                if after_digest != Some(read) {
                    self.queue_whole(reader);
                }
            }
        }
    }

    /// Queues whole each entry in [`read_ahead`](Self::read_ahead) under a
    /// file whose reach no longer waits, because its mark was dropped
    /// without a turn. Its rows after are not known, so the entry analyses
    /// again.
    fn reach_unwaited(&mut self) {
        if self.read_ahead.is_empty() {
            return;
        }
        let gone: Vec<PathBuf> = self
            .read_ahead
            .keys()
            .filter(|key| self.waiting_reach(key).is_none())
            .cloned()
            .collect();
        for key in gone {
            for (reader, _) in self.read_ahead.remove(&key).unwrap_or_default() {
                self.queue_whole(reader);
            }
        }
    }

    /// The files the last analysis of `entry` read, as a set, where it kept
    /// them.
    fn read_set(&self, entry: &Path) -> Option<BTreeSet<PathBuf>> {
        self.reads
            .get(entry)
            .map(|reads| reads.iter().cloned().collect())
    }

    /// Analyses the entry point whose turn is first in
    /// [`pending`](Self::pending) ([`turn_of`](Self::turn_of)), and returns
    /// whether any is left.
    ///
    /// An entry whose own file is already indexed and that owns no file is
    /// skipped. Its analysis would read the graph another entry already
    /// indexed, and [`absorb`](Self::absorb) keeps the first analysis that
    /// reaches a file. Where a library is shared by many programs, this skips
    /// most of the tree.
    pub fn settle_one(&mut self, documents: &Documents) -> bool {
        self.revalidate(documents);
        let entry = self
            .pending
            .first()
            .map(|first| self.turn_of(documents, first));
        let Some(entry) = entry.filter(|entry| self.pending.remove(entry)) else {
            // A rebuild of the type table a request started is an idle turn's
            // work, after the request was answered.
            if documents.rebuilding() {
                documents.rebuild();
                documents.settled(|path| self.files.contains_key(path));
            }
            return false;
        };
        if self.skips(&entry) {
            self.partial.remove(&entry);
            self.unlent.remove(&entry);
        } else {
            let before = self.drop_for_turn(&entry);
            self.analyse_here(documents, &entry);
            self.after_turn(&entry, before);
        }
        if self.pending.is_empty() {
            // The tree is settled, so a parse kept for a file no entry indexed
            // is a file that left it. A rebuild of the type table is checked
            // into first, so the settle moves to full tables.
            documents.rebuild();
            documents.settled(|path| self.files.contains_key(path));
            return false;
        }
        true
    }

    /// The entry whose turn comes when `first` is the first waiting entry in
    /// path order: the program that lends `first` its `autoload` map, while
    /// that program still waits, and otherwise `first`.
    ///
    /// A lender's graph holds most of the files it lends to, so its one
    /// resolution indexes them, and their own turns then skip them. Taken in
    /// path order, each class file under a root that sorts before its program
    /// resolved its own graph through the same map again: on the large
    /// program, seven entries loaded each file 3.5 times. The order stays
    /// fixed by the tree alone, so the index does not depend on timing. A
    /// lender never borrows, so this takes one step at most.
    fn turn_of(&self, documents: &Documents, first: &Path) -> PathBuf {
        Reads::lender_for(documents, first)
            .map(nvs_hir::lenders::Lender::entry)
            .filter(|program| *program != first && self.pending.contains(*program))
            .map_or_else(|| first.to_path_buf(), Path::to_path_buf)
    }

    /// Whether `entry`'s turn skips it: its own file is indexed and it owns
    /// no file, so its analysis would read a graph another entry indexed.
    fn skips(&self, entry: &Path) -> bool {
        self.panicked.contains(entry)
            || (self.files.contains_key(entry)
                && !self.unlent.contains_key(entry)
                && self.owned_by(entry).is_empty())
    }

    /// Whether the split cursor passes `entry`: it was split, its job
    /// panicked, or its own file is indexed or claimed and it owns no file.
    fn passed(&self, pool: &crate::workers::Pool, entry: &Path) -> bool {
        pool.is_split(entry)
            || self.panicked.contains(entry)
            || ((self.files.contains_key(entry) || pool.is_claimed(entry))
                && !self.unlent.contains_key(entry)
                && self.owned_by(entry).is_empty())
    }

    /// The entries whose job panicked on a worker since the last call, each
    /// once. The server logs each with its path.
    pub fn take_panicked(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.panic_log)
    }

    /// Analyses `entry` on this thread, through a snapshot of the store, and
    /// files what it found.
    fn analyse_here(&mut self, documents: &Documents, entry: &Path) {
        let snapshot = documents.snapshot();
        let version = snapshot.version_of(entry).unwrap_or(NO_BUFFER);
        documents.analysed_whole(entry);
        let (mut session, mut trees) = documents.caches();
        let files = &self.files;
        let (rows_before, pending) = (&self.rows_before, &self.pending);
        let at = Entry {
            path: entry,
            key: entry,
        };
        let analysed = analyse_entry(
            &snapshot,
            &mut session,
            &mut trees,
            at,
            version,
            |key| files.contains_key(key) || waits_for_its_owner(rows_before, pending, key, entry),
            true,
            true,
        );
        drop((session, trees));
        if let Some((_, analysis)) = analysed {
            self.merge(analysis);
        }
    }

    /// Analyses every entry in [`pending`](Self::pending). With workers, it
    /// waits for them to drain.
    pub fn settle(&mut self, documents: &Documents) {
        self.settle_until(documents, &mut || false);
    }

    /// [`settle`](Self::settle), asking `stop` between two filed results, or
    /// between two turns without workers. Returns `false` when `stop` said yes
    /// before the queue emptied. Every result filed so far stays filed, and the
    /// entries still waiting keep waiting, so the next settle goes on from
    /// there (`rule:ide/the-server-is-synchronous`).
    pub fn settle_until(&mut self, documents: &Documents, stop: &mut dyn FnMut() -> bool) -> bool {
        // An analysis reads a survey's parse and counts none, so the survey's
        // parses are this settle's work.
        self.work.parsed += documents.take_surveyed_parses();
        self.revalidate(documents);
        if let Some(mut pool) = self.workers.take() {
            let mut settled = true;
            while self.turns(documents, &mut pool) {
                if stop() {
                    settled = false;
                    break;
                }
                pool.wait();
            }
            self.workers = Some(pool);
            return settled;
        }
        while self.settle_one(documents) {
            if stop() {
                return false;
            }
        }
        true
    }

    /// Settles only the waiting entries a request about `names` reads, on
    /// this thread, asking `stop` after each turn
    /// (`rule:ide/the-server-is-synchronous`). Returns `false` when `stop`
    /// said yes first.
    ///
    /// A waiting file keeps its declarations, because its text did not change.
    /// Only what a use in it resolved to can be behind, and a use that could
    /// resolve to a name is a use the file's check made or missed under that
    /// name's last segment ([`by_short`](Self::by_short)). So an entry waits
    /// for this request when it is to index again a file posted under one of
    /// `names`, a string that writes one of them, or a file with no recorded
    /// uses. Every other entry keeps waiting for the workers. Each turn may
    /// queue more readers, so the next entry is chosen again after it. While
    /// an entry whose own file is not indexed yet waits, such as every entry
    /// of a first build, the whole queue is settled instead
    /// ([`settle_until`](Self::settle_until)), because that entry may index
    /// any name.
    ///
    /// A turn taken here is ahead of its turn in path order. Its result is
    /// filed as [`settle_one`](Self::settle_one) files it, and a worker's job
    /// for the same entry is dropped at the next [`advance`](Self::advance).
    ///
    /// **What it costs:** one look at each waiting entry, and one lookup per
    /// name before each turn, with no file read. Then the analyses of the
    /// entries it picks.
    pub fn settle_names(
        &mut self,
        documents: &Documents,
        names: &[&str],
        stop: &mut dyn FnMut() -> bool,
    ) -> bool {
        self.revalidate(documents);
        // An entry whose own file is not indexed yet may index any name, so
        // the whole queue is settled, on the workers where there are some.
        // That is every entry of a first build, and a file created since.
        if self
            .pending
            .iter()
            .any(|entry| !self.files.contains_key(entry) && !self.panicked.contains(entry))
        {
            return self.settle_until(documents, stop);
        }
        while let Some(entry) = self.next_reading(names) {
            self.pending.remove(&entry);
            if self.skips(&entry) {
                self.partial.remove(&entry);
                self.unlent.remove(&entry);
            } else {
                let before = self.drop_for_turn(&entry);
                self.analyse_here(documents, &entry);
                self.after_turn(&entry, before);
            }
            if stop() {
                return false;
            }
        }
        true
    }

    /// The first waiting entry, in path order, that a request about `names`
    /// reads, on [`settle_names`](Self::settle_names)' terms.
    fn next_reading(&self, names: &[&str]) -> Option<PathBuf> {
        let mut files = BTreeSet::new();
        for name in names.iter().copied().chain([UNRECORDED]) {
            self.posted_files(&self.by_short, name, &mut files);
            self.posted_files(&self.by_written, name, &mut files);
        }
        // A file changed on disk waits for its owner's turn, and until then
        // the index holds the declarations it had before. Every request that
        // reads declarations, `workspace/symbol` included, needs them current.
        files.extend(self.rows_before.keys().map(PathBuf::as_path));
        files
            .into_iter()
            .filter_map(|file| {
                if self.unlent.contains_key(file) && self.pending.contains(file) {
                    return self.pending.get(file);
                }
                let entry = &self.files.get(file)?.entry;
                let waits = self.pending.contains(entry)
                    && self
                        .partial
                        .get(entry)
                        .is_none_or(|reached| reached.contains(file));
                waits.then_some(entry)
            })
            .min()
            .cloned()
    }

    /// Makes this the index of a language server, whose live heap at rest is
    /// read (`rule:programs/memory-comes-back-to-its-baseline`): each shared
    /// looked-up name is copied when it is posted
    /// ([`share_looked_up`](Self::share_looked_up)).
    pub(crate) const fn rests(&mut self) {
        self.rests = true;
    }

    /// Settles the waiting entries on `count` worker threads from now on
    /// (`rule:ide/the-server-is-synchronous`). A count of zero is one per core
    /// but one, and at least one.
    pub fn use_workers(&mut self, count: usize) {
        self.workers = Some(if count == 0 {
            crate::workers::Pool::sized_to_the_machine()
        } else {
            crate::workers::Pool::new(count)
        });
    }

    /// Stops the workers and waits for each to end. Every entry that still
    /// waits is settled on the caller's thread from now on.
    pub fn stop_workers(&mut self) {
        if let Some(mut pool) = self.workers.take() {
            pool.stop();
        }
    }

    /// Stops every worker thread and waits for each to end. The pool stays, so
    /// the next job starts its workers again. The short idle calls it
    /// (`rule:programs/memory-comes-back-to-its-baseline`), and a settled
    /// index has stopped them already.
    pub fn rest_workers(&mut self) {
        if let Some(pool) = self.workers.as_mut() {
            pool.stop();
        }
    }

    /// How many worker threads run now. A settled index has none.
    #[must_use]
    pub fn workers_running(&self) -> usize {
        self.workers
            .as_ref()
            .map_or(0, crate::workers::Pool::running)
    }

    /// One step of settling without waiting: files every worker result whose
    /// turn has come, in entry path order, and sends the next entries to the
    /// workers. Returns whether any entry still waits. Without workers it is
    /// [`settle_one`](Self::settle_one).
    pub fn advance(&mut self, documents: &Documents) -> bool {
        self.revalidate(documents);
        let Some(mut pool) = self.workers.take() else {
            return self.settle_one(documents);
        };
        pool.collect();
        let left = self.turns(documents, &mut pool);
        self.workers = Some(pool);
        left
    }

    /// The side worker results arrive on, for a caller that waits on it beside
    /// other input. `None` without workers.
    pub(crate) fn results(&self) -> Option<crossbeam_channel::Receiver<crate::workers::Done>> {
        self.workers.as_ref().map(crate::workers::Pool::results)
    }

    /// Keeps a result a caller took off [`results`](Self::results) until its
    /// turn.
    pub(crate) fn receive(&mut self, done: crate::workers::Done) {
        if let Some(pool) = &mut self.workers {
            pool.receive(done);
        }
    }

    /// Takes the waiting entries in path order, as [`settle_one`] does, until
    /// the first one whose result has not arrived. Returns whether any entry
    /// still waits, after sending as many jobs as the pool has room for.
    ///
    /// Each turn is the serial loop's turn, made on the state every earlier
    /// turn left, so the index is the one [`settle_one`] builds. A result is
    /// analysed again here when something it relied on moved since its job
    /// was sent: a file it read was refreshed, or a file it took as indexed
    /// was dropped since.
    ///
    /// [`settle_one`]: Self::settle_one
    fn turns(&mut self, documents: &Documents, pool: &mut crate::workers::Pool) -> bool {
        // An entry a refresh took out of the queue keeps no claim.
        pool.retain(|entry| self.pending.contains(entry));
        loop {
            self.work += pool.take_work();
            // Filed before the next job is sent, so that job reads them.
            for made in pool.take_parses() {
                documents.file_parses(made);
            }
            for reads in pool.take_reads() {
                documents.file_reads(reads);
            }
            for entry in pool.take_panicked() {
                if self.panicked.insert(entry.clone()) {
                    self.panic_log.push(entry);
                }
            }
            let Some(head) = self
                .pending
                .first()
                .map(|first| self.turn_of(documents, first))
            else {
                pool.stop();
                self.changed = FxHashMap::default();
                documents.unshare_parses();
                documents.rebuild();
                documents.settled(|path| self.files.contains_key(path));
                return false;
            };
            if let Some((change, parts)) = pool.take(&head) {
                self.file_parts(documents, &head, change, parts);
                continue;
            }
            if pool.is_running(&head) {
                break;
            }
            if self.skips(&head) {
                self.unqueue(&head);
                continue;
            }
            match self.send(documents, pool, &head) {
                Sent::Plan | Sent::Parts => break,
                Sent::Nothing | Sent::Failed => {
                    self.pending.remove(&head);
                    let before = self.drop_for_turn(&head);
                    self.analyse_here(documents, &head);
                    self.after_turn(&head, before);
                }
            }
        }
        // Entries ahead of their turn are split too, in path order, and each
        // only once every entry before it was. One whose own file is indexed
        // or claimed and that owns nothing is left for its turn, which skips
        // it unless an earlier turn dropped that file.
        while pool.has_room() {
            let next = match &pool.cursor {
                Some(cursor) => self
                    .pending
                    .range::<PathBuf, _>((
                        std::ops::Bound::Excluded(cursor),
                        std::ops::Bound::Unbounded,
                    ))
                    .next()
                    .cloned(),
                None => self.pending.first().cloned(),
            };
            let Some(next) = next else {
                break;
            };
            // The program that lends `next` its map is split first, as its
            // turn comes first ([`turn_of`](Self::turn_of)).
            let turn = self.turn_of(documents, &next);
            let mut sent = None;
            for entry in [&turn, &next] {
                if pool.is_planning(entry) {
                    sent = Some(Sent::Plan);
                    break;
                }
                if !self.passed(pool, entry) {
                    let now = self.send(documents, pool, entry);
                    if matches!(now, Sent::Plan | Sent::Failed) {
                        sent = Some(now);
                        break;
                    }
                }
            }
            if sent.is_some() {
                break;
            }
            pool.cursor = Some(next);
        }
        // Entries past the cursor whose graph nobody knows are planned now,
        // in path order, in the room the split left. A plan claims nothing,
        // so the order of filing does not change. They start once one plan
        // came back, whose parses the next plans read. An entry whose own
        // file a known graph reaches is left for its turn, which most often
        // skips it. So is one that borrows the `autoload` map of a waiting
        // program whose graph is not known yet: that program's plan most
        // often loads it, and a plan of its own beside that one would parse
        // the same files on a second worker.
        while pool.has_room_to_plan() {
            let after = pool.plan_cursor.as_ref().max(pool.cursor.as_ref());
            let next = match after {
                Some(after) => self
                    .pending
                    .range::<PathBuf, _>((
                        std::ops::Bound::Excluded(after),
                        std::ops::Bound::Unbounded,
                    ))
                    .next()
                    .cloned(),
                None => self.pending.first().cloned(),
            };
            let Some(next) = next else {
                break;
            };
            let known = pool.is_sent(&next)
                || self.panicked.contains(&next)
                || pool.graph(&next).is_some()
                || self.reads.contains_key(&next)
                || self.files.contains_key(&next)
                || pool.is_reached(&next)
                || Reads::lender_for(documents, &next).is_some_and(|lender| {
                    let program = lender.entry();
                    self.pending.contains(program)
                        && pool.graph(program).is_none()
                        && !self.reads.contains_key(program)
                });
            if !known && !matches!(self.send(documents, pool, &next), Sent::Plan) {
                break;
            }
            pool.plan_cursor = Some(next);
        }
        true
    }

    /// Sends `entry` to the workers. An entry whose graph is unknown is sent
    /// as a plan. Otherwise the graph's files that no other entry indexed and
    /// no entry in flight claims are split into one part per worker, in path
    /// order. A graph with a file the server holds no parse of is one part.
    ///
    /// The graph is the one the index kept for the entry's last analysis, else
    /// the one its plan returned. A graph that moved since leaves a file out
    /// of every part or puts in one the entry does not load, and its turn then
    /// analyses it on this thread ([`file_parts`](Self::file_parts)).
    fn send(&self, documents: &Documents, pool: &mut crate::workers::Pool, entry: &Path) -> Sent {
        // A pool that runs no worker yet pins the whole tree first, so a parse
        // a worker makes is at the id the server gives the same file.
        let tree: Vec<&Path> = if pool.running() == 0 {
            self.pending
                .iter()
                .chain(self.files.keys())
                .map(PathBuf::as_path)
                .collect()
        } else {
            vec![entry]
        };
        let parses = documents.share_parses(tree);
        let job = |task, part, reads| {
            let snapshot = documents.snapshot();
            let version = snapshot.version_of(entry).unwrap_or(NO_BUFFER);
            crate::workers::Job {
                entry: entry.to_path_buf(),
                snapshot,
                version,
                task,
                part,
                change: self.change,
                parses: parses.clone(),
                reads,
            }
        };
        let (graph, planned) = match self.reads.get(entry) {
            Some(reads) => (reads.as_slice(), false),
            None => match pool.graph(entry) {
                Some(graph) => (graph, true),
                None => {
                    let plan = job(crate::workers::Task::Plan, 0, Carried::default());
                    return if pool.send_plan(plan) {
                        Sent::Plan
                    } else {
                        Sent::Failed
                    };
                }
            },
        };
        // A partial entry checks again only the files the edit reached, and
        // its other files keep their records.
        let owned = match self.partial.get(entry) {
            Some(reached) => reached.iter().cloned().collect(),
            None if self.unlent.contains_key(entry) => vec![entry.to_path_buf()],
            None => self.owned_by(entry),
        };
        let mut free: Vec<PathBuf> = graph
            .iter()
            .filter(|file| {
                (!self.files.contains_key(*file) || owned.contains(file))
                    && !pool.is_claimed(file)
                    && !waits_for_its_owner(&self.rows_before, &self.pending, file, entry)
            })
            .cloned()
            .collect();
        free.sort();
        free.dedup();
        let held = graph.iter().all(|file| parses.holds(file));
        // The plan's resolution, which every part shares, where the graph is
        // the plan's and nothing changed since it ran.
        let resolution = if planned {
            pool.take_resolution(entry, self.change)
        } else {
            None
        };
        if free.is_empty() {
            return Sent::Nothing;
        }
        // A graph the server has not parsed all of, as on a warm start, goes
        // as one part: every part loads the whole graph, so two parts would
        // parse each missing file twice.
        let size = if held {
            free.len()
                .div_ceil(pool.size().min(free.len()))
                .min(PART_FILES)
        } else {
            free.len()
        };
        let jobs = free
            .chunks(size)
            .enumerate()
            .map(|(part, files)| {
                let reads = documents.carry_reads(files.iter().map(PathBuf::as_path));
                let files: FxHashSet<PathBuf> = files.iter().cloned().collect();
                job(
                    crate::workers::Task::Part(Arc::new(files), resolution.clone()),
                    part,
                    reads,
                )
            })
            .collect();
        if pool.send_parts(jobs, free) {
            Sent::Parts
        } else {
            Sent::Failed
        }
    }

    /// Files the parts of the entry whose turn it is, as [`settle_one`] would
    /// have filed its own analysis.
    ///
    /// The parts are joined into one analysis: each part's records, and the
    /// first part's reads. A file the graph loaded that no part recorded and
    /// the index does not hold, because the graph moved or an earlier entry's
    /// result was not filed, sends the entry to this thread's analysis. A
    /// result that read a file changed since it was sent keeps every record
    /// but that file's ([`keep_green`](Self::keep_green)), and its work is
    /// counted once.
    ///
    /// [`settle_one`]: Self::settle_one
    fn file_parts(
        &mut self,
        documents: &Documents,
        entry: &Path,
        change: u64,
        parts: Vec<Option<Analysis>>,
    ) {
        for analysis in parts.iter().flatten() {
            self.work += analysis.work;
        }
        let Some((parts, moved, read_ahead)) = self.keep_green(entry, change, parts) else {
            // Nothing it recorded is still green: it stays waiting, and its
            // next turn sends it again.
            return;
        };
        self.pending.remove(entry);
        if self.skips(entry) {
            self.partial.remove(entry);
            self.unlent.remove(entry);
            return;
        }
        let reached = self.partial.get(entry).cloned().unwrap_or_default();
        let before = self.drop_for_turn(entry);
        if parts.iter().all(Option::is_none) {
            return;
        }
        if parts.iter().any(Option::is_none) {
            self.analyse_here(documents, entry);
            self.after_turn(entry, before);
            return;
        }
        for (key, rows) in read_ahead {
            self.read_ahead
                .entry(key)
                .or_default()
                .push((entry.to_path_buf(), rows));
        }
        let mut records: Vec<(PathBuf, Indexed)> = Vec::new();
        let mut loaded: Vec<SharedReads> = Vec::new();
        let mut reads: Option<SharedReads> = None;
        let mut folders = None;
        for part in parts.into_iter().flatten() {
            if reads.is_none() {
                reads = Some((Arc::clone(&part.reads), part.loaded));
                folders = part.folders;
            }
            records.extend(part.records);
            // The parts of one plan share their reads, which are walked once.
            if !loaded
                .iter()
                .any(|(seen, _)| Arc::ptr_eq(seen, &part.reads))
            {
                loaded.push((part.reads, part.loaded));
            }
        }
        let recorded: FxHashSet<&PathBuf> = records.iter().map(|(key, _)| key).collect();
        let is_moved = |key: &PathBuf| moved.iter().any(|(at, _)| at == key);
        // A file the result took as indexed, because no part recorded it, or
        // recorded with an old text, that the index no longer holds. One this
        // turn dropped or that changed is indexed again at the entry's next turn,
        // and any other sends the entry to this thread's analysis.
        let lost: BTreeSet<PathBuf> = loaded
            .iter()
            .flat_map(|(keys, count)| &keys[..*count])
            .chain(moved.iter().map(|(key, _)| key))
            .filter(|key| {
                !recorded.contains(key)
                    && !self.files.contains_key(*key)
                    && !waits_for_its_owner(&self.rows_before, &self.pending, key, entry)
            })
            .cloned()
            .collect();
        if lost
            .iter()
            .any(|key| !reached.contains(key) && !is_moved(key))
        {
            self.analyse_here(documents, entry);
            self.after_turn(entry, before);
            return;
        }
        let again: BTreeSet<PathBuf> = lost
            .into_iter()
            .filter(|key| reached.contains(key) || is_moved(key))
            .collect();
        let (reads, loaded) = reads.unwrap_or_else(|| (Arc::from([]), 0));
        // In the order the graph loaded them, which is the serial analysis's.
        let order: FxHashMap<&PathBuf, usize> = reads
            .iter()
            .enumerate()
            .map(|(at, key)| (key, at))
            .collect();
        records.sort_by_key(|(key, _)| order.get(key).copied().unwrap_or(usize::MAX));
        // Queued before the filing, so the reach of a moved file this entry
        // owns waits for its next turn.
        self.requeue_moved(entry, moved, again);
        self.merge(Analysis {
            entry: entry.to_path_buf(),
            records,
            reads,
            loaded,
            folders,
            skipped_rows: Vec::new(),
            work: Work::default(),
        });
        self.after_turn(entry, before);
    }

    /// The parts of `entry`'s result sent at `change`, with the record of each
    /// file that changed since taken out, and those files with the rows their
    /// records had. A record of a file that did not change was checked against
    /// what it read then, and is kept: a moved row it read reaches it once the
    /// changed file is indexed again ([`requeue_moved`](Self::requeue_moved)).
    ///
    /// A changed file the result read and did not record is reached from its
    /// owner's turn, which compares the rows the file had before it changed
    /// with its rows after. That reach covers this result only where it read
    /// those rows before. A job sent before the change can read the file
    /// after it, and a write and a write back can come between the job's
    /// send and its read. The result then read rows the reach never
    /// compares, and a reach that sees no move would leave its records stale
    /// for good. So the result is kept with the rows it read, and once the
    /// owner's turn is over, the entry waits whole unless those are the
    /// file's rows after ([`read_ahead`](Self::read_ahead)). A burst of
    /// changes then analyses each reader once, as the same changes one by
    /// one do.
    ///
    /// The same holds for a changed file the result did record. Its record is
    /// taken out, and the rows it had are where the file's reach starts. A
    /// reach of that file that already waits starts from its own rows, so a
    /// result whose taken rows differ from them is not kept.
    ///
    /// `None` when a result is not kept: no record is left once the changed
    /// files' are taken out, it read a changed file whose reach no longer
    /// waits or whose rows it did not keep, or a taken record's rows are not
    /// the waiting reach's. Its next turn then sends it again. The third
    /// value is each changed file the result read in rows other than the
    /// waiting reach's, with those rows. **Cost:** one digest comparison per
    /// changed file read, and in the rare orders above one more analysis of
    /// the entry.
    fn keep_green(
        &self,
        entry: &Path,
        change: u64,
        mut parts: Vec<Option<Analysis>>,
    ) -> Option<(Vec<Option<Analysis>>, Moved, ReadAhead)> {
        let moved = |key: &Path| self.changed.get(key).is_some_and(|at| *at > change);
        let read_moved = moved(entry)
            || parts
                .iter()
                .flatten()
                .any(|analysis| analysis.reads.iter().any(|read| moved(read)));
        if !read_moved {
            return Some((parts, Vec::new(), Vec::new()));
        }
        let mut taken: Moved = Vec::new();
        for analysis in parts.iter_mut().flatten() {
            let (stale, green): (Vec<_>, Vec<_>) = std::mem::take(&mut analysis.records)
                .into_iter()
                .partition(|(key, _)| moved(key));
            analysis.records = green;
            taken.extend(stale.into_iter().map(|(key, indexed)| (key, indexed.rows)));
        }
        let left = parts
            .iter()
            .flatten()
            .any(|analysis| !analysis.records.is_empty());
        // A changed file another entry owns is reached from its owner's turn,
        // which reads this entry's reads once it is filed. Where that turn is
        // over, or the result read no rows of the file, the rows it read are
        // lost. Where the result read other rows than the reach starts from,
        // the entry is noted, and the owner's turn checks them against the
        // rows after.
        let mut read_ahead: ReadAhead = Vec::new();
        let unrecorded_reach_is_waiting = parts.iter().flatten().all(|analysis| {
            analysis.reads.iter().enumerate().all(|(at, read)| {
                if !moved(read) || taken.iter().any(|(key, _)| key == read) {
                    return true;
                }
                let (Some(before), Some(rows)) = (
                    self.waiting_reach(read),
                    analysis.skipped_rows.get(at).copied().flatten(),
                ) else {
                    return false;
                };
                if rows != before.digest() {
                    read_ahead.push((read.clone(), rows));
                }
                true
            })
        });
        // A taken record is reached once its file is indexed again, from the
        // rows `requeue_moved` keeps. A reach that already waits keeps its own
        // rows, and where those differ from the rows this result read, the
        // reach compares rows the kept records never read. A write and a
        // write back during the job do that: the reach sees no move, and a
        // use the result missed stays missed. Such a result is sent again.
        let taken_reach_is_the_same = taken.iter().all(|(key, rows)| {
            self.waiting_reach(key)
                .is_none_or(|before| before.digest() == rows.digest())
        });
        (left && unrecorded_reach_is_waiting && taken_reach_is_the_same)
            .then_some((parts, taken, read_ahead))
    }

    /// The rows the waiting reach of the changed file `key` compares with its
    /// rows after: those its owner's turn started from, else those a mark
    /// kept until [`revalidate`](Self::revalidate) hands them to that turn.
    /// `None` when no reach of `key` waits.
    fn waiting_reach(&self, key: &Path) -> Option<&crate::surface::Rows> {
        self.rows_before
            .get(key)
            .map(|(_, rows)| rows)
            .or_else(|| self.marked.get(key))
    }

    /// Before `entry`'s result is filed without the records in `moved`, of
    /// files that changed while it was analysed: its next turn indexes `again`
    /// alone, and the readers the moved rows of a file in `moved` reach wait
    /// after it ([`reach_moved`](Self::reach_moved)). Until that turn is over,
    /// no entry indexes a file in `again`, and its row in
    /// [`rows_before`](Self::rows_before) keeps an open entry's refresh from
    /// taking it ([`absorb`](Self::absorb)), even when a refresh queues the
    /// owner whole.
    fn requeue_moved(&mut self, entry: &Path, moved: Moved, again: BTreeSet<PathBuf>) {
        for (key, rows) in moved {
            if again.contains(&key) {
                self.rows_before
                    .entry(key)
                    .or_insert_with(|| (entry.to_path_buf(), rows));
            }
        }
        if !again.is_empty() {
            self.queue_part(entry.to_path_buf(), again);
        }
    }

    /// The entry points that are waiting for [`settle_one`](Self::settle_one),
    /// in path order.
    #[must_use]
    pub fn pending(&self) -> &BTreeSet<PathBuf> {
        &self.pending
    }

    /// The files every analysis since the last [`take_work`](Self::take_work)
    /// parsed, and the files whose bodies it checked, summed.
    #[must_use]
    pub fn work(&self) -> Work {
        let mut work = self.work;
        work += *self.counted.lock();
        work
    }

    /// [`work`](Self::work), and the count starts again from zero.
    pub fn take_work(&mut self) -> Work {
        let mut work = std::mem::take(&mut self.work);
        work += std::mem::take(self.counted.get_mut());
        work
    }

    /// Adds `work` to [`work`](Self::work), for an analysis a reader of this
    /// index ran over its files without changing it.
    pub(crate) fn count(&self, work: Work) {
        *self.counted.lock() += work;
    }

    /// How many errors the indexed file at the key `path` has under `kind`, a
    /// code or, for an error without one, its message. Zero for a file the
    /// index does not hold.
    pub(crate) fn error_count(&self, path: &Path, kind: &str) -> u32 {
        self.files.get(path).map_or(0, |indexed| {
            indexed
                .error_counts
                .iter()
                .find(|(counted, _)| counted == kind)
                .map_or(0, |(_, count)| *count)
        })
    }

    /// The entry point whose analysis indexed the file at the key `path`, or
    /// `None` for a file the index does not hold. Its `error_counts` come
    /// from that analysis, so `crate::refactor` analyses this entry to count
    /// the file's errors after an edit.
    pub(crate) fn entry_of(&self, path: &Path) -> Option<&Path> {
        self.files.get(path).map(|indexed| indexed.entry.as_path())
    }

    /// Every file the analysis of `entry` read, that entry included, or none
    /// for an entry the index keeps no reads of.
    pub(crate) fn reads_of(&self, entry: &Path) -> &[PathBuf] {
        self.reads.get(entry).map_or(&[], Vec::as_slice)
    }

    /// The indexed files whose check read a row that moves when the file under
    /// `key` gets the rows `new`, `key` left out, or `None` where every file of
    /// every entry that read `key` must be checked again. It is `None` for a
    /// file the index does not hold, for a moved graph row or attribute, and
    /// where a reader owns a file whose uses were not recorded.
    pub(crate) fn reached_files(
        &self,
        key: &Path,
        new: &crate::surface::Rows,
    ) -> Option<BTreeSet<PathBuf>> {
        let old = &self.files.get(key)?.rows;
        let files = self.reached_by(key, old, new)?;
        let readers = self.readers_of(key);
        let unrecorded = readers.iter().any(|reader| {
            self.owned_by(reader).iter().any(|file| {
                self.files
                    .get(file)
                    .is_some_and(|indexed| indexed.uses.is_none())
            })
        });
        if unrecorded {
            return None;
        }
        Some(files.into_iter().map(Path::to_path_buf).collect())
    }

    /// Drops every file the entries in `entries` indexed, and their reads, and
    /// returns the files in path order.
    fn drop_owned(&mut self, entries: &[PathBuf]) -> Vec<PathBuf> {
        let mut stale: Vec<PathBuf> = entries
            .iter()
            .flat_map(|entry| self.owned_by(entry))
            .collect();
        stale.sort();
        stale.dedup();
        for path in &stale {
            if let Some(indexed) = self.files.remove(path) {
                self.unpost(path, &indexed);
            }
        }
        for entry in entries {
            self.reads.remove(entry);
            self.programs.remove(entry);
        }
        stale
    }

    /// The files `entry` indexed, in path order.
    ///
    /// Every file an entry indexed is one its analysis read, so its reads are
    /// the only files to look at, and an entry that indexed none has no reads
    /// kept. Looking through every file of the index instead cost one pass
    /// over the whole index per settled entry, which grows with the square of
    /// the tree.
    fn owned_by(&self, entry: &Path) -> Vec<PathBuf> {
        self.reads.get(entry).map_or_else(Vec::new, |reads| {
            reads
                .iter()
                .filter(|read| {
                    self.files
                        .get(*read)
                        .is_some_and(|indexed| indexed.entry == entry)
                })
                .cloned()
                .collect()
        })
    }

    /// The entry points whose analysis read `path`, in path order.
    ///
    /// `crate::rename` reads it when a file moves: every `require` that names
    /// the file is in a graph one of these entries loads.
    #[must_use]
    pub fn readers(&self, path: &Path) -> Vec<PathBuf> {
        self.readers_of(&canonical_key(path))
    }

    /// The programs whose analysis read `path`, in path order, each with the
    /// features the file has in that program.
    ///
    /// A program's own entry has every feature, and so does a file outside
    /// all of its folders, which it reached through `require`
    /// ([`nvs_hir::autoload::features_in`]). An entry analysed with another
    /// program's map is not a program and is left out. The lens on a
    /// `#[Route]`, `#[Command]` or `#[Test]` method reads it.
    #[must_use]
    pub fn programs_reaching(&self, path: &Path) -> Vec<(PathBuf, Features)> {
        let key = canonical_key(path);
        self.readers_of(&key)
            .into_iter()
            .filter_map(|entry| {
                let folders = self.programs.get(&entry)?;
                let features = if entry == key {
                    Features::every()
                } else {
                    nvs_hir::autoload::features_in(folders, &key)
                };
                Some((entry, features))
            })
            .collect()
    }

    /// The entry points whose analysis read `key`, in path order.
    fn readers_of(&self, key: &Path) -> Vec<PathBuf> {
        self.reads
            .iter()
            .filter(|(_, reads)| reads.iter().any(|read| read == key))
            .map(|(entry, _)| entry.clone())
            .collect()
    }

    /// Queues, for an edit of `key`'s text, each file whose check output
    /// read that whole text, `key` left out: the files whose diagnostics
    /// point into it (`Owner::~`, `crate::file_key`). Each one's owner
    /// analyses it alone again. Its rows may not have moved, since a row
    /// holds no position, so this is apart from what the moved rows reach.
    /// `old` and `new` are the file's rows before and after the edit, and a
    /// class each one declares names the read. **Cost:** one postings
    /// lookup per class the file declares.
    fn queue_text_readers(
        &mut self,
        key: &Path,
        old: &crate::surface::Rows,
        new: Option<&crate::surface::Rows>,
    ) {
        let mut files: BTreeSet<&Path> = BTreeSet::new();
        let rows = old
            .as_slice()
            .iter()
            .chain(new.into_iter().flat_map(crate::surface::Rows::as_slice));
        for row in rows {
            if row.kind == crate::surface::Kind::Header && !row.symbol.contains("::") {
                let name = format!("{}::~", row.symbol);
                self.posted_files(&self.by_used, &name, &mut files);
            }
        }
        files.remove(key);
        let mut entries: BTreeMap<PathBuf, BTreeSet<PathBuf>> = BTreeMap::new();
        for file in files {
            if let Some(indexed) = self.files.get(file) {
                entries
                    .entry(indexed.entry.clone())
                    .or_default()
                    .insert(file.to_path_buf());
            }
        }
        for (entry, files) in entries {
            self.queue_part(entry, files);
        }
    }

    /// The entries among `readers` that own a file which an edit of `key`
    /// from `old` to `new` rows reaches, in path order, each with the files it
    /// owns that the edit reaches, or `None` where it is analysed whole.
    ///
    /// A file is reached when its check output's key reads a row the edit
    /// moved (`crate::file_key`): a name it used, a name it failed to find
    /// that may now be found, a row of a class above a class it declares, or
    /// the shape of a class below a class it read the classes below of.
    /// A graph row or an attribute that moved, and no new rows, reach every
    /// reader: routes, commands, links and the graph are read across the
    /// whole graph. A reader that owns a file with no recorded uses is
    /// always analysed whole. `readers` is in path order.
    fn reached_entries(
        &self,
        key: &Path,
        old: &crate::surface::Rows,
        new: Option<&crate::surface::Rows>,
        readers: &[PathBuf],
    ) -> Vec<(PathBuf, Option<BTreeSet<PathBuf>>)> {
        let every = || readers.iter().map(|entry| (entry.clone(), None)).collect();
        let Some(files) = new.and_then(|new| self.reached_by(key, old, new)) else {
            return every();
        };
        let mut entries: BTreeMap<&Path, Option<BTreeSet<PathBuf>>> = BTreeMap::new();
        for file in files {
            if let Some(indexed) = self.files.get(file) {
                let reached = entries
                    .entry(indexed.entry.as_path())
                    .or_insert_with(|| Some(BTreeSet::new()));
                if let Some(reached) = reached {
                    reached.insert(file.to_path_buf());
                }
            }
        }
        for reader in readers {
            if self.owned_by(reader).iter().any(|file| {
                self.files
                    .get(file)
                    .is_some_and(|indexed| indexed.uses.is_none())
            }) {
                entries.insert(reader, None);
            }
        }
        readers
            .iter()
            .filter_map(|reader| {
                let reached = entries.remove(reader.as_path())?;
                Some((reader.clone(), reached))
            })
            .collect()
    }

    /// The files whose check output read a row the edit of `key` from `old`
    /// to `new` rows moved, `key` left out, or `None` for a moved graph row
    /// or attribute, which every reader reads.
    fn reached_by<'s>(
        &'s self,
        key: &Path,
        old: &crate::surface::Rows,
        new: &crate::surface::Rows,
    ) -> Option<BTreeSet<&'s Path>> {
        use crate::surface::{How, Kind};
        let changes = crate::surface::diff(old, new);
        if changes
            .iter()
            .any(|change| matches!(change.kind, Kind::Graph | Kind::Attributes))
        {
            return None;
        }
        let mut files: BTreeSet<&Path> = BTreeSet::new();
        for change in &changes {
            let member = !matches!(change.kind, Kind::Header | Kind::Cases | Kind::Properties);
            let class = if member {
                owner_of(&change.symbol).unwrap_or(&change.symbol)
            } else {
                change.symbol.as_str()
            };
            let (below, declaring) = self.below(class);
            files.extend(declaring);
            // A read of the classes at or below a class `A`, `A::<`, has each
            // one's header, and `A::<m` which of them declare `m` and how. So
            // a header reaches the readers of `A::<` and `::<`, and a method
            // or constant `m` added or removed the readers of `A::<m`, for
            // every class `A` above it, in the graph before the edit and
            // after it. Any member added or removed reaches the readers of
            // its class's list of members, `Owner::*`. A header reaches the
            // readers of the classes of each namespace it is in, `Ns::\<`, too.
            if change.kind == Kind::Header {
                for top in self.above_before_and_after(key, class) {
                    self.posted_files(&self.by_used, &format!("{top}::<"), &mut files);
                }
                self.posted_files(&self.by_used, "::<", &mut files);
                let mut namespace = class;
                while let Some((outer, _)) = namespace.rsplit_once('\\') {
                    self.posted_files(&self.by_used, &format!("{outer}::\\<"), &mut files);
                    namespace = outer;
                }
            } else if member
                && change.how != How::Changed
                && let Some((_, name)) = change.symbol.split_once("::")
            {
                self.posted_files(&self.by_used, &format!("{class}::*"), &mut files);
                if matches!(
                    change.kind,
                    Kind::Method | Kind::AbstractMethod | Kind::Constant
                ) {
                    for top in self.above_before_and_after(key, class) {
                        self.posted_files(&self.by_used, &format!("{top}::<{name}"), &mut files);
                    }
                }
            }
            match change.kind {
                Kind::Header => {
                    self.posted_files(&self.by_used, class, &mut files);
                    self.posted_files(&self.by_used_on, class, &mut files);
                    self.posted_files(&self.by_missed, class, &mut files);
                    for receiver in std::iter::once(class).chain(below.iter().map(String::as_str)) {
                        self.posted_files(&self.by_missed_on, receiver, &mut files);
                    }
                }
                Kind::Cases => self.posted_files(&self.by_used, class, &mut files),
                Kind::Properties => {
                    self.posted_files(&self.by_used, &format!("{class}::$"), &mut files)
                }
                _ => {
                    self.posted_files(&self.by_used, &change.symbol, &mut files);
                    if change.how != How::Changed
                        && let Some((_, name)) = change.symbol.split_once("::")
                    {
                        self.posted_files(&self.by_missed, &format!("::{name}"), &mut files);
                        for receiver in
                            std::iter::once(class).chain(below.iter().map(String::as_str))
                        {
                            self.posted_files(
                                &self.by_missed,
                                &format!("{receiver}::{name}"),
                                &mut files,
                            );
                        }
                    }
                }
            }
        }
        files.remove(key);
        Some(files)
    }

    /// Queues `entry` for a whole analysis.
    fn queue_whole(&mut self, entry: PathBuf) {
        self.partial.remove(&entry);
        self.pending.insert(entry);
    }

    /// Queues `entry` to analyse again only the files in `reached`, which it
    /// owns. An entry already waiting for a whole analysis stays whole.
    fn queue_part(&mut self, entry: PathBuf, reached: BTreeSet<PathBuf>) {
        if self.pending.contains(&entry) && !self.partial.contains_key(&entry) {
            return;
        }
        self.partial
            .entry(entry.clone())
            .or_default()
            .extend(reached);
        self.pending.insert(entry);
    }

    /// Queues each of `reached` as [`reached_entries`](Self::reached_entries)
    /// gave it.
    fn queue_reached(&mut self, reached: Vec<(PathBuf, Option<BTreeSet<PathBuf>>)>) {
        for (entry, files) in reached {
            match files {
                Some(files) => self.queue_part(entry, files),
                None => self.queue_whole(entry),
            }
        }
    }

    /// Takes `entry` out of the queue, whole or partial.
    fn unqueue(&mut self, entry: &Path) {
        self.partial.remove(entry);
        self.unlent.remove(entry);
        self.pending.remove(entry);
    }

    /// Drops what `entry`'s turn analyses again: the files a partial queueing
    /// reached that it still owns, or else every file it owns. The turn of a
    /// file its lender lends to drops that file's record alone
    /// ([`unlent`](Self::unlent)). Returns the files it read before, where the
    /// turn is partial.
    fn drop_for_turn(&mut self, entry: &Path) -> Option<BTreeSet<PathBuf>> {
        if let Some(lender) = self.unlent.get(entry) {
            if self
                .files
                .get(entry)
                .is_some_and(|indexed| indexed.entry == *lender)
                && let Some(indexed) = self.files.remove(entry)
            {
                self.unpost(entry, &indexed);
            }
            return None;
        }
        let Some(reached) = self.partial.remove(entry) else {
            self.drop_owned(&[entry.to_path_buf()]);
            return None;
        };
        let before = self.read_set(entry);
        for path in reached {
            if self
                .files
                .get(&path)
                .is_some_and(|indexed| indexed.entry == entry)
                && let Some(indexed) = self.files.remove(&path)
            {
                self.unpost(&path, &indexed);
            }
        }
        before
    }

    /// After a partial turn of `entry`: where its analysis read other files
    /// than before, every entry that reads a file it owns waits for a whole
    /// analysis, as a graph that moved does in a refresh.
    fn after_turn(&mut self, entry: &Path, before: Option<BTreeSet<PathBuf>>) {
        let Some(before) = before else {
            return;
        };
        if self.read_set(entry).is_none_or(|now| now == before) {
            return;
        }
        let mut readers = BTreeSet::new();
        for file in self.owned_by(entry) {
            readers.extend(self.readers_of(&file));
        }
        readers.remove(entry);
        for reader in readers {
            self.queue_whole(reader);
        }
    }

    /// Adds to `files` every indexed file `postings` has under `name`.
    fn posted_files<'a>(&'a self, postings: &Postings, name: &str, files: &mut BTreeSet<&'a Path>) {
        for (path, _) in postings.get(name).into_iter().flatten() {
            if let Some((stored, _)) = self.files.get_key_value(&**path) {
                files.insert(stored.as_path());
            }
        }
    }

    /// `class` and every class above it at any depth, through each
    /// declaration's supertypes, in the graph as indexed now and, for the
    /// supertypes the declarations of `key` had before its last edit
    /// ([`unposted_above`](Self::unposted_above)), as they were.
    fn above_before_and_after(&self, key: &Path, class: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut queue = vec![class.to_owned()];
        queue.extend(self.unposted_above.get(key).into_iter().flatten().cloned());
        while let Some(next) = queue.pop() {
            if !found.insert(next.clone()) {
                continue;
            }
            for (path, at) in self.by_symbol.get(next.as_str()).into_iter().flatten() {
                let Some(declared) = self
                    .files
                    .get(&**path)
                    .and_then(|indexed| indexed.decls.get(*at))
                else {
                    continue;
                };
                queue.extend(
                    declared
                        .supertypes
                        .iter()
                        .filter(|above| !found.contains(above.as_str()))
                        .cloned(),
                );
            }
        }
        found
    }

    /// Every class below `class` at any depth, each once, and the files that
    /// declare them, through [`by_supertype`](Self::by_supertype).
    fn below(&self, class: &str) -> (BTreeSet<String>, BTreeSet<&Path>) {
        let mut classes = BTreeSet::new();
        let mut files = BTreeSet::new();
        let mut queue = vec![class.to_owned()];
        while let Some(above) = queue.pop() {
            for (path, at) in self.by_supertype.get(above.as_str()).into_iter().flatten() {
                let Some((stored, indexed)) = self.files.get_key_value(&**path) else {
                    continue;
                };
                files.insert(stored.as_path());
                if let Some(declared) = indexed.decls.get(*at)
                    && *declared.symbol != *class
                    && classes.insert(declared.symbol.to_string())
                {
                    queue.push(declared.symbol.to_string());
                }
            }
        }
        (classes, files)
    }

    /// The private declarations in `path` that nothing anywhere in the index
    /// refers to.
    ///
    /// Private is what makes the question answerable at all. "No occurrence in
    /// the index" is unreachability for a member only its own file can name,
    /// and says nothing whatever about a public one, which anything outside the
    /// indexed tree may still be using. How much of the workspace *is* indexed
    /// when this is asked is `rule:ide/check-scope-defaults-to-the-workspace`'s
    /// answer, and the caller is what holds the setting.
    #[must_use]
    fn unused_private(&self, path: &Path) -> Vec<&Declaration> {
        self.unused(path, &Unused::default())
            .into_iter()
            .filter(|declared| declared.visibility == Visibility::Private)
            .collect()
    }

    /// Reads [`Unused::of_project`] for `root` once, for [`dimmed`](Self::dimmed)
    /// to use until the next call. The server calls it each time the index
    /// settles, so a change to an `nvs.toml` is read at the next settle. A
    /// `root` of `None` keeps the dimming private.
    pub fn read_project(&mut self, root: Option<&Path>) {
        self.project = root.map(|root| Unused::of_project(root, self));
    }

    /// What [`dimmed`](Self::dimmed) reads besides the index, or `None` while
    /// the index is not settled ([`is_settled`](Self::is_settled)) and before
    /// [`read_project`](Self::read_project) ran.
    #[must_use]
    pub fn project(&self) -> Option<&Unused> {
        self.project.as_ref().filter(|_| self.is_settled())
    }

    /// Whether every change the index was told of is indexed: no entry waits,
    /// and no file a [`refresh`](Self::refresh) marked waits for the
    /// [`revalidate`](Self::revalidate) that queues its owner. A marked file
    /// may have a use its record in the index does not have yet.
    fn is_settled(&self) -> bool {
        self.pending.is_empty() && self.marked.is_empty()
    }

    /// The declarations in `path` an editor greys: [`unused`](Self::unused)
    /// over the project [`read_project`](Self::read_project) read, while the
    /// index is settled, and the unused private declarations in `path`
    /// otherwise.
    ///
    /// A public declaration is greyed only over a settled index, since a
    /// waiting entry or a marked file may hold its one use, and a doubtful case
    /// is a use.
    #[must_use]
    pub fn dimmed(&self, path: &Path) -> Vec<&Declaration> {
        match &self.project {
            Some(project) if self.is_settled() => self.unused(path, project),
            _ => self.unused_private(path),
        }
    }

    /// Whether a [`revalidate`](Self::revalidate) took back every mark and
    /// queued no entry since the last call. The index is settled again with
    /// no turn run, so no settle republishes the greying a mark held back,
    /// and the server does it when this is `true`.
    pub fn take_unmarked(&mut self) -> bool {
        std::mem::take(&mut self.unmarked)
    }

    /// Every path whose file on disk is not what the index recorded: an
    /// indexed file nobody has open that changed or is gone, a configuration
    /// input that changed, a path a doc tag looked for where something else
    /// is now ([`doc_moved`](Self::doc_moved)), and, under `Workspace`, a `.nvs` file under `root`
    /// that the index does not hold. Sorted.
    ///
    /// It is the check a start makes ([`load_from`](Self::load_from)), for a
    /// server whose watch could not be set
    /// (`rule:ide/one-change-graph-answers-every-caller`). The server takes
    /// each path as a watcher's change. **Cost:** one `metadata` call per
    /// indexed file, a read and a hash of each whose stamp moved, one read
    /// and hash of each input, and one walk of the root. Nothing is kept.
    #[must_use]
    pub fn moved_on_disk(
        &self,
        documents: &Documents,
        scope: CheckScope,
        root: Option<&Path>,
    ) -> Vec<PathBuf> {
        let started = SystemTime::now();
        let mut moved: BTreeSet<PathBuf> = self
            .files
            .iter()
            .filter(|(key, _)| open_document(documents, key).is_none())
            .filter(|(key, indexed)| {
                matches!(
                    freshness(key, indexed, started),
                    Freshness::Changed { .. } | Freshness::Gone
                )
            })
            .map(|(key, _)| key.clone())
            .collect();
        moved.extend(
            self.inputs
                .iter()
                .filter(|(path, input)| Input::of(path) != **input)
                .map(|(path, _)| path.clone()),
        );
        moved.extend(self.docs_moved_on_disk());
        if scope == CheckScope::Workspace {
            moved.extend(
                tree(documents, scope, root)
                    .into_iter()
                    .map(|(path, _)| path)
                    .filter(|path| !self.files.contains_key(path))
                    .filter(|path| open_document(documents, path).is_none()),
            );
        }
        moved.into_iter().collect()
    }

    /// Every `.nvs` path a change to the folder `folder` may have moved: each
    /// indexed file under it that nobody has open, and, under `Workspace`,
    /// each `.nvs` file under it that the index does not hold. Sorted.
    ///
    /// A watcher reports a renamed or deleted folder as one event for the
    /// folder, and none for the files in it. The server takes each path here
    /// as that file's own change. The walk enters no folder under `root`
    /// that the tree's walk skips (`target`, `vendor` and a dot-folder), and
    /// it does not read the ignore files above `folder`. **Cost:** one pass
    /// over the index's keys, one `canonicalize` per folder on the way, and,
    /// for a folder that exists, one walk of that folder. Nothing is kept.
    #[must_use]
    pub fn under(
        &self,
        documents: &Documents,
        scope: CheckScope,
        root: Option<&Path>,
        folder: &Path,
    ) -> Vec<PathBuf> {
        let key = nvs_diagnostics::resolved_key(folder)
            .unwrap_or_else(|| nvs_diagnostics::folder_key(folder));
        let mut found: BTreeSet<PathBuf> = self
            .files
            .keys()
            .filter(|path| path.starts_with(&key))
            .cloned()
            .collect();
        if scope == CheckScope::Workspace && walked(root, &key, false) && key.is_dir() {
            found.extend(nvs_hir::lenders::sources(&key));
        }
        found
            .into_iter()
            .filter(|path| open_document(documents, path).is_none())
            .collect()
    }

    /// Queues `path` as an entry point of its own when it is a `.nvs` file
    /// under `root` that the index neither holds nor waits for, as a start
    /// under `Workspace` would ([`tree`]). Nothing for a file under a folder
    /// the tree's walk skips, or one that is gone. The server calls it for a
    /// file a watcher reports, under `Workspace` only, after its
    /// [`refresh`](Self::refresh). **Cost:** one `canonicalize` of `path`.
    pub fn enter(&mut self, path: &Path, root: Option<&Path>) {
        let Some(key) = nvs_diagnostics::resolved_key(path) else {
            return;
        };
        if key.extension().is_some_and(|ext| ext == "nvs")
            && key.is_file()
            && walked(root, &key, true)
            && !self.files.contains_key(&key)
            && !self.pending.contains(&key)
        {
            self.queue_whole(key);
        }
    }

    /// Queues again every entry whose configuration reads `path`, and records
    /// what each input of those entries' folders is now. `true` when `path`
    /// is one of the index's configuration inputs, such as an `nvs.toml`, an
    /// included settings file or a `.nvsx`, or is a file in an included
    /// folder. `false`, with nothing queued, for any other path.
    ///
    /// A change to an input usually reaches every entry that reads it, so
    /// each one is analysed whole again, as a start that finds an input
    /// changed does ([`load_from`](Self::load_from)). **Cost:** one
    /// `canonicalize` of `path`. When it is an input, one read of the
    /// configuration tree per folder with an entry, and the analysis of every
    /// entry that reads it, at the idle turns that follow.
    pub fn input_moved(&mut self, path: &Path) -> bool {
        let key = read_key(path);
        let folder = key.parent().map(Path::to_path_buf);
        let names = |inputs: &dyn Fn(&Path) -> bool| {
            inputs(&key) || inputs(path) || folder.as_deref().is_some_and(inputs)
        };
        if !self.names_input(path) {
            return false;
        }
        let mut by_folder: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
        for entry in self.reads.keys() {
            if let Some(dir) = entry.parent() {
                by_folder
                    .entry(dir.to_path_buf())
                    .or_default()
                    .push(entry.clone());
            }
        }
        let data = nvs_config::data::config_file();
        for (dir, entries) in by_folder {
            let now = crate::tree_cache::inputs(std::iter::once(dir.as_path()), data.as_deref());
            if !names(&|one| now.contains(one)) {
                continue;
            }
            for input in now {
                let what = Input::of(&input);
                self.inputs.insert(input, what);
            }
            for entry in entries {
                self.queue_whole(entry);
            }
        }
        if self.inputs.contains_key(&key) {
            self.inputs.insert(key.clone(), Input::of(&key));
        }
        true
    }

    /// Whether `path` is one of the index's configuration inputs, or a file in
    /// an included folder ([`input_moved`](Self::input_moved) says what one
    /// is). **Cost:** one `canonicalize` of `path`.
    #[must_use]
    pub fn names_input(&self, path: &Path) -> bool {
        let key = read_key(path);
        self.inputs.contains_key(&key)
            || self.inputs.contains_key(path)
            || key
                .parent()
                .is_some_and(|folder| self.inputs.contains_key(folder))
    }

    /// Every configuration input the index records
    /// ([`input_moved`](Self::input_moved) says what one is), for a watcher
    /// that has to know which paths outside the `.nvs` files count.
    pub fn input_paths(&self) -> impl Iterator<Item = &Path> {
        self.inputs.keys().map(PathBuf::as_path)
    }

    /// Queues again each indexed file whose doc tag looked for `path`, or for
    /// a path under it, and whose record says something else was there than
    /// is there now. `true` when any indexed file's tag looked for it, queued
    /// or not, and `false`, with nothing queued, for any other path.
    ///
    /// A `@see` file target, a `@see` anchor and an `@example` path are
    /// checked against the disk (`nvs_hir::DocTargets::reads_in`), so a file
    /// created, changed, renamed or deleted under one moves the diagnostics
    /// of the files whose tags named it, and of no other file. Each one's
    /// owner analyses that file alone again (`queue_part`). A folder's path
    /// queues the readers of every path under it, because a watcher names a
    /// renamed folder and not its files. A write that left the bytes as the
    /// record read them queues nothing, as a watcher's second event for one
    /// write does not. An open document that read it is queued too, so its
    /// record holds the new diagnostics, and the server publishes it from its
    /// own analysis. **Cost:** one [`read_key`], one read and hash of each
    /// path under it that a file read, and the analysis of each reader whose
    /// read moved, at the idle turns that follow.
    pub fn doc_moved(&mut self, path: &Path) -> bool {
        let key = read_key(path);
        let from = key.parent().unwrap_or(&key).to_path_buf();
        let named: Vec<(PathBuf, Input)> = self
            .by_doc
            .range::<PathBuf, _>(&from..)
            .take_while(|(doc, _)| doc.starts_with(&from))
            .filter(|(doc, _)| reads_under(doc, &key))
            .map(|(doc, _)| (doc.clone(), Input::of(doc)))
            .collect();
        let mut queued: Vec<(PathBuf, PathBuf)> = Vec::new();
        for (doc, now) in &named {
            for reader in self.by_doc.get(doc).into_iter().flatten() {
                let Some(indexed) = self.files.get(reader) else {
                    continue;
                };
                let moved = indexed
                    .docs
                    .iter()
                    .any(|(read, then)| read == doc && then != now);
                if moved {
                    queued.push((indexed.entry.clone(), reader.clone()));
                }
            }
        }
        for (entry, reader) in queued {
            self.queue_part(entry, BTreeSet::from([reader]));
        }
        !named.is_empty()
    }

    /// Each path an indexed file's doc tag looked for where something else is
    /// now than one of its readers' records says. **Cost:** one read and hash
    /// of each such path.
    fn docs_moved_on_disk(&self) -> Vec<PathBuf> {
        self.by_doc
            .iter()
            .filter(|(doc, readers)| {
                let now = Input::of(doc);
                readers
                    .iter()
                    .filter_map(|reader| self.files.get(reader))
                    .any(|indexed| {
                        indexed
                            .docs
                            .iter()
                            .any(|(read, then)| read == *doc && *then != now)
                    })
            })
            .map(|(doc, _)| doc.clone())
            .collect()
    }

    /// Every path an indexed file's doc tag looked for, sorted, for the
    /// watcher and the client to watch: a doc tag may name any file, and the
    /// five globs watch only what the server reads as source and settings.
    pub fn doc_paths(&self) -> impl Iterator<Item = &Path> {
        self.by_doc.keys().map(PathBuf::as_path)
    }

    /// How many times a path joined or left [`doc_paths`](Self::doc_paths).
    /// The server tells the watcher and the client again when it moved.
    #[must_use]
    pub const fn doc_generation(&self) -> u64 {
        self.doc_generation
    }

    /// The declarations in `path` that nothing the index can see uses, in
    /// source order (`rule:tooling/nvs-code-answers-about-the-project`).
    ///
    /// A declaration is used when the index holds an occurrence of it, and
    /// also when the runtime or a tool may reach it with none:
    ///
    /// - it handles a route, is a test, is the handler a matched test request
    ///   names, or carries an attribute, which `Core` reads;
    /// - it is a constructor, a method the call graph does not follow
    ///   ([`Self::unfollowed`]), which includes every method a
    ///   `Core\Reflect\ClassInfo` call can name, and every method while a
    ///   file calls one by a name the index cannot trace, a method of an
    ///   override family where any
    ///   method is used, or a method of a class with a type above it that the
    ///   index does not hold, such as a `Core` interface the runtime calls;
    /// - it is a public property, which an encoder or a template may read by
    ///   name;
    /// - it is a class while the project calls `Core\Program::classes`, which
    ///   without a type lists every discoverable class
    ///   (`rule:programs/classes`);
    /// - it is an enum case and the project calls `cases` on its enum;
    /// - a string literal of an indexed file, or a word in
    ///   [`Unused::configured`], writes its own name;
    /// - it is a type with a member that is used, since deleting the type
    ///   deletes the member.
    ///
    /// Under [`Unused::api`] every `public` and `protected` declaration is
    /// used, because a package's callers are outside the index. An `extend`
    /// block, an `attribute` declaration and its fields are never listed.
    /// Each doubtful case counts as a use: a declaration listed here must be
    /// safe to delete.
    #[must_use]
    pub fn unused(&self, path: &Path, scope: &Unused) -> Vec<&Declaration> {
        let queried = self.by_use.contains_key("Core\\Program::classes");
        let decls = self.declarations_in(path);
        decls
            .iter()
            .filter(|declared| {
                if matches!(
                    declared.kind,
                    DeclKind::Extend | DeclKind::Attribute | DeclKind::Field
                ) || (scope.api && declared.visibility != Visibility::Private)
                {
                    return false;
                }
                if self.used(declared, scope) {
                    return false;
                }
                match declared.kind {
                    DeclKind::Method => !self.reached_otherwise(declared),
                    DeclKind::Property => declared.visibility != Visibility::Public,
                    DeclKind::EnumCase => owner_of(&declared.symbol).is_none_or(|owner| {
                        !self.by_use.contains_key(format!("{owner}::cases").as_str())
                    }),
                    DeclKind::Class
                    | DeclKind::Interface
                    | DeclKind::Enum
                    | DeclKind::TypeAlias => {
                        !(queried && declared.kind == DeclKind::Class)
                            && !decls.iter().any(|member| {
                                owner_of(&member.symbol) == Some(&*declared.symbol)
                                    && (self.used(member, scope)
                                        || (member.kind == DeclKind::Method
                                            && self.reached_otherwise(member)))
                            })
                    }
                    _ => true,
                }
            })
            .collect()
    }

    /// Whether `declared` has an occurrence, an entry the runtime calls, or
    /// a name a string or the configuration writes.
    fn used(&self, declared: &Declaration, scope: &Unused) -> bool {
        let name = own_name(&declared.symbol);
        self.by_use.contains_key(&*declared.symbol)
            || self.entered(declared)
            || self.by_written.contains_key(name)
            || scope.configured.contains(name)
    }

    /// Whether the runtime calls `declared` with no use in the source: a
    /// route handler, a test, a matched request's handler, or a declaration
    /// with an attribute.
    fn entered(&self, declared: &Declaration) -> bool {
        !declared.routes.is_empty()
            || declared.test
            || declared.attributed
            || self.by_request.contains_key(&*declared.symbol)
    }

    /// Whether the method `declared` is reached with no occurrence of its
    /// own: a constructor, a call the graph does not follow, a used method of
    /// its override family, or a type above its class outside the index.
    fn reached_otherwise(&self, declared: &Declaration) -> bool {
        if own_name(&declared.symbol) == "constructor" || self.unfollowed(&declared.symbol) {
            return true;
        }
        let Some(owner) = owner_of(&declared.symbol) else {
            return true;
        };
        if self.above_outside(owner) {
            return true;
        }
        let mut seen = FxHashSet::from_iter([declared.symbol.clone()]);
        let mut pending = vec![declared.symbol.clone()];
        while let Some(method) = pending.pop() {
            for other in self
                .overridden(&method)
                .into_iter()
                .chain(self.overriders(&method))
            {
                if !seen.insert(other.symbol.clone()) {
                    continue;
                }
                if self.by_use.contains_key(&*other.symbol) || self.entered(other) {
                    return true;
                }
                pending.push(other.symbol.clone());
            }
        }
        false
    }

    /// Whether some type above `class`, at any depth, is one the index holds
    /// no declaration for.
    fn above_outside(&self, class: &str) -> bool {
        let mut seen = FxHashSet::from_iter([class.to_owned()]);
        let mut pending = vec![class.to_owned()];
        while let Some(current) = pending.pop() {
            let Some(declared) = self.declaration(&current) else {
                continue;
            };
            for above in &declared.supertypes {
                if !seen.insert(above.clone()) {
                    continue;
                }
                if self.declaration(above).is_none() {
                    return true;
                }
                pending.push(above.clone());
            }
        }
        false
    }

    /// The best `limit` declarations whose own name contains `query`, upper
    /// and lower case alike, ranked as [`rank`] ranks them and then sorted by
    /// symbol and by where it was written.
    ///
    /// The own name is the last segment of a type and the member of a member,
    /// without a property's `$`, which is the name a person types to find one.
    /// An empty `query` matches every declaration. It reads each file's name
    /// table and its places, and loads no file.
    #[must_use]
    pub fn matching(&self, query: &str, limit: usize) -> Vec<Matched<'_>> {
        let query = query.to_lowercase();
        let mut found: Vec<(u8, Matched<'_>)> = Vec::new();
        for (_, indexed) in self.entries() {
            for (folded, at) in indexed.names.iter() {
                let Some(rank) = rank(folded, &query) else {
                    continue;
                };
                let at = at as usize;
                if let (Some(declared), Some(place)) =
                    (indexed.decls.get(at), indexed.places.get(at))
                {
                    found.push((
                        rank,
                        Matched {
                            declared,
                            place: *place,
                        },
                    ));
                }
            }
        }
        found.sort_by(|(left_rank, left), (right_rank, right)| {
            (left_rank, &left.declared.symbol, &left.declared.site).cmp(&(
                right_rank,
                &right.declared.symbol,
                &right.declared.site,
            ))
        });
        found.truncate(limit);
        found.into_iter().map(|(_, matched)| matched).collect()
    }

    /// What `symbol` directly extends or implements, in the order it was
    /// written, and nothing for a name the index does not hold a declaration
    /// for.
    ///
    /// A supertype the index has never seen drops out rather than appearing as
    /// a name with no site: an editor cannot navigate to one, and a `Core`
    /// class or a file outside the scope
    /// `rule:ide/check-scope-defaults-to-the-workspace` selects is exactly
    /// that case.
    #[must_use]
    pub fn supertypes(&self, symbol: &str) -> Vec<&Declaration> {
        self.declaration(symbol).map_or_else(Vec::new, |declared| {
            declared
                .supertypes
                .iter()
                .filter_map(|above| self.declaration(above))
                .collect()
        })
    }

    /// Every declaration that directly extends or implements `symbol`, in file
    /// and then source order.
    #[must_use]
    pub fn subtypes(&self, symbol: &str) -> Vec<&Declaration> {
        self.by_supertype
            .get(symbol)
            .into_iter()
            .flatten()
            .filter_map(|(path, at)| self.files.get(&**path)?.decls.get(*at))
            .collect()
    }

    /// The methods `method` overrides: up each edge its class was written
    /// with, the nearest type that declares a method of the same name, in the
    /// order the edges were written.
    ///
    /// Nearest and not every one: what a method replaces is the one it would
    /// otherwise have inherited, and a declaration further up that branch is
    /// what *that* one overrides. A type reached twice, through a diamond or a
    /// cycle the checker has already reported, is walked once.
    #[must_use]
    pub fn overridden(&self, method: &str) -> Vec<&Declaration> {
        let Some((owner, name)) = method.rsplit_once("::") else {
            return Vec::new();
        };
        let mut seen = FxHashSet::from_iter([owner.to_owned()]);
        let mut found = Vec::new();
        for above in self.supertypes(owner) {
            self.nearest_above(above, name, &mut seen, &mut found);
        }
        found
    }

    /// [`SymbolIndex::overridden`] for one branch, from `ty` upwards.
    fn nearest_above<'a>(
        &'a self,
        ty: &'a Declaration,
        name: &str,
        seen: &mut FxHashSet<String>,
        found: &mut Vec<&'a Declaration>,
    ) {
        if !seen.insert(ty.symbol.to_string()) {
            return;
        }
        if let Some(declared) = self.method_of(&ty.symbol, name) {
            found.push(declared);
            return;
        }
        for above in self.supertypes(&ty.symbol) {
            self.nearest_above(above, name, seen, found);
        }
    }

    /// Every method that overrides `method`: each type below its class, at any
    /// depth, that declares a method of the same name, nearer levels first and
    /// each level in file and then source order.
    ///
    /// Every depth and not only the nearest, because each of them replaces
    /// this method for the objects of its own class, which is what a reader
    /// above the declaration wants counted.
    #[must_use]
    pub fn overriders(&self, method: &str) -> Vec<&Declaration> {
        let Some((owner, name)) = method.rsplit_once("::") else {
            return Vec::new();
        };
        let mut seen = FxHashSet::from_iter([owner.to_owned()]);
        let mut pending = self.subtypes(owner);
        let mut found = Vec::new();
        let mut next = 0;
        while let Some(&ty) = pending.get(next) {
            next += 1;
            if !seen.insert(ty.symbol.to_string()) {
                continue;
            }
            if let Some(declared) = self.method_of(&ty.symbol, name) {
                found.push(declared);
            }
            pending.extend(self.subtypes(&ty.symbol));
        }
        found
    }

    /// The method `ty` itself declares under `name`, if it declares one.
    fn method_of(&self, ty: &str, name: &str) -> Option<&Declaration> {
        self.declaration(&format!("{ty}::{name}"))
            .filter(|declared| declared.kind == DeclKind::Method)
    }

    /// Where `symbol` was declared, if the index holds a declaration for it.
    ///
    /// One declaration and not a list: a name is declared once
    /// (`nvs_hir::SymbolTable` keeps the first and reports the rest as
    /// duplicates), so a second is a program with a diagnostic on it rather
    /// than an answer this index owes two halves of.
    #[must_use]
    pub fn declaration(&self, symbol: &str) -> Option<&Declaration> {
        let (path, at) = self.by_symbol.get(symbol)?.first()?;
        self.files.get(&**path)?.decls.get(*at)
    }

    /// Every use of `symbol`, in file and then source order.
    #[must_use]
    pub fn occurrences(&self, symbol: &str) -> Vec<&Occurrence> {
        self.by_use
            .get(symbol)
            .into_iter()
            .flatten()
            .filter_map(|(path, at)| self.files.get(&**path)?.occurrences.get(*at))
            .collect()
    }

    /// Every `Core\Test::request` whose literal method and path the route
    /// table matched to a route `handler` answers, in file and then source
    /// order. Each one's caller is the method that sends the request.
    ///
    /// Apart from [`Self::occurrences`] because the request names the handler
    /// nowhere in its source: a reference list does not show it, and the call
    /// graph does.
    #[must_use]
    pub fn requests(&self, handler: &str) -> Vec<&Occurrence> {
        self.by_request
            .get(handler)
            .into_iter()
            .flatten()
            .filter_map(|(path, at)| self.files.get(&**path)?.requests.get(*at))
            .collect()
    }

    /// Whether a call the call graph does not follow could reach `method`:
    /// the method is taken as a callable value somewhere, a call the checker
    /// did not resolve names a method of the same name, a
    /// `Core\Reflect\ClassInfo` call can name it ([`Self::reflection_names`]),
    /// or a file calls a method by a name known only when the program runs
    /// ([`Self::named_at_run_time`]), which may be any method.
    #[must_use]
    pub fn unfollowed(&self, method: &str) -> bool {
        let by_name = method.rsplit_once("::").is_some_and(|(_, name)| {
            self.by_unfollowed
                .contains_key(format!("::{name}").as_str())
        });
        by_name
            || self.by_unfollowed.contains_key(method)
            || self.named_at_run_time()
            || self
                .reflected()
                .into_iter()
                .any(|call| self.reflection_names(call, method))
    }

    /// Every `Core\Reflect\ClassInfo` `call` or `construct` whose class the
    /// index traced, in file and then source order. Each one's caller is the
    /// method it is written in. A call whose class is not known is an entry
    /// of [`Self::called_by_name`] where its name is known, and makes
    /// [`Self::named_at_run_time`] true where it is not.
    #[must_use]
    pub fn reflected(&self) -> Vec<&Occurrence> {
        self.by_unfollowed
            .get(REFLECTED)
            .into_iter()
            .flatten()
            .filter_map(|(path, at)| self.files.get(&**path)?.unfollowed.get(*at))
            .collect()
    }

    /// Whether `call`, an entry of [`Self::reflected`], can run `method`.
    ///
    /// It can when the name it was given is `method`'s own, or it was given
    /// none, and `method`'s class is the class the call describes, a type
    /// above it, whose methods it inherits, or a class below it, which an
    /// object of that class may be.
    #[must_use]
    pub fn reflection_names(&self, call: &Occurrence, method: &str) -> bool {
        let Some(named) = call.symbol.strip_prefix(REFLECTED) else {
            return false;
        };
        let (class, name) = named
            .rsplit_once("::")
            .map_or((named, None), |(class, name)| (class, Some(name)));
        let Some((owner, own)) = method.rsplit_once("::") else {
            return false;
        };
        name.is_none_or(|name| name == own)
            && (self.at_or_above(class, owner) || self.at_or_above(owner, class))
    }

    /// Whether `ty` is `class` or a type above it, at any depth.
    fn at_or_above(&self, class: &str, ty: &str) -> bool {
        let mut seen = FxHashSet::from_iter([class.to_owned()]);
        let mut pending = vec![class.to_owned()];
        while let Some(current) = pending.pop() {
            if current == ty {
                return true;
            }
            let Some(declared) = self.declaration(&current) else {
                continue;
            };
            for above in &declared.supertypes {
                if seen.insert(above.clone()) {
                    pending.push(above.clone());
                }
            }
        }
        false
    }

    /// Every call by `name` that the checker did not resolve to one method,
    /// such as a call on a `mixed` receiver, in file and then source order.
    /// Each one may run every method of that name, and its caller is the
    /// method it is written in.
    #[must_use]
    pub fn called_by_name(&self, name: &str) -> Vec<&Occurrence> {
        self.by_unfollowed
            .get(format!("::{name}").as_str())
            .into_iter()
            .flatten()
            .filter_map(|(path, at)| self.files.get(&**path)?.unfollowed.get(*at))
            .collect()
    }

    /// Every place `method` is taken as a callable value, in file and then
    /// source order. Each one's caller is the method that takes it, which
    /// may run it or hand it on.
    #[must_use]
    pub fn taken_as_value(&self, method: &str) -> Vec<&Occurrence> {
        self.by_unfollowed
            .get(method)
            .into_iter()
            .flatten()
            .filter_map(|(path, at)| self.files.get(&**path)?.unfollowed.get(*at))
            .collect()
    }

    /// Every call that runs a callable value, in file and then source order:
    /// `$f()`, and a value passed to a `Core` method's `callable` parameter
    /// that is not a method reference or a closure written in the call. Each
    /// one's caller is the method it is written in.
    ///
    /// [`Occurrence::value_call_arity`] reads the parameter count off an entry, and
    /// a method taken as a value may run where the count fits it.
    #[must_use]
    pub fn calls_a_value(&self) -> Vec<&Occurrence> {
        self.by_unfollowed
            .get(VALUE_CALL)
            .into_iter()
            .flatten()
            .filter_map(|(path, at)| self.files.get(&**path)?.unfollowed.get(*at))
            .collect()
    }

    /// Every `new` that runs the constructor `ctor` by name, in file and then
    /// source order: a `new` of its class or of a class that inherits it, and
    /// a `new $cls(...)` whose bound has it. Each one's caller is the method
    /// the `new` is written in.
    #[must_use]
    pub fn constructs(&self, ctor: &str) -> Vec<&Occurrence> {
        self.by_construct
            .get(ctor)
            .into_iter()
            .flatten()
            .filter_map(|(path, at)| self.files.get(&**path)?.constructs.get(*at))
            .collect()
    }

    /// Whether a file the index holds calls a method or a constructor by a
    /// name known only when the program runs, through `Core\Reflect\ClassInfo`'s
    /// `call` or `construct`, and the index traced neither its class nor its
    /// name. Such a call may reach any method, so [`crate::reach::reach`]
    /// reads it, and [`Self::unfollowed`] is true for every method while it
    /// is.
    #[must_use]
    pub fn named_at_run_time(&self) -> bool {
        self.by_unfollowed.contains_key(NAMED_AT_RUN_TIME)
    }

    /// Every `use` import of `symbol`, in file and then source order.
    ///
    /// Apart from [`Self::occurrences`] because an import brings a name into
    /// scope and uses nothing: *Find References* lists it, and the CodeLens
    /// count of uses does not.
    #[must_use]
    pub fn imports_of(&self, symbol: &str) -> Vec<&Import> {
        self.files
            .values()
            .flat_map(|indexed| &indexed.imports)
            .filter(|import| import.symbol == symbol)
            .collect()
    }

    /// Every doc comment tag argument that names `symbol`, in file and then
    /// source order.
    ///
    /// Apart from [`Self::occurrences`] because a doc comment points at a name
    /// and uses nothing: *Find References* and rename read it, and the
    /// CodeLens count and unused-member dimming do not.
    #[must_use]
    pub fn mentions_of(&self, symbol: &str) -> Vec<&Mention> {
        self.files
            .values()
            .flat_map(|indexed| &indexed.mentions)
            .filter(|mention| mention.symbol == symbol)
            .collect()
    }

    /// Every doc comment tag argument `path` writes that names a declaration,
    /// in source order, or nothing for a file the index does not hold.
    #[must_use]
    pub fn mentions_in(&self, path: &Path) -> &[Mention] {
        self.indexed(path)
            .map_or(&[], |indexed| indexed.mentions.as_slice())
    }

    /// Every doc comment tag argument of every file that names a file, in
    /// path and then source order.
    pub fn linked(&self) -> impl Iterator<Item = &Linked> {
        self.entries().flat_map(|(_, indexed)| &indexed.linked)
    }

    /// Every name `path` declares, in source order, or nothing for a file the
    /// index does not hold.
    #[must_use]
    pub fn declarations_in(&self, path: &Path) -> &[Declaration] {
        self.indexed(path)
            .map_or(&[], |indexed| indexed.decls.as_slice())
    }

    /// Every name every file declares, in path and then source order. A walk
    /// of the stored entries, so no path is resolved again.
    pub fn all_declarations(&self) -> impl Iterator<Item = &Declaration> {
        self.entries().flat_map(|(_, indexed)| &indexed.decls)
    }

    /// Every type-level declaration ([`DeclKind::is_type`]), each name's in
    /// path and then source order. It reads the index's type table, so it
    /// visits no file entry and costs what it returns.
    pub fn types(&self) -> impl Iterator<Item = &Declaration> {
        self.types
            .values()
            .flatten()
            .filter_map(|(path, at)| self.files.get(&**path)?.decls.get(*at))
    }

    /// Every use `path` writes, in source order, or nothing for a file the
    /// index does not hold.
    #[must_use]
    pub fn occurrences_in(&self, path: &Path) -> &[Occurrence] {
        self.indexed(path)
            .map_or(&[], |indexed| indexed.occurrences.as_slice())
    }

    /// Every call `path` writes that a recorded request can name by line, as the start and end of
    /// the call, in source order, or nothing for a file the index does not hold.
    #[must_use]
    pub fn queries_in(&self, path: &Path) -> &[(BytePos, BytePos)] {
        self.indexed(path)
            .map_or(&[], |indexed| indexed.queries.as_slice())
    }

    /// Every `Core\Test::request` `path` sends that the route table matched,
    /// in source order, or nothing for a file the index does not hold.
    #[must_use]
    pub fn requests_in(&self, path: &Path) -> &[Occurrence] {
        self.indexed(path)
            .map_or(&[], |indexed| indexed.requests.as_slice())
    }

    /// Every file the index holds, in path order.
    pub fn files(&self) -> impl Iterator<Item = &Path> {
        self.entries().map(|(path, _)| path.as_path())
    }

    /// Every entry, in path order, each counted as one
    /// [`Visited`](nvs_diagnostics::work::Kind::Visited) when the scan reaches
    /// it. Every reader that scans the whole index scans it through this, so
    /// `crates/nvs-lsp/tests/walk.rs` sees a request that reads the whole
    /// tree. The index's own upkeep reads `files` directly, because it is not a
    /// request's reading.
    fn entries(&self) -> impl Iterator<Item = (&PathBuf, &Indexed)> {
        self.files.iter().inspect(|_| {
            nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Visited);
        })
    }

    /// The entry of `path`, which is a key already or the path a document's
    /// URI spells. A key is found as it is, and any other path through the key
    /// resolved at the store's revision ([`crate::document::key_of`]), so a
    /// lookup on a settled tree touches no file.
    fn indexed(&self, path: &Path) -> Option<&Indexed> {
        self.files
            .get(path)
            .or_else(|| self.files.get(&crate::document::key_of(path)))
    }

    /// Every file that declares exactly one type and nothing else, with that
    /// type's kind, in path order. `nvs/fileKinds` is this list.
    pub fn sole_kinds(&self) -> impl Iterator<Item = (&Path, DeclKind)> {
        self.entries()
            .filter_map(|(path, indexed)| Some((path.as_path(), indexed.sole?)))
    }

    /// Whether the index holds an entry for `path`.
    #[must_use]
    pub fn holds(&self, path: &Path) -> bool {
        self.indexed(path).is_some()
    }

    /// The BLAKE3 digest of the text the analysis that indexed `path` read,
    /// or `None` for a file the index does not hold. `nvs code` compares it
    /// with the file before it writes, so an edit computed against older text
    /// is never written.
    #[must_use]
    pub fn read_digest(&self, path: &Path) -> Option<Digest> {
        self.indexed(path).map(|indexed| indexed.content)
    }

    /// Whether the index holds `path` and its text parsed, with no lexer or
    /// parser error in the analysis that indexed it.
    #[must_use]
    pub fn parses(&self, path: &Path) -> bool {
        self.indexed(path).is_some_and(|indexed| !indexed.broken)
    }

    /// How many files the index holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// How many of the files the index holds had an error in the analysis
    /// that indexed them. `nvs code` reports this, because a use inside such
    /// a file may not have resolved.
    #[must_use]
    pub fn files_with_errors(&self) -> usize {
        self.entries().filter(|(_, indexed)| indexed.errors).count()
    }

    /// Each file [`Self::files_with_errors`] counts, in path order, with the
    /// first error its analysis reported there where one is known. `nvs code`
    /// names them in its warning and lists them in its JSON.
    #[must_use]
    pub fn erring_files(&self) -> Vec<(&Path, Option<&FirstError>)> {
        self.entries()
            .filter(|(_, indexed)| indexed.errors)
            .map(|(path, indexed)| (path.as_path(), indexed.first_error.as_ref()))
            .collect()
    }

    /// Whether the index holds nothing at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Indexes every file one analysis of `entry` reaches, reading the store
    /// in place. [`refresh`](Self::refresh) analyses each open entry this way.
    ///
    /// A file another entry indexed is left out, and so is a file whose owner
    /// waits to index it again ([`rows_before`](Self::rows_before)). Such a
    /// file is not indexed only from a worker result that found it changed
    /// since its job was sent ([`requeue_moved`](Self::requeue_moved)) to the
    /// end of the owner's next turn, whole or partial. Whether a disk change
    /// lands in that window is timing. Taken here, the file would move to the
    /// open entry for good, and this thread's session would keep its checked
    /// output. So which entry owns a file, and what the server holds at rest,
    /// would depend on the order of events and not on the tree. The check
    /// runs only for a file the index does not hold, so it costs nothing
    /// otherwise. `taken` is the open file the refresh indexes again whoever
    /// owned it, which no owner keeps out.
    ///
    /// Returns the analysis it indexed, for [`refresh`](Self::refresh) to hand
    /// on.
    fn absorb(
        &mut self,
        documents: &Documents,
        entry: Entry<'_>,
        version: i32,
        taken: Option<&Path>,
    ) -> Option<Analysed> {
        let (mut session, mut trees) = documents.caches();
        let files = &self.files;
        let (rows_before, pending) = (&self.rows_before, &self.pending);
        let (analysed, analysis) = analyse_entry(
            documents,
            &mut session,
            &mut trees,
            entry,
            version,
            |key| {
                files.contains_key(key)
                    || (taken != Some(key)
                        && rows_before
                            .get(key)
                            .is_some_and(|(owner, _)| pending.contains(owner)))
            },
            true,
            true,
        )?;
        drop((session, trees));
        self.merge(analysis);
        Some(analysed)
    }

    /// Files what one [`analyse_entry`] found.
    ///
    /// **This is the crate's one symbol-index construction site**, and
    /// `tests/index.rs` is what says so: every other module here reads a
    /// `&SymbolIndex`, and a second feature walking the front end for names of
    /// its own is the thing `rule:ide/five-features-are-one-reference-index`
    /// refuses. A file another entry already indexed is skipped, per the
    /// module doc's second decision, so the first analysis that reaches a file
    /// keeps it. An entry that files no record keeps no reads.
    fn merge(&mut self, analysis: Analysis) {
        self.work += analysis.work;
        if let Some(lender) = self.unlent.remove(&analysis.entry) {
            self.merge_lent(analysis, lender);
            return;
        }
        let mut owns_a_file = false;
        for (key, mut indexed) in analysis.records {
            if self.files.contains_key(&key) {
                continue;
            }
            self.post(&key, &mut indexed);
            self.files.insert(key, indexed);
            owns_a_file = true;
        }
        // An entry that indexed no file has nothing an edit could make stale,
        // so its reads are not kept.
        if owns_a_file {
            match analysis.folders {
                Some(folders) => self.programs.insert(analysis.entry.clone(), folders),
                None => self.programs.remove(&analysis.entry),
            };
            self.reads.insert(analysis.entry, analysis.reads.to_vec());
        }
        self.reach_moved();
    }

    /// Files what the turn of a file `lender` lends to found
    /// ([`unlend_parts`](Self::unlend_parts)): each record under `lender`,
    /// and each file the turn read that `lender` did not read yet among its
    /// reads. Where that adds a file, the readers of every file `lender`
    /// owns wait, as after a partial turn of `lender` whose reads moved
    /// ([`after_turn`](Self::after_turn)).
    fn merge_lent(&mut self, analysis: Analysis, lender: PathBuf) {
        let before = self.read_set(&lender);
        let mut filed = false;
        for (key, mut indexed) in analysis.records {
            if self.files.contains_key(&key) {
                continue;
            }
            indexed.entry.clone_from(&lender);
            self.post(&key, &mut indexed);
            self.files.insert(key, indexed);
            filed = true;
        }
        if filed {
            let reads = self.reads.entry(lender.clone()).or_default();
            let known: BTreeSet<&PathBuf> = reads.iter().collect();
            let added: Vec<PathBuf> = analysis
                .reads
                .iter()
                .filter(|read| !known.contains(read))
                .cloned()
                .collect();
            reads.extend(added);
        }
        self.reach_moved();
        self.after_turn(&lender, before);
    }

    /// Adds what `indexed` declares and uses to the three maps, under `key`.
    ///
    /// Each name the record keeps as an `Arc<str>` first becomes the copy the
    /// index already posts under the same text ([`share_posted`](Self::share_posted)).
    /// So every record that keeps a name keeps one copy of it, whichever
    /// analysis made the record. Without this, a record kept the copy of the
    /// check that made it. Which worker checked which file depends on timing,
    /// so a disk change rested with one more copy of a name or none
    /// (`rule:programs/memory-comes-back-to-its-baseline`). **Cost:** one
    /// lookup in each of up to six maps per name posted, on the indexing path
    /// only. It frees a copy wherever two analyses made one record each.
    fn post(&mut self, key: &Path, indexed: &mut Indexed) {
        self.generation += 1;
        for (doc, _) in &indexed.docs {
            let readers = self.by_doc.entry(doc.clone()).or_default();
            if readers.is_empty() {
                self.doc_generation += 1;
            }
            readers.insert(key.to_path_buf());
        }
        let key: Arc<Path> = Arc::from(key);
        for (at, declared) in indexed.decls.iter_mut().enumerate() {
            let posting = (Arc::clone(&key), at);
            for above in &declared.supertypes {
                add(&mut self.by_supertype, above, posting.clone());
            }
            self.share_posted(&mut declared.symbol);
            if declared.kind.is_type() {
                add_shared(&mut self.types, &declared.symbol, posting.clone());
            }
            add_shared(&mut self.by_symbol, &declared.symbol, posting);
        }
        for (at, used) in indexed.occurrences.iter_mut().enumerate() {
            self.share_posted(&mut used.symbol);
            add_shared(&mut self.by_use, &used.symbol, (Arc::clone(&key), at));
        }
        for (at, sent) in indexed.requests.iter_mut().enumerate() {
            self.share_posted(&mut sent.symbol);
            add_shared(&mut self.by_request, &sent.symbol, (Arc::clone(&key), at));
        }
        for (at, made) in indexed.constructs.iter_mut().enumerate() {
            self.share_posted(&mut made.symbol);
            add_shared(&mut self.by_construct, &made.symbol, (Arc::clone(&key), at));
        }
        for caller in indexed
            .occurrences
            .iter_mut()
            .chain(&mut indexed.requests)
            .chain(&mut indexed.unfollowed)
            .chain(&mut indexed.constructs)
            .filter_map(|occurrence| occurrence.caller.as_mut())
        {
            self.share_posted(caller);
        }
        if let Some(uses) = &mut indexed.uses {
            for name in uses.used.iter_mut().chain(&mut uses.missed) {
                self.share_looked_up(name);
            }
        }
        for (at, named) in indexed.unfollowed.iter().enumerate() {
            let symbol = unfollowed_key(&named.symbol);
            add(&mut self.by_unfollowed, symbol, (Arc::clone(&key), at));
        }
        for (at, word) in indexed.written.iter().enumerate() {
            add_shared(&mut self.by_written, word, (Arc::clone(&key), at));
        }
        for (at, name) in indexed.uses.iter().flat_map(|uses| &uses.used).enumerate() {
            add_shared(&mut self.by_used, name, (Arc::clone(&key), at));
            if let Some(owner) = owner_of(name) {
                add(&mut self.by_used_on, owner, (Arc::clone(&key), at));
            }
        }
        for (at, name) in indexed
            .uses
            .iter()
            .flat_map(|uses| &uses.missed)
            .enumerate()
        {
            add_shared(&mut self.by_missed, name, (Arc::clone(&key), at));
            if let Some(owner) = owner_of(name) {
                add(&mut self.by_missed_on, owner, (Arc::clone(&key), at));
            }
        }
        for (at, short) in short_names(indexed) {
            add(&mut self.by_short, short, (Arc::clone(&key), at));
        }
    }

    /// Makes `name` the key a map of names already posts under its text, where
    /// one does. Every key of one text is one copy in every map, because each
    /// key is made from a name this shared first, so the first map that has
    /// the text is enough.
    fn share_posted(&self, name: &mut Arc<str>) {
        let maps = [
            &self.by_symbol,
            &self.by_use,
            &self.by_used,
            &self.by_missed,
            &self.by_request,
            &self.by_construct,
            &self.types,
        ];
        if let Some((key, _)) = maps.iter().find_map(|map| map.get_key_value(&**name))
            && !Arc::ptr_eq(key, name)
        {
            *name = Arc::clone(key);
        }
    }

    /// [`share_posted`](Self::share_posted) for a name a check's `Uses`
    /// recorded. A text no map posts yet is made afresh when anything outside
    /// the record shares its copy. A record the server's thread builds shares
    /// these names with the check output the server's graph keeps, and a
    /// worker's record owns its own. Without the copy, the open entry's record
    /// kept one copy fewer when the server built it than when a worker did,
    /// and which of them built it last depends on timing. **Cost:** one
    /// allocation per looked-up name new to the index that a kept check output
    /// also holds, on the indexing path only, and only in an index that
    /// [`rests`](Self::rests).
    fn share_looked_up(&self, name: &mut Arc<str>) {
        self.share_posted(name);
        if self.rests && Arc::strong_count(name) > 1 && !self.is_posted(name) {
            *name = Arc::from(&**name);
        }
    }

    /// Whether a map of names posts `name`'s text.
    fn is_posted(&self, name: &str) -> bool {
        [
            &self.by_symbol,
            &self.by_use,
            &self.by_used,
            &self.by_missed,
            &self.by_request,
            &self.by_construct,
            &self.types,
        ]
        .iter()
        .any(|map| map.contains_key(name))
    }

    /// Removes from the three maps what [`SymbolIndex::post`] added for
    /// `indexed` under `key`.
    fn unpost(&mut self, key: &Path, indexed: &Indexed) {
        self.generation += 1;
        for (doc, _) in &indexed.docs {
            if let Some(readers) = self.by_doc.get_mut(doc) {
                readers.remove(key);
                if readers.is_empty() {
                    self.by_doc.remove(doc);
                    self.doc_generation += 1;
                }
            }
        }
        let above: Vec<String> = indexed
            .decls
            .iter()
            .flat_map(|declared| declared.supertypes.iter().cloned())
            .collect();
        if !above.is_empty() {
            let kept = self.unposted_above.entry(key.to_path_buf()).or_default();
            kept.extend(above);
            kept.sort_unstable();
            kept.dedup();
        }
        let key: Arc<Path> = Arc::from(key);
        for (at, declared) in indexed.decls.iter().enumerate() {
            let posting = (Arc::clone(&key), at);
            for above in &declared.supertypes {
                remove(&mut self.by_supertype, above, &posting);
            }
            if declared.kind.is_type() {
                remove(&mut self.types, &declared.symbol, &posting);
            }
            remove(&mut self.by_symbol, &declared.symbol, &posting);
        }
        for (at, used) in indexed.occurrences.iter().enumerate() {
            remove(&mut self.by_use, &used.symbol, &(Arc::clone(&key), at));
        }
        for (at, sent) in indexed.requests.iter().enumerate() {
            remove(&mut self.by_request, &sent.symbol, &(Arc::clone(&key), at));
        }
        for (at, named) in indexed.unfollowed.iter().enumerate() {
            let symbol = unfollowed_key(&named.symbol);
            remove(&mut self.by_unfollowed, symbol, &(Arc::clone(&key), at));
        }
        for (at, made) in indexed.constructs.iter().enumerate() {
            remove(
                &mut self.by_construct,
                &made.symbol,
                &(Arc::clone(&key), at),
            );
        }
        for (at, word) in indexed.written.iter().enumerate() {
            remove(&mut self.by_written, word, &(Arc::clone(&key), at));
        }
        for (at, name) in indexed.uses.iter().flat_map(|uses| &uses.used).enumerate() {
            let posting = (Arc::clone(&key), at);
            remove(&mut self.by_used, name, &posting);
            if let Some(owner) = owner_of(name) {
                remove(&mut self.by_used_on, owner, &posting);
            }
        }
        for (at, name) in indexed
            .uses
            .iter()
            .flat_map(|uses| &uses.missed)
            .enumerate()
        {
            let posting = (Arc::clone(&key), at);
            remove(&mut self.by_missed, name, &posting);
            if let Some(owner) = owner_of(name) {
                remove(&mut self.by_missed_on, owner, &posting);
            }
        }
        for (at, short) in short_names(indexed) {
            remove(&mut self.by_short, short, &(Arc::clone(&key), at));
        }
    }
}

/// The key [`SymbolIndex::by_short`] posts a file with no recorded uses
/// under. No last segment is ever `::`.
const UNRECORDED: &str = "::";

/// The last segment of each name `indexed` used and missed, numbered across
/// both lists, or [`UNRECORDED`] once for a file with no recorded uses. It
/// builds no list.
fn short_names(indexed: &Indexed) -> impl Iterator<Item = (usize, &str)> + '_ {
    let unrecorded = indexed.uses.is_none().then_some((0, UNRECORDED));
    indexed
        .uses
        .iter()
        .flat_map(|uses| uses.used.iter().chain(&uses.missed))
        .map(|name| short_name(name))
        .enumerate()
        .filter(|(_, short)| !short.is_empty())
        .chain(unrecorded)
}

/// The last segment of a name as the index writes it: `twice` for
/// `App\Helper::twice` and `::twice`, `name` for `App\User::$name`, and
/// `Helper` for `App\Helper`. Empty for a class's property list, `App\User::$`.
#[must_use]
pub fn short_name(name: &str) -> &str {
    let tail = name.rsplit_once("::").map_or(name, |(_, member)| member);
    let tail = tail.rsplit_once('\\').map_or(tail, |(_, last)| last);
    tail.trim_start_matches('$')
}

/// The most files one part of a split checks. A part's analysis keeps every
/// checked file's expression types and builds every record before it ends, so
/// its peak grows with its files. On the large program, at one worker, one
/// part of all 421 files peaked at 36.0 MB and 889k allocations, and parts of
/// 128 at 21.8 MB and 794k. Parts of 32 made 1.2M allocations, because each
/// part copies its plan's interner and the entry's trivia. **Cost:** none in
/// memory; at most one more job per 128 files of a graph.
const PART_FILES: usize = 128;

/// What [`SymbolIndex::send`] sent to the workers for one entry.
enum Sent {
    /// A plan job: the entry's graph was unknown.
    Plan,
    /// The entry's parts.
    Parts,
    /// No part: every file of its graph is indexed or claimed.
    Nothing,
    /// No worker runs and none could be started.
    Failed,
}

/// Each file that changed while a worker analysed an entry and that its
/// result recorded, with the rows the record had.
type Moved = Vec<(PathBuf, crate::surface::Rows)>;

/// Each changed file a kept worker result read in rows other than the ones
/// its waiting reach starts from, with the digest of the rows it read
/// ([`SymbolIndex::read_ahead`]).
type ReadAhead = Vec<(PathBuf, Digest)>;

/// Whether `key` changed and waits for its owner's turn, an entry other than
/// `entry`, in `rows_before`. Until that turn is over the file is its owner's,
/// indexed or not, so `entry`'s turn leaves it out. Without this, a lender's
/// whole turn that came first took back a file it lent and that waits on its
/// own turn ([`SymbolIndex::unlend_parts`]). Which entry owned the file at
/// rest then depended on the order the turns were sent in.
fn waits_for_its_owner(
    rows_before: &BTreeMap<PathBuf, (PathBuf, crate::surface::Rows)>,
    pending: &BTreeSet<PathBuf>,
    key: &Path,
    entry: &Path,
) -> bool {
    rows_before
        .get(key)
        .is_some_and(|(owner, _)| owner != entry && pending.contains(owner))
}

/// What one analysis of an entry point found, before it is filed into the
/// index. It owns everything it holds, so the analysis that built it and the
/// [`SymbolIndex::merge`] that files it are apart.
#[derive(Debug)]
pub(crate) struct Analysis {
    /// The entry point, under `canonical_key`.
    entry: PathBuf,
    /// Each file the analysis reached that the index did not hold when it
    /// started, under `canonical_key`, in the order the graph loaded them.
    records: Vec<(PathBuf, Indexed)>,
    /// Every file the analysis read, under `canonical_key`, entry first: the
    /// files it loaded, then the ones it was lent. Every part of one plan
    /// shares the plan's list.
    reads: Arc<[PathBuf]>,
    /// How many of [`reads`](Self::reads), from the first, the analysis
    /// loaded. A worker's result is analysed again if one it did not record
    /// was dropped before its turn.
    loaded: usize,
    /// The folders of the entry's `autoload` map with their features, under
    /// `canonical_key`, and `None` for an entry analysed with another
    /// program's map, which is no program of its own.
    folders: Option<Vec<(PathBuf, Features)>>,
    /// The digest of the surface rows each loaded file the analysis left out,
    /// because the index held it, had in the text this analysis read, where
    /// its parse cache held them, at the file's place in
    /// [`reads`](Self::reads). A worker's result that read such a file after
    /// it changed is kept only with these rows, which the file's waiting
    /// reach checks ([`SymbolIndex::keep_green`]). 33 bytes per loaded file, for
    /// as long as the result is in flight.
    skipped_rows: Vec<Option<Digest>>,
    /// The front-end work the analysis did, and all the file-system work of
    /// building its records.
    work: Work,
}

/// Analyses `entry` and builds the record of each file it reached that
/// `indexed` does not name. It reads the store only through `reads`, and
/// keeps its parses and checked outputs in `session`.
///
/// It checks the bodies of the files it will build a record of, and of the
/// entry where `checks_entry` says so, and no others: a file `indexed` names
/// is checked by the analysis that indexes it ([`analyse_through`]). So a
/// cold settle checks each file once however many entries read it. A worker's
/// part passes `false` when the entry is another part's. The files a loaded
/// extension carries are checked where `checks_carried` says so, which a
/// worker's part says only when it is the entry's first.
///
/// Each path the graph loaded is a `canonical_key` already, because the walk
/// resolves every file it loads, so only the entry is resolved, by the caller.
#[allow(clippy::too_many_arguments)]
pub(crate) fn analyse_entry(
    reads: &impl Reads,
    session: &mut Session,
    trees: &mut crate::tree_cache::TreeCache,
    entry: Entry<'_>,
    version: i32,
    indexed: impl Fn(&Path) -> bool,
    checks_entry: bool,
    checks_carried: bool,
) -> Option<(Analysed, Analysis)> {
    let before = nvs_diagnostics::work::so_far();
    let started = SystemTime::now();
    let absent = |key: &Path| {
        if key == entry.key {
            !checks_entry
        } else {
            indexed(key)
        }
    };
    let analysed = analyse_through(
        reads,
        session,
        trees,
        entry,
        version,
        None,
        &absent,
        checks_carried,
    )?;
    Some(build_analysis(
        reads,
        session,
        entry,
        &indexed,
        (analysed, None),
        (before, started),
    ))
}

/// The records of every file `analysed` reached that `indexed` does not
/// name, with what the analysis read. `before` is the file work counted when
/// the analysis started.
fn build_analysis(
    reads: &impl Reads,
    session: &mut Session,
    entry: Entry<'_>,
    indexed: &impl Fn(&Path) -> bool,
    (analysed, shared): (Analysed, Option<SharedReads>),
    (before, started): (nvs_diagnostics::work::FileWork, SystemTime),
) -> (Analysed, Analysis) {
    let open = reads.open_keys();
    // The entry was loaded by the path the caller gave, and every other file
    // by the key the walk resolved. A part of a plan shares the plan's list.
    let has_key = |loaded: &&Loaded| {
        loaded.id == analysed.entry || analysed.map.file(loaded.id).path().is_some()
    };
    let (read, loaded_count) = shared.unwrap_or_else(|| {
        let mut keys: Vec<PathBuf> = analysed
            .loaded
            .iter()
            .filter(has_key)
            .map(|loaded| {
                if loaded.id == analysed.entry {
                    return entry.key.to_path_buf();
                }
                analysed
                    .map
                    .file(loaded.id)
                    .path()
                    .map_or_else(PathBuf::new, Path::to_path_buf)
            })
            .collect();
        let count = keys.len();
        keys.extend(analysed.lent.iter().cloned());
        (Arc::from(keys), count)
    });
    let mut records = Vec::new();
    let mut skipped_rows = vec![None; loaded_count];
    for ((loaded, key), skipped_row) in analysed
        .loaded
        .iter()
        .filter(has_key)
        .zip(read.iter())
        .zip(skipped_rows.iter_mut())
    {
        if indexed(key) {
            if let Some((_, rows)) = session.parses.hashes(analysed.map.file(loaded.id)) {
                *skipped_row = Some(rows.digest());
            }
            continue;
        }
        let key = key.clone();
        let text = analysed.map.file(loaded.id).text();
        let stamp = if open.contains(&key) {
            None
        } else {
            std::fs::metadata(&key)
                .ok()
                .and_then(|metadata| Stamp::of(&metadata, text.len(), started))
        };
        // The parse cache took the surface rows when it parsed this text, and
        // the analysis parsed through it, so it holds that parse now.
        let src = analysed.map.file(loaded.id);
        let rows = session.parses.hashes(src).map_or_else(
            || crate::surface::rows_of_source(text),
            |(_, rows)| rows.clone(),
        );
        // The file's checked output, current after the walk, has what its
        // check looked up. A file the walk left out and that has no output
        // has no recording. A part's check kept only a stub of the output,
        // which nothing reads after this, so it is freed before the record is
        // built: the part never holds every stub and every record at once.
        let uses = match session.take_walked_stub(loaded.id) {
            Some(stub) => LookedUp::of(stub.uses()),
            None => session
                .checks
                .get(loaded.id)
                .and_then(|output| LookedUp::of(output.uses())),
        };
        let mut indexed = record(
            &analysed,
            loaded,
            &Arc::from(key.as_path()),
            stamp,
            (rows, uses),
            entry.key,
        );
        indexed.from_buffer = open.contains(&key);
        records.push((key, indexed));
    }
    let folders = analysed.program.is_none().then(|| {
        analysed
            .autoload
            .folders()
            .map(|(folder, features)| (canonical_key(folder), features))
            .collect()
    });
    let mut work = analysed.work;
    work.files = nvs_diagnostics::work::so_far() - before;
    let analysis = Analysis {
        entry: entry.key.to_path_buf(),
        records,
        reads: read,
        loaded: loaded_count,
        folders,
        skipped_rows,
        work,
    };
    (analysed, analysis)
}

/// Every file a graph read, the loaded ones first and then the lent ones,
/// with the count of the loaded ones, which every part of one plan shares.
pub(crate) type SharedReads = (Arc<[PathBuf]>, usize);

/// What a worker's plan returns: the files of the entry's graph, the work of
/// resolving it, and the resolution its parts check against.
pub(crate) type Planned = (Vec<PathBuf>, Work, Option<Arc<Resolution>>);

/// The files of `entry`'s graph, under `canonical_key`, in the order the walk
/// loaded them, the work of resolving it, and its resolution. It parses the
/// graph and reads its declarations, and checks no body. `None` when the
/// entry could not be loaded.
pub(crate) fn plan_entry(
    reads: &impl Reads,
    session: &mut Session,
    trees: &mut crate::tree_cache::TreeCache,
    entry: Entry<'_>,
    version: i32,
) -> Option<Planned> {
    let before = nvs_diagnostics::work::so_far();
    let mut kept = None;
    // The plan's check keeps the rows it read, and every part reads them.
    session.keep_surfaces();
    session.flatten_interner();
    let analysed = crate::document::analyse_through_kept(
        reads,
        session,
        trees,
        entry,
        version,
        None,
        &|_| true,
        false,
        Some(&mut kept),
    );
    let Some(analysed) = analysed else {
        session.forget_shared_surfaces();
        return None;
    };
    let graph: Vec<PathBuf> = analysed
        .loaded
        .iter()
        .filter_map(|loaded| {
            if loaded.id == analysed.entry {
                return Some(entry.key.to_path_buf());
            }
            analysed.map.file(loaded.id).path().map(Path::to_path_buf)
        })
        .collect();
    let mut work = analysed.work;
    work.files = nvs_diagnostics::work::so_far() - before;
    // The parts start from the interner and the signatures this check left,
    // so no worker collects the graph's signatures again. They share one list
    // of the graph's reads: one copy of its paths per plan, in place of one
    // per part.
    let resolution = kept.map(|mut resolution| {
        resolution.keep_signatures(session.share_signatures());
        let reads: Arc<[PathBuf]> = graph.iter().chain(analysed.lent.iter()).cloned().collect();
        resolution.keep_reads(reads, graph.len());
        Arc::new(resolution)
    });
    session.forget_shared_surfaces();
    Some((graph, work, resolution))
}

/// [`analyse_entry`] for one part of a graph a plan resolved: the bodies are
/// checked against `resolution`, and no file is loaded or resolved again. An
/// entry that needs its test folder's table, which the plan did not gather,
/// is analysed whole.
#[allow(clippy::too_many_arguments)]
pub(crate) fn analyse_part(
    reads: &impl Reads,
    session: &mut Session,
    trees: &mut crate::tree_cache::TreeCache,
    resolution: &Resolution,
    entry: Entry<'_>,
    version: i32,
    indexed: impl Fn(&Path) -> bool,
    checks_entry: bool,
    checks_carried: bool,
) -> Option<(Analysed, Analysis)> {
    let before = nvs_diagnostics::work::so_far();
    let started = SystemTime::now();
    let absent = |key: &Path| {
        if key == entry.key {
            !checks_entry
        } else {
            indexed(key)
        }
    };
    if let Some(signatures) = resolution.signatures() {
        session.adopt_signatures(signatures);
    }
    // The part's files are indexed once it ends, so no later part reads their
    // outputs: the program's table takes each one whole, and the cache keeps
    // no second copy of its facts while the part runs.
    session.checks.set_drop_walked(true);
    let shared = resolution.reads();
    let analysed = crate::document::check_resolved(
        reads,
        session,
        resolution.for_part(),
        entry.key,
        version,
        &absent,
        checks_carried,
        before,
    );
    session.checks.set_drop_walked(false);
    session.forget_shared_surfaces();
    if resolution.wants_siblings(&analysed) {
        return analyse_entry(
            reads,
            session,
            trees,
            entry,
            version,
            indexed,
            checks_entry,
            checks_carried,
        );
    }
    let built = build_analysis(
        reads,
        session,
        entry,
        &indexed,
        (analysed, shared),
        (before, started),
    );
    // The records took what each walked file's output kept, and no later
    // part reads it.
    session.forget_walked_stubs(built.0.loaded.iter().map(|loaded| loaded.id));
    Some(built)
}

/// The record of one file `analysed` loaded, under `key`, with its surface
/// rows and what its check looked up.
fn record(
    analysed: &Analysed,
    loaded: &Loaded,
    key: &Arc<Path>,
    stamp: Option<Stamp>,
    (rows, looked_up): (crate::surface::Rows, Option<LookedUp>),
    entry: &Path,
) -> Indexed {
    let text = analysed.map.file(loaded.id).text();
    let scope = FileScope::of(analysed, loaded.id);
    let uses = occurrences(analysed, &scope, loaded, key);
    let (mentions, linked) = doc_mentions(analysed, loaded, key);
    let docs: BTreeSet<PathBuf> = analysed
        .module
        .doc_targets
        .reads_in(loaded.id)
        .map(|path| read_key(path))
        .collect();
    let docs = docs
        .into_iter()
        .map(|path| {
            let now = Input::of(&path);
            (path, now)
        })
        .collect();
    let in_file = |diag: &nvs_diagnostics::Diagnostic| {
        diag.primary_span()
            .is_some_and(|span| span.file == loaded.id)
    };
    let errors = analysed.erring.contains(&loaded.id);
    let first_error = if errors {
        analysed
            .diags
            .iter()
            .filter(|diag| diag.is_error())
            .filter_map(|diag| {
                let span = diag.primary_span().filter(|span| span.file == loaded.id)?;
                Some((span.start, diag))
            })
            .min_by_key(|(start, _)| *start)
            .map(|(start, diag)| FirstError::of(diag, start))
    } else {
        None
    };
    let mut error_counts: BTreeMap<String, u32> = BTreeMap::new();
    for diag in analysed.diags.iter().filter(|diag| diag.is_error()) {
        if in_file(diag) {
            let kind = diag
                .code
                .map_or_else(|| diag.message.clone(), |code| code.as_str().to_owned());
            *error_counts.entry(kind).or_insert(0) += 1;
        }
    }
    let decls = declarations(analysed, &scope, loaded, key, &uses.methods);
    let file = analysed.map.file(loaded.id);
    let places = decls
        .iter()
        .map(|declared| {
            [
                NamePlace::of(file, declared.site.start),
                NamePlace::of(file, declared.site.end),
            ]
        })
        .collect();
    let names = names_of(&decls);
    Indexed {
        decls,
        places,
        names,
        occurrences: uses.occurrences,
        imports: imports(analysed, loaded, key),
        mentions,
        linked,
        docs,
        requests: uses.requests,
        unfollowed: uses.unfollowed,
        constructs: uses.constructs,
        written: written_words(analysed.map.file(loaded.id)),
        queries: uses.queries,
        sole: sole_declaration(&loaded.stmts, analysed.map.file(loaded.id))
            .map(|(_, kind)| DeclKind::of_symbol(kind)),
        errors,
        broken: analysed
            .diags
            .iter()
            .any(|diag| crate::diagnostics::breaks_the_tree(diag) && in_file(diag)),
        first_error,
        error_counts: error_counts.into_iter().collect(),
        rows,
        uses: looked_up,
        content: content_hash(text.as_bytes()),
        stamp,
        from_buffer: false,
        entry: entry.to_path_buf(),
    }
}

/// Every word the string literals of `file` write, each once and sorted, as
/// [`Indexed::written`] keeps them. It reads each token as the lexer makes
/// it, so it keeps no list of them.
fn written_words(file: &SourceFile) -> Vec<Arc<str>> {
    let mut words = BTreeSet::new();
    let mut lexer = Lexer::new(file);
    let mut diags = Diagnostics::new();
    loop {
        let token = lexer.next_token(&mut diags);
        if token.kind == TokenKind::Eof {
            break;
        }
        if !matches!(
            token.kind,
            TokenKind::SingleQuotedString | TokenKind::StringPart
        ) {
            continue;
        }
        for word in text_of(file, token.span).split(|c: char| !(c.is_alphanumeric() || c == '_')) {
            if word.starts_with(|c: char| c.is_alphabetic() || c == '_') {
                words.insert(word);
            }
        }
    }
    words.into_iter().map(Arc::from).collect()
}

/// Builds `map` again from its own entries, so its nodes depend on its
/// contents alone and not on the order they came in. Each key path keeps no
/// room beyond its length.
fn rebuild<V>(map: &mut BTreeMap<PathBuf, V>) {
    *map = std::mem::take(map)
        .into_iter()
        .map(|(mut path, value)| {
            path.shrink_to_fit();
            (path, value)
        })
        .collect();
}

/// [`rebuild`] for a set of paths.
fn rebuild_set(set: &mut BTreeSet<PathBuf>) {
    *set = std::mem::take(set)
        .into_iter()
        .map(|mut path| {
            path.shrink_to_fit();
            path
        })
        .collect();
}

/// Frees the room of `paths` and of each path beyond its length.
fn shrink_paths(paths: &mut Vec<PathBuf>) {
    paths.shrink_to_fit();
    for path in paths {
        path.shrink_to_fit();
    }
}

/// Files `posting` under `symbol`, once, in its sorted place. A name already
/// posted copies no key.
fn add(postings: &mut Postings, symbol: &str, posting: At) {
    add_keyed(postings, symbol, posting, || Arc::from(symbol));
}

/// [`add`] for a name that is already a shared string, which a new key shares.
fn add_shared(postings: &mut Postings, symbol: &Arc<str>, posting: At) {
    add_keyed(postings, symbol, posting, || Arc::clone(symbol));
}

/// [`add`], with `key` making the key of a name not posted yet.
fn add_keyed(postings: &mut Postings, symbol: &str, posting: At, key: impl FnOnce() -> Arc<str>) {
    let Some(posted) = postings.get_mut(symbol) else {
        postings.insert(key(), Posted::One(posting));
        return;
    };
    match posted {
        Posted::One(first) => {
            if *first == posting {
                return;
            }
            let mut entries = Vec::with_capacity(4);
            let first = first.clone();
            if first < posting {
                entries.extend([first, posting]);
            } else {
                entries.extend([posting, first]);
            }
            *posted = Posted::Many(entries);
        }
        Posted::Many(entries) => {
            if entries.last().is_none_or(|last| *last < posting) {
                entries.push(posting);
            } else if let Err(at) = entries.binary_search(&posting) {
                entries.insert(at, posting);
            }
        }
    }
}

/// Removes `posting` from under `symbol`, and the name with it once nothing is
/// left under it, so the map's size follows what is indexed.
fn remove(postings: &mut Postings, symbol: &str, posting: &At) {
    let Some(posted) = postings.get_mut(symbol) else {
        return;
    };
    let empty = match posted {
        Posted::One(only) => only == posting,
        Posted::Many(entries) => {
            if let Ok(at) = entries.binary_search(posting) {
                entries.remove(at);
            }
            entries.is_empty()
        }
    };
    if empty {
        postings.remove(symbol);
    }
}

/// The symbol the cursor at `offset` names, or `None` for a cursor on nothing
/// this index could hold one for.
///
/// The read side's entry point: a reader has a position and the index is keyed
/// by name, so this is the one step between them, and every feature that turns
/// a cursor into a query comes through here rather than reading a name for
/// itself.
///
/// **A name is written two ways and both are answered here.** A use carries
/// what the checker resolved it to, which is [`crate::definition::named_at`] —
/// the same reading `definition` and `hover` answer a cursor with — spelled by
/// `symbol_of` below. A declaration carries the name it *declares*, which no
/// resolution walk sees because a declaration is not an expression, and that is
/// [`declared_at`]. Spelling both in one place is what stops a cursor that
/// jumps to a declaration and a cursor that lists references disagreeing about
/// which name they are about.
///
/// The declaration is asked first. Both readings answering one offset would
/// need a use written inside the bytes of a declared name, which no grammar
/// here has, so the order is which question is cheaper rather than which
/// answer wins.
#[must_use]
pub fn symbol_at(analysed: &Analysed, offset: BytePos) -> Option<String> {
    if let Some((declared, _)) = declared_at(analysed, offset) {
        return Some(declared);
    }
    if let Some(key) = crate::attribute_decls::field_at(analysed, offset) {
        return Some(key.symbol());
    }
    if let Some((target, _)) = named_at(analysed, offset) {
        return Some(symbol_of(&target, &mut Spelled(FxHashSet::default())).to_string());
    }
    doc_symbol_at(analysed, offset)
}

/// The name a doc comment tag argument at `offset` resolved to, spelled the
/// module doc's first decision's way: the class half of `Class::member`
/// answers the class, and the rest of it the member. `None` for a file target.
pub(crate) fn doc_symbol_at(analysed: &Analysed, offset: BytePos) -> Option<String> {
    use crate::definition::{DocNamed, MemberKind, doc_named_at};
    match doc_named_at(analysed, offset)?.1 {
        DocNamed::Class(class) => Some(class.to_string()),
        DocNamed::Member { owner, name, kind } => Some(match kind {
            MemberKind::Property => format!("{owner}::${name}"),
            _ => format!("{owner}::{name}"),
        }),
        DocNamed::File { .. } => None,
    }
}

/// The name a declaration of the entry document writes at `offset`, spelled the
/// module doc's first decision's way.
///
/// The entry document alone, because that is the file a cursor is ever in
/// (`crate::document::Analysed::index`). The two halves are read where
/// [`declarations`] reads them and in the same order — the type from
/// `nvs_hir::SymbolTable`, the member from the declaration's own node — so a
/// name answered here is a name the index is keyed on rather than a second
/// spelling of one.
///
/// The span is where the declaration writes the name, which is what a hover
/// on it underlines.
pub(crate) fn declared_at(analysed: &Analysed, offset: BytePos) -> Option<(String, Span)> {
    if let Some(field) = crate::attribute_decls::declared_fields(analysed, analysed.entry)
        .into_iter()
        .find(|field| covers(field.span, offset))
    {
        return Some((field.symbol(), field.span));
    }
    let scope = FileScope::of(analysed, analysed.entry);
    analysed.module.symbols.iter().find_map(|symbol| {
        if symbol.decl_span.file != analysed.entry {
            return None;
        }
        if covers(symbol.decl_span, offset) {
            return Some((symbol.qname.to_string(), symbol.decl_span));
        }
        let body = declared_body(analysed, &scope, &symbol.qname)?;
        let class = symbol.qname.to_string();
        member_names(&body)
            .into_iter()
            .find(|(name, ..)| covers(*name, offset))
            .and_then(|(name, ..)| Some((member_symbol(&class, body.file, name)?, name)))
    })
}

/// The version recorded for a file no client has open.
///
/// A version is the client's stamp on a buffer and a file read from disk has
/// none. Nothing compares this one: `Documents::is_current` is asked about
/// documents, and the index publishes nothing.
const NO_BUFFER: i32 = 0;

/// What a loaded entry's file says about the entry.
enum Freshness {
    /// The file has the text the entry was indexed from.
    Same,
    /// The same, found by hashing the file, and this is its stamp now.
    Restamped(Option<Stamp>),
    /// The text changed. `plain` says whether the new text writes neither
    /// `require` nor `autoload` ([`nvs_hir::lenders::is_plain`]).
    Changed {
        /// Whether the new text is plain.
        plain: bool,
    },
    /// The file is gone or cannot be read.
    Gone,
}

/// Adds to `inputs` the configuration inputs of each directory of `entries`
/// that it does not cover yet, with what each is now. A directory is covered
/// once its `nvs.toml` is among the inputs, present or absent.
fn add_inputs<'a>(inputs: &mut BTreeMap<PathBuf, Input>, entries: impl Iterator<Item = &'a Path>) {
    let dirs: BTreeSet<&Path> = entries
        .filter_map(Path::parent)
        .filter(|dir| !inputs.contains_key(&dir.join(nvs_config::resolve::LOCAL_FILE)))
        .collect();
    if dirs.is_empty() {
        return;
    }
    let data = nvs_config::data::config_file();
    for input in crate::tree_cache::inputs(dirs.into_iter(), data.as_deref()) {
        let now = Input::of(&input);
        inputs.entry(input).or_insert(now);
    }
}

/// The key a path a doc tag looked for is kept and found under: its
/// canonical path where it resolves, and else the nearest folder on its way
/// that resolves with the rest joined to it (`nvs_diagnostics::folder_key`).
///
/// A file that is gone and a file that was never there get the key they
/// have once they exist, so a watcher's event for a deletion or a creation
/// finds the reads, with the `\\?\` prefix and the case on disk of the
/// folders on Windows. The configuration inputs are keyed the same way
/// ([`SymbolIndex::input_moved`]). **Cost:** one `canonicalize`, and one per
/// missing folder on the way.
pub(crate) fn read_key(path: &Path) -> PathBuf {
    nvs_diagnostics::resolved_key(path).unwrap_or_else(|| nvs_diagnostics::folder_key(path))
}

/// Whether the read kept under `recorded` is of the file `key` names, both
/// [`read_key`]s: under `key` for a folder, or the same path. On Windows and
/// macOS, whose file systems ignore case, a file name that differs only in
/// case is the same file too, so a file created as `Guide.md` answers a tag
/// that looked for a missing `guide.md`.
pub(crate) fn reads_under(recorded: &Path, key: &Path) -> bool {
    if recorded.starts_with(key) {
        return true;
    }
    cfg!(any(windows, target_os = "macos"))
        && recorded.parent() == key.parent()
        && recorded
            .file_name()
            .zip(key.file_name())
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
}

/// [`freshness`] of every file in `files`, in order, on one thread per core.
///
/// Each thread takes one run of the files in order, so the result is the
/// serial one, with the files the threads read counted. Reading and hashing
/// the files whose stamp moved is most of a load, and the threads end before
/// this returns.
fn freshen(
    files: &[(PathBuf, Indexed)],
    started: SystemTime,
) -> (Vec<Freshness>, nvs_diagnostics::work::FileWork) {
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let run = files.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let parts: Vec<_> = files
            .chunks(run)
            .map(|part| {
                scope.spawn(move || {
                    nvs_runtime::budget::run_then_release_pooled_blocks(|| {
                        let before = nvs_diagnostics::work::so_far();
                        let fresh = part
                            .iter()
                            .map(|(key, indexed)| freshness(key, indexed, started))
                            .collect::<Vec<Freshness>>();
                        (fresh, nvs_diagnostics::work::so_far() - before)
                    })
                })
            })
            .collect();
        let mut all = Vec::with_capacity(files.len());
        let mut work = nvs_diagnostics::work::FileWork::default();
        for part in parts {
            match part.join() {
                Ok((fresh, read)) => {
                    all.extend(fresh);
                    work += read;
                }
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        (all, work)
    })
}

/// Whether the file at `key` still has the text `indexed` was built from.
/// `started` is when the load began, which [`Stamp::of`] needs. A file
/// whose size and modification time match its stamp is not read. Every other
/// file is read and hashed, and none is parsed.
///
/// **The bound.** A tool that rewrites a file at the same size, within one
/// tick of the file system's clock after its stamp was taken, is not seen
/// here. A content hash at the long idle would close it.
fn freshness(key: &Path, indexed: &Indexed, started: SystemTime) -> Freshness {
    let Ok(metadata) = std::fs::metadata(key) else {
        return Freshness::Gone;
    };
    if !metadata.is_file() {
        return Freshness::Gone;
    }
    if indexed.stamp.is_some_and(|stamp| stamp.matches(&metadata)) {
        return Freshness::Same;
    }
    let Ok(bytes) = std::fs::read(key) else {
        return Freshness::Gone;
    };
    nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Read);
    if content_hash(&bytes) == indexed.content {
        let stamp = Stamp::of(&metadata, bytes.len(), started);
        return if stamp == indexed.stamp {
            Freshness::Same
        } else {
            Freshness::Restamped(stamp)
        };
    }
    Freshness::Changed {
        plain: std::str::from_utf8(&bytes).is_ok_and(nvs_hir::lenders::is_plain),
    }
}

/// Whether `lenders`, a survey of the tree as an index file stored it, is
/// still what a survey finds, given each file whose text `moved` and whether
/// its new text is plain. The caller has found no file gone, added or left
/// out of the walk.
///
/// A lender is a program whose `require` chain declares `autoload`, so only a
/// file that writes `require` or `autoload` can add, remove or change one. A
/// moved file that is plain now and was plain at the survey (no lender's
/// entry, declaring or requiring file) changes no chain. It can change only
/// which autoloaded classes the lender's walk reads, and the map's own roots
/// claim each of those ([`nvs_hir::AutoloadMap::claims`]). So such a file
/// holds where no lender read it or the reader's map claims it. Any other
/// moved file is a full survey: a file that is not plain may have made a
/// program into a lender, and one that was may have dropped its `require`.
fn lenders_hold(lenders: &[nvs_hir::lenders::Lender], moved: &[(PathBuf, bool)]) -> bool {
    moved.iter().all(|(key, plain)| {
        *plain
            && lenders.iter().all(|lender| {
                lender.entry() != key
                    && lender.declaring().binary_search(key).is_err()
                    && lender.requiring().binary_search(key).is_err()
                    && (lender.reads().binary_search(key).is_err() || lender.map().claims(key))
            })
    })
}

/// The entry points `scope` selects, in path order, each with the version to
/// record for it.
///
/// The open documents are always in it, `Workspace` or not: a file being edited
/// is the one whose names are most likely to have just changed, and under
/// `Open` it is the whole tree.
pub(crate) fn tree(
    documents: &Documents,
    scope: CheckScope,
    root: Option<&Path>,
) -> Vec<(PathBuf, i32)> {
    let mut selected: BTreeMap<PathBuf, i32> = BTreeMap::new();
    for document in documents.iter() {
        if let Some(path) = document.path() {
            selected.insert(canonical_key(path), document.version());
        }
    }
    if scope == CheckScope::Workspace
        && let Some(root) = root
    {
        // The walk starts from the canonical root, joins each name as its
        // directory lists it, and follows no link, so every path it yields is
        // already its own canonical key. Canonicalizing each one again opens
        // the file on Windows, and on a tree of many files that was most of a
        // start's cost.
        for path in nvs_hir::lenders::sources(&canonical_key(root)) {
            selected.entry(path).or_insert(NO_BUFFER);
        }
    }
    selected.into_iter().collect()
}

/// Whether `key`, a canonical path, lies under `root` and under no folder the
/// tree's walk skips below it: `target`, `vendor` and a dot-folder
/// (`nvs_hir::lenders::sources`). A `file` key's own name is not a folder,
/// so a dot-file counts. The ignore files are not read.
fn walked(root: Option<&Path>, key: &Path, file: bool) -> bool {
    let Some(root) = root.map(canonical_key) else {
        return false;
    };
    let Ok(inside) = key.strip_prefix(&root) else {
        return false;
    };
    let folders = if file {
        inside.parent().unwrap_or(inside)
    } else {
        inside
    };
    !folders.components().any(|part| {
        part.as_os_str()
            .to_str()
            .is_some_and(|name| name == "target" || name == "vendor" || name.starts_with('.'))
    })
}

/// The open buffer for `key`, if a client has one.
fn open_document<'a>(documents: &'a Documents, key: &Path) -> Option<&'a crate::Document> {
    documents
        .iter()
        .find(|document| document.path().map(canonical_key).as_deref() == Some(key))
}

/// Every name one file of an analysis declares, in source order.
///
/// The type-level half is `nvs_hir::SymbolTable`'s, read back rather than
/// re-derived, so the index agrees with the checker about which declaration
/// won a duplicated name. The member half is the declaration's own node,
/// because `nvs_hir::MemberTable` records which names a class declares and
/// never where they were written — the same gap [`crate::definition`] closes
/// the same way.
fn declarations<'a>(
    analysed: &'a Analysed,
    scope: &FileScope<'a>,
    loaded: &Loaded,
    path: &Arc<Path>,
    methods: &[(Span, Arc<str>)],
) -> Vec<Declaration> {
    // The list is sized from the file's types and their bodies first, so it is
    // one allocation, and the index keeps no doubling room for as long as it
    // keeps the record. Only an `attribute` declaration's fields can grow it.
    let room = analysed
        .module
        .symbols
        .iter()
        .filter(|symbol| symbol.decl_span.file == loaded.id)
        .map(|symbol| {
            1 + declared_body(analysed, scope, &symbol.qname)
                .map_or(0, |body| body.members.len() + body.cases.len())
        })
        .sum();
    let mut found = Vec::with_capacity(room);
    let mut methods = Methods { methods, next: 0 };

    for symbol in analysed.module.symbols.iter() {
        if symbol.decl_span.file != loaded.id {
            continue;
        }
        let class = symbol.qname.shared();
        let declared = scope.declared_type(&symbol.qname);
        found.push(Declaration {
            symbol: Arc::clone(&class),
            kind: DeclKind::of_symbol(symbol.kind),
            site: site(path, symbol.decl_span),
            // A type declaration carries no visibility modifier: it is reachable
            // from every file that resolves its name.
            visibility: Visibility::Public,
            supertypes: supertypes_of(analysed, &symbol.qname),
            construction: declared.and_then(|(stmt, file)| construction_of(stmt, file)),
            parameters: Vec::new(),
            routes: Vec::new(),
            test: false,
            serves: Features::NONE,
            attributed: declared.is_some_and(|(stmt, file)| {
                attributed(file, stmt.span.start, symbol.decl_span.start)
            }),
            extent: None,
        });
        if let Some(body) = declared_body(analysed, scope, &symbol.qname) {
            members(analysed, &body, &class, path, &mut methods, &mut found);
        }
    }
    // Each field of an `attribute` declaration is a name of its own, under
    // `Name::field`, so a key a payload writes is a use of it.
    for field in crate::attribute_decls::declared_fields(analysed, loaded.id) {
        found.push(Declaration {
            symbol: Arc::from(field.symbol()),
            kind: DeclKind::Field,
            site: site(path, field.span),
            visibility: Visibility::Public,
            supertypes: Vec::new(),
            construction: None,
            parameters: Vec::new(),
            routes: Vec::new(),
            test: false,
            serves: Features::NONE,
            attributed: false,
            extent: None,
        });
    }

    found.sort_by_key(|declared| (declared.site.start, declared.site.end));
    found
}

/// Every name one parse of `file` declares, in source order, spelled as
/// [`declarations`] spells them: each type under the namespace its file
/// writes, its members, a body's own enums with their cases, and each field
/// of an `attribute` declaration.
///
/// The parse alone, with no symbol table, so a type the file declares twice
/// is listed twice, and only the declaration fields an outline shows are
/// set: the name, the kind, the site and the visibility. `nvs code outline`
/// reads this, and the index keeps [`declarations`].
pub(crate) fn parsed_declarations(
    stmts: &[Stmt],
    file: &SourceFile,
    path: &Path,
) -> Vec<Declaration> {
    let mut found = Vec::new();
    parsed_into(
        stmts,
        file,
        &Arc::from(path),
        &mut String::new(),
        &mut found,
    );
    found.sort_by_key(|declared| (declared.site.start, declared.site.end));
    found
}

/// [`parsed_declarations`] over `stmts`, with `namespace` the one the
/// statement form of `namespace` set before them.
fn parsed_into(
    stmts: &[Stmt],
    file: &SourceFile,
    path: &Arc<Path>,
    namespace: &mut String,
    found: &mut Vec<Declaration>,
) {
    for stmt in stmts {
        let (name, kind) = match &stmt.kind {
            StmtKind::NamespaceDecl(decl) => {
                let named = decl
                    .name
                    .map_or("", |name| text_of(file, name.span))
                    .trim_start_matches('\\')
                    .to_owned();
                match &decl.body {
                    Some(body) => parsed_into(&body.stmts, file, path, &mut named.clone(), found),
                    None => *namespace = named,
                }
                continue;
            }
            StmtKind::ClassDecl(decl) => (decl.name.span, DeclKind::Class),
            StmtKind::InterfaceDecl(decl) => (decl.name.span, DeclKind::Interface),
            StmtKind::EnumDecl(decl) => (decl.name.span, DeclKind::Enum),
            StmtKind::TypeAliasDecl(decl) => (decl.name.span, DeclKind::TypeAlias),
            StmtKind::AttributeDecl(decl) => (decl.name.span, DeclKind::Attribute),
            StmtKind::ExtendDecl(decl) => (decl.name.span, DeclKind::Extend),
            _ => continue,
        };
        let written = text_of(file, name);
        if written.is_empty() {
            continue;
        }
        let class = if namespace.is_empty() {
            written.to_owned()
        } else {
            format!("{namespace}\\{written}")
        };
        found.push(outlined(
            class.clone(),
            kind,
            site(path, name),
            Visibility::Public,
        ));
        if let StmtKind::AttributeDecl(decl) = &stmt.kind {
            parsed_fields(&class, &decl.fields, file, path, found);
        }
        if let Some((cases, members)) = body_of(stmt) {
            parsed_members(&class, members, cases, file, path, found);
        }
    }
}

/// The members, the enums and the attribute declarations a body of `class`
/// writes, each enum with its cases and each attribute with its fields.
fn parsed_members(
    class: &str,
    members: &[ClassMember],
    cases: &[EnumCase],
    file: &SourceFile,
    path: &Arc<Path>,
    found: &mut Vec<Declaration>,
) {
    let body = Body {
        members,
        cases,
        file,
    };
    for (name, kind, visibility) in member_names(&body) {
        if let Some(symbol) = member_symbol(class, file, name) {
            found.push(outlined(symbol, kind, site(path, name), visibility));
        }
    }
    for member in members {
        match &member.kind {
            ClassMemberKind::Enum(decl) => {
                let Some(owned) = member_symbol(class, file, decl.name.span) else {
                    continue;
                };
                found.push(outlined(
                    owned.clone(),
                    DeclKind::Enum,
                    site(path, decl.name.span),
                    Visibility::Public,
                ));
                parsed_members(&owned, &decl.members, &decl.cases, file, path, found);
            }
            ClassMemberKind::Attribute(decl) => {
                if let Some(owned) = member_symbol(class, file, decl.name.span) {
                    parsed_fields(&owned, &decl.fields, file, path, found);
                }
            }
            _ => {}
        }
    }
}

/// The fields of the `attribute` declaration `attribute`, each under
/// `attribute::field` as [`declarations`] keeps it.
fn parsed_fields(
    attribute: &str,
    fields: &[nvs_syntax::ast::ShapeField],
    file: &SourceFile,
    path: &Arc<Path>,
    found: &mut Vec<Declaration>,
) {
    for field in fields {
        if let Some(symbol) = member_symbol(attribute, file, field.name) {
            found.push(outlined(
                symbol,
                DeclKind::Field,
                site(path, field.name),
                Visibility::Public,
            ));
        }
    }
}

/// A declaration an outline shows: its name, its kind, its site and its
/// visibility, and nothing the index reads off an analysis.
fn outlined(symbol: String, kind: DeclKind, site: Site, visibility: Visibility) -> Declaration {
    Declaration {
        symbol: Arc::from(symbol),
        kind,
        site,
        visibility,
        supertypes: Vec::new(),
        construction: None,
        parameters: Vec::new(),
        routes: Vec::new(),
        test: false,
        serves: Features::NONE,
        attributed: false,
        extent: None,
    }
}

/// The members and the cases a type's body writes, and the file it is in.
struct Body<'a> {
    members: &'a [ClassMember],
    cases: &'a [EnumCase],
    file: &'a SourceFile,
}

/// The body the type `qname` is declared with, or nothing for a name with no
/// declaration in the analysis.
///
/// An enum a class or interface body owns is no statement, so
/// [`declared_type`] does not find it and [`owned_enum_decl`] finds it through
/// its owner (`rule:enums/class-scoped-enum`). Both spellings of its name are
/// one symbol, so its cases are indexed once and found from either.
fn declared_body<'a>(
    analysed: &'a Analysed,
    scope: &FileScope<'a>,
    qname: &QName,
) -> Option<Body<'a>> {
    if let Some((stmt, file)) = scope.declared_type(qname) {
        let (cases, members) = body_of(stmt)?;
        return Some(Body {
            members,
            cases,
            file,
        });
    }
    let (_, decl) = scope.owned_enum_decl(qname)?;
    let symbol = analysed.module.symbols.get(qname)?;
    Some(Body {
        members: &decl.members,
        cases: &decl.cases,
        file: analysed.map.file(symbol.decl_span.file),
    })
}

/// The members `body` declares, appended to `found`.
///
/// A method's routes and its `#[Test]` mark are read off the analysis's own
/// tables, which name a method `Class::method` exactly as [`member_symbol`]
/// spells it.
fn members(
    analysed: &Analysed,
    body: &Body<'_>,
    class: &str,
    path: &Arc<Path>,
    methods: &mut Methods<'_>,
    found: &mut Vec<Declaration>,
) {
    let tests = analysed.exprs.tests(class).unwrap_or_default();
    for (name, kind, visibility) in member_names(body) {
        let shared = (kind == DeclKind::Method)
            .then(|| methods.symbol(class, text_of(body.file, name), name))
            .flatten();
        let Some(symbol) = shared.or_else(|| shared_member_symbol(class, body.file, name)) else {
            continue;
        };
        let method = kind == DeclKind::Method;
        let routes = if method {
            analysed
                .exprs
                .routes()
                .rows()
                .iter()
                .filter(|row| *row.handler == *symbol)
                .map(|row| format!("{} {}", row.verb.to_ascii_uppercase(), row.path))
                .collect()
        } else {
            Vec::new()
        };
        let test = method && tests.iter().any(|case| case.span == name);
        let member = body
            .members
            .iter()
            .find(|member| member.span.start <= name.start && name.end <= member.span.end);
        let serves = match member {
            Some(member) if method => serves_of(analysed, member.span.start, name),
            _ => Features::NONE,
        };
        found.push(Declaration {
            symbol,
            kind,
            site: site(path, name),
            visibility,
            // A member inherits nothing of its own: what a class extends is a
            // fact about the class, and the override edge a lens shows is read
            // off the two ends of that.
            supertypes: Vec::new(),
            construction: None,
            parameters: if method {
                parameters_of(body, name)
            } else {
                Vec::new()
            },
            routes,
            test,
            serves,
            attributed: member
                .is_some_and(|member| attributed(body.file, member.span.start, name.start)),
            extent: if method { extent_of(body, name) } else { None },
        });
    }
}

/// What a program does with a method whose declaration runs from `start` to
/// its name at `name`, read off the attribute names the checker resolved in
/// that stretch: `routes` for `Core\Route`, `commands` for `Core\Command` and
/// `tests` for `Core\Test`. One pass over the analysis's resolved attribute
/// names per method.
fn serves_of(analysed: &Analysed, start: BytePos, name: Span) -> Features {
    analysed
        .exprs
        .attribute_names()
        .filter(|(span, _)| span.file == name.file && start <= span.start && span.end <= name.start)
        .filter_map(|(_, qname)| match qname.to_string().as_str() {
            "Core\\Route" => Some(Feature::Routes),
            "Core\\Command" => Some(Feature::Commands),
            "Core\\Test" => Some(Feature::Tests),
            _ => None,
        })
        .collect()
}

/// Whether the text of `file` from `start` to `name`, a declaration up to its
/// name, writes an attribute.
fn attributed(file: &SourceFile, start: BytePos, name: BytePos) -> bool {
    file.text()
        .get(start as usize..name as usize)
        .is_some_and(|head| head.contains("#["))
}

/// The bytes of the whole method `body` declares at `name`.
fn extent_of(body: &Body<'_>, name: Span) -> Option<(BytePos, BytePos)> {
    body.members.iter().find_map(|member| match &member.kind {
        ClassMemberKind::Method(method) if method.name == name => {
            Some((member.span.start, member.span.end))
        }
        _ => None,
    })
}

/// The parameters of the method `body` declares at `name`.
fn parameters_of(body: &Body<'_>, name: Span) -> Vec<Parameter> {
    let file = body.file;
    body.members
        .iter()
        .find_map(|member| match &member.kind {
            ClassMemberKind::Method(method) if method.name == name => Some(&method.params),
            _ => None,
        })
        .map_or_else(Vec::new, |params| {
            params
                .iter()
                .map(|param| Parameter {
                    name: text_of(file, param.name).trim_start_matches('$').to_owned(),
                    takes_a_string: param.ty.as_ref().is_none_or(takes_a_string),
                })
                .collect()
        })
}

/// Whether a value of type `ty` may be a string, read from the type's own
/// text. A union may be one when any member may, and a named type always may,
/// because it can be an alias of a string type.
fn takes_a_string(ty: &Type) -> bool {
    match &ty.kind {
        TypeKind::Nullable(inner) | TypeKind::Paren(inner) => takes_a_string(inner),
        TypeKind::Union(members) | TypeKind::Intersection(members) => {
            members.iter().any(takes_a_string)
        }
        TypeKind::Atom(atom) => !matches!(
            atom,
            TypeAtom::Null
                | TypeAtom::Bool
                | TypeAtom::Int
                | TypeAtom::Uint
                | TypeAtom::Float
                | TypeAtom::Decimal
                | TypeAtom::Bytes
                | TypeAtom::TaintedBytes
                | TypeAtom::SecretBytes
                | TypeAtom::SecretTaintedBytes
                | TypeAtom::Array(..)
                | TypeAtom::ClassRef(_)
                | TypeAtom::Object
                | TypeAtom::Shape(_)
                | TypeAtom::Void
                | TypeAtom::Never
                | TypeAtom::True
                | TypeAtom::False
                | TypeAtom::SingleValueInt(_)
        ),
        _ => true,
    }
}

/// The name a class spells its constructor with.
const CONSTRUCTOR: &str = "constructor";

/// What the type `stmt` declares says about `new`, if it is a class.
fn construction_of(stmt: &Stmt, file: &SourceFile) -> Option<Construction> {
    let StmtKind::ClassDecl(decl) = &stmt.kind else {
        return None;
    };
    Some(Construction {
        is_abstract: decl.modifiers.contains(&Modifier::Abstract),
        parameters: decl.members.iter().find_map(|member| match &member.kind {
            ClassMemberKind::Method(method) if text_of(file, method.name) == CONSTRUCTOR => {
                Some(method.params.len())
            }
            _ => None,
        }),
    })
}

/// Every member name `body` declares, with what it declares and where it is
/// readable from, in source order.
///
/// One list for the two questions asked about a member name: [`members`] turns
/// each into an index entry, and [`declared_at`] asks which of them the cursor
/// is on. `ClassMemberKind` is `#[non_exhaustive]` and `Error` is recovery, so
/// a member shape this crate has not heard of declares no name either of them
/// could answer about and contributes none.
fn member_names(body: &Body<'_>) -> Vec<(Span, DeclKind, Visibility)> {
    let mut names: Vec<(Span, DeclKind, Visibility)> = body
        .members
        .iter()
        .filter_map(|member| match &member.kind {
            ClassMemberKind::Property(property) => Some((
                property.name,
                DeclKind::Property,
                visibility_of(&property.modifiers),
            )),
            ClassMemberKind::Const(constant) => Some((
                constant.name,
                DeclKind::Const,
                visibility_of(&constant.modifiers),
            )),
            ClassMemberKind::Method(method) => Some((
                method.name,
                DeclKind::Method,
                visibility_of(&method.modifiers),
            )),
            // An alias takes no modifier and is reachable wherever its owner's
            // name is (`rule:types/class-scoped-alias`).
            ClassMemberKind::TypeAlias(alias) => {
                Some((alias.name.span, DeclKind::TypeAlias, Visibility::Public))
            }
            // So is an attribute a body declares, and its symbol is the
            // `Owner::Index` key `nvs_hir::AliasTable::attribute` has.
            ClassMemberKind::Attribute(decl) => {
                Some((decl.name.span, DeclKind::Attribute, Visibility::Public))
            }
            _ => None,
        })
        .collect();
    // An enum case takes no modifier list and is reachable wherever the enum's
    // own name is.
    names.extend(
        body.cases
            .iter()
            .map(|case| (case.name.span, DeclKind::EnumCase, Visibility::Public)),
    );
    names
}

/// The visibility `modifiers` declares, which is `Public` when they declare
/// none.
///
/// The plain modifiers only: `private(set)` restricts *writes* and leaves the
/// member readable wherever its own visibility says, so a reference to it is
/// still a reference and dimming it would be wrong.
pub(crate) fn visibility_of(modifiers: &[Modifier]) -> Visibility {
    modifiers
        .iter()
        .find_map(|modifier| match modifier {
            Modifier::Public => Some(Visibility::Public),
            Modifier::Protected => Some(Visibility::Protected),
            Modifier::Private => Some(Visibility::Private),
            _ => None,
        })
        .unwrap_or(Visibility::Public)
}

/// The symbol a member of `class` written at `name` spells, or nothing when the
/// name covers no source bytes — a half-typed declaration at the cursor has no
/// name to be a reference to yet.
///
/// A property keeps its `$`, which is how the module doc's first decision tells
/// `C::$x` from `C::x`.
fn member_symbol(class: &str, file: &SourceFile, name: Span) -> Option<String> {
    let spelling = text_of(file, name);
    (!spelling.is_empty()).then(|| {
        // Built at its exact length, in one allocation.
        let mut symbol = String::with_capacity(class.len() + 2 + spelling.len());
        symbol.push_str(class);
        symbol.push_str("::");
        symbol.push_str(spelling);
        symbol
    })
}

/// The method symbols [`method_bodies`] built for a file, read in the order
/// [`declarations`] reaches the same methods, so each is shared and not built
/// again.
struct Methods<'a> {
    methods: &'a [(Span, Arc<str>)],
    /// The first entry not yet shared.
    next: usize,
}

impl Methods<'_> {
    /// The symbol of the method whose name `spelling` is written at `name` in
    /// `class`, when it is the next entry. Otherwise nothing, and the caller
    /// builds it.
    fn symbol(&mut self, class: &str, spelling: &str, name: Span) -> Option<Arc<str>> {
        let (span, symbol) = self.methods.get(self.next)?;
        let covers = span.file == name.file && span.start <= name.start && name.end <= span.end;
        let spells = symbol.len() == class.len() + 2 + spelling.len()
            && symbol.starts_with(class)
            && symbol[class.len()..].starts_with("::")
            && symbol.ends_with(spelling);
        (covers && spells).then(|| {
            self.next += 1;
            Arc::clone(symbol)
        })
    }
}

/// [`member_symbol`] as one shared string, shared with every other use of the
/// name on this thread ([`nvs_hir::uses::shared_name`]).
fn shared_member_symbol(class: &str, file: &SourceFile, name: Span) -> Option<Arc<str>> {
    let spelling = text_of(file, name);
    (!spelling.is_empty()).then(|| {
        nvs_hir::qname::with_joined(
            [class, "::", spelling].into_iter(),
            nvs_hir::uses::shared_name,
        )
    })
}

/// The names `qname` directly extends or implements, spelled the way the
/// module doc's first decision spells a type.
///
/// Read off `nvs_hir`'s resolved graph and never off the `extends` clause's own
/// text: what is written there is a relative or imported spelling, and the
/// index keys on the fully-qualified name the checker resolved it to.
fn supertypes_of(analysed: &Analysed, qname: &QName) -> Vec<String> {
    analysed
        .module
        .graph
        .get(qname)
        .map_or_else(Vec::new, |links| {
            links
                .extends
                .iter()
                .chain(links.implements.iter())
                .map(QName::to_string)
                .collect()
        })
}

/// Every resolved use one file of an analysis writes, in source order.
///
/// Two walks, because a name is written in two kinds of place. The expressions
/// are one walk of the statements the analysis already parsed, asking the type
/// phase's own table what each node resolved to — which is
/// `rule:ide/five-features-are-one-reference-index`'s occurrence side and
/// `rule:ide/the-request-set-is-closed`'s resolution applied to every
/// occurrence rather than to the one under a cursor. Nothing is
/// re-resolved here: [`target_in`] is the same reading `definition` and `hover`
/// answer a cursor with, so a reference list and a jump cannot disagree.
///
/// The `extends` and `implements` clauses are the second walk, because a clause
/// is not an expression and no entry of [`Analysed::exprs`](crate::Analysed)
/// covers one. What such a name resolved to is `nvs_hir::ClassLinks`, off the
/// same graph [`supertypes_of`] reads the declaration side from, so an
/// interface counts the classes that implement it and the two sides of one
/// inheritance edge come out of one resolution.
///
/// The written types are the third walk: every class name in a type
/// annotation, and every class written in front of `::`, resolved with the
/// namespace and imports of the file that writes it ([`FileScope::written_name`],
/// the reading a cursor on it gets). Only a type the program declares is
/// recorded, so a `Core` class in an annotation adds nothing. Rename reads
/// these sites to rename a type.
///
/// A use is recorded at the **name**, which [`named`] reads off the node rather
/// than off the expression around it: a highlight box is drawn on exactly the
/// span answered here, and `$u->greet()` highlighted from `$u` is a box around
/// the wrong word.
///
/// **Each use records the method whose body it is written in**, which makes a
/// use that resolved to a method an edge of the call graph
/// (`rule:ide/used-by-counts-the-routes-and-tests-that-reach-a-method`). The
/// method is the innermost method declaration around the use, read off the
/// same declarations [`declarations`] reads, so the caller is spelled the way
/// a [`Declaration`] is. The walk also records the two things the call graph
/// reads beside the uses: a `Core\Test::request` the route table matched, and
/// a call the graph does not follow ([`Uses`]).
fn occurrences<'a>(
    analysed: &'a Analysed,
    scope: &FileScope<'a>,
    loaded: &Loaded,
    path: &Arc<Path>,
) -> Uses {
    let mut found = FOUND.take();
    let mut spelled = Spelled::take();
    let mut requests = Vec::new();
    let mut unfollowed = Vec::new();
    let mut constructs = Vec::new();
    let mut queries = Vec::new();
    let methods = method_bodies(analysed, scope, loaded);
    let caller = |span: Span| caller_at(&methods, span);
    let file = analysed.map.file(loaded.id);
    let mut table = None;

    let mut nodes = NODES.take();
    walk::flat_of_stmts(&loaded.stmts, &mut nodes);
    for node in walk::Flat::each(&nodes) {
        found.extend(
            class_qualifier(analysed, scope, node, path).map(|used| Occurrence {
                caller: caller(node.span),
                ..used
            }),
        );
        let info = analysed.exprs.lookup(node.span);
        // Every call a recorded request can name by line: a statement, an
        // HTTP call, a cache or session read or write, or a file open.
        if let Some(ExprInfo::Call(call)) = info
            && nvs_types::core_records_site(call.class.as_str(), &call.method)
        {
            queries.push((node.span.start, node.span.end));
        }
        if let Some(ExprInfo::Call(call)) = info
            && call.class.as_str() == "Core\\Reflect\\ClassInfo"
            && matches!(&*call.method, "call" | "construct")
        {
            unfollowed.push(Occurrence {
                symbol: reflected_symbol(analysed, loaded, &nodes, &methods, node, &call.method),
                site: site(path, flat_named(node)),
                caller: caller(node.span),
            });
        }
        // A call of a callable value, and a callable value passed to `Core`,
        // may run every method taken as a value that fits it.
        if let Some(symbol) = value_call(node, info) {
            unfollowed.push(Occurrence {
                symbol,
                site: site(path, flat_named(node)),
                caller: caller(node.span),
            });
        }
        if let Some(ExprInfo::Call(call)) = info
            && passes_a_callable_value(analysed, file, node, call)
        {
            unfollowed.push(Occurrence {
                symbol: Arc::from(VALUE_CALL),
                site: site(path, flat_named(node)),
                caller: caller(node.span),
            });
        }
        // A `new` runs the constructor its class declares or inherits, and a
        // `new $cls(...)` the bound's or an override of it.
        if let Some(
            ExprInfo::New {
                ctor: Some(ctor), ..
            }
            | ExprInfo::NewDynamic {
                ctor: Some(ctor), ..
            },
        ) = info
        {
            constructs.push(Occurrence {
                symbol: symbol_of(&Target::Method(ctor), &mut spelled),
                site: site(path, flat_named(node)),
                caller: caller(node.span),
            });
        }
        // A `Core\Program` member the compiler answers records no call, so
        // its use is recorded here: the unused check reads it.
        if info.is_some_and(|info| matches!(info, ExprInfo::ProgramClasses { .. })) {
            found.push(Occurrence {
                symbol: spelled.of(["Core\\Program::", "classes"]),
                site: site(path, flat_named(node)),
                caller: caller(node.span),
            });
            continue;
        }
        let resolved = info.and_then(|info| Some((info, target_in(analysed, info)?)));
        let Some((info, target)) = resolved else {
            // A call by name that resolved to no one method: on a `mixed`
            // receiver, or one the checker reported.
            if matches!(node.kind, "MethodCall" | "StaticCall")
                && let Some(name) = node.name
            {
                unfollowed.push(Occurrence {
                    symbol: joined(["::", text_of(file, name)]),
                    site: site(path, name),
                    caller: caller(node.span),
                });
            }
            continue;
        };
        let symbol = symbol_of(&target, &mut spelled);
        let callable = matches!(info, ExprInfo::CallableRef(_));
        if callable {
            unfollowed.push(Occurrence {
                symbol: Arc::clone(&symbol),
                site: site(path, flat_named(node)),
                caller: caller(node.span),
            });
        }
        if let ExprInfo::Call(call) = info
            && let Some(sent) = request_sent(analysed, file, call, node, &mut table)
        {
            requests.push(Occurrence {
                symbol: spelled.of([sent.0.as_str()]),
                site: site(path, sent.1),
                caller: caller(node.span),
            });
        }
        found.push(Occurrence {
            symbol,
            site: site(path, flat_named(node)),
            caller: if callable { None } else { caller(node.span) },
        });
        found.extend(case_qualifier(info, node, path).map(|used| Occurrence {
            caller: caller(node.span),
            ..used
        }));
    }

    for symbol in analysed.module.symbols.iter() {
        if symbol.decl_span.file != loaded.id {
            continue;
        }
        let Some(links) = analysed.module.graph.get(&symbol.qname) else {
            continue;
        };
        let Some((stmt, _)) = scope.declared_type(&symbol.qname) else {
            continue;
        };
        let (extends, implements) = supertype_names(stmt);
        clause_uses(&extends, &links.extends, path, &mut found);
        clause_uses(&implements, &links.implements, path, &mut found);
    }
    found.extend(compared_names(analysed, scope, loaded, path));

    let (mut names, mut qualified) = TYPE_NAMES.take();
    names.clear();
    qualified.clear();
    for ty in written_types_in(&loaded.stmts, 0, BytePos::MAX) {
        type_names(ty, &mut names, &mut qualified);
    }
    // A bare name inside an owner's body is the owner's alias first, as the
    // cursor reads it ([`FileScope::owned_alias`]).
    for &name in &names {
        let symbol = scope
            .owned_alias(name)
            .map(|(owner, alias)| spelled.of([owner.as_str(), "::", alias]))
            .or_else(|| declared_name(analysed, scope, name));
        if let Some(symbol) = symbol {
            found.push(Occurrence {
                symbol,
                site: site(path, name),
                caller: caller(name),
            });
        }
    }
    // `Owner::Name` in a type is a use of the owner, and of the alias or the
    // enum it declares under that name.
    for &(owner, member) in &qualified {
        let Some(class) = scope
            .written_name(owner)
            .and_then(|written| analysed.module.symbols.get(&written))
        else {
            continue;
        };
        found.push(Occurrence {
            symbol: class.qname.shared(),
            site: site(path, owner),
            caller: caller(owner),
        });
        if let Some(symbol) =
            owned_member(analysed, &class.qname, text_of(file, member), &mut spelled)
        {
            found.push(Occurrence {
                symbol,
                site: site(path, member),
                caller: caller(member),
            });
        }
    }
    if names.capacity() <= TYPE_NAMES_KEPT && qualified.capacity() <= TYPE_NAMES_KEPT {
        TYPE_NAMES.set((names, qualified));
    }

    // Every `#[Name]` and every retrieval's `<Name>` is a use of the attribute
    // declaration the checker resolved it to. A namespace-level one written
    // in a type argument is also found by the walk above, and the dedup below
    // keeps one.
    for (span, name) in attribute_uses(analysed, loaded.id) {
        found.push(Occurrence {
            symbol: name.shared(),
            site: site(path, span),
            caller: caller(span),
        });
    }
    // Every key a payload writes is a use of the field it names.
    for key in crate::attribute_decls::written_keys_in(analysed, loaded.id, &nodes) {
        found.push(Occurrence {
            symbol: spelled.of([key.attribute.as_str(), "::", key.name]),
            site: site(path, key.span),
            caller: caller(key.span),
        });
    }

    // Two nodes can cover the same bytes — a statement that is one expression —
    // and both read the same entry out of the table. The sort is also what puts
    // the two walks into the one order the index answers in.
    spelled.done();
    found.sort();
    found.dedup();
    let mut occurrences = Vec::with_capacity(found.len());
    occurrences.append(&mut found);
    if found.capacity() <= FOUND_KEPT {
        FOUND.set(found);
    }
    if nodes.capacity() <= NODES_KEPT {
        nodes.clear();
        NODES.set(nodes);
    }
    requests.sort();
    requests.dedup();
    constructs.sort();
    constructs.dedup();
    queries.sort();
    queries.dedup();
    Uses {
        occurrences,
        requests,
        unfollowed,
        constructs,
        queries,
        methods,
    }
}

/// The most occurrences of room a thread keeps for its next file's
/// [`occurrences`].
const FOUND_KEPT: usize = 8192;

/// The most type names of room a thread keeps in each of [`TYPE_NAMES`]' lists.
const TYPE_NAMES_KEPT: usize = 4096;

/// A file's bare and qualified type names, as [`occurrences`] collects them.
type TypeNames = (Vec<Span>, Vec<(Span, Span)>);

thread_local! {
    /// The list [`occurrences`] collects a file's uses in, kept emptied
    /// between files. A record keeps an exact copy of what it collected, so no
    /// record keeps the room the list grew, and a file after the first grows
    /// no list. **What it spends:** per thread that indexes files, up to
    /// [`FOUND_KEPT`] occurrences of room (512 KiB), for as long as the thread
    /// lives.
    static FOUND: std::cell::Cell<Vec<Occurrence>> = const { std::cell::Cell::new(Vec::new()) };

    /// The flat walk of the file [`occurrences`] reads, kept between files.
    /// **What it spends:** per thread that indexes files, up to
    /// [`NODES_KEPT`] nodes of room (640 KiB), for as long as the thread lives.
    static NODES: std::cell::Cell<Vec<walk::FlatNode>> = const { std::cell::Cell::new(Vec::new()) };

    /// The two lists [`occurrences`] collects a file's written type names in, kept
    /// emptied between files. **What it spends:** per thread that indexes files, up to
    /// [`TYPE_NAMES_KEPT`] names of room in each (144 KiB), for as long as the thread lives.
    static TYPE_NAMES: std::cell::Cell<TypeNames> =
        const { std::cell::Cell::new((Vec::new(), Vec::new())) };
}

/// The most nodes of room a thread keeps for its next file's walk in
/// [`occurrences`].
const NODES_KEPT: usize = 8192;

/// Every property name a property callback this file declares compares with
/// its name parameter, as a use of that property
/// (`rule:classes/a-compared-property-name-is-a-use`,
/// [`nvs_hir::compared_names`]).
///
/// The callback's class has to implement the interface that declares the
/// callback, and the body may not write the parameter. The property is the one
/// the class or a class above it declares, nearest first, which is the symbol
/// a `$this->` read of it resolves to. A name no such class declares records
/// nothing, and `nvs_types` warns at it.
fn compared_names<'a>(
    analysed: &'a Analysed,
    scope: &FileScope<'a>,
    loaded: &Loaded,
    path: &Arc<Path>,
) -> Vec<Occurrence> {
    let graph = &analysed.module.graph;
    let mut found = Vec::new();
    for symbol in analysed.module.symbols.iter() {
        if symbol.decl_span.file != loaded.id {
            continue;
        }
        let Some((stmt, file)) = scope.declared_type(&symbol.qname) else {
            continue;
        };
        let StmtKind::ClassDecl(decl) = &stmt.kind else {
            continue;
        };
        let class = symbol.qname.to_string();
        for (method, interface, names) in
            nvs_hir::compared_names::callbacks_in(&decl.members, file.text())
        {
            let implements = nvs_hir::hierarchy::implements_interface(
                &symbol.qname,
                &QName::parse(interface),
                graph,
            );
            if names.assigned.is_some() || !implements {
                continue;
            }
            let caller = shared_member_symbol(&class, file, method.name);
            for span in names.compared {
                let property = format!("${}", text_of(file, span));
                let owner = nvs_hir::hierarchy::find_in_ancestors(&symbol.qname, graph, |above| {
                    declares_property(analysed, scope, above, &property).then_some(above)
                });
                if let Some(owner) = owner {
                    found.push(Occurrence {
                        symbol: joined([owner.as_str(), "::", &property]),
                        site: site(path, span),
                        caller: caller.clone(),
                    });
                }
            }
        }
    }
    found
}

/// Whether the body `class` is declared with declares the property `property`,
/// `$` included.
fn declares_property<'a>(
    analysed: &'a Analysed,
    scope: &FileScope<'a>,
    class: &QName,
    property: &str,
) -> bool {
    declared_body(analysed, scope, class).is_some_and(|body| {
        body.members.iter().any(|member| {
            matches!(&member.kind, ClassMemberKind::Property(declared)
                if text_of(body.file, declared.name) == property)
        })
    })
}

/// What [`occurrences`] reads off one file.
struct Uses {
    /// Every resolved use, in source order.
    occurrences: Vec<Occurrence>,
    /// Every `Core\Test::request` the route table matched, against the
    /// handler of the route it matched.
    requests: Vec<Occurrence>,
    /// Every call no one resolved method names, spelled as
    /// [`SymbolIndex::unfollowed`] looks one up.
    unfollowed: Vec<Occurrence>,
    /// Every `new` that runs a constructor, against that constructor.
    constructs: Vec<Occurrence>,
    /// Every `Core\Db` call that sends a statement, as the call's start and end.
    queries: Vec<(BytePos, BytePos)>,
    /// Every method with a body the file declares, as [`method_bodies`] gives
    /// them. [`declarations`] shares each symbol, so a method's name is built once.
    methods: Vec<(Span, Arc<str>)>,
}

/// Every method with a body that one file declares: the whole declaration's
/// span, and the method's symbol.
fn method_bodies<'a>(
    analysed: &'a Analysed,
    scope: &FileScope<'a>,
    loaded: &Loaded,
) -> Vec<(Span, Arc<str>)> {
    let mut found = Vec::new();
    for symbol in analysed.module.symbols.iter() {
        if symbol.decl_span.file != loaded.id {
            continue;
        }
        let Some(body) = declared_body(analysed, scope, &symbol.qname) else {
            continue;
        };
        let class = symbol.qname.as_str();
        for member in body.members {
            if let ClassMemberKind::Method(method) = &member.kind
                && method.body.is_some()
                && let Some(declared) = shared_member_symbol(class, body.file, method.name)
            {
                found.push((member.span, declared));
            }
        }
    }
    found
}

/// The innermost method in `methods` whose declaration covers `span`.
///
/// Innermost, because a method of an anonymous class is written inside the
/// body of another method.
fn caller_at(methods: &[(Span, Arc<str>)], span: Span) -> Option<Arc<str>> {
    methods
        .iter()
        .filter(|(body, _)| body.start <= span.start && span.end <= body.end)
        .min_by_key(|(body, _)| body.end - body.start)
        .map(|(_, declared)| declared.clone())
}

/// The handler a `Core\Test::request` call reaches, and the span of its path
/// literal, when the call writes its method as a `Core\Http\Method` case and
/// its path as a string literal, and the route table matches the two.
///
/// The match is `nvs_runtime::routes::Routes::match_request` over the table
/// `nvs_types::crossing::runtime_routes` builds, which is the server's own
/// matcher over the server's own table. `table` builds it once per file, at
/// the first such call. A path built at run time matches nothing here.
fn request_sent(
    analysed: &Analysed,
    file: &SourceFile,
    call: &nvs_types::ResolvedCall,
    node: walk::Flat<'_>,
    table: &mut Option<nvs_runtime::routes::Routes>,
) -> Option<(String, Span)> {
    if call.class.as_str() != TEST_CLASS || &*call.method != "request" {
        return None;
    }
    // The class written in front of `::` is the first child, and the
    // arguments follow it in order.
    let mut args = node.children().skip(1);
    let verb = match analysed.exprs.lookup(args.next()?.span)? {
        ExprInfo::EnumCase { case, .. } => case,
        _ => return None,
    };
    let path = args.next()?;
    if path.kind != "Str" {
        return None;
    }
    let text = nvs_syntax::string_lit::cook_string_literal(file, path.span);
    let routes = table.get_or_insert_with(|| nvs_types::crossing::runtime_routes(&analysed.exprs));
    let matched = routes.match_request(verb, &text)?;
    Some((matched.route().handler().to_owned(), path.span))
}

/// The class whose `request` method sends a request through the routes in a
/// test (`rule:testing/in-process-request`).
const TEST_CLASS: &str = "Core\\Test";

/// The entry of [`Indexed::unfollowed`] for a call by a name known only when
/// the program runs. It is neither a symbol nor `::` and a method's name, so
/// [`SymbolIndex::unfollowed`] never matches it.
const NAMED_AT_RUN_TIME: &str = "<named at run time>";

/// The entry of [`Indexed::unfollowed`] for a call that runs a callable
/// value: alone for a value of any parameter count, and followed by the count
/// for a call through a signature (`()2`). Every such entry is posted under
/// this key alone ([`unfollowed_key`]), and no symbol starts with it.
const VALUE_CALL: &str = "()";

/// The key [`SymbolIndex::by_unfollowed`] posts `symbol` under: [`VALUE_CALL`]
/// for every call of a callable value, so one lookup finds them all.
fn unfollowed_key(symbol: &str) -> &str {
    if symbol.starts_with(VALUE_CALL) {
        VALUE_CALL
    } else if symbol.starts_with(REFLECTED) {
        REFLECTED
    } else {
        symbol
    }
}

/// The start of the [`Indexed::unfollowed`] entry of a `Core\Reflect\ClassInfo`
/// `call` or `construct` whose class is known: `<reflect>Shop` where the name
/// is not known, and `<reflect>Shop::total` where it is. Every such entry is
/// posted under this key alone ([`unfollowed_key`]), and no symbol starts
/// with it.
const REFLECTED: &str = "<reflect>";

/// The [`Indexed::unfollowed`] symbol of `node`, a `Core\Reflect\ClassInfo`
/// call of `method`, `call` or `construct`.
///
/// The name is the string literal `call` passes as its `name`, and
/// `constructor` for `construct`. The class is the one the receiver describes
/// ([`described_class`]). With both, the entry is [`REFLECTED`], the class and
/// the name. With the class alone, [`REFLECTED`] and the class. With the name
/// alone, `::` and the name, as a call on a `mixed` receiver is. With neither,
/// [`NAMED_AT_RUN_TIME`].
fn reflected_symbol(
    analysed: &Analysed,
    loaded: &Loaded,
    nodes: &[walk::FlatNode],
    methods: &[(Span, Arc<str>)],
    node: walk::Flat<'_>,
    method: &str,
) -> Arc<str> {
    let file = analysed.map.file(loaded.id);
    let name = if method == "construct" {
        Some("constructor".to_owned())
    } else {
        positional_arg(file, node, 1).and_then(|arg| written_text(analysed, file, arg))
    };
    let class = described_class(analysed, loaded, nodes, methods, node);
    match (class, name) {
        (Some(class), Some(name)) => joined([REFLECTED, &class, "::", &name]),
        (Some(class), None) => joined([REFLECTED, &class]),
        (None, Some(name)) => joined(["::", &name]),
        (None, None) => Arc::from(NAMED_AT_RUN_TIME),
    }
}

/// The class a `ClassInfo` call's receiver describes, when the index can
/// trace it: `Core\Reflect::forClass` with `X::class` or a string literal,
/// or `Core\Reflect::forObject` with `$this` or a variable of a class type,
/// written as the receiver or as the value of a variable assigned once in
/// the same method. A variable's class is a bound: the object may be of a
/// class below it.
fn described_class(
    analysed: &Analysed,
    loaded: &Loaded,
    nodes: &[walk::FlatNode],
    methods: &[(Span, Arc<str>)],
    node: walk::Flat<'_>,
) -> Option<String> {
    let file = analysed.map.file(loaded.id);
    let mut receiver = node.first_child()?;
    if receiver.kind == "Variable" {
        receiver = assigned_once(file, nodes, methods, receiver)?;
    }
    let Some(ExprInfo::Call(made)) = analysed.exprs.lookup(receiver.span) else {
        return None;
    };
    if made.class.as_str() != "Core\\Reflect" {
        return None;
    }
    let arg = positional_arg(file, receiver, 0)?;
    match &*made.method {
        "forClass" => written_text(analysed, file, arg),
        "forObject" if arg.kind == "Variable" => {
            let written = text_of(file, arg.span);
            if written == "$this" {
                let caller = caller_at(methods, arg.span)?;
                return owner_of(&caller).map(str::to_owned);
            }
            let ty =
                analysed
                    .exprs
                    .local_ty(loaded.id, written.strip_prefix('$')?, arg.span.start)?;
            class_of(&analysed.interner, ty)
        }
        _ => None,
    }
    .map(|class| class.trim_start_matches('\\').to_owned())
}

/// The value of the variable `read`, when one declaration with a value or
/// one plain `=` in the same method gives it a value, and nothing else there
/// assigns it.
fn assigned_once<'a>(
    file: &SourceFile,
    nodes: &'a [walk::FlatNode],
    methods: &[(Span, Arc<str>)],
    read: walk::Flat<'a>,
) -> Option<walk::Flat<'a>> {
    let name = text_of(file, read.span);
    let caller = caller_at(methods, read.span);
    let text = file.text();
    let mut found = None;
    for node in walk::Flat::each(nodes) {
        // The variable's span, the value's, and whether `=` alone is
        // written between them.
        let (target, value) = match node.kind {
            "LocalDecl" => {
                let Some(target) = node.name else {
                    continue;
                };
                let value = node
                    .children()
                    .last()
                    .filter(|value| value.span.start >= target.end);
                (target, value.map(|value| (value, value.span)))
            }
            "Assign" => {
                let mut sides = node.children();
                let Some(target) = sides.next().filter(|side| side.kind == "Variable") else {
                    continue;
                };
                (target.span, sides.next().map(|value| (value, value.span)))
            }
            _ => continue,
        };
        if text_of(file, target) != name || caller_at(methods, node.span) != caller {
            continue;
        }
        let Some((value, at)) = value else {
            if node.kind == "LocalDecl" {
                continue;
            }
            return None;
        };
        let between = text
            .get(target.range().end..at.range().start)
            .unwrap_or_default();
        if found.is_some() || between.trim() != "=" {
            return None;
        }
        found = Some(value);
    }
    found
}

/// The argument at `at` of the call `node`, when every argument is written
/// in its place: a named or a spread argument may land anywhere.
fn positional_arg<'a>(
    file: &SourceFile,
    node: walk::Flat<'a>,
    at: usize,
) -> Option<walk::Flat<'a>> {
    let text = file.text();
    let mut args = node
        .children()
        .skip(1)
        .filter(|arg| arg.kind != "ShapeType");
    let placed = args.all(|arg| {
        let written = text
            .get(..arg.span.range().start)
            .unwrap_or_default()
            .trim_end();
        !written.ends_with(':') && !written.ends_with("...")
    });
    if !placed {
        return None;
    }
    node.children()
        .skip(1)
        .filter(|arg| arg.kind != "ShapeType")
        .nth(at)
}

/// The text `arg` always is: a string literal with no holes, `X::class`, or
/// a constant whose value is a string.
fn written_text(analysed: &Analysed, file: &SourceFile, arg: walk::Flat<'_>) -> Option<String> {
    if arg.kind == "Str" {
        return Some(nvs_syntax::string_lit::cook_string_literal(file, arg.span));
    }
    match analysed.exprs.lookup(arg.span)? {
        ExprInfo::CoreConst { value } | ExprInfo::ClassConst { value, .. } => match value {
            nvs_types::ConstArg::Str(text) => Some(text.clone()),
            nvs_types::ConstArg::ClassRef(class) => Some(class.to_string()),
            _ => None,
        },
        ExprInfo::ClassRefConst { class } => Some(class.to_string()),
        _ => None,
    }
}

/// The class `ty` names, alone or beside `null`.
fn class_of(interner: &nvs_types::TypeInterner, ty: nvs_types::TypeId) -> Option<String> {
    match interner.get(ty) {
        nvs_types::Ty::Class(class, _) => Some(class.to_string()),
        nvs_types::Ty::Union(members) => {
            let mut classes = members
                .iter()
                .filter(|member| !matches!(interner.get(**member), nvs_types::Ty::Null))
                .map(|member| class_of(interner, *member));
            let class = classes.next()??;
            classes.next().is_none().then_some(class)
        }
        _ => None,
    }
}

/// The [`Indexed::unfollowed`] symbol of `node` when it calls a callable
/// value, such as `$f()` or `($this->run)(1)`: [`VALUE_CALL`] and the
/// argument count where the checker proved the call through a signature, and
/// [`VALUE_CALL`] alone where the value is a plain `callable` or `mixed`. A
/// function called by its name and a closure called where it is written are
/// not such calls.
fn value_call(node: walk::Flat<'_>, info: Option<&ExprInfo>) -> Option<Arc<str>> {
    if node.kind != "Call" {
        return None;
    }
    let callee = node.first_child()?;
    if matches!(callee.kind, "ConstFetch" | "Fn") {
        return None;
    }
    Some(match info {
        Some(ExprInfo::CallThroughSignature { params, .. }) => {
            joined([VALUE_CALL, params.len().to_string().as_str()])
        }
        _ => Arc::from(VALUE_CALL),
    })
}

/// Whether `node`, a call `call` resolved to, passes a `Core` method a value
/// for a `callable` parameter that is not a method reference or a closure
/// written in the call. `Core` runs that value, and it may be any method taken
/// as a value. A named or spread argument may land on any parameter, so it
/// counts whenever the method has a `callable` parameter at all.
fn passes_a_callable_value(
    analysed: &Analysed,
    file: &SourceFile,
    node: walk::Flat<'_>,
    call: &nvs_types::ResolvedCall,
) -> bool {
    if !call.class.as_str().starts_with("Core\\")
        || !matches!(node.kind, "Call" | "MethodCall" | "StaticCall")
    {
        return false;
    }
    let takes = |ty: &nvs_types::TypeId| takes_a_callable(&analysed.interner, *ty);
    if !call.param_tys.iter().any(takes) {
        return false;
    }
    let text = file.text();
    node.children()
        .skip(1)
        .filter(|arg| arg.kind != "ShapeType")
        .enumerate()
        .any(|(at, arg)| {
            let fresh = arg.kind == "Fn"
                || matches!(
                    analysed.exprs.lookup(arg.span),
                    Some(ExprInfo::CallableRef(_))
                );
            if fresh {
                return false;
            }
            let written = text
                .get(..arg.span.range().start)
                .unwrap_or_default()
                .trim_end();
            let placed = call
                .param_tys
                .get(at)
                .or_else(|| call.param_tys.last().filter(|_| call.variadic));
            written.ends_with(':') || written.ends_with("...") || placed.is_some_and(takes)
        })
}

/// Whether a value of type `ty` may be a callable that is run.
fn takes_a_callable(interner: &nvs_types::TypeInterner, ty: nvs_types::TypeId) -> bool {
    match interner.get(ty) {
        nvs_types::Ty::Callable | nvs_types::Ty::CallableSig { .. } => true,
        nvs_types::Ty::Union(members) => members
            .iter()
            .any(|member| takes_a_callable(interner, *member)),
        _ => false,
    }
}

/// One occurrence per clause entry, at the name written and against the name it
/// resolved to.
///
/// Paired off by position, which is [`crate::definition::paired`] and is read
/// by [`crate::definition::clause_at`] as well, so the name a clause entry is
/// recorded against is the name a cursor standing on it asks about.
fn clause_uses(
    written: &[Span],
    resolved: &[QName],
    path: &Arc<Path>,
    found: &mut Vec<Occurrence>,
) {
    let (names, qnames) = paired(written, resolved);
    for (name, qname) in names.iter().zip(qnames) {
        found.push(Occurrence {
            symbol: qname.shared(),
            site: site(path, *name),
            caller: None,
        });
    }
}

/// The enum an `Enum::Case` read writes in front of the case, as a use of the
/// enum itself — and `None` for every other recorded expression.
///
/// The one production that leaves two occurrences, because it is the one that
/// writes two names this walk can key both of: the case is what the read
/// resolved to, and no enum extends another, so the name in front of it is
/// necessarily the enum the entry already carries. `Cart::LIMIT` writes two
/// names as well and only the constant's is proven — the class written may be a
/// subclass of the one that declares it — so the qualifier is left alone there
/// rather than keyed under a name the source did not write.
///
/// The cursor side answers the same two names, and at the same two spans:
/// [`crate::definition::named_at`] reads the qualifier off the node inside the
/// production, so a reader who clicks `Status` is asked about the enum and one
/// who clicks `Draft` about the case.
fn case_qualifier(info: &ExprInfo, node: walk::Flat<'_>, path: &Arc<Path>) -> Option<Occurrence> {
    let ExprInfo::EnumCase { enum_, .. } = info else {
        return None;
    };
    let written = node.first_child()?;
    Some(Occurrence {
        symbol: enum_.shared(),
        site: site(path, written.name.unwrap_or(written.span)),
        caller: None,
    })
}

/// The class written in front of `::` in a static call, a static property, a
/// class constant or `::class`, as a use of that class — and `None` for every
/// other node, and for a qualifier that names no type the program declares.
///
/// The name is resolved as written, with the namespace and imports of its own
/// file ([`FileScope::written_name`]), so `Cart::LIMIT` records `Cart` even where the
/// constant is declared on a parent. `self`, `static` and `parent` are no
/// name, so they record nothing.
fn class_qualifier(
    analysed: &Analysed,
    scope: &FileScope<'_>,
    node: walk::Flat<'_>,
    path: &Arc<Path>,
) -> Option<Occurrence> {
    if !matches!(
        node.kind,
        "StaticCall" | "StaticPropertyAccess" | "ClassConstAccess" | "ClassNameConst"
    ) {
        return None;
    }
    let written = node.first_child()?;
    if written.kind != "ConstFetch" {
        return None;
    }
    let name = written.name?;
    Some(Occurrence {
        symbol: declared_name(analysed, scope, name)?,
        site: site(path, name),
        caller: None,
    })
}

/// The type the name written at `name` in the file of `scope` resolves to,
/// spelled the module doc's way, when the program declares it.
fn declared_name(analysed: &Analysed, scope: &FileScope<'_>, name: Span) -> Option<Arc<str>> {
    let resolved = scope.written_name(name)?;
    let symbol = analysed.module.symbols.get(&resolved)?;
    Some(symbol.qname.shared())
}

/// The alias or the enum `owner` declares under `name`, spelled the module
/// doc's way, and nothing for a constant or a name it does not declare.
fn owned_member(
    analysed: &Analysed,
    owner: &QName,
    name: &str,
    spelled: &mut Spelled,
) -> Option<Arc<str>> {
    if analysed.module.aliases.get_member(owner, name).is_some() {
        return Some(spelled.of([owner.as_str(), "::", name]));
    }
    nvs_hir::owned_enum(owner, name, &analysed.module.symbols).map(|owned| owned.shared())
}

/// The span of every class name written in `ty`, its type arguments included,
/// into `found`, and of the owner and the member of every `Owner::Member`
/// into `qualified`.
fn type_names(ty: &Type, found: &mut Vec<Span>, qualified: &mut Vec<(Span, Span)>) {
    match &ty.kind {
        TypeKind::Nullable(inner) | TypeKind::Paren(inner) => type_names(inner, found, qualified),
        TypeKind::Union(members) | TypeKind::Intersection(members) => {
            for member in members {
                type_names(member, found, qualified);
            }
        }
        TypeKind::Atom(atom) => match atom {
            TypeAtom::Name(name, args) => {
                found.push(name.span);
                for arg in args {
                    type_names(arg, found, qualified);
                }
            }
            TypeAtom::Member(owner, member) | TypeAtom::MemberCase(owner, member, _) => {
                qualified.push((owner.span, *member));
            }
            TypeAtom::Array(Some(arg), key) => {
                if let Some(key) = key {
                    type_names(key, found, qualified);
                }
                type_names(arg, found, qualified);
            }
            TypeAtom::ClassRef(arg)
            | TypeAtom::PropertyKey(arg)
            | TypeAtom::PropertyPath(arg)
            | TypeAtom::StringHoles { key: arg, .. } => type_names(arg, found, qualified),
            TypeAtom::Shape(fields) => {
                for field in fields {
                    type_names(&field.ty, found, qualified);
                }
            }
            TypeAtom::CallableSig { params, ret } => {
                for param in params {
                    type_names(param, found, qualified);
                }
                type_names(ret, found, qualified);
            }
            _ => {}
        },
        _ => {}
    }
}

/// What one resolved use names, spelled the module doc's way.
/// A type's name shares the resolved `QName`'s text, and a member's is
/// copied once per thread through `spelled`.
fn symbol_of(target: &Target<'_>, spelled: &mut Spelled) -> Arc<str> {
    match target {
        Target::Type(qname) => qname.shared(),
        Target::Method(call) => spelled.of([call.class.as_str(), "::", &call.method]),
        Target::Property { class, name } => spelled.of([class.as_str(), "::$", name]),
        Target::Constant { class, name } | Target::TypeAlias { class, name } => {
            spelled.of([class.as_str(), "::", name])
        }
    }
}

/// `parts` joined into one shared string with one allocation.
fn joined<const N: usize>(parts: [&str; N]) -> Arc<str> {
    nvs_hir::qname::with_joined(parts.into_iter(), |text| Arc::from(text))
}

/// The member names one file's uses resolve to, each copied once, so a member
/// used many times in the file is one shared string. **What it spends:** the
/// set's room, kept emptied on the thread for its next file ([`SPELLED`]).
struct Spelled(FxHashSet<Arc<str>>);

impl Spelled {
    /// The thread's emptied set.
    fn take() -> Self {
        Self(SPELLED.take())
    }

    /// `parts` joined, shared with an earlier use of the same name in the file,
    /// and with the thread's names from earlier files and their checks
    /// ([`nvs_hir::uses::shared_name`]).
    fn of<const N: usize>(&mut self, parts: [&str; N]) -> Arc<str> {
        nvs_hir::qname::with_joined(parts.into_iter(), |text| {
            if let Some(kept) = self.0.get(text) {
                return Arc::clone(kept);
            }
            let kept = nvs_hir::uses::shared_name(text);
            self.0.insert(Arc::clone(&kept));
            kept
        })
    }

    /// Gives the set back to its thread, emptied, unless it grew past
    /// [`SPELLED_KEPT`].
    fn done(mut self) {
        self.0.clear();
        if self.0.capacity() <= SPELLED_KEPT {
            SPELLED.set(self.0);
        }
    }
}

/// The most member names of room a thread keeps for its next file's
/// [`Spelled`].
const SPELLED_KEPT: usize = 4096;

thread_local! {
    /// The set [`Spelled`] keeps a file's member names in, kept emptied
    /// between files. **What it spends:** per thread that indexes files, up
    /// to [`SPELLED_KEPT`] entries of room (64 KiB), for as long as the
    /// thread lives.
    static SPELLED: std::cell::Cell<FxHashSet<Arc<str>>> = std::cell::Cell::new(FxHashSet::default());
}

/// Where in `node` the name this use resolved to was written.
///
/// [`nvs_syntax::walk::Node::name`] is the production's own name, and that is
/// the answer wherever the name written and the symbol resolved are the same
/// one: a call resolves to its method, an access to its property, a
/// `Class::CONST` and a `Enum::Case` to the constant each names, a `new` to its
/// class. A call through a callable resolves to a name written on its
/// **callee** side, so it answers the child node that holds it.
///
/// A production that wrote no name at all — `new $class()`, `$u->{$name}` —
/// answers the whole expression, which is the widest true thing there is to
/// say about where it was written. A type test is that shape too: the type on
/// the right of `is` is no child it names, a shape type being a child with no
/// name, so the test answers the name it carries over the span it covers.
pub(crate) fn named(node: &walk::Node) -> Span {
    let written = match node.kind {
        "Call" => node.children.first(),
        _ => None,
    }
    .unwrap_or(node);
    written.name.unwrap_or(written.span)
}

/// [`named`] for a node of a flat walk.
fn flat_named(node: walk::Flat<'_>) -> Span {
    let written = match node.kind {
        "Call" => node.first_child(),
        _ => None,
    }
    .unwrap_or(node);
    written.name.unwrap_or(written.span)
}

/// Every `use` import one file of an analysis writes.
fn imports(analysed: &Analysed, loaded: &Loaded, path: &Arc<Path>) -> Vec<Import> {
    reads(
        analysed.map.file(loaded.id),
        loaded,
        &analysed.module.imports,
        &added_names(&analysed.map, &analysed.loaded, &analysed.module),
    )
    .into_iter()
    .map(|found| Import {
        symbol: found.import.target.to_string(),
        site: site(path, found.import.span),
    })
    .collect()
}

/// Every doc comment tag argument one file of an analysis writes that the
/// checker resolved (`nvs_hir::doc_targets`): the ones naming a declaration,
/// and the ones naming a file.
///
/// A class is kept only where the written name ends with the class's own
/// name, so `@see self::total` keeps the member and not `self`: a rename of
/// the class has nothing to change there.
fn doc_mentions(
    analysed: &Analysed,
    loaded: &Loaded,
    path: &Arc<Path>,
) -> (Vec<Mention>, Vec<Linked>) {
    use nvs_hir::doc_targets::{MemberKind, Resolved};
    let file = analysed.map.file(loaded.id);
    let mut mentions = Vec::new();
    let mut linked = Vec::new();
    let class_at = |mentions: &mut Vec<Mention>, class: &QName, span: Span| {
        let symbol = class.to_string();
        let short = symbol.rsplit('\\').next().unwrap_or(&symbol);
        if text_of(file, span).rsplit('\\').next() == Some(short) {
            mentions.push(Mention {
                symbol: symbol.clone(),
                site: site(path, span),
            });
        }
    };
    for target in analysed.module.doc_targets.in_file(loaded.id) {
        match &target.resolved {
            Resolved::Class(class) => class_at(&mut mentions, class, target.span),
            Resolved::Member {
                class,
                owner,
                name,
                kind,
            } => {
                if let Some(span) = target.class_span {
                    class_at(&mut mentions, class, span);
                }
                let written = text_of(file, target.span);
                let Some(colons) = written.rfind("::") else {
                    continue;
                };
                let after = &written[colons + 2..];
                let Some(at) = after.find(name.as_str()) else {
                    continue;
                };
                let property = matches!(kind, MemberKind::Prop | MemberKind::StaticProp);
                let sigil = usize::from(property && after[..at].ends_with('$'));
                let (Ok(start), Ok(end)) = (
                    BytePos::try_from(colons + 2 + at - sigil),
                    BytePos::try_from(colons + 2 + at + name.len()),
                ) else {
                    continue;
                };
                mentions.push(Mention {
                    symbol: format!("{owner}::{}{name}", if property { "$" } else { "" }),
                    site: Site {
                        path: Arc::clone(path),
                        start: target.span.start + start,
                        end: target.span.start + end,
                    },
                });
            }
            Resolved::File { path: there, .. } => {
                let written = text_of(file, target.span);
                let Ok(len) = BytePos::try_from(written.find('#').unwrap_or(written.len())) else {
                    continue;
                };
                linked.push(Linked {
                    target: canonical_key(there),
                    site: Site {
                        path: Arc::clone(path),
                        start: target.span.start,
                        end: target.span.start + len,
                    },
                });
            }
        }
    }
    (mentions, linked)
}

/// The name a person types to find `symbol`: what follows its `::`, without a
/// property's `$`, or else the last segment of its namespace path.
pub(crate) fn own_name(symbol: &str) -> &str {
    match symbol.rsplit_once("::") {
        Some((_, member)) => member.trim_start_matches('$'),
        None => symbol.rsplit('\\').next().unwrap_or(symbol),
    }
}

/// One `use` import of a file, as [`reads`] found it.
#[derive(Debug)]
pub(crate) struct Read<'a> {
    pub(crate) import: &'a nvs_hir::Import,
    /// The whole `use` statement that writes it.
    pub(crate) statement: Span,
    /// Whether a short name written in the same namespace scope spells the
    /// name this import binds.
    ///
    /// A name reads an import when it is an identifier spelled as the import's
    /// last segment, in the same namespace scope, outside every `use`
    /// statement. An identifier beside a `\` is part of a qualified name, and
    /// `rule:statements/a-qualified-name-is-absolute` makes that one consult no
    /// import at all.
    ///
    /// Read off the file's tokens rather than off [`Occurrence`]s, because an
    /// occurrence is recorded for an expression or a clause and a type
    /// annotation is neither: an import only a parameter type names has no
    /// occurrence and is still read. The token reading errs one way only. A
    /// method or a property spelled like the import counts as a read, so an
    /// unused import can go unreported, and an import a name needs is never
    /// reported.
    ///
    /// An `extend` block is never written by its name outside its `use`: a
    /// file reaches it through the members it adds
    /// (`rule:classes/an-extend-block-adds-members-to-a-type`). So an import of
    /// a block is also read by an identifier written right after `->`, `?->`
    /// or `::` in its scope that spells one of the names [`added_names`] gives
    /// the block. That errs the same one way: a member of another type spelled
    /// like an added one counts as a read.
    pub(crate) read: bool,
}

/// The names each `extend` block of the program adds, keyed by the block: its
/// methods, properties without the `$`, constants, enums and attributes.
///
/// `files` is every file the analysis loaded, so a block declared in another
/// file of the graph is found. A block whose file is not among them adds no
/// name here. Cost: one walk of each block's members per call, and one string
/// per added member, dropped with the answer.
pub(crate) fn added_names(
    map: &nvs_diagnostics::SourceMap,
    files: &[Loaded],
    module: &nvs_hir::Module,
) -> FxHashMap<QName, Vec<String>> {
    module
        .graph
        .blocks()
        .filter_map(|(block, _)| {
            let symbol = module.symbols.get(block)?;
            let loaded = files
                .iter()
                .find(|loaded| loaded.id == symbol.decl_span.file)?;
            let file = map.file(loaded.id);
            let stmt = crate::definition::declaration(&loaded.stmts, symbol.decl_span)?;
            let (_, members) = body_of(stmt)?;
            let names = members
                .iter()
                .filter_map(|member| match &member.kind {
                    ClassMemberKind::Method(method) => Some(method.name),
                    ClassMemberKind::Property(property) => Some(property.name),
                    ClassMemberKind::Const(constant) => Some(constant.name),
                    ClassMemberKind::Enum(decl) => Some(decl.name.span),
                    ClassMemberKind::Attribute(decl) => Some(decl.name.span),
                    _ => None,
                })
                .map(|span| text_of(file, span).trim_start_matches('$').to_owned())
                .collect();
            Some((block.clone(), names))
        })
        .collect()
}

/// Every `use` import `file` writes, of the `imports` name resolution saw,
/// each with whether a name in its scope reads it.
///
/// The one reading of an import's use: [`imports`] keeps it in the index, and
/// the unused-`use` warning of [`crate::diagnostics::unused_uses`] reports it,
/// so the editor, organize imports and `nvs check` cannot disagree about a
/// line.
pub(crate) fn reads<'a>(
    file: &SourceFile,
    loaded: &Loaded,
    imports: &'a [nvs_hir::Import],
    added: &FxHashMap<QName, Vec<String>>,
) -> Vec<Read<'a>> {
    // A file with no import reads none, and needs no token list.
    if !imports.iter().any(|import| import.span.file == loaded.id) {
        return Vec::new();
    }
    let mut tokens = TOKENS.take();
    tokens.clear();
    // The file parsed already, so lexing it again reports nothing new.
    let mut lexer = Lexer::new(file);
    let mut diags = Diagnostics::new();
    loop {
        let token = lexer.next_token(&mut diags);
        let end = token.kind == TokenKind::Eof;
        tokens.push(token);
        if end {
            break;
        }
    }
    let found = reads_in(file, loaded, imports, added, &tokens);
    if tokens.capacity() <= TOKENS_KEPT {
        TOKENS.set(tokens);
    }
    found
}

/// The most tokens of room a thread keeps for its next file's [`reads`].
const TOKENS_KEPT: usize = 16384;

thread_local! {
    /// The list [`reads`] lexes a file into, kept between files, so a file
    /// after the first grows no list. **What it spends:** per thread that
    /// indexes files, up to [`TOKENS_KEPT`] tokens of room (256 KiB), for as
    /// long as the thread lives.
    static TOKENS: std::cell::Cell<Vec<Token>> = const { std::cell::Cell::new(Vec::new()) };
}

/// Frees the lists this thread's index records keep between files.
pub(crate) fn free_spares() {
    FOUND.take();
    NODES.take();
    TYPE_NAMES.take();
    SPELLED.take();
    TOKENS.take();
}

/// [`reads`] over `tokens`, the whole token list of `file`.
fn reads_in<'a>(
    file: &SourceFile,
    loaded: &Loaded,
    imports: &'a [nvs_hir::Import],
    added: &FxHashMap<QName, Vec<String>>,
    tokens: &[Token],
) -> Vec<Read<'a>> {
    let end = BytePos::try_from(file.text().len()).unwrap_or(BytePos::MAX);
    let scopes = namespace_scopes(&loaded.stmts, end);
    let mut statements = Vec::new();
    use_statements(&loaded.stmts, &mut statements);

    imports
        .iter()
        .filter(|import| import.span.file == loaded.id)
        .map(|import| {
            let scope = scope_of(&scopes, import.span.start);
            let adds = added.get(&import.target).map_or(&[][..], Vec::as_slice);
            let read = tokens.iter().enumerate().any(|(at, token)| {
                if token.kind != TokenKind::Ident || scope_of(&scopes, token.span.start) != scope {
                    return false;
                }
                let text = text_of(file, token.span);
                let named = text == import.short_name()
                    && !statements
                        .iter()
                        .any(|used| covers(*used, token.span.start))
                    && !beside_a_backslash(tokens, at);
                named || (adds.iter().any(|name| name == text) && after_an_access(tokens, at))
            });
            let statement = statements
                .iter()
                .copied()
                .find(|used| covers(*used, import.span.start))
                .unwrap_or(import.span);
            Read {
                import,
                statement,
                read,
            }
        })
        .collect()
}

/// The byte ranges a `use` binds its short name over: one per bracketed
/// `namespace { … }` block, and one per run of statements a `namespace Name;`
/// statement starts, with the run before the first one included.
fn namespace_scopes(stmts: &[Stmt], end: BytePos) -> Vec<(BytePos, BytePos)> {
    let mut scopes = Vec::new();
    let mut start = 0;
    for stmt in stmts {
        if let StmtKind::NamespaceDecl(NamespaceDecl { body, .. }) = &stmt.kind {
            if body.is_some() {
                scopes.push((stmt.span.start, stmt.span.end));
            } else {
                scopes.push((start, stmt.span.start));
                start = stmt.span.start;
            }
        }
    }
    scopes.push((start, end));
    scopes
}

/// The narrowest scope that holds `at`, so a bracketed block wins over the run
/// of statements around it.
fn scope_of(scopes: &[(BytePos, BytePos)], at: BytePos) -> Option<(BytePos, BytePos)> {
    scopes
        .iter()
        .copied()
        .filter(|&(start, end)| start <= at && at < end)
        .min_by_key(|&(start, end)| end - start)
}

/// Every `use` statement in `stmts` and in the bracketed namespaces among them.
fn use_statements(stmts: &[Stmt], found: &mut Vec<Span>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::UseDecl(_) => found.push(stmt.span),
            StmtKind::NamespaceDecl(NamespaceDecl {
                body: Some(block), ..
            }) => use_statements(&block.stmts, found),
            _ => {}
        }
    }
}

/// Whether the token at `at` is a member name: right after `->`, `?->` or
/// `::`.
fn after_an_access(tokens: &[Token], at: usize) -> bool {
    at.checked_sub(1)
        .and_then(|before| tokens.get(before))
        .is_some_and(|token| {
            matches!(
                token.kind,
                TokenKind::Arrow | TokenKind::NullsafeArrow | TokenKind::DoubleColon
            )
        })
}

/// Whether the token at `at` has a `\` on either side, which makes it one
/// segment of a qualified name.
fn beside_a_backslash(tokens: &[Token], at: usize) -> bool {
    let backslash = |token: Option<&Token>| token.is_some_and(|it| it.kind == TokenKind::Backslash);
    backslash(at.checked_sub(1).and_then(|before| tokens.get(before)))
        || backslash(tokens.get(at + 1))
}

/// A span of one file, as a site the index can keep.
fn site(path: &Arc<Path>, span: Span) -> Site {
    Site {
        path: Arc::clone(path),
        start: span.start,
        end: span.end,
    }
}

#[cfg(test)]
mod postings_tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use super::{At, Indexed, Posted, Postings, SymbolIndex, add, remove};

    /// A name's postings are sorted by path and then position, each once, and
    /// a name's first posting is kept in its slot with no list.
    #[test]
    fn a_names_postings_are_one_sorted_list() {
        let a: Arc<Path> = Arc::from(Path::new("a.nvs"));
        let b: Arc<Path> = Arc::from(Path::new("b.nvs"));
        let mut postings = Postings::default();
        add(&mut postings, "X", (Arc::clone(&b), 2));
        assert!(matches!(postings["X"], Posted::One(_)));
        add(&mut postings, "X", (Arc::clone(&b), 2));
        assert!(matches!(postings["X"], Posted::One(_)));
        add(&mut postings, "X", (Arc::clone(&a), 7));
        add(&mut postings, "X", (Arc::clone(&b), 1));
        add(&mut postings, "X", (Arc::clone(&b), 2));
        add(&mut postings, "X", (Arc::clone(&b), 9));
        let listed: Vec<At> = postings["X"].to_vec();
        assert_eq!(
            listed,
            [
                (Arc::clone(&a), 7),
                (Arc::clone(&b), 1),
                (Arc::clone(&b), 2),
                (Arc::clone(&b), 9),
            ]
        );
        remove(&mut postings, "X", &(Arc::clone(&b), 2));
        remove(&mut postings, "X", &(Arc::clone(&b), 3));
        assert_eq!(postings["X"].len(), 3);
        for at in listed {
            remove(&mut postings, "X", &at);
        }
        assert!(postings.is_empty());
    }

    /// A name three files use is one copy in every record, whichever copy
    /// each record was made with. Each file's record is given its own copy of
    /// the name, as records an analysis each made have, and is posted again.
    /// Every record then keeps the copy the index posts, and each copy the
    /// test made is held by nothing but the test. That stays so once the file
    /// that posted it first is unposted.
    #[test]
    fn every_record_keeps_the_posted_copy_of_a_name() {
        let name = "Framework\\Helper";
        let dir = nvs_repo::scratch("lsp-shared-key");
        std::fs::create_dir_all(dir.join("src")).expect("a scratch folder");
        std::fs::create_dir_all(dir.join("public")).expect("a scratch folder");
        let entry = "<?nvs\nautoload('../src', {prefix: 'Framework', code: true});\n\n\
                     use Framework\\Part0;\n\nPart0 $part = new Part0();\n";
        std::fs::write(dir.join("public/index.nvs"), entry).expect("a scratch write");
        let helper = "<?nvs\nnamespace Framework;\n\nclass Helper\n{\n}\n";
        std::fs::write(dir.join("src/Helper.nvs"), helper).expect("a scratch write");
        for n in 0..3 {
            let text = format!(
                "<?nvs\nnamespace Framework;\n\nclass Part{n}\n{{\n    \
                 public function make(): Helper\n    {{\n        return new Helper();\n    }}\n}}\n"
            );
            std::fs::write(dir.join(format!("src/Part{n}.nvs")), text).expect("a scratch write");
        }
        let mut documents = crate::document::Documents::new();
        documents.survey(super::CheckScope::Workspace, Some(&dir));
        let mut index = SymbolIndex::build(&documents, super::CheckScope::Workspace, Some(&dir));
        let users: Vec<PathBuf> = index
            .files
            .iter()
            .filter(|(_, indexed)| indexed.occurrences.iter().any(|used| &*used.symbol == name))
            .map(|(path, _)| path.clone())
            .collect();
        assert_eq!(users.len(), 3, "the parts that use `{name}`: {users:?}");
        let mut records: Vec<Indexed> = users
            .iter()
            .map(|path| {
                let indexed = index.files.remove(path).expect("an indexed part");
                index.unpost(path, &indexed);
                indexed
            })
            .collect();
        assert!(!index.by_use.contains_key(name));
        let mut copies: Vec<Arc<str>> = Vec::new();
        for (path, indexed) in users.iter().zip(records.drain(..)) {
            let mut indexed = indexed;
            let copy: Arc<str> = Arc::from(name);
            for used in &mut indexed.occurrences {
                if &*used.symbol == name {
                    used.symbol = Arc::clone(&copy);
                }
            }
            index.post(path, &mut indexed);
            index.files.insert(path.clone(), indexed);
            copies.push(copy);
        }
        let key = |index: &SymbolIndex| Arc::clone(index.by_use.get_key_value(name).unwrap().0);
        let one_copy = |index: &SymbolIndex, users: &[PathBuf]| {
            let key = key(index);
            assert!(Arc::ptr_eq(
                &key,
                index.by_symbol.get_key_value(name).unwrap().0
            ));
            for user in users {
                let record = &index.files[user];
                for used in record
                    .occurrences
                    .iter()
                    .filter(|used| &*used.symbol == name)
                {
                    assert!(
                        Arc::ptr_eq(&used.symbol, &key),
                        "{user:?} keeps its own copy"
                    );
                }
            }
        };
        one_copy(&index, &users);
        for copy in &copies {
            assert_eq!(Arc::strong_count(copy), 1);
        }
        let first = index.files.remove(&users[0]).expect("an indexed part");
        index.unpost(&users[0], &first);
        drop(first);
        one_copy(&index, &users[1..]);
    }
}
