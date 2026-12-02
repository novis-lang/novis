//! What may be written where the cursor is.
//!
//! `textDocument/completion` answers the things
//! `rule:ide/the-request-set-is-closed`'s list names: the members reachable off
//! a receiver whose class the analysis resolved, the static members and
//! constants reached through a class name, the cases of an enum written after
//! `Type::` — a user-declared class and a `Core` one alike — what a bare
//! position offers, which is the keywords that may be written there, the
//! variables in scope, the types a bare name reaches and the PHP built-ins a
//! half-written one matches, and is the same walk asked at a node that is no
//! access at all — and, inside a string literal the compiler reads as a path
//! or a name, the entries of a directory in a `require` or `autoload` path or
//! at a path parameter, the namespaces the workspace declares in an
//! `autoload` prefix, the classes that are a `T` in the operand of `as
//! class<T>`, loaded or loadable, the classes the program loads at a
//! class-name parameter, every time zone name one `/` segment at a time at a
//! parameter typed `Core\Time\Zone` and in `Zone::of`'s argument, read off the
//! call's signature because the half-written text is no zone yet, every key a
//! request may change one `.` segment at a time in the first argument of
//! `Core\Config::set` and `restore` ([`named_values`]),the parameters of a link's route at a key of its
//! `$params`, and the security schemes the program declares in an entry of a
//! `#[Core\Api]` `security` list ([`scheme_at`]). At the route argument of a
//! `Core\Router` link or of `Match::is`, a bare position offers the methods
//! that carry a `#[Route]` first ([`routed_methods`]). Outside a string, a
//! field name in the `{…}` options bag a `Core` member takes last is offered
//! that member's options ([`option_key_at`]), and a field name in an
//! attribute's payload the keys of the declaration its name resolved to, each
//! with its doc ([`attribute_key_at`]). A field name in any `{…}` written at a
//! shape type is offered that shape's keys, each with the `///` doc the shape
//! gives it ([`object_shape`]). Inside a string in such a payload, the
//! strings in the set of allowed values its field's type lists
//! ([`attribute_values`]), or, at a `property<T>` field, `T`'s public
//! properties, with `static` bound to the class the attribute is used on
//! ([`payload_value_type`]). After `#[`, the attribute declarations whose sites
//! and owner fit the declaration below ([`attributes_that_fit`]), and after
//! `on` in an attribute declaration, the site words ([`on_list_at`]). Inside
//! that declaration's `{ … }`, a field's type is offered the types and its
//! name nothing ([`field_at`]), and where a declaration may start,
//! `attribute` and `repeatable` write a whole one ([`declaration_words`]).
//! Where a member of a class is being written, each method a class above it
//! may override is a row that writes the whole method ([`overrides`]).
//!
//! **`->` and `::` are one walk and two lookups.** Both are an access whose
//! first child is its receiver, so which of the two the cursor is in decides
//! only which half of the class it reaches: a value reaches what an instance
//! holds, a class name reaches the static members, the class constants and an
//! enum's cases, and no member is on both lists. That half is [`Reach`], read
//! off the access's own node kind rather than off the operator's text.
//!
//! **The document usually does not parse, and the receiver is still found.**
//! `$u->` followed by the next line's `if (true) {` parses as one method call
//! whose member name is `if` and whose argument is `true`: the grammar has no
//! way to know the developer stopped typing, and it is not allowed to guess
//! (`rule:ide/one-grammar-one-tree` — there is one grammar, and the resilient
//! parse is the same one). So nothing here reads the member name. What the
//! cursor's position in the access says is only *which half of it* the cursor
//! is in, and a cursor at or past the receiver's end is in the member half.
//!
//! **The receiver is reached downward, through the index.**
//! `nvs_syntax::SyntaxIndex::at` answers a cursor with the node it is in and
//! that node's ancestors, and the member half of `$u->` is inside no node of
//! its own — so the receiver is the access's own first child
//! (`nvs_syntax::SyntaxIndex::children_of`). Scanning the source backwards over
//! an arrow would be this crate reading a grammar `nvs-syntax` owns.
//!
//! **A cursor at the very end of an access is still in its member half.** Where
//! the token after the arrow closes something — a `}`, a `)`, a `]` — or the
//! file simply stops, the parser has no token left to make a member name out
//! of, so the access ends at the arrow and
//! `nvs_syntax::SyntaxIndex::at`'s half-open containment puts the cursor
//! outside every node of it. Such an access is reached by asking the index
//! about the byte *before* the cursor and keeping the answer only where that
//! access ends exactly at the cursor, which is that shape and no other. The
//! containment stays half-open, because a cursor being outside the node it
//! touches is what `selectionRange` is frozen on.
//!
//! **A cursor inside the receiver, or in the arguments, is asking a bare
//! position's question.** `Request|::headers()` is still writing `Request`,
//! and `Core\Debug::dump(|)` is writing an argument: neither is asking for the
//! members of a class, so both fall through to the position arms below, which
//! is where a name gets the type list and the `use` line that comes with it.
//! The receiver's end is read off its node, and the arguments off the `(`
//! between that end and the cursor — no member name contains one, so its
//! presence is the whole test, and it also covers a cursor just past a call's
//! `)`, which the end-of-access lookup above would otherwise hand the member
//! list.
//!
//! # Where a plain variable's type comes from
//!
//! `$u` is a variable *read*, and until this request existed the checker kept
//! nothing about one: a local's type lives in
//! `nvs_types::locals::LocalScope`, which is built per body and dropped with
//! it, and only a **narrowed** read records an entry of its own. Two ways to
//! close that were open, and this crate takes the second:
//!
//! * **An entry per variable read**, recorded beside the narrowed ones. It is
//!   the same fact keyed the other way, and it is the wrong way: a read is the
//!   most common expression a program writes, so it costs a table row at every
//!   *occurrence* of a name, on every compile, to answer a question only the
//!   server asks.
//! * **The body's own scope, kept rather than dropped** —
//!   `nvs_types::ExprTypeTable::local_scopes`, one entry per *declaration* and
//!   moved out of a frame that was about to be freed anyway. What a compile
//!   that never reads it back pays is holding that map to the end of the check
//!   run instead of to the end of the body, and `AGENTS.md`'s priority
//!   ordering spends memory to buy latency rather than the reverse.
//!
//! It is also the one of the two that answers the *other* three arms: the
//! variables in scope at a bare cursor are a scope, not a set of reads.
//!
//! # Where a class name's meaning comes from
//!
//! A `::` receiver *names* a class rather than holding one, so there is no
//! type to ask for. The checker's own answer comes first, read back off the
//! whole access — `Mode::Read` is a `nvs_types::ExprInfo::EnumCase`, and a
//! resolved static call carries the `nvs_types::ResolvedCall` it was made
//! against — because that resolution has the namespace and the imports of the
//! site already applied, and it is the only one that answers `self::` and
//! `parent::`, which name no class the source can be read for.
//!
//! A member half still being written is exactly the access that resolved to
//! nothing, though, so the written name is resolved instead:
//! `nvs_hir::resolve_ref`, the one qualified/unqualified/imported lookup every
//! resolver in this codebase shares, given the namespace the cursor sits
//! inside and the imports of the file that wrote it. Restating that rule here
//! would be the second implementation [`crate::definition`] refuses to keep;
//! handing it its two inputs is not.
//!
//! # What a bare cursor is offered
//!
//! A cursor in no access is a *position*, and a file has three of them because
//! it is made of three kinds of body: one of statements — a method's, a
//! function's, or the file's own script frame — one of members, which is a
//! class or an interface, and an enum's, which takes cases and nothing else
//! (`rule:enums/no-class-machinery`). Each has its own list of words, read out
//! of the grammar's own dispatch over the first token of one, and only the
//! first has a variable in it.
//!
//! The node the index answers with is what tells the three apart, and it has
//! to be something like this, because the script frame's span is the *whole
//! file*: a cursor between two members of a class sits inside that frame too,
//! so "the innermost body covering the offset" would offer a class body the
//! file's own variables, which are names no member can reach
//! (`rule:statements/storage-that-outlives-a-call` — the script body is a
//! function, and its locals are locals). "The innermost node is a body" is not
//! the test either: a half-written `$na` is a `Variable` node of its own, so
//! the question is asked the other way round — which body the node the cursor
//! is *directly* inside belongs to.
//!
//! The variables offered are the innermost body's own and only its own. An
//! enclosing body's are not in scope: an anonymous function captures by value
//! (`rule:types/anonymous-function`) and a file-scope local is unreachable from a
//! function, so a name taken from the body outside would be one the checker
//! refuses where it was offered.
//!
//! A statement position also offers the **types a bare name could reach**,
//! beside those words rather than instead of them: the `use` declarations in
//! force in the entry document, every type the workspace index holds, and the
//! `Core` registry's classes and enums. Each is labelled with the shortest
//! spelling that resolves at that cursor — an import's own short name, a last
//! segment for a declaration in the namespace in force — which is
//! `nvs_hir::resolve_ref`'s order read backwards, and a type neither reaches is
//! labelled with its last segment and carries the `use` line that makes it
//! resolve
//! (`rule:ide/a-bare-name-reaches-every-type-and-imports-the-one-accepted`).
//!
//! **Which of those lists a cursor gets is read off the tokens before the name
//! being written** ([`Written`]): a `$` takes variables alone, `use` and a
//! written type take types alone, `new` takes the classes it compiles on, the
//! start of a statement takes every word and the inside of an expression the
//! words that open one
//! (`rule:ide/keywords-are-offered-where-the-compiler-accepts-them`). A `<`
//! after a type's name opens its arguments, which take types alone, and a `<`
//! after anything else compares. What a client cannot rank by the match it
//! made itself, [`Tier`] ranks.
//!
//! **A class body reads the same tokens for a property's type.** After a
//! modifier the list is the member words not yet written and the types, and
//! after a `?`, a `|` or a `&` it is the types alone ([`member`]). A cursor in
//! a property's node before its `$` is on the same terms, and after it is a
//! value position that offers nothing.
//!
//! **Inside a string literal the list is the variables in scope, and nothing
//! else**, because the text is not a statement and a variable is all an
//! interpolation reads. A single-quoted string and a nowdoc read none, so
//! they offer nothing ([`interpolates`]).
//!
//! # What accepting a type writes after its name
//!
//! A type's name is the whole of what is written in three of the places one is
//! offered, and in the other two something always follows it
//! (`rule:ide/an-accepted-type-writes-what-follows-it`). **Inside an
//! expression the name is a receiver**, so the item writes `Name::` and asks
//! the client to open the list again, which is the static half of that class.
//! **After `new` it is a call**, so the item writes `Name()` and, where the
//! constructor declares a parameter, leaves the cursor between the parentheses
//! with signature help open.
//!
//! **Everywhere else the name is written alone**, and the start of a statement
//! is one of those places: `User $u = …` and `User::create()` both start
//! there, and nothing before the name tells them apart. [`Written::Other`] is
//! the same answer for every token that says neither, because a `::` nobody
//! wanted is deleted by hand and a missing one is two keystrokes.
//!
//! What follows the cursor is read too: an item writes no `::` in front of one
//! and no `()` in front of a `(`. A command is sent only to a client that named
//! it ([`Client`]), and a client without snippets gets `Name()` as plain text.
//!
//! # What markup offers
//!
//! Nothing, except at a half-written open tag: `<?` is not yet one of
//! `nvs_syntax::OPEN_TAGS`, so the lexer still reads it as markup, and it is
//! the one place in a run of markup where the developer is writing Novis. The
//! tags are offered there and [`crate::regions`] cuts the same bytes out of
//! the HTML region, so the editor's HTML service does not answer beside them
//! (`rule:ide/completion-is-asked-where-a-spelling-ends`).
//!
//! # What a comment offers
//!
//! Nothing, except on a `///` line's tag
//! (`rule:tooling/doc-comment-tags-are-closed-and-checked`). A comment is prose,
//! and the words that open a statement or a member parse nowhere in it. An `@`
//! at the start of a doc line is offered the two tags. The target of a `@see`
//! is offered the types in reach, and after `Class::` every member of that
//! class, static or not, as plain names: the tag resolves a member of any kind,
//! and a doc comment calls nothing. A type is written in the shortest spelling
//! that resolves **without** a `use` line, because a `@see` is not a read of
//! an import and a line added for one would be reported unused. The path of an
//! `@example` is offered the way a `require` path is, from the file's own
//! directory, which is where the compiler resolves it from. After a `@see`
//! file target's `#`, the heading slugs of that Markdown file are offered. The
//! file is read through `nvs_hir::members::see_anchor_text`, the read the
//! checker matches an anchor against, and not by a filesystem call here.
//!
//! # What a namespace separator offers
//!
//! A name with a separator in it is read from the root
//! (`rule:statements/a-qualified-name-is-absolute`), so `Core\` is asking what
//! that namespace holds. The answer is the two rosters the member arms already
//! read — `nvs_stdlib::registry`'s classes and its enums — beside the
//! declarations [`crate::index`] holds for the workspace, each filtered to the
//! names that lie under the prefix. **No keyword is among them**, and that is
//! the half of this arm which closes a defect rather than adding a feature:
//! `\` is a declared trigger character, so before the arm existed a cursor
//! after `Core\` was answered the words that open a statement, at the one
//! place the parser refuses every one of them.
//!
//! Each item is labelled with the **rest** of the name and not its last
//! segment. What a client replaces is the word it is completing, so `App\`
//! offering `Models\User` writes a name that resolves where `User` alone would
//! write one that does not.
//!
//! **The prefix is read off the source, because no node spans it.** `Core\St`
//! is one `ConstFetch` covering both segments, while `Core\` with nothing
//! after it is two statements — the name, and an expression covering the lone
//! `\` that `E0240` reports — so there is no single production to ask. What is
//! read is a name's own spelling, whose meaning `nvs_hir::QName` owns; the
//! tree is still what says the cursor is in code at all, which is [`NOT_CODE`].
//!
//! # What a `::` in type position offers
//!
//! `Owner::Name` is written in type position too, and there it names a `type`
//! alias the owner declares, one of its enum cases or one of its constants —
//! never a method or a property, neither of which may stand in a type. The
//! offered list is exactly those three, which is also the order the checker
//! resolves them in (`rule:types/type-alias`).
//!
//! **This arm is reached off the source, because a type is not a node.** The
//! index answers no question about a written type
//! (`crate::definition::written_type_at`), and a type still being typed is not
//! even a complete one, so there is nothing to ask the tree for beyond
//! [`NOT_CODE`]'s question — is the cursor writing a program at all. What is
//! read is the name run before the `::`, put through the one resolver
//! (`crate::definition::resolved_name`). It is reached only where the two
//! access arms above found no node, so a `::` the parser did build an access
//! for is answered there and never here.
//!
//! **A missing node does not prove a type, so the tokens before the owner's
//! name decide.** Where a type is written, the type's half alone is offered.
//! Inside an expression, it is the static half, as for an access. Where a
//! statement starts, both are offered: `Owner::` opens a static call there as
//! often as the type of a typed local, and the parser reads
//! `Owner::` followed by the next line's `string $x = …` as a typed local
//! whose type is `Owner::string`.
//!
//! # What a member's detail column says
//!
//! The declaration is the home, and there are two kinds of declaration. A user
//! class's members are spelled from **the source they were written in** — the
//! same tree [`crate::definition`] reaches for a `///` run — because that text
//! is what the developer wrote and re-deriving it through the interner would
//! turn `?User` into whatever the checker's own normalization spells it as. A
//! `Core` class's are spelled from its registry row by
//! `nvs_stdlib::registry::CoreTy::spelled`, which is the same one home
//! `nvs meta --json` prints. Neither writes a default, on
//! [`crate::hover`]'s reasoning: what a caller may leave out is documentation
//! rather than signature.
//!
//! **A `Core` receiver offers methods and nothing else.** A `Core` instance has
//! no property a program can reach — `nvs_types::core_lib`'s seeding declares
//! none and `nvs_stdlib::registry::CoreTy::Instance` owns why — so `$m->groups`
//! is an unknown member and `$m->groups()` is the member.
//!
//! **A member an `extend` block adds is offered after the type's own.** Every
//! block of the project that adds to the receiver's type or a type above it
//! contributes its members ([`added_members`]), each row sorted after the
//! type's own, its label followed by the block's name and its `detail` spelled
//! on the block. A row from a block the file does not `use` writes the `use`
//! line when accepted, as an unimported type's row does
//! (`rule:classes/an-extend-block-adds-members-to-a-type`). Inside a block's
//! body a member is written as in a class body, and `$this` is the extended
//! type the checker gives it.
//!
//! # What a written path offers
//!
//! Inside the literal of a `require`, of an `autoload` root or `discover`
//! glob, or of an argument at a path parameter, the cursor is writing a path,
//! and the list is what the directory its text reaches holds: [`paths`]. A
//! path parameter is one the registry marks with `CoreTy::Path`, one a program
//! marks with `#[Core\Path]`, or a field of a `Core` shape carrying the same
//! mark, and [`crate::arguments`] reads which one a literal fills off the call
//! the checker resolved. A literal at any other parameter is ordinary text.
//! The directory is listed through
//! `nvs_hir::autoload::entries_of` rather than by a filesystem call here, for
//! two reasons. It is the listing the compiler resolves a `discover` glob and
//! the `implementing` scan with, so a name offered is a name resolution would
//! find, spelled as the disk spells it. And it keeps this module free of every
//! direct filesystem read, which is what
//! `rule:ide/completion-offers-only-what-the-compiler-derived` holds it to. The
//! listing answers out of a bundle's payload inside a bundled executable; a
//! language server never runs inside one, so here it is always the disk.
//!
//! # What a name literal offers
//!
//! Two other literals are names, and each is offered whole names that replace
//! everything written between the opening quote and the cursor. A client then
//! narrows the list as more of the name is written. Whole names, and not one
//! segment at a time, because a `\` written just before the closing quote is
//! an escaped quote (`'App\'`), so the literal does not end there and no
//! answer is possible at that keystroke.
//!
//! - **An `autoload` prefix** is a namespace: [`prefixes`] offers every
//!   namespace a declaration in the workspace index or the analysis is written
//!   in or under.
//! - **The operand of `as class<T>`** is a class's whole name
//!   (`rule:types/class-reference`): [`class_names`] offers each class and
//!   interface that is a `T`, among those the program loads and those its
//!   `autoload` map can load. The compiler loads the class a literal names, and
//!   resolves no `use` in it.
//! - **An argument at a class-name parameter** is a class's whole name too,
//!   for a `Core` member that looks a class up by its name, such as
//!   `Core\Reflect::forClass`. [`class_names`] offers every class the program
//!   declares, and only the `Throwable` ones, the language's own included,
//!   where the member expects an error (`Core\Test::assertThrows`).
//!
//! # What a completion file offers
//!
//! Inside a string argument at a parameter no mark claims, the list is the
//! values the completion files attach to that parameter
//! (`rule:ide/completion-files-offer-values-at-named-parameters`), and at a
//! path or class-name parameter they join the entries or classes its mark
//! offers, so it is offered both lists ([`values_beside`]):
//! [`crate::arguments::named_at`] names the parameter by the declaration the
//! checker resolved the call to, and `CompletionFiles::values_at` keeps the
//! attachments whose `when` the call's other arguments meet. A parameter with
//! no value that applies is ordinary text, so the quote opens no list there.
//! A parameter whose declared type is made only of single-value string types,
//! with or without `null` (`rule:types/single-value-types`), is offered each of
//! those strings as an item of kind `value`, after the values the files give it
//! ([`named_values`]). A string a file also lists is offered once, as the
//! file's value, which may carry a
//! label and documentation the type does not.
//! Each item's one edit replaces the literal's text ([`file_values`]), and
//! carries no command, no other edit and no snippet. An item with no
//! `filterText` filters on its value, which is the text being typed, and not on
//! its label. A value from a list with a separator is offered one segment at a
//! time, and its edit replaces only the segment being typed, so `.`, `/` and
//! `:` open the next segment's list inside such a string and nowhere else
//! ([`continues_a_trigger`]).
//!
//! **Known gaps.** Each gap is a record, and `bun nv gaps --module crates/nvs-lsp/src/completion.rs` lists them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use lsp_types::{
    Command, CompletionItem, CompletionItemKind, CompletionItemLabelDetails, CompletionItemTag,
    CompletionTextEdit, Documentation, InsertTextFormat, MarkupContent, MarkupKind, TextEdit,
};
use nvs_diagnostics::{BytePos, Diagnostics, PositionEncoding, SourceFile, Span};
use nvs_hir::{QName, SymbolKind};
use nvs_stdlib::registry::{
    self, CoreClass, CoreConst, CoreEnum, CoreMethod, CoreOption, ParamText,
};
use nvs_syntax::ast::{
    AttributeDecl, AttributeSite, AutoloadKind, ClassMember, ClassMemberKind, DocComment,
    DocTagKind, EnumCase, ExtendDecl, MethodMember, Modifier, PropertyMember, StmtKind, Visibility,
};
use nvs_syntax::{IndexNode, Keyword, NodePath, OPEN_TAGS, Token, TokenKind, tokenize};
use nvs_types::deprecated::Member;
use nvs_types::derive::{self, AttributeDoc};
use nvs_types::{ExprInfo, ParamIn, Ty, TypeId};
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::{Value, json};

use crate::completion_files::{self, CompletionFiles};
use crate::definition::{
    ClassBound, class_at, declared_type, imports_of, namespace_at, owned_enum_decl, resolved_name,
    supertype_names, text_of, written_class_name,
};
use crate::document::{Analysed, Documents};
use crate::index::{DeclKind, Declaration, SymbolIndex, visibility_of};
use crate::position::range_at;
use crate::regions::half_written_tag;
use crate::settings::Client;

/// Every access shape a member is written inside, as `nvs_syntax::walk` spells
/// them, with the half of the class each one reaches.
const ACCESS: &[(&str, Reach)] = &[
    ("PropertyAccess", Reach::Instance),
    ("MethodCall", Reach::Instance),
    ("StaticCall", Reach::Static),
    ("StaticPropertyAccess", Reach::Static),
    ("ClassConstAccess", Reach::Static),
];

/// Which half of a class an access reaches.
///
/// `Foo::class` is neither: the member it writes is a keyword rather than a
/// name the class declares, so it is the position arm's answer and not this
/// one's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    /// Written after `->`, off a value — what an instance holds.
    Instance,
    /// Written after `::`, off a class name — the static members, the class
    /// constants, and an enum's cases.
    Static,
}

/// What may be written at `offset` in the entry document, sorted by label.
///
/// Empty for a cursor in an access this cannot resolve a receiver for, or in
/// the receiver half of one rather than the member half — which are one answer
/// for a client, since LSP has no shape for "ask me again somewhere else".
#[must_use]
pub fn at(
    analysed: &Analysed,
    documents: &Documents,
    symbols: &SymbolIndex,
    files: &CompletionFiles,
    offset: BytePos,
    client: Client,
    encoding: PositionEncoding,
) -> Vec<CompletionItem> {
    let path = analysed.index.at(offset);
    let cursor = Cursor {
        analysed,
        documents,
        symbols,
        path: &path,
        offset,
        client,
        encoding,
        in_tests: test_code_at(analysed, offset),
    };
    let mut items = match asked(analysed, files, &path, offset) {
        Asked::Member(class, reach) => members_of(&cursor, &class, reach),
        Asked::TypeMember(owner) => type_members_of(&cursor, &owner),
        Asked::StatementMember(owner) => {
            let mut items = members_of(&cursor, &owner, Reach::Static);
            let own: FxHashSet<String> = items.iter().map(|item| item.label.clone()).collect();
            items.extend(
                type_members_of(&cursor, &owner)
                    .into_iter()
                    .filter(|item| !own.contains(&item.label)),
            );
            items
        }
        Asked::Namespace(prefix) => followed(
            &cursor,
            After::of(written(&cursor)),
            under(analysed, symbols, &prefix, cursor.in_tests),
        ),
        Asked::OpenTag(written) => open_tags(&cursor, written),
        Asked::Literal(Literal::Path(literal)) => {
            let mut items = paths(&cursor, &literal);
            items.extend(values_beside(&cursor, files));
            items
        }
        Asked::Literal(Literal::Prefix(text_start)) => prefixes(&cursor, text_start),
        Asked::Literal(Literal::Class(text_start, bound)) => {
            let mut items = class_names(&cursor, text_start, &bound);
            items.extend(values_beside(&cursor, files));
            items
        }
        Asked::Literal(Literal::Values(literal, values) | Literal::Hole(literal, values)) => {
            file_values(&cursor, literal, &values)
        }
        Asked::Literal(Literal::RouteKey(text_start, handler)) => {
            route_keys(&cursor, text_start, &handler)
        }
        Asked::Literal(Literal::Scheme(text_start)) => scheme_names(&cursor, text_start),
        Asked::OptionKey(written, options) => option_keys(&cursor, written, options),
        Asked::AttributeKey(written, Fields::Declared(keys)) => {
            attribute_keys(&cursor, written, &keys)
        }
        Asked::AttributeKey(written, Fields::Shape(shape)) => shape_keys(&cursor, written, shape),
        Asked::SiteWord(written) => site_words(&written),
        Asked::DocTag(DocTag::Name(written)) => doc_tag_names(&cursor, written),
        Asked::DocTag(DocTag::See(start)) => see_targets(&cursor, start),
        Asked::DocTag(DocTag::Param(start)) => param_targets(&cursor, start),
        Asked::DocTag(DocTag::Throws(start)) => throws_targets(&cursor, start),
        Asked::DocTag(DocTag::Example(start)) => paths(
            &cursor,
            &WrittenPath {
                text_start: start,
                files: Files::Source,
            },
        ),
        Asked::Position => position(&cursor),
        Asked::Nothing => return Vec::new(),
    };
    items.sort_by(|left, right| left.label.cmp(&right.label));
    items
}

/// Whether a request a trigger character raised at `offset` is one this module
/// answers.
///
/// A trigger character is one keystroke of a longer spelling, and the editor
/// asks on the keystroke rather than on the spelling: `:` is half of `::`, `>`
/// is a comparison far more often than the end of `->`, and `?` is a ternary
/// before it is the second byte of an open tag. Answering those with whatever
/// the position offers opens a list nobody asked for, so a triggered request is
/// answered only where the text before the cursor ends in the whole spelling.
/// A quote is answered inside every literal this module answers inside, and
/// `/` inside a path or a name. Inside a string a completion file offers values
/// in, `.`, `/` and `:` start the next segment, so each is answered only where
/// a value that applies there is split on it. `{` is answered only where it
/// opens a hole of a `string<K>` literal, and `.` inside a hole that holds a
/// path. A request the developer raised by hand, or by typing a name, is not
/// asked this.
#[must_use]
pub fn continues_a_trigger(analysed: &Analysed, files: &CompletionFiles, offset: BytePos) -> bool {
    let Some(upto) = analysed
        .map
        .file(analysed.entry)
        .text()
        .get(..offset as usize)
    else {
        return false;
    };
    if ["->", "::", "\\", "$"]
        .iter()
        .any(|spelling| upto.ends_with(spelling))
        || open_tag_written(upto).is_some()
    {
        return true;
    }
    if upto.ends_with('@') {
        return matches!(
            comment_at(analysed, offset).and_then(|comment| doc_tag_at(analysed, comment, offset)),
            Some(DocTag::Name(_))
        );
    }
    let Some(last) = upto.chars().next_back() else {
        return false;
    };
    if !matches!(last, '\'' | '"' | '/' | '.' | ':' | '{') {
        return false;
    }
    if matches!(last, '/' | '.')
        && matches!(
            comment_at(analysed, offset).and_then(|comment| doc_tag_at(analysed, comment, offset)),
            Some(DocTag::See(_) | DocTag::Example(_))
        )
    {
        return true;
    }
    match literal_at(analysed, files, &analysed.index.at(offset), offset) {
        Some(Literal::Hole(_, values)) => {
            last == '{' || values.iter().any(|value| value.separator == Some(last))
        }
        _ if last == '{' => false,
        Some(Literal::Values(_, values)) => {
            matches!(last, '\'' | '"') || values.iter().any(|value| value.separator == Some(last))
        }
        Some(_) => {
            matches!(last, '\'' | '"' | '/')
                || named_values(analysed, files, offset).is_some_and(|(_, values)| {
                    values.iter().any(|value| value.separator == Some(last))
                })
        }
        None => false,
    }
}

/// What every arm of a bare position reads: the analysis, the index, and where
/// the cursor is in both.
struct Cursor<'a> {
    analysed: &'a Analysed,
    /// The open buffers, which the text an override row writes is analysed
    /// over before it is offered.
    documents: &'a Documents,
    symbols: &'a SymbolIndex,
    path: &'a NodePath,
    offset: BytePos,
    /// What the client does with an item beyond inserting its text.
    client: Client,
    /// The units a range on the wire is counted in. An item that names the
    /// text it replaces, or a line it adds elsewhere, is the one place this
    /// module writes a range.
    encoding: PositionEncoding,
    /// Whether the cursor is inside test code ([`test_code_at`]). Outside it,
    /// no test-only member or type is offered ([`hidden`]).
    in_tests: bool,
}

impl Cursor<'_> {
    /// The entry document's text up to the cursor.
    fn upto(&self) -> &str {
        self.analysed
            .map
            .file(self.analysed.entry)
            .text()
            .get(..self.offset as usize)
            .unwrap_or_default()
    }

    /// The entry document's text after the name the cursor is inside.
    fn after_the_name(&self) -> &str {
        self.analysed
            .map
            .file(self.analysed.entry)
            .text()
            .get(self.offset as usize..)
            .unwrap_or_default()
            .trim_start_matches(is_name)
    }

    /// An edit that replaces the `len` bytes before the cursor with `text`.
    fn replacing(&self, len: usize, text: String) -> CompletionTextEdit {
        let len = BytePos::try_from(len).expect("a name is shorter than its file");
        let file = self.analysed.map.file(self.analysed.entry);
        let span = Span {
            file: self.analysed.entry,
            start: self.offset - len,
            end: self.offset,
        };
        CompletionTextEdit::Edit(TextEdit {
            range: range_at(file, span, self.encoding),
            new_text: text,
        })
    }
}

/// What the cursor is asking for, which is decided before anything is looked
/// up.
enum Asked {
    /// The member half of an access, off the class it resolved to and reaching
    /// the half of it the access shape names.
    Member(QName, Reach),
    /// The member half of an `Owner::` written in **type** position, off the
    /// owner the name before the `::` resolved to.
    TypeMember(QName),
    /// The member half of an `Owner::` that starts a statement, which is
    /// either reading: the static half and the type's half together.
    StatementMember(QName),
    /// A name reaching into the namespace these segments spell — what that
    /// namespace holds, and no word.
    Namespace(Vec<String>),
    /// A half-written open tag in a run of markup, this many bytes of it
    /// written so far — the tags that open code, and nothing else.
    OpenTag(usize),
    /// The inside of a literal the compiler reads as a path or a name: a
    /// `require` or `autoload` path, an `autoload` prefix, the operand of
    /// `as class<T>`, or an argument at a path or class-name parameter.
    Literal(Literal),
    /// The name half of a field in the `{…}` options bag a `Core` call takes
    /// last, this many bytes of it written, and the options that member
    /// declares.
    OptionKey(usize, &'static [CoreOption]),
    /// The name half of a field in an attribute's payload, this many bytes of
    /// it written, and where its fields are listed.
    AttributeKey(usize, Fields),
    /// A site word in the `on` list of an attribute declaration, with the
    /// words the list already has.
    SiteWord(Vec<String>),
    /// The tag of a `///` line, or the target after one.
    DocTag(DocTag),
    /// No access at all — what may be written where a statement or an
    /// expression goes.
    Position,
    /// Nothing this module answers: a cursor in a run of markup, the receiver
    /// half of an access, or one whose receiver resolved to no class.
    Nothing,
}

/// Every member of `class` that `reach` reaches, whoever declared it.
fn members_of(cursor: &Cursor<'_>, class: &QName, reach: Reach) -> Vec<CompletionItem> {
    let name = class.to_string();
    let mut items = if let Some(core) = registry::class(&name) {
        core_members(cursor, core, reach)
    } else if let Some(core) = registry::core_enum(&name) {
        core_cases(core, reach)
    } else if let Some(manifest) = cursor.analysed.extension(&name) {
        extension_members(cursor, manifest, reach)
    } else {
        declared_members(cursor, class, reach)
    };
    let own: FxHashSet<String> = items.iter().map(|item| item.label.clone()).collect();
    items.extend(
        added_members(cursor, class, reach)
            .into_iter()
            .filter(|item| !own.contains(&item.label)),
    );
    items
}

/// The first character of the `sortText` of a member an `extend` block adds:
/// `}` is after every letter, digit, `_` and `$` a member's own label starts
/// with, and before [`LAST`].
const ADDED: char = '}';

/// Every member an `extend` block in the project adds to `class` or to a type
/// above it that `reach` reaches
/// (`rule:classes/an-extend-block-adds-members-to-a-type`), whether or not this
/// file uses the block.
///
/// Each row sorts after the type's own members ([`ADDED`]), its `detail` is
/// spelled on the block (`Shop\BusinessDays::isBusinessDay(): bool`), and its
/// label is followed by the block's name, as a type row is by its namespace.
/// Accepting a row from a block the file does not `use` writes the `use` line
/// too, at [`nvs_hir::import_site`], as accepting an unimported type does
/// ([`in_reach`]). A non-public member is offered only inside its own block.
///
/// The blocks are the program's, read off its analysis, and then each block
/// the workspace index holds that the program has not loaded, read off its
/// file ([`unloaded_blocks`]). **Cost:** one parse per such file per member
/// list asked for, dropped with the answer.
fn added_members(cursor: &Cursor<'_>, class: &QName, reach: Reach) -> Vec<CompletionItem> {
    let analysed = cursor.analysed;
    let above: FxHashSet<QName> = lineage(analysed, class).into_iter().collect();
    let inside = block_around(analysed, cursor.offset);
    let mut loaded: Vec<&QName> = analysed
        .module
        .graph
        .blocks()
        .filter(|(_, target)| above.contains(*target))
        .map(|(block, _)| block)
        .collect();
    loaded.sort_by_key(|block| block.to_string());
    let mut found: Vec<(QName, CompletionItem)> = Vec::new();
    for block in loaded {
        let Some((stmt, file)) = declared_type(analysed, block) else {
            continue;
        };
        let StmtKind::ExtendDecl(decl) = &stmt.kind else {
            continue;
        };
        for (key, item) in block_rows(cursor, block, file, &decl.members, reach, inside.as_ref()) {
            let item = match key {
                Some(key) => tagged(cursor, block, key, item),
                None => item,
            };
            found.push((block.clone(), item));
        }
    }
    found.extend(unloaded_blocks(cursor, &above, reach, inside.as_ref()));
    let imports = imports_of(analysed);
    let entry = analysed.map.file(analysed.entry);
    let site = crate::imports::entry_stmts(analysed)
        .and_then(|stmts| nvs_hir::import_site(stmts, entry, cursor.offset));
    found
        .into_iter()
        .map(|(block, mut item)| {
            if item
                .sort_text
                .as_deref()
                .is_none_or(|sort| !sort.starts_with(LAST))
            {
                item.sort_text = Some(format!("{ADDED}{}", item.label));
            }
            let used =
                inside.as_ref() == Some(&block) || imports.values().any(|target| *target == block);
            let taken = imports.contains_key(block.short_name());
            if let Some(site) = site.filter(|_| !used && !taken) {
                item.additional_text_edits = Some(vec![importing(
                    entry,
                    site,
                    &block.to_string(),
                    cursor.encoding,
                )]);
            }
            item
        })
        .collect()
}

/// The rows the members `block` writes give at a cursor that reaches `reach`,
/// each with the key a deprecation is looked up by: public ones, and every one
/// where the cursor is `inside` the block itself. Each label is followed by
/// ` [Block]`.
fn block_rows(
    cursor: &Cursor<'_>,
    block: &QName,
    file: &SourceFile,
    members: &[ClassMember],
    reach: Reach,
    inside: Option<&QName>,
) -> Vec<(Option<Member>, CompletionItem)> {
    let owner = block.to_string();
    let own = inside == Some(block);
    members
        .iter()
        .filter(|member| own || visibility_of_member(member) == Visibility::Public)
        .filter(|member| !hidden(cursor, block, member_of(file, member).as_ref()))
        .filter_map(|member| {
            let mut item = declared_member(cursor, file, &owner, member, reach)?;
            let details = item.label_details.get_or_insert_with(Default::default);
            let written = details.detail.take().unwrap_or_default();
            details.detail = Some(format!("{written} [{owner}]"));
            Some((member_of(file, member), item))
        })
        .collect()
}

/// The blocks the workspace index holds that the program has not loaded but
/// can load ([`loadable`]), and that add members to a type in `above`, with
/// the rows [`block_rows`] gives for each, in block name order.
///
/// A block's target is resolved by `nvs_hir::HierarchyResolver::written_blocks`
/// off its own file's namespace and imports, which is the reading the checker
/// gives it once a program loads the file.
fn unloaded_blocks(
    cursor: &Cursor<'_>,
    above: &FxHashSet<QName>,
    reach: Reach,
    inside: Option<&QName>,
) -> Vec<(QName, CompletionItem)> {
    let analysed = cursor.analysed;
    let mut declared: Vec<&Declaration> = cursor
        .symbols
        .types()
        .filter(|declared| declared.kind == DeclKind::Extend)
        .filter(|declared| {
            analysed
                .module
                .symbols
                .get(&QName::parse(&declared.symbol))
                .is_none()
        })
        .filter(|declared| loadable(analysed, declared))
        .collect();
    declared.sort_by(|a, b| a.symbol.cmp(&b.symbol));
    declared.dedup_by(|a, b| a.symbol == b.symbol);
    let mut found = Vec::new();
    for declared in declared {
        let block = QName::parse(&declared.symbol);
        let mut map = nvs_diagnostics::SourceMap::new();
        let Ok(id) = map.load(&declared.site.path) else {
            continue;
        };
        let file = map.file(id);
        let stmts = nvs_syntax::parse_file(file, &mut Diagnostics::new());
        let mut hierarchy = nvs_hir::HierarchyResolver::new(nvs_hir::CoreRoster::Trusted);
        hierarchy.collect_links(&stmts, file);
        let reaches = hierarchy
            .written_blocks()
            .into_iter()
            .any(|(name, target)| name == block && above.contains(&target));
        if !reaches {
            continue;
        }
        let Some(decl) = extend_decl_at(&stmts, declared.site.start) else {
            continue;
        };
        for (_, item) in block_rows(cursor, &block, file, &decl.members, reach, inside) {
            found.push((block.clone(), item));
        }
    }
    found
}

/// The `extend` block in `stmts` whose name starts at `start`, looked for in a
/// bracketed namespace's body too.
fn extend_decl_at(stmts: &[nvs_syntax::ast::Stmt], start: BytePos) -> Option<&ExtendDecl> {
    stmts.iter().find_map(|stmt| match &stmt.kind {
        StmtKind::ExtendDecl(decl) if decl.name.span.start == start => Some(decl),
        StmtKind::NamespaceDecl(decl) => extend_decl_at(&decl.body.as_ref()?.stmts, start),
        _ => None,
    })
}

/// The `extend` block of the entry document whose body `offset` is in, by its
/// fully-qualified name. Its own members are visible there without a `use`,
/// private ones included.
fn block_around(analysed: &Analysed, offset: BytePos) -> Option<QName> {
    fn find(stmts: &[nvs_syntax::ast::Stmt], offset: BytePos) -> Option<&ExtendDecl> {
        stmts.iter().find_map(|stmt| match &stmt.kind {
            StmtKind::ExtendDecl(decl) if decl.span.start <= offset && offset < decl.span.end => {
                Some(decl)
            }
            StmtKind::NamespaceDecl(decl) => find(&decl.body.as_ref()?.stmts, offset),
            _ => None,
        })
    }
    let decl = find(crate::imports::entry_stmts(analysed)?, offset)?;
    let file = analysed.map.file(analysed.entry);
    Some(QName::join(
        &namespace_at(analysed, offset),
        text_of(file, decl.name.span),
    ))
}

/// Every member of an extension class that `reach` reaches, spelled from its
/// manifest: the methods and constants, all of them static
/// (`rule:packaging/extension-calls-are-statically-typed`).
fn extension_members(
    cursor: &Cursor<'_>,
    manifest: &nvs_ext::manifest::Manifest,
    reach: Reach,
) -> Vec<CompletionItem> {
    if reach == Reach::Instance {
        return Vec::new();
    }
    let methods = manifest.methods.iter().map(|method| {
        let (params, returns) = extension_parts(method);
        let takes = if method.params.is_empty() {
            Takes::Nothing
        } else {
            Takes::Arguments
        };
        called(
            cursor,
            method_row(&manifest.class, method.name.clone(), params, Some(returns)),
            takes,
        )
    });
    let consts = manifest.consts.iter().map(|constant| {
        valued_row(
            &manifest.class,
            constant.name.clone(),
            CompletionItemKind::CONSTANT,
            None,
            Some(constant.ty.clone()),
        )
    });
    methods.chain(consts).collect()
}

/// An extension method's parameter list and its return type, spelled apart as
/// [`core_parts`] spells a `Core` member's.
pub(crate) fn extension_parts(method: &nvs_ext::manifest::Method) -> (String, String) {
    let params: Vec<String> = method
        .params
        .iter()
        .map(|param| format!("{} ${}", param.ty, param.name))
        .collect();
    (format!("({})", params.join(", ")), method.returns.clone())
}

/// A string literal the cursor is inside whose text the compiler reads as a
/// name or a path, and so one this module answers inside.
enum Literal {
    /// A `require` path, an `autoload` root or `discover` glob, or an argument
    /// at a path parameter.
    Path(WrittenPath),
    /// An `autoload` prefix, starting at this byte after its opening quote.
    Prefix(BytePos),
    /// The operand of `as class<T>` or an argument at a class-name parameter,
    /// starting at this byte after its opening quote, and the classes it may
    /// name.
    Class(BytePos, ClassBound),
    /// An argument at a parameter a completion file names or whose type lists
    /// values, or the operand of `as property<T>`: the literal, quotes
    /// included, and the values that apply there.
    Values(Span, Vec<Arc<completion_files::Value>>),
    /// The hole of a `string<K>` literal the cursor is writing: the hole from
    /// its `{` to the end of the name in it, and the values it may hold.
    Hole(Span, Vec<Arc<completion_files::Value>>),
    /// A key of a `Core\Router` link's `$params`, starting at this byte after
    /// its opening quote, and the `Class::method` the link's route is
    /// declared on.
    RouteKey(BytePos, String),
    /// An entry of a `#[Core\Api]` `security` list, starting at this byte
    /// after its opening quote.
    Scheme(BytePos),
}

/// A written path the cursor is inside.
struct WrittenPath {
    /// The first byte of the literal's text, after its opening quote.
    text_start: BytePos,
    /// Which files are offered beside the directories.
    files: Files,
}

/// Which files a written path is offered beside the directories.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Files {
    /// None: an `autoload` root or glob names a directory.
    None,
    /// Each `.nvs` file: a `require` loads a source file.
    Source,
    /// Every file: a path parameter takes a file of any kind.
    All,
}

/// The literal the cursor at `offset` is writing, if it is inside one this
/// module answers inside.
///
/// A `require`'s path is a `Str` node directly under its `Require` node. An
/// `autoload` declaration's literals are spans on the declaration and no nodes
/// of their own, so they are read off the declaration the walk parsed, which
/// is the parse the index was built from. The operand of `as class<T>` and an
/// argument at a class-name parameter are
/// [`crate::definition::written_class_name`]'s, the operand of `as
/// property<T>` and of `as propertyPath<T>` is
/// [`crate::definition::written_property_key`]'s, and an
/// argument at a path parameter is [`crate::arguments::at`]'s. In every case
/// the cursor has to be between the quotes.
fn literal_at(
    analysed: &Analysed,
    files: &CompletionFiles,
    path: &NodePath,
    offset: BytePos,
) -> Option<Literal> {
    let inside = |span: Span| (span.start < offset && offset < span.end).then_some(span.start + 1);
    if let [string, parent, ..] = path.nodes()
        && string.kind == "Str"
        && parent.kind == "Require"
    {
        return inside(string.span).map(|text_start| {
            Literal::Path(WrittenPath {
                text_start,
                files: Files::Source,
            })
        });
    }
    if let Some(literal) = written_class_name(analysed, offset) {
        return Some(Literal::Class(literal.span.start + 1, literal.bound));
    }
    if let Some(written) = crate::definition::written_property_key(analysed, offset) {
        let class = written.class.to_string();
        let keys = if written.path {
            path_steps(analysed, written.span, &class, offset)
        } else {
            property_keys(analysed, &class)
        };
        return Some(Literal::Values(
            written.span,
            keys.into_iter().map(Arc::new).collect(),
        ));
    }
    if let Some((literal, handler)) = crate::arguments::route_key_at(analysed, offset) {
        return Some(Literal::RouteKey(literal.start + 1, handler));
    }
    if let Some(text_start) = scheme_at(analysed, path, offset) {
        return Some(Literal::Scheme(text_start));
    }
    if let Some((literal, values)) = attribute_values(analysed, path, offset) {
        return Some(Literal::Values(literal, values));
    }
    if let Some(argument) = crate::arguments::at(analysed, offset)
        && argument.text == ParamText::Path
    {
        return Some(Literal::Path(WrittenPath {
            text_start: argument.span.start + 1,
            files: Files::All,
        }));
    }
    let holes = crate::definition::written_string_holes(analysed, offset).or_else(|| {
        crate::arguments::named_at(analysed, offset)
            .and_then(|named| Some((named.span, named.holes?)))
    });
    if let Some((literal, kind)) = holes {
        return open_hole(analysed, literal, &kind, offset)
            .map(|(hole, values)| Literal::Hole(hole, values));
    }
    if let Some((literal, values)) = named_values(analysed, files, offset) {
        return Some(Literal::Values(literal, values));
    }
    let decl = path
        .nodes()
        .iter()
        .find(|node| node.kind == "AutoloadDecl")?;
    let stmts = &analysed
        .loaded
        .iter()
        .find(|loaded| loaded.id == analysed.entry)?
        .stmts;
    let (prefix, literals): (Option<Span>, Vec<Span>) =
        stmts.iter().find_map(|stmt| match &stmt.kind {
            StmtKind::AutoloadDecl(found) if found.span == decl.span => Some(match &found.kind {
                AutoloadKind::Prefix { prefix, roots } => (Some(*prefix), roots.clone()),
                AutoloadKind::Discover { prefix, glob } => (*prefix, vec![*glob]),
            }),
            _ => None,
        })?;
    if let Some(text_start) = prefix.and_then(inside) {
        return Some(Literal::Prefix(text_start));
    }
    literals.into_iter().find_map(inside).map(|text_start| {
        Literal::Path(WrittenPath {
            text_start,
            files: Files::None,
        })
    })
}

/// The string argument the cursor at `offset` is inside, quotes included, and
/// the values offered at it: those of the completion-file attachments that
/// apply at its call, then every time zone name no file lists where the literal
/// names a zone ([`completion_files::Value::zones`]), then every key a request
/// may change at the first argument of `Core\Config::set` and `restore`
/// ([`completion_files::Value::settable_keys`]), then each string in the
/// parameter's set of allowed values that no file lists, then each name of a
/// `property<T>` the parameter's type takes, alone or beside a `string`. `None`
/// where no value applies.
fn named_values(
    analysed: &Analysed,
    files: &CompletionFiles,
    offset: BytePos,
) -> Option<(Span, Vec<Arc<completion_files::Value>>)> {
    let named = crate::arguments::named_at(analysed, offset)?;
    let mut values = files.values_at(&named.class, &named.method, &named.parameter, &named.others);
    if named.zone {
        let listed = values.len();
        for zone in completion_files::Value::zones() {
            if !values[..listed]
                .iter()
                .any(|value| value.value == zone.value)
            {
                values.push(Arc::clone(zone));
            }
        }
    }
    if named.settable {
        let listed = values.len();
        for key in completion_files::Value::settable_keys() {
            if !values[..listed]
                .iter()
                .any(|value| value.value == key.value)
            {
                values.push(Arc::clone(key));
            }
        }
    }
    for member in named.members {
        if !values.iter().any(|value| value.value == member) {
            values.push(Arc::new(completion_files::Value::member(member)));
        }
    }
    let keys = named
        .key_classes
        .iter()
        .flat_map(|class| property_keys(analysed, class));
    let steps = named
        .path_classes
        .iter()
        .flat_map(|class| path_steps(analysed, named.span, class, offset));
    for key in keys.chain(steps) {
        if !values.iter().any(|value| value.value == key.value) {
            values.push(Arc::new(key));
        }
    }
    (!values.is_empty()).then_some((named.span, values))
}

/// The hole of the `string<K>` literal at `literal` that the cursor at
/// `offset` is writing, and the values it may hold (`rule:types/string-holes`).
///
/// The text from the opening quote to the cursor is read the way the checker
/// reads it: `{{` and `}}` are one brace each and open nothing, a `{` opens a
/// hole and a `}` closes it. The cursor is in a hole where one is open and the
/// text after its `{` is a name or a path so far. The span runs from the `{`
/// to the end of that name after the cursor, so an edit replaces the whole
/// name. A key offers its names, a set its values, and a path one segment at
/// a time with [`path_steps`]. `None` outside a hole.
fn open_hole(
    analysed: &Analysed,
    literal: Span,
    kind: &nvs_types::HoleKind,
    offset: BytePos,
) -> Option<(Span, Vec<Arc<completion_files::Value>>)> {
    let text = analysed.map.file(analysed.entry).text();
    let start = literal.start as usize + 1;
    let cursor = offset as usize;
    let bytes = text.get(start..cursor)?.as_bytes();
    let mut open = None;
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            brace @ (b'{' | b'}') if bytes.get(at + 1) == Some(&brace) => at += 1,
            b'{' => open = Some(start + at),
            b'}' => open = None,
            _ => {}
        }
        at += 1;
    }
    let open = open?;
    let in_name = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '@';
    if !text[open + 1..cursor].chars().all(in_name) {
        return None;
    }
    let after = text.get(cursor..literal.end as usize).unwrap_or_default();
    let end = cursor + after.find(|c: char| !in_name(c)).unwrap_or(after.len());
    let hole = Span {
        file: literal.file,
        start: BytePos::try_from(open).ok()?,
        end: BytePos::try_from(end).ok()?,
    };
    let values = match kind {
        nvs_types::HoleKind::Path(root) => path_steps(analysed, hole, &root.to_string(), offset),
        nvs_types::HoleKind::Name(class) => property_keys(analysed, &class.to_string()),
        nvs_types::HoleKind::Values(values) => values
            .iter()
            .map(|value| completion_files::Value::member(value.clone()))
            .collect(),
    };
    Some((hole, values.into_iter().map(Arc::new).collect()))
}

/// The names offered inside the `propertyPath<T>` literal at `literal` for a
/// cursor at `offset`, `T` being the class labelled `class`
/// (`rule:ide/a-field-path-completes-one-segment-at-a-time`).
///
/// The text up to the last `.` before the cursor is stepped over the rosters
/// the checker recorded, with [`nvs_types::path_step`], and what it reaches is
/// offered: a class's names, or after an array `@key`, `@value` and the
/// element class's names. Each value is that text and one name, split on `.`,
/// so [`file_values`] replaces only the segment being written and a `.` asks
/// for the next list. Nothing where a segment before the cursor names nothing,
/// or steps past something a path cannot step past.
fn path_steps(
    analysed: &Analysed,
    literal: Span,
    class: &str,
    offset: BytePos,
) -> Vec<completion_files::Value> {
    let file = analysed.map.file(analysed.entry);
    let Some(typed) = file.text().get(literal.start as usize + 1..offset as usize) else {
        return Vec::new();
    };
    let cut = typed.rfind('.').map_or(0, |found| found + 1);
    let mut reached = Some(nvs_types::PathTarget::Class(nvs_hir::QName::parse(class)));
    if cut > 0 {
        for segment in typed[..cut - 1].split('.') {
            reached = reached.and_then(|current| path_after(analysed, current, segment));
        }
    }
    let names = match reached {
        None => Vec::new(),
        Some(nvs_types::PathTarget::Class(class)) => property_keys(analysed, &class.to_string()),
        Some(nvs_types::PathTarget::Array { element, .. }) => {
            let mut names = vec![
                completion_files::Value::step(nvs_types::PATH_KEY_STEP, "int|string".to_owned()),
                completion_files::Value::step(
                    nvs_types::PATH_VALUE_STEP,
                    analysed.interner.describe(element),
                ),
            ];
            if let Some(nvs_types::PathTarget::Class(class)) =
                nvs_types::path_step(element, &analysed.interner)
            {
                names.extend(property_keys(analysed, &class.to_string()));
            }
            names
        }
    };
    names
        .into_iter()
        .map(|mut key| {
            key.value = format!("{}{}", &typed[..cut], key.value);
            key.separator = Some('.');
            key
        })
        .collect()
}

/// What a property path reaches after `segment`, from `current`
/// (`rule:types/property-path`): an array's `@value` steps to its element, and
/// a property of the class reached, or of an array's element class, steps to
/// its declared type. `None` for `@key`, which ends a path, and for a segment
/// that names nothing.
fn path_after(
    analysed: &Analysed,
    current: nvs_types::PathTarget,
    segment: &str,
) -> Option<nvs_types::PathTarget> {
    if segment == nvs_types::PATH_VALUE_STEP {
        let nvs_types::PathTarget::Array { element, .. } = current else {
            return None;
        };
        return nvs_types::path_step(element, &analysed.interner);
    }
    let class = current.property_class(&analysed.interner)?;
    analysed
        .exprs
        .property_keys(&class.to_string())
        .iter()
        .find(|(name, _)| name == segment)
        .and_then(|(_, ty)| nvs_types::path_step(*ty, &analysed.interner))
}

/// The names a `property<T>` over the class labelled `class` may hold, each
/// with its declared type, as the checker recorded them
/// (`rule:types/property-key`).
fn property_keys(analysed: &Analysed, class: &str) -> Vec<completion_files::Value> {
    analysed
        .exprs
        .property_keys(class)
        .iter()
        .map(|(name, ty)| {
            completion_files::Value::property(name.clone(), analysed.interner.describe(*ty))
        })
        .collect()
}

/// The items a completion file adds at an argument a path or class-name
/// parameter already completes, so that parameter is offered both lists.
fn values_beside(cursor: &Cursor<'_>, files: &CompletionFiles) -> Vec<CompletionItem> {
    named_values(cursor.analysed, files, cursor.offset)
        .map(|(literal, values)| file_values(cursor, literal, &values))
        .unwrap_or_default()
}

/// The values a completion file offers at the string argument `literal`.
///
/// A value from a list with no separator is offered whole, and its one edit
/// replaces the literal's whole text, between its quotes. A value from a list
/// with a separator is offered one segment at a time: the text before the
/// cursor, up to its last separator, has to start the value, and the item is
/// the segment that follows. Its edit replaces only the segment being typed,
/// from that separator to the next one or to the end of the text. A segment
/// that ends a value is that value's item, with every field the value gives.
/// A segment that only leads to longer values is offered once, as its text and
/// nothing else, and not at all where a value also ends there. Every edit
/// writes its text escaped for the literal's quote, and a literal with no
/// closing quote yet has its text read to its end.
fn file_values(
    cursor: &Cursor<'_>,
    literal: Span,
    values: &[Arc<completion_files::Value>],
) -> Vec<CompletionItem> {
    let file = cursor.analysed.map.file(cursor.analysed.entry);
    let raw = text_of(file, literal);
    let quote = if raw.starts_with('"') { '"' } else { '\'' };
    let closed = raw.len() >= 2 && raw.ends_with(quote);
    let text = Span {
        file: literal.file,
        start: literal.start + 1,
        end: if closed { literal.end - 1 } else { literal.end },
    };
    let written = text_of(file, text);
    let typed = written
        .get(..(cursor.offset - text.start) as usize)
        .unwrap_or(written);
    let at = |offset: usize| text.start + BytePos::try_from(offset).expect("a literal is short");
    let mut items = Vec::new();
    let mut ends = BTreeSet::new();
    let mut leads = BTreeMap::new();
    for value in values {
        let Some(separator) = value.separator else {
            let range = range_at(file, text, cursor.encoding);
            items.push(value_item(value, &value.value, range, quote));
            continue;
        };
        let cut = typed
            .rfind(separator)
            .map_or(0, |found| found + separator.len_utf8());
        let Some(rest) = value.value.strip_prefix(&typed[..cut]) else {
            continue;
        };
        let end = written[cut..]
            .find(separator)
            .map_or(written.len(), |found| cut + found);
        let segment = Span {
            file: text.file,
            start: at(cut),
            end: at(end),
        };
        match rest.split_once(separator) {
            None => {
                ends.insert((segment.start, rest.to_owned()));
                let range = range_at(file, segment, cursor.encoding);
                items.push(value_item(value, rest, range, quote));
            }
            Some((next, _)) => {
                leads
                    .entry((segment.start, next.to_owned()))
                    .or_insert(segment);
            }
        }
    }
    items.extend(
        leads
            .into_iter()
            .filter(|(key, _)| !ends.contains(key))
            .map(|((_, next), segment)| CompletionItem {
                text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                    range: range_at(file, segment, cursor.encoding),
                    new_text: escaped(&next, quote),
                })),
                label: next,
                ..CompletionItem::default()
            }),
    );
    items
}

/// The item for the completion file's `value`, whose one edit replaces `range`
/// with `text`, the whole value or the segment that ends it.
fn value_item(
    value: &completion_files::Value,
    text: &str,
    range: lsp_types::Range,
    quote: char,
) -> CompletionItem {
    CompletionItem {
        label: value.label.clone().unwrap_or_else(|| text.to_owned()),
        label_details: (value.label_detail.is_some() || value.label_description.is_some()).then(
            || CompletionItemLabelDetails {
                detail: value.label_detail.clone(),
                description: value.label_description.clone(),
            },
        ),
        kind: Some(value.kind),
        detail: value.title.clone(),
        documentation: value.markdown().map(|value| {
            Documentation::MarkupContent(MarkupContent {
                kind: MarkupKind::Markdown,
                value,
            })
        }),
        tags: value
            .deprecated
            .then(|| vec![CompletionItemTag::DEPRECATED]),
        sort_text: value.sort_text.clone(),
        filter_text: Some(value.filter_text.clone().unwrap_or_else(|| text.to_owned())),
        preselect: value.preselect.then_some(true),
        text_edit: Some(CompletionTextEdit::Edit(TextEdit {
            range,
            new_text: escaped(text, quote),
        })),
        ..CompletionItem::default()
    }
}

/// `text` written inside a literal opened with `quote`: a backslash and the
/// quote are escaped, and in a double-quoted literal a `$` too, so it is not
/// read as a variable.
pub(crate) fn escaped(text: &str, quote: char) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch == '\\' || ch == quote || (quote == '"' && ch == '$') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// The namespaces an `autoload` prefix may name, for the text written before
/// the cursor.
///
/// A namespace is offered when a class, interface, enum or `type` alias is
/// declared in it or under it, in a file the workspace index holds or one the
/// analysis loaded. Each item is the whole name, and it replaces all the text
/// written so far, so the list narrows segment by segment as the developer
/// writes `App\B`. `Core` is not offered: no program autoloads into it.
fn prefixes(cursor: &Cursor<'_>, text_start: BytePos) -> Vec<CompletionItem> {
    let file = cursor.analysed.map.file(cursor.analysed.entry);
    let Some(written) = file.text().get(text_start as usize..cursor.offset as usize) else {
        return Vec::new();
    };
    let indexed = cursor
        .symbols
        .types()
        .filter(|declared| namespace_kind(declared.kind).is_some())
        .map(|declared| declared.symbol.clone());
    let loaded = cursor
        .analysed
        .module
        .symbols
        .iter()
        .map(|symbol| symbol.qname.to_string());
    let mut namespaces: BTreeSet<String> = BTreeSet::new();
    for symbol in indexed.chain(loaded) {
        let segments: Vec<&str> = symbol.split('\\').collect();
        for end in 1..segments.len() {
            namespaces.insert(segments[..end].join("\\"));
        }
    }
    namespaces
        .into_iter()
        .filter(|namespace| namespace != "Core" && !namespace.starts_with("Core\\"))
        .map(|namespace| CompletionItem {
            text_edit: Some(cursor.replacing(written.len(), namespace.clone())),
            label: namespace,
            kind: Some(CompletionItemKind::MODULE),
            ..CompletionItem::default()
        })
        .collect()
}

/// The classes a class-name literal may name, for the classes `bound` allows.
///
/// - **The operand of `as class<T>`** may name every class and interface that
///   is a `T`, `T` included, among those the program loads and those its
///   `autoload` map can load. The compiler loads the class a literal names
///   while it compiles (`rule:types/class-reference`), so a name offered here
///   is one the conversion accepts.
/// - **An argument at a class-name parameter** may name every class the
///   program loads. Where the parameter names an error to expect, only a
///   class that is a `Throwable` is offered, and the error classes the
///   language declares itself are offered with them.
///
/// A loaded class is read off the analysis, the same declarations and
/// hierarchy the checker reads. A loadable one is read by
/// [`nvs_hir::AutoloadMap::loadable_links`], from the files the map lists for
/// `Core\Program::implementing<T>()`, and the same hierarchy walk decides
/// whether it is a `T`. Each request inside the literal lists every root and
/// parses every file it lists that the program has not loaded. A class-name
/// parameter offers no loadable class, because nothing loads the class its
/// argument names. Each item is the whole name,
/// the only form either accepts, and it replaces all the text written so far.
fn class_names(
    cursor: &Cursor<'_>,
    text_start: BytePos,
    bound: &ClassBound,
) -> Vec<CompletionItem> {
    let file = cursor.analysed.map.file(cursor.analysed.entry);
    let Some(written) = file.text().get(text_start as usize..cursor.offset as usize) else {
        return Vec::new();
    };
    let module = &cursor.analysed.module;
    let throwable = QName::parse(nvs_hir::errors::ROOT);
    let loadable = match bound {
        ClassBound::Type(_) => cursor.analysed.autoload.loadable_links(&module.symbols),
        ClassBound::Any | ClassBound::Thrown => Vec::new(),
    };
    let widened;
    let graph = if loadable.is_empty() {
        &module.graph
    } else {
        let mut graph = module.graph.clone();
        for (name, _, links) in &loadable {
            graph.insert(name.clone(), links.clone());
        }
        widened = graph;
        &widened
    };
    let classes = module
        .symbols
        .iter()
        .map(|symbol| (&symbol.qname, symbol.kind))
        .chain(loadable.iter().map(|(name, kind, _)| (name, *kind)));
    let declared = classes.filter_map(|(name, kind)| {
        let kind = match (kind, bound) {
            (SymbolKind::Class, _) => CompletionItemKind::CLASS,
            (SymbolKind::Interface, ClassBound::Type(_)) => CompletionItemKind::INTERFACE,
            _ => return None,
        };
        let fits = match bound {
            ClassBound::Type(base) => nvs_hir::hierarchy::implements_interface(name, base, graph),
            ClassBound::Any => true,
            ClassBound::Thrown => nvs_hir::hierarchy::implements_interface(name, &throwable, graph),
        };
        fits.then_some((name.to_string(), kind))
    });
    let language = nvs_hir::errors::TREE
        .iter()
        .filter(|(name, _)| {
            matches!(bound, ClassBound::Thrown) && *name != nvs_hir::errors::FINISH_MARKER
        })
        .map(|(name, _)| ((*name).to_owned(), CompletionItemKind::CLASS));
    declared
        .chain(language)
        .map(|(name, kind)| CompletionItem {
            text_edit: Some(cursor.replacing(written.len(), name.clone())),
            label: name,
            kind: Some(kind),
            ..CompletionItem::default()
        })
        .collect()
}

/// The keys the `$params` of a link to the route declared on `handler` may
/// write: each of the route's path captures and `#[Query]` parameters, read
/// off the row the checker checks the same keys against. Nothing where the
/// method has no route.
///
/// The detail says where the value goes, its type where the route declares
/// one, and whether the link may leave it out. Each item replaces the text
/// written since the opening quote, escaped for that quote.
fn route_keys(cursor: &Cursor<'_>, text_start: BytePos, handler: &str) -> Vec<CompletionItem> {
    let file = cursor.analysed.map.file(cursor.analysed.entry);
    let Some(written) = file.text().get(text_start as usize..cursor.offset as usize) else {
        return Vec::new();
    };
    let Some(row) = cursor.analysed.exprs.routes().handled_by(handler) else {
        return Vec::new();
    };
    let quote = file.text()[..text_start as usize]
        .chars()
        .next_back()
        .unwrap_or('\'');
    row.params
        .iter()
        .map(|param| {
            let source = match param.source {
                ParamIn::Path => "path",
                ParamIn::Query => "query",
            };
            let optional = if param.required { "" } else { ", optional" };
            let detail = match &param.ty {
                Some(ty) => format!("{ty} ({source}{optional})"),
                None => format!("({source}{optional})"),
            };
            CompletionItem {
                text_edit: Some(cursor.replacing(written.len(), escaped(&param.name, quote))),
                ..item(param.name.clone(), CompletionItemKind::FIELD, detail)
            }
        })
        .collect()
}

/// The field name the cursor at `offset` is writing in the `{…}` options bag
/// of a `Core` call, as the length written so far and the options the
/// member declares.
///
/// The bag is the innermost node, so a cursor inside a field's value is not
/// here, and the text between the bag's `{` or the last `,` and the cursor is
/// a name or nothing. The bag must fill the member's last parameter, the one
/// [`CoreMethod::options`] reads, which is what keeps a `{…}` written for a
/// shape parameter out of this answer.
fn option_key_at(
    analysed: &Analysed,
    path: &NodePath,
    offset: BytePos,
) -> Option<(usize, &'static [CoreOption])> {
    let [bag, call, ..] = path.nodes() else {
        return None;
    };
    if bag.kind != "AnonObject" || !matches!(call.kind, "StaticCall" | "MethodCall") {
        return None;
    }
    let text = analysed.map.file(analysed.entry).text();
    let inside = text.get(bag.span.start as usize + 1..offset as usize)?;
    let name = inside
        .trim_end_matches(|ch: char| ch.is_ascii_alphanumeric() || ch == '_')
        .len();
    let written = inside.len() - name;
    let before = inside[..name].trim_end();
    if !(before.is_empty() || before.ends_with(',')) {
        return None;
    }
    let (ExprInfo::Call(resolved) | ExprInfo::ClassRefCall(resolved)) =
        analysed.exprs.lookup(call.span)?
    else {
        return None;
    };
    let method = registry::class(&resolved.class.to_string())?
        .members()
        .find(|row| row.name == resolved.method)?;
    let options = method.options()?;
    let children = analysed.index.children_of(*call);
    let spans: Vec<Span> = children.iter().map(|child| child.span).collect();
    let open = crate::arguments::opens_at(analysed, call.span, &spans)?;
    let argument = spans
        .iter()
        .filter(|span| span.start >= open)
        .position(|span| span == &bag.span)?;
    match resolved.arg_slots.get(argument) {
        Some(nvs_types::expr_table::ArgSlot::Param(index)) if *index + 1 == method.params.len() => {
            Some((written, options))
        }
        _ => None,
    }
}

/// The options of a `Core` member's bag, each replacing the `written` bytes
/// of the name before the cursor with the name and its `: `. The detail is
/// the option's type.
fn option_keys(cursor: &Cursor<'_>, written: usize, options: &[CoreOption]) -> Vec<CompletionItem> {
    options
        .iter()
        .map(|option| CompletionItem {
            text_edit: Some(cursor.replacing(written, format!("{}: ", option.name))),
            ..item(
                option.name.to_owned(),
                CompletionItemKind::FIELD,
                option.ty.spelled(),
            )
        })
        .collect()
}

/// Where the fields of an attribute's payload are listed.
enum Fields {
    /// The keys of the declaration the attribute names, a program's or
    /// `Core`'s, each with its doc.
    Declared(Vec<crate::attribute_decls::Key>),
    /// The shape a field of the declaration gives a nested `{…}`.
    Shape(TypeId),
}

/// The attribute payload the cursor at `offset` is writing a field name in,
/// as the length written so far and where its fields are listed.
///
/// The payload is the innermost node: the attribute itself, or a `{…}`
/// written as a value inside it. A cursor inside a field's value is therefore
/// not here, and the text between the payload's `(` or `{` or the last `,` and
/// the cursor is a name or nothing. The attribute's keys are those of the
/// declaration the checker resolved its name to, a program's or `Core`'s
/// ([`crate::attribute_decls::of_attribute`]). Where the checker recorded no
/// name, such as in a payload that does not parse yet, a `Core` name is
/// resolved the way the checker resolves it, so a `use`d short name reaches
/// the same keys.
fn attribute_key_at(
    analysed: &Analysed,
    path: &NodePath,
    offset: BytePos,
) -> Option<(usize, Fields)> {
    let [payload, outer @ ..] = path.nodes() else {
        return None;
    };
    let opener = match payload.kind {
        "Attribute" => '(',
        "AnonObject" => '{',
        _ => return None,
    };
    let text = analysed.map.file(analysed.entry).text();
    let upto = text.get(payload.span.start as usize..offset as usize)?;
    let (_, inside) = upto.split_once(opener)?;
    let name = inside
        .trim_end_matches(|ch: char| ch.is_ascii_alphanumeric() || ch == '_')
        .len();
    let before = inside[..name].trim_end();
    if !(before.is_empty() || before.ends_with(',')) {
        return None;
    }
    let written = inside.len() - name;
    if payload.kind == "AnonObject" {
        let shape = object_shape(analysed, *payload, outer)?;
        return Some((written, Fields::Shape(shape)));
    }
    let declared = crate::attribute_decls::of_attribute(analysed, payload.span).or_else(|| {
        attribute_named(analysed, payload.span, upto).map(crate::attribute_decls::Declared::Core)
    })?;
    let keys = declared.keys();
    (!keys.is_empty()).then_some((written, Fields::Declared(keys)))
}

/// The fields of a shape, each replacing the `written` bytes of the name
/// before the cursor with the name and its `: `. The detail is the field's
/// type, and `optional` where a value may leave it out. Nothing where the
/// type, `null` aside, is not one shape.
fn shape_keys(cursor: &Cursor<'_>, written: usize, shape: TypeId) -> Vec<CompletionItem> {
    let interner = &cursor.analysed.interner;
    let Some(Ty::Shape(fields)) = without_null(interner, shape).map(|ty| interner.get(ty)) else {
        return Vec::new();
    };
    fields
        .iter()
        .map(|field| {
            let ty = interner.describe(field.ty);
            let detail = if field.required {
                ty
            } else {
                format!("{ty} (optional)")
            };
            CompletionItem {
                text_edit: Some(cursor.replacing(written, format!("{}: ", field.name))),
                documentation: shape_field_doc(cursor.analysed, shape, &field.name).map(markdown),
                ..item(field.name.clone(), CompletionItemKind::FIELD, detail)
            }
        })
        .collect()
}

/// The shape the `{…}` `object` declares, where `outer` is the chain of nodes
/// that holds it, innermost first. The checker records the shape of a literal
/// at a shape position. A `{…}` inside an attribute's payload is read through
/// the payload's declaration instead ([`payload_type`]).
pub(crate) fn object_shape(
    analysed: &Analysed,
    object: IndexNode,
    outer: &[IndexNode],
) -> Option<TypeId> {
    analysed
        .exprs
        .object_shape(object.span)
        .or_else(|| payload_type(analysed, object.span, outer))
}

/// The `///` run above the field `name` of the shape `shape`, as Markdown,
/// when a written shape of that type documents it
/// (`nvs_types::ExprTypeTable::shape_field_doc`). A `?` on the shape is looked
/// through.
pub(crate) fn shape_field_doc(analysed: &Analysed, shape: TypeId, name: &str) -> Option<String> {
    let shape = without_null(&analysed.interner, shape)?;
    let doc = analysed.exprs.shape_field_doc(shape, name)?;
    let text = crate::hover::markdown(analysed.map.file(doc.span.file).text(), doc);
    (!text.trim().is_empty()).then_some(text)
}

/// The string the cursor at `offset` is writing in a named attribute's
/// payload, quotes included, and the single-value strings of the type the
/// attribute's shape gives that place (`rule:types/single-value-types`). The
/// string may be a field's value, an element of an array, or either inside a
/// nested `{…}`. `None` where the type is not made only of single-value
/// strings and `null`.
fn attribute_values(
    analysed: &Analysed,
    path: &NodePath,
    offset: BytePos,
) -> Option<(Span, Vec<Arc<completion_files::Value>>)> {
    let [string, outer @ ..] = path.nodes() else {
        return None;
    };
    if string.kind != "Str" || !(string.span.start < offset && offset < string.span.end) {
        return None;
    }
    let ty = payload_type(analysed, string.span, outer)?;
    let values: Vec<_> = crate::arguments::string_members(analysed, ty)
        .into_iter()
        .map(|member| Arc::new(completion_files::Value::member(member)))
        .collect();
    (!values.is_empty()).then_some((string.span, values))
}

/// The string literal in a named attribute's payload the cursor at `offset`
/// is inside, quotes included, and the type the attribute's shape gives it
/// ([`payload_type`]). The cursor has to be between the quotes.
pub(crate) fn payload_value_type(analysed: &Analysed, offset: BytePos) -> Option<(Span, TypeId)> {
    let path = analysed.index.at(offset);
    let [string, outer @ ..] = path.nodes() else {
        return None;
    };
    if string.kind != "Str" || !(string.span.start < offset && offset < string.span.end) {
        return None;
    }
    Some((string.span, payload_type(analysed, string.span, outer)?))
}

/// The type a named attribute's shape gives the value at `value`, where
/// `outer` is the chain of nodes that holds it, innermost first: array
/// literals and `{…}` objects, up to the attribute itself.
///
/// A field's name is no node, so it is read off the text in front of its
/// value: a name and a `:` after the container's opener or the previous
/// value. `None` where a node in the chain is anything else, a name is not in
/// the shape, or the attribute's name resolved to no shape alias.
fn payload_type(analysed: &Analysed, value: Span, outer: &[IndexNode]) -> Option<TypeId> {
    let mut steps: Vec<Option<&str>> = Vec::new();
    let mut inner = value;
    for node in outer {
        match node.kind {
            "ArrayLiteral" => steps.push(None),
            "AnonObject" | "Attribute" => steps.push(Some(key_before(analysed, *node, inner)?)),
            _ => return None,
        }
        if node.kind == "Attribute" {
            let interner = &analysed.interner;
            let mut ty = analysed.exprs.attribute_shape(node.span)?;
            for step in steps.iter().rev() {
                let base = without_null(interner, ty)?;
                ty = match (interner.get(base), step) {
                    (Ty::Array(element, _), None) => *element,
                    (Ty::Shape(fields), Some(key)) => {
                        fields.iter().find(|field| field.name == *key)?.ty
                    }
                    _ => return None,
                };
            }
            return Some(ty);
        }
        inner = node.span;
    }
    None
}

/// The field name written in front of the value at `value` inside
/// `holder`, an attribute or a `{…}`: the name before the `:` that follows
/// the holder's opener or the value before this one.
fn key_before(analysed: &Analysed, holder: IndexNode, value: Span) -> Option<&str> {
    let from = analysed
        .index
        .children_of(holder)
        .iter()
        .map(|child| child.span.end)
        .filter(|end| *end <= value.start)
        .max()
        .unwrap_or(holder.span.start);
    let text = analysed.map.file(analysed.entry).text();
    let before = text
        .get(from as usize..value.start as usize)?
        .trim_end()
        .strip_suffix(':')?
        .trim_end();
    let key = name_run(before);
    (!key.is_empty()).then_some(key)
}

/// `ty` with `null` taken out of it, where one type is left.
pub(crate) fn without_null(interner: &nvs_types::TypeInterner, ty: TypeId) -> Option<TypeId> {
    let Ty::Union(members) = interner.get(ty) else {
        return Some(ty);
    };
    let mut rest = members
        .iter()
        .copied()
        .filter(|member| !matches!(interner.get(*member), Ty::Null));
    let one = rest.next()?;
    rest.next().is_none().then_some(one)
}

/// The card of the compiler attribute whose text starts `upto`, written at
/// `span`, or `None` where its name resolves to no compiler attribute.
fn attribute_named(analysed: &Analysed, span: Span, upto: &str) -> Option<&'static AttributeDoc> {
    let (written, _) = upto.split_once('(')?;
    let written = written.trim_start_matches("#[").trim();
    let resolved = resolved_name(analysed, written, span.start)?;
    derive::attribute_doc(&resolved.to_string())
}

/// The keys of an attribute's payload, each replacing the `written` bytes of
/// the name before the cursor with the name and its `: `. The detail is the
/// key's type, and `optional` where a payload may leave it out. The key's doc
/// goes with the item, because the list is short and the doc is what tells
/// two keys apart.
fn attribute_keys(
    cursor: &Cursor<'_>,
    written: usize,
    keys: &[crate::attribute_decls::Key],
) -> Vec<CompletionItem> {
    keys.iter()
        .map(|key| {
            let detail = if key.required {
                key.ty.clone()
            } else {
                format!("{} (optional)", key.ty)
            };
            CompletionItem {
                text_edit: Some(cursor.replacing(written, format!("{}: ", key.name))),
                documentation: key.doc.clone().map(markdown),
                ..item(key.name.clone(), CompletionItemKind::FIELD, detail)
            }
        })
        .collect()
}

/// `value` as a Markdown documentation of an item.
fn markdown(value: String) -> Documentation {
    Documentation::MarkupContent(MarkupContent {
        kind: MarkupKind::Markdown,
        value,
    })
}

/// The sites a program's `attribute` declaration may list after `on`, which
/// are the sites a retrieval reads (`rule:attributes/an-attribute-is-declared-with-its-sites`).
const PROGRAM_SITES: &[AttributeSite] = &[
    AttributeSite::Class,
    AttributeSite::Method,
    AttributeSite::Property,
    AttributeSite::Parameter,
];

/// The site words the `on` list being written at `offset` may still take, as
/// the words it already has. `None` where the cursor is not in such a list.
///
/// Read off the lexer's tokens, because a header being written does not
/// parse: `attribute`, the name, `on`, and then site words and commas, up to
/// the name being written.
fn on_list_at(analysed: &Analysed, offset: BytePos) -> Option<Vec<String>> {
    let file = analysed.map.file(analysed.entry);
    let text = file.text();
    let upto = text.get(..offset as usize)?;
    let stem = upto.len() - name_run(upto).len();
    let tokens = tokenize(file, &mut Diagnostics::new());
    let before: Vec<&Token> = tokens
        .iter()
        .take_while(|token| token.span.end as usize <= stem)
        .filter(|token| token.kind != TokenKind::Eof)
        .collect();
    attribute_header(text, &before, before.len())
}

/// The site words of the `attribute Name on …` header that ends just before
/// `before[end]`, or `None` where the tokens there are no such header.
///
/// The list is read backwards: a word after each `,`, and then the `on`.
fn attribute_header(text: &str, before: &[&Token], end: usize) -> Option<Vec<String>> {
    let word = |token: &Token| text.get(token.span.range()).unwrap_or_default();
    let mut written = Vec::new();
    let mut at = end;
    loop {
        let token = before.get(at.checked_sub(1)?)?;
        match token.kind {
            TokenKind::Comma => at -= 1,
            TokenKind::Ident if word(token) == "on" => break,
            TokenKind::Ident | TokenKind::Keyword(_) => {
                written.push(word(token).to_owned());
                at -= 1;
            }
            _ => return None,
        }
    }
    let name = before.get(at.checked_sub(2)?)?;
    let opener = before.get(at.checked_sub(3)?)?;
    (name.kind == TokenKind::Ident && word(opener) == "attribute").then_some(written)
}

/// What the cursor writes inside an attribute declaration's `{ … }`, and
/// `None` outside one. A nested shape's braces are inside it too.
///
/// Read off the lexer's tokens, as [`on_list_at`] reads the header, because a
/// field whose type is not written yet does not parse. Right after the `{` or
/// after a `,` that ends a field, a field's name is written, and the list is
/// empty: the name is the developer's own. Anywhere else, after `name:`,
/// `name?:`, a `?`, a `|` or a `<`, a type is written.
fn field_at(cursor: &Cursor<'_>) -> Option<Field> {
    let file = cursor.analysed.map.file(cursor.analysed.entry);
    let text = file.text();
    let upto = cursor.upto();
    let stem = upto.len() - name_run(upto).len();
    let tokens = tokenize(file, &mut Diagnostics::new());
    let before: Vec<&Token> = tokens
        .iter()
        .take_while(|token| token.span.end as usize <= stem)
        .filter(|token| token.kind != TokenKind::Eof)
        .collect();
    let mut closed = 0usize;
    let body = (0..before.len()).rev().find(|&at| match before[at].kind {
        TokenKind::RBrace => {
            closed += 1;
            false
        }
        TokenKind::LBrace if closed > 0 => {
            closed -= 1;
            false
        }
        TokenKind::LBrace => attribute_header(text, &before, at).is_some(),
        _ => false,
    })?;
    let kinds: Vec<TokenKind> = before[body..].iter().map(|token| token.kind).collect();
    let name = match kinds.last() {
        Some(TokenKind::LBrace) => true,
        Some(TokenKind::Comma) => placed(&kinds) != Written::TypeName,
        _ => false,
    };
    Some(if name { Field::Name } else { Field::Type })
}

/// Which half of a field in an attribute declaration's body the cursor writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    /// The field's name, which is the developer's own.
    Name,
    /// The field's type, which takes the list a property's type does.
    Type,
}

/// The contextual words that open an attribute declaration
/// (`rule:attributes/an-attribute-is-declared-with-its-sites`). The lexer reads
/// both as names, so they are a list of their own beside the reserved words.
const DECLARATION_WORDS: &[&str] = &["attribute", "repeatable"];

/// The contextual words that open a declaration only at file scope: the two
/// above, and `extend`, which opens a block that adds members to a type
/// (`rule:classes/an-extend-block-adds-members-to-a-type`). A class body takes
/// no block, so a member position offers [`DECLARATION_WORDS`] alone.
const FILE_DECLARATION_WORDS: &[&str] = &["attribute", "repeatable", "extend"];

/// `offered`, each written as a whole declaration where the client takes
/// snippets: the name to type, a choice of the site words, and the cursor in
/// the body. A client without snippets gets the word.
fn declaration_words(cursor: &Cursor<'_>, offered: &[&str]) -> Vec<CompletionItem> {
    let sites: Vec<&str> = PROGRAM_SITES.iter().map(|site| site.word()).collect();
    let header = format!(
        "attribute ${{1:Name}} on ${{2|{}|}} {{ $0 }}",
        sites.join(",")
    );
    offered
        .iter()
        .map(|word| {
            let plain = item(
                (*word).to_owned(),
                CompletionItemKind::KEYWORD,
                String::new(),
            );
            let offered = if cursor.client.snippets {
                let insert = match *word {
                    "attribute" => header.clone(),
                    "extend" => "extend ${1:Type} as ${2:Name} {\n\t$0\n}".to_owned(),
                    _ => format!("{word} {header}"),
                };
                CompletionItem {
                    insert_text: Some(insert),
                    insert_text_format: Some(InsertTextFormat::SNIPPET),
                    ..plain
                }
            } else {
                plain
            };
            Tier::Keyword.ranks(offered)
        })
        .collect()
}

/// Whether the name being written follows a `repeatable` that starts a
/// declaration, where `attribute` is the one word that may come next.
fn after_repeatable(cursor: &Cursor<'_>) -> bool {
    let file = cursor.analysed.map.file(cursor.analysed.entry);
    let upto = cursor.upto();
    let stem = upto.len() - name_run(upto).len();
    let tokens = tokenize(file, &mut Diagnostics::new());
    let before: Vec<&Token> = tokens
        .iter()
        .take_while(|token| token.span.end as usize <= stem)
        .filter(|token| token.kind != TokenKind::Eof)
        .collect();
    let Some((last, earlier)) = before.split_last() else {
        return false;
    };
    let earlier: Vec<TokenKind> = earlier.iter().map(|token| token.kind).collect();
    last.kind == TokenKind::Ident
        && file.text().get(last.span.range()) == Some("repeatable")
        && placed(&earlier) == Written::Statement
}

/// The site words a program's declaration may list and has not listed yet.
fn site_words(written: &[String]) -> Vec<CompletionItem> {
    PROGRAM_SITES
        .iter()
        .map(|site| site.word())
        .filter(|word| !written.iter().any(|done| done == word))
        .map(|word| item(word.to_owned(), CompletionItemKind::KEYWORD, String::new()))
        .collect()
}

/// The attribute declarations that may be written at the `#[` before the
/// cursor: those whose `on` list names the site of the declaration below
/// it, and, for one declared in a class or interface body, only where that
/// declaration is in a descendant of its owner. `Core`'s are among them. No
/// class and no `type` alias is offered, because only an attribute
/// declaration may follow `#[`.
///
/// Each item carries the declaration's card, because the list is short.
fn attributes_that_fit(cursor: &Cursor<'_>) -> Vec<CompletionItem> {
    let analysed = cursor.analysed;
    let file = analysed.map.file(analysed.entry);
    let upto = cursor.upto();
    let stem = upto.len() - name_run(upto).len();
    let tokens = tokenize(file, &mut Diagnostics::new());
    let Some(open) = tokens.iter().rposition(|token| {
        token.span.end as usize <= stem && token.kind == TokenKind::AttributeOpen
    }) else {
        return Vec::new();
    };
    let (sites, starts) = attributed(&tokens, open);
    let class =
        if sites.contains(&AttributeSite::Class) || sites.contains(&AttributeSite::Interface) {
            starts.and_then(|start| class_after(analysed, start))
        } else {
            cursor
                .path
                .nodes()
                .iter()
                .find(|node| matches!(node.kind, "ClassDecl" | "InterfaceDecl"))
                .and_then(|node| class_after(analysed, node.span.start))
        };
    let imports = imports_of(analysed);
    let short: FxHashMap<String, String> = imports
        .iter()
        .map(|(name, target)| (target.to_string(), name.clone()))
        .collect();
    let here = namespace_at(analysed, cursor.offset);
    let mut found: BTreeMap<String, CompletionItem> = BTreeMap::new();
    for declared in crate::attribute_decls::every(analysed) {
        if !sites.is_empty() && !sites.iter().any(|site| declared.fits(*site)) {
            continue;
        }
        let label = match declared.owner() {
            Some(owner) => {
                let descends = class.as_ref().is_some_and(|class| {
                    class != owner
                        && nvs_hir::implements_interface(class, owner, &analysed.module.graph)
                });
                if !descends {
                    continue;
                }
                declared.short_name().to_owned()
            }
            None => written_as(&declared.name(), &here, &short),
        };
        let row = CompletionItem {
            documentation: Some(markdown(declared.card())),
            ..item(label.clone(), CompletionItemKind::STRUCT, declared.header())
        };
        found.entry(label).or_insert(row);
    }
    found.into_values().collect()
}

/// The sites the declaration below the `#[` at `open` in `tokens` may be,
/// and where its first word starts. Empty where the tokens do not say, and
/// then every declaration's sites fit.
///
/// A parameter is what follows a `(` or a `,` of a parameter list, and a
/// promoted one, which has a visibility word, is a property too. Anywhere
/// else, the first word after the attribute groups and the modifiers says:
/// `class`, `interface`, `enum`, `function`, `const`, `case`, or a property's
/// `$` variable.
fn attributed(tokens: &[Token], open: usize) -> (Vec<AttributeSite>, Option<BytePos>) {
    use TokenKind as T;
    // The attribute groups written before this one belong to the same
    // declaration, so the token before the first of them decides.
    let mut first = open;
    while let Some(prev) = first.checked_sub(1).and_then(|at| tokens.get(at)) {
        if prev.kind != T::RBracket {
            break;
        }
        let mut depth = 0_usize;
        let mut at = first - 1;
        loop {
            match tokens[at].kind {
                T::RBracket => depth += 1,
                T::LBracket | T::AttributeOpen => depth -= 1,
                _ => {}
            }
            if depth == 0 || at == 0 {
                break;
            }
            at -= 1;
        }
        if tokens[at].kind != T::AttributeOpen {
            break;
        }
        first = at;
    }
    let kinds: Vec<TokenKind> = tokens[..first].iter().map(|token| token.kind).collect();
    let in_parameters = match kinds.split_last() {
        Some((T::LParen, earlier)) => declares(earlier),
        Some((T::Comma, earlier)) => lists_types(earlier),
        _ => false,
    };
    let mut depth = 1_usize;
    let mut promoted = false;
    for token in tokens.iter().skip(open + 1).take(256) {
        match token.kind {
            T::LBracket | T::AttributeOpen | T::LParen => depth += 1,
            T::RBracket | T::RParen => depth = depth.saturating_sub(1),
            T::Keyword(Keyword::Public | Keyword::Private | Keyword::Protected) => promoted = true,
            T::Keyword(
                Keyword::Static
                | Keyword::Readonly
                | Keyword::Abstract
                | Keyword::Final
                | Keyword::Lateinit,
            ) => {}
            T::Keyword(word) if depth <= 1 || !in_parameters => {
                let site = match word {
                    Keyword::Class => AttributeSite::Class,
                    Keyword::Interface => AttributeSite::Interface,
                    Keyword::Enum => AttributeSite::Enum,
                    Keyword::Function => AttributeSite::Method,
                    Keyword::Const => AttributeSite::Constant,
                    Keyword::Case => AttributeSite::Case,
                    _ => continue,
                };
                if !in_parameters {
                    return (vec![site], Some(token.span.start));
                }
            }
            T::Variable if depth == 0 || in_parameters => {
                return if in_parameters && promoted {
                    (
                        vec![AttributeSite::Property, AttributeSite::Parameter],
                        None,
                    )
                } else if in_parameters {
                    (vec![AttributeSite::Parameter], None)
                } else {
                    (vec![AttributeSite::Property], None)
                };
            }
            T::RBrace | T::Eof => break,
            _ => {}
        }
    }
    if in_parameters {
        return (vec![AttributeSite::Parameter], None);
    }
    (Vec::new(), None)
}

/// The first class or interface of the entry document declared at or after
/// `offset`: the one whose declaration starts there, since a symbol records
/// where its name is written.
fn class_after(analysed: &Analysed, offset: BytePos) -> Option<QName> {
    analysed
        .module
        .symbols
        .iter()
        .filter(|symbol| {
            matches!(symbol.kind, SymbolKind::Class | SymbolKind::Interface)
                && symbol.decl_span.file == analysed.entry
                && symbol.decl_span.start >= offset
        })
        .min_by_key(|symbol| symbol.decl_span.start)
        .map(|symbol| symbol.qname.clone())
}

/// The first byte after the opening quote of the string the cursor at
/// `offset` is writing, where that string is an entry of the `security` list
/// of a `#[Core\Api]` (`rule:routing/a-security-scheme-is-declared-in-code`).
///
/// The payload's values are the attribute's children and its field names are
/// not nodes, so the field is read off the text between the attribute's start
/// and the list: what ends it is the name and its `:`.
fn scheme_at(analysed: &Analysed, path: &NodePath, offset: BytePos) -> Option<BytePos> {
    let [string, list, attribute, ..] = path.nodes() else {
        return None;
    };
    if string.kind != "Str" || list.kind != "ArrayLiteral" || attribute.kind != "Attribute" {
        return None;
    }
    if !(string.span.start < offset && offset < string.span.end) {
        return None;
    }
    let text = analysed.map.file(analysed.entry).text();
    let upto = text.get(attribute.span.start as usize..list.span.start as usize)?;
    let field = name_run(upto.trim_end().strip_suffix(':')?.trim_end());
    if field != "security" {
        return None;
    }
    let doc = attribute_named(analysed, attribute.span, upto)?;
    (doc.name == derive::API).then_some(string.span.start + 1)
}

/// The security schemes the program declares with `#[Core\Api\Scheme]`, read
/// off the route table the checker holds each `security` name against. Each
/// item replaces the text written since the opening quote, escaped for that
/// quote, and its detail is the scheme's type.
fn scheme_names(cursor: &Cursor<'_>, text_start: BytePos) -> Vec<CompletionItem> {
    let file = cursor.analysed.map.file(cursor.analysed.entry);
    let Some(written) = file.text().get(text_start as usize..cursor.offset as usize) else {
        return Vec::new();
    };
    let quote = file.text()[..text_start as usize]
        .chars()
        .next_back()
        .unwrap_or('\'');
    cursor
        .analysed
        .exprs
        .routes()
        .schemes()
        .iter()
        .map(|scheme| CompletionItem {
            text_edit: Some(cursor.replacing(written.len(), escaped(&scheme.name, quote))),
            ..item(
                scheme.name.clone(),
                CompletionItemKind::VALUE,
                scheme.kind.type_name().to_owned(),
            )
        })
        .collect()
}

/// What the directory a written path's text reaches holds, for the segment
/// the cursor is writing.
///
/// The text before the cursor is split at its last separator. What comes
/// before it is a directory, resolved against the directory of the document,
/// which is the base a `require`, an `autoload` root and a relative path
/// argument all resolve against (`rule:programs/autoload`,
/// `rule:programs/relative-paths-resolve-from-their-file`). An absolute text
/// replaces that base, so it lists the directory it names. What comes after
/// the separator is the segment the client filters by, and each item replaces
/// exactly that segment. A directory is offered with a `/` after it and opens
/// the list again. Inside a `require` a `.nvs` file is offered too, at a path
/// parameter every file is, and in an `autoload` declaration no file is.
/// Nothing is offered once a `*` has been written, since a `discover` glob
/// matches from there on.
///
/// The names come from `nvs_hir::autoload::entries_of`, the listing the
/// compiler resolves a glob with, so each is spelled the way the disk spells
/// it (`rule:programs/path-case`). A name starting with `.` is hidden. One
/// directory is listed per request, and nothing is kept between requests.
fn paths(cursor: &Cursor<'_>, literal: &WrittenPath) -> Vec<CompletionItem> {
    let file = cursor.analysed.map.file(cursor.analysed.entry);
    let Some(written) = file
        .text()
        .get(literal.text_start as usize..cursor.offset as usize)
    else {
        return Vec::new();
    };
    let (directory, segment) = match written.rfind(['/', '\\']) {
        Some(at) => (&written[..=at], &written[at + 1..]),
        None => ("", written),
    };
    if directory.contains('*') {
        return Vec::new();
    }
    let Some(base) = file.path().and_then(std::path::Path::parent) else {
        return Vec::new();
    };
    let Some(entries) = nvs_hir::autoload::entries_of(&base.join(directory)) else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter(|(name, _)| !name.starts_with('.'))
        .filter_map(|(name, is_directory)| {
            if is_directory {
                let label = format!("{name}/");
                Some(CompletionItem {
                    text_edit: Some(cursor.replacing(segment.len(), label.clone())),
                    label,
                    kind: Some(CompletionItemKind::FOLDER),
                    command: cursor.client.suggest.then(|| Command {
                        title: "Suggest".to_owned(),
                        command: Client::SUGGEST.to_owned(),
                        arguments: None,
                    }),
                    ..CompletionItem::default()
                })
            } else if literal.files == Files::All
                || (literal.files == Files::Source && name.ends_with(".nvs"))
            {
                Some(CompletionItem {
                    text_edit: Some(cursor.replacing(segment.len(), name.clone())),
                    label: name,
                    kind: Some(CompletionItemKind::FILE),
                    ..CompletionItem::default()
                })
            } else {
                None
            }
        })
        .collect()
}

/// Which question the cursor at `offset` is asking.
///
/// The namespace question is asked first and answers on its own terms: a
/// separator has been written in the name the cursor is inside, which is true
/// in no access — a member name carries none — so the order costs the arms
/// below nothing and buys the receiver half of `Core\Str::` an answer it would
/// otherwise be refused for standing before the receiver's end.
fn asked(analysed: &Analysed, files: &CompletionFiles, path: &NodePath, offset: BytePos) -> Asked {
    // A comment is prose, so no arm below answers inside one. The tag of a
    // `///` line and the target after it are the one place it holds a name.
    if let Some(comment) = comment_at(analysed, offset) {
        return doc_tag_at(analysed, comment, offset).map_or(Asked::Nothing, Asked::DocTag);
    }
    // These literals are strings, so no other arm answers inside one.
    if let Some(literal) = literal_at(analysed, files, path, offset) {
        return Asked::Literal(literal);
    }
    // A cursor inside a run of markup is not writing a program, and a keyword
    // list offered there inserts text the page would render rather than run.
    // The editor's own HTML service answers here instead, inside the region
    // `crate::regions` reports
    // (`rule:ide/a-template-region-gets-the-editors-services-and-formatter`) —
    // which is what makes this an answer rather than a gap, and what separates
    // markup from the strings in `NOT_CODE`, where `position` offers the
    // variables an interpolation reads.
    //
    // The one thing Novis answers in markup is the tag that leaves it: `<?`
    // is not yet a tag, so the lexer still reads it as markup, and what the
    // developer is writing there is one of `nvs_syntax::OPEN_TAGS`.
    if in_markup(analysed, path, offset) {
        let upto = analysed
            .map
            .file(analysed.entry)
            .text()
            .get(..offset as usize);
        return upto
            .and_then(open_tag_written)
            .map_or(Asked::Nothing, Asked::OpenTag);
    }
    // `Name:` is half of `Name::`, and nothing may be written between the two
    // colons, so the position's own list would be offered at the one place no
    // entry of it parses.
    if after_a_lone_colon(analysed, offset) {
        return Asked::Nothing;
    }
    if let Some((written, options)) = option_key_at(analysed, path, offset) {
        return Asked::OptionKey(written, options);
    }
    if let Some((written, fields)) = attribute_key_at(analysed, path, offset) {
        return Asked::AttributeKey(written, fields);
    }
    if let Some(written) = on_list_at(analysed, offset) {
        return Asked::SiteWord(written);
    }
    if let Some(prefix) = namespace_written(analysed, offset) {
        return Asked::Namespace(prefix);
    }
    // The access the cursor stands at the end of comes first: `Request::` typed
    // inside `dump(…)` ends exactly at the cursor while the outer call still
    // contains it, and the outer one would read the cursor as being in its
    // arguments. The enclosing access is the answer only where no access ends
    // here.
    let Some((access, reach)) = ended_at(analysed, offset).or_else(|| access_in(path)) else {
        return bare(analysed, offset);
    };
    let Some(receiver) = analysed.index.children_of(access).into_iter().next() else {
        return Asked::Nothing;
    };
    // A cursor inside the receiver, or touching its end, is writing the
    // receiver: a name there is a bare position's question, and the members
    // of the class it names are not what it is asking for.
    if offset <= receiver.span.end {
        return bare(analysed, offset);
    }
    // A cursor past the member name is in the call's arguments, or past its
    // `)`. No member name contains a `(`, so one between the receiver's end
    // and the cursor is the whole test.
    let between = analysed
        .map
        .file(analysed.entry)
        .text()
        .get(receiver.span.end as usize..offset as usize);
    if between.is_some_and(|between| between.contains('(')) {
        return bare(analysed, offset);
    }
    let class = match reach {
        Reach::Instance => held_class(
            analysed,
            receiver.span,
            offset,
            between.is_some_and(|between| between.trim_start().starts_with("?->")),
        ),
        Reach::Static => named_class(analysed, access, receiver.span),
    };
    class.map_or(Asked::Nothing, |class| Asked::Member(class, reach))
}

/// What a cursor in no member half is asked: the members an `Owner::` written
/// before it reaches, and otherwise the position's own lists.
///
/// Which members depends on what the owner's name opens, read off the tokens
/// before it ([`placed`]). Where a type is written, it is the type's half
/// alone. Inside an expression, it is the static half. Where a statement
/// starts, it is both: `Owner::` there opens a static call as often as the type
/// of a typed local, and the parser reads it, with the next line's word, as
/// the second.
fn bare(analysed: &Analysed, offset: BytePos) -> Asked {
    let Some((owner, at)) = owner_written(analysed, offset) else {
        return Asked::Position;
    };
    match placed(&tokens_ending_by(analysed, at as usize)) {
        Written::Statement => Asked::StatementMember(owner),
        Written::Expression => Asked::Member(owner, Reach::Static),
        _ => Asked::TypeMember(owner),
    }
}

/// The innermost access `path` runs through, and the half of a class it
/// reaches.
fn access_in(path: &NodePath) -> Option<(IndexNode, Reach)> {
    path.nodes().iter().find_map(|node| {
        ACCESS
            .iter()
            .find(|(kind, _)| *kind == node.kind)
            .map(|(_, reach)| (*node, *reach))
    })
}

/// The access the cursor is standing at the end of, which is the one the
/// member half of is still empty because nothing followed the arrow.
///
/// The byte before the cursor is inside that access whenever the access ends
/// at the cursor, so one lookup finds it; the `end` test is what keeps a
/// cursor that has walked well past an access from reaching this.
fn ended_at(analysed: &Analysed, offset: BytePos) -> Option<(IndexNode, Reach)> {
    let before = analysed.index.at(offset.checked_sub(1)?);
    access_in(&before).filter(|(access, _)| access.span.end == offset)
}

/// Whether the cursor at `offset` is writing markup.
///
/// Inside a run of it, or at the end of one: a span is half-open, so the
/// cursor after the last byte of a run is outside that node, and what is typed
/// there still extends the run — the file stops there, or an open tag follows.
fn in_markup(analysed: &Analysed, path: &NodePath, offset: BytePos) -> bool {
    let markup = |node: Option<IndexNode>| node.is_some_and(|node| node.kind == MARKUP);
    markup(path.innermost())
        || offset
            .checked_sub(1)
            .is_some_and(|before| markup(analysed.index.at(before).innermost()))
}

/// How many bytes of a half-written open tag `upto` ends in, or `None` where
/// it ends in none.
///
/// [`half_written_tag`] is the one reading of "half-written", shared with
/// [`crate::regions`] so the server offers the tags exactly where it stops
/// reporting the bytes as HTML.
fn open_tag_written(upto: &str) -> Option<usize> {
    let at = upto.rfind("<?")?;
    half_written_tag(&upto[at..]).filter(|len| at + len == upto.len())
}

/// The tags that open code, each replacing the `written` bytes of one already
/// typed.
///
/// The item names the text it replaces because `<?` is no word: a client left
/// to choose would insert the whole tag after the two bytes already there.
fn open_tags(cursor: &Cursor<'_>, written: usize) -> Vec<CompletionItem> {
    let details = ["starts a block of Novis code", "prints one expression"];
    OPEN_TAGS
        .iter()
        .zip(details)
        .enumerate()
        .map(|(rank, (tag, detail))| CompletionItem {
            text_edit: Some(cursor.replacing(written, (*tag).to_owned())),
            filter_text: Some((*tag).to_owned()),
            // The code tag first, which is the order the lexer lists them in.
            sort_text: Some(rank.to_string()),
            ..item(
                (*tag).to_owned(),
                CompletionItemKind::KEYWORD,
                detail.to_owned(),
            )
        })
        .collect()
}

/// Where in a `///` line the cursor is writing a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DocTag {
    /// The tag itself: an `@` at the start of the line and this many bytes of
    /// it written, the `@` included.
    Name(usize),
    /// The target of a `@see`, which starts at this byte.
    See(BytePos),
    /// The path of an `@example`, which starts at this byte.
    Example(BytePos),
    /// The `$name` of an `@param`, which starts at this byte.
    Param(BytePos),
    /// The class of an `@throws`, which starts at this byte.
    Throws(BytePos),
}

/// The declaration a `///` run documents, as far as which tags it takes.
#[derive(Clone, Copy)]
enum Documented<'a> {
    /// A method, a constructor and an abstract or interface method included.
    Method(&'a MethodMember),
    /// A class, an interface, an enum, an enum case, a property, a constant, a
    /// type alias, an attribute declaration or one of its fields, none of which
    /// takes `@param`, `@return` or `@throws`.
    Other,
    /// A run the parser attached to nothing, such as one above a declaration
    /// still being written. Every tag is offered there.
    Unknown,
}

impl Documented<'_> {
    /// Whether the checker accepts a tag of `kind` on this declaration, read
    /// the way `nvs_hir`'s doc check reads it: `@param` and `@throws` on a
    /// method, and `@return` on a method that is no constructor and returns
    /// neither `void` nor `never`.
    fn takes(self, kind: DocTagKind, file: &SourceFile) -> bool {
        match (self, kind) {
            (_, DocTagKind::See | DocTagKind::Example) | (Self::Unknown, _) => true,
            (Self::Other, _) => false,
            (Self::Method(_), DocTagKind::Param | DocTagKind::Throws) => true,
            (Self::Method(method), DocTagKind::Return) => {
                let returns = method
                    .return_type
                    .as_ref()
                    .map(|ty| text_of(file, ty.span).trim());
                text_of(file, method.name) != "constructor"
                    && !matches!(returns, Some("void" | "never"))
            }
        }
    }
}

/// The declaration whose `///` run the cursor at `offset` is in.
fn documented_at(analysed: &Analysed, offset: BytePos) -> Documented<'_> {
    let stmts = analysed
        .loaded
        .iter()
        .find(|loaded| loaded.id == analysed.entry)
        .map(|loaded| loaded.stmts.as_slice())
        .unwrap_or_default();
    documented_in(stmts, offset).unwrap_or(Documented::Unknown)
}

/// [`documented_at`]'s walk over `stmts`, a bracketed namespace's body
/// included.
fn documented_in<'a>(
    stmts: &'a [nvs_syntax::ast::Stmt],
    offset: BytePos,
) -> Option<Documented<'a>> {
    let covers = |doc: Option<&DocComment>| {
        doc.is_some_and(|doc| doc.span.start <= offset && offset <= doc.span.end)
    };
    // An attribute declaration's own run and each field's run take no tag a
    // method takes.
    let in_fields = |decl: &AttributeDecl| {
        decl.fields
            .iter()
            .any(|field| covers(field.doc.as_ref()))
            .then_some(Documented::Other)
    };
    let in_members = |members: &'a [ClassMember]| {
        members.iter().find_map(|member| {
            if let ClassMemberKind::Attribute(decl) = &member.kind
                && let Some(found) = in_fields(decl)
            {
                return Some(found);
            }
            if !covers(member.doc.as_ref()) {
                return None;
            }
            Some(match &member.kind {
                ClassMemberKind::Method(method) => Documented::Method(method),
                _ => Documented::Other,
            })
        })
    };
    let in_cases = |cases: &'a [EnumCase]| {
        cases
            .iter()
            .any(|case| covers(case.doc.as_ref()))
            .then_some(Documented::Other)
    };
    stmts.iter().find_map(|stmt| match &stmt.kind {
        StmtKind::NamespaceDecl(decl) => documented_in(&decl.body.as_ref()?.stmts, offset),
        StmtKind::ClassDecl(decl) if covers(decl.doc.as_ref()) => Some(Documented::Other),
        StmtKind::ClassDecl(decl) => in_members(&decl.members),
        StmtKind::InterfaceDecl(decl) if covers(decl.doc.as_ref()) => Some(Documented::Other),
        StmtKind::InterfaceDecl(decl) => in_members(&decl.members),
        StmtKind::EnumDecl(decl) if covers(decl.doc.as_ref()) => Some(Documented::Other),
        StmtKind::EnumDecl(decl) => in_cases(&decl.cases).or_else(|| in_members(&decl.members)),
        StmtKind::TypeAliasDecl(decl) => covers(decl.doc.as_ref()).then_some(Documented::Other),
        StmtKind::AttributeDecl(decl) if covers(decl.doc.as_ref()) => Some(Documented::Other),
        StmtKind::AttributeDecl(decl) => in_fields(decl),
        _ => None,
    })
}

/// The comment the cursor at `offset` is writing inside, if it is in one.
///
/// A line comment runs to its line's end, and a cursor there still extends it.
/// A closed block comment ends at its `*/`, and a cursor after that is code.
fn comment_at(analysed: &Analysed, offset: BytePos) -> Option<nvs_syntax::Trivia> {
    let trivia = &analysed.trivia;
    let before = trivia.partition_point(|run| run.span.start < offset);
    let run = *trivia.get(before.checked_sub(1)?)?;
    let inside = match run.kind {
        nvs_syntax::TriviaKind::Whitespace => false,
        nvs_syntax::TriviaKind::LineComment | nvs_syntax::TriviaKind::DocComment => {
            offset <= run.span.end
        }
        nvs_syntax::TriviaKind::BlockComment => {
            let text = analysed.map.file(analysed.entry).text();
            let closed = text
                .get(run.span.start as usize..run.span.end as usize)
                .is_some_and(|body| body.len() >= 4 && body.ends_with("*/"));
            offset < run.span.end || (offset == run.span.end && !closed)
        }
    };
    inside.then_some(run)
}

/// Which name of a `///` line the cursor at `offset` is writing, read the way
/// the parser reads a tag: an `@` first on the line past the marker and its
/// indentation, then the ASCII letters of the name, then the target. A target
/// is one word, so a cursor past a space in it is in prose.
fn doc_tag_at(analysed: &Analysed, comment: nvs_syntax::Trivia, offset: BytePos) -> Option<DocTag> {
    if comment.kind != nvs_syntax::TriviaKind::DocComment {
        return None;
    }
    let line = analysed
        .map
        .file(analysed.entry)
        .text()
        .get(comment.span.start as usize..offset as usize)?;
    let rest = line
        .strip_prefix(nvs_syntax::DOC_MARKER)?
        .trim_start()
        .strip_prefix('@')?;
    let name_len = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
    let (name, after) = rest.split_at(name_len);
    if after.is_empty() {
        return Some(DocTag::Name(1 + name_len));
    }
    let target = after.trim_start();
    if target.len() == after.len() || target.contains(char::is_whitespace) {
        return None;
    }
    let start = offset - BytePos::try_from(target.len()).ok()?;
    match DocTagKind::named(name)? {
        DocTagKind::See => Some(DocTag::See(start)),
        DocTagKind::Example => Some(DocTag::Example(start)),
        DocTagKind::Param => Some(DocTag::Param(start)),
        DocTagKind::Throws => Some(DocTag::Throws(start)),
        DocTagKind::Return => None,
    }
}

/// The doc comment tags the declaration under the comment takes, each
/// replacing the `written` bytes of one already typed: no `@param` above a
/// property, and no `@return` above a method that returns `void`. Accepting
/// one writes the space after it and opens the list of its targets.
fn doc_tag_names(cursor: &Cursor<'_>, written: usize) -> Vec<CompletionItem> {
    let documented = documented_at(cursor.analysed, cursor.offset);
    let file = cursor.analysed.map.file(cursor.analysed.entry);
    DocTagKind::ALL
        .into_iter()
        .filter(|kind| documented.takes(*kind, file))
        .enumerate()
        .map(|(rank, kind)| {
            let tag = format!("@{}", kind.name());
            let detail = match kind {
                DocTagKind::See => {
                    "links to a class, method, property, constant, enum case or file"
                }
                DocTagKind::Example => "links to an example file under `examples/` or `tests/`",
                DocTagKind::Param => "says what one parameter means",
                DocTagKind::Return => "says what the returned value means",
                DocTagKind::Throws => "names an error the call may throw, and when",
            };
            (rank, tag, detail)
        })
        .map(|(rank, tag, detail)| CompletionItem {
            text_edit: Some(cursor.replacing(written, format!("{tag} "))),
            filter_text: Some(tag.clone()),
            sort_text: Some(rank.to_string()),
            command: cursor.client.suggest.then(|| Command {
                title: "Suggest".to_owned(),
                command: Client::SUGGEST.to_owned(),
                arguments: None,
            }),
            ..item(tag, CompletionItemKind::KEYWORD, detail.to_owned())
        })
        .collect()
}

/// The parameters of the method under the comment that no other `@param` line
/// documents yet, in signature order, for an `@param` target starting at
/// `start`. Each item writes `$name` and the space before its sentence.
fn param_targets(cursor: &Cursor<'_>, start: BytePos) -> Vec<CompletionItem> {
    let analysed = cursor.analysed;
    let Documented::Method(method) = documented_at(analysed, cursor.offset) else {
        return Vec::new();
    };
    let file = analysed.map.file(analysed.entry);
    let written = file
        .text()
        .get(start as usize..cursor.offset as usize)
        .unwrap_or_default();
    let documented: FxHashSet<&str> = documented_doc(analysed, cursor.offset)
        .map(|doc| {
            doc.tags
                .iter()
                .filter(|tag| tag.kind == DocTagKind::Param)
                .filter(|tag| !(tag.span.start <= cursor.offset && cursor.offset <= tag.span.end))
                .filter_map(|tag| tag.target)
                .map(|target| text_of(file, target))
                .collect()
        })
        .unwrap_or_default();
    method
        .params
        .iter()
        .map(|param| text_of(file, param.name))
        .filter(|name| !documented.contains(name))
        .enumerate()
        .map(|(rank, name)| {
            let detail = method
                .params
                .iter()
                .find(|param| text_of(file, param.name) == name)
                .and_then(|param| param.ty.as_ref())
                .map_or_else(String::new, |ty| text_of(file, ty.span).to_owned());
            CompletionItem {
                text_edit: Some(cursor.replacing(written.len(), format!("{name} "))),
                filter_text: Some(name.to_owned()),
                sort_text: Some(rank.to_string()),
                ..item(name.to_owned(), CompletionItemKind::VARIABLE, detail)
            }
        })
        .collect()
}

/// The `///` run the cursor at `offset` is in, as the parser attached it to a
/// member.
fn documented_doc(analysed: &Analysed, offset: BytePos) -> Option<&DocComment> {
    let stmts = analysed
        .loaded
        .iter()
        .find(|loaded| loaded.id == analysed.entry)
        .map(|loaded| loaded.stmts.as_slice())
        .unwrap_or_default();
    member_doc_in(stmts, offset)
}

/// [`documented_doc`]'s walk over the members of each type in `stmts`.
fn member_doc_in<'a>(
    stmts: &'a [nvs_syntax::ast::Stmt],
    offset: BytePos,
) -> Option<&'a DocComment> {
    let in_members = |members: &'a [ClassMember]| {
        members.iter().find_map(|member| {
            member
                .doc
                .as_ref()
                .filter(|doc| doc.span.start <= offset && offset <= doc.span.end)
        })
    };
    stmts.iter().find_map(|stmt| match &stmt.kind {
        StmtKind::NamespaceDecl(decl) => member_doc_in(&decl.body.as_ref()?.stmts, offset),
        StmtKind::ClassDecl(decl) => in_members(&decl.members),
        StmtKind::InterfaceDecl(decl) => in_members(&decl.members),
        StmtKind::EnumDecl(decl) => in_members(&decl.members),
        _ => None,
    })
}

/// The classes an `@throws` target starting at `start` may name: the types in
/// reach that are a `Throwable`, read off the hierarchy walk the checker holds
/// the tag to, and the language's own error classes.
fn throws_targets(cursor: &Cursor<'_>, start: BytePos) -> Vec<CompletionItem> {
    let written = cursor.upto().get(start as usize..).unwrap_or_default();
    let graph = &cursor.analysed.module.graph;
    let throwable = QName::parse(nvs_hir::errors::ROOT);
    let language = |name: &str| {
        name != nvs_hir::errors::FINISH_MARKER
            && nvs_hir::errors::TREE
                .iter()
                .any(|(error, _)| *error == name)
    };
    let mut offered: Vec<CompletionItem> = in_reach(cursor, Spelled::WithoutImport)
        .into_iter()
        .filter(|found| {
            found
                .data
                .as_ref()
                .and_then(|data| data.get("type"))
                .and_then(Value::as_str)
                .is_some_and(|symbol| {
                    language(symbol)
                        || nvs_hir::hierarchy::implements_interface(
                            &QName::parse(symbol),
                            &throwable,
                            graph,
                        )
                })
        })
        .collect();
    for (name, _) in nvs_hir::errors::TREE {
        if language(name) && !offered.iter().any(|found| found.label == *name) {
            offered.push(item(
                (*name).to_owned(),
                CompletionItemKind::CLASS,
                (*name).to_owned(),
            ));
        }
    }
    offered
        .into_iter()
        .map(|found| CompletionItem {
            text_edit: Some(cursor.replacing(written.len(), found.label.clone())),
            filter_text: Some(found.label.clone()),
            ..found
        })
        .collect()
}

/// What a `@see` target starting at `start` may name: the types in reach, and
/// after `Class::` the members of that class. Once the text holds a `/` or a
/// `.`, it is a file target (`nvs_syntax::doc_target::DocTarget::of`), and the
/// entries of the folder it reaches are offered, as for `@example`, inside
/// the project only. After a `#`, the heading slugs of the Markdown file
/// before it are offered ([`see_headings`]).
///
/// Every item names the text it replaces, because a target has a `\` or a `$`
/// in it that a client does not count as part of a word.
fn see_targets(cursor: &Cursor<'_>, start: BytePos) -> Vec<CompletionItem> {
    let written = cursor.upto().get(start as usize..).unwrap_or_default();
    if let Some((path, anchor)) = written.split_once('#') {
        return see_headings(cursor, path, anchor);
    }
    if written.contains(['/', '.']) {
        if !inside_the_project(cursor, written) {
            return Vec::new();
        }
        return paths(
            cursor,
            &WrittenPath {
                text_start: start,
                files: Files::All,
            },
        );
    }
    let Some((class_text, member)) = written.split_once("::") else {
        return in_reach(cursor, Spelled::WithoutImport)
            .into_iter()
            .map(|offered| CompletionItem {
                text_edit: Some(cursor.replacing(written.len(), offered.label.clone())),
                filter_text: Some(offered.label.clone()),
                ..offered
            })
            .collect();
    };
    let analysed = cursor.analysed;
    let class = match class_text {
        "self" | "static" => class_at(analysed, cursor.offset),
        "parent" => class_at(analysed, cursor.offset).and_then(|class| {
            analysed
                .module
                .graph
                .get(&class)
                .and_then(|links| links.extends.first().cloned())
        }),
        _ => resolved_name(analysed, class_text, start),
    };
    let Some(class) = class else {
        return Vec::new();
    };
    let mut offered: Vec<CompletionItem> = Vec::new();
    for reach in [Reach::Static, Reach::Instance] {
        for found in members_of(cursor, &class, reach) {
            if offered.iter().any(|seen| seen.label == found.label) {
                continue;
            }
            offered.push(CompletionItem {
                text_edit: Some(cursor.replacing(member.len(), found.label.clone())),
                filter_text: Some(found.label.clone()),
                insert_text: None,
                insert_text_format: None,
                additional_text_edits: None,
                command: None,
                ..found
            });
        }
    }
    offered
}

/// Whether the folder a `@see` file target's `written` text reaches is inside
/// the project of the entry document (`nvs_hir::lenders::project_of`), so no
/// entry outside it is offered. The checker refuses a target outside it, on
/// the same terms.
fn inside_the_project(cursor: &Cursor<'_>, written: &str) -> bool {
    let file = cursor.analysed.map.file(cursor.analysed.entry);
    let Some(base) = file.path().and_then(std::path::Path::parent) else {
        return false;
    };
    let directory = written.rfind(['/', '\\']).map_or("", |at| &written[..=at]);
    if std::path::Path::new(directory).has_root() || directory.contains(':') {
        return false;
    }
    let project = nvs_hir::lenders::project_of(base);
    let (Ok(project), Ok(reached)) = (project.canonicalize(), base.join(directory).canonicalize())
    else {
        return false;
    };
    reached.starts_with(project)
}

/// The heading slugs of the Markdown file a `@see` target's `path` names,
/// each replacing the `anchor` text written after the `#`. Nothing for a file
/// that is not Markdown, or that cannot be read.
///
/// The file is read when the list is asked for, by the checker's own reader
/// (`nvs_hir::members::see_anchor_text`), so the slugs offered are the ones
/// the checker matches an anchor against.
fn see_headings(cursor: &Cursor<'_>, path: &str, anchor: &str) -> Vec<CompletionItem> {
    if !nvs_syntax::doc_target::is_markdown(path) || !inside_the_project(cursor, path) {
        return Vec::new();
    }
    let file = cursor.analysed.map.file(cursor.analysed.entry);
    let Some(base) = file.path().and_then(std::path::Path::parent) else {
        return Vec::new();
    };
    let Some(text) = nvs_hir::members::see_anchor_text(&base.join(path)) else {
        return Vec::new();
    };
    nvs_syntax::doc_target::heading_slugs(&text)
        .into_iter()
        .map(|(slug, line)| CompletionItem {
            text_edit: Some(cursor.replacing(anchor.len(), slug.clone())),
            filter_text: Some(slug.clone()),
            detail: text
                .lines()
                .nth(line as usize)
                .map(|line| line.trim().to_owned()),
            label: slug,
            kind: Some(CompletionItemKind::REFERENCE),
            ..CompletionItem::default()
        })
        .collect()
}

/// Whether the name being written at `offset` follows a single `:` that itself
/// follows a bare name, as `Core\Str:` does.
///
/// A variable before the colon is a ternary's middle operand and is left
/// alone, and so is a colon with a space after it, which is where a `case`
/// arm and a ternary's last operand are written.
fn after_a_lone_colon(analysed: &Analysed, offset: BytePos) -> bool {
    let Some(before) = offset.checked_sub(1) else {
        return false;
    };
    if analysed
        .index
        .at(before)
        .innermost()
        .is_some_and(|node| NOT_CODE.contains(&node.kind))
    {
        return false;
    }
    let Some(upto) = analysed
        .map
        .file(analysed.entry)
        .text()
        .get(..offset as usize)
    else {
        return false;
    };
    let stem = &upto[..upto.len() - name_run(upto).len()];
    let Some(named) = stem.strip_suffix(':') else {
        return false;
    };
    let owner = name_run(named);
    !owner.is_empty() && !named[..named.len() - owner.len()].ends_with('$')
}

/// The productions whose text is not code, so a separator written inside one
/// belongs to a string, a comment or a run of markup rather than to a name.
///
/// The list is what the module doc's *What a namespace separator offers* leans
/// on: the prefix is read off the source, and this is the tree's half of that —
/// the one question only the tree can answer is whether the cursor is writing
/// a program at all. `Whitespace` is `nvs_syntax::walk`'s node for a comment
/// too, which is why a comment needs no entry of its own.
const NOT_CODE: &[&str] = &["Str", "Interpolated", MARKUP, "Whitespace"];

/// `nvs_syntax::walk`'s name for a run of inline markup, which is the one
/// entry of [`NOT_CODE`] that another language service answers inside.
const MARKUP: &str = "InlineHtml";

/// The namespace the name being written at `offset` reaches into, as its
/// segments, or `None` where that name carries no separator.
///
/// The name is the run of name characters ending at the cursor. Reading it out
/// of the source rather than off a node is the module doc's decision and its
/// reasoning: `Core\` with nothing after it is two statements, so no one
/// production covers the prefix in both of the shapes a half-written qualified
/// name takes.
fn namespace_written(analysed: &Analysed, offset: BytePos) -> Option<Vec<String>> {
    let node = analysed.index.at(offset.checked_sub(1)?).innermost()?;
    if NOT_CODE.contains(&node.kind) {
        return None;
    }
    let upto = analysed
        .map
        .file(analysed.entry)
        .text()
        .get(..offset as usize)?;
    let (prefix, _) = name_run(upto).rsplit_once('\\')?;
    if prefix.is_empty() {
        return None;
    }
    Some(QName::parse(prefix).segments().to_vec())
}

/// The run of name characters ending at the end of `text`, which is the name
/// the cursor there is writing.
fn name_run(text: &str) -> &str {
    let start = text
        .char_indices()
        .rev()
        .take_while(|(_, ch)| is_name(*ch))
        .last()
        .map_or(text.len(), |(at, _)| at);
    &text[start..]
}

/// Whether `ch` may appear in a qualified name.
///
/// The separator is one of them: what this bounds is the whole name the cursor
/// is writing, and `Core\St` is one name and not two.
fn is_name(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '\\'
}

/// Every type declared under `prefix`, labelled by the rest of its name.
///
/// Three rosters and no fourth: `nvs_stdlib::registry`'s classes and enums,
/// which are the same two [`members_of`] reads a member list off, and the
/// types the one workspace index holds, read off its type table
/// ([`SymbolIndex::types`]), so no file entry is visited. Nothing here walks
/// a directory or asks anything off this machine
/// (`rule:ide/completion-offers-only-what-the-compiler-derived`).
///
/// Keyed by label, so a name two files both declare is offered once rather
/// than twice. A workspace declaration is offered only where `analysed`'s
/// program can load it ([`loadable`]), and a test-only one only where the
/// cursor is `in_tests` ([`hidden`]).
fn under(
    analysed: &Analysed,
    symbols: &SymbolIndex,
    prefix: &[String],
    in_tests: bool,
) -> Vec<CompletionItem> {
    let mut found: BTreeMap<String, CompletionItem> = BTreeMap::new();
    nvs_footprint::every_class();
    let core = registry::CLASSES
        .iter()
        .map(|class| (class.name, CompletionItemKind::CLASS))
        .chain(
            registry::ENUMS
                .iter()
                .map(|core| (core.name, CompletionItemKind::ENUM)),
        );
    for (name, kind) in core {
        if let Some(rest) = under_prefix(name, prefix) {
            found.insert(rest.clone(), named_type(rest, kind, name.to_owned()));
        }
    }
    for declared in symbols.types() {
        let Some(kind) = namespace_kind(declared.kind) else {
            continue;
        };
        if !loadable(analysed, declared)
            || (!in_tests && analysed.exprs.is_test_only_type(&declared.symbol))
        {
            continue;
        }
        if let Some(rest) = under_prefix(&declared.symbol, prefix) {
            found.insert(
                rest.clone(),
                named_type(rest, kind, declared.symbol.clone()),
            );
        }
    }
    found.into_values().collect()
}

/// The rest of `name` after `prefix`, or `None` for a name outside it.
///
/// Segment by segment rather than one string comparison, because `Core` is not
/// a prefix of `Coroutine` and a text one would say it is.
fn under_prefix(name: &str, prefix: &[String]) -> Option<String> {
    let mut rest = name;
    for segment in prefix {
        rest = rest.strip_prefix(segment.as_str())?.strip_prefix('\\')?;
    }
    (!rest.is_empty()).then(|| rest.to_owned())
}

/// The kind a declaration is offered under after a separator, and `None` for
/// one a separator does not reach.
///
/// A member is written after `->` or `::` and never after `\`, so the index's
/// member rows are not a narrower answer here — they are no answer at all. The
/// alias's spelling is `crate::server`'s, so the outline and this list call one
/// thing by one name.
fn namespace_kind(kind: DeclKind) -> Option<CompletionItemKind> {
    match kind {
        DeclKind::Class => Some(CompletionItemKind::CLASS),
        DeclKind::Interface => Some(CompletionItemKind::INTERFACE),
        DeclKind::Enum => Some(CompletionItemKind::ENUM),
        DeclKind::TypeAlias => Some(CompletionItemKind::TYPE_PARAMETER),
        // An attribute is offered at `#[` alone, never after a separator in a
        // type or an expression. An `extend` block is named by a `use` line
        // alone, and never as a type or a value.
        DeclKind::Attribute
        | DeclKind::Extend
        | DeclKind::Method
        | DeclKind::Property
        | DeclKind::Const
        | DeclKind::EnumCase
        | DeclKind::Field => None,
    }
}

/// The words that may open a statement, whether as a statement form of their
/// own or as the expression one.
///
/// Read out of `nvs_syntax::parser`'s two dispatches — the one over a
/// statement's first token and the one over a primary expression's — minus
/// every arm either of them routes to a rejection, so no word here is one the
/// compiler answers with an `E02xx`. `else`, `elseif`, `case`, `catch` and
/// `finally` are absent for the other reason: they continue a construct rather
/// than open one, and the construct that takes them writes them itself.
///
/// Each word carries the two things that decide whether it is offered. Its
/// [`Slot`] is which of the two dispatches it came from: a word that opens a
/// statement form is written only where a statement starts, and one that
/// opens a primary expression is written there and inside an expression alike.
/// Its [`Within`] is what has to be around the cursor for the compiler to
/// accept it: `break` leaves a loop, `self` names the class it is written in,
/// and a type declaration nested in a body is `E0233`.
const STATEMENT_WORDS: &[(&str, Slot, Within)] = &[
    ("abstract", Slot::Statement, Within::NoBody),
    ("autoload", Slot::Statement, Within::NoBody),
    ("break", Slot::Statement, Within::LoopOrSwitch),
    ("class", Slot::Statement, Within::NoBody),
    ("clone", Slot::Expression, Within::Anything),
    ("continue", Slot::Statement, Within::Loop),
    ("do", Slot::Statement, Within::Anything),
    ("echo", Slot::Statement, Within::Anything),
    ("empty", Slot::Expression, Within::Anything),
    ("enum", Slot::Statement, Within::NoBody),
    ("false", Slot::Expression, Within::Anything),
    ("final", Slot::Statement, Within::NoBody),
    ("fn", Slot::Expression, Within::Anything),
    ("for", Slot::Statement, Within::Anything),
    ("foreach", Slot::Statement, Within::Anything),
    ("if", Slot::Statement, Within::Anything),
    ("interface", Slot::Statement, Within::NoBody),
    ("isinit", Slot::Expression, Within::Anything),
    ("isset", Slot::Expression, Within::Anything),
    ("match", Slot::Expression, Within::Anything),
    ("namespace", Slot::Statement, Within::NoBody),
    ("new", Slot::Expression, Within::Anything),
    ("null", Slot::Expression, Within::Anything),
    ("parent", Slot::Expression, Within::Class),
    ("print", Slot::Expression, Within::Anything),
    ("require", Slot::Expression, Within::Anything),
    ("return", Slot::Statement, Within::Anything),
    ("self", Slot::Expression, Within::Class),
    ("static", Slot::Expression, Within::Class),
    ("switch", Slot::Statement, Within::Anything),
    ("throw", Slot::Expression, Within::Anything),
    ("true", Slot::Expression, Within::Anything),
    ("try", Slot::Statement, Within::Anything),
    ("unset", Slot::Statement, Within::Anything),
    ("use", Slot::Statement, Within::NoBody),
    ("var", Slot::Statement, Within::Anything),
    ("while", Slot::Statement, Within::Anything),
    ("yield", Slot::Expression, Within::Body),
];

/// Which of the grammar's two dispatches a word of [`STATEMENT_WORDS`] opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    /// A statement form of its own, written only where a statement starts.
    Statement,
    /// A primary expression, written wherever an expression is.
    Expression,
}

/// What has to enclose the cursor for a word to be one the compiler accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Within {
    /// Nothing in particular.
    Anything,
    /// A loop, with no function body between it and the cursor.
    Loop,
    /// A loop or a `switch`, on the same terms.
    LoopOrSwitch,
    /// A class, an interface or an enum.
    Class,
    /// A method's, a function's or an anonymous function's body.
    Body,
    /// No such body: a declaration is written at the top of a file or of a
    /// namespace.
    NoBody,
}

/// The node kinds that are a function body's owner, as `nvs_syntax::walk`
/// spells them. A loop outside one of these is not a loop the cursor is in.
const BODIES: &[&str] = &["Method", "Function", "Fn"];

/// The node kinds that are a loop.
const LOOPS: &[&str] = &["For", "Foreach", "While", "DoWhile"];

/// The node kinds that declare a type with members.
const TYPES: &[&str] = &["ClassDecl", "InterfaceDecl", "EnumDecl"];

impl Within {
    /// Whether the nodes around the cursor, innermost first, are what this
    /// asks for.
    fn holds(self, path: &NodePath) -> bool {
        let kinds = || path.nodes().iter().map(|node| node.kind);
        let before_a_body = || kinds().take_while(|kind| !BODIES.contains(kind));
        match self {
            Self::Anything => true,
            Self::Loop => before_a_body().any(|kind| LOOPS.contains(&kind)),
            Self::LoopOrSwitch => {
                before_a_body().any(|kind| LOOPS.contains(&kind) || kind == "Switch")
            }
            Self::Class => kinds().any(|kind| TYPES.contains(&kind)),
            Self::Body => kinds().any(|kind| BODIES.contains(&kind)),
            Self::NoBody => !kinds().any(|kind| BODIES.contains(&kind)),
        }
    }
}

/// The words that may open a member of a class or an interface — the modifiers
/// `nvs_syntax::parser`'s `parse_modifiers` takes, and the two introducers
/// after them.
///
/// `use` is not among them: it opens a trait member, and
/// `rule:classes/no-traits` is why there are no traits.
const MEMBER_WORDS: &[&str] = &[
    "abstract",
    "const",
    "final",
    "function",
    "lateinit",
    "private",
    "protected",
    "public",
    "readonly",
    "static",
];

/// The one word an enum body takes.
///
/// An enum declares its cases and nothing else
/// (`rule:enums/no-class-machinery`), so this is not the member list narrowed —
/// it is a different list, the same way `nvs_stdlib::registry::ENUMS` is a
/// roster beside `CLASSES` rather than a filter over it.
const CASE_WORDS: &[&str] = &["case"];

/// The words that may follow `autoload`: the parser's two contextual words in
/// that position, `rule:programs/autoload`'s `links` and `discover`.
const AUTOLOAD_WORDS: &[&str] = &["discover", "links"];

/// The word that may follow `autoload links`.
const AUTOLOAD_LINKS_WORDS: &[&str] = &["discover"];

/// The contextual words a name written straight after `autoload`, or after
/// `autoload links`, may be. `None` anywhere else.
///
/// Both words lex as ordinary names, so the tokens before the cursor and the
/// text of the last one decide, as `nvs_syntax::parser`'s
/// `parse_autoload_decl` reads them.
fn after_autoload(cursor: &Cursor<'_>) -> Option<&'static [&'static str]> {
    use TokenKind as T;
    let upto = cursor.upto();
    let stem = upto.len() - name_run(upto).len();
    let file = cursor.analysed.map.file(cursor.analysed.entry);
    let tokens = tokenize(file, &mut Diagnostics::new());
    let before: Vec<&Token> = tokens
        .iter()
        .take_while(|token| token.span.end as usize <= stem)
        .filter(|token| token.kind != T::Eof)
        .collect();
    match before.as_slice() {
        [.., last] if last.kind == T::Keyword(Keyword::Autoload) => Some(AUTOLOAD_WORDS),
        [.., autoload, last]
            if autoload.kind == T::Keyword(Keyword::Autoload)
                && last.kind == T::Ident
                && file
                    .text()
                    .get(last.span.start as usize..last.span.end as usize)
                    == Some("links") =>
        {
            Some(AUTOLOAD_LINKS_WORDS)
        }
        _ => None,
    }
}

/// What may be written at a cursor that is in no access.
///
/// The node the cursor is *directly* inside decides, which the module doc's
/// *What a bare cursor is offered* is the reasoning for: the body that
/// **covers** the offset is the whole file for a class body too, so covering
/// cannot be the question. A member's own node — a property, a class constant,
/// an enum case — is a value position with no local in scope and no word of
/// its own, and answers nothing.
///
/// Inside a body of statements, **the tokens before the name being written**
/// say which of its lists the cursor may have ([`Written`]): a `$` is a
/// variable and nothing else, `use` and a written type take a type, `new`
/// takes a class it compiles on, the start of a statement takes every word,
/// and the inside of an expression takes the words that open one. The tree
/// cannot say this, because the name being written is usually what stops the
/// statement around it from parsing.
fn position(cursor: &Cursor<'_>) -> Vec<CompletionItem> {
    let path = cursor.path;
    match path.innermost() {
        _ if let Some(field) = field_at(cursor) => match field {
            Field::Name => Vec::new(),
            Field::Type => in_reach(cursor, Spelled::Shortest),
        },
        node if node.is_none_or(|node| node.kind != "EnumDecl")
            && Within::NoBody.holds(path)
            && after_repeatable(cursor) =>
        {
            declaration_words(cursor, &["attribute"])
        }
        Some(node) if matches!(node.kind, "ClassDecl" | "InterfaceDecl" | "ExtendDecl") => {
            member(cursor)
        }
        Some(node) if node.kind == "EnumDecl" => words(CASE_WORDS),
        Some(node) if node.kind == "Property" && before_its_variable(cursor, node) => {
            member(cursor)
        }
        Some(node) if matches!(node.kind, "Property" | "Const" | "EnumCase") => Vec::new(),
        Some(node) if matches!(node.kind, "Str" | "Interpolated") => {
            if interpolates(cursor, node) {
                in_scope(cursor)
            } else {
                Vec::new()
            }
        }
        _ if let Some(offered) = after_autoload(cursor) => words(offered),
        _ => match written(cursor) {
            Written::Variable => in_scope(cursor),
            Written::Import => in_reach(cursor, Spelled::Qualified),
            Written::TypeName => in_reach(cursor, Spelled::Shortest),
            Written::Attribute => attributes_that_fit(cursor),
            Written::Constructed => {
                let mut items = Vec::new();
                if Within::Class.holds(path) {
                    items.extend(words(CLASS_WORDS));
                }
                items.extend(in_reach(cursor, Spelled::Shortest));
                followed(cursor, After::Arguments, items)
            }
            placed @ (Written::Statement | Written::Expression | Written::Other) => {
                let mut items = statement_words(cursor, placed);
                if placed == Written::Statement && Within::NoBody.holds(path) {
                    items.extend(declaration_words(cursor, FILE_DECLARATION_WORDS));
                }
                if crate::arguments::route_argument_at(cursor.analysed, path, cursor.offset) {
                    items.extend(routed_methods(cursor));
                }
                // An arm over `?E` offers `null` as an expected row, which
                // replaces the keyword's own row.
                let expected = expected_cases(cursor);
                if expected.iter().any(|row| row.label == "null") {
                    items.retain(|row| row.label != "null");
                }
                items.extend(expected);
                items.extend(in_scope(cursor));
                items.extend(followed(
                    cursor,
                    After::of(placed),
                    in_reach(cursor, Spelled::Shortest),
                ));
                items
            }
        },
    }
}

/// What a cursor where a member of a class or an interface is written may
/// write: the words that open a member, and a property's type once a modifier
/// is written.
///
/// A modifier may be followed by another modifier, by `function` or `const`,
/// or by a property's type, so after one the list is the member words not yet
/// written in this member, and the types. After a `?`, a `|` or a `&` a type
/// is being written, and the list is the types alone, as it is where
/// [`written`] reads a type position off the tokens, such as after `extends`
/// or inside `<` and `>`.
fn member(cursor: &Cursor<'_>) -> Vec<CompletionItem> {
    use TokenKind as T;
    match written(cursor) {
        Written::TypeName => return in_reach(cursor, Spelled::Shortest),
        Written::Attribute => return attributes_that_fit(cursor),
        _ => {}
    }
    let before = tokens_before(cursor);
    match before.last() {
        Some(T::Question | T::Pipe | T::Amp) => in_reach(cursor, Spelled::Shortest),
        Some(T::Keyword(word)) if PROPERTY_WORDS.contains(word) => {
            let modifiers: Vec<&str> = before
                .iter()
                .rev()
                .map_while(|kind| match kind {
                    T::Keyword(word) if MEMBER_WORDS.contains(&word.name()) => Some(word.name()),
                    _ => None,
                })
                .collect();
            let unwritten: Vec<&str> = MEMBER_WORDS
                .iter()
                .copied()
                .filter(|word| !modifiers.contains(word))
                .collect();
            let mut items = words(&unwritten);
            items.extend(in_reach(cursor, Spelled::Shortest));
            items.extend(overrides(cursor));
            items
        }
        _ => {
            let mut items = words(MEMBER_WORDS);
            // A declaration takes no modifier, so it opens a member only.
            if !matches!(before.last(), Some(T::Keyword(_))) {
                items.extend(declaration_words(cursor, DECLARATION_WORDS));
            }
            items.extend(overrides(cursor));
            items
        }
    }
}

/// The words a member written as an override may start with: the two
/// visibilities an override can have, and `function`.
const OVERRIDE_WORDS: &[Keyword] = &[Keyword::Public, Keyword::Protected, Keyword::Function];

/// One row per method a class above may have overridden, where a member of
/// the class is being written ([`crate::generate::overridable_at`]).
///
/// Accepting a row writes the whole method: the parent's signature and a body
/// that calls `parent::` with every parameter, so the program does what it did
/// before. The row replaces the member written so far, which is a name and
/// any of `public`, `protected` and `function` before it, so `pu`, `build`
/// and `public function bu` each end as one method. Its filter text is that
/// written text followed by the method's name, because a client matches a row
/// against the text the row replaces. Nothing is offered where the line goes
/// on after the name, since that is a member already written.
///
/// Every method is written once into the document and the text is analysed
/// before a row is offered. Where that text reports an error, no row is
/// offered, as the *Override a method* code action does.
///
/// **What it spends:** one analysis of the entry's graph per request at such a
/// cursor in a class with a method to override, dropped with the answer.
fn overrides(cursor: &Cursor<'_>) -> Vec<CompletionItem> {
    let analysed = cursor.analysed;
    let file = analysed.map.file(analysed.entry);
    let text = file.text();
    let upto = cursor.upto();
    let stem = upto.len() - name_run(upto).len();
    if upto[stem..].contains('\\') {
        return Vec::new();
    }
    let tokens = tokenize(file, &mut Diagnostics::new());
    let before: Vec<&Token> = tokens
        .iter()
        .take_while(|token| token.span.end as usize <= stem)
        .filter(|token| token.kind != TokenKind::Eof)
        .collect();
    let written = before
        .iter()
        .rev()
        .take_while(|token| matches!(token.kind, TokenKind::Keyword(word) if OVERRIDE_WORDS.contains(&word)))
        .count();
    let (earlier, member) = before.split_at(before.len() - written);
    // The member starts after the one before it, or after the class's `{`
    // or an attribute: any other word before it, such as `static`, is a
    // modifier the override would drop.
    if !matches!(
        earlier.last().map(|token| token.kind),
        Some(TokenKind::LBrace | TokenKind::RBrace | TokenKind::Semicolon | TokenKind::RBracket)
    ) {
        return Vec::new();
    }
    let start = member
        .first()
        .map_or(stem, |token| token.span.start as usize);
    let line_start = text[..start].rfind('\n').map_or(0, |at| at + 1);
    let indent = &text[line_start..start];
    let rest = cursor.after_the_name();
    let end = text.len() - rest.len();
    let line_rest = rest.split('\n').next().unwrap_or_default();
    if !indent.chars().all(|ch| ch == ' ' || ch == '\t') || !line_rest.trim().is_empty() {
        return Vec::new();
    }
    let (Ok(from), Ok(to)) = (BytePos::try_from(start), BytePos::try_from(end)) else {
        return Vec::new();
    };
    let methods = crate::generate::overridable_at(analysed, cursor.offset, (from, to));
    if methods.is_empty() {
        return Vec::new();
    }
    let every: Vec<String> = methods.iter().map(|method| method.text(indent)).collect();
    let joined = every.join(&format!("\n\n{indent}"));
    if !crate::generate::writes_cleanly(analysed, cursor.documents, (from, to), &joined) {
        return Vec::new();
    }
    let written = &text[start..stem];
    let range = range_at(file, Span::new(analysed.entry, from, to), cursor.encoding);
    methods
        .into_iter()
        .zip(every)
        .map(|(method, new_text)| {
            let owner = method.parent.to_string();
            let params = format!("({})", method.params.join(", "));
            let row = method_row(&owner, method.name.clone(), params, method.returns);
            Tier::Override.ranks(CompletionItem {
                filter_text: Some(format!("{written}{}", method.name)),
                text_edit: Some(CompletionTextEdit::Edit(TextEdit { range, new_text })),
                ..row
            })
        })
        .collect()
}

/// The modifiers a property's type may follow.
const PROPERTY_WORDS: &[Keyword] = &[
    Keyword::Lateinit,
    Keyword::Private,
    Keyword::Protected,
    Keyword::Public,
    Keyword::Readonly,
    Keyword::Static,
];

/// Whether the cursor in `property` stands before the property's `$`, which
/// is where its modifiers and its type are written.
fn before_its_variable(cursor: &Cursor<'_>, property: IndexNode) -> bool {
    let text = cursor.analysed.map.file(cursor.analysed.entry).text();
    text.get(property.span.start as usize..cursor.offset as usize)
        .is_some_and(|written| !written.contains('$'))
}

/// Whether the string literal `literal` reads a variable written inside it:
/// a double-quoted string and a heredoc do, and a single-quoted string and a
/// nowdoc do not.
///
/// Inside one that does, the variables in scope are what may be written, and
/// no word or type is, because the text is not a statement. Inside one that
/// does not, nothing is offered.
fn interpolates(cursor: &Cursor<'_>, literal: IndexNode) -> bool {
    let text = cursor.analysed.map.file(cursor.analysed.entry).text();
    let Some(head) = text.get(literal.span.start as usize..) else {
        return false;
    };
    head.starts_with('"')
        || head
            .strip_prefix("<<<")
            .is_some_and(|rest| !rest.trim_start().starts_with('\''))
}

/// What the tokens before the name being written say may be written there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Written {
    /// After a `$`: a variable, and no word or type.
    Variable,
    /// After `use`: a type, by its qualified name, because a declaration's
    /// name is absolute (`rule:statements/a-qualified-name-is-absolute`).
    Import,
    /// After `new`: a class `new` compiles on.
    Constructed,
    /// After `#[`: an attribute declaration that fits the declaration below.
    Attribute,
    /// Where a type is written: after `extends`, `implements`, `is` or `as`,
    /// in a parameter list, in a `catch`, after the `:` of a return
    /// type, and between the `<` and `>` of a type's arguments.
    TypeName,
    /// Where a statement starts, which is also where a typed local does.
    Statement,
    /// Inside an expression, after a token only a value follows.
    Expression,
    /// After a token that says none of the above — a name, a literal, a `<`
    /// that compares.
    /// The expression's list, because that is what is usually being written.
    Other,
}

/// Which [`Written`] the cursor is at.
///
/// Read off the lexer's own tokens, so a `;` inside a string or a comment is
/// not a statement's end. The tokens that end at or before the name being
/// written decide, and no token at all is the top of a file.
fn written(cursor: &Cursor<'_>) -> Written {
    let upto = cursor.upto();
    let name = name_run(upto);
    if upto[..upto.len() - name.len()].ends_with('$') {
        return Written::Variable;
    }
    placed(&tokens_before(cursor))
}

/// The lexer's tokens that end at or before the name being written.
fn tokens_before(cursor: &Cursor<'_>) -> Vec<TokenKind> {
    let upto = cursor.upto();
    tokens_ending_by(cursor.analysed, upto.len() - name_run(upto).len())
}

/// The lexer's tokens of the entry document that end at or before byte `stem`.
fn tokens_ending_by(analysed: &Analysed, stem: usize) -> Vec<TokenKind> {
    let file = analysed.map.file(analysed.entry);
    tokenize(file, &mut Diagnostics::new())
        .iter()
        .take_while(|token| token.span.end as usize <= stem)
        .map(|token: &Token| token.kind)
        .filter(|kind| *kind != TokenKind::Eof)
        .collect()
}

/// What a name written straight after `before` is.
///
/// One token decides most of it. Three do not: a `(` and a `,` open a
/// parameter's type in a declaration and a value in a call, and a `:` opens a
/// return type after a declaration's `)` and a statement everywhere else —
/// so each is read with the bracket it belongs to. A `?`, a `|`, a `&` and a
/// parameter's modifier continue a type where one was being written, which is
/// asked of the tokens before that type.
fn placed(before: &[TokenKind]) -> Written {
    use TokenKind as T;
    let Some((last, earlier)) = before.split_last() else {
        return Written::Statement;
    };
    match last {
        T::Keyword(Keyword::Use) => Written::Import,
        T::Keyword(Keyword::New) => Written::Constructed,
        T::Keyword(Keyword::Extends | Keyword::Implements | Keyword::Is | Keyword::As) => {
            Written::TypeName
        }
        T::AttributeOpen => Written::Attribute,
        T::LParen if declares(earlier) => Written::TypeName,
        T::Comma if lists_types(earlier) => Written::TypeName,
        T::Lt if opens_type_arguments(earlier) => Written::TypeName,
        T::Comma if in_type_arguments(earlier) => Written::TypeName,
        T::Colon if returns(earlier) => Written::TypeName,
        T::Question | T::Pipe | T::Amp => match placed(before_the_type(earlier)) {
            found @ (Written::TypeName | Written::Statement) => found,
            _ => Written::Expression,
        },
        T::Keyword(word) if PARAMETER_WORDS.contains(word) => {
            match placed(before_the_type(earlier)) {
                found @ (Written::TypeName | Written::Statement) => found,
                _ => Written::Other,
            }
        }
        T::Semicolon
        | T::LBrace
        | T::RBrace
        | T::RParen
        | T::Colon
        | T::OpenTagNvs
        | T::CloseTag
        | T::InlineHtml
        | T::Keyword(Keyword::Else | Keyword::Do) => Written::Statement,
        T::LParen
        | T::LBracket
        | T::Comma
        | T::FatArrow
        | T::Equals
        | T::PlusEquals
        | T::MinusEquals
        | T::StarEquals
        | T::StarStarEquals
        | T::SlashEquals
        | T::PercentEquals
        | T::DotEquals
        | T::AmpEquals
        | T::PipeEquals
        | T::CaretEquals
        | T::LtLtEquals
        | T::GtGtEquals
        | T::QuestionQuestionEquals
        | T::QuestionQuestionPlusEquals
        | T::QuestionQuestionMinusEquals
        | T::QuestionQuestionDotEquals
        | T::QuestionQuestion
        | T::Dot
        | T::Plus
        | T::Minus
        | T::Star
        | T::StarStar
        | T::Slash
        | T::Percent
        | T::AmpAmp
        | T::PipePipe
        | T::PipeGreater
        | T::Caret
        | T::Tilde
        | T::Bang
        | T::BangEquals
        | T::EqualsEquals
        | T::LtEquals
        | T::GtEquals
        | T::Spaceship
        | T::LtLt
        | T::Ellipsis
        | T::At
        | T::OpenTagEcho
        | T::Keyword(
            Keyword::And
            | Keyword::Case
            | Keyword::Clone
            | Keyword::Echo
            | Keyword::Or
            | Keyword::Print
            | Keyword::Return
            | Keyword::Throw
            | Keyword::Xor
            | Keyword::Yield,
        ) => Written::Expression,
        _ => Written::Other,
    }
}

/// The words a parameter or a typed local writes in front of its type.
const PARAMETER_WORDS: &[Keyword] = &[
    Keyword::Inout,
    Keyword::Private,
    Keyword::Protected,
    Keyword::Public,
    Keyword::Readonly,
    Keyword::Secret,
    Keyword::Tainted,
];

/// The reserved words that are a type's whole spelling.
const TYPE_WORDS: &[Keyword] = &[
    Keyword::Array,
    Keyword::Bool,
    Keyword::Bytes,
    Keyword::Callable,
    Keyword::Decimal,
    Keyword::False,
    Keyword::Float,
    Keyword::Int,
    Keyword::Iterable,
    Keyword::Mixed,
    Keyword::Never,
    Keyword::Null,
    Keyword::Object,
    Keyword::SelfKw,
    Keyword::Static,
    Keyword::String,
    Keyword::True,
    Keyword::Uint,
    Keyword::Void,
];

/// `before` without the type, or the constant expression, it ends in: names,
/// separators, `?`, `|`, `&`, `::` and the words above.
///
/// The two read the same, which is why the caller asks what came before the
/// run and never what the run is.
fn before_the_type(before: &[TokenKind]) -> &[TokenKind] {
    use TokenKind as T;
    let run = before
        .iter()
        .rev()
        .take_while(|kind| match kind {
            T::Ident | T::Backslash | T::Question | T::Pipe | T::Amp | T::DoubleColon => true,
            T::Keyword(word) => TYPE_WORDS.contains(word) || PARAMETER_WORDS.contains(word),
            _ => false,
        })
        .count();
    &before[..before.len() - run]
}

/// Whether a `(` written straight after `before` opens a list of declared
/// types: a function's, a method's or an anonymous function's parameters, or a
/// `catch`.
///
/// A method's name may be any word, so what is matched is the `function` in
/// front of it. A type parameter list between the name and the `(` is read
/// past.
fn declares(before: &[TokenKind]) -> bool {
    use TokenKind as T;
    let named = |before: &[TokenKind]| matches!(before, [.., T::Keyword(Keyword::Function), _]);
    match before {
        [
            ..,
            T::Keyword(Keyword::Fn | Keyword::Function | Keyword::Catch),
        ] => true,
        [.., T::Gt | T::GtGt] => before
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, kind)| **kind == T::Lt)
            .any(|(at, _)| named(&before[..at])),
        _ => named(before),
    }
}

/// Whether a `:` written straight after `before` opens a return type, which
/// is one that follows the `)` of a declaration's parameters.
fn returns(before: &[TokenKind]) -> bool {
    let [inside @ .., TokenKind::RParen] = before else {
        return false;
    };
    enclosing(inside).is_some_and(|open| {
        inside[open] == TokenKind::LParen
            && !matches!(inside[..open], [.., TokenKind::Keyword(Keyword::Catch)])
            && declares(&inside[..open])
    })
}

/// Whether a `,` written straight after `before` is followed by a type: the
/// next name of an `extends` or `implements` list, or the next parameter of a
/// declaration.
fn lists_types(before: &[TokenKind]) -> bool {
    use TokenKind as T;
    let list = before.iter().rev().find(|kind| {
        !matches!(
            kind,
            T::Ident | T::Backslash | T::Comma | T::Variable | T::Lt | T::Gt | T::GtGt
        )
    });
    if matches!(
        list,
        Some(T::Keyword(Keyword::Extends | Keyword::Implements))
    ) {
        return true;
    }
    enclosing(before).is_some_and(|open| before[open] == T::LParen && declares(&before[..open]))
}

/// Whether a `<` written straight after `before` opens a type's arguments.
///
/// It does where `before` ends in a type's name, and that name is written
/// where a type or a statement starts, or after `new`. Anywhere else the `<`
/// compares two values, as in `$count < LIMIT`.
fn opens_type_arguments(before: &[TokenKind]) -> bool {
    use TokenKind as T;
    let named = match before.last() {
        Some(T::Ident) => true,
        Some(T::Keyword(word)) => TYPE_WORDS.contains(word),
        _ => false,
    };
    named
        && matches!(
            placed(before_the_type(before)),
            Written::TypeName | Written::Statement | Written::Constructed
        )
}

/// Whether a `,` written straight after `before` separates two of a type's
/// arguments, as in `array<string, `.
fn in_type_arguments(before: &[TokenKind]) -> bool {
    use TokenKind as T;
    let mut closed = 0_usize;
    for (at, kind) in before.iter().enumerate().rev() {
        match kind {
            T::Gt => closed += 1,
            T::GtGt => closed += 2,
            T::Lt if closed == 0 => return opens_type_arguments(&before[..at]),
            T::Lt => closed -= 1,
            T::Ident
            | T::Backslash
            | T::Comma
            | T::Question
            | T::Pipe
            | T::Amp
            | T::DoubleColon => {}
            T::Keyword(word) if TYPE_WORDS.contains(word) => {}
            _ => return false,
        }
    }
    false
}

/// Where the bracket that is still open at the end of `before` was written.
fn enclosing(before: &[TokenKind]) -> Option<usize> {
    use TokenKind as T;
    let mut closed = 0_usize;
    for (at, kind) in before.iter().enumerate().rev() {
        match kind {
            T::RParen | T::RBracket | T::RBrace => closed += 1,
            T::LParen | T::LBracket | T::LBrace if closed == 0 => return Some(at),
            T::LParen | T::LBracket | T::LBrace => closed -= 1,
            _ => {}
        }
    }
    None
}

/// The three words that name a class from inside it.
const CLASS_WORDS: &[&str] = &["parent", "self", "static"];

/// The words of [`STATEMENT_WORDS`] that may be written at the cursor, which
/// is at the start of a statement or inside an expression.
///
/// A word of [`CLASS_WORDS`] is a receiver the way a type's name is, and
/// writes its `::` on the same terms. `parent` writes it at the start of a
/// statement too, where it opens nothing else.
fn statement_words(cursor: &Cursor<'_>, placed: Written) -> Vec<CompletionItem> {
    let statement = placed == Written::Statement;
    STATEMENT_WORDS
        .iter()
        .filter(|(_, slot, within)| {
            (statement || *slot == Slot::Expression) && within.holds(cursor.path)
        })
        .map(|(word, _, _)| {
            let offered = item(
                (*word).to_owned(),
                CompletionItemKind::KEYWORD,
                String::new(),
            );
            let receiver = CLASS_WORDS.contains(word)
                && (placed == Written::Expression || (statement && *word == "parent"));
            Tier::Keyword.ranks(if receiver {
                scoped(cursor, offered)
            } else {
                offered
            })
        })
        .collect()
}

/// What accepting a type writes after its name — the module doc's *What
/// accepting a type writes after its name*.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    /// Nothing: the name is the whole of it.
    Nothing,
    /// `::`, and the list opened again.
    Scope,
    /// `()`, with the cursor inside where there is an argument to write.
    Arguments,
}

impl After {
    /// What follows a type offered at `placed`.
    fn of(placed: Written) -> Self {
        match placed {
            Written::Expression => Self::Scope,
            Written::Constructed => Self::Arguments,
            _ => Self::Nothing,
        }
    }
}

/// `items`, each writing what `after` says follows it.
///
/// After `new` this is a filter as well: a name `new` does not compile on is
/// not offered. An item's `detail` is the qualified name it was offered for,
/// which is what the two tables that answer are keyed on.
fn followed(cursor: &Cursor<'_>, after: After, items: Vec<CompletionItem>) -> Vec<CompletionItem> {
    match after {
        After::Nothing => items,
        After::Scope => items
            .into_iter()
            .map(|offered| {
                let receiver = matches!(
                    offered.kind,
                    Some(
                        CompletionItemKind::CLASS
                            | CompletionItemKind::INTERFACE
                            | CompletionItemKind::ENUM
                    )
                );
                if receiver {
                    scoped(cursor, offered)
                } else {
                    offered
                }
            })
            .collect(),
        After::Arguments => {
            let classes = Classes::of(cursor.symbols);
            items
                .into_iter()
                .filter_map(|offered| {
                    let takes = if offered.kind == Some(CompletionItemKind::KEYWORD) {
                        Takes::Arguments
                    } else {
                        classes.constructed(offered.detail.as_deref()?)?
                    };
                    Some(called(cursor, offered, takes))
                })
                .collect()
        }
    }
}

/// `offered`, writing `::` after its label and opening the list again.
fn scoped(cursor: &Cursor<'_>, offered: CompletionItem) -> CompletionItem {
    if cursor.after_the_name().starts_with("::") {
        return offered;
    }
    CompletionItem {
        insert_text: Some(format!("{}::", offered.label)),
        command: cursor.client.suggest.then(|| Command {
            title: "Suggest".to_owned(),
            command: Client::SUGGEST.to_owned(),
            arguments: None,
        }),
        ..offered
    }
}

/// `offered`, writing the parentheses of a `new` after its label.
fn called(cursor: &Cursor<'_>, offered: CompletionItem, takes: Takes) -> CompletionItem {
    if cursor.after_the_name().trim_start().starts_with('(') {
        return offered;
    }
    if takes == Takes::Nothing || !cursor.client.snippets {
        return CompletionItem {
            insert_text: Some(format!("{}()", offered.label)),
            ..offered
        };
    }
    // A snippet reads `\`, `$` and `}` as its own, and a qualified name is
    // written with the first of them.
    let label = offered.label.replace('\\', r"\\");
    CompletionItem {
        insert_text: Some(format!("{label}($0)")),
        insert_text_format: Some(InsertTextFormat::SNIPPET),
        command: cursor.client.parameter_hints.then(|| Command {
            title: "Parameter hints".to_owned(),
            command: Client::PARAMETER_HINTS.to_owned(),
            arguments: None,
        }),
        ..offered
    }
}

/// Whether a `new` has an argument to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Takes {
    /// No constructor anywhere above the class declares a parameter.
    Nothing,
    /// One does, or one is declared where the index cannot read it.
    Arguments,
}

/// Every type the index holds, by the name it declares.
struct Classes<'a>(FxHashMap<&'a str, &'a Declaration>);

impl<'a> Classes<'a> {
    /// The index's type table, keyed once for a list that asks about each.
    fn of(symbols: &'a SymbolIndex) -> Self {
        Self(
            symbols
                .types()
                .map(|declared| (declared.symbol.as_str(), declared))
                .collect(),
        )
    }

    /// What `new` on `symbol` takes, or `None` where it does not compile: an
    /// interface, an enum, an alias, an `abstract` class, and a `Core` class
    /// the registry names no constructor for.
    fn constructed(&self, symbol: &str) -> Option<Takes> {
        let Some(declared) = self.0.get(symbol) else {
            return registry::constructor_of(symbol).map(|constructor| {
                if constructor.params.is_empty() {
                    Takes::Nothing
                } else {
                    Takes::Arguments
                }
            });
        };
        let construction = declared.construction.filter(|class| !class.is_abstract)?;
        Some(match construction.parameters {
            Some(0) => Takes::Nothing,
            Some(_) => Takes::Arguments,
            None => self.inherited(declared, 0),
        })
    }

    /// What the constructor `declared` inherits takes. A class with nothing
    /// above it takes nothing, and a superclass the index does not hold is one
    /// whose constructor cannot be read.
    fn inherited(&self, declared: &Declaration, depth: usize) -> Takes {
        // A hierarchy with a cycle in it is a compile error this may still be
        // asked about, and no real one is this deep.
        const DEEPEST: usize = 32;
        let mut takes = Takes::Nothing;
        for above in &declared.supertypes {
            let Some(parent) = self.0.get(above.as_str()) else {
                takes = Takes::Arguments;
                continue;
            };
            let Some(class) = parent.construction else {
                continue;
            };
            return match class.parameters {
                Some(0) => Takes::Nothing,
                Some(_) => Takes::Arguments,
                None if depth < DEEPEST => self.inherited(parent, depth + 1),
                None => Takes::Arguments,
            };
        }
        takes
    }
}

/// One list of reserved words, as items a client can insert.
///
/// No detail: a keyword has neither a type nor a signature, and the column
/// `crate::render` writes it into is empty rather than filled with a category
/// the label already is.
fn words(offered: &[&str]) -> Vec<CompletionItem> {
    offered
        .iter()
        .map(|word| {
            Tier::Keyword.ranks(item(
                (*word).to_owned(),
                CompletionItemKind::KEYWORD,
                String::new(),
            ))
        })
        .collect()
}

/// Where an item of a bare position ranks among the others, best first.
///
/// A client orders a list by how well each label matches what was typed and
/// breaks a tie on `sortText`, so this decides the order of an empty prefix and
/// of every tie: in a class body the methods it may override, at the route
/// argument of a link the routed methods, then what
/// this body declared, then the types this file already reaches — imported, in
/// its own namespace, written somewhere in it — then the rest of `Core`, the
/// rest of the workspace, and last the reserved words. Every input is a table
/// an arm below already reads. A member list has no tiers: every row of one is
/// as likely as the next, and its order is its labels'.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tier {
    Expected,
    Override,
    Route,
    Variable,
    Imported,
    SameNamespace,
    Used,
    Core,
    Workspace,
    Keyword,
}

impl Tier {
    /// `item`, carrying this tier as the first character of its `sortText` and
    /// its own label after it.
    fn ranks(self, item: CompletionItem) -> CompletionItem {
        CompletionItem {
            sort_text: Some(format!("{}{}", self as u8, item.label)),
            ..item
        }
    }
}

/// The methods that carry a `#[Route]`, as the method references a link or
/// `Core\Router\Match::is` takes at its route argument.
///
/// The rows are the route table's, so a method is offered exactly where the
/// checker would resolve a link to it. Each method is one item however many
/// verbs it serves, its class written the shortest way that resolves at the
/// cursor ([`written_as`]), and its detail the verbs and the one path its
/// routes share.
fn routed_methods(cursor: &Cursor<'_>) -> Vec<CompletionItem> {
    let analysed = cursor.analysed;
    let short: FxHashMap<String, String> = imports_of(analysed)
        .iter()
        .map(|(name, target)| (target.to_string(), name.clone()))
        .collect();
    let here = namespace_at(analysed, cursor.offset);
    let mut methods: BTreeMap<&str, (Vec<String>, &str)> = BTreeMap::new();
    for row in analysed.exprs.routes().rows() {
        let (verbs, _) = methods
            .entry(row.handler.as_str())
            .or_insert_with(|| (Vec::new(), row.path.as_str()));
        verbs.push(row.verb.to_uppercase());
    }
    methods
        .into_iter()
        .filter_map(|(handler, (verbs, path))| {
            let (class, method) = handler.rsplit_once("::")?;
            let label = format!("{}::{method}", written_as(class, &here, &short));
            let detail = format!("{} {path}", verbs.join(" "));
            Some(Tier::Route.ranks(item(label, CompletionItemKind::METHOD, detail)))
        })
        .collect()
}

/// The cases of the enum the cursor's position expects, before every other
/// row ([`crate::expected`]): at a `match` arm or a literal's key only the
/// cases not written yet, and `null` at an arm of a `match` over `?E` that
/// has none. Each case is written the shortest way that resolves at the
/// cursor ([`written_as`]).
fn expected_cases(cursor: &Cursor<'_>) -> Vec<CompletionItem> {
    let Some(expected) = crate::expected::enum_at(cursor.analysed, cursor.path, cursor.offset)
    else {
        return Vec::new();
    };
    let short: FxHashMap<String, String> = imports_of(cursor.analysed)
        .iter()
        .map(|(name, target)| (target.to_string(), name.clone()))
        .collect();
    let here = namespace_at(cursor.analysed, cursor.offset);
    let prefix = written_as(&expected.enum_.to_string(), &here, &short);
    let mut items: Vec<CompletionItem> = members_of(cursor, &expected.enum_, Reach::Static)
        .into_iter()
        .filter(|row| {
            row.kind == Some(CompletionItemKind::ENUM_MEMBER)
                && !expected.written.contains(&row.label)
        })
        .map(|row| {
            Tier::Expected.ranks(CompletionItem {
                label: format!("{prefix}::{}", row.label),
                ..row
            })
        })
        .collect();
    if expected.nullable && !expected.written.contains("null") {
        items.push(Tier::Expected.ranks(item(
            "null".to_owned(),
            CompletionItemKind::KEYWORD,
            String::new(),
        )));
    }
    items
}

/// The variables the body the cursor is in declared, with the type each was
/// declared at.
///
/// Each item names the text it replaces — the `$` and as much of the name as
/// is written — because a lone `$` is no word to a client, and one left to
/// choose would insert the label after it and write `$$name`. After `::` the
/// `$` opens a static property, which is the access arm's and no local.
fn in_scope(cursor: &Cursor<'_>) -> Vec<CompletionItem> {
    let upto = cursor.upto();
    let name = name_run(upto);
    let stem = &upto[..upto.len() - name.len()];
    if stem.ends_with("::$") {
        return Vec::new();
    }
    let typed = name.len() + usize::from(stem.ends_with('$'));
    cursor
        .analysed
        .bodies_at(cursor.offset)
        .into_iter()
        .next()
        .unwrap_or_default()
        .iter()
        .map(|local| {
            let label = format!("${}", local.name);
            Tier::Variable.ranks(CompletionItem {
                // Only a name that starts with `$` is a variable being
                // written; a bare word keeps the client's own word range.
                text_edit: stem
                    .ends_with('$')
                    .then(|| cursor.replacing(typed, label.clone())),
                filter_text: Some(label.clone()),
                ..item(
                    label.clone(),
                    CompletionItemKind::VARIABLE,
                    cursor.analysed.interner.describe(local.ty),
                )
            })
        })
        .collect()
}

/// Every type a bare name at `offset` could be, spelled the way it may be
/// written there.
///
/// One rule and three spellings of it: the shortest name that **resolves at
/// this cursor**. An import in force answers with its own short name, a
/// declaration in the namespace in force with its last segment, and everything
/// else with the qualified name it is reached by. That is
/// `nvs_hir::resolve_ref`'s own order read backwards, so no name offered here
/// is one the resolver would refuse where it was offered — the same bar
/// [`position`]'s keyword lists meet.
///
/// The two tables are the ones the compiler already keeps: the entry
/// document's `use` declarations, and the workspace index's declaration side.
/// A name the index does not hold is not searched for anywhere else.
///
/// **A type no short name reaches is offered by its last segment, and
/// accepting it writes the `use` line too.** The item inserts the short name
/// and carries one more edit that adds `use Qualified\Name;` at
/// [`import_site`], so what is left in the buffer is a name that resolves —
/// the same bar, met by an edit. Its `filterText` is both
/// spellings, so `Str` and `Core\Str` both find it, and so do the initials a
/// client's own fuzzy match reads across the separator. Where the short name
/// is already taken in this file, where the file already writes the type by
/// its qualified name, or where there is nowhere to write the line, the item
/// is the qualified name and edits nothing else. After `use`
/// ([`Spelled::Qualified`]) every type is its qualified name, because that is
/// the only spelling a `use` declaration takes.
///
/// `nvs_stdlib::registry`'s classes and enums are in the list on the same
/// terms as the workspace's own: they are the two rosters [`under`] reads
/// after a separator, reached here before one is written.
fn in_reach(cursor: &Cursor<'_>, spelled: Spelled) -> Vec<CompletionItem> {
    let Cursor {
        analysed,
        symbols,
        offset,
        encoding,
        ..
    } = *cursor;
    let imports = imports_of(analysed);
    let short: FxHashMap<String, String> = imports
        .iter()
        .map(|(name, target)| (target.to_string(), name.clone()))
        .collect();
    let here = namespace_at(analysed, offset);
    let file = analysed.map.file(analysed.entry);
    let used: FxHashSet<&str> = file
        .path()
        .map(|path| symbols.occurrences_in(path))
        .unwrap_or_default()
        .iter()
        .map(|occurrence| occurrence.symbol.as_str())
        .collect();
    let candidates = every_type(symbols, Some(analysed));
    let taken = taken_among(&candidates, &imports, &here);
    let qualified = written_qualified(file);
    let site = crate::imports::entry_stmts(analysed)
        .and_then(|stmts| nvs_hir::import_site(stmts, file, offset));
    let mut found: BTreeMap<String, CompletionItem> = BTreeMap::new();
    // A `use` line is written outside every method, and a test file imports
    // its test-only types there, so the qualified list offers them all.
    let tests_only = |symbol: &str| {
        spelled != Spelled::Qualified
            && !cursor.in_tests
            && analysed.exprs.is_test_only_type(symbol)
    };
    for (symbol, kind, origin, loads) in candidates {
        if !loads || tests_only(&symbol) {
            continue;
        }
        let reached = written_as(&symbol, &here, &short);
        let tier = if short.contains_key(&symbol) {
            Tier::Imported
        } else if reached != symbol {
            Tier::SameNamespace
        } else if used.contains(symbol.as_str()) {
            Tier::Used
        } else {
            origin
        };
        let last = symbol.rsplit('\\').next().unwrap_or(&symbol).to_owned();
        let offered = if spelled == Spelled::Qualified {
            type_row(symbol.clone(), kind, symbol.clone())
        } else if reached != symbol || last == symbol {
            type_row(reached, kind, symbol.clone())
        } else if let Some(site) = site.as_ref().filter(|_| {
            spelled == Spelled::Shortest
                && !taken.contains(&last)
                && !qualified.contains(
                    symbol
                        .split_once("::")
                        .map_or(symbol.as_str(), |(owner, _)| owner),
                )
        }) {
            CompletionItem {
                filter_text: Some(format!("{last} {symbol}")),
                additional_text_edits: Some(vec![importing(file, *site, &symbol, encoding)]),
                ..type_row(last, kind, symbol.clone())
            }
        } else {
            CompletionItem {
                filter_text: Some(format!("{last} {symbol}")),
                ..type_row(symbol.clone(), kind, symbol.clone())
            }
        };
        found.entry(symbol).or_insert_with(|| tier.ranks(offered));
    }
    if spelled == Spelled::Qualified {
        return found.into_values().collect();
    }
    // An import whose target the index does not hold is still a name in force
    // — a `Core` class, or one in a file the current scope does not reach
    // (`rule:ide/check-scope-defaults-to-the-workspace`). What it declares is
    // read off the registry, which is the one table that can say.
    for (name, target) in &imports {
        let target = target.to_string();
        if tests_only(&target) {
            continue;
        }
        found.entry(target.clone()).or_insert_with(|| {
            let kind = if registry::core_enum(&target).is_some() {
                CompletionItemKind::ENUM
            } else {
                CompletionItemKind::CLASS
            };
            Tier::Imported.ranks(type_row(name.clone(), kind, target))
        });
    }
    found.into_values().collect()
}

/// Which spelling of a type [`in_reach`] offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spelled {
    /// The shortest one that resolves at the cursor, importing where it has to.
    Shortest,
    /// The qualified name and nothing else, which is what `use` takes.
    Qualified,
    /// The shortest one that resolves at the cursor with the imports the file
    /// already has, and the qualified name otherwise. A `@see` target is not
    /// a read of an import, so a `use` line added for one is reported unused.
    WithoutImport,
}

/// One type [`every_type`] lists: its qualified name, the kind an item shows,
/// the tier it ranks at when nothing nearer claims it, and whether the
/// cursor's program can load it ([`loadable`]).
type TypeRow = (String, CompletionItemKind, Tier, bool);

/// Every type the server holds, for a bare name to reach: the workspace
/// index's declarations, then the `Core` registry's classes and enums.
///
/// Each row says whether `from`'s program can load it. A `Core` type always
/// can, and with no `from` every type can. The rows a program cannot load stay
/// in the list, because [`taken_among`] reads the whole of it: a `use` line
/// must not take a short name that any type in the namespace in force has.
fn every_type(symbols: &SymbolIndex, from: Option<&Analysed>) -> Vec<TypeRow> {
    nvs_footprint::every_class();
    let core = registry::CLASSES
        .iter()
        .map(|class| (class.name.to_owned(), CompletionItemKind::CLASS))
        .chain(
            registry::ENUMS
                .iter()
                .map(|core| (core.name.to_owned(), CompletionItemKind::ENUM)),
        )
        .map(|(symbol, kind)| (symbol, kind, Tier::Core, true));
    let declared = symbols.types().filter_map(|declared| {
        let kind = namespace_kind(declared.kind)?;
        let offered = from.is_none_or(|analysed| loadable(analysed, declared));
        Some((declared.symbol.clone(), kind, Tier::Workspace, offered))
    });
    declared.chain(core).collect()
}

/// Whether the program `analysed` belongs to can load the workspace
/// declaration `declared`
/// (`rule:ide/a-bare-name-reaches-every-type-and-imports-the-one-accepted`).
///
/// It can when the program already loaded the name, or when the program's
/// `autoload` map lands the name on the file the index found it in
/// (`nvs_hir::AutoloadMap::loads_file`, a path comparison with no disk call).
/// A type declared inside a class is loaded with that class, so the class's
/// name is the one tested. A map with no ordinary entry loads nothing, and
/// then every declaration is loadable: that is a file no program loads, a new
/// class file no entry maps yet, or a program that only uses `require`.
///
/// - **Cost:** one prefix walk and one path comparison per indexed type, on a
///   list that already builds one item per type.
fn loadable(analysed: &Analysed, declared: &Declaration) -> bool {
    let map = &analysed.autoload;
    if map.loads_nothing() {
        return true;
    }
    let outer = declared
        .symbol
        .split_once("::")
        .map_or(declared.symbol.as_str(), |(class, _)| class);
    let name = QName::parse(outer);
    analysed.module.symbols.get(&name).is_some() || map.loads_file(&name, &declared.site.path)
}

/// The short names already spoken for at a cursor whose namespace is `here`
/// and whose file's imports are `imports`: every import's own name, and the
/// last segment of every type declared in `here` itself. A `use` line may
/// import under a short name only where nothing here already answers to it —
/// the same test whether the line comes from an accepted item or from a paste
/// (`crate::imports`).
pub(crate) fn taken_short_names(
    symbols: &SymbolIndex,
    imports: &FxHashMap<String, QName>,
    here: &[String],
) -> FxHashSet<String> {
    taken_among(&every_type(symbols, None), imports, here)
}

/// [`taken_short_names`] over the types [`every_type`] already listed, so a
/// completion that lists them for its items lists them once. A type the
/// cursor's program cannot load still takes its short name.
fn taken_among(
    types: &[TypeRow],
    imports: &FxHashMap<String, QName>,
    here: &[String],
) -> FxHashSet<String> {
    let mut taken: FxHashSet<String> = imports.keys().cloned().collect();
    taken.extend(types.iter().filter_map(|(symbol, _, _, _)| {
        let segments = QName::parse(symbol).segments().to_vec();
        (segments.len() == here.len() + 1 && segments.starts_with(here))
            .then(|| segments[here.len()].clone())
    }));
    taken
}

/// Every qualified name `file` writes, without a leading `\`:
/// `\Core\Arr::map(…)` gives `Core\Arr`. A type this file already writes this
/// way is offered the same way, and so is a type declared inside it, such as
/// `Core\Arr::Order`. No `use` line is added for either.
///
/// It is read off the buffer's tokens, because the workspace index records no
/// use of a `Core` class and is only as new as its last build.
///
/// - **Memory:** one lexing of the document and one string per qualified name
///   written, built and dropped with the answer.
fn written_qualified(file: &SourceFile) -> FxHashSet<String> {
    fn is_name(token: &Token, file: &SourceFile) -> bool {
        token.kind == TokenKind::Ident
            || (matches!(token.kind, TokenKind::Keyword(_))
                && text_of(file, token.span).chars().all(is_name_char))
    }
    fn is_name_char(ch: char) -> bool {
        ch.is_alphanumeric() || ch == '_'
    }
    let tokens = tokenize(file, &mut Diagnostics::new());
    let mut found = FxHashSet::default();
    let mut index = 0;
    while index < tokens.len() {
        let mut at = index;
        if tokens[at].kind == TokenKind::Backslash {
            at += 1;
        }
        let mut run = String::new();
        let mut segments = 0;
        while at < tokens.len() && is_name(&tokens[at], file) {
            if segments > 0 {
                run.push('\\');
            }
            run.push_str(text_of(file, tokens[at].span));
            segments += 1;
            let separated =
                tokens.get(at + 1).map(|token| token.kind) == Some(TokenKind::Backslash);
            if !separated {
                at += 1;
                break;
            }
            at += 2;
        }
        if segments >= 2 {
            found.insert(run);
        }
        index = at.max(index + 1);
    }
    found
}

/// The edit that imports `symbol` at `site` in `file`, which is
/// `nvs_hir::import_site`'s line at the range an editor applies it to.
fn importing(
    file: &SourceFile,
    site: nvs_hir::ImportSite,
    symbol: &str,
    encoding: PositionEncoding,
) -> TextEdit {
    TextEdit {
        range: range_at(file, site.span(file.id()), encoding),
        new_text: site.use_line(&QName::parse(symbol)),
    }
}

/// How `symbol` is written at a cursor whose namespace is `here` and whose
/// imports are `short`, keyed the way they are looked up — target to the name
/// it was imported under.
pub(crate) fn written_as(
    symbol: &str,
    here: &[String],
    short: &FxHashMap<String, String>,
) -> String {
    if let Some(name) = short.get(symbol) {
        return name.clone();
    }
    let segments = QName::parse(symbol).segments().to_vec();
    if segments.len() == here.len() + 1 && segments.starts_with(here) {
        return segments[here.len()].clone();
    }
    symbol.to_owned()
}

/// The class the value at `span` holds.
///
/// Behind `?->` (`nullsafe`), a value of type `?Box` holds a `Box`: `null` is
/// taken out of its type, because a nullable receiver is what `?->` is written
/// on. Behind `->` it is not, because `->` on a nullable value does not
/// compile, and a list offered there would insert a call that does not either.
fn held_class(analysed: &Analysed, span: Span, offset: BytePos, nullsafe: bool) -> Option<QName> {
    let mut ty = receiver_ty(analysed, span, offset)?;
    if nullsafe {
        ty = without_null(&analysed.interner, ty)?;
    }
    match analysed.interner.get(ty) {
        Ty::Class(class, _) => Some(class.clone()),
        _ => None,
    }
}

/// The class the `::` access at `access` names, whose name is written at
/// `receiver`.
///
/// The two answers the module doc's *Where a class name's meaning comes from*
/// weighs, in that order: what the checker recorded for the whole access, and
/// failing that the written name put through the resolver's own lookup.
fn named_class(analysed: &Analysed, access: IndexNode, receiver: Span) -> Option<QName> {
    if let Some(class) = analysed.exprs.lookup(access.span).and_then(resolved_class) {
        return Some(class.clone());
    }
    let text = analysed
        .map
        .file(analysed.entry)
        .text()
        .get(receiver.range())?;
    class_word(analysed, text, receiver.start)
        .or_else(|| owned_named(analysed, text, receiver.start))
        .or_else(|| resolved_name(analysed, text, receiver.start))
}

/// The enum a class body declares that `text`, written at `at`, names:
/// `Owner::Name` from anywhere, or a bare `Name` inside its owner
/// (`rule:enums/class-scoped-enum`).
fn owned_named(analysed: &Analysed, text: &str, at: BytePos) -> Option<QName> {
    let symbols = &analysed.module.symbols;
    match text.rsplit_once("::") {
        Some((owner, name)) => {
            let owner =
                class_word(analysed, owner, at).or_else(|| resolved_name(analysed, owner, at))?;
            nvs_hir::owned_enum(&owner, name, symbols)
        }
        None => nvs_hir::owned_enum_in_scope(text, class_at(analysed, at).as_ref(), symbols),
    }
}

/// The class `word` names where it is one of [`CLASS_WORDS`] written at `at`:
/// the class around it, or for `parent` the one that class extends.
fn class_word(analysed: &Analysed, word: &str, at: BytePos) -> Option<QName> {
    if !CLASS_WORDS.contains(&word) {
        return None;
    }
    let path = analysed.index.at(at);
    let around = path
        .nodes()
        .iter()
        .find(|node| TYPES.contains(&node.kind))?
        .span;
    let own = analysed
        .module
        .symbols
        .iter()
        .find(|symbol| {
            let name = symbol.decl_span;
            name.file == around.file && around.start <= name.start && name.end <= around.end
        })?
        .qname
        .clone();
    if word != "parent" {
        return Some(own);
    }
    let (stmt, file) = declared_type(analysed, &own)?;
    let (extends, _) = supertype_names(stmt);
    let base = extends.first()?;
    resolved_name(analysed, text_of(file, *base), base.start)
}

/// The owner an `Owner::` written immediately before `offset` names, where the
/// cursor stands in no access the parser built a node for, and the byte its
/// name starts at.
///
/// The module doc's *What a `::` in type position offers* is the reasoning:
/// the name is read off the source, and the tree is asked only whether the
/// cursor is writing a program. A cursor inside **no** node is still writing
/// one — a half-written type in a parameter list is a region the parser may
/// have given up on entirely — so what is refused here is a node whose text is
/// not code, and not the absence of one.
fn owner_written(analysed: &Analysed, offset: BytePos) -> Option<(QName, BytePos)> {
    let before = offset.checked_sub(1)?;
    if analysed
        .index
        .at(before)
        .innermost()
        .is_some_and(|node| NOT_CODE.contains(&node.kind))
    {
        return None;
    }
    let upto = analysed
        .map
        .file(analysed.entry)
        .text()
        .get(..offset as usize)?;
    let stem = upto
        .get(..upto.len() - name_run(upto).len())?
        .strip_suffix("::")?;
    let owner = name_run(stem);
    let at = BytePos::try_from(stem.len() - owner.len()).ok()?;
    // `Order::Status::` names the enum `Order` declares, keyed as the checker
    // keys it (`rule:enums/class-scoped-enum`).
    if let Some(outer_stem) = stem[..stem.len() - owner.len()].strip_suffix("::") {
        let outer = name_run(outer_stem);
        let outer_at = BytePos::try_from(outer_stem.len() - outer.len()).ok()?;
        let class = class_word(analysed, outer, outer_at)
            .or_else(|| resolved_name(analysed, outer, outer_at));
        return class.map(|class| (QName::member(&class, owner), outer_at));
    }
    class_word(analysed, owner, at)
        .or_else(|| resolved_name(analysed, owner, at))
        .map(|class| (class, at))
}

/// Every name of `owner` that may be written after `Owner::` in type position:
/// the `type` aliases it declares, its enum cases and its class constants.
///
/// The same three rosters [`members_of`] chooses between, asked for the half of
/// each that stands in a type. A `Core` class contributes its type aliases and
/// its constants, and a `Core` enum its cases.
fn type_members_of(cursor: &Cursor<'_>, owner: &QName) -> Vec<CompletionItem> {
    let name = owner.to_string();
    if let Some(core) = registry::class(&name) {
        registry::aliases_of(core.name)
            .map(|alias| {
                valued_row(
                    core.name,
                    alias.short_name().to_owned(),
                    CompletionItemKind::TYPE_PARAMETER,
                    None,
                    Some(alias.ty.spelled()),
                )
            })
            .chain(
                core.constants
                    .iter()
                    .map(|constant| core_constant(core, constant)),
            )
            .collect()
    } else if let Some(core) = registry::core_enum(&name) {
        core_cases(core, Reach::Static)
    } else {
        declared_type_members(cursor, owner)
    }
}

/// Every name a user-declared body writes that may stand after `Owner::` in a
/// type, as it wrote them.
///
/// The constant arm is [`declared_member`]'s own, so a constant offered here
/// and the same constant offered after `::` in an expression are one row
/// spelled once.
fn declared_type_members(cursor: &Cursor<'_>, owner: &QName) -> Vec<CompletionItem> {
    let Some((stmt, file)) = declared_type(cursor.analysed, owner) else {
        return owned_cases(cursor, owner, Reach::Static);
    };
    let (members, cases): (&[ClassMember], &[EnumCase]) = match &stmt.kind {
        StmtKind::ClassDecl(decl) => (&decl.members, &[]),
        StmtKind::InterfaceDecl(decl) => (&decl.members, &[]),
        StmtKind::EnumDecl(decl) => (&decl.members, &decl.cases),
        _ => return Vec::new(),
    };
    let owner = owner.to_string();
    members
        .iter()
        .filter_map(|member| match &member.kind {
            ClassMemberKind::TypeAlias(alias) => Some(typed_row(
                &owner,
                text_of(file, alias.name.span).to_owned(),
                CompletionItemKind::TYPE_PARAMETER,
                text_of(file, alias.ty.span).to_owned(),
            )),
            ClassMemberKind::Const(_) | ClassMemberKind::Enum(_) => {
                declared_member(cursor, file, &owner, member, Reach::Static)
            }
            _ => None,
        })
        .chain(cases.iter().map(|case| enum_case(file, &owner, case)))
        .collect()
}

/// The class one recorded `::` access resolved against.
///
/// A call answers the class that *declares* the member, which is
/// `nvs_types::ResolvedCall::class` and what [`crate::definition`] jumps to as
/// well: an inherited member is written on the receiver's class and declared on
/// another, and the declaration is the one this module can read members off.
fn resolved_class(info: &ExprInfo) -> Option<&QName> {
    Some(match info {
        ExprInfo::EnumCase { enum_, .. } => enum_,
        ExprInfo::Call(call) | ExprInfo::ClassRefCall(call) => &call.class,
        ExprInfo::StaticProperty { class, .. } => class,
        _ => return None,
    })
}

/// The type the receiver at `span` holds.
///
/// The recorded entry first, because a receiver that is itself a call, a `new`
/// or a property access carries its own type and is the same answer wherever it
/// was written. A plain variable read carries none, and that is what the local
/// scopes below are for.
pub(crate) fn receiver_ty(analysed: &Analysed, span: Span, offset: BytePos) -> Option<TypeId> {
    if let Some(ty) = analysed.exprs.lookup(span).and_then(recorded_ty) {
        return Some(ty);
    }
    analysed.local_ty(span, offset)
}

/// The type one recorded expression answers with.
///
/// [`crate::hover`] reads the same entries for the type it shows, and the two
/// lists differ by the call: hovering a call shows what the *member* is, while
/// standing on its result and writing `->` asks what it returned.
fn recorded_ty(info: &ExprInfo) -> Option<TypeId> {
    Some(match info {
        ExprInfo::New { ty, .. } => *ty,
        ExprInfo::Property { ty, .. }
        | ExprInfo::StaticProperty { ty, .. }
        | ExprInfo::HookedProperty { ty, .. } => *ty,
        ExprInfo::Index { elem_ty, .. } => *elem_ty,
        ExprInfo::NarrowedRead { to } => *to,
        ExprInfo::Call(call) | ExprInfo::ClassRefCall(call) => call.return_ty,
        _ => return None,
    })
}

/// Every member of a user-declared type that `reach` reaches from the cursor:
/// the ones the type writes, then the ones each class and interface above it
/// writes, as each wrote them.
///
/// The types above it are `nvs_hir::ClassGraph`'s `extends` and `implements`
/// edges, the graph the checker resolves an inherited member through. A member
/// a nearer type also writes is offered once, as the nearer type wrote it, so
/// an override hides what it overrides. Each member is offered only where
/// `nvs_types::signatures::is_visible_from` says the class the cursor is
/// written in may reach it, which is the test the checker refuses an access
/// with. A `Core` type above it offers its registry rows, all of which are
/// public.
fn declared_members(cursor: &Cursor<'_>, class: &QName, reach: Reach) -> Vec<CompletionItem> {
    let Some((stmt, file)) = declared_type(cursor.analysed, class) else {
        return owned_cases(cursor, class, reach);
    };
    if let StmtKind::EnumDecl(decl) = &stmt.kind {
        return enum_cases(cursor, class, file, &decl.cases, reach);
    }
    let accessing = class_at(cursor.analysed, cursor.offset);
    let mut offered: Vec<CompletionItem> = Vec::new();
    for above in lineage(cursor.analysed, class) {
        let items = match registry::class(&above.to_string()) {
            Some(core) => core_members(cursor, core, reach),
            None => own_members(cursor, &above, accessing.as_ref(), reach),
        };
        for item in items {
            let shadowed = offered
                .iter()
                .any(|seen| seen.label == item.label && seen.kind == item.kind);
            if !shadowed {
                offered.push(item);
            }
        }
    }
    offered
}

/// `class` and every type above it, nearest first and each once: a breadth-first
/// walk of `nvs_hir::ClassGraph`'s `extends` and then `implements` edges.
///
/// The `seen` set is what ends the walk over a cycle, which the checker has
/// already reported.
pub(crate) fn lineage(analysed: &Analysed, class: &QName) -> Vec<QName> {
    let graph = &analysed.module.graph;
    let mut order = vec![class.clone()];
    let mut seen: FxHashSet<QName> = FxHashSet::default();
    seen.insert(class.clone());
    let mut next = 0;
    while let Some(current) = order.get(next).cloned() {
        next += 1;
        let Some(links) = graph.get(&current) else {
            continue;
        };
        for parent in links.extends.iter().chain(links.implements.iter()) {
            if seen.insert(parent.clone()) {
                order.push(parent.clone());
            }
        }
    }
    order
}

/// The members `class`'s own body writes that `reach` reaches and that code
/// written inside `accessing` may see, as it wrote them.
fn own_members(
    cursor: &Cursor<'_>,
    class: &QName,
    accessing: Option<&QName>,
    reach: Reach,
) -> Vec<CompletionItem> {
    let Some((stmt, file)) = declared_type(cursor.analysed, class) else {
        return Vec::new();
    };
    let owner = class.to_string();
    let members: &[ClassMember] = match &stmt.kind {
        StmtKind::ClassDecl(decl) => &decl.members,
        StmtKind::InterfaceDecl(decl) => &decl.members,
        // An enum is never above a class, and a type alias has a body of no
        // members.
        _ => return Vec::new(),
    };
    let graph = &cursor.analysed.module.graph;
    members
        .iter()
        .filter(|member| {
            nvs_types::signatures::is_visible_from(
                visibility_of_member(member),
                class,
                accessing,
                graph,
            )
        })
        .filter(|member| !hidden(cursor, class, member_of(file, member).as_ref()))
        .filter_map(|member| {
            let item = declared_member(cursor, file, &owner, member, reach)?;
            Some(match member_of(file, member) {
                Some(key) => tagged(cursor, class, key, item),
                None => item,
            })
        })
        .collect()
}

/// The key a deprecation of `member` is looked up by, and `None` for a member
/// that carries none: an owned enum or attribute.
fn member_of(file: &SourceFile, member: &ClassMember) -> Option<Member> {
    Some(match &member.kind {
        ClassMemberKind::Method(method) => Member::Method(text_of(file, method.name).to_owned()),
        ClassMemberKind::Property(property) => Member::Property(
            text_of(file, property.name)
                .trim_start_matches('$')
                .to_owned(),
        ),
        ClassMemberKind::Const(constant) => Member::Const(text_of(file, constant.name).to_owned()),
        _ => return None,
    })
}

/// The visibility a member's modifiers write, which is `public` where they
/// write none. An owned enum has no modifiers and is public.
fn visibility_of_member(member: &ClassMember) -> Visibility {
    match &member.kind {
        ClassMemberKind::Method(method) => visibility_of(&method.modifiers),
        ClassMemberKind::Property(property) => visibility_of(&property.modifiers),
        ClassMemberKind::Const(constant) => visibility_of(&constant.modifiers),
        _ => Visibility::Public,
    }
}

/// The cases of the enum a class body declares under the key `class`, and
/// nothing for a key no body declares (`rule:enums/class-scoped-enum`).
fn owned_cases(cursor: &Cursor<'_>, class: &QName, reach: Reach) -> Vec<CompletionItem> {
    let Some((_, decl)) = owned_enum_decl(cursor.analysed, class) else {
        return Vec::new();
    };
    let file = cursor.analysed.map.file(decl.name.span.file);
    enum_cases(cursor, class, file, &decl.cases, reach)
}

/// The rows an enum's name offers after `::`.
///
/// An enum declares its cases and nothing else
/// (`rule:enums/no-class-machinery`), and a case is reached off the enum's own
/// name, so one of its values reaches nothing at all.
fn enum_cases(
    cursor: &Cursor<'_>,
    class: &QName,
    file: &SourceFile,
    cases: &[EnumCase],
    reach: Reach,
) -> Vec<CompletionItem> {
    if reach == Reach::Instance || hidden(cursor, class, None) {
        return Vec::new();
    }
    let owner = class.to_string();
    cases
        .iter()
        .map(|case| {
            let name = text_of(file, case.name.span).to_owned();
            tagged(
                cursor,
                class,
                Member::Case(name),
                enum_case(file, &owner, case),
            )
        })
        .collect()
}

/// `item` with the `Deprecated` tag when `member` of `class` carries
/// `#[Core\Deprecated]`, which an editor draws as a line through the label
/// (`rule:attributes/a-deprecation-names-its-replacement-as-code`).
///
/// The analysis's own [`Notices`](nvs_types::deprecated::Notices) are asked,
/// so an item is tagged exactly where a use of it warns `W1003`.
///
/// A member a `[[restrict]]` entry does not allow at the cursor sorts after
/// every other item, and its `detail` says where it is allowed instead
/// ([`restricted_here`]). It is not tagged deprecated, because it is not.
fn tagged(
    cursor: &Cursor<'_>,
    class: &QName,
    member: Member,
    mut item: CompletionItem,
) -> CompletionItem {
    let analysed = cursor.analysed;
    if let Some(reason) = restricted_here(cursor, class, &member) {
        item.sort_text = Some(format!("{LAST}{}", item.label));
        item.detail = Some(reason);
    }
    if analysed.deprecated.contains_key(&(class.clone(), member)) {
        item.tags = Some(vec![CompletionItemTag::DEPRECATED]);
    }
    item
}

/// Whether `member` of `class`, or `class` itself where `member` is `None`, is
/// left out of a list at the cursor
/// (`rule:testing/a-test-only-declaration-is-test-code`). It is outside test
/// code, and the class is test-only or the member is a method that is test
/// code. A use of either there does not compile, so it is not offered at all.
/// A `[[restrict]]`-blocked member sorts last instead ([`tagged`]), because
/// its reason is worth reading.
///
/// Cost: nothing inside test code, and one or two set lookups per member
/// otherwise.
fn hidden(cursor: &Cursor<'_>, class: &QName, member: Option<&Member>) -> bool {
    if cursor.in_tests {
        return false;
    }
    let exprs = &cursor.analysed.exprs;
    let owner = class.to_string();
    exprs.is_test_only_type(&owner)
        || matches!(member, Some(Member::Method(name))
            if exprs.is_test_code(&format!("{owner}::{name}")))
}

/// Whether `offset` in the entry document is inside test code
/// (`rule:testing/tests-never-reach-a-build`): inside a test-only class,
/// interface, enum or `extend` block, or inside a method that is test code,
/// its attributes and signature included. An anonymous function is part of
/// the method that writes it, so it is test code with that method.
///
/// The method around the cursor is read here, unlike in [`restricted_here`],
/// because whether a test-only item compiles depends on it alone.
fn test_code_at(analysed: &Analysed, offset: BytePos) -> bool {
    let Some(class) = block_around(analysed, offset).or_else(|| class_at(analysed, offset)) else {
        return false;
    };
    let owner = class.to_string();
    if analysed.exprs.is_test_only_type(&owner) {
        return true;
    }
    let Some((stmt, file)) = declared_type(analysed, &class) else {
        return false;
    };
    let members: &[ClassMember] = match &stmt.kind {
        StmtKind::ClassDecl(decl) => &decl.members,
        StmtKind::InterfaceDecl(decl) => &decl.members,
        StmtKind::ExtendDecl(decl) => &decl.members,
        _ => return false,
    };
    members.iter().any(|member| match &member.kind {
        ClassMemberKind::Method(method) => {
            member.span.start <= offset
                && offset < member.span.end
                && analysed
                    .exprs
                    .is_test_code(&format!("{owner}::{}", text_of(file, method.name)))
        }
        _ => false,
    })
}

/// The first character of the `sortText` of an item that sorts after every
/// other: `~` is after every digit and letter another item's starts with.
pub(crate) const LAST: char = '~';

/// Why `member` of `class` may not be used at the cursor, or `None` when every
/// `[[restrict]]` entry on it allows the cursor's place
/// (`rule:packaging/a-restriction-limits-where-a-declaration-is-used`).
///
/// The place is the namespace and the class around the cursor. The method
/// around it is not read, so an entry that allows only one method is not
/// matched here. The entry document is in no package, as the checker places
/// it. Cost: nothing for a program with no entry, and one pass over the
/// entries per offered member otherwise.
fn restricted_here(cursor: &Cursor<'_>, class: &QName, member: &Member) -> Option<String> {
    let analysed = cursor.analysed;
    if analysed.restrictions.is_empty() {
        return None;
    }
    let name = match member {
        Member::Type | Member::Param(..) => None,
        Member::Method(name)
        | Member::Property(name)
        | Member::Const(name)
        | Member::Case(name) => Some(name.as_str()),
    };
    let namespace = namespace_at(analysed, cursor.offset).join("\\");
    let around = class_at(analysed, cursor.offset).map(|class| class.to_string());
    let site = nvs_types::restrict::Site {
        namespace: &namespace,
        class: around.as_deref(),
        method: None,
        package: None,
        graph: &analysed.module.graph,
    };
    let refused: Vec<String> = nvs_types::restrict::entries_on(&analysed.restrictions, class, name)
        .into_iter()
        .filter(|entry| !nvs_types::restrict::allows_at(entry, &site))
        .map(nvs_types::restrict::allowed_text)
        .collect();
    (!refused.is_empty()).then(|| format!("You cannot use this here. {}", refused.join(" ")))
}

/// One declared member, or `None` for one this access does not reach.
///
/// `static` is what the two halves are told apart by, on a method and a
/// property alike, so no member is offered twice — `rule:core-api/shape-rules`
/// R20's "no operation is reachable two ways" is the shape a user class follows
/// too. A class constant is written after `::` and nowhere else.
fn declared_member(
    cursor: &Cursor<'_>,
    file: &SourceFile,
    owner: &str,
    member: &ClassMember,
    reach: Reach,
) -> Option<CompletionItem> {
    let statics = reach == Reach::Static;
    match &member.kind {
        ClassMemberKind::Method(method)
            if method.modifiers.contains(&Modifier::Static) == statics =>
        {
            let (params, returns) = signature(file, method);
            let takes = if method.params.is_empty() {
                Takes::Nothing
            } else {
                Takes::Arguments
            };
            Some(called(
                cursor,
                method_row(
                    owner,
                    text_of(file, method.name).to_owned(),
                    params,
                    returns,
                ),
                takes,
            ))
        }
        // A statement written in a class body, such as `return 0;`, parses as
        // a property with no name, and a row with an empty label inserts
        // nothing.
        ClassMemberKind::Property(property)
            if property.modifiers.contains(&Modifier::Static) == statics
                && text_of(file, property.name).len() > 1 =>
        {
            Some(typed_row(
                owner,
                property_label(file, property, reach),
                CompletionItemKind::PROPERTY,
                text_of(file, property.ty.span).to_owned(),
            ))
        }
        ClassMemberKind::Const(constant) if statics => Some(valued_row(
            owner,
            text_of(file, constant.name).to_owned(),
            CompletionItemKind::CONSTANT,
            Some(text_of(file, constant.value.span).to_owned()),
            constant
                .ty
                .as_ref()
                .map(|ty| text_of(file, ty.span).to_owned()),
        )),
        // An owned enum is reached after `Owner::`, in a type and in front of
        // its own `::` in a value (`rule:enums/class-scoped-enum`).
        ClassMemberKind::Enum(decl) if statics => {
            let name = text_of(file, decl.name.span).to_owned();
            let symbol = format!("{owner}::{name}");
            Some(named_type(name, CompletionItemKind::ENUM, symbol))
        }
        _ => None,
    }
}

/// A property's label, which carries its sigil after `::` and not after `->`.
///
/// The label is what the client replaces the word being completed with, and the
/// two operators are followed by different text: `$user->name` writes no sigil
/// and `User::$count` writes one.
fn property_label(file: &SourceFile, property: &PropertyMember, reach: Reach) -> String {
    let written = text_of(file, property.name);
    match reach {
        Reach::Static => written.to_owned(),
        Reach::Instance => written.trim_start_matches('$').to_owned(),
    }
}

/// One enum case, with the value its declaration wrote.
///
/// A case written without one takes the previous case's plus one
/// (`rule:enums/declaration`), and that arithmetic is `nvs_types::enums`' — this
/// module spells declarations rather than computing them, so an unwritten value
/// contributes no detail rather than a re-derived one.
fn enum_case(file: &SourceFile, owner: &str, case: &EnumCase) -> CompletionItem {
    valued_row(
        owner,
        text_of(file, case.name.span).to_owned(),
        CompletionItemKind::ENUM_MEMBER,
        case.value
            .as_ref()
            .map(|value| text_of(file, value.span).to_owned()),
        None,
    )
}

/// One method's parameter list and its return type, as its declaration writes
/// them — `(string $name)` and `string`, the second `None` where the
/// declaration wrote none.
///
/// The name is not repeated: it is the label the parameters are written after.
/// A parameter whose type was left unwritten contributes its name alone, which
/// is a declaration the checker has already reported on.
fn signature(file: &SourceFile, method: &MethodMember) -> (String, Option<String>) {
    let params: Vec<String> = method
        .params
        .iter()
        .map(|param| {
            let name = text_of(file, param.name);
            let dots = if param.variadic { "..." } else { "" };
            let covariant = if param.covariant { "covariant " } else { "" };
            match &param.ty {
                Some(ty) => format!("{covariant}{} {dots}{name}", text_of(file, ty.span)),
                None => format!("{dots}{name}"),
            }
        })
        .collect();
    (
        format!("({})", params.join(", ")),
        method
            .return_type
            .as_ref()
            .map(|ty| text_of(file, ty.span).to_owned()),
    )
}

/// One `Core` member, spelled from its registry row and written as a call.
fn core_member(cursor: &Cursor<'_>, core: &CoreClass, method: &CoreMethod) -> CompletionItem {
    let (params, returns) = core_parts(method);
    let takes = if method.positional().is_empty() && method.options().is_none() {
        Takes::Nothing
    } else {
        Takes::Arguments
    };
    called(
        cursor,
        method_row(core.name, method.name.to_owned(), params, Some(returns)),
        takes,
    )
}

/// A `Core` member's parameter list and its return type, spelled apart —
/// `(string $s)` and `int` — for the row that writes them in two places.
fn core_parts(method: &CoreMethod) -> (String, String) {
    let mut params: Vec<String> = method
        .positional()
        .iter()
        .enumerate()
        .map(|(index, ty)| {
            let name = method.names.get(index).copied().unwrap_or_default();
            match ty {
                registry::CoreTy::Variadic(elem) => format!("{} ...${name}", elem.spelled()),
                _ => format!("{} ${name}", ty.spelled()),
            }
        })
        .collect();
    // The trailing bag is written as the shape a caller passes rather than as
    // an argument, which is `rule:core-api/reference-card`'s own distinction
    // between a parameter and an option.
    if let Some(options) = method.options() {
        params.push(registry::CoreTy::Options(options).spelled());
    }
    (
        format!("({})", params.join(", ")),
        method.return_ty.spelled(),
    )
}

/// Every member of a `Core` class that `reach` reaches, spelled from its
/// registry rows.
fn core_members(cursor: &Cursor<'_>, core: &CoreClass, reach: Reach) -> Vec<CompletionItem> {
    match reach {
        Reach::Instance => core
            .instance
            .iter()
            .map(|method| core_member(cursor, core, method))
            .collect(),
        Reach::Static => core
            .methods
            .iter()
            .map(|method| core_member(cursor, core, method))
            .chain(
                core.constants
                    .iter()
                    .map(|constant| core_constant(core, constant)),
            )
            .collect(),
    }
}

/// One `Core` class constant, spelled from its registry row.
///
/// Its declared type and not its value: `nvs_stdlib::registry::CoreConst::value`
/// is an object for the rows that carry one, allocated at the use site, so a
/// value column would print an implementation detail beside a literal.
fn core_constant(core: &CoreClass, constant: &CoreConst) -> CompletionItem {
    valued_row(
        core.name,
        constant.name.to_owned(),
        CompletionItemKind::CONSTANT,
        None,
        Some(constant.ty.spelled()),
    )
}

/// Every case a `Core`-owned enum declares, with the constant value the roster
/// states.
///
/// A second roster beside the classes, exactly as `nvs_stdlib::registry::ENUMS`
/// is one beside `CLASSES`: an enum is not a class, and its cases are reached
/// off its name and nowhere else.
fn core_cases(core: &CoreEnum, reach: Reach) -> Vec<CompletionItem> {
    match reach {
        Reach::Instance => Vec::new(),
        Reach::Static => core
            .cases
            .iter()
            .map(|(name, value)| {
                valued_row(
                    core.name,
                    (*name).to_owned(),
                    CompletionItemKind::ENUM_MEMBER,
                    Some(value.to_string()),
                    None,
                )
            })
            .collect(),
    }
}

/// One offered name, with the fields `crate::render` freezes beside it.
///
/// Nothing else is set here. `insert_text` would be the label again, and a
/// `text_edit` is a range this server has no reason to narrow: what the client
/// replaces is the word it is already completing. [`followed`] is where a
/// type's item learns what is written after its name, and the four row shapes
/// below are where a name learns what a client shows beside it.
fn item(label: String, kind: CompletionItemKind, detail: String) -> CompletionItem {
    CompletionItem {
        label,
        kind: Some(kind),
        detail: Some(detail),
        ..CompletionItem::default()
    }
}

/// A type's row where the label already says where it is: the qualified name
/// as the detail, which [`followed`] reads back to find a constructor, and the
/// key `crate::card` resolves its description by.
fn named_type(label: String, kind: CompletionItemKind, symbol: String) -> CompletionItem {
    CompletionItem {
        data: Some(json!({ "type": symbol })),
        ..item(label, kind, symbol)
    }
}

/// A type's row offered by a shorter spelling than its qualified name: the
/// namespace it is declared in is written directly after the label, in
/// brackets and dimmed, the way an editor shows a name's origin without a
/// second column. A label that is the qualified name already says so and
/// gets nothing after it.
fn type_row(label: String, kind: CompletionItemKind, symbol: String) -> CompletionItem {
    let namespace = (label != symbol)
        .then(|| symbol.rsplit_once('\\'))
        .flatten()
        .map(|(namespace, _)| format!(" [{namespace}]"));
    CompletionItem {
        label_details: namespace.map(|detail| CompletionItemLabelDetails {
            detail: Some(detail),
            description: None,
        }),
        ..named_type(label, kind, symbol)
    }
}

/// A method's row: its parameters written directly after the name, its return
/// type at the right, and the qualified signature as the detail a client
/// heads the member's card with.
fn method_row(
    owner: &str,
    name: String,
    params: String,
    returns: Option<String>,
) -> CompletionItem {
    let detail = match &returns {
        Some(ty) => format!("{owner}::{name}{params}: {ty}"),
        None => format!("{owner}::{name}{params}"),
    };
    CompletionItem {
        label_details: Some(CompletionItemLabelDetails {
            detail: Some(params),
            description: returns,
        }),
        data: Some(member_key(owner, &name)),
        ..item(name, CompletionItemKind::METHOD, detail)
    }
}

/// A property's or a type alias's row: the name, with its type at the right.
fn typed_row(owner: &str, label: String, kind: CompletionItemKind, ty: String) -> CompletionItem {
    CompletionItem {
        label_details: Some(CompletionItemLabelDetails {
            detail: None,
            description: Some(ty.clone()),
        }),
        data: Some(member_key(owner, label.trim_start_matches('$'))),
        ..item(label, kind, ty)
    }
}

/// A constant's or an enum case's row: `NAME = value` where the value is
/// written, its type at the right where one is declared, and whichever of the
/// two the declaration wrote as the detail.
fn valued_row(
    owner: &str,
    name: String,
    kind: CompletionItemKind,
    value: Option<String>,
    ty: Option<String>,
) -> CompletionItem {
    let detail = ty.clone().or_else(|| value.clone()).unwrap_or_default();
    CompletionItem {
        label_details: Some(CompletionItemLabelDetails {
            detail: value.map(|value| format!(" = {value}")),
            description: ty,
        }),
        data: Some(member_key(owner, &name)),
        ..item(name, kind, detail)
    }
}

/// The key `crate::card` resolves a member's documentation by.
fn member_key(owner: &str, member: &str) -> Value {
    json!({ "owner": owner, "member": member })
}

#[cfg(test)]
mod tests {
    use super::{
        CASE_WORDS, DECLARATION_WORDS, FILE_DECLARATION_WORDS, MEMBER_WORDS, STATEMENT_WORDS, Tier,
        item,
    };
    use lsp_types::CompletionItemKind;
    use nvs_syntax::Keyword;

    /// The `.lspt` renderer sorts rows by label, so no case shows the order an
    /// editor sorts in. The order is the `sortText`, and an expected case's
    /// row sorts before a row of every other tier, whatever the two labels.
    #[test]
    fn an_expected_case_sorts_before_every_other_row() {
        let tiers = [
            Tier::Override,
            Tier::Route,
            Tier::Variable,
            Tier::Imported,
            Tier::SameNamespace,
            Tier::Used,
            Tier::Core,
            Tier::Workspace,
            Tier::Keyword,
        ];
        let case = Tier::Expected
            .ranks(item(
                "Priority::Low".to_owned(),
                CompletionItemKind::ENUM_MEMBER,
                String::new(),
            ))
            .sort_text
            .expect("a ranked row has a sortText");
        for tier in tiers {
            let other = tier
                .ranks(item(
                    "$a".to_owned(),
                    CompletionItemKind::VARIABLE,
                    String::new(),
                ))
                .sort_text
                .expect("a ranked row has a sortText");
            assert!(
                case < other,
                "{case:?} does not sort before {other:?} of {tier:?}"
            );
        }
    }

    /// The three lists above are spellings copied out of a grammar that owns
    /// them, and this is what keeps the copy honest: a word that stops being
    /// reserved — or was never spelled the way it is written here — fails the
    /// crate rather than being offered to a developer who then writes it.
    ///
    /// Completeness is not checkable the same way and is not claimed: which
    /// reserved words belong at which position is this module's judgement, and
    /// the grammar has no table of it to compare against.
    #[test]
    fn every_word_offered_is_one_the_lexer_reserves() {
        let statement = STATEMENT_WORDS.iter().map(|(word, _, _)| word);
        for word in statement.chain(MEMBER_WORDS).chain(CASE_WORDS) {
            assert!(
                Keyword::from_lowercase(word).is_some(),
                "`{word}` is offered by completion and is not a reserved word"
            );
        }
        // The declaration words are contextual, so a program may still name a
        // variable or a function `attribute`, and they stay out of the lists.
        for word in DECLARATION_WORDS.iter().chain(FILE_DECLARATION_WORDS) {
            assert!(
                Keyword::from_lowercase(word).is_none(),
                "`{word}` is reserved, so it belongs in a list above"
            );
        }
    }
}
