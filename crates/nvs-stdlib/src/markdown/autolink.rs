//! GFM's extended autolinks, which `pulldown-cmark` does not read:
//! `www.` links, `http://` and `https://` and `ftp://` links, and email
//! addresses written in text with no `<` and `>` around them.
//!
//! [`spans`] finds them in one run of a paragraph's text, and the renderer
//! writes each span as a link. The scan is one pass over the text: each
//! position is read once as a candidate start, and a span's own scan moves
//! the position past its end. Only the email form looks back, and never past
//! the end of the span before it.
//!
//! Three bounds keep the pass linear. A domain is read for at most
//! [`MAX_DOMAIN`] bytes, so a failed candidate inside a long run of domain
//! characters costs a bounded scan and not the rest of the run. The
//! parentheses of a span are counted once, before its end is trimmed. And a
//! span is read past an escaped character only where all the text after it
//! may be trimmed ([`trims_away`]), and no later candidate starts there.

use std::ops::Range;

/// One autolink: the text it covers and the URL it links to.
pub(super) struct Span {
    pub(super) range: Range<usize>,
    pub(super) url: String,
}

/// The schemes an extended URL autolink starts with.
const SCHEMES: &[&str] = &["http://", "https://", "ftp://"];

/// Every extended autolink in `text`, in order and not overlapping.
///
/// `escapes` is where each backslash-escaped character of `text` starts, in
/// order. cmark-gfm reads a `www.` or URL autolink in the source, where an
/// escaped character is still `\` and the character. So such a link does not
/// start where its `www.` or scheme holds one, and it ends before one
/// ([`unescaped`]). An email autolink is read in the text, as cmark-gfm
/// reads it, so `<foo\+@bar.example.com>` links `foo+@bar.example.com`.
pub(super) fn spans(text: &str, escapes: &[usize]) -> Vec<Span> {
    let bytes = text.as_bytes();
    let escaped_in = |range: Range<usize>| {
        let first = escapes.partition_point(|&at| at < range.start);
        escapes.get(first).is_some_and(|&at| at < range.end)
    };
    let mut out = Vec::new();
    let mut done = 0;
    let mut at = 0;
    while at < bytes.len() {
        let before = at.checked_sub(1).map(|i| bytes[i]);
        let span = if bytes[at] == b'@' {
            email(text, done, at)
        } else if text[at..].starts_with("www.")
            && before
                .is_none_or(|b| b.is_ascii_whitespace() || matches!(b, b'*' | b'_' | b'~' | b'('))
            && !escaped_in(at..at + "www.".len())
        {
            unescaped(text, escapes, at, 0)
        } else if before.is_none_or(|b| !b.is_ascii_alphanumeric()) {
            SCHEMES
                .iter()
                .find(|scheme| text[at..].starts_with(*scheme))
                .filter(|scheme| !escaped_in(at..at + scheme.len()))
                .and_then(|scheme| unescaped(text, escapes, at, scheme.len()))
        } else {
            None
        };
        match span {
            Some(span) => {
                at = span.range.end;
                done = at;
                crate::html::pushed(&mut out, span);
            }
            None => at += text[at..].chars().next().map_or(1, char::len_utf8),
        }
    }
    out
}

/// The span [`link`] reads in `text`, or, when that span holds an escaped
/// character after `start`, the span it reads in `text` up to that character.
///
/// The span up to the escaped character is read first. The whole one may run
/// to the end of the paragraph, and the next candidate may start right after
/// the escaped character, so reading the whole one for each would cost the
/// square of their number.
fn unescaped(text: &str, escapes: &[usize], start: usize, scheme: usize) -> Option<Span> {
    let first = escapes.partition_point(|&at| at <= start);
    let Some(&escape) = escapes.get(first) else {
        return link(text, start, scheme);
    };
    host(text, start, scheme)?;
    let before = &text[..escape];
    let cut = link(before, start, scheme)?;
    if path_end(before, start) < escape || !trims_away(&text[escape..]) {
        return Some(cut);
    }
    let whole = link(text, start, scheme)?;
    Some(if whole.range.end > escape { cut } else { whole })
}

/// Whether [`trimmed`] may remove everything from the start of `rest`, an
/// escaped character inside a link, to the end of that link's path:
/// punctuation, closing parentheses and whole entities.
///
/// It reads up to the first character that stays. A `www.` or a scheme has a
/// letter outside an entity, so it reads past no candidate.
fn trims_away(rest: &str) -> bool {
    // Whether the `&` of an entity was read and its `;` was not. The escaped
    // character itself may be inside an entity that starts before it.
    let mut entity = false;
    for (at, byte) in rest.bytes().enumerate() {
        #[cfg(test)]
        PATH_READ.with(|read| read.set(read.get() + 1));
        entity = match byte {
            b'<' => break,
            _ if byte.is_ascii_whitespace() => break,
            b'?' | b'!' | b'.' | b',' | b':' | b'*' | b'_' | b'~' | b')' if !entity => false,
            b'&' if !entity => true,
            b';' if entity || at == 0 => false,
            _ if byte.is_ascii_alphanumeric() && (entity || at == 0) => true,
            _ => return false,
        };
    }
    !entity
}

/// Whether `byte` may appear in a domain: a letter, a digit, `-`, `_` or
/// `.`. A byte of a non-ASCII character counts, as cmark-gfm counts it.
fn domain_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.') || byte >= 0x80
}

/// The longest domain an autolink reads, in bytes. A DNS name is at most 253.
const MAX_DOMAIN: usize = 256;

/// The length of the valid domain at the start of `text`, or `None`.
///
/// A valid domain is segments of letters, digits, `_` and `-` between
/// periods, with no `_` in its last two segments, and no longer than
/// [`MAX_DOMAIN`]. `period` says whether it must hold one.
fn domain(text: &str, period: bool) -> Option<usize> {
    let run = text
        .bytes()
        .take(MAX_DOMAIN + 1)
        .take_while(|&b| domain_byte(b))
        .count();
    if run > MAX_DOMAIN || !text.is_char_boundary(run) {
        return None;
    }
    let core = text[..run].trim_end_matches('.');
    if core.is_empty() || (period && !core.contains('.')) {
        return None;
    }
    let underscore = core
        .rsplit('.')
        .take(2)
        .any(|segment| segment.contains('_'));
    (!underscore).then_some(run)
}

/// `end` moved back past the punctuation GFM leaves out of an autolink's end.
fn trimmed(text: &str, start: usize, mut end: usize) -> usize {
    let opens = text[start..end].matches('(').count();
    let mut closes = text[start..end].matches(')').count();
    loop {
        let link = &text[start..end];
        let Some(last) = link.bytes().last() else {
            return end;
        };
        match last {
            b'?' | b'!' | b'.' | b',' | b':' | b'*' | b'_' | b'~' => end -= 1,
            b')' if closes > opens => {
                closes -= 1;
                end -= 1;
            }
            b';' => {
                let name = link[..link.len() - 1]
                    .bytes()
                    .rev()
                    .take_while(u8::is_ascii_alphanumeric)
                    .count();
                let amp = link.len() - 1 - name;
                if name > 0 && amp > 0 && link.as_bytes()[amp - 1] == b'&' {
                    // An entity's name holds no parenthesis, so the counts
                    // stay as they are.
                    end = start + amp - 1;
                } else {
                    return end;
                }
            }
            _ => return end,
        }
    }
}

/// The end of the path after a domain ending at `at`: every character up to
/// whitespace or `<`.
fn path_end(text: &str, at: usize) -> usize {
    let length = text[at..]
        .bytes()
        .take_while(|&b| !b.is_ascii_whitespace() && b != b'<')
        .count();
    #[cfg(test)]
    PATH_READ.with(|read| read.set(read.get() + length));
    at + length
}

#[cfg(test)]
thread_local! {
    /// How many bytes [`path_end`] and [`trims_away`] read on this thread.
    static PATH_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Where the domain of the link starting at `start` ends. `scheme` is the
/// length of the link's scheme, and `0` for a `www.` link.
fn host(text: &str, start: usize, scheme: usize) -> Option<usize> {
    let from = start + scheme;
    domain(&text[from..], scheme == 0).map(|length| from + length)
}

/// The autolink starting at `start`, a `www.` or a URL one. `scheme` is
/// [`host`]'s.
fn link(text: &str, start: usize, scheme: usize) -> Option<Span> {
    let end = trimmed(text, start, path_end(text, host(text, start, scheme)?));
    let (least, before) = if scheme == 0 {
        ("www.".len(), "http://")
    } else {
        (scheme, "")
    };
    (end > start + least).then(|| Span {
        range: start..end,
        url: address(before, &text[start..end]),
    })
}

/// `before` and `written` as one text, once the request can afford it. Like
/// [`spans`]' list, it runs under [`crate::html::caught`].
fn address(before: &str, written: &str) -> String {
    let mut url = String::new();
    crate::html::roomy(&mut url, before.len() + written.len());
    url.push_str(before);
    url.push_str(written);
    url
}

/// The email autolink whose `@` is at `at`, its local part starting no
/// earlier than `done`.
fn email(text: &str, done: usize, at: usize) -> Option<Span> {
    let bytes = text.as_bytes();
    let local = bytes[done..at]
        .iter()
        .rev()
        .take_while(|&&b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'+'))
        .count();
    if local == 0 {
        return None;
    }
    let start = at - local;
    let run = bytes[at + 1..]
        .iter()
        .take_while(|&&b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        .count();
    let host = text[at + 1..at + 1 + run].trim_end_matches('.');
    if !host.contains('.') || host.ends_with(['-', '_']) {
        return None;
    }
    let end = at + 1 + host.len();
    Some(Span {
        range: start..end,
        url: address("mailto:", &text[start..end]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`unescaped`] as its first sentence defines it, with the whole span
    /// read first.
    fn defined(text: &str, escapes: &[usize], start: usize, scheme: usize) -> Option<Span> {
        let span = link(text, start, scheme)?;
        let first = escapes.partition_point(|&at| at <= start);
        match escapes.get(first) {
            Some(&at) if at < span.range.end => link(&text[..at], start, scheme),
            _ => Some(span),
        }
    }

    /// Every text of a start and a few pieces, with every punctuation
    /// character after the start as the first escaped one.
    #[test]
    fn a_link_with_an_escaped_character_is_the_one_the_definition_gives() {
        const PIECES: &[&str] = &["a", ".", "_", ")", "(", "&", "amp", ";", " ", "-"];
        const LENGTH: u32 = if cfg!(miri) { 2 } else { 4 };
        let read = |span: Option<Span>| span.map(|span| (span.range, span.url));
        let mut links = 0;
        for (head, scheme) in [
            ("www.", 0),
            ("www.a.b", 0),
            ("www.a.b&amp", 0),
            ("http://", 7),
            ("http://a", 7),
        ] {
            for mut code in 0..PIECES.len().pow(LENGTH) {
                let mut text = head.to_owned();
                for _ in 0..LENGTH {
                    text.push_str(PIECES[code % PIECES.len()]);
                    code /= PIECES.len();
                }
                for escape in head.len()..text.len() {
                    if !text.as_bytes()[escape].is_ascii_punctuation() {
                        continue;
                    }
                    let found = read(unescaped(&text, &[escape], 0, scheme));
                    links += usize::from(found.is_some());
                    assert_eq!(
                        found,
                        read(defined(&text, &[escape], 0, scheme)),
                        "{text:?} with the character at {escape} escaped"
                    );
                }
            }
        }
        assert!(links > 0);
    }

    #[test]
    fn many_links_with_escaped_characters_read_the_text_a_few_times() {
        const MANY: usize = 200;
        for (piece, escaped) in [
            ("(www._a.b.c", 5),
            ("(www.a.b_", 8),
            ("(http://a_", 9),
            ("(www.a.b!!!!", 8),
            ("(www.a.b&amp;", 8),
        ] {
            let text = piece.repeat(MANY);
            let escapes: Vec<usize> = (0..MANY).map(|at| at * piece.len() + escaped).collect();
            let before = PATH_READ.get();
            let _ = spans(&text, &escapes);
            let read = PATH_READ.get() - before;
            assert!(
                read <= 4 * text.len(),
                "{read} bytes read of {} for {piece}",
                text.len()
            );
        }
    }
}
