//! The door to the two readers of CSV, which are private to `crate::csv`: the
//! one of `Core\Csv::parse`, over a whole text, and the one of
//! `Core\Csv::rows`, which is fed a source's bytes in pieces.

use nvs_runtime::{Ctx, NvsArray, Value};

use super::{CELL, RowReader, Step, Unfed};
use crate::fuzz::{Owned, call};

/// The three bytes a CSV document is read with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CsvDialect {
    /// The byte between two fields.
    pub separator: u8,
    /// The byte around a field.
    pub quote: u8,
    /// The byte in front of a quote inside a field, where the dialect has one.
    pub escape: Option<u8>,
}

/// One record: each field's key and its text, in order.
pub type CsvRow = Vec<(Vec<u8>, Vec<u8>)>;

/// The keys and texts of one record's array.
fn row_of(record: &NvsArray) -> CsvRow {
    record
        .keys()
        .into_iter()
        .enumerate()
        .map(|(at, key)| {
            let field = record.value_at(at).expect("a record has no gap");
            let text = field.as_str_bytes().expect("a field is a `string`");
            (key, text.to_vec())
        })
        .collect()
}

/// `byte` as the one-character `string` an option is passed as.
fn option_text(byte: u8) -> Owned {
    Owned::text(char::from(byte).encode_utf8(&mut [0; 4]))
}

/// The records `Core\Csv::parse` gives for `text`, or `None` where it throws,
/// which it does only for a dialect it does not allow.
///
/// # Panics
///
/// When the result is not an array of records.
#[must_use]
pub fn csv_parse(text: &str, dialect: CsvDialect, header: bool) -> Option<Vec<CsvRow>> {
    let text = Owned::text(text);
    let separator = option_text(dialect.separator);
    let quote = option_text(dialect.quote);
    let escape = dialect.escape.map_or_else(|| Owned::text(""), option_text);
    let rows = call(
        super::nvs_core_csv_parse::HELPER,
        &mut Ctx::buffered(),
        &[
            text.get(),
            separator.get(),
            quote.get(),
            escape.get(),
            Value::bool(header),
        ],
    )?;
    let rows = rows.get();
    let rows = super::array_of(&rows, "parse", "the result").expect("the result is an array");
    Some(
        (0..)
            .map_while(|at| rows.value_at(at))
            .map(|record| {
                row_of(
                    &super::array_of(&record, "parse", "a record").expect("a record is an array"),
                )
            })
            .collect(),
    )
}

/// The records the reader of `Core\Csv::rows` gives for the octets `data` read
/// in pieces of `piece` octets, and whether it reached the end. The charset is
/// UTF-8, and a byte order mark at the start names another one. The reader stops
/// before the end at a byte that is not text in the charset. `dialect` must be
/// different ASCII bytes, as `Core\Csv::rows` itself makes sure of.
///
/// # Panics
///
/// When `piece` is zero, and on a `FATAL`, which is a bug: no limit is set.
#[must_use]
pub fn csv_rows(
    data: &[u8],
    dialect: CsvDialect,
    header: bool,
    piece: usize,
) -> (Vec<CsvRow>, bool) {
    let ctx = Ctx::buffered();
    let mut deadline = nvs_runtime::DeadlineBatch::new(&ctx);
    let mut reader = RowReader {
        source: None,
        origin: "the source".to_owned(),
        reader: csv_core::ReaderBuilder::new()
            .delimiter(dialect.separator)
            .quote(dialect.quote)
            .escape(dialect.escape)
            .build(),
        begun: false,
        pending: Vec::new(),
        head: Some(Vec::new()),
        asked: utf8(),
        decoder: None,
        at: 0,
        field: Vec::new(),
        cell: vec![0; CELL],
        record: Vec::new(),
        names: Vec::new(),
        header,
        eof: false,
        done: false,
    };
    let mut pieces = data.chunks(piece);
    let mut rows = Vec::new();
    loop {
        match reader.step(&mut deadline) {
            Step::Record(record) => rows.push(row_of(&record)),
            Step::NeedInput => match reader.feed(pieces.next().unwrap_or_default()) {
                Ok(()) => {}
                Err(Unfed::NotText(_)) => return (rows, false),
                Err(Unfed::Fault(fault)) => panic!("the charset is a case: {fault:?}"),
            },
            Step::End => return (rows, true),
            Step::NotText(_) => return (rows, false),
            Step::OverMemory | Step::Stopped => panic!("no limit is set"),
        }
    }
}

/// The `Core\Charset::Utf8` case as `Core\Csv::rows` gets it.
fn utf8() -> Value {
    let at = crate::encoding::CHARSET
        .cases
        .iter()
        .position(|(name, _)| *name == "Utf8")
        .expect("the case exists");
    Value::int(i64::try_from(at).expect("the cases are few"))
}
