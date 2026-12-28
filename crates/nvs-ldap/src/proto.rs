//! LDAPv3's messages as this client sends and reads them: bind, unbind, search, the four writes, compare, the extended operation, controls, and the filter, encoded straight to BER
//!
//! RFC 4511 § 4 is the grammar. Only the operations [`crate::Connection`]
//! performs are encoded, and an incoming message whose operation this client
//! never asked for is [`Op::Other`], which the connection refuses.
//!
//! **A [`Filter`] is encoded from its tree, with no text step.** RFC 4515's
//! string form exists for people typing filters; a client that renders one and
//! has the server parse it back is where filter injection comes from. A value
//! is an octet string inside the element its tree position names, so no value
//! can change the filter's structure whatever bytes it holds. [`Filter::to_text`]
//! renders that form for a log, from the tree, and nothing sends it.

use std::collections::HashSet;
use std::fmt;

use nvs_runtime::budget::{affords, table_bytes};

use crate::afford::{self, Text};
use crate::ber::{self, Reader, Writer, tag};
use crate::conn::beyond_memory;
use crate::error::{Error, Kind};

/// The StartTLS extended operation (RFC 4511 § 4.14).
pub const START_TLS: &str = "1.3.6.1.4.1.1466.20037";
/// The "Who am I?" extended operation (RFC 4532).
pub const WHO_AM_I: &str = "1.3.6.1.4.1.4203.1.11.3";
/// The notice of disconnection a server sends with message ID 0 (RFC 4511 § 4.4.1).
pub const NOTICE_OF_DISCONNECTION: &str = "1.3.6.1.4.1.1466.20036";
/// The simple paged results control (RFC 2696).
pub const PAGED_RESULTS: &str = "1.2.840.113556.1.4.319";
/// The server side sort request control (RFC 2891).
pub const SORT_REQUEST: &str = "1.2.840.113556.1.4.473";
/// The virtual list view request control (draft-ietf-ldapext-ldapv3-vlv-09).
pub const VLV_REQUEST: &str = "2.16.840.1.113730.3.4.9";
/// The virtual list view response control a server sends back.
pub const VLV_RESPONSE: &str = "2.16.840.1.113730.3.4.10";
/// AD's show deleted objects control, which has no value.
pub const SHOW_DELETED: &str = "1.2.840.113556.1.4.417";
/// AD's DirSync control, sent with a search and sent back with its answer
/// ([MS-ADTS] § 3.1.1.3.4.1.3).
pub const DIR_SYNC: &str = "1.2.840.113556.1.4.841";
/// DirSync's `LDAP_DIRSYNC_OBJECT_SECURITY` flag: the server returns what
/// the account may read, so an account without the replication right can sync.
const DIR_SYNC_OBJECT_SECURITY: i64 = 1;
/// The most bytes of entries one DirSync answer carries.
const DIR_SYNC_MAX_BYTES: i64 = 1 << 20;

/// How many levels of `and`, `or` and `not` one filter may nest. Reading,
/// writing and rendering a filter walk it with a stack on the heap, so no
/// depth exhausts the thread's stack there. The limit bounds what one filter
/// costs every walk, and the tree's drop, which still recurses once per level
/// in frames of a few words. No filter a person writes comes near it.
pub const MAX_FILTER_DEPTH: usize = 100;
/// What a filter nested past [`MAX_FILTER_DEPTH`] is told.
const TOO_DEEP: &str = "filters nest more than 100 levels deep";

const BIND_REQUEST: u8 = 0x60;
const BIND_RESPONSE: u8 = 0x61;
const UNBIND_REQUEST: u8 = 0x42;
const SEARCH_REQUEST: u8 = 0x63;
const SEARCH_ENTRY: u8 = 0x64;
const SEARCH_DONE: u8 = 0x65;
const SEARCH_REFERENCE: u8 = 0x73;
const MODIFY_REQUEST: u8 = 0x66;
const MODIFY_RESPONSE: u8 = 0x67;
const ADD_REQUEST: u8 = 0x68;
const ADD_RESPONSE: u8 = 0x69;
const DEL_REQUEST: u8 = 0x4a;
const DEL_RESPONSE: u8 = 0x6b;
const MODIFY_DN_REQUEST: u8 = 0x6c;
const MODIFY_DN_RESPONSE: u8 = 0x6d;
const COMPARE_REQUEST: u8 = 0x6e;
const COMPARE_RESPONSE: u8 = 0x6f;
const EXTENDED_REQUEST: u8 = 0x77;
const EXTENDED_RESPONSE: u8 = 0x78;
const CONTROLS: u8 = 0xa0;
const REFERRAL: u8 = 0xa3;

/// How far below its base a search reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// The base entry alone.
    Base,
    /// The base's direct children.
    One,
    /// The base and everything below it.
    Subtree,
}

/// A search filter, as a tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filter {
    /// Every filter in the list matches.
    And(Vec<Filter>),
    /// At least one filter in the list matches.
    Or(Vec<Filter>),
    /// The filter does not match.
    Not(Box<Filter>),
    /// The attribute has this value.
    Equal(String, Vec<u8>),
    /// The attribute has a value with these parts, in order.
    Substrings {
        /// The attribute.
        attribute: String,
        /// What the value starts with.
        initial: Option<Vec<u8>>,
        /// What it contains, in order, between the start and the end.
        any: Vec<Vec<u8>>,
        /// What it ends with.
        last: Option<Vec<u8>>,
    },
    /// The attribute has a value at or above this one.
    GreaterOrEqual(String, Vec<u8>),
    /// The attribute has a value at or below this one.
    LessOrEqual(String, Vec<u8>),
    /// The attribute has any value.
    Present(String),
    /// The attribute has a value approximately equal to this one.
    Approx(String, Vec<u8>),
    /// A matching rule applied to an attribute, such as AD's in-chain rule.
    Extensible {
        /// The matching rule's OID.
        rule: Option<String>,
        /// The attribute.
        attribute: Option<String>,
        /// The value the rule compares with.
        value: Vec<u8>,
        /// Whether the entry's DN components are matched too.
        dn_attributes: bool,
    },
    /// A filter already encoded by [`Filter::encode`], written out as it is.
    /// `Core\Ldap\Filter` keeps its filter this way, so a search sends the
    /// bytes it was built into.
    Encoded(Vec<u8>),
}

/// The attribute names of a filter, each once whatever its case.
#[derive(Default)]
struct Names {
    list: Vec<String>,
    seen: HashSet<String>,
}

impl Names {
    /// Adds `name` where it is new, and gives `false` where the request cannot afford it.
    fn add(&mut self, name: &str) -> bool {
        if !affords(name.len()) {
            return false;
        }
        let lower = name.to_ascii_lowercase();
        if self.seen.contains(&lower) {
            return true;
        }
        if self.seen.len() == self.seen.capacity()
            && !affords(table_bytes(self.seen.len() + 1, size_of::<String>()))
        {
            return false;
        }
        self.seen.insert(lower);
        if !afford::grow(&mut self.list, 1) {
            return false;
        }
        let Some(name) = afford::text(name) else {
            return false;
        };
        self.list.push(name);
        true
    }
}

impl Filter {
    /// The names of the attributes the filter tests, each once, in the order
    /// they first appear. An encoded filter that does not decode tests none.
    ///
    /// The list ends where the request's memory limit has no room for the next
    /// name. The refusal is recorded on the request, which ends with it.
    ///
    /// **What it spends:** a set with a second copy of each name, for the length
    /// of the call, so many names do not cost their square.
    #[must_use]
    pub fn attributes(&self) -> Vec<String> {
        // Depth first, left to right, with the filters still to visit on
        // `todo`. An `Encoded` filter decodes to a tree with no `Encoded` in
        // it, so `walk` calls itself at most once.
        fn walk(root: &Filter, out: &mut Names) {
            let mut todo = vec![root];
            while let Some(filter) = todo.pop() {
                if let Some(name) = tested(filter, &mut todo, out)
                    && !out.add(name)
                {
                    return;
                }
            }
        }
        fn tested<'f>(
            filter: &'f Filter,
            todo: &mut Vec<&'f Filter>,
            out: &mut Names,
        ) -> Option<&'f String> {
            Some(match filter {
                Filter::And(list) | Filter::Or(list) => {
                    todo.extend(list.iter().rev());
                    return None;
                }
                Filter::Not(inner) => {
                    todo.push(inner);
                    return None;
                }
                Filter::Encoded(bytes) => {
                    if let Ok(decoded) = Filter::from_ber(bytes) {
                        walk(&decoded, out);
                    }
                    return None;
                }
                Filter::Equal(name, _)
                | Filter::GreaterOrEqual(name, _)
                | Filter::LessOrEqual(name, _)
                | Filter::Approx(name, _)
                | Filter::Present(name)
                | Filter::Substrings {
                    attribute: name, ..
                } => name,
                Filter::Extensible { attribute, .. } => return attribute.as_ref(),
            })
        }
        let mut out = Names::default();
        walk(self, &mut out);
        out.list
    }

    /// Writes the filter's BER encoding.
    pub fn encode(&self, out: &mut Writer) {
        // Depth first, with what is left to write on `todo`: a filter, or the
        // end of an `and`, `or` or `not` whose body started at that offset.
        enum Step<'f> {
            Write(&'f Filter),
            Close(u8, usize),
        }
        let mut todo = vec![Step::Write(self)];
        while let Some(step) = todo.pop() {
            if out.refused() {
                return;
            }
            let (tag, children) = match step {
                Step::Close(tag, start) => {
                    out.close(tag, start);
                    continue;
                }
                Step::Write(Self::And(all)) => (0xa0, all.as_slice()),
                Step::Write(Self::Or(any)) => (0xa1, any.as_slice()),
                Step::Write(Self::Not(inner)) => (0xa2, std::slice::from_ref(&**inner)),
                Step::Write(filter) => {
                    filter.encode_item(out);
                    continue;
                }
            };
            if !afford::grow(&mut todo, children.len() + 1) {
                return out.refuse();
            }
            todo.push(Step::Close(tag, out.open()));
            todo.extend(children.iter().rev().map(Step::Write));
        }
    }

    /// Writes one filter that is not an `and`, `or` or `not`. Those are
    /// [`Filter::encode`]'s, which is where this sends them.
    fn encode_item(&self, out: &mut Writer) {
        match self {
            Self::And(_) | Self::Or(_) | Self::Not(_) => self.encode(out),
            Self::Equal(attribute, value) => assertion(out, 0xa3, attribute, value),
            Self::Substrings {
                attribute,
                initial,
                any,
                last,
            } => out.constructed(0xa4, |sub| {
                sub.octets(tag::OCTET_STRING, attribute.as_bytes());
                sub.constructed(tag::SEQUENCE, |parts| {
                    if let Some(initial) = initial {
                        parts.octets(0x80, initial);
                    }
                    for middle in any {
                        parts.octets(0x81, middle);
                    }
                    if let Some(last) = last {
                        parts.octets(0x82, last);
                    }
                });
            }),
            Self::GreaterOrEqual(attribute, value) => assertion(out, 0xa5, attribute, value),
            Self::LessOrEqual(attribute, value) => assertion(out, 0xa6, attribute, value),
            Self::Present(attribute) => out.octets(0x87, attribute.as_bytes()),
            Self::Approx(attribute, value) => assertion(out, 0xa8, attribute, value),
            Self::Extensible {
                rule,
                attribute,
                value,
                dn_attributes,
            } => out.constructed(0xa9, |ext| {
                if let Some(rule) = rule {
                    ext.octets(0x81, rule.as_bytes());
                }
                if let Some(attribute) = attribute {
                    ext.octets(0x82, attribute.as_bytes());
                }
                ext.octets(0x83, value);
                if *dn_attributes {
                    ext.boolean(0x84, true);
                }
            }),
            Self::Encoded(encoded) => out.raw(encoded),
        }
    }

    /// The filter's BER encoding, as [`Filter::Encoded`] keeps it, or no
    /// bytes where the request's memory limit has no room for it.
    #[must_use]
    pub fn to_ber(&self) -> Vec<u8> {
        let mut out = Writer::new();
        self.encode(&mut out);
        out.into_bytes()
    }

    /// The filter one [`Filter::to_ber`] encoding holds, read back as a tree.
    /// An [`Filter::Encoded`] inside it comes back as the tree it encodes.
    ///
    /// # Errors
    ///
    /// [`Kind::Protocol`] for bytes that are not exactly one filter element,
    /// and [`Kind::SizeLimitExceeded`] for a tree larger than the request's
    /// memory limit.
    pub fn from_ber(bytes: &[u8]) -> Result<Self, Error> {
        let mut reader = Reader::new(bytes);
        let filter = Self::from_element(reader.element()?)?;
        if !reader.is_empty() {
            return Err(bad_filter("bytes after the filter"));
        }
        Ok(filter)
    }

    /// How many levels of `and`, `or` and `not` one encoded filter nests, a
    /// filter with none of them being 1. The walk reads headers and copies
    /// nothing.
    ///
    /// # Errors
    ///
    /// [`Kind::Protocol`] for bytes that are not a filter, or for a filter
    /// nested deeper than [`MAX_FILTER_DEPTH`], which the walk stops at.
    pub fn depth_of(encoded: &[u8]) -> Result<usize, Error> {
        // One reader per open `and`, `or` and `not`, over its children left.
        let mut open: Vec<Reader<'_>> = Vec::new();
        let mut deepest = 0;
        let mut next = Reader::new(encoded).element()?;
        loop {
            let depth = open.len() + 1;
            if depth > MAX_FILTER_DEPTH {
                return Err(bad_filter(TOO_DEEP));
            }
            deepest = deepest.max(depth);
            if matches!(next.tag, 0xa0..=0xa2) {
                open.push(Reader::new(next.body));
            }
            next = loop {
                let Some(children) = open.last_mut() else {
                    return Ok(deepest);
                };
                if children.is_empty() {
                    open.pop();
                } else {
                    break children.element()?;
                }
            };
        }
    }

    /// The tree one element encodes, read depth first with one entry on
    /// `open` per `and`, `or` and `not` whose children are still being read.
    fn from_element(root: ber::Tlv<'_>) -> Result<Self, Error> {
        struct Open<'b> {
            tag: u8,
            children: Reader<'b>,
            read: Vec<Filter>,
        }
        let mut open: Vec<Open<'_>> = Vec::new();
        let mut next = root;
        loop {
            if open.len() + 1 > MAX_FILTER_DEPTH {
                return Err(bad_filter(TOO_DEEP));
            }
            let mut done = if matches!(next.tag, 0xa0..=0xa2) {
                open.push(Open {
                    tag: next.tag,
                    children: Reader::new(next.body),
                    read: Vec::new(),
                });
                None
            } else {
                Some(Self::from_item(next)?)
            };
            next = loop {
                let Some(top) = open.last_mut() else {
                    // `open` empties only once the root is read.
                    return done.ok_or_else(|| bad_filter("no filter"));
                };
                if let Some(filter) = done.take() {
                    push(&mut top.read, filter)?;
                }
                if !top.children.is_empty() {
                    break top.children.element()?;
                }
                let Some(Open { tag, mut read, .. }) = open.pop() else {
                    continue;
                };
                done = Some(match tag {
                    0xa0 => Self::And(read),
                    0xa1 => Self::Or(read),
                    _ => match (read.pop(), read.is_empty()) {
                        (Some(one), true) => Self::Not(Box::new(one)),
                        _ => return Err(bad_filter("a `not` without exactly one filter")),
                    },
                });
            };
        }
    }

    /// The filter one element encodes that is not an `and`, `or` or `not`.
    fn from_item(element: ber::Tlv<'_>) -> Result<Self, Error> {
        let pair = |body: &[u8]| -> Result<(String, Vec<u8>), Error> {
            let mut ava = Reader::new(body);
            let attribute = copied_text(ava.expect(tag::OCTET_STRING)?)?;
            let value = copied(ava.expect(tag::OCTET_STRING)?)?;
            Ok((attribute, value))
        };
        let body = element.body;
        Ok(match element.tag {
            0xa3 => pair(body).map(|(a, v)| Self::Equal(a, v))?,
            0xa4 => {
                let mut sub = Reader::new(body);
                let attribute = copied_text(sub.expect(tag::OCTET_STRING)?)?;
                let mut parts = Reader::new(sub.expect(tag::SEQUENCE)?);
                let (mut initial, mut any, mut last) = (None, Vec::new(), None);
                while !parts.is_empty() {
                    let part = parts.element()?;
                    match part.tag {
                        0x80 => initial = Some(copied(part.body)?),
                        0x81 => push(&mut any, copied(part.body)?)?,
                        0x82 => last = Some(copied(part.body)?),
                        _ => return Err(bad_filter("a substring part with an unknown tag")),
                    }
                }
                Self::Substrings {
                    attribute,
                    initial,
                    any,
                    last,
                }
            }
            0xa5 => pair(body).map(|(a, v)| Self::GreaterOrEqual(a, v))?,
            0xa6 => pair(body).map(|(a, v)| Self::LessOrEqual(a, v))?,
            0x87 => Self::Present(copied_text(body)?),
            0xa8 => pair(body).map(|(a, v)| Self::Approx(a, v))?,
            0xa9 => {
                let mut ext = Reader::new(body);
                let rule = ext.optional(0x81)?.map(copied_text).transpose()?;
                let attribute = ext.optional(0x82)?.map(copied_text).transpose()?;
                let value = copied(ext.expect(0x83)?)?;
                let dn_attributes = ext.optional(0x84)?.map(ber::boolean).transpose()?;
                Self::Extensible {
                    rule,
                    attribute,
                    value,
                    dn_attributes: dn_attributes.unwrap_or(false),
                }
            }
            _ => return Err(bad_filter("an element with an unknown tag")),
        })
    }

    /// The filter in RFC 4515's text form, such as `(&(objectClass=user)(cn=a\2a))`.
    /// A value's `*`, `(`, `)`, `\`, control characters and bytes that are not
    /// UTF-8 are written as `\` and two hex digits, so the text is one line and
    /// reads back as the same filter. The text is empty where the request's
    /// memory limit has no room for it.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = Text::default();
        self.write_text(&mut out);
        out.into_string()
    }

    /// The filter RFC 4515's text form writes, the way [`Filter::to_text`]
    /// renders it: `parse` of that text is the same filter. Every attribute
    /// and matching rule is checked by [`is_attribute_description`], and a
    /// value's `\` and two hex digits are the byte they name.
    ///
    /// # Errors
    ///
    /// A [`TextError`] naming the character the text stops being a filter at,
    /// or the one the request's memory limit stopped the read at.
    pub fn parse(text: &str) -> Result<Self, TextError> {
        let mut parser = TextParser { text, at: 0 };
        let filter = parser.filter()?;
        if parser.at < text.len() {
            return Err(parser.error("there is text after the filter's last `)`"));
        }
        Ok(filter)
    }

    /// Writes the text depth first, with what is left to write on `todo`: a
    /// filter, or the `)` that ends an `and`, `or` or `not`.
    fn write_text(&self, out: &mut Text) {
        let mut todo = vec![Some(self)];
        while let Some(step) = todo.pop() {
            if out.refused() {
                return;
            }
            let (open, children) = match step {
                None => {
                    out.push(')');
                    continue;
                }
                Some(Self::And(all)) => ("(&", all.as_slice()),
                Some(Self::Or(any)) => ("(|", any.as_slice()),
                Some(Self::Not(inner)) => ("(!", std::slice::from_ref(&**inner)),
                Some(filter) => {
                    filter.write_item(out);
                    continue;
                }
            };
            out.push_str(open);
            if !afford::grow(&mut todo, children.len() + 1) {
                return out.refuse();
            }
            todo.push(None);
            todo.extend(children.iter().rev().map(Some));
        }
    }

    /// Writes the text of one filter that is not an `and`, `or` or `not`.
    /// Those are [`Filter::write_text`]'s, which is where this sends them.
    fn write_item(&self, out: &mut Text) {
        match self {
            Self::And(_) | Self::Or(_) | Self::Not(_) => self.write_text(out),
            Self::Equal(attribute, value) => text_assertion(out, attribute, "=", value),
            Self::Substrings {
                attribute,
                initial,
                any,
                last,
            } => {
                out.push('(');
                out.push_str(attribute);
                out.push('=');
                if let Some(initial) = initial {
                    escaped(out, initial);
                }
                out.push('*');
                for middle in any {
                    escaped(out, middle);
                    out.push('*');
                }
                if let Some(last) = last {
                    escaped(out, last);
                }
                out.push(')');
            }
            Self::GreaterOrEqual(attribute, value) => text_assertion(out, attribute, ">=", value),
            Self::LessOrEqual(attribute, value) => text_assertion(out, attribute, "<=", value),
            Self::Present(attribute) => {
                out.push('(');
                out.push_str(attribute);
                out.push_str("=*)");
            }
            Self::Approx(attribute, value) => text_assertion(out, attribute, "~=", value),
            Self::Extensible {
                rule,
                attribute,
                value,
                dn_attributes,
            } => {
                out.push('(');
                if let Some(attribute) = attribute {
                    out.push_str(attribute);
                }
                if *dn_attributes {
                    out.push_str(":dn");
                }
                if let Some(rule) = rule {
                    out.push(':');
                    out.push_str(rule);
                }
                out.push_str(":=");
                escaped(out, value);
                out.push(')');
            }
            // Only bytes [`Filter::to_ber`] wrote reach here, and those read
            // back. Bytes that do not are written as `(?)`, which no filter is.
            // A decoded tree has no `Encoded` in it, so this nests one call.
            Self::Encoded(encoded) => match Self::from_ber(encoded) {
                Ok(filter) => filter.write_text(out),
                Err(_) => out.push_str("(?)"),
            },
        }
    }
}

/// Why [`Filter::parse`] could not read a filter, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextError {
    /// The character the text stops being a filter at, counted from 1.
    pub position: usize,
    /// What is wrong there.
    pub reason: &'static str,
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at character {}, {}", self.position, self.reason)
    }
}

impl std::error::Error for TextError {}

/// RFC 4515 § 3's grammar, read left to right with no backtracking.
struct TextParser<'a> {
    text: &'a str,
    at: usize,
}

/// An `and`, `or` or `not` [`TextParser::filter`] has read the start of, and
/// the filters inside it read so far.
enum OpenText {
    List(fn(Vec<Filter>) -> Filter, Vec<Filter>),
    Not,
}

impl<'a> TextParser<'a> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn error(&self, reason: &'static str) -> TextError {
        self.error_at(self.at, reason)
    }

    fn error_at(&self, at: usize, reason: &'static str) -> TextError {
        let before = self.text.get(..at).unwrap_or(self.text);
        TextError {
            position: before.chars().count() + 1,
            reason,
        }
    }

    fn expect(&mut self, byte: u8, reason: &'static str) -> Result<(), TextError> {
        if self.peek() == Some(byte) {
            self.at += 1;
            Ok(())
        } else {
            Err(self.error(reason))
        }
    }

    /// `filter = "(" filtercomp ")"` and `filterlist = 1*filter`, read with
    /// one entry on `open` per `and`, `or` and `not` the text is inside.
    fn filter(&mut self) -> Result<Filter, TextError> {
        let mut open: Vec<OpenText> = Vec::new();
        loop {
            self.expect(b'(', "a filter starts with `(`")?;
            if open.len() + 1 > MAX_FILTER_DEPTH {
                // At the `(` that opened the filter one level too deep.
                return Err(self.error_at(self.at - 1, TOO_DEEP));
            }
            let make: fn(Vec<Filter>) -> Filter = match self.peek() {
                Some(b'&') => Filter::And,
                Some(b'|') => Filter::Or,
                Some(b'!') => {
                    self.at += 1;
                    open.push(OpenText::Not);
                    continue;
                }
                _ => {
                    let item = self.item()?;
                    if let Some(filter) = self.close(&mut open, item)? {
                        return Ok(filter);
                    }
                    continue;
                }
            };
            self.at += 1;
            if self.peek() != Some(b'(') {
                return Err(self.error("`&` and `|` are followed by one filter or more"));
            }
            open.push(OpenText::List(make, Vec::new()));
        }
    }

    /// Reads the `)` after `done` and after every filter it ends with it.
    /// That is the whole filter once `open` empties, and `None` when an
    /// `and` or `or` has another filter to read.
    fn close(
        &mut self,
        open: &mut Vec<OpenText>,
        mut done: Filter,
    ) -> Result<Option<Filter>, TextError> {
        loop {
            self.expect(b')', "a filter ends with `)`")?;
            match open.pop() {
                None => return Ok(Some(done)),
                Some(OpenText::Not) => done = Filter::Not(Box::new(done)),
                Some(OpenText::List(make, mut all)) => {
                    self.push(&mut all, done)?;
                    if self.peek() == Some(b'(') {
                        open.push(OpenText::List(make, all));
                        return Ok(None);
                    }
                    done = make(all);
                }
            }
        }
    }

    /// Adds `item` to `list`, once the request can afford the room.
    fn push<T>(&self, list: &mut Vec<T>, item: T) -> Result<(), TextError> {
        if !afford::grow(list, 1) {
            return Err(self.error(afford::TOO_LARGE));
        }
        list.push(item);
        Ok(())
    }

    /// Everything up to the next character that ends a name.
    fn word(&mut self) -> &'a str {
        let start = self.at;
        while let Some(b) = self.peek() {
            if matches!(b, b'=' | b'~' | b'<' | b'>' | b':' | b'(' | b')' | b'*') {
                break;
            }
            self.at += 1;
        }
        &self.text[start..self.at]
    }

    fn attribute(&self, at: usize, name: &str) -> Result<String, TextError> {
        if is_attribute_description(name) {
            self.copied(name)
        } else {
            Err(self.error_at(at, "this is not an attribute name"))
        }
    }

    /// A copy of `name`, once the request can afford it.
    fn copied(&self, name: &str) -> Result<String, TextError> {
        afford::text(name).ok_or_else(|| self.error(afford::TOO_LARGE))
    }

    /// `item = simple / present / substring / extensible`.
    fn item(&mut self) -> Result<Filter, TextError> {
        let start = self.at;
        let name = self.word();
        if self.peek() == Some(b':') {
            let attribute = if name.is_empty() {
                None
            } else {
                Some(self.attribute(start, name)?)
            };
            return self.extensible(attribute);
        }
        let attribute = self.attribute(start, name)?;
        let make: fn(String, Vec<u8>) -> Filter = match self.peek() {
            Some(b'=') => {
                self.at += 1;
                return self.equality(attribute);
            }
            Some(b'~') => Filter::Approx,
            Some(b'>') => Filter::GreaterOrEqual,
            Some(b'<') => Filter::LessOrEqual,
            _ => {
                return Err(self.error("an attribute is followed by `=`, `~=`, `>=`, `<=` or `:`"));
            }
        };
        self.at += 1;
        self.expect(b'=', "`~`, `>` and `<` are followed by `=`")?;
        Ok(make(attribute, self.whole_value()?))
    }

    /// What follows `attribute=`: a value, `*`, or parts joined by `*`.
    fn equality(&mut self, attribute: String) -> Result<Filter, TextError> {
        let mut parts = vec![self.value()?];
        while self.peek() == Some(b'*') {
            if parts.len() > 1 && parts.last().is_some_and(Vec::is_empty) {
                return Err(self.error("two `*` have nothing between them"));
            }
            self.at += 1;
            let part = self.value()?;
            self.push(&mut parts, part)?;
        }
        if parts.len() == 1 {
            return Ok(Filter::Equal(attribute, parts.remove(0)));
        }
        if parts.len() == 2 && parts.iter().all(Vec::is_empty) {
            return Ok(Filter::Present(attribute));
        }
        let last = parts.pop().filter(|part| !part.is_empty());
        let initial = Some(parts.remove(0)).filter(|part| !part.is_empty());
        Ok(Filter::Substrings {
            attribute,
            initial,
            any: parts,
            last,
        })
    }

    /// `extensible`, from its first `:` to the end of its value.
    fn extensible(&mut self, attribute: Option<String>) -> Result<Filter, TextError> {
        let mut dn_attributes = false;
        let mut rule = None;
        loop {
            self.expect(b':', "a matching rule is followed by `:=`")?;
            if self.peek() == Some(b'=') {
                self.at += 1;
                break;
            }
            let start = self.at;
            let word = self.word();
            if word.eq_ignore_ascii_case("dn") && !dn_attributes && rule.is_none() {
                dn_attributes = true;
            } else if rule.is_none() && !word.contains(';') && is_attribute_description(word) {
                rule = Some(self.copied(word)?);
            } else {
                return Err(self.error_at(start, "this is not `dn` or a matching rule"));
            }
        }
        if attribute.is_none() && rule.is_none() {
            return Err(self.error("a match with no attribute needs a matching rule"));
        }
        Ok(Filter::Extensible {
            rule,
            attribute,
            value: self.whole_value()?,
            dn_attributes,
        })
    }

    /// A value that may not hold a `*`.
    fn whole_value(&mut self) -> Result<Vec<u8>, TextError> {
        let value = self.value()?;
        if self.peek() == Some(b'*') {
            return Err(self.error("a `*` in this value is written `\\2a`"));
        }
        Ok(value)
    }

    /// `valueencoding`, up to the `)` or `*` that ends it.
    fn value(&mut self) -> Result<Vec<u8>, TextError> {
        let mut out = Vec::new();
        loop {
            match self.peek() {
                None | Some(b')' | b'*') => return Ok(out),
                Some(b'(') => return Err(self.error("a `(` in a value is written `\\28`")),
                Some(0) => return Err(self.error("a NUL byte in a value is written `\\00`")),
                Some(b'\\') => {
                    let hex = self
                        .text
                        .get(self.at + 1..self.at + 3)
                        .filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
                        .and_then(|hex| u8::from_str_radix(hex, 16).ok());
                    let Some(byte) = hex else {
                        return Err(self.error("a `\\` in a value is followed by two hex digits"));
                    };
                    self.push(&mut out, byte)?;
                    self.at += 3;
                }
                Some(byte) => {
                    self.push(&mut out, byte)?;
                    self.at += 1;
                }
            }
        }
    }
}

fn bad_filter(what: &str) -> Error {
    Error::new(
        Kind::Protocol,
        format!("a filter's encoding is malformed: {what}"),
    )
}

/// A copy of a part of a filter's encoding, once the request can afford it.
fn copied(body: &[u8]) -> Result<Vec<u8>, Error> {
    afford::bytes(body).ok_or_else(|| beyond_memory("the filter"))
}

/// [`copied`] for a part that is text.
fn copied_text(body: &[u8]) -> Result<String, Error> {
    if !nvs_runtime::budget::affords(body.len()) {
        return Err(beyond_memory("the filter"));
    }
    text(body)
}

fn text_assertion(out: &mut Text, attribute: &str, operator: &str, value: &[u8]) {
    out.push('(');
    out.push_str(attribute);
    out.push_str(operator);
    escaped(out, value);
    out.push(')');
}

/// `value` as RFC 4515 § 3 writes an assertion value: UTF-8 as it is, and
/// every byte that would end or open a filter, every control character and
/// every byte that is not UTF-8 as `\` and two hex digits.
fn escaped(out: &mut Text, value: &[u8]) {
    use std::fmt::Write as _;
    for chunk in value.utf8_chunks() {
        for c in chunk.valid().chars() {
            if matches!(c, '*' | '(' | ')' | '\\') || c.is_control() {
                let mut buf = [0; 4];
                for byte in c.encode_utf8(&mut buf).bytes() {
                    let _ = write!(out, "\\{byte:02x}");
                }
            } else {
                out.push(c);
            }
        }
        for byte in chunk.invalid() {
            let _ = write!(out, "\\{byte:02x}");
        }
    }
}

/// Whether `name` is an attribute description as RFC 4512 § 2.5 writes one:
/// a name (`cn`, `msDS-User-Account-Control-Computed`) or a numeric OID
/// (`2.5.4.3`), then any number of `;option`s (`cn;lang-en`). An attribute
/// name is sent as the program wrote it, so nothing else may reach the wire.
#[must_use]
pub fn is_attribute_description(name: &str) -> bool {
    let mut parts = name.split(';');
    let kind = parts.next().unwrap_or_default();
    let keystring = |text: &str| {
        let mut chars = text.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    let number = |text: &str| {
        !text.is_empty()
            && text.bytes().all(|b| b.is_ascii_digit())
            && (text.len() == 1 || !text.starts_with('0'))
    };
    let numeric_oid = |text: &str| text.contains('.') && text.split('.').all(number);
    (keystring(kind) || numeric_oid(kind))
        && parts.all(|option| {
            !option.is_empty()
                && option
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

fn assertion(out: &mut Writer, tag: u8, attribute: &str, value: &[u8]) {
    out.constructed(tag, |ava| {
        ava.octets(tag::OCTET_STRING, attribute.as_bytes());
        ava.octets(tag::OCTET_STRING, value);
    });
}

/// A control attached to a request or sent back with a response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    /// The control's OID.
    pub oid: String,
    /// Whether the server must refuse the operation if it does not support this control.
    pub critical: bool,
    /// The control's value, which its OID defines.
    pub value: Option<Vec<u8>>,
}

impl Control {
    /// The paged results control asking for `size` entries after `cookie`.
    #[must_use]
    pub fn paged(size: u32, cookie: &[u8]) -> Self {
        let mut value = Writer::new();
        value.constructed(tag::SEQUENCE, |seq| {
            seq.integer(tag::INTEGER, i64::from(size));
            seq.octets(tag::OCTET_STRING, cookie);
        });
        Self {
            oid: PAGED_RESULTS.to_owned(),
            critical: true,
            value: Some(value.into_bytes()),
        }
    }

    /// The cookie of a paged results control a server sent back, which is
    /// empty on the last page.
    ///
    /// # Errors
    ///
    /// [`Kind::Protocol`] for a value that is not the RFC 2696 shape.
    pub fn paged_cookie(&self) -> Result<Vec<u8>, Error> {
        let value = self.value.as_deref().unwrap_or_default();
        let mut outer = Reader::new(value);
        let mut seq = Reader::new(outer.expect(tag::SEQUENCE)?);
        seq.expect(tag::INTEGER)?;
        Ok(seq.expect(tag::OCTET_STRING)?.to_vec())
    }

    /// The sort control on one key, `sort.attribute`, with the server's own
    /// ordering rule for it.
    #[must_use]
    pub fn sort(sort: &Sort<'_>) -> Self {
        let mut value = Writer::new();
        value.constructed(tag::SEQUENCE, |keys| {
            keys.constructed(tag::SEQUENCE, |key| {
                key.octets(tag::OCTET_STRING, sort.attribute.as_bytes());
                if sort.descending {
                    // `reverseOrder [1] BOOLEAN DEFAULT FALSE`.
                    key.boolean(0x81, true);
                }
            });
        });
        Self {
            oid: SORT_REQUEST.to_owned(),
            critical: true,
            value: Some(value.into_bytes()),
        }
    }

    /// The virtual list view control asking for `window.count` entries of the
    /// sorted result, starting after the first `window.offset`.
    #[must_use]
    pub fn window(window: Window) -> Self {
        let mut value = Writer::new();
        value.constructed(tag::SEQUENCE, |vlv| {
            vlv.integer(tag::INTEGER, 0);
            vlv.integer(tag::INTEGER, i64::from(window.count.max(1)) - 1);
            // `byOffset [0] SEQUENCE`: the offset counts from 1, and a
            // `contentCount` of 0 says the client has no estimate of its own.
            vlv.constructed(0xA0, |by_offset| {
                by_offset.integer(tag::INTEGER, i64::from(window.offset) + 1);
                by_offset.integer(tag::INTEGER, 0);
            });
        });
        Self {
            oid: VLV_REQUEST.to_owned(),
            critical: true,
            value: Some(value.into_bytes()),
        }
    }

    /// The control that makes a search include deleted entries, which AD
    /// keeps as tombstones under `CN=Deleted Objects` until they expire.
    #[must_use]
    pub fn show_deleted() -> Self {
        Self {
            oid: SHOW_DELETED.to_owned(),
            critical: true,
            value: None,
        }
    }

    /// The DirSync control asking for the entries changed since `cookie`. An
    /// empty cookie asks for every entry.
    #[must_use]
    pub fn dir_sync(cookie: &[u8]) -> Self {
        let mut value = Writer::new();
        value.constructed(tag::SEQUENCE, |sync| {
            sync.integer(tag::INTEGER, DIR_SYNC_OBJECT_SECURITY);
            sync.integer(tag::INTEGER, DIR_SYNC_MAX_BYTES);
            sync.octets(tag::OCTET_STRING, cookie);
        });
        Self {
            oid: DIR_SYNC.to_owned(),
            critical: true,
            value: Some(value.into_bytes()),
        }
    }

    /// Whether a DirSync answer has more entries to ask for, and the cookie
    /// to ask with.
    ///
    /// # Errors
    ///
    /// [`Kind::Protocol`] for a value that is not the [MS-ADTS] shape.
    pub fn dir_sync_answer(&self) -> Result<(bool, Vec<u8>), Error> {
        let value = self.value.as_deref().unwrap_or_default();
        let mut outer = Reader::new(value);
        let mut seq = Reader::new(outer.expect(tag::SEQUENCE)?);
        let more = ber::integer(seq.expect(tag::INTEGER)?)? != 0;
        seq.expect(tag::INTEGER)?;
        Ok((more, seq.expect(tag::OCTET_STRING)?.to_vec()))
    }

    /// The `contentCount` and the result code of a virtual list view
    /// response control: how many entries the whole sorted result has, and
    /// 0 when the server built the window.
    ///
    /// # Errors
    ///
    /// [`Kind::Protocol`] for a value that is not the draft's shape.
    pub fn window_total(&self) -> Result<(u32, u32), Error> {
        let value = self.value.as_deref().unwrap_or_default();
        let mut outer = Reader::new(value);
        let mut seq = Reader::new(outer.expect(tag::SEQUENCE)?);
        seq.expect(tag::INTEGER)?;
        let count = ber::integer(seq.expect(tag::INTEGER)?)?;
        let code = ber::integer(seq.expect(tag::ENUMERATED)?)?;
        let fit = |n: i64| {
            u32::try_from(n).map_err(|_| Error::new(Kind::Protocol, "a VLV count out of range"))
        };
        Ok((fit(count)?, fit(code)?))
    }
}

/// The one key a search is sorted on. AD sorts on one key only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort<'a> {
    /// The attribute the entries are sorted by.
    pub attribute: &'a str,
    /// Whether the largest value comes first.
    pub descending: bool,
}

/// A slice of a sorted search, which the server cuts out and sends in one
/// answer instead of pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    /// How many entries of the sorted result come before the slice.
    pub offset: u32,
    /// How many entries the slice has.
    pub count: u32,
}

/// An `LDAPMessage` with `op` as its operation, already encoded. No bytes
/// where the request's memory limit has no room for it, as for every request
/// this module encodes.
#[must_use]
pub fn message(id: i32, op: &[u8], controls: &[Control]) -> Vec<u8> {
    let mut out = Writer::new();
    out.constructed(tag::SEQUENCE, |msg| {
        msg.integer(tag::INTEGER, i64::from(id));
        msg.raw(op);
        if !controls.is_empty() {
            msg.constructed(CONTROLS, |list| {
                for control in controls {
                    list.constructed(tag::SEQUENCE, |one| {
                        one.octets(tag::OCTET_STRING, control.oid.as_bytes());
                        if control.critical {
                            one.boolean(tag::BOOLEAN, true);
                        }
                        if let Some(value) = &control.value {
                            one.octets(tag::OCTET_STRING, value);
                        }
                    });
                }
            });
        }
    });
    out.into_bytes()
}

/// A simple `BindRequest`, LDAP version 3.
#[must_use]
pub fn bind_request(name: &str, password: &[u8]) -> Vec<u8> {
    let mut out = Writer::new();
    out.constructed(BIND_REQUEST, |bind| {
        bind.integer(tag::INTEGER, 3);
        bind.octets(tag::OCTET_STRING, name.as_bytes());
        bind.octets(0x80, password);
    });
    out.into_bytes()
}

/// An `UnbindRequest`.
#[must_use]
pub fn unbind_request() -> Vec<u8> {
    let mut out = Writer::new();
    out.octets(UNBIND_REQUEST, &[]);
    out.into_bytes()
}

/// An `ExtendedRequest` naming `oid`, with no value.
#[must_use]
pub fn extended_request(oid: &str) -> Vec<u8> {
    let mut out = Writer::new();
    out.constructed(EXTENDED_REQUEST, |ext| ext.octets(0x80, oid.as_bytes()));
    out.into_bytes()
}

/// How one change of a Modify request changes its attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// Adds the values, which must not be there yet.
    Add,
    /// Removes the values, or every value when none is given.
    Remove,
    /// Replaces every value with these, or removes the attribute when none is given.
    Replace,
}

/// One change of a Modify request: what it does, to which attribute, with which values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// What it does.
    pub kind: ChangeKind,
    /// The attribute it changes.
    pub attribute: String,
    /// The values, in the form the server stores them.
    pub values: Vec<Vec<u8>>,
}

/// One attribute's name and values, the list a write sends.
fn partial_attribute(out: &mut Writer, attribute: &str, values: &[Vec<u8>]) {
    out.constructed(tag::SEQUENCE, |one| {
        one.octets(tag::OCTET_STRING, attribute.as_bytes());
        one.constructed(tag::SET, |set| {
            for value in values {
                set.octets(tag::OCTET_STRING, value);
            }
        });
    });
}

/// A `ModifyRequest` applying `changes` to `dn`, in order and as one.
#[must_use]
pub fn modify_request(dn: &str, changes: &[Change]) -> Vec<u8> {
    let mut out = Writer::new();
    out.constructed(MODIFY_REQUEST, |modify| {
        modify.octets(tag::OCTET_STRING, dn.as_bytes());
        modify.constructed(tag::SEQUENCE, |list| {
            for change in changes {
                list.constructed(tag::SEQUENCE, |one| {
                    one.integer(
                        tag::ENUMERATED,
                        match change.kind {
                            ChangeKind::Add => 0,
                            ChangeKind::Remove => 1,
                            ChangeKind::Replace => 2,
                        },
                    );
                    partial_attribute(one, &change.attribute, &change.values);
                });
            }
        });
    });
    out.into_bytes()
}

/// An `AddRequest` for a new entry at `dn` with `attributes`.
#[must_use]
pub fn add_request(dn: &str, attributes: &[Attribute]) -> Vec<u8> {
    let mut out = Writer::new();
    out.constructed(ADD_REQUEST, |add| {
        add.octets(tag::OCTET_STRING, dn.as_bytes());
        add.constructed(tag::SEQUENCE, |list| {
            for attribute in attributes {
                partial_attribute(list, &attribute.name, &attribute.values);
            }
        });
    });
    out.into_bytes()
}

/// A `DelRequest` for the entry at `dn`.
#[must_use]
pub fn delete_request(dn: &str) -> Vec<u8> {
    let mut out = Writer::new();
    out.octets(DEL_REQUEST, dn.as_bytes());
    out.into_bytes()
}

/// A `ModifyDNRequest` giving the entry at `dn` the first level `new_rdn`,
/// and moving it below `new_superior` when that is given. The old name's
/// value is deleted from the entry, as a rename means.
#[must_use]
pub fn modify_dn_request(dn: &str, new_rdn: &str, new_superior: Option<&str>) -> Vec<u8> {
    let mut out = Writer::new();
    out.constructed(MODIFY_DN_REQUEST, |rename| {
        rename.octets(tag::OCTET_STRING, dn.as_bytes());
        rename.octets(tag::OCTET_STRING, new_rdn.as_bytes());
        rename.boolean(tag::BOOLEAN, true);
        if let Some(superior) = new_superior {
            rename.octets(0x80, superior.as_bytes());
        }
    });
    out.into_bytes()
}

/// A `CompareRequest` asking whether the entry at `dn` has `value` under `attribute`.
#[must_use]
pub fn compare_request(dn: &str, attribute: &str, value: &[u8]) -> Vec<u8> {
    let mut out = Writer::new();
    out.constructed(COMPARE_REQUEST, |compare| {
        compare.octets(tag::OCTET_STRING, dn.as_bytes());
        compare.constructed(tag::SEQUENCE, |ava| {
            ava.octets(tag::OCTET_STRING, attribute.as_bytes());
            ava.octets(tag::OCTET_STRING, value);
        });
    });
    out.into_bytes()
}

/// What a `SearchRequest` asks for.
#[derive(Debug, Clone, Copy)]
pub struct SearchRequest<'a> {
    /// The DN the search starts from.
    pub base: &'a str,
    /// How far below the base it reaches.
    pub scope: Scope,
    /// Which entries it returns.
    pub filter: &'a Filter,
    /// The attributes each entry carries. Empty asks for every user attribute,
    /// and `1.1` alone asks for none.
    pub attributes: &'a [&'a str],
    /// The most entries one page holds.
    pub page_size: u32,
    /// The most entries the whole search returns, or 0 for the server's own limit.
    pub size_limit: u32,
    /// The most seconds the server spends, or 0 for the server's own limit.
    pub time_limit: u32,
    /// The key the server sorts the entries on, or `None` for its own order.
    pub sort: Option<Sort<'a>>,
    /// The slice of the sorted result to return in one answer, in place of
    /// pages. The server refuses one without [`Self::sort`].
    pub window: Option<Window>,
    /// Whether deleted entries are included, which AD allows an account
    /// that can read `CN=Deleted Objects`.
    pub show_deleted: bool,
}

/// The `SearchRequest` operation, encoded once and sent again for every page.
#[must_use]
pub fn search_request(request: &SearchRequest<'_>) -> Vec<u8> {
    let mut out = Writer::new();
    out.constructed(SEARCH_REQUEST, |search| {
        search.octets(tag::OCTET_STRING, request.base.as_bytes());
        search.integer(
            tag::ENUMERATED,
            match request.scope {
                Scope::Base => 0,
                Scope::One => 1,
                Scope::Subtree => 2,
            },
        );
        // `neverDerefAliases`: AD has no aliases, and following one is a
        // second lookup the program did not write.
        search.integer(tag::ENUMERATED, 0);
        search.integer(tag::INTEGER, i64::from(request.size_limit));
        search.integer(tag::INTEGER, i64::from(request.time_limit));
        search.boolean(tag::BOOLEAN, false);
        request.filter.encode(search);
        search.constructed(tag::SEQUENCE, |list| {
            for attribute in request.attributes {
                list.octets(tag::OCTET_STRING, attribute.as_bytes());
            }
        });
    });
    out.into_bytes()
}

/// One entry a search returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The entry's DN.
    pub dn: String,
    /// Its attributes, in the order the server sent them.
    pub attributes: Vec<Attribute>,
}

impl Entry {
    /// The values of `name`, matched without case, or `None` when the entry
    /// does not carry it.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&[Vec<u8>]> {
        self.attributes
            .iter()
            .find(|attribute| attribute.name.eq_ignore_ascii_case(name))
            .map(|attribute| attribute.values.as_slice())
    }
}

/// One attribute of an entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    /// The attribute's name as the server spelled it.
    pub name: String,
    /// Its values, as the server sent them.
    pub values: Vec<Vec<u8>>,
}

/// The `LDAPResult` every response carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LdapResult {
    /// The result code: 0 is success.
    pub code: u32,
    /// The server's diagnostic message, at most [`nvs_runtime::SERVER_TEXT_BYTES`] of it.
    pub diagnostic: String,
    /// The referral URLs, when the code is `referral`.
    pub referrals: Vec<String>,
}

/// The operation an incoming message carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// The answer to a bind.
    BindResponse(LdapResult),
    /// One entry of a search.
    SearchEntry(Entry),
    /// A continuation reference of a search: the URLs of another server.
    SearchReference(Vec<String>),
    /// The end of a search, or of one page of it.
    SearchDone(LdapResult),
    /// The answer to an extended operation.
    Extended {
        /// The result.
        result: LdapResult,
        /// The response's OID.
        name: Option<String>,
        /// The response's value.
        value: Option<Vec<u8>>,
    },
    /// The answer to a modify, an add, a delete or a rename, which carries
    /// only its result.
    Written(LdapResult),
    /// The answer to a compare, whose result code is the answer.
    Compared(LdapResult),
    /// An operation this client never asks for, by its tag.
    Other(u8),
}

/// An incoming `LDAPMessage`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incoming {
    /// The ID of the request it answers, or 0 for an unsolicited notice.
    pub id: i64,
    /// What it carries.
    pub op: Op,
    /// The controls the server sent with it.
    pub controls: Vec<Control>,
}

/// How many items a list of a message has before its growth asks the request's
/// budget. A shorter list is a few kilobytes at most.
const LIST_ASKS_FROM: usize = 64;

/// Adds `item` to `list`. An item of two bytes in the message takes 24 or more
/// in the list, so a list that grows asks the request's budget first.
fn push<T>(list: &mut Vec<T>, item: T) -> Result<(), Error> {
    let held = list.len();
    if held >= LIST_ASKS_FROM && held == list.capacity() {
        let block = held.saturating_mul(2).saturating_mul(size_of::<T>());
        if !nvs_runtime::budget::affords(block) {
            return Err(beyond_memory("the server's message"));
        }
        list.reserve_exact(held);
    }
    list.push(item);
    Ok(())
}

/// Decodes one whole `LDAPMessage`, header included.
///
/// # Errors
///
/// [`Kind::Protocol`] for anything that is not a well-formed message, and
/// [`Kind::SizeLimitExceeded`] for one whose decoded lists are larger than the
/// request's memory limit.
///
/// **What it spends:** a second copy of every text and value of the message, asked
/// for once before any is made. One comparison per message.
pub fn decode(bytes: &[u8]) -> Result<Incoming, Error> {
    if !nvs_runtime::budget::affords(bytes.len()) {
        return Err(beyond_memory("the server's message"));
    }
    let mut outer = Reader::new(bytes);
    let mut msg = Reader::new(outer.expect(tag::SEQUENCE)?);
    let id = ber::integer(msg.expect(tag::INTEGER)?)?;
    let op = msg.element()?;
    let op = match op.tag {
        BIND_RESPONSE => Op::BindResponse(result(&mut Reader::new(op.body))?),
        SEARCH_ENTRY => Op::SearchEntry(entry(op.body)?),
        SEARCH_REFERENCE => {
            let mut urls = Reader::new(op.body);
            let mut list = Vec::new();
            while !urls.is_empty() {
                push(&mut list, text(urls.expect(tag::OCTET_STRING)?)?)?;
            }
            Op::SearchReference(list)
        }
        SEARCH_DONE => Op::SearchDone(result(&mut Reader::new(op.body))?),
        MODIFY_RESPONSE | ADD_RESPONSE | DEL_RESPONSE | MODIFY_DN_RESPONSE => {
            Op::Written(result(&mut Reader::new(op.body))?)
        }
        COMPARE_RESPONSE => Op::Compared(result(&mut Reader::new(op.body))?),
        EXTENDED_RESPONSE => {
            let mut body = Reader::new(op.body);
            let result = result(&mut body)?;
            let name = body.optional(0x8a)?.map(text).transpose()?;
            let value = body.optional(0x8b)?.map(<[u8]>::to_vec);
            Op::Extended {
                result,
                name,
                value,
            }
        }
        other => Op::Other(other),
    };
    let mut controls = Vec::new();
    if let Some(list) = msg.optional(CONTROLS)? {
        let mut list = Reader::new(list);
        while !list.is_empty() {
            let mut one = Reader::new(list.expect(tag::SEQUENCE)?);
            let oid = text(one.expect(tag::OCTET_STRING)?)?;
            let critical = one
                .optional(tag::BOOLEAN)?
                .map(ber::boolean)
                .transpose()?
                .unwrap_or(false);
            let value = one.optional(tag::OCTET_STRING)?.map(<[u8]>::to_vec);
            let control = Control {
                oid,
                critical,
                value,
            };
            push(&mut controls, control)?;
        }
    }
    Ok(Incoming { id, op, controls })
}

fn result(body: &mut Reader<'_>) -> Result<LdapResult, Error> {
    let code = ber::integer(body.expect(tag::ENUMERATED)?)?;
    let code = u32::try_from(code)
        .map_err(|_| Error::new(Kind::Protocol, "the server sent a negative result code"))?;
    body.expect(tag::OCTET_STRING)?;
    let diagnostic = diagnostic(body.expect(tag::OCTET_STRING)?);
    let mut referrals = Vec::new();
    if let Some(list) = body.optional(REFERRAL)? {
        let mut list = Reader::new(list);
        while !list.is_empty() {
            push(&mut referrals, text(list.expect(tag::OCTET_STRING)?)?)?;
        }
    }
    Ok(LdapResult {
        code,
        diagnostic,
        referrals,
    })
}

/// A server's diagnostic as an error message shows it. Each layer above copies it into a message
/// of its own, so only its start is kept.
fn diagnostic(bytes: &[u8]) -> String {
    // One byte more than is shown, so that a longer text still gets its `…`.
    let start = &bytes[..bytes.len().min(nvs_runtime::SERVER_TEXT_BYTES + 1)];
    nvs_runtime::server_text(&String::from_utf8_lossy(start)).to_string()
}

fn entry(body: &[u8]) -> Result<Entry, Error> {
    let mut body = Reader::new(body);
    let dn = text(body.expect(tag::OCTET_STRING)?)?;
    let mut list = Reader::new(body.expect(tag::SEQUENCE)?);
    let mut attributes = Vec::new();
    while !list.is_empty() {
        let mut one = Reader::new(list.expect(tag::SEQUENCE)?);
        let name = text(one.expect(tag::OCTET_STRING)?)?;
        let mut set = Reader::new(one.expect(tag::SET)?);
        let mut values = Vec::new();
        while !set.is_empty() {
            push(&mut values, set.expect(tag::OCTET_STRING)?.to_vec())?;
        }
        push(&mut attributes, Attribute { name, values })?;
    }
    Ok(Entry { dn, attributes })
}

/// An `LDAPString`, which RFC 4511 § 4.1.2 makes UTF-8.
fn text(bytes: &[u8]) -> Result<String, Error> {
    String::from_utf8(bytes.to_vec())
        .map_err(|_| Error::new(Kind::Protocol, "the server sent a string that is not UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_of_empty_values_stops_at_the_memory_ceiling() {
        const CEILING: usize = 8 << 20;
        // Two bytes in the message for each value, and 24 in the list.
        let values = [tag::OCTET_STRING, 0].repeat(1 << 20);
        let mut out = Writer::new();
        out.constructed(tag::SEQUENCE, |msg| {
            msg.integer(tag::INTEGER, 1);
            msg.constructed(SEARCH_ENTRY, |entry| {
                entry.octets(tag::OCTET_STRING, b"DC=test");
                entry.constructed(tag::SEQUENCE, |attributes| {
                    attributes.constructed(tag::SEQUENCE, |attribute| {
                        attribute.octets(tag::OCTET_STRING, b"member");
                        attribute.octets(tag::SET, &values);
                    });
                });
            });
        });
        let message = out.into_bytes();
        assert!(decode(&message).is_ok(), "with no ceiling it decodes");

        let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Buffer(Vec::new()));
        ctx.set_memory_limit(CEILING);
        let error = decode(&message).expect_err("the list does not fit");
        assert_eq!(error.kind(), Kind::SizeLimitExceeded, "{error}");
    }

    /// The decoded message is a second copy of the one that was read.
    #[test]
    fn a_message_with_a_long_value_stops_at_the_memory_ceiling() {
        const CEILING: usize = 1 << 20;
        let mut out = Writer::new();
        out.constructed(tag::SEQUENCE, |msg| {
            msg.integer(tag::INTEGER, 1);
            msg.constructed(SEARCH_ENTRY, |entry| {
                entry.octets(tag::OCTET_STRING, b"DC=test");
                entry.constructed(tag::SEQUENCE, |attributes| {
                    attributes.constructed(tag::SEQUENCE, |attribute| {
                        attribute.octets(tag::OCTET_STRING, b"photo");
                        attribute.constructed(tag::SET, |values| {
                            values.octets(tag::OCTET_STRING, &vec![b'v'; 4 * CEILING]);
                        });
                    });
                });
            });
        });
        let message = out.into_bytes();
        assert!(decode(&message).is_ok(), "with no ceiling it decodes");

        let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Buffer(Vec::new()));
        ctx.set_memory_limit(CEILING);
        let Err(error) = decode(&message) else {
            panic!("the copy does not fit");
        };
        assert_eq!(error.kind(), Kind::SizeLimitExceeded, "{error}");
        assert!(ctx.memory_peak() < CEILING, "nothing was copied");
    }

    /// Each layer above copies the server's text into a message of its own.
    #[test]
    fn a_long_diagnostic_is_cut_when_it_is_read() {
        let mut out = Writer::new();
        out.constructed(tag::SEQUENCE, |msg| {
            msg.integer(tag::INTEGER, 1);
            msg.constructed(BIND_RESPONSE, |result| {
                result.integer(tag::ENUMERATED, 49);
                result.octets(tag::OCTET_STRING, b"");
                result.octets(tag::OCTET_STRING, &vec![0xff; 1 << 20]);
            });
        });
        let incoming = decode(&out.into_bytes()).expect("a long diagnostic is well formed");
        let Op::BindResponse(result) = incoming.op else {
            panic!("a bind response, and not {:?}", incoming.op);
        };
        assert_eq!(result.code, 49);
        assert!(result.diagnostic.ends_with('…'));
        assert!(result.diagnostic.len() <= nvs_runtime::SERVER_TEXT_BYTES + '…'.len_utf8());
    }

    #[test]
    fn a_filter_value_stays_inside_its_element_whatever_bytes_it_holds() {
        // `*)(uid=*` would close the filter and open another in RFC 4515's
        // text form. Encoded from the tree it is one octet string.
        let filter = Filter::And(vec![
            Filter::Equal("objectClass".into(), b"user".to_vec()),
            Filter::Equal("cn".into(), b"*)(uid=*".to_vec()),
        ]);
        let mut out = Writer::new();
        filter.encode(&mut out);
        let bytes = out.into_bytes();
        let mut outer = Reader::new(&bytes);
        let mut and = Reader::new(outer.expect(0xa0).unwrap());
        and.expect(0xa3).unwrap();
        let mut second = Reader::new(and.expect(0xa3).unwrap());
        assert_eq!(second.expect(tag::OCTET_STRING).unwrap(), b"cn");
        assert_eq!(second.expect(tag::OCTET_STRING).unwrap(), b"*)(uid=*");
        assert!(and.is_empty() && outer.is_empty());
    }

    #[test]
    fn a_bind_request_is_the_rfc_4511_shape() {
        let bytes = message(1, &bind_request("cn=a", b"pw"), &[]);
        assert_eq!(
            bytes,
            [
                0x30, 0x12, 0x02, 0x01, 0x01, 0x60, 0x0d, 0x02, 0x01, 0x03, 0x04, 0x04, b'c', b'n',
                b'=', b'a', 0x80, 0x02, b'p', b'w'
            ]
        );
    }

    #[test]
    fn a_paged_control_round_trips_its_cookie() {
        let control = Control::paged(1000, b"next");
        assert_eq!(control.paged_cookie().unwrap(), b"next");
    }

    #[test]
    fn sort_and_window_controls_encode_as_their_specs_write_them() {
        let sort = Control::sort(&Sort {
            attribute: "cn",
            descending: true,
        });
        assert_eq!(
            sort.value.unwrap(),
            [
                0x30, 0x09, 0x30, 0x07, 0x04, 0x02, b'c', b'n', 0x81, 0x01, 0xFF
            ]
        );
        let window = Control::window(Window {
            offset: 20,
            count: 10,
        });
        assert_eq!(
            window.value.unwrap(),
            [
                0x30, 0x0E, 0x02, 0x01, 0x00, 0x02, 0x01, 0x09, 0xA0, 0x06, 0x02, 0x01, 21, 0x02,
                0x01, 0x00
            ]
        );
        let answer = Control {
            oid: VLV_RESPONSE.to_owned(),
            critical: false,
            value: Some(vec![
                0x30, 0x0A, 0x02, 0x01, 21, 0x02, 0x02, 0x01, 0x2C, 0x0A, 0x01, 0x00,
            ]),
        };
        assert_eq!(answer.window_total().unwrap(), (300, 0));
    }

    /// The list of names has one `String` per distinct attribute, which is many times the bytes of
    /// a short name in the filter.
    // covers: Core\Ldap\Connection::searchChanges
    #[test]
    fn the_names_of_a_filter_stop_at_the_memory_limit() {
        const LIMIT: usize = 1 << 20;
        let filter = Filter::And(
            (0..40_000)
                .map(|at| Filter::Present(format!("a{at}")))
                .collect(),
        );
        assert_eq!(
            filter.attributes().len(),
            40_000,
            "with no limit it has each name"
        );

        let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Buffer(Vec::new()));
        ctx.set_memory_limit(LIMIT);
        drop(filter.attributes());
        let past = ctx.memory_peak().saturating_sub(LIMIT);
        assert!(past < 64 << 10, "{past} bytes past the limit");
    }

    #[test]
    fn a_filter_names_each_attribute_it_tests_once() {
        let filter = Filter::And(vec![
            Filter::Equal("objectClass".to_owned(), b"user".to_vec()),
            Filter::Not(Box::new(Filter::Present("mail".to_owned()))),
            Filter::Or(vec![Filter::Present("objectclass".to_owned())]),
        ]);
        let names = vec!["objectClass".to_owned(), "mail".to_owned()];
        assert_eq!(filter.attributes(), names);
        assert_eq!(Filter::Encoded(filter.to_ber()).attributes(), names);
    }

    #[test]
    fn a_dir_sync_control_carries_its_cookie_and_its_answer_reads_back() {
        let sync = Control::dir_sync(b"ck");
        assert!(sync.critical);
        assert_eq!(
            sync.value.unwrap(),
            [
                0x30, 0x0C, 0x02, 0x01, 0x01, 0x02, 0x03, 0x10, 0x00, 0x00, 0x04, 0x02, b'c', b'k'
            ]
        );
        let answer = Control {
            oid: DIR_SYNC.to_owned(),
            critical: false,
            value: Some(vec![
                0x30, 0x0A, 0x02, 0x01, 0x01, 0x02, 0x01, 0x00, 0x04, 0x02, b'n', b'x',
            ]),
        };
        assert_eq!(answer.dir_sync_answer().unwrap(), (true, b"nx".to_vec()));
    }

    #[test]
    fn a_search_done_with_a_paged_control_decodes() {
        let mut out = Writer::new();
        out.constructed(tag::SEQUENCE, |msg| {
            msg.integer(tag::INTEGER, 7);
            msg.constructed(SEARCH_DONE, |done| {
                done.integer(tag::ENUMERATED, 0);
                done.octets(tag::OCTET_STRING, b"");
                done.octets(tag::OCTET_STRING, b"");
            });
            msg.constructed(CONTROLS, |list| {
                let paged = Control::paged(0, b"c");
                list.constructed(tag::SEQUENCE, |one| {
                    one.octets(tag::OCTET_STRING, paged.oid.as_bytes());
                    one.octets(tag::OCTET_STRING, paged.value.as_deref().unwrap());
                });
            });
        });
        let incoming = decode(&out.into_bytes()).unwrap();
        assert_eq!(incoming.id, 7);
        assert!(matches!(
            incoming.op,
            Op::SearchDone(LdapResult { code: 0, .. })
        ));
        assert_eq!(incoming.controls[0].paged_cookie().unwrap(), b"c");
    }

    #[test]
    fn an_attribute_description_is_a_name_or_an_oid_with_options() {
        for good in [
            "cn",
            "msDS-User-Account-Control-Computed",
            "2.5.4.3",
            "cn;lang-en",
            "member;range=0-1499".split('=').next().unwrap(),
        ] {
            assert!(is_attribute_description(good), "{good}");
        }
        for bad in [
            "", "1cn", "-cn", "c n", "cn)", "cn=*", "2.5..3", "2.05.4", "2", "cn;", "cn;a b",
        ] {
            assert!(!is_attribute_description(bad), "{bad}");
        }
    }

    #[test]
    fn every_filter_reads_back_from_its_encoding_and_renders_as_rfc_4515() {
        let filter = Filter::And(vec![
            Filter::Or(vec![
                Filter::Substrings {
                    attribute: "cn".into(),
                    initial: Some(b"a*".to_vec()),
                    any: vec![b"(b)".to_vec()],
                    last: Some(b"c\\".to_vec()),
                },
                Filter::Not(Box::new(Filter::Present("mail".into()))),
            ]),
            Filter::GreaterOrEqual("uSNChanged".into(), b"10".to_vec()),
            Filter::LessOrEqual("uSNChanged".into(), b"20".to_vec()),
            Filter::Approx("sn".into(), b"Sm\xc3\xafth\n\xff".to_vec()),
            Filter::Extensible {
                rule: Some("1.2.840.113556.1.4.1941".into()),
                attribute: Some("memberOf".into()),
                value: b"CN=Staff".to_vec(),
                dn_attributes: true,
            },
        ]);
        let read = Filter::from_ber(&filter.to_ber()).unwrap();
        assert_eq!(read, filter);
        assert_eq!(
            Filter::Encoded(filter.to_ber()).to_text(),
            "(&(|(cn=a\\2a*\\28b\\29*c\\5c)(!(mail=*)))(uSNChanged>=10)(uSNChanged<=20)\
             (sn~=Sm\u{ef}th\\0a\\ff)(memberOf:dn:1.2.840.113556.1.4.1941:=CN=Staff))"
        );
        assert!(Filter::from_ber(b"\x87\x02cn\x00").is_err());
        assert_eq!(Filter::parse(&filter.to_text()).unwrap(), filter);
    }

    #[test]
    fn filter_text_parses_to_the_tree_it_writes() {
        assert_eq!(
            Filter::parse("(cn=a*b**)"),
            Err(TextError {
                position: 9,
                reason: "two `*` have nothing between them"
            })
        );
        assert_eq!(
            Filter::parse("(cn=*)").unwrap(),
            Filter::Present("cn".into())
        );
        assert_eq!(
            Filter::parse("(cn=)").unwrap(),
            Filter::Equal("cn".into(), Vec::new())
        );
        assert_eq!(
            Filter::parse("(:DN:2.5.13.5:=x)").unwrap(),
            Filter::Extensible {
                rule: Some("2.5.13.5".into()),
                attribute: None,
                value: b"x".to_vec(),
                dn_attributes: true,
            }
        );
        for (bad, position) in [
            ("", 1),
            ("cn=a", 1),
            ("(cn=a", 6),
            ("(cn=a))", 7),
            ("(&)", 3),
            ("(c n=a)", 2),
            ("(cn=a(b)", 6),
            ("(cn~=a*)", 7),
            ("(cn=\\2)", 5),
            ("(cn=\\zz)", 5),
            ("(:=a)", 4),
            ("(cn:x y:=a)", 5),
            ("(cn<a)", 5),
        ] {
            let error = Filter::parse(bad).unwrap_err();
            assert_eq!(error.position, position, "{bad}: {error}");
        }
    }

    #[test]
    fn an_encoded_filter_writes_the_bytes_it_was_built_into() {
        let filter = Filter::Equal("cn".into(), b"*)(uid=*".to_vec());
        let encoded = Filter::Encoded(filter.to_ber());
        assert_eq!(encoded.to_ber(), filter.to_ber());
    }

    /// A filter [`MAX_FILTER_DEPTH`] levels deep, with every kind of level.
    fn nested_to_the_limit() -> Filter {
        let mut filter = Filter::Present("mail".into());
        for level in 1..MAX_FILTER_DEPTH {
            filter = match level % 4 {
                0 => Filter::Not(Box::new(filter)),
                1 => Filter::And(vec![Filter::Present("cn".into()), filter]),
                2 => Filter::Or(vec![filter, Filter::Equal("sn".into(), b"a".to_vec())]),
                _ => Filter::Not(Box::new(Filter::Encoded(filter.to_ber()))),
            };
        }
        filter
    }

    #[test]
    fn a_filter_at_the_depth_limit_is_read_and_written_on_a_small_stack() {
        // Every walk keeps its levels on the heap, so a stack far smaller
        // than a task's is enough for the deepest filter there is.
        std::thread::Builder::new()
            .stack_size(128 << 10)
            .spawn(|| {
                let filter = nested_to_the_limit();
                let ber = filter.to_ber();
                assert_eq!(Filter::depth_of(&ber).unwrap(), MAX_FILTER_DEPTH);
                let read = Filter::from_ber(&ber).unwrap();
                assert_eq!(read.to_ber(), ber);
                let text = filter.to_text();
                assert_eq!(Filter::Encoded(ber.clone()).to_text(), text);
                assert_eq!(Filter::parse(&text).unwrap().to_ber(), ber);
                assert_eq!(filter.attributes(), ["cn", "mail", "sn"]);

                let deeper = Filter::Not(Box::new(Filter::Encoded(ber)));
                let error = Filter::from_ber(&deeper.to_ber()).unwrap_err();
                assert!(error.to_string().contains(TOO_DEEP), "{error}");
                assert!(Filter::depth_of(&deeper.to_ber()).is_err());
                assert_eq!(Filter::Encoded(deeper.to_ber()).to_text(), "(?)");
                let error = Filter::parse(&format!("(!{text})")).unwrap_err();
                assert_eq!(error.reason, TOO_DEEP);
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
