//! What the editor says inside an `autoload(...)` call: hover on a key of its
//! options bag and on a path with a `*`, the keys completion offers inside
//! the bag, and signature help over the whole call (`rule:programs/autoload`).
//!
//! **Every sentence comes from one table**,
//! [`nvs_types::autoload_features::FEATURE_DOCS`], with
//! [`nvs_types::autoload_features::PATH_DOC`], `PREFIX_DOC` and
//! `ROUTE_PATH_DOC` beside it, and the placeholders of a `routePath`
//! template from `PLACEHOLDER_DOCS` and `TRANSFORM_DOCS`. Nothing here writes
//! a word about what a key does.
//!
//! **The call is read off its text, not its tree.** The bag is a declaration,
//! not an expression, so its keys are spans on
//! [`nvs_syntax::ast::AutoloadDecl`] and no nodes of the index. While the
//! developer types a key, the line does not parse, and the statement is an
//! `Error` node with the same text. So [`call_at`] takes the statement node
//! of either kind whose text starts with `autoload(`, and [`scan`] walks its
//! text once: brackets, strings and every `key:` written directly in the bag.
//!
//! **A prefix literal keeps its own answer.** Its namespace and roots are
//! `crate::hover::autoload_prefix`'s, which is asked first. Here, a path with
//! a `*` lists the folders it matches, from
//! [`nvs_hir::autoload::Site::matched`], the function the map is built with.
//!
//! **Inside a `routePath` string**, [`placeholder_at`] offers each
//! placeholder after a `{`, and each transform after a placeholder's `:`.
//! The words come from `nvs_hir::route_path`'s lists, the ones the template
//! parser reads, so completion offers exactly what compiles.
//!
//! What it spends: one pass over the text of one statement per request, in
//! the editor only, and for a glob's hover one directory listing.

use std::sync::Arc;

use lsp_types::{
    Documentation, MarkupContent, MarkupKind, ParameterInformation, ParameterLabel, SignatureHelp,
    SignatureInformation,
};
use nvs_diagnostics::{BytePos, Span};
use nvs_hir::autoload::{Feature, SiteKind};
use nvs_types::autoload_features::{
    FEATURE_DOCS, FEATURE_VALUE, FeatureDoc, PATH_DOC, PLACEHOLDER_DOCS, PREFIX_DOC,
    ROUTE_PATH_DOC, TRANSFORM_DOCS, doc_of_key,
};

use crate::completion_files::Value;
use crate::document::Analysed;

/// The `autoload(...)` statement the cursor is in: where its text starts in
/// the entry document, and the text.
struct Call<'t> {
    start: BytePos,
    text: &'t str,
}

/// The `autoload` statement around `offset`, parsed or not.
fn call_at(analysed: &Analysed, offset: BytePos) -> Option<Call<'_>> {
    let path = analysed.index.at(offset);
    let source = analysed.map.file(analysed.entry).text();
    path.nodes().iter().find_map(|node| {
        if !matches!(node.kind, "AutoloadDecl" | "Error") {
            return None;
        }
        let text = source.get(node.span.range())?;
        let rest = text.strip_prefix("autoload")?;
        rest.trim_start().starts_with('(').then_some(Call {
            start: node.span.start,
            text,
        })
    })
}

/// What one pass over a call's text found.
#[derive(Default)]
struct Scan {
    /// Each key written directly in the bag, as its byte range in the text.
    keys: Vec<(usize, usize)>,
    /// The brackets open at the cursor, outermost first, and whether the
    /// cursor is inside a string.
    at_cursor: Option<(Vec<u8>, bool)>,
    /// How many top-level commas of the call are before the cursor.
    argument: usize,
}

const fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Walks `text` from `autoload` to the `)` that closes the call, noting the
/// state at byte `cursor`. A string is skipped whole, with `\` skipping the
/// byte after it.
fn scan(text: &str, cursor: usize) -> Scan {
    let bytes = text.as_bytes();
    let mut out = Scan::default();
    let mut stack: Vec<u8> = Vec::new();
    let mut quote: Option<u8> = None;
    let mut opened = false;
    let mut at = 0;
    while at < bytes.len() {
        if out.at_cursor.is_none() && at >= cursor {
            out.at_cursor = Some((stack.clone(), quote.is_some()));
        }
        let byte = bytes[at];
        if let Some(open) = quote {
            if byte == b'\\' {
                at += 2;
                continue;
            }
            if byte == open {
                quote = None;
            }
            at += 1;
            continue;
        }
        match byte {
            b'\'' | b'"' => quote = Some(byte),
            b'(' | b'[' | b'{' => {
                stack.push(byte);
                opened = true;
            }
            b')' | b']' | b'}' => {
                stack.pop();
                if opened && stack.is_empty() {
                    break;
                }
            }
            b',' if stack == b"(" && at < cursor => out.argument += 1,
            _ if is_name_byte(byte) && stack == b"({" => {
                let start = at;
                while at < bytes.len() && is_name_byte(bytes[at]) {
                    at += 1;
                }
                let mut after = at;
                while after < bytes.len() && bytes[after].is_ascii_whitespace() {
                    after += 1;
                }
                if bytes.get(after) == Some(&b':') {
                    out.keys.push((start, at));
                }
                continue;
            }
            _ => {}
        }
        at += 1;
    }
    if out.at_cursor.is_none() {
        out.at_cursor = Some((stack, quote.is_some()));
    }
    out
}

/// Whether the cursor is in the bag, outside every string.
fn in_bag(scan: &Scan) -> bool {
    matches!(&scan.at_cursor, Some((stack, false)) if stack == b"({")
}

/// The text of the key whose range contains `cursor`, with its range.
fn key_under<'t>(call: &Call<'t>, scan: &Scan, cursor: usize) -> Option<(&'t str, usize, usize)> {
    scan.keys
        .iter()
        .find(|(start, end)| *start <= cursor && cursor <= *end)
        .and_then(|(start, end)| Some((call.text.get(*start..*end)?, *start, *end)))
}

fn markdown(value: String) -> Documentation {
    Documentation::MarkupContent(MarkupContent {
        kind: MarkupKind::Markdown,
        value,
    })
}

/// A feature's card: the key as it is written, what it adds, what it needs.
fn feature_card(doc: &FeatureDoc) -> String {
    format!(
        "```nvs\n{}: {FEATURE_VALUE}\n```\n\n{}",
        doc.key(),
        doc.text()
    )
}

/// Hover on a key of the bag, or on a path with a `*`.
pub(crate) fn hover(analysed: &Analysed, offset: BytePos) -> Option<(String, Span)> {
    let call = call_at(analysed, offset)?;
    let cursor = usize::try_from(offset - call.start).ok()?;
    let scanned = scan(call.text, cursor);
    if in_bag(&scanned)
        && let Some((name, start, end)) = key_under(&call, &scanned, cursor)
    {
        let value = match name {
            "prefix" => format!("```nvs\nprefix: string\n```\n\n{PREFIX_DOC}"),
            "routePath" => format!("```nvs\nroutePath: string\n```\n\n{ROUTE_PATH_DOC}"),
            _ => feature_card(doc_of_key(name)?),
        };
        let span = Span {
            file: analysed.entry,
            start: call.start + BytePos::try_from(start).ok()?,
            end: call.start + BytePos::try_from(end).ok()?,
        };
        return Some((value, span));
    }
    glob(analysed, offset)
}

/// The folders a path with a `*` matches, for a cursor inside its literal.
fn glob(analysed: &Analysed, offset: BytePos) -> Option<(String, Span)> {
    let (site, literal) = analysed
        .autoloads
        .iter()
        .find_map(|site| match &site.kind {
            SiteKind::Discover { literal, .. }
                if literal.file == analysed.entry
                    && literal.start < offset
                    && offset < literal.end =>
            {
                Some((site, *literal))
            }
            _ => None,
        })?;
    let matched = site.matched();
    let mut value = String::from(PATH_DOC);
    if matched.is_empty() {
        value.push_str("\n\nThis path matches no folder.");
    } else {
        value.push_str("\n\nThis path matches these folders:\n");
        for (namespace, folder) in matched {
            value.push_str(&format!("\n- `{namespace}` in `{folder}`"));
        }
    }
    Some((value, literal))
}

/// One key completion offers in the bag: its name, the text it writes, the
/// type of its value and its text.
pub(crate) struct Offered {
    pub(crate) key: &'static str,
    pub(crate) insert: String,
    pub(crate) detail: &'static str,
    pub(crate) doc: Documentation,
}

/// The keys not yet written in the bag, for a cursor where a key's name is
/// written, with how many bytes of the name are already written. `prefix`
/// and `routePath` come first, then each feature in the rule's order.
pub(crate) fn keys_at(analysed: &Analysed, offset: BytePos) -> Option<(usize, Vec<Offered>)> {
    let call = call_at(analysed, offset)?;
    let cursor = usize::try_from(offset - call.start).ok()?;
    let scanned = scan(call.text, cursor);
    if !in_bag(&scanned) {
        return None;
    }
    let before = call.text.get(..cursor)?.as_bytes();
    let written = before
        .iter()
        .rev()
        .take_while(|byte| is_name_byte(**byte))
        .count();
    let rest = &before[..before.len() - written];
    let opener = rest.iter().rev().find(|byte| !byte.is_ascii_whitespace());
    if !matches!(opener, Some(b'{' | b',')) {
        return None;
    }
    let taken: Vec<&str> = scanned
        .keys
        .iter()
        .filter(|(start, end)| !(*start <= cursor && cursor <= *end))
        .filter_map(|(start, end)| call.text.get(*start..*end))
        .collect();
    let mut offered = Vec::new();
    if !taken.contains(&"prefix") {
        offered.push(Offered {
            key: "prefix",
            insert: "prefix: ".to_owned(),
            detail: "string",
            doc: markdown(PREFIX_DOC.to_owned()),
        });
    }
    if !taken.contains(&"routePath") {
        offered.push(Offered {
            key: "routePath",
            insert: "routePath: ".to_owned(),
            detail: "string",
            doc: markdown(ROUTE_PATH_DOC.to_owned()),
        });
    }
    for doc in FEATURE_DOCS {
        if taken.contains(&doc.key()) {
            continue;
        }
        offered.push(Offered {
            key: doc.key(),
            insert: format!("{}: {FEATURE_VALUE}", doc.key()),
            detail: FEATURE_VALUE,
            doc: markdown(doc.text()),
        });
    }
    Some((written, offered))
}

/// Signature help inside the parentheses of an `autoload` call: the path,
/// `prefix`, `routePath` and every feature, each with its text. The active one is the
/// path in the first argument, and in the bag the key the cursor is on, or
/// none.
pub(crate) fn signature_help(analysed: &Analysed, offset: BytePos) -> Option<SignatureHelp> {
    let call = call_at(analysed, offset)?;
    let cursor = usize::try_from(offset - call.start).ok()?;
    let open = call.text.find('(')?;
    if cursor <= open {
        return None;
    }
    let scanned = scan(call.text, cursor);
    let (stack, _) = scanned.at_cursor.as_ref()?;
    if stack.is_empty() {
        return None;
    }
    let mut label = String::from("autoload(");
    let mut parameters = vec![parameter(
        &mut label,
        "path: string|array<string>",
        PATH_DOC.to_owned(),
    )];
    label.push_str(", {");
    parameters.push(parameter(
        &mut label,
        "prefix?: string",
        PREFIX_DOC.to_owned(),
    ));
    label.push_str(", ");
    parameters.push(parameter(
        &mut label,
        "routePath?: string",
        ROUTE_PATH_DOC.to_owned(),
    ));
    for doc in FEATURE_DOCS {
        label.push_str(", ");
        let written = format!("{}?: {FEATURE_VALUE}", doc.key());
        parameters.push(parameter(&mut label, &written, doc.text()));
    }
    label.push_str("})");
    let active = if scanned.argument == 0 {
        0
    } else {
        key_under(&call, &scanned, cursor)
            .and_then(|(name, ..)| match name {
                "prefix" => Some(1),
                "routePath" => Some(2),
                _ => Feature::from_key(name).map(|feature| feature as usize + 3),
            })
            .unwrap_or(parameters.len())
    };
    let active = u32::try_from(active).unwrap_or(u32::MAX);
    Some(SignatureHelp {
        signatures: vec![SignatureInformation {
            label,
            documentation: None,
            parameters: Some(parameters),
            active_parameter: Some(active),
        }],
        active_signature: Some(0),
        active_parameter: Some(active),
    })
}

/// The placeholder the cursor at `offset` is writing inside the `routePath`
/// literal `literal`, and what may be written there.
///
/// The hole runs from the `{` before the cursor to the end of the name after
/// it. Each value is a placeholder alone or a placeholder, `:` and a
/// transform, split on `:`, so a `:` asks for the transforms. `params` takes
/// no transform. `None` where no `{` is open before the cursor, or where the
/// text after it is not a name.
pub(crate) fn placeholder_at(
    analysed: &Analysed,
    literal: Span,
    offset: BytePos,
) -> Option<(Span, Vec<Arc<Value>>)> {
    let text = analysed.map.file(analysed.entry).text();
    let start = literal.start as usize + 1;
    let cursor = offset as usize;
    let before = text.get(start..cursor)?;
    let open = start + before.rfind('{')?;
    let in_hole = |c: char| c.is_ascii_alphanumeric() || c == ':';
    if !text.get(open + 1..cursor)?.chars().all(in_hole) {
        return None;
    }
    let after = text.get(cursor..literal.end as usize).unwrap_or_default();
    let end = cursor + after.find(|c: char| !in_hole(c)).unwrap_or(after.len());
    let hole = Span {
        file: literal.file,
        start: BytePos::try_from(open).ok()?,
        end: BytePos::try_from(end).ok()?,
    };
    let value = |written: String, doc: &str| {
        let mut value = Value::member(written);
        value.documentation = Some(doc.to_owned());
        value.separator = Some(':');
        Arc::new(value)
    };
    let mut values = Vec::new();
    for placeholder in PLACEHOLDER_DOCS {
        values.push(value(placeholder.word.to_owned(), placeholder.writes));
        if placeholder.word == "params" {
            continue;
        }
        for transform in TRANSFORM_DOCS {
            let written = format!("{}:{}", placeholder.word, transform.word);
            values.push(value(written, transform.writes));
        }
    }
    Some((hole, values))
}

/// Writes `written` at the end of `label`, as the parameter it labels.
fn parameter(label: &mut String, written: &str, doc: String) -> ParameterInformation {
    let start = crate::hover::utf16_len(label);
    label.push_str(written);
    ParameterInformation {
        label: ParameterLabel::LabelOffsets([start, crate::hover::utf16_len(label)]),
        documentation: Some(markdown(doc)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The scan finds each key of the bag, and none in a string or in the
    /// list of paths.
    #[test]
    fn the_scan_finds_the_keys_of_the_bag_only() {
        let text = "autoload(['a:b', 'c'], { prefix: 'x: y', code: true, routes : true })";
        let scanned = scan(text, 0);
        let keys: Vec<&str> = scanned
            .keys
            .iter()
            .map(|(start, end)| &text[*start..*end])
            .collect();
        assert_eq!(keys, ["prefix", "code", "routes"]);
    }
}
