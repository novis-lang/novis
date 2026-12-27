//! `rule:errors/record-transformations`'s control-byte and bidi transformations, over one implementation.
//!
//! The table is `rule:tooling/terminal-output-is-a-sink`
//! 's, unchanged, and the bidi rule is
//! `rule:security/bidi-predicate`'s
//! predicate called rather than restated. What `rule:errors/diagnostic-record` adds is *where* they
//! run: on the way into the record, not on the way out of a rendering, so
//! every rendering inherits one answer and none may weaken it.
//!
//! # Why the JSON rendering pays for it too
//!
//! Framing already makes substitution unnecessary for safety in JSON. It is
//! applied anyway because a value must not read differently depending on which
//! rendering someone is looking at, or the renderings stop being views of one
//! record — `rule:errors/record-transformations`'s own paragraph.
//!
//! # What this closes
//!
//! CWE-117 for the plaintext rendering. A human-readable log line is not
//! `"$k=$v"` concatenation here: it renders nodes whose control bytes are
//! already substituted, so a newline inside a tainted value cannot forge an
//! entry. That is the property `rule:errors/log-write` chose JSON Lines to guarantee, preserved as the condition on adding a
//! human-readable target at all.

use std::borrow::Cow;

use crate::bidi::{Unterminated, unterminated};

/// The replacement character an unterminated bidi control and a C1 code point
/// both become — `rule:tooling/terminal-output-is-a-sink`'s table, whose own column says why C1 loses its
/// identity rather than taking a Control Picture.
const REPLACEMENT: char = '\u{FFFD}';

/// `text` with `rule:tooling/terminal-output-is-a-sink`'s substitutions applied: every C0 byte but `LF`
/// and `TAB` as its U+2400-block Control Picture, `DEL` as `␡`, every C1 code
/// point as `�`, and every **unterminated** directional control as `�`.
///
/// A balanced directional control passes through — it is legitimate text, and
/// `rule:security/bidi-predicate`'s whole point is that banning the characters outright breaks
/// Arabic and Hebrew.
///
/// The whole string is one span for `rule:security/bidi-predicate`'s purposes, because what a
/// span is, is the caller's decision (`rule:security/bidi-boundaries`): a record's text node is one
/// value, so a scope it opens has the whole of that value to close in.
///
/// # Why a [`Cow`] rather than a `String`
///
/// `rule:tooling/terminal-output-is-a-sink`'s rule is uniform, so the terminal sink runs this on **every**
/// `echo` — and text with nothing to substitute is nearly all of the output a
/// program writes. Answering the borrow there keeps that path at one scan and
/// no allocation, which is what makes a rule that cannot be switched off
/// affordable on the hot path, where latency is what it would cost. A caller
/// that owns
/// the result regardless — [`crate::Rendered::new`], building a record —
/// takes `.into_owned()` and is exactly where it was.
#[must_use]
pub fn substitute(text: &str) -> Cow<'_, str> {
    plan(text).text()
}

/// What [`substitute`] writes for a text, measured without writing it, for a
/// caller that asks for the room first.
#[derive(Debug)]
pub struct Plan<'a> {
    /// The text the plan substitutes.
    text: &'a str,
    /// How many bytes the substitutions add.
    extra: usize,
    /// The unterminated controls, where a control's lead byte appeared.
    open: Option<Unterminated>,
}

/// Measures `text` for [`Plan`], in one pass over ordinary text. The bidi
/// predicate walks the text again only when a control's lead byte appeared.
#[must_use]
pub fn plan(text: &str) -> Plan<'_> {
    let (extra, lead) = scan(text.as_bytes());
    let open = lead.then(|| unterminated(text));
    Plan { text, extra, open }
}

impl<'a> Plan<'a> {
    /// How many bytes [`Plan::text`] writes. A replaced directional control is
    /// as long as its replacement.
    #[must_use]
    pub fn written_len(&self) -> usize {
        self.text.len() + self.extra
    }

    /// Whether any character changes.
    #[must_use]
    pub fn changes(&self) -> bool {
        self.extra > 0 || self.open.as_ref().is_some_and(|open| !open.is_empty())
    }

    /// What [`substitute`] answers: the borrow where nothing changes, and
    /// otherwise one allocation of [`Plan::written_len`] bytes.
    #[must_use]
    pub fn text(&self) -> Cow<'a, str> {
        if !self.changes() {
            return Cow::Borrowed(self.text);
        }
        let mut out = String::with_capacity(self.written_len());
        for (offset, c) in self.text.char_indices() {
            let open = self.text.as_bytes()[offset] == crate::bidi::LEAD_BYTE
                && self.open.as_ref().is_some_and(|open| open.contains(offset));
            out.push(if open {
                REPLACEMENT
            } else {
                substituted(c).unwrap_or(c)
            });
        }
        Cow::Owned(out)
    }
}

/// How many bytes [`substituted`] adds to `bytes`, and whether they have
/// [`crate::bidi::LEAD_BYTE`], in one pass.
///
/// It reads bytes: a C0 and `DEL` are one byte each and become three. A C1 is
/// `0xC2` and then `0x80..=0x9F`, and becomes three too. So no character is
/// decoded.
fn scan(bytes: &[u8]) -> (usize, bool) {
    #[cfg(test)]
    crate::passes::note();
    let (mut extra, mut lead) = (0, false);
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'\n' | b'\t' => {}
            0x00..=0x1F | 0x7F => extra += 2,
            0xC2 if matches!(bytes.get(i + 1), Some(0x80..=0x9F)) => extra += 1,
            crate::bidi::LEAD_BYTE => lead = true,
            _ => {}
        }
    }
    (extra, lead)
}

/// What `c` becomes under `rule:tooling/terminal-output-is-a-sink`'s table, or `None` where it passes
/// through.
///
/// The bidi row is not here: it is a property of the *span*, not of the
/// character, so [`substitute`] applies it from `rule:security/bidi-predicate`'s predicate.
fn substituted(c: char) -> Option<char> {
    match c {
        // Legitimate text layout, and no terminal parses either as an
        // introducer.
        '\n' | '\t' => None,
        // Every other C0, `ESC` and a bare `CR` included — the U+2400 block is
        // one code point per input byte and is laid out to match.
        '\u{0}'..='\u{1F}' => char::from_u32('\u{2400}' as u32 + c as u32),
        '\u{7F}' => Some('\u{2421}'),
        // Several terminals still parse a C1 as a CSI introducer, and the
        // U+2400 block has no glyph for one.
        '\u{80}'..='\u{9F}' => Some(REPLACEMENT),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `rule:tooling/terminal-output-is-a-sink`'s table, row by row.
    #[test]
    fn every_control_byte_takes_its_row() {
        assert_eq!(substitute("a\u{1B}b"), "a\u{241B}b");
        assert_eq!(substitute("a\rb"), "a\u{240D}b");
        assert_eq!(substitute("a\0b"), "a\u{2400}b");
        assert_eq!(substitute("a\u{7F}b"), "a\u{2421}b");
        assert_eq!(substitute("a\u{9B}b"), "a\u{FFFD}b");
    }

    /// `LF` and `TAB` are the two rows that pass through, so a dump keeps the
    /// layout a value actually has.
    #[test]
    fn newline_and_tab_pass_through() {
        assert_eq!(substitute("a\nb\tc"), "a\nb\tc");
    }

    /// `rule:security/bidi-predicate`'s predicate, not a ban: a balanced scope is legitimate text.
    #[test]
    fn a_balanced_directional_control_passes_through() {
        let text = "\u{2066}user_id\u{2069}";
        assert_eq!(substitute(text), text);
    }

    /// The unterminated one is replaced where it stands, and only it — the
    /// text around it is untouched.
    #[test]
    fn an_unterminated_directional_control_is_replaced() {
        assert_eq!(substitute("a\u{202E}b"), "a\u{FFFD}b");
        assert_eq!(substitute("\u{2066}a\u{202E}b"), "\u{FFFD}a\u{FFFD}b");
    }

    /// Ordinary text is returned unchanged, which is the path a dump takes on
    /// essentially every value.
    #[test]
    fn ordinary_text_is_unchanged() {
        assert_eq!(substitute("hello, world"), "hello, world");
        assert_eq!(substitute("خطأ"), "خطأ");
        assert_eq!(substitute(""), "");
    }

    /// And it is unchanged *without being copied* — the property the terminal
    /// sink depends on, since `rule:tooling/terminal-output-is-a-sink` runs this on every `echo` and
    /// almost every one of them has nothing to substitute. Asserted as the
    /// [`Cow`] variant rather than as a timing, because "no allocation" is
    /// what the borrow means here.
    #[test]
    fn ordinary_text_is_not_copied() {
        assert!(matches!(substitute("hello, world"), Cow::Borrowed(_)));
        assert!(matches!(substitute("a\u{1B}b"), Cow::Owned(_)));
    }

    /// Ordinary text is read once, and the bidi predicate walks it only when
    /// a control's lead byte appears.
    #[test]
    fn ordinary_text_is_scanned_once() {
        crate::passes::take();
        assert_eq!(substitute("hello, ©°"), "hello, ©°");
        assert_eq!(crate::passes::take(), 1);
        assert_eq!(substitute("a\u{202E}b"), "a\u{FFFD}b");
        assert_eq!(crate::passes::take(), 2);
    }

    /// The byte scan finds exactly the code points [`substituted`] replaces,
    /// alone and between two other characters, over the first three blocks. The
    /// length it adds is the length written.
    #[test]
    fn the_byte_scan_finds_exactly_what_is_substituted() {
        for c in ('\0'..='\u{2FF}').chain(['\u{2028}', '\u{FFFD}']) {
            for text in [c.to_string(), format!("a{c}b")] {
                let plan = plan(&text);
                assert_eq!(plan.changes(), substituted(c).is_some(), "{c:?}");
                assert_eq!(plan.written_len(), plan.text().len(), "{c:?}");
            }
        }
    }
}
