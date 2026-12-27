//! RFC 4514's distinguished name: a [`Dn`] built from parts, each value escaped as it is written, and read back from text
//!
//! `rule:core-classes/ldap-dn-is-the-launderer` is why this exists. A DN is
//! text the server parses into a path in the tree, so a value placed into one
//! by string concatenation can add a level or end the name early. [`Dn::of`]
//! and [`Dn::child`] take the value as a value, and [`Dn::to_text`] escapes
//! every character RFC 4514 § 2.4 says changes the structure.
//!
//! [`Dn::parse`] reads RFC 4514 § 3's grammar with two allowances servers and
//! people both rely on: spaces around `,`, `+` and `=` are dropped, and an
//! unescaped space at either end of a value is not part of it. It refuses the
//! `#` form of a value, the BER encoding in hex, which no directory this crate
//! is tested against writes, and an empty value. A parsed DN is held as its
//! parts, so `Dn::parse(&dn.to_text()) == dn` for every DN.
//!
//! [`Dn::is_within`] compares names and values without case, as Active
//! Directory's attributes do. It reads no schema, so `2.5.4.3` and `cn` are
//! two different names to it. The two values are compared letter by letter, so
//! a comparison takes no memory.

use std::fmt::{self, Write as _};

use crate::afford::{self, Text};
use crate::proto::{TextError, is_attribute_description};

/// One `attribute=value` pair of an [`Rdn`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ava {
    /// The attribute type, such as `CN`, as it was written.
    pub attribute: String,
    /// The value, with every escape read.
    pub value: String,
}

impl Ava {
    fn new(attribute: &str, value: &str) -> Result<Self, PartError> {
        if !is_attribute_type(attribute) {
            return Err(PartError::Attribute);
        }
        if value.is_empty() {
            return Err(PartError::EmptyValue);
        }
        Ok(Self {
            attribute: afford::text(attribute).ok_or(PartError::TooLarge)?,
            value: afford::text(value).ok_or(PartError::TooLarge)?,
        })
    }

    fn same(&self, other: &Self) -> bool {
        self.attribute.eq_ignore_ascii_case(&other.attribute)
            && folded(&self.value).eq(folded(&other.value))
    }
}

/// The letters of `value` in lower case. Greek has two forms of the small
/// sigma, and `ς`, the one at the end of a word, is read as the other one, as
/// RFC 4518's preparation of a value without case does.
fn folded(value: &str) -> impl Iterator<Item = char> {
    value
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ς' { 'σ' } else { c })
}

/// One level of a [`Dn`]: a pair, or several joined by `+`. Never empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rdn(Vec<Ava>);

impl Rdn {
    /// The pairs, in the order they were written.
    #[must_use]
    pub fn parts(&self) -> &[Ava] {
        &self.0
    }

    /// The first pair, which is the only one outside a multi-valued RDN.
    #[must_use]
    pub fn first(&self) -> &Ava {
        &self.0[0]
    }

    /// The level as RFC 4514 text, every value escaped, as a rename sends it.
    /// The text is empty where the request's memory limit has no room for it.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = Text::default();
        self.write_text(&mut out);
        out.into_string()
    }

    fn write_text(&self, out: &mut Text) {
        for (j, ava) in self.0.iter().enumerate() {
            if j > 0 {
                out.push('+');
            }
            out.push_str(&ava.attribute);
            out.push('=');
            escaped(out, &ava.value);
        }
    }

    /// Whether both have the same pairs, in any order. Each side's pairs are
    /// looked for in the other, so a pair written twice does not hide one that
    /// only the other side has.
    fn same(&self, other: &Self) -> bool {
        let covers = |these: &[Ava], those: &[Ava]| {
            these
                .iter()
                .all(|ava| those.iter().any(|theirs| ava.same(theirs)))
        };
        self.0.len() == other.0.len() && covers(&self.0, &other.0) && covers(&other.0, &self.0)
    }
}

/// Whether both have the same levels, in the same order.
fn same_levels(these: &[Rdn], those: &[Rdn]) -> bool {
    these.len() == those.len()
        && these
            .iter()
            .zip(those)
            .all(|(mine, theirs)| mine.same(theirs))
}

/// `rdns` as RFC 4514 text, every value escaped. The text is empty where the
/// request's memory limit has no room for it.
fn levels_text(rdns: &[Rdn]) -> String {
    let mut out = Text::default();
    for (i, rdn) in rdns.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        rdn.write_text(&mut out);
    }
    out.into_string()
}

/// A distinguished name, leaf first. Never empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dn(Vec<Rdn>);

/// Why [`Dn::of`] or [`Dn::child`] could not build a level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartError {
    /// The attribute is not an RFC 4512 name or numeric OID.
    Attribute,
    /// The value is empty.
    EmptyValue,
    /// The request's memory limit has no room for the level.
    TooLarge,
}

impl fmt::Display for PartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Attribute => "the attribute is not an attribute name",
            Self::EmptyValue => "the value is empty",
            Self::TooLarge => afford::TOO_LARGE,
        })
    }
}

impl std::error::Error for PartError {}

impl Dn {
    /// The one-level DN `attribute=value`.
    ///
    /// # Errors
    ///
    /// [`PartError`] for an attribute that is not a name, an empty value, and
    /// a level the request's memory limit has no room for.
    pub fn of(attribute: &str, value: &str) -> Result<Self, PartError> {
        Ok(Self(vec![Rdn(vec![Ava::new(attribute, value)?])]))
    }

    /// This DN with `attribute=value` added below it as its new first level.
    ///
    /// # Errors
    ///
    /// [`Dn::of`]'s.
    pub fn child(mut self, attribute: &str, value: &str) -> Result<Self, PartError> {
        let level = Rdn(vec![Ava::new(attribute, value)?]);
        if !afford::grow(&mut self.0, 1) {
            return Err(PartError::TooLarge);
        }
        self.0.insert(0, level);
        Ok(self)
    }

    /// The DN one level up, or `None` for a DN with one level.
    #[must_use]
    pub fn parent(mut self) -> Option<Self> {
        self.0.remove(0);
        (!self.0.is_empty()).then_some(self)
    }

    /// The parent's text where this DN has another parent than `from`, as a
    /// rename sends it, or `None` where both have the same one. The text is
    /// empty for a DN with one level.
    pub(crate) fn new_parent_text(&self, from: &Self) -> Option<String> {
        let (old, new) = (&from.0[1..], &self.0[1..]);
        (!same_levels(old, new)).then(|| levels_text(new))
    }

    /// The first level, the entry's own name.
    #[must_use]
    pub fn rdn(&self) -> &Rdn {
        &self.0[0]
    }

    /// Every level, leaf first.
    #[must_use]
    pub fn rdns(&self) -> &[Rdn] {
        &self.0
    }

    /// Whether this DN is `other` or below it.
    #[must_use]
    pub fn is_within(&self, other: &Self) -> bool {
        self.0
            .len()
            .checked_sub(other.0.len())
            .is_some_and(|skip| same_levels(&self.0[skip..], &other.0))
    }

    /// The DN as RFC 4514 text, every value escaped. The text is empty where
    /// the request's memory limit has no room for it.
    #[must_use]
    pub fn to_text(&self) -> String {
        levels_text(&self.0)
    }

    /// Whether this DN names the same entry as `other`: every level the same,
    /// with attribute names matched without case.
    #[must_use]
    pub fn same(&self, other: &Self) -> bool {
        same_levels(&self.0, &other.0)
    }

    /// Reads RFC 4514 text, as the module doc describes.
    ///
    /// # Errors
    ///
    /// [`TextError`] at the first character that is not part of a DN, or at
    /// the one the request's memory limit stopped the read at.
    pub fn parse(text: &str) -> Result<Self, TextError> {
        let mut parser = Parser { text, at: 0 };
        parser.skip_spaces();
        if parser.peek().is_none() {
            return Err(parser.error("a DN has at least one part, such as `DC=example`"));
        }
        let mut rdns = vec![parser.rdn()?];
        while parser.peek() == Some(b',') {
            parser.at += 1;
            let rdn = parser.rdn()?;
            parser.push(&mut rdns, rdn)?;
        }
        Ok(Self(rdns))
    }
}

/// Whether `name` is an RFC 4514 `attributeType`: a description with no options.
fn is_attribute_type(name: &str) -> bool {
    !name.contains(';') && is_attribute_description(name)
}

/// `value` as RFC 4514 § 2.4 writes it. `=` is escaped too, as Active
/// Directory writes it, and a control character is written as hex.
fn escaped(out: &mut Text, value: &str) {
    for (i, c) in value.char_indices() {
        let first = i == 0;
        let last = i + c.len_utf8() == value.len();
        match c {
            '"' | '+' | ',' | ';' | '<' | '>' | '\\' | '=' => {
                out.push('\\');
                out.push(c);
            }
            ' ' if first || last => out.push_str("\\ "),
            '#' if first => out.push_str("\\#"),
            c if c.is_control() => {
                let mut buf = [0; 4];
                for byte in c.encode_utf8(&mut buf).bytes() {
                    let _ = write!(out, "\\{byte:02x}");
                }
            }
            c => out.push(c),
        }
    }
}

/// RFC 4514 § 3's grammar, read left to right with no backtracking.
struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl Parser<'_> {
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

    /// Adds `item` to `list`, once the request can afford the room.
    fn push<T>(&self, list: &mut Vec<T>, item: T) -> Result<(), TextError> {
        if !afford::grow(list, 1) {
            return Err(self.error(afford::TOO_LARGE));
        }
        list.push(item);
        Ok(())
    }

    fn skip_spaces(&mut self) {
        while self.peek() == Some(b' ') {
            self.at += 1;
        }
    }

    /// `relativeDistinguishedName = attributeTypeAndValue *( "+" attributeTypeAndValue )`.
    fn rdn(&mut self) -> Result<Rdn, TextError> {
        let mut parts = vec![self.ava()?];
        while self.peek() == Some(b'+') {
            self.at += 1;
            let ava = self.ava()?;
            self.push(&mut parts, ava)?;
        }
        Ok(Rdn(parts))
    }

    /// `attributeTypeAndValue = attributeType "=" attributeValue`.
    fn ava(&mut self) -> Result<Ava, TextError> {
        self.skip_spaces();
        let start = self.at;
        while let Some(b) = self.peek() {
            if matches!(b, b'=' | b',' | b'+' | b' ') {
                break;
            }
            self.at += 1;
        }
        let attribute = &self.text[start..self.at];
        if !is_attribute_type(attribute) {
            return Err(self.error_at(start, "this is not an attribute name"));
        }
        self.skip_spaces();
        if self.peek() != Some(b'=') {
            return Err(self.error("an attribute name is followed by `=`"));
        }
        self.at += 1;
        self.skip_spaces();
        Ok(Ava {
            attribute: afford::text(attribute).ok_or_else(|| self.error(afford::TOO_LARGE))?,
            value: self.value()?,
        })
    }

    /// `attributeValue`, up to the `,` or `+` that ends it. An unescaped
    /// space at its end is dropped; the one at its start already was.
    fn value(&mut self) -> Result<String, TextError> {
        let start = self.at;
        if self.peek() == Some(b'#') {
            return Err(self.error("a `#` at the start of a value is written `\\#`"));
        }
        let bytes = self.text.as_bytes();
        let mut out = Vec::new();
        let mut kept = 0;
        loop {
            match self.peek() {
                None | Some(b',' | b'+') => break,
                Some(b'\\') => {
                    let hex = self
                        .text
                        .get(self.at + 1..self.at + 3)
                        .filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
                        .and_then(|hex| u8::from_str_radix(hex, 16).ok());
                    if let Some(byte) = hex {
                        self.push(&mut out, byte)?;
                        self.at += 3;
                    } else if let Some(&special) = bytes.get(self.at + 1).filter(|b| {
                        matches!(
                            b,
                            b'"' | b'+' | b',' | b';' | b'<' | b'>' | b' ' | b'#' | b'=' | b'\\'
                        )
                    }) {
                        self.push(&mut out, special)?;
                        self.at += 2;
                    } else {
                        return Err(self.error(
                            "a `\\` in a value is followed by a special character or two hex digits",
                        ));
                    }
                    kept = out.len();
                }
                Some(b'"') => return Err(self.error("a `\"` in a value is written `\\\"`")),
                Some(b';') => return Err(self.error("a `;` in a value is written `\\;`")),
                Some(b'<') => return Err(self.error("a `<` in a value is written `\\<`")),
                Some(b'>') => return Err(self.error("a `>` in a value is written `\\>`")),
                Some(0) => return Err(self.error("a NUL byte in a value is written `\\00`")),
                Some(byte) => {
                    self.push(&mut out, byte)?;
                    self.at += 1;
                    if byte != b' ' {
                        kept = out.len();
                    }
                }
            }
        }
        out.truncate(kept);
        if out.is_empty() {
            return Err(self.error_at(start, "the value is empty"));
        }
        String::from_utf8(out).map_err(|_| self.error_at(start, "the value is not UTF-8 text"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_special_character_is_escaped_and_reads_back() {
        let dn = Dn::parse("OU=Staff,DC=example,DC=test")
            .expect("parses")
            .child("CN", " #Lee, Ann+1 <a=b>; \"x\" \\ ")
            .expect("builds");
        assert_eq!(
            dn.to_text(),
            "CN=\\ #Lee\\, Ann\\+1 \\<a\\=b\\>\\; \\\"x\\\" \\\\\\ ,OU=Staff,DC=example,DC=test"
        );
        assert_eq!(Dn::parse(&dn.to_text()), Ok(dn));
    }

    #[test]
    fn spaces_around_separators_are_dropped() {
        assert_eq!(
            Dn::parse(" CN = Ann Lee , DC=test "),
            Dn::parse("CN=Ann Lee,DC=test")
        );
    }

    #[test]
    fn a_malformed_dn_names_where_it_stops() {
        let cases = [
            ("", 1),
            ("CN=Ann,", 8),
            ("CN=a;b", 5),
            ("1CN=Ann", 1),
            ("CN=#04", 4),
            ("CN=\\q", 4),
            ("CN", 3),
            ("CN=\\ff", 4),
        ];
        for (text, position) in cases {
            let error = Dn::parse(text).expect_err(text);
            assert_eq!(error.position, position, "{text}: {}", error.reason);
        }
    }

    #[test]
    fn within_compares_without_case() {
        let user = Dn::parse("CN=Ann,OU=Staff,DC=Example,DC=test").expect("parses");
        let base = Dn::parse("dc=example,dc=TEST").expect("parses");
        assert!(user.is_within(&base));
        assert!(base.is_within(&base));
        assert!(!base.is_within(&user));
        assert!(!user.is_within(&Dn::of("DC", "other").expect("builds")));
        assert_eq!(
            user.parent().and_then(|p| p.parent()),
            Some(Dn::parse("DC=Example,DC=test").expect("parses"))
        );
        assert_eq!(Dn::of("DC", "test").expect("builds").parent(), None);
    }

    #[test]
    fn a_greek_word_is_the_same_in_either_case() {
        let upper = Dn::of("OU", "ΟΣ").expect("builds");
        for small in ["ος", "οσ"] {
            assert!(upper.same(&Dn::of("OU", small).expect("builds")), "{small}");
        }
        assert!(!upper.same(&Dn::of("OU", "ο").expect("builds")));
    }

    #[test]
    fn a_rename_names_the_new_parent_alone() {
        let moved = |from: &str, to: &str| {
            let from = Dn::parse(from).expect("parses");
            Dn::parse(to).expect("parses").new_parent_text(&from)
        };
        assert_eq!(moved("CN=a,DC=test", "CN=b,dc=TEST"), None);
        assert_eq!(moved("CN=a", "CN=b"), None);
        assert_eq!(
            moved("CN=a,DC=x", "CN=a,OU=b,DC=x").as_deref(),
            Some("OU=b,DC=x")
        );
        assert_eq!(moved("CN=a", "CN=a,DC=x").as_deref(), Some("DC=x"));
        assert_eq!(moved("CN=a,DC=x", "CN=a").as_deref(), Some(""));
    }

    #[test]
    fn a_pair_written_twice_does_not_match_two_different_pairs() {
        let twice = Dn::parse("A=1+A=1").expect("parses");
        let both = Dn::parse("A=1+B=2").expect("parses");
        assert!(!twice.is_within(&both));
        assert!(!both.is_within(&twice));
        assert!(both.same(&Dn::parse("B=2+A=1").expect("parses")));
    }
}
