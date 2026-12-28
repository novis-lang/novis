//! The credential fields of a recorded request body, found before the body is written
//! (`rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`).
//!
//! A field whose name is one of [`NAMES`], in any case, has its value replaced with
//! [`super::REDACTED`] in a JSON body, a URL-encoded form and a multipart form. The scan reads
//! the bytes as tokens and never parses them whole, so a body the cap cut in the middle of a value
//! still has that value replaced, to the end of what was recorded. Every other body is kept as it
//! arrived and is marked unchecked. A recorded query string is read as a URL-encoded form
//! ([`redacted_query`]).
//!
//! **What it spends:** two passes over the recorded bytes, which the recorder already holds, and one
//! where no field is found. The scan keeps no list of the fields, because it runs after the request,
//! where no memory limit counts one.

use std::ops::Range;

/// The field names whose values are replaced, compared in lowercase.
pub const NAMES: [&str; 6] = ["password", "passwd", "secret", "token", "api_key", "apikey"];

/// How many replaced field names one body lists. A body with more lists the first ones.
pub const LISTED_MAX: usize = 32;

/// The longest boundary a multipart body is scanned for, which is the longest one RFC 2046 and
/// `Core\Request` allow. The scan compares it at each byte of the body, so its length multiplies
/// the work.
const BOUNDARY_MAX: usize = 70;

/// How a recorded request body is scanned, read from its `Content-Type`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Form {
    /// `application/json`, or a media type ending in `+json`.
    Json,
    /// `application/x-www-form-urlencoded`.
    Urlencoded,
    /// `multipart/form-data`, with its boundary of at most [`BOUNDARY_MAX`] bytes.
    Multipart(Vec<u8>),
    /// Any other type, or none: the body is kept and marked unchecked.
    #[default]
    Other,
}

impl Form {
    /// The form a `Content-Type` value names.
    #[must_use]
    pub fn of(content_type: Option<&str>) -> Self {
        let Some(value) = content_type else {
            return Self::Other;
        };
        let mut parts = value.split(';');
        let media = parts.next().unwrap_or_default().trim().to_ascii_lowercase();
        if media == "application/json" || media.ends_with("+json") {
            return Self::Json;
        }
        if media == "application/x-www-form-urlencoded" {
            return Self::Urlencoded;
        }
        if media == "multipart/form-data" {
            let boundary = parts.find_map(|part| {
                let (key, value) = part.split_once('=')?;
                key.trim()
                    .eq_ignore_ascii_case("boundary")
                    .then(|| value.trim().trim_matches('"').as_bytes())
            });
            if let Some(boundary) =
                boundary.filter(|boundary| (1..=BOUNDARY_MAX).contains(&boundary.len()))
            {
                return Self::Multipart(boundary.to_vec());
            }
        }
        Self::Other
    }
}

/// Calls `found` with each credential field's value in `body`, read as `form`: its byte range and
/// the field's name. The ranges are in order and never overlap. Gives `false` for [`Form::Other`],
/// which is not checked.
pub fn find(form: &Form, body: &[u8], found: impl FnMut(Range<usize>, &str)) -> bool {
    match form {
        Form::Json => json(body, found),
        Form::Urlencoded => urlencoded(body, found),
        Form::Multipart(boundary) => multipart(body, boundary, found),
        Form::Other => return false,
    }
    true
}

/// Whether `name` is one of [`NAMES`] in any case.
fn credential(name: &str) -> bool {
    NAMES.iter().any(|one| name.eq_ignore_ascii_case(one))
}

/// Whether the header `name` is one of [`NAMES`] or ends in one after a `-`, in any case and with
/// `-` read as `_`: `Token`, `X-Api-Key` and `X-Auth-Token` are, and `X-Tokens` is not.
#[must_use]
pub fn names_header(name: &str) -> bool {
    let name = name.to_ascii_lowercase().replace('-', "_");
    NAMES.iter().any(|credential| {
        name.strip_suffix(credential)
            .is_some_and(|before| before.is_empty() || before.ends_with('_'))
    })
}

fn json(body: &[u8], mut found: impl FnMut(Range<usize>, &str)) {
    let mut at = 0;
    while at < body.len() {
        if body[at] != b'"' {
            at += 1;
            continue;
        }
        let end = string_end(body, at);
        let colon = skip_space(body, end);
        if colon < body.len()
            && body[colon] == b':'
            && let Ok(key) = serde_json::from_slice::<String>(&body[at..end])
            && credential(&key)
        {
            let start = skip_space(body, colon + 1);
            let stop = value_end(body, start);
            if stop > start {
                found(start..stop, &key);
                at = stop;
                continue;
            }
        }
        at = end;
    }
}

/// The index after the string that opens at `at`, or the body's end when the string is cut.
fn string_end(body: &[u8], at: usize) -> usize {
    let mut i = at + 1;
    while i < body.len() {
        match body[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    body.len()
}

fn skip_space(body: &[u8], mut at: usize) -> usize {
    while at < body.len() && body[at].is_ascii_whitespace() {
        at += 1;
    }
    at
}

/// The index after the JSON value that starts at `at`: a string, a whole object or array, or a
/// scalar. A value the body cut ends at the body's end.
fn value_end(body: &[u8], at: usize) -> usize {
    match body.get(at) {
        None => at,
        Some(b'"') => string_end(body, at),
        Some(b'{' | b'[') => {
            let mut depth = 0usize;
            let mut i = at;
            while i < body.len() {
                match body[i] {
                    b'"' => {
                        i = string_end(body, i);
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return i + 1;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            body.len()
        }
        Some(_) => {
            let mut i = at;
            while i < body.len() && !matches!(body[i], b',' | b'}' | b']') {
                if body[i].is_ascii_whitespace() {
                    break;
                }
                i += 1;
            }
            i
        }
    }
}

/// `query`, a query string, with the value of each credential field and each of `spans`, byte
/// ranges of it, replaced with [`super::REDACTED`]. Ranges that overlap are replaced once.
#[must_use]
pub fn redacted_query(query: &str, spans: &[Range<usize>]) -> String {
    let mut spans = spans.to_vec();
    urlencoded(query.as_bytes(), |span, _| spans.push(span));
    spans.sort_by_key(|span| span.start);
    let mut out = String::with_capacity(query.len());
    let mut at = 0;
    for span in spans {
        if span.start < at || span.is_empty() {
            continue;
        }
        out.push_str(&query[at..span.start]);
        out.push_str(super::REDACTED);
        at = span.end;
    }
    out.push_str(&query[at..]);
    out
}

/// `address`, a URL or a reference to one, with the credentials of its query string replaced as
/// [`redacted_query`] does. An address with no query comes back as it is.
#[must_use]
pub fn redacted_address(address: &str) -> String {
    let (before, fragment) = address.split_at(address.find('#').unwrap_or(address.len()));
    match before.split_once('?') {
        Some((path, query)) => format!("{path}?{}{fragment}", redacted_query(query, &[])),
        None => address.to_owned(),
    }
}

fn urlencoded(body: &[u8], mut found: impl FnMut(Range<usize>, &str)) {
    let mut at = 0;
    for pair in body.split(|&byte| byte == b'&') {
        if let Some(eq) = pair.iter().position(|&byte| byte == b'=')
            && eq + 1 < pair.len()
        {
            let name = percent_decoded(&pair[..eq]);
            if credential(&name) {
                found(at + eq + 1..at + pair.len(), &name);
            }
        }
        at += pair.len() + 1;
    }
}

/// A form name with `+` as a space and each `%XX` decoded, lossily where it is not UTF-8.
fn percent_decoded(bytes: &[u8]) -> String {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
                match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                    Some(byte) => {
                        out.push(byte);
                        i += 3;
                        continue;
                    }
                    None => out.push(b'%'),
                }
            }
            byte => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn multipart(body: &[u8], boundary: &[u8], mut found: impl FnMut(Range<usize>, &str)) {
    let mut delimiter = b"--".to_vec();
    delimiter.extend_from_slice(boundary);
    let mut at = 0;
    while let Some(open) = position(&body[at..], &delimiter) {
        let headers = at + open + delimiter.len();
        let Some(blank) = position(&body[headers..], b"\r\n\r\n") else {
            break;
        };
        let start = headers + blank + 4;
        let next = position(&body[start..], &delimiter).map(|next| start + next);
        if let Some(name) =
            part_name(&body[headers..headers + blank]).filter(|name| credential(name))
        {
            let mut stop = next.unwrap_or(body.len());
            if next.is_some() && body[start..stop].ends_with(b"\r\n") {
                stop -= 2;
            }
            found(start..stop.max(start), &name);
        }
        match next {
            Some(next) => at = next,
            None => break,
        }
    }
}

/// The `name` a part's `Content-Disposition` header gives.
fn part_name(headers: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(headers);
    text.split("\r\n").find_map(|line| {
        let (key, value) = line.split_once(':')?;
        if !key.trim().eq_ignore_ascii_case("content-disposition") {
            return None;
        }
        value.split(';').find_map(|param| {
            let (key, value) = param.split_once('=')?;
            (key.trim() == "name").then(|| value.trim().trim_matches('"').to_owned())
        })
    })
}

fn position(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(form: &Form, body: &[u8]) -> Vec<(String, String)> {
        let mut names = Vec::new();
        let checked = find(form, body, |span, name| {
            names.push((
                name.to_owned(),
                String::from_utf8_lossy(&body[span]).into_owned(),
            ));
        });
        assert!(checked, "the form is checked");
        names
    }

    /// A header is a credential where its last words are one of [`NAMES`], and an address loses
    /// the credentials of its query and keeps its path and its fragment.
    #[test]
    fn a_header_named_as_a_credential_and_the_query_of_an_address_are_found() {
        for name in [
            "X-Api-Key",
            "token",
            "X-Auth-Token",
            "x-apikey",
            "X-Client-Secret",
        ] {
            assert!(names_header(name), "{name}");
        }
        for name in [
            "X-Tokens",
            "Secretary",
            "Accept",
            "Sec-WebSocket-Key",
            "X-Mytoken",
        ] {
            assert!(!names_header(name), "{name}");
        }
        assert_eq!(
            redacted_address("https://example.com/reset?a=1&Token=t0k#top"),
            "https://example.com/reset?a=1&Token=[redacted]#top"
        );
        for same in ["/orders/7", "/a#b?token=x", "/a?", ""] {
            assert_eq!(redacted_address(same), same);
        }
    }

    /// Each form finds its credential fields by name in any case, and a value the cap cut is
    /// found to the end of the bytes.
    #[test]
    fn production_record_keeps_no_secret_each_form_finds_its_credential_fields() {
        let json = br#"{"user":"ada","Password":"p\"w","nested":{"token":[1,{"a":"]"}]},"apikey":12, "note":"password"}"#;
        assert_eq!(
            names(&Form::Json, json),
            [
                ("Password".to_owned(), r#""p\"w""#.to_owned()),
                ("token".to_owned(), r#"[1,{"a":"]"}]"#.to_owned()),
                ("apikey".to_owned(), "12".to_owned()),
            ]
        );
        assert_eq!(
            names(&Form::Json, br#"{"secret":"cut her"#),
            [("secret".to_owned(), r#""cut her"#.to_owned())]
        );
        assert_eq!(
            names(
                &Form::Urlencoded,
                b"user=ada&pass%77d=x%20y&API_KEY=k&token="
            ),
            [
                ("passwd".to_owned(), "x%20y".to_owned()),
                ("API_KEY".to_owned(), "k".to_owned()),
            ]
        );
        let multipart = b"--b1\r\nContent-Disposition: form-data; name=\"user\"\r\n\r\nada\r\n\
            --b1\r\nContent-Disposition: form-data; name=\"password\"\r\n\r\nhunter2\r\n--b1--\r\n";
        assert_eq!(
            names(
                &Form::of(Some("multipart/form-data; boundary=b1")),
                multipart
            ),
            [("password".to_owned(), "hunter2".to_owned())]
        );
        assert_eq!(Form::of(Some("text/plain")), Form::Other);
        assert_eq!(
            Form::of(Some("application/vnd.api+json; charset=utf-8")),
            Form::Json
        );
        assert!(!find(&Form::Other, b"password=x", |_, _| {}));
    }

    /// The scan compares the boundary at each byte of the body, so a boundary longer than
    /// `Core\Request` accepts names no form.
    #[test]
    fn a_boundary_past_the_longest_valid_one_is_not_scanned_for() {
        let of = |length: usize| {
            let boundary = "-".repeat(length);
            Form::of(Some(&format!("multipart/form-data; boundary={boundary}")))
        };
        assert_eq!(of(70), Form::Multipart(vec![b'-'; 70]));
        assert_eq!(of(71), Form::Other);
        assert_eq!(of(300 << 10), Form::Other);
    }
}
