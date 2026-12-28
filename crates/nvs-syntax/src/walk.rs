//! The parse tree as a walkable shape: one entry per node, its production's
//! name and the nodes it contains — what
//! `rule:core-classes/ast-is-inert`'s `Core\Ast::parse` hands a running program.
//!
//! # Decision: the walk lives beside the grammar, not beside the `Core` class
//!
//! `Core\Ast` is `nvs_stdlib`'s, and the obvious place for this match was
//! there. It cannot be: [`crate::ast::ExprKind`] and [`crate::ast::StmtKind`]
//! are `#[non_exhaustive]`, so a `match` written in any other crate needs a
//! wildcard arm and a production added later would silently walk as a leaf —
//! the tree would go quietly wrong rather than failing to build. Written here
//! the compiler checks it, and a new variant is a build error in this file,
//! which is the file the variant's author is already in.
//!
//! What crosses the crate boundary is therefore [`Node`], a rose tree of
//! `&'static str` kinds owning nothing of the source. `nvs_stdlib` turns that
//! into `Core\Ast\Node` instances and never sees an AST type — which is also
//! what keeps `rule:core-classes/ast-is-inert`'s inertness structural rather than promised: there
//! is no [`crate::ast::Expr`] on the other side of this function to reach a
//! lowering with.
//!
//! # Decision: a node is a statement, an expression, or a member of a
//! declaration
//!
//! Those are the productions `rule:core-classes/ast-is-inert`'s own examples name
//! (`Core\Ast\ClassDecl`, `Core\Ast\MethodDecl`). Everything else the grammar
//! carries — a type, a name, a modifier, a parameter, a match arm, a catch
//! clause, a `foreach` binding — is a *property* of the node it belongs to
//! rather than a node of its own, and its nested expressions are children of
//! that node. So a parameter's default is a child of the function it belongs
//! to, and no node stands for the parameter itself.
//!
//! An attribute is a node, `Attribute`, and the values its payload writes are
//! its children. Without one, a literal inside a payload is no node's, and
//! neither `nvs fmt` (`rule:tooling/fmt-quotes`) nor an editor's cursor can
//! reach it. The node is a child of the declaration it decorates, a
//! parameter's going to the function, and it comes before that declaration's
//! other children, because the declaration's span opens at its first `#[`. A
//! consumer reading a declaration's children by position skips the
//! `Attribute`s in front of them. The node starts at the attribute's name,
//! past the `#[`, so a line opening with `#[` still opens on the declaration
//! itself, and `nvs fmt`'s indenter places it as the declaration's line rather
//! than as a line of its body.
//!
//! A shape type is the one type that is a node, `ShapeType`, wherever it is
//! written: in a signature, a declaration, a conversion, a type test or a call's
//! type arguments, and inside another type. Its fields are a comma-separated
//! list `nvs fmt` lays out (`rule:tooling/fmt-a-list-is-one-line-or-one-item-per-line`),
//! and without a node its `{` cannot be told from a block's. A shape written
//! inside one of its fields is its child. No other type is a node, so a
//! signature with no shape in it walks exactly as before.
//!
//! A property hook is a node, `PropertyHook`, a child of its `Property`, and
//! its attributes, its parameter's default and its body are its children. A
//! hook's block is a brace-delimited body of its own, and without a node its
//! statements are the property's, so `nvs fmt`'s indenter would measure them
//! from the property's line rather than from the hook's.
//!
//! A `case` or a `default` of a `switch` is a node, `Case`, for the same
//! reason: its statements sit one level in from its own line, and the
//! `switch`'s children are its subject and then one `Case` each. A `Case`'s
//! value, when it has one, is its first child.
//!
//! The alternative was one node per struct in [`crate::ast`], and
//! `rule:tooling/reflection-and-source-parsing-are-core-features`'s typed
//! roster is not it: that roster is one class per *production*, which is
//! [`KINDS`] — the table this walk's kinds are, and the one `Core\Ast` names
//! its classes from. Drawing the line at the three productions that rule names
//! keeps every expression in the tree, which is what a walk is for, without
//! making a parameter or a type annotation a node in order to have a class.
//!
//! # Decision: a field is what the span does not show
//!
//! A node carries its production's scalars as [`Field`]s, and they are the
//! ones a reader cannot recover from the span: the operator a production
//! chose, a flag it recorded, and which form a member name took — which is
//! `rule:ide/recovery-is-explicit`'s `Missing` made visible to a consumer that
//! never sees a [`MemberName`].
//!
//! A name is not a field either, because a field is a word out of a closed set
//! and a name is the source's. What the node carries instead is
//! [`Node::name`] — **where** the production wrote its own name, when it wrote
//! one. That span is what a consumer needs to draw a box around a name rather
//! than around the expression holding it, and recording it here is what keeps
//! `nvs_lsp` from matching [`crate::ast`] a second time to find it: those enums
//! are `#[non_exhaustive]`, so a match in another crate needs a wildcard arm and
//! a production landing later goes quietly nameless there, while this one is a
//! build error in the file its author is already in. `Core\Ast` renders it
//! nowhere: the JSON schema is frozen (`rule:ide/ast-json-schema-is-frozen`) and
//! a consumer holding no file has nothing to do with an offset into one.
//!
//! **A literal's text is deliberately not one of them.** The span names it, so
//! a consumer holding the file already has it; and a consumer that does not
//! hold the file must not be handed a `secret` literal's bytes, which this
//! walk cannot recognise because it is a parse and the qualifier is a type
//! (`rule:security/redaction-reaches-the-tools-own-renderings`,
//! `rule:ide/ast-json-schema-is-frozen`). So the dump carries no literal text
//! at all, and needs no placeholder for a `secret` one.
//!
//! **What it spends:** one [`Node`] per statement, expression, member,
//! attribute, property hook, `switch` case and shape type —
//! two words for the kind, a span, an optional second span for the name, and
//! two `Vec` headers, allocated per parse and dropped when the caller is done
//! with it, plus one small allocation for each node that has a field at all.
//! [`located`] holds one thing more — the parsed file itself, its text and its
//! line table — for as long as its caller keeps asking nodes where they start.
//! Nothing here is cached: a parse is a call, not a compilation unit.
//!
//! # The second consumer
//!
//! [`of_stmts`] is the same walk over statements already parsed, and
//! [`crate::index::SyntaxIndex`] flattens it into the offset-to-node index
//! `rule:ide/the-index-answers-the-cursor` specifies. That is why a [`Node`]
//! carries its span: the walk is the one place the grammar is matched
//! production by production, and an IDE asking which node a cursor is in must
//! not be a second place it is matched.

use nvs_diagnostics::{Diagnostics, MAX_SOURCE_LEN, SourceMap, Span};

use crate::ast::{
    AnonClassDecl, AssignOp, AttributeGroup, BinaryOp, Block, CallArgs, ClassMember,
    ClassMemberKind, DestructureElement, DestructureTarget, EnumCase, Expr, ExprKind, FnBody,
    FnExpr, ForInit, ForeachBinding, ForeachBindingTy, IncDecOp, MemberName, MethodMember,
    NewTarget, Param, PropertyHook, PropertyHookBody, ShapeField, Stmt, StmtKind, StringPart,
    SwitchCase, TestOperand, Type, TypeAtom, TypeKind, UnaryOp,
};
use crate::parse_file_within;

/// One node of a parsed tree: which production it is, and what it contains.
///
/// The kind is the [`crate::ast`] variant's own spelling — `"Binary"`,
/// `"Echo"`, `"Method"` — because the grammar is the thing being described and
/// a second vocabulary for it would be a second thing to keep true.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// The production this node is.
    pub kind: &'static str,
    /// The source range it covers — the AST node's own span, never a second
    /// measurement of one.
    pub span: Span,
    /// Where this production wrote its own name, and [`None`] for one that
    /// wrote none.
    ///
    /// A declaration's own name, the member after `->` or `::`, the class a
    /// `new` allocates, the variable or constant a name reads. [`None`] is
    /// therefore never "not recorded yet": it is a production with no name in
    /// the source at all — `new $class()`, `$u->{$name}`, an operator, a
    /// literal — and a consumer that wants a range regardless falls back to
    /// [`span`](Self::span), which is the whole expression holding it.
    ///
    /// The name a parser *invented* is not one either
    /// (`rule:ide/recovery-is-explicit`): `$u->` with the caret after the arrow
    /// wrote no name, so this is [`None`] and the `member` field says
    /// `"missing"`.
    pub name: Option<Span>,
    /// The nodes this one contains, in source order.
    ///
    /// The walk pushes every node onto its thread's open list and moves a
    /// node's children into a list of exactly their number when the node ends,
    /// as the parser's lists do. So a node with children makes one allocation
    /// and keeps no spare room, and a leaf makes none. **Cost:** each node is
    /// moved twice, and the open list is kept as [`with_open`] says.
    pub children: Vec<Node>,
    /// This production's own scalars, in a fixed order per production — the
    /// module doc's third decision says which scalars those are.
    pub fields: Fields,
}

/// A production's own scalars, at most two, in their fixed order.
///
/// Each production writes one of a few fixed sets of scalars, so the node
/// keeps which set it is, its one word and its one flag, and builds each
/// `(label, value)` pair as it is read. **Cost:** 24 bytes in each node, the
/// size of the list it replaces, and no allocation for a node with scalars.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Fields {
    shape: Shape,
    word: &'static str,
    flag: bool,
}

/// Which scalars a [`Fields`] has, in order.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum Shape {
    /// None at all.
    #[default]
    None,
    /// `value`, a flag.
    Value,
    /// `op`, a word.
    Op,
    /// `op`, a word, then `byRef`, a flag.
    Assign,
    /// `member`, a word.
    Member,
    /// `nullsafe`, a flag, then `member`, a word.
    NullsafeMember,
    /// `target`, a word.
    Target,
}

/// The pairs of one [`Fields`], in order.
pub type FieldsIter = std::iter::Chain<
    std::option::IntoIter<(&'static str, Field)>,
    std::option::IntoIter<(&'static str, Field)>,
>;

impl Fields {
    const fn of(shape: Shape, word: &'static str, flag: bool) -> Self {
        Self { shape, word, flag }
    }

    const fn pair(self) -> [Option<(&'static str, Field)>; 2] {
        let word = Field::Word(self.word);
        let flag = Field::Flag(self.flag);
        match self.shape {
            Shape::None => [None, None],
            Shape::Value => [Some(("value", flag)), None],
            Shape::Op => [Some(("op", word)), None],
            Shape::Assign => [Some(("op", word)), Some(("byRef", flag))],
            Shape::Member => [Some(("member", word)), None],
            Shape::NullsafeMember => [Some(("nullsafe", flag)), Some(("member", word))],
            Shape::Target => [Some(("target", word)), None],
        }
    }

    /// Each scalar's label and value, in the production's order.
    pub fn iter(&self) -> FieldsIter {
        let [first, second] = self.pair();
        first.into_iter().chain(second)
    }

    /// How many scalars there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.iter().count()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.shape == Shape::None
    }

    /// The word under `label`, and [`None`] for a flag or a label this node
    /// does not have.
    #[must_use]
    pub fn word(&self, label: &str) -> Option<&'static str> {
        self.iter().find_map(|(at, value)| match value {
            Field::Word(word) if at == label => Some(word),
            Field::Word(_) | Field::Flag(_) => None,
        })
    }
}

impl std::fmt::Debug for Fields {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl IntoIterator for &Fields {
    type Item = (&'static str, Field);
    type IntoIter = FieldsIter;

    fn into_iter(self) -> FieldsIter {
        self.iter()
    }
}

/// One scalar of a production: a word the grammar chose, or a flag it recorded.
///
/// Both are the parser's own vocabulary rather than the source's, on the same
/// terms as [`Node::kind`]: a spelling written here is what a consumer freezes,
/// so renaming the Rust variant behind it changes no consumer's contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// A fixed spelling out of a closed set — an operator, or which form a
    /// member name took.
    Word(&'static str),
    /// A flag the grammar recorded, such as `?->` or `&`.
    Flag(bool),
}

/// Every production this walk names, in [`Node::kind`]'s own spelling and in
/// sorted order.
///
/// The table `Core\Ast`'s typed roster is generated from
/// (`rule:core-classes/ast-is-inert`): one class per entry, at the same index,
/// so a consumer holding a kind finds its class by a binary search here rather
/// than by a second copy of the grammar's vocabulary.
///
/// The kinds themselves are match arms below, because the match is what the
/// compiler checks against `#[non_exhaustive]` enums — so this is the *second*
/// place a production is written, and
/// `every_kind_the_walk_answers_with_is_in_the_table` is what keeps
/// the two one home: it reads this file's own text and fails on a production
/// in either and not the other.
pub const KINDS: &[&str] = &[
    "AnonObject",
    "ArrayLiteral",
    "Assign",
    "Attribute",
    "AttributeDecl",
    "AutoloadDecl",
    "Await",
    "Binary",
    "Block",
    "Bool",
    "Break",
    "Call",
    "Case",
    "Catch",
    "ClassConstAccess",
    "ClassDecl",
    "ClassNameConst",
    "Clone",
    "Const",
    "ConstFetch",
    "Continue",
    "Conversion",
    "Destructure",
    "DoWhile",
    "Duration",
    "Echo",
    "Empty",
    "EnumCase",
    "EnumDecl",
    "Error",
    "Exit",
    "Expr",
    "ExtendDecl",
    "File",
    "Float",
    "Fn",
    "For",
    "Foreach",
    "Function",
    "Global",
    "Goto",
    "HtmlTemplate",
    "If",
    "Index",
    "InlineHtml",
    "Int",
    "InterfaceDecl",
    "Interpolated",
    "IsInit",
    "Isset",
    "LocalDecl",
    "Match",
    "Method",
    "MethodCall",
    "NamespaceDecl",
    "New",
    "Null",
    "Paren",
    "ParentExpr",
    "PostIncDec",
    "PreIncDec",
    "Print",
    "Property",
    "PropertyAccess",
    "PropertyHook",
    "Require",
    "Return",
    "SelfExpr",
    "ShapeType",
    "SpawnScript",
    "StaticCall",
    "StaticExpr",
    "StaticLocal",
    "StaticPropertyAccess",
    "Str",
    "Switch",
    "Ternary",
    "Throw",
    "Try",
    "TypeAliasDecl",
    "TypeTest",
    "Unary",
    "Unset",
    "UseDecl",
    "Variable",
    "While",
    "Yield",
    "YieldFrom",
];

impl Node {
    /// This node's whole subtree, itself excluded, in source order.
    ///
    /// Every descendant [`Self::children`] reaches, and excluding the
    /// receiver for the same reason `children` does: both answer *what this
    /// node contains*, and a node does not contain itself.
    #[must_use]
    pub fn descendants(&self) -> Vec<&Self> {
        let mut out = Vec::new();
        self.collect(&mut out);
        out
    }

    fn collect<'a>(&'a self, out: &mut Vec<&'a Self>) {
        for child in &self.children {
            out.push(child);
            child.collect(out);
        }
    }
}

/// A parsed tree and the file it was parsed from, so a consumer holding no
/// [`nvs_diagnostics::SourceFile`] can still ask where a node starts.
///
/// `Core\Ast` is that consumer: the nodes it hands a running program answer
/// their own line, column and offset, and the arithmetic behind the first two
/// is `nvs_diagnostics`' (`rule:ide/positions-have-one-home`) rather than a
/// newline count written a second time in `nvs_stdlib`.
#[derive(Debug)]
pub struct Located {
    /// The file's root node — [`of_source`]'s answer, unchanged.
    pub tree: Node,
    /// The map [`tree`](Self::tree) was parsed against, holding the line table
    /// [`positions`](Self::positions) reads.
    map: SourceMap,
    /// How many nodes [`tree`](Self::tree) has, the root included.
    nodes: usize,
}

impl Located {
    /// Where every node of [`tree`](Self::tree) starts, the root included, in
    /// post-order — each node's children before the node itself, which is the
    /// order a tree is built bottom-up in. Each is its 1-based line, its
    /// 1-based column counted in `char`s, and its byte offset into the source.
    ///
    /// The line and the column are 1-based because they are what a person is
    /// shown beside a path, which is the whole reason a node carries them;
    /// [`nvs_diagnostics::SourceFile::line_cols_in`] counts from zero and this
    /// is the one place the two conventions meet. One batch rather than one
    /// question per node, because a column asked alone is a scan from its
    /// line's start, and a tree written on one line would pay that per node.
    #[must_use]
    pub fn positions(&self) -> Vec<(u32, u32, u32)> {
        let mut starts = Vec::with_capacity(self.nodes);
        post_order(&self.tree, &mut starts);
        let file = self.map.file(self.tree.span.file);
        file.line_cols_in(&starts, nvs_diagnostics::PositionEncoding::Utf32)
            .into_iter()
            .zip(starts)
            .map(|((line, col), start)| {
                (
                    u32::try_from(line).unwrap_or(u32::MAX).saturating_add(1),
                    u32::try_from(col).unwrap_or(u32::MAX).saturating_add(1),
                    start,
                )
            })
            .collect()
    }

    /// The most bytes [`positions`](Self::positions) takes at one moment, for a
    /// caller that asks a memory limit first: per node its offset, its line and
    /// column, and then the larger of the sort's index and the answer.
    #[must_use]
    pub fn positions_bytes(&self) -> usize {
        let per_node =
            size_of::<u32>() + size_of::<(usize, usize)>() + size_of::<(u32, u32, u32)>();
        self.nodes.saturating_mul(per_node)
    }
}

fn post_order(node: &Node, out: &mut Vec<u32>) {
    for child in &node.children {
        post_order(child, out);
    }
    out.push(node.span.start);
}

/// Parses `source` exactly as the compiler parses a file of that name, and
/// answers the walk over it.
///
/// One grammar, `rule:core-classes/ast-is-inert`: this calls [`crate::parse_file`], so a construct that
/// compiles parses here and a construct the parser refuses is refused here.
/// The root node is the file, whose children are its top-level statements.
///
/// # Errors
///
/// [`located`]'s, unchanged — this is that call with the map dropped.
pub fn of_source(name: &str, source: &str) -> Result<Node, String> {
    located(name, source).map(|parsed| parsed.tree)
}

/// [`of_source`], keeping the file it parsed against so a caller can ask a node
/// where it starts.
///
/// # Errors
///
/// The first error diagnostic, as `line N, column M: message` — a parse that
/// reported an error is a failure here rather than a tree with
/// [`StmtKind::Error`] in it, because a caller asking for a description of
/// source it cannot compile is asking about source it should be told about.
pub fn located(name: &str, source: &str) -> Result<Located, String> {
    located_within(name, source, &mut |_| true)
}

/// What [`located_within`] answers once its `keep_going` said `false`.
pub const STOPPED: &str = "the parse was stopped";

/// What [`located_within`] asks its `keep_going` for. The bytes are 0 for a
/// question alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The parse needs these bytes next: the copy of the source with its line
    /// table, or what [`parse_file_within`] asks for. That function says what
    /// room a caller with a memory limit keeps beside them.
    Parse(usize),
    /// The walk needs these bytes and no others.
    Walk(usize),
}

/// [`located`], asking `keep_going` before each statement the parser reads, once
/// per batch of tokens, and before each top-level statement the walk turns into
/// a [`Node`].
///
/// All of the walk is asked for at once. Its size is known because the tree is
/// walked once before, with a [`Count`].
///
/// The answer names the first error alone, so the parse ends soon after an error
/// that no trial can undo, and keeps no other diagnostic.
///
/// # Errors
///
/// [`located`]'s, and [`STOPPED`] once `keep_going` answered `false`.
pub fn located_within(
    name: &str,
    source: &str,
    keep_going: &mut dyn FnMut(Ask) -> bool,
) -> Result<Located, String> {
    if source.len() > MAX_SOURCE_LEN {
        return Err("source exceeds 4 GiB".to_owned());
    }
    let lines = source.bytes().filter(|&b| b == b'\n').count() + 1;
    let copied = source.len().saturating_add(lines * size_of::<u32>());
    if !keep_going(Ask::Parse(copied)) {
        return Err(STOPPED.to_owned());
    }
    let mut map = SourceMap::new();
    let id = map.add(name, source);
    let mut count = Count::default();
    let tree = {
        let file = map.file(id);
        let mut diags = Diagnostics::first_error_only();
        let stmts = parse_file_within(file, &mut diags, &mut |bytes| keep_going(Ask::Parse(bytes)))
            .ok_or_else(|| STOPPED.to_owned())?;
        if let Some(first) = diags.iter().find(|d| d.is_error()) {
            let where_ = first.primary_span().map_or_else(String::new, |span| {
                let (line, col) = file.line_col(span.start);
                format!("line {}, column {}: ", line + 1, col + 1)
            });
            return Err(format!("{where_}{}", first.message));
        }
        for s in &stmts {
            if !keep_going(Ask::Walk(0)) {
                return Err(STOPPED.to_owned());
            }
            stmt(&mut count, s);
        }
        let moved = count.nodes.saturating_add(count.most);
        if !keep_going(Ask::Walk(moved.saturating_mul(size_of::<Node>()))) {
            return Err(STOPPED.to_owned());
        }
        let children = with_open(|open| {
            open.reserve_exact(count.most);
            for s in &stmts {
                if !keep_going(Ask::Walk(0)) {
                    return Err(STOPPED.to_owned());
                }
                stmt(open, s);
            }
            Ok(close(open, 0))
        })?;
        Node {
            kind: "File",
            span: stmts
                .iter()
                .map(|s| s.span)
                .reduce(Span::to)
                .unwrap_or_else(|| Span::at(id, 0)),
            name: None,
            children,
            fields: Fields::default(),
        }
    };
    Ok(Located {
        tree,
        map,
        nodes: count.nodes + 1,
    })
}

/// The nodes of a file that is already parsed, in source order.
///
/// The same walk [`of_source`] does, for a caller holding the statements —
/// [`crate::index::SyntaxIndex`], which flattens them by span. There is no
/// `File` node here because a file is a list of statements rather than one of
/// them; `of_source` adds that root for `Core\Ast`, whose tree has to have one.
#[must_use]
pub fn of_stmts(stmts: &[Stmt]) -> Vec<Node> {
    with_open(|open| {
        for s in stmts {
            stmt(open, s);
        }
        close(open, 0)
    })
}

/// The children of the node that opened at `start`: every node on `open`
/// after it, moved into a list of exactly their number.
fn close(open: &mut Vec<Node>, start: usize) -> Vec<Node> {
    open.drain(start..).collect()
}

/// A node's own facts, without the nodes it contains.
struct Head {
    kind: &'static str,
    span: Span,
    name: Option<Span>,
    fields: Fields,
}

/// Where the walk puts each node: a tree of [`Node`]s, or one flat list of
/// [`FlatNode`]s in source order.
trait Sink {
    /// Starts a node, before the nodes it contains, and returns its mark.
    fn open(&mut self) -> usize;
    /// Ends the node `open` returned `start` for, once its contents are walked.
    fn finish(&mut self, start: usize, head: Head);
}

impl Sink for Vec<Node> {
    fn open(&mut self) -> usize {
        self.len()
    }

    fn finish(&mut self, start: usize, head: Head) {
        let children = close(self, start);
        self.push(Node {
            kind: head.kind,
            span: head.span,
            name: head.name,
            children,
            fields: head.fields,
        });
    }
}

/// A [`Sink`] that only counts, so a walk's lists are asked for and made once.
/// It allocates nothing.
#[derive(Default)]
struct Count {
    /// How many nodes ended.
    nodes: usize,
    /// How many nodes the open list of the same walk would have now.
    open: usize,
    /// The most it had.
    most: usize,
}

impl Sink for Count {
    fn open(&mut self) -> usize {
        self.open
    }

    fn finish(&mut self, start: usize, _head: Head) {
        self.nodes += 1;
        self.open = start + 1;
        self.most = self.most.max(self.open);
    }
}

impl Sink for Vec<FlatNode> {
    fn open(&mut self) -> usize {
        self.push(FlatNode {
            kind: "",
            span: Span::at(nvs_diagnostics::SourceId::from_raw(0), 0),
            name: None,
            fields: Fields::default(),
            end: 0,
        });
        self.len() - 1
    }

    fn finish(&mut self, start: usize, head: Head) {
        let end = self.len();
        self[start] = FlatNode {
            kind: head.kind,
            span: head.span,
            name: head.name,
            fields: head.fields,
            end,
        };
    }
}

/// One node of [`flat_of_stmts`]'s list: a [`Node`] without its children.
/// The nodes it contains follow it in the list, up to [`Self::end`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlatNode {
    /// The production this node is, as [`Node::kind`].
    pub kind: &'static str,
    /// The source range it covers, as [`Node::span`].
    pub span: Span,
    /// Where it wrote its own name, as [`Node::name`].
    pub name: Option<Span>,
    /// Its own scalars, as [`Node::fields`].
    pub fields: Fields,
    end: usize,
}

/// Every node of a parsed file's statements, into `out`, in the order a walk
/// of [`of_stmts`]'s roots and each root's [`Node::descendants`] gives them.
///
/// `out` is emptied first. The list is one allocation, or none when `out`
/// already has the room, where [`of_stmts`] makes one per node with children.
pub fn flat_of_stmts(stmts: &[Stmt], out: &mut Vec<FlatNode>) {
    out.clear();
    for s in stmts {
        stmt(out, s);
    }
}

/// Runs `read` over [`flat_of_stmts`]'s list of `stmts`, built in this
/// thread's flat list. The list is kept for the next call when its room is at
/// most [`OPEN_KEPT`] nodes, so a walk of a file makes no allocation once the
/// thread has walked a file as large.
///
/// **What it spends:** per thread that calls it, up to [`OPEN_KEPT`] flat
/// nodes of room, for as long as the thread lives.
pub fn with_flat_of_stmts<R>(stmts: &[Stmt], read: impl FnOnce(&[FlatNode]) -> R) -> R {
    let mut flat = FLAT.take();
    flat_of_stmts(stmts, &mut flat);
    let result = read(&flat);
    flat.clear();
    if flat.capacity() <= OPEN_KEPT {
        FLAT.set(flat);
    }
    result
}

impl FlatNode {
    /// One past the last node this one contains, so the index of its next
    /// sibling in the list.
    #[must_use]
    pub fn end(&self) -> usize {
        self.end
    }
}

/// One node of a flat list, with the nodes it contains in reach.
#[derive(Clone, Copy, Debug)]
pub struct Flat<'a> {
    nodes: &'a [FlatNode],
    at: usize,
}

impl<'a> Flat<'a> {
    /// Every node of `nodes`, a list [`flat_of_stmts`] filled, in its order.
    pub fn each(nodes: &'a [FlatNode]) -> impl Iterator<Item = Flat<'a>> {
        (0..nodes.len()).map(move |at| Flat { nodes, at })
    }

    /// The nodes this one contains directly, in source order.
    pub fn children(self) -> impl Iterator<Item = Flat<'a>> {
        let nodes = self.nodes;
        let end = nodes[self.at].end;
        let mut next = self.at + 1;
        std::iter::from_fn(move || {
            if next >= end {
                return None;
            }
            let child = Flat { nodes, at: next };
            next = nodes[next].end;
            Some(child)
        })
    }

    /// The first node this one contains, and `None` for a leaf.
    #[must_use]
    pub fn first_child(self) -> Option<Flat<'a>> {
        self.children().next()
    }
}

impl std::ops::Deref for Flat<'_> {
    type Target = FlatNode;

    fn deref(&self) -> &FlatNode {
        &self.nodes[self.at]
    }
}

/// The most nodes of open list a thread keeps for its next walk.
const OPEN_KEPT: usize = 4096;

thread_local! {
    /// The open list of [`Node::children`], kept emptied between walks.
    static OPEN: std::cell::Cell<Vec<Node>> = const { std::cell::Cell::new(Vec::new()) };
    /// The flat list [`with_flat_of_stmts`] fills, kept emptied between walks.
    static FLAT: std::cell::Cell<Vec<FlatNode>> = const { std::cell::Cell::new(Vec::new()) };
}

/// Frees the thread's open and flat lists.
pub(crate) fn free_spares() {
    OPEN.take();
    FLAT.take();
}

/// Runs `walk` with this thread's open list, and keeps the list for the next
/// walk when its room is at most [`OPEN_KEPT`] nodes. A walk inside `walk`
/// finds no list kept and starts its own.
///
/// **What it spends:** per thread that walks a tree, up to [`OPEN_KEPT`]
/// nodes of room (384 KiB), for as long as the thread lives.
fn with_open<R>(walk: impl FnOnce(&mut Vec<Node>) -> R) -> R {
    let mut open = OPEN.take();
    let result = walk(&mut open);
    open.clear();
    if open.capacity() <= OPEN_KEPT {
        OPEN.set(open);
    }
    result
}

/// One statement, and the nodes under it.
fn stmt<S: Sink>(kids: &mut S, s: &Stmt) {
    let start = kids.open();
    let mut name = None;
    let kind = match &s.kind {
        StmtKind::Expr(e) => {
            expr(kids, e);
            "Expr"
        }
        StmtKind::Return(value) => {
            push_opt(kids, value.as_ref());
            "Return"
        }
        StmtKind::Block(b) => {
            push_block(kids, b);
            "Block"
        }
        StmtKind::Empty => "Empty",
        StmtKind::InlineHtml(_) => "InlineHtml",
        StmtKind::If { arms, else_ } => {
            for arm in arms {
                expr(kids, &arm.cond);
                stmt(kids, &arm.then);
            }
            if let Some(otherwise) = else_ {
                stmt(kids, otherwise);
            }
            "If"
        }
        StmtKind::While { cond, body } => {
            expr(kids, cond);
            stmt(kids, body);
            "While"
        }
        StmtKind::DoWhile { body, cond } => {
            stmt(kids, body);
            expr(kids, cond);
            "DoWhile"
        }
        StmtKind::For {
            init,
            cond,
            step,
            body,
        } => {
            match init {
                ForInit::Decl(decl) => stmt(kids, decl),
                ForInit::Exprs(exprs) => push_exprs(kids, exprs),
            }
            push_exprs(kids, cond);
            push_exprs(kids, step);
            stmt(kids, body);
            "For"
        }
        StmtKind::Foreach {
            subject,
            key,
            value,
            body,
            ..
        } => {
            // The bindings are not nodes — the module doc's second decision —
            // but a shape type one of them writes is.
            expr(kids, subject);
            for binding in key.iter().chain(std::iter::once(value)) {
                push_binding(kids, binding);
            }
            stmt(kids, body);
            "Foreach"
        }
        StmtKind::Switch { subject, cases } => {
            expr(kids, subject);
            for item in cases.iter() {
                switch_case(kids, item);
            }
            "Switch"
        }
        StmtKind::Break(depth) => {
            push_opt(kids, depth.as_ref());
            "Break"
        }
        StmtKind::Continue(depth) => {
            push_opt(kids, depth.as_ref());
            "Continue"
        }
        StmtKind::Try {
            body,
            catches,
            finally,
        } => {
            push_block(kids, body);
            for catch in catches {
                push_type(kids, &catch.ty);
                push_block(kids, &catch.body);
            }
            if let Some(finally) = finally {
                push_block(kids, finally);
            }
            "Try"
        }
        StmtKind::Echo(values) => {
            push_exprs(kids, values);
            "Echo"
        }
        StmtKind::Unset(targets) => {
            push_exprs(kids, targets);
            "Unset"
        }
        StmtKind::LocalDecl {
            name: declared,
            ty,
            value,
            ..
        } => {
            name = Some(*declared);
            push_types(kids, ty.as_ref());
            push_opt(kids, value.as_ref());
            "LocalDecl"
        }
        StmtKind::Destructure { target, value } => {
            push_destructure(kids, target);
            expr(kids, value);
            "Destructure"
        }
        StmtKind::Global(_) => "Global",
        StmtKind::Goto(label) => {
            name = Some(*label);
            "Goto"
        }
        StmtKind::StaticLocal { ty, vars } => {
            push_types(kids, ty.as_ref());
            for var in vars {
                push_opt(kids, var.default.as_ref());
            }
            "StaticLocal"
        }
        StmtKind::ClassDecl(decl) => {
            name = Some(decl.name.span);
            push_attributes(kids, &decl.attributes);
            for item in decl.members.iter() {
                member(kids, item);
            }
            "ClassDecl"
        }
        StmtKind::InterfaceDecl(decl) => {
            name = Some(decl.name.span);
            push_attributes(kids, &decl.attributes);
            for item in decl.members.iter() {
                member(kids, item);
            }
            "InterfaceDecl"
        }
        StmtKind::EnumDecl(decl) => {
            name = Some(decl.name.span);
            push_attributes(kids, &decl.attributes);
            for item in decl.cases.iter() {
                enum_case(kids, item);
            }
            for item in decl.members.iter() {
                member(kids, item);
            }
            "EnumDecl"
        }
        StmtKind::ExtendDecl(decl) => {
            name = Some(decl.name.span);
            push_attributes(kids, &decl.attributes);
            for item in decl.members.iter() {
                member(kids, item);
            }
            "ExtendDecl"
        }
        StmtKind::NamespaceDecl(decl) => {
            name = decl.name.as_ref().map(|written| written.span);
            if let Some(body) = &decl.body {
                push_block(kids, body);
            }
            "NamespaceDecl"
        }
        StmtKind::UseDecl(_) => "UseDecl",
        StmtKind::AutoloadDecl(_) => "AutoloadDecl",
        StmtKind::TypeAliasDecl(decl) => {
            name = Some(decl.name.span);
            push_type(kids, &decl.ty);
            "TypeAliasDecl"
        }
        StmtKind::AttributeDecl(decl) => {
            name = Some(decl.name.span);
            push_shape(kids, decl.body, &decl.fields);
            "AttributeDecl"
        }
        StmtKind::TopLevelFunction(f) => {
            name = Some(f.name);
            push_method(kids, f);
            "Function"
        }
        StmtKind::TopLevelConst(consts) => {
            for c in consts {
                push_types(kids, c.ty.as_ref());
                expr(kids, &c.value);
            }
            "Const"
        }
        StmtKind::Error => "Error",
    };
    kids.finish(
        start,
        Head {
            kind,
            span: s.span,
            name,
            fields: Fields::default(),
        },
    );
}

/// One expression, and the nodes under it.
fn expr<S: Sink>(kids: &mut S, e: &Expr) {
    let start = kids.open();
    let mut fields = Fields::default();
    let mut name = None;
    let kind = match &e.kind {
        ExprKind::Null => "Null",
        ExprKind::Bool(value) => {
            fields = Fields::of(Shape::Value, "", *value);
            "Bool"
        }
        ExprKind::Int(_) => "Int",
        ExprKind::Float(_) => "Float",
        ExprKind::Duration(_) => "Duration",
        ExprKind::Str(_) => "Str",
        ExprKind::Interpolated(parts) => {
            for part in parts {
                match part {
                    StringPart::Text(_) => {}
                    StringPart::Expr(e) => expr(kids, e),
                }
            }
            "Interpolated"
        }
        ExprKind::HtmlTemplate(parts) => {
            for part in parts {
                match part {
                    StringPart::Text(_) => {}
                    StringPart::Expr(e) => expr(kids, e),
                }
            }
            "HtmlTemplate"
        }
        ExprKind::Variable(written) => {
            name = Some(*written);
            "Variable"
        }
        ExprKind::ConstFetch(written) => {
            name = Some(written.span);
            "ConstFetch"
        }
        ExprKind::SelfExpr => "SelfExpr",
        ExprKind::StaticExpr => "StaticExpr",
        ExprKind::ParentExpr => "ParentExpr",
        ExprKind::ArrayLiteral(items) => {
            for item in items {
                push_opt(kids, item.key.as_ref());
                expr(kids, &item.value);
            }
            "ArrayLiteral"
        }
        ExprKind::Unary { op, expr: operand } => {
            fields = Fields::of(Shape::Op, unary_op(*op), false);
            expr(kids, operand);
            "Unary"
        }
        ExprKind::PreIncDec { op, expr: operand } => {
            fields = Fields::of(Shape::Op, inc_dec_op(*op), false);
            expr(kids, operand);
            "PreIncDec"
        }
        ExprKind::PostIncDec { op, expr: operand } => {
            fields = Fields::of(Shape::Op, inc_dec_op(*op), false);
            expr(kids, operand);
            "PostIncDec"
        }
        ExprKind::Binary { op, operands } => {
            fields = Fields::of(Shape::Op, binary_op(*op), false);
            expr(kids, &operands.lhs);
            expr(kids, &operands.rhs);
            "Binary"
        }
        ExprKind::Assign { op, by_ref, sides } => {
            let (target, value) = (&sides.target, &sides.value);
            fields = Fields::of(Shape::Assign, assign_op(*op), *by_ref);
            expr(kids, target);
            expr(kids, value);
            "Assign"
        }
        ExprKind::Ternary(parts) => {
            let (cond, then, else_) = (&parts.cond, &parts.then, &parts.else_);
            expr(kids, cond);
            if let Some(then) = then {
                expr(kids, then);
            }
            expr(kids, else_);
            "Ternary"
        }
        // PHP's `(T)expr` is refused by the parser, so it is the `Error` it
        // stands for here, and its operand is not part of the tree.
        ExprKind::Conversion { legacy: true, .. } => "Error",
        ExprKind::Conversion {
            expr: operand, ty, ..
        } => {
            expr(kids, operand);
            push_type(kids, ty);
            "Conversion"
        }
        ExprKind::TypeTest {
            expr: operand,
            against,
        } => {
            expr(kids, operand);
            match against {
                TestOperand::Type(ty) => push_type(kids, ty),
                TestOperand::Value(value) => expr(kids, value),
            }
            "TypeTest"
        }
        ExprKind::Call { callee, args } => {
            expr(kids, callee);
            push_args(kids, args);
            "Call"
        }
        ExprKind::MethodCall {
            object,
            nullsafe,
            method,
            type_args,
            args,
        } => {
            fields = Fields::of(Shape::NullsafeMember, member_form(method), *nullsafe);
            name = member_span(method);
            expr(kids, &object.expr());
            push_member_name(kids, method);
            type_args.iter().for_each(|ty| push_type(kids, ty));
            push_args(kids, args);
            "MethodCall"
        }
        ExprKind::StaticCall {
            class,
            method,
            type_args,
            args,
        } => {
            fields = Fields::of(Shape::Member, member_form(method), false);
            name = member_span(method);
            expr(kids, &class.expr());
            push_member_name(kids, method);
            type_args.iter().for_each(|ty| push_type(kids, ty));
            push_args(kids, args);
            "StaticCall"
        }
        ExprKind::PropertyAccess {
            object,
            nullsafe,
            property,
        } => {
            fields = Fields::of(Shape::NullsafeMember, member_form(property), *nullsafe);
            name = member_span(property);
            expr(kids, &object.expr());
            push_member_name(kids, property);
            "PropertyAccess"
        }
        ExprKind::StaticPropertyAccess { class, name: read } => {
            name = Some(*read);
            expr(kids, &class.expr());
            "StaticPropertyAccess"
        }
        ExprKind::ClassConstAccess { class, name: read } => {
            name = Some(*read);
            expr(kids, &class.expr());
            "ClassConstAccess"
        }
        ExprKind::ClassNameConst { class } => {
            expr(kids, &class.expr());
            "ClassNameConst"
        }
        ExprKind::Index { base, index } => {
            expr(kids, base);
            push_opt(kids, index.as_deref());
            "Index"
        }
        ExprKind::New {
            target,
            type_args,
            args,
        } => {
            fields = Fields::of(Shape::Target, new_target(target), false);
            match target {
                NewTarget::Name(written) => name = Some(written.span),
                NewTarget::SelfTy | NewTarget::StaticTy | NewTarget::ParentTy => {}
                NewTarget::Expr(e) => expr(kids, e),
                NewTarget::AnonClass(decl) => push_anon_class(kids, decl),
            }
            type_args.iter().for_each(|ty| push_type(kids, ty));
            push_args(kids, args);
            "New"
        }
        ExprKind::Clone(operand) => {
            expr(kids, operand);
            "Clone"
        }
        ExprKind::Fn(f) => {
            push_fn(kids, f);
            "Fn"
        }
        ExprKind::Match { subject, arms } => {
            expr(kids, subject);
            for arm in arms {
                if let Some(conditions) = &arm.conditions {
                    push_exprs(kids, conditions);
                }
                expr(kids, &arm.body);
            }
            "Match"
        }
        ExprKind::Catch { guarded, arms } => {
            expr(kids, guarded);
            for arm in arms {
                push_type(kids, &arm.ty);
                expr(kids, &arm.body);
            }
            "Catch"
        }
        ExprKind::Yield { key, value } => {
            push_opt(kids, key.as_deref());
            push_opt(kids, value.as_deref());
            "Yield"
        }
        ExprKind::YieldFrom(operand) => {
            expr(kids, operand);
            "YieldFrom"
        }
        ExprKind::Print(operand) => {
            expr(kids, operand);
            "Print"
        }
        ExprKind::Throw(operand) => {
            expr(kids, operand);
            "Throw"
        }
        ExprKind::Isset(targets) => {
            push_exprs(kids, targets);
            "Isset"
        }
        ExprKind::Empty(operand) => {
            expr(kids, operand);
            "Empty"
        }
        ExprKind::IsInit(operand) => {
            expr(kids, operand);
            "IsInit"
        }
        ExprKind::Exit(status) => {
            push_opt(kids, status.as_deref());
            "Exit"
        }
        ExprKind::SpawnScript { path, options } => {
            expr(kids, path);
            for option in options {
                expr(kids, &option.value);
            }
            "SpawnScript"
        }
        ExprKind::Await(operand) => {
            expr(kids, operand);
            "Await"
        }
        ExprKind::Require { path } => {
            expr(kids, path);
            "Require"
        }
        ExprKind::Paren(inner) => {
            expr(kids, inner);
            "Paren"
        }
        ExprKind::AnonObject(fields) => {
            for field in fields {
                expr(kids, &field.value);
            }
            "AnonObject"
        }
        ExprKind::Error(_) => "Error",
    };
    kids.finish(
        start,
        Head {
            kind,
            span: e.span,
            name,
            fields,
        },
    );
}

/// A unary operator's own spelling.
///
/// Written out rather than derived from `Debug`, because a consumer freezes
/// what this returns: renaming the variant is then a rename and not a schema
/// change, and adding one is a build error in this file.
fn unary_op(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::Neg => "Neg",
        UnaryOp::Plus => "Plus",
        UnaryOp::Not => "Not",
        UnaryOp::BitNot => "BitNot",
        UnaryOp::Suppress => "Suppress",
    }
}

/// An increment or decrement operator's own spelling.
fn inc_dec_op(op: IncDecOp) -> &'static str {
    match op {
        IncDecOp::Inc => "Inc",
        IncDecOp::Dec => "Dec",
    }
}

/// A binary operator's own spelling.
fn binary_op(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "Add",
        BinaryOp::Sub => "Sub",
        BinaryOp::Mul => "Mul",
        BinaryOp::Div => "Div",
        BinaryOp::Mod => "Mod",
        BinaryOp::Pow => "Pow",
        BinaryOp::Concat => "Concat",
        BinaryOp::BitAnd => "BitAnd",
        BinaryOp::BitOr => "BitOr",
        BinaryOp::BitXor => "BitXor",
        BinaryOp::Shl => "Shl",
        BinaryOp::Shr => "Shr",
        BinaryOp::And => "And",
        BinaryOp::Or => "Or",
        BinaryOp::Eq => "Eq",
        BinaryOp::NotEq => "NotEq",
        BinaryOp::Lt => "Lt",
        BinaryOp::LtEq => "LtEq",
        BinaryOp::Gt => "Gt",
        BinaryOp::GtEq => "GtEq",
        BinaryOp::Cmp => "Cmp",
        BinaryOp::Coalesce => "Coalesce",
    }
}

/// An assignment operator's own spelling.
fn assign_op(op: AssignOp) -> &'static str {
    match op {
        AssignOp::Assign => "Assign",
        AssignOp::AddAssign => "AddAssign",
        AssignOp::SubAssign => "SubAssign",
        AssignOp::MulAssign => "MulAssign",
        AssignOp::DivAssign => "DivAssign",
        AssignOp::ModAssign => "ModAssign",
        AssignOp::PowAssign => "PowAssign",
        AssignOp::ConcatAssign => "ConcatAssign",
        AssignOp::BitAndAssign => "BitAndAssign",
        AssignOp::BitOrAssign => "BitOrAssign",
        AssignOp::BitXorAssign => "BitXorAssign",
        AssignOp::ShlAssign => "ShlAssign",
        AssignOp::ShrAssign => "ShrAssign",
        AssignOp::CoalesceAssign => "CoalesceAssign",
        AssignOp::CoalesceAddAssign => "CoalesceAddAssign",
        AssignOp::CoalesceSubAssign => "CoalesceSubAssign",
        AssignOp::CoalesceConcatAssign => "CoalesceConcatAssign",
    }
}

/// Which form a member name took — and `"missing"` is the one that matters,
/// since it is the access the parser recovered at rather than one anybody
/// wrote (`rule:ide/recovery-is-explicit`).
fn member_form(name: &MemberName) -> &'static str {
    match name {
        MemberName::Ident(_) => "written",
        MemberName::Missing(_) => "missing",
        MemberName::Variable(_) => "variable",
        MemberName::Expr(_) => "expression",
    }
}

/// Which form a `new` target took. The named cases contribute no child, so
/// without this a consumer cannot tell `new self` from `new C`.
fn new_target(target: &NewTarget) -> &'static str {
    match target {
        NewTarget::Name(_) => "name",
        NewTarget::SelfTy => "self",
        NewTarget::StaticTy => "static",
        NewTarget::ParentTy => "parent",
        NewTarget::Expr(_) => "expression",
        NewTarget::AnonClass(_) => "anonymous",
    }
}

/// One member of a class, interface or enum body.
fn member<S: Sink>(kids: &mut S, m: &ClassMember) {
    let start = kids.open();
    let mut name = None;
    let kind = match &m.kind {
        ClassMemberKind::Property(p) => {
            name = Some(p.name);
            push_attributes(kids, &p.attributes);
            push_type(kids, &p.ty);
            push_opt(kids, p.default.as_ref());
            for item in p.hooks.iter().flatten() {
                hook(kids, item);
            }
            "Property"
        }
        ClassMemberKind::Const(c) => {
            name = Some(c.name);
            push_attributes(kids, &c.attributes);
            push_types(kids, c.ty.as_ref());
            expr(kids, &c.value);
            "Const"
        }
        ClassMemberKind::Method(f) => {
            name = Some(f.name);
            push_method(kids, f);
            "Method"
        }
        ClassMemberKind::TypeAlias(a) => {
            name = Some(a.name.span);
            push_type(kids, &a.ty);
            "TypeAliasDecl"
        }
        // The same node a file-scope declaration is.
        ClassMemberKind::Attribute(decl) => {
            name = Some(decl.name.span);
            push_shape(kids, decl.body, &decl.fields);
            "AttributeDecl"
        }
        // The same node a file-scope enum is, so a tool reading the tree
        // treats the two alike (`rule:enums/class-scoped-enum`).
        ClassMemberKind::Enum(decl) => {
            name = Some(decl.name.span);
            push_attributes(kids, &decl.attributes);
            for item in decl.cases.iter() {
                enum_case(kids, item);
            }
            for item in decl.members.iter() {
                member(kids, item);
            }
            "EnumDecl"
        }
        ClassMemberKind::Error => "Error",
    };
    kids.finish(
        start,
        Head {
            kind,
            span: m.span,
            name,
            fields: Fields::default(),
        },
    );
}

/// One `case` of an enum declaration.
fn enum_case<S: Sink>(kids: &mut S, c: &EnumCase) {
    let start = kids.open();
    push_attributes(kids, &c.attributes);
    push_opt(kids, c.value.as_ref());
    kids.finish(
        start,
        Head {
            kind: "EnumCase",
            span: c.span,
            name: Some(c.name.span),
            fields: Fields::default(),
        },
    );
}

/// One `Attribute` node per attribute in `groups`, in source order, each
/// holding the values its payload writes. The node's name is the name the
/// attribute wrote, and a bare `#[{...}]` has none.
fn push_attributes<S: Sink>(kids: &mut S, groups: &[AttributeGroup]) {
    for attribute in groups.iter().flat_map(|group| &group.attributes) {
        let start = kids.open();
        for field in &attribute.fields {
            expr(kids, &field.value);
        }
        kids.finish(
            start,
            Head {
                kind: "Attribute",
                span: attribute.span,
                name: attribute.written_name(),
                fields: Fields::default(),
            },
        );
    }
}

fn push_opt<S: Sink>(kids: &mut S, value: Option<&Expr>) {
    if let Some(value) = value {
        expr(kids, value);
    }
}

fn push_exprs<S: Sink>(kids: &mut S, values: &[Expr]) {
    for item in values.iter() {
        expr(kids, item);
    }
}

/// A block that is not itself a statement contributes its statements — a
/// `try` body's braces are the `try`'s, not a node between them.
fn push_block<S: Sink>(kids: &mut S, block: &Block) {
    for item in block.stmts.iter() {
        stmt(kids, item);
    }
}

fn push_args<S: Sink>(kids: &mut S, args: &CallArgs) {
    match args {
        CallArgs::List(list) => {
            for arg in list.iter() {
                expr(kids, &arg.value);
            }
        }
        CallArgs::MethodRef => {}
    }
}

/// A member name computed from an expression carries that expression; a
/// written one is a name, and the module doc's second decision says a name is
/// not a node. A missing one is a position rather than a name, so it is not a
/// node either: the access that carries it is what an offset lands in, which
/// is [`crate::index`]'s own first consequence.
/// Where a written member name is, and [`None`] for a computed or missing one.
///
/// [`Node::name`]'s own rule at one production: a name the source wrote is a
/// span, a name an expression computes is a child node, and a name the parser
/// invented is neither.
fn member_span(name: &MemberName) -> Option<Span> {
    match name {
        MemberName::Ident(span) => Some(*span),
        MemberName::Missing(_) | MemberName::Variable(_) | MemberName::Expr(_) => None,
    }
}

fn push_member_name<S: Sink>(kids: &mut S, name: &MemberName) {
    match name {
        MemberName::Ident(_) | MemberName::Missing(_) => {}
        MemberName::Variable(e) | MemberName::Expr(e) => expr(kids, e),
    }
}

fn push_params<S: Sink>(kids: &mut S, params: &[Param]) {
    for param in params {
        push_param(kids, param);
    }
}

fn push_param<S: Sink>(kids: &mut S, param: &Param) {
    push_attributes(kids, &param.attributes);
    push_types(kids, param.ty.as_ref());
    push_opt(kids, param.default.as_ref());
}

fn push_binding<S: Sink>(kids: &mut S, binding: &ForeachBinding) {
    match &binding.ty {
        ForeachBindingTy::Written(ty) => push_type(kids, ty),
        ForeachBindingTy::Var(_) | ForeachBindingTy::Omitted => {}
    }
}

fn push_types<S: Sink>(kids: &mut S, ty: Option<&Type>) {
    if let Some(ty) = ty {
        push_type(kids, ty);
    }
}

/// A type is no node, and a shape type is the one exception: its fields are a
/// list `nvs fmt` lays out, so its braces need a node of their own to be told
/// from a block's. A shape written inside another type — `?{ a: int }`,
/// `array<{ a: int }>`, a field's own shape — is a node too, and a shape inside a
/// shape is that shape's child.
fn push_type<S: Sink>(kids: &mut S, ty: &Type) {
    match &ty.kind {
        TypeKind::Nullable(inner) | TypeKind::Paren(inner) => push_type(kids, inner),
        TypeKind::Union(members) | TypeKind::Intersection(members) => {
            members.iter().for_each(|member| push_type(kids, member));
        }
        TypeKind::Atom(TypeAtom::Shape(fields)) => push_shape(kids, ty.span, fields),
        TypeKind::Atom(atom) => push_atom(kids, atom),
    }
}

/// A shape's field list over `span`, its braces included. An attribute
/// declaration's body is this node too, so the formatter lays the two out
/// alike.
fn push_shape<S: Sink>(kids: &mut S, span: Span, fields: &[ShapeField]) {
    let start = kids.open();
    for field in fields {
        push_type(kids, &field.ty);
    }
    kids.finish(
        start,
        Head {
            kind: "ShapeType",
            span,
            name: None,
            fields: Fields::default(),
        },
    );
}

/// The shape types written inside an atom that is not one itself.
fn push_atom<S: Sink>(kids: &mut S, atom: &TypeAtom) {
    match atom {
        TypeAtom::Array(Some(inner), key) => {
            key.iter().for_each(|key| push_type(kids, key));
            push_type(kids, inner);
        }
        TypeAtom::ClassRef(inner)
        | TypeAtom::PropertyKey(inner)
        | TypeAtom::PropertyPath(inner)
        | TypeAtom::StringHoles { key: inner, .. } => push_type(kids, inner),
        TypeAtom::CallableSig { params, ret } => {
            params.iter().for_each(|param| push_type(kids, param));
            push_type(kids, ret);
        }
        TypeAtom::Name(_, args) => args.iter().for_each(|arg| push_type(kids, arg)),
        TypeAtom::Shape(_)
        | TypeAtom::Array(None, _)
        | TypeAtom::Null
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
        | TypeAtom::Object
        | TypeAtom::Mixed
        | TypeAtom::SecretMixed
        | TypeAtom::Void
        | TypeAtom::Never
        | TypeAtom::True
        | TypeAtom::False
        | TypeAtom::SingleValueString(_)
        | TypeAtom::SingleValueInt(_)
        | TypeAtom::Member(..)
        | TypeAtom::MemberCase(..)
        | TypeAtom::Iterable
        | TypeAtom::Callable
        | TypeAtom::SelfTy
        | TypeAtom::StaticTy
        | TypeAtom::Parent => {}
    }
}

fn push_method<S: Sink>(kids: &mut S, f: &MethodMember) {
    push_attributes(kids, &f.attributes);
    push_params(kids, &f.params);
    push_types(kids, f.return_type.as_ref());
    if let Some(body) = &f.body {
        push_block(kids, body);
    }
}

fn push_fn<S: Sink>(kids: &mut S, f: &FnExpr) {
    push_params(kids, &f.params);
    push_types(kids, f.return_type.as_ref());
    match &f.body {
        FnBody::Expr(e) => expr(kids, e),
        FnBody::Block(b) => push_block(kids, b),
    }
}

/// One `Case` node for a `case` or the `default` of a `switch`, holding its
/// value and then its statements.
fn switch_case<S: Sink>(kids: &mut S, case: &SwitchCase) {
    let start = kids.open();
    push_opt(kids, case.cond.as_ref());
    for item in case.body.iter() {
        stmt(kids, item);
    }
    kids.finish(
        start,
        Head {
            kind: "Case",
            span: case.span,
            name: None,
            fields: Fields::default(),
        },
    );
}

/// One `PropertyHook` node, holding the hook's attributes, its parameter's
/// default and its body.
fn hook<S: Sink>(kids: &mut S, hook: &PropertyHook) {
    let start = kids.open();
    push_attributes(kids, &hook.attributes);
    if let Some(param) = &hook.param {
        push_param(kids, param);
    }
    match &hook.body {
        None => {}
        Some(PropertyHookBody::Expr(e)) => expr(kids, e),
        Some(PropertyHookBody::Block(b)) => push_block(kids, b),
    }
    kids.finish(
        start,
        Head {
            kind: "PropertyHook",
            span: hook.span,
            name: None,
            fields: Fields::default(),
        },
    );
}

fn push_anon_class<S: Sink>(kids: &mut S, decl: &AnonClassDecl) {
    for item in decl.members.iter() {
        member(kids, item);
    }
}

/// A destructuring target's *keys* are expressions; its leaves are names.
fn push_destructure<S: Sink>(kids: &mut S, target: &DestructureTarget) {
    for element in &target.elements {
        match element {
            DestructureElement::Skip => {}
            DestructureElement::Leaf { key, ty, .. } => {
                push_opt(kids, key.as_ref());
                push_types(kids, ty.as_ref());
            }
            DestructureElement::Nested { key, target, .. } => {
                push_opt(kids, key.as_ref());
                push_destructure(kids, target);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{KINDS, of_source};

    /// The spans of this file a kind literal can appear in, as the `fn` line
    /// that opens each and the one that closes it.
    ///
    /// Everything between `unary_op` and `member` is the parser's own
    /// vocabulary — a [`Field::Word`] rather than a production — so the
    /// productions are several spans and not one. A helper that builds a
    /// node of its own, such as `push_type` or `switch_case`, needs a span.
    ///
    /// [`Field::Word`]: super::Field::Word
    const SPANS: &[(&str, &str)] = &[
        ("pub fn of_source(", "pub fn of_stmts("),
        ("fn stmt<", "fn unary_op("),
        ("fn member<", "fn push_opt<"),
        ("fn push_type<", "fn push_atom<"),
        ("fn switch_case<", "fn push_anon_class<"),
    ];

    /// [`KINDS`] is the productions the match arms answer with, exactly.
    ///
    /// Read off this file's own text because a production is a match arm and
    /// there is nothing else to read: the arms are what the compiler checks
    /// against `#[non_exhaustive]`, and the table is what a consumer indexes.
    /// A new production fails here until it is in both, which is the whole
    /// obligation the table adds.
    #[test]
    fn every_kind_the_walk_answers_with_is_in_the_table() {
        // Only the code above this module: a pattern found in `SPANS` itself
        // would read a span of the tests and miss the walk's arms.
        let whole = include_str!("walk.rs");
        let text = &whole[..whole
            .find("#[cfg(test)]")
            .expect("the file has a test module")];
        let mut answered: BTreeSet<&str> = BTreeSet::new();
        for (open, close) in SPANS {
            let start = text
                .find(open)
                .unwrap_or_else(|| panic!("`{open}` is in this file"));
            let end = text[start..]
                .find(close)
                .unwrap_or_else(|| panic!("`{close}` follows `{open}`"))
                + start;
            for line in text[start..end].lines() {
                if line.trim_start().starts_with("//") {
                    continue;
                }
                for (index, piece) in line.split('"').enumerate() {
                    if index % 2 == 1
                        && piece.starts_with(|c: char| c.is_ascii_uppercase())
                        && piece.chars().all(|c| c.is_ascii_alphabetic())
                    {
                        answered.insert(piece);
                    }
                }
            }
        }
        let table: BTreeSet<&str> = KINDS.iter().copied().collect();
        assert_eq!(
            answered, table,
            "the productions the walk answers with and `KINDS` have gone apart"
        );
        assert!(
            KINDS.windows(2).all(|pair| pair[0] < pair[1]),
            "`KINDS` is sorted, because a consumer finds a production's index by \
             a binary search over it"
        );
    }

    #[test]
    fn a_files_walk_is_every_statement_and_expression_under_it() {
        let tree = of_source("<test>", "<?nvs echo 1 + 2;").expect("parses");
        assert_eq!(tree.kind, "File");
        let kinds: Vec<&str> = tree.descendants().iter().map(|n| n.kind).collect();
        assert_eq!(kinds, ["Echo", "Binary", "Int", "Int"]);
    }

    #[test]
    fn a_method_body_is_reached_through_its_class_and_its_member() {
        let tree = of_source(
            "<test>",
            "<?nvs class C { public function m(): void { echo 1; } }",
        )
        .expect("parses");
        let kinds: Vec<&str> = tree.descendants().iter().map(|n| n.kind).collect();
        assert_eq!(kinds, ["ClassDecl", "Method", "Echo", "Int"]);
    }

    /// How often [`located_within`](super::located_within) asks its caller about
    /// `source`, which has no error.
    fn questions(source: &str) -> usize {
        let mut asked = 0;
        let parsed = super::located_within("<test>", source, &mut |_| {
            asked += 1;
            true
        });
        if let Err(message) = parsed {
            panic!("{message}: {}", source.get(..200).unwrap_or(source));
        }
        asked
    }

    /// Twice the source is at most about twice the work, for each production
    /// that repeats. The questions count the work: there is one per statement
    /// and one per batch of tokens, and a trial that is undone counts its
    /// tokens again.
    #[test]
    #[cfg_attr(miri, ignore = "it parses millions of tokens")]
    fn the_questions_grow_as_the_source_does() {
        const COUNT: usize = 6_000;
        for (before, unit, after) in [
            ("", "$a = 1;", ""),
            ("", "Foo $a = 1;", ""),
            ("", "Foo::bar();", ""),
            ("", "($a || $b) ? f() : g();", ""),
            ("", "[int $a, 'k' => int $b] = $c;", ""),
            ("", "[1, 2, 3];", ""),
            ("", "{ $a = 1; }", ""),
            ("", "if ($a) { f(); }", ""),
            ("", "for (int $i = 0; $i < 1; $i++) { f(); }", ""),
            ("", "for ($i = 0; $i < 1; $i++) { f(); }", ""),
            ("", "try { f(); } finally { g(); }", ""),
            ("", "class A { public int $x = 1; }", ""),
            ("if ($a) { f(); }", " elseif ($b) { g(); }", ""),
            ("switch ($a) {", "case 1: f(); break;", "}"),
            ("$a = [", "1,", "];"),
            ("$a = [", "'k' => [$b],", "];"),
            ("$a = [", "fn() => 1,", "];"),
            ("[", "1,", "];"),
            ("[", "int $a,", "] = $c;"),
            ("[", "'k' => int $a,", "] = $c;"),
            ("[", "[int $a],", "] = $c;"),
            ("f(", "$a,", ");"),
            ("f(", "$a->b < C,", ");"),
            ("f(", "$a->b<C>(1),", ");"),
            ("$a = match ($b) {", "1 => 2,", "};"),
            ("$a = \"", "x {$b} $c ", "\";"),
            ("$f = fn(", "int $a@,", "): int => 1;"),
            ("A", "|A", " $a = 1;"),
            ("", "A|B;", ""),
            ("class A {", "public const int B = 1;", "}"),
            ("class A { public const int B = 1", ", B = 1", "; }"),
            ("class A {", "public int $x { get => 1; }", "}"),
            (
                "class A {",
                "/// text\n#[B(c: 1)] public function f(int $a): int { return 1; }\n",
                "}",
            ),
            ("enum A {", "B,", "}"),
            ("class A implements B", ", B", " {}"),
        ] {
            // An `@` is the number of the copy, for a name that may not repeat.
            let of = |count: usize| {
                let units: String = (0..count)
                    .map(|at| unit.replace('@', &at.to_string()))
                    .collect();
                questions(&format!("<?nvs {before}{units}{after}"))
            };
            let (once, twice) = (of(COUNT), of(2 * COUNT));
            assert!(
                twice <= 2 * once + 8,
                "`{before}{unit}{after}`: {once} questions, and {twice} for twice the source"
            );
        }
    }

    /// The parse and the walk ask nothing more after the first `false`,
    /// whichever question it answers.
    #[test]
    fn a_stopped_parse_asks_nothing_more() {
        let source = format!(
            "<?nvs $a = [{}]; {} class A {{ {} }}",
            "1,".repeat(2_048),
            "f();".repeat(8),
            "/// text\npublic function f(): void { g(); }\n".repeat(8),
        );
        // Each question stops one parse of the whole source, so Miri takes one question in eight.
        for stop_at in (1..=questions(&source)).step_by(if cfg!(miri) { 8 } else { 1 }) {
            let mut asked = 0;
            let parsed = super::located_within("<test>", &source, &mut |_| {
                asked += 1;
                asked < stop_at
            });
            assert_eq!(
                parsed.err().as_deref(),
                Some(super::STOPPED),
                "at {stop_at}"
            );
            assert_eq!(asked, stop_at, "it asked again after a `false`");
        }
    }

    /// A node's children are a list of exactly their number, and so are the
    /// roots of a file's statements.
    #[test]
    fn a_nodes_children_take_exactly_their_room() {
        use super::of_stmts;
        let source = "<?nvs class A {\n\
                      public int $p { get => 1; }\n\
                      const C = 2;\n\
                      public function f(int $x = 1): int { if ($x > 1) { return $this->g($x, [1, 2]); } return 0; }\n\
                      }\n\
                      $x = 1;\n\
                      switch ($x) { case 1: echo 'one'; break; default: echo 'x'; }";
        let tree = of_source("<test>", source).expect("parses");
        assert_eq!(tree.children.capacity(), tree.children.len());
        for node in tree.descendants() {
            assert_eq!(
                node.children.capacity(),
                node.children.len(),
                "a `{}` node's children keep spare room",
                node.kind
            );
        }
        let mut map = nvs_diagnostics::SourceMap::new();
        let id = map.add("<test>", source);
        let parsed = crate::parse(map.file(id), &mut nvs_diagnostics::Diagnostics::new());
        let roots = of_stmts(&parsed.stmts);
        assert_eq!(roots.capacity(), roots.len());
    }

    /// A flat walk lists the tree walk's nodes in the same order, and each
    /// node's children are the tree node's children.
    #[test]
    fn a_flat_walk_lists_the_trees_nodes_in_order() {
        use super::{Flat, Node, flat_of_stmts, of_stmts};
        let source = "<?nvs #[A(x: 1)] class A {\n\
                      public int $p { get => 1; }\n\
                      public function f(int $x = 1): int { if ($x > 1) { return $this->g($x, [1, 2]); } return 0; }\n\
                      }\n\
                      $x = fn(int $y): int => $y + A::C;\n\
                      switch ($x) { case 1: echo 'one'; break; default: echo 'x'; }";
        let mut map = nvs_diagnostics::SourceMap::new();
        let id = map.add("<test>", source);
        let parsed = crate::parse(map.file(id), &mut nvs_diagnostics::Diagnostics::new());
        let roots = of_stmts(&parsed.stmts);
        let tree: Vec<&Node> = roots
            .iter()
            .flat_map(|root| std::iter::once(root).chain(root.descendants()))
            .collect();
        let mut nodes = Vec::new();
        flat_of_stmts(&parsed.stmts, &mut nodes);
        let flat: Vec<Flat<'_>> = Flat::each(&nodes).collect();
        assert_eq!(flat.len(), tree.len());
        for (node, flat) in tree.iter().zip(&flat) {
            assert_eq!(
                (node.kind, node.span, node.name, node.fields),
                (flat.kind, flat.span, flat.name, flat.fields)
            );
            let children: Vec<_> = node.children.iter().map(|c| (c.kind, c.span)).collect();
            let flat_children: Vec<_> = flat.children().map(|c| (c.kind, c.span)).collect();
            assert_eq!(children, flat_children, "a `{}` node's children", node.kind);
        }
    }

    /// A node keeps its scalars in itself, in the production's order, and they
    /// take no more room than the list they replaced.
    #[test]
    fn a_nodes_scalars_are_kept_in_the_node_in_order() {
        use super::{Field, Fields, Node};
        assert!(size_of::<Fields>() <= size_of::<Vec<(&str, Field)>>());
        assert!(
            size_of::<Node>() <= 96,
            "a node is {} bytes",
            size_of::<Node>()
        );
        let tree = of_source("<test>", "<?nvs $a = 1; $a?->b(); $a .= 'x'; true;").expect("parses");
        let scalars: Vec<Vec<(&str, Field)>> = tree
            .descendants()
            .iter()
            .filter(|node| !node.fields.is_empty())
            .map(|node| node.fields.iter().collect())
            .collect();
        assert_eq!(
            scalars,
            [
                vec![("op", Field::Word("Assign")), ("byRef", Field::Flag(false))],
                vec![
                    ("nullsafe", Field::Flag(true)),
                    ("member", Field::Word("written"))
                ],
                vec![
                    ("op", Field::Word("ConcatAssign")),
                    ("byRef", Field::Flag(false))
                ],
                vec![("value", Field::Flag(true))],
            ]
        );
        let assign = tree.descendants()[1];
        assert_eq!(
            (assign.kind, assign.fields.word("op")),
            ("Assign", Some("Assign"))
        );
        assert_eq!(assign.fields.word("byRef"), None);
        assert_eq!(assign.fields.len(), 2);
    }

    #[test]
    fn source_the_compiler_refuses_is_refused_here_with_its_position() {
        let error = of_source("<test>", "<?nvs echo ;").expect_err("does not parse");
        assert!(error.starts_with("line 1, column "), "{error}");
    }
}
