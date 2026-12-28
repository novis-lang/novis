//! `Core\Xml` — the one API for documents, and the node family
//! `rule:core-classes/html-parsing` makes both parsers produce.
//!
//! # One node family, and it is closed at five
//!
//! [`Kind`] is element, text, comment, processing instruction and document, and
//! there is no sixth. `rule:core-classes/html-parsing` decided that the WHATWG
//! parser on `Core\Html` and the strict parser here materialise **the same
//! nodes**, so queries, traversal and the memory story are written once and
//! which door parsed a document does not change what a program can do with it.
//! That is the whole reason the two land in one goal rather than two, and it is
//! why the family is declared here — in the module the tree belongs to — rather
//! than beside either parser.
//!
//! What the family deliberately lacks is the rest of the DOM's inventory:
//! there is no attribute node, no CDATA node, no entity node, no notation node
//! and no document-fragment node. An attribute is a pair on the element that
//! carries it ([`nvs_core_xml_node_attributes`]); a CDATA section is text,
//! because the difference is a spelling of the same characters and a program
//! that could tell them apart would be reading the document's punctuation
//! rather than its content; the other three are the DTD's, and this parser
//! resolves no DTD at all.
//!
//! # The tree materialises and the stream does not
//!
//! The split is stated outright as the one place in `Core` where two shapes of
//! the same subsystem coexist, so it is not read as an exception to
//! `rule:core-api/one-paradigm-per-operation`. [`nvs_core_xml_parse`] is the
//! tree half: it reads the whole document and answers a value a program can
//! walk in any order and any number of times. [`nvs_core_xml_reader`] is the
//! stream half: it answers a walk that holds one node at a time, so a document
//! a program does not want to materialise is read by asking for the next node
//! until there is none. [`nvs_core_xml_writer`] is that half from the other
//! side, building a document a node at a time out of state that is the
//! writer's rather than the caller's — so an unclosed element is refused where
//! it was written instead of reaching a reader. **No operation is available
//! through both** — the doors share the node family and nothing else, so what a
//! shape costs stays a property of the door a program came in through, and a
//! program picks the one that fits how much of the document it needs at once.
//! This paragraph is the split's one statement; no member card re-argues it.
//!
//! Two things a walk deliberately does not carry, resolved toward the narrower
//! surface and recorded here because this is where the split is stated. A walk
//! never answers a `Document` node: that kind is a tree's root, and a reader
//! answers what it has read past rather than something holding the rest. And a
//! closing tag is not a node either, so [`nvs_core_xml_reader_depth`] is how a
//! program tells where an element ended — a depth no greater than an earlier
//! one means everything opened since has closed.
//!
//! # What a parse refuses, by construction
//!
//! There is **no code in this module that resolves an entity**, and that is a
//! stronger statement than a flag defaulting to off. The five predefined
//! entities and numeric character references expand, because they are the
//! document's own characters written another way; every other reference is a
//! `ParseError` naming what was written. A document type declaration is refused
//! whole, so an external subset is never a thing that could have been fetched
//! and an internal subset defines nothing that could be expanded. `Core\Http\Client`
//! is how a program fetches something, and it parses the bytes it got back.
//!
//! The other bound is depth: [`DEPTH_CEILING`] caps how deeply elements may
//! nest, so a document engineered to be deep is refused rather than run at
//! whatever the native stack happens to be. `Core\Json`'s ceiling is the same
//! number for the same reason, and the parse loop here is iterative regardless.
//!
//! # Everything read out of a parsed tree is `tainted`
//!
//! A name, a text, a comment's content and every attribute value answer the
//! `tainted` form, whatever the argument to [`nvs_core_xml_parse`] was — the
//! ordinary rule that what a parser over untrusted bytes produces is untrusted,
//! and the same shape `Core\Jwt::verify` writes. So the parse parameter is
//! [`Qual::Neutral`] rather than [`Qual::Contagious`]: the answer's mark does
//! not depend on the argument's, because it is unconditional.
//!
//! # What this spends
//!
//! Per parse, per `rule:programs/memory-priority`: the materialised tree, which
//! is proportional to the document, attributed to the request that parsed it
//! and released with its arena. The parse itself holds the document once more
//! while it builds — a Rust tree of owned strings, dropped before the member
//! returns. That tree is many times the size of a document of small nodes, so
//! the parse asks the request's budget once per node and once per attribute,
//! and for each doubling of an element's attributes or children before it is
//! made, and stops at the memory limit's `FATAL` rather than build past it.
//!
//! Per streaming walk: for a `string`, the document's own text, held as the
//! caller handed it over rather than copied; for any other source, one
//! [`Window`] — the largest node about twice over, plus one chunk. Then the
//! node [`nvs_core_xml_reader_read`] last answered and the names of the
//! elements open around it — [`DEPTH_CEILING`] of them at the very most. What a
//! walk *builds* is one node, so reading a document ten times larger costs the
//! reader the same, which is the property `rule:core-classes/xml-tree-and-stream`
//! names, `the_reader_holds_one_window_rather_than_the_document` measures for a
//! string and `xml_reader_over_a_file_holds_one_window` for a file.
//!
//! # The way back out of a tree
//!
//! [`nvs_core_xml_node_source`] writes a node's subtree back out as document
//! text, so a program that walked a tree does not have to replay it into a
//! [`WRITER`] a call at a time. That is still not a path from a tree *into* the
//! writer: the writer is written to and never handed a tree, which is what
//! `a_parsed_tree_has_no_path_back_into_execution` holds, and what this member
//! answers is text.
//!
//! It writes **XML rules whichever door parsed the tree**, because a node
//! carries no memory of which parser built it and a flag to pick between the
//! two is the ambiguity `rule:core-classes/html-parsing` retired. Two things
//! follow, and both are that rule's *serialization follows the door* clause
//! read from this side. Every element is written with an end tag rather than as
//! `<a/>`, where [`crate::html`]'s serialiser leaves a void element with no end
//! tag at all: the two spellings are one document to an XML reader, so which is
//! written is this serialiser's own choice, and the long one is the one that
//! does not become an unclosed open tag swallowing the rest of the text when
//! something that is not an XML parser reads it. And a tree holding something
//! XML cannot spell — a name that is not a name, `--` inside a comment, `?>`
//! inside a processing instruction — is refused rather than written, where the
//! WHATWG algorithm recovered from all three on the way in.
//!
//! None of that makes this member a way to produce HTML. What it writes is XML,
//! read by an XML reader; a program that wants markup out of a document it
//! parsed wants `Core\Html::sanitize`, which is the launderer
//! `rule:core-classes/html-sanitize` specifies and the only member that answers
//! `Core\Html\Markup`.
//!
//! **Whitespace between elements is text**, and that is what the document says
//! rather than a hole in the tree. A pretty-printed document has a text node
//! between every pair of siblings, exactly as the XML it is says it does, and
//! dropping them would be a guess about which whitespace mattered — the guess
//! `rule:errors/ambiguous-input-refused` is the general answer to.
//!
//! # A name is as written, and what its prefix means sits beside it
//!
//! [`nvs_core_xml_node_name`] answers `x:a`: the document's own spelling,
//! prefix and all, which is what [`nvs_core_xml_node_source`] has to write back
//! out. What the prefix *means* is [`nvs_core_xml_node_namespace_uri`] — the
//! URI the nearest enclosing `xmlns:x` bound it to, the default `xmlns` for a
//! name written without a prefix, and `null` where nothing bound it or where
//! the binding is the empty one that undeclares. The `xml` prefix answers
//! [`XML_NAMESPACE`], which no document may rebind.
//!
//! **Every element resolves its own while it is being built**, and carries the
//! answer. A node holds its children and no parent, so an element has no way
//! back up to the declaration that covers it, and a parent link would be a
//! reference cycle in a refcounted tree — but both doors hold the scope on the
//! way down, [`instance_polled`] as the declarations it carries into the subtree it
//! is building and a reader as the ones it keeps per open element beside their
//! names. So a lookup is a slot read, and the two doors answer alike.
//!
//! **What it spends**, per `rule:programs/memory-priority`: one slot on every
//! node, and one string per element that is in a namespace — O(nodes in the
//! document), beside a tree whose names and text already are, and released
//! with it.

mod selector;

pub use selector::validate as validate_selector;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;

use nvs_runtime::{Ctx, Fault, NvsArray, NvsStr, ObjHeader, OwnedValue, ThrownClass, Value};

use crate::byte_source::ByteSource;
use crate::encoding::StreamDecoder;
use crate::registry::{
    CaseDoc, ClassDoc, Const, CoreClass, CoreEnum, CoreMethod, CoreOption, CoreTy, EnumDoc,
    ErrorDoc, MethodDoc, ParamDoc, Qual, TextOrigin,
};

// ============================================================================
// Registration — this class's rows, its node family, and where its symbols live
// ============================================================================

/// `Core\Xml`'s fully-qualified name, written once so the registry row and
/// every message quoting it cannot drift apart.
pub(crate) const NAME: &str = r"Core\Xml";

/// `Core\Xml\Node`'s fully-qualified name, for [`NODE`] and for the return
/// position that carries one.
pub(crate) const NODE_NAME: &str = r"Core\Xml\Node";

/// `Core\Xml\Node::Kind`'s fully-qualified name, for [`KIND`] and for the return
/// position that carries one.
pub(crate) const KIND_NAME: &str = r"Core\Xml\Node::Kind";

/// `Core\Xml\Reader`'s fully-qualified name, for [`READER`] and for the return
/// position that carries one.
pub(crate) const READER_NAME: &str = r"Core\Xml\Reader";

/// `Core\Xml\Writer`'s fully-qualified name, for [`WRITER`] and for the return
/// position that carries one.
pub(crate) const WRITER_NAME: &str = r"Core\Xml\Writer";

/// `Core\Xml`'s registry rows — its three front doors, two of them the
/// stream half's: the parse that materialises a whole document, the reader that
/// walks one a node at a time, and the writer that builds one a node at a time.
/// They answer the same family and share no operation, which is
/// `rule:core-classes/xml-tree-and-stream` and the paragraph in the module doc
/// above.
///
/// The XML document class, next after `Core\Html` because the two are one
/// subsystem: `rule:core-classes/html-parsing` makes both parsers produce
/// the node family below, so which door parsed a document does not change
/// what a program can do with it. The tree half is what is registered —
/// [`crate::xml`] owns the split and why the streaming half is not a mode of
/// this one.
// rank: 1050
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "parse",
            names: &["document"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Instance(NODE_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_parse",
            doc: Some(&PARSE_DOC),
        },
        CoreMethod {
            name: "reader",
            names: &["document"],
            // A `string` stays an arm beside every forward source
            // (`rule:core-api/a-member-takes-the-source-the-program-holds`).
            // Each arm is `Neutral`, as `parse`'s is: every text the walk
            // gives is `tainted`, whatever it read.
            params: &[CoreTy::Union(&[
                CoreTy::Text(Qual::Neutral),
                CoreTy::Alias(
                    r"Core\Bytes::Source",
                    &CoreTy::Union(&[
                        CoreTy::Blob(Qual::Neutral),
                        CoreTy::Instance(crate::io::FILE_NAME),
                        CoreTy::Instance(crate::request::PART_NAME),
                        CoreTy::Instance(crate::request::BODY_STREAM_NAME),
                    ]),
                ),
                CoreTy::Alias(
                    r"Core\Bytes::Chunks",
                    &CoreTy::Iterated(&CoreTy::TaintedBytes),
                ),
            ])],
            defaults: &[],
            return_ty: CoreTy::Instance(READER_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_reader",
            doc: Some(&READER_DOC),
        },
        CoreMethod {
            name: "writer",
            names: &[],
            params: &[CoreTy::Options(WRITER_OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::Instance(WRITER_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_writer",
            doc: Some(&WRITER_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Xml\Writer`'s class card — `rule:core-api/reference-card`.
const WRITER_CARD: ClassDoc = ClassDoc {
    short: "Builds a new XML document one node at a time. `Core\\Xml::writer` returns a writer. \
            `startDocument` begins the document, and `endDocument` returns it as a string. \
            Between them, `startElement` and `endElement` open and close each element. The \
            writer escapes every text and every attribute value for you, and it throws a \
            `LogicError` for any call that would make the document invalid.",
};

/// `Core\Xml`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Reads and writes XML documents. `parse` reads a whole document into a tree of \
            `Core\\Xml\\Node` objects. `reader` returns the nodes of a document one at a time and \
            does not build a tree. `writer` builds a new document one node at a time, and escapes \
            every text for you.",
};

/// `Core\Xml::parse`'s reference card — `rule:core-api/reference-card`.
const PARSE_DOC: MethodDoc = MethodDoc {
    short: "Reads a whole XML document and returns its document node. A document that is not \
            well-formed throws a `ParseError`. Nothing is repaired or guessed. \
            `Core\\Html::parse` returns the same kind of tree, and repairs broken HTML instead of \
            throwing.",
    params: &[ParamDoc {
        name: "document",
        desc: "The document text. The five predefined entities, such as `&amp;`, and numeric \
               character references, such as `&#65;`, are expanded. Any other entity reference \
               throws a `ParseError`. Nothing is loaded from a file or from the network.",
        shape: &[],
    }],
    ret: "The document node. Its children are the root element and any comments or processing \
          instructions next to it. Every string you read from the tree is `tainted`, which means \
          it came from outside the program. This is true even when `$document` was not tainted.",
    errors: &[ErrorDoc {
        error: "ParseError",
        desc: "The document is not well-formed. For example: a tag is never closed or is closed \
               with a different name, there is more than one root element, an attribute is \
               written twice, or an entity reference is not one of the predefined ones. A \
               document type declaration also throws, and so do elements nested more than 1024 \
               levels deep.",
    }],
};

/// [`NODE`]'s slots, in declaration order.
const KIND_SLOT: usize = 0;
/// See [`KIND_SLOT`].
const NAME_SLOT: usize = 1;
/// See [`KIND_SLOT`].
const TEXT_SLOT: usize = 2;
/// See [`KIND_SLOT`].
const ATTRIBUTES_SLOT: usize = 3;
/// See [`KIND_SLOT`].
const CHILDREN_SLOT: usize = 4;
/// See [`KIND_SLOT`].
const NAMESPACE_SLOT: usize = 5;

/// `rule:core-classes/html-parsing`'s one node family, as the value a program
/// holds — the questions a walk asks, over the slots a parse filled, and no
/// static member at all, because a node is only ever produced by a parse.
///
/// Most members are a slot read: the document has been read by the time a node
/// exists, so there is nothing left to compute and nothing left to fail. Which
/// slots carry anything depends on the node's [`Kind`], and each member's card
/// says which — a text node has no attributes and an element carries no text of
/// its own, both of which are answers rather than errors.
///
/// Four members walk the subtree. [`nvs_core_xml_node_source`] writes it back
/// out, and throws for a tree XML cannot write. [`nvs_core_xml_node_find`],
/// [`nvs_core_xml_node_find_all`] and [`nvs_core_xml_node_text_content`] share
/// [`selector::descend`], and the first two throw for a malformed selector.
/// There is no index: one built by a parse would cost every parse for the few
/// lookups a program makes.
///
/// The node family itself, memberless of statics and produced only by a
/// parse. Beside its class for `Core\Html`'s own
/// reason: this is the value both parsers answer with.
// rank: 1060
pub(crate) const NODE: CoreClass = CoreClass {
    properties: &[],
    name: NODE_NAME,
    doc: Some(&NODE_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "kind",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Enum(KIND_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_node_kind",
            doc: Some(&KIND_DOC),
        },
        CoreMethod {
            name: "name",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::TaintedStr,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_node_name",
            doc: Some(&NAME_DOC),
        },
        CoreMethod {
            name: "namespaceUri",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::TaintedStr),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_node_namespace_uri",
            doc: Some(&NAMESPACE_URI_DOC),
        },
        CoreMethod {
            name: "text",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::TaintedStr,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_node_text",
            doc: Some(&TEXT_DOC),
        },
        CoreMethod {
            name: "attributes",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::TaintedStr),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_node_attributes",
            doc: Some(&ATTRIBUTES_DOC),
        },
        CoreMethod {
            name: "children",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Instance(NODE_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_node_children",
            doc: Some(&CHILDREN_DOC),
        },
        // Both selectors are `Qual::Sink`, as `Core\Regex::compile`'s pattern
        // is: a selector a request wrote picks which element the program reads.
        CoreMethod {
            name: "find",
            names: &["selector"],
            params: &[CoreTy::Text(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Instance(NODE_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_node_find",
            doc: Some(&FIND_DOC),
        },
        CoreMethod {
            name: "findAll",
            names: &["selector"],
            params: &[CoreTy::Text(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Instance(NODE_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_node_find_all",
            doc: Some(&FIND_ALL_DOC),
        },
        CoreMethod {
            name: "textContent",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::TaintedStr,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_node_text_content",
            doc: Some(&TEXT_CONTENT_DOC),
        },
        CoreMethod {
            name: "source",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::TaintedStr,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_node_source",
            doc: Some(&SOURCE_DOC),
        },
    ],
    slots: &[
        "kind",
        "name",
        "text",
        "attributes",
        "children",
        "namespace",
    ],
    constants: &[],
};

/// `Core\Xml\Node`'s class card — `rule:core-api/reference-card`.
const NODE_CARD: ClassDoc = ClassDoc {
    short: "One node of a document tree. `Core\\Xml::parse` and `Core\\Html::parse` return the \
            document node, and you reach the other nodes through `children`, `find` and \
            `findAll`. A node is an element, \
            a text, a comment, a processing instruction or the document itself, and `kind` tells \
            you which. Every string you read from a node is `tainted`, because it came from \
            outside the program.",
};

/// `Core\Xml\Node::kind`'s reference card — `rule:core-api/reference-card`.
const KIND_DOC: MethodDoc = MethodDoc {
    short: "Returns what kind of node this is: an element, a text, a comment, a processing \
            instruction or the document. Compare it with a `Core\\Xml\\Node::Kind` case, for \
            example to skip everything that is not an element.",
    params: &[],
    ret: "A `Core\\Xml\\Node::Kind` case. There are exactly five cases, so a `match` over them \
          covers every node.",
    errors: &[],
};

/// `Core\Xml\Node::name`'s reference card — `rule:core-api/reference-card`.
const NAME_DOC: MethodDoc = MethodDoc {
    short: "Returns the name of this node. For an element, this is the tag name. For a processing \
            instruction, it is the target, such as `print` in `<?print fast?>`. A text node, a \
            comment and the document have no name, so they return an empty string.",
    params: &[],
    ret: "A `tainted` string. The name is written as in the document, with its prefix: for \
          `<x:a/>` the result is `x:a`. To find the namespace of the prefix, use `namespaceUri`.",
    errors: &[],
};

/// `Core\Xml\Node::namespaceUri`'s reference card — `rule:core-api/reference-card`.
const NAMESPACE_URI_DOC: MethodDoc = MethodDoc {
    short: "Returns the namespace URI of this element. For `<x:item>`, the URI comes from the \
            nearest `xmlns:x` declaration on the element or above it. For a name without a \
            prefix, it comes from the nearest `xmlns` declaration. An inner declaration replaces \
            an outer one. The prefix `xml` always has the URI \
            `http://www.w3.org/XML/1998/namespace`.",
    params: &[],
    ret: "A `tainted` string, or `null`. The result is `null` for a node that is not an element, \
          for an element that no declaration covers, and for an element under `xmlns=\"\"`. The \
          name does not change: `name` still returns `x:item`.",
    errors: &[],
};

/// `Core\Xml\Node::text`'s reference card — `rule:core-api/reference-card`.
const TEXT_DOC: MethodDoc = MethodDoc {
    short: "Returns the text of this node. For a text node, this is its characters. For a comment, \
            it is the text between `<!--` and `-->`. For a processing instruction such as \
            `<?print fast?>`, it is the part after the name, here `fast`. An element and the \
            document return an empty string. Use `textContent` to read all the text inside them.",
    params: &[],
    ret: "A `tainted` string. Entities such as `&amp;` and character references such as `&#98;` \
          become the character they stand for. The text inside `<![CDATA[` and `]]>` is returned \
          as it is written.",
    errors: &[],
};

/// `Core\Xml\Node::attributes`'s reference card — `rule:core-api/reference-card`.
const ATTRIBUTES_DOC: MethodDoc = MethodDoc {
    short: "Returns the attributes of this element, in the order the document wrote them. For \
            a node that is not an element, the array is empty.",
    params: &[],
    ret: "An array keyed by attribute name. The name is written as in the document, with its \
          prefix, such as `xml:lang`. Entities such as `&amp;` are expanded in the value. A tab or \
          a line break written inside the value becomes a space, as XML requires. The values are \
          `tainted`.",
    errors: &[],
};

/// `Core\Xml\Node::children`'s reference card — `rule:core-api/reference-card`.
const CHILDREN_DOC: MethodDoc = MethodDoc {
    short: "Returns the children of this node, in the order of the document. For the document \
            node, this is the root element and any comment or processing instruction beside it. \
            For an element, it is everything between its start tag and its end tag. A text, a \
            comment and a processing instruction have no children, so the array is empty.",
    params: &[],
    ret: "An array with one `Core\\Xml\\Node` per child. The spaces and line breaks between two \
          elements are text nodes, and they are in the array too.",
    errors: &[],
};

/// The one parameter `find` and `findAll` take.
const SELECTOR_PARAM: ParamDoc = ParamDoc {
    name: "selector",
    desc: "A CSS selector. You can use a tag name (`h2`), `*` for any element, `#id`, `.class`, \
           `[name]` and `[name=value]`. Write them together to test one element, as in \
           `h2.note[lang=en]`. A space finds an element at any depth inside another, as in \
           `nav a`. `>` finds a direct child, as in `ul > li`. Other CSS selectors are not \
           allowed. A selector has at most 64 parts. Write HTML tag names in lower case.",
    shape: &[],
};

/// The one error `find` and `findAll` throw.
const SELECTOR_ERROR: ErrorDoc = ErrorDoc {
    error: "RuntimeError",
    desc: "The selector is not valid. If you write such a selector as a string literal, the \
           program does not compile.",
};

/// `Core\Xml\Node::find`'s reference card — `rule:core-api/reference-card`.
const FIND_DOC: MethodDoc = MethodDoc {
    short: "Returns the first element inside this node that matches a CSS selector. The first \
            element is the one whose start tag comes first. This node itself is not searched. So \
            `nav a` finds a link only if the `nav` element is inside this node too.",
    params: &[SELECTOR_PARAM],
    ret: "The element, or `null` if nothing matches. To read its text in one line, write \
          `$page->find('h1')?->textContent()`.",
    errors: &[SELECTOR_ERROR],
};

/// `Core\Xml\Node::findAll`'s reference card — `rule:core-api/reference-card`.
const FIND_ALL_DOC: MethodDoc = MethodDoc {
    short: "Returns every element inside this node that matches a CSS selector. This node itself \
            is not searched. So `nav a` finds links only if the `nav` element is inside this node \
            too.",
    params: &[SELECTOR_PARAM],
    ret: "An array of the matching elements, in the order of the document. Each element is in it \
          once. If nothing matches, the array is empty.",
    errors: &[SELECTOR_ERROR],
};

/// `Core\Xml\Node::textContent`'s reference card — `rule:core-api/reference-card`.
const TEXT_CONTENT_DOC: MethodDoc = MethodDoc {
    short: "Returns all the text inside this node, at every depth, joined in the order of the \
            document. For `<p>Hello <b>world</b></p>`, the result is `Hello world`. `text` \
            returns only the text of one node.",
    params: &[],
    ret: "A `tainted` string. The spaces and line breaks of the document are kept. Comments and \
          processing instructions are left out. The content of a `<script>` or `<style>` element \
          is text too. For a node that is not an element or the document, the result is the same \
          as `text`.",
    errors: &[],
};

/// `Core\Xml\Node::source`'s reference card — `rule:core-api/reference-card`.
const SOURCE_DOC: MethodDoc = MethodDoc {
    short: "Returns this node and everything inside it as XML text. Use it to write a document, or \
            one part of it, back out after you read it. Every element is written with an end tag, \
            so `<e/>` is written as `<e></e>`. The XML rules apply, also to a tree from \
            `Core\\Html::parse`.",
    params: &[],
    ret: "A `tainted` string, with no XML declaration at the start. In text, `&`, `<` and `>` are \
          escaped. In an attribute value, `\"`, a tab and a line break are escaped too. When you \
          parse the result, you get the same tree again.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "The tree contains something XML cannot write: a name that is not a valid XML name, \
               a comment that contains `--` or ends with `-`, a processing instruction that \
               contains `?>`, or a character XML does not allow. Only a tree from \
               `Core\\Html::parse` can contain these, because `Core\\Xml::parse` does not accept \
               them.",
    }],
};

/// `rule:core-classes/html-parsing`'s node family, as the closed enum a program
/// compares against.
///
/// The integers are each case's own constant, per `CoreEnum::cases`, and they
/// are ABI: [`Kind::ordinal`] writes one into a node's [`KIND_SLOT`] and
/// `Core\Xml\Node::kind` reads it straight back out, so a case is appended and
/// never inserted. `element_text_comment_processing_instruction_and_document_are_the_whole_family`
/// holds this roster and [`Kind::ALL`] together.
pub(crate) const KIND: CoreEnum = CoreEnum {
    name: KIND_NAME,
    cases: &[
        ("Element", 0),
        ("Text", 1),
        ("Comment", 2),
        ("ProcessingInstruction", 3),
        ("Document", 4),
    ],
    doc: Some(&KIND_ENUM_DOC),
};

/// [`KIND`]'s reference card — `rule:core-api/reference-card`.
const KIND_ENUM_DOC: EnumDoc = EnumDoc {
    short: "The kind of a node in a parsed document. There are exactly five kinds. \
            `Core\\Xml::parse`, `Core\\Html::parse` and `Core\\Xml\\Reader` all return nodes of \
            these kinds, so code that checks the kind works the same with each of them.",
    cases: &[
        CaseDoc {
            name: "Element",
            desc: "A tag and its content. It is the only kind that has attributes.",
        },
        CaseDoc {
            name: "Text",
            desc: "Character data. A CDATA section also gives a text node, because it contains the \
                   same characters written in another way.",
        },
        CaseDoc {
            name: "Comment",
            desc: "A comment, such as `<!-- … -->`. Comments are kept in the tree, because they are \
                   part of the document.",
        },
        CaseDoc {
            name: "ProcessingInstruction",
            desc: "A processing instruction, such as `<?target data?>`. Its target is the node's \
                   name, and its data is the node's text. The XML declaration is not a processing \
                   instruction.",
        },
        CaseDoc {
            name: "Document",
            desc: "The root of the tree that a parse returns. It is never a child of another node. \
                   A parse returns it directly, and you reach every other node through it.",
        },
    ],
};

/// `Core\Xml\Reader`'s registry rows — the stream half of `Core\Xml`, which is a walk
/// over a document and nothing else.
///
/// Two members, and the tree's are not among them: `read` advances the walk and
/// answers what it read, and `depth` says how deeply nested that was. That
/// disjointness is `rule:core-classes/xml-tree-and-stream` — the family is
/// shared, the operations are not — and it is why this is a second class rather
/// than a mode on [`CLASS`].
///
/// The other door onto that family: the stream half, beside the tree half
/// because the two are one subsystem in two
/// shapes. `rule:core-classes/xml-tree-and-stream` is why it is a class of
/// its own and not a mode on the row above — the family is shared and no
/// operation is, so which shape a program uses is settled at the door.
// rank: 1070
pub(crate) const READER: CoreClass = CoreClass {
    properties: &[],
    name: READER_NAME,
    doc: Some(&READER_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "read",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Instance(NODE_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_reader_read",
            doc: Some(&READ_DOC),
        },
        CoreMethod {
            name: "depth",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_reader_depth",
            doc: Some(&DEPTH_DOC),
        },
    ],
    slots: &[
        "document", "cursor", "depth", "stack", "open", "rooted", "scopes", "window",
    ],
    constants: &[],
};

/// `Core\Xml::reader`'s reference card — `rule:core-api/reference-card`.
const READER_DOC: MethodDoc = MethodDoc {
    short: "Returns a reader that reads `$document` one node at a time. Call `read` \
            until it returns `null`. The reader does not build a tree. \
            It keeps the current node and the names of the elements that are open. This call \
            reads nothing yet. The first `read` reads the first node.",
    params: &[ParamDoc {
        name: "document",
        desc: "The document. It can be a `string`, `bytes`, an open `Core\\IO\\File`, an \
               upload, the request body, or a list or stream of `bytes` chunks. The reader \
               reads a file or a stream a little at a time, so a document of any size uses \
               the same memory. Bytes must be UTF-8, or UTF-16 with a byte order mark. Entity \
               references are handled the same way as in `Core\\Xml::parse`.",
        shape: &[],
    }],
    ret: "A reader. Its first `read` returns the first node of the document.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The file is already closed.",
    }],
};

/// `Core\Xml\Reader`'s class card — `rule:core-api/reference-card`.
const READER_CARD: ClassDoc = ClassDoc {
    short: "Goes through an XML document one node at a time. `Core\\Xml::reader` returns a \
            reader. Each call to `read` returns the next node, and `null` at the end of the \
            document. The reader does not build a tree, so a large document does not need a lot \
            of memory. `depth` tells you how deeply the current node is nested.",
};

/// `Core\Xml\Reader::read`'s reference card — `rule:core-api/reference-card`.
const READ_DOC: MethodDoc = MethodDoc {
    short: "Reads the next node of the document and returns it. At the end of the document, it \
            returns `null`. An element is returned when its opening tag is read. It has its name \
            and its attributes, but no children. The nodes inside it are returned by the next \
            calls to `read`. A closing tag is not a node, so use `depth` to see where an element \
            ends.",
    params: &[],
    ret: "The next node: an element, a text, a comment or a processing instruction. The result is \
          `null` at the end of the document. Every string you read from the node is `tainted`, \
          because it came from outside the program.",
    errors: &[ErrorDoc {
        error: "ParseError",
        desc: "The document is not well-formed at the place the reader has reached. \
               `Core\\Xml::parse` throws the same errors. The nodes before that place were \
               already returned. The reader does not move past the error, so the next `read` \
               throws the same error again. A document read from bytes also throws this error \
               when its bytes are not UTF-8 or UTF-16, or when it declares another encoding.",
    }],
};

/// `Core\Xml\Reader::depth`'s reference card — `rule:core-api/reference-card`.
const DEPTH_DOC: MethodDoc = MethodDoc {
    short: "Returns how deeply the node that `read` returned last is nested. The root element has \
            depth `0`. A node inside the root element has depth `1`, and each level adds one. A \
            closing tag is not a node, so the depth is how you see where an element ends. When \
            the depth is the same as or smaller than an earlier element's depth, that element is \
            closed.",
    params: &[],
    ret: "A whole number. It is `0` before the first `read`, and `0` again after `read` returns \
          `null`.",
    errors: &[],
};

/// [`READER`]'s slots, in declaration order.
const DOCUMENT_SLOT: usize = 0;
/// See [`DOCUMENT_SLOT`].
const CURSOR_SLOT: usize = 1;
/// See [`DOCUMENT_SLOT`].
const DEPTH_SLOT: usize = 2;
/// See [`DOCUMENT_SLOT`].
const STACK_SLOT: usize = 3;
/// See [`DOCUMENT_SLOT`].
const OPEN_SLOT: usize = 4;
/// See [`DOCUMENT_SLOT`].
const ROOTED_SLOT: usize = 5;
/// See [`DOCUMENT_SLOT`].
const SCOPES_SLOT: usize = 6;
/// The key the walk's [`Window`] is filed under, for a byte source, and `null`
/// for a `string`. Then [`DOCUMENT_SLOT`] has the value
/// [`ByteSource::from_arg`] gave, and [`CURSOR_SLOT`] is unused.
const WINDOW_SLOT: usize = 7;

/// `Core\Xml\Writer`'s registry rows — the other half of the stream, which
/// builds a document a node at a time and never holds one to walk.
///
/// **Every one of these is a write, and none of them is a question**, which is
/// the disjointness `rule:core-classes/xml-tree-and-stream` asks for read from
/// the writing side: the tree's members answer what a node holds, and nothing
/// here answers anything until the document is finished. `writeText` is the
/// member the family would have called `text`, named apart rather than shared —
/// reading a node's text and writing character data are two operations, and a
/// spelling they had in common is exactly what the rule forbids.
///
/// PHP spells every construct twice, as a `start_`/`end_` pair and as a
/// `write_` shortcut. `rule:core-api/one-paradigm-per-operation` keeps one of
/// each, chosen by the construct: **the pair where it can contain other nodes**
/// — the document and an element — and **the single call where it cannot** — an
/// attribute, a comment, a CDATA section, a processing instruction and the
/// document type declaration.
///
/// The stream half's other door, beside the reader for the reason the
/// reader sits beside the tree: reading a document a node at a time and
/// building one a node at a time are the two halves of one shape, and
/// `rule:core-classes/xml-tree-and-stream` is what keeps neither of them
/// reachable through the other.
// rank: 1080
pub(crate) const WRITER: CoreClass = CoreClass {
    properties: &[],
    name: WRITER_NAME,
    doc: Some(&WRITER_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "startDocument",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_writer_start_document",
            doc: Some(&START_DOCUMENT_DOC),
        },
        CoreMethod {
            name: "endDocument",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_xml_writer_end_document",
            doc: Some(&END_DOCUMENT_DOC),
        },
        CoreMethod {
            name: "startElement",
            names: &["name"],
            params: &[CoreTy::Text(Qual::Launder)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_writer_start_element",
            doc: Some(&START_ELEMENT_DOC),
        },
        CoreMethod {
            name: "endElement",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_writer_end_element",
            doc: Some(&END_ELEMENT_DOC),
        },
        CoreMethod {
            name: "writeText",
            names: &["text"],
            params: &[CoreTy::Text(Qual::Launder)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_writer_write_text",
            doc: Some(&CONTENT_DOC),
        },
        CoreMethod {
            name: "writeAttribute",
            names: &["name", "value"],
            params: &[CoreTy::Text(Qual::Launder), CoreTy::Text(Qual::Launder)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_writer_write_attribute",
            doc: Some(&ATTRIBUTE_DOC),
        },
        CoreMethod {
            name: "writeComment",
            names: &["text"],
            params: &[CoreTy::Text(Qual::Launder)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_writer_write_comment",
            doc: Some(&COMMENT_DOC),
        },
        CoreMethod {
            name: "writeCdata",
            names: &["text"],
            params: &[CoreTy::Text(Qual::Launder)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_writer_write_cdata",
            doc: Some(&CDATA_DOC),
        },
        CoreMethod {
            name: "writeInstruction",
            names: &["target", "data"],
            // Sinks, unlike the members above: XML escapes nothing inside an
            // instruction, and its data is an instruction to the program that
            // reads the document, such as an `xml-stylesheet`'s `href`.
            params: &[CoreTy::Text(Qual::Sink), CoreTy::Text(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_writer_write_instruction",
            doc: Some(&INSTRUCTION_DOC),
        },
        CoreMethod {
            name: "writeDoctype",
            names: &["name"],
            params: &[CoreTy::Text(Qual::Launder)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_xml_writer_write_doctype",
            doc: Some(&DOCTYPE_DOC),
        },
    ],
    slots: &[
        "written",
        "stack",
        "open",
        "tag",
        "attributes",
        "indent",
        "mixed",
        "state",
        "rooted",
        "typed",
    ],
    constants: &[],
};

/// `Core\Xml::writer`'s options — `xmlwriter_set_indent` and
/// `xmlwriter_set_indent_string` as the one thing they are.
///
/// A bag rather than two calls that mutate the writer, per
/// `rule:core-api/shape-rules` R3, which is also what removes the state PHP has
/// in which indenting is on with nothing to indent with. The default is the
/// empty string and it means no indenting at all, so the one option carries
/// both questions and there is no second one to disagree with it.
///
/// [`Qual::Neutral`] because a writer carries no qualifier at all: what this
/// answers is an object, and the option is checked to be whitespace before
/// anything holds it, so there is nothing an argument's mark could travel into.
const WRITER_OPTIONS: &[CoreOption] = &[CoreOption {
    name: "indent",
    ty: CoreTy::Text(Qual::Neutral),
    default: Const::Str(""),
}];

/// `Core\Xml::writer`'s reference card — `rule:core-api/reference-card`.
const WRITER_DOC: MethodDoc = MethodDoc {
    short: "Returns a writer that builds an XML document one node at a time. The writer \
            remembers which elements are open, so `endElement` needs no \
            name. Ending the document while an element is still open throws a `LogicError`. \
            Every method that takes text escapes it, so you never escape text \
            yourself.",
    params: &[ParamDoc {
        name: "indent",
        desc: "The text for one level of indentation, such as two spaces. The default is `\"\"`, \
               which means no indentation. It may contain only whitespace. The writer never adds \
               indentation next to text content, because that would change the text.",
        shape: &[],
    }],
    ret: "A new writer with an empty document. Call `startDocument` first.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "`indent` contains a character that is not whitespace.",
    }],
};

/// `Core\Xml\Writer::startDocument`'s reference card —
/// `rule:core-api/reference-card`.
const START_DOCUMENT_DOC: MethodDoc = MethodDoc {
    short: "Starts the document and writes the XML declaration \
            `<?xml version=\"1.0\" encoding=\"UTF-8\"?>`. Call it first, before any other method. \
            A writer writes one document, so you call this once.",
    params: &[],
    ret: "Nothing. After this call, you can write the root element.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "The document is already started. The document is already finished with \
               `endDocument`.",
    }],
};

/// `Core\Xml\Writer::endDocument`'s reference card —
/// `rule:core-api/reference-card`.
const END_DOCUMENT_DOC: MethodDoc = MethodDoc {
    short: "Finishes the document and returns it as a string. Every element must be closed \
            first. So the string this method returns is always a document that an XML parser \
            can read.",
    params: &[],
    ret: "The whole document as a `string`. The string is not `tainted`, because the writer \
          escaped every text and checked every name. After this call, every other method of the \
          writer throws an error.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "An element is still open. No root element was written. The document was not \
               started with `startDocument`. The document is already finished.",
    }],
};

/// `Core\Xml\Writer::startElement`'s reference card —
/// `rule:core-api/reference-card`.
const START_ELEMENT_DOC: MethodDoc = MethodDoc {
    short: "Opens an element, such as `<order>`. Everything you write until the matching \
            `endElement` goes inside it. Call `writeAttribute` right after this method to add \
            attributes to the element.",
    params: &[ParamDoc {
        name: "name",
        desc: "The element's name, such as `order` or `atom:link`. It must be a valid XML name. \
               The writer does not escape it.",
        shape: &[],
    }],
    ret: "Nothing. The element is open, and the next calls write inside it.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "The name is not a valid XML name. The root element is already written and closed. \
               1024 elements are already open inside each other. The document is not open.",
    }],
};

/// `Core\Xml\Writer::endElement`'s reference card —
/// `rule:core-api/reference-card`.
const END_ELEMENT_DOC: MethodDoc = MethodDoc {
    short: "Closes the element that `startElement` opened last. You do not pass a name, because \
            the writer remembers which elements are open. So the end tags always match the start \
            tags.",
    params: &[],
    ret: "Nothing. An empty element is written as `<a/>`. An element with something inside is \
          closed with `</a>`.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "No element is open. The document is not open.",
    }],
};

/// `Core\Xml\Writer::writeText`'s reference card — `rule:core-api/reference-card`.
const CONTENT_DOC: MethodDoc = MethodDoc {
    short: "Writes text inside the open element. The writer escapes it: `&` becomes `&amp;`, `<` \
            becomes `&lt;` and `>` becomes `&gt;`. A parser reads back exactly the text you \
            wrote, so the text can never add an element or an attribute.",
    params: &[ParamDoc {
        name: "text",
        desc: "The text to write. It can contain any character XML allows, including `<`, `&` \
               and quotes. A `tainted` text is allowed, because the writer escapes it.",
        shape: &[],
    }],
    ret: "Nothing. After this call, the writer does not indent inside this element, because \
          added whitespace would change the text.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "No element is open. The text contains a control character that XML cannot write. \
               The document is not open.",
    }],
};

/// `Core\Xml\Writer::writeAttribute`'s reference card —
/// `rule:core-api/reference-card`.
const ATTRIBUTE_DOC: MethodDoc = MethodDoc {
    short: "Adds one attribute to the element that `startElement` opened last. Call it right after \
            `startElement`, before you write anything inside the element. The writer escapes the \
            value, so a value can contain quotes, `<`, `&` and line breaks.",
    params: &[
        ParamDoc {
            name: "name",
            desc: "The attribute's name, such as `id` or `xml:lang`. It must be a valid XML name.",
            shape: &[],
        },
        ParamDoc {
            name: "value",
            desc: "The attribute's value. When a parser reads the document, it gets back exactly \
                   this text. A `tainted` value is allowed, because the writer escapes it.",
            shape: &[],
        },
    ],
    ret: "Nothing. The attribute is written in the element's start tag.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "Something was already written inside the element, or no element is open. The \
               element already has an attribute with this name. The name is not a valid XML name. \
               The value contains a control character that XML cannot write. The document is not \
               open.",
    }],
};

/// `Core\Xml\Writer::writeComment`'s reference card — `rule:core-api/reference-card`.
const COMMENT_DOC: MethodDoc = MethodDoc {
    short: "Writes an XML comment, such as `<!-- note -->`. You can write it before the root \
            element, inside an element, or after the root element is closed.",
    params: &[ParamDoc {
        name: "text",
        desc: "The comment's text. It is written unchanged, because XML cannot escape anything \
               inside a comment. It cannot contain `--`, and it cannot end with `-`.",
        shape: &[],
    }],
    ret: "Nothing. The comment is written at the place the writer has reached.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "The text contains `--` or ends with `-`. The text contains a control character \
               that XML cannot write. The document is not open.",
    }],
};

/// `Core\Xml\Writer::writeCdata`'s reference card — `rule:core-api/reference-card`.
const CDATA_DOC: MethodDoc = MethodDoc {
    short: "Writes text inside the open element as a CDATA section, such as \
            `<![CDATA[a < b]]>`. The text is written unchanged. A parser reads it as the same text \
            that `writeText` writes.",
    params: &[ParamDoc {
        name: "text",
        desc: "The text to write. `<` and `&` are allowed and are not escaped. The text cannot \
               contain `]]>`, because that ends a CDATA section.",
        shape: &[],
    }],
    ret: "Nothing. After this call, the writer does not indent inside this element, like after \
          `writeText`.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "No element is open. The text contains `]]>`. The text contains a control character \
               that XML cannot write. The document is not open.",
    }],
};

/// `Core\Xml\Writer::writeInstruction`'s reference card —
/// `rule:core-api/reference-card`.
const INSTRUCTION_DOC: MethodDoc = MethodDoc {
    short: "Writes a processing instruction, such as `<?xml-stylesheet href=\"a.css\"?>`. It is a \
            note for the program that reads the document. It has a target and data, and nothing \
            goes inside it.",
    params: &[
        ParamDoc {
            name: "target",
            desc: "The name of the program or purpose the instruction is for. It must be an XML \
                   name. It cannot be `xml` in any casing, because `startDocument` already writes \
                   that one. A `tainted` string does not compile here.",
            shape: &[],
        },
        ParamDoc {
            name: "data",
            desc: "The instruction's data. It is written unchanged, because XML cannot escape \
                   anything inside an instruction. It cannot contain `?>`. When it is `\"\"`, only \
                   the target is written. A `tainted` string does not compile here, because the \
                   program that reads the document follows the data.",
            shape: &[],
        },
    ],
    ret: "Nothing. The instruction is written at the place the writer has reached.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "The target is not an XML name, or it is `xml`. The data contains `?>`. The data \
               contains a control character that XML cannot write. The document is not open.",
    }],
};

/// `Core\Xml\Writer::writeDoctype`'s reference card — `rule:core-api/reference-card`.
const DOCTYPE_DOC: MethodDoc = MethodDoc {
    short: "Writes a document type declaration, such as `<!DOCTYPE html>`, before the root \
            element. It writes only the name. It does not write a link to a DTD file or any entity \
            definitions. The declaration is for programs outside Novis. `Core\\Xml::parse` and \
            `Core\\Xml::reader` throw an error for any document that contains `<!DOCTYPE`.",
    params: &[ParamDoc {
        name: "name",
        desc: "The name of the document type. It must be an XML name. Usually it is the name of \
               the root element.",
        shape: &[],
    }],
    ret: "Nothing. The declaration is written before the root element.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "The root element is already started. A declaration is already written. The name \
               is not an XML name. The document is not open.",
    }],
};

/// [`WRITER`]'s slots, in declaration order: the document written so far, as
/// one string only the writer references …
const WRITTEN_SLOT: usize = 0;
/// … the names of the elements open around the writer …
const OPEN_NAMES_SLOT: usize = 1;
/// … how many of those names are live …
const OPEN_COUNT_SLOT: usize = 2;
/// … whether a start tag is written and still able to take attributes …
const TAG_SLOT: usize = 3;
/// … the names that tag already carries, as the keys of an array …
const TAG_NAMES_SLOT: usize = 4;
/// … what one level of nesting is indented by …
const INDENT_SLOT: usize = 5;
/// … the depth at which character data was written into an element still open,
/// or `0` for none …
const MIXED_SLOT: usize = 6;
/// … which of [`BEFORE`], [`WRITING`] and [`FINISHED`] the writer is in …
const STATE_SLOT: usize = 7;
/// … whether the root element has been written …
const ROOT_SLOT: usize = 8;
/// … and whether the document type declaration has been written.
const DOCTYPE_SLOT: usize = 9;

/// [`STATE_SLOT`] before `startDocument`, when the writer holds nothing.
const BEFORE: usize = 0;
/// [`STATE_SLOT`] while the document is open and takes writes.
const WRITING: usize = 1;
/// [`STATE_SLOT`] once `endDocument` has answered, after which nothing is
/// written and nothing is answered again.
const FINISHED: usize = 2;

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::address_of`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_xml_parse" => nvs_core_xml_parse::ENTRY,
        "nvs_core_xml_node_kind" => nvs_core_xml_node_kind::ENTRY,
        "nvs_core_xml_node_name" => nvs_core_xml_node_name::ENTRY,
        "nvs_core_xml_node_namespace_uri" => nvs_core_xml_node_namespace_uri::ENTRY,
        "nvs_core_xml_node_text" => nvs_core_xml_node_text::ENTRY,
        "nvs_core_xml_node_attributes" => nvs_core_xml_node_attributes::ENTRY,
        "nvs_core_xml_node_children" => nvs_core_xml_node_children::ENTRY,
        "nvs_core_xml_node_find" => nvs_core_xml_node_find::ENTRY,
        "nvs_core_xml_node_find_all" => nvs_core_xml_node_find_all::ENTRY,
        "nvs_core_xml_node_text_content" => nvs_core_xml_node_text_content::ENTRY,
        "nvs_core_xml_node_source" => nvs_core_xml_node_source::ENTRY,
        "nvs_core_xml_reader" => nvs_core_xml_reader::ENTRY,
        "nvs_core_xml_reader_read" => nvs_core_xml_reader_read::ENTRY,
        "nvs_core_xml_reader_depth" => nvs_core_xml_reader_depth::ENTRY,
        "nvs_core_xml_writer" => nvs_core_xml_writer::ENTRY,
        "nvs_core_xml_writer_start_document" => nvs_core_xml_writer_start_document::ENTRY,
        "nvs_core_xml_writer_end_document" => nvs_core_xml_writer_end_document::ENTRY,
        "nvs_core_xml_writer_start_element" => nvs_core_xml_writer_start_element::ENTRY,
        "nvs_core_xml_writer_end_element" => nvs_core_xml_writer_end_element::ENTRY,
        "nvs_core_xml_writer_write_text" => nvs_core_xml_writer_write_text::ENTRY,
        "nvs_core_xml_writer_write_attribute" => nvs_core_xml_writer_write_attribute::ENTRY,
        "nvs_core_xml_writer_write_comment" => nvs_core_xml_writer_write_comment::ENTRY,
        "nvs_core_xml_writer_write_cdata" => nvs_core_xml_writer_write_cdata::ENTRY,
        "nvs_core_xml_writer_write_instruction" => nvs_core_xml_writer_write_instruction::ENTRY,
        "nvs_core_xml_writer_write_doctype" => nvs_core_xml_writer_write_doctype::ENTRY,
        _ => return None,
    }))
}

// ============================================================================
// The node family
// ============================================================================

/// One of the five kinds of node — [`KIND`]'s cases, as the Rust half that
/// builds them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A tag and its content.
    Element,
    /// Character data, however it was spelled.
    Text,
    /// A `<!-- … -->`.
    Comment,
    /// A `<?target data?>`.
    ProcessingInstruction,
    /// What a parse answers with.
    Document,
}

impl Kind {
    /// The whole family, in [`KIND`]'s own order — the roster a walk over "every
    /// kind there is" iterates, so neither half can grow a case the other lacks.
    pub(crate) const ALL: [Self; 5] = [
        Self::Element,
        Self::Text,
        Self::Comment,
        Self::ProcessingInstruction,
        Self::Document,
    ];

    /// This case's own integer, which is what a node's slot holds and what
    /// [`KIND`]'s row of the same name registers.
    pub(crate) fn ordinal(self) -> i64 {
        match self {
            Self::Element => 0,
            Self::Text => 1,
            Self::Comment => 2,
            Self::ProcessingInstruction => 3,
            Self::Document => 4,
        }
    }
}

/// The two halves of the family are the same length, checked here rather than
/// in a test because a `const` assertion cannot be forgotten to run. Which
/// case sits at which integer is
/// `element_text_comment_processing_instruction_and_document_are_the_whole_family`'s,
/// since that is a question about ordering and not about size.
const _: () = assert!(KIND.cases.len() == Kind::ALL.len());

/// One node of the tree a parse built, before it becomes a [`NODE`] instance.
///
/// A Rust tree first and a Novis one second, so the parse can be written as
/// ordinary code over owned strings and the whole of it is dropped before the
/// member returns. What each field means per [`Kind`] is on the member cards
/// above, which are what a program reads.
///
/// **This type is the boundary `rule:core-classes/html-parsing`'s one-node-family
/// clause is enforced at.** [`crate::html`]'s WHATWG parse builds these and
/// nothing else, so the two doors cannot drift into two families: a node HTML
/// could produce that XML could not would have to be a sixth [`Kind`], and
/// there is no sixth. It is `pub(crate)` for exactly that one caller.
#[derive(Debug)]
pub(crate) struct Parsed {
    /// Which of the five this is.
    pub(crate) kind: Kind,
    /// Whether an HTML parse built this element in SVG or MathML. There a name such as `style`
    /// has no raw text, and [`crate::html::source`] escapes what is in it. Costs no memory: it
    /// is in the padding beside `kind`.
    pub(crate) foreign: bool,
    /// An element's tag name or a processing instruction's target.
    pub(crate) name: String,
    /// The character data this node carries itself.
    pub(crate) text: String,
    /// An element's attributes, in written order.
    pub(crate) attributes: Vec<(String, String)>,
    /// This node's children, in document order.
    pub(crate) children: Vec<Parsed>,
}

/// Frees a tree with a loop. The compiler's own drop recurses once per level,
/// and `Core\Markdown`'s renderer builds a tree as deep as its input before the
/// rebuild flattens it, so a few kilobytes of `- - - …` would overflow the
/// stack. A tree whose children have no children costs one check. A deeper one
/// moves each list of children whole and copies no node, because a drop cannot
/// ask the memory limit. It spends one `Vec` header per open level, and none
/// for a level whose last child is open.
impl Drop for Parsed {
    fn drop(&mut self) {
        if self.children.iter().all(|child| child.children.is_empty()) {
            return;
        }
        let mut open = vec![std::mem::take(&mut self.children)];
        while let Some(siblings) = open.last_mut() {
            let Some(mut node) = siblings.pop() else {
                open.pop();
                continue;
            };
            let children = std::mem::take(&mut node.children);
            if siblings.is_empty() {
                *siblings = children;
            } else if !children.is_empty() {
                open.push(children);
            }
        }
    }
}

impl Parsed {
    /// An empty node of `kind` — every field is filled by the reader that
    /// produced it, and the ones a kind does not use stay empty.
    pub(crate) fn new(kind: Kind) -> Self {
        Self {
            kind,
            foreign: false,
            name: String::new(),
            text: String::new(),
            attributes: Vec::new(),
            children: Vec::new(),
        }
    }

    /// A text node carrying `text` — the one node two readers build, since a
    /// CDATA section and ordinary character data are the same node.
    fn text_node(text: String) -> Self {
        let mut node = Self::new(Kind::Text);
        node.text = text;
        node
    }
}

// ============================================================================
// The parser
// ============================================================================

/// How deeply elements may nest before a document is refused.
///
/// `Core\Json::decode`'s ceiling is the same number for the same reason: a
/// document engineered to be deep costs work before any value exists, and a
/// bound that is stated is one a caller can reason about. The parse loop here
/// is iterative, so this is a policy rather than a guard over the native stack.
pub(crate) const DEPTH_CEILING: usize = 1024;

/// What a document type declaration gets, and why it is not a setting.
///
/// Written once because it is the whole of `Core\Xml`'s answer to XXE: there is
/// no branch anywhere in this module that resolves an entity, so there is
/// nothing for a flag to have defaulted to off.
const DOCTYPE_REFUSAL: &str = "a document type declaration is not read at all — no entity is \
                               resolved from an external subset, from an internal subset or from \
                               the network, so there is nothing a `<!DOCTYPE …>` could mean here";

/// The bytes past which a name asks the memory limit before it is copied.
const LONG_NAME: usize = 1 << 10;

/// Whether `ch` is XML's whitespace — the four characters, and not `char`'s
/// Unicode answer, which would accept a no-break space as tag separation.
fn is_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\r' | '\n')
}

/// Whether `ch` may open a name.
fn is_name_start(ch: char) -> bool {
    ch == '_' || ch == ':' || ch.is_alphabetic()
}

/// Whether `ch` may continue a name.
fn is_name_char(ch: char) -> bool {
    is_name_start(ch) || ch == '-' || ch == '.' || ch.is_ascii_digit()
}

/// The character a numeric reference named, or why it is not one.
///
/// # Errors
///
/// A sentence for a reference that names no character at all, or one XML has no
/// way to write: a surrogate half, a `NUL`, or a control character other than
/// the three whitespace ones.
fn numeric(code: Option<u32>, body: &str) -> Result<char, String> {
    let refused = format!(
        "`&{body};` names no character a document may hold",
        body = nvs_runtime::quoted(body)
    );
    let Some(ch) = code.and_then(char::from_u32) else {
        return Err(refused);
    };
    if forbidden(ch) {
        return Err(refused);
    }
    Ok(ch)
}

/// Whether XML has no way to write `ch`: a control character other than the
/// three whitespace ones, or U+FFFE and U+FFFF, which XML's `Char` production
/// leaves out. This is the one test for it — a reference naming one is refused
/// by [`numeric`], a literal one by [`refused_literal`]'s callers, and a writer
/// that would emit one by [`unwritable`] — so the parser never accepts a
/// character the writers refuse to write back out.
fn forbidden(ch: char) -> bool {
    (ch.is_control() && !matches!(ch, '\t' | '\r' | '\n')) || matches!(ch, '\u{FFFE}' | '\u{FFFF}')
}

/// The sentence for a literal [`forbidden`] character in the document.
fn refused_literal(ch: char) -> String {
    format!(
        "the document holds U+{:04X}, which XML does not allow",
        u32::from(ch)
    )
}

/// A reader over one document's text, holding a byte cursor into it.
///
/// Every method reads forward from the cursor and every one of them either
/// advances it or reports why it stopped, so the walk cannot loop: a document
/// is refused the moment nothing matches, rather than skipped past.
#[derive(Debug)]
struct Reader<'a> {
    /// The whole document.
    src: &'a str,
    /// How far into it the walk has read, in bytes, always at a character
    /// boundary because every advance is by a character's own width.
    pos: usize,
    /// Whether a read looked at the end of `src` and could have gone another
    /// way had more text followed. A walk over a window of a byte source reads
    /// more and steps again when this is set ([`Window`]); a whole document
    /// ignores it.
    edge: Cell<bool>,
    /// Whether `src` was decoded from bytes, so a declared `encoding` must be
    /// one the decoder reads.
    decoded: bool,
    /// The request's deadline, counted at every [`Self::afford_bytes`], which
    /// is once per node and once per attribute. `None` where the caller polls
    /// nothing.
    deadline: std::cell::RefCell<Option<nvs_runtime::DeadlineBatch>>,
}

/// The refusal a walk makes once its deadline poll finds the deadline passed.
/// The member reports [`deadline_stop`]'s FATAL in its place.
///
/// `rule:http-server/time-is-bounded-inside-a-helper`: the reader counts one
/// step per node and per attribute, and reads the deadline once every
/// [`nvs_runtime::DEADLINE_POLL_BATCH`] steps. Cost: one `RefCell` borrow and
/// one decrement per node, beside the memory ask the node already makes. A
/// node between two steps costs a scan of its own bytes.
const DEADLINE_PASSED: &str = "the request's deadline has passed";

/// The deadline's FATAL, naming `member`, for a walk that refused with
/// [`DEADLINE_PASSED`]. The deadline stays passed once it has passed, so the
/// poll here finds it.
fn deadline_stop(ctx: &Ctx, member: &str) -> Fault {
    match nvs_runtime::poll_deadline(ctx, member) {
        Err(fault) => fault,
        // A post-condition of the walk, and so unreachable from source with
        // no diagnostic to name: the walk refuses with `DEADLINE_PASSED` only
        // after a poll found the deadline passed, and it stays passed.
        Ok(()) => Fault::fatal(format!(
            "internal error: {member} stopped at a deadline that has not passed"
        )),
    }
}

/// The names of the elements a streaming walk has open, over the slots that
/// hold them.
///
/// A stack in a Novis array rather than a Rust `Vec`, because a `Core`
/// instance's state is values Novis can already hold ([`crate::instance`]) and
/// a walk's position has to survive between two `read` calls. A pop leaves the
/// entry where it is and moves [`Self::depth`] instead, so the array grows to
/// the deepest the document reached and never past it: the next push overwrites
/// what a deeper element left behind. [`DEPTH_CEILING`] bounds that, which is
/// what makes the stack O(deepest) rather than O(document).
struct Open {
    /// The reader. Its [`STACK_SLOT`] has the open names, of which the first
    /// [`Self::depth`] are live. Its [`SCOPES_SLOT`] has the namespace
    /// declarations each of those elements wrote, at the same index as its name
    /// and as the attributes it wrote them as — the scope a node read next sits
    /// in, which a tree door instead carries down the [`Building`] stack.
    reader: *mut ObjHeader,
    /// How many elements are open.
    depth: usize,
}

impl Open {
    /// How deeply nested whatever is read next will be.
    fn depth(&self) -> usize {
        self.depth
    }

    /// The name of the innermost open element, or `None` outside the root.
    fn innermost(&self) -> Option<String> {
        let at = i64::try_from(self.depth.checked_sub(1)?).ok()?;
        let names = crate::instance::slot(self.reader, STACK_SLOT).array_ptr()?;
        let name = crate::arr::borrowed(names).get_index(at)?;
        Some(name.as_text()?.to_owned())
    }

    /// Opens `node`, keeping its name and the namespace declarations it wrote.
    ///
    /// A `clone` of the reader shares both arrays until one of the two readers
    /// writes, and that write moves the writer to a copy of its own. So each
    /// write goes through [`crate::instance::set_index_in_slot`], which stores
    /// the array it wrote back into the slot.
    fn push(&mut self, node: &Parsed) {
        let at = i64::try_from(self.depth).expect("`DEPTH_CEILING` is far under `i64::MAX`");
        crate::instance::set_index_in_slot(self.reader, STACK_SLOT, at, Value::text(&node.name));
        let mut declarations = NvsArray::new();
        for (attribute, value) in &node.attributes {
            if declared(attribute).is_some() {
                declarations.set(NvsStr::new(attribute.as_bytes()), Value::text(value));
            }
        }
        let declarations = Value::array(declarations);
        crate::instance::set_index_in_slot(self.reader, SCOPES_SLOT, at, declarations);
        self.depth += 1;
    }

    /// Closes the innermost open element and answers the name it opened as, or
    /// `None` where nothing is open.
    fn pop(&mut self) -> Option<String> {
        let name = self.innermost()?;
        self.depth -= 1;
        Some(name)
    }
}

/// What [`Reader::afford`] refuses with. It never reaches a program as a
/// `ParseError`: [`nvs_core_xml_parse`] reports it as the memory-limit `FATAL`
/// `rule:errors/on-limit` makes every breach.
const UNAFFORDABLE: &str = "the document does not fit in the request's memory limit";

/// How many attributes a tag may carry before [`Reader::start_tag`] checks for
/// a repeated name with a set instead of a scan.
const SCANNED: usize = 16;

impl<'a> Reader<'a> {
    /// Refuses once the request holds more than its memory limit allows.
    ///
    /// The tree a parse builds is Rust memory, which the allocator counts and
    /// never refuses, so without this a document of many small nodes grows the
    /// request far past its ceiling before the first Novis allocation notices.
    /// Asked once per node and once per attribute, and each ask is one
    /// thread-local compare.
    fn afford(&self) -> Result<(), String> {
        self.afford_bytes(size_of::<Parsed>())
    }

    /// [`Self::afford`] for a step of `bytes`, which is never zero.
    fn afford_bytes(&self, bytes: usize) -> Result<(), String> {
        if self
            .deadline
            .borrow_mut()
            .as_mut()
            .is_some_and(nvs_runtime::DeadlineBatch::stopped)
        {
            return Err(DEADLINE_PASSED.to_owned());
        }
        match nvs_runtime::affordable(Some(bytes), "Core\\Xml::parse") {
            Ok(_) => Ok(()),
            Err(_) => Err(UNAFFORDABLE.to_owned()),
        }
    }

    /// Refuses where pushing one more item onto `items` would carry the
    /// request past its memory limit.
    ///
    /// A full vector doubles, and that is the largest single step a parse
    /// takes: a node of a million children holds a million nodes' room, and the
    /// next push asks for twice that. So the doubling is asked for in front of
    /// itself, beside `extra` bytes the item brings with it.
    /// `rule:errors/an-allocation-past-the-ceiling-is-refused-in-front-of-itself`
    /// is the rule.
    fn afford_push<T>(&self, items: &Vec<T>, extra: usize) -> Result<(), String> {
        let room = if items.len() == items.capacity() {
            items.capacity().saturating_mul(2).max(4)
        } else {
            1
        };
        self.afford_bytes(room.saturating_mul(size_of::<T>()).saturating_add(extra))
    }

    /// Refuses where pushing `ch` onto `text` would grow it past the request's
    /// memory limit. A full string doubles. The ask counts the bytes of `ch`
    /// and no more, because a text that ends exactly at its capacity never
    /// grows. Cost: one compare per character.
    fn afford_char(&self, text: &String, ch: char) -> Result<(), String> {
        if text.capacity() - text.len() >= ch.len_utf8() {
            return Ok(());
        }
        self.afford_bytes(text.capacity().saturating_mul(2).max(8))
    }

    /// `body` as a string of its own, asked of the memory limit first.
    fn copied(&self, body: &str) -> Result<String, String> {
        self.afford_bytes(body.len().max(1))?;
        Ok(body.to_owned())
    }

    /// A reader positioned at the start of `src`.
    fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            edge: Cell::new(false),
            decoded: false,
            deadline: std::cell::RefCell::new(None),
        }
    }

    /// This reader, polling `deadline` as it reads.
    fn with_deadline(self, deadline: nvs_runtime::DeadlineBatch) -> Self {
        Self {
            deadline: std::cell::RefCell::new(Some(deadline)),
            ..self
        }
    }

    /// A reader over one window of a byte source's decoded text, from its
    /// start.
    fn windowed(src: &'a str) -> Self {
        Self {
            decoded: true,
            ..Self::new(src)
        }
    }

    /// Records that a read reached the end of the text.
    fn reached(&self) {
        self.edge.set(true);
    }

    /// Whether `lead` is next. Where the text ends part way into `lead`, the
    /// answer depends on what follows, so the read is marked as one that
    /// reached the end.
    fn starts(&self, lead: &str) -> bool {
        let rest = self.rest();
        if rest.starts_with(lead) {
            return true;
        }
        if rest.len() < lead.len() && lead.starts_with(rest) {
            self.reached();
        }
        false
    }

    /// A reader positioned `pos` bytes into `src` — a streaming walk resuming
    /// where the call before it stopped, where [`Self::new`] is the
    /// whole-document entry.
    fn at(src: &'a str, pos: usize) -> Self {
        debug_assert!(
            src.is_char_boundary(pos),
            "a cursor this module wrote is where one of its own reads stopped"
        );
        Self {
            pos,
            ..Self::new(src)
        }
    }

    /// What has not been read yet.
    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    /// A short excerpt of what is next, for a message that has to show where
    /// the document stopped making sense.
    fn here(&self) -> String {
        let excerpt: String = self.rest().chars().take(16).collect();
        if excerpt.len() == self.rest().len() {
            self.reached();
        }
        excerpt
    }

    /// Consumes `lead` if it is next, and reports whether it was.
    fn eat(&mut self, lead: &str) -> bool {
        if self.starts(lead) {
            self.pos += lead.len();
            true
        } else {
            false
        }
    }

    /// Consumes any run of whitespace.
    fn skip_space(&mut self) {
        let left = self.rest().trim_start_matches(is_space);
        if left.is_empty() {
            self.reached();
        }
        self.pos = self.src.len() - left.len();
    }

    /// Everything up to the next `close`, consuming the closer too.
    ///
    /// # Errors
    ///
    /// A sentence naming `what` for a document that ends first.
    fn take_until(&mut self, close: &str, what: &str) -> Result<&'a str, String> {
        let rest = self.rest();
        let Some(end) = rest.find(close) else {
            self.reached();
            return Err(format!("{what} is never closed by `{close}`"));
        };
        if let Some(ch) = rest[..end].chars().find(|&ch| forbidden(ch)) {
            return Err(refused_literal(ch));
        }
        self.pos += end + close.len();
        Ok(&rest[..end])
    }

    /// One name at the cursor.
    ///
    /// # Errors
    ///
    /// A sentence naming `what` and showing what was written instead.
    fn name(&mut self, what: &str) -> Result<String, String> {
        let rest = self.rest();
        let mut end = 0;
        for (at, ch) in rest.char_indices() {
            let ok = if at == 0 {
                is_name_start(ch)
            } else {
                is_name_char(ch)
            };
            if !ok {
                break;
            }
            end = at + ch.len_utf8();
        }
        if end == rest.len() {
            // The name may go on in text that has not been read yet.
            self.reached();
        }
        if end == 0 {
            return Err(format!(
                "{what} needs a name, and `{}` is not one",
                self.here()
            ));
        }
        // A short name is within what each step of the parse asks for already.
        if end > LONG_NAME {
            self.afford_bytes(end)?;
        }
        self.pos += end;
        Ok(rest[..end].to_owned())
    }

    /// Expands the reference at the cursor onto `out`.
    ///
    /// **The whole of what this module resolves.** Five names and the two
    /// numeric forms, all of which are the document's own characters written
    /// another way; anything else is refused rather than looked up, because
    /// there is nowhere here to look one up.
    ///
    /// # Errors
    ///
    /// A sentence for a reference that is unclosed, that names an entity this
    /// parser will not resolve, or that is a bare `&`.
    fn reference(&mut self, out: &mut String) -> Result<(), String> {
        let rest = &self.rest()[1..];
        let end = rest.find(';').unwrap_or(rest.len());
        let body = &rest[..end];
        if end == rest.len() && !body.contains(|ch: char| is_space(ch) || ch == '<') {
            // The `;` may be in text that has not been read yet.
            self.reached();
        }
        if end == rest.len()
            || body.is_empty()
            || body.contains(|ch: char| is_space(ch) || ch == '<')
        {
            return Err(format!(
                "`{}` opens a reference that is never closed by `;` — a literal ampersand is \
                 written `&amp;`",
                self.here()
            ));
        }
        let ch = if let Some(hex) = body.strip_prefix("#x").or_else(|| body.strip_prefix("#X")) {
            numeric(u32::from_str_radix(hex, 16).ok(), body)?
        } else if let Some(decimal) = body.strip_prefix('#') {
            numeric(decimal.parse::<u32>().ok(), body)?
        } else {
            match body {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    return Err(format!(
                        "`&{body};` is not one of the five predefined entities, and no entity is \
                         resolved from a document type declaration, an internal subset or the \
                         network",
                        body = nvs_runtime::quoted(body)
                    ));
                }
            }
        };
        self.afford_char(out, ch)?;
        out.push(ch);
        self.pos += 1 + end + 1;
        Ok(())
    }

    /// One attribute value, quotes and references consumed, and normalised as
    /// XML 1.0 § 3.3.3 says a value with no declared type is: a tab, a line
    /// feed or a carriage return written literally reads as one space, and a
    /// `\r\n` pair as one space rather than two. A character reference is not
    /// normalised, so `&#9;` stays a tab — which is how [`quoted`] writes one
    /// back out.
    ///
    /// # Errors
    ///
    /// A sentence naming `attr` for a value that is unquoted, never closed, or
    /// holds a literal `<`.
    fn attribute_value(&mut self, attr: &str) -> Result<String, String> {
        let quote = if self.eat("\"") {
            '"'
        } else if self.eat("'") {
            '\''
        } else {
            return Err(format!(
                "attribute `{attr}`'s value must be quoted, and `{}` is not",
                self.here(),
                attr = nvs_runtime::quoted(attr)
            ));
        };
        let mut out = String::new();
        loop {
            let Some(ch) = self.rest().chars().next() else {
                self.reached();
                return Err(format!(
                    "attribute `{attr}`'s value is never closed",
                    attr = nvs_runtime::quoted(attr)
                ));
            };
            if ch == quote {
                self.pos += ch.len_utf8();
                return Ok(out);
            }
            if ch == '<' {
                return Err(format!(
                    "attribute `{attr}`'s value holds a literal `<`, which is written `&lt;`",
                    attr = nvs_runtime::quoted(attr)
                ));
            }
            if ch == '&' {
                self.reference(&mut out)?;
                continue;
            }
            if forbidden(ch) {
                return Err(refused_literal(ch));
            }
            self.afford_char(&out, ch)?;
            self.pos += ch.len_utf8();
            if ch == '\r' && self.starts("\n") {
                self.pos += 1;
            }
            out.push(if matches!(ch, '\t' | '\n' | '\r') {
                ' '
            } else {
                ch
            });
        }
    }

    /// One start tag, and whether it closed itself.
    ///
    /// # Errors
    ///
    /// A sentence for a tag with no name, an attribute with no value, a value
    /// [`Self::attribute_value`] refuses, a name written twice, or a tag the
    /// document ends inside.
    fn start_tag(&mut self) -> Result<(Parsed, bool), String> {
        self.pos += '<'.len_utf8();
        let mut node = Parsed::new(Kind::Element);
        node.name = self.name("an opening tag")?;
        // A tag with few attributes is checked for a repeated name by scanning
        // them; past `SCANNED` the names also go into a set, so a tag written
        // with a great many attributes costs linear time and not quadratic.
        // What that spends is one copy of each name of a wide tag, freed when
        // the tag is read.
        let mut names: Option<HashSet<String>> = None;
        loop {
            let spaced = self.rest().starts_with(is_space);
            self.skip_space();
            if self.eat("/>") {
                return Ok((node, true));
            }
            if self.eat(">") {
                return Ok((node, false));
            }
            if self.rest().is_empty() {
                return Err(format!(
                    "`<{}` is never closed",
                    nvs_runtime::quoted(&node.name)
                ));
            }
            if !spaced {
                return Err(format!(
                    "`<{}` needs a space before `{}`",
                    nvs_runtime::quoted(&node.name),
                    self.here()
                ));
            }
            self.afford()?;
            let attr = self.name("an attribute")?;
            self.skip_space();
            if !self.eat("=") {
                return Err(format!(
                    "attribute `{attr}` on `{}` needs a value",
                    nvs_runtime::quoted(&node.name),
                    attr = nvs_runtime::quoted(&attr)
                ));
            }
            self.skip_space();
            let value = self.attribute_value(&attr)?;
            let twice = if node.attributes.len() < SCANNED {
                node.attributes.iter().any(|(seen, _)| *seen == attr)
            } else {
                let names = names.get_or_insert_with(|| {
                    node.attributes
                        .iter()
                        .map(|(seen, _)| seen.clone())
                        .collect()
                });
                // A full set moves into twice its buckets, at most 58 bytes
                // for each name it had room for.
                let grown = if names.len() == names.capacity() {
                    names.capacity().saturating_mul(58)
                } else {
                    0
                };
                self.afford_bytes(grown.saturating_add(attr.len()))?;
                !names.insert(attr.clone())
            };
            if twice {
                return Err(format!(
                    "attribute `{attr}` is written twice on `{}`",
                    nvs_runtime::quoted(&node.name),
                    attr = nvs_runtime::quoted(&attr)
                ));
            }
            self.afford_push(&node.attributes, attr.len().saturating_add(value.len()))?;
            node.attributes.push((attr, value));
        }
    }

    /// One comment.
    ///
    /// # Errors
    ///
    /// A sentence for a comment the document ends inside, or one holding `--`,
    /// which XML forbids because it cannot be told from the closer.
    fn comment(&mut self) -> Result<Parsed, String> {
        self.pos += "<!--".len();
        let body = self.take_until("-->", "a comment")?;
        if body.contains("--") {
            return Err("a comment holds `--`, which XML does not allow inside one".to_owned());
        }
        let mut node = Parsed::new(Kind::Comment);
        node.text = self.copied(body)?;
        Ok(node)
    }

    /// One processing instruction.
    ///
    /// # Errors
    ///
    /// A sentence for one the document ends inside, one with no target, or one
    /// whose target is `xml`, which is the declaration rather than an
    /// instruction and may only open the document.
    fn processing_instruction(&mut self) -> Result<Parsed, String> {
        self.pos += "<?".len();
        let target = self.name("a processing instruction")?;
        if target.eq_ignore_ascii_case("xml") {
            return Err(
                "`<?xml …?>` is the declaration, so it may only be the first thing in a document"
                    .to_owned(),
            );
        }
        let mut node = Parsed::new(Kind::ProcessingInstruction);
        node.name = target;
        if self.eat("?>") {
            return Ok(node);
        }
        if !self.rest().starts_with(is_space) {
            return Err(format!(
                "processing instruction `{}` needs a space before its data",
                nvs_runtime::quoted(&node.name)
            ));
        }
        self.skip_space();
        let data = self.take_until("?>", "a processing instruction")?;
        node.text = self.copied(data)?;
        Ok(node)
    }

    /// One CDATA section, as the text node it is.
    ///
    /// # Errors
    ///
    /// A sentence for a section the document ends inside.
    fn cdata(&mut self) -> Result<Parsed, String> {
        self.pos += "<![CDATA[".len();
        let body = self.take_until("]]>", "a CDATA section")?;
        Ok(Parsed::text_node(self.copied(body)?))
    }

    /// The character data up to the next `<`, references expanded.
    ///
    /// # Errors
    ///
    /// Whatever [`Self::reference`] refused, or a literal `]]>`, which XML
    /// forbids in content because it cannot be told from a CDATA closer.
    fn chardata(&mut self) -> Result<Parsed, String> {
        let mut out = String::new();
        loop {
            if self.starts("]]>") {
                return Err(
                    "`]]>` is written in character data, where it can only be a CDATA section's \
                     closer"
                        .to_owned(),
                );
            }
            let Some(ch) = self.rest().chars().next() else {
                // The text may go on in what has not been read yet.
                self.reached();
                break;
            };
            if ch == '<' {
                break;
            }
            if ch == '&' {
                self.reference(&mut out)?;
                continue;
            }
            if forbidden(ch) {
                return Err(refused_literal(ch));
            }
            self.afford_char(&out, ch)?;
            out.push(ch);
            self.pos += ch.len_utf8();
        }
        Ok(Parsed::text_node(out))
    }

    /// The XML declaration, if the document opens on one, consumed and
    /// discarded — it is not a node, which is why the family has no case for it.
    ///
    /// # Errors
    ///
    /// A sentence for a declaration the document ends inside, and, for text
    /// decoded from bytes, for an `encoding` the decoder does not read.
    fn declaration(&mut self) -> Result<(), String> {
        if !self.starts("<?xml") {
            return Ok(());
        }
        let after = &self.rest()["<?xml".len()..];
        if after.is_empty() {
            self.reached();
        }
        if !after.starts_with(is_space) {
            return Ok(());
        }
        let body = self.take_until("?>", "the XML declaration")?;
        if self.decoded
            && let Some(name) = declared_encoding(body)
            && !READ_ENCODINGS
                .iter()
                .any(|read| read.eq_ignore_ascii_case(name))
        {
            return Err(format!(
                "the document declares the encoding `{name}`. A reader reads bytes in UTF-8 or \
                 UTF-16 only. Convert the bytes to UTF-8 with `Core\\Encoding` first",
                name = nvs_runtime::quoted(name)
            ));
        }
        Ok(())
    }

    /// One element and everything under it, iteratively.
    ///
    /// The open elements are an explicit stack rather than the native one, so
    /// [`DEPTH_CEILING`] is what bounds nesting and a document engineered to be
    /// deep is refused rather than run at whatever the thread's stack happens
    /// to be.
    ///
    /// # Errors
    ///
    /// A sentence for a tag that never closes, one that closes as something
    /// else, content the document ends inside, or nesting past the ceiling.
    fn tree(&mut self) -> Result<Parsed, String> {
        let mut open: Vec<Parsed> = Vec::new();
        loop {
            self.afford()?;
            let rest = self.rest();
            let node = if rest.starts_with("</") {
                self.pos += "</".len();
                let name = self.name("a closing tag")?;
                self.skip_space();
                if !self.eat(">") {
                    return Err(format!(
                        "`</{name}` is never closed",
                        name = nvs_runtime::quoted(&name)
                    ));
                }
                let Some(node) = open.pop() else {
                    return Err(format!(
                        "`</{name}>` closes an element nothing opened",
                        name = nvs_runtime::quoted(&name)
                    ));
                };
                if node.name != name {
                    return Err(format!(
                        "`<{}>` is closed by `</{name}>`, and an element closes as what it opened \
                         as",
                        nvs_runtime::quoted(&node.name),
                        name = nvs_runtime::quoted(&name)
                    ));
                }
                node
            } else if rest.starts_with("<!--") {
                self.comment()?
            } else if rest.starts_with("<![CDATA[") {
                self.cdata()?
            } else if rest.starts_with("<!DOCTYPE") {
                return Err(DOCTYPE_REFUSAL.to_owned());
            } else if rest.starts_with("<!") {
                return Err(format!(
                    "`{}` is not something a document may hold",
                    self.here()
                ));
            } else if rest.starts_with("<?") {
                self.processing_instruction()?
            } else if rest.starts_with('<') {
                let (node, closed) = self.start_tag()?;
                if !closed {
                    if open.len() >= DEPTH_CEILING {
                        return Err(format!(
                            "elements nest deeper than {DEPTH_CEILING}, which is as deep as a \
                             document may be"
                        ));
                    }
                    open.push(node);
                    continue;
                }
                node
            } else if rest.is_empty() {
                let unclosed = open.last().map_or_else(
                    || "a document needs a root element".to_owned(),
                    |node| format!("`<{}>` is never closed", nvs_runtime::quoted(&node.name)),
                );
                return Err(unclosed);
            } else {
                self.chardata()?
            };
            match open.last_mut() {
                Some(parent) => {
                    self.afford_push(&parent.children, 0)?;
                    parent.children.push(node);
                }
                None => return Ok(node),
            }
        }
    }

    /// The next node of a streaming walk and how deeply nested it is, or `None`
    /// at the end of the document.
    ///
    /// The grammar [`Self::document`] and [`Self::tree`] accept, read one node
    /// at a time: `open` is the stack `tree` keeps on the Rust stack, living in
    /// the reader's own slots instead so that it survives between calls, and
    /// `rooted` is `document`'s own flag. A closing tag is not a node, so this
    /// walks past one rather than answering it, and the depth it answers is the
    /// node's own — the count of elements open *around* it, before an opening
    /// tag pushes its own.
    ///
    /// # Errors
    ///
    /// Every refusal [`Self::document`] makes, reported when the walk reaches
    /// it rather than before the first node is answered.
    fn step(
        &mut self,
        open: &mut Open,
        rooted: &mut bool,
        start: bool,
    ) -> Result<Option<(Parsed, usize)>, String> {
        if start {
            self.declaration()?;
        }
        loop {
            // Outside the root element, whitespace is not content — the one
            // place the two differ, and `document`'s own rule.
            if open.depth() == 0 {
                self.skip_space();
            }
            if self.rest().is_empty() {
                self.reached();
                if let Some(name) = open.innermost() {
                    return Err(format!(
                        "`<{name}>` is never closed",
                        name = nvs_runtime::quoted(&name)
                    ));
                }
                if !*rooted {
                    return Err("a document needs a root element".to_owned());
                }
                return Ok(None);
            }
            if self.starts("</") {
                let Some(opened) = ({
                    self.pos += "</".len();
                    let name = self.name("a closing tag")?;
                    self.skip_space();
                    if !self.eat(">") {
                        return Err(format!(
                            "`</{name}` is never closed",
                            name = nvs_runtime::quoted(&name)
                        ));
                    }
                    open.pop().map(|opened| (opened, name))
                }) else {
                    return Err(format!(
                        "`{}` closes an element nothing opened",
                        self.here()
                    ));
                };
                let (opened, name) = opened;
                if opened != name {
                    return Err(format!(
                        "`<{opened}>` is closed by `</{name}>`, and an element closes as what it \
                         opened as",
                        opened = nvs_runtime::quoted(&opened),
                        name = nvs_runtime::quoted(&name)
                    ));
                }
                continue;
            }
            let depth = open.depth();
            if self.starts("<!--") {
                return Ok(Some((self.comment()?, depth)));
            }
            if self.starts("<!DOCTYPE") {
                return Err(DOCTYPE_REFUSAL.to_owned());
            }
            if depth > 0 && self.starts("<![CDATA[") {
                return Ok(Some((self.cdata()?, depth)));
            }
            if depth > 0 && self.starts("<!") {
                return Err(format!(
                    "`{}` is not something a document may hold",
                    self.here()
                ));
            }
            if self.starts("<?") {
                return Ok(Some((self.processing_instruction()?, depth)));
            }
            if self.starts("<") {
                if depth == 0 && *rooted {
                    return Err(
                        "a document has one root element, and this is a second one".to_owned()
                    );
                }
                let (node, closed) = self.start_tag()?;
                *rooted = true;
                if !closed {
                    if depth >= DEPTH_CEILING {
                        return Err(format!(
                            "elements nest deeper than {DEPTH_CEILING}, which is as deep as a \
                             document may be"
                        ));
                    }
                    open.push(&node);
                }
                return Ok(Some((node, depth)));
            }
            if depth == 0 {
                return Err(format!(
                    "`{}` is character data outside the root element",
                    self.here()
                ));
            }
            return Ok(Some((self.chardata()?, depth)));
        }
    }

    /// The whole document, prolog and trailer included.
    ///
    /// # Errors
    ///
    /// A sentence for anything that is not one well-formed document: no root
    /// element, a second one, a document type declaration, or text outside the
    /// root.
    fn document(&mut self) -> Result<Parsed, String> {
        let mut root = Parsed::new(Kind::Document);
        self.declaration()?;
        let mut rooted = false;
        loop {
            self.skip_space();
            let rest = self.rest();
            if rest.is_empty() {
                break;
            }
            self.afford()?;
            self.afford_push(&root.children, 0)?;
            if rest.starts_with("<!--") {
                let node = self.comment()?;
                root.children.push(node);
            } else if rest.starts_with("<!DOCTYPE") {
                return Err(DOCTYPE_REFUSAL.to_owned());
            } else if rest.starts_with("<?") {
                let node = self.processing_instruction()?;
                root.children.push(node);
            } else if rest.starts_with("</") {
                return Err(format!(
                    "`{}` closes an element nothing opened",
                    self.here()
                ));
            } else if rest.starts_with('<') {
                if rooted {
                    return Err(
                        "a document has one root element, and this is a second one".to_owned()
                    );
                }
                rooted = true;
                let node = self.tree()?;
                root.children.push(node);
            } else {
                return Err(format!(
                    "`{}` is character data outside the root element",
                    self.here()
                ));
            }
        }
        if !rooted {
            return Err("a document needs a root element".to_owned());
        }
        Ok(root)
    }
}

/// `document`, parsed — the one entry into the reader above.
///
/// # Errors
///
/// One sentence saying what is not well-formed about it. There is no partial
/// answer: `rule:errors/ambiguous-input-refused` is why a document that does
/// not parse produces nothing rather than as much of a tree as could be built.
pub(crate) fn parse(document: &str) -> Result<Parsed, String> {
    Reader::new(document).document()
}

/// [`parse`] for a member, polling the request's deadline as it reads
/// ([`DEADLINE_PASSED`] owns how often). The inner result is [`parse`]'s.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `member`, once it has passed. The
/// partial tree is dropped.
fn parse_polled(ctx: &Ctx, member: &str, document: &str) -> Result<Result<Parsed, String>, Fault> {
    let deadline = nvs_runtime::DeadlineBatch::new(ctx);
    match Reader::new(document).with_deadline(deadline).document() {
        Err(why) if why == DEADLINE_PASSED => Err(deadline_stop(ctx, member)),
        parsed => Ok(parsed),
    }
}

/// The encodings a document read from bytes may declare: the two the reader
/// decodes, and US-ASCII, whose bytes are already UTF-8. Compared without case.
const READ_ENCODINGS: [&str; 6] = [
    "UTF-8", "UTF8", "UTF-16", "UTF-16LE", "UTF-16BE", "US-ASCII",
];

/// The value of the `encoding` pseudo-attribute in an XML declaration's
/// `body`, or `None` where the declaration names none.
fn declared_encoding(body: &str) -> Option<&str> {
    let at = body.find("encoding")?;
    let rest = body[at + "encoding".len()..].trim_start_matches(is_space);
    let rest = rest.strip_prefix('=')?.trim_start_matches(is_space);
    let quote = rest.chars().next().filter(|ch| matches!(ch, '"' | '\''))?;
    let rest = &rest[quote.len_utf8()..];
    Some(&rest[..rest.find(quote)?])
}

/// The namespace the XML specification binds the `xml` prefix to for good: a
/// document may neither declare it nor rebind it, so an `xml:lang` is in this
/// namespace wherever it is written and whatever is in scope around it.
pub(crate) const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";

/// The prefix `attribute` declares a namespace for — `""` where it is the
/// `xmlns` that binds names written without one, the prefix itself for an
/// `xmlns:x`, and `None` for an attribute that declares nothing.
fn declared(attribute: &str) -> Option<&str> {
    match attribute.strip_prefix("xmlns") {
        Some("") => Some(""),
        Some(rest) => rest.strip_prefix(':').filter(|prefix| !prefix.is_empty()),
        None => None,
    }
}

/// The prefix `name` is written with — `""` for a name written without one.
/// Only the first `:` separates it, so `a:b:c` is prefix `a`.
fn prefix_of(name: &str) -> &str {
    name.split_once(':').map_or("", |(prefix, _)| prefix)
}

/// The namespace declarations covering the node being built, as a stack that
/// is pushed as an element opens and cut back as it closes.
///
/// Each prefix's innermost declaration is one hash lookup away, so resolving a
/// name costs the same under one declaration as under a hundred thousand.
/// Scanning the stack instead costs one comparison per declaration in scope for
/// every element, which is quadratic in a document whose root declares many
/// prefixes over many children. It spends one map entry per prefix in scope,
/// for the length of one parse.
///
/// **A URI is one string, shared by every element it covers.** Each
/// declaration's URI is a Novis string made once, and an element in that
/// namespace holds a reference to it. A copy per element grows with elements
/// times URI length, which a short document can make far larger than itself —
/// and the copies are made while the tree is built, where nothing refuses them.
#[derive(Debug, Default)]
struct Scope {
    /// Every declaration in scope, outermost first, as its prefix, its URI and
    /// the index of the declaration of the same prefix it shadows. The scope
    /// owns one reference to each URI.
    stack: Vec<(String, Value, Option<usize>)>,
    /// The index in [`Self::stack`] of each prefix's innermost declaration.
    innermost: HashMap<String, usize>,
}

impl Scope {
    /// A scope holding `declarations`, which are `(prefix, uri)` pairs,
    /// outermost first, each URI borrowed from the caller.
    fn of(declarations: &[(String, Value)]) -> Self {
        let mut scope = Self::default();
        for (prefix, uri) in declarations {
            #[expect(
                unsafe_code,
                reason = "the caller holds `uri` alive, and the scope keeps its own reference"
            )]
            let uri = unsafe { OwnedValue::retained(*uri) }.into_raw();
            scope.push(prefix, uri);
        }
        scope
    }

    /// How many declarations are in scope, which is what [`Self::truncate`]
    /// cuts back to.
    fn len(&self) -> usize {
        self.stack.len()
    }

    /// Declares `prefix` as `uri`, shadowing any outer declaration of it. The
    /// scope takes over the reference `uri` is.
    fn push(&mut self, prefix: &str, uri: Value) {
        let shadowed = self.innermost.insert(prefix.to_owned(), self.stack.len());
        self.stack.push((prefix.to_owned(), uri, shadowed));
    }

    /// Takes every declaration past the first `mark` out of scope, and puts
    /// back each one it had shadowed.
    fn truncate(&mut self, mark: usize) {
        while self.stack.len() > mark {
            let Some((prefix, uri, shadowed)) = self.stack.pop() else {
                break;
            };
            match shadowed {
                Some(at) => self.innermost.insert(prefix, at),
                None => self.innermost.remove(&prefix),
            };
            #[expect(
                unsafe_code,
                reason = "the reference is the scope's own, and it just left the scope"
            )]
            drop(unsafe { OwnedValue::from_raw(uri) });
        }
    }

    /// The namespace `name` is in, as a reference the caller owns, or `null`.
    ///
    /// The innermost declaration of a prefix wins, which is what makes a nested
    /// `xmlns` a rebinding rather than a conflict. An empty URI is the
    /// `xmlns=""` that undeclares the default namespace, and answers as no
    /// namespace rather than as one whose name is the empty string.
    fn resolved(&self, name: &str) -> Value {
        let prefix = prefix_of(name);
        if prefix == "xml" {
            return Value::text(XML_NAMESPACE);
        }
        let Some(&(_, uri, _)) = self
            .innermost
            .get(prefix)
            .and_then(|&at| self.stack.get(at))
        else {
            return Value::null();
        };
        if uri.as_text().is_none_or(str::is_empty) {
            return Value::null();
        }
        #[expect(
            unsafe_code,
            reason = "the scope holds `uri` alive, and the caller needs a reference of its own"
        )]
        let uri = unsafe { OwnedValue::retained(uri) };
        uri.into_raw()
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        self.truncate(0);
    }
}

/// One node part-way through becoming a [`NODE`] instance: the node itself with
/// its children taken off it, the ones still to be built, the ones already
/// built, and what the scope it was opened in said about its name.
///
/// [`instance_polled`]'s stack frame, in the heap where it costs nothing but bytes.
#[derive(Debug)]
struct Building {
    /// The node, with [`Parsed::children`] emptied into [`Self::pending`].
    node: Parsed,
    /// The children not yet built, innermost-last so a pop takes the next one
    /// in document order.
    pending: Vec<Parsed>,
    /// The children already built, in document order.
    built: NvsArray,
    /// The namespace this node's name resolved to, read while the walk was
    /// standing on it and the scope was its own: a reference this frame owns,
    /// or `null`.
    namespace: Value,
    /// How many declarations were in scope before this node's own were pushed,
    /// which is what the scope is cut back to once it is built.
    mark: usize,
}

impl Building {
    /// `node` with its children moved into the two lists, its own declarations
    /// pushed onto `scope`, and its namespace read off what that leaves.
    ///
    /// The stack of these frames is the ancestor chain at every moment, so the
    /// scope beside it is exactly the declarations covering the node being
    /// opened — which is why an element resolves here rather than by walking
    /// for a parent it does not hold.
    fn opened(mut node: Parsed, scope: &mut Scope) -> Self {
        let mark = scope.len();
        let mut namespace = Value::null();
        if node.kind == Kind::Element {
            for (attribute, value) in &node.attributes {
                if let Some(prefix) = declared(attribute) {
                    scope.push(prefix, Value::text(value));
                }
            }
            namespace = scope.resolved(&node.name);
        }
        let mut pending = std::mem::take(&mut node.children);
        pending.reverse();
        Self {
            node,
            pending,
            built: NvsArray::new(),
            namespace,
            mark,
        }
    }
}

/// One [`Parsed`] subtree as the [`NODE`] instance a program holds, under the
/// namespace declarations `inherited` from wherever it is being spliced in —
/// none for a whole document, and the open elements' own for the one node a
/// reader answers with.
///
/// **Iterative, over a heap stack rather than the native one**, and that is the
/// whole reason it is written this way: [`DEPTH_CEILING`] is a thousand and a
/// task's stack is `nvs_host::TASK_STACK_SIZE`, which a frame per node exhausts
/// before the ceiling is reached — so a document nested a thousand deep took
/// the process down instead of being refused, which is a crash rather than the
/// bound. `Vec` grows on the heap, where the request's own memory limit already
/// accounts for it.
///
/// Depth is still bounded, by the reader that refused a document past the
/// ceiling and by [`crate::html`]'s parse flattening one past it — this
/// function is simply no longer the thing that has to survive the bound being
/// wrong.
///
/// It polls the request's deadline once per node it builds.`rule:http-server/time-is-bounded-inside-a-helper`: the deadline
/// is read once every [`nvs_runtime::DEADLINE_POLL_BATCH`] nodes. Cost: one
/// decrement per node, beside the instance the node already builds.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `member`, once it has passed, and
/// the memory limit's where the request cannot afford the next node.
/// Everything built so far is freed.
pub(crate) fn instance_polled(
    ctx: &Ctx,
    member: &str,
    node: Parsed,
    inherited: &[(String, Value)],
) -> Result<Value, Fault> {
    let mut deadline = nvs_runtime::DeadlineBatch::new(ctx);
    #[expect(
        unsafe_code,
        reason = "`built_tree` made this reference and gives it to this function alone"
    )]
    let built = built_tree(node, inherited, &mut deadline)
        .map(|tree| unsafe { OwnedValue::from_raw(tree) });
    // `finish` reads the deadline once more, so it can fail with a whole tree
    // built. The owner then frees the tree.
    deadline.finish(ctx, member)?;
    // `built_tree` answers `None` where the batch found the deadline passed,
    // which `finish` has just thrown for, and where the memory limit refused a
    // node, which is the recorded breach. So the last message is unreachable
    // from source, with no diagnostic to name.
    built.map(OwnedValue::into_raw).ok_or_else(|| {
        ctx.memory_breach().unwrap_or_else(|| {
            Fault::fatal(format!(
                "internal error: {member} stopped building with no limit passed"
            ))
        })
    })
}

/// The fixed part of what one node asks the memory limit for before it is
/// built: its instance, its two arrays and the headers of its two strings.
const NODE_COST: usize = 512;

/// The fixed part of what one attribute asks for: the headers of its two
/// strings, 40 bytes each and rounded up. The array asks for its own growth.
const ATTRIBUTE_COST: usize = 96;

/// What `node` asks the memory limit for, without its children. One element may
/// have as many attributes, and one text as many bytes, as the document has.
fn built_cost(node: &Parsed) -> usize {
    let attributes: usize = node
        .attributes
        .iter()
        .map(|(name, value)| ATTRIBUTE_COST + name.len() + value.len())
        .sum();
    NODE_COST + node.name.len() + node.text.len() + attributes
}

/// [`instance_polled`]'s walk. It asks for a node twice: before it is opened,
/// where its namespace declarations are copied, and before it is built. `None`
/// where `deadline` found the deadline passed, or where the request cannot
/// afford the next node, and then every reference the walk made is released.
fn built_tree(
    node: Parsed,
    inherited: &[(String, Value)],
    deadline: &mut nvs_runtime::DeadlineBatch,
) -> Option<Value> {
    if !nvs_runtime::budget::affords(built_cost(&node)) {
        return None;
    }
    let mut scope = Scope::of(inherited);
    let mut stack = vec![Building::opened(node, &mut scope)];
    loop {
        let next = stack
            .last()
            .map(|top| top.pending.last().unwrap_or(&top.node));
        if deadline.stopped() || !nvs_runtime::budget::affords(next.map_or(NODE_COST, built_cost)) {
            // Each frame's built children drop with the stack. Its namespace
            // is a reference of its own, and is released here.
            for frame in stack {
                #[expect(
                    unsafe_code,
                    reason = "the namespace is the one reference this frame owns, \
                              and the frame is dropped right after"
                )]
                drop(unsafe { OwnedValue::from_raw(frame.namespace) });
            }
            return None;
        }
        let top = stack
            .last_mut()
            .expect("the loop returns the moment the last frame is popped");
        if let Some(next) = top.pending.pop() {
            let frame = Building::opened(next, &mut scope);
            stack.push(frame);
            continue;
        }
        let done = stack
            .pop()
            .expect("the frame just read back is still the last one");
        scope.truncate(done.mark);
        let value = built(done.node, done.namespace, done.built);
        match stack.last_mut() {
            Some(parent) => parent.built.append(value),
            None => return Some(value),
        }
    }
}

/// One node with its children already built, as the [`NODE`] instance.
fn built(mut node: Parsed, namespace: Value, children: NvsArray) -> Value {
    let mut attributes = NvsArray::new();
    for (name, value) in std::mem::take(&mut node.attributes) {
        attributes.set(NvsStr::new(name.as_bytes()), Value::text(&value));
    }
    crate::instance::build(
        &NODE,
        [
            Value::int(node.kind.ordinal()),
            Value::text(&node.name),
            Value::text(&node.text),
            Value::array(attributes),
            Value::array(children),
            namespace,
        ],
    )
}

/// One of a receiver's slots, **retained** — the caller takes over the
/// reference this answers with, since `crate::instance::slot` borrows.
///
/// # Errors
///
/// A `Fault::fatal` if the receiver is not one of [`NODE`]'s instances, which
/// the compile-time signature rules out.
fn held(receiver: Value, index: usize, member: &str) -> Result<Value, Fault> {
    let object = crate::instance::receiver(receiver, &NODE, member)?;
    Ok(kept(crate::instance::slot(object, index)).into_raw())
}

/// A value the receiver's tree owns, with a reference of its own for the
/// answer that outlives this call.
fn kept(borrowed: Value) -> OwnedValue {
    #[expect(
        unsafe_code,
        reason = "the receiver owns the reference behind this borrowed read, \
                  so the value is live and the caller needs one of its own"
    )]
    unsafe {
        OwnedValue::retained(borrowed)
    }
}

/// Which of the five kinds a [`NODE`] instance is.
///
/// # Errors
///
/// A `Fault::fatal` for a slot this module did not write.
fn kind_of(receiver: *mut ObjHeader, member: &str) -> Result<Kind, Fault> {
    let held = crate::instance::slot(receiver, KIND_SLOT);
    held.as_int()
        .and_then(|ordinal| Kind::ALL.into_iter().find(|kind| kind.ordinal() == ordinal))
        .ok_or_else(|| wrong_slot(&NODE, member, KIND_SLOT, held))
}

/// A count of this module's own, as the `uint` a slot holds.
fn counted(count: usize) -> Value {
    Value::uint(u64::try_from(count).expect("a count taken off a document is under `u64::MAX`"))
}

/// Slot `index` of a reader or a writer, as the count it holds.
///
/// # Errors
///
/// A `Fault::fatal` for a slot holding anything else, which only a bug in this
/// module can produce: those slots are written by the two constructors and by
/// the members that step them, and by nothing else.
fn count_slot(
    class: &CoreClass,
    receiver: *mut ObjHeader,
    index: usize,
    member: &str,
) -> Result<usize, Fault> {
    let held = crate::instance::slot(receiver, index);
    held.as_uint()
        .and_then(|count| usize::try_from(count).ok())
        .ok_or_else(|| wrong_slot(class, member, index, held))
}

/// The fault for a slot holding something this module did not write there.
fn wrong_slot(class: &CoreClass, member: &str, index: usize, held: Value) -> Fault {
    Fault::fatal(format!(
        "{}::{member} found tag {} in its `{}` slot",
        class.name,
        held.tag_byte(),
        class.slots[index]
    ))
}

/// [`nvs_core_xml_reader_read`]'s body: one step of a walk, over the slots that
/// hold its position.
///
/// Over a `string`, a reader's whole state is those slots — the document's own
/// text, a cursor into it, the stack of open names, and the two counts — so it
/// has no native allocation behind it. Over any other source, the text is a
/// [`Window`] filed on the request, read through [`read_window`]. What this
/// builds per call is one node.
///
/// # Errors
///
/// A `ParseError` for a document that is not well-formed where the walk has
/// reached, and a `Fault::fatal` for a slot this module wrote wrong. A refusal
/// writes no slot at all, so asking again reads from the same place and reports
/// the same sentence rather than skipping the node it refused. [`grow`]'s, for
/// a byte source.
fn read(ctx: &mut Ctx, receiver: Value) -> Result<Value, Fault> {
    let object = crate::instance::receiver(receiver, &READER, "read")?;
    let window = crate::instance::slot(object, WINDOW_SLOT).as_uint();
    let held = crate::instance::slot(object, ROOTED_SLOT);
    let mut rooted = held
        .as_bool()
        .ok_or_else(|| wrong_slot(&READER, "read", ROOTED_SLOT, held))?;
    let held = crate::instance::slot(object, STACK_SLOT);
    held.array_ptr()
        .ok_or_else(|| wrong_slot(&READER, "read", STACK_SLOT, held))?;
    let held = crate::instance::slot(object, SCOPES_SLOT);
    held.array_ptr()
        .ok_or_else(|| wrong_slot(&READER, "read", SCOPES_SLOT, held))?;
    let mut open = Open {
        reader: object,
        depth: count_slot(&READER, object, OPEN_SLOT, "read")?,
    };

    let stepped = match window {
        None => {
            let held = crate::instance::slot(object, DOCUMENT_SLOT);
            let document = held
                .as_text()
                .ok_or_else(|| wrong_slot(&READER, "read", DOCUMENT_SLOT, held))?;
            let mut scan = Reader::at(document, count_slot(&READER, object, CURSOR_SLOT, "read")?)
                .with_deadline(nvs_runtime::DeadlineBatch::new(ctx));
            let start = scan.pos == 0;
            let stepped = match scan.step(&mut open, &mut rooted, start) {
                Err(why) if why == DEADLINE_PASSED => return Err(deadline_stop(ctx, READ_MEMBER)),
                stepped => stepped.map_err(refusal)?,
            };
            crate::instance::set_slot(object, CURSOR_SLOT, counted(scan.pos));
            stepped
        }
        Some(key) => match read_window(ctx, object, key, &mut open, &mut rooted)? {
            Some(stepped) => stepped,
            None => {
                crate::instance::set_slot(object, DEPTH_SLOT, counted(0));
                return Ok(Value::null());
            }
        },
    };
    let depth = open.depth();

    crate::instance::set_slot(object, OPEN_SLOT, counted(depth));
    crate::instance::set_slot(object, ROOTED_SLOT, Value::bool(rooted));
    let Some((node, at)) = stepped else {
        crate::instance::set_slot(object, DEPTH_SLOT, counted(0));
        return Ok(Value::null());
    };
    crate::instance::set_slot(object, DEPTH_SLOT, counted(at));
    let held = crate::instance::slot(object, SCOPES_SLOT);
    let scopes = held
        .array_ptr()
        .ok_or_else(|| wrong_slot(&READER, "read", SCOPES_SLOT, held))?;
    let carried = inherited(&crate::arr::borrowed(scopes), at, &node);
    instance_polled(ctx, READ_MEMBER, node, &carried)
}

/// The fault a walk's refusal `why` is: the memory limit's `FATAL` for a
/// breach, as it is for the parse, and a `ParseError` for everything else.
fn refusal(why: String) -> Fault {
    if why == UNAFFORDABLE {
        return Fault::fatal(format!("{READER_NAME}::read(): {why}."));
    }
    // The sentence is the reader's and the period is here, exactly as the
    // parse's is, so no message has to remember to end like one.
    Fault::thrown_as(ThrownClass::Parse, format!("{READER_NAME}::read(): {why}."))
}

/// The member a reader's source is taken by, for [`ByteSource`]'s messages.
const READER_MEMBER: &str = "Core\\Xml::reader";

/// The member a deadline stop inside a streaming walk names.
const READ_MEMBER: &str = r"Core\Xml\Reader::read";

/// The member a deadline stop inside [`source`] names.
const SOURCE_MEMBER: &str = r"Core\Xml\Node::source";

/// The member a stop inside [`text_content`] names.
const TEXT_CONTENT_MEMBER: &str = r"Core\Xml\Node::textContent";

/// The text a walk over a byte source reads from: one window of the source,
/// decoded to UTF-8, filed on the request beside the slots.
///
/// **One window.** [`Self::start`] moves forward as each node is given, and
/// the text before it is dropped the next time the window grows. So the
/// window holds the node being read, plus at most the chunk that was read to
/// finish it. A node that does not fit in what has been read is read again
/// from its start once more text is in. [`grow`] then reads at least as much
/// as the window holds, so a long node is scanned a constant number of times
/// per byte. **What it spends:** the largest node, about twice over, plus one
/// chunk, per open walk.
#[derive(Debug)]
struct Window {
    /// The bytes the document is read from, `None` once it is read to its
    /// end or has failed.
    source: Option<ByteSource>,
    /// What a message calls the source: the file's path, or `the document`.
    origin: String,
    /// The decoded text. Everything before [`Self::start`] is given already.
    text: String,
    /// Where the next step reads from in [`Self::text`].
    start: usize,
    /// Decoded octets not yet moved into [`Self::text`]: a UTF-8 sequence
    /// that the last chunk cut.
    raw: Vec<u8>,
    /// The source's first bytes, kept until there are enough to tell its byte
    /// order mark, and `None` from then on.
    head: Option<Vec<u8>>,
    /// The UTF-16 decoder a byte order mark chose, or `None` for UTF-8.
    decoder: Option<StreamDecoder>,
    /// How many of the source's bytes are in [`Self::text`], for the offset a
    /// message names.
    taken: u64,
    /// Whether a node has been given, so the XML declaration is behind it.
    begun: bool,
    /// Whether the source has been read to its end.
    ended: bool,
    /// Whether the walk is over: the end was given, or a read failed.
    done: bool,
    /// The `ParseError` bytes that are not text raised, given again by every
    /// later read, as a refusal of the document is.
    broken: Option<String>,
}

impl Window {
    /// A window over `source` that has read nothing yet.
    fn over(source: ByteSource) -> Self {
        let origin = source
            .path()
            .map_or_else(|| "the document".to_owned(), |path| format!("`{path}`"));
        Self {
            source: Some(source),
            origin,
            text: String::new(),
            start: 0,
            raw: Vec::new(),
            head: Some(Vec::new()),
            decoder: None,
            taken: 0,
            begun: false,
            ended: false,
            done: false,
            broken: None,
        }
    }

    /// Takes one chunk off the source, or the end of it where `last` is set.
    ///
    /// The first [`StreamDecoder::MARK`] bytes are kept until the byte order
    /// mark can be told. A UTF-16 mark chooses the decoder, and anything else
    /// is read as UTF-8.
    ///
    /// # Errors
    ///
    /// The `ParseError` for bytes that are not text, which [`Self::broken`]
    /// then keeps, and the memory limit's `FATAL`.
    fn take(&mut self, chunk: &[u8], last: bool) -> Result<(), Fault> {
        let Some(head) = &mut self.head else {
            return self.decode(chunk, last);
        };
        crate::regex::grow_bytes(head, chunk.len(), READER_MEMBER)?;
        head.extend_from_slice(chunk);
        if head.len() < StreamDecoder::MARK && !last {
            return Ok(());
        }
        let head = self.head.take().unwrap_or_default();
        // `Core\Charset::Utf8` is case 0: what a source with no mark is read as.
        let (skip, decoder) = StreamDecoder::start(&Value::int(0), &head, READER_MEMBER)?;
        self.decoder = decoder;
        self.taken = u64::try_from(skip).unwrap_or(u64::MAX);
        self.decode(&head[skip..], last)
    }

    /// Appends `chunk` to [`Self::text`], decoded, keeping a cut UTF-8
    /// sequence in [`Self::raw`] until the next chunk ends it.
    ///
    /// Each buffer asks the request's memory limit for the whole block it grows
    /// into, because the old block is there until its bytes are moved.
    fn decode(&mut self, chunk: &[u8], last: bool) -> Result<(), Fault> {
        if let Some(decoder) = &mut self.decoder {
            let most = decoder.room(chunk.len()).unwrap_or(usize::MAX);
            crate::regex::grow_bytes(&mut self.raw, most, READER_MEMBER)?;
            if let Err(offset) = decoder.decode(chunk, last, &mut self.raw) {
                return Err(self.not_text(offset, "UTF-16"));
            }
        } else {
            crate::regex::grow_bytes(&mut self.raw, chunk.len(), READER_MEMBER)?;
            self.raw.extend_from_slice(chunk);
        }
        let valid = match std::str::from_utf8(&self.raw) {
            Ok(text) => text.len(),
            Err(err) if err.error_len().is_none() && !last => err.valid_up_to(),
            Err(err) => {
                let offset = self
                    .taken
                    .saturating_add(u64::try_from(err.valid_up_to()).unwrap_or(u64::MAX));
                return Err(self.not_text(offset, "UTF-8"));
            }
        };
        // The text before the window's start is given already, so it goes now,
        // before the window grows.
        self.text.drain(..self.start);
        self.start = 0;
        if let Ok(text) = std::str::from_utf8(&self.raw[..valid]) {
            crate::regex::grow(&mut self.text, text.len(), READER_MEMBER)?;
            self.text.push_str(text);
        }
        self.raw.drain(..valid);
        self.taken = self
            .taken
            .saturating_add(u64::try_from(valid).unwrap_or(u64::MAX));
        Ok(())
    }

    /// The `ParseError` for the byte at `offset`, which is not `what`, kept so
    /// every later read gives it again.
    fn not_text(&mut self, offset: u64, what: &str) -> Fault {
        let why = format!(
            "{READER_NAME}::read(): byte {offset} of {} is not {what} text. Convert the bytes to \
             UTF-8 with `Core\\Encoding` first.",
            self.origin
        );
        self.broken = Some(why.clone());
        Fault::thrown_as(ThrownClass::Parse, why)
    }

    /// Ends the walk: every later read gives `null`, and every buffer is freed.
    fn finish(&mut self) {
        self.done = true;
        self.ended = true;
        self.source = None;
        self.text = String::new();
        self.start = 0;
        self.raw = Vec::new();
        self.head = None;
        self.decoder = None;
    }
}

impl nvs_runtime::HeldReader for Window {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// The walk's [`Window`], as the type this module filed it as.
///
/// # Errors
///
/// A [`Fault::fatal`] where the task holds no such window, which only a walk
/// read in a task other than the one that made it can reach.
fn window_at(ctx: &mut Ctx, key: u64) -> Result<&mut Window, Fault> {
    ctx.open_reader_mut(key)
        .and_then(|held| held.as_any_mut().downcast_mut::<Window>())
        .ok_or_else(|| {
            Fault::fatal(format!(
                "A `{READER_NAME}` was read in a task other than the one that called \
                 `{READER_MEMBER}`. A reader works only in that task."
            ))
        })
}

/// One step of a walk over a byte source, or `None` once the walk is over.
///
/// The step runs over the window. Where it reached the window's end and the
/// source has more, its result could change, so nothing it did is kept: more
/// is read and the step runs again from the same place, with `open` and
/// `rooted` as they were.
///
/// # Errors
///
/// [`refusal`]'s, [`grow`]'s, and the `ParseError` a broken window keeps.
fn read_window(
    ctx: &mut Ctx,
    object: *mut ObjHeader,
    key: u64,
    open: &mut Open,
    rooted: &mut bool,
) -> Result<Option<Option<(Parsed, usize)>>, Fault> {
    let depth = open.depth;
    let was_rooted = *rooted;
    loop {
        // One poll per window the walk reads, and the reader polls once every
        // 256 nodes inside it. Cost: one relaxed load per window.
        nvs_runtime::poll_deadline(ctx, READ_MEMBER)?;
        let deadline = nvs_runtime::DeadlineBatch::new(ctx);
        let window = window_at(ctx, key)?;
        if let Some(why) = &window.broken {
            return Err(Fault::thrown_as(ThrownClass::Parse, why.clone()));
        }
        if window.done {
            return Ok(None);
        }
        open.depth = depth;
        *rooted = was_rooted;
        let mut scan = Reader::windowed(&window.text[window.start..]).with_deadline(deadline);
        let stepped = scan.step(open, rooted, !window.begun);
        let (read, edge) = (scan.pos, scan.edge.get());
        drop(scan);
        if matches!(&stepped, Err(why) if why == DEADLINE_PASSED) {
            return Err(deadline_stop(ctx, READ_MEMBER));
        }
        if edge && !window.ended {
            let want = (window.text.len() - window.start).max(1);
            if let Err(fault) = grow(ctx, key, crate::instance::slot(object, DOCUMENT_SLOT), want) {
                if window_at(ctx, key)?.done {
                    crate::instance::set_slot(object, DOCUMENT_SLOT, Value::null());
                }
                return Err(fault);
            }
            continue;
        }
        let stepped = stepped.map_err(refusal)?;
        window.start += read;
        window.begun = true;
        if stepped.is_none() {
            window.finish();
            crate::instance::set_slot(object, DOCUMENT_SLOT, Value::null());
        }
        return Ok(Some(stepped));
    }
}

/// Reads at least `want` more bytes off the walk's source into its window, or
/// up to the end of the source.
///
/// **The source is taken out of the window for one read**, because the read
/// needs the context the window is filed in, as `Core\Csv::rows` does. A
/// failed read ends the walk, so a later `read` gives `null`.
///
/// # Errors
///
/// [`ByteSource::next_chunk`]'s, such as a `RuntimeError` for a file closed
/// under the walk, the memory limit's `FATAL`, and [`Window::take`]'s
/// `ParseError` for bytes that are not text.
fn grow(ctx: &mut Ctx, key: u64, holder: Value, want: usize) -> Result<(), Fault> {
    let mut added = 0usize;
    while added < want {
        let window = window_at(ctx, key)?;
        let Some(mut source) = window.source.take() else {
            window.ended = true;
            return Ok(());
        };
        let taken = match source.next_chunk(ctx, holder) {
            Ok(Some(chunk)) => {
                let bytes = chunk.bytes();
                added = added.saturating_add(bytes.len());
                window_at(ctx, key).and_then(|window| window.take(bytes, false))
            }
            Ok(None) => window_at(ctx, key).and_then(|window| {
                window.ended = true;
                window.take(&[], true)
            }),
            Err(fault) => Err(fault),
        };
        let window = window_at(ctx, key)?;
        match taken {
            Ok(()) if window.ended => return Ok(()),
            Ok(()) => window.source = Some(source),
            Err(fault) => {
                drop(source);
                if window.broken.is_none() {
                    window.finish();
                } else {
                    window.source = None;
                    window.ended = true;
                }
                return Err(fault);
            }
        }
    }
    Ok(())
}

/// The declarations, of those the elements open above `depth` wrote, that
/// `node`'s names resolve against — the innermost one of each prefix an element
/// in `node` is written with.
///
/// A streaming walk holds its ancestors where a tree door holds its descendants
/// (`rule:core-classes/xml-tree-and-stream`), so this is the scope
/// [`Building::opened`] carries down a tree, read back off the slots a reader
/// keeps it in between two calls. Only the prefixes `node` uses are looked up,
/// one hash lookup per open element each, so a read costs the same under a
/// root declaring one prefix as under one declaring a hundred thousand.
///
/// Each URI is borrowed from the reader's own slots, so a read shares the
/// string its declaration made rather than copying it.
fn inherited(scopes: &NvsArray, depth: usize, node: &Parsed) -> Vec<(String, Value)> {
    let mut wanted: HashSet<&str> = HashSet::new();
    let mut walk = vec![node];
    while let Some(next) = walk.pop() {
        if next.kind == Kind::Element && prefix_of(&next.name) != "xml" {
            wanted.insert(prefix_of(&next.name));
        }
        walk.extend(&next.children);
    }
    let mut carried = Vec::new();
    for prefix in wanted {
        let attribute = if prefix.is_empty() {
            "xmlns".to_owned()
        } else {
            format!("xmlns:{prefix}")
        };
        let uri = (0..depth).rev().find_map(|open| {
            let at = i64::try_from(open).expect("`DEPTH_CEILING` is far under `i64::MAX`");
            let declarations = scopes.get_index(at)?.array_ptr()?;
            crate::arr::borrowed(declarations)
                .get(attribute.as_bytes())
                .filter(|uri| uri.as_text().is_some())
        });
        if let Some(uri) = uri {
            carried.push((prefix.to_owned(), uri));
        }
    }
    carried
}

// ============================================================================
// The members
// ============================================================================

nvs_runtime::nvs_helper! {
    /// `Core\Xml::parse(string $document): Core\Xml\Node` — replacing
    /// `DOMDocument::load`, `simplexml_load_string` and `xml_parse`.
    ///
    /// The refusal is the point: malformed XML throws here, where the WHATWG
    /// parser on `Core\Html` cannot, and one API flipping between the two under
    /// a flag is what `rule:core-classes/html-parsing` retired.
    fn nvs_core_xml_parse(ctx, args: [1]) {
        // unreachable from source: the parameter is `CoreTy::Text`, so anything
        // that is not a `string` is `E0401` at the call site.
        let Some(document) = args[0].as_text() else {
            return Err(Fault::fatal(format!(
                "Core\\Xml::parse expected a `string`, got tag {}",
                args[0].tag_byte()
            )));
        };
        match parse_polled(ctx, "Core\\Xml::parse", document)? {
            Ok(tree) => instance_polled(ctx, "Core\\Xml::parse", tree, &[]),
            // A breach is the limit's `FATAL`, never a `ParseError` a `catch`
            // could swallow and carry on past.
            Err(why) if why == UNAFFORDABLE => Err(ctx
                .memory_breach()
                .unwrap_or_else(|| Fault::fatal(format!("{NAME}::parse(): {why}.")))),
            // The sentence is the reader's and the period is here, so no
            // message inside it has to remember to end like one.
            Err(why) => Err(Fault::thrown_as(
                ThrownClass::Parse,
                format!("{NAME}::parse(): {why}."),
            )),
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `$node->kind(): Core\Xml\Node::Kind` — which of the five this is.
    ///
    /// An enum answers as its ordinal, exactly as a user-declared enum does
    /// (`rule:enums/closed-integer-type`), and the slot already holds it.
    fn nvs_core_xml_node_kind(_ctx, args: [1]) {
        let receiver = crate::instance::receiver(args[0], &NODE, "kind")?;
        Ok(crate::instance::slot(receiver, KIND_SLOT))
    }
}

nvs_runtime::nvs_helper! {
    /// `$node->name(): tainted string` — an element's tag name or a processing
    /// instruction's target.
    fn nvs_core_xml_node_name(_ctx, args: [1]) {
        held(args[0], NAME_SLOT, "name")
    }
}

nvs_runtime::nvs_helper! {
    /// `$node->namespaceUri(): ?tainted string` — the namespace this element's
    /// name is in, or `null` where nothing put it in one.
    ///
    /// A slot read like its siblings: the scope an element sits in is known
    /// while the tree is being built and is gone afterwards, so the answer is
    /// resolved there rather than walked for here (the module's § *A name is as
    /// written*).
    fn nvs_core_xml_node_namespace_uri(_ctx, args: [1]) {
        held(args[0], NAMESPACE_SLOT, "namespaceUri")
    }
}

nvs_runtime::nvs_helper! {
    /// `$node->text(): tainted string` — the character data this node carries
    /// itself.
    fn nvs_core_xml_node_text(_ctx, args: [1]) {
        held(args[0], TEXT_SLOT, "text")
    }
}

nvs_runtime::nvs_helper! {
    /// `$node->attributes(): array<tainted string>` — this element's
    /// attributes, in written order.
    fn nvs_core_xml_node_attributes(_ctx, args: [1]) {
        held(args[0], ATTRIBUTES_SLOT, "attributes")
    }
}

nvs_runtime::nvs_helper! {
    /// `$node->children(): array<Core\Xml\Node>` — this node's children, in
    /// document order.
    fn nvs_core_xml_node_children(_ctx, args: [1]) {
        held(args[0], CHILDREN_SLOT, "children")
    }
}

/// Calls `found` on each element under `node` that matches `selector`, in
/// document order, until it breaks.
///
/// `member` is the bare name of the calling member.
///
/// # Errors
///
/// The `RuntimeError` a malformed `Core\Regex` pattern throws, for a malformed
/// selector, and the deadline's `FATAL`. The caller then drops what it
/// collected.
fn searched(
    ctx: &Ctx,
    node: Value,
    selector: Value,
    member: &str,
    mut found: impl FnMut(Value) -> ControlFlow<()>,
) -> Result<(), Fault> {
    // unreachable from source: the parameter is `CoreTy::Text`, so anything
    // that is not a `string` is `E0401` at the call site.
    let text = selector.as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "{NODE_NAME}::{member} expected a `string`, got tag {}",
            selector.tag_byte()
        ))
    })?;
    let selector = selector::parse(text)
        .map_err(|why| Fault::thrown(format!("{NODE_NAME}::{member}(): {}.", why.thrown(text))))?;
    let mut deadline = nvs_runtime::DeadlineBatch::new(ctx);
    selector::descend(
        node,
        selector::Reached::default(),
        member,
        &mut deadline,
        |child, receiver, kind, under| {
            if kind != Kind::Element {
                return Ok(ControlFlow::Continue(under));
            }
            let (whole, reached) = selector.matches(receiver, under, member)?;
            Ok(if whole && found(child).is_break() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(reached)
            })
        },
    )?;
    deadline.finish(ctx, &format!("{NODE_NAME}::{member}"))
}

nvs_runtime::nvs_helper! {
    /// `$node->find(string $selector): ?Core\Xml\Node` — the first element
    /// under this one that matches.
    ///
    /// What it spends is [`selector`]'s § *Memory*, and nothing after it
    /// returns.
    fn nvs_core_xml_node_find(ctx, args: [2]) {
        let mut first = None;
        searched(ctx, args[0], args[1], "find", |node| {
            first = Some(kept(node));
            ControlFlow::Break(())
        })?;
        Ok(first.map_or_else(Value::null, OwnedValue::into_raw))
    }
}

nvs_runtime::nvs_helper! {
    /// `$node->findAll(string $selector): array<Core\Xml\Node>` — every
    /// element under this one that matches, in document order.
    ///
    /// What it spends beside [`selector`]'s § *Memory*: the array it returns,
    /// with one reference per match.
    fn nvs_core_xml_node_find_all(ctx, args: [2]) {
        let mut every = NvsArray::new();
        searched(ctx, args[0], args[1], "findAll", |node| {
            every.append(kept(node).into_raw());
            ControlFlow::Continue(())
        })?;
        Ok(Value::array(every))
    }
}

/// The text of every text node under `node`, in document order, or the text a
/// node that is no element and no document carries itself.
///
/// What it spends: the text it builds, which asks the request's budget before
/// each time it grows, and [`selector`]'s walk.
///
/// # Errors
///
/// The memory limit's and the deadline's `FATAL`, and a `Fault::fatal` for a
/// slot this module did not write.
fn text_content(ctx: &Ctx, node: Value) -> Result<Value, Fault> {
    let member = "textContent";
    let receiver = crate::instance::receiver(node, &NODE, member)?;
    if !matches!(kind_of(receiver, member)?, Kind::Element | Kind::Document) {
        return held(node, TEXT_SLOT, member);
    }
    let mut out = String::new();
    let mut deadline = nvs_runtime::DeadlineBatch::new(ctx);
    selector::descend(node, (), member, &mut deadline, |_, receiver, kind, ()| {
        if kind == Kind::Text {
            let held = crate::instance::slot(receiver, TEXT_SLOT);
            let text = held
                .as_text()
                .ok_or_else(|| wrong_slot(&NODE, member, TEXT_SLOT, held))?;
            afford_growing(TEXT_CONTENT_MEMBER, &out, out.capacity(), text.len())?;
            out.push_str(text);
        }
        Ok(ControlFlow::Continue(()))
    })?;
    deadline.finish(ctx, TEXT_CONTENT_MEMBER)?;
    Ok(Value::text(&out))
}

nvs_runtime::nvs_helper! {
    /// `$node->textContent(): tainted string` — all the text inside this node.
    fn nvs_core_xml_node_text_content(ctx, args: [1]) {
        text_content(ctx, args[0])
    }
}

/// One step of [`source`]'s walk: a node whose own text is not written yet, or
/// an end tag waiting under the children it closes.
enum Step {
    /// A node still to be written, and its children after it.
    Node(Value),
    /// Text to append once everything pushed over it has been written.
    Closed(String),
}

/// The refusal [`source`] makes for a tree with no XML spelling:
/// `LogicError`, which is what `Core\Json::encode` already refuses a value it
/// cannot write with.
///
/// # Errors
///
/// Always — this is the error, and the `Result` is so a caller writes
/// `return refused(…)` rather than wrapping it.
fn refused<T>(why: &str) -> Result<T, Fault> {
    Err(Fault::thrown_as(
        ThrownClass::Logic,
        // The sentence is the caller's and the period is here, exactly as the
        // parse's and the writer's are.
        format!("{NODE_NAME}::source(): {why}."),
    ))
}

/// `text` refused if it holds a character a document cannot write.
///
/// # Errors
///
/// A `LogicError` naming the character, which is [`writable`]'s refusal made
/// from the other door: the rule about what a document can carry is the
/// module's and not either writer's.
fn carried(text: &str) -> Result<(), Fault> {
    match unwritable(text) {
        Some(ch) => refused(&format!(
            "the text holds U+{:04X}, which a document has no way to write",
            u32::from(ch)
        )),
        None => Ok(()),
    }
}

/// Refuses before up to `more` bytes are written onto `out`, when the request
/// cannot afford them.
///
/// The text [`source`] builds is Rust memory, which the allocator counts and
/// never refuses, and escaping writes up to six bytes for each one the tree
/// holds, so without this a tree near the ceiling is written out several times
/// past it before the first Novis allocation notices. What is asked for is the
/// escaped copy plus the buffer `out` grows into when it is full.
///
/// # Errors
///
/// The memory limit's `FATAL`, as [`nvs_runtime::affordable`] gives it.
fn afford_writing(out: &str, capacity: usize, more: usize) -> Result<(), Fault> {
    afford_growing(SOURCE_MEMBER, out, capacity, more)
}

/// [`afford_writing`], for any member that builds a text out of a tree.
/// `member` is the one the fault names.
///
/// # Errors
///
/// [`afford_writing`]'s.
fn afford_growing(member: &str, out: &str, capacity: usize, more: usize) -> Result<(), Fault> {
    let needed = out.len().saturating_add(more);
    let grown = if needed > capacity {
        needed.max(capacity.saturating_mul(2))
    } else {
        0
    };
    nvs_runtime::affordable(Some(grown.saturating_add(more)), member).map(drop)
}

/// One node's subtree as the Rust tree a parse builds, so a member that reads
/// a document can read a node a program already holds. `Core\Markdown::fromHtml`
/// is the one caller.
///
/// **Iterative**, for [`source`]'s reason: the stack is on the heap. Each
/// text and list asks the memory limit before it is copied, so a copy of a
/// tree near the limit stops at the limit's `FATAL`.
///
/// What it spends: the copy, which is the subtree's size, plus one entry per
/// node on the path from `node` to where the walk is, and that entry's
/// children still to read. The caller drops it before it returns.
///
/// # Errors
///
/// A `Fault::fatal` for a value that is not a node or a slot this module did
/// not write, and the memory limit's `FATAL`.
pub(crate) fn parsed_of(node: Value, member: &str) -> Result<Parsed, Fault> {
    crate::html::caught(None, || parsed_read(node, member), member)?
}

/// [`parsed_of`], which stops at the memory limit by an unwind.
fn parsed_read(node: Value, member: &str) -> Result<Parsed, Fault> {
    use crate::html::{copied, pushed};

    let mut stack: Vec<(Parsed, Vec<Value>)> = Vec::new();
    let mut next = Some(node);
    loop {
        if let Some(node) = next.take() {
            let receiver = crate::instance::receiver(node, &NODE, member)?;
            let kind = kind_of(receiver, member)?;
            let named = crate::instance::slot(receiver, NAME_SLOT);
            let name = named
                .as_text()
                .ok_or_else(|| wrong_slot(&NODE, member, NAME_SLOT, named))?;
            let carries = crate::instance::slot(receiver, TEXT_SLOT);
            let text = carries
                .as_text()
                .ok_or_else(|| wrong_slot(&NODE, member, TEXT_SLOT, carries))?;
            let mut built = Parsed::new(kind);
            built.name = copied(name);
            built.text = copied(text);
            let attributes = crate::instance::slot(receiver, ATTRIBUTES_SLOT);
            let pairs = attributes
                .array_ptr()
                .ok_or_else(|| wrong_slot(&NODE, member, ATTRIBUTES_SLOT, attributes))?;
            let pairs = crate::arr::borrowed(pairs);
            let mut from = 0usize;
            while let Some(at) = pairs.next_slot(from) {
                from = at + 1;
                let key = pairs
                    .key_at(at)
                    .ok_or_else(|| wrong_slot(&NODE, member, ATTRIBUTES_SLOT, attributes))?;
                let attribute = std::str::from_utf8(key.as_bytes())
                    .map_err(|_| wrong_slot(&NODE, member, ATTRIBUTES_SLOT, attributes))?;
                let held = pairs
                    .value_at(at)
                    .expect("next_slot only names live entries");
                let value = held
                    .as_text()
                    .ok_or_else(|| wrong_slot(&NODE, member, ATTRIBUTES_SLOT, held))?;
                pushed(&mut built.attributes, (copied(attribute), copied(value)));
            }
            let listed = crate::instance::slot(receiver, CHILDREN_SLOT);
            let list = listed
                .array_ptr()
                .ok_or_else(|| wrong_slot(&NODE, member, CHILDREN_SLOT, listed))?;
            let list = crate::arr::borrowed(list);
            let mut children = Vec::new();
            let mut from = 0usize;
            while let Some(at) = list.next_slot(from) {
                from = at + 1;
                let child = list
                    .value_at(at)
                    .expect("next_slot only names live entries");
                pushed(&mut children, child);
            }
            children.reverse();
            pushed(&mut stack, (built, children));
        }
        let top = stack
            .last_mut()
            .expect("a node was pushed above or is still open");
        if let Some(child) = top.1.pop() {
            next = Some(child);
            continue;
        }
        let (done, _) = stack.pop().expect("the frame just read to its end");
        match stack.last_mut() {
            Some(parent) => pushed(&mut parent.0.children, done),
            None => return Ok(done),
        }
    }
}

/// One node's subtree as the document text a parse reads this same tree back
/// out of.
///
/// **Iterative, over a heap stack rather than the native one**, for
/// [`instance_polled`]'s reason: a frame per node exhausts a task's stack before
/// [`DEPTH_CEILING`] is reached, so a document deep enough to be interesting
/// would take the process down instead of being written.
///
/// **The XML rules are the writer's own** — [`is_name`], [`escaped`] and
/// [`quoted`] are shared with it — so the two ways a document leaves this
/// module spell one thing one way. What differs from [`crate::html`]'s
/// serialiser is what `rule:core-classes/html-parsing` says it should, and the
/// module doc's *the way back out of a tree* is where both differences are
/// stated: an end tag on every element, and a refusal where that parser
/// recovered.
///
/// What it spends: the text it is building, plus one entry per node on the path
/// from the root to where the walk is, and the children of the node it is
/// looking at. Every piece of text asks [`afford_writing`] before it is
/// written, so a request stops at its memory limit while the text grows.
///
/// # Errors
///
/// A `LogicError` for a tree with no XML spelling, and a `Fault::fatal` for a
/// slot this module did not write.
fn source(
    node: Value,
    mut deadline: Option<&mut nvs_runtime::DeadlineBatch>,
) -> Result<String, Fault> {
    let mut out = String::new();
    let mut steps = vec![Step::Node(node)];
    while let Some(step) = steps.pop() {
        // One deadline step per node and per end tag. A stopped walk returns
        // no text, and the caller's `finish` reports the deadline.
        if deadline
            .as_deref_mut()
            .is_some_and(nvs_runtime::DeadlineBatch::stopped)
        {
            return Ok(String::new());
        }
        let node = match step {
            Step::Closed(tag) => {
                afford_writing(&out, out.capacity(), tag.len())?;
                out.push_str(&tag);
                continue;
            }
            Step::Node(node) => node,
        };
        let receiver = crate::instance::receiver(node, &NODE, "source")?;
        let kind = kind_of(receiver, "source")?;
        let named = crate::instance::slot(receiver, NAME_SLOT);
        let name = named
            .as_text()
            .ok_or_else(|| wrong_slot(&NODE, "source", NAME_SLOT, named))?;
        let carries = crate::instance::slot(receiver, TEXT_SLOT);
        let text = carries
            .as_text()
            .ok_or_else(|| wrong_slot(&NODE, "source", TEXT_SLOT, carries))?;

        match kind {
            // A document is its children and nothing of its own: a parse leaves
            // no declaration behind, so there is none to write back.
            Kind::Document => {}
            Kind::Element => {
                if !is_name(name) {
                    return refused(&format!(
                        "`{name}` is not a name a document can write",
                        name = nvs_runtime::quoted(name)
                    ));
                }
                afford_writing(&out, out.capacity(), name.len().saturating_mul(2) + 5)?;
                out.push('<');
                out.push_str(name);
                let attributes = crate::instance::slot(receiver, ATTRIBUTES_SLOT);
                let pairs = attributes
                    .array_ptr()
                    .ok_or_else(|| wrong_slot(&NODE, "source", ATTRIBUTES_SLOT, attributes))?;
                let pairs = crate::arr::borrowed(pairs);
                let mut from = 0usize;
                while let Some(at) = pairs.next_slot(from) {
                    from = at + 1;
                    let key = pairs
                        .key_at(at)
                        .ok_or_else(|| wrong_slot(&NODE, "source", ATTRIBUTES_SLOT, attributes))?;
                    let attribute = std::str::from_utf8(key.as_bytes())
                        .map_err(|_| wrong_slot(&NODE, "source", ATTRIBUTES_SLOT, attributes))?;
                    let held = pairs
                        .value_at(at)
                        .expect("next_slot only names live entries");
                    let value = held
                        .as_text()
                        .ok_or_else(|| wrong_slot(&NODE, "source", ATTRIBUTES_SLOT, held))?;
                    if !is_name(attribute) {
                        return refused(&format!(
                            "`{attribute}` is not a name a document can write",
                            attribute = nvs_runtime::quoted(attribute)
                        ));
                    }
                    carried(value)?;
                    afford_writing(&out, out.capacity(), attribute.len() + 4)?;
                    out.push(' ');
                    out.push_str(attribute);
                    out.push_str("=\"");
                    in_pieces(value, quoted, |piece| {
                        // One byte more, for the quote after the last piece.
                        afford_writing(&out, out.capacity(), piece.len() + 1)?;
                        out.push_str(piece);
                        Ok(())
                    })?;
                    out.push('"');
                }
                out.push('>');
                steps.push(Step::Closed(format!("</{name}>")));
            }
            Kind::Text => {
                carried(text)?;
                in_pieces(text, escaped, |piece| {
                    afford_writing(&out, out.capacity(), piece.len())?;
                    out.push_str(piece);
                    Ok(())
                })?;
            }
            Kind::Comment => {
                if text.contains("--") || text.ends_with('-') {
                    return refused(
                        "a comment has no escape grammar, so it cannot hold `--` or end with `-`",
                    );
                }
                carried(text)?;
                afford_writing(&out, out.capacity(), text.len() + 7)?;
                out.push_str("<!--");
                out.push_str(text);
                out.push_str("-->");
            }
            Kind::ProcessingInstruction => {
                if !is_name(name) {
                    return refused(&format!(
                        "`{name}` is not a target a document can write",
                        name = nvs_runtime::quoted(name)
                    ));
                }
                if text.contains("?>") {
                    return refused(
                        "a processing instruction has no escape grammar, so its data cannot hold \
                         `?>`",
                    );
                }
                carried(text)?;
                afford_writing(&out, out.capacity(), name.len() + text.len() + 5)?;
                out.push_str("<?");
                out.push_str(name);
                if !text.is_empty() {
                    out.push(' ');
                    out.push_str(text);
                }
                out.push_str("?>");
            }
        }

        if matches!(kind, Kind::Document | Kind::Element) {
            let children = crate::instance::slot(receiver, CHILDREN_SLOT);
            let under = children
                .array_ptr()
                .ok_or_else(|| wrong_slot(&NODE, "source", CHILDREN_SLOT, children))?;
            let under = crate::arr::borrowed(under);
            let waiting = steps.len();
            let needed = waiting.saturating_add(under.count());
            if needed > steps.capacity() {
                // The whole new block, because the old one is there until the
                // steps have moved.
                let grown = needed.max(steps.capacity().saturating_mul(2));
                nvs_runtime::affordable(grown.checked_mul(size_of::<Step>()), SOURCE_MEMBER)?;
                steps.reserve_exact(grown - waiting);
            }
            let mut from = 0usize;
            while let Some(at) = under.next_slot(from) {
                from = at + 1;
                steps.push(Step::Node(
                    under
                        .value_at(at)
                        .expect("next_slot only names live entries"),
                ));
            }
            // Reversed, so a pop takes the next child in document order.
            steps[waiting..].reverse();
        }
    }
    Ok(out)
}

nvs_runtime::nvs_helper! {
    /// `$node->source(): tainted string` — this subtree as the document text it
    /// was written as.
    ///
    /// The way back out of a walk, and the tree half's own: [`WRITER`] is
    /// written to a call at a time and is never handed a tree, which is what
    /// `a_parsed_tree_has_no_path_back_into_execution` holds.
    ///
    /// `rule:http-server/time-is-bounded-inside-a-helper`: the walk reads the
    /// deadline once every 256 nodes. Cost: one decrement per node.
    fn nvs_core_xml_node_source(ctx, args: [1]) {
        let mut deadline = nvs_runtime::DeadlineBatch::new(ctx);
        let written = source(args[0], Some(&mut deadline));
        deadline.finish(ctx, SOURCE_MEMBER)?;
        Ok(Value::text(&written?))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Xml::reader(string|Core\Bytes::Source|Core\Bytes::Chunks
    /// $document): Core\Xml\Reader` — replacing `XMLReader::xml`,
    /// `XMLReader::open` and `xml_parser_create`.
    ///
    /// Nothing is read here. For a `string`, the reader holds the document's
    /// own text, a cursor at its start, an empty stack and the two counts. For
    /// any other source it files a [`Window`] on the request and keeps the
    /// source's holder, as `Core\Csv::rows` does. The first
    /// [`nvs_core_xml_reader_read`] is what reaches the first character —
    /// which is why a malformed document is refused by the walk rather than by
    /// this.
    ///
    /// # Errors
    ///
    /// [`ByteSource::from_arg`]'s, such as the `RuntimeError` for a file that
    /// is already closed.
    fn nvs_core_xml_reader(ctx, args: [1]) {
        if args[0].as_text().is_none() {
            let (source, holder) = ByteSource::from_arg(ctx, args[0], READER_MEMBER)?;
            let key = ctx.hold_open_reader(Box::new(Window::over(source)));
            return Ok(crate::instance::build(
                &READER,
                [
                    holder,
                    counted(0),
                    counted(0),
                    Value::array(NvsArray::new()),
                    counted(0),
                    Value::bool(false),
                    Value::array(NvsArray::new()),
                    Value::uint(key),
                ],
            ));
        }
        #[expect(
            unsafe_code,
            reason = "the argument is borrowed from the caller's frame, so the \
                      slot that outlives this call needs a reference of its own"
        )]
        let document = unsafe { OwnedValue::retained(args[0]) }.into_raw();
        Ok(crate::instance::build(
            &READER,
            [
                document,
                counted(0),
                counted(0),
                Value::array(NvsArray::new()),
                counted(0),
                Value::bool(false),
                Value::array(NvsArray::new()),
                Value::null(),
            ],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `$reader->read(): ?Core\Xml\Node` — the next node of the walk, or `null`
    /// at the end of the document.
    fn nvs_core_xml_reader_read(ctx, args: [1]) {
        read(ctx, args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `$reader->depth(): uint` — how deeply nested the node
    /// [`nvs_core_xml_reader_read`] last answered was.
    ///
    /// A slot read, like every member on a node: the walk wrote the depth when
    /// it answered, so there is nothing here to recompute and nothing to fail.
    fn nvs_core_xml_reader_depth(_ctx, args: [1]) {
        let receiver = crate::instance::receiver(args[0], &READER, "depth")?;
        Ok(crate::instance::slot(receiver, DEPTH_SLOT))
    }
}

// ============================================================================
// The writer
// ============================================================================

/// Whether `name` is one a document can carry — XML's `Name` production, as
/// [`is_name_start`] and [`is_name_char`] already spell it for the parser, so
/// the writer refuses exactly the names the reader would refuse to read back.
fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(is_name_start) && chars.all(is_name_char)
}

/// The most bytes of a text [`in_pieces`] escapes at once.
const ESCAPED_AT_ONCE: usize = 4 << 10;

/// Gives `write` the whole of `text` as `escape` writes it, one piece after
/// another.
///
/// An escaped text is up to six times the text, so a whole copy of it beside
/// the document would be memory nobody asked the limit for. A piece is at most
/// 24 KiB, and it is all this spends. A text of up to [`ESCAPED_AT_ONCE`] bytes
/// is one piece.
///
/// # Errors
///
/// `write`'s first one.
fn in_pieces(
    mut text: &str,
    escape: fn(&str) -> String,
    mut write: impl FnMut(&str) -> Result<(), Fault>,
) -> Result<(), Fault> {
    while !text.is_empty() {
        let (piece, rest) = text.split_at(text.floor_char_boundary(ESCAPED_AT_ONCE));
        write(&escape(piece))?;
        text = rest;
    }
    Ok(())
}

/// `text` with the three characters that would otherwise be markup written as
/// the references XML reads them back from.
///
/// `>` is only markup after `]]`, and escaping it unconditionally is what stops
/// a text ending in `]]` from closing a section a later reader is inside — the
/// cheaper rule, and the one every serialiser that has ever been read by
/// another one converged on.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

/// `text` as an attribute value between double quotes: [`escaped`]'s three,
/// plus the quote itself and the whitespace a parser folds to a space, so what
/// comes back out of a parse is the value that went in.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            _ => out.push(ch),
        }
    }
    out
}

/// A writer's slots, reached as the state they are.
///
/// Every accessor here reads and writes straight through to the receiver rather
/// than keeping a copy, so there is no arrangement in which a refusal has
/// already moved half the state: a member decides on everything it is going to
/// write before it writes any of it. A writer holds no native allocation, for
/// the reason a reader holds none — the document written so far is a Novis
/// string, the names of the elements open around it are a Novis array, and the
/// rest is counts and flags.
///
/// What it spends, per `rule:programs/memory-priority`: the document it is
/// building, which is what a writer is for and what `endDocument` hands back.
/// What it does **not** hold is a tree of nodes — nothing here is walkable, and
/// nothing written is readable until the document is finished — which is the
/// half of `rule:core-classes/xml-tree-and-stream`'s memory story a writer can
/// keep.
struct Pen {
    /// The receiver these slots belong to.
    object: *mut ObjHeader,
    /// The member reading them, for the sentence a refusal carries.
    member: &'static str,
}

impl Pen {
    /// The writer `receiver` names, for `member`.
    ///
    /// # Errors
    ///
    /// A `Fault::fatal` for a receiver that is not one of [`WRITER`]'s
    /// instances, which the compile-time signature rules out.
    fn of(receiver: Value, member: &'static str) -> Result<Self, Fault> {
        let object = crate::instance::receiver(receiver, &WRITER, member)?;
        Ok(Self { object, member })
    }

    /// The refusal this member makes: `LogicError`, which is the
    /// class for a program that asked for something its own state forbids.
    ///
    /// # Errors
    ///
    /// Always — this is the error, and the `Result` is so a caller writes
    /// `return pen.refuse(…)` rather than wrapping it.
    fn refuse<T>(&self, why: &str) -> Result<T, Fault> {
        Err(Fault::thrown_as(
            ThrownClass::Logic,
            // The sentence is the member's and the period is here, exactly as
            // the parse's is, so no message has to remember to end like one.
            format!("{WRITER_NAME}::{}(): {why}.", self.member),
        ))
    }

    /// Count slot `index`.
    ///
    /// # Errors
    ///
    /// A `Fault::fatal` for a slot holding anything else — a bug in this
    /// module, since nothing outside it writes one.
    fn count(&self, index: usize) -> Result<usize, Fault> {
        count_slot(&WRITER, self.object, index, self.member)
    }

    /// Flag slot `index`.
    ///
    /// # Errors
    ///
    /// [`Self::count`]'s.
    fn flag(&self, index: usize) -> Result<bool, Fault> {
        let held = crate::instance::slot(self.object, index);
        held.as_bool()
            .ok_or_else(|| wrong_slot(&WRITER, self.member, index, held))
    }

    /// Writes a count into slot `index`.
    fn set_count(&self, index: usize, count: usize) {
        crate::instance::set_slot(self.object, index, counted(count));
    }

    /// Writes a flag into slot `index`.
    fn set_flag(&self, index: usize, flag: bool) {
        crate::instance::set_slot(self.object, index, Value::bool(flag));
    }

    /// Array slot `index`, borrowed and only read. A clone of the writer shares
    /// the array, so a write goes through [`crate::instance::set_index_in_slot`].
    ///
    /// # Errors
    ///
    /// [`Self::count`]'s.
    fn array(&self, index: usize) -> Result<std::mem::ManuallyDrop<NvsArray>, Fault> {
        let held = crate::instance::slot(self.object, index);
        let array = held
            .array_ptr()
            .ok_or_else(|| wrong_slot(&WRITER, self.member, index, held))?;
        Ok(crate::arr::borrowed(array))
    }

    /// Refuses unless the document is open.
    ///
    /// # Errors
    ///
    /// A `LogicError` before `startDocument` and after `endDocument` alike: the
    /// document is the outermost pair, so every other member is inside it.
    fn writing(&self) -> Result<(), Fault> {
        match self.count(STATE_SLOT)? {
            WRITING => Ok(()),
            BEFORE => self.refuse("the document is not open, and `startDocument` is what opens it"),
            _ => self.refuse("the document is finished, and `endDocument` was already called"),
        }
    }

    /// Appends `chunk` to what the document holds.
    ///
    /// The document is one string, and no member hands it out before
    /// [`end_document`] takes it, so the slot is its one owner and the chunk is
    /// written in place. Its room doubles when it runs out, so a document of
    /// many small writes holds at most twice its own size, and a write that
    /// fits allocates nothing.
    ///
    /// # Errors
    ///
    /// [`Self::count`]'s.
    fn emit(&self, chunk: &str) -> Result<(), Fault> {
        let held = crate::instance::slot(self.object, WRITTEN_SLOT);
        if held.str_ptr().is_none() {
            return Err(wrong_slot(&WRITER, self.member, WRITTEN_SLOT, held));
        }
        crate::instance::append_str_to_text_slot(self.object, WRITTEN_SLOT, chunk);
        Ok(())
    }

    /// Closes a start tag that is still taking attributes, if one is open.
    ///
    /// # Errors
    ///
    /// [`Self::count`]'s.
    fn seal(&self) -> Result<(), Fault> {
        if self.flag(TAG_SLOT)? {
            self.emit(">")?;
            self.set_flag(TAG_SLOT, false);
        }
        Ok(())
    }

    /// Writes the line break and indentation a node at `depth` gets.
    ///
    /// Nothing at all when the writer does not indent, and nothing once
    /// character data has reached an element that is still open: whitespace
    /// beside text is text, so indenting there would change what the document
    /// says rather than how it looks.
    ///
    /// # Errors
    ///
    /// [`Self::count`]'s, and a `FATAL` where the lead does not fit in the
    /// request's memory limit.
    fn lead(&self, depth: usize) -> Result<(), Fault> {
        let held = crate::instance::slot(self.object, INDENT_SLOT);
        let indent = held
            .as_text()
            .ok_or_else(|| wrong_slot(&WRITER, self.member, INDENT_SLOT, held))?;
        if indent.is_empty() || self.count(MIXED_SLOT)? != 0 {
            return Ok(());
        }
        // A long indent at a deep level is a long lead, so its buffer asks the
        // request's memory limit before it is made. The refusal is recorded,
        // so the program sees the memory limit's own message.
        let size = indent.len().saturating_mul(depth).saturating_add(1);
        if !nvs_runtime::budget::affords(size) {
            return Err(Fault::fatal(format!(
                "{}: the indentation does not fit in the request's memory limit",
                self.member
            )));
        }
        let mut lead = String::with_capacity(size);
        lead.push('\n');
        for _ in 0..depth {
            lead.push_str(indent);
        }
        self.emit(&lead)
    }

    /// Records that character data has reached the innermost of `open`
    /// elements, which is what [`Self::lead`] reads.
    ///
    /// # Errors
    ///
    /// [`Self::count`]'s.
    fn mark_mixed(&self, open: usize) -> Result<(), Fault> {
        if self.count(MIXED_SLOT)? == 0 {
            self.set_count(MIXED_SLOT, open);
        }
        Ok(())
    }

    /// Gives `read` the name of the innermost of `open` elements, and returns
    /// what it returns.
    ///
    /// The name is lent and never copied, because a program may write one of
    /// megabytes. `read` may call [`Self::emit`], which writes the document's
    /// slot alone. It must not write the stack of names.
    ///
    /// # Errors
    ///
    /// `read`'s, and a `Fault::fatal` where the stack holds no name for an
    /// element the count says is open, which only a bug in this module can
    /// produce.
    fn with_innermost<T>(
        &self,
        open: usize,
        read: impl FnOnce(&str) -> Result<T, Fault>,
    ) -> Result<T, Fault> {
        let names = self.array(OPEN_NAMES_SLOT)?;
        let at = i64::try_from(open - 1).expect("`DEPTH_CEILING` is far under `i64::MAX`");
        let held = names.get_index(at);
        let Some(name) = held.as_ref().and_then(|name| name.as_text()) else {
            return Err(Fault::fatal(format!(
                "{WRITER_NAME}::{} has an element open with no name on its stack",
                self.member
            )));
        };
        read(name)
    }
}

/// Refuses `text` if it holds a character XML has no way to write.
///
/// The parser's own answer, read off [`numeric`]'s refusal: a control character
/// other than the three whitespace ones has no spelling in a document, escaped
/// or otherwise, so writing one would produce text this module's own reader
/// would refuse.
///
/// # Errors
///
/// A `LogicError` naming the character.
fn writable(pen: &Pen, text: &str) -> Result<(), Fault> {
    if let Some(ch) = unwritable(text) {
        return pen.refuse(&format!(
            "the text holds U+{:04X}, which a document has no way to write",
            u32::from(ch)
        ));
    }
    Ok(())
}

/// The character in `text` a document has no way to write, if it holds one.
///
/// Both writers ask this and each phrases its own refusal, since what a
/// document can carry is the module's rule rather than either door's:
/// [`writable`] is the stream's and [`carried`] is the tree's.
fn unwritable(text: &str) -> Option<char> {
    text.chars().find(|&ch| forbidden(ch))
}

/// [`nvs_core_xml_writer_start_document`]'s body.
///
/// # Errors
///
/// A `LogicError` for a document already open or already finished.
fn start_document(receiver: Value) -> Result<Value, Fault> {
    let pen = Pen::of(receiver, "startDocument")?;
    match pen.count(STATE_SLOT)? {
        BEFORE => {}
        WRITING => return pen.refuse("the document is already open"),
        _ => return pen.refuse("the document is finished, and `endDocument` was already called"),
    }
    pen.emit(r#"<?xml version="1.0" encoding="UTF-8"?>"#)?;
    pen.set_count(STATE_SLOT, WRITING);
    Ok(Value::null())
}

/// [`nvs_core_xml_writer_end_document`]'s body: the one place a writer answers
/// anything, and the one place it refuses a tree rather than emitting it.
///
/// # Errors
///
/// A `LogicError` for an element still open, for a document with no root
/// element, and for a document that is not open.
fn end_document(receiver: Value) -> Result<Value, Fault> {
    let pen = Pen::of(receiver, "endDocument")?;
    pen.writing()?;
    let open = pen.count(OPEN_COUNT_SLOT)?;
    if open > 0 {
        return pen.with_innermost(open, |name| {
            pen.refuse(&format!(
                "`<{name}>` is still open, so the document is not complete",
                name = nvs_runtime::quoted(name)
            ))
        });
    }
    if !pen.flag(ROOT_SLOT)? {
        return pen.refuse("a document has a root element, and none was written");
    }

    let held = crate::instance::slot(pen.object, WRITTEN_SLOT);
    if held.str_ptr().is_none() {
        return Err(wrong_slot(&WRITER, pen.member, WRITTEN_SLOT, held));
    }
    // The document's own reference moves to the result, so nothing is copied.
    // Its spare room, up to its own size again, goes with it, as it does for a
    // string a program built with `.=`.
    let document = crate::instance::take_slot(pen.object, WRITTEN_SLOT);
    #[expect(clippy::disallowed_methods, reason = "the empty string is UTF-8")]
    crate::instance::set_slot(
        pen.object,
        WRITTEN_SLOT,
        Value::str(NvsStr::empty_immortal()),
    );
    pen.set_count(STATE_SLOT, FINISHED);
    Ok(document)
}

/// [`nvs_core_xml_writer_start_element`]'s body.
///
/// # Errors
///
/// A `LogicError` for a name a document cannot carry, for a second root
/// element, for nesting past [`DEPTH_CEILING`], and for a document that is not
/// open.
fn start_element(receiver: Value, name: &str) -> Result<Value, Fault> {
    let pen = Pen::of(receiver, "startElement")?;
    pen.writing()?;
    if !is_name(name) {
        return pen.refuse(&format!(
            "`{name}` is not a name a document can write",
            name = nvs_runtime::quoted(name)
        ));
    }
    let open = pen.count(OPEN_COUNT_SLOT)?;
    if open == 0 && pen.flag(ROOT_SLOT)? {
        return pen.refuse("a document has one root element, and it is already written");
    }
    if open == DEPTH_CEILING {
        return pen.refuse(&format!(
            "elements are nested {DEPTH_CEILING} deep, which is as deep as a document goes"
        ));
    }

    pen.seal()?;
    pen.lead(open)?;
    pen.emit("<")?;
    pen.emit(name)?;
    let at = i64::try_from(open).expect("`DEPTH_CEILING` is far under `i64::MAX`");
    crate::instance::set_index_in_slot(pen.object, OPEN_NAMES_SLOT, at, Value::text(name));
    pen.set_count(OPEN_COUNT_SLOT, open + 1);
    pen.set_flag(TAG_SLOT, true);
    // A start tag carries no attribute twice, and the names it already carries
    // are the tag's rather than the writer's, so they go when it does.
    crate::instance::set_slot(pen.object, TAG_NAMES_SLOT, Value::array(NvsArray::new()));
    if open == 0 {
        pen.set_flag(ROOT_SLOT, true);
    }
    Ok(Value::null())
}

/// [`nvs_core_xml_writer_end_element`]'s body.
///
/// Which of `<a/>` and `<a></a>` an empty element is written as is settled here
/// rather than by a second closing member: an element
/// nothing was written into is the first, and every other one is the second.
///
/// # Errors
///
/// A `LogicError` where nothing is open, and for a document that is not open.
fn end_element(receiver: Value) -> Result<Value, Fault> {
    let pen = Pen::of(receiver, "endElement")?;
    pen.writing()?;
    let open = pen.count(OPEN_COUNT_SLOT)?;
    if open == 0 {
        return pen.refuse("no element is open, so there is nothing to close");
    }
    if pen.flag(TAG_SLOT)? {
        pen.emit("/>")?;
        pen.set_flag(TAG_SLOT, false);
    } else {
        pen.lead(open - 1)?;
        pen.with_innermost(open, |name| {
            pen.emit("</")?;
            pen.emit(name)?;
            pen.emit(">")
        })?;
    }
    pen.set_count(OPEN_COUNT_SLOT, open - 1);
    if pen.count(MIXED_SLOT)? > open - 1 {
        pen.set_count(MIXED_SLOT, 0);
    }
    Ok(Value::null())
}

/// [`nvs_core_xml_writer_write_text`]'s body — the writer's escape point.
///
/// # Errors
///
/// A `LogicError` where no element is open, for a character a document cannot
/// write, and for a document that is not open.
fn content(receiver: Value, text: &str) -> Result<Value, Fault> {
    let pen = Pen::of(receiver, "writeText")?;
    pen.writing()?;
    let open = pen.count(OPEN_COUNT_SLOT)?;
    if open == 0 {
        return pen.refuse("character data belongs inside an element, and none is open");
    }
    writable(&pen, text)?;
    pen.seal()?;
    in_pieces(text, escaped, |piece| pen.emit(piece))?;
    pen.mark_mixed(open)?;
    Ok(Value::null())
}

/// [`nvs_core_xml_writer_write_attribute`]'s body.
///
/// # Errors
///
/// A `LogicError` where no start tag is still taking attributes, for a name the
/// tag already carries, for a name a document cannot carry, for a value holding
/// a character a document cannot write, and for a document that is not open.
fn attribute(receiver: Value, name: &str, value: &str) -> Result<Value, Fault> {
    let pen = Pen::of(receiver, "writeAttribute")?;
    pen.writing()?;
    if !pen.flag(TAG_SLOT)? {
        return pen.refuse(
            "no start tag is still taking attributes — an attribute goes on its element before \
             anything is written inside it",
        );
    }
    if !is_name(name) {
        return pen.refuse(&format!(
            "`{name}` is not a name a document can write",
            name = nvs_runtime::quoted(name)
        ));
    }
    writable(&pen, value)?;

    // The names are the array's keys, so the check is one lookup and a tag with
    // many attributes costs linear time. A name is never a number, since
    // `is_name` refuses a leading digit, so no key is read as an integer.
    if pen.array(TAG_NAMES_SLOT)?.get(name.as_bytes()).is_some() {
        return pen.refuse(&format!(
            "this element already carries an attribute named `{name}`",
            name = nvs_runtime::quoted(name)
        ));
    }
    crate::instance::set_key_in_slot(
        pen.object,
        TAG_NAMES_SLOT,
        NvsStr::new(name.as_bytes()),
        Value::bool(true),
    );

    pen.emit(" ")?;
    pen.emit(name)?;
    pen.emit("=\"")?;
    in_pieces(value, quoted, |piece| pen.emit(piece))?;
    pen.emit("\"")?;
    Ok(Value::null())
}

/// [`nvs_core_xml_writer_write_comment`]'s body.
///
/// # Errors
///
/// A `LogicError` for content XML gives a comment no way to hold, and for a
/// document that is not open.
fn comment(receiver: Value, text: &str) -> Result<Value, Fault> {
    let pen = Pen::of(receiver, "writeComment")?;
    pen.writing()?;
    if text.contains("--") || text.ends_with('-') {
        return pen
            .refuse("a comment has no escape grammar, so it cannot hold `--` or end with `-`");
    }
    writable(&pen, text)?;
    pen.seal()?;
    pen.lead(pen.count(OPEN_COUNT_SLOT)?)?;
    pen.emit("<!--")?;
    pen.emit(text)?;
    pen.emit("-->")?;
    Ok(Value::null())
}

/// [`nvs_core_xml_writer_write_cdata`]'s body.
///
/// # Errors
///
/// A `LogicError` where no element is open, for a text holding `]]>` or a
/// character a document cannot write, and for a document that is not open.
fn cdata(receiver: Value, text: &str) -> Result<Value, Fault> {
    let pen = Pen::of(receiver, "writeCdata")?;
    pen.writing()?;
    let open = pen.count(OPEN_COUNT_SLOT)?;
    if open == 0 {
        return pen.refuse("character data belongs inside an element, and none is open");
    }
    if text.contains("]]>") {
        return pen.refuse("a CDATA section has no escape grammar, so it cannot hold `]]>`");
    }
    writable(&pen, text)?;
    pen.seal()?;
    pen.emit("<![CDATA[")?;
    pen.emit(text)?;
    pen.emit("]]>")?;
    pen.mark_mixed(open)?;
    Ok(Value::null())
}

/// [`nvs_core_xml_writer_write_instruction`]'s body.
///
/// # Errors
///
/// A `LogicError` for a target a document cannot carry or that is the
/// declaration's own, for data holding `?>` or a character a document cannot
/// write, and for a document that is not open.
fn instruction(receiver: Value, target: &str, data: &str) -> Result<Value, Fault> {
    let pen = Pen::of(receiver, "writeInstruction")?;
    pen.writing()?;
    if !is_name(target) {
        return pen.refuse(&format!(
            "`{target}` is not a name a document can write",
            target = nvs_runtime::quoted(target)
        ));
    }
    if target.eq_ignore_ascii_case("xml") {
        return pen.refuse("`xml` is the declaration's own target, which `startDocument` writes");
    }
    if data.contains("?>") {
        return pen.refuse(
            "a processing instruction has no escape grammar, so its data cannot hold `?>`",
        );
    }
    writable(&pen, data)?;
    pen.seal()?;
    pen.lead(pen.count(OPEN_COUNT_SLOT)?)?;
    pen.emit("<?")?;
    pen.emit(target)?;
    if !data.is_empty() {
        pen.emit(" ")?;
        pen.emit(data)?;
    }
    pen.emit("?>")?;
    Ok(Value::null())
}

/// [`nvs_core_xml_writer_write_doctype`]'s body.
///
/// # Errors
///
/// A `LogicError` once the root element is written, once a declaration is
/// already written (a document carries at most one), for a name a document
/// cannot carry, and for a document that is not open.
fn doctype(receiver: Value, name: &str) -> Result<Value, Fault> {
    let pen = Pen::of(receiver, "writeDoctype")?;
    pen.writing()?;
    if pen.flag(ROOT_SLOT)? {
        return pen.refuse(
            "a document type declaration goes above the root element, and the root element is \
             already written",
        );
    }
    if pen.flag(DOCTYPE_SLOT)? {
        return pen.refuse(
            "a document has at most one document type declaration, and one is already written",
        );
    }
    if !is_name(name) {
        return pen.refuse(&format!(
            "`{name}` is not a name a document can write",
            name = nvs_runtime::quoted(name)
        ));
    }
    pen.lead(0)?;
    pen.emit("<!DOCTYPE ")?;
    pen.emit(name)?;
    pen.emit(">")?;
    pen.set_flag(DOCTYPE_SLOT, true);
    Ok(Value::null())
}

/// One of a writer member's text arguments.
///
/// # Errors
///
/// A `Fault::fatal` for anything else.
fn text_of<'a>(value: &'a Value, member: &str) -> Result<&'a str, Fault> {
    // unreachable from source: every one of these parameters is `CoreTy::Text`,
    // so an argument that is not a `string` is `E0401` at the call site.
    value.as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "{WRITER_NAME}::{member} expected a `string`, got tag {}",
            value.tag_byte()
        ))
    })
}

nvs_runtime::nvs_helper! {
    /// `Core\Xml::writer({ indent?: string }): Core\Xml\Writer` — replacing
    /// `xmlwriter_open_memory` and the five calls PHP configures one with.
    ///
    /// Nothing is written here, exactly as [`nvs_core_xml_reader`] reads
    /// nothing: the writer holds an empty document, an empty stack and the
    /// indent it will use, and `startDocument` is what puts the first character
    /// into it.
    fn nvs_core_xml_writer(_ctx, args: [1]) {
        // unreachable from source: the option is `CoreTy::Str`, so anything
        // that is not a `string` is `E0401` at the call site.
        let Some(indent) = args[0].as_text() else {
            return Err(Fault::fatal(format!(
                "{NAME}::writer expected a `string` indent, got tag {}",
                args[0].tag_byte()
            )));
        };
        if !indent.chars().all(is_space) {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "{NAME}::writer(): an indent is whitespace, and `{indent}` holds something \
                     a document would carry as content.", indent = nvs_runtime::quoted(indent)),
            ));
        }
        #[expect(clippy::disallowed_methods, reason = "the empty string is UTF-8")]
        let written = Value::str(NvsStr::empty_immortal());
        Ok(crate::instance::build(
            &WRITER,
            [
                written,
                Value::array(NvsArray::new()),
                counted(0),
                Value::bool(false),
                Value::array(NvsArray::new()),
                Value::text(indent),
                counted(0),
                counted(BEFORE),
                Value::bool(false),
                Value::bool(false),
            ],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `$writer->startDocument(): void` — the outer pair's opening half.
    fn nvs_core_xml_writer_start_document(_ctx, args: [1]) {
        start_document(args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `$writer->endDocument(): string` — the outer pair's closing half, and
    /// the document itself.
    fn nvs_core_xml_writer_end_document(_ctx, args: [1]) {
        end_document(args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `$writer->startElement(string $name): void` — the inner pair's opening
    /// half.
    fn nvs_core_xml_writer_start_element(_ctx, args: [2]) {
        start_element(args[0], text_of(&args[1], "startElement")?)
    }
}

nvs_runtime::nvs_helper! {
    /// `$writer->endElement(): void` — the inner pair's closing half, which
    /// takes no name because the writer knows what is open.
    fn nvs_core_xml_writer_end_element(_ctx, args: [1]) {
        end_element(args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `$writer->writeText(string $text): void` — character data, escaped.
    fn nvs_core_xml_writer_write_text(_ctx, args: [2]) {
        content(args[0], text_of(&args[1], "writeText")?)
    }
}

nvs_runtime::nvs_helper! {
    /// `$writer->writeAttribute(string $name, string $value): void` — one attribute
    /// on the element that was just opened.
    fn nvs_core_xml_writer_write_attribute(_ctx, args: [3]) {
        attribute(
            args[0],
            text_of(&args[1], "writeAttribute")?,
            text_of(&args[2], "writeAttribute")?,
        )
    }
}

nvs_runtime::nvs_helper! {
    /// `$writer->writeComment(string $text): void` — a comment, as one call.
    fn nvs_core_xml_writer_write_comment(_ctx, args: [2]) {
        comment(args[0], text_of(&args[1], "writeComment")?)
    }
}

nvs_runtime::nvs_helper! {
    /// `$writer->writeCdata(string $text): void` — character data as a CDATA
    /// section, which is an escaping choice about the same text `writeText`
    /// writes.
    fn nvs_core_xml_writer_write_cdata(_ctx, args: [2]) {
        cdata(args[0], text_of(&args[1], "writeCdata")?)
    }
}

nvs_runtime::nvs_helper! {
    /// `$writer->writeInstruction(string $target, string $data): void` — a
    /// processing instruction, as one call.
    fn nvs_core_xml_writer_write_instruction(_ctx, args: [3]) {
        instruction(
            args[0],
            text_of(&args[1], "writeInstruction")?,
            text_of(&args[2], "writeInstruction")?,
        )
    }
}

nvs_runtime::nvs_helper! {
    /// `$writer->writeDoctype(string $name): void` — the document type declaration,
    /// which names a document type and resolves nothing.
    fn nvs_core_xml_writer_write_doctype(_ctx, args: [2]) {
        doctype(args[0], text_of(&args[1], "writeDoctype")?)
    }
}

#[cfg(test)]
mod tests {
    use nvs_runtime::{Ctx, OutputSink, OwnedValue, Tag, Value, call};

    use super::{
        ATTRIBUTES_SLOT, CHILDREN_SLOT, CLASS, DOCTYPE_REFUSAL, KIND, KIND_NAME, KIND_SLOT, Kind,
        NAME, NAME_SLOT, NAMESPACE_SLOT, NODE, NODE_NAME, Parsed, TEXT_SLOT, WRITER, WRITER_NAME,
        WRITER_OPTIONS, parse,
    };
    use crate::registry::{CLASSES, CoreClass, CoreTy, Qual};

    /// `rule:http-server/time-is-bounded-inside-a-helper`: every member that
    /// walks a caller-sized document polls the deadline. Under an expired
    /// deadline, `parse`, the four members of a node that walk its subtree and
    /// a reader's `read` over a string and over bytes are the deadline's FATAL,
    /// and under one that has not passed they are not.
    // covers: Core\Xml::parse
    #[test]
    #[cfg_attr(
        miri,
        ignore = "parses thousands of nodes per member, which Miri runs for minutes"
    )]
    fn every_walk_stops_at_an_expired_deadline() {
        let count = nvs_runtime::DEADLINE_POLL_BATCH * 4;
        let nodes = format!("<r>{}</r>", "<a/>".repeat(count));
        let attributes: String = (0..count).map(|at| format!(" a{at}=\"\"")).collect();
        let wide = format!("<r{attributes}/>");
        #[expect(
            unsafe_code,
            reason = "each value released here is one reference this test owns: one it \
                      built, or one a member answered with. A reader keeps its own \
                      reference to its input"
        )]
        let released = |value: Value| drop(unsafe { OwnedValue::from_raw(value) });
        let fatal = |result: Result<Value, i32>, member: &str, expired: bool| {
            if expired {
                assert_eq!(result.err(), Some(nvs_runtime::FATAL), "{member}");
            } else {
                assert!(result.is_ok(), "{member}");
            }
            if let Ok(value) = result {
                released(value);
            }
        };
        for expired in [false, true] {
            let mut ctx = Ctx::new(OutputSink::Sink);
            let text = Value::text(&nodes);
            let tree = call(super::nvs_core_xml_parse::HELPER, &mut ctx, &[text])
                .expect("the deadline has not passed yet");
            if expired {
                ctx.expire_deadline();
            }
            let parsed = call(super::nvs_core_xml_parse::HELPER, &mut ctx, &[text]);
            fatal(parsed, r"Core\Xml::parse", expired);
            let written = call(super::nvs_core_xml_node_source::HELPER, &mut ctx, &[tree]);
            fatal(written, r"Core\Xml\Node::source", expired);
            let absent = Value::text("b");
            let found = call(
                super::nvs_core_xml_node_find::HELPER,
                &mut ctx,
                &[tree, absent],
            );
            fatal(found, r"Core\Xml\Node::find", expired);
            let found = call(
                super::nvs_core_xml_node_find_all::HELPER,
                &mut ctx,
                &[tree, absent],
            );
            fatal(found, r"Core\Xml\Node::findAll", expired);
            released(absent);
            let joined = call(
                super::nvs_core_xml_node_text_content::HELPER,
                &mut ctx,
                &[tree],
            );
            fatal(joined, r"Core\Xml\Node::textContent", expired);
            let one = Value::text(&wide);
            let reader = call(super::nvs_core_xml_reader::HELPER, &mut ctx, &[one])
                .expect("a reader reads nothing until it is asked");
            let read = call(super::nvs_core_xml_reader_read::HELPER, &mut ctx, &[reader]);
            fatal(read, r"Core\Xml\Reader::read over a string", expired);
            let bytes = Value::bytes(nvs_runtime::NvsStr::new(nodes.as_bytes()));
            let streamed = call(super::nvs_core_xml_reader::HELPER, &mut ctx, &[bytes])
                .expect("a reader reads nothing until it is asked");
            let read = call(
                super::nvs_core_xml_reader_read::HELPER,
                &mut ctx,
                &[streamed],
            );
            fatal(read, r"Core\Xml\Reader::read over bytes", expired);
            for value in [streamed, bytes, reader, one, tree, text] {
                released(value);
            }
        }
    }

    /// A tree of fewer nodes than one poll batch is built whole before the
    /// deadline is read, and a passed deadline then frees every node of it.
    // covers: Core\Xml::parse
    #[test]
    fn a_deadline_that_passes_after_the_last_node_frees_the_tree() {
        let ctx = Ctx::new(OutputSink::Sink);
        ctx.expire_deadline();
        let stopped = || {
            let tree = parse("<r a=\"1\"><b>text</b><c/></r>").expect("a well-formed document");
            super::instance_polled(&ctx, "parse", tree, &[]).is_err()
        };
        assert!(stopped(), "the deadline has passed");
        let before = nvs_runtime::budget::live_bytes();
        for _ in 0..8 {
            assert!(stopped(), "the deadline has passed");
        }
        assert_eq!(
            nvs_runtime::budget::live_bytes(),
            before,
            "every node built before the stop is freed"
        );
    }

    /// Each node of a tree becomes an instance of many times its slot in the
    /// parent's list. The list asks the memory limit only where it grows, so
    /// each node asks too.
    // covers: Core\Xml::parse, Core\Html::parse
    #[test]
    #[cfg_attr(miri, ignore = "it builds a tree of 65,000 nodes")]
    fn a_tree_of_many_nodes_stops_at_the_memory_limit_while_it_is_built() {
        let document = format!("<r>{}</r>", "<b/>".repeat(65_000));
        let mut ctx = Ctx::new(OutputSink::Sink);
        let tree = parse(&document).expect("a well-formed document");
        let limit = ctx.memory_used() + (12 << 20);
        ctx.set_memory_limit(limit);
        let refused = super::instance_polled(&ctx, "parse", tree, &[]).is_err();
        let peak = ctx.memory_peak();
        assert!(refused, "the whole tree was built past the limit");
        assert!(
            peak < limit + (64 << 10),
            "the request held {peak} bytes under a limit of {limit}"
        );
    }

    /// An error of a document quotes only the start of a name in it, so a visitor's document with a
    /// long name does not have a second copy of it in the message.
    // covers: Core\Xml::parse
    #[cfg_attr(miri, ignore = "parses megabytes many times")]
    #[test]
    fn an_error_of_a_document_does_not_copy_a_long_name() {
        let long = "n".repeat(2 << 20);
        let past = [
            ("closed by another name", format!("<r></{long}>")),
            ("a name closed too late", format!("<r></{long}")),
            ("an entity", format!("<r>&{long};</r>")),
            ("an attribute with no quote", format!("<r {long}=1/>")),
            (
                "an encoding",
                format!("<?xml version=\"1.0\" encoding=\"{long}\"?><r/>"),
            ),
        ]
        .map(|(what, document)| {
            let document = OwnedValue::text(&document);
            let past = most_past_the_limit(|ctx| {
                if let Ok(tree) = call(super::nvs_core_xml_parse::HELPER, ctx, &[document.get()]) {
                    dropped(tree);
                }
            });
            (what, past)
        });
        assert!(
            past.iter().all(|(_, past)| *past < 64 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// `source()` quotes a part of a name that no document can write.
    // covers: Core\Xml\Node::source
    #[cfg_attr(miri, ignore = "copies megabytes many times")]
    #[test]
    fn a_refused_name_of_a_written_tree_is_not_copied_whole() {
        let mut named = Parsed::new(Kind::Element);
        named.name = format!("a={}", "n".repeat(4 << 20));
        let ctx = Ctx::buffered();
        let node = super::instance_polled(&ctx, "a test", named, &[]).expect("no limit is set");
        let past = most_past_the_limit(|ctx| {
            call(super::nvs_core_xml_node_source::HELPER, ctx, &[node])
                .map(dropped)
                .expect_err("the name has an equals sign");
        });
        dropped(node);
        assert!(past < 64 << 10, "{past} bytes past the limit");
    }

    /// The most bytes `run` held past its memory limit, over many limits, so
    /// one of them falls right before each growth.
    fn most_past_the_limit(mut run: impl FnMut(&mut Ctx)) -> usize {
        let mut most = 0;
        for limit in (1..=16).map(|step: usize| step << 19) {
            let mut ctx = Ctx::new(OutputSink::Sink);
            ctx.set_memory_limit(limit);
            run(&mut ctx);
            most = most.max(ctx.memory_peak().saturating_sub(limit));
        }
        most
    }

    /// One element with many attributes is one node, and its array of them and
    /// their texts are many times the fixed part of a node. The walk asks the
    /// memory limit for them too, and a reader's `read` asks as a parse does.
    // covers: Core\Xml::reader, Core\Xml::parse
    #[test]
    #[cfg_attr(miri, ignore = "it reads an element of 20,000 attributes many times")]
    fn a_wide_node_stops_at_the_memory_limit_while_it_is_built() {
        let value = "x".repeat(100);
        let attributes: String = (0..20_000)
            .map(|at| format!(" a{at}=\"{value}\""))
            .collect();
        let wide = OwnedValue::text(&format!("<r{attributes}/>"));
        let long = OwnedValue::text(&format!("<r>{}</r>", "x".repeat(1 << 20)));
        let walked = |source: &OwnedValue| {
            most_past_the_limit(|ctx| {
                let reader = call(super::nvs_core_xml_reader::HELPER, ctx, &[source.get()])
                    .expect("a reader reads nothing until it is asked");
                // The second node is the text of the long document.
                for _ in 0..2 {
                    let Ok(node) = call(super::nvs_core_xml_reader_read::HELPER, ctx, &[reader])
                    else {
                        break;
                    };
                    dropped(node);
                }
                dropped(reader);
            })
        };
        let past = [
            walked(&wide),
            walked(&long),
            most_past_the_limit(|ctx| {
                if let Ok(tree) = call(super::nvs_core_xml_parse::HELPER, ctx, &[wide.get()]) {
                    dropped(tree);
                }
            }),
        ];
        // About 270 KB stay past the limit with every ask made. They do not
        // change with the cost of an attribute.
        assert!(
            past.iter().all(|most| *most < 512 << 10),
            "past the limit, for a read of a wide tag, a read of a long text and a parse: {past:?}"
        );
    }

    /// A reader over bytes asks for the block its window grows into, not for the next chunk alone.
    /// So a document with one long text ends at the memory limit, in UTF-8 and in UTF-16.
    // covers: Core\Xml::reader
    #[test]
    #[cfg_attr(miri, ignore = "it reads megabytes 16 times")]
    fn a_long_text_of_a_byte_source_stops_at_the_memory_limit() {
        use crate::tests::limit::most_past_the_limit_in;

        let text = format!("<r>{}</r>", "x".repeat(12 << 20));
        let wide: Vec<u8> = std::iter::once(0xFEFF)
            .chain(text.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        let past = [text.as_bytes(), &wide].map(|document| {
            let document = Value::bytes(nvs_runtime::NvsStr::new(document));
            let most = most_past_the_limit_in(|ctx| {
                let Ok(reader) = call(super::nvs_core_xml_reader::HELPER, ctx, &[document]) else {
                    return;
                };
                // The second node is the long text.
                for _ in 0..2 {
                    let Ok(node) = call(super::nvs_core_xml_reader_read::HELPER, ctx, &[reader])
                    else {
                        break;
                    };
                    dropped(node);
                }
                dropped(reader);
            });
            dropped(document);
            most
        });
        assert!(
            past.iter().all(|most| *most < 512 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// An escaped text is up to six times the text it came from. A writer and `source` write it in
    /// pieces, so no second copy of it goes past the memory limit.
    // covers: Core\Xml\Writer::writeText, Core\Xml\Writer::writeAttribute, Core\Xml\Node::source
    #[test]
    #[cfg_attr(miri, ignore = "it writes megabytes many times")]
    fn an_escaped_text_stops_at_the_memory_limit() {
        let long = OwnedValue::text(&"\"&".repeat(1 << 20));
        let (name, indent) = (OwnedValue::text("a"), OwnedValue::text(""));
        let written = |attribute: bool| {
            most_past_the_limit(|ctx| {
                let Ok(writer) = call(super::nvs_core_xml_writer::HELPER, ctx, &[indent.get()])
                else {
                    return;
                };
                let mut run = |helper, args: &[Value]| {
                    let _ = call(helper, ctx, args).map(dropped);
                };
                run(super::nvs_core_xml_writer_start_document::HELPER, &[writer]);
                run(
                    super::nvs_core_xml_writer_start_element::HELPER,
                    &[writer, name.get()],
                );
                if attribute {
                    run(
                        super::nvs_core_xml_writer_write_attribute::HELPER,
                        &[writer, name.get(), long.get()],
                    );
                } else {
                    run(
                        super::nvs_core_xml_writer_write_text::HELPER,
                        &[writer, long.get()],
                    );
                }
                dropped(writer);
            })
        };
        let quotes = "&quot;&amp;".repeat(1 << 18);
        let document = OwnedValue::text(&format!("<r a=\"{quotes}\">{quotes}</r>"));
        let mut own = Ctx::new(OutputSink::Sink);
        let tree = call(
            super::nvs_core_xml_parse::HELPER,
            &mut own,
            &[document.get()],
        )
        .expect("a well-formed document");
        let source = most_past_the_limit(|ctx| {
            if let Ok(text) = call(super::nvs_core_xml_node_source::HELPER, ctx, &[tree]) {
                dropped(text);
            }
        });
        dropped(tree);
        let past = [written(false), written(true), source];
        assert!(
            past.iter().all(|past| *past < 256 << 10),
            "bytes past the limit for a text, an attribute and `source`: {past:?}"
        );
    }

    /// The end of an element writes the name that the writer already has, and an
    /// error about an open element quotes a part of it. Neither copies it first.
    // covers: Core\Xml\Writer::endElement, Core\Xml\Writer::endDocument
    #[test]
    #[cfg_attr(miri, ignore = "it writes megabytes many times")]
    fn the_end_of_a_long_element_stops_at_the_memory_limit() {
        // The outer name makes the document grow to twice its size. The inner one
        // fits in that room, so a copy of it would be the largest moment.
        let outer = OwnedValue::text(&"a".repeat(1_200 << 10));
        let inner = OwnedValue::text(&"a".repeat(1_080 << 10));
        let (text, indent) = (OwnedValue::text("b"), OwnedValue::text(""));
        let past = [
            super::nvs_core_xml_writer_end_element::HELPER,
            super::nvs_core_xml_writer_end_document::HELPER,
        ]
        .map(|end| {
            most_past_the_limit(|ctx| {
                let Ok(writer) = call(super::nvs_core_xml_writer::HELPER, ctx, &[indent.get()])
                else {
                    return;
                };
                let mut run = |helper, args: &[Value]| {
                    let _ = call(helper, ctx, args).map(dropped);
                };
                run(super::nvs_core_xml_writer_start_document::HELPER, &[writer]);
                for name in [&outer, &inner] {
                    run(
                        super::nvs_core_xml_writer_start_element::HELPER,
                        &[writer, name.get()],
                    );
                }
                // The text closes the start tag, so the end writes the name again.
                run(
                    super::nvs_core_xml_writer_write_text::HELPER,
                    &[writer, text.get()],
                );
                run(end, &[writer]);
                dropped(writer);
            })
        });
        assert!(
            past.iter().all(|past| *past < 256 << 10),
            "bytes past the limit for `endElement` and `endDocument`: {past:?}"
        );
    }

    /// The children of a wide node wait in the walk's own list, which is
    /// counted against the memory limit before it grows.
    // covers: Core\Xml\Node::source
    #[test]
    #[cfg_attr(miri, ignore = "it writes an element of 65,000 children many times")]
    fn the_children_of_a_wide_node_stop_at_the_memory_limit_while_it_is_written() {
        let document = OwnedValue::text(&format!("<r>{}<c/></r>", "<b/>".repeat(65_000)));
        let mut own = Ctx::new(OutputSink::Sink);
        let tree = call(
            super::nvs_core_xml_parse::HELPER,
            &mut own,
            &[document.get()],
        )
        .expect("a well-formed document");
        let past = most_past_the_limit(|ctx| {
            if let Ok(text) = call(super::nvs_core_xml_node_source::HELPER, ctx, &[tree]) {
                assert!(
                    text.as_text()
                        .is_some_and(|text| text.ends_with("<b></b><c></c></r>")),
                    "the children are in document order"
                );
                dropped(text);
            }
        });
        dropped(tree);
        assert!(past < 256 << 10, "bytes past the limit: {past}");
    }

    /// The deadline is found inside the walk, with elements still open. Each
    /// open element's namespace is freed with the nodes built before the stop.
    #[test]
    fn a_deadline_found_inside_the_tree_frees_the_open_elements() {
        let ctx = Ctx::new(OutputSink::Sink);
        ctx.expire_deadline();
        let children = "<b/>".repeat(nvs_runtime::DEADLINE_POLL_BATCH * 2);
        let document = format!("<r xmlns=\"urn:example\"><a>{children}</a></r>");
        let stopped = || {
            let tree = parse(&document).expect("a well-formed document");
            let mut deadline = nvs_runtime::DeadlineBatch::new(&ctx);
            super::built_tree(tree, &[], &mut deadline).is_none()
        };
        assert!(stopped(), "the walk itself found the deadline");
        let before = nvs_runtime::budget::live_bytes();
        let rounds = if cfg!(miri) { 1 } else { 8 };
        for _ in 0..rounds {
            assert!(stopped(), "the walk itself found the deadline");
        }
        assert_eq!(
            nvs_runtime::budget::live_bytes(),
            before,
            "the open elements and every node built before the stop are freed"
        );
    }

    /// A kind's name, read out of the registered roster rather than out of a
    /// second table here — so a walk asserted below is asserted against the
    /// spelling a program compares with.
    fn case(kind: Kind) -> &'static str {
        let at = usize::try_from(kind.ordinal()).expect("a case's integer is its own index");
        KIND.cases[at].0
    }

    /// Every kind of node one document holds, as `kind:name:text` per node,
    /// depth-first — what a walk sees, in one string a case can assert on.
    fn walk(node: &Parsed, into: &mut Vec<String>) {
        into.push(format!("{}:{}:{}", case(node.kind), node.name, node.text));
        for child in &node.children {
            walk(child, into);
        }
    }

    /// The whole family is five, both halves agree on which five, and one
    /// document reaches every one of them.
    ///
    /// `rule:core-classes/html-parsing` makes both parsers produce one node
    /// family, so the roster is a claim rather than an implementation detail:
    /// a sixth kind added on either side without the other is what this fails
    /// on, and stage 4's parser is checked against the same [`Kind::ALL`].
    #[test]
    fn element_text_comment_processing_instruction_and_document_are_the_whole_family() {
        assert_eq!(Kind::ALL.len(), 5, "the family is closed at five");
        let ordinals: Vec<i64> = Kind::ALL.iter().map(|kind| kind.ordinal()).collect();
        let registered: Vec<i64> = KIND.cases.iter().map(|(_, at)| *at).collect();
        assert_eq!(
            ordinals, registered,
            "the Rust family and the registered enum are one roster, case for case"
        );

        let tree =
            parse("<?xml version=\"1.0\"?><!--a--><?work do?><a k=\"v\">t<b/><![CDATA[c]]></a>")
                .expect("a well-formed document holding every kind");
        let mut seen = Vec::new();
        walk(&tree, &mut seen);
        assert_eq!(
            seen,
            vec![
                "Document::".to_owned(),
                "Comment::a".to_owned(),
                "ProcessingInstruction:work:do".to_owned(),
                "Element:a:".to_owned(),
                "Text::t".to_owned(),
                "Element:b:".to_owned(),
                "Text::c".to_owned(),
            ],
            "one document reaches every kind, and produces no other"
        );

        // The set is reached, not merely listed: every case of the family
        // appears in the walk above, which is what makes the roster a claim
        // about the parser rather than about the enum alone.
        for kind in Kind::ALL {
            assert!(
                seen.iter().any(|node| node.starts_with(case(kind))),
                "{} is in the family and no document produces one",
                case(kind)
            );
        }
    }

    /// What a reference may resolve to is a closed vocabulary, and that closed set
    /// is the whole mitigation.
    ///
    /// `rule:core-classes/xml-refuses-by-construction`: the five predefined
    /// entities and numeric character references expand because they are the
    /// document's own characters written another way, and every other name —
    /// including the ones a document type declaration would have introduced and
    /// the HTML spellings a program reaches for out of habit — is refused by one
    /// sentence naming the three places nothing is resolved from. The sweep is
    /// what makes this a claim about the parser rather than about a default:
    /// there is no name that answers differently, and [`CLASS`] carries no
    /// second parameter a flag could have occupied.
    #[test]
    fn an_external_entity_is_not_a_code_path_rather_than_a_flag_defaulting_to_off() {
        for (reference, expanded) in [
            ("&amp;", "&"),
            ("&lt;", "<"),
            ("&gt;", ">"),
            ("&quot;", "\""),
            ("&apos;", "'"),
            ("&#65;", "A"),
            ("&#x41;", "A"),
        ] {
            let tree = parse(&format!("<a>{reference}</a>"))
                .expect("a predefined entity is the document's own character");
            let mut seen = Vec::new();
            walk(&tree, &mut seen);
            assert!(
                seen.contains(&format!("Text::{expanded}")),
                "{reference} is one of the seven that expand, and it answered {seen:?}"
            );
        }

        for name in ["xxe", "file", "sp", "nbsp", "copy", "lol1", "ent"] {
            let err = parse(&format!("<a>&{name};</a>")).expect_err(
                "no entity is resolved from anywhere, so no name outside the five works",
            );
            assert_eq!(
                err,
                format!(
                    "`&{name};` is not one of the five predefined entities, and no entity is \
                     resolved from a document type declaration, an internal subset or the network"
                ),
                "every unknown name is refused by the same sentence, because none of them is looked \
                 up anywhere"
            );
        }

        // The other half of "rather than a flag": no signature on this class
        // has anywhere to put one. Every door that *reads* takes the document
        // and nothing else, with no defaults: its text, or the reader's byte
        // sources (`Core\Bytes::Source` and `Chunks`). So there is no argument a
        // caller could pass and no default a deployment could have changed —
        // and the sweep is over the rows rather than over the parse alone,
        // because a flag added to the stream would resolve entities just as
        // thoroughly. The writing door is asked a different question below,
        // because it takes no document and so has nothing to resolve out of
        // one.
        for member in CLASS.methods {
            if matches!(member.return_ty, CoreTy::Instance(name) if name == WRITER_NAME) {
                continue;
            }
            let document = |param: &CoreTy| match param {
                CoreTy::Text(Qual::Neutral) => true,
                CoreTy::Union(arms) => arms.iter().all(|arm| match arm {
                    CoreTy::Text(Qual::Neutral) => true,
                    CoreTy::Alias(name, _) => name.starts_with(r"Core\Bytes::"),
                    _ => false,
                }),
                _ => false,
            };
            assert!(
                member.params.len() == 1 && member.params.iter().all(document),
                "`Core\\Xml::{}` takes something that is not the document, which is where a \
                 setting would go",
                member.name
            );
            assert!(
                member.defaults.is_empty(),
                "a default is a setting once there is a parameter to hang it on"
            );
        }

        // The writing door: it takes no document, so the question here is that
        // its options are about the output and nothing else. One option, whose
        // whole content is what a level of nesting is indented by — a second
        // one is where a resolver's flag would arrive if it ever did.
        let writer = CLASS
            .methods
            .iter()
            .find(
                |member| matches!(member.return_ty, CoreTy::Instance(name) if name == WRITER_NAME),
            )
            .expect("`Core\\Xml`'s writing door is registered");
        assert!(
            writer
                .params
                .iter()
                .all(|param| matches!(param, CoreTy::Options(_))),
            "`Core\\Xml::writer` takes something other than its own formatting"
        );
        assert_eq!(
            WRITER_OPTIONS
                .iter()
                .map(|option| option.name)
                .collect::<Vec<_>>(),
            vec!["indent"],
            "a second option on the one door that takes no document is where a setting would go"
        );
    }

    /// A document type declaration stops at its own token, whatever it names.
    ///
    /// `rule:core-classes/xml-refuses-by-construction` refuses the declaration
    /// **whole**, and the assertion that says so is that all five spellings
    /// below — bare, `SYSTEM` over the network, `SYSTEM` over the filesystem,
    /// `PUBLIC`, and an internal subset declaring an external entity — answer
    /// the *same* sentence in both positions a declaration can appear. A parser
    /// that read the identifier far enough to decide would have to differ
    /// somewhere across that table.
    #[test]
    fn a_dtd_naming_an_external_subset_is_refused_rather_than_fetched() {
        for dtd in [
            "<!DOCTYPE a>",
            "<!DOCTYPE a SYSTEM \"http://example.invalid/a.dtd\">",
            "<!DOCTYPE a SYSTEM \"file:///etc/passwd\">",
            "<!DOCTYPE a PUBLIC \"-//W3C//DTD XHTML 1.0//EN\" \"http://www.w3.org/TR/xhtml1.dtd\">",
            "<!DOCTYPE a [<!ENTITY x SYSTEM \"file:///etc/passwd\">]>",
        ] {
            for document in [format!("{dtd}<a/>"), format!("<a>{dtd}</a>")] {
                let err = parse(&document)
                    .expect_err("a declaration is not something a document may hold");
                assert_eq!(
                    err, DOCTYPE_REFUSAL,
                    "`{document}` is refused by the identifier never being read, so the sentence \
                     cannot depend on what it named"
                );
            }
        }
    }

    /// The billion-laughs document is closed at its declaration, not metered.
    ///
    /// `rule:core-classes/xml-refuses-by-construction`: an expansion needs an
    /// internal subset to declare its entities in, and there is none, so there
    /// is no expansion factor for a ratio and ceiling to bound. Both sides are
    /// asserted, because either alone would pass against a parser that read the
    /// subset — with the declaration the parse stops at `<!DOCTYPE`, and with it
    /// stripped the first reference is refused as a name nothing defines.
    #[test]
    fn a_billion_laughs_document_is_refused_at_its_doctype_rather_than_bounded() {
        const SUBSET: &str = concat!(
            "<!DOCTYPE lolz [",
            "<!ENTITY lol \"lol\">",
            "<!ENTITY lol1 \"&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;\">",
            "<!ENTITY lol2 \"&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;&lol1;\">",
            "]>"
        );

        let bomb = format!("{SUBSET}<lolz>&lol2;</lolz>");
        assert_eq!(
            parse(&bomb).expect_err("the declaration is refused before anything is expanded"),
            DOCTYPE_REFUSAL,
            "the bomb stops at its declaration, so no bound is reached and none is reported"
        );

        let err = parse("<lolz>&lol2;</lolz>")
            .expect_err("a reference to a name nothing defines is refused on its own");
        assert!(
            err.starts_with("`&lol2;` is not one of the five predefined entities"),
            "with the subset gone the reference is still unresolvable, and answered {err}"
        );
    }

    /// A tag with a great many attributes is read in linear time, and a name
    /// repeated after the set took over from the scan is still refused.
    ///
    /// Fifty thousand names is where a scan over every earlier name stops
    /// finishing inside a test run, so this is the regression for the set as
    /// much as for the answer. The short tag keeps the scan's half asserted.
    /// Under Miri the tag has one name more than [`super::SCANNED`], which
    /// builds the set and inserts into it. Miri checks no running time.
    // covers: Core\Xml::parse
    #[test]
    fn a_wide_tag_is_read_in_linear_time_and_a_repeated_name_is_still_refused() {
        use std::fmt::Write as _;

        let names = if cfg!(miri) {
            super::SCANNED + 1
        } else {
            50_000
        };
        let mut wide = String::from("<item");
        for i in 0..names {
            write!(wide, " a{i}=\"{i}\"").expect("writing to a String cannot fail");
        }
        let document = parse(&format!("{wide}/>")).expect("distinct names are well-formed");
        assert_eq!(document.children[0].attributes.len(), names);
        assert_eq!(
            document.children[0].attributes[names - 1].0,
            format!("a{}", names - 1)
        );

        let err = parse(&format!("{wide} a7=\"again\"/>"))
            .expect_err("a name repeated past the scan is caught by the set");
        assert_eq!(err, "attribute `a7` is written twice on `item`");

        let err = parse("<item a=\"1\" b=\"2\" a=\"3\"/>")
            .expect_err("a name repeated inside the scan is caught by the scan");
        assert_eq!(err, "attribute `a` is written twice on `item`");
    }

    /// A control character XML has no way to write is refused written
    /// literally, in every place a document carries characters, exactly as it
    /// is refused written as a reference — so no parsed tree holds one that its
    /// own `source` would then refuse to write.
    // covers: Core\Xml::parse
    #[test]
    fn a_literal_control_character_is_refused_wherever_the_document_carries_one() {
        for document in [
            "<a>x\0y</a>",
            "<a b=\"x\u{1}y\"/>",
            "<a><!--x\u{1}y--></a>",
            "<a><?go x\u{1}y?></a>",
            "<a><![CDATA[x\u{1}y]]></a>",
        ] {
            let err = parse(document).expect_err("a control character is not XML");
            assert!(
                err.starts_with("the document holds U+000"),
                "{document:?} answered {err}"
            );
        }
        assert!(
            parse("<a>&#1;</a>").is_err(),
            "the reference is refused as before"
        );
        let kept = parse("<a b=\"\t\">x\r\ny\t</a>").expect("the three whitespace ones are XML");
        assert_eq!(
            kept.children[0].attributes[0].1, " ",
            "a literal tab in an attribute value reads as a space"
        );
    }

    /// Whether a signature's type mentions `class` anywhere inside it.
    ///
    /// Exhaustive with the leaves grouped rather than swept up by a `_`,
    /// because this backs an assertion about an *absence*: a composite variant
    /// added later must be a build error here rather than a hole the sweep
    /// walks straight past. Same shape, and for the same reason, as
    /// `Core\Ast`'s.
    fn mentions(ty: &CoreTy, class: &str) -> bool {
        match ty {
            CoreTy::Instance(name)
            | CoreTy::ShapeOfCallables(name)
            | CoreTy::Written(name)
            | CoreTy::Enum(name)
            | CoreTy::EnumCase(name, _)
            | CoreTy::Var(name) => *name == class,
            CoreTy::WrittenReturning(name, returns) => *name == class || mentions(returns, class),
            CoreTy::Bounded(name, bound) => *name == class || mentions(bound, class),
            CoreTy::Array(inner)
            | CoreTy::Nullable(inner)
            | CoreTy::Iterated(inner)
            | CoreTy::Variadic(inner)
            | CoreTy::StringHoles(inner, _)
            | CoreTy::PropertyPath(inner)
            | CoreTy::Alias(_, inner)
            | CoreTy::Dispatched(inner)
            | CoreTy::Keys(_, inner) => mentions(inner, class),
            CoreTy::InstanceAt(name, args) => {
                *name == class || args.iter().any(|arg| mentions(arg, class))
            }
            CoreTy::Union(members) => members.iter().any(|member| mentions(member, class)),
            CoreTy::CallableSig(params, ret) => {
                params.iter().any(|param| mentions(param, class)) || mentions(ret, class)
            }
            CoreTy::Options(options) => options.iter().any(|option| mentions(&option.ty, class)),
            CoreTy::Shape(arms) => arms
                .iter()
                .any(|arm| arm.iter().any(|field| mentions(&field.ty, class))),
            CoreTy::Bool
            | CoreTy::Int
            | CoreTy::Uint
            | CoreTy::Float
            | CoreTy::Decimal
            | CoreTy::Str
            | CoreTy::Key
            | CoreTy::Bytes
            | CoreTy::Text(_)
            | CoreTy::Path(_)
            | CoreTy::Program(_)
            | CoreTy::ClassName(_)
            | CoreTy::Blob(_)
            | CoreTy::SecretBytes
            | CoreTy::SecretBlob(_)
            | CoreTy::SecretStr
            | CoreTy::SecretText(_)
            | CoreTy::TaintedStr
            | CoreTy::TaintedBytes
            | CoreTy::SecretTaintedStr
            | CoreTy::SecretTaintedBytes
            | CoreTy::Void
            | CoreTy::Mixed
            | CoreTy::Object
            | CoreTy::Callable
            | CoreTy::MethodRef
            | CoreTy::Entry
            | CoreTy::SingleValueInt(_) => false,
        }
    }

    /// Whether every place `ty` can carry text carries it in the `tainted`
    /// form.
    ///
    /// Exhaustive for the same reason [`mentions`] is: the assertion is that
    /// there is no unmarked text position anywhere in a node's answers, and a
    /// composite variant that appeared later would otherwise be a position the
    /// sweep never looked at.
    fn every_text_position_is_tainted(ty: &CoreTy) -> bool {
        match ty {
            CoreTy::Str
            | CoreTy::Key
            | CoreTy::Bytes
            | CoreTy::Text(_)
            | CoreTy::Path(_)
            | CoreTy::Program(_)
            | CoreTy::ClassName(_)
            | CoreTy::Blob(_)
            | CoreTy::SecretBytes
            | CoreTy::SecretBlob(_)
            | CoreTy::SecretStr
            | CoreTy::SecretText(_)
            | CoreTy::StringHoles(_, _)
            | CoreTy::PropertyPath(_) => false,
            CoreTy::Array(inner)
            | CoreTy::Nullable(inner)
            | CoreTy::Iterated(inner)
            | CoreTy::Variadic(inner)
            | CoreTy::Bounded(_, inner)
            | CoreTy::Alias(_, inner)
            | CoreTy::Dispatched(inner)
            | CoreTy::Keys(_, inner) => every_text_position_is_tainted(inner),
            CoreTy::InstanceAt(_, args) => args.iter().all(every_text_position_is_tainted),
            CoreTy::Union(members) => members.iter().all(every_text_position_is_tainted),
            CoreTy::CallableSig(params, ret) => {
                params.iter().all(every_text_position_is_tainted)
                    && every_text_position_is_tainted(ret)
            }
            CoreTy::Options(options) => options
                .iter()
                .all(|option| every_text_position_is_tainted(&option.ty)),
            CoreTy::Shape(arms) => arms.iter().all(|arm| {
                arm.iter()
                    .all(|field| every_text_position_is_tainted(&field.ty))
            }),
            CoreTy::Instance(_)
            | CoreTy::ShapeOfCallables(_)
            | CoreTy::Written(_)
            | CoreTy::WrittenReturning(_, _)
            | CoreTy::Enum(_)
            | CoreTy::EnumCase(_, _)
            | CoreTy::Var(_)
            | CoreTy::Bool
            | CoreTy::Int
            | CoreTy::Uint
            | CoreTy::Float
            | CoreTy::Decimal
            | CoreTy::TaintedStr
            | CoreTy::TaintedBytes
            | CoreTy::SecretTaintedStr
            | CoreTy::SecretTaintedBytes
            | CoreTy::Void
            | CoreTy::Mixed
            | CoreTy::Object
            | CoreTy::Callable
            | CoreTy::MethodRef
            | CoreTy::Entry
            | CoreTy::SingleValueInt(_) => true,
        }
    }

    /// Every string a program can read out of a parsed tree is `tainted`, and
    /// the mark does not depend on what was parsed.
    ///
    /// `rule:security/tainted-sources` applied to a parser: what comes out of
    /// one over bytes a program did not write is untrusted, whatever the
    /// argument was. The sweep is over the whole instance roster rather than
    /// over the three members that answer text today, so a sixth member
    /// answering an unmarked `string` fails here — which is the shape a
    /// namespace or a doctype accessor would arrive in.
    ///
    /// The parameter's [`Qual::Neutral`] is the second half and not a detail:
    /// [`Qual::Contagious`] would make the answer's mark depend on the
    /// argument's, so a tree parsed from a literal would come back unmarked.
    /// A qualifier is erased before codegen, so these rows are the whole claim
    /// — there is nothing at run time for a case to look at.
    #[test]
    fn every_string_read_out_of_a_parsed_tree_is_tainted() {
        for member in NODE.members() {
            assert!(
                every_text_position_is_tainted(&member.return_ty),
                "{NODE_NAME}::{} answers text that is not `tainted`, and a parsed tree has no \
                 unmarked half",
                member.name
            );
        }

        assert!(
            matches!(CLASS.methods[0].params[0], CoreTy::Text(Qual::Neutral)),
            "the parse's parameter is neutral, so the answer is tainted unconditionally rather \
             than contagiously"
        );
    }

    /// Whether a type reaches nothing but the tree, its text and its closed
    /// kind — a whitelist, so a variant added later fails closed.
    fn is_inert(ty: &CoreTy) -> bool {
        match ty {
            CoreTy::Instance(name) => *name == NODE_NAME,
            CoreTy::Enum(name) => *name == KIND_NAME,
            CoreTy::Array(inner) | CoreTy::Nullable(inner) => is_inert(inner),
            CoreTy::TaintedStr => true,
            _ => false,
        }
    }

    /// A parsed tree is inert data, on
    /// `rule:tooling/reflection-and-source-parsing-are-core-features`'s rule
    /// for the AST — the same property, shown the same three ways, because the
    /// two trees are the same kind of thing.
    ///
    /// 1. **No member anywhere in `Core` accepts a node or the class**, but
    ///    one that returns a `tainted string` and nothing else: text it
    ///    wrote from the tree, which runs nowhere. The sweep is over the
    ///    whole registry, because a door that ran a tree would be declared
    ///    next to whatever ran it rather than here.
    /// 2. **A walk reaches nothing but the tree.** Every member a node has
    ///    answers a node, its text or its kind, so no amount of walking
    ///    produces a value of another class.
    /// 3. **The values are ordinary data at run time too**, over a real parse:
    ///    every slot is an integer, text or an array of those, and there is no
    ///    callable or resource anywhere in it.
    #[test]
    fn a_parsed_tree_has_no_path_back_into_execution() {
        for class in CLASSES {
            for member in class.members() {
                // A member that reads a node and returns text alone, such as
                // `Core\Markdown::fromHtml`, gives a program nothing it could
                // run.
                if matches!(member.return_ty, CoreTy::TaintedStr) {
                    continue;
                }
                for param in member.params {
                    assert!(
                        !mentions(param, NODE_NAME) && !mentions(param, NAME),
                        "{}::{} takes a parsed tree, which would be the path back into execution \
                         this closes",
                        class.name,
                        member.name
                    );
                }
            }
        }

        for member in NODE.members() {
            assert!(
                is_inert(&member.return_ty),
                "{NODE_NAME}::{} answers something that is neither the tree, its text nor its \
                 kind, so walking the tree reaches outside it",
                member.name
            );
        }

        let source = Value::text("<?xml version=\"1.0\"?><a k=\"v\">t<b/></a>");
        let mut ctx = Ctx::new(OutputSink::Sink);
        let tree = call(super::nvs_core_xml_parse::HELPER, &mut ctx, &[source])
            .expect("that document is well-formed");
        let mut seen = 0usize;
        assert_data(tree, &mut seen);
        // Document, the element, its text and the empty element — the walk
        // reached every one, so the property was checked over a tree rather
        // than over its root.
        assert_eq!(seen, 4, "every node of the parsed document was inspected");

        #[expect(
            unsafe_code,
            reason = "this test owns the one reference `parse` answered with, and the tree's own \
                      references are the nodes' own"
        )]
        unsafe {
            drop(OwnedValue::from_raw(tree));
            drop(OwnedValue::from_raw(source));
        }
    }

    /// Asserts that `node` is a [`NODE`] holding nothing but data, and
    /// recurses into its children, counting what it inspected.
    fn assert_data(node: Value, seen: &mut usize) {
        *seen += 1;
        let receiver = node.obj_ptr().expect("a node is an object");
        assert_eq!(
            crate::instance::slot(receiver, KIND_SLOT).tag(),
            Some(Tag::Int),
            "a node's kind is the case's ordinal"
        );
        for (slot, what) in [(NAME_SLOT, "name"), (TEXT_SLOT, "text")] {
            assert_eq!(
                crate::instance::slot(receiver, slot).tag(),
                Some(Tag::Str),
                "a node's {what} is text"
            );
        }
        let namespace = crate::instance::slot(receiver, NAMESPACE_SLOT);
        assert!(
            matches!(namespace.tag(), Some(Tag::Str | Tag::Null)),
            "a node's namespace is text or nothing at all"
        );
        for (slot, each) in [(ATTRIBUTES_SLOT, Some(Tag::Str)), (CHILDREN_SLOT, None)] {
            let held = crate::instance::slot(receiver, slot);
            assert_eq!(held.tag(), Some(Tag::Array), "a node holds its own array");
            let array = held.array_ptr().expect("the slot is an array");
            let array = crate::arr::borrowed(array);
            let mut from = 0usize;
            while let Some(at) = array.next_slot(from) {
                let value = array
                    .value_at(at)
                    .expect("next_slot only names live entries");
                match each {
                    Some(tag) => assert_eq!(value.tag(), Some(tag), "an attribute value is text"),
                    None => assert_data(value, seen),
                }
                from = at + 1;
            }
        }
    }

    /// An element as `name=namespace`, with `none` for one in no namespace —
    /// both read through the members a program calls, so the answer asserted
    /// is the answer a program gets.
    fn described(node: Value, ctx: &mut Ctx) -> String {
        let name =
            call(super::nvs_core_xml_node_name::HELPER, ctx, &[node]).expect("a node has a name");
        let uri = call(super::nvs_core_xml_node_namespace_uri::HELPER, ctx, &[node])
            .expect("a node answers its namespace");
        let described = format!(
            "{}={}",
            name.as_text().expect("a name is text"),
            uri.as_text().unwrap_or("none")
        );
        #[expect(
            unsafe_code,
            reason = "both answers are references this test was handed and now owns"
        )]
        unsafe {
            drop(OwnedValue::from_raw(name));
            drop(OwnedValue::from_raw(uri));
        }
        described
    }

    /// Every element under `node`, described, in document order.
    fn elements(node: Value, ctx: &mut Ctx, into: &mut Vec<String>) {
        let receiver = node.obj_ptr().expect("a node is an object");
        if crate::instance::slot(receiver, KIND_SLOT).as_int() == Some(Kind::Element.ordinal()) {
            into.push(described(node, ctx));
        }
        let children = crate::instance::slot(receiver, CHILDREN_SLOT);
        let children = children.array_ptr().expect("the slot is an array");
        let children = crate::arr::borrowed(children);
        let mut from = 0usize;
        while let Some(at) = children.next_slot(from) {
            from = at + 1;
            let child = children
                .value_at(at)
                .expect("next_slot only names live entries");
            elements(child, ctx, into);
        }
    }

    /// Drops the one reference this test owns to `value`.
    fn freed(value: Value) {
        #[expect(
            unsafe_code,
            reason = "each value passed here is one reference the calling test was handed"
        )]
        unsafe {
            drop(OwnedValue::from_raw(value));
        }
    }

    /// What `findAll` returns for `selector` under `node`: each element's `id`
    /// in order, joined with spaces. `find` is held to the first of them.
    fn found(node: Value, selector: &str, ctx: &mut Ctx) -> String {
        let text = Value::text(selector);
        let every = call(
            super::nvs_core_xml_node_find_all::HELPER,
            ctx,
            &[node, text],
        )
        .unwrap_or_else(|_| panic!("`{selector}` is valid: {:?}", ctx.take_pending()));
        let first = call(super::nvs_core_xml_node_find::HELPER, ctx, &[node, text])
            .unwrap_or_else(|_| panic!("`{selector}` is valid: {:?}", ctx.take_pending()));
        let list = crate::arr::borrowed(every.array_ptr().expect("`findAll` returns an array"));
        let mut ids = Vec::new();
        let mut from = 0usize;
        while let Some(at) = list.next_slot(from) {
            let element = list.value_at(at).expect("a live entry");
            if from == 0 {
                assert_eq!(
                    first.obj_ptr(),
                    element.obj_ptr(),
                    "`find` returns the first element of `findAll`, for `{selector}`"
                );
            }
            from = at + 1;
            let receiver = element.obj_ptr().expect("an element is an object");
            let pairs = crate::instance::slot(receiver, ATTRIBUTES_SLOT);
            let pairs = crate::arr::borrowed(pairs.array_ptr().expect("the slot is an array"));
            let id = pairs
                .get(b"id")
                .expect("each element of the page has an id");
            ids.push(id.as_text().expect("an attribute is text").to_owned());
        }
        if ids.is_empty() {
            assert_eq!(first.tag(), Some(Tag::Null), "`find` for `{selector}`");
        }
        for value in [every, first, text] {
            freed(value);
        }
        ids.join(" ")
    }

    /// `source` parsed by `Core\Xml::parse`, as the reference the test owns.
    fn tree_of(source: &str, ctx: &mut Ctx) -> Value {
        let text = Value::text(source);
        let tree = call(super::nvs_core_xml_parse::HELPER, ctx, &[text])
            .expect("the document is well-formed");
        freed(text);
        tree
    }

    /// Each of the five forms, alone and joined, matches exactly its elements.
    /// The document node is never a result, and text and comments match
    /// nothing.
    // covers: Core\Xml\Node::find
    // covers: Core\Xml\Node::findAll
    #[test]
    fn node_lookup_matches_each_simple_selector() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let page = tree_of(
            "<main id='m'><!--h2--><h2 id='a' class='note big' lang='en'>h2</h2>\
             <h2 id='b' class='notes'/><p id='c' class='&#9;big  note ' lang='' data-n='a &gt; b'/>\
             <H2 id='d' lang='EN'/><größe id='e'/></main>",
            &mut ctx,
        );
        for (selector, ids) in [
            ("h2", "a b"),
            ("H2", "d"),
            ("größe", "e"),
            ("*", "m a b c d e"),
            ("#c", "c"),
            (".note", "a c"),
            (".NOTE", ""),
            ("[lang]", "a c d"),
            ("[lang=en]", "a"),
            ("[lang='']", "c"),
            ("[ lang = \"EN\" ]", "d"),
            ("[data-n='a > b']", "c"),
            ("[class=note]", ""),
            ("h2.note", "a"),
            ("h2.note.big#a[lang=en]", "a"),
            ("*.big", "a c"),
            ("p.note[lang=en]", ""),
            (" \t#b\n", "b"),
            ("article", ""),
        ] {
            assert_eq!(found(page, selector, &mut ctx), ids, "`{selector}`");
        }
        freed(page);
    }

    /// A space matches at any depth and `>` matches a direct child alone. Every
    /// step must match under the node the search starts at, so that node
    /// itself completes none.
    // covers: Core\Xml\Node::find
    // covers: Core\Xml\Node::findAll
    #[test]
    fn node_lookup_matches_descendant_and_child_combinators() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let page = tree_of(
            "<ul id='u'><li id='a'><ul id='v'><li id='b'><i id='c'/></li></ul></li>\
             <li id='d'/></ul>",
            &mut ctx,
        );
        for (selector, ids) in [
            ("ul li", "a b d"),
            ("ul > li", "a b d"),
            ("ul>li>ul>li", "b"),
            ("li li", "b"),
            ("li > li", ""),
            ("ul i", "c"),
            ("ul > i", ""),
            ("#u > li i", "c"),
            ("li > ul i", "c"),
            ("ul ul ul", ""),
            ("#u > li > ul li > i", "c"),
            ("* * * *", "b c"),
        ] {
            assert_eq!(found(page, selector, &mut ctx), ids, "`{selector}`");
        }

        let text = Value::text("#v");
        let inner = call(
            super::nvs_core_xml_node_find::HELPER,
            &mut ctx,
            &[page, text],
        )
        .expect("the selector is valid");
        freed(text);
        for (selector, ids) in [("li", "b"), ("ul > li", ""), ("#v li", ""), ("li i", "c")] {
            assert_eq!(
                found(inner, selector, &mut ctx),
                ids,
                "`{selector}`, under `#v`"
            );
        }
        // The answer keeps its element alive after the tree it came from.
        freed(page);
        assert_eq!(found(inner, "i", &mut ctx), "c");
        freed(inner);
    }

    /// The result is in document order and has each element once, also where
    /// an element matches through more than one element above it.
    // covers: Core\Xml\Node::findAll
    #[test]
    fn node_lookup_returns_matches_in_document_order() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let page = tree_of(
            "<d id='1'><d id='2'><p id='3'/><d id='4'><p id='5'/></d></d><p id='6'/></d>",
            &mut ctx,
        );
        assert_eq!(found(page, "d p", &mut ctx), "3 5 6");
        assert_eq!(found(page, "*", &mut ctx), "1 2 3 4 5 6");
        assert_eq!(found(page, "d > d", &mut ctx), "2 4");
        freed(page);
    }

    /// `textContent` joins text and CDATA at every depth, leaves comments and
    /// processing instructions out, and gives a leaf its own text.
    // covers: Core\Xml\Node::textContent
    #[test]
    fn node_lookup_text_content_joins_descendant_text() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let page = tree_of(
            "<p>Hello <b>wo<i>r</i>ld</b><!--no--><?no no?>\n<![CDATA[<&>]]>&amp;<br/></p>",
            &mut ctx,
        );
        let content = |node: Value, ctx: &mut Ctx| {
            let text = call(super::nvs_core_xml_node_text_content::HELPER, ctx, &[node])
                .expect("a tree has text");
            let read = text.as_text().expect("the answer is text").to_owned();
            freed(text);
            read
        };
        assert_eq!(content(page, &mut ctx), "Hello world\n<&>&");

        let root = crate::instance::slot(page.obj_ptr().expect("a node"), CHILDREN_SLOT);
        let root = crate::arr::borrowed(root.array_ptr().expect("an array"));
        let p = root.value_at(0).expect("the root element");
        assert_eq!(content(p, &mut ctx), "Hello world\n<&>&");
        let under = crate::instance::slot(p.obj_ptr().expect("a node"), CHILDREN_SLOT);
        let under = crate::arr::borrowed(under.array_ptr().expect("an array"));
        let leaves: Vec<String> = (0..4)
            .map(|at| content(under.value_at(at).expect("a child"), &mut ctx))
            .collect();
        assert_eq!(leaves, ["Hello ", "world", "no", "no"]);
        freed(page);
    }

    /// A tree as deep as a parse allows is searched and read without a native
    /// frame per level. Miri walks a tree of 100 levels, still deeper than the
    /// longest selector.
    // covers: Core\Xml\Node::find
    // covers: Core\Xml\Node::textContent
    #[test]
    fn node_lookup_walks_a_tree_at_the_depth_limit() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let levels = if cfg!(miri) {
            100
        } else {
            super::DEPTH_CEILING - 1
        };
        let page = tree_of(
            &format!(
                "{}<b id='end'>x</b>{}",
                "<a>".repeat(levels),
                "</a>".repeat(levels)
            ),
            &mut ctx,
        );
        assert_eq!(found(page, "a a > b", &mut ctx), "end");
        // As many steps as a selector may have, which every level completes.
        let long = format!("{}b", "a ".repeat(63));
        assert_eq!(found(page, &long, &mut ctx), "end");
        let text = call(
            super::nvs_core_xml_node_text_content::HELPER,
            &mut ctx,
            &[page],
        )
        .expect("a tree has text");
        assert_eq!(text.as_text(), Some("x"));
        freed(text);
        freed(page);
    }

    /// Everything outside the grammar throws, at the character it is about, and
    /// `validate` refuses exactly what the call refuses.
    // covers: Core\Xml\Node::find
    // covers: Core\Xml\Node::findAll
    #[test]
    fn node_lookup_malformed_runtime_selector_throws() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let page = tree_of("<a/>", &mut ctx);
        let long = "a ".repeat(65);
        for (selector, at, says) in [
            ("", 1, "empty"),
            ("  ", 3, "empty"),
            ("> a", 1, "before `>`"),
            ("a >", 4, "follow `>`"),
            ("a > > b", 5, "follow `>`"),
            ("a, b", 2, "one call for each"),
            ("ü + b", 3, "`+` is not supported"),
            ("a ~ b", 3, "`~` is not supported"),
            ("a:hover", 2, "pseudo-class"),
            (".a b.c*", 7, "come first"),
            ("[x]h2", 4, "come first"),
            ("#", 2, "an id"),
            (".7up", 2, "a digit"),
            ("[a=7]", 4, "in quotes"),
            ("[a=]", 4, "without quotes"),
            ("[a~=b]", 3, "`=` or `]`"),
            ("[a='b' i]", 8, "`]` must follow"),
            ("[a='b]", 4, "never closed"),
            ("[a='\\'']", 5, "backslash"),
            ("a\\:b", 2, "not allowed here"),
            ("a/**/b", 2, "not allowed here"),
            (long.as_str(), 129, "at most 64 parts"),
        ] {
            assert!(super::validate_selector(selector).is_err(), "`{selector}`");
            let text = Value::text(selector);
            for (member, name) in [
                (super::nvs_core_xml_node_find::HELPER, "find"),
                (super::nvs_core_xml_node_find_all::HELPER, "findAll"),
            ] {
                assert!(
                    call(member, &mut ctx, &[page, text]).is_err(),
                    "`{selector}`"
                );
                let message = ctx.take_pending().unwrap_or_default();
                let place = format!(
                    "Core\\Xml\\Node::{name}(): the selector is not valid at character {at}: "
                );
                assert!(
                    message.contains(&place) && message.contains(says),
                    "`{selector}` says: {message}"
                );
            }
            freed(text);
        }
        freed(page);
    }

    /// Every element a declaration covers holds that declaration's one URI
    /// string, so a long URI over many elements costs the URI once. A copy per
    /// element made a short document build a tree far past its memory limit.
    // covers: Core\Xml\Node::namespaceUri
    #[test]
    fn elements_in_one_namespace_share_its_uri() {
        let source = word("<r xmlns='urn:shared'><a/><b/><x:c xmlns:x='urn:shared'/></r>");
        let mut ctx = Ctx::new(OutputSink::Sink);
        let tree = call(super::nvs_core_xml_parse::HELPER, &mut ctx, &[source])
            .expect("that document is one");
        let top = call(super::nvs_core_xml_node_children::HELPER, &mut ctx, &[tree])
            .expect("the document has children");
        let root = crate::arr::borrowed(top.array_ptr().expect("children is an array"))
            .value_at(0)
            .expect("the root element");
        let inner = call(super::nvs_core_xml_node_children::HELPER, &mut ctx, &[root])
            .expect("an element has children");
        let uri_of = |at: usize| {
            let child = crate::arr::borrowed(inner.array_ptr().expect("children is an array"))
                .value_at(at)
                .expect("the root holds three elements");
            let receiver = child.obj_ptr().expect("a node is an object");
            crate::instance::slot(receiver, NAMESPACE_SLOT).str_ptr()
        };
        let root_uri = crate::instance::slot(root.obj_ptr().expect("an object"), NAMESPACE_SLOT);
        assert!(root_uri.str_ptr().is_some(), "the root is in the namespace");
        assert_eq!(uri_of(0), root_uri.str_ptr(), "`a` shares the root's URI");
        assert_eq!(uri_of(1), root_uri.str_ptr(), "`b` shares the root's URI");
        assert!(uri_of(2).is_some(), "`x:c` is in a namespace");
        assert_ne!(
            uri_of(2),
            root_uri.str_ptr(),
            "a second declaration of the same URI is a string of its own"
        );

        dropped(inner);
        dropped(top);
        dropped(tree);
        dropped(source);
    }

    /// An element answers the namespace its name is in, resolved against the
    /// declarations in scope where it sits rather than against its own
    /// attributes alone — and the two doors onto the family answer alike.
    ///
    /// Asserted over a sweep rather than off one element, because the
    /// interesting answers are the ones a nesting decides: an inner `xmlns`
    /// rebinds the default for a subtree, an `xmlns=""` undeclares it, a
    /// prefix declared on the root covers a descendant that declares nothing,
    /// and `xml` is bound with no declaration anywhere.
    // covers: Core\Xml\Node::namespaceUri, Core\Xml\Reader::read
    #[test]
    fn an_xml_element_answers_its_namespace_uri() {
        let document = "<r xmlns=\"urn:d\" xmlns:x=\"urn:x\">\
                        <x:a/><b xmlns=\"urn:b\"><c/></b><d xmlns=\"\"/><x:e xml:lang=\"en\"/>\
                        <f y=\"1\"/></r>";
        let expected = vec![
            "r=urn:d".to_owned(),
            "x:a=urn:x".to_owned(),
            "b=urn:b".to_owned(),
            "c=urn:b".to_owned(),
            "d=none".to_owned(),
            "x:e=urn:x".to_owned(),
            "f=urn:d".to_owned(),
        ];

        let source = Value::text(document);
        let mut ctx = Ctx::new(OutputSink::Sink);
        let tree = call(super::nvs_core_xml_parse::HELPER, &mut ctx, &[source])
            .expect("that document is one");
        let mut walked = Vec::new();
        elements(tree, &mut ctx, &mut walked);
        assert_eq!(
            walked, expected,
            "an element answers the namespace in scope where it sits"
        );

        // The streaming door holds its ancestors where the tree door holds its
        // descendants, so this is the same question asked of the other one.
        let reader =
            call(super::nvs_core_xml_reader::HELPER, &mut ctx, &[source]).expect("a reader opens");
        let mut streamed = Vec::new();
        loop {
            let node = call(super::nvs_core_xml_reader_read::HELPER, &mut ctx, &[reader])
                .expect("that document is well-formed all the way through");
            if node.tag() == Some(Tag::Null) {
                break;
            }
            let receiver = node.obj_ptr().expect("a node is an object");
            if crate::instance::slot(receiver, KIND_SLOT).as_int() == Some(Kind::Element.ordinal())
            {
                streamed.push(described(node, &mut ctx));
            }
            #[expect(
                unsafe_code,
                reason = "the node is the reference `read` answered with, and this test owns it"
            )]
            unsafe {
                drop(OwnedValue::from_raw(node));
            }
        }
        assert_eq!(
            streamed, walked,
            "a reader resolves what the tree door resolves, element for element"
        );

        #[expect(
            unsafe_code,
            reason = "this test owns the references the two doors answered with"
        )]
        unsafe {
            drop(OwnedValue::from_raw(reader));
            drop(OwnedValue::from_raw(tree));
            drop(OwnedValue::from_raw(source));
        }
    }

    /// A reader's depth counts the elements open around the node it last
    /// answered, is `0` on either side of the walk, and is left alone by a
    /// refusal.
    ///
    /// Asserted as the whole sequence a walk answers, because a closing tag is
    /// not a node: a depth one too high after `</b>` still reads plausibly on
    /// any single line, and only the sequence shows the sibling at the wrong
    /// level.
    // covers: Core\Xml\Reader::depth, Core\Xml\Reader::read
    #[test]
    fn a_reader_depth_counts_the_elements_open_around_its_node() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let depth_of = |reader: Value, ctx: &mut Ctx| {
            call(super::nvs_core_xml_reader_depth::HELPER, ctx, &[reader])
                .expect("a depth is a slot read")
                .as_uint()
                .expect("a depth is a `uint`")
        };

        let source = Value::text("<!--c--><a><b>t<c/></b><d/>u</a><?p x?>");
        let reader =
            call(super::nvs_core_xml_reader::HELPER, &mut ctx, &[source]).expect("a reader opens");
        assert_eq!(depth_of(reader, &mut ctx), 0, "nothing has been read yet");
        let mut walked = Vec::new();
        loop {
            let node = call(super::nvs_core_xml_reader_read::HELPER, &mut ctx, &[reader])
                .expect("that document is well-formed all the way through");
            if node.tag() == Some(Tag::Null) {
                break;
            }
            let receiver = node.obj_ptr().expect("a node is an object");
            let name = crate::instance::slot(receiver, NAME_SLOT);
            let text = crate::instance::slot(receiver, TEXT_SLOT);
            walked.push(format!(
                "{}{}@{}",
                name.as_text().unwrap_or(""),
                text.as_text().unwrap_or(""),
                depth_of(reader, &mut ctx)
            ));
            dropped(node);
        }
        assert_eq!(
            walked,
            ["c@0", "a@0", "b@1", "t@2", "c@2", "d@1", "u@1", "px@0"],
            "each node's depth is the number of elements open around it"
        );
        assert_eq!(depth_of(reader, &mut ctx), 0, "the walk is over");
        dropped(reader);
        dropped(source);

        let source = Value::text("<a><b></a>");
        let reader =
            call(super::nvs_core_xml_reader::HELPER, &mut ctx, &[source]).expect("a reader opens");
        for _ in 0..2 {
            dropped(
                call(super::nvs_core_xml_reader_read::HELPER, &mut ctx, &[reader])
                    .expect("`<a>` and `<b>` are read before the mismatch"),
            );
        }
        assert!(
            call(super::nvs_core_xml_reader_read::HELPER, &mut ctx, &[reader]).is_err(),
            "`</a>` cannot close `<b>`"
        );
        drop(ctx.take_pending());
        assert_eq!(
            depth_of(reader, &mut ctx),
            1,
            "a refusal leaves the depth of the last node answered"
        );
        dropped(reader);
        dropped(source);
    }

    /// Every entry of the array `attributes` answered for `node`, as
    /// `(name, value)` pairs in the order the array holds them.
    fn attribute_pairs(node: Value, ctx: &mut Ctx) -> Vec<(String, String)> {
        let answered = call(super::nvs_core_xml_node_attributes::HELPER, ctx, &[node])
            .expect("a node has attributes");
        let array = answered.array_ptr().expect("attributes is an array");
        let array = crate::arr::borrowed(array);
        let mut pairs = Vec::new();
        let mut from = 0usize;
        while let Some(at) = array.next_slot(from) {
            from = at + 1;
            let key = array.key_at(at).expect("an attribute is keyed by its name");
            let value = array
                .value_at(at)
                .expect("next_slot only names live entries");
            pairs.push((
                String::from_utf8_lossy(key.as_bytes()).into_owned(),
                value
                    .as_text()
                    .expect("an attribute value is text")
                    .to_owned(),
            ));
        }
        dropped(answered);
        pairs
    }

    /// An element's attributes come back keyed by name, in the order the tag
    /// wrote them, with references expanded and a literal tab, line feed or
    /// `\r\n` read as one space (XML 1.0 § 3.3.3); every other kind of node
    /// answers an empty array.
    // covers: Core\Xml\Node::attributes
    #[test]
    fn attributes_keep_written_order_and_normalise_literal_whitespace() {
        let document = "<item b=\"2\" a=\"1 &amp; 2\" c=\"x\r\ny\tz\n\" d=\"&#9;\"/><!--c-->";
        let source = Value::text(document);
        let mut ctx = Ctx::new(OutputSink::Sink);
        let tree = call(super::nvs_core_xml_parse::HELPER, &mut ctx, &[source])
            .expect("that document is one");
        assert!(
            attribute_pairs(tree, &mut ctx).is_empty(),
            "the document node has no attributes"
        );

        let children = call(super::nvs_core_xml_node_children::HELPER, &mut ctx, &[tree])
            .expect("the document has children");
        let list = crate::arr::borrowed(children.array_ptr().expect("children is an array"));
        let item = list.value_at(0).expect("the root element comes first");
        let comment = list.value_at(1).expect("the comment follows it");
        let written = [("b", "2"), ("a", "1 & 2"), ("c", "x y z "), ("d", "\t")]
            .map(|(name, value)| (name.to_owned(), value.to_owned()));
        assert_eq!(attribute_pairs(item, &mut ctx), written);
        assert!(
            attribute_pairs(comment, &mut ctx).is_empty(),
            "a comment has no attributes"
        );

        dropped(children);
        dropped(tree);
        dropped(source);
    }

    /// `children` answers the node's own array, retained rather than copied:
    /// two calls answer one allocation, each call is one more owner, and the
    /// whitespace between elements is kept as text nodes in document order. A
    /// leaf answers an empty array.
    // covers: Core\Xml\Node::children
    #[test]
    fn children_share_the_nodes_own_array_and_keep_the_whitespace_between_elements() {
        let source = word("<list>\n  <a/>\n  <b>x</b>\n</list><!--end-->");
        let mut ctx = Ctx::new(OutputSink::Sink);
        let tree = call(super::nvs_core_xml_parse::HELPER, &mut ctx, &[source])
            .expect("that document is one");

        let first = call(super::nvs_core_xml_node_children::HELPER, &mut ctx, &[tree])
            .expect("the document has children");
        let again = call(super::nvs_core_xml_node_children::HELPER, &mut ctx, &[tree])
            .expect("the same question twice");
        let top = first.array_ptr().expect("children is an array");
        assert_eq!(
            Some(top),
            again.array_ptr(),
            "both calls answer one allocation"
        );
        let top = crate::arr::borrowed(top);
        assert_eq!(top.refcount(), 3, "the node's slot and one owner per call");

        let kinds = |array: &nvs_runtime::NvsArray| -> Vec<&'static str> {
            (0..array.count())
                .map(|at| {
                    let child = array.value_at(at).expect("children are packed");
                    let object = child.obj_ptr().expect("a child is a node");
                    let kind = crate::instance::slot(object, KIND_SLOT).as_int();
                    let kind = usize::try_from(kind.expect("a kind is an int"))
                        .expect("a case's integer is its own index");
                    KIND.cases[kind].0
                })
                .collect()
        };
        assert_eq!(kinds(&top), ["Element", "Comment"]);

        let list = top.value_at(0).expect("the root element comes first");
        let content = call(super::nvs_core_xml_node_children::HELPER, &mut ctx, &[list])
            .expect("an element has children");
        let inner = crate::arr::borrowed(content.array_ptr().expect("children is an array"));
        assert_eq!(
            kinds(&inner),
            ["Text", "Element", "Text", "Element", "Text"]
        );

        let leaf = inner
            .value_at(0)
            .expect("the first line break is a text node");
        let none = call(super::nvs_core_xml_node_children::HELPER, &mut ctx, &[leaf])
            .expect("a leaf answers too");
        assert_eq!(
            crate::arr::borrowed(none.array_ptr().expect("children is an array")).count(),
            0,
            "a text node has no children"
        );

        dropped(none);
        dropped(content);
        dropped(again);
        dropped(first);
        assert_eq!(top.refcount(), 1, "the node's slot is the one owner left");
        dropped(tree);
        dropped(source);
    }

    /// `kind` answers each node's case as the integer `KIND` gives that case,
    /// for all five: the document, and a processing instruction, a comment, an
    /// element and a text under it.
    // covers: Core\Xml\Node::kind
    #[test]
    fn kind_answers_the_case_of_every_node_in_the_family() {
        let source = word("<?go now?><!--note--><r>t</r>");
        let mut ctx = Ctx::new(OutputSink::Sink);
        let tree = call(super::nvs_core_xml_parse::HELPER, &mut ctx, &[source])
            .expect("that document is one");
        let kind_of = |ctx: &mut Ctx, node: Value| -> &'static str {
            let kind = call(super::nvs_core_xml_node_kind::HELPER, ctx, &[node])
                .expect("every node answers kind")
                .as_int()
                .expect("a case is an int");
            KIND.cases[usize::try_from(kind).expect("a case's integer is its own index")].0
        };
        assert_eq!(kind_of(&mut ctx, tree), "Document");

        let children = call(super::nvs_core_xml_node_children::HELPER, &mut ctx, &[tree])
            .expect("the document has children");
        let top = crate::arr::borrowed(children.array_ptr().expect("children is an array"));
        let kinds: Vec<&str> = (0..top.count())
            .map(|at| kind_of(&mut ctx, top.value_at(at).expect("children are packed")))
            .collect();
        assert_eq!(kinds, ["ProcessingInstruction", "Comment", "Element"]);

        let root = top.value_at(2).expect("the root element comes last");
        let inner = call(super::nvs_core_xml_node_children::HELPER, &mut ctx, &[root])
            .expect("an element has children");
        let text = crate::arr::borrowed(inner.array_ptr().expect("children is an array"))
            .value_at(0)
            .expect("the root holds one text node");
        assert_eq!(kind_of(&mut ctx, text), "Text");

        dropped(inner);
        dropped(children);
        dropped(tree);
        dropped(source);
    }

    /// `text` answers a node's own characters with references expanded and a
    /// CDATA section read as what it spells: a comment's content, a processing
    /// instruction's data, and nothing for an element or the document.
    // covers: Core\Xml\Node::text
    #[test]
    fn text_answers_each_nodes_own_characters_and_nothing_for_an_element() {
        let source = word("<r>a &amp; &#98;<e>inner</e><![CDATA[<c>]]><!--n--><?p d?></r>");
        let mut ctx = Ctx::new(OutputSink::Sink);
        let tree = call(super::nvs_core_xml_parse::HELPER, &mut ctx, &[source])
            .expect("that document is one");
        let text_of = |ctx: &mut Ctx, node: Value| -> String {
            let text = call(super::nvs_core_xml_node_text::HELPER, ctx, &[node])
                .expect("every node has text");
            let owned = text.as_text().expect("text is a string").to_owned();
            dropped(text);
            owned
        };
        assert_eq!(
            text_of(&mut ctx, tree),
            "",
            "the document has no text of its own"
        );

        let top = call(super::nvs_core_xml_node_children::HELPER, &mut ctx, &[tree])
            .expect("the document has children");
        let root = crate::arr::borrowed(top.array_ptr().expect("children is an array"))
            .value_at(0)
            .expect("the root element");
        let inner = call(super::nvs_core_xml_node_children::HELPER, &mut ctx, &[root])
            .expect("an element has children");
        let nodes = crate::arr::borrowed(inner.array_ptr().expect("children is an array"));
        let texts: Vec<String> = (0..nodes.count())
            .map(|at| text_of(&mut ctx, nodes.value_at(at).expect("children are packed")))
            .collect();
        assert_eq!(texts, ["a & b", "", "<c>", "n", "d"]);
        assert_eq!(
            text_of(&mut ctx, root),
            "",
            "an element's text is its children's"
        );

        dropped(inner);
        dropped(top);
        dropped(tree);
        dropped(source);
    }

    /// `source` writes a subtree back with an end tag on every element and the
    /// characters markup uses escaped, and a parse of what it wrote writes the
    /// same text again. A child node is written alone, without its parent.
    // covers: Core\Xml\Node::source
    #[test]
    fn source_writes_a_subtree_that_parses_back_to_the_same_text() {
        let source = word("<r a='x\"&#9;y'>a &amp; &lt;<e/><!--n--><?p d?></r>");
        let mut ctx = Ctx::new(OutputSink::Sink);
        let written_of = |ctx: &mut Ctx, node: Value| -> String {
            let text = call(super::nvs_core_xml_node_source::HELPER, ctx, &[node])
                .expect("that tree is writable");
            let owned = text.as_text().expect("source is a string").to_owned();
            dropped(text);
            owned
        };
        let tree = call(super::nvs_core_xml_parse::HELPER, &mut ctx, &[source])
            .expect("that document is one");
        let first = written_of(&mut ctx, tree);
        assert_eq!(
            first,
            "<r a=\"x&quot;&#9;y\">a &amp; &lt;<e></e><!--n--><?p d?></r>"
        );

        let again = word(&first);
        let reread = call(super::nvs_core_xml_parse::HELPER, &mut ctx, &[again])
            .expect("what source wrote parses");
        assert_eq!(written_of(&mut ctx, reread), first);

        let top = call(super::nvs_core_xml_node_children::HELPER, &mut ctx, &[tree])
            .expect("the document has children");
        let root = crate::arr::borrowed(top.array_ptr().expect("children is an array"))
            .value_at(0)
            .expect("the root element");
        let inner = call(super::nvs_core_xml_node_children::HELPER, &mut ctx, &[root])
            .expect("an element has children");
        let element = crate::arr::borrowed(inner.array_ptr().expect("children is an array"))
            .value_at(1)
            .expect("the empty element follows the text");
        assert_eq!(written_of(&mut ctx, element), "<e></e>");

        dropped(inner);
        dropped(top);
        dropped(reread);
        dropped(again);
        dropped(tree);
        dropped(source);
    }

    /// `name` answers an element's tag with its prefix and a processing
    /// instruction's target as the document wrote them, and an empty string for
    /// the document, a comment and a text.
    // covers: Core\Xml\Node::name
    #[test]
    fn name_answers_the_tag_or_the_target_as_written_and_nothing_for_the_rest() {
        let source = word("<?go now?><!--n--><x:r xmlns:x='https://example.com/x'>t</x:r>");
        let mut ctx = Ctx::new(OutputSink::Sink);
        let name_of = |ctx: &mut Ctx, node: Value| -> String {
            let name = call(super::nvs_core_xml_node_name::HELPER, ctx, &[node])
                .expect("every node has a name");
            let owned = name.as_text().expect("a name is a string").to_owned();
            dropped(name);
            owned
        };
        let tree = call(super::nvs_core_xml_parse::HELPER, &mut ctx, &[source])
            .expect("that document is one");
        assert_eq!(name_of(&mut ctx, tree), "", "the document has no name");

        let top = call(super::nvs_core_xml_node_children::HELPER, &mut ctx, &[tree])
            .expect("the document has children");
        let nodes = crate::arr::borrowed(top.array_ptr().expect("children is an array"));
        let names: Vec<String> = (0..nodes.count())
            .map(|at| name_of(&mut ctx, nodes.value_at(at).expect("children are packed")))
            .collect();
        assert_eq!(names, ["go", "", "x:r"]);

        let root = nodes.value_at(2).expect("the root element comes last");
        let inner = call(super::nvs_core_xml_node_children::HELPER, &mut ctx, &[root])
            .expect("an element has children");
        let text = crate::arr::borrowed(inner.array_ptr().expect("children is an array"))
            .value_at(0)
            .expect("the root holds one text node");
        assert_eq!(name_of(&mut ctx, text), "", "a text has no name");

        dropped(inner);
        dropped(top);
        dropped(tree);
        dropped(source);
    }

    /// An attribute of `"` characters a quarter of the limit long fits in the
    /// tree, and is six times longer once `source` escapes it. `source` asks
    /// the budget before it writes, so the request stops near its ceiling
    /// instead of past it.
    // covers: Core\Xml\Node::source
    #[test]
    fn source_stops_at_the_memory_limit_before_it_escapes() {
        // Under Miri the peak at a 64 KiB limit is past twice that limit before
        // the escape counts, so the smallest limit this check holds at is 128 KiB.
        let limit: usize = 128 << 10;
        // Escaped, the attribute is one and a half times `limit`.
        let quotes = limit / 4;
        // A compile builds the process's class descriptors before any request
        // runs. Built here, inside the request, they would count in its peak.
        let _ = crate::instance::class_descriptors();
        let mut ctx = Ctx::buffered();
        ctx.set_memory_limit(limit);
        let source = word(&format!("<t v='{}'/>", "\"".repeat(quotes)));
        let tree = call(super::nvs_core_xml_parse::HELPER, &mut ctx, &[source])
            .expect("the tree fits the limit");
        dropped(source);
        assert!(call(super::nvs_core_xml_node_source::HELPER, &mut ctx, &[tree]).is_err());
        assert!(
            ctx.memory_peak() < 2 * limit,
            "{} bytes at the peak",
            ctx.memory_peak()
        );
        dropped(tree);
    }

    /// A document of empty elements builds a Rust tree some thirty times its
    /// own size. The parse asks the budget as it builds, so the request stops
    /// near its ceiling instead of holding that whole tree first.
    // covers: Core\Xml::parse
    #[test]
    fn a_parse_stops_at_the_memory_limit_while_it_builds_the_tree() {
        let limit: usize = 64 << 10;
        // Each `<i/>` is four bytes, so the document is a quarter of `limit`
        // and the tree it would build is about seven times `limit`.
        let elements = limit / 16;
        let mut ctx = Ctx::buffered();
        ctx.set_memory_limit(limit);
        let source = word(&format!("<list>{}</list>", "<i/>".repeat(elements)));
        assert!(call(super::nvs_core_xml_parse::HELPER, &mut ctx, &[source]).is_err());
        assert!(
            ctx.memory_peak() < 3 * limit,
            "{} bytes at the peak",
            ctx.memory_peak()
        );
        dropped(source);
    }

    /// One element with a great many attributes, and one with a great many
    /// children. Each vector doubles as it fills, and the parse asks for the
    /// doubling before it is made, so the peak stays under twice the limit.
    // covers: Core\Xml::parse
    #[test]
    fn a_wide_element_stops_at_the_memory_limit_before_its_room_doubles() {
        let limit: usize = 64 << 10;
        // One attribute or child for each 16 bytes of `limit`: each costs more
        // than 16 bytes in the tree, so both vectors pass `limit`.
        let count = limit / 16;
        let attributes: String = (0..count).map(|n| format!(" a{n}=\"\"")).collect();
        for (document, shape) in [
            (format!("<e{attributes}/>"), "many attributes"),
            (
                format!("<list>{}</list>", "<i/>".repeat(count)),
                "many children",
            ),
        ] {
            let source = word(&document);
            drop(document);
            let mut ctx = Ctx::buffered();
            ctx.set_memory_limit(limit);
            assert!(
                call(super::nvs_core_xml_parse::HELPER, &mut ctx, &[source]).is_err(),
                "{shape}: the parse refuses past the limit"
            );
            assert!(
                ctx.memory_peak() < 2 * limit,
                "{shape}: {} bytes at the peak",
                ctx.memory_peak()
            );
            drop(ctx);
            dropped(source);
        }
    }

    /// A writer indenting by `indent`, over the argument list its option takes.
    fn pen(ctx: &mut Ctx, indent: &str) -> Value {
        let indent = Value::text(indent);
        let writer = call(super::nvs_core_xml_writer::HELPER, ctx, &[indent])
            .expect("whitespace is what an indent is");
        dropped(indent);
        writer
    }

    /// One call against a writer: what it answered, or the sentence it refused
    /// with.
    fn asked(ctx: &mut Ctx, member: nvs_runtime::Helper, args: &[Value]) -> Result<Value, String> {
        call(member, ctx, args).map_err(|_| {
            ctx.take_pending()
                .map(std::borrow::Cow::into_owned)
                .unwrap_or_default()
        })
    }

    /// A call that has to be accepted, and whose answer nothing here keeps.
    fn wrote(answer: Result<Value, String>) {
        match answer {
            Ok(value) => dropped(value),
            Err(why) => panic!("the writer refused a write it had no reason to: {why}"),
        }
    }

    /// A text argument, which the callee borrows and the caller releases.
    fn word(text: &str) -> Value {
        Value::text(text)
    }

    /// An attribute value comes back out of a parse exactly as it went in: the
    /// quote, the three markup characters and the whitespace a parser folds are
    /// all escaped. The names a tag carries are the tag's alone, so the same name
    /// is accepted again on the next element. Twenty thousand names on one tag
    /// are accepted and the first is still refused a second time, which a check
    /// that scanned every earlier name could only do in quadratic time. Under
    /// Miri the tag carries fifty names, so the run stays inside CI's time
    /// limit. The native run keeps the pin.
    // covers: Core\Xml\Writer::writeAttribute
    #[test]
    fn attribute_values_parse_back_and_names_are_checked_per_tag() {
        let start = super::nvs_core_xml_writer_start_element::HELPER;
        let end = super::nvs_core_xml_writer_end_element::HELPER;
        let attribute = super::nvs_core_xml_writer_write_attribute::HELPER;

        let mut ctx = Ctx::new(OutputSink::Sink);
        let writer = pen(&mut ctx, "");
        let (list, row, id) = (word("list"), word("row"), word("id"));
        let raw = "say \"hi\" <b> & 'x'\tthen\nnext\r";
        let value = word(raw);

        wrote(asked(
            &mut ctx,
            super::nvs_core_xml_writer_start_document::HELPER,
            &[writer],
        ));
        wrote(asked(&mut ctx, start, &[writer, list]));
        wrote(asked(&mut ctx, attribute, &[writer, id, value]));
        wrote(asked(&mut ctx, start, &[writer, row]));
        wrote(asked(&mut ctx, attribute, &[writer, id, value]));
        wrote(asked(&mut ctx, end, &[writer]));
        wrote(asked(&mut ctx, start, &[writer, row]));
        let carried = if cfg!(miri) { 50 } else { 20_000 };
        let names: Vec<Value> = (0..carried).map(|at| word(&format!("a{at}"))).collect();
        for name in &names {
            wrote(asked(&mut ctx, attribute, &[writer, *name, id]));
        }
        let why = asked(&mut ctx, attribute, &[writer, names[0], id]).expect_err("`a0` is carried");
        assert!(
            why.contains("already carries an attribute named `a0`"),
            "{why}"
        );
        wrote(asked(&mut ctx, end, &[writer]));
        wrote(asked(&mut ctx, end, &[writer]));

        let document = asked(
            &mut ctx,
            super::nvs_core_xml_writer_end_document::HELPER,
            &[writer],
        )
        .expect("the root element is written and closed");
        let text = document.as_text().expect("a finished document is text");
        let tree = parse(text).expect("what the writer answered is a document");
        let root = &tree.children[0];
        assert_eq!(root.attributes, [("id".to_owned(), raw.to_owned())]);
        assert_eq!(root.children[0].attributes, root.attributes);
        assert_eq!(root.children[1].attributes.len(), carried);

        dropped(document);
        for name in names {
            dropped(name);
        }
        for held in [list, row, id, value, writer] {
            dropped(held);
        }
    }

    /// A comment is written wherever the writer stands: beside the root, on its
    /// own indented line inside an element, and unindented inside text. A text
    /// holding `--` or ending with `-` is refused and writes nothing, so the
    /// document around the refusals is exactly the accepted calls and parses.
    // covers: Core\Xml\Writer::writeComment
    #[test]
    fn comments_go_where_the_writer_stands_and_refuse_what_would_end_them() {
        let start = super::nvs_core_xml_writer_start_element::HELPER;
        let end = super::nvs_core_xml_writer_end_element::HELPER;
        let comment = super::nvs_core_xml_writer_write_comment::HELPER;

        let mut ctx = Ctx::new(OutputSink::Sink);
        let writer = pen(&mut ctx, "  ");
        let texts: Vec<Value> = ["top", "in", "t", "end", "a--b", "x-", "-", "-x"]
            .into_iter()
            .map(word)
            .collect();
        let (a, b, x) = (word("a"), word("b"), word("x"));

        wrote(asked(
            &mut ctx,
            super::nvs_core_xml_writer_start_document::HELPER,
            &[writer],
        ));
        wrote(asked(&mut ctx, comment, &[writer, texts[0]]));
        wrote(asked(&mut ctx, start, &[writer, a]));
        wrote(asked(&mut ctx, comment, &[writer, texts[1]]));
        for refused in &texts[4..7] {
            let why =
                asked(&mut ctx, comment, &[writer, *refused]).expect_err("it would end early");
            assert!(why.contains("cannot hold `--` or end with `-`"), "{why}");
        }
        wrote(asked(&mut ctx, comment, &[writer, texts[7]]));
        wrote(asked(&mut ctx, start, &[writer, b]));
        wrote(asked(
            &mut ctx,
            super::nvs_core_xml_writer_write_text::HELPER,
            &[writer, x],
        ));
        wrote(asked(&mut ctx, comment, &[writer, texts[2]]));
        wrote(asked(&mut ctx, end, &[writer]));
        wrote(asked(&mut ctx, end, &[writer]));
        wrote(asked(&mut ctx, comment, &[writer, texts[3]]));

        let document = asked(
            &mut ctx,
            super::nvs_core_xml_writer_end_document::HELPER,
            &[writer],
        )
        .expect("the root element is written and closed");
        let text = document.as_text().expect("a finished document is text");
        assert_eq!(
            text,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!--top-->\n<a>\n  <!--in-->\n  \
             <!---x-->\n  <b>x<!--t--></b>\n</a>\n<!--end-->"
        );
        parse(text).expect("what the writer answered is a document");

        dropped(document);
        for held in texts.into_iter().chain([a, b, x, writer]) {
            dropped(held);
        }
    }

    /// A CDATA section is written unescaped and parses back as the same text.
    /// It stops the indent the way `writeText` does, so no whitespace is added
    /// beside it. It needs an open element, and a text holding `]]>` is refused
    /// and writes nothing, while `]]` alone is accepted.
    // covers: Core\Xml\Writer::writeCdata
    #[test]
    fn cdata_parses_back_unchanged_and_refuses_what_would_end_it() {
        let start = super::nvs_core_xml_writer_start_element::HELPER;
        let end = super::nvs_core_xml_writer_end_element::HELPER;
        let cdata = super::nvs_core_xml_writer_write_cdata::HELPER;

        let mut ctx = Ctx::new(OutputSink::Sink);
        let writer = pen(&mut ctx, "  ");
        let raw = "if (a < b && c) { x = \"]\"; }";
        let texts: Vec<Value> = [raw, "]]", "x ]]> y"].into_iter().map(word).collect();
        let (a, b, c) = (word("a"), word("b"), word("c"));

        wrote(asked(
            &mut ctx,
            super::nvs_core_xml_writer_start_document::HELPER,
            &[writer],
        ));
        let why = asked(&mut ctx, cdata, &[writer, texts[0]]).expect_err("no element is open");
        assert!(why.contains("none is open"), "{why}");
        wrote(asked(&mut ctx, start, &[writer, a]));
        wrote(asked(&mut ctx, start, &[writer, b]));
        wrote(asked(&mut ctx, cdata, &[writer, texts[0]]));
        wrote(asked(&mut ctx, start, &[writer, c]));
        wrote(asked(&mut ctx, end, &[writer]));
        wrote(asked(&mut ctx, end, &[writer]));
        let why = asked(&mut ctx, cdata, &[writer, texts[2]]).expect_err("`]]>` ends the section");
        assert!(why.contains("cannot hold `]]>`"), "{why}");
        wrote(asked(&mut ctx, cdata, &[writer, texts[1]]));
        wrote(asked(&mut ctx, end, &[writer]));

        let document = asked(
            &mut ctx,
            super::nvs_core_xml_writer_end_document::HELPER,
            &[writer],
        )
        .expect("the root element is written and closed");
        let text = document.as_text().expect("a finished document is text");
        assert_eq!(
            text,
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<a>\n  \
                 <b><![CDATA[{raw}]]><c/></b><![CDATA[]]]]></a>"
            )
        );
        let tree = parse(text).expect("what the writer answered is a document");
        let root = &tree.children[0];
        assert_eq!(root.children[1].children[0].text, raw);
        assert_eq!(root.children[2].text, "]]");

        dropped(document);
        for held in texts.into_iter().chain([a, b, c, writer]) {
            dropped(held);
        }
    }

    /// An instruction is written beside the root and inside an element, and
    /// parses back as the target and data it was given; empty data writes the
    /// target alone. The declaration's target in any casing, a target that is
    /// not a name and data holding `?>` are refused and write nothing, while
    /// data ending in a bare `?` is accepted and survives the round trip.
    // covers: Core\Xml\Writer::writeInstruction
    #[test]
    fn instructions_parse_back_as_written_and_refuse_what_would_end_them() {
        let instruction = super::nvs_core_xml_writer_write_instruction::HELPER;

        let mut ctx = Ctx::new(OutputSink::Sink);
        let writer = pen(&mut ctx, "  ");
        let words: Vec<Value> = [
            "app", "v=\"2\"", "go", "", "q", "a?", "XmL", "1a", "a b", "x ?> y",
        ]
        .into_iter()
        .map(word)
        .collect();
        let [
            app,
            v2,
            go,
            empty,
            q,
            ends_in_mark,
            declaration,
            digit,
            spaced,
            closes,
        ] = words[..]
        else {
            unreachable!("ten words were built");
        };

        wrote(asked(
            &mut ctx,
            super::nvs_core_xml_writer_start_document::HELPER,
            &[writer],
        ));
        wrote(asked(&mut ctx, instruction, &[writer, app, v2]));
        for (target, data, reason) in [
            (declaration, empty, "declaration's own target"),
            (digit, go, "not a name"),
            (spaced, go, "not a name"),
            (app, closes, "cannot hold `?>`"),
        ] {
            let why = asked(&mut ctx, instruction, &[writer, target, data])
                .expect_err("that instruction cannot be written");
            assert!(why.contains(reason), "{why}");
        }
        wrote(asked(
            &mut ctx,
            super::nvs_core_xml_writer_start_element::HELPER,
            &[writer, app],
        ));
        wrote(asked(&mut ctx, instruction, &[writer, go, empty]));
        wrote(asked(&mut ctx, instruction, &[writer, q, ends_in_mark]));
        wrote(asked(
            &mut ctx,
            super::nvs_core_xml_writer_end_element::HELPER,
            &[writer],
        ));

        let document = asked(
            &mut ctx,
            super::nvs_core_xml_writer_end_document::HELPER,
            &[writer],
        )
        .expect("the root element is written and closed");
        let text = document.as_text().expect("a finished document is text");
        assert_eq!(
            text,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<?app v=\"2\"?>\n<app>\n  <?go?>\n  \
             <?q a??>\n</app>"
        );
        let tree = parse(text).expect("what the writer answered is a document");
        assert_eq!(
            (
                tree.children[0].name.as_str(),
                tree.children[0].text.as_str()
            ),
            ("app", "v=\"2\"")
        );
        let inside: Vec<(&str, &str)> = tree.children[1]
            .children
            .iter()
            .filter(|node| node.kind == Kind::ProcessingInstruction)
            .map(|node| (node.name.as_str(), node.text.as_str()))
            .collect();
        assert_eq!(inside, [("go", ""), ("q", "a?")]);

        dropped(document);
        for held in words.into_iter().chain([writer]) {
            dropped(held);
        }
    }

    /// A declaration is written once, above the root element, after a comment
    /// if one came first. A second declaration, one after the root element
    /// has started and a name that is not a name are refused and write
    /// nothing, so the prolog holds exactly one `<!DOCTYPE`.
    // covers: Core\Xml\Writer::writeDoctype
    #[test]
    fn a_doctype_is_written_once_above_the_root_and_refused_after_either() {
        let doctype = super::nvs_core_xml_writer_write_doctype::HELPER;

        let mut ctx = Ctx::new(OutputSink::Sink);
        let writer = pen(&mut ctx, "  ");
        let words: Vec<Value> = ["html", "other", "1st", "a b", "c"]
            .into_iter()
            .map(word)
            .collect();
        let [html, other, digit, spaced, remark] = words[..] else {
            unreachable!("five words were built");
        };

        wrote(asked(
            &mut ctx,
            super::nvs_core_xml_writer_start_document::HELPER,
            &[writer],
        ));
        for bad in [digit, spaced] {
            let why = asked(&mut ctx, doctype, &[writer, bad]).expect_err("not a name");
            assert!(why.contains("not a name"), "{why}");
        }
        wrote(asked(
            &mut ctx,
            super::nvs_core_xml_writer_write_comment::HELPER,
            &[writer, remark],
        ));
        wrote(asked(&mut ctx, doctype, &[writer, html]));
        for again in [html, other] {
            let why = asked(&mut ctx, doctype, &[writer, again]).expect_err("one is written");
            assert!(why.contains("at most one"), "{why}");
        }
        wrote(asked(
            &mut ctx,
            super::nvs_core_xml_writer_start_element::HELPER,
            &[writer, html],
        ));
        let why = asked(&mut ctx, doctype, &[writer, html]).expect_err("the root has started");
        assert!(why.contains("root element is already written"), "{why}");
        wrote(asked(
            &mut ctx,
            super::nvs_core_xml_writer_end_element::HELPER,
            &[writer],
        ));

        let document = asked(
            &mut ctx,
            super::nvs_core_xml_writer_end_document::HELPER,
            &[writer],
        )
        .expect("the root element is written and closed");
        assert_eq!(
            document.as_text().expect("a finished document is text"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!--c-->\n<!DOCTYPE html>\n<html/>"
        );

        dropped(document);
        for held in words.into_iter().chain([writer]) {
            dropped(held);
        }
    }

    /// Text is escaped and parses back exactly as it went in: the three markup
    /// characters become references, while quotes, a tab and a line break are
    /// written as they are. It needs an open element on both sides of the
    /// root, a control character and U+FFFF are refused and write nothing, and an empty
    /// text still closes the element as `<e></e>`.
    // covers: Core\Xml\Writer::writeText
    #[test]
    fn content_parses_back_as_written_and_cannot_become_markup() {
        let start = super::nvs_core_xml_writer_start_element::HELPER;
        let end = super::nvs_core_xml_writer_end_element::HELPER;
        let content = super::nvs_core_xml_writer_write_text::HELPER;

        let mut ctx = Ctx::new(OutputSink::Sink);
        let writer = pen(&mut ctx, "  ");
        let raw = "a < b && c > d \"q\" 'r' </b><x> ]]>\t\n";
        let texts: Vec<Value> = [raw, "", "a\u{1}b", "\u{FFFF}"]
            .into_iter()
            .map(word)
            .collect();
        let (a, b, e) = (word("a"), word("b"), word("e"));

        wrote(asked(
            &mut ctx,
            super::nvs_core_xml_writer_start_document::HELPER,
            &[writer],
        ));
        let why = asked(&mut ctx, content, &[writer, texts[0]]).expect_err("no element is open");
        assert!(why.contains("none is open"), "{why}");
        wrote(asked(&mut ctx, start, &[writer, a]));
        wrote(asked(&mut ctx, start, &[writer, b]));
        wrote(asked(&mut ctx, content, &[writer, texts[0]]));
        wrote(asked(&mut ctx, end, &[writer]));
        wrote(asked(&mut ctx, start, &[writer, e]));
        wrote(asked(&mut ctx, content, &[writer, texts[1]]));
        wrote(asked(&mut ctx, end, &[writer]));
        let why = asked(&mut ctx, content, &[writer, texts[2]]).expect_err("U+0001 has no form");
        assert!(why.contains("U+0001"), "{why}");
        let why = asked(&mut ctx, content, &[writer, texts[3]]).expect_err("XML stops at U+FFFD");
        assert!(why.contains("U+FFFF"), "{why}");
        wrote(asked(&mut ctx, end, &[writer]));
        let why = asked(&mut ctx, content, &[writer, texts[0]]).expect_err("the root is closed");
        assert!(why.contains("none is open"), "{why}");

        let document = asked(
            &mut ctx,
            super::nvs_core_xml_writer_end_document::HELPER,
            &[writer],
        )
        .expect("the root element is written and closed");
        let text = document.as_text().expect("a finished document is text");
        assert_eq!(
            text,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<a>\n  <b>a &lt; b &amp;&amp; c &gt; d \
             \"q\" 'r' &lt;/b&gt;&lt;x&gt; ]]&gt;\t\n</b>\n  <e></e>\n</a>"
        );
        let tree = parse(text).expect("what the writer answered is a document");
        let elements: Vec<&Parsed> = tree.children[0]
            .children
            .iter()
            .filter(|node| node.kind == Kind::Element)
            .collect();
        assert_eq!(elements.len(), 2);
        assert_eq!(elements[0].children.len(), 1);
        assert_eq!(elements[0].children[0].text, raw);
        assert!(elements[1].children.is_empty());

        dropped(document);
        for held in texts.into_iter().chain([a, b, e, writer]) {
            dropped(held);
        }
    }

    /// An element nothing was written into closes as `<a/>`, and one holding
    /// an element closes as `</b>` on its own indented line. A qualified name
    /// is a name, while a name XML cannot write is refused and opens nothing.
    /// [`DEPTH_CEILING`] elements nest and one more is refused, a second root
    /// is refused, and closing with nothing open is refused on both sides of
    /// the root.
    // covers: Core\Xml\Writer::startElement
    // covers: Core\Xml\Writer::endElement
    #[test]
    fn elements_close_in_the_order_they_opened_and_nest_up_to_the_ceiling() {
        let start = super::nvs_core_xml_writer_start_element::HELPER;
        let end = super::nvs_core_xml_writer_end_element::HELPER;
        let finish = super::nvs_core_xml_writer_end_document::HELPER;
        let ceiling = super::DEPTH_CEILING;

        let mut ctx = Ctx::new(OutputSink::Sink);
        let writer = pen(&mut ctx, "  ");
        let words: Vec<Value> = ["root", "x:a", "b", "_c", "1a", "a b", "", "<x>"]
            .into_iter()
            .map(word)
            .collect();
        let [root, a, b, c, digit, spaced, empty, angled] = words[..] else {
            unreachable!("eight words were built");
        };

        wrote(asked(
            &mut ctx,
            super::nvs_core_xml_writer_start_document::HELPER,
            &[writer],
        ));
        let why = asked(&mut ctx, end, &[writer]).expect_err("nothing is open");
        assert!(why.contains("nothing to close"), "{why}");
        wrote(asked(&mut ctx, start, &[writer, root]));
        for bad in [digit, spaced, empty, angled] {
            let why = asked(&mut ctx, start, &[writer, bad]).expect_err("not a name");
            assert!(why.contains("not a name"), "{why}");
        }
        wrote(asked(&mut ctx, start, &[writer, a]));
        wrote(asked(&mut ctx, end, &[writer]));
        wrote(asked(&mut ctx, start, &[writer, b]));
        wrote(asked(&mut ctx, start, &[writer, c]));
        wrote(asked(&mut ctx, end, &[writer]));
        wrote(asked(&mut ctx, end, &[writer]));
        wrote(asked(&mut ctx, end, &[writer]));
        let why = asked(&mut ctx, start, &[writer, root]).expect_err("the root is written");
        assert!(why.contains("one root element"), "{why}");
        let why = asked(&mut ctx, end, &[writer]).expect_err("the root is closed");
        assert!(why.contains("nothing to close"), "{why}");

        let document = asked(&mut ctx, finish, &[writer]).expect("the root is closed");
        assert_eq!(
            document.as_text().expect("a finished document is text"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<root>\n  <x:a/>\n  <b>\n    <_c/>\n  \
             </b>\n</root>"
        );
        dropped(document);

        // The ceiling is a constant, so this half has no smaller input. Under
        // Miri the half takes minutes, so it runs only outside Miri.
        if cfg!(miri) {
            for held in words.into_iter().chain([writer]) {
                dropped(held);
            }
            return;
        }
        let deep = pen(&mut ctx, "");
        wrote(asked(
            &mut ctx,
            super::nvs_core_xml_writer_start_document::HELPER,
            &[deep],
        ));
        for _ in 0..ceiling {
            wrote(asked(&mut ctx, start, &[deep, b]));
        }
        let why = asked(&mut ctx, start, &[deep, b]).expect_err("one past the ceiling");
        assert!(why.contains(&format!("{ceiling} deep")), "{why}");
        for _ in 0..ceiling {
            wrote(asked(&mut ctx, end, &[deep]));
        }
        let document = asked(&mut ctx, finish, &[deep]).expect("every element is closed");
        let text = document.as_text().expect("a finished document is text");
        let body = format!(
            "{}<b/>{}",
            "<b>".repeat(ceiling - 1),
            "</b>".repeat(ceiling - 1)
        );
        assert_eq!(
            text,
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>{body}")
        );
        parse(text).expect("the deepest document the writer writes is one the parser reads");

        dropped(document);
        for held in words.into_iter().chain([writer, deep]) {
            dropped(held);
        }
    }

    /// What is open is the writer's own state, so a caller cannot get it wrong.
    ///
    /// The acceptance property of `rule:core-classes/xml-tree-and-stream`'s
    /// writing half, asserted the way the goal states it: the caller never says
    /// what is open — `endElement` takes no name at all — so every refusal here
    /// is one the writer makes out of what it is holding. What that buys is
    /// checked at the end by handing the document to this module's own parser,
    /// which refuses everything that is not well-formed: a writer that could be
    /// talked into ill-formed output fails there rather than in a program.
    ///
    /// The refusals are interleaved with the writes on purpose. A refusal
    /// writes nothing, so the document at the end is exactly what the accepted
    /// calls put in it — a writer that half-applied a refused call would still
    /// answer a well-formed document and fail only on this comparison.
    // covers: Core\Xml::writer
    #[test]
    fn the_writer_enforces_nesting_from_its_own_state_and_not_from_the_caller() {
        let close = WRITER
            .members()
            .find(|member| member.name == "endElement")
            .expect("the writer closes an element");
        assert!(
            close.params.is_empty() && close.names.is_empty(),
            "`endElement` reads what is open off the writer, so there is no name to get wrong"
        );

        let start = super::nvs_core_xml_writer_start_element::HELPER;
        let end = super::nvs_core_xml_writer_end_element::HELPER;
        let attribute = super::nvs_core_xml_writer_write_attribute::HELPER;
        let content = super::nvs_core_xml_writer_write_text::HELPER;
        let doctype = super::nvs_core_xml_writer_write_doctype::HELPER;

        let mut ctx = Ctx::new(OutputSink::Sink);
        let writer = pen(&mut ctx, "");
        let (order, item, other) = (word("order"), word("item"), word("other"));
        let (sku, one, mixed, digit) = (word("sku"), word("1"), word("a & b"), word("2bad"));

        wrote(asked(
            &mut ctx,
            super::nvs_core_xml_writer_start_document::HELPER,
            &[writer],
        ));

        // Nothing is open, so there is nothing to close. A caller holding the
        // nesting itself has no way to make this refusal at all.
        let why = asked(&mut ctx, end, &[writer]).expect_err("nothing is open");
        assert!(why.contains("nothing to close"), "{why}");

        wrote(asked(&mut ctx, start, &[writer, order]));

        // A document type declaration goes above the root element, and the root
        // element is written — again a fact about the writer rather than about
        // the argument.
        let why = asked(&mut ctx, doctype, &[writer, order]).expect_err("the root is written");
        assert!(why.contains("above the root element"), "{why}");

        wrote(asked(&mut ctx, attribute, &[writer, sku, one]));
        let why =
            asked(&mut ctx, attribute, &[writer, sku, one]).expect_err("that name is carried");
        assert!(why.contains("already carries an attribute"), "{why}");

        wrote(asked(&mut ctx, start, &[writer, item]));
        wrote(asked(&mut ctx, content, &[writer, mixed]));

        // The start tag is closed because something was written inside it, and
        // an attribute after that would land on nothing.
        let why = asked(&mut ctx, attribute, &[writer, sku, one]).expect_err("the tag is closed");
        assert!(why.contains("still taking attributes"), "{why}");

        wrote(asked(&mut ctx, end, &[writer]));
        wrote(asked(&mut ctx, start, &[writer, item]));
        wrote(asked(&mut ctx, end, &[writer]));

        // A name a document cannot carry, refused where it is written rather
        // than where it is read.
        let why = asked(&mut ctx, start, &[writer, digit]).expect_err("that is not a name");
        assert!(why.contains("is not a name a document can write"), "{why}");

        wrote(asked(&mut ctx, end, &[writer]));

        // The root element is closed, so a second one is a second document —
        // which the writer knows because it is what it has been holding.
        let why = asked(&mut ctx, start, &[writer, other]).expect_err("the root is written");
        assert!(why.contains("one root element"), "{why}");
        let document = asked(
            &mut ctx,
            super::nvs_core_xml_writer_end_document::HELPER,
            &[writer],
        )
        .expect("nothing is open and the root element is written");
        let text = document
            .as_text()
            .expect("a finished document is text")
            .to_owned();
        assert_eq!(
            text,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
             <order sku=\"1\"><item>a &amp; b</item><item/></order>",
            "a refusal writes nothing, so this is what the accepted calls wrote"
        );

        // The strict parser is the check the writer's own state is meant to
        // buy: it refuses everything that is not well-formed, and this is what
        // came out.
        let tree = parse(&text).expect("what the writer answered is a document");
        assert_eq!(
            tree.children.len(),
            1,
            "the root element, and nothing beside it"
        );

        dropped(document);
        for held in [order, item, other, sku, one, mixed, digit] {
            dropped(held);
        }
        dropped(writer);
    }

    /// A document opens once, and nothing is written before it opens.
    ///
    /// Before `startDocument`, an element and `endDocument` are both refused
    /// as not open. `startDocument` writes the declaration and nothing else,
    /// so an indenting writer puts the root on the next line. A second
    /// `startDocument` is refused while the document is open and again after
    /// `endDocument` has returned it, and neither refusal writes a byte.
    // covers: Core\Xml\Writer::startDocument
    #[test]
    fn a_document_opens_once_and_nothing_is_written_before_it() {
        let open = super::nvs_core_xml_writer_start_document::HELPER;
        let start = super::nvs_core_xml_writer_start_element::HELPER;
        let end = super::nvs_core_xml_writer_end_element::HELPER;
        let finish = super::nvs_core_xml_writer_end_document::HELPER;

        let mut ctx = Ctx::new(OutputSink::Sink);
        let writer = pen(&mut ctx, "  ");
        let root = word("root");

        let why = asked(&mut ctx, start, &[writer, root]).expect_err("nothing is open");
        assert!(why.contains("the document is not open"), "{why}");
        let why = asked(&mut ctx, finish, &[writer]).expect_err("nothing is open");
        assert!(why.contains("the document is not open"), "{why}");

        wrote(asked(&mut ctx, open, &[writer]));
        let why = asked(&mut ctx, open, &[writer]).expect_err("the document is open");
        assert!(why.contains("the document is already open"), "{why}");

        wrote(asked(&mut ctx, start, &[writer, root]));
        wrote(asked(&mut ctx, end, &[writer]));
        let document = asked(&mut ctx, finish, &[writer]).expect("the root is closed");
        assert_eq!(
            document.as_text(),
            Some("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<root/>"),
            "the declaration is written once, and the refusals wrote nothing"
        );

        let why = asked(&mut ctx, open, &[writer]).expect_err("the document is finished");
        assert!(why.contains("the document is finished"), "{why}");

        dropped(document);
        dropped(root);
        dropped(writer);
    }

    /// The end of a document with something still open is not a document.
    ///
    /// The reader's half of this is pinned by
    /// `tests/conformance/core/xml-a-reader-refuses-where-the-walk-reaches-it-and-does-not-advance-past-it.nvst`,
    /// and this is the writing half: `endDocument` is the one member that
    /// answers, so it is the one place the writer can refuse a tree rather than
    /// emit it. A refusal leaves the writer where it was, so closing the
    /// element it named and asking again is what finishes the document — the
    /// error is about the state, not about the writer being spent.
    // covers: Core\Xml\Writer::endDocument
    #[test]
    fn an_unclosed_element_at_the_end_is_an_error_and_not_a_document() {
        let start = super::nvs_core_xml_writer_start_element::HELPER;
        let end = super::nvs_core_xml_writer_end_element::HELPER;
        let finish = super::nvs_core_xml_writer_end_document::HELPER;

        let mut ctx = Ctx::new(OutputSink::Sink);
        let writer = pen(&mut ctx, "");
        let (outer, inner) = (word("a"), word("b"));

        // A document with no root element is not one either: what `endDocument`
        // refuses is everything a parser would refuse to read back.
        wrote(asked(
            &mut ctx,
            super::nvs_core_xml_writer_start_document::HELPER,
            &[writer],
        ));
        let why = asked(&mut ctx, finish, &[writer]).expect_err("nothing was written");
        assert!(
            why.contains("a root element, and none was written"),
            "{why}"
        );

        wrote(asked(&mut ctx, start, &[writer, outer]));
        wrote(asked(&mut ctx, start, &[writer, inner]));

        // Each refusal names the innermost element that is open, and closing it
        // moves the answer one out rather than finishing anything.
        let why = asked(&mut ctx, finish, &[writer]).expect_err("`<b>` is open");
        assert!(why.contains("`<b>` is still open"), "{why}");
        wrote(asked(&mut ctx, end, &[writer]));
        let why = asked(&mut ctx, finish, &[writer]).expect_err("`<a>` is open");
        assert!(why.contains("`<a>` is still open"), "{why}");
        wrote(asked(&mut ctx, end, &[writer]));

        let document = asked(&mut ctx, finish, &[writer]).expect("everything is closed");
        let text = document
            .as_text()
            .expect("a finished document is text")
            .to_owned();
        assert_eq!(
            text, "<?xml version=\"1.0\" encoding=\"UTF-8\"?><a><b/></a>",
            "the refusals wrote nothing, and the closes wrote what they close"
        );
        parse(&text).expect("what the writer answered is a document");

        // And it is finished: a writer answers its document once, and writing
        // into one that has been answered is refused for the same reason
        // closing something that is not open is.
        let why = asked(&mut ctx, finish, &[writer]).expect_err("the document is answered");
        assert!(why.contains("the document is finished"), "{why}");
        let why = asked(&mut ctx, start, &[writer, outer]).expect_err("the document is answered");
        assert!(why.contains("the document is finished"), "{why}");

        dropped(document);
        dropped(outer);
        dropped(inner);
        dropped(writer);
    }

    /// Releases the one reference this test module owns to `value`.
    fn dropped(value: Value) {
        #[expect(
            unsafe_code,
            reason = "a member answers with a reference of its own, and a test that keeps none \
                      has to give it back"
        )]
        unsafe {
            drop(OwnedValue::from_raw(value));
        }
    }

    /// The stream answers the tree's own node family, one node per call, in
    /// document order.
    ///
    /// `rule:core-classes/xml-tree-and-stream`: the two shapes share the
    /// vocabulary and share no operation, so what is worth asserting is that
    /// they **agree** — one document asked of both, and the walk sees the nodes
    /// the tree holds, in the order the tree holds them. A stream that grew a
    /// kind of its own, or that answered a subtree where the tree answers a
    /// node, fails here rather than in a program. The document is
    /// `element_text_comment_processing_instruction_and_document_are_the_whole_family`'s,
    /// so the family reached is that test's roster and not a second one.
    // covers: Core\Xml::reader
    #[test]
    fn the_reader_answers_stage_twos_node_family_one_node_at_a_time() {
        const DOCUMENT: &str =
            "<?xml version=\"1.0\"?><!--a--><?work do?><a k=\"v\">t<b/><![CDATA[c]]></a>";

        let mut expected = Vec::new();
        walk(
            &parse(DOCUMENT).expect("a well-formed document holding every kind"),
            &mut expected,
        );
        // The document node is the tree's root, and a walk has no root: a
        // reader answers what it has read past rather than something that holds
        // the rest.
        assert_eq!(expected.remove(0), "Document::");

        let source = Value::text(DOCUMENT);
        let mut ctx = Ctx::new(OutputSink::Sink);
        let reader = call(super::nvs_core_xml_reader::HELPER, &mut ctx, &[source])
            .expect("a reader reads nothing until it is asked");
        let mut seen = Vec::new();
        let mut depths = Vec::new();
        loop {
            let node = call(super::nvs_core_xml_reader_read::HELPER, &mut ctx, &[reader])
                .expect("that document is well-formed");
            if node.tag() == Some(Tag::Null) {
                break;
            }
            let object = node.obj_ptr().expect("a node is an object");
            let at = usize::try_from(
                crate::instance::slot(object, KIND_SLOT)
                    .as_int()
                    .expect("a node's kind is its case's ordinal"),
            )
            .expect("a case's integer is its own index");
            let text = |slot| {
                crate::instance::slot(object, slot)
                    .as_text()
                    .expect("a node's name and text are text")
                    .to_owned()
            };
            seen.push(format!(
                "{}:{}:{}",
                KIND.cases[at].0,
                text(NAME_SLOT),
                text(TEXT_SLOT)
            ));

            // One node, never a subtree: an element arrives when its opening
            // tag is read, so nothing inside it has been read yet.
            let children = crate::instance::slot(object, CHILDREN_SLOT);
            let children =
                crate::arr::borrowed(children.array_ptr().expect("a node holds its own array"));
            assert!(
                children.is_empty(),
                "a walk answers one node and not what is under it"
            );

            depths.push(
                call(
                    super::nvs_core_xml_reader_depth::HELPER,
                    &mut ctx,
                    &[reader],
                )
                .expect("a depth is a slot read")
                .as_uint()
                .expect("a depth is a count"),
            );
            dropped(node);
        }

        assert_eq!(
            seen, expected,
            "the walk and the tree see the same nodes, in the same order"
        );
        assert_eq!(
            depths,
            vec![0, 0, 0, 1, 1, 1],
            "the comment, the instruction and the root element are written at the top of the \
             document, and the root's own content one deeper"
        );

        // The end of a document is a state and not a refusal, so asking again
        // answers it again — and the depth goes with the node that is no longer
        // there.
        let ended = call(super::nvs_core_xml_reader_read::HELPER, &mut ctx, &[reader])
            .expect("the end of a document is not a refusal");
        assert_eq!(ended.tag(), Some(Tag::Null));
        assert_eq!(
            call(
                super::nvs_core_xml_reader_depth::HELPER,
                &mut ctx,
                &[reader]
            )
            .expect("a depth is a slot read")
            .as_uint(),
            Some(0),
            "no node, no depth"
        );

        dropped(reader);
        dropped(source);
    }

    /// The two shapes share the node family and share no operation.
    ///
    /// `rule:core-classes/xml-tree-and-stream` is written as a disjointness,
    /// and the mistake it forbids is a concrete one: `XMLReader` grew `name`,
    /// `value` and `getAttribute` beside the DOM's, so a program reading a
    /// document through the stream learned a second vocabulary for the same
    /// questions and the memory story stopped being a property of the door it
    /// came in through. So no class of the stream half may declare a member the
    /// family declares — a walk reads a node through the value it was answered
    /// with — and none of them may answer a *list* of nodes, which is a
    /// materialised subtree wearing the stream's name.
    ///
    /// The stream half is read off the registry rather than listed here, so a
    /// class registered under `Core\Xml\` beside the family joins this sweep by
    /// existing.
    #[test]
    fn no_operation_is_available_through_both_the_tree_and_the_stream() {
        let stream: Vec<&'static CoreClass> = CLASSES
            .iter()
            .filter(|class| class.name.starts_with(r"Core\Xml\") && class.name != NODE_NAME)
            .collect();
        assert!(
            !stream.is_empty(),
            "the stream half of `Core\\Xml` is registered, so there is something to be disjoint from"
        );

        for class in &stream {
            for member in class.members() {
                assert!(
                    !NODE.members().any(|shared| shared.name == member.name),
                    "{}::{} is a member the node family already declares, so one question has \
                     two spellings and which shape a program picked stopped being invisible",
                    class.name,
                    member.name
                );
                assert!(
                    !matches!(member.return_ty, CoreTy::Array(CoreTy::Instance(_))),
                    "{}::{} answers a list of instances, which is a materialised subtree \
                     answered through the door that exists not to materialise one",
                    class.name,
                    member.name
                );
            }
        }

        // The doors themselves: every row on `Core\Xml` opens exactly one of
        // the two shapes, and both shapes have one. A row answering something
        // that is neither is a third shape nobody decided on.
        let mut opened: Vec<&str> = Vec::new();
        for member in CLASS.methods {
            let shape = match member.return_ty {
                CoreTy::Instance(name) if name == NODE_NAME => "tree",
                CoreTy::Instance(name) if stream.iter().any(|class| class.name == name) => "stream",
                _ => panic!(
                    "`Core\\Xml::{}` answers neither the tree nor the stream",
                    member.name
                ),
            };
            opened.push(shape);
        }
        assert!(
            opened.contains(&"tree") && opened.contains(&"stream"),
            "`Core\\Xml` is two shapes and both are reachable: {opened:?}"
        );
    }

    /// A walk's own footprint is one node, and not the document.
    ///
    /// `rule:core-classes/xml-tree-and-stream`'s defining property for the
    /// stream half, measured rather than described: the same walk over a
    /// document ten times larger holds no more, where materialising it holds
    /// ten times as much. `nvs_runtime::budget`'s counters are per thread, so
    /// this reads what this test allocated and nothing another test is doing
    /// beside it; the baseline is taken with the document's own text already
    /// allocated, because what is being asked is what each *shape* adds for a
    /// program that already has the bytes.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "parses and walks ninety items twice, a minute under Miri"
    )]
    fn the_reader_holds_one_window_rather_than_the_document() {
        /// A document of `items` sibling elements, each carrying an attribute,
        /// a child element and text — three nodes a tree holds and three a walk
        /// sees one at a time.
        fn document(items: usize) -> String {
            let mut out = String::from("<order>");
            for _ in 0..items {
                out.push_str("<item sku=\"a\"><name>widget</name></item>");
            }
            out.push_str("</order>");
            out
        }

        /// What materialising `text` holds, and the most a walk over it holds
        /// at any one moment.
        fn cost(text: &str) -> (isize, isize) {
            let source = Value::text(text);
            let mut ctx = Ctx::new(OutputSink::Sink);
            let base = nvs_runtime::budget::live_bytes();

            let tree = call(super::nvs_core_xml_parse::HELPER, &mut ctx, &[source])
                .expect("the document is well-formed");
            let materialised = nvs_runtime::budget::live_bytes() - base;
            dropped(tree);

            let reader = call(super::nvs_core_xml_reader::HELPER, &mut ctx, &[source])
                .expect("a reader reads nothing until it is asked");
            let mut peak = 0isize;
            loop {
                let node = call(super::nvs_core_xml_reader_read::HELPER, &mut ctx, &[reader])
                    .expect("the document is well-formed");
                if node.tag() == Some(Tag::Null) {
                    break;
                }
                peak = peak.max(nvs_runtime::budget::live_bytes() - base);
                dropped(node);
            }
            dropped(reader);
            dropped(source);
            (materialised, peak)
        }

        // The first document through either shape pays for what this core
        // builds once and keeps — the leaked class descriptors among it — so it
        // is measured and thrown away rather than charged to a document.
        let _warm = cost(&document(2));
        let (small_tree, small_walk) = cost(&document(8));
        let (large_tree, large_walk) = cost(&document(80));

        assert!(
            large_tree > small_tree * 5,
            "a tree is proportional to the document: {small_tree} bytes for the small one, \
             {large_tree} for the one ten times its size"
        );
        assert!(
            large_walk <= small_walk + 1024,
            "a walk holds one window, so ten times the document costs it nothing more: \
             {small_walk} bytes against {large_walk}"
        );
        assert!(
            large_walk * 8 < large_tree,
            "the two shapes are different jobs rather than two spellings of one: the walk held \
             {large_walk} bytes where the tree held {large_tree}"
        );
    }

    /// `pieces` as a Novis array of `bytes` chunks, a `Core\Bytes::Chunks`.
    fn chunked(pieces: &[&[u8]]) -> Value {
        let mut array = nvs_runtime::NvsArray::new();
        for piece in pieces {
            array.append(Value::bytes(nvs_runtime::NvsStr::new(piece)));
        }
        Value::array(array)
    }

    /// Every node a reader over `source` gives, as `depth:kind:name:text:uri`
    /// with its attributes, and the message of the error that ended the walk,
    /// if one did. The reader is read once more after the end or the error, so
    /// a walk that repeats its error and stays at its end is checked too.
    fn read_all(source: Value) -> (Vec<String>, Option<String>) {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let reader = call(super::nvs_core_xml_reader::HELPER, &mut ctx, &[source])
            .expect("a reader reads nothing until it is asked");
        let mut seen = Vec::new();
        let ended = loop {
            let node = match call(super::nvs_core_xml_reader_read::HELPER, &mut ctx, &[reader]) {
                Ok(node) => node,
                Err(_) => {
                    let first = ctx.take_pending().map(std::borrow::Cow::into_owned);
                    call(super::nvs_core_xml_reader_read::HELPER, &mut ctx, &[reader])
                        .expect_err("a refused document is refused again");
                    let again = ctx.take_pending().map(std::borrow::Cow::into_owned);
                    assert_eq!(first, again);
                    break first;
                }
            };
            if node.tag() == Some(Tag::Null) {
                let after = call(super::nvs_core_xml_reader_read::HELPER, &mut ctx, &[reader])
                    .expect("a walk at its end stays there");
                assert_eq!(after.tag(), Some(Tag::Null));
                break None;
            }
            let object = node.obj_ptr().expect("a node is an object");
            let at = usize::try_from(
                crate::instance::slot(object, KIND_SLOT)
                    .as_int()
                    .expect("a node's kind is its case's ordinal"),
            )
            .expect("a case's integer is its own index");
            let text = |slot| {
                crate::instance::slot(object, slot)
                    .as_text()
                    .unwrap_or("-")
                    .to_owned()
            };
            // An element's source is its tag with every attribute.
            let written =
                super::source(node, None).expect("a node read from a document writes back");
            let depth = call(
                super::nvs_core_xml_reader_depth::HELPER,
                &mut ctx,
                &[reader],
            )
            .expect("a depth is a slot read")
            .as_uint()
            .expect("a depth is a count");
            seen.push(format!(
                "{depth}:{}:{}:{}:{}:{}",
                KIND.cases[at].0,
                text(NAME_SLOT),
                text(TEXT_SLOT),
                text(NAMESPACE_SLOT),
                written
            ));
            dropped(node);
        };
        dropped(reader);
        (seen, ended)
    }

    /// A walk of chunks gives the nodes and the refusals a `string` gives,
    /// whatever size the chunks are: a tag, a name, a reference, a UTF-8
    /// character, a `\r\n` and every closer cut at every place.
    // covers: Core\Xml::reader
    #[test]
    fn xml_reader_over_chunks_gives_the_nodes_a_string_gives() {
        const DOCUMENTS: [&str; 5] = [
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!--head-->\n<?job run?>\n\
             <shop xmlns=\"urn:shop\" xmlns:p=\"urn:p\"><p:item sku=\"a&amp;b\" note=\"x\r\ny\">\
             Zoë &#x263A; &lt;1&gt;<![CDATA[raw <b>]]></p:item><empty/>\n  <last>ü</last></shop>\n",
            "<a>text]]>more</a>",
            "<a><b></a>",
            "<a>&nope;</a>",
            "<a></a><b/>",
        ];
        for document in DOCUMENTS {
            let source = Value::text(document);
            let expected = read_all(source);
            dropped(source);
            if document.starts_with("<?xml") {
                assert_eq!(expected.1, None, "the first document is well-formed");
            } else {
                assert!(expected.1.is_some(), "`{document}` is refused");
            }
            for size in [1, 2, 3, 5, 7, 64] {
                let pieces: Vec<&[u8]> = document.as_bytes().chunks(size).collect();
                let source = chunked(&pieces);
                assert_eq!(
                    read_all(source),
                    expected,
                    "`{document}` in chunks of {size} reads as it does in one string"
                );
                dropped(source);
            }
            let source = Value::bytes(nvs_runtime::NvsStr::new(document.as_bytes()));
            assert_eq!(
                read_all(source),
                expected,
                "one `bytes` value reads the same"
            );
            dropped(source);
        }
    }

    /// A reader over a file reads it one chunk at a time: a file ten times
    /// larger costs the walk no more, and the walk holds far less than the
    /// file.
    // covers: Core\Xml::reader
    #[test]
    #[cfg_attr(
        miri,
        ignore = "walks files of forty fixed `READ_CHUNK`s, too slow for Miri"
    )]
    fn xml_reader_over_a_file_holds_one_window() {
        /// The most a walk over a file of `items` items holds at once, and
        /// the file's size.
        fn cost(items: usize) -> (isize, usize) {
            let dir = nvs_repo::scratch("xml-reader");
            let path = dir.join("order.xml");
            let mut document = String::from("<order>");
            for at in 0..items {
                document.push_str(&format!(
                    "<item sku=\"{at}\"><name>widget {at}</name></item>\n"
                ));
            }
            document.push_str("</order>");
            std::fs::write(&path, &document).expect("the scratch directory is writable");
            let size = document.len();
            drop(document);

            let mut ctx = Ctx::new(OutputSink::Sink);
            let file = std::fs::File::open(&path).expect("the case wrote this file");
            let key = ctx.hold_open_file(file);
            let handle = crate::io::file_handle(
                key,
                Value::text(&path.display().to_string()),
                nvs_runtime::capability::Access::Read,
            );
            let base = nvs_runtime::budget::live_bytes();
            let reader = call(super::nvs_core_xml_reader::HELPER, &mut ctx, &[handle])
                .expect("an open file is a source");
            let mut peak = 0isize;
            let mut nodes = 0usize;
            loop {
                let node = call(super::nvs_core_xml_reader_read::HELPER, &mut ctx, &[reader])
                    .expect("the document is well-formed");
                if node.tag() == Some(Tag::Null) {
                    break;
                }
                nodes += 1;
                peak = peak.max(nvs_runtime::budget::live_bytes() - base);
                dropped(node);
            }
            assert_eq!(nodes, 1 + items * 4, "every node of the file is read");
            dropped(reader);
            dropped(handle);
            (peak, size)
        }

        let chunk = crate::byte_source::READ_CHUNK;
        // About four chunks, and about forty.
        let items = 4 * chunk / 40;
        let (small, _) = cost(items);
        let (large, large_size) = cost(items * 10);
        assert!(
            large_size > 4 * chunk * 9,
            "the large file is many chunks long"
        );
        assert!(
            large <= small || large.abs_diff(small) <= chunk,
            "a walk holds one window, so a file ten times larger costs it about the same: \
             {small} bytes against {large}"
        );
        assert!(
            usize::try_from(large).unwrap_or(usize::MAX) < large_size / 4,
            "the walk held {large} bytes of a {large_size}-byte file"
        );
    }

    /// Bytes are read as UTF-8, or as UTF-16 with a byte order mark. A
    /// document that declares any other encoding throws a `ParseError` that
    /// names `Core\Encoding`, and the same text given as a `string` reads.
    // covers: Core\Xml::reader
    #[test]
    fn xml_reader_refuses_a_declared_encoding_that_is_not_utf8_or_utf16() {
        const LATIN: &str = "<?xml version=\"1.0\" encoding='ISO-8859-1'?><a>x</a>";
        let source = Value::bytes(nvs_runtime::NvsStr::new(LATIN.as_bytes()));
        let (nodes, refused) = read_all(source);
        dropped(source);
        assert!(nodes.is_empty(), "nothing is read past the declaration");
        let refused = refused.expect("ISO-8859-1 is not decoded");
        assert!(
            refused.contains("`ISO-8859-1`") && refused.contains("`Core\\Encoding`"),
            "{refused}"
        );

        let source = Value::text(LATIN);
        let (nodes, refused) = read_all(source);
        dropped(source);
        assert_eq!(refused, None, "a `string` is text already");
        assert_eq!(nodes.len(), 2);

        // UTF-16 with its byte order mark, cut inside a code unit.
        const WIDE: &str = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><a k=\"ü\">Zoë</a>";
        let mut octets = vec![0xFF, 0xFE];
        for unit in WIDE.encode_utf16() {
            octets.extend_from_slice(&unit.to_le_bytes());
        }
        let pieces: Vec<&[u8]> = octets.chunks(3).collect();
        let source = chunked(&pieces);
        let wide = read_all(source);
        dropped(source);
        let source = Value::text(WIDE);
        assert_eq!(wide, read_all(source), "UTF-16 reads as the same text");
        dropped(source);

        // Bytes that are not UTF-8 throw, and name where.
        let source = Value::bytes(nvs_runtime::NvsStr::new(b"<a>\xFF</a>"));
        let (_, refused) = read_all(source);
        dropped(source);
        let refused = refused.expect("0xFF is not UTF-8");
        assert!(
            refused.contains("byte 3 of the document is not UTF-8"),
            "{refused}"
        );
    }
}
