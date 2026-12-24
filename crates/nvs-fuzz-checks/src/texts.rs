use nvs_stdlib::fuzz::{MIME_DETECT_PREFIX, date_read, datetime_read, mime_detected};

/// A reader of dates or times: the text and the pattern in, and the time written
/// by the pattern and in full out.
type Reader = fn(&str, &str) -> Option<(String, String)>;

/// Patterns whose written time reads again as the same time, each with a text it
/// reads.
///
/// That does not hold for every pattern. The day period `B` writes `at night`
/// for 23:00 and reads it as the morning. A fraction of ten or more digits is
/// written with zeros after the ninth, and read as a larger number. The narrow
/// month names repeat a letter.
const DATE_TIMES: [(&str, &str); 14] = [
    ("yyyy-MM-dd HH:mm:ss", "2024-02-29 23:59:59"),
    ("yyyy-MM-dd'T'HH:mm:ss.SSS", "2024-02-29T08:05:09.250"),
    (
        "yyyy-MM-dd'T'HH:mm:ss.SSSSSSSSS",
        "2024-02-29T08:05:09.123456789",
    ),
    ("dd/MM/yyyy HH:mm", "29/02/2024 08:05"),
    ("d MMMM yyyy, h:mm a", "29 February 2024, 12:05 AM"),
    (
        "EEEE, d MMMM yyyy HH:mm:ss",
        "Thursday, 29 February 2024 08:05:09",
    ),
    ("MMM d, yyyy h:mm:ss a", "Feb 29, 2024 8:05:09 PM"),
    ("yyyyMMddHHmmss", "20240229080509"),
    ("yy-MM-dd HH:mm", "69-02-28 08:05"),
    ("hh:mm a", "12:30 PM"),
    ("yyyy-MM-dd hh:mm", "2024-02-29 12:30"),
    ("yyyy-MM-dd kk:mm", "2024-02-29 24:30"),
    ("uuuu-MM-dd HH:mm", "-0044-03-15 12:00"),
    ("yyyy-MM-dd A", "2024-02-29 86399999"),
];

/// [`DATE_TIMES`] for a date alone.
const DATES: [(&str, &str); 12] = [
    ("yyyy-MM-dd", "2024-02-29"),
    ("dd.MM.yyyy", "29.02.2024"),
    ("d/M/yy", "29/2/68"),
    ("MMMM d, yyyy", "February 29, 2024"),
    ("EEE, d MMM yyyy", "Thu, 29 Feb 2024"),
    ("yyyyMMdd", "20240229"),
    ("uuuu-MM-dd", "-0044-03-15"),
    ("MMMM yyyy", "May 2024"),
    ("QQQ yyyy", "Q1 2024"),
    ("yyyy-DDD", "2024-060"),
    ("d MMM yyyy G", "15 Mar 2024 AD"),
    ("g", "-678577"),
];

/// The longest text one byte of a pattern writes. It is `B`'s
/// `in the afternoon`.
const LONGEST_PER_LETTER: usize = 16;

/// `Core\Time\DateTime::parse`, `Core\Time\Date::parse` and `Core\Mime::detect`
/// must not panic on any input.
///
/// An attacker chooses the text of a date in a form and the bytes of an upload.
/// If a stored date changed each time it was written and read, a deadline could
/// move. If an upload were served as a type a browser runs, its script would run
/// on the site's own address. So:
///
/// - the time a pattern writes is at most `LONGEST_PER_LETTER` times as long as
///   the pattern;
/// - a text that one of `DATE_TIMES` or `DATES` reads is written as a text
///   that reads as the same time;
/// - a pattern that is one quoted literal reads and writes exactly that literal;
/// - the media type depends on the first `MIME_DETECT_PREFIX` bytes alone, and
///   it is never a type a browser runs.
///
/// The first byte picks the mode, by its remainder of 5. The digits `0` to `4`
/// are the modes 3, 4, 0, 1 and 2. The rest is that mode's input:
///
/// - mode 0: a byte that picks one of `DATE_TIMES`, and the text. An empty text
///   means the pattern's own one, which must read;
/// - mode 1: the same for `DATES`;
/// - mode 2: a pattern, a line feed and a text, for both readers;
/// - mode 3: the bytes of a file;
/// - mode 4: a literal.
pub fn texts(data: &[u8]) {
    let Some((&mode, rest)) = data.split_first() else {
        return;
    };
    match mode % 5 {
        0 => fixed_pattern(datetime_read, &DATE_TIMES, rest),
        1 => fixed_pattern(date_read, &DATES, rest),
        2 => own_pattern(rest),
        3 => media_type(rest),
        _ => quoted_literal(rest),
    }
}

/// Reads a text by the one of `patterns` the first byte picks, writes it, and
/// reads it again.
fn fixed_pattern(reader: Reader, patterns: &[(&str, &str)], input: &[u8]) {
    let Some((&choice, text)) = input.split_first() else {
        return;
    };
    let Ok(text) = std::str::from_utf8(text) else {
        return;
    };
    let (pattern, sample) = patterns[usize::from(choice) % patterns.len()];
    let read = if text.is_empty() {
        Some(reader(sample, pattern).expect("a pattern reads its own text"))
    } else {
        reader(text, pattern)
    };
    let Some((written, full)) = read else {
        return;
    };
    assert_short(&written, pattern);
    let again = reader(&written, pattern);
    assert_eq!(
        again,
        Some((written, full)),
        "read again by `{pattern}` after {text:?}"
    );
}

/// Reads a text by the input's own pattern with both readers.
fn own_pattern(input: &[u8]) {
    let Ok(input) = std::str::from_utf8(input) else {
        return;
    };
    let Some((pattern, text)) = input.split_once('\n') else {
        return;
    };
    for reader in [datetime_read as Reader, date_read] {
        if let Some((written, _)) = reader(text, pattern) {
            assert_short(&written, pattern);
        }
    }
}

/// Reads the input by the pattern that is the input as one quoted literal.
fn quoted_literal(input: &[u8]) {
    let Ok(text) = std::str::from_utf8(input) else {
        return;
    };
    // A quote at the start of the literal and the quote that opens it are one
    // apostrophe, and two quotes with nothing between them are one too.
    if text.is_empty() || text.starts_with('\'') {
        return;
    }
    let pattern = format!("'{}'", text.replace('\'', "''"));
    for reader in [datetime_read as Reader, date_read] {
        let written = reader(text, &pattern).map(|(written, _)| written);
        assert_eq!(written.as_deref(), Some(text), "the literal `{pattern}`");
    }
}

/// Asserts that `written` is at most [`LONGEST_PER_LETTER`] times as long as
/// `pattern`.
fn assert_short(written: &str, pattern: &str) {
    assert!(
        written.len() <= LONGEST_PER_LETTER * pattern.len(),
        "{} bytes written by a pattern of {}",
        written.len(),
        pattern.len()
    );
}

/// Detects the media type of `file` whole and of its first bytes.
fn media_type(file: &[u8]) {
    let media = mime_detected(file);
    let start = &file[..file.len().min(MIME_DETECT_PREFIX)];
    assert_eq!(mime_detected(start), media, "the first bytes alone");
    let (kind, subtype) = media.split_once('/').expect("a type and a subtype");
    assert!(
        !kind.is_empty()
            && !subtype.is_empty()
            && !subtype.contains('/')
            && media.bytes().all(|byte| byte.is_ascii_graphic()),
        "{media:?} is a type and a subtype"
    );
    // HTML, SVG, XML and JavaScript are the types with a script a browser runs.
    assert!(
        kind != "text"
            && ["html", "svg", "xml", "script"]
                .iter()
                .all(|runs| !subtype.to_ascii_lowercase().contains(runs)),
        "a browser runs {media}"
    );
}
