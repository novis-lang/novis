//! What the declaration under the cursor documents, and the call it is inside.
//!
//! `textDocument/hover` answers three things in
//! `rule:ide/the-request-set-is-closed`'s list, and all three are arms here
//! rather than three modules, because they answer the same request at the same
//! cursor: the `///` run attached to the declaration the name under the cursor
//! resolves to, handed to the client as Markdown; a `Core` member's registry
//! row; and, for a cursor that reached neither, the declared type of what it is
//! on. They are tried in that order, so the most specific answer a cursor has
//! is the one it gets and the type is what is left when nothing documented it.
//!
//! **Some string literals are answered as what they name.** An `autoload`
//! prefix's literal answers the namespace it maps and the directories a name
//! under it is looked for in ([`autoload_prefix`]). A key of the `autoload`
//! bag answers what its feature adds, and a path with a `*` the folders it
//! matches ([`crate::autoload_bag`]). The operand of `as
//! class<T>`, and an argument at a class-name parameter, answer the class
//! their text names, the way that class's name does ([`written_class_name`]). An
//! argument at a path parameter answers the absolute path it names and
//! whether anything is there ([`path_argument`]). A written time zone answers
//! its id and its offset from UTC now ([`written_zone`]), and a written key in
//! `Core\Config::set` or `restore` how a request may change it
//! ([`settable_key`]). Each is asked before the
//! walk over the nodes, because a literal records no name and the walk would
//! step out to what holds it.
//!
//! **A class name written outside an expression answers that class's card.**
//! A written type — a parameter's, a return type, an argument of `array<…>` —
//! an `extends` or `implements` clause, an attribute and the path of a `use`
//! line are no node of the index, so each is read off the record of what it
//! resolved to, the one go-to-definition reads ([`name`]). A declaration's own
//! name is still no reference and answers nothing.
//!
//! **The walk from the cursor to the declaration is
//! [`crate::definition`]'s.** Hover and go-to-definition ask the same question
//! about *where* and differ only in what they read once they are there, so the
//! resolution is shared: `crate::definition::site` finds the declaration the
//! cursor's name resolves to, and this module takes its `///` run while
//! `definition` takes its span. A second walk here would be a second answer to
//! "where", and the two would disagree the first time one of them learned
//! something.
//!
//! **The run is already on the node, and nothing here rescans trivia.** The
//! parser attaches it while it parses the declaration
//! (`rule:tooling/doc-comment-attaches-to-the-next-declaration`), which is what
//! makes this reachable at all: [`crate::document::Analysed`] keeps the trivia
//! of the **entry** document only, and the declaration a cursor points at is
//! often in a required file. What is read instead is that file's statements,
//! which the graph walk parsed once and kept.
//!
//! **A member an `extend` block adds names its block.** The target is on the
//! block (`crate::definition::target_in`), and [`added`] answers a method's
//! signature on the extended type, a sentence naming the block and the type,
//! and then the member's own `///` run, so a reader sees which `use` brought
//! the member in.
//!
//! **A `Core` member is answered before that walk, not after it fails.** It is
//! declared in Rust and has no `nvs_hir::Symbol`, so the walk reaches nothing
//! and there is no `///` run anywhere to find: what it documents is its
//! registry row's reference card (`rule:core-api/reference-card`), which is the
//! one artifact that provably matches shipped behaviour.
//!
//! **The signature line is spelled from the checker's own types, not from
//! `nvs_stdlib::registry::CoreTy`.** The row is what seeded them —
//! `nvs_types::core_lib` turns every registry row into the same
//! `ClassSignature` a user-declared class produces — so the parameter types and
//! names on the `nvs_types::ResolvedCall` the cursor is sitting on *are* the
//! row, already interned, and `nvs_types::TypeInterner::describe` is the one
//! home for spelling one of those. Reading `CoreTy` again here would be a
//! second spelling of the same fact, and `nvs meta --json`'s is the one that
//! already exists.
//!
//! **The type arm answers what the checker recorded, and a plain variable read
//! is not that.** A property access, a static or a hooked one, a subscript and
//! a read a dominating test narrowed each carry their type in
//! `nvs_types::ExprInfo`, so hovering one is a projection of the table
//! (`rule:ide/the-index-answers-the-cursor`). An ordinary `$total` carries no
//! entry at all — a local's type lives in a scope the checker drops rather than
//! on the read — so it answers nothing instead of being guessed at, and closing
//! that is a change to what the type phase keeps rather than an arm here. A
//! method's parameter answers the sentence of its `@param` line instead, read
//! off the `///` run wherever the parameter is written
//! ([`parameter_sentence`]).
//!
//! **A `tainted` or `secret` value answers the path its qualifier took**
//! ([`crate::taint`]). That path is on the innermost value under the cursor,
//! so it replaces an answer about a node around the value and is added under
//! an answer about the value itself.
//!
//! **A declaration with no run answers nothing**, rather than an empty popup.
//! `None` is what LSP has for "there is nothing to say here", and an editor
//! shows it as no popup at all; a `Hover` carrying an empty string is a box
//! that opens onto nothing every time a name is passed over.
//!
//! **A `@see` or `@example` line is a link.** The checker resolved each tag
//! and recorded what it named (`nvs_hir::doc_targets`), so a declaration's
//! card writes the tag's argument as a link to the `file:` URI of that
//! declaration or file, at the line of a heading an anchor named
//! ([`see_link`]). A tag the record does not hold stays as written. A cursor
//! on the tag's argument itself answers what it names ([`doc_tag_target`]):
//! a member's card, a class's card, or a file's path and the section under
//! its heading.
//!
//! **`textDocument/signatureHelp` is the same reading asked of the call rather
//! than of the name.** [`help_at`] walks outward to the call the cursor is
//! inside and renders its row through [`signature`] — the line hover already
//! shows above a `Core` member's card — so a registry row and a user class's
//! declared parameter list come out in one shape and a parameter list has no
//! second spelling. What it adds is which parameter the cursor is on, counted
//! off the argument spans the parser produced rather than off commas looked
//! for here, and each parameter's own sentence ([`parameter_sentences`]): a
//! `Core` card's `params`, or a declared method's `@param` lines. A call still
//! being written, whose `)` is not there yet, is found as well, and so is a
//! `new`'s constructor ([`call_written_at`]).
//!
//! **A user card has the `Core` card's layout.** [`markdown_in`] renders a
//! run's prose, then its `@param`s in signature order, its `@return` and its
//! `@throws` exactly as [`reference_card`] renders a registry row's
//! (`rule:tooling/doc-comment-tags-are-closed-and-checked`).
//!
//! **A string argument equal to a completion file's value shows that value.**
//! [`file_value`] reads the values completion offers at the same argument,
//! from the attachments that apply at the call
//! (`rule:ide/completion-files-offer-values-at-named-parameters`), and the one
//! whose `value` is the literal's text answers with its `title` and its
//! documentation, a relative link resolved against the completion file's
//! folder. A value that gives neither answers nothing here.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::path::Path;

use lsp_types::{
    Documentation, Hover, HoverContents, MarkupContent, MarkupKind, ParameterInformation,
    ParameterLabel, SignatureHelp, SignatureInformation,
};
use nvs_diagnostics::{BytePos, PositionEncoding, SourceId, Span};
use nvs_hir::autoload::SiteKind;
use nvs_hir::{QName, SymbolKind};
use nvs_stdlib::registry::{self, CoreMethod, MethodDoc};
use nvs_syntax::ast::{DocComment, DocTag, DocTagKind};
use nvs_syntax::{DOC_MARKER, IndexNode};
use nvs_types::deprecated::Member;
use nvs_types::{ExprInfo, ResolvedCall, TypeInterner};

use crate::card::{core_member_hover, core_type_hover, namespace_card};
use crate::completion_files::CompletionFiles;
use crate::definition::{
    DocNamed, MemberKind, Target, attribute_at, clause_at, import_at, site, target_in, target_of,
    type_member_at, type_name_at, written_class_name_at,
};
use crate::document::Analysed;
use crate::position::range_at;

/// What the name at `offset` in the entry document documents.
///
/// `None` when the cursor is inside no node, and when nothing it is inside was
/// documented or typed: no `///` run above the declaration its name reached, no
/// registry row behind it, and no type recorded for the node itself.
///
/// A route's grants read the data folder's `nvs.toml` where the document's
/// directory has none, as `nvs check` does.
#[must_use]
pub fn at(
    analysed: &Analysed,
    files: &CompletionFiles,
    offset: BytePos,
    encoding: PositionEncoding,
) -> Option<Hover> {
    let data = nvs_config::data::config_file();
    answer(analysed, files, offset, encoding, data.as_deref())
}

/// [`at`], with `data` as the data folder's `nvs.toml`. The `.lspt` suite
/// passes `None`, so a case reads the files it writes and none beside the
/// binary that runs it.
#[must_use]
pub fn answer(
    analysed: &Analysed,
    files: &CompletionFiles,
    offset: BytePos,
    encoding: PositionEncoding,
    data: Option<&std::path::Path>,
) -> Option<Hover> {
    let nodes: Vec<Span> = analysed
        .index
        .at(offset)
        .nodes()
        .iter()
        .map(|node| node.span)
        .collect();
    let answered = doc_tag_target(analysed, offset)
        .or_else(|| route(analysed, offset, data))
        .or_else(|| linked_route(analysed, offset))
        .or_else(|| autoload_prefix(analysed, offset))
        .or_else(|| crate::autoload_bag::hover(analysed, offset))
        .or_else(|| written_class_name(analysed, offset))
        .or_else(|| property_segment(analysed, offset))
        .or_else(|| path_argument(analysed, offset))
        .or_else(|| written_zone(analysed, offset))
        .or_else(|| settable_key(analysed, offset))
        .or_else(|| file_value(analysed, files, offset))
        .or_else(|| attribute_card(analysed, offset))
        .or_else(|| attribute_key(analysed, offset))
        .or_else(|| declared_field(analysed, offset))
        .or_else(|| name(analysed, type_member_at(analysed, offset)?, offset))
        .or_else(|| name(analysed, type_name_at(analysed, offset)?, offset))
        .or_else(|| answer_in(analysed, &nodes, offset))
        .or_else(|| name(analysed, clause_at(analysed, offset)?, offset))
        .or_else(|| name(analysed, attribute_at(analysed, offset)?, offset))
        .or_else(|| name(analysed, import_at(analysed, offset)?, offset))
        .or_else(|| parameter_sentence(analysed, offset));
    // A tainted or secret value's path (`crate::taint`): alone where it is on
    // a node inside the one answered, under that answer where it is on the
    // same node, and not at all where the answer is the narrower one.
    let (value, node) = match (answered, crate::taint::at(analysed, offset)) {
        (Some((value, node)), Some((path, span))) if span == node => {
            (format!("{}\n\n---\n\n{path}", value.trim_end()), node)
        }
        (Some((value, node)), Some((path, span))) => {
            if node.start <= span.start && span.end <= node.end {
                (path, span)
            } else {
                (value, node)
            }
        }
        (answered, path) => answered.or(path)?,
    };
    // A run of bare `///` markers is a run with nothing in it, and it takes the
    // same answer as no run at all rather than opening a popup on whitespace.
    if value.trim().is_empty() {
        return None;
    }
    Some(Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value,
        }),
        // The node the answer came from, so the editor underlines the
        // expression the reader is on. It is in the entry document, which is
        // the only file a cursor is ever in, and never in the file the run was
        // written in.
        range: Some(range_at(analysed.map.file(analysed.entry), node, encoding)),
    })
}

/// The most lines a file target's hover shows of the heading's section.
const SECTION_LINES: usize = 20;

/// What a doc comment tag's argument names, for a cursor on it, and the span
/// the cursor is on ([`crate::definition::doc_named_at`]).
///
/// A class answers its card and a member the hover it has where it is used.
/// A file answers its path and, when an anchor named a heading, the heading's
/// section up to the next heading, at most [`SECTION_LINES`] lines. The
/// section is read from disk when the hover is asked.
fn doc_tag_target(analysed: &Analysed, offset: BytePos) -> Option<(String, Span)> {
    let (span, named) = crate::definition::doc_named_at(analysed, offset)?;
    let value = match named {
        DocNamed::Class(class) => {
            let target = Target::Type(Cow::Borrowed(class));
            core(analysed, &target)
                .or_else(|| owned_enum(analysed, &target))
                .or_else(|| run(analysed, &target))
                .unwrap_or_else(|| format!("```nvs\n{class}\n```"))
        }
        DocNamed::Member { owner, name, kind } => member_card(analysed, owner, name, kind),
        DocNamed::File { path, heading } => file_card(path, heading),
    };
    Some((value, span))
}

/// The hover of one member a `@see` target names: a `Core` member's reference
/// card, or the `///` run above a program's member, under a line naming it.
fn member_card(analysed: &Analysed, owner: &QName, name: &str, kind: MemberKind) -> String {
    let spelled = match kind {
        MemberKind::Method => format!("{owner}::{name}()"),
        MemberKind::Property => format!("{owner}::${name}"),
        MemberKind::Constant | MemberKind::TypeAlias => format!("{owner}::{name}"),
    };
    let line = format!("```nvs\n{spelled}\n```");
    let card = crate::card::core_member(owner.as_str(), name).or_else(|| {
        let site = crate::definition::site_of(analysed, owner, Some((name, kind)))?;
        Some(markdown(
            analysed.map.file(site.span.file).text(),
            site.doc?,
        ))
    });
    match card {
        Some(card) if !card.trim().is_empty() => format!("{line}\n\n{card}"),
        _ => line,
    }
}

/// The hover of a file a `@see` or `@example` tag names: its path, and the
/// section under the heading at the 0-based line `heading`.
fn file_card(path: &Path, heading: Option<u32>) -> String {
    let shown = path.display().to_string();
    let shown = shown.strip_prefix(r"\\?\").unwrap_or(&shown);
    let mut out = format!("```text\n{shown}\n```");
    if let Some(line) = heading
        && let Ok(text) = std::fs::read_to_string(path)
    {
        let end = nvs_syntax::doc_target::heading_slugs(&text)
            .into_iter()
            .map(|(_, at)| at)
            .find(|&at| at > line)
            .map_or(usize::MAX, |at| at as usize);
        let section: Vec<&str> = text
            .lines()
            .enumerate()
            .skip(line as usize)
            .take_while(|(index, _)| *index < end)
            .take(SECTION_LINES)
            .map(|(_, text)| text)
            .collect();
        let section = section.join("\n");
        let section = section.trim_end();
        if !section.is_empty() {
            out.push_str("\n\n");
            out.push_str(section);
        }
    }
    out
}

/// The route argument of a link to another module, answered with the handler
/// and the route's path (`rule:routing/a-link-reaches-another-module`). The
/// path is the one the target file declares, without a mount prefix, because
/// the server picks the mount.
fn linked_route(analysed: &Analysed, offset: BytePos) -> Option<(String, Span)> {
    let (_, route, argument, handler) = crate::definition::linked_at(analysed, offset)?;
    let path = route
        .path
        .as_deref()
        .map_or_else(String::new, |path| format!("\n\nRoute path: `{path}`."));
    Some((
        format!(
            "```nvs\n{handler}\n```\n\nA route of another module.{path} The server adds the \
             prefix of the mount that serves it."
        ),
        argument,
    ))
}

/// A `#[Route]` attribute, or the name of a method one is on, answered with the
/// program's grants (`rule:ide/a-route-hover-shows-the-programs-grants`).
///
/// The attribute keeps its own card above the grants, so hovering it still
/// says what `#[Route]` is. A handler's name answers the grants alone, because
/// a declaration's own name answers nothing else. The grants are
/// [`crate::grants::of_program`]'s, read again for each hover.
fn route(
    analysed: &Analysed,
    offset: BytePos,
    data: Option<&std::path::Path>,
) -> Option<(String, Span)> {
    let path = analysed.map.file(analysed.entry).path()?;
    let program = analysed.program.as_deref().unwrap_or(path);
    if let Some((target, span)) = attribute_at(analysed, offset)
        && matches!(&target, Target::Type(name) if name.to_string() == nvs_types::derive::ROUTE)
    {
        let grants = crate::grants::of_program(program, path, data);
        let card =
            attribute_card(analysed, offset).or_else(|| name(analysed, (target, span), offset));
        let value = match card {
            Some((card, _)) => format!("{}\n\n---\n\n{grants}", card.trim_end()),
            None => grants,
        };
        return Some((value, span));
    }
    let (symbol, span) = crate::index::declared_at(analysed, offset)?;
    analysed
        .exprs
        .routes()
        .rows()
        .iter()
        .any(|row| row.handler == symbol)
        .then(|| (crate::grants::of_program(program, path, data), span))
}

/// The row of the call at `offset`, and which of its parameters the cursor is
/// on.
///
/// **The enclosing call, not the innermost name.** [`at`] stops at the first
/// node that names anything, because the nearest answer is the one a reader is
/// pointing at; this walk keeps going outward past every target that is not a
/// call, so a cursor on `$u->name` inside `take($u->name)` is still on `take`'s
/// first parameter.
///
/// One signature and never a list. A call site either resolved to exactly one
/// declaration or carries no `nvs_types::ResolvedCall` at all, so there is no
/// overload set to choose between and `active_signature` is always the one
/// entry — which is `rule:statements/nothing-gets-a-second-name`'s consequence
/// here rather than a simplification.
///
/// Inside the parentheses of `#[Name(`, where no call can be written, the
/// row is the attribute's declaration
/// ([`crate::attribute_decls::signature_help`]).
///
/// Inside the parentheses of `new Box(`, the row is the constructor's, written
/// `new Box(int $size)`.
#[must_use]
pub fn help_at(analysed: &Analysed, offset: BytePos) -> Option<SignatureHelp> {
    let Some((call, node, constructs)) = call_written_at(analysed, offset) else {
        return crate::attribute_decls::signature_help(analysed, offset)
            .or_else(|| crate::autoload_bag::signature_help(analysed, offset));
    };
    let (label, params) = if constructs {
        row(
            format!("new {}(", call.class),
            call,
            &analysed.interner,
            false,
        )
    } else {
        signature(call.class.as_str(), call, &analysed.interner)
    };
    let active = active_parameter(analysed, node, offset, call);
    let sentences = parameter_sentences(analysed, call);
    Some(SignatureHelp {
        signatures: vec![SignatureInformation {
            label,
            documentation: documentation(analysed, call),
            parameters: Some(
                params
                    .into_iter()
                    .enumerate()
                    .map(|(index, at)| ParameterInformation {
                        label: ParameterLabel::LabelOffsets(at),
                        documentation: call
                            .param_names
                            .get(index)
                            .and_then(|name| {
                                sentences.iter().find(|(documented, _)| documented == name)
                            })
                            .map(|(_, desc)| {
                                Documentation::MarkupContent(MarkupContent {
                                    kind: MarkupKind::Markdown,
                                    value: desc.clone(),
                                })
                            }),
                    })
                    .collect(),
            ),
            active_parameter: Some(active),
        }],
        active_signature: Some(0),
        active_parameter: Some(active),
    })
}

/// The call whose argument list the cursor at `offset` is writing, the node it
/// was recorded over, and whether that node is a `new`.
///
/// **An unclosed call is asked first.** The parser ends `Box::make(` at its
/// `(` when the next line cannot be an argument, such as `string $x = "a";`
/// or `return 1;`. Its node then ends at the cursor and does not contain it,
/// so the walk outward never meets it. A call whose text does not end in `)`,
/// with nothing but whitespace between its end and the cursor, is the one
/// being written. It is asked first, because a call that does contain the
/// cursor is outside it, such as `$list->map(fn($x) => Box::make(`.
///
/// Otherwise it is the innermost node the cursor is inside that records a
/// call. A `new` counts only from its `(` on, so a cursor on the class name
/// is still answered by the call around it.
fn call_written_at(
    analysed: &Analysed,
    offset: BytePos,
) -> Option<(&ResolvedCall, IndexNode, bool)> {
    let text = analysed.map.file(analysed.entry).text();
    let written = text.get(..offset as usize)?.trim_end();
    if let Some(last) = written.len().checked_sub(1)
        && let Ok(at) = BytePos::try_from(last)
        && let Some(found) =
            recorded_call(analysed, analysed.index.at(at).nodes(), offset, |node| {
                node.span.end <= offset
                    && text
                        .get(node.span.end as usize..offset as usize)
                        .is_some_and(|between| between.trim().is_empty())
                    && !text_of_span(analysed, node.span).trim_end().ends_with(')')
            })
    {
        return Some(found);
    }
    recorded_call(analysed, analysed.index.at(offset).nodes(), offset, |_| {
        true
    })
}

/// The innermost of `nodes` that records a call `accept` takes, as
/// [`call_written_at`] reads it.
fn recorded_call<'a>(
    analysed: &'a Analysed,
    nodes: &[IndexNode],
    offset: BytePos,
    accept: impl Fn(&IndexNode) -> bool,
) -> Option<(&'a ResolvedCall, IndexNode, bool)> {
    nodes.iter().find_map(|node| {
        let info = analysed.exprs.lookup(node.span)?;
        let (call, constructs) = match info {
            ExprInfo::New {
                ctor: Some(ctor), ..
            } => (&**ctor, true),
            _ => match target_of(info)? {
                Target::Method(call) => (call, false),
                _ => return None,
            },
        };
        if !accept(node) {
            return None;
        }
        if constructs {
            let children: Vec<Span> = analysed
                .index
                .children_of(*node)
                .into_iter()
                .map(|child| child.span)
                .collect();
            let open = crate::arguments::opens_at(analysed, node.span, &children)?;
            if offset <= open {
                return None;
            }
        }
        Some((call, *node, constructs))
    })
}

/// The entry document's text at `span`.
fn text_of_span(analysed: &Analysed, span: Span) -> &str {
    analysed
        .map
        .file(analysed.entry)
        .text()
        .get(span.range())
        .unwrap_or_default()
}

/// Each documented parameter of `call`'s declaration, without its `$`, and its
/// sentence: a `Core` member's card's `params`, or the `@param` lines of the
/// `///` run above a declared method. Signature help shows the active one's
/// sentence beside the row.
fn parameter_sentences(analysed: &Analysed, call: &ResolvedCall) -> Vec<(String, String)> {
    if let Some(member) = registry_row(call) {
        return member.doc.map_or_else(Vec::new, |doc| {
            doc.params
                .iter()
                .filter(|param| !param.desc.is_empty())
                .map(|param| (param.name.to_owned(), param.desc.to_owned()))
                .collect()
        });
    }
    let Some(declared) = site(analysed, &Target::Method(call)) else {
        return Vec::new();
    };
    declared.doc.map_or_else(Vec::new, |doc| {
        doc.params(analysed.map.file(declared.span.file).text(), &[])
    })
}

/// The sentence of the `@param` line that documents the method parameter the
/// cursor at `offset` is on, in the body, in the signature or on that line,
/// and the site the cursor is on.
fn parameter_sentence(analysed: &Analysed, offset: BytePos) -> Option<(String, Span)> {
    let local = crate::locals::at(analysed, offset)?;
    let (_, param, doc) = local.parameter?;
    let file = analysed.map.file(analysed.entry);
    let written = file.text().get(param.name.range())?;
    let name = written.strip_prefix('$').unwrap_or(written);
    let (_, sentence) = doc?
        .params(file.text(), &[])
        .into_iter()
        .find(|(documented, _)| documented == name)?;
    let site = local
        .sites
        .iter()
        .find(|site| site.start <= offset && offset <= site.end)?;
    Some((sentence, *site))
}

/// Which parameter of `call` the cursor at `offset` is on.
///
/// Counted from the arguments the call has already closed: an argument that
/// ends before the cursor is one the reader has finished writing, so how many
/// of them there are is the position being written now. A cursor at an
/// argument's last byte is still on that argument — `take($a)` with the caret
/// after `$a` is the first parameter and not the second — which is why the
/// comparison is strict.
///
/// **The arguments are spans the parser produced, not commas found here.** They
/// are the call node's own children after
/// [`crate::arguments::opens_at`]'s parenthesis, so a
/// comma inside a string literal or inside a nested call is inside one of those
/// spans and separates nothing. A variadic tail keeps the last parameter
/// highlighted however many arguments follow it, because that parameter is what
/// every one of them binds to.
fn active_parameter(
    analysed: &Analysed,
    node: IndexNode,
    offset: BytePos,
    call: &ResolvedCall,
) -> u32 {
    let children: Vec<Span> = analysed
        .index
        .children_of(node)
        .into_iter()
        .map(|child| child.span)
        .collect();
    let Some(open) = crate::arguments::opens_at(analysed, node.span, &children) else {
        return 0;
    };
    let closed = children
        .iter()
        .filter(|child| child.start >= open && child.end < offset)
        .count();
    let closed = if call.variadic {
        closed.min(call.param_tys.len().saturating_sub(1))
    } else {
        closed
    };
    u32::try_from(closed).unwrap_or(0)
}

/// What the call's own declaration documents, as the popup beside its row.
///
/// The two readings [`at`] already has, tried in its order: a `Core` member's
/// reference card, and otherwise the `///` run above the declaration the call
/// resolved to. A member that documents neither gets no popup rather than an
/// empty one, which is [`at`]'s answer to the same case.
fn documentation(analysed: &Analysed, call: &ResolvedCall) -> Option<Documentation> {
    let value = registry_row(call)
        .and_then(|member| {
            nvs_footprint::card(call.class.as_str());
            member.doc.map(|doc| reference_card(member, doc))
        })
        .or_else(|| run(analysed, &Target::Method(call)))?;
    let value = value.trim().to_owned();
    if value.is_empty() {
        return None;
    }
    Some(Documentation::MarkupContent(MarkupContent {
        kind: MarkupKind::Markdown,
        value,
    }))
}

/// The registry row `call` resolved to, and `None` for a call to anything a
/// program declared.
///
/// The registry is asked rather than the symbol table, and a name it does not
/// carry is not a `Core` member: `nvs_hir` resolves any `Core\…` without a
/// declaration, so a member of a not-yet-implemented class is a name the
/// checker refused rather than a row this can render.
fn registry_row(call: &ResolvedCall) -> Option<&'static CoreMethod> {
    let class = registry::class(call.class.as_str())?;
    class.members().find(|row| row.name == &*call.method)
}

/// The length of `text` in UTF-16 code units, which is what a parameter's label
/// offsets are counted in.
///
/// Not the encoding `rule:ide/positions-have-one-home` negotiated: that one
/// settles positions in a *document*, and an offset into a signature label is
/// an offset into a string this server has just built. LSP fixes those at
/// UTF-16 and there is nothing about them to negotiate.
pub(crate) fn utf16_len(text: &str) -> u32 {
    u32::try_from(text.chars().map(char::len_utf16).sum::<usize>()).unwrap_or(u32::MAX)
}

/// The `///` run above the **enum** an undocumented case belongs to, as
/// Markdown, and `None` for every other target.
///
/// A case is where `rule:enums/no-class-machinery` puts a name and the enum is
/// where a program documents what the names mean — "`Draft` is written but not
/// visible" is a sentence about a case that has nowhere else to live, since a
/// case is one word and a value. So a case carrying its own run answers with
/// it, and one carrying none answers with its enum's rather than with nothing.
/// A class constant takes no such fallback: its declaration is a place a `///`
/// can be written, and the class's card is about the class.
fn enclosing_run(analysed: &Analysed, target: &Target<'_>) -> Option<String> {
    let Target::Constant { class, .. } = target else {
        return None;
    };
    let symbol = analysed.module.symbols.get(class)?;
    if symbol.kind != SymbolKind::Enum {
        return None;
    }
    run(analysed, &Target::Type(Cow::Borrowed(class)))
}

/// The `///` run above the declaration `target` resolves to, as Markdown, with
/// its [`deprecation`] above it. A deprecated declaration with no run answers
/// with the deprecation alone.
fn run(analysed: &Analysed, target: &Target<'_>) -> Option<String> {
    let declared = site(analysed, target)?;
    let order: Vec<&str> = match target {
        Target::Method(call) => call.param_names.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    };
    let file = declared.span.file;
    let link = |tag: &DocTag| see_link(analysed, file, tag);
    let doc = declared
        .doc
        .map(|doc| markdown_linked(analysed.map.file(file).text(), doc, &order, &link));
    let parts: Vec<String> = deprecation(analysed, target)
        .into_iter()
        .chain(restriction(analysed, target))
        .chain(for_tests(analysed, target))
        .chain(doc)
        .collect();
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

/// The `file:` URL a `@see` or `@example` tag written in `file` links to, read
/// off the checker's record of what it resolved to
/// (`nvs_hir::doc_targets`): the declaration of a class or member, or the
/// file, at the line of the heading an anchor named. `None` for a tag the
/// record does not hold, which then stays as written.
fn see_link(analysed: &Analysed, file: SourceId, tag: &DocTag) -> Option<String> {
    let target = analysed
        .module
        .doc_targets
        .in_file(file)
        .iter()
        .find(|target| target.span == tag.argument)?;
    let named = crate::definition::doc_named_at_target(target);
    let declared = crate::definition::doc_declared(analysed, &named, PositionEncoding::Utf16)?;
    let uri = crate::document::uri_of(&declared.path)?;
    Some(format!(
        "{}#L{}",
        uri.as_str(),
        declared.range.start.line + 1
    ))
}

/// The `[[restrict]]` entries on the declaration `target` resolves to, as
/// Markdown: where it may be used, the note, and the file and line of each
/// entry (`rule:packaging/a-restriction-limits-where-a-declaration-is-used`).
/// `None` when no entry names it.
///
/// The text is the first note of the `E0664` a use outside those places gets,
/// so a hover and the error say the same thing. The file is named relative to
/// the program's directory where it is inside it.
fn restriction(analysed: &Analysed, target: &Target<'_>) -> Option<String> {
    if analysed.restrictions.is_empty() {
        return None;
    }
    let (class, member): (&QName, Option<&str>) = match target {
        Target::Type(class) => (class, None),
        Target::Method(call) => (&call.class, Some(&*call.method)),
        Target::Property { class, name } | Target::Constant { class, name } => (class, Some(name)),
        Target::TypeAlias { .. } => return None,
    };
    let entries = nvs_types::restrict::entries_on(&analysed.restrictions, class, member);
    if entries.is_empty() {
        return None;
    }
    let home = analysed
        .program
        .as_deref()
        .or_else(|| analysed.map.file(analysed.entry).path())
        .and_then(Path::parent);
    let parts: Vec<String> = entries
        .iter()
        .map(|entry| {
            format!(
                "**Restricted.** {}\n\n{}",
                nvs_types::restrict::allowed_text(entry),
                nvs_types::restrict::source_text(entry, analysed.restrictions.home().or(home),),
            )
        })
        .collect();
    Some(parts.join("\n\n"))
}

/// The line a hover on test code shows: a test-only class, interface or enum,
/// a member of one, or a method that is test code
/// (`rule:testing/a-test-only-declaration-is-test-code`). `None` for every
/// other declaration.
///
/// Cost: one or two set lookups per hover.
fn for_tests(analysed: &Analysed, target: &Target<'_>) -> Option<String> {
    let exprs = &analysed.exprs;
    let tests_only = match target {
        Target::Type(class) => exprs.is_test_only_type(class.as_str()),
        Target::Method(call) => {
            let owner = call.class.to_string();
            exprs.is_test_only_type(&owner)
                || exprs.is_test_code(&format!("{owner}::{}", call.method))
        }
        Target::Property { class, .. } | Target::Constant { class, .. } => {
            exprs.is_test_only_type(class.as_str())
        }
        Target::TypeAlias { .. } => false,
    };
    tests_only.then(|| "**Only for tests.** `nvs run` and `nvs build` leave it out.".to_owned())
}

/// What `#[Core\Deprecated]` wrote on the declaration `target` resolves to,
/// as Markdown: since when, the note, and the code to write instead
/// (`rule:attributes/a-deprecation-names-its-replacement-as-code`). `None`
/// when the declaration is not deprecated.
///
/// The replacement is the template as the declaration wrote it, with the
/// parameters' names in it. The text filled in at one use is that use's
/// `W1003`, so a hover on any use shows the same lines.
fn deprecation(analysed: &Analysed, target: &Target<'_>) -> Option<String> {
    let notice = |class: &QName, member: Member| analysed.deprecated.get(&(class.clone(), member));
    let notice = match target {
        Target::Type(class) => notice(class, Member::Type),
        Target::Method(call) => notice(&call.class, Member::Method(call.method.to_string())),
        Target::Property { class, name } => notice(class, Member::Property((*name).to_owned())),
        Target::Constant { class, name } => notice(class, Member::Const((*name).to_owned()))
            .or_else(|| notice(class, Member::Case((*name).to_owned()))),
        Target::TypeAlias { .. } => None,
    }?;
    let mut out = match &notice.since {
        Some(since) => format!("**Deprecated** since {since}."),
        None => "**Deprecated.**".to_owned(),
    };
    if let Some(note) = &notice.note {
        let _ = write!(out, " {note}");
    }
    if let Some(replace) = &notice.replace {
        let _ = write!(out, "\n\nWrite `{replace}` instead.");
    }
    if let Some(construct) = &notice.construct {
        let _ = write!(out, "\n\nWrite `{construct}` instead of `new`.");
    }
    Some(out)
}

/// The type one recorded expression was checked at, as the code block a client
/// renders — the answer for a node nothing documented.
///
/// The entries read are the ones that carry a type of their own. A node
/// carrying none answers nothing, and the walk above steps outward to the node
/// containing it, which is how a cursor inside an argument still reaches the
/// call around it when the argument itself was recorded as nothing.
///
/// A `readonly` property read a dominating test narrowed shows the narrowed
/// type, which is the type the checker held the read to (`rule:types/narrowing`).
fn declared(analysed: &Analysed, info: &ExprInfo) -> Option<String> {
    let ty = match info {
        ExprInfo::Property { ty, narrowed, .. } => narrowed.unwrap_or(*ty),
        ExprInfo::StaticProperty { ty, .. } | ExprInfo::HookedProperty { ty, .. } => *ty,
        ExprInfo::Index { elem_ty, .. } => *elem_ty,
        ExprInfo::NarrowedRead { to } => *to,
        _ => return None,
    };
    Some(format!("```nvs\n{}\n```", analysed.interner.describe(ty)))
}

/// The nearest of `nodes` — innermost first — that documents or types
/// anything, and the span to underline.
///
/// The one walk [`at`] makes over the nodes, the index's own path, which
/// reaches inside an attribute's payload as it reaches inside a body.
fn answer_in(analysed: &Analysed, nodes: &[Span], offset: BytePos) -> Option<(String, Span)> {
    let text = analysed.map.file(analysed.entry).text();
    // The cursor is on the receiver's own name when the innermost span is a
    // bare name and not the access resolved around it.
    let innermost = nodes.first().copied();
    nodes.iter().find_map(|node| {
        let info = analysed.exprs.lookup(*node)?;
        let receiver = innermost.is_some_and(|inner| {
            inner != *node
                && text
                    .get(inner.range())
                    .is_some_and(|written| written.bytes().all(is_name_byte))
        });
        let value = target_in(analysed, info)
            .and_then(|target| {
                written(analysed, &target, *node, offset, receiver)
                    .or_else(|| core(analysed, &target))
                    .or_else(|| extension(analysed, &target))
                    .or_else(|| added(analysed, &target))
                    .or_else(|| owned_enum(analysed, &target))
                    .or_else(|| run(analysed, &target))
                    .or_else(|| enclosing_run(analysed, &target))
            })
            .or_else(|| declared(analysed, info))?;
        Some((value, *node))
    })
}

/// Whether `byte` is one a qualified name is written with.
fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'\\'
}

/// What the class a written class name names documents, on the terms of
/// a cursor on the class's name, and the literal's span.
///
/// The class is [`crate::definition::written_class_name_at`]'s, and the answer is
/// the one hovering the name gives: a `///` run, and nothing for a class with
/// none.
fn written_class_name(analysed: &Analysed, offset: BytePos) -> Option<(String, Span)> {
    let (target, span) = written_class_name_at(analysed, offset)?;
    Some((run(analysed, &target)?, span))
}

/// The property one segment of a key or path literal names, for a cursor on
/// that segment, and the segment's span: the property as its class declares
/// it, then its `///` run. The segment is
/// [`crate::definition::property_segment_at`]'s. A `@key` or `@value` step
/// shows its type and one sentence that names the array it reads.
fn property_segment(analysed: &Analysed, offset: BytePos) -> Option<(String, Span)> {
    let found = crate::definition::property_segment_at(analysed, offset)?;
    let Target::Property { class, name } = &found.target else {
        return None;
    };
    if let Some(step) = found.step {
        let array = if step.after_property {
            format!("`${name}`")
        } else {
            format!("`{}`", analysed.interner.describe(step.array))
        };
        let (ty, sentence) = if step.key {
            (
                "int|string".to_owned(),
                format!("The key of an element of {array}."),
            )
        } else {
            (
                analysed.interner.describe(found.ty),
                format!("An element of {array}."),
            )
        };
        return Some((format!("```nvs\n{ty}\n```\n\n{sentence}"), found.span));
    }
    let ty = format!(
        "```nvs\nclass {class} {{ public {} ${name} }}\n```",
        analysed.interner.describe(found.ty)
    );
    let value = match run(analysed, &found.target) {
        Some(doc) => format!("{ty}\n\n{doc}"),
        None => ty,
    };
    Some((value, found.span))
}

/// The absolute path an argument at a path parameter names, and whether a
/// file or a directory is there, for a cursor inside the literal, and the
/// literal's span.
///
/// The path is [`crate::arguments::target`]'s: the checker's join for a
/// written relative path, and the text itself for an absolute one. A relative
/// literal the checker did not resolve answers nothing here, and the walk
/// over the nodes answers instead.
fn path_argument(analysed: &Analysed, offset: BytePos) -> Option<(String, Span)> {
    let argument = crate::arguments::at(analysed, offset)
        .filter(|argument| argument.text == registry::ParamText::Path)?;
    let target = crate::arguments::target(analysed, &argument)?;
    let there = match std::fs::metadata(&target) {
        Ok(metadata) if metadata.is_dir() => "This directory exists.",
        Ok(_) => "This file exists.",
        Err(_) => "Nothing exists at this path.",
    };
    Some((
        format!("```text\n{}\n```\n\n{there}", target.display()),
        argument.span,
    ))
}

/// The zone a string literal names, and that literal's span, for a cursor
/// inside it: its id and the offset from UTC it has now.
///
/// The checker records each written zone it accepted
/// ([`nvs_types::ExprTypeTable::written_zone`]): a literal at a `Zone`
/// parameter under its own span, and `Zone::of('…')` under the call's, which
/// is the node that holds the literal. Text that names no zone has no record,
/// and no hover. The offset is read at the time of the request.
fn written_zone(analysed: &Analysed, offset: BytePos) -> Option<(String, Span)> {
    let path = analysed.index.at(offset);
    let [string, rest @ ..] = path.nodes() else {
        return None;
    };
    if string.kind != "Str" || !(string.span.start < offset && offset < string.span.end) {
        return None;
    }
    let id = analysed.exprs.written_zone(string.span).or_else(|| {
        rest.first()
            .filter(|holder| holder.kind == "StaticCall")
            .and_then(|holder| analysed.exprs.written_zone(holder.span))
    })?;
    let now = nvs_stdlib::time::zone_offset_text_now(id)?;
    Some((
        format!("The time zone `{id}`. Its offset from UTC is now `{now}`."),
        string.span,
    ))
}

/// How a request may change the key a string literal names, and that literal's
/// span, for a cursor inside the first argument of `Core\Config::set` or
/// `restore`. The key is looked up in `nvs_config::settable::SETTABLE`, so a
/// bare limit name such as `memory` is its `[limits]` key. A key the list does
/// not have gets no hover: the compiler already reports it.
fn settable_key(analysed: &Analysed, offset: BytePos) -> Option<(String, Span)> {
    let named = crate::arguments::named_at(analysed, offset)?;
    if !named.settable {
        return None;
    }
    let text =
        nvs_syntax::string_lit::cook_string_literal(analysed.map.file(analysed.entry), named.span);
    let row = nvs_config::settable::row(&text)?;
    Some((
        crate::completion_files::settable_sentence(row.key, row.how),
        named.span,
    ))
}

/// The `title` and documentation of the completion file's value whose `value`
/// is the text of the string argument the cursor at `offset` is inside, and the
/// literal's span. The values are the ones completion offers at that argument.
fn file_value(
    analysed: &Analysed,
    files: &CompletionFiles,
    offset: BytePos,
) -> Option<(String, Span)> {
    let named = crate::arguments::named_at(analysed, offset)?;
    let text =
        nvs_syntax::string_lit::cook_string_literal(analysed.map.file(analysed.entry), named.span);
    let value = files
        .values_at(&named.class, &named.method, &named.parameter, &named.others)
        .into_iter()
        .find(|value| value.value == text)?;
    let parts: Vec<String> = [value.title.clone(), value.markdown()]
        .into_iter()
        .flatten()
        .collect();
    (!parts.is_empty()).then(|| (parts.join("\n\n"), named.span))
}

/// The namespace an `autoload` prefix maps and the directories a name under it
/// is looked for in, for a cursor inside the prefix's literal, and that
/// literal's span.
///
/// Both are read off the declaration's `nvs_hir::autoload::Site`, which
/// resolves them with the functions the autoload map is built with
/// (`rule:programs/autoload`). So a `{..}` segment shows the directory name it
/// is replaced by, and a root that does not exist is listed and says so. A
/// cursor on the `{..}` segment itself is told what that segment is first.
fn autoload_prefix(analysed: &Analysed, offset: BytePos) -> Option<(String, Span)> {
    let (site, literal, written) = analysed
        .autoloads
        .iter()
        .find_map(|site| match &site.kind {
            SiteKind::Prefix {
                prefix, literal, ..
            } if literal.start < offset && offset < literal.end => Some((site, *literal, prefix)),
            _ => None,
        })?;
    let namespace = site.namespace()?;
    let mut value = String::new();
    // The written prefix and the namespace have one segment each, in order, so
    // the segment the cursor is on is found by counting separators.
    let before = analysed
        .map
        .file(analysed.entry)
        .text()
        .get(literal.start as usize + 1..offset as usize)?;
    let segment = before.matches('\\').count();
    if let (Some(braced), Some(name)) = (written.split('\\').nth(segment), namespace.get(segment))
        && braced.starts_with('{')
    {
        let _ = writeln!(
            value,
            "`{braced}` is `{name}`, the name of the directory it reaches.\n"
        );
    }
    let _ = writeln!(value, "```nvs\nnamespace {}\n```\n", namespace.join("\\"));
    value.push_str("A name in this namespace is looked for in these directories, in this order:\n");
    for root in site.roots() {
        let _ = write!(value, "\n- `{}`", root.shown);
        if !root.exists {
            value.push_str(" (does not exist)");
        }
    }
    Some((value, literal))
}

/// The card of the attribute declaration the attribute name or retrieval
/// argument under the cursor names: the declaration with its sites and keys,
/// its doc, and its owner (`crate::attribute_decls::Declared::card`). A
/// program's declaration and a `Core` one answer the same way.
fn attribute_card(analysed: &Analysed, offset: BytePos) -> Option<(String, Span)> {
    let (target, span) = attribute_at(analysed, offset)?;
    let Target::Type(name) = target else {
        return None;
    };
    let declared = crate::attribute_decls::named(analysed, &name)?;
    Some((declared.card(), span))
}

/// The doc of the key under the cursor in an attribute's payload or in a
/// `{…}` at a shape type: the key's declaration as a code block, then its
/// `///` run.
///
/// A key is no node, so it is read off the text: a name directly in the
/// attribute's parentheses or the object's braces, followed by its `:`. An
/// object's keys are those of the shape its position declares
/// ([`crate::completion::object_shape`]).
fn attribute_key(analysed: &Analysed, offset: BytePos) -> Option<(String, Span)> {
    let path = analysed.index.at(offset);
    let [attribute, outer @ ..] = path.nodes() else {
        return None;
    };
    let opener = match attribute.kind {
        "Attribute" => '(',
        "AnonObject" => '{',
        _ => return None,
    };
    let text = analysed.map.file(analysed.entry).text();
    let is_name = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
    let at = offset as usize;
    let start = text[..at].trim_end_matches(is_name).len();
    let end = at + text[at..].len() - text[at..].trim_start_matches(is_name).len();
    let word = text.get(start..end).filter(|word| !word.is_empty())?;
    if !text[end..].trim_start().starts_with(':') || text[end..].trim_start().starts_with("::") {
        return None;
    }
    let before = text.get(attribute.span.start as usize..start)?.trim_end();
    if !(before.ends_with(opener) || before.ends_with(',')) {
        return None;
    }
    let key = if opener == '{' {
        object_key(analysed, *attribute, outer, word)?
    } else {
        let declared = crate::attribute_decls::of_attribute(analysed, attribute.span)?;
        declared.keys().into_iter().find(|key| key.name == word)?
    };
    let span = Span::new(
        attribute.span.file,
        BytePos::try_from(start).ok()?,
        BytePos::try_from(end).ok()?,
    );
    Some((key_card(key), span))
}

/// The card of a field under the cursor in the body of an `attribute`
/// declaration: the field as a code block, then its `///` run, as a key that
/// names it in a payload shows.
fn declared_field(analysed: &Analysed, offset: BytePos) -> Option<(String, Span)> {
    let field = crate::attribute_decls::declared_fields(analysed, analysed.entry)
        .into_iter()
        .find(|field| field.span.start <= offset && offset <= field.span.end)?;
    let key = crate::attribute_decls::named(analysed, field.attribute)?
        .keys()
        .into_iter()
        .find(|key| key.name == field.name)?;
    Some((key_card(key), field.span))
}

/// A key's card: its declaration as a code block, then its doc.
fn key_card(key: crate::attribute_decls::Key) -> String {
    let optional = if key.required { "" } else { "?" };
    let mut card = format!("```nvs\n{}{optional}: {}\n```", key.name, key.ty);
    if let Some(doc) = key.doc {
        card.push_str("\n\n");
        card.push_str(doc.trim_end());
    }
    card
}

/// The field `word` of the shape the `{…}` `object` declares, as the key a
/// card shows: its name, its type, whether it is required, and its doc.
fn object_key(
    analysed: &Analysed,
    object: IndexNode,
    outer: &[IndexNode],
    word: &str,
) -> Option<crate::attribute_decls::Key> {
    let interner = &analysed.interner;
    let shape = crate::completion::object_shape(analysed, object, outer)?;
    let shape = crate::completion::without_null(interner, shape)?;
    let nvs_types::Ty::Shape(fields) = interner.get(shape) else {
        return None;
    };
    let field = fields.iter().find(|field| field.name == word)?;
    Some(crate::attribute_decls::Key {
        name: field.name.clone(),
        ty: interner.describe(field.ty),
        required: field.required,
        doc: crate::completion::shape_field_doc(analysed, shape, word),
    })
}

/// The card of the class, interface, enum or attribute a name written outside
/// any expression resolved to, and that name's span.
///
/// A name is no node of the index, so each is asked off the record that holds
/// what it resolved to: a written type ([`type_name_at`]) before the walk over
/// the nodes, because the walk would answer the call or the cast around it; a
/// clause ([`clause_at`]), an attribute ([`attribute_at`]) and a `use` line
/// ([`import_at`]) after it. A `Core` class answers its card, a declared one
/// the `///` run above it, and a namespace segment in front of the last the
/// namespace's card.
fn name(
    analysed: &Analysed,
    (target, span): (Target<'_>, Span),
    offset: BytePos,
) -> Option<(String, Span)> {
    let value = written(analysed, &target, span, offset, false)
        .or_else(|| core(analysed, &target))
        .or_else(|| owned_enum(analysed, &target))
        .or_else(|| run(analysed, &target))?;
    Some((value, span))
}

/// An enum a class or interface body declares, as a line naming it with its
/// owner and then its `///` run, and `None` for every other target.
///
/// The owner is part of the enum's name (`rule:enums/class-scoped-enum`), and
/// a bare `Status` inside the class does not show it, so the line does.
fn owned_enum(analysed: &Analysed, target: &Target<'_>) -> Option<String> {
    let Target::Type(class) = target else {
        return None;
    };
    class.as_member()?;
    let line = format!("```nvs\nenum {class}\n```");
    Some(match run(analysed, target) {
        Some(doc) => format!("{line}\n\n{doc}"),
        None => line,
    })
}

/// The answer for a cursor on the **written** name inside `node` rather than
/// on what the node resolved to: the namespace's card for a segment in front
/// of the last — `Core\Http` in `Core\Http\Method::Get` — and, with `receiver`
/// set, the class's own card for the class half of a member access, which is
/// what a cursor on `Str` in `Core\Str::length` is pointing at. `None` leaves
/// the node to the arms that read what it resolved to.
///
/// The written segments are aligned to the tail of the resolved name, because
/// a program writes the short spelling under a `use` and the checker recorded
/// the whole one: `Http\Method` under `use Core\Http;` is the last two
/// segments of `Core\Http\Method`. A spelling that is not a tail — an aliased
/// import — answers nothing here rather than a namespace it never named.
fn written(
    analysed: &Analysed,
    target: &Target<'_>,
    node: Span,
    offset: BytePos,
    receiver: bool,
) -> Option<String> {
    let class = class_of(target);
    let text = analysed.map.file(analysed.entry).text();
    let (name, start) = name_around(text, node, offset)?;
    let written = name.split('\\').count();
    let resolved = class.segment_count();
    if written > resolved {
        return None;
    }
    let skip = resolved - written;
    let segment = name
        .get(..usize::try_from(offset - start).ok()?)
        .map_or(0, |before| before.matches('\\').count());
    if segment + 1 < written {
        let prefix: Vec<&str> = class.segments().take(skip + segment + 1).collect();
        return namespace_card(&prefix.join("\\"));
    }
    if !receiver {
        return None;
    }
    core_type_hover(class.as_str()).or_else(|| run(analysed, &Target::Type(Cow::Borrowed(class))))
}

/// The class a target is on: the declaring class of a member, or the type
/// itself.
///
/// Borrowed from the target and not from the analysis behind it, because a
/// [`Target::Type`] may own its name (`crate::definition::type_name_at`).
fn class_of<'t>(target: &'t Target<'_>) -> &'t QName {
    match target {
        Target::Type(class) => class.as_ref(),
        Target::Property { class, .. }
        | Target::Constant { class, .. }
        | Target::TypeAlias { class, .. } => class,
        Target::Method(call) => &call.class,
    }
}

/// The run of name characters around `offset` inside `node` — a qualified
/// name, a member name, a keyword — and where it starts. `None` for a cursor
/// on anything else: an operator, a string, whitespace.
fn name_around(text: &str, node: Span, offset: BytePos) -> Option<(&str, BytePos)> {
    let inside = text.get(node.range())?;
    let bytes = inside.as_bytes();
    let at = usize::try_from(offset.checked_sub(node.start)?).ok()?;
    let is_name = |index: usize| bytes.get(index).is_some_and(|byte| is_name_byte(*byte));
    let mut start = at;
    while start > 0 && is_name(start - 1) {
        start -= 1;
    }
    let mut end = at;
    while is_name(end) {
        end += 1;
    }
    if start == end {
        return None;
    }
    let name = inside.get(start..end)?;
    Some((name, node.start + u32::try_from(start).ok()?))
}

/// A `Core` target's card, or `None` for every other target: a member's row
/// and reference card, a class's, enum's or attribute's card
/// ([`core_type_hover`]), a constant's sentence or a case's line
/// ([`core_member_hover`]).
///
/// The row is [`signature`]'s, which is also what signature help shows for a
/// method a program declared: one renderer, so the two answers cannot come to
/// disagree about how a parameter list is spelled.
fn core(analysed: &Analysed, target: &Target<'_>) -> Option<String> {
    let call = match target {
        Target::Method(call) => call,
        Target::Type(class) => {
            return core_type_hover(class.as_str()).or_else(|| revocable(class, None));
        }
        Target::Constant { class, name } => return core_member_hover(class.as_str(), name),
        Target::Property { class, name } => return core_property(class.as_str(), name),
        Target::TypeAlias { .. } => return None,
    };
    if let Some(card) = revocable(&call.class, Some(&call.method)) {
        let line = signature(call.class.as_str(), call, &analysed.interner).0;
        return Some(format!("```nvs\n{line}\n```{card}"));
    }
    let member = registry_row(call)?;
    nvs_footprint::card(call.class.as_str());
    let mut value = format!(
        "```nvs\n{}\n```",
        signature(call.class.as_str(), call, &analysed.interner).0
    );
    if let Some(doc) = member.doc {
        value.push_str(&reference_card(member, doc));
    }
    Some(value)
}

/// A property a `Core` class declares for a program to read, such as
/// `Core\Program\FoundClass`'s `name`: the property as its class declares it,
/// read-only, then its card. `None` for a class outside the registry and for
/// a name its `properties` list does not have.
fn core_property(class: &str, name: &str) -> Option<String> {
    let name = name.trim_start_matches('$');
    let property = registry::class(class)?
        .properties
        .iter()
        .find(|property| property.name == name)?;
    let mut value = format!(
        "```nvs\nclass {class} {{ public readonly {} ${name} }}\n```",
        property.ty.spelled()
    );
    if !property.desc.is_empty() {
        value.push_str("\n\n");
        value.push_str(property.desc);
    }
    Some(value)
}

/// The card of the compiler's `Revocable` interface (`member` is `None`) or of
/// its `revoke` or `isRevoked`, under two newlines, and `None` for every other
/// class or member.
///
/// `Revocable` is declared by the compiler and has no registry row, so its
/// cards are `nvs_types::iter_lib::revocable_card`'s. A method's declaration
/// line is [`signature`]'s and is written by the caller.
fn revocable(class: &QName, member: Option<&str>) -> Option<String> {
    if class.as_str() != nvs_hir::interfaces::REVOCABLE {
        return None;
    }
    let card = nvs_types::iter_lib::revocable_card(member)?;
    Some(match member {
        None => format!("```nvs\ninterface Revocable\n```\n\n{card}"),
        Some(_) => format!("\n\n{card}"),
    })
}

/// A member an `extend` block adds, named with the block that adds it
/// (`rule:classes/an-extend-block-adds-members-to-a-type`): a method's
/// signature on the extended type, one sentence naming the block and the
/// type, then the member's own `///` run and deprecation. `None` for a target
/// on anything but a block.
fn added(analysed: &Analysed, target: &Target<'_>) -> Option<String> {
    let block = class_of(target);
    let symbol = analysed.module.symbols.get(block)?;
    if symbol.kind != SymbolKind::Extend {
        return None;
    }
    let extended = analysed.module.graph.block_target(block)?;
    let (line, what) = match target {
        Target::Method(call) => (
            Some(signature(&extended.to_string(), call, &analysed.interner).0),
            "method",
        ),
        Target::Property { .. } => (None, "property"),
        Target::Constant { .. } => (None, "constant"),
        Target::Type(_) | Target::TypeAlias { .. } => return None,
    };
    let mut value = line.map_or_else(String::new, |line| format!("```nvs\n{line}\n```\n\n"));
    let _ = write!(value, "`{block}` adds this {what} to `{extended}`.");
    if let Some(run) = run(analysed, target) {
        let _ = write!(value, "\n\n{run}");
    }
    Some(value)
}

/// An extension member's signature and help text, read from its class's
/// manifest, or `None` for a target on any other class. An extension class has
/// no declaration and no registry row, so the manifest is all there is to show
/// (`rule:packaging/extension-calls-are-statically-typed`).
fn extension(analysed: &Analysed, target: &Target<'_>) -> Option<String> {
    let manifest = analysed.extension(&class_of(target).to_string())?;
    let class = &manifest.class;
    let (line, help) = match target {
        Target::Method(call) => {
            let method = manifest
                .methods
                .iter()
                .find(|method| method.name.eq_ignore_ascii_case(&call.method))?;
            let (params, returns) = crate::completion::extension_parts(method);
            (
                format!("{class}::{}{params}: {returns}", method.name),
                method.help.as_deref(),
            )
        }
        Target::Constant { name, .. } => {
            let constant = manifest
                .consts
                .iter()
                .find(|constant| constant.name == **name)?;
            (format!("{class}::{}: {}", constant.name, constant.ty), None)
        }
        Target::Type(_) => (format!("class {class}"), None),
        Target::Property { .. } | Target::TypeAlias { .. } => return None,
    };
    let mut value = format!("```nvs\n{line}\n```");
    if let Some(help) = help {
        value.push_str("\n\n");
        value.push_str(help);
    }
    Some(value)
}

/// One row as a program reads it — `Core\Str::length(string $s): uint` — and
/// where in it each parameter sits.
///
/// Spelled with `::` whether the member is static or an instance one, because
/// what this line answers is *which* member the cursor is on and a `Core`
/// member is reachable exactly one way (`rule:core-api/shape-rules` R20): the
/// class that declares it is the name a reader looks it up under, and no
/// receiver is in hand to write the other spelling with.
///
/// A default is not written. The checker records an omitted parameter's value
/// as a `nvs_types::ConstArg` for `nvs-ir` to materialize, and rendering one
/// would be a second spelling of `nvs meta --json`'s — what a caller may leave
/// out is the card's sentence about it, which is right below this line.
///
/// **The offsets leave with the row rather than being searched for in it.**
/// [`help_at`] hands each one to a client as the span to highlight, and a
/// parameter located by looking its own text up again would land on the wrong
/// one the first time `(string $search, string $s)` was declared.
fn signature(class: &str, call: &ResolvedCall, interner: &TypeInterner) -> (String, Vec<[u32; 2]>) {
    row(format!("{class}::{}(", call.method), call, interner, true)
}

/// [`signature`]'s row after `head`, which writes everything up to the `(`.
/// A constructor's row leaves out the return type, because `new` returns the
/// class it names.
fn row(
    head: String,
    call: &ResolvedCall,
    interner: &TypeInterner,
    returns: bool,
) -> (String, Vec<[u32; 2]>) {
    let last = call.param_tys.len().saturating_sub(1);
    let mut row = head;
    let mut params = Vec::with_capacity(call.param_tys.len());
    for (index, ty) in call.param_tys.iter().enumerate() {
        if index > 0 {
            row.push_str(", ");
        }
        let name = call.param_names.get(index).map_or("", String::as_str);
        let ty = interner.describe(*ty);
        let start = utf16_len(&row);
        if call.inout.get(index).copied().unwrap_or(false) {
            row.push_str("inout ");
        }
        if call.covariant.get(index).copied().unwrap_or(false) {
            row.push_str("covariant ");
        }
        // The variadic tail keeps the element type the row wrote, which is
        // what `ResolvedCall::param_tys` carries in that slot.
        if call.variadic && index == last {
            row.push_str(&format!("{ty} ...${name}"));
        } else {
            row.push_str(&format!("{ty} ${name}"));
        }
        params.push([start, utf16_len(&row)]);
    }
    row.push(')');
    if returns {
        row.push_str(&format!(": {}", interner.describe(call.return_ty)));
    }
    (row, params)
}

/// The card under the signature line: what the member does, its parameters,
/// what it answers with, and what it throws — every section that was written,
/// and nothing for one that was not.
///
/// The `$` sigil is on a positional parameter and not on an option, because
/// `MethodDoc::params` runs the positional entries first and then one per
/// option of a trailing bag, and an option is written as a key rather than as
/// an argument.
pub(crate) fn reference_card(member: &CoreMethod, doc: &MethodDoc) -> String {
    let mut out = String::new();
    if !doc.short.is_empty() {
        out.push_str("\n\n");
        out.push_str(doc.short);
    }
    if !doc.params.is_empty() {
        out.push_str("\n\n**Parameters**\n");
        let positional = member.positional().len();
        for (index, param) in doc.params.iter().enumerate() {
            let sigil = if index < positional { "$" } else { "" };
            out.push_str(&format!("\n- `{sigil}{}` — {}", param.name, param.desc));
            for key in param.shape {
                out.push_str(&format!(
                    "\n  - `{}` (`{}`) — {}",
                    key.key, key.ty, key.desc
                ));
            }
        }
    }
    if !doc.ret.is_empty() {
        out.push_str(&format!("\n\n**Returns** {}", doc.ret));
    }
    if !doc.errors.is_empty() {
        out.push_str("\n\n**Throws**\n");
        for error in doc.errors {
            out.push_str(&format!("\n- `{}` — {}", error.error, error.desc));
        }
    }
    out
}

/// One run as the Markdown a client renders, its `@param`s in the order they
/// were written. [`markdown_in`] is the same with the signature's order.
pub(crate) fn markdown(text: &str, doc: &DocComment) -> String {
    markdown_in(text, doc, &[])
}

/// One run as the Markdown a client renders: its prose, then its parameters,
/// return value and errors in [`reference_card`]'s layout, so a user card and
/// a `Core` card look the same. `order` is the parameters' names in signature
/// order, and a card lists its `@param`s in that order.
///
/// The lines are spans into `text` and carry their markers, which is
/// `nvs_syntax::ast::DocComment`'s decision: the source is the text, and the
/// consumer is what decides where the prose starts. A `@see` or `@example`
/// line stays in the prose, as written, and a `/// TODO:` line is left out.
pub(crate) fn markdown_in(text: &str, doc: &DocComment, order: &[&str]) -> String {
    markdown_linked(text, doc, order, &|_| None)
}

/// [`markdown_in`], with the argument of each `@see` and `@example` line
/// written as a Markdown link to the URL `link` gives for its tag. A tag
/// `link` gives no URL for stays as written.
pub(crate) fn markdown_linked(
    text: &str,
    doc: &DocComment,
    order: &[&str],
    link: &dyn Fn(&DocTag) -> Option<String>,
) -> String {
    let mut out = doc
        .lines
        .iter()
        .filter(|line| {
            !doc.is_todo(**line)
                && doc
                    .tag_of_line(**line)
                    .is_none_or(|tag| !tag.kind.has_text())
        })
        .map(|line| {
            let written = text.get(line.range()).unwrap_or_default();
            let linked = doc
                .tag_of_line(*line)
                .filter(|tag| matches!(tag.kind, DocTagKind::See | DocTagKind::Example))
                .and_then(|tag| linked_line(text, *line, tag, link(tag)?));
            match linked {
                Some(linked) => prose(&linked).to_owned(),
                None => prose(written).to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut card = String::new();
    let params = doc.params(text, order);
    if !params.is_empty() {
        card.push_str("\n\n**Parameters**\n");
        for (name, desc) in &params {
            card.push_str(&format!("\n- `${name}` — {}", in_item(desc)));
        }
    }
    if let Some(ret) = doc.returns(text) {
        card.push_str(&format!("\n\n**Returns** {ret}"));
    }
    let errors = doc.throws(text);
    if !errors.is_empty() {
        card.push_str("\n\n**Throws**\n");
        for (error, desc) in &errors {
            card.push_str(&format!("\n- `{error}` — {}", in_item(desc)));
        }
    }
    // The prose loses its trailing blank lines only where a section follows, so
    // a run with no `@param`, `@return` or `@throws` renders as it always did.
    if !card.is_empty() {
        out.truncate(out.trim_end().len());
        out.push_str(&card);
    }
    out
}

/// One `@see` or `@example` line of `text` with its argument written as a
/// Markdown link to `url`, its name in backticks. `None` where the argument is
/// not inside the line.
fn linked_line(text: &str, line: Span, tag: &DocTag, url: String) -> Option<String> {
    if tag.argument.start < line.start || tag.argument.end > line.end {
        return None;
    }
    let before = text.get(line.start as usize..tag.argument.start as usize)?;
    let argument = text.get(tag.argument.range())?;
    let after = text.get(tag.argument.end as usize..line.end as usize)?;
    if argument.is_empty() {
        return None;
    }
    Some(format!("{before}[`{argument}`]({url}){after}"))
}

/// A tag's text as the body of a list item: every line after the first is
/// indented under the item, so a `- ` line in it is a nested list.
fn in_item(desc: &str) -> String {
    desc.replace('\n', "\n  ")
}

/// One line with its marker off, and the one space after it that a writer
/// leaves and does not mean.
///
/// Exactly one space and never a trim: indentation is Markdown's own syntax, so
/// eating the rest would turn the indented example a doc comment is often
/// mostly made of into a paragraph. The *trailing* whitespace does go, which
/// costs the two-space hard break — a line ending a `.lspt` expectation in
/// invisible spaces is one nobody can maintain, and a blank line is the break
/// that survives being read.
fn prose(line: &str) -> &str {
    let body = line.strip_prefix(DOC_MARKER).unwrap_or(line);
    body.strip_prefix(' ').unwrap_or(body).trim_end()
}
