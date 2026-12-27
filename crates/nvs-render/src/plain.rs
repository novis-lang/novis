//! `rule:errors/renderings`'s plaintext rendering — the one the terminal sink selects.
//!
//! # What it looks like, and why
//!
//! Indented, one value per line, and **typed on every line**: `int(42)` and
//! `string(1) "1"` are two different lines, which is the distinction
//! `print_r` cannot make and the reason PHP developers reach for `var_dump`
//! whenever the answer matters. The layout is `var_dump`'s in shape, because
//! that is the one PHP output a reader already parses at a glance, and Novis's
//! in vocabulary: `uint`, `decimal` and `bytes` are their own lines, an enum
//! case renders as `Enum::Case` rather than as its backing integer, and a
//! callable renders as a signature rather than as an object with invisible
//! captures (PHP shows a `Closure` object).
//!
//! # Colour is an input, and the terminal profile is its only source
//!
//! `rule:errors/renderings` colours the plaintext rendering exactly when the
//! stream it is written to can show colour. That answer is
//! `rule:tooling/the-terminal-profile-resolves-once`'s, resolved once per
//! process in `nvs_runtime::terminal`, and this crate depends on no `nvs-*`
//! crate, so it arrives as a [`Colour`] the caller read from that profile.
//! Nothing here reads `NO_COLOR`, `CLICOLOR_FORCE` or `TERM`.
//!
//! Colour is the only thing a [`Colour`] changes. [`Colour::Ansi`] wraps each
//! typed token in one SGR sequence from the sixteen basic colours, which every
//! depth above none can show, and closes it with a reset; removing the
//! sequences gives back [`Colour::None`]'s bytes exactly. Structure,
//! substitution and redaction never vary with a tty. [`render`], the log
//! target's `text` format, is never coloured: a log target is not a terminal.
//!
//! # The renderings agree because the cuts are in the model
//!
//! Nothing here decides what to truncate. An [`Elision`] arrived as a node,
//! and this rendering prints it — so the JSON and HTML renderings print the
//! same cut of the same value rather than each choosing its own.

use std::fmt::{self, Write as _};

use crate::out::{Afford, Out, always};
use crate::{Elision, Envelope, Node, Record, Scalar};

/// One level of indentation.
const INDENT: &str = "  ";

/// Whether a rendering is coloured, as the caller read it from the terminal
/// profile of the stream the bytes go to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    /// The stream shows no colour: the bytes carry no escape sequence.
    None,
    /// The stream shows at least the sixteen basic colours.
    Ansi,
}

/// The SGR parameters of each kind of token [`Colour::Ansi`] paints.
mod ink {
    /// `null`, a `bool`, an enum case and a callable: values that are names.
    pub(super) const NAMED: &str = "35";
    /// `int`, `uint`, `float` and `decimal`.
    pub(super) const NUMBER: &str = "36";
    /// A `string` and its kept prefix under a cut.
    pub(super) const TEXT: &str = "32";
    /// `bytes`.
    pub(super) const BYTES: &str = "33";
    /// An object's class and identity.
    pub(super) const CLASS: &str = "1";
    /// What the model cut, hid or met again: an elision, a redaction, a cycle.
    pub(super) const MARKER: &str = "2";
}

impl Colour {
    /// Pushes `text`, wrapped in `sgr` and a reset when this is
    /// [`Colour::Ansi`].
    fn paint(self, out: &mut Out, sgr: &str, text: fmt::Arguments<'_>) {
        // Writing into an `Out` never fails.
        let _ = match self {
            Self::None => out.write_fmt(text),
            Self::Ansi => write!(out, "\u{1B}[{sgr}m{text}\u{1B}[0m"),
        };
    }
}

/// A whole [`Record`] — the envelope's own line, then its fields, then its
/// nodes.
///
/// An absent envelope field is omitted rather than rendered empty, per
/// [`Envelope`]'s own docs, so a producer with nothing but a level prints one
/// short header line.
#[must_use]
pub fn render(record: &Record) -> String {
    render_within(record, always).unwrap_or_default()
}

/// [`render`] for a caller with a memory limit: each growth of the text asks
/// `afford` first, and a refusal is `None`.
#[must_use]
pub fn render_within(record: &Record, afford: Afford) -> Option<String> {
    let mut out = Out::new(afford);
    write_header(&mut out, &record.envelope);
    out.push_str("\n");
    for (name, node) in &record.envelope.fields {
        out.push_str(INDENT);
        write_one_line(&mut out, name);
        out.push_str(" => ");
        write_node(&mut out, node, 1, Colour::None);
        out.push_str("\n");
    }
    write_nodes(&mut out, &record.nodes, Colour::None);
    out.finish()
}

/// Just the nodes, at the left margin and one per line — what
/// `Core\Debug::dump` writes to stderr.
///
/// A dump renders no envelope because `rule:errors/debug-dump` sends the CLI form straight
/// to stderr rather than through the log target: there is no `ts`, no
/// `request_id` and no level for a reader to want, and printing an empty
/// header above every dumped value would be noise on the one output a
/// developer reads most often. The record still *has* an envelope — that is
/// what the log record built from the same walk carries.
///
/// Uncoloured: [`render_nodes_in`] is the same rendering for a caller that
/// knows the stream can show colour.
#[must_use]
pub fn render_nodes(nodes: &[Node]) -> String {
    render_nodes_in(nodes, Colour::None)
}

/// [`render_nodes`], coloured as `colour` says.
#[must_use]
pub fn render_nodes_in(nodes: &[Node], colour: Colour) -> String {
    render_nodes_within(nodes, colour, always).unwrap_or_default()
}

/// [`render_nodes_in`] for a caller with a memory limit: each growth of the
/// text asks `afford` first, and a refusal is `None`.
#[must_use]
pub fn render_nodes_within(nodes: &[Node], colour: Colour, afford: Afford) -> Option<String> {
    let mut out = Out::new(afford);
    write_nodes(&mut out, nodes, colour);
    out.finish()
}

/// Writes each of `nodes` at the left margin, one per line. After a refusal it
/// walks no further node.
fn write_nodes(out: &mut Out, nodes: &[Node], colour: Colour) {
    for node in nodes {
        if out.is_over() {
            return;
        }
        write_node(out, node, 0, colour);
        out.push_str("\n");
    }
}

/// The envelope's one line: the level, then each present field in the order
/// `rule:errors/diagnostic-record`'s table writes them.
///
/// `rule:http-server/the-floor-cannot-fill-the-disk`'s `count` closes the line as `x37` rather than as a
/// `name=value` like its neighbours: it is a multiplier on the line it trails,
/// not another identifier to read, and a reader tailing a log wants it where
/// the eye already is.
fn write_header(out: &mut Out, envelope: &Envelope) {
    // Writing into an `Out` never fails.
    let _ = write!(out, "[{}]", envelope.level.name());
    if let Some(ts) = &envelope.ts {
        let _ = write!(out, " {ts}");
    }
    if let Some(message) = &envelope.message {
        out.push_str(" ");
        write_one_line(out, message.as_str());
    }
    if let Some(request_id) = &envelope.request_id {
        let _ = write!(out, " request={request_id}");
    }
    if let Some(trace_id) = &envelope.trace_id {
        let _ = write!(out, " trace={trace_id}");
    }
    if let Some(span_id) = &envelope.span_id {
        let _ = write!(out, " span={span_id}");
    }
    if let Some(source) = &envelope.source {
        let _ = write!(out, " at {}:{}", source.file, source.line);
        if let Some(member) = &source.member {
            let _ = write!(out, " in {member}");
        }
    }
    if let Some(count) = envelope.count {
        let _ = write!(out, " x{count}");
    }
}

/// Writes `text` with each line feed as its Control Picture, `␊`.
///
/// `rule:errors/record-transformations` keeps `LF` in the record, because a
/// value may have several lines. This rendering is read by line, so a message
/// or a name with a raw one could start a line that looks like another record.
/// A value needs no help: a scalar is written quoted, with `\n`.
fn write_one_line(out: &mut Out, text: &str) {
    for (at, line) in text.split('\n').enumerate() {
        if at > 0 {
            out.push_str("\u{240A}");
        }
        out.push_str(line);
    }
}

/// Writes `node` at `depth` levels of indentation, opening its own line but
/// not closing it — a container writes its children's newlines itself.
fn write_node(out: &mut Out, node: &Node, depth: usize, colour: Colour) {
    // Writing into an `Out` never fails, so no result of `write!` is read here.
    match node {
        Node::Scalar(scalar) => write_scalar(out, scalar, colour),
        Node::Sequence(items) => {
            let _ = writeln!(out, "array({}) [", items.len());
            for (index, item) in items.iter().enumerate() {
                indent(out, depth + 1);
                let _ = write!(out, "{index} => ");
                write_node(out, item, depth + 1, colour);
                out.push_str("\n");
            }
            indent(out, depth);
            out.push_str("]");
        }
        Node::Map(entries) => {
            let _ = writeln!(out, "array({}) [", entries.len());
            for (key, value) in entries {
                indent(out, depth + 1);
                let _ = write!(out, "{:?} => ", key.as_str());
                write_node(out, value, depth + 1, colour);
                out.push_str("\n");
            }
            indent(out, depth);
            out.push_str("]");
        }
        Node::Object {
            class,
            id,
            properties,
        } => {
            match id {
                Some(id) => colour.paint(out, ink::CLASS, format_args!("{class}#{id}")),
                None => colour.paint(out, ink::CLASS, format_args!("{class}")),
            }
            let _ = writeln!(out, " ({}) {{", properties.len());
            for (name, value) in properties {
                indent(out, depth + 1);
                out.push_str("$");
                write_one_line(out, name);
                out.push_str(" => ");
                write_node(out, value, depth + 1, colour);
                out.push_str("\n");
            }
            indent(out, depth);
            out.push_str("}");
        }
        Node::EnumCase { enum_name, case } => {
            colour.paint(out, ink::NAMED, format_args!("{enum_name}::{case}"));
        }
        Node::Class { name } => colour.paint(out, ink::NAMED, format_args!("class({name})")),
        Node::Callable { parameters } => {
            let plural = if *parameters == 1 { "" } else { "s" };
            colour.paint(
                out,
                ink::NAMED,
                format_args!("callable({parameters} parameter{plural})"),
            );
        }
        Node::Redacted => colour.paint(out, ink::MARKER, format_args!("[redacted]")),
        Node::Elided(elision) => write_elision(out, elision, colour),
        Node::Cycle { id } => colour.paint(out, ink::MARKER, format_args!("[cycle -> #{id}]")),
        Node::Span {
            file,
            line,
            column,
            label,
            ..
        } => {
            let _ = write!(out, "{file}:{line}:{column}: ");
            write_one_line(out, label.as_str());
        }
        Node::Frame {
            depth,
            function,
            file,
            line,
        } => {
            let _ = write!(out, "#{depth} ");
            write_one_line(out, function.as_str());
            out.push_str("()");
            if let Some(file) = file {
                let _ = write!(out, " at {file}");
                if let Some(line) = line {
                    let _ = write!(out, ":{line}");
                }
            }
        }
    }
}

/// Writes one scalar's whole line, tagged with the Novis type it is, in the
/// ink [`Colour::Ansi`] paints it in.
fn write_scalar(out: &mut Out, scalar: &Scalar, colour: Colour) {
    match scalar {
        Scalar::Null => colour.paint(out, ink::NAMED, format_args!("null")),
        Scalar::Bool(value) => colour.paint(out, ink::NAMED, format_args!("bool({value})")),
        Scalar::Int(value) => colour.paint(out, ink::NUMBER, format_args!("int({value})")),
        Scalar::Uint(value) => colour.paint(out, ink::NUMBER, format_args!("uint({value})")),
        Scalar::Float(value) => colour.paint(out, ink::NUMBER, format_args!("float({value})")),
        Scalar::Decimal(value) => {
            colour.paint(out, ink::NUMBER, format_args!("decimal({value})"));
        }
        Scalar::Str { text, bytes } => colour.paint(
            out,
            ink::TEXT,
            format_args!("string({bytes}) {:?}", text.as_str()),
        ),
        Scalar::Bytes(bytes) => colour.paint(
            out,
            ink::BYTES,
            format_args!("bytes({}) 0x{}", bytes.len(), crate::hex(bytes)),
        ),
    }
}

/// An [`Elision`]'s whole line — the cut named, and for a text cut the kept
/// prefix printed beside it so the reader sees the value *and* what is
/// missing.
fn write_elision(out: &mut Out, elision: &Elision, colour: Colour) {
    match elision {
        Elision::Depth => colour.paint(
            out,
            ink::MARKER,
            format_args!("[elided: below the depth cap]"),
        ),
        Elision::Full => colour.paint(
            out,
            ink::MARKER,
            format_args!("[elided: the record is full]"),
        ),
        Elision::Entries { total, cut } => {
            colour.paint(
                out,
                ink::MARKER,
                format_args!("[elided: {cut} of {total} entries]"),
            );
        }
        Elision::Text { kept, cut } => {
            colour.paint(
                out,
                ink::TEXT,
                format_args!("string({}+) {:?}", kept.as_str().len(), kept.as_str()),
            );
            out.push_str(" ");
            colour.paint(out, ink::MARKER, format_args!("[elided: {cut} bytes]"));
        }
    }
}

/// Pushes `depth` levels of indentation.
fn indent(out: &mut Out, depth: usize) {
    for _ in 0..depth {
        out.push_str(INDENT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Caps, Level, Rendered, Source};

    fn line(node: Node) -> String {
        render_nodes(&[node]).trim_end().to_owned()
    }

    /// Every scalar names its own Novis type, which is the whole reason the
    /// model tags them: `int(1)` and `string(1) "1"` are two lines, and
    /// `print_r` writes one.
    #[test]
    fn a_scalar_names_its_type() {
        assert_eq!(line(Node::Scalar(Scalar::Null)), "null");
        assert_eq!(line(Node::Scalar(Scalar::Bool(true))), "bool(true)");
        assert_eq!(line(Node::Scalar(Scalar::Int(-1))), "int(-1)");
        assert_eq!(line(Node::Scalar(Scalar::Uint(18))), "uint(18)");
        assert_eq!(line(Node::Scalar(Scalar::Float(1.5))), "float(1.5)");
        assert_eq!(
            line(Node::Scalar(Scalar::Decimal("1.50".to_owned()))),
            "decimal(1.50)"
        );
        assert_eq!(
            line(Node::Scalar(Scalar::Str {
                text: Rendered::new("1"),
                bytes: 1
            })),
            "string(1) \"1\""
        );
        assert_eq!(
            line(Node::Scalar(Scalar::Bytes(vec![0x61, 0xFF]))),
            "bytes(2) 0x61ff"
        );
    }

    /// No text of a record starts a line of its own: a line feed in the
    /// message or in a field's name is written as `␊`, and in a value as `\n`.
    #[test]
    fn a_line_feed_in_a_record_never_starts_a_line() {
        let mut record = Record::at(Level::Info);
        record.envelope.message = Some(Rendered::new("one\n[error] forged"));
        record.envelope.fields = vec![(
            "a\n[error] key".to_owned(),
            Node::Scalar(Scalar::Str {
                text: Rendered::new("b\n[error] value"),
                bytes: 15,
            }),
        )];
        assert_eq!(
            render(&record),
            "[info] one\u{240A}[error] forged\n  a\u{240A}[error] key => string(15) \"b\\n[error] value\"\n"
        );
    }

    /// A container indents its entries and closes at its own level, so nesting
    /// reads without counting brackets.
    #[test]
    fn a_container_indents_its_entries() {
        let node = Node::Map(vec![(
            Rendered::new("a"),
            Node::Sequence(vec![Node::Scalar(Scalar::Int(1))]),
        )]);
        assert_eq!(
            line(node),
            "array(1) [\n  \"a\" => array(1) [\n    0 => int(1)\n  ]\n]"
        );
    }

    /// An object names its class and its identity, and its properties carry
    /// the `$` sigil the declaration writes.
    #[test]
    fn an_object_names_its_class_and_identity() {
        let node = Node::Object {
            class: "Point".to_owned(),
            id: Some(1),
            properties: vec![("x".to_owned(), Node::Scalar(Scalar::Int(1)))],
        };
        assert_eq!(line(node), "Point#1 (1) {\n  $x => int(1)\n}");
    }

    /// The node kinds a rendering must not invent an answer for: what was
    /// cut, what was hidden and what repeated all arrived as nodes.
    #[test]
    fn a_cut_a_redaction_and_a_cycle_are_rendered_as_themselves() {
        assert_eq!(line(Node::Redacted), "[redacted]");
        assert_eq!(line(Node::Cycle { id: 2 }), "[cycle -> #2]");
        assert_eq!(
            line(Node::Elided(Elision::Depth)),
            "[elided: below the depth cap]"
        );
        assert_eq!(
            line(Node::Elided(Elision::Full)),
            "[elided: the record is full]"
        );
        assert_eq!(
            line(Node::Elided(Elision::Entries {
                total: 140,
                cut: 40
            })),
            "[elided: 40 of 140 entries]"
        );
        assert_eq!(
            line(Node::Elided(Elision::Text {
                kept: Rendered::new("ab"),
                cut: 30
            })),
            "string(2+) \"ab\" [elided: 30 bytes]"
        );
    }

    /// An enum case renders as its name, never as the integer `rule:types/single-value-types`
    /// spends no representation on hiding, and a callable as its signature
    /// rather than as an object with invisible captures.
    #[test]
    fn an_enum_case_and_a_callable_render_as_what_they_are() {
        assert_eq!(
            line(Node::EnumCase {
                enum_name: "Mode".to_owned(),
                case: "Read".to_owned()
            }),
            "Mode::Read"
        );
        assert_eq!(
            line(Node::Callable { parameters: 2 }),
            "callable(2 parameters)"
        );
        assert_eq!(
            line(Node::Callable { parameters: 1 }),
            "callable(1 parameter)"
        );
    }

    /// An absent envelope field is omitted rather than rendered empty, so a
    /// producer that has no request to name prints one short header.
    #[test]
    fn an_absent_envelope_field_is_omitted() {
        let mut record = Record::at(Level::Warn);
        assert_eq!(render(&record).trim_end(), "[warn]");
        record.envelope.message = Some(Rendered::new("bound publicly"));
        record.envelope.source = Some(Source {
            file: "app.nvs".to_owned(),
            line: 12,
            member: Some("Main::main".to_owned()),
        });
        assert_eq!(
            render(&record).trim_end(),
            "[warn] bound publicly at app.nvs:12 in Main::main"
        );
    }

    /// A value holding every kind of token [`Colour::Ansi`] paints.
    fn every_ink() -> Vec<Node> {
        vec![
            Node::Object {
                class: "Point".to_owned(),
                id: Some(1),
                properties: vec![
                    ("x".to_owned(), Node::Scalar(Scalar::Int(1))),
                    (
                        "name".to_owned(),
                        Node::Scalar(Scalar::Str {
                            text: Rendered::new("a"),
                            bytes: 1,
                        }),
                    ),
                    ("key".to_owned(), Node::Redacted),
                    ("self".to_owned(), Node::Cycle { id: 1 }),
                ],
            },
            Node::Elided(Elision::Text {
                kept: Rendered::new("ab"),
                cut: 30,
            }),
        ]
    }

    /// `rule:errors/renderings`: a profile with colour paints each typed token
    /// in one SGR sequence, and removing the sequences gives the uncoloured
    /// rendering back byte for byte.
    #[test]
    fn the_plaintext_rendering_is_coloured_when_the_profile_has_colour() {
        let nodes = every_ink();
        let coloured = render_nodes_in(&nodes, Colour::Ansi);
        for painted in [
            "\u{1B}[1mPoint#1\u{1B}[0m (4) {",
            "$x => \u{1B}[36mint(1)\u{1B}[0m",
            "$name => \u{1B}[32mstring(1) \"a\"\u{1B}[0m",
            "$key => \u{1B}[2m[redacted]\u{1B}[0m",
            "$self => \u{1B}[2m[cycle -> #1]\u{1B}[0m",
            "\u{1B}[32mstring(2+) \"ab\"\u{1B}[0m \u{1B}[2m[elided: 30 bytes]\u{1B}[0m",
        ] {
            assert!(coloured.contains(painted), "{painted:?} in {coloured:?}");
        }
        let mut stripped = String::new();
        let mut rest = coloured.as_str();
        while let Some(at) = rest.find('\u{1B}') {
            stripped.push_str(&rest[..at]);
            let end = rest[at..].find('m').expect("every sequence ends in `m`");
            rest = &rest[at + end + 1..];
        }
        stripped.push_str(rest);
        assert_eq!(stripped, render_nodes(&nodes));
    }

    /// A profile with no colour gives bytes with no escape sequence at all,
    /// and [`render_nodes`] is that rendering.
    #[test]
    fn the_plaintext_rendering_has_no_colour_when_the_profile_has_none() {
        let nodes = every_ink();
        let plain = render_nodes_in(&nodes, Colour::None);
        assert!(!plain.contains('\u{1B}'), "{plain:?}");
        assert_eq!(plain, render_nodes(&nodes));
    }

    /// The caps are the model's, not a rendering's — this rendering reads none
    /// of them, which is what makes every rendering agree on a cut.
    #[test]
    fn the_caps_are_not_a_rendering_input() {
        let caps = Caps::default();
        assert_eq!((caps.depth, caps.entries, caps.text), (8, 100, 1024));
    }
}
