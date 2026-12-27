//! Ranged attribute retrieval: a multi-valued attribute too long for one answer, fetched to its end and returned whole under its plain name
//!
//! Active Directory sends at most `MaxValRange` values of one attribute in an
//! entry (1500 by default). Past that it sends `member;range=0-1499` instead of
//! `member`, and the client asks for `member;range=1500-*` with a base search
//! on the same entry, and so on until an answer's range ends in `*`
//! (`rule:core-classes/ldap-value-types`). [`complete`] runs
//! that loop for every ranged attribute of an entry before [`Cursor::next`]
//! returns it, so no caller sees a range option or a partial list.
//!
//! Each step is one base search, run on the connection the entry came from
//! while the search that found it waits between pages. The merged list is the
//! whole attribute, held in the entry for as long as the entry is.
//!
//! The server chooses how many attributes an entry has and how many of them
//! are ranged, so the merge finds an attribute's place in a map, and its work
//! grows with the entry and not with its square.

use std::collections::HashMap;

use crate::conn::{Connection, Cursor, beyond_memory, out_of_memory};
use crate::error::{Error, Kind};
use crate::proto::{Attribute, Entry, Filter, Scope, SearchRequest};

/// [`crate::fuzz`]'s door to the private merge of this module.
#[path = "fuzz/ranged.rs"]
pub(crate) mod fuzz_door;

/// An attribute description with a `range=<first>-<last>` option, split into
/// the description without that option, the first index and the last one,
/// which is `None` for `*`: the range runs to the end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Range {
    /// The description with the range option removed, `member` for `member;range=0-1499`.
    pub plain: String,
    /// The index of the first value the answer carries.
    pub first: u64,
    /// The index of the last value it carries, or `None` when it carries the rest.
    pub last: Option<u64>,
}

/// The range `name` carries, or `None` for a name with no `range=` option or
/// one that does not read as `<first>-<last>` or `<first>-*`.
#[must_use]
pub fn parse(name: &str) -> Option<Range> {
    let mut parts = name.split(';');
    let mut plain = parts.next()?.to_owned();
    let mut found = None;
    for option in parts {
        let bounds = option
            .get(..6)
            .filter(|head| head.eq_ignore_ascii_case("range="))
            .map(|_| &option[6..]);
        match bounds {
            Some(bounds) if found.is_none() => {
                let (first, last) = bounds.split_once('-')?;
                let first = first.parse().ok()?;
                let last = match last {
                    "*" => None,
                    digits => Some(digits.parse().ok()?),
                };
                found = Some((first, last));
            }
            _ => {
                plain.push(';');
                plain.push_str(option);
            }
        }
    }
    let (first, last) = found?;
    Some(Range { plain, first, last })
}

/// `entry` with every ranged attribute fetched to its end over `connection`
/// and named by its plain description. The attributes of that name the server
/// sent, ranged or plain, become one, with the values of the plain ones first.
///
/// # Errors
///
/// Every failure the follow-up searches report, and [`Kind::Protocol`] for an
/// answer whose range does not start where the last one ended.
pub fn complete(connection: &mut Connection, entry: Entry) -> Result<Entry, Error> {
    complete_with(entry, |dn, plain, from| fetch(connection, dn, plain, from))
}

/// The attribute that ranged attributes of one name become.
#[derive(Default)]
struct Merged {
    /// Where it is in the entry, once it has a place.
    home: Option<usize>,
    /// The values of the ranges.
    values: Vec<Vec<u8>>,
}

/// Adds `more` after `list`, and copies nothing when `list` is empty.
fn join(list: &mut Vec<Vec<u8>>, mut more: Vec<Vec<u8>>) {
    if list.is_empty() {
        *list = more;
    } else {
        list.append(&mut more);
    }
}

/// [`complete`], with `follow_up` giving the values of an entry's attribute
/// from an index on.
fn complete_with(
    mut entry: Entry,
    mut follow_up: impl FnMut(&str, &str, u64) -> Result<Option<Slice>, Error>,
) -> Result<Entry, Error> {
    let mut ranged: HashMap<String, Merged> = HashMap::new();
    for attribute in &mut entry.attributes {
        let Some(range) = parse(&attribute.name) else {
            continue;
        };
        let mut values = std::mem::take(&mut attribute.values);
        let mut last = range.last;
        while let Some(ended) = last {
            // An attribute with an index past `u64::MAX` does not exist.
            let Some(next) = ended.checked_add(1) else {
                return Err(Error::new(
                    Kind::Protocol,
                    "the server sent a range that ends at the largest index there is",
                ));
            };
            match follow_up(&entry.dn, &range.plain, next)? {
                Some(slice) => {
                    // The merged list asks the request's budget for each new
                    // block, old and new held at once, and the loop stops once
                    // the request is past its ceiling.
                    let wanted = values.len() + slice.values.len();
                    if wanted > values.capacity() {
                        let block = wanted.max(values.capacity().saturating_mul(2));
                        let bytes = block.saturating_mul(std::mem::size_of::<Vec<u8>>());
                        if !nvs_runtime::budget::affords(bytes) {
                            return Err(beyond_memory("a ranged attribute"));
                        }
                        values.reserve_exact(block - values.len());
                    }
                    values.extend(slice.values);
                    if out_of_memory() {
                        return Err(beyond_memory("a ranged attribute"));
                    }
                    last = slice.last;
                }
                None => break,
            }
        }
        let merged = ranged.entry(range.plain.to_ascii_lowercase()).or_default();
        join(&mut merged.values, values);
        attribute.name = range.plain;
    }
    if ranged.is_empty() {
        return Ok(entry);
    }
    let mut attributes: Vec<Attribute> = Vec::with_capacity(entry.attributes.len());
    for attribute in entry.attributes {
        if let Some(merged) = ranged.get_mut(&attribute.name.to_ascii_lowercase()) {
            if let Some(home) = merged.home {
                join(&mut attributes[home].values, attribute.values);
                continue;
            }
            merged.home = Some(attributes.len());
        }
        attributes.push(attribute);
    }
    for merged in ranged.into_values() {
        if let Some(home) = merged.home {
            join(&mut attributes[home].values, merged.values);
        }
    }
    Ok(Entry {
        dn: entry.dn,
        attributes,
    })
}

/// One answer of a follow-up: its values, and the last index it carries, or
/// `None` when it carries the rest.
struct Slice {
    values: Vec<Vec<u8>>,
    last: Option<u64>,
}

/// The values of `plain` on the entry at `dn` from index `from` on, or
/// `None` when the entry no longer carries a range of it.
fn fetch(
    connection: &mut Connection,
    dn: &str,
    plain: &str,
    from: u64,
) -> Result<Option<Slice>, Error> {
    let every = Filter::Present("objectClass".to_owned());
    let asked = format!("{plain};range={from}-*");
    let mut cursor = Cursor::single(&SearchRequest {
        base: dn,
        scope: Scope::Base,
        filter: &every,
        attributes: &[asked.as_str()],
        page_size: 1,
        size_limit: 0,
        time_limit: 0,
        sort: None,
        window: None,
        show_deleted: false,
    });
    let mut found = None;
    // A base search has one entry at most, and the loop runs to the end so
    // the connection is settled when it returns.
    while let Some(next) = cursor.next(connection) {
        if let Some(slice) = slice_of(next?, plain, from)? {
            found = Some(slice);
        }
    }
    Ok(found)
}

/// The values of `plain` from index `from` on that `answer` carries, or
/// `None` when it carries no range of it.
fn slice_of(answer: Entry, plain: &str, from: u64) -> Result<Option<Slice>, Error> {
    let mut found = None;
    for attribute in answer.attributes {
        let Some(range) = parse(&attribute.name) else {
            continue;
        };
        if !range.plain.eq_ignore_ascii_case(plain) {
            continue;
        }
        // A range that ends before it starts, or one that carries no
        // value but asks for more, would never reach its end.
        if range.first != from
            || range.last.is_some_and(|last| last < from)
            || (range.last.is_some() && attribute.values.is_empty())
        {
            return Err(Error::new(
                Kind::Protocol,
                format!(
                    "the server answered `{};range={from}-*` with `{}`, which does not \
                     continue the range",
                    nvs_runtime::quoted(plain),
                    nvs_runtime::quoted(&attribute.name)
                ),
            ));
        }
        found = Some(Slice {
            values: attribute.values,
            last: range.last,
        });
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An entry with one value for each name, and the value is its position.
    fn entry(names: &[&str]) -> Entry {
        let attributes = names.iter().zip(b'0'..).map(|(name, value)| Attribute {
            name: (*name).to_owned(),
            values: vec![vec![value]],
        });
        Entry {
            dn: "CN=Staff,DC=example,DC=test".to_owned(),
            attributes: attributes.collect(),
        }
    }

    #[test]
    fn a_range_that_ends_at_the_largest_index_is_a_protocol_error() {
        let sent = entry(&["a;range=0-18446744073709551615"]);
        let error = complete_with(sent, |_, _, from| panic!("asked from {from}"))
            .expect_err("no index follows the largest one");
        assert_eq!(error.kind(), Kind::Protocol);
    }

    /// A server may answer with an attribute name as long as its message, and the error quotes the
    /// start.
    #[test]
    fn a_long_name_of_a_wrong_range_is_cut_in_the_error() {
        let plain = "a".repeat(1 << 20);
        let sent = entry(&[&format!("{plain};range=5-6")]);
        let error = slice_of(sent, &plain, 1).err();
        let error = error.expect("the range starts at another index");
        assert_eq!(error.kind(), Kind::Protocol);
        assert!(
            error.to_string().len() < 512,
            "the error has the whole name"
        );
    }

    #[test]
    fn every_attribute_of_a_ranged_name_becomes_one() {
        let sent = entry(&["a;range=0-*", "cn", "A", "A;range=0-0", "b", "b"]);
        let merged = complete_with(sent, |_, plain, from| {
            assert_eq!((plain, from), ("A", 1));
            Ok(Some(Slice {
                values: vec![b"last".to_vec()],
                last: None,
            }))
        })
        .expect("the ranges end");
        let names: Vec<&str> = merged.attributes.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["a", "cn", "b", "b"]);
        let expected: [&[u8]; 4] = [b"2", b"0", b"3", b"last"];
        assert_eq!(merged.attributes[0].values, expected);
    }

    #[test]
    fn a_range_option_splits_from_its_description() {
        assert_eq!(
            parse("member;range=0-1499"),
            Some(Range {
                plain: "member".to_owned(),
                first: 0,
                last: Some(1499)
            })
        );
        assert_eq!(
            parse("member;Range=1500-*"),
            Some(Range {
                plain: "member".to_owned(),
                first: 1500,
                last: None
            })
        );
        assert_eq!(
            parse("member;binary;range=3-4").map(|range| range.plain),
            Some("member;binary".to_owned())
        );
        for name in [
            "member",
            "member;range=",
            "member;range=1",
            "member;range=a-*",
        ] {
            assert_eq!(parse(name), None, "{name}");
        }
    }
}
