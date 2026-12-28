//! `rule:errors/renderings`' HTML rendering of a [`Record`], and the HTML
//! sink's own transform, which that rendering and every other write through
//! that sink go out through.
//!
//! # The rendering
//!
//! A record becomes one element — a `<div class="nvs-record">` holding the
//! envelope's header, the producer's fields and the record's own nodes — and
//! it is what `rule:errors/renderings`' table asks for on the three counts it
//! names. **Collapsible**: every container is a `<details>`/`<summary>` pair,
//! so an entity graph is one summary line until a reader opens it. **Typed**:
//! a scalar carries the Novis type the model tagged it with, in its text as
//! [`crate::plain`] writes it and in its class for a stylesheet to reach.
//! **Class-aware**: an object names its class, anchors its identity, and a
//! [`Node::Cycle`] is a link to that anchor rather than a `*RECURSION*`
//! string — which is what `rule:errors/record-transformations` keeps a cycle
//! an identity rather than a marker for.
//!
//! Every `<details>` is written `open`. Collapsing is an affordance the reader
//! reaches for, not a cut: content hidden by default is content the other two
//! renderings show, and three views that disagree about what is *in* a record
//! are the failure the model exists to prevent. What was genuinely cut arrived
//! as a [`Node::Elided`] and is rendered as the cut it is, here as everywhere.
//!
//! **Class names and nothing else** — no inline style, no script, no colour.
//! The text reads without a stylesheet. [`STYLE`] is the stylesheet, and the
//! caller that has a response writes it: `[debug] inline`'s block carries it
//! once per response, as [`style_element`] under the request's CSP nonce
//! (`rule:errors/renderings`), which is a property of that request rather
//! than of the markup. An identity is numbered within its own record,
//! so a page that embeds two records is what scopes their anchors.
//!
//! The carrier is `Core\Html\Markup`, which this crate cannot name: it is a
//! leaf and the class is `nvs-stdlib`'s. [`render`] answers a `String` and the
//! caller holding the sink wraps it, exactly as [`crate::plain::render`]
//! answers the bytes a `Cli\Text` is built from.
//!
//! # The sink transform
//!
//! [`escape`] is `rule:core-classes/html-auto-escape`'s escape, written as a
//! table beside [`crate::text::substitute`]'s. The two are peers: each is the
//! whole of what one sink does to text on the way in, each answers a borrow
//! for the input that needs nothing done to it, and each is called rather than
//! restated by everything that writes through that sink. `nvs_runtime`'s
//! `echo` picks between them from the sink in force, and `Core\Html::escape`
//! is a caller of this one rather than a second copy of it — which is what
//! makes the launderer and the sink incapable of disagreeing about what an `&`
//! becomes.
//!
//! The rendering above is a caller too: every piece of model text it writes
//! goes through [`escape`], so a dumped `<script>` reaches the page as
//! `&lt;script&gt;` without the rendering owning a second answer.
//!
//! [`Record`]: crate::Record
//! [`Node::Cycle`]: crate::Node::Cycle
//! [`Node::Elided`]: crate::Node::Elided

use std::borrow::Cow;
use std::fmt::{self, Write as _};

use crate::bidi::{CONTROL_LEN, Unterminated, unterminated};
use crate::out::{Afford, Out, always};
use crate::{Elision, Envelope, Node, Record, Scalar};

/// The prefix an object's anchor and a cycle's link share, so the two are
/// written once and cannot come to disagree.
const ANCHOR: &str = "nvs-id-";

/// The stylesheet for this rendering's class names, beside the rendering so a
/// class added to one is added to the other.
///
/// Every rule is scoped under `.nvs-nodes` or `.nvs-record`, so it styles no
/// element of the page the block is appended to.
pub const STYLE: &str = "\
.nvs-nodes,.nvs-record{font:12px/1.4 ui-monospace,monospace;background:#fafafa;color:#222;\
border:1px solid #ccc;margin:4px 0;padding:4px 8px;text-align:left;white-space:pre-wrap}\
.nvs-nodes ul,.nvs-record ul{list-style:none;margin:0;padding-left:16px}\
.nvs-nodes summary,.nvs-record summary{cursor:pointer}\
.nvs-key{color:#555;margin-right:.5em}\
.nvs-int,.nvs-uint,.nvs-float,.nvs-decimal{color:#0a6a8a}\
.nvs-string{color:#1a7f37}.nvs-bytes{color:#9a6700}\
.nvs-null,.nvs-bool,.nvs-enum,.nvs-callable{color:#8250df}\
.nvs-object>summary{font-weight:bold}\
.nvs-elided,.nvs-redacted,.nvs-cycle{color:#888}\
.nvs-envelope{color:#555}.nvs-level{font-weight:bold}";

/// [`STYLE`] as one `<style>` element carrying `nonce`, which is the request's
/// CSP nonce and is written escaped like every other attribute here.
#[must_use]
pub fn style_element(nonce: &str) -> String {
    format!("<style nonce=\"{}\">{STYLE}</style>", escape(nonce))
}

/// What each of the five characters is written as.
///
/// A `match` rather than a table because it is the whole of the transformation
/// and the compiler turns it into one: five arms over an ASCII byte. A byte
/// rather than a `char`, because no byte of a multi-byte character is ASCII.
const fn escaped(b: u8) -> Option<&'static str> {
    match b {
        // First, and the only one whose escape is not about a delimiter: an
        // unescaped `&` makes every other reference in the output ambiguous.
        b'&' => Some("&amp;"),
        b'<' => Some("&lt;"),
        b'>' => Some("&gt;"),
        b'"' => Some("&quot;"),
        // Not `&apos;` — that name is XML's and HTML 4 never defined it.
        b'\'' => Some("&#39;"),
        _ => None,
    }
}

/// [`CLASS`]'s bit for [`crate::bidi::LEAD_BYTE`]. The bits below it are how
/// many bytes [`escaped`] adds for the byte.
const LEAD: u8 = 0x80;

/// Each byte's class: the bytes its reference adds, and [`LEAD`] for a
/// control's lead byte. Zero for every byte [`escape`] copies as it is.
const CLASS: [u8; 256] = {
    let mut class = [0; 256];
    let mut b: u8 = 0;
    loop {
        if let Some(reference) = escaped(b) {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a reference is at most six bytes long"
            )]
            let extra = reference.len() as u8 - 1;
            class[b as usize] = extra;
        }
        if b == u8::MAX {
            break;
        }
        b += 1;
    }
    class[crate::bidi::LEAD_BYTE as usize] = LEAD;
    class
};

/// What [`escape`] writes for a text, measured without writing it.
#[derive(Debug)]
struct Measure {
    /// How many bytes [`escape`] writes.
    len: usize,
    /// Whether any byte changes. A replaced control is as long as the
    /// replacement, so `len` alone does not say.
    changed: bool,
    /// The unterminated controls, where a control's lead byte appeared.
    cuts: Option<Unterminated>,
}

/// One pass over `text` that adds up the bytes every reference adds and
/// notes whether a control's lead byte appeared. The bidi predicate walks
/// the text only in that case.
fn measure(text: &str) -> Measure {
    #[cfg(test)]
    crate::passes::note();
    let mut extra = 0;
    let mut seen = 0;
    for &b in text.as_bytes() {
        let class = CLASS[usize::from(b)];
        extra += usize::from(class & !LEAD);
        seen |= class;
    }
    let cuts = (seen & LEAD != 0).then(|| unterminated(text));
    // A replaced control is as long as its replacement, so it adds nothing.
    Measure {
        len: text.len() + extra,
        changed: extra > 0 || cuts.as_ref().is_some_and(|cuts| !cuts.is_empty()),
        cuts,
    }
}

/// What an unterminated directional control becomes.
///
/// The same replacement [`crate::text`] uses for it, and deliberately not a
/// character reference: the control is being *removed*, not shown, and
/// `&#8235;` in the output would be an escaped payload rather than a neutral
/// one.
const REPLACEMENT: char = '\u{FFFD}';

/// `text` with `&`, `<`, `>`, `"` and `'` written as character references and
/// every unterminated bidirectional control replaced.
///
/// # Why a [`Cow`] rather than a `String`
///
/// [`crate::text::substitute`]'s reason one sink over, and a stronger one:
/// `rule:core-classes/html-auto-escape` makes this the HTML sink's *only*
/// behaviour, so every non-carrier value written into a response passes
/// through here whether or not it is tainted. Text with nothing to escape is
/// therefore not an edge case but most of a page, and answering the borrow
/// keeps it at one scan and no allocation — which is what makes a rule that
/// cannot be switched off affordable on the request path, where latency is
/// what it would cost.
///
/// Built on the two halves a join uses: [`escaped_len`]'s measure, and
/// [`escape_into`]'s writer, given the controls the measure already found.
#[must_use]
pub fn escape(text: &str) -> Cow<'_, str> {
    escape_planned(text).map_or(Cow::Borrowed(text), |planned| Cow::Owned(planned.text()))
}

/// [`escape`]'s two halves for a caller that writes into a buffer of its own:
/// `None` where `text` has nothing to escape, and otherwise the escaped length
/// and the writer for it. One measuring pass, as [`escape`] makes.
#[must_use]
pub fn escape_planned(text: &str) -> Option<Planned<'_>> {
    let measure = measure(text);
    measure.changed.then_some(Planned { text, measure })
}

/// What [`escape_planned`] measured: the escaped length, and the controls the
/// writer replaces, so [`Planned::write`] does not look for them again.
#[derive(Debug)]
pub struct Planned<'a> {
    /// The text the plan escapes.
    text: &'a str,
    /// Its measure.
    measure: Measure,
}

impl Planned<'_> {
    /// How many bytes [`Planned::write`] writes.
    #[must_use]
    pub fn escaped_len(&self) -> usize {
        self.measure.len
    }

    /// Writes what [`escape`] answers for the text through `push`, one run at
    /// a time.
    pub fn write(&self, push: &mut impl FnMut(&str)) {
        write(self.text, self.measure.cuts.as_ref(), push);
    }

    /// The escaped text, in one allocation of [`Planned::escaped_len`] bytes.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = String::with_capacity(self.measure.len);
        self.write(&mut |piece| out.push_str(piece));
        out
    }
}

/// How many bytes [`escape`] writes for `text`, without writing them.
///
/// The measuring half of a join that asks for its whole result once and then
/// writes every piece into it (`nvs_runtime`'s `nvs_str_concat_parts`).
/// [`escape_into`] is the writing half, and the two read the one table
/// [`escape`] reads, so the length measured is the length written. One pass
/// over `text`, and the bidi predicate's walk only when a control's lead byte
/// appeared.
#[must_use]
pub fn escaped_len(text: &str) -> usize {
    measure(text).len
}

/// Writes what [`escape`] answers for `text` through `push`, one run at a
/// time, in one pass, and allocates nothing for text with nothing to escape.
///
/// A sink rather than a `&mut String`, because the caller that needs this
/// writes into a buffer this crate cannot name: a runtime string already
/// allocated at [`escaped_len`]'s size. The runs `push` is given join to
/// exactly [`escape`]'s answer.
pub fn escape_into(text: &str, push: &mut impl FnMut(&str)) {
    write(text, None, push);
}

/// Writes `text` with every escapable byte referenced and every unterminated
/// control replaced, in one pass.
///
/// `cuts` is the controls when the caller already found them. With `None`,
/// the bidi predicate walks `text` at the first lead byte, since no control
/// starts before it. Every byte that changes is ASCII or starts a control, so
/// the text between two of them is pushed whole.
fn write(text: &str, cuts: Option<&Unterminated>, push: &mut impl FnMut(&str)) {
    #[cfg(test)]
    crate::passes::note();
    let mut replacement = [0_u8; 4];
    let replacement: &str = REPLACEMENT.encode_utf8(&mut replacement);
    let mut found = None;
    let mut copied = 0;
    for (offset, &b) in text.as_bytes().iter().enumerate() {
        let class = CLASS[usize::from(b)];
        if class == 0 {
            continue;
        }
        if class & LEAD == 0 {
            if let Some(reference) = escaped(b) {
                push(&text[copied..offset]);
                push(reference);
                copied = offset + 1;
            }
            continue;
        }
        let open = match cuts {
            Some(cuts) => cuts,
            None => found.get_or_insert_with(|| unterminated(text)),
        };
        if open.contains(offset) {
            push(&text[copied..offset]);
            push(replacement);
            copied = offset + CONTROL_LEN;
        }
    }
    push(&text[copied..]);
}

/// A whole [`Record`] as one element: the envelope's header, then the
/// producer's fields, then the record's own nodes.
///
/// An absent envelope field is omitted rather than rendered empty, per
/// [`Envelope`]'s own docs, and a record with no fields and no nodes is its
/// header alone.
#[must_use]
pub fn render(record: &Record) -> String {
    let mut out = Out::new(always);
    out.push_str(&format!(
        "<div class=\"nvs-record nvs-level-{}\">",
        record.envelope.level.name()
    ));
    write_header(&mut out, &record.envelope);
    if !record.envelope.fields.is_empty() {
        out.push_str("<ul class=\"nvs-fields\">");
        for (name, node) in &record.envelope.fields {
            write_entry(&mut out, format_args!("{name}"), node);
        }
        out.push_str("</ul>");
    }
    if !record.nodes.is_empty() {
        write_nodes(&mut out, &record.nodes);
    }
    out.push_str("</div>");
    out.finish().unwrap_or_default()
}

/// Just the nodes, as one element — what `Core\Debug::dump` hands the HTML
/// sink when that is the sink in force.
///
/// One element rather than a run of them because the carrier holds a value, and
/// a caller composing it into a page should not have to know how many nodes the
/// producer wrote. A dump renders no envelope for [`crate::plain::render_nodes`]'s
/// reason: there is no `ts`, no `request_id` and no level a reader of a dumped
/// value wants.
#[must_use]
pub fn render_nodes(nodes: &[Node]) -> String {
    render_nodes_within(nodes, always).unwrap_or_default()
}

/// [`render_nodes`] for a caller with a memory limit: each growth of the
/// markup asks `afford` first, and a refusal is `None`.
#[must_use]
pub fn render_nodes_within(nodes: &[Node], afford: Afford) -> Option<String> {
    let mut out = Out::new(afford);
    write_nodes(&mut out, nodes);
    out.finish()
}

/// Writes `nodes` as [`render_nodes`]' one element. After a refusal it walks
/// no further node.
fn write_nodes(out: &mut Out, nodes: &[Node]) {
    out.push_str("<div class=\"nvs-nodes\">");
    for node in nodes {
        if out.is_over() {
            return;
        }
        write_node(out, node);
    }
    out.push_str("</div>");
}

/// The envelope's own row: the level, then each present field in the order
/// `rule:errors/diagnostic-record`'s table writes them.
///
/// Each part keeps the label [`crate::plain`] prints — `request=…`, `x37` —
/// rather than moving it into the class alone, so the header still says which
/// identifier is which when the markup is read with no stylesheet.
fn write_header(out: &mut Out, envelope: &Envelope) {
    out.push_str("<div class=\"nvs-envelope\">");
    span(out, "nvs-level", envelope.level.name());
    if let Some(ts) = &envelope.ts {
        span(out, "nvs-ts", ts);
    }
    if let Some(message) = &envelope.message {
        span(out, "nvs-message", message.as_str());
    }
    if let Some(request_id) = &envelope.request_id {
        span(out, "nvs-request-id", &format!("request={request_id}"));
    }
    if let Some(trace_id) = &envelope.trace_id {
        span(out, "nvs-trace-id", &format!("trace={trace_id}"));
    }
    if let Some(span_id) = &envelope.span_id {
        span(out, "nvs-span-id", &format!("span={span_id}"));
    }
    if let Some(source) = &envelope.source {
        let member = source
            .member
            .as_ref()
            .map_or_else(String::new, |m| format!(" in {m}"));
        span(
            out,
            "nvs-source",
            &format!("at {}:{}{member}", source.file, source.line),
        );
    }
    if let Some(count) = envelope.count {
        span(out, "nvs-count", &format!("x{count}"));
    }
    out.push_str("</div>");
}

/// One `<li>` of a container: the key it is filed under, then the node itself.
///
/// The key is escaped like any other model text — a map's key is a value too,
/// and an object's property name reaches here with the `$` sigil the
/// declaration writes already on it. A key has no cap on its length, so it is
/// written into `out` in pieces and no text of the whole key is built.
fn write_entry(out: &mut Out, key: fmt::Arguments<'_>, node: &Node) {
    out.push_str("<li><span class=\"nvs-key\">");
    // Writing into an `Out` never fails.
    let _ = Escaping(out).write_fmt(key);
    out.push_str("</span>");
    write_node(out, node);
    out.push_str("</li>");
}

/// Writes `node` as one element, and its children inside it.
fn write_node(out: &mut Out, node: &Node) {
    match node {
        Node::Scalar(scalar) => write_scalar(out, scalar),
        Node::Sequence(items) => {
            open_container(
                out,
                "nvs-sequence",
                None,
                &format!("array({})", items.len()),
            );
            for (index, item) in items.iter().enumerate() {
                write_entry(out, format_args!("{index}"), item);
            }
            out.push_str("</ul></details>");
        }
        Node::Map(entries) => {
            open_container(out, "nvs-map", None, &format!("array({})", entries.len()));
            for (key, value) in entries {
                write_entry(out, format_args!("{:?}", key.as_str()), value);
            }
            out.push_str("</ul></details>");
        }
        Node::Object {
            class,
            id,
            properties,
        } => {
            let identity = id.map_or_else(String::new, |id| format!("#{id}"));
            open_container(
                out,
                "nvs-object",
                *id,
                &format!("{class}{identity} ({})", properties.len()),
            );
            for (name, value) in properties {
                write_entry(out, format_args!("${name}"), value);
            }
            out.push_str("</ul></details>");
        }
        Node::EnumCase { enum_name, case } => {
            span(out, "nvs-enum", &format!("{enum_name}::{case}"));
        }
        Node::Class { name } => span(out, "nvs-class", &format!("class({name})")),
        Node::Callable { parameters } => {
            let plural = if *parameters == 1 { "" } else { "s" };
            span(
                out,
                "nvs-callable",
                &format!("callable({parameters} parameter{plural})"),
            );
        }
        Node::Redacted => span(out, "nvs-redacted", "[redacted]"),
        Node::Elided(elision) => write_elision(out, elision),
        Node::Cycle { id } => {
            out.push_str(&format!(
                "<a class=\"nvs-cycle\" href=\"#{ANCHOR}{id}\">[cycle -&gt; #{id}]</a>"
            ));
        }
        Node::Span {
            file,
            line,
            column,
            label,
            ..
        } => {
            span(
                out,
                "nvs-span",
                &format!("{file}:{line}:{column}: {}", label.as_str()),
            );
        }
        Node::Frame {
            depth,
            function,
            file,
            line,
        } => {
            out.push_str("<span class=\"nvs-frame\">");
            span(out, "nvs-frame-depth", &format!("#{depth}"));
            span(out, "nvs-frame-function", &format!("{function}()"));
            if let Some(file) = file {
                let at = line.map_or_else(|| file.clone(), |line| format!("{file}:{line}"));
                span(out, "nvs-frame-site", &at);
            }
            out.push_str("</span>");
        }
    }
}

/// Opens a container: its `<details>`, its `<summary>` and the `<ul>` its
/// entries go in. The caller closes all three once it has written them.
///
/// `anchor` is an object's identity, which becomes the `id` a
/// [`Node::Cycle`]'s link resolves against.
fn open_container(out: &mut Out, class: &str, anchor: Option<usize>, summary: &str) {
    let id = anchor.map_or_else(String::new, |id| format!(" id=\"{ANCHOR}{id}\""));
    out.push_str(&format!("<details class=\"{class}\"{id} open><summary>"));
    escape_into(summary, &mut |piece| out.push_str(piece));
    out.push_str("</summary><ul>");
}

/// One scalar as a span carrying both the Novis type it is tagged with and the
/// text [`crate::plain`] writes for it, so the two renderings name a value the
/// same way and only the markup around it differs.
fn write_scalar(out: &mut Out, scalar: &Scalar) {
    match scalar {
        Scalar::Null => span(out, "nvs-null", "null"),
        Scalar::Bool(value) => span(out, "nvs-bool", &format!("bool({value})")),
        Scalar::Int(value) => span(out, "nvs-int", &format!("int({value})")),
        Scalar::Uint(value) => span(out, "nvs-uint", &format!("uint({value})")),
        Scalar::Float(value) => span(out, "nvs-float", &format!("float({value})")),
        Scalar::Decimal(value) => span(out, "nvs-decimal", &format!("decimal({value})")),
        Scalar::Str { text, bytes } => span(
            out,
            "nvs-string",
            &format!("string({bytes}) {:?}", text.as_str()),
        ),
        Scalar::Bytes(bytes) => span(
            out,
            "nvs-bytes",
            &format!("bytes({}) 0x{}", bytes.len(), crate::hex(bytes)),
        ),
    }
}

/// An [`Elision`] as the cut it is, naming the same amounts the other two
/// renderings name — the model decided what was cut and every rendering says
/// so.
fn write_elision(out: &mut Out, elision: &Elision) {
    match elision {
        Elision::Depth => span(out, "nvs-elided", "[elided: below the depth cap]"),
        Elision::Full => span(out, "nvs-elided", "[elided: the record is full]"),
        Elision::Entries { total, cut } => span(
            out,
            "nvs-elided",
            &format!("[elided: {cut} of {total} entries]"),
        ),
        Elision::Text { kept, cut } => span(
            out,
            "nvs-string nvs-elided",
            &format!(
                "string({}+) {:?} [elided: {cut} bytes]",
                kept.as_str().len(),
                kept.as_str()
            ),
        ),
    }
}

/// Escapes each piece that is formatted into it.
///
/// A piece is one span of the bidi predicate. So a control that a later piece
/// closes is replaced too, and none stays open past the piece that has it.
struct Escaping<'a>(&'a mut Out);

impl fmt::Write for Escaping<'_> {
    fn write_str(&mut self, piece: &str) -> fmt::Result {
        escape_into(piece, &mut |escaped| self.0.push_str(escaped));
        Ok(())
    }
}

/// One `<span>` of `class` around `text`, escaped.
///
/// Every piece of model text the rendering writes goes through here or through
/// [`Escaping`], which is what makes "escaped on the way in" a property of the rendering rather than
/// of each arm remembering to ask.
fn span(out: &mut Out, class: &str, text: &str) {
    out.push_str(&format!("<span class=\"{class}\">"));
    escape_into(text, &mut |piece| out.push_str(piece));
    out.push_str("</span>");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Level, Rendered};

    /// The five characters, in one string rather than one assertion each, so a
    /// table that lost a row fails here rather than passing five lines that
    /// each ask about something else.
    #[test]
    fn every_delimiter_becomes_a_character_reference() {
        assert_eq!(escape("&<>\"'"), "&amp;&lt;&gt;&quot;&#39;");
    }

    /// The transformation, over the boundary each of the five characters sits
    /// on: a character reference is produced for every one of them and for
    /// nothing else in ASCII.
    ///
    /// Counted rather than read off five lines, so a table that escaped a
    /// sixth character — `/`, which several PHP escapers add — fails here.
    /// Asked through [`escape`] rather than of [`escaped`], so it is the
    /// transform callers reach that is being counted.
    #[test]
    fn exactly_five_ascii_characters_are_escaped() {
        let escaped_set: Vec<char> = (0u8..128)
            .map(char::from)
            .filter(|c| escape(&c.to_string()) != c.to_string())
            .collect();
        assert_eq!(escaped_set, vec!['"', '&', '\'', '<', '>']);
    }

    /// The borrow is the point of the signature, so it is asserted rather than
    /// left to the type: a copy taken on every ordinary write would still pass
    /// every other test in this file.
    #[test]
    fn ordinary_text_is_answered_as_the_borrow_it_arrived_as() {
        assert!(matches!(escape("an ordinary paragraph"), Cow::Borrowed(_)));
        assert!(matches!(escape("a & b"), Cow::Owned(_)));
    }

    /// The bidi half, which is the reason this is not five `replace` calls: an
    /// override with no terminator is written out rather than escaped, because
    /// what it does is reorder everything after it and a character reference
    /// would carry the payload through.
    #[test]
    fn an_unterminated_bidi_control_is_replaced_and_not_referenced() {
        assert_eq!(escape("a\u{202E}b"), "a\u{FFFD}b");
    }

    /// Most of a page has nothing to escape, so its text is read once and the
    /// bidi predicate never walks it. A control's lead byte is what starts
    /// that walk, and the control is still replaced when it is left open.
    #[test]
    fn text_with_nothing_to_escape_is_scanned_once() {
        crate::passes::take();
        assert!(matches!(escape("an ordinary paragraph"), Cow::Borrowed(_)));
        assert_eq!(crate::passes::take(), 1, "plain text");
        assert_eq!(escape("é and ü"), "é and ü");
        assert_eq!(crate::passes::take(), 1, "text with no lead byte");
        // Text that changes is read once to measure and once to write.
        assert_eq!(escape("a < b"), "a &lt; b");
        assert_eq!(crate::passes::take(), 2, "text with an escape");
        assert_eq!(escaped_len("a < b"), 8);
        assert_eq!(crate::passes::take(), 1, "the measure alone");
        escape_into("a < b", &mut |_| {});
        assert_eq!(crate::passes::take(), 1, "the write alone");

        // The lead byte starts the predicate's own pass, and a balanced
        // scope is still the borrow. The writer reuses the controls the
        // measure found, so the predicate walks once per call.
        let balanced = "\u{2066}user_id\u{2069}";
        assert!(matches!(escape(balanced), Cow::Borrowed(_)));
        assert_eq!(crate::passes::take(), 2, "a balanced scope");
        assert_eq!(escape("<\u{202E}>"), "&lt;\u{FFFD}&gt;");
        assert_eq!(crate::passes::take(), 3, "an open control");
        escape_into("<\u{202E}>", &mut |_| {});
        assert_eq!(crate::passes::take(), 2, "an open control, written alone");
        // `…` has the lead byte and is no control.
        assert_eq!(escape("wait…"), "wait…");
    }

    /// What [`escape`] writes, one character at a time: a reference for each
    /// of the five, and the replacement for each unterminated control.
    fn reference(text: &str) -> String {
        let cuts = unterminated(text);
        let mut out = String::new();
        for (offset, c) in text.char_indices() {
            match u8::try_from(c).ok().and_then(escaped) {
                _ if c.len_utf8() == CONTROL_LEN && cuts.contains(offset) => {
                    out.push(REPLACEMENT);
                }
                Some(reference) => out.push_str(reference),
                None => out.push(c),
            }
        }
        out
    }

    /// The measure, the writer and [`escape`] give the same text for every
    /// byte that changes and every one that does not, alone and inside text,
    /// and for every control, closed and open.
    #[test]
    fn escaped_len_and_escape_into_agree_with_escape_on_every_byte() {
        let mut cases: Vec<String> = Vec::new();
        for b in 0u8..128 {
            let c = char::from(b);
            cases.push(c.to_string());
            cases.push(format!("ab{c}cd{c}"));
        }
        let controls = [
            '\u{202A}', '\u{202B}', '\u{202D}', '\u{202E}', '\u{2066}', '\u{2067}', '\u{2068}',
        ];
        for c in controls {
            let close = if matches!(c, '\u{2066}'..='\u{2068}') {
                '\u{2069}'
            } else {
                '\u{202C}'
            };
            cases.push(format!("{c}"));
            cases.push(format!("a{c}b{close}c"));
            cases.push(format!("<{c}&{close}>{c}\"'"));
            cases.push(format!("{close}{c}x"));
            cases.push(format!("{c}{c}{close}<"));
        }
        cases.extend(
            [
                "",
                "wait… & see",
                "é < ü > ß",
                "&amp;",
                "\u{202C}\u{2069}",
                "a\u{2028}b",
            ]
            .map(String::from),
        );
        for text in &cases {
            let want = escape(text);
            assert_eq!(want, reference(text), "{text:?}");
            let mut written = String::new();
            escape_into(text, &mut |run| written.push_str(run));
            assert_eq!(escaped_len(text), want.len(), "{text:?}");
            assert_eq!(written, want, "{text:?}");
        }
    }

    /// Escaping is not idempotent, and that is the property the carrier exists
    /// to protect: text that already reads as a reference is escaped again,
    /// because the author's data said `&amp;`.
    #[test]
    fn a_reference_in_the_input_is_escaped_again() {
        assert_eq!(escape("&amp;"), "&amp;amp;");
    }

    /// A container is a `<details>` a reader can close, its entries are keyed,
    /// and a scalar names the Novis type the model tagged it with — the
    /// collapsible and typed halves of `rule:errors/renderings`' row.
    #[test]
    fn a_container_is_collapsible_and_its_scalars_are_typed() {
        let node = Node::Map(vec![(
            Rendered::new("a"),
            Node::Sequence(vec![Node::Scalar(Scalar::Int(1))]),
        )]);
        assert_eq!(
            render_nodes(&[node]),
            "<div class=\"nvs-nodes\">\
             <details class=\"nvs-map\" open><summary>array(1)</summary><ul>\
             <li><span class=\"nvs-key\">&quot;a&quot;</span>\
             <details class=\"nvs-sequence\" open><summary>array(1)</summary><ul>\
             <li><span class=\"nvs-key\">0</span><span class=\"nvs-int\">int(1)</span></li>\
             </ul></details></li></ul></details></div>"
        );
    }

    /// The class-aware half: an object names its class and anchors its
    /// identity, and a repeat links to that anchor rather than saying
    /// `*RECURSION*` — which is what `rule:errors/record-transformations`
    /// keeps a cycle an identity for.
    #[test]
    fn an_object_anchors_its_identity_and_a_cycle_links_to_it() {
        let markup = render_nodes(&[
            Node::Object {
                class: "Point".to_owned(),
                id: Some(1),
                properties: vec![("x".to_owned(), Node::Scalar(Scalar::Int(1)))],
            },
            Node::Cycle { id: 1 },
        ]);
        assert!(
            markup.contains(
                "<details class=\"nvs-object\" id=\"nvs-id-1\" open><summary>Point#1 (1)</summary>"
            ),
            "{markup}"
        );
        assert!(
            markup.contains("<span class=\"nvs-key\">$x</span>"),
            "{markup}"
        );
        assert!(
            markup.contains("<a class=\"nvs-cycle\" href=\"#nvs-id-1\">[cycle -&gt; #1]</a>"),
            "{markup}"
        );
    }

    /// Every piece of model text goes out through [`escape`], so a value that
    /// reads as markup reaches the page as text — the rendering owns no second
    /// answer about what a `<` becomes.
    #[test]
    fn model_text_is_escaped_on_the_way_into_the_markup() {
        let markup = render_nodes(&[Node::Object {
            class: "A<b>".to_owned(),
            id: None,
            properties: vec![(
                "x".to_owned(),
                Node::Scalar(Scalar::Str {
                    text: Rendered::new("<script>alert('x')</script>"),
                    bytes: 27,
                }),
            )],
        }]);
        assert!(!markup.contains("<script>"), "{markup}");
        assert!(
            markup.contains("&lt;script&gt;alert(&#39;x&#39;)"),
            "{markup}"
        );
        assert!(markup.contains("A&lt;b&gt;"), "{markup}");
    }

    /// An envelope's present fields are its header and its absent ones are
    /// omitted, which is the model's rule rather than this rendering's.
    #[test]
    fn an_absent_envelope_field_is_omitted() {
        let mut record = Record::at(Level::Warn);
        assert_eq!(
            render(&record),
            "<div class=\"nvs-record nvs-level-warn\">\
             <div class=\"nvs-envelope\"><span class=\"nvs-level\">warn</span></div></div>"
        );
        record.envelope.message = Some(Rendered::new("bound publicly"));
        record.envelope.count = Some(37);
        let markup = render(&record);
        assert!(
            markup.contains("<span class=\"nvs-message\">bound publicly</span>"),
            "{markup}"
        );
        assert!(
            markup.contains("<span class=\"nvs-count\">x37</span>"),
            "{markup}"
        );
    }

    /// Nothing here decides what to truncate: an [`Elision`] arrived as a node
    /// and all three renderings name the same cut of the same value, which is
    /// the property `rule:errors/record-transformations` puts elision in the
    /// model for.
    #[test]
    fn the_html_rendering_elides_where_plain_and_json_elide() {
        let mut record = Record::at(Level::Debug);
        record.nodes.push(Node::Sequence(vec![
            Node::Scalar(Scalar::Int(1)),
            Node::Elided(Elision::Entries {
                total: 140,
                cut: 40,
            }),
        ]));
        record.nodes.push(Node::Elided(Elision::Text {
            kept: Rendered::new("ab"),
            cut: 30,
        }));
        record.nodes.push(Node::Elided(Elision::Depth));

        let html = render(&record);
        let plain = crate::plain::render(&record);
        let json = crate::json::render(&record);

        assert!(html.contains("[elided: 40 of 140 entries]"), "{html}");
        assert!(plain.contains("[elided: 40 of 140 entries]"), "{plain}");
        assert!(
            json.contains(r#"{"$elided":{"cut":"entries","total":140,"entries":40}}"#),
            "{json}"
        );

        assert!(
            html.contains("string(2+) &quot;ab&quot; [elided: 30 bytes]"),
            "{html}"
        );
        assert!(
            plain.contains("string(2+) \"ab\" [elided: 30 bytes]"),
            "{plain}"
        );
        assert!(
            json.contains(r#"{"$elided":{"cut":"text","kept":"ab","bytes":30}}"#),
            "{json}"
        );

        assert!(html.contains("[elided: below the depth cap]"), "{html}");
        assert!(plain.contains("[elided: below the depth cap]"), "{plain}");
        assert!(json.contains(r#"{"$elided":{"cut":"depth"}}"#), "{json}");

        // The one entry the model kept is in all three, so what agrees is the
        // cut rather than the whole container having been dropped.
        assert!(html.contains("int(1)") && plain.contains("int(1)") && json.contains('1'));
    }

    /// Redaction is the record's, applied by the producer before any rendering
    /// sees the value: the node that arrives is [`Node::Redacted`], so each
    /// rendering writes its placeholder and none of them has the secret to
    /// leak.
    #[test]
    fn a_secret_renders_as_the_placeholder_in_all_three_renderings() {
        let mut record = Record::at(Level::Error);
        record
            .envelope
            .fields
            .push(("token".to_owned(), Node::Redacted));
        record.nodes.push(Node::Object {
            class: "Session".to_owned(),
            id: Some(1),
            properties: vec![
                ("token".to_owned(), Node::Redacted),
                (
                    "user".to_owned(),
                    Node::Scalar(Scalar::Str {
                        text: Rendered::new("ann"),
                        bytes: 3,
                    }),
                ),
            ],
        });

        let html = render(&record);
        let plain = crate::plain::render(&record);
        let json = crate::json::render(&record);

        assert_eq!(
            html.matches("<span class=\"nvs-redacted\">[redacted]</span>")
                .count(),
            2,
            "{html}"
        );
        assert_eq!(plain.matches("[redacted]").count(), 2, "{plain}");
        assert_eq!(json.matches(r#"{"$redacted":true}"#).count(), 2, "{json}");

        // The value beside it is rendered, so the placeholder is standing for
        // what was declared `secret` rather than for the whole object.
        assert!(html.contains("ann") && plain.contains("ann") && json.contains("ann"));
    }

    /// A frame is its own kind, and this rendering spells it as the parts the
    /// model carries rather than as the one line the plaintext rendering
    /// greps — `rule:errors/record-producers` is why it is not an object.
    #[test]
    fn a_frame_renders_as_its_three_parts() {
        let markup = render_nodes(&[Node::Frame {
            depth: 0,
            function: Rendered::new("Main::main"),
            file: Some("app.nvs".to_owned()),
            line: Some(12),
        }]);
        assert!(
            markup.contains(
                "<span class=\"nvs-frame\">\
                 <span class=\"nvs-frame-depth\">#0</span>\
                 <span class=\"nvs-frame-function\">Main::main()</span>\
                 <span class=\"nvs-frame-site\">app.nvs:12</span></span>"
            ),
            "{markup}"
        );
    }
}
