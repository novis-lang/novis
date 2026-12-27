//! The server's schema as far as a typed reader needs it: the syntax of every attribute type, read from the subschema entry
//!
//! `rule:core-classes/ldap-value-types` takes an attribute's base type from
//! the schema. [`read`] asks the root DSE for `subschemaSubentry` and reads
//! that entry's `attributeTypes`, RFC 4512 § 4.1.2's descriptions, and
//! [`Schema::parse`] keeps each type's names and `SYNTAX` OID. Active
//! Directory and Samba publish the same descriptions at
//! `CN=Aggregate,CN=Schema,CN=Configuration,…`, with each `SYNTAX` derived
//! from the type's `attributeSyntax` and `oMSyntax`, so one reader serves
//! every server. A type with no `SYNTAX` takes its `SUP`'s.
//!
//! A server that names no subschema entry has an empty [`Schema`], and every
//! attribute reads as [`Syntax::Other`]. Who caches a schema, and for how
//! long, is the caller's decision.

use std::collections::HashMap;
use std::hash::Hash;

use nvs_runtime::budget::{affords, table_growth};

use crate::afford;
use crate::conn::{Connection, Cursor, beyond_memory, out_of_memory};
use crate::error::Error;
use crate::proto::{Filter, Scope, SearchRequest};

/// The syntaxes a typed reader treats apart, by the OID that names each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax {
    /// RFC 4517's Boolean, `TRUE` or `FALSE`.
    Boolean,
    /// RFC 4517's Integer.
    Integer,
    /// AD's `LargeInteger`, a 64-bit integer: a FILETIME, an interval, or a count.
    LargeInteger,
    /// RFC 4517's GeneralizedTime.
    GeneralizedTime,
    /// Any other syntax, or an attribute the schema does not declare.
    Other,
}

impl Syntax {
    /// The syntax `oid` names, with an RFC 4512 `{length}` suffix ignored.
    #[must_use]
    pub fn of_oid(oid: &str) -> Self {
        let oid = oid.split_once('{').map_or(oid, |(bare, _)| bare);
        match oid {
            "1.3.6.1.4.1.1466.115.121.1.7" => Self::Boolean,
            "1.3.6.1.4.1.1466.115.121.1.27" => Self::Integer,
            "1.2.840.113556.1.4.906" => Self::LargeInteger,
            "1.3.6.1.4.1.1466.115.121.1.24" => Self::GeneralizedTime,
            _ => Self::Other,
        }
    }
}

/// Every attribute type's syntax, by each of its names and its OID, without case.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Schema {
    syntaxes: HashMap<String, Syntax>,
}

/// One attribute type description, before `SUP` is followed. Its keys and its
/// `SUP` are in lower case.
struct Described {
    keys: Vec<String>,
    syntax: Option<Syntax>,
    sup: Option<String>,
}

impl Schema {
    /// The schema the `attributeTypes` values in `descriptions` declare. A
    /// value that does not read as a description is skipped. The names take
    /// many times their bytes in the descriptions, so each growth asks the
    /// request's memory limit first. The schema is empty after a refusal, and
    /// [`read`] reports it.
    #[must_use]
    pub fn parse<'a>(descriptions: impl IntoIterator<Item = &'a [u8]>) -> Self {
        Self::afforded(descriptions).unwrap_or_default()
    }

    /// [`Schema::parse`], or `None` where the request cannot afford it.
    fn afforded<'a>(descriptions: impl IntoIterator<Item = &'a [u8]>) -> Option<Self> {
        let mut described: Vec<Described> = Vec::new();
        for value in descriptions {
            let one = match std::str::from_utf8(value) {
                Ok(text) => describe(text),
                Err(_) => describe(&lossy(value)),
            };
            if out_of_memory() || !afford::grow(&mut described, 1) {
                return None;
            }
            described.extend(one);
        }
        let mut by_key = HashMap::new();
        for (at, one) in described.iter().enumerate() {
            for key in &one.keys {
                insert(&mut by_key, key.as_str(), at)?;
            }
        }
        // Each `SUP` is looked up once. A name has any length, so a lookup per
        // step of a chain would read one long name again for every type whose
        // chain passes it.
        let mut sups: Vec<Option<usize>> = Vec::new();
        let mut found: Vec<Syntax> = Vec::new();
        if !afford::grow(&mut sups, described.len()) || !afford::grow(&mut found, described.len()) {
            return None;
        }
        sups.extend(
            described
                .iter()
                .map(|one| by_key.get(one.sup.as_deref()?).copied()),
        );
        drop(by_key);
        for at in 0..described.len() {
            // A `SUP` chain is followed a bounded number of steps, so a
            // schema whose types name each other in a loop still parses.
            let mut current = at;
            let mut syntax = Syntax::Other;
            for _ in 0..16 {
                if let Some(known) = described[current].syntax {
                    syntax = known;
                    break;
                }
                let Some(sup) = sups[current] else {
                    break;
                };
                current = sup;
            }
            found.push(syntax);
        }
        let mut syntaxes = HashMap::new();
        for (one, syntax) in described.into_iter().zip(found) {
            for key in one.keys {
                insert(&mut syntaxes, key, syntax)?;
            }
        }
        Some(Self { syntaxes })
    }

    /// The syntax of the attribute named `name` or numbered by it, matched
    /// without case, or [`Syntax::Other`] for one the schema does not declare.
    #[must_use]
    pub fn syntax(&self, name: &str) -> Syntax {
        afford::lower(name)
            .and_then(|name| self.syntaxes.get(&name).copied())
            .unwrap_or(Syntax::Other)
    }

    /// How many names and OIDs the schema declares a syntax for.
    #[must_use]
    pub fn len(&self) -> usize {
        self.syntaxes.len()
    }

    /// Whether the schema declares nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.syntaxes.is_empty()
    }
}

/// Puts `value` under `key`, or gives `None` where the request cannot afford
/// the larger table.
fn insert<K: Eq + Hash, V>(table: &mut HashMap<K, V>, key: K, value: V) -> Option<()> {
    if !affords(table_growth(
        table.len(),
        table.capacity(),
        size_of::<(K, V)>(),
    )) {
        return None;
    }
    table.insert(key, value);
    Some(())
}

/// `value` as text, with U+FFFD for each part that is not UTF-8. It is empty
/// where the request cannot afford it.
fn lossy(value: &[u8]) -> String {
    let mut out = afford::Text::default();
    for chunk in value.utf8_chunks() {
        out.push_str(chunk.valid());
        if !chunk.invalid().is_empty() {
            out.push(char::REPLACEMENT_CHARACTER);
        }
    }
    out.into_string()
}

/// The tokens of one description: `(`, `)`, a quoted string without its
/// quotes, or a bare word.
fn tokens(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        rest = rest.trim_start();
        let (token, taken) = match rest.chars().next()? {
            '(' | ')' => (&rest[..1], 1),
            '\'' => {
                let end = rest[1..].find('\'').map_or(rest.len(), |at| at + 1);
                (&rest[1..end], (end + 1).min(rest.len()))
            }
            _ => {
                let end = rest
                    .find(|c: char| c.is_whitespace() || c == '(' || c == ')')
                    .unwrap_or(rest.len());
                (&rest[..end], end)
            }
        };
        rest = &rest[taken..];
        Some(token)
    })
}

/// The OID, names, `SYNTAX` and `SUP` of one attribute type description, or
/// `None` for other text and for a request past its memory limit.
fn describe(text: &str) -> Option<Described> {
    let mut tokens = tokens(text);
    if tokens.next() != Some("(") {
        return None;
    }
    let mut keys = vec![afford::lower(tokens.next()?)?];
    let mut syntax = None;
    let mut sup = None;
    while let Some(token) = tokens.next() {
        match token {
            "NAME" => match tokens.next() {
                Some("(") => {
                    while let Some(name) = tokens.next().filter(|&token| token != ")") {
                        if !afford::grow(&mut keys, 1) {
                            return None;
                        }
                        keys.push(afford::lower(name)?);
                    }
                }
                Some(name) => {
                    if !afford::grow(&mut keys, 1) {
                        return None;
                    }
                    keys.push(afford::lower(name)?);
                }
                None => {}
            },
            "SYNTAX" => syntax = tokens.next().map(Syntax::of_oid),
            "SUP" => {
                sup = match tokens.next() {
                    Some(name) => Some(afford::lower(name)?),
                    None => None,
                }
            }
            _ => {}
        }
    }
    Some(Described { keys, syntax, sup })
}

/// Reads the schema from the subschema entry the root DSE names, over `connection`.
///
/// # Errors
///
/// Every failure the two searches report, and
/// [`crate::Kind::SizeLimitExceeded`] for a schema larger than the request's
/// memory limit.
pub fn read(connection: &mut Connection) -> Result<Schema, Error> {
    let every = Filter::Present("objectClass".to_owned());
    let Some(subentry) = base_values(connection, "", &every, "subschemaSubentry")?
        .into_iter()
        .next()
    else {
        return Ok(Schema::default());
    };
    let subentry = String::from_utf8_lossy(&subentry).into_owned();
    let descriptions = base_values(connection, &subentry, &every, "attributeTypes")?;
    let schema = Schema::parse(descriptions.iter().map(Vec::as_slice));
    if out_of_memory() {
        return Err(beyond_memory("the schema"));
    }
    Ok(schema)
}

/// The values of `attribute` on the entry at `dn`, or none when it has no such entry.
fn base_values(
    connection: &mut Connection,
    dn: &str,
    filter: &Filter,
    attribute: &str,
) -> Result<Vec<Vec<u8>>, Error> {
    let mut cursor = Cursor::new(&SearchRequest {
        base: dn,
        scope: Scope::Base,
        filter,
        attributes: &[attribute],
        page_size: 1,
        size_limit: 0,
        time_limit: 0,
        sort: None,
        window: None,
        show_deleted: false,
    });
    let mut values = Vec::new();
    // The loop runs to the end so the connection is settled when it returns.
    while let Some(next) = cursor.next(connection) {
        let found = next?
            .attributes
            .into_iter()
            .find(|found| found.name.eq_ignore_ascii_case(attribute));
        if let Some(found) = found {
            values = found.values;
        }
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_description_gives_its_names_and_syntax_and_a_sup_lends_its_own() {
        let schema = Schema::parse([
            b"( 1.2.840.113556.1.4.96 NAME 'pwdLastSet' SYNTAX '1.2.840.113556.1.4.906' SINGLE-VALUE )"
                .as_slice(),
            b"( 2.5.18.1 NAME ( 'createTimestamp' 'created' ) SYNTAX 1.3.6.1.4.1.1466.115.121.1.24{64} )",
            b"( 1.2.840.113556.1.2.48 NAME 'isDeleted' SYNTAX '1.3.6.1.4.1.1466.115.121.1.7' )",
            b"( 1.3 NAME 'isGone' SUP isDeleted )",
            b"( 2.5.4.3 NAME 'cn' SYNTAX 1.3.6.1.4.1.1466.115.121.1.15{64} )",
            b"( 1.1 NAME 'loopA' SUP loopB )",
            b"( 1.2 NAME 'loopB' SUP loopA )",
            b"not a description",
        ]);
        assert_eq!(schema.syntax("PWDLASTSET"), Syntax::LargeInteger);
        assert_eq!(schema.syntax("1.2.840.113556.1.4.96"), Syntax::LargeInteger);
        assert_eq!(schema.syntax("created"), Syntax::GeneralizedTime);
        assert_eq!(schema.syntax("createTimestamp"), Syntax::GeneralizedTime);
        assert_eq!(
            schema.syntax("isGone"),
            Syntax::Boolean,
            "taken from its `SUP`"
        );
        assert_eq!(schema.syntax("cn"), Syntax::Other);
        assert_eq!(schema.syntax("loopA"), Syntax::Other);
        assert_eq!(schema.syntax("undeclared"), Syntax::Other);
    }

    /// The server chooses how many names a schema has and how long each is.
    #[test]
    fn a_schema_stops_at_the_memory_limit() {
        let many: Vec<String> = (0..60_000).map(|at| format!("( {at} )")).collect();
        let names = format!("( 1.1 NAME ( {}) )", "'a' ".repeat(200_000));
        let long = format!("( 1.1 NAME '{}' )", "a".repeat(3 << 20));
        let sup = format!("( 1.1 SUP {} )", "a".repeat(3 << 20));
        let not_text = vec![0xff; 3 << 20];
        let cases: [(&str, Vec<&[u8]>); 5] = [
            ("many types", many.iter().map(String::as_bytes).collect()),
            ("many names", vec![names.as_bytes()]),
            ("a long name", vec![long.as_bytes()]),
            ("a long `SUP`", vec![sup.as_bytes()]),
            ("bytes that are no text", vec![&not_text]),
        ];
        let past = cases.map(|(name, descriptions)| {
            let most = (1..=16).map(|step: usize| {
                let limit = step << 20;
                let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Buffer(Vec::new()));
                ctx.set_memory_limit(limit);
                drop(Schema::parse(descriptions.iter().copied()));
                ctx.memory_peak().saturating_sub(limit)
            });
            (name, most.max())
        });
        assert!(
            past.iter().all(|(_, most)| *most < Some(64 << 10)),
            "bytes past the limit: {past:?}"
        );
    }

    #[test]
    fn a_description_cut_off_anywhere_reads_as_far_as_it_goes() {
        let whole = "( 1.2 NAME ( 'a' 'b' ) SUP c SYNTAX '1.3.6.1.4.1.1466.115.121.1.7' )";
        for end in 0..=whole.len() {
            let schema = Schema::parse([&whole.as_bytes()[..end]]);
            assert!(schema.len() <= 3, "{end}");
        }
        let long = "x".repeat(10_000);
        let shared = format!("( 1.1 NAME 'base' SUP {long} )");
        let named = format!("( 1.2 NAME '{long}' SYNTAX 1.3.6.1.4.1.1466.115.121.1.27 )");
        let schema = Schema::parse([
            shared.as_bytes(),
            named.as_bytes(),
            b"( 1.3 NAME 'leaf' SUP BASE )",
        ]);
        assert_eq!(schema.syntax("leaf"), Syntax::Integer);
    }
}
