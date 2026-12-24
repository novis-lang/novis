use nvs_stdlib::fuzz::{CsvDialect, CsvRow, csv_parse, csv_rows};

/// The dialects most files are written in: the separator, the quote and the
/// escape byte.
const COMMON: [(u8, u8, Option<u8>); 7] = [
    (b',', b'"', None),
    (b';', b'"', None),
    (b'\t', b'"', None),
    (b'|', b'"', None),
    (b',', b'\'', None),
    (b',', b'"', Some(b'\\')),
    (b';', b'"', Some(b'\\')),
];

/// The escape byte of an input's own dialect that means there is none.
const NO_ESCAPE: u8 = 0xFF;

/// The byte order mark of UTF-8.
const UTF8_MARK: &[u8] = b"\xEF\xBB\xBF";

/// The two byte order marks of UTF-16.
const UTF16_MARKS: [&[u8]; 2] = [b"\xFF\xFE", b"\xFE\xFF"];

/// `Core\Csv::parse` and `Core\Csv::rows` must not panic on any bytes, and they
/// must read one document in one way.
///
/// An attacker chooses an uploaded file, and the network chooses where it is
/// cut into pieces. If the cut changed the rows, a check of the first read would
/// say nothing about the second one. If a small file gave many fields, or more
/// text than it has, it could fill the server's memory. So:
///
/// - `parse` reads every text, and throws only for a dialect that is not
///   different ASCII bytes other than CR and LF;
/// - the texts of all fields together are at most as long as the document, where
///   a UTF-16 document counts as its longest UTF-8 text, and there is at most
///   one field more than the document has bytes;
/// - a document read in pieces gives the rows and the end of the document read
///   whole;
/// - text with no byte order mark gives the same rows from both readers.
///
/// The first byte picks the dialect, by its remainder of 8, so the digits `0`
/// to `7` are the eight choices. The first seven are `COMMON`. For the last
/// one, three more bytes at the start of the document are the separator, the
/// quote and the escape, where `NO_ESCAPE` is none. The second byte's lowest
/// bit says whether the first record is a header, and its other bits are the
/// size of a piece, from 1 to 64. The rest is the document.
pub fn csv(data: &[u8]) {
    let [choice, shape, rest @ ..] = data else {
        return;
    };
    let (dialect, document) = match (COMMON.get(usize::from(choice % 8)), rest) {
        (Some(&(separator, quote, escape)), document) => (
            CsvDialect {
                separator,
                quote,
                escape,
            },
            document,
        ),
        (None, [separator, quote, escape, document @ ..]) => (
            CsvDialect {
                separator: *separator,
                quote: *quote,
                escape: Some(*escape).filter(|&byte| byte != NO_ESCAPE),
            },
            document,
        ),
        (None, _) => return,
    };
    let header = shape & 1 == 1;
    let piece = usize::from(shape >> 1) % 64 + 1;

    let text = std::str::from_utf8(document).ok();
    if !allowed(dialect) {
        assert_eq!(
            csv_parse(text.unwrap_or_default(), dialect, header),
            None,
            "{dialect:?} is not a dialect"
        );
        return;
    }

    let (whole, ended) = csv_rows(document, dialect, header, document.len().max(1));
    let (cut, cut_ended) = csv_rows(document, dialect, header, piece);
    let utf16 = UTF16_MARKS.iter().any(|mark| document.starts_with(mark));
    // Two bytes of UTF-16 are at most three bytes of UTF-8.
    let longest = if utf16 {
        document.len() / 2 * 3
    } else {
        document.len()
    };
    assert_bounded(&whole, longest, document.len());
    assert_bounded(&cut, longest, document.len());

    assert_eq!(cut_ended, ended, "the end in pieces of {piece}");
    if utf16 && !ended {
        // A piece of UTF-16 is decoded before its records are read. So a wrong
        // sequence also hides the records in front of it in its own piece, and
        // the smaller piece hides fewer of them.
        let common = whole.len().min(cut.len());
        assert_eq!(cut[..common], whole[..common], "rows in pieces of {piece}");
    } else {
        assert_eq!(cut, whole, "rows in pieces of {piece}");
    }

    let Some(text) = text else {
        return;
    };
    let parsed = csv_parse(text, dialect, header).expect("the dialect is allowed");
    assert_bounded(&parsed, text.len(), text.len());
    if !document.starts_with(UTF8_MARK) {
        assert!(ended, "text is read to its end");
        assert_eq!(whole, parsed, "`rows` and `parse`");
    }
    if header {
        assert_header(
            &parsed,
            &csv_parse(text, dialect, false).expect("the dialect is allowed"),
        );
    }
}

/// Whether `Core\Csv` allows `dialect`: different ASCII bytes, and none of them
/// ends a record.
fn allowed(dialect: CsvDialect) -> bool {
    let CsvDialect {
        separator,
        quote,
        escape,
    } = dialect;
    [Some(separator), Some(quote), escape]
        .into_iter()
        .flatten()
        .all(|byte| byte.is_ascii() && byte != b'\r' && byte != b'\n')
        && separator != quote
        && escape != Some(separator)
        && escape != Some(quote)
}

/// Asserts that `rows` has at most `longest` bytes of text and at most one field
/// more than `bytes`, and no record without a field. The keys are not counted,
/// because all records share the header's.
fn assert_bounded(rows: &[CsvRow], longest: usize, bytes: usize) {
    let fields: usize = rows.iter().map(Vec::len).sum();
    let text: usize = rows.iter().flatten().map(|(_, field)| field.len()).sum();
    assert!(
        text <= longest,
        "{text} bytes of fields for {bytes} bytes of CSV"
    );
    assert!(
        fields <= bytes + 1,
        "{fields} fields for {bytes} bytes of CSV"
    );
    assert!(
        rows.iter().all(|row| !row.is_empty()),
        "a record has at least one field"
    );
}

/// Asserts that `keyed`, read with a header, has the records of `plain`, read
/// without one, after the first. A repeated name keeps one field, so a record
/// can have fewer fields, and it never has more.
fn assert_header(keyed: &[CsvRow], plain: &[CsvRow]) {
    let records = plain.get(1..).unwrap_or_default();
    assert_eq!(keyed.len(), records.len(), "records after the header");
    for (named, record) in keyed.iter().zip(records) {
        assert!(
            named.len() <= record.len(),
            "{} fields of a record that has {}",
            named.len(),
            record.len()
        );
    }
}
