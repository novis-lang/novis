//! `rule:errors/renderings`'s JSON rendering — what a log target emits under `[log] format = "json"`.
//!
//! # Why it is here rather than in `nvs-runtime`
//!
//! `rule:errors/log-write`'s claim is
//! that ordinary application code and the engine floor write the **same record
//! through the same native helper**, so a log pipeline never has to reconcile
//! two shapes depending on which tier produced a line. [`line()`] is that
//! helper's rendering half. It sits beside [`crate::plain::render`] because
//! `rule:errors/diagnostic-record` puts the model *and every rendering* in one crate that
//! both the runtime and the compiler front end depend on — the floor reaching
//! it is exactly the edge `rule:errors/diagnostic-record` sanctions and the
//! crate docs' § *Where this sits*
//! prices. The alternative, a JSON writer in `nvs-runtime` for the floor and
//! this one for everything else, is two writers that agree today, which is the
//! failure `rule:errors/diagnostic-record` exists to prevent.
//!
//! # The envelope's keys
//!
//! `rule:errors/log-write`'s list, in reading order: `ts`, `level`, `msg`, `request_id`,
//! `trace_id`, `span_id`, `source`, `count`, `fields`, then the record's own
//! `nodes`. Only `level` is unconditional; every other key is **omitted rather
//! than written empty**, which is [`Envelope`]'s own rule and
//! `rule:errors/log-write`'s for
//! `trace_id`/`span_id` in particular.
//!
//! `count` is the one key that rule does not list, because it belongs to
//! `rule:http-server/the-floor-cannot-fill-the-disk`
//! instead; it sits last of the envelope's own keys and ahead of
//! the producer's `fields` for the reason [`Envelope::count`] gives — it is the
//! sink talking about the record, not the call site talking about the failure.
//!
//! **`msg` is `rule:errors/log-write`'s `message`, spelled short.** That is what
//! `examples/logging.nvs` and `Core\Log::write`'s conformance cases pin, while
//! the rule's prose writes the long form; the two are one word apart in one of the
//! two places and nothing else depends on which is chosen.
//!
//! # What a node is spelled as
//!
//! **A node is spelled as the closest JSON value, not as a tagged pair** —
//! `{"user":7}`, never `{"user":{"int":7}}`. JSON already carries the
//! distinction the plaintext rendering spends `int(42)` on, and a log field is
//! read by a pipeline that expects the field to *be* its value.
//!
//! **A node kind JSON has no value for becomes a one-key object whose key
//! begins with `$`**: `{"$bytes":"74657874"}`, `{"$decimal":"1.50"}`,
//! `{"$float":"NaN"}`, `{"$enum":"Level::Info"}`, `{"$callable":{"parameters":2}}`,
//! `{"$redacted":true}`, `{"$elided":…}`, `{"$cycle":3}`, `{"$span":…}`, and an
//! instance as `{"$class":…,"$id":…,"$properties":{…}}`. The consequences
//! worth having in hand:
//!
//! * **`bytes` is lowercase hex**, not base64 — it costs this crate no
//!   dependency it would not otherwise carry, and a short value stays
//!   decodable by eye. A `bytes` field is *rendered* rather than refused,
//!   because `rule:errors/diagnostic-record`'s model carries the scalar and a
//!   floor that throws while
//!   reporting has nothing left to report with.
//! * **`decimal` is a string**, not a bare JSON number: the exactness is the
//!   whole reason that type exists, and a consumer parsing the number into a
//!   `double` would lose it silently.
//! * The one ambiguity left is a [`Node::Map`] whose single key is itself
//!   spelled `$bytes` (or another of the tags). It is accepted rather than
//!   closed, because closing it means tagging every node and paying for it on
//!   every ordinary field.
//!
//! **A [`Node::Frame`] is the one kind JSON has no value for that is spelled
//! without a tag**: `{"function":…,"file":…,"line":…}`, because
//! `rule:errors/record-producers` fixes the trace's wire shape as an array of
//! those objects and a pipeline that alerts on `nodes[0].function` should not
//! have to reach through a `$`-key to find it. A frame is never mistaken for a
//! `Map`, since the producer of one is the only writer of the other keys beside
//! it.

use serde::Serialize;
use serde::ser::{SerializeMap, SerializeSeq, Serializer};

use crate::out::{Counted, Out};
use crate::{Elision, Envelope, Node, Record, Rendered, Scalar, Source};

pub use crate::out::Afford;

/// What is written for a record that `serde_json` could not write.
const UNRENDERED: &str = r#"{"level":"critical","msg":"a record could not be rendered"}"#;

/// One record as a JSON Lines line — the terminating newline included, because
/// a JSON Lines record without it is not one.
///
/// Infallible on purpose: this is what `rule:errors/log-write`'s tier-4 floor calls with its one shot, so a record always renders to a
/// line rather than to a `Result` the floor has nowhere to send.
#[must_use]
pub fn line(record: &Record) -> String {
    let mut line = render(record);
    line.push('\n');
    line
}

/// [`line()`] for a caller with a memory limit: each growth of the line asks
/// `afford` first, and a refusal is `None`.
#[must_use]
pub fn line_within(record: &Record, afford: Afford) -> Option<String> {
    let mut out = Out::new(afford);
    if serde_json::to_writer(&mut out, &AsRecord::whole(record)).is_err() && !out.is_over() {
        out = Out::new(afford);
        out.push_str(UNRENDERED);
    }
    out.push_str("\n");
    out.finish()
}

/// How many bytes [`render`] writes for `record`, counted without writing them.
#[must_use]
pub fn rendered_len(record: &Record) -> usize {
    let mut counted = Counted::default();
    let _ = serde_json::to_writer(&mut counted, &AsRecord::whole(record));
    counted.0
}

/// Writes what [`render`] writes, without the keys that differ between two
/// occurrences of one failure: `ts`, `request_id`, `trace_id`, `span_id` and
/// `count`. Two records are the same record where these bytes are equal.
pub fn write_identity(record: &Record, out: impl std::io::Write) {
    let identity = AsRecord {
        record,
        occurrence: false,
    };
    let _ = serde_json::to_writer(out, &identity);
}

/// One record as a JSON object, with no terminator — the same rendering
/// [`line()`] writes, for a caller composing it into something larger.
#[must_use]
pub fn render(record: &Record) -> String {
    serde_json::to_string(&AsRecord::whole(record)).unwrap_or_else(|_| {
        // Unreachable by construction: every map key below is a `&str`, every
        // float that reaches `serialize_f64` is finite, and none of these
        // `Serialize` impls returns an error of its own, which covers every
        // way `serde_json` fails. The fallback is a *record* rather
        // than a panic or an empty line for the reason this function is
        // infallible at all: the floor has one shot.
        UNRENDERED.to_owned()
    })
}

/// A record's nodes as the JSON array [`render`] writes under `nodes`, for a caller that stores
/// them inside a document of its own, such as the debug spool's `dump` line.
#[must_use]
pub fn nodes(nodes: &[Node]) -> serde_json::Value {
    serde_json::to_value(AsNodes(nodes)).unwrap_or(serde_json::Value::Null)
}

/// A record's `fields` as the JSON object [`render`] writes under `fields`, for the same caller.
#[must_use]
pub fn fields(fields: &[(String, Node)]) -> serde_json::Map<String, serde_json::Value> {
    match serde_json::to_value(AsFields(fields)) {
        Ok(serde_json::Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    }
}

/// The most bytes the tree of [`nodes()`] takes beside its texts, which [`rendered_len`] counts.
///
/// A caller with a memory limit asks for both before it makes the tree, because `serde_json`
/// asks nobody.
#[must_use]
pub fn nodes_tree_len(nodes: &[Node]) -> usize {
    nodes
        .iter()
        .map(|node| size_of::<serde_json::Value>().saturating_add(below(node)))
        .fold(0, usize::saturating_add)
}

/// [`nodes_tree_len`] for the tree of [`fields()`].
#[must_use]
pub fn fields_tree_len(fields: &[(String, Node)]) -> usize {
    fields
        .iter()
        .map(|(_, node)| below(node))
        .fold(object_len(fields.len()), usize::saturating_add)
}

/// The most bytes a `serde_json` object with `entries` keys takes, without the text of its keys
/// and without what its values point to.
///
/// Its map allocates nodes with room for 11 entries, and each node except the first has 5 or
/// more. So an object with one key takes a whole node.
#[must_use]
pub fn object_len(entries: usize) -> usize {
    const ROOM: usize = 11;
    const NODE: usize = ROOM * (size_of::<String>() + size_of::<serde_json::Value>())
        + (ROOM + 3) * size_of::<usize>();
    (entries / 4).saturating_add(1).saturating_mul(NODE)
}

/// What the tree has below the one value that `node` is, without its texts.
fn below(node: &Node) -> usize {
    match node {
        Node::Scalar(
            Scalar::Null | Scalar::Bool(_) | Scalar::Int(_) | Scalar::Uint(_) | Scalar::Str { .. },
        ) => 0,
        Node::Scalar(Scalar::Float(_) | Scalar::Decimal(_) | Scalar::Bytes(_)) => object_len(1),
        Node::Sequence(items) => nodes_tree_len(items),
        Node::Map(entries) => entries
            .iter()
            .map(|(_, node)| below(node))
            .fold(object_len(entries.len()), usize::saturating_add),
        Node::Object { properties, .. } => {
            object_len(3).saturating_add(fields_tree_len(properties))
        }
        Node::EnumCase { .. }
        | Node::Class { .. }
        | Node::Redacted
        | Node::Cycle { .. }
        | Node::Frame { .. } => object_len(3),
        Node::Callable { .. } | Node::Elided(_) => object_len(1).saturating_add(object_len(3)),
        Node::Span { .. } => object_len(1).saturating_add(object_len(10)),
    }
}

/// A record's `fields` as the JSON object text a log line writes, keys in the order given.
///
/// [`fields`] builds a `serde_json::Map`, which sorts its keys. A reader that hands the
/// fields back to a program (`Core\Test\LogRecord::fields`) needs the order the log line has.
#[must_use]
pub fn fields_text(fields: &[(String, Node)]) -> String {
    serde_json::to_string(&AsFields(fields)).unwrap_or_else(|_| String::from("{}"))
}

/// A whole [`Record`]: its envelope's keys, then its own nodes.
struct AsRecord<'a> {
    /// The record.
    record: &'a Record,
    /// Whether the keys of this one occurrence are written, which
    /// [`write_identity`] leaves out.
    occurrence: bool,
}

impl<'a> AsRecord<'a> {
    /// Every key of `record`.
    fn whole(record: &'a Record) -> Self {
        Self {
            record,
            occurrence: true,
        }
    }
}

impl Serialize for AsRecord<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let Envelope {
            ts,
            level,
            message,
            request_id,
            trace_id,
            span_id,
            source,
            count,
            fields,
        } = &self.record.envelope;
        let mut map = ser.serialize_map(None)?;
        if let Some(ts) = ts
            && self.occurrence
        {
            map.serialize_entry("ts", ts)?;
        }
        map.serialize_entry("level", level.name())?;
        if let Some(message) = message {
            map.serialize_entry("msg", message.as_str())?;
        }
        if self.occurrence {
            if let Some(request_id) = request_id {
                map.serialize_entry("request_id", request_id)?;
            }
            if let Some(trace_id) = trace_id {
                map.serialize_entry("trace_id", trace_id)?;
            }
            if let Some(span_id) = span_id {
                map.serialize_entry("span_id", span_id)?;
            }
        }
        if let Some(source) = source {
            map.serialize_entry("source", &AsSource(source))?;
        }
        if let Some(count) = count
            && self.occurrence
        {
            map.serialize_entry("count", count)?;
        }
        if !fields.is_empty() {
            map.serialize_entry("fields", &AsFields(fields))?;
        }
        if !self.record.nodes.is_empty() {
            map.serialize_entry("nodes", &AsNodes(&self.record.nodes))?;
        }
        map.end()
    }
}

/// `rule:errors/diagnostic-record`'s `source` — file, line, and the enclosing member when there is
/// one.
struct AsSource<'a>(&'a Source);

impl Serialize for AsSource<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let mut map = ser.serialize_map(None)?;
        map.serialize_entry("file", &self.0.file)?;
        map.serialize_entry("line", &self.0.line)?;
        if let Some(member) = &self.0.member {
            map.serialize_entry("member", member)?;
        }
        map.end()
    }
}

/// Named nodes under their own names — the envelope's `fields` and an
/// [`Node::Object`]'s properties, which are the same shape.
struct AsFields<'a>(&'a [(String, Node)]);

impl Serialize for AsFields<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let mut map = ser.serialize_map(Some(self.0.len()))?;
        for (name, node) in self.0 {
            map.serialize_entry(name, &AsNode(node))?;
        }
        map.end()
    }
}

/// A [`Node::Map`]'s entries, whose keys are [`Rendered`] rather than plain
/// text because a key is a value too and `rule:errors/record-transformations`
/// substitutes it like one.
struct AsEntries<'a>(&'a [(Rendered, Node)]);

impl Serialize for AsEntries<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let mut map = ser.serialize_map(Some(self.0.len()))?;
        for (key, node) in self.0 {
            map.serialize_entry(key.as_str(), &AsNode(node))?;
        }
        map.end()
    }
}

/// A run of nodes as a JSON array.
struct AsNodes<'a>(&'a [Node]);

impl Serialize for AsNodes<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let mut seq = ser.serialize_seq(Some(self.0.len()))?;
        for node in self.0 {
            seq.serialize_element(&AsNode(node))?;
        }
        seq.end()
    }
}

/// One node, under the module doc's rules: the closest JSON value, or a
/// one-key `$`-tagged object where JSON has no value for the kind.
struct AsNode<'a>(&'a Node);

impl Serialize for AsNode<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Node::Scalar(scalar) => AsScalar(scalar).serialize(ser),
            Node::Sequence(items) => AsNodes(items).serialize(ser),
            Node::Map(entries) => AsEntries(entries).serialize(ser),
            Node::Object {
                class,
                id,
                properties,
            } => {
                let mut map = ser.serialize_map(None)?;
                map.serialize_entry("$class", class)?;
                if let Some(id) = id {
                    map.serialize_entry("$id", id)?;
                }
                map.serialize_entry("$properties", &AsFields(properties))?;
                map.end()
            }
            Node::EnumCase { enum_name, case } => {
                tagged(ser, "$enum", &format!("{enum_name}::{case}"))
            }
            // `$class` alone is an object's key, so a class value has a key of its own.
            Node::Class { name } => tagged(ser, "$classValue", name),
            Node::Callable { parameters } => {
                let mut map = ser.serialize_map(Some(1))?;
                map.serialize_entry("$callable", &Parameters(*parameters))?;
                map.end()
            }
            Node::Redacted => tagged(ser, "$redacted", &true),
            Node::Elided(elision) => tagged(ser, "$elided", &AsElision(elision)),
            Node::Cycle { id } => tagged(ser, "$cycle", id),
            Node::Span { .. } => {
                let mut map = ser.serialize_map(Some(1))?;
                map.serialize_entry("$span", &AsSpan(self.0))?;
                map.end()
            }
            Node::Frame {
                function,
                file,
                line,
                ..
            } => {
                let mut map = ser.serialize_map(None)?;
                map.serialize_entry("function", function.as_str())?;
                if let Some(file) = file {
                    map.serialize_entry("file", file)?;
                }
                if let Some(line) = line {
                    map.serialize_entry("line", line)?;
                }
                map.end()
            }
        }
    }
}

/// A callable's declared arity, which is all a node carries of one.
struct Parameters(usize);

impl Serialize for Parameters {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let mut map = ser.serialize_map(Some(1))?;
        map.serialize_entry("parameters", &self.0)?;
        map.end()
    }
}

/// A [`Node::Span`]'s parts, `source` omitted where the node has none.
struct AsSpan<'a>(&'a Node);

impl Serialize for AsSpan<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let Node::Span {
            file,
            line,
            column,
            end_line,
            end_column,
            offset,
            end_offset,
            primary,
            label,
            source,
        } = self.0
        else {
            unreachable!("AsSpan is only built over a Node::Span");
        };
        let mut map = ser.serialize_map(None)?;
        map.serialize_entry("file", file)?;
        map.serialize_entry("line", line)?;
        map.serialize_entry("column", column)?;
        map.serialize_entry("end_line", end_line)?;
        map.serialize_entry("end_column", end_column)?;
        map.serialize_entry("offset", offset)?;
        map.serialize_entry("end_offset", end_offset)?;
        map.serialize_entry("primary", primary)?;
        map.serialize_entry("label", label.as_str())?;
        if let Some(source) = source {
            map.serialize_entry("source", source.as_str())?;
        }
        map.end()
    }
}

/// What was cut and how much of it — `rule:errors/record-transformations`'s shapes, each naming
/// its own kind so a reader never has to infer it from which keys are present.
struct AsElision<'a>(&'a Elision);

impl Serialize for AsElision<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let mut map = ser.serialize_map(None)?;
        match self.0 {
            Elision::Depth => map.serialize_entry("cut", "depth")?,
            Elision::Full => map.serialize_entry("cut", "full")?,
            Elision::Entries { total, cut } => {
                map.serialize_entry("cut", "entries")?;
                map.serialize_entry("total", total)?;
                map.serialize_entry("entries", cut)?;
            }
            Elision::Text { kept, cut } => {
                map.serialize_entry("cut", "text")?;
                map.serialize_entry("kept", kept.as_str())?;
                map.serialize_entry("bytes", cut)?;
            }
        }
        map.end()
    }
}

/// One scalar as the JSON value closest to the Novis type it is tagged with.
struct AsScalar<'a>(&'a Scalar);

impl Serialize for AsScalar<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Scalar::Null => ser.serialize_unit(),
            Scalar::Bool(value) => ser.serialize_bool(*value),
            Scalar::Int(value) => ser.serialize_i64(*value),
            Scalar::Uint(value) => ser.serialize_u64(*value),
            // JSON has no spelling for a non-finite float and `serde_json`
            // refuses one rather than inventing it, so this is the one place a
            // scalar's own value decides its shape.
            Scalar::Float(value) if value.is_finite() => ser.serialize_f64(*value),
            Scalar::Float(value) => tagged(ser, "$float", non_finite(*value)),
            Scalar::Decimal(text) => tagged(ser, "$decimal", text),
            Scalar::Str { text, .. } => ser.serialize_str(text.as_str()),
            Scalar::Bytes(bytes) => tagged(ser, "$bytes", &crate::hex(bytes)),
        }
    }
}

/// A one-key object under a `$`-prefixed tag — the module doc's tagging rule,
/// in one place so every kind that needs it is spelled the same way.
fn tagged<S: Serializer, T: Serialize + ?Sized>(
    ser: S,
    tag: &'static str,
    value: &T,
) -> Result<S::Ok, S::Error> {
    let mut map = ser.serialize_map(Some(1))?;
    map.serialize_entry(tag, value)?;
    map.end()
}

/// How a float JSON cannot carry is named. `inf` and `NaN` are the spellings
/// every JSON-adjacent format that admits them at all already uses.
fn non_finite(value: f64) -> &'static str {
    if value.is_nan() {
        "NaN"
    } else if value.is_sign_positive() {
        "inf"
    } else {
        "-inf"
    }
}

#[cfg(test)]
mod tests {
    use super::{fields_text, line, render};
    use crate::{Elision, Level, Node, Record, Rendered, Scalar};

    /// `fields_text` keeps the keys in the order given, as a log line does,
    /// where a `serde_json::Map` would sort them.
    #[test]
    fn fields_text_keeps_the_order_the_fields_were_given() {
        let fields = vec![
            ("order".to_owned(), Node::Scalar(Scalar::Int(42))),
            ("total".to_owned(), Node::Scalar(Scalar::Float(19.5))),
            ("customer".to_owned(), Node::Scalar(Scalar::Int(7))),
        ];
        assert_eq!(
            fields_text(&fields),
            r#"{"order":42,"total":19.5,"customer":7}"#
        );
    }

    /// The envelope's unconditional key is `level` and nothing else, and the
    /// line ends where JSON Lines needs it to.
    #[test]
    fn an_empty_record_is_its_level_and_a_newline() {
        let record = Record::at(Level::Critical);
        assert_eq!(line(&record), "{\"level\":\"critical\"}\n");
    }

    /// Each kind JSON has no value for takes its own `$` tag, and a scalar it
    /// does have one for takes none.
    #[test]
    fn a_kind_json_cannot_carry_is_tagged_and_one_it_can_is_not() {
        for (node, want) in [
            (Node::Scalar(Scalar::Int(7)), "7"),
            (Node::Scalar(Scalar::Float(1.5)), "1.5"),
            (Node::Scalar(Scalar::Float(f64::NAN)), r#"{"$float":"NaN"}"#),
            (
                Node::Scalar(Scalar::Decimal("1.50".to_owned())),
                r#"{"$decimal":"1.50"}"#,
            ),
            (
                Node::Scalar(Scalar::Bytes(b"text".to_vec())),
                r#"{"$bytes":"74657874"}"#,
            ),
            (Node::Redacted, r#"{"$redacted":true}"#),
            (Node::Cycle { id: 3 }, r#"{"$cycle":3}"#),
            (
                Node::Elided(Elision::Depth),
                r#"{"$elided":{"cut":"depth"}}"#,
            ),
            (
                Node::EnumCase {
                    enum_name: "Level".to_owned(),
                    case: "Info".to_owned(),
                },
                r#"{"$enum":"Level::Info"}"#,
            ),
            (
                Node::Class {
                    name: "Circle".to_owned(),
                },
                r#"{"$classValue":"Circle"}"#,
            ),
        ] {
            let mut record = Record::at(Level::Debug);
            record.envelope.fields.push(("f".to_owned(), node));
            assert_eq!(
                render(&record),
                format!("{{\"level\":\"debug\",\"fields\":{{\"f\":{want}}}}}")
            );
        }
    }

    /// `rule:errors/record-transformations`' substitution is in the model, so
    /// the rendering inherits it: a
    /// message's control bytes are already Control Pictures by the time this
    /// sees them, while `LF` — which `rule:tooling/terminal-output-is-a-sink` passes through — is JSON's
    /// own escape and cannot forge a second line.
    #[test]
    fn a_messages_control_bytes_arrive_substituted() {
        let mut record = Record::at(Level::Info);
        record.envelope.message = Some(Rendered::new("a\nb\u{1}c"));
        assert_eq!(
            render(&record),
            "{\"level\":\"info\",\"msg\":\"a\\nb\u{2401}c\"}"
        );
    }
}
