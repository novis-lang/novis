//! Which characters change how a line of text is shown, for text a program, a visitor or a server
//! wrote that `Core` stores or `nvs` prints.
//!
//! One predicate, so a mail address, a mail reply, a job's stored error and a line `nvs` prints
//! agree on the set. It is a module of its own so that no class's file carries it.

/// Whether `c` changes how a line of text is shown rather than being shown:
/// a control character, U+2028 and U+2029 (which some readers take as a line
/// break), or a character of the Unicode class `Bidi_Control` (which turns the
/// text after it around).
///
/// `Core\Mail` refuses each in an address and replaces each in a reply line
/// with U+FFFD. `Core\Queue` replaces each in a job's stored error message, and
/// `nvs` escapes each in a line it prints from text a program or a server wrote.
#[must_use]
pub fn unprintable(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}'
                | '\u{2029}'
                | '\u{061C}'
                | '\u{200E}'
                | '\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
        )
}
