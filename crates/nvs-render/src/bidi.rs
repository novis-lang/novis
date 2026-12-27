//! `rule:security/bidi-predicate`'s
//! predicate: a bidirectional control that opens a directional scope and never
//! closes it inside the span that opened it.
//!
//! **One rule, and every caller reads it from here.** The lexer calls it per
//! source span and makes a failure a hard compile error; `Core\Html::escape`
//! and `Core\Cli`'s output sink call it and substitute `U+FFFD` for each
//! control it names. No caller restates the rule — that is the whole reason
//! the predicate lives in one module rather than beside the lexer's string
//! handling.
//!
//! **It lives in this crate rather than in `nvs-syntax` because this crate is
//! the leaf.** `rule:errors/diagnostic-record` puts the record model below both the runtime and the compiler front end,
//! and `rule:errors/record-transformations` routes bidi through this predicate — so with
//! `nvs-runtime` a dependent, `nvs-render` → `nvs-syntax` → `nvs-diagnostics`
//! would close a cycle. Living here keeps
//! `rule:security/bidi-predicate`'s one rule one implementation, which `nvs-syntax`
//! reads from below. The crate docs' § *Where this sits* is the home of
//! that reasoning.
//!
//! **What a span is, is the caller's decision** (`rule:security/bidi-boundaries`): the
//! lexer passes one *line* of a token, so a heredoc cannot open a scope on one
//! line and close it on the next; a sink passes one whole write. Per-line is
//! strictly the stronger reading — a text whose every line balances balances as
//! a whole — so this module needs no mode flag to serve both.
//!
//! The model is deliberately simpler than [UAX #9](https://www.unicode.org/reports/tr9/):
//! two independent scopes, embeddings/overrides and isolates, each a stack that
//! an opener pushes and its own terminator pops (popping nothing when empty, so
//! a stray `PDF`/`PDI` closes nothing and is not an error). The question here is
//! not how a span renders — that needs the real algorithm — but whether it ends
//! with a scope open, which the stacks answer soundly. The simplification can
//! only over-approximate towards rejecting.
//!
//! `LRM`/`RLM` (U+200E/U+200F) are marks rather than scopes and are not covered:
//! they open nothing, so they cannot be unterminated. Neither are zero-width and
//! invisible characters, nor homoglyphs, each for the reason
//! `rule:security/bidi-scope-is-the-whole-target` gives.

/// Embedding and override openers, closed by `PDF` (U+202C).
const LRE: char = '\u{202A}';
const RLE: char = '\u{202B}';
const PDF: char = '\u{202C}';
const LRO: char = '\u{202D}';
const RLO: char = '\u{202E}';

/// Isolate openers, closed by `PDI` (U+2069).
const LRI: char = '\u{2066}';
const RLI: char = '\u{2067}';
const FSI: char = '\u{2068}';
const PDI: char = '\u{2069}';

/// The first byte of every control above in UTF-8. Each of the nine is in the
/// `U+2000` block, so each begins `0xE2`. A sink scans for this byte and asks
/// for the predicate only when it appears.
pub const LEAD_BYTE: u8 = 0xE2;

/// The Unicode name of one of the seven openers, for a diagnostic that has to
/// name a character the reader cannot see.
#[must_use]
pub fn control_name(c: char) -> &'static str {
    match c {
        LRE => "LEFT-TO-RIGHT EMBEDDING",
        RLE => "RIGHT-TO-LEFT EMBEDDING",
        LRO => "LEFT-TO-RIGHT OVERRIDE",
        RLO => "RIGHT-TO-LEFT OVERRIDE",
        LRI => "LEFT-TO-RIGHT ISOLATE",
        RLI => "RIGHT-TO-LEFT ISOLATE",
        FSI => "FIRST STRONG ISOLATE",
        _ => "BIDIRECTIONAL CONTROL",
    }
}

/// The terminator the caller must write to close `c`, for the same reason.
#[must_use]
pub fn terminator_of(c: char) -> &'static str {
    match c {
        LRI | RLI | FSI => "U+2069 POP DIRECTIONAL ISOLATE",
        _ => "U+202C POP DIRECTIONAL FORMATTING",
    }
}

/// The directional controls of a text that are still open when the text ends.
///
/// This is the whole rule. [`first_unterminated`] is the lexer's view of it;
/// a sink that substitutes asks this about each control it meets.
///
/// **What it spends:** one bit for every three bytes of the text, and nothing
/// where no control is open. A control is three bytes long, so two of them
/// never share a bit. A table of offsets would be several times as large as a
/// text of controls alone, which a visitor may send.
#[derive(Debug)]
pub struct Unterminated {
    /// The bit of a control at byte `offset` is bit `offset / 3`.
    bits: Vec<u64>,
}

impl Unterminated {
    /// Whether no control is open.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bits.is_empty()
    }

    /// Whether the control that starts at byte `offset` is open. The caller
    /// asks where a control starts: another offset may share its bit.
    #[must_use]
    pub fn contains(&self, offset: usize) -> bool {
        let bit = offset / CONTROL_LEN;
        self.bits
            .get(bit / 64)
            .is_some_and(|word| word & (1 << (bit % 64)) != 0)
    }
}

/// How many bytes each of the nine controls is, which is also the length of
/// the `U+FFFD` a sink writes for one.
pub const CONTROL_LEN: usize = 3;

/// The controls `text` leaves open. See [`Unterminated`].
#[must_use]
pub fn unterminated(text: &str) -> Unterminated {
    let mut bits: Vec<u64> = Vec::new();
    for_each_from_the_end(text, |offset, _| {
        if bits.is_empty() {
            bits = vec![0; text.len() / CONTROL_LEN / 64 + 1];
        }
        let bit = offset / CONTROL_LEN;
        bits[bit / 64] |= 1 << (bit % 64);
    });
    Unterminated { bits }
}

/// The first control in `text` left open at its end, or `None` when every scope
/// the span opened is closed inside it.
#[must_use]
pub fn first_unterminated(text: &str) -> Option<(usize, char)> {
    let mut first = None;
    for_each_from_the_end(text, |offset, c| first = Some((offset, c)));
    first
}

/// Calls `f` with each control that `text` leaves open, the last one first.
///
/// From the end, a terminator is met before the opener it closes. So one count
/// per kind of scope is enough: an opener with no terminator waiting is open.
/// A terminator that closes nothing changes no answer, because every opener
/// before it was closed already.
fn for_each_from_the_end(text: &str, mut f: impl FnMut(usize, char)) {
    #[cfg(test)]
    crate::passes::note();
    let bytes = text.as_bytes();
    let (mut embeddings, mut isolates) = (0_usize, 0_usize);
    let mut end = bytes.len();
    // The lead byte is never a later byte of a character, so it starts one.
    while let Some(offset) = bytes[..end].iter().rposition(|&b| b == LEAD_BYTE) {
        end = offset;
        let Some(c) = text[offset..].chars().next() else {
            return;
        };
        let waiting = match c {
            PDF => {
                embeddings += 1;
                continue;
            }
            PDI => {
                isolates += 1;
                continue;
            }
            LRE | RLE | LRO | RLO => &mut embeddings,
            LRI | RLI | FSI => &mut isolates,
            _ => continue,
        };
        if *waiting == 0 {
            f(offset, c);
        } else {
            *waiting -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> Vec<(usize, char)> {
        let open = unterminated(text);
        text.char_indices()
            .filter(|&(offset, c)| c.len_utf8() == CONTROL_LEN && open.contains(offset))
            .collect()
    }

    /// The rule as its two stacks: an opener is pushed, and its terminator
    /// pops one of its kind. What is left at the end is open.
    fn stacks(text: &str) -> Vec<(usize, char)> {
        let (mut embeddings, mut isolates) = (Vec::new(), Vec::new());
        for (offset, c) in text.char_indices() {
            match c {
                LRE | RLE | LRO | RLO => embeddings.push((offset, c)),
                LRI | RLI | FSI => isolates.push((offset, c)),
                PDF => drop(embeddings.pop()),
                PDI => drop(isolates.pop()),
                _ => {}
            }
        }
        embeddings.append(&mut isolates);
        embeddings.sort_unstable();
        embeddings
    }

    /// The walk from the end finds what the two stacks leave, for every text of
    /// up to six pieces.
    #[test]
    fn the_walk_from_the_end_agrees_with_the_two_stacks() {
        const PIECES: [&str; 6] = ["\u{202E}", "\u{202C}", "\u{2067}", "\u{2069}", "a", "…"];
        for length in 0..=6_u32 {
            for mut n in 0..6_usize.pow(length) {
                let mut text = String::new();
                for _ in 0..length {
                    text.push_str(PIECES[n % 6]);
                    n /= 6;
                }
                let want = stacks(&text);
                assert_eq!(all(&text), want, "{text:?}");
                assert_eq!(first_unterminated(&text), want.first().copied(), "{text:?}");
            }
        }
    }

    #[test]
    fn a_balanced_scope_is_accepted() {
        assert_eq!(first_unterminated("plain ascii"), None);
        assert_eq!(first_unterminated("a\u{202A}b\u{202C}c"), None);
        assert_eq!(first_unterminated("a\u{2067}b\u{2069}c"), None);
        // Nested, and the two kinds interleaved but each closed.
        assert_eq!(
            first_unterminated("\u{202B}a\u{2066}b\u{2069}c\u{202C}"),
            None
        );
    }

    #[test]
    fn each_opener_left_open_is_rejected() {
        for opener in [LRE, RLE, LRO, RLO, LRI, RLI, FSI] {
            let text = format!("before{opener}after");
            assert_eq!(
                first_unterminated(&text),
                Some((6, opener)),
                "{opener:?} left open was accepted"
            );
        }
    }

    #[test]
    fn a_terminator_closes_only_its_own_kind() {
        // `PDI` does not close an embedding, and `PDF` does not close an
        // isolate -- the two stacks are independent.
        assert_eq!(first_unterminated("\u{202A}x\u{2069}"), Some((0, LRE)));
        assert_eq!(first_unterminated("\u{2066}x\u{202C}"), Some((0, LRI)));
    }

    #[test]
    fn a_stray_terminator_is_accepted() {
        // It closes nothing and opens nothing, so there is no scope left open.
        assert_eq!(first_unterminated("a\u{202C}b"), None);
        assert_eq!(first_unterminated("a\u{2069}b"), None);
        assert_eq!(first_unterminated("\u{202C}\u{2069}\u{202C}"), None);
    }

    #[test]
    fn a_mark_is_not_a_scope() {
        assert_eq!(first_unterminated("\u{200E}\u{200F}\u{200E}"), None);
    }

    #[test]
    fn every_unterminated_control_is_reported_in_source_order() {
        // An isolate opened before an embedding, neither closed: the callback
        // sees them in the order the text writes them, not stack by stack.
        let text = "\u{2066}a\u{202E}b";
        assert_eq!(all(text), vec![(0, LRI), (4, RLO)]);
        assert_eq!(all("\u{202E}a\u{2066}b"), vec![(0, RLO), (4, LRI)]);
    }

    #[test]
    fn balanced_arabic_survives() {
        // The case that fails if the rule is ever "simplified" to a ban.
        let text = "خطأ: \u{2066}user_id\u{2069} غير موجود";
        assert_eq!(first_unterminated(text), None);
        assert!(all(text).is_empty());
    }
}
