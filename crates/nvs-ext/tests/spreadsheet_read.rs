//! The spreadsheet component's reader (`rule:core-classes/spreadsheet-reads-as-a-stream`), driven
//! through the built-in component as a request would call it: each workbook is made here as zip
//! bytes, lent as the `mixed` source of every call, and read back as typed rows.

#![allow(clippy::unwrap_used, reason = "a test")]

#[path = "support/module_cache.rs"]
mod module_cache;

use std::future::Future;
use std::io::Write as _;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use parking_lot::Mutex;

use nvs_ext::builtin::SPREADSHEET_CLASS;
use nvs_ext::call::{Budget, Host, Lending, Level, Meter, Request};
use nvs_ext::convert::{Key, Value};
use nvs_ext::handle::RANGE_MOST;
use nvs_ext::load::{Extension, Loader};

/// The CPU budget every request here runs under. `Meter`'s budget is a wall-clock deadline from
/// the request's start, and no test here is about it, so it is a day: a loaded runner never
/// reaches it, and a call that never returns still hits the test binary's time limit.
const CPU: Duration = Duration::from_secs(24 * 60 * 60);

/// `future` polled on this thread until it finishes. A guest call yields at every epoch tick, and
/// polling again resumes it.
fn block_on<T>(future: impl Future<Output = T>) -> T {
    let mut future = pin!(future);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = future.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::yield_now();
    }
}

fn shape(fields: Vec<(&str, Value)>) -> Value {
    Value::Array(
        fields
            .into_iter()
            .map(|(name, value)| (Key::String(name.to_owned()), value))
            .collect(),
    )
}

/// `readerOpen`'s bound with no part set, which the guest reads as the shipped default.
fn shipped() -> Value {
    shape(vec![
        ("maxBytes", Value::Null),
        ("maxRatio", Value::Null),
        ("maxStreamed", Value::Null),
    ])
}

fn strings(values: &[&str]) -> Value {
    Value::Array(
        values
            .iter()
            .enumerate()
            .map(|(at, value)| {
                (
                    Key::Int(i64::try_from(at).unwrap()),
                    Value::String((*value).to_owned()),
                )
            })
            .collect(),
    )
}

fn field<'a>(value: &'a Value, key: &str) -> &'a Value {
    let Value::Array(pairs) = value else {
        panic!("{value:?} is not a shape");
    };
    pairs
        .iter()
        .find(|(k, _)| *k == Key::String(key.to_owned()))
        .map(|(_, v)| v)
        .unwrap_or_else(|| panic!("{value:?} has no `{key}`"))
}

fn entries(value: &Value) -> Vec<&Value> {
    let Value::Array(pairs) = value else {
        panic!("{value:?} is not a list");
    };
    pairs.iter().map(|(_, value)| value).collect()
}

/// The spreadsheet component, compiled and checked.
fn spreadsheet(host: &Host) -> Extension {
    let builtins = Loader::new(host.engine())
        .with_cache(module_cache::shared())
        .builtins()
        .expect("the built-in components load");
    builtins
        .iter()
        .find(|builtin| builtin.manifest().class == SPREADSHEET_CLASS)
        .expect("the spreadsheet component is built in")
        .extension()
        .expect("the spreadsheet component compiles and checks")
        .clone()
}

/// A zip archive of `parts`. A part of 1 MiB or more is stored, so the file is as large as the
/// text the reader parses, and every other part is deflated.
fn zip(parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in parts {
        let stored = data.len() >= 1 << 20;
        let packed = if stored {
            data.clone()
        } else {
            let mut encoder =
                flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            encoder.write_all(data).unwrap();
            encoder.finish().unwrap()
        };
        let method: u16 = if stored { 0 } else { 8 };
        let mut crc = flate2::Crc::new();
        crc.update(data);
        let offset = u32::try_from(out.len()).unwrap();
        let name_len = u16::try_from(name.len()).unwrap();
        let fixed = |sig: u32, out: &mut Vec<u8>| {
            out.extend_from_slice(&sig.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
        };
        let sizes = |out: &mut Vec<u8>| {
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&crc.sum().to_le_bytes());
            out.extend_from_slice(&u32::try_from(packed.len()).unwrap().to_le_bytes());
            out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
            out.extend_from_slice(&name_len.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
        };
        fixed(0x0403_4b50, &mut out);
        sizes(&mut out);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&packed);
        fixed(0x0201_4b50, &mut central);
        central.extend_from_slice(&20u16.to_le_bytes());
        sizes(&mut central);
        // The comment's length, the disk, the internal and the external attributes.
        central.extend_from_slice(&[0; 10]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let start = u32::try_from(out.len()).unwrap();
    let count = u16::try_from(parts.len()).unwrap();
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&u32::try_from(central.len()).unwrap().to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// One sheet of a test workbook: its name, its `state`, and the XML inside its `<sheetData>`.
struct Sheet<'a> {
    name: &'a str,
    state: Option<&'a str>,
    dimension: Option<&'a str>,
    data: String,
    /// The XML after `</sheetData>`.
    tail: String,
}

fn sheet(name: &str, data: impl Into<String>) -> Sheet<'_> {
    Sheet {
        name,
        state: None,
        dimension: None,
        data: data.into(),
        tail: String::new(),
    }
}

/// The `cellXfs` the test workbooks share: 0 is plain, 1 a date, 2 a clock time, 3 a time,
/// 4 elapsed time, and 5 a custom date format.
const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<numFmts count="1"><numFmt numFmtId="164" formatCode="dd/mm/yyyy"/></numFmts>
<cellXfs count="6"><xf numFmtId="0"/><xf numFmtId="14" applyNumberFormat="1"/><xf numFmtId="22"/><xf numFmtId="21"/><xf numFmtId="46"/><xf numFmtId="164"/></cellXfs>
</styleSheet>"#;

/// An xlsx of `sheets` with the shared strings `shared`, laid out as Excel lays one out.
fn xlsx(sheets: &[Sheet<'_>], shared: &[&str]) -> Vec<u8> {
    package(sheets, shared, &[])
}

/// The package [`xlsx`] makes, with the parts `extra` added.
fn package(sheets: &[Sheet<'_>], shared: &[&str], extra: &[(&str, Vec<u8>)]) -> Vec<u8> {
    package_with(sheets, shared, extra, "")
}

/// The package [`package`] makes, with `book_tail` written in the workbook part after its sheets.
fn package_with(
    sheets: &[Sheet<'_>],
    shared: &[&str],
    extra: &[(&str, Vec<u8>)],
    book_tail: &str,
) -> Vec<u8> {
    package_styled(sheets, shared, extra, book_tail, STYLES)
}

/// The package [`package_with`] makes, with `styles` as its styles part.
fn package_styled(
    sheets: &[Sheet<'_>],
    shared: &[&str],
    extra: &[(&str, Vec<u8>)],
    book_tail: &str,
    styles: &str,
) -> Vec<u8> {
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mut book =
        format!(r#"<?xml version="1.0"?><workbook xmlns="{main}" xmlns:r="{rel}"><sheets>"#);
    let mut rels = String::from(
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    let mut parts = Vec::new();
    for (at, sheet) in sheets.iter().enumerate() {
        let n = at + 1;
        let state = sheet
            .state
            .map(|state| format!(r#" state="{state}""#))
            .unwrap_or_default();
        book.push_str(&format!(
            r#"<sheet name="{}" sheetId="{n}"{state} r:id="rId{n}"/>"#,
            sheet.name
        ));
        rels.push_str(&format!(
            r#"<Relationship Id="rId{n}" Type="{rel}/worksheet" Target="worksheets/sheet{n}.xml"/>"#
        ));
        let dimension = sheet
            .dimension
            .map(|d| format!(r#"<dimension ref="{d}"/>"#))
            .unwrap_or_default();
        parts.push((
            format!("xl/worksheets/sheet{n}.xml"),
            format!(
                r#"<?xml version="1.0"?><worksheet xmlns="{main}">{dimension}<sheetData>{}</sheetData>{}</worksheet>"#,
                sheet.data, sheet.tail
            )
            .into_bytes(),
        ));
    }
    book.push_str("</sheets>");
    book.push_str(book_tail);
    book.push_str("</workbook>");
    rels.push_str(&format!(
        r#"<Relationship Id="rIdS" Type="{rel}/styles" Target="styles.xml"/><Relationship Id="rIdT" Type="{rel}/sharedStrings" Target="/xl/sharedStrings.xml"/></Relationships>"#
    ));
    let mut sst = format!(r#"<?xml version="1.0"?><sst xmlns="{main}">"#);
    for text in shared {
        sst.push_str(&format!("<si><t>{text}</t></si>"));
    }
    sst.push_str("</sst>");
    let mut all = vec![
        ("[Content_Types].xml".to_owned(), b"<Types/>".to_vec()),
        (
            "_rels/.rels".to_owned(),
            format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#).into_bytes(),
        ),
        ("xl/workbook.xml".to_owned(), book.into_bytes()),
        ("xl/_rels/workbook.xml.rels".to_owned(), rels.into_bytes()),
        ("xl/styles.xml".to_owned(), styles.as_bytes().to_vec()),
        ("xl/sharedStrings.xml".to_owned(), sst.into_bytes()),
    ];
    all.extend(parts);
    all.extend(
        extra
            .iter()
            .map(|(name, data)| ((*name).to_owned(), data.clone())),
    );
    let borrowed: Vec<(&str, Vec<u8>)> = all
        .iter()
        .map(|(name, data)| (name.as_str(), data.clone()))
        .collect();
    zip(&borrowed)
}

/// A request reading one workbook.
struct Read {
    request: Request,
    extension: Extension,
    reader: Value,
    source: Value,
    meter: Arc<Meter>,
    _host: Host,
}

impl Read {
    fn open(bytes: Vec<u8>) -> Self {
        Self::open_under(bytes, shipped())
    }

    /// The workbook `bytes` read under `bound`, a `readerOpen` bound.
    fn open_under(bytes: Vec<u8>, bound: Value) -> Self {
        let host = Host::new(2, |_| Ok(())).expect("the host starts");
        let extension = spreadsheet(&host);
        let meter = Arc::new(Meter::new(CPU, None));
        let request = host.request(meter.clone());
        let source = Value::Bytes(bytes);
        let reader =
            block_on(request.call_values(&extension, "readerOpen", vec![source.clone(), bound]))
                .unwrap_or_else(|err| panic!("`readerOpen` answers: {err}"))
                .unwrap();
        Self {
            request,
            extension,
            reader,
            source,
            meter,
            _host: host,
        }
    }

    fn call(&self, method: &str, mut args: Vec<Value>) -> Value {
        args.insert(0, self.source.clone());
        args.insert(0, self.reader.clone());
        block_on(self.request.call_values(&self.extension, method, args))
            .unwrap_or_else(|err| panic!("`{method}` answers: {err}"))
            .unwrap_or(Value::Null)
    }

    fn failure(&self, method: &str, mut args: Vec<Value>) -> String {
        args.insert(0, self.source.clone());
        args.insert(0, self.reader.clone());
        match block_on(self.request.call_values(&self.extension, method, args)) {
            Ok(value) => panic!("`{method}` answered {value:?}"),
            Err(err) => err.to_string(),
        }
    }

    /// One batch of rows of `sheet`.
    fn batch(&self, options: Value, max: u64) -> Value {
        self.call("readerRows", vec![options, Value::Uint(max)])
    }

    /// Every row of the read `options` names, each as its number and its cells, a batch of `max`
    /// at a time.
    fn all(&self, options: &Options<'_>, max: u64) -> Vec<(u64, Vec<(u64, Value)>)> {
        let mut out = Vec::new();
        let mut from = options.from;
        loop {
            let batch = self.batch(
                Options {
                    from,
                    ..options.clone()
                }
                .value(),
                max,
            );
            for row in entries(field(&batch, "rows")) {
                let Value::Uint(number) = field(row, "number") else {
                    panic!("a row number is a uint");
                };
                from = Some(number + 1);
                out.push((*number, cells(row)));
            }
            if field(&batch, "done") == &Value::Bool(true) {
                return out;
            }
        }
    }
}

/// The cells of a read row, each as its column and its value.
fn cells(row: &Value) -> Vec<(u64, Value)> {
    entries(field(row, "cells"))
        .into_iter()
        .map(|cell| {
            let Value::Uint(column) = field(cell, "column") else {
                panic!("a column is a uint");
            };
            (*column, field(cell, "value").clone())
        })
        .collect()
}

#[derive(Clone)]
struct Options<'a> {
    sheet: &'a str,
    header_row: Option<u64>,
    from: Option<u64>,
    limit: Option<u64>,
    columns: &'a [&'a str],
    formulas: bool,
    keep_empty_rows: bool,
    fill_merged: bool,
    skip_hidden: bool,
}

fn options(sheet: &str) -> Options<'_> {
    Options {
        sheet,
        header_row: None,
        from: None,
        limit: None,
        columns: &[],
        formulas: false,
        keep_empty_rows: false,
        fill_merged: false,
        skip_hidden: false,
    }
}

impl Options<'_> {
    fn value(&self) -> Value {
        let uint = |n: Option<u64>| n.map_or(Value::Null, Value::Uint);
        shape(vec![
            ("sheet", Value::String(self.sheet.to_owned())),
            ("headerRow", uint(self.header_row)),
            ("from", uint(self.from)),
            ("limit", uint(self.limit)),
            ("columns", strings(self.columns)),
            ("text", strings(&[])),
            ("textAll", Value::Bool(false)),
            ("formulas", Value::Bool(self.formulas)),
            ("keepEmptyRows", Value::Bool(self.keep_empty_rows)),
            ("fillMerged", Value::Bool(self.fill_merged)),
            ("skipHidden", Value::Bool(self.skip_hidden)),
            ("locale", Value::String("en".to_owned())),
        ])
    }
}

fn text(text: &str) -> Value {
    shape(vec![("text", Value::String(text.to_owned()))])
}

fn integer(n: i64) -> Value {
    shape(vec![("integer", Value::Int(n))])
}

fn number(x: f64) -> Value {
    shape(vec![("number", Value::Float(x))])
}

fn core(class: &str, fields: &[(&str, i64)]) -> Value {
    Value::Core {
        class: class.to_owned(),
        fields: fields
            .iter()
            .map(|&(name, value)| (name.to_owned(), Value::Int(value)))
            .collect(),
    }
}

fn date(year: i64, month: i64, day: i64) -> Value {
    core(
        "Core\\Time\\Date",
        &[("year", year), ("month", month), ("day", day)],
    )
}

fn time(hour: i64, minute: i64, second: i64) -> Value {
    core(
        "Core\\Time\\TimeOfDay",
        &[
            ("hour", hour),
            ("minute", minute),
            ("second", second),
            ("nanos", 0),
        ],
    )
}

/// A row of numbered cells `r="A1"` onwards, each `(type, style, inner XML)`.
fn row(number: u64, cells: &[(&str, u32, &str)]) -> String {
    let mut out = format!(r#"<row r="{number}">"#);
    for (at, (kind, style, inner)) in cells.iter().enumerate() {
        let column = char::from(b'A' + u8::try_from(at).unwrap());
        let kind = if kind.is_empty() {
            String::new()
        } else {
            format!(r#" t="{kind}""#)
        };
        out.push_str(&format!(
            r#"<c r="{column}{number}" s="{style}"{kind}>{inner}</c>"#
        ));
    }
    out.push_str("</row>");
    out
}

#[test]
fn an_xlsx_is_read_through_byte_ranges_and_never_whole() {
    // The sheet is stored, so the file is as large as its XML, about 6 MB.
    let mut data = String::new();
    for n in 1..=60_000u64 {
        let x = n.wrapping_mul(2_654_435_761) % 1_000_003;
        data.push_str(&row(
            n,
            &[
                ("", 0, &format!("<v>{x}</v>")),
                ("", 0, &format!("<v>{}</v>", x * 7)),
            ],
        ));
    }
    let bytes = xlsx(&[sheet("Shop", data)], &[]);
    let size = bytes.len() as u64;
    let read = Read::open(bytes);
    let rows = read.all(&options("Shop"), 5_000);
    assert_eq!(rows.len(), 60_000);
    assert_eq!(rows[59_999].0, 60_000);
    let charged = read.meter.charged();
    assert!(
        charged < size,
        "the guest grew to {charged} bytes reading a file of {size}"
    );
    block_on(read.request.end()).expect("the request ends");
}

/// A budget that lends one source, as the host lends a `bytes` argument or an open file, and
/// keeps the offset and length of every read the guest makes of it.
struct Lends {
    meter: Meter,
    source: Vec<u8>,
    reads: Mutex<Vec<(u64, u64)>>,
}

impl Budget for Lends {
    fn cpu_spent(&self) -> bool {
        self.meter.cpu_spent()
    }

    fn memory_spent(&self) -> bool {
        self.meter.memory_spent()
    }

    fn charge(&self, bytes: i64) -> bool {
        self.meter.charge(bytes)
    }

    fn log(&self, level: Level, channel: &str, message: &str) {
        self.meter.log(level, channel, message);
    }

    fn wall_clock(&self) -> Duration {
        self.meter.wall_clock()
    }

    fn monotonic_clock(&self) -> u64 {
        self.meter.monotonic_clock()
    }

    fn random(&self, out: &mut [u8]) {
        self.meter.random(out);
    }

    fn setting(&self, block: &str, key: &str) -> Option<serde_json::Value> {
        self.meter.setting(block, key)
    }

    fn read(&self, id: u64, offset: u64, length: u64) -> Lending {
        assert_eq!(id, 0, "the guest reads the one source it was lent");
        self.reads.lock().push((offset, length));
        let start = usize::try_from(offset).unwrap().min(self.source.len());
        let end = start
            .saturating_add(usize::try_from(length).unwrap())
            .min(self.source.len());
        Lending::ready(Ok(self.source[start..end].to_vec()))
    }
}

#[test]
fn a_lent_source_is_read_through_the_budget_a_block_at_a_time() {
    // The sheet is stored, so the file is about 2 MB, more than one block of the host's.
    let mut data = String::new();
    for n in 1..=20_000u64 {
        data.push_str(&row(n, &[("", 0, &format!("<v>{n}</v>"))]));
    }
    let bytes = xlsx(&[sheet("Shop", data)], &[]);
    let size = bytes.len() as u64;
    assert!(size > RANGE_MOST as u64);
    let host = Host::new(2, |_| Ok(())).expect("the host starts");
    let extension = spreadsheet(&host);
    let lends = Arc::new(Lends {
        meter: Meter::new(CPU, None),
        source: bytes,
        reads: Mutex::new(Vec::new()),
    });
    let request = host.request(lends.clone());
    let source = Value::Lent { id: 0, size };
    let reader =
        block_on(request.call_values(&extension, "readerOpen", vec![source.clone(), shipped()]))
            .unwrap_or_else(|err| panic!("`readerOpen` answers: {err}"))
            .unwrap();
    let mut from = None;
    let mut count = 0u64;
    loop {
        let asked = Options {
            from,
            ..options("Shop")
        };
        let args = vec![
            reader.clone(),
            source.clone(),
            asked.value(),
            Value::Uint(5_000),
        ];
        let batch = block_on(request.call_values(&extension, "readerRows", args))
            .unwrap_or_else(|err| panic!("`readerRows` answers: {err}"))
            .unwrap();
        for read in entries(field(&batch, "rows")) {
            let Value::Uint(number) = field(read, "number") else {
                panic!("a row number is a uint");
            };
            count += 1;
            assert_eq!(*number, count);
            from = Some(number + 1);
        }
        if field(&batch, "done") == &Value::Bool(true) {
            break;
        }
    }
    assert_eq!(count, 20_000);
    let reads = lends.reads.lock().clone();
    assert!(reads.len() > 2, "the guest read {} ranges", reads.len());
    assert!(
        reads.iter().all(|(_, length)| *length <= RANGE_MOST as u64),
        "no read is longer than one block: {reads:?}"
    );
    block_on(request.end()).expect("the request ends");
}

#[test]
fn shared_strings_are_kept_in_one_arena() {
    const COUNT: usize = 200_000;
    let shared: Vec<String> = (0..COUNT).map(|n| format!("{:04x}", n % 0xffff)).collect();
    let shared: Vec<&str> = shared.iter().map(String::as_str).collect();
    let data = row(
        1,
        &[
            ("s", 0, "<v>0</v>"),
            ("s", 0, &format!("<v>{}</v>", COUNT - 1)),
        ],
    );
    let read = Read::open(xlsx(&[sheet("Shop", data)], &shared));
    let before = read.meter.charged();
    let rows = read.all(&options("Shop"), 100);
    assert_eq!(
        rows[0].1,
        vec![
            (1, text("0000")),
            (2, text(&format!("{:04x}", (COUNT - 1) % 0xffff)))
        ]
    );
    // Four bytes of text and a four-byte end per string, with room for each to double: a
    // `String` per string would cost a 24-byte header and an allocation of its own.
    let grown = read.meter.charged() - before;
    assert!(
        grown < (COUNT * 28) as u64,
        "{COUNT} shared strings grew the guest by {grown} bytes"
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn every_cell_reads_as_its_read_table_type() {
    let data = row(
        1,
        &[
            ("s", 0, "<v>1</v>"),
            (
                "inlineStr",
                0,
                "<is><r><t>Tea </t></r><r><t>&amp; cake</t></r></is>",
            ),
            ("str", 0, "<f>A1&amp;B1</f><v>formula text</v>"),
            ("b", 0, "<v>1</v>"),
            ("b", 0, "<v>0</v>"),
            ("", 0, "<v>42</v>"),
            ("", 0, "<v>-3.25</v>"),
            ("", 0, "<v>9007199254740994</v>"),
            ("", 0, "<v>1E+20</v>"),
            ("", 0, ""),
        ],
    );
    let read = Read::open(xlsx(&[sheet("Shop", data)], &["unused", "Coffee_x000D_"]));
    let rows = read.all(&options("Shop"), 10);
    let boolean = |b| shape(vec![("boolean", Value::Bool(b))]);
    assert_eq!(
        rows,
        vec![(
            1,
            vec![
                (1, text("Coffee\r")),
                (2, text("Tea & cake")),
                (3, text("formula text")),
                (4, boolean(true)),
                (5, boolean(false)),
                (6, integer(42)),
                (7, number(-3.25)),
                (8, number(9_007_199_254_740_994.0)),
                (9, number(1e20)),
            ]
        )]
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn a_number_with_a_date_format_reads_as_its_time_type_in_the_zone() {
    // The guest gives a clock time in no zone. The Novis half places it in the reader's `zone`.
    let data = row(
        1,
        &[
            ("", 1, "<v>45306</v>"),
            ("", 2, "<v>45306.75</v>"),
            ("", 3, "<v>0.5208333333333334</v>"),
            ("", 5, "<v>45306</v>"),
            ("", 1, "<v>59</v>"),
            ("", 1, "<v>61</v>"),
        ],
    );
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    let rows = read.all(&options("Shop"), 10);
    assert_eq!(
        rows[0].1,
        vec![
            (1, shape(vec![("date", date(2024, 1, 15))])),
            (
                2,
                shape(vec![("day", date(2024, 1, 15)), ("clock", time(18, 0, 0))])
            ),
            (3, shape(vec![("time", time(12, 30, 0))])),
            (4, shape(vec![("date", date(2024, 1, 15))])),
            (5, shape(vec![("date", date(1900, 2, 28))])),
            (6, shape(vec![("date", date(1900, 3, 1))])),
        ]
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn an_elapsed_time_format_reads_as_a_duration() {
    let data = row(1, &[("", 4, "<v>1.5</v>"), ("", 4, "<v>-0.25</v>")]);
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    let hours = |h: i64| {
        shape(vec![(
            "duration",
            core("Core\\Time\\Duration", &[("nanos", h * 3_600_000_000_000)]),
        )])
    };
    assert_eq!(
        read.all(&options("Shop"), 10)[0].1,
        vec![(1, hours(36)), (2, hours(-6))]
    );
    block_on(read.request.end()).expect("the request ends");
}

// covers: Novis\Spreadsheet\CellError
#[test]
fn an_error_cell_reads_as_its_cell_error_case() {
    let errors = [
        ("#NULL!", "Null"),
        ("#DIV/0!", "DivZero"),
        ("#VALUE!", "Value"),
        ("#REF!", "Ref"),
        ("#NAME?", "Name"),
        ("#NUM!", "Num"),
        ("#N/A", "NotAvailable"),
        ("#GETTING_DATA", "GettingData"),
        ("#SPILL!", "Spill"),
        ("#CALC!", "Calc"),
    ];
    let inner: Vec<String> = errors
        .iter()
        .map(|(text, _)| format!("<v>{text}</v>"))
        .collect();
    let cells: Vec<(&str, u32, &str)> =
        inner.iter().map(|inner| ("e", 0, inner.as_str())).collect();
    let read = Read::open(xlsx(&[sheet("Shop", row(1, &cells))], &[]));
    let read_back = read.all(&options("Shop"), 10);
    let expected: Vec<(u64, Value)> = errors
        .iter()
        .zip(1..)
        .map(|((_, case), column)| {
            (
                column,
                shape(vec![("error", Value::Case((*case).to_owned()))]),
            )
        })
        .collect();
    assert_eq!(read_back[0].1, expected);
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn formulas_true_gives_the_formula_with_its_stored_result() {
    let data = row(1, &[("", 0, "<v>2</v>"), ("", 0, "<f>A1*21</f><v>42</v>")]);
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    let batch = read.batch(
        Options {
            formulas: true,
            ..options("Shop")
        }
        .value(),
        10,
    );
    let row = entries(field(&batch, "rows"))[0];
    let cells = entries(field(row, "cells"));
    assert_eq!(field(cells[0], "formula"), &Value::Null);
    assert_eq!(
        field(cells[1], "formula"),
        &Value::String("A1*21".to_owned())
    );
    assert_eq!(field(cells[1], "value"), &integer(42));
    let plain = read.batch(options("Shop").value(), 10);
    let row = entries(field(&plain, "rows"))[0];
    assert_eq!(
        field(entries(field(row, "cells"))[1], "formula"),
        &Value::Null
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn a_duplicate_header_is_numbered_and_an_empty_one_is_its_column_letter() {
    let data = [
        row(
            2,
            &[
                ("inlineStr", 0, "<is><t>Name</t></is>"),
                ("", 0, ""),
                ("inlineStr", 0, "<is><t>Name</t></is>"),
                ("", 0, "<v>2024</v>"),
                ("inlineStr", 0, "<is><t>Name</t></is>"),
            ],
        ),
        row(3, &[("inlineStr", 0, "<is><t>Tea</t></is>")]),
    ]
    .concat();
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    let header = read.call("readerHeader", vec![options("Shop").value()]);
    assert_eq!(
        header,
        strings(&["Name", "B", "Name (2)", "2024", "Name (3)"])
    );
    let named = read.call(
        "readerHeader",
        vec![
            Options {
                header_row: Some(3),
                ..options("Shop")
            }
            .value(),
        ],
    );
    assert_eq!(named, strings(&["Tea"]));
    let rows = read.all(
        &Options {
            header_row: Some(2),
            ..options("Shop")
        },
        10,
    );
    assert_eq!(rows, vec![(3, vec![(1, text("Tea"))])]);
    block_on(read.request.end()).expect("the request ends");
}

/// A header row of `columns` cells, the text of each given by `text`.
fn header_of(columns: u32, text: impl Fn(u32) -> String) -> Read {
    let mut data = String::from(r#"<row r="1">"#);
    for at in 0..columns {
        let mut column = String::new();
        let mut rest = at + 1;
        while rest > 0 {
            column.insert(0, char::from(b'A' + u8::try_from((rest - 1) % 26).unwrap()));
            rest = (rest - 1) / 26;
        }
        let text = text(at);
        data.push_str(&format!(
            r#"<c r="{column}1" t="inlineStr"><is><t>{text}</t></is></c>"#
        ));
    }
    data.push_str("</row>");
    Read::open(xlsx(&[sheet("Shop", data)], &[]))
}

/// `times` reads of `read`'s header in one window: how long they took, and the
/// header the last one returned.
fn timed_header(read: &Read, times: u32) -> (Duration, Value) {
    let started = std::time::Instant::now();
    let mut header = Value::Null;
    for _ in 0..times {
        header = read.call("readerHeader", vec![options("Shop").value()]);
    }
    (started.elapsed(), header)
}

/// Numbering a full row of equal names grows linearly with the row. One read
/// of a header of 16384 equal names takes under five times as long as sixteen
/// reads of one of 1024 equal names, the same code on a sixteenth of the row:
/// linear growth is even, and numbering each duplicate from `(2)` up again is
/// sixteen times. Linear code read 3.3 times under a loaded verify, because the
/// whole row's table outgrows a cache the small one fits, so the window is a
/// sixteenth to keep both sides at least three times from the bound. Both
/// windows do the same work when the growth is linear, so a loaded runner
/// stretches both alike; one long window beside one eight times shorter was
/// preempted unevenly and read 27 times on a runner that reads 8 unloaded. The two are timed in turn and the fastest of five each is kept
/// (`rule:testing/a-test-holds-at-any-speed`, a bound measured in the same
/// run). A header of distinct names is no baseline: it formats and hashes no
/// numbered name, and a runner measured linear numbering at nearly five times
/// it.
#[test]
fn a_header_of_every_column_equal_is_numbered_in_linear_time() {
    const COLUMNS: u32 = 16_384;
    const SMALL: u32 = COLUMNS / 16;
    // `Name (2)` in the second column is the numbered name a duplicate would
    // otherwise take.
    let equal_of = |columns| {
        header_of(columns, |at| {
            if at == 1 { "Name (2)" } else { "Name" }.to_owned()
        })
    };
    let (equal, small) = (equal_of(COLUMNS), equal_of(SMALL));
    let (mut fastest_equal, mut fastest_small) = (Duration::MAX, Duration::MAX);
    let mut header = None;
    for _ in 0..5 {
        let (took, read) = timed_header(&equal, 1);
        fastest_equal = fastest_equal.min(took);
        header = Some(read);
        fastest_small = fastest_small.min(timed_header(&small, COLUMNS / SMALL).0);
    }
    let mut want = vec!["Name".to_owned(), "Name (2)".to_owned()];
    want.extend((3..=COLUMNS).map(|count| format!("Name ({count})")));
    let want: Vec<&str> = want.iter().map(String::as_str).collect();
    assert_eq!(
        header.expect("the header was read three times"),
        strings(&want),
        "a name given in the file is skipped"
    );
    assert!(
        fastest_equal < fastest_small * 5,
        "{COLUMNS} equal names took {fastest_equal:?} and sixteen reads of {SMALL} {fastest_small:?}"
    );
    block_on(equal.request.end()).expect("the request ends");
    block_on(small.request.end()).expect("the request ends");
}

#[test]
fn the_foreach_key_is_the_row_number_in_the_file() {
    let data = [
        row(1, &[("", 0, "<v>1</v>")]),
        r#"<row r="2"/>"#.to_owned(),
        row(7, &[("", 0, "<v>7</v>")]),
        row(1_048_576, &[("", 0, "<v>9</v>")]),
    ]
    .concat();
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    let numbers: Vec<u64> = read
        .all(&options("Shop"), 1)
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(numbers, vec![1, 7, 1_048_576]);
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn from_limit_and_columns_select_the_range() {
    let data: String = (1..=10)
        .map(|n| {
            let v = format!("<v>{n}</v>");
            row(
                n,
                &[
                    ("", 0, &v),
                    ("", 0, &v),
                    ("", 0, &v),
                    ("", 0, &v),
                    ("", 0, &v),
                    ("", 0, &v),
                ],
            )
        })
        .collect();
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    let batch = read.batch(
        Options {
            from: Some(4),
            limit: Some(3),
            columns: &["A:B", "F"],
            ..options("Shop")
        }
        .value(),
        100,
    );
    let rows: Vec<(u64, Vec<u64>)> = entries(field(&batch, "rows"))
        .into_iter()
        .map(|row| {
            let Value::Uint(n) = field(row, "number") else {
                panic!()
            };
            (
                *n,
                cells(row).into_iter().map(|(column, _)| column).collect(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![(4, vec![1, 2, 6]), (5, vec![1, 2, 6]), (6, vec![1, 2, 6])]
    );
    let bad = read.failure(
        "readerRows",
        vec![
            Options {
                columns: &["1:2"],
                ..options("Shop")
            }
            .value(),
            Value::Uint(1),
        ],
    );
    assert!(bad.contains("`1:2` is not a column"), "{bad}");
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn empty_rows_merged_cells_and_hidden_rows_follow_their_options() {
    let data = [
        row(1, &[("", 0, "<v>1</v>")]),
        r#"<row r="2"><c r="A2" s="0"/></row>"#.to_owned(),
        r#"<row r="4" hidden="1"><c r="A4"><v>4</v></c></row>"#.to_owned(),
        row(5, &[("", 0, "<v>5</v>")]),
    ]
    .concat();
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    let numbers = |options: &Options<'_>| -> Vec<u64> {
        read.all(options, 2).into_iter().map(|(n, _)| n).collect()
    };
    assert_eq!(numbers(&options("Shop")), vec![1, 4, 5]);
    assert_eq!(
        numbers(&Options {
            keep_empty_rows: true,
            ..options("Shop")
        }),
        vec![1, 2, 3, 4, 5]
    );
    assert_eq!(
        numbers(&Options {
            skip_hidden: true,
            ..options("Shop")
        }),
        vec![1, 5]
    );
    // The empty row 3 is kept though the row after it is hidden and skipped.
    assert_eq!(
        numbers(&Options {
            keep_empty_rows: true,
            skip_hidden: true,
            ..options("Shop")
        }),
        vec![1, 2, 3, 5]
    );
    block_on(read.request.end()).expect("the request ends");

    // `A1:B2` and `C4:C6` are merged, and the rows 2 and 5 are not in the file.
    let data = [
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="C1"><v>3</v></c></row>"#.to_owned(),
        row(3, &[("", 0, "<v>9</v>")]),
        r#"<row r="4"><c r="C4"><v>4</v></c></row>"#.to_owned(),
        row(6, &[("", 0, "<v>6</v>")]),
    ]
    .concat();
    let read = Read::open(xlsx(
        &[Sheet {
            tail: r#"<mergeCells count="2"><mergeCell ref="A1:B2"/><mergeCell ref="C4:C6"/></mergeCells>"#.to_owned(),
            ..sheet("Shop", data)
        }],
        &[],
    ));
    assert_eq!(
        read.call("readerMerged", vec![Value::String("Shop".to_owned())]),
        strings(&["A1:B2", "C4:C6"])
    );
    let one = integer(1);
    let four = integer(4);
    assert_eq!(
        read.all(&options("Shop"), 2),
        vec![
            (1, vec![(1, one.clone()), (3, integer(3))]),
            (3, vec![(1, integer(9))]),
            (4, vec![(3, four.clone())]),
            (6, vec![(1, integer(6))]),
        ]
    );
    let fill = Options {
        fill_merged: true,
        ..options("Shop")
    };
    assert_eq!(
        read.all(&fill, 2),
        vec![
            (1, vec![(1, one.clone()), (2, one.clone()), (3, integer(3))]),
            (2, vec![(1, one.clone()), (2, one.clone())]),
            (3, vec![(1, integer(9))]),
            (4, vec![(3, four.clone())]),
            (5, vec![(3, four.clone())]),
            (6, vec![(1, integer(6)), (3, four.clone())]),
        ]
    );
    // A range whose top-left cell is above `from` still fills the rows below it.
    assert_eq!(
        read.all(
            &Options {
                from: Some(2),
                limit: Some(1),
                ..fill.clone()
            },
            5
        )[0],
        (2, vec![(1, one.clone()), (2, one.clone())])
    );
    // The cells outside the column `B` are dropped after the fill.
    assert_eq!(
        read.all(
            &Options {
                columns: &["B"],
                ..fill.clone()
            },
            5
        ),
        vec![(1, vec![(2, one.clone())]), (2, vec![(2, one)])]
    );
    let bad = read.failure("readerMerged", vec![Value::String("Blog".to_owned())]);
    assert!(bad.contains("no sheet named `Blog`"), "{bad}");
    block_on(read.request.end()).expect("the request ends");

    // xlsb lists its ranges as records, xls as `MERGEDCELLS` and ods as spanned cells.
    let corners: Vec<u8> = [1u32, 2, 0, 1]
        .iter()
        .flat_map(|n| n.to_le_bytes())
        .collect();
    let data = [
        binary_row(1, false),
        binary_cell(2, 0, 0, &((7 << 2) | 2u32).to_le_bytes()),
        record(176, &corners),
    ]
    .concat();
    for (bytes, ranges) in [
        (xlsb(&data, &[]), ["A2:B3"]),
        (xls(), ["A2:B2"]),
        (ods(), ["A4:B5"]),
    ] {
        let read = Read::open(bytes);
        assert_eq!(
            read.call("readerMerged", vec![Value::String("Shop".to_owned())]),
            strings(&ranges)
        );
        block_on(read.request.end()).expect("the request ends");
    }
}

// covers: Novis\Spreadsheet\Reader::Visibility
#[test]
fn sheets_gives_name_position_visibility_size_and_kind() {
    let book = xlsx(
        &[
            Sheet {
                dimension: Some("A1:C10"),
                ..sheet("Shop", row(1, &[("", 0, "<v>1</v>")]))
            },
            Sheet {
                state: Some("hidden"),
                ..sheet("Blog", "")
            },
            Sheet {
                state: Some("veryHidden"),
                dimension: Some("A1"),
                ..sheet("Lists", "")
            },
        ],
        &[],
    );
    let read = Read::open(book);
    let sheets = read.call("readerSheets", vec![]);
    let info: Vec<(String, u64, String, u64, u64, String)> = entries(&sheets)
        .into_iter()
        .map(|sheet| {
            let (
                Value::String(name),
                Value::Uint(position),
                Value::Case(visibility),
                Value::Uint(rows),
                Value::Uint(columns),
                Value::Case(kind),
            ) = (
                field(sheet, "name"),
                field(sheet, "position"),
                field(sheet, "visibility"),
                field(sheet, "rows"),
                field(sheet, "columns"),
                field(sheet, "kind"),
            )
            else {
                panic!("{sheet:?} is not a sheet's shape");
            };
            (
                name.clone(),
                *position,
                visibility.clone(),
                *rows,
                *columns,
                kind.clone(),
            )
        })
        .collect();
    let worksheet = || "Worksheet".to_owned();
    assert_eq!(
        info,
        vec![
            (
                "Shop".to_owned(),
                0,
                "Visible".to_owned(),
                10,
                3,
                worksheet()
            ),
            ("Blog".to_owned(), 1, "Hidden".to_owned(), 0, 0, worksheet()),
            // `A1` over no cell is counted from the rows, and there are none.
            (
                "Lists".to_owned(),
                2,
                "VeryHidden".to_owned(),
                0,
                0,
                worksheet()
            ),
        ]
    );
    let missing = read.failure(
        "readerRows",
        vec![options("Orders").value(), Value::Uint(1)],
    );
    assert!(missing.contains("no sheet named `Orders`"), "{missing}");
    block_on(read.request.end()).expect("the request ends");
}

// covers: Novis\Spreadsheet\Reader::SheetKind
#[test]
fn a_chartsheet_is_listed_as_one_and_has_no_rows() {
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let relationships = "http://schemas.openxmlformats.org/package/2006/relationships";
    let book = zip(&[
        ("[Content_Types].xml", b"<Types/>".to_vec()),
        (
            "_rels/.rels",
            format!(r#"<?xml version="1.0"?><Relationships xmlns="{relationships}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#).into_bytes(),
        ),
        (
            "xl/workbook.xml",
            format!(r#"<?xml version="1.0"?><workbook xmlns="{main}" xmlns:r="{rel}"><sheets><sheet name="Shop" sheetId="1" r:id="rId1"/><sheet name="Sales chart" sheetId="2" r:id="rId2"/></sheets></workbook>"#).into_bytes(),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(r#"<?xml version="1.0"?><Relationships xmlns="{relationships}"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{rel}/chartsheet" Target="chartsheets/sheet1.xml"/><Relationship Id="rIdS" Type="{rel}/styles" Target="styles.xml"/></Relationships>"#).into_bytes(),
        ),
        ("xl/styles.xml", STYLES.as_bytes().to_vec()),
        (
            "xl/worksheets/sheet1.xml",
            format!(r#"<?xml version="1.0"?><worksheet xmlns="{main}"><sheetData>{}</sheetData></worksheet>"#, row(1, &[("", 0, "<v>1</v>")])).into_bytes(),
        ),
        (
            "xl/chartsheets/sheet1.xml",
            format!(r#"<?xml version="1.0"?><chartsheet xmlns="{main}"/>"#).into_bytes(),
        ),
    ]);
    let read = Read::open(book);
    let sheets = read.call("readerSheets", vec![]);
    let kinds: Vec<(String, String)> = entries(&sheets)
        .into_iter()
        .map(|sheet| {
            let (Value::String(name), Value::Case(kind)) =
                (field(sheet, "name"), field(sheet, "kind"))
            else {
                panic!("{sheet:?} is not a sheet's shape");
            };
            (name.clone(), kind.clone())
        })
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("Shop".to_owned(), "Worksheet".to_owned()),
            ("Sales chart".to_owned(), "Chartsheet".to_owned()),
        ]
    );
    let chart = read.failure(
        "readerRows",
        vec![options("Sales chart").value(), Value::Uint(1)],
    );
    assert!(chart.contains("is a chart. It has no rows"), "{chart}");
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn a_document_type_declaration_is_never_read() {
    let parts = [(
        "_rels/.rels",
        br#"<!DOCTYPE r [<!ENTITY x SYSTEM "file:///etc/passwd">]><Relationships/>"#.to_vec(),
    )];
    let host = Host::new(1, |_| Ok(())).expect("the host starts");
    let extension = spreadsheet(&host);
    let request = host.request(Arc::new(Meter::new(CPU, None)));
    let err = block_on(request.call_values(
        &extension,
        "readerOpen",
        vec![Value::Bytes(zip(&parts)), shipped()],
    ))
    .expect_err("a DTD is refused");
    assert!(
        err.to_string().contains("document type declaration"),
        "{err}"
    );
    block_on(request.end()).expect("the request ends");
}

/// One xlsb record: its type and its length, each in 7-bit groups, and then `body`.
fn record(kind: u16, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut kind = kind;
    loop {
        let low = u8::try_from(kind & 0x7F).unwrap();
        kind >>= 7;
        out.push(if kind == 0 { low } else { low | 0x80 });
        if kind == 0 {
            break;
        }
    }
    let mut length = body.len();
    loop {
        let low = u8::try_from(length & 0x7F).unwrap();
        length >>= 7;
        out.push(if length == 0 { low } else { low | 0x80 });
        if length == 0 {
            break;
        }
    }
    out.extend_from_slice(body);
    out
}

/// An xlsb string: its count of UTF-16 units and the units.
fn wide(text: &str) -> Vec<u8> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut out = u32::try_from(units.len()).unwrap().to_le_bytes().to_vec();
    for unit in units {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

/// An xlsb cell record of `kind` in `column`, from 0, with `style` and the value bytes `value`.
fn binary_cell(kind: u16, column: u32, style: u32, value: &[u8]) -> Vec<u8> {
    let mut body = column.to_le_bytes().to_vec();
    body.extend_from_slice(&style.to_le_bytes());
    body.extend_from_slice(value);
    record(kind, &body)
}

/// An xlsb row header for the row `number`, from 1.
fn binary_row(number: u32, hidden: bool) -> Vec<u8> {
    let mut body = (number - 1).to_le_bytes().to_vec();
    body.extend_from_slice(&[0; 6]);
    body.push(0);
    body.push(if hidden { 0x10 } else { 0 });
    body.extend_from_slice(&[0; 5]);
    record(0, &body)
}

/// An xlsb with the sheets `Shop`, whose dimension is `A1:F60003` and whose rows are the records
/// `data`, and `Lists`, hidden and empty. Style 1
/// is the custom date format `dd/mm/yyyy`, and the shared strings are `shared`.
fn xlsb(data: &[u8], shared: &[&str]) -> Vec<u8> {
    xlsb_with(data, shared, &[])
}

/// [`xlsb`] with the records `globals` after the sheets of its workbook part.
fn xlsb_with(data: &[u8], shared: &[&str], globals: &[u8]) -> Vec<u8> {
    xlsb_package(data, &[], shared, globals, &[])
}

/// [`xlsb_with`] with the records `tail` after the sheet data of `Shop`, and the parts `extra`.
fn xlsb_package(
    data: &[u8],
    tail: &[u8],
    shared: &[&str],
    globals: &[u8],
    extra: &[(&str, Vec<u8>)],
) -> Vec<u8> {
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let package = "http://schemas.openxmlformats.org/package/2006/relationships";
    let mut book = record(153, &[0; 12]);
    for (n, (name, state)) in [("Shop", 0u32), ("Lists", 1)].iter().enumerate() {
        let mut body = state.to_le_bytes().to_vec();
        body.extend_from_slice(&u32::try_from(n + 1).unwrap().to_le_bytes());
        body.extend(wide(&format!("rId{}", n + 1)));
        body.extend(wide(name));
        book.extend(record(156, &body));
    }
    book.extend_from_slice(globals);
    let mut styles = record(
        44,
        &[&164u16.to_le_bytes()[..], &wide("dd/mm/yyyy")].concat(),
    );
    styles.extend(record(617, &[0; 4]));
    for format in [0u16, 164] {
        let mut body = 0u16.to_le_bytes().to_vec();
        body.extend_from_slice(&format.to_le_bytes());
        body.extend_from_slice(&[0; 12]);
        styles.extend(record(47, &body));
    }
    styles.extend(record(618, &[]));
    let mut sst = record(159, &[0; 8]);
    for text in shared {
        sst.extend(record(19, &[&[0u8][..], &wide(text)].concat()));
    }
    // The dimension: the first and last row and the first and last column, each from 0.
    let dimension: Vec<u8> = [0u32, 60_002, 0, 5]
        .iter()
        .flat_map(|n| n.to_le_bytes())
        .collect();
    let mut sheet = record(148, &dimension);
    sheet.extend(record(145, &[]));
    sheet.extend_from_slice(data);
    sheet.extend(record(146, &[]));
    sheet.extend_from_slice(tail);
    let lists = [record(145, &[]), record(146, &[])].concat();
    let mut parts = vec![
        ("[Content_Types].xml", b"<Types/>".to_vec()),
        (
            "_rels/.rels",
            format!(r#"<Relationships xmlns="{package}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.bin"/></Relationships>"#).into_bytes(),
        ),
        ("xl/workbook.bin", book),
        (
            "xl/_rels/workbook.bin.rels",
            format!(r#"<Relationships xmlns="{package}"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.bin"/><Relationship Id="rId2" Type="{rel}/worksheet" Target="worksheets/sheet2.bin"/><Relationship Id="rIdS" Type="{rel}/styles" Target="styles.bin"/><Relationship Id="rIdT" Type="{rel}/sharedStrings" Target="sharedStrings.bin"/><Relationship Id="rId9" Type="{rel}/externalLink" Target="externalLinks/externalLink1.bin"/></Relationships>"#).into_bytes(),
        ),
        ("xl/styles.bin", styles),
        ("xl/sharedStrings.bin", sst),
        ("xl/worksheets/sheet1.bin", sheet),
        ("xl/worksheets/sheet2.bin", lists),
    ];
    parts.extend(extra.iter().cloned());
    zip(&parts)
}

#[test]
fn an_xlsb_is_read_through_byte_ranges() {
    let rk_int = |n: i32| ((n << 2) | 2).to_le_bytes();
    let mut data = binary_row(1, false);
    data.extend(binary_cell(7, 0, 0, &0u32.to_le_bytes()));
    data.extend(binary_cell(6, 1, 0, &wide("Price")));
    data.extend(binary_cell(4, 2, 0, &[1]));
    data.extend(binary_cell(3, 3, 0, &[0x07]));
    data.extend(binary_row(2, false));
    data.extend(binary_cell(2, 0, 0, &rk_int(42)));
    data.extend(binary_cell(2, 1, 0, &((150u32 << 2) | 3).to_le_bytes()));
    data.extend(binary_cell(5, 2, 1, &45_000f64.to_le_bytes()));
    data.extend(binary_cell(
        9,
        3,
        0,
        &[&7f64.to_le_bytes()[..], &[0; 6]].concat(),
    ));
    data.extend(binary_cell(7, 4, 0, &1u32.to_le_bytes()));
    data.extend(binary_cell(1, 5, 0, &[]));
    data.extend(binary_row(3, true));
    data.extend(binary_cell(2, 0, 0, &rk_int(-3)));
    // The sheet is stored, so the file is as large as its records, about 3 MB.
    for n in 4..=60_003u32 {
        data.extend(binary_row(n, false));
        data.extend(binary_cell(2, 0, 0, &rk_int(i32::try_from(n).unwrap())));
        data.extend(binary_cell(5, 1, 0, &(f64::from(n) * 0.5).to_le_bytes()));
    }
    let bytes = xlsb(&data, &["Shop", "Tea &amp; cake"]);
    let size = bytes.len() as u64;
    let read = Read::open(bytes);
    let rows = read.all(&options("Shop"), 5_000);
    assert_eq!(rows.len(), 60_003);
    let boolean = shape(vec![("boolean", Value::Bool(true))]);
    let error = shape(vec![("error", Value::Case("DivZero".to_owned()))]);
    assert_eq!(
        rows[0],
        (
            1,
            vec![
                (1, text("Shop")),
                (2, text("Price")),
                (3, boolean),
                (4, error)
            ]
        )
    );
    assert_eq!(
        rows[1],
        (
            2,
            vec![
                (1, integer(42)),
                (2, number(1.5)),
                (3, shape(vec![("date", date(2023, 3, 15))])),
                (4, integer(7)),
                (5, text("Tea &amp; cake")),
            ]
        )
    );
    assert_eq!(rows[2], (3, vec![(1, integer(-3))]));
    assert_eq!(
        rows[60_002],
        (60_003, vec![(1, integer(60_003)), (2, number(30_001.5))])
    );
    let charged = read.meter.charged();
    assert!(
        charged < size,
        "the guest grew to {charged} bytes reading a file of {size}"
    );
    let shown = read.all(
        &Options {
            skip_hidden: true,
            ..options("Shop")
        },
        5_000,
    );
    assert_eq!(shown.len(), 60_002);
    let sheets = read.call("readerSheets", vec![]);
    let listed: Vec<(&Value, &Value, &Value, &Value)> = entries(&sheets)
        .into_iter()
        .map(|sheet| {
            (
                field(sheet, "name"),
                field(sheet, "visibility"),
                field(sheet, "rows"),
                field(sheet, "columns"),
            )
        })
        .collect();
    assert_eq!(
        listed,
        vec![
            (
                &Value::String("Shop".to_owned()),
                &Value::Case("Visible".to_owned()),
                &Value::Uint(60_003),
                &Value::Uint(6),
            ),
            (
                &Value::String("Lists".to_owned()),
                &Value::Case("Hidden".to_owned()),
                &Value::Uint(0),
                &Value::Uint(0),
            ),
        ]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// A cell's column in a formula token, from 0, with its two flags: whether the column and the
/// row are relative.
fn column_bits(column: u16, column_relative: bool, row_relative: bool) -> u16 {
    column | if column_relative { 0x4000 } else { 0 } | if row_relative { 0x8000 } else { 0 }
}

/// An xlsb `ptgRef` to the cell `row` and `column`, each from 0. `relative` says whether the
/// column and the row are relative.
fn ref12(row: u32, column: u16, relative: (bool, bool)) -> Vec<u8> {
    let mut out = vec![0x24];
    out.extend(row.to_le_bytes());
    out.extend(column_bits(column, relative.0, relative.1).to_le_bytes());
    out
}

/// An xlsb `ptgArea` from the first row to the last and between two columns, each given as its
/// bits.
fn area12(rows: (u32, u32), columns: (u16, u16)) -> Vec<u8> {
    let mut out = vec![0x25];
    out.extend(rows.0.to_le_bytes());
    out.extend(rows.1.to_le_bytes());
    out.extend(columns.0.to_le_bytes());
    out.extend(columns.1.to_le_bytes());
    out
}

/// A `ptgInt` of `n`.
fn int(n: u16) -> Vec<u8> {
    [&[0x1E][..], &n.to_le_bytes()].concat()
}

/// An xlsb formula cell in `column` whose stored result is the number `result`, with the parsed
/// formula `tokens` and its `extra` data.
fn binary_formula(column: u32, result: f64, tokens: &[u8], extra: &[u8]) -> Vec<u8> {
    let mut value = result.to_le_bytes().to_vec();
    value.extend([0, 0]);
    value.extend(u32::try_from(tokens.len()).unwrap().to_le_bytes());
    value.extend_from_slice(tokens);
    value.extend(u32::try_from(extra.len()).unwrap().to_le_bytes());
    value.extend_from_slice(extra);
    binary_cell(9, column, 0, &value)
}

/// The formula of each cell `sheet` gives with `formulas: true`, row by row.
fn formulas_of(read: &Read, sheet: &str) -> Vec<Vec<Value>> {
    let batch = read.batch(
        Options {
            formulas: true,
            ..options(sheet)
        }
        .value(),
        100,
    );
    entries(field(&batch, "rows"))
        .into_iter()
        .map(|row| {
            entries(field(row, "cells"))
                .into_iter()
                .map(|cell| field(cell, "formula").clone())
                .collect()
        })
        .collect()
}

/// The workbook records an xlsb's 3-D references and names need: the workbook itself as a
/// `SupBook`, the `XTI`s `Lists`, `Shop:Lists` and a deleted sheet, and the name `Rate`.
fn xlsb_globals() -> Vec<u8> {
    let mut out = record(357, &[]);
    let mut xti = 3u32.to_le_bytes().to_vec();
    for (first, last) in [(1i32, 1i32), (0, 1), (-1, -1)] {
        xti.extend(0u32.to_le_bytes());
        xti.extend(first.to_le_bytes());
        xti.extend(last.to_le_bytes());
    }
    out.extend(record(362, &xti));
    let mut name = vec![0; 9];
    name.extend(wide("Rate"));
    name.extend(0u32.to_le_bytes());
    out.extend(record(39, &name));
    out
}

#[test]
fn every_operand_and_operator_token_decodes_to_a1_text() {
    let a1 = || ref12(0, 0, (true, true));
    let mut array_extra = [2u32.to_le_bytes(), 2u32.to_le_bytes()].concat();
    array_extra.push(0x00);
    array_extra.extend(1f64.to_le_bytes());
    array_extra.push(0x00);
    array_extra.extend(2f64.to_le_bytes());
    array_extra.push(0x01);
    array_extra.extend(wide("x"));
    array_extra.extend([0x02, 1]);
    let text = |s: &str| {
        let units: Vec<u16> = s.encode_utf16().collect();
        let mut out = vec![0x17];
        out.extend(u16::try_from(units.len()).unwrap().to_le_bytes());
        for unit in units {
            out.extend(unit.to_le_bytes());
        }
        out
    };
    let sum_tokens = [
        &[0x19, 0x40, 0, 1][..],
        &[0x29, 13, 0],
        &area12(
            (0, 2),
            (column_bits(0, true, true), column_bits(0, true, true)),
        ),
        &[0x19, 0x10, 0, 0],
    ]
    .concat();
    let cases: Vec<(Vec<u8>, Vec<u8>, &str)> = vec![
        (
            [
                a1(),
                ref12(1, 1, (true, false)),
                ref12(2, 2, (false, true)),
                vec![0x05, 0x03],
            ]
            .concat(),
            vec![],
            "A1+B$2*$C3",
        ),
        (
            [a1(), vec![0x13, 0x14], int(2), vec![0x07]].concat(),
            vec![],
            "-A1%^2",
        ),
        (
            [int(1), int(2), vec![0x04, 0x15], int(3), vec![0x06]].concat(),
            vec![],
            "(1-2)/3",
        ),
        (
            [text("a\"b"), vec![0x1D, 1, 0x08]].concat(),
            vec![],
            "\"a\"\"b\"&TRUE",
        ),
        (
            [int(1), int(2), vec![0x09], int(3), int(4), vec![0x0A, 0x0B]].concat(),
            vec![],
            "1<2=3<=4",
        ),
        (
            [
                int(1),
                int(2),
                vec![0x0C],
                int(3),
                vec![0x0E],
                int(4),
                vec![0x0D],
            ]
            .concat(),
            vec![],
            "1>=2<>3>4",
        ),
        (
            [
                a1(),
                ref12(0, 2, (true, true)),
                vec![0x10, 0x15],
                ref12(0, 1, (true, true)),
                ref12(1, 1, (true, true)),
                vec![0x11, 0x0F],
            ]
            .concat(),
            vec![],
            "(A1,C1) B1:B2",
        ),
        (
            area12(
                (0, 1),
                (column_bits(0, false, false), column_bits(1, true, true)),
            ),
            vec![],
            "$A$1:B2",
        ),
        (
            area12(
                (0, 1_048_575),
                (column_bits(0, true, true), column_bits(0, true, true)),
            ),
            vec![],
            "A:A",
        ),
        (
            area12(
                (0, 1),
                (
                    column_bits(0, true, false),
                    column_bits(16_383, true, false),
                ),
            ),
            vec![],
            "$1:$2",
        ),
        (
            [
                &[0x3A, 0, 0][..],
                &0u32.to_le_bytes(),
                &column_bits(0, true, true).to_le_bytes(),
            ]
            .concat(),
            vec![],
            "Lists!A1",
        ),
        (
            [
                &[0x3B, 1, 0][..],
                &1u32.to_le_bytes(),
                &2u32.to_le_bytes(),
                &column_bits(1, false, false).to_le_bytes(),
                &column_bits(2, true, true).to_le_bytes(),
            ]
            .concat(),
            vec![],
            "Shop:Lists!$B$2:C3",
        ),
        (
            [
                &[0x3A, 2, 0][..],
                &0u32.to_le_bytes(),
                &column_bits(0, true, true).to_le_bytes(),
            ]
            .concat(),
            vec![],
            "#REF!A1",
        ),
        ([0x2A, 0, 0, 0, 0, 0, 0].to_vec(), vec![], "#REF!"),
        (
            [&[0x1C, 0x07, 0x1F][..], &1.5f64.to_le_bytes(), &[0x03]].concat(),
            vec![],
            "#DIV/0!+1.5",
        ),
        (
            [a1(), vec![0x16], int(2), vec![0x22, 3, 1, 0]].concat(),
            vec![],
            "IF(A1,,2)",
        ),
        (
            [vec![0x60], vec![0; 14]].concat(),
            array_extra,
            "{1,2;\"x\",TRUE}",
        ),
        (
            [&[0x23][..], &1u32.to_le_bytes(), &int(2), &[0x05]].concat(),
            vec![],
            "Rate*2",
        ),
        (sum_tokens, vec![], "SUM(A1:A3)"),
    ];
    let mut data = binary_row(1, false);
    for (n, (tokens, extra, _)) in cases.iter().enumerate() {
        data.extend(binary_formula(
            u32::try_from(n).unwrap(),
            0.0,
            tokens,
            extra,
        ));
    }
    // A structured reference is a token the decoder does not read, so its cell gives no formula.
    data.extend(binary_formula(
        30,
        0.0,
        &[0x18, 0x19, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        &[],
    ));
    let read = Read::open(xlsb_with(&data, &[], &xlsb_globals()));
    let mut expected: Vec<Value> = cases.iter().map(|(.., text)| string(text)).collect();
    expected.push(Value::Null);
    assert_eq!(formulas_of(&read, "Shop"), vec![expected]);
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn a_function_token_decodes_by_excels_function_table() {
    let func = |index: u16| [&[0x21][..], &index.to_le_bytes()].concat();
    let cases: Vec<(Vec<u8>, Value)> = vec![
        (
            [&[0x1F][..], &1.5f64.to_le_bytes(), &int(0), &func(27)].concat(),
            string("ROUND(1.5,0)"),
        ),
        (
            [
                ref12(0, 0, (true, true)),
                ref12(0, 1, (true, true)),
                ref12(0, 2, (true, true)),
                vec![0x22, 3, 4, 0],
            ]
            .concat(),
            string("SUM(A1,B1,C1)"),
        ),
        (func(19), string("PI()")),
        // The value class of a token, 0x41 for `ptgFunc`, reads as its reference class does.
        (
            [ref12(0, 0, (true, true)), int(0), vec![0x41, 0xE0, 0x01]].concat(),
            string("IFERROR(A1,0)"),
        ),
        // `SUM` takes a varying number of arguments, so a `ptgFunc` of it is not valid.
        ([ref12(0, 0, (true, true)), func(4)].concat(), Value::Null),
        // An index past Excel's table names no function.
        ([int(1), func(600)].concat(), Value::Null),
    ];
    let mut data = binary_row(1, false);
    for (n, (tokens, _)) in cases.iter().enumerate() {
        data.extend(binary_formula(u32::try_from(n).unwrap(), 0.0, tokens, &[]));
    }
    let read = Read::open(xlsb(&data, &[]));
    let expected: Vec<Value> = cases.into_iter().map(|(_, text)| text).collect();
    assert_eq!(formulas_of(&read, "Shop"), vec![expected]);
    block_on(read.request.end()).expect("the request ends");
}

/// One xls `FORMULA` record for the cell `row` and `column`, from 0, whose stored result is the
/// number `result` and whose parsed formula is `tokens`.
fn biff_formula(row: u16, column: u16, result: f64, tokens: &[u8]) -> Vec<u8> {
    let mut body = [row.to_le_bytes(), column.to_le_bytes(), 0u16.to_le_bytes()].concat();
    body.extend(result.to_le_bytes());
    body.extend([0; 6]);
    body.extend(u16::try_from(tokens.len()).unwrap().to_le_bytes());
    body.extend_from_slice(tokens);
    biff(0x0006, &body)
}

/// The globals an xls's 3-D references, add-in calls and names need: the workbook itself and an
/// add-in as `SUPBOOK`s, the add-in's function `_xlfn.XLOOKUP`, the `XTI`s `Lists` and the
/// add-in, and the name `Rate`.
fn xls_globals() -> Vec<u8> {
    let mut out = biff(0x01AE, &[2, 0, 0x01, 0x04]);
    out.extend(biff(0x01AE, &[1, 0, 0x01, 0x3A]));
    let mut name = vec![0; 6];
    name.extend([13, 0]);
    name.extend(b"_xlfn.XLOOKUP");
    name.extend([2, 0, 0x1C, 0x17]);
    out.extend(biff(0x0023, &name));
    let xti = [2u16, 0, 1, 1, 1, 0xFFFE, 0xFFFE]
        .map(u16::to_le_bytes)
        .concat();
    out.extend(biff(0x0017, &xti));
    let mut rate = vec![0, 0, 0, 4];
    rate.extend([0; 10]);
    rate.push(0);
    rate.extend(b"Rate");
    out.extend(biff(0x0018, &rate));
    out
}

#[test]
fn an_xls_shared_formula_decodes_relative_to_its_cell() {
    // `G1` is `_xlfn.XLOOKUP("Tea",Lists!A1:A9,Rate)`: an add-in call, a string, a 3-D area and
    // a name.
    let both = column_bits(0, true, true).to_le_bytes();
    let lookup = [
        &[0x39, 1, 0, 1, 0, 0, 0][..],
        &[0x17, 3, 0],
        b"Tea",
        &[0x3B, 0, 0, 0, 0, 8, 0],
        &both,
        &both,
        &[0x23, 1, 0, 0, 0],
        &[0x22, 4, 0xFF, 0],
    ]
    .concat();
    let mut shop = biff_formula(0, 6, 0.0, &lookup);
    // `G2:G3` share `A1*$C$1` written for `G2`: one row up and six columns left, and `$C$1`.
    let exp = [0x01, 1, 0, 6, 0];
    shop.extend(biff_formula(1, 6, 0.0, &exp));
    let mut shared = [1u16.to_le_bytes(), 2u16.to_le_bytes()].concat();
    shared.extend([6, 6, 0, 2]);
    let tokens = [
        &[0x2C][..],
        &0xFFFFu16.to_le_bytes(),
        &(0xFAu16 | 0xC000).to_le_bytes(),
        &[0x24, 0, 0],
        &2u16.to_le_bytes(),
        &[0x05],
    ]
    .concat();
    shared.extend(u16::try_from(tokens.len()).unwrap().to_le_bytes());
    shared.extend(&tokens);
    shop.extend(biff(0x04BC, &shared));
    shop.extend(biff_formula(2, 6, 0.0, &exp));
    let read = Read::open(xls_of(&xls_globals(), &shop));
    let formulas: Vec<Value> = formulas_of(&read, "Shop")
        .into_iter()
        .map(|row| row.last().unwrap().clone())
        .collect();
    assert_eq!(
        formulas,
        vec![
            string("_xlfn.XLOOKUP(\"Tea\",Lists!A1:A9,Rate)"),
            string("A1*$C$1"),
            string("A2*$C$1"),
        ]
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn an_xls_and_an_xlsb_formula_read_as_a_formula() {
    // `A1*21`, stored with its result 42.
    let tokens = [ref12(0, 0, (true, true)), int(21), vec![0x05]].concat();
    let mut data = binary_row(1, false);
    data.extend(binary_cell(5, 0, 0, &2f64.to_le_bytes()));
    data.extend(binary_formula(1, 42.0, &tokens, &[]));
    // `B2:B3` share `A1` written for `B2`, one row up and one column left. Its record follows `B2`.
    data.extend(binary_row(2, false));
    let exp = [&[0x01][..], &1u32.to_le_bytes()].concat();
    data.extend(binary_formula(1, 2.0, &exp, &[]));
    let mut shared = [1u32, 2, 1, 1].map(u32::to_le_bytes).concat();
    let relative = [
        &[0x2C][..],
        &u32::MAX.to_le_bytes(),
        &0xFFFFu16.to_le_bytes(),
    ]
    .concat();
    shared.extend(u32::try_from(relative.len()).unwrap().to_le_bytes());
    shared.extend(&relative);
    shared.extend(0u32.to_le_bytes());
    data.extend(record(427, &shared));
    data.extend(binary_row(3, false));
    data.extend(binary_formula(1, 42.0, &exp, &[]));
    let xlsb = Read::open(xlsb(&data, &[]));
    let mut xls_tokens = vec![0x24, 0, 0];
    xls_tokens.extend(column_bits(0, true, true).to_le_bytes());
    xls_tokens.extend(int(21));
    xls_tokens.push(0x05);
    let xls = Read::open(xls_of(&[], &biff_formula(3, 0, 42.0, &xls_tokens)));
    for (read, row) in [(&xlsb, 0), (&xls, 3)] {
        let batch = read.batch(
            Options {
                formulas: true,
                ..options("Shop")
            }
            .value(),
            10,
        );
        let rows = entries(field(&batch, "rows"));
        let formula = entries(field(rows[row], "cells"))
            .into_iter()
            .find(|cell| field(cell, "formula") != &Value::Null)
            .expect("a cell gives its formula");
        assert_eq!(field(formula, "formula"), &string("A1*21"));
        assert_eq!(field(formula, "value"), &integer(42));
    }
    assert_eq!(
        formulas_of(&xlsb, "Shop"),
        vec![
            vec![Value::Null, string("A1*21")],
            vec![string("A1")],
            vec![string("A2")],
        ]
    );
    // Without `formulas`, a formula cell reads as its stored result.
    let plain = xlsb.batch(options("Shop").value(), 10);
    let first = entries(field(entries(field(&plain, "rows"))[0], "cells"))[1];
    assert_eq!(field(first, "formula"), &Value::Null);
    assert_eq!(field(first, "value"), &integer(42));
    block_on(xlsb.request.end()).expect("the request ends");
    block_on(xls.request.end()).expect("the request ends");
}

/// A compound file of 512-byte sectors holding `streams`. Each stream is padded with zeros to the
/// 4,096 bytes below which it would be kept in the mini stream.
fn compound(streams: &[(&str, Vec<u8>)]) -> Vec<u8> {
    compound_with(streams, false)
}

/// A compound file of 512-byte sectors holding `streams`, each named by its path: `VBA/dir` is
/// the stream `dir` in the storage `VBA`. With `mini`, a stream under 4,096 bytes is kept in the
/// mini stream, as Excel keeps a VBA project's. Every other stream is padded with zeros to 4,096
/// bytes. A storage's children are chained as right siblings.
fn compound_with(streams: &[(&str, Vec<u8>)], mini: bool) -> Vec<u8> {
    const END: u32 = 0xFFFF_FFFE;
    const NONE: u32 = 0xFFFF_FFFF;
    let small = |data: &Vec<u8>| mini && data.len() < 4096;
    let chain_of = |table: &mut Vec<u32>, count: usize| {
        let start = table.len();
        for n in 0..count {
            table.push(if n + 1 == count {
                END
            } else {
                u32::try_from(start + n + 1).unwrap()
            });
        }
        u32::try_from(start).unwrap()
    };
    let mut mini_table = Vec::new();
    let mut mini_stream = Vec::new();
    let mut mini_starts = Vec::new();
    for (_, data) in streams {
        if small(data) {
            let count = data.len().div_ceil(64).max(1);
            mini_starts.push(chain_of(&mut mini_table, count));
            let mut data = data.clone();
            data.resize(count * 64, 0);
            mini_stream.extend(data);
        } else {
            mini_starts.push(END);
        }
    }
    let mut mini_bytes: Vec<u8> = mini_table.iter().flat_map(|id| id.to_le_bytes()).collect();
    mini_bytes.resize(mini_bytes.len().div_ceil(512) * 512, 0xFF);
    let mini_size = mini_stream.len();
    mini_stream.resize(mini_size.div_ceil(512) * 512, 0);
    let padded: Vec<Vec<u8>> = streams
        .iter()
        .map(|(_, data)| {
            if small(data) {
                return Vec::new();
            }
            let mut data = data.clone();
            data.resize(data.len().max(4096).div_ceil(512) * 512, 0);
            data
        })
        .collect();
    let mut storages: Vec<&str> = Vec::new();
    for (path, _) in streams {
        if let Some((storage, _)) = path.rsplit_once('/') {
            assert!(!storage.contains('/'), "one level of storages");
            if !storages.contains(&storage) {
                storages.push(storage);
            }
        }
    }
    let entries = 1 + storages.len() + streams.len();
    let dir_sectors = entries.div_ceil(4);
    let data_sectors: usize = padded.iter().map(|data| data.len() / 512).sum::<usize>()
        + (mini_bytes.len() + mini_stream.len()) / 512;
    let mut fat_sectors = 1;
    while fat_sectors * 128 < fat_sectors + dir_sectors + data_sectors {
        fat_sectors += 1;
    }
    assert!(
        fat_sectors <= 109,
        "the header lists the whole sector table"
    );
    let mut fat = vec![0xFFFF_FFFDu32; fat_sectors];
    let dir_start = chain_of(&mut fat, dir_sectors);
    let (mini_table_start, mini_start) = if mini_size == 0 {
        (END, END)
    } else {
        (
            chain_of(&mut fat, mini_bytes.len() / 512),
            chain_of(&mut fat, mini_stream.len() / 512),
        )
    };
    let starts: Vec<u32> = padded
        .iter()
        .zip(&mini_starts)
        .map(|(data, mini)| {
            if data.is_empty() {
                *mini
            } else {
                chain_of(&mut fat, data.len() / 512)
            }
        })
        .collect();
    fat.resize(fat_sectors * 128, NONE);
    // Each entry's parent: the root is entry 0, and storage `n` is entry `n + 1`.
    let parent_of = |path: &str| {
        path.rsplit_once('/').map_or(0, |(storage, _)| {
            1 + storages.iter().position(|s| *s == storage).unwrap()
        })
    };
    let parents: Vec<usize> = storages
        .iter()
        .map(|_| 0)
        .chain(streams.iter().map(|(path, _)| parent_of(path)))
        .collect();
    let next_of = |at: usize| {
        (at + 1..parents.len())
            .find(|&later| parents[later] == parents[at])
            .map_or(NONE, |later| u32::try_from(later + 1).unwrap())
    };
    let child_of = |parent: usize| {
        parents
            .iter()
            .position(|&p| p == parent)
            .map_or(NONE, |at| u32::try_from(at + 1).unwrap())
    };
    let entry = |name: &str, kind: u8, start: u32, size: usize, right: u32, child: u32| {
        let mut out = vec![0u8; 128];
        let units: Vec<u16> = name.encode_utf16().chain([0]).collect();
        for (at, unit) in units.iter().enumerate() {
            out[at * 2..at * 2 + 2].copy_from_slice(&unit.to_le_bytes());
        }
        out[64..66].copy_from_slice(&u16::try_from(units.len() * 2).unwrap().to_le_bytes());
        out[66] = kind;
        out[68..72].fill(0xFF);
        out[72..76].copy_from_slice(&right.to_le_bytes());
        out[76..80].copy_from_slice(&child.to_le_bytes());
        out[116..120].copy_from_slice(&start.to_le_bytes());
        out[120..124].copy_from_slice(&u32::try_from(size).unwrap().to_le_bytes());
        out
    };
    let mut directory = entry("Root Entry", 5, mini_start, mini_size, NONE, child_of(0));
    for (at, storage) in storages.iter().enumerate() {
        directory.extend(entry(storage, 1, 0, 0, next_of(at), child_of(at + 1)));
    }
    for (at, ((path, data), start)) in streams.iter().zip(&starts).enumerate() {
        let name = path.rsplit_once('/').map_or(*path, |(_, name)| name);
        let size = if small(data) {
            data.len()
        } else {
            data.len().max(4096)
        };
        let at = storages.len() + at;
        directory.extend(entry(name, 2, *start, size, next_of(at), NONE));
    }
    directory.resize(dir_sectors * 512, 0);
    let mut out = vec![0u8; 512];
    out[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    let fields: [(usize, u32); 7] = [
        (44, u32::try_from(fat_sectors).unwrap()),
        (48, dir_start),
        (56, 4096),
        (60, mini_table_start),
        (64, u32::try_from(mini_bytes.len() / 512).unwrap()),
        (68, END),
        (72, 0),
    ];
    for (at, value) in fields {
        out[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    out[24..26].copy_from_slice(&0x3Eu16.to_le_bytes());
    out[26..28].copy_from_slice(&3u16.to_le_bytes());
    out[28..30].copy_from_slice(&0xFFFEu16.to_le_bytes());
    out[30..32].copy_from_slice(&9u16.to_le_bytes());
    out[32..34].copy_from_slice(&6u16.to_le_bytes());
    out[76..].fill(0xFF);
    for n in 0..fat_sectors {
        let id = u32::try_from(n).unwrap();
        out[76 + n * 4..80 + n * 4].copy_from_slice(&id.to_le_bytes());
    }
    out.extend(fat.iter().flat_map(|id| id.to_le_bytes()));
    out.extend(directory);
    out.extend(mini_bytes);
    out.extend(mini_stream);
    for data in padded {
        out.extend(data);
    }
    out
}

/// One BIFF8 record: its type, its length and `body`.
fn biff(kind: u16, body: &[u8]) -> Vec<u8> {
    let mut out = kind.to_le_bytes().to_vec();
    out.extend_from_slice(&u16::try_from(body.len()).unwrap().to_le_bytes());
    out.extend_from_slice(body);
    out
}

/// A BIFF8 string with a two-byte count, in two-byte characters.
fn biff_text(text: &str) -> Vec<u8> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut out = u16::try_from(units.len()).unwrap().to_le_bytes().to_vec();
    out.push(1);
    for unit in units {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

/// An xls with the sheets `Shop` and `Lists`, hidden and empty. The cell styles are 0 plain,
/// 1 a date, 2 the custom date format `dd/mm/yyyy`, 3 a clock time and 4 elapsed time.
fn xls() -> Vec<u8> {
    xls_of(&[], &[])
}

/// The workbook stream of [`xls`] with the records `more_globals` after its shared strings, and
/// `more_shop` at the end of `Shop`.
fn xls_stream(more_globals: &[u8], more_shop: &[u8]) -> Vec<u8> {
    let bof = |kind: u16| {
        biff(
            0x0809,
            &[&0x0600u16.to_le_bytes()[..], &kind.to_le_bytes(), &[0; 12]].concat(),
        )
    };
    let mut globals = bof(0x0005);
    globals.extend(biff(
        0x041E,
        &[&164u16.to_le_bytes()[..], &biff_text("dd/mm/yyyy")].concat(),
    ));
    for format in [0u16, 14, 164, 22, 46] {
        globals.extend(biff(
            0x00E0,
            &[&[0u8, 0][..], &format.to_le_bytes(), &[0; 16]].concat(),
        ));
    }
    // `Pastries` starts in one-byte characters and goes on in the `CONTINUE` record in
    // two-byte ones, and `Crème` is wholly inside it.
    let mut sst = [3u32.to_le_bytes(), 3u32.to_le_bytes()].concat();
    sst.extend([6u8, 0, 0]);
    sst.extend(b"Coffee");
    sst.extend([8u8, 0, 0]);
    sst.extend(b"Past");
    globals.extend(biff(0x00FC, &sst));
    let mut more = vec![1u8];
    for unit in "ries".encode_utf16() {
        more.extend(unit.to_le_bytes());
    }
    more.extend(biff_text("Crème"));
    globals.extend(biff(0x003C, &more));
    globals.extend_from_slice(more_globals);
    let rk_int = |n: i32| ((n << 2) | 2).to_le_bytes();
    let cell = |kind: u16, row: u16, column: u16, style: u16, value: &[u8]| {
        biff(
            kind,
            &[
                &row.to_le_bytes()[..],
                &column.to_le_bytes(),
                &style.to_le_bytes(),
                value,
            ]
            .concat(),
        )
    };
    let mut shop = bof(0x0010);
    // The third row is hidden.
    let mut hidden = 2u16.to_le_bytes().to_vec();
    hidden.extend([0; 10]);
    hidden.extend([0x20, 0x01, 0x0F, 0x00]);
    shop.extend(biff(0x0208, &hidden));
    shop.extend(cell(0x00FD, 0, 0, 0, &0u32.to_le_bytes()));
    shop.extend(cell(0x00FD, 0, 1, 0, &1u32.to_le_bytes()));
    shop.extend(cell(0x00FD, 0, 2, 0, &2u32.to_le_bytes()));
    shop.extend(cell(0x0205, 0, 3, 0, &[1, 0]));
    shop.extend(cell(0x0205, 0, 4, 0, &[0x07, 1]));
    shop.extend(cell(0x0203, 1, 0, 0, &2.5f64.to_le_bytes()));
    shop.extend(cell(0x027E, 1, 1, 0, &rk_int(42)));
    let mut several = [1u16.to_le_bytes(), 2u16.to_le_bytes()].concat();
    several.extend(1u16.to_le_bytes());
    several.extend(rk_int(45_000));
    several.extend(0u16.to_le_bytes());
    several.extend(rk_int(7));
    several.extend(3u16.to_le_bytes());
    shop.extend(biff(0x00BD, &several));
    shop.extend(cell(
        0x0006,
        1,
        4,
        0,
        &[&10f64.to_le_bytes()[..], &[0; 8]].concat(),
    ));
    shop.extend(cell(
        0x0006,
        1,
        5,
        0,
        &[&[0u8, 0, 0, 0, 0, 0, 0xFF, 0xFF][..], &[0; 8]].concat(),
    ));
    shop.extend(biff(0x0207, &biff_text("total")));
    shop.extend(cell(0x0203, 2, 0, 3, &45_000.5f64.to_le_bytes()));
    shop.extend(cell(0x0203, 2, 1, 4, &1.5f64.to_le_bytes()));
    shop.extend(cell(0x0204, 2, 2, 2, &biff_text("Tea & cake")));
    // `A2:B2` is merged.
    shop.extend(biff(
        0x00E5,
        &[1u16, 1, 1, 0, 1].map(u16::to_le_bytes).concat(),
    ));
    shop.extend_from_slice(more_shop);
    shop.extend(biff(0x000A, &[]));
    let lists = [bof(0x0010), biff(0x000A, &[])].concat();
    let listed = |at: usize, state: u8, name: &str| {
        let at = u32::try_from(at).unwrap();
        let length = u8::try_from(name.len()).unwrap();
        biff(
            0x0085,
            &[
                &at.to_le_bytes()[..],
                &[state, 0, length, 0],
                name.as_bytes(),
            ]
            .concat(),
        )
    };
    let start = globals.len() + listed(0, 0, "Shop").len() + listed(0, 1, "Lists").len() + 4;
    globals.extend(listed(start, 0, "Shop"));
    globals.extend(listed(start + shop.len(), 1, "Lists"));
    globals.extend(biff(0x000A, &[]));
    globals.extend(shop);
    globals.extend(lists);
    globals
}

/// An xls of [`xls_stream`] with `more_globals` and `more_shop`.
fn xls_of(more_globals: &[u8], more_shop: &[u8]) -> Vec<u8> {
    compound(&[("Workbook", xls_stream(more_globals, more_shop))])
}

/// An ods of the sheets `Shop` and `Lists`, hidden, with the cells of `content.xml` as
/// LibreOffice writes them, a million empty rows at the end included.
fn ods() -> Vec<u8> {
    let content = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:calcext="urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0">
<office:automatic-styles><style:style style:name="ta1" style:family="table"><style:table-properties table:display="true"/></style:style><style:style style:name="ta2" style:family="table"><style:table-properties table:display="false"/></style:style></office:automatic-styles>
<office:body><office:spreadsheet>
<table:table table:name="Shop" table:style-name="ta1"><table:table-column table:number-columns-repeated="3"/>
<table:table-row><table:table-cell office:value-type="string" calcext:value-type="string"><text:p>Tea &amp; cake</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="42"><text:p>42</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="2.5"/><table:table-cell office:value-type="boolean" office:boolean-value="true"/><table:table-cell table:formula="of:=1/0" office:value-type="string" office:string-value="" calcext:value-type="error"><text:p>#DIV/0!</text:p></table:table-cell></table:table-row>
<table:table-row table:number-rows-repeated="2"><table:table-cell/></table:table-row>
<table:table-row table:visibility="collapse"><table:table-cell table:number-columns-spanned="2" table:number-rows-spanned="2" office:value-type="date" office:date-value="2024-01-15"/><table:table-cell office:value-type="date" office:date-value="2024-01-15T18:00:00"/><table:table-cell office:value-type="time" office:time-value="PT12H30M00S"/><table:table-cell office:value-type="time" office:time-value="PT36H00M00S"/></table:table-row>
<table:table-row table:number-rows-repeated="2"><table:table-cell table:number-columns-repeated="2" office:value-type="string"><text:p>a</text:p><text:p>b<text:s text:c="2"/>c</text:p></table:table-cell><table:table-cell table:number-columns-repeated="1000"/><table:table-cell office:value-type="percentage" office:value="0.25"/></table:table-row>
<table:table-row table:number-rows-repeated="1048570"><table:table-cell table:number-columns-repeated="1024"/></table:table-row>
</table:table>
<table:table table:name="Lists" table:style-name="ta2"><table:table-row><table:table-cell office:value-type="string"><text:p>x</text:p></table:table-cell></table:table-row></table:table>
</office:spreadsheet></office:body></office:document-content>"#;
    zip(&[
        (
            "mimetype",
            b"application/vnd.oasis.opendocument.spreadsheet".to_vec(),
        ),
        ("META-INF/manifest.xml", b"<manifest:manifest/>".to_vec()),
        ("content.xml", content.as_bytes().to_vec()),
    ])
}

/// Each sheet's name, visibility, rows and columns, as `readerSheets` gives them.
fn listed(read: &Read) -> Vec<(String, String, u64, u64)> {
    entries(&read.call("readerSheets", vec![]))
        .into_iter()
        .map(|sheet| {
            let (
                Value::String(name),
                Value::Case(visibility),
                Value::Uint(rows),
                Value::Uint(columns),
            ) = (
                field(sheet, "name"),
                field(sheet, "visibility"),
                field(sheet, "rows"),
                field(sheet, "columns"),
            )
            else {
                panic!("{sheet:?} is not a sheet's shape");
            };
            (name.clone(), visibility.clone(), *rows, *columns)
        })
        .collect()
}

#[test]
fn xlsm_xls_and_ods_are_read_whole() {
    let boolean = shape(vec![("boolean", Value::Bool(true))]);
    let error = shape(vec![("error", Value::Case("DivZero".to_owned()))]);
    let hours = |h: i64| {
        shape(vec![(
            "duration",
            core("Core\\Time\\Duration", &[("nanos", h * 3_600_000_000_000)]),
        )])
    };
    let clock = |hour| {
        shape(vec![
            ("day", date(2023, 3, 15)),
            ("clock", time(hour, 0, 0)),
        ])
    };

    // An xlsm is an xlsx with a VBA part, and reads as one.
    let vba = compound(&[(
        "PROJECT",
        b"ID=\"{00000000-0000-0000-0000-000000000000}\"".to_vec(),
    )]);
    let xlsm = package(
        &[sheet(
            "Shop",
            row(1, &[("s", 0, "<v>0</v>"), ("", 0, "<v>3</v>")]),
        )],
        &["Coffee"],
        &[("xl/vbaProject.bin", vba)],
    );
    let read = Read::open(xlsm);
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(1, vec![(1, text("Coffee")), (2, integer(3))])]
    );
    block_on(read.request.end()).expect("the request ends");

    // An xls: shared strings across a `CONTINUE` record, every cell record, a formula's number
    // and text results, the cell styles' formats and a hidden row.
    let read = Read::open(xls());
    let rows = read.all(&options("Shop"), 2);
    assert_eq!(
        rows,
        vec![
            (
                1,
                vec![
                    (1, text("Coffee")),
                    (2, text("Pastries")),
                    (3, text("Crème")),
                    (4, boolean.clone()),
                    (5, error.clone()),
                ]
            ),
            (
                2,
                vec![
                    (1, number(2.5)),
                    (2, integer(42)),
                    (3, shape(vec![("date", date(2023, 3, 15))])),
                    (4, integer(7)),
                    (5, integer(10)),
                    (6, text("total")),
                ]
            ),
            (
                3,
                vec![(1, clock(12)), (2, hours(36)), (3, text("Tea & cake"))]
            ),
        ]
    );
    let shown = read.all(
        &Options {
            skip_hidden: true,
            ..options("Shop")
        },
        10,
    );
    assert_eq!(shown.len(), 2);
    assert_eq!(
        listed(&read),
        vec![
            ("Shop".to_owned(), "Visible".to_owned(), 3, 6),
            ("Lists".to_owned(), "Hidden".to_owned(), 0, 0),
        ]
    );
    block_on(read.request.end()).expect("the request ends");

    // An xls from Excel 95 or earlier names what it is.
    let old = compound(&[("Book", biff(0x0809, &[0; 16]))]);
    let host = Host::new(2, |_| Ok(())).expect("the host starts");
    let extension = spreadsheet(&host);
    let request = host.request(Arc::new(Meter::new(CPU, None)));
    let refused =
        block_on(request.call_values(&extension, "readerOpen", vec![Value::Bytes(old), shipped()]))
            .expect_err("an Excel 95 file is not read");
    assert!(refused.to_string().contains("Excel 95"), "{refused}");
    block_on(request.end()).expect("the request ends");

    // An ods: every value type, repeated rows and cells, a hidden row and a hidden sheet.
    let read = Read::open(ods());
    let both = vec![
        (1, text("a\nb  c")),
        (2, text("a\nb  c")),
        (1003, number(0.25)),
    ];
    assert_eq!(
        read.all(&options("Shop"), 2),
        vec![
            (
                1,
                vec![
                    (1, text("Tea & cake")),
                    (2, integer(42)),
                    (3, number(2.5)),
                    (4, boolean),
                    (5, error),
                ]
            ),
            (
                4,
                vec![
                    (1, shape(vec![("date", date(2024, 1, 15))])),
                    (
                        2,
                        shape(vec![("day", date(2024, 1, 15)), ("clock", time(18, 0, 0))])
                    ),
                    (3, shape(vec![("time", time(12, 30, 0))])),
                    (4, hours(36)),
                ]
            ),
            (5, both.clone()),
            (6, both),
        ]
    );
    let shown = read.all(
        &Options {
            skip_hidden: true,
            ..options("Shop")
        },
        10,
    );
    assert_eq!(shown.len(), 3);
    assert_eq!(
        listed(&read),
        vec![
            ("Shop".to_owned(), "Visible".to_owned(), 6, 1003),
            ("Lists".to_owned(), "Hidden".to_owned(), 1, 1),
        ]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// `data` compressed as MS-OVBA 2.4.1 compresses a VBA project's `dir` stream: each chunk of
/// 4,096 bytes is literal bytes and copies of the longest earlier match in the chunk.
fn ovba(data: &[u8]) -> Vec<u8> {
    let mut out = vec![1u8];
    for chunk in data.chunks(4096) {
        let mut body = Vec::new();
        let mut at = 0;
        while at < chunk.len() {
            let flags = body.len();
            body.push(0u8);
            for bit in 0..8 {
                if at >= chunk.len() {
                    break;
                }
                let bits = if at == 0 {
                    4
                } else {
                    (usize::BITS - (at - 1).leading_zeros()).clamp(4, 12)
                };
                let longest = (0xFFFFusize >> bits) + 3;
                let farthest = 1usize << (16 - bits);
                let mut best = (0, 0);
                for offset in 1..=at.min(farthest) {
                    let mut length = 0;
                    while length < longest
                        && at + length < chunk.len()
                        && chunk[at + length - offset] == chunk[at + length]
                    {
                        length += 1;
                    }
                    if length > best.1 {
                        best = (offset, length);
                    }
                }
                if best.1 >= 3 {
                    let token = ((best.0 - 1) << (16 - bits)) | (best.1 - 3);
                    body.extend(u16::try_from(token).unwrap().to_le_bytes());
                    body[flags] |= 1 << bit;
                    at += best.1;
                } else {
                    body.push(chunk[at]);
                    at += 1;
                }
            }
        }
        assert!(body.len() <= 4096, "the chunk compresses");
        let header = 0xB000 | u16::try_from(body.len() - 1).unwrap();
        out.extend(header.to_le_bytes());
        out.extend(body);
    }
    out
}

/// One record of a VBA project's `dir` stream: its type, its length and `body`.
fn dir_record(kind: u16, body: &[u8]) -> Vec<u8> {
    let mut out = kind.to_le_bytes().to_vec();
    out.extend(u32::try_from(body.len()).unwrap().to_le_bytes());
    out.extend(body);
    out
}

/// A VBA project whose `dir` stream lists `modules`, each its single-byte name and its UTF-16
/// name. Each module's own stream is bytes that are not VBA, so reading one would fail.
fn vba_project(modules: &[(&[u8], &str)]) -> Vec<u8> {
    let mut dir = [
        dir_record(0x0001, &3u32.to_le_bytes()),
        // The version record's length field is 4, and six bytes follow it.
        [
            &0x0009u16.to_le_bytes()[..],
            &4u32.to_le_bytes(),
            &[0x5E, 0, 0, 0, 3, 0],
        ]
        .concat(),
        dir_record(0x0003, &1252u16.to_le_bytes()),
        dir_record(0x0004, b"VBAProject"),
        dir_record(0x000F, &u16::try_from(modules.len()).unwrap().to_le_bytes()),
        dir_record(0x0013, &0xFFFFu16.to_le_bytes()),
    ]
    .concat();
    let mut streams = vec![(
        "PROJECT".to_owned(),
        b"ID=\"{00000000-0000-0000-0000-000000000000}\"".to_vec(),
    )];
    for (name, unicode) in modules {
        let wide: Vec<u8> = unicode.encode_utf16().flat_map(u16::to_le_bytes).collect();
        dir.extend(dir_record(0x0019, name));
        dir.extend(dir_record(0x0047, &wide));
        dir.extend(dir_record(0x001A, name));
        dir.extend(dir_record(0x0032, &wide));
        dir.extend(dir_record(0x0031, &0u32.to_le_bytes()));
        dir.extend(dir_record(0x0021, &[]));
        dir.extend(dir_record(0x002B, &[]));
        streams.push((format!("VBA/{unicode}"), b"MsgBox \"never run\"".to_vec()));
    }
    dir.extend(dir_record(0x0010, &[]));
    streams.push(("VBA/dir".to_owned(), ovba(&dir)));
    let streams: Vec<(&str, Vec<u8>)> = streams
        .iter()
        .map(|(path, data)| (path.as_str(), data.clone()))
        .collect();
    compound_with(&streams, true)
}

#[test]
fn xlsm_macros_are_listed_and_never_run() {
    let shop = || sheet("Shop", row(1, &[("s", 0, "<v>0</v>"), ("", 0, "<v>3</v>")]));
    // The `dir` stream and every module are in the mini stream, as Excel keeps them.
    let vba = vba_project(&[
        (b"ThisWorkbook", "ThisWorkbook"),
        (b"Module1", "Module1"),
        (b"Module2", "Module2"),
        (b"Mod\xFCl3", "Modül3"),
    ]);
    let read = Read::open(package(
        &[shop()],
        &["Coffee"],
        &[("xl/vbaProject.bin", vba)],
    ));
    assert_eq!(
        read.call("readerMacros", vec![]),
        strings(&["ThisWorkbook", "Module1", "Module2", "Modül3"])
    );
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(1, vec![(1, text("Coffee")), (2, integer(3))])]
    );
    block_on(read.request.end()).expect("the request ends");

    // A workbook with no VBA project has no macros.
    let read = Read::open(xlsx(&[shop()], &["Coffee"]));
    assert_eq!(read.call("readerMacros", vec![]), strings(&[]));
    block_on(read.request.end()).expect("the request ends");

    // A `dir` stream that is not compressed as MS-OVBA throws, naming the VBA project.
    let broken = compound_with(&[("VBA/dir", b"\x00 not compressed".to_vec())], true);
    let read = Read::open(package(
        &[shop()],
        &["Coffee"],
        &[("xl/vbaProject.bin", broken)],
    ));
    let refused = read.failure("readerMacros", vec![]);
    assert!(refused.contains("VBA project"), "{refused}");
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn the_header_names_every_key_and_a_missing_cell_is_null() {
    // The header has an empty cell in B and nothing in D, so B and D are named by their letters.
    let data = [
        row(1, &[("inlineStr", 0, "<is><t>Item</t></is>")]),
        r#"<row r="2"><c r="A2" t="inlineStr"><is><t>Name</t></is></c><c r="B2"/><c r="C2" t="inlineStr"><is><t>Price</t></is></c><c r="E2" t="inlineStr"><is><t>Notes</t></is></c></row>"#.to_owned(),
        r#"<row r="3"><c r="A3" t="inlineStr"><is><t>Tea</t></is></c><c r="F3"><v>9</v></c></row>"#.to_owned(),
    ]
    .concat();
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    let header = Options {
        header_row: Some(2),
        ..options("Shop")
    };
    assert_eq!(
        read.call("readerHeader", vec![header.value()]),
        strings(&["Name", "B", "Price", "D", "Notes"])
    );
    // The row gives only the cells it has. The Novis half gives every header key, with `null`
    // for a key whose cell is missing, and names column F by its letter.
    assert_eq!(
        read.all(&header, 10),
        vec![(3, vec![(1, text("Tea")), (6, integer(9))])]
    );
    // With no header row given, the header is the first row with a value in it.
    assert_eq!(
        read.call("readerHeader", vec![options("Shop").value()]),
        strings(&["Item"])
    );
    block_on(read.request.end()).expect("the request ends");
}

fn string(text: &str) -> Value {
    Value::String(text.to_owned())
}

/// A relationships part of `(id, type, target, external)` entries.
fn rels(entries: &[(&str, &str, &str, bool)]) -> Vec<u8> {
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mut out = String::from(
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    for (id, kind, target, external) in entries {
        let mode = if *external {
            r#" TargetMode="External""#
        } else {
            ""
        };
        out.push_str(&format!(
            r#"<Relationship Id="{id}" Type="{rel}/{kind}" Target="{target}"{mode}/>"#
        ));
    }
    out.push_str("</Relationships>");
    out.into_bytes()
}

/// One picture of a drawing part: its anchor element, the `(column, row)` it starts at, and its
/// blip's attributes.
type Anchor<'a> = (&'a str, Option<(u32, u32)>, &'a str);

/// A drawing part with one anchor per [`Anchor`]; an `absoluteAnchor` has no `from`.
fn drawing(anchors: &[Anchor<'_>]) -> Vec<u8> {
    let mut out = String::from(
        r#"<?xml version="1.0"?><xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
    );
    for (anchor, from, blip) in anchors {
        out.push_str(&format!("<xdr:{anchor}>"));
        if let Some((column, row)) = from {
            out.push_str(&format!(
                "<xdr:from><xdr:col>{column}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{row}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>"
            ));
        }
        out.push_str(&format!(
            r#"<xdr:pic><xdr:blipFill><a:blip {blip}/></xdr:blipFill></xdr:pic><xdr:clientData/></xdr:{anchor}>"#
        ));
    }
    out.push_str("</xdr:wsDr>");
    out.into_bytes()
}

/// The bytes of a PNG file's signature and the start of its header: what an image part holds.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR";

#[test]
fn the_extras_read_on_request() {
    let shop = Sheet {
        tail: r#"<hyperlinks><hyperlink ref="A1" r:id="rIdL" display="Shop site" tooltip="Open the shop"/><hyperlink ref="B1:B2" location="'Blog'!A1"/></hyperlinks><drawing r:id="rIdD"/>"#.to_owned(),
        ..sheet("Shop", row(1, &[("s", 0, "<v>0</v>"), ("", 0, "<v>3</v>")]))
    };
    let blog = sheet("Blog", row(1, &[("", 0, "<v>1</v>")]));
    let comments = r#"<?xml version="1.0"?><comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><authors><author>Ann</author><author>Bo &amp; Co</author></authors><commentList><comment ref="A1" authorId="1"><text><r><t>Bo:</t></r><r><t xml:space="preserve"> check the price</t></r></text></comment><comment ref="B2" authorId="0"><text><t>Plain</t></text></comment></commentList></comments>"#;
    let table = r#"<?xml version="1.0"?><table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="Table1" displayName="Prices" ref="A1:B3"><autoFilter ref="A1:B3"/></table>"#;
    let core = r#"<?xml version="1.0"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>Prices</dc:title><dc:subject>Coffee &amp; tea</dc:subject><dc:creator>Shop</dc:creator><cp:keywords>prices, shop</cp:keywords><dcterms:created xsi:type="dcterms:W3CDTF">2024-03-05T15:30:09+01:00</dcterms:created></cp:coreProperties>"#;
    let app = r#"<?xml version="1.0"?><Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>Microsoft Excel</Application><Company>Example</Company></Properties>"#;
    let names = r#"<definedNames><definedName name="Prices">Shop!$A$1:$B$3</definedName><definedName name="_xlnm.Print_Area" localSheetId="1">Blog!$A$1:$C$9</definedName></definedNames>"#;
    let read = Read::open(package_with(
        &[shop, blog],
        &["Coffee"],
        &[
            (
                "xl/worksheets/_rels/sheet1.xml.rels",
                rels(&[
                    ("rIdL", "hyperlink", "https://example.com/shop", true),
                    ("rIdC", "comments", "../comments1.xml", false),
                    ("rIdT", "table", "../tables/table1.xml", false),
                    ("rIdD", "drawing", "../drawings/drawing1.xml", false),
                ]),
            ),
            ("xl/comments1.xml", comments.as_bytes().to_vec()),
            ("xl/tables/table1.xml", table.as_bytes().to_vec()),
            (
                "xl/drawings/drawing1.xml",
                drawing(&[
                    ("twoCellAnchor", Some((2, 4)), r#"r:embed="rIdP""#),
                    ("absoluteAnchor", None, r#"r:embed="rIdP""#),
                ]),
            ),
            (
                "xl/drawings/_rels/drawing1.xml.rels",
                rels(&[("rIdP", "image", "../media/image1.png", false)]),
            ),
            ("xl/media/image1.png", PNG.to_vec()),
            ("docProps/core.xml", core.as_bytes().to_vec()),
            ("docProps/app.xml", app.as_bytes().to_vec()),
        ],
        names,
    ));

    let links = read.call("readerLinks", vec![string("Shop")]);
    let links = entries(&links);
    assert_eq!(links.len(), 2);
    assert_eq!(field(links[0], "anchor"), &string("A1"));
    assert_eq!(
        field(links[0], "target"),
        &string("https://example.com/shop")
    );
    assert_eq!(field(links[0], "text"), &string("Shop site"));
    assert_eq!(field(links[0], "tooltip"), &string("Open the shop"));
    assert_eq!(field(links[0], "external"), &Value::Bool(true));
    // A link to a place in the workbook is its location, and is not external.
    assert_eq!(field(links[1], "anchor"), &string("B1:B2"));
    assert_eq!(field(links[1], "target"), &string("'Blog'!A1"));
    assert_eq!(field(links[1], "text"), &Value::Null);
    assert_eq!(field(links[1], "external"), &Value::Bool(false));

    // A note's text is every run of it, and its author is named by the authors list.
    let notes = read.call("readerNotes", vec![string("Shop")]);
    let notes = entries(&notes);
    assert_eq!(notes.len(), 2);
    assert_eq!(field(notes[0], "noted"), &string("A1"));
    assert_eq!(field(notes[0], "note"), &string("Bo: check the price"));
    assert_eq!(field(notes[0], "author"), &string("Bo & Co"));
    assert_eq!(field(notes[1], "noted"), &string("B2"));
    assert_eq!(field(notes[1], "author"), &string("Ann"));

    let names = read.call("readerNames", vec![]);
    let names = entries(&names);
    assert_eq!(names.len(), 2);
    assert_eq!(field(names[0], "name"), &string("Prices"));
    assert_eq!(field(names[0], "reference"), &string("Shop!$A$1:$B$3"));
    assert_eq!(field(names[0], "sheet"), &Value::Null);
    assert_eq!(field(names[1], "name"), &string("_xlnm.Print_Area"));
    assert_eq!(field(names[1], "sheet"), &string("Blog"));

    let tables = read.call("readerTables", vec![string("Shop")]);
    let tables = entries(&tables);
    assert_eq!(tables.len(), 1);
    assert_eq!(field(tables[0], "table"), &string("A1:B3"));
    assert_eq!(field(tables[0], "name"), &string("Prices"));
    assert_eq!(field(tables[0], "sheet"), &string("Shop"));

    // The picture is at the cell its anchor starts in, C5, and one anchored to no cell is not
    // listed.
    let images = read.call("readerImages", vec![string("Shop")]);
    let images = entries(&images);
    assert_eq!(images.len(), 1);
    assert_eq!(field(images[0], "at"), &string("C5"));
    assert_eq!(field(images[0], "image"), &Value::Bytes(PNG.to_vec()));
    assert_eq!(field(images[0], "format"), &string("png"));
    assert_eq!(field(images[0], "link"), &Value::Null);

    // The creation time is in UTC.
    let properties = read.call("readerProperties", vec![]);
    assert_eq!(field(&properties, "title"), &string("Prices"));
    assert_eq!(field(&properties, "subject"), &string("Coffee & tea"));
    assert_eq!(field(&properties, "author"), &string("Shop"));
    assert_eq!(field(&properties, "company"), &string("Example"));
    assert_eq!(field(&properties, "keywords"), &string("prices, shop"));
    let created = field(&properties, "created");
    assert_eq!(field(created, "day"), &date(2024, 3, 5));
    assert_eq!(field(created, "clock"), &time(14, 30, 9));

    // A sheet with none of them gives empty lists, and a sheet the workbook lacks throws.
    for method in ["readerLinks", "readerNotes", "readerTables", "readerImages"] {
        assert_eq!(
            read.call(method, vec![string("Blog")]),
            strings(&[]),
            "{method}"
        );
    }
    let missing = read.failure("readerLinks", vec![string("Prices")]);
    assert!(missing.contains("no sheet named `Prices`"), "{missing}");
    block_on(read.request.end()).expect("the request ends");

    // A workbook with no properties part gives `null` for each.
    let read = Read::open(xlsx(&[sheet("Shop", String::new())], &[]));
    let properties = read.call("readerProperties", vec![]);
    assert_eq!(field(&properties, "title"), &Value::Null);
    assert_eq!(field(&properties, "created"), &Value::Null);
    assert_eq!(read.call("readerNames", vec![]), strings(&[]));
    block_on(read.request.end()).expect("the request ends");

    // An xls with none of them gives empty lists and no properties.
    let read = Read::open(xls());
    for method in ["readerLinks", "readerNotes", "readerTables", "readerImages"] {
        assert_eq!(
            read.call(method, vec![string("Shop")]),
            strings(&[]),
            "{method}"
        );
    }
    assert_eq!(read.call("readerNames", vec![]), strings(&[]));
    let properties = read.call("readerProperties", vec![]);
    assert_eq!(field(&properties, "title"), &Value::Null);
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn an_external_link_or_connection_reads_as_data_and_is_never_followed() {
    // Every target names a file that exists on this machine. Following one would put its bytes
    // in the result.
    let manifest = nvs_repo::path("Cargo.toml");
    let file = format!(
        "file:///{}",
        manifest.display().to_string().replace('\\', "/")
    );
    let file = file.as_str();
    let shop = Sheet {
        tail: r#"<hyperlinks><hyperlink ref="A1" r:id="rIdL"/></hyperlinks><drawing r:id="rIdD"/>"#
            .to_owned(),
        ..sheet(
            "Shop",
            r#"<row r="1"><c r="A1"><f>[1]Prices!A1</f><v>42</v></c></row>"#,
        )
    };
    let link = r#"<?xml version="1.0"?><externalLink xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><externalBook r:id="rId1"><sheetNames><sheetName val="Prices"/></sheetNames></externalBook></externalLink>"#;
    let connections = format!(
        r#"<?xml version="1.0"?><connections xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><connection id="1" name="Shop" type="4" refreshOnLoad="1"><webPr url="{file}"/></connection></connections>"#
    );
    let read = Read::open(package_with(
        &[shop],
        &[],
        &[
            (
                "xl/worksheets/_rels/sheet1.xml.rels",
                rels(&[
                    ("rIdL", "hyperlink", file, true),
                    ("rIdD", "drawing", "../drawings/drawing1.xml", false),
                ]),
            ),
            (
                "xl/drawings/drawing1.xml",
                drawing(&[("oneCellAnchor", Some((0, 0)), r#"r:link="rIdP""#)]),
            ),
            (
                "xl/drawings/_rels/drawing1.xml.rels",
                rels(&[("rIdP", "image", file, true)]),
            ),
            (
                "xl/externalLinks/externalLink1.xml",
                link.as_bytes().to_vec(),
            ),
            (
                "xl/externalLinks/_rels/externalLink1.xml.rels",
                rels(&[("rId1", "externalLinkPath", file, true)]),
            ),
            ("xl/connections.xml", connections.into_bytes()),
        ],
        r#"<definedNames><definedName name="Remote">[1]Prices!$A$1</definedName></definedNames>"#,
    ));

    // The hyperlink is its target's text.
    let links = read.call("readerLinks", vec![string("Shop")]);
    let links = entries(&links);
    assert_eq!(field(links[0], "target"), &string(file));
    assert_eq!(field(links[0], "external"), &Value::Bool(true));

    // The linked picture is its target's text, with no bytes.
    let images = read.call("readerImages", vec![string("Shop")]);
    let images = entries(&images);
    assert_eq!(images.len(), 1);
    assert_eq!(field(images[0], "at"), &string("A1"));
    assert_eq!(field(images[0], "image"), &Value::Bytes(Vec::new()));
    assert_eq!(field(images[0], "link"), &string(file));

    // A formula over another workbook reads as its stored result, and its text is data.
    let rows = read.all(
        &Options {
            formulas: true,
            ..options("Shop")
        },
        10,
    );
    assert_eq!(rows, vec![(1, vec![(1, integer(42))])]);
    let batch = read.batch(
        Options {
            formulas: true,
            ..options("Shop")
        }
        .value(),
        10,
    );
    let row = entries(field(&batch, "rows"))[0];
    assert_eq!(
        field(entries(field(row, "cells"))[0], "formula"),
        &string("[1]Prices!A1")
    );

    // A defined name over another workbook is its reference's text.
    let names = read.call("readerNames", vec![]);
    assert_eq!(
        field(entries(&names)[0], "reference"),
        &string("[1]Prices!$A$1")
    );
    block_on(read.request.end()).expect("the request ends");
}

/// An xlsb string that may be missing: [`wide`], or the count `0xFFFFFFFF` for none.
fn nullable(text: Option<&str>) -> Vec<u8> {
    text.map_or_else(|| u32::MAX.to_le_bytes().to_vec(), wide)
}

/// An xlsb `RfX`: the first and last row and the first and last column, each from 0.
fn rfx(rows: (u32, u32), columns: (u32, u32)) -> Vec<u8> {
    [rows.0, rows.1, columns.0, columns.1]
        .iter()
        .flat_map(|n| n.to_le_bytes())
        .collect()
}

/// A `BrtHLink` over `range` with a relationship id, a location, a tooltip and a display text.
fn binary_link(
    range: &[u8],
    rel: Option<&str>,
    location: &str,
    tooltip: &str,
    display: &str,
) -> Vec<u8> {
    let mut body = range.to_vec();
    body.extend(nullable(rel));
    for text in [location, tooltip, display] {
        body.extend(wide(text));
    }
    record(494, &body)
}

/// A `BrtName` of `name`, local to the sheet `sheet` or to the workbook, whose formula is
/// `tokens`.
fn binary_name(name: &str, sheet: Option<u32>, tokens: &[u8]) -> Vec<u8> {
    let mut body = vec![0; 5];
    body.extend(sheet.unwrap_or(u32::MAX).to_le_bytes());
    body.extend(wide(name));
    body.extend(u32::try_from(tokens.len()).unwrap().to_le_bytes());
    body.extend_from_slice(tokens);
    body.extend(0u32.to_le_bytes());
    body.extend(nullable(None));
    record(39, &body)
}

/// An xlsb `ptgArea3d` through the `XTI` `xti`, with every row and column absolute.
fn area3d(xti: u16, rows: (u32, u32), columns: (u16, u16)) -> Vec<u8> {
    let mut out = vec![0x3B];
    out.extend(xti.to_le_bytes());
    out.extend_from_slice(&area12(rows, columns)[1..]);
    out
}

/// The `SupBook` of this workbook, then one of another workbook when `other` is set, and the
/// `XTI`s `xti`: each a `SupBook` and a first and last sheet. The other workbook's sheets are
/// listed in `xl/externalLinks/externalLink1.bin`, which a test adds as a part.
fn binary_externals(other: bool, xti: &[(u32, i32, i32)]) -> Vec<u8> {
    let mut out = record(357, &[]);
    if other {
        out.extend(record(355, &nullable(Some("rId9"))));
    }
    let mut list = u32::try_from(xti.len()).unwrap().to_le_bytes().to_vec();
    for (linked, first, last) in xti {
        list.extend(linked.to_le_bytes());
        list.extend(first.to_le_bytes());
        list.extend(last.to_le_bytes());
    }
    out.extend(record(362, &list));
    out
}

#[test]
fn xlsb_links_notes_names_tables_and_images_are_read() {
    let tail = [
        binary_link(
            &rfx((0, 0), (0, 0)),
            Some("rIdL"),
            "",
            "Open the shop",
            "Shop site",
        ),
        binary_link(&rfx((0, 1), (1, 1)), None, "'Lists'!A1", "", ""),
    ]
    .concat();
    let mut globals = binary_externals(false, &[(0, 0, 0), (0, 1, 1)]);
    globals.extend(binary_name("Prices", None, &area3d(0, (0, 2), (0, 1))));
    globals.extend(binary_name(
        "_xlnm.Print_Area",
        Some(1),
        &area3d(1, (0, 8), (0, 2)),
    ));
    let mut comments = record(628, &[]);
    comments.extend(record(630, &[]));
    for author in ["Ann", "Bo & Co"] {
        comments.extend(record(632, &wide(author)));
    }
    comments.extend(record(631, &[]));
    comments.extend(record(633, &[]));
    for (author, row, column, text) in [(1u32, 0, 0, "Bo: check the price"), (0, 1, 1, "Plain")] {
        let mut begin = author.to_le_bytes().to_vec();
        begin.extend(rfx((row, row), (column, column)));
        begin.extend([0; 16]);
        comments.extend(record(635, &begin));
        comments.extend(record(637, &[&[0u8][..], &wide(text)].concat()));
        comments.extend(record(636, &[]));
    }
    comments.extend(record(634, &[]));
    comments.extend(record(629, &[]));
    let mut list = rfx((0, 2), (0, 1));
    list.extend([0; 48]);
    list.extend(nullable(Some("Table1")));
    list.extend(nullable(Some("Prices")));
    list.extend(nullable(None));
    let table = [record(343, &list), record(344, &[])].concat();
    let read = Read::open(xlsb_package(
        &binary_row(1, false),
        &tail,
        &[],
        &globals,
        &[
            (
                "xl/worksheets/_rels/sheet1.bin.rels",
                rels(&[
                    ("rIdL", "hyperlink", "https://example.com/shop", true),
                    ("rIdC", "comments", "../comments1.bin", false),
                    ("rIdT", "table", "../tables/table1.bin", false),
                    ("rIdD", "drawing", "../drawings/drawing1.xml", false),
                ]),
            ),
            ("xl/comments1.bin", comments),
            ("xl/tables/table1.bin", table),
            (
                "xl/drawings/drawing1.xml",
                drawing(&[("twoCellAnchor", Some((2, 4)), r#"r:embed="rIdP""#)]),
            ),
            (
                "xl/drawings/_rels/drawing1.xml.rels",
                rels(&[("rIdP", "image", "../media/image1.png", false)]),
            ),
            ("xl/media/image1.png", PNG.to_vec()),
        ],
    ));

    let links = read.call("readerLinks", vec![string("Shop")]);
    let links = entries(&links);
    assert_eq!(links.len(), 2);
    assert_eq!(field(links[0], "anchor"), &string("A1"));
    assert_eq!(
        field(links[0], "target"),
        &string("https://example.com/shop")
    );
    assert_eq!(field(links[0], "text"), &string("Shop site"));
    assert_eq!(field(links[0], "tooltip"), &string("Open the shop"));
    assert_eq!(field(links[0], "external"), &Value::Bool(true));
    // A link to a place in the workbook is its location, and an empty text is no text.
    assert_eq!(field(links[1], "anchor"), &string("B1:B2"));
    assert_eq!(field(links[1], "target"), &string("'Lists'!A1"));
    assert_eq!(field(links[1], "text"), &Value::Null);
    assert_eq!(field(links[1], "external"), &Value::Bool(false));

    let notes = read.call("readerNotes", vec![string("Shop")]);
    let notes = entries(&notes);
    assert_eq!(notes.len(), 2);
    assert_eq!(field(notes[0], "noted"), &string("A1"));
    assert_eq!(field(notes[0], "note"), &string("Bo: check the price"));
    assert_eq!(field(notes[0], "author"), &string("Bo & Co"));
    assert_eq!(field(notes[1], "noted"), &string("B2"));
    assert_eq!(field(notes[1], "author"), &string("Ann"));

    // A name's formula is decoded to the text an xlsx file writes.
    let names = read.call("readerNames", vec![]);
    let names = entries(&names);
    assert_eq!(names.len(), 2);
    assert_eq!(field(names[0], "name"), &string("Prices"));
    assert_eq!(field(names[0], "reference"), &string("Shop!$A$1:$B$3"));
    assert_eq!(field(names[0], "sheet"), &Value::Null);
    assert_eq!(field(names[1], "name"), &string("_xlnm.Print_Area"));
    assert_eq!(field(names[1], "reference"), &string("Lists!$A$1:$C$9"));
    assert_eq!(field(names[1], "sheet"), &string("Lists"));

    let tables = read.call("readerTables", vec![string("Shop")]);
    let tables = entries(&tables);
    assert_eq!(tables.len(), 1);
    assert_eq!(field(tables[0], "table"), &string("A1:B3"));
    assert_eq!(field(tables[0], "name"), &string("Prices"));
    assert_eq!(field(tables[0], "sheet"), &string("Shop"));

    // The drawing of an xlsb is XML, as an xlsx's is.
    let images = read.call("readerImages", vec![string("Shop")]);
    let images = entries(&images);
    assert_eq!(images.len(), 1);
    assert_eq!(field(images[0], "at"), &string("C5"));
    assert_eq!(field(images[0], "image"), &Value::Bytes(PNG.to_vec()));
    assert_eq!(field(images[0], "format"), &string("png"));

    for method in ["readerLinks", "readerNotes", "readerTables", "readerImages"] {
        assert_eq!(
            read.call(method, vec![string("Lists")]),
            strings(&[]),
            "{method}"
        );
    }
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn an_xlsb_external_link_reads_as_data() {
    // Every target names a file that exists on this machine. Following one would put its bytes
    // in the result.
    let manifest = nvs_repo::path("Cargo.toml");
    let file = format!(
        "file:///{}",
        manifest.display().to_string().replace('\\', "/")
    );
    let file = file.as_str();
    let tail = binary_link(&rfx((0, 0), (0, 0)), Some("rIdL"), "", "", "");
    let mut globals = binary_externals(true, &[(0, 0, 0), (1, 0, 0)]);
    let mut remote = vec![0x3A];
    remote.extend(1u16.to_le_bytes());
    remote.extend(0u32.to_le_bytes());
    remote.extend(0u16.to_le_bytes());
    globals.extend(binary_name("Remote", None, &remote));
    let read = Read::open(xlsb_package(
        &binary_row(1, false),
        &tail,
        &[],
        &globals,
        &[
            (
                "xl/worksheets/_rels/sheet1.bin.rels",
                rels(&[
                    ("rIdL", "hyperlink", file, true),
                    ("rIdD", "drawing", "../drawings/drawing1.xml", false),
                ]),
            ),
            (
                "xl/drawings/drawing1.xml",
                drawing(&[("oneCellAnchor", Some((0, 0)), r#"r:link="rIdP""#)]),
            ),
            (
                "xl/drawings/_rels/drawing1.xml.rels",
                rels(&[("rIdP", "image", file, true)]),
            ),
            (
                "xl/externalLinks/externalLink1.bin",
                record(359, &[&1u32.to_le_bytes()[..], &wide("Shop")].concat()),
            ),
        ],
    ));

    let links = read.call("readerLinks", vec![string("Shop")]);
    let links = entries(&links);
    assert_eq!(field(links[0], "target"), &string(file));
    assert_eq!(field(links[0], "external"), &Value::Bool(true));

    let images = read.call("readerImages", vec![string("Shop")]);
    let images = entries(&images);
    assert_eq!(images.len(), 1);
    assert_eq!(field(images[0], "image"), &Value::Bytes(Vec::new()));
    assert_eq!(field(images[0], "link"), &string(file));

    // A name over another workbook gives the workbook's number and the sheet name its external
    // link part lists, and nothing of that workbook is read.
    let names = read.call("readerNames", vec![]);
    let names = entries(&names);
    assert_eq!(names.len(), 1);
    assert_eq!(field(names[0], "name"), &string("Remote"));
    assert_eq!(field(names[0], "reference"), &string("[1]Shop!$A$1"));
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn an_xls_reference_into_another_workbook_reads_with_its_number() {
    // The `SUPBOOK`s of this workbook and of another one, whose path is followed by its sheet
    // `My Shop`, its name `Rate`, and the `XTI`s of this workbook's `Shop` and of `My Shop`.
    let mut globals = biff(0x01AE, &[2, 0, 0x01, 0x04]);
    let mut other = 1u16.to_le_bytes().to_vec();
    other.extend(biff_text("other.xls"));
    other.extend(biff_text("My Shop"));
    globals.extend(biff(0x01AE, &other));
    let mut name = vec![0; 6];
    name.extend([4, 0]);
    name.extend(b"Rate");
    globals.extend(biff(0x0023, &name));
    let xti = [2u16, 0, 0, 0, 1, 0, 0].map(u16::to_le_bytes).concat();
    globals.extend(biff(0x0017, &xti));
    // `G1` is `'[1]My Shop'!$A$1+[1]!Rate`.
    let tokens = [
        &[0x3A, 1, 0, 0, 0][..],
        &column_bits(0, false, false).to_le_bytes(),
        &[0x39, 1, 0, 1, 0, 0, 0],
        &[0x03],
    ]
    .concat();
    let read = Read::open(xls_of(&globals, &biff_formula(0, 6, 0.0, &tokens)));
    let formulas = formulas_of(&read, "Shop");
    assert_eq!(
        formulas[0].last(),
        Some(&string("'[1]My Shop'!$A$1+[1]!Rate"))
    );
    block_on(read.request.end()).expect("the request ends");
}

/// One OfficeArt record: its version and instance, its type, its length and `body`.
fn art(version: u16, instance: u16, kind: u16, body: &[u8]) -> Vec<u8> {
    let mut out = (version | instance << 4).to_le_bytes().to_vec();
    out.extend(kind.to_le_bytes());
    out.extend(u32::try_from(body.len()).unwrap().to_le_bytes());
    out.extend_from_slice(body);
    out
}

/// A shape container with the client anchor at `column` and `row`, and the store's picture
/// `picture` when it has one.
fn art_shape(picture: Option<u32>, column: u16, row: u16) -> Vec<u8> {
    let mut shape = art(2, 75, 0xF00A, &[0; 8]);
    if let Some(picture) = picture {
        let option = [&0x4104u16.to_le_bytes()[..], &picture.to_le_bytes()].concat();
        shape.extend(art(3, 1, 0xF00B, &option));
    }
    let anchor = [0u16, column, 0, row, 0, column + 2, 0, row + 3, 0]
        .map(u16::to_le_bytes)
        .concat();
    shape.extend(art(0, 0, 0xF010, &anchor));
    shape.extend(art(0, 0, 0xF011, &[]));
    art(0xF, 0, 0xF004, &shape)
}

/// A `HyperlinkString`: a count of UTF-16 units with the NUL, the units and the NUL.
fn link_text(text: &str) -> Vec<u8> {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let mut out = u32::try_from(units.len()).unwrap().to_le_bytes().to_vec();
    for unit in units {
        out.extend(unit.to_le_bytes());
    }
    out
}

/// A `HLINK` record over the rows and columns given, from 0, with `flags` and then `parts`.
fn xls_link(rows: (u16, u16), columns: (u16, u16), flags: u32, parts: &[Vec<u8>]) -> Vec<u8> {
    let mut body = [rows.0, rows.1, columns.0, columns.1]
        .map(u16::to_le_bytes)
        .concat();
    body.extend([0; 16]);
    body.extend(2u32.to_le_bytes());
    body.extend(flags.to_le_bytes());
    for part in parts {
        body.extend(part);
    }
    biff(0x01B8, &body)
}

/// A `NAME` record of `name` in one-byte characters, with `flags`, its sheet `itab` from 1 and
/// the parsed formula `tokens`.
fn xls_name(flags: u16, name: &[u8], itab: u16, tokens: &[u8]) -> Vec<u8> {
    let mut body = flags.to_le_bytes().to_vec();
    body.push(0);
    body.push(u8::try_from(name.len()).unwrap());
    body.extend(u16::try_from(tokens.len()).unwrap().to_le_bytes());
    body.extend([0, 0]);
    body.extend(itab.to_le_bytes());
    body.extend([0; 4]);
    body.push(0);
    body.extend_from_slice(name);
    body.extend_from_slice(tokens);
    biff(0x0018, &body)
}

/// A BIFF8 `ptgArea3d` over the `XTI` `xti`, its rows and columns from 0, every part absolute.
fn xls_area3d(xti: u16, rows: (u16, u16), columns: (u16, u16)) -> Vec<u8> {
    let mut out = vec![0x3B];
    out.extend(
        [xti, rows.0, rows.1, columns.0, columns.1]
            .map(u16::to_le_bytes)
            .concat(),
    );
    out
}

/// A note's `OBJ`, the `TXO` of its text, and the text in one `CONTINUE` record per part, each
/// part's characters two bytes wide when its flag is set.
fn xls_note_text(id: u16, parts: &[(bool, &str)]) -> Vec<u8> {
    let mut object = [0x15u16, 0x12, 0x19, id, 0x4011]
        .map(u16::to_le_bytes)
        .concat();
    object.extend([0; 12]);
    object.extend([0; 4]);
    let mut out = biff(0x00EC, &art_shape(None, 3, 0));
    out.extend(biff(0x005D, &object));
    let length: usize = parts
        .iter()
        .map(|(_, text)| text.encode_utf16().count())
        .sum();
    let mut txo = vec![0x12, 0x02, 0, 0];
    txo.extend([0; 6]);
    txo.extend(u16::try_from(length).unwrap().to_le_bytes());
    txo.extend(16u16.to_le_bytes());
    txo.extend([0; 6]);
    out.extend(biff(0x00EC, &art(0, 0, 0xF00D, &[])));
    out.extend(biff(0x01B6, &txo));
    for &(wide, text) in parts {
        let mut part = vec![u8::from(wide)];
        if wide {
            for unit in text.encode_utf16() {
                part.extend(unit.to_le_bytes());
            }
        } else {
            part.extend(text.as_bytes());
        }
        out.extend(biff(0x003C, &part));
    }
    out.extend(biff(0x003C, &[0; 16]));
    out
}

#[test]
fn xls_links_notes_names_and_images_are_read() {
    // The workbook, its `XTI`s `Shop` and `Lists`, and two names over them.
    let mut globals = biff(0x01AE, &[2, 0, 0x01, 0x04]);
    globals.extend(biff(
        0x0017,
        &[2u16, 0, 0, 0, 0, 1, 1].map(u16::to_le_bytes).concat(),
    ));
    globals.extend(xls_name(0, b"Prices", 0, &xls_area3d(0, (0, 2), (0, 1))));
    globals.extend(xls_name(0x20, &[6], 2, &xls_area3d(1, (0, 8), (0, 2))));
    // The picture store holds one PNG, after its id and its tag byte.
    let mut entry = vec![6u8, 6];
    entry.extend([0; 31]);
    entry.extend([0; 3]);
    entry.extend(art(0, 0x6E0, 0xF01E, &[&[0u8; 17][..], PNG].concat()));
    let store = art(0xF, 1, 0xF001, &art(2, 6, 0xF007, &entry));
    globals.extend(biff(0x00EB, &art(0xF, 0, 0xF000, &store)));

    let url: Vec<u8> = "https://example.com/shop"
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let moniker = [
        &[
            0xE0, 0xC9, 0xEA, 0x79, 0xF9, 0xBA, 0xCE, 0x11, 0x8C, 0x82, 0x00, 0xAA, 0x00, 0x4B,
            0xA9, 0x0B,
        ][..],
        &u32::try_from(url.len()).unwrap().to_le_bytes(),
        &url,
    ]
    .concat();
    let mut shop = xls_link((0, 0), (0, 0), 0x17, &[link_text("Shop site"), moniker]);
    let mut tooltip = 0x0800u16.to_le_bytes().to_vec();
    tooltip.extend([0; 8]);
    tooltip.extend(link_text("Open the shop").split_off(4));
    shop.extend(biff(0x0800, &tooltip));
    shop.extend(xls_link((0, 1), (1, 1), 0x08, &[link_text("'Lists'!A1")]));
    // The picture's shape, and then the notes, whose first text crosses two records.
    let shapes = art(0xF, 0, 0xF003, &art_shape(Some(1), 2, 4));
    shop.extend(biff(0x00EC, &art(0xF, 0, 0xF002, &shapes)));
    shop.extend(xls_note_text(
        1,
        &[(false, "Bo: ch"), (true, "eck the price")],
    ));
    shop.extend(xls_note_text(2, &[(false, "Plain")]));
    for (row, column, id, author) in [(0u16, 0u16, 1u16, "Bo & Co"), (1, 1, 2, "")] {
        let mut note = [row, column, 0, id].map(u16::to_le_bytes).concat();
        note.extend(biff_text(author));
        shop.extend(biff(0x001C, &note));
    }
    let read = Read::open(xls_of(&globals, &shop));

    let links = read.call("readerLinks", vec![string("Shop")]);
    let links = entries(&links);
    assert_eq!(links.len(), 2);
    assert_eq!(field(links[0], "anchor"), &string("A1"));
    assert_eq!(
        field(links[0], "target"),
        &string("https://example.com/shop")
    );
    assert_eq!(field(links[0], "text"), &string("Shop site"));
    assert_eq!(field(links[0], "tooltip"), &string("Open the shop"));
    assert_eq!(field(links[0], "external"), &Value::Bool(true));
    assert_eq!(field(links[1], "anchor"), &string("B1:B2"));
    assert_eq!(field(links[1], "target"), &string("'Lists'!A1"));
    assert_eq!(field(links[1], "text"), &Value::Null);
    assert_eq!(field(links[1], "external"), &Value::Bool(false));

    let notes = read.call("readerNotes", vec![string("Shop")]);
    let notes = entries(&notes);
    assert_eq!(notes.len(), 2);
    assert_eq!(field(notes[0], "noted"), &string("A1"));
    assert_eq!(field(notes[0], "note"), &string("Bo: check the price"));
    assert_eq!(field(notes[0], "author"), &string("Bo & Co"));
    assert_eq!(field(notes[1], "noted"), &string("B2"));
    assert_eq!(field(notes[1], "note"), &string("Plain"));
    assert_eq!(field(notes[1], "author"), &Value::Null);

    // A name's formula is decoded to the text an xlsx file writes.
    let names = read.call("readerNames", vec![]);
    let names = entries(&names);
    assert_eq!(names.len(), 2);
    assert_eq!(field(names[0], "name"), &string("Prices"));
    assert_eq!(field(names[0], "reference"), &string("Shop!$A$1:$B$3"));
    assert_eq!(field(names[0], "sheet"), &Value::Null);
    assert_eq!(field(names[1], "name"), &string("_xlnm.Print_Area"));
    assert_eq!(field(names[1], "reference"), &string("Lists!$A$1:$C$9"));
    assert_eq!(field(names[1], "sheet"), &string("Lists"));

    // A note's shape has no picture, so the one image is the picture's.
    let images = read.call("readerImages", vec![string("Shop")]);
    let images = entries(&images);
    assert_eq!(images.len(), 1);
    assert_eq!(field(images[0], "at"), &string("C5"));
    assert_eq!(field(images[0], "image"), &Value::Bytes(PNG.to_vec()));
    assert_eq!(field(images[0], "format"), &string("png"));
    assert_eq!(field(images[0], "link"), &Value::Null);

    for method in ["readerLinks", "readerNotes", "readerImages"] {
        assert_eq!(
            read.call(method, vec![string("Lists")]),
            strings(&[]),
            "{method}"
        );
    }
    let missing = read.failure("readerLinks", vec![string("Prices")]);
    assert!(missing.contains("no sheet named `Prices`"), "{missing}");
    block_on(read.request.end()).expect("the request ends");
}

/// A property set stream of one set with `properties`, each an id and its typed value, and the
/// code page 1252.
fn property_stream(properties: &[(u32, Vec<u8>)]) -> Vec<u8> {
    property_stream_in(1252, properties)
}

/// A property set stream of one set with `properties` and the code page `codepage`.
fn property_stream_in(codepage: u16, properties: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let [low, high] = codepage.to_le_bytes();
    let mut values: Vec<(u32, Vec<u8>)> = vec![(1, vec![2, 0, 0, 0, low, high, 0, 0])];
    values.extend(properties.iter().cloned());
    let mut pairs = Vec::new();
    let mut data = Vec::new();
    let start = 8 + values.len() * 8;
    for (id, mut value) in values {
        pairs.extend(id.to_le_bytes());
        pairs.extend(u32::try_from(start + data.len()).unwrap().to_le_bytes());
        while value.len() % 4 != 0 {
            value.push(0);
        }
        data.extend(value);
    }
    let mut set = u32::try_from(start + data.len())
        .unwrap()
        .to_le_bytes()
        .to_vec();
    set.extend(u32::try_from(properties.len() + 1).unwrap().to_le_bytes());
    set.extend(pairs);
    set.extend(data);
    let mut out = [0xFFFEu16, 0].map(u16::to_le_bytes).concat();
    out.extend([0; 20]);
    out.extend(1u32.to_le_bytes());
    out.extend([0x55; 16]);
    out.extend(48u32.to_le_bytes());
    out.extend(set);
    out
}

/// A property of narrow text `bytes`, with its NUL.
fn narrow_property(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1E, 0, 0, 0];
    out.extend(u32::try_from(bytes.len() + 1).unwrap().to_le_bytes());
    out.extend_from_slice(bytes);
    out.push(0);
    out
}

#[test]
fn xls_properties_are_read_from_its_summary_streams() {
    let mut author = vec![0x1F, 0, 0, 0];
    author.extend(link_text("Shop"));
    // 2024-03-05 14:30:09 UTC, in 100-nanosecond ticks from 1601.
    let ticks: u64 = (1_709_649_009 + 11_644_473_600) * 10_000_000;
    let mut created = vec![0x40, 0, 0, 0];
    created.extend(ticks.to_le_bytes());
    // 0x96 is an en dash in Windows-1252.
    let summary = property_stream(&[
        (2, narrow_property(b"Prices \x96 2024")),
        (3, narrow_property(b"Coffee & tea")),
        (4, author),
        (5, narrow_property(b"prices, shop")),
        (12, created),
    ]);
    let document = property_stream(&[(15, narrow_property(b"Example"))]);
    let read = Read::open(compound(&[
        ("Workbook", xls_stream(&[], &[])),
        ("\u{5}SummaryInformation", summary),
        ("\u{5}DocumentSummaryInformation", document),
    ]));

    let properties = read.call("readerProperties", vec![]);
    assert_eq!(field(&properties, "title"), &string("Prices – 2024"));
    assert_eq!(field(&properties, "subject"), &string("Coffee & tea"));
    assert_eq!(field(&properties, "author"), &string("Shop"));
    assert_eq!(field(&properties, "company"), &string("Example"));
    assert_eq!(field(&properties, "keywords"), &string("prices, shop"));
    let created = field(&properties, "created");
    assert_eq!(field(created, "day"), &date(2024, 3, 5));
    assert_eq!(field(created, "clock"), &time(14, 30, 9));
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn an_xls_has_no_tables() {
    // BIFF8 has no table part, so every sheet has none, and a sheet the file lacks throws.
    let read = Read::open(xls());
    assert_eq!(
        read.call("readerTables", vec![string("Shop")]),
        strings(&[])
    );
    let missing = read.failure("readerTables", vec![string("Prices")]);
    assert!(missing.contains("no sheet named `Prices`"), "{missing}");
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn an_ods_formula_reads_as_a1_formula_text() {
    let content = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0">
<office:body><office:spreadsheet>
<table:table table:name="Shop"><table:table-row><table:table-cell office:value-type="float" office:value="2"/><table:table-cell table:formula="of:=SUM([.A1];[$Lists.A1])" office:value-type="float" office:value="5"><text:p>5</text:p></table:table-cell><table:table-cell table:formula="of:=[.A1" office:value-type="float" office:value="7"/></table:table-row></table:table>
<table:table table:name="Lists"><table:table-row><table:table-cell office:value-type="float" office:value="3"/></table:table-row></table:table>
</office:spreadsheet></office:body></office:document-content>"#;
    let read = Read::open(zip(&[
        (
            "mimetype",
            b"application/vnd.oasis.opendocument.spreadsheet".to_vec(),
        ),
        ("content.xml", content.as_bytes().to_vec()),
    ]));
    let formulas = || Options {
        formulas: true,
        ..options("Shop")
    };
    let batch = read.batch(formulas().value(), 10);
    let cells = entries(field(entries(field(&batch, "rows"))[0], "cells"));
    assert_eq!(field(cells[1], "formula"), &string("SUM(A1,Lists!A1)"));
    // A formula the translator cannot read gives no formula, and the cell its stored result.
    assert_eq!(field(cells[2], "formula"), &Value::Null);
    assert_eq!(field(cells[2], "value"), &integer(7));
    // Without `formulas`, a formula cell reads as its stored result.
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(1, vec![(1, integer(2)), (2, integer(5)), (3, integer(7))])]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// An ods package of `content.xml` and the other parts `parts` names.
fn ods_of(content: &str, parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut all = vec![
        (
            "mimetype",
            b"application/vnd.oasis.opendocument.spreadsheet".to_vec(),
        ),
        ("content.xml", content.as_bytes().to_vec()),
    ];
    all.extend(parts.iter().cloned());
    zip(&all)
}

const ODS_NAMESPACES: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:number="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0""#;

#[test]
fn ods_links_notes_names_tables_and_images_are_read() {
    let content = format!(
        r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content {ODS_NAMESPACES}><office:body><office:spreadsheet>
<table:table table:name="Shop">
<table:table-row><table:table-cell office:value-type="string"><text:p><text:a xlink:href="https://example.com/shop" office:title="Open the shop">Shop site</text:a></text:p></table:table-cell><table:table-cell office:value-type="float" office:value="5"><office:annotation><dc:creator>Bo &amp; Co</dc:creator><dc:date>2024-03-05T00:00:00</dc:date><text:p>check</text:p><text:p>the price</text:p></office:annotation><text:p>5</text:p></table:table-cell><table:table-cell office:value-type="string"><draw:frame draw:name="Logo"><draw:image xlink:href="Pictures/logo.png"><text:p>caption</text:p></draw:image></draw:frame><text:p>Logo</text:p></table:table-cell><table:table-cell><text:p><text:a xlink:href="#'My Lists'.A1">go</text:a></text:p></table:table-cell></table:table-row>
<table:table-row><table:table-cell table:number-columns-repeated="2"/><table:table-cell><draw:frame><draw:image xlink:href="https://example.com/logo.png"/></draw:frame></table:table-cell></table:table-row>
<table:named-expressions><table:named-range table:name="Local" table:base-cell-address="$Shop.$A$1" table:cell-range-address="$Shop.$B$1"/></table:named-expressions>
</table:table>
<table:table table:name="My Lists"><table:table-row><table:table-cell office:value-type="string"><text:p>x</text:p></table:table-cell></table:table-row></table:table>
<table:named-expressions><table:named-range table:name="Prices" table:base-cell-address="$Shop.$A$1" table:cell-range-address="$Shop.$A$1:.$B$3"/><table:named-expression table:name="Rate" table:base-cell-address="$Shop.$A$1" table:expression="of:=[$'My Lists'.$A$1]*2"/></table:named-expressions>
<table:database-ranges><table:database-range table:name="__Anonymous_Sheet_DB__0" table:target-range-address="Shop.A1:Shop.D2"/><table:database-range table:name="Orders" table:target-range-address="Shop.A1:Shop.D2"/></table:database-ranges>
</office:spreadsheet></office:body></office:document-content>"##
    );
    let read = Read::open(ods_of(&content, &[("Pictures/logo.png", PNG.to_vec())]));

    // The text of a note and of a picture's frame is not the cell's text.
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(
            1,
            vec![(1, text("Shop site")), (2, integer(5)), (3, text("Logo"))]
        )]
    );

    let links = read.call("readerLinks", vec![string("Shop")]);
    let links = entries(&links);
    assert_eq!(links.len(), 2);
    assert_eq!(field(links[0], "anchor"), &string("A1"));
    assert_eq!(
        field(links[0], "target"),
        &string("https://example.com/shop")
    );
    assert_eq!(field(links[0], "text"), &string("Shop site"));
    assert_eq!(field(links[0], "tooltip"), &string("Open the shop"));
    assert_eq!(field(links[0], "external"), &Value::Bool(true));
    // A link to a place in the workbook is that place as A1 text, and is not external.
    assert_eq!(field(links[1], "anchor"), &string("D1"));
    assert_eq!(field(links[1], "target"), &string("'My Lists'!A1"));
    assert_eq!(field(links[1], "text"), &string("go"));
    assert_eq!(field(links[1], "external"), &Value::Bool(false));

    let notes = read.call("readerNotes", vec![string("Shop")]);
    let notes = entries(&notes);
    assert_eq!(notes.len(), 1);
    assert_eq!(field(notes[0], "noted"), &string("B1"));
    assert_eq!(field(notes[0], "note"), &string("check\nthe price"));
    assert_eq!(field(notes[0], "author"), &string("Bo & Co"));

    // A picture in the package is its bytes, and one outside it is its target's text.
    let images = read.call("readerImages", vec![string("Shop")]);
    let images = entries(&images);
    assert_eq!(images.len(), 2);
    assert_eq!(field(images[0], "at"), &string("C1"));
    assert_eq!(field(images[0], "image"), &Value::Bytes(PNG.to_vec()));
    assert_eq!(field(images[0], "format"), &string("png"));
    assert_eq!(field(images[0], "link"), &Value::Null);
    assert_eq!(field(images[1], "at"), &string("C2"));
    assert_eq!(field(images[1], "image"), &Value::Bytes(Vec::new()));
    assert_eq!(
        field(images[1], "link"),
        &string("https://example.com/logo.png")
    );

    // A name inside a sheet's table is local to it, and an expression is A1 formula text.
    let names = read.call("readerNames", vec![]);
    let names = entries(&names);
    assert_eq!(names.len(), 3);
    assert_eq!(field(names[0], "name"), &string("Local"));
    assert_eq!(field(names[0], "reference"), &string("Shop!$B$1"));
    assert_eq!(field(names[0], "sheet"), &string("Shop"));
    assert_eq!(field(names[1], "name"), &string("Prices"));
    assert_eq!(field(names[1], "reference"), &string("Shop!$A$1:$B$3"));
    assert_eq!(field(names[1], "sheet"), &Value::Null);
    assert_eq!(field(names[2], "reference"), &string("'My Lists'!$A$1*2"));

    // The range a sheet's own filter keeps is not a table.
    let tables = read.call("readerTables", vec![string("Shop")]);
    let tables = entries(&tables);
    assert_eq!(tables.len(), 1);
    assert_eq!(field(tables[0], "table"), &string("A1:D2"));
    assert_eq!(field(tables[0], "name"), &string("Orders"));
    assert_eq!(field(tables[0], "sheet"), &string("Shop"));

    for method in ["readerLinks", "readerNotes", "readerTables", "readerImages"] {
        assert_eq!(
            read.call(method, vec![string("My Lists")]),
            strings(&[]),
            "{method}"
        );
    }
    let missing = read.failure("readerNotes", vec![string("Prices")]);
    assert!(missing.contains("no sheet named `Prices`"), "{missing}");
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn ods_properties_are_read_from_its_meta_part() {
    let meta = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-meta {ODS_NAMESPACES}><office:meta><meta:generator>LibreOffice</meta:generator><dc:title>Prices</dc:title><dc:subject>Coffee &amp; tea</dc:subject><meta:keyword>prices</meta:keyword><meta:keyword>shop</meta:keyword><meta:initial-creator>Shop</meta:initial-creator><dc:creator>Ann</dc:creator><meta:creation-date>2024-03-05T14:30:09</meta:creation-date><dc:date>2024-04-01T08:00:00</dc:date><meta:user-defined meta:name="Company">Example</meta:user-defined></office:meta></office:document-meta>"#
    );
    let content = format!(
        r#"<office:document-content {ODS_NAMESPACES}><office:body><office:spreadsheet><table:table table:name="Shop"/></office:spreadsheet></office:body></office:document-content>"#
    );
    let read = Read::open(ods_of(&content, &[("meta.xml", meta.into_bytes())]));
    let properties = read.call("readerProperties", vec![]);
    assert_eq!(field(&properties, "title"), &string("Prices"));
    assert_eq!(field(&properties, "subject"), &string("Coffee & tea"));
    // The author is the person who created the file, not the last one who saved it.
    assert_eq!(field(&properties, "author"), &string("Shop"));
    assert_eq!(field(&properties, "company"), &string("Example"));
    assert_eq!(field(&properties, "keywords"), &string("prices, shop"));
    let created = field(&properties, "created");
    assert_eq!(field(created, "day"), &date(2024, 3, 5));
    assert_eq!(field(created, "clock"), &time(14, 30, 9));
    block_on(read.request.end()).expect("the request ends");

    // An ods with no meta part gives `null` for each.
    let read = Read::open(ods());
    let properties = read.call("readerProperties", vec![]);
    assert_eq!(field(&properties, "title"), &Value::Null);
    assert_eq!(field(&properties, "created"), &Value::Null);
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn an_ods_cell_text_uses_the_files_own_number_style() {
    let styles = format!(
        r#"<office:document-styles {ODS_NAMESPACES}><office:styles><number:currency-style style:name="N9"><number:number number:decimal-places="2" number:min-integer-digits="1"/><number:text> </number:text><number:currency-symbol>€</number:currency-symbol></number:currency-style><style:style style:name="Money" style:family="table-cell" style:data-style-name="N9"/></office:styles></office:document-styles>"#
    );
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content {ODS_NAMESPACES}><office:automatic-styles>
<number:number-style style:name="N2"><number:number number:decimal-places="2" number:min-integer-digits="1" number:grouping="true"/></number:number-style>
<number:date-style style:name="N37"><number:day number:style="long"/><number:text>.</number:text><number:month number:style="long"/><number:text>.</number:text><number:year number:style="long"/></number:date-style>
<number:percentage-style style:name="N11"><number:number number:decimal-places="1" number:min-integer-digits="1"/><number:text>%</number:text></number:percentage-style>
<number:number-style style:name="N5P0"><number:number number:decimal-places="1" number:min-integer-digits="1"/></number:number-style>
<number:number-style style:name="N5"><number:text>-</number:text><number:number number:decimal-places="1" number:min-integer-digits="1"/><style:map style:condition="value()&gt;=0" style:apply-style-name="N5P0"/></number:number-style>
<number:time-style style:name="N46" number:truncate-on-overflow="false"><number:hours/><number:text>:</number:text><number:minutes number:style="long"/></number:time-style>
<style:style style:name="ce1" style:family="table-cell" style:data-style-name="N2"/>
<style:style style:name="ce2" style:family="table-cell" style:data-style-name="N37"/>
<style:style style:name="ce3" style:family="table-cell" style:data-style-name="N11"/>
<style:style style:name="ce4" style:family="table-cell" style:data-style-name="N5"/>
<style:style style:name="ce5" style:family="table-cell" style:parent-style-name="Money"/>
<style:style style:name="ce6" style:family="table-cell" style:data-style-name="N46"/>
</office:automatic-styles><office:body><office:spreadsheet>
<table:table table:name="Shop"><table:table-column table:number-columns-repeated="2"/><table:table-column table:default-cell-style-name="ce3"/><table:table-column table:number-columns-repeated="6"/>
<table:table-row><table:table-cell table:style-name="ce1" office:value-type="float" office:value="1234.5"/><table:table-cell table:style-name="ce2" office:value-type="date" office:date-value="2024-01-15"/><table:table-cell office:value-type="percentage" office:value="0.25"/><table:table-cell table:style-name="ce4" office:value-type="float" office:value="-3"/><table:table-cell table:style-name="ce4" office:value-type="float" office:value="3"/><table:table-cell table:style-name="ce5" office:value-type="currency" office:value="7"/><table:table-cell office:value-type="float" office:value="2.5"/><table:table-cell table:style-name="ce6" office:value-type="time" office:time-value="PT36H00M00S"/></table:table-row>
</table:table>
</office:spreadsheet></office:body></office:document-content>"#
    );
    let read = Read::open(ods_of(&content, &[("styles.xml", styles.into_bytes())]));
    let Value::Array(mut shown) = options("Shop").value() else {
        panic!("the options are a shape");
    };
    for (key, value) in &mut shown {
        if *key == Key::String("textAll".to_owned()) {
            *value = Value::Bool(true);
        }
    }
    let batch = read.batch(Value::Array(shown), 10);
    let texts: Vec<&Value> = entries(field(entries(field(&batch, "rows"))[0], "cells"))
        .into_iter()
        .map(|cell| field(cell, "display"))
        .collect();
    let want = [
        "1,234.50",
        "15.01.2024",
        "25.0%",
        "-3.0",
        "3.0",
        "7.00 €",
        "2.5",
        "36:00",
    ];
    let want: Vec<Value> = want.iter().map(|text| string(text)).collect();
    assert_eq!(texts, want.iter().collect::<Vec<_>>());
    // The read type still comes from the cell's own value type.
    assert_eq!(read.all(&options("Shop"), 10)[0].1[0], (1, number(1234.5)));
    block_on(read.request.end()).expect("the request ends");
}

/// The error `readerOpen` throws for `bytes` under `bound`.
fn open_failure(bytes: Vec<u8>, bound: Value) -> String {
    let host = Host::new(2, |_| Ok(())).expect("the host starts");
    let extension = spreadsheet(&host);
    let request = host.request(Arc::new(Meter::new(CPU, None)));
    match block_on(request.call_values(&extension, "readerOpen", vec![Value::Bytes(bytes), bound]))
    {
        Ok(value) => panic!("`readerOpen` answered {value:?}"),
        Err(err) => err.to_string(),
    }
}

/// `count` letters that deflate little, so a part of them stays under every ratio.
fn letters(count: usize) -> String {
    let mut seed: u32 = 1;
    (0..count)
        .map(|_| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            char::from(b'a' + u8::try_from((seed >> 16) % 26).unwrap())
        })
        .collect()
}

/// A workbook whose core properties part has a title of `title` letters.
fn titled(title: usize) -> Vec<u8> {
    let core = format!(
        r#"<?xml version="1.0"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{}</dc:title></cp:coreProperties>"#,
        letters(title)
    );
    package(
        &[sheet("Shop", row(1, &[("", 0, "<v>1</v>")]))],
        &[],
        &[("docProps/core.xml", core.into_bytes())],
    )
}

fn bound(bytes: u64) -> Value {
    shape(vec![
        ("maxBytes", Value::Uint(bytes)),
        ("maxRatio", Value::Null),
        ("maxStreamed", Value::Null),
    ])
}

#[test]
fn a_reader_call_with_another_source_throws() {
    let book = xlsx(&[sheet("Shop", row(1, &[("", 0, "<v>1</v>")]))], &[]);
    let read = Read::open(book.clone());
    let other = xlsx(&[sheet("Blog", row(1, &[("", 0, "<v>2</v>")]))], &[]);
    // The same size with one byte changed at the end, and another workbook.
    let mut changed = book.clone();
    *changed.last_mut().unwrap() ^= 1;
    for source in [changed, other] {
        let args = vec![read.reader.clone(), Value::Bytes(source)];
        let err = block_on(
            read.request
                .call_values(&read.extension, "readerSheets", args),
        )
        .expect_err("a call with another source throws")
        .to_string();
        assert!(
            err.contains("The file changed after `Reader::open`"),
            "{err}"
        );
    }
    // The file it opened still reads.
    assert_eq!(entries(&read.call("readerSheets", vec![])).len(), 1);
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn rows_with_max_0_throws() {
    let read = Read::open(xlsx(&[sheet("Shop", row(1, &[("", 0, "<v>1</v>")]))], &[]));
    let err = read.failure("readerRows", vec![options("Shop").value(), Value::Uint(0)]);
    assert!(err.contains("`max` is 0"), "{err}");
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn properties_are_read_once_per_reader() {
    // The title is 100,000 bytes, and the bound holds one read of it but not two.
    let read = Read::open_under(titled(100_000), bound(150_000));
    for _ in 0..3 {
        let properties = read.call("readerProperties", vec![]);
        assert_eq!(field(&properties, "title"), &string(&letters(100_000)));
    }
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn a_decompression_bound_message_names_no_rule() {
    let read = Read::open_under(titled(200_000), bound(150_000));
    let err = read.failure("readerProperties", vec![]);
    assert!(err.contains("larger than 150000 bytes"), "{err}");
    assert!(err.contains("raise `[limits] max_decompressed`"), "{err}");
    assert!(!err.contains("rule:"), "{err}");
    block_on(read.request.end()).expect("the request ends");

    let ratio = shape(vec![
        ("maxBytes", Value::Null),
        ("maxRatio", Value::Uint(1)),
        ("maxStreamed", Value::Null),
    ]);
    let err = open_failure(titled(10), ratio);
    assert!(
        err.contains("more than 1 times its compressed size"),
        "{err}"
    );
    assert!(
        err.contains("raise `[limits] max_decompression_ratio`"),
        "{err}"
    );
    assert!(!err.contains("rule:"), "{err}");
}

#[test]
fn an_unknown_locale_throws_naming_it() {
    let read = Read::open(xlsx(&[sheet("Shop", row(1, &[("", 0, "<v>1</v>")]))], &[]));
    let with_locale = |locale: &str| {
        let Value::Array(mut asked) = options("Shop").value() else {
            panic!("the options are a shape");
        };
        for (key, value) in &mut asked {
            if *key == Key::String("locale".to_owned()) {
                *value = Value::String(locale.to_owned());
            }
        }
        Value::Array(asked)
    };
    let err = read.failure("readerRows", vec![with_locale("xx-YY"), Value::Uint(10)]);
    assert!(err.contains("does not know the locale `xx-YY`"), "{err}");
    // A known language with any region reads, and so does English.
    for locale in ["de-CH", "fr-BE", "en-GB", "en"] {
        let batch = read.batch(with_locale(locale), 10);
        assert_eq!(entries(field(&batch, "rows")).len(), 1, "{locale}");
    }
    block_on(read.request.end()).expect("the request ends");
}

/// The options `asked` with each key of `set` replaced.
fn with(asked: &Options<'_>, set: &[(&str, Value)]) -> Value {
    let Value::Array(mut fields) = asked.value() else {
        panic!("the options are a shape");
    };
    for (key, value) in &mut fields {
        if let Some((_, given)) = set
            .iter()
            .find(|(name, _)| *key == Key::String((*name).to_owned()))
        {
            *value = given.clone();
        }
    }
    Value::Array(fields)
}

/// The rows, columns and name of each sheet `readerSheets` lists.
fn sizes(read: &Read) -> Vec<(String, u64, u64)> {
    entries(&read.call("readerSheets", vec![]))
        .into_iter()
        .map(|sheet| {
            let (Value::String(name), Value::Uint(rows), Value::Uint(columns)) = (
                field(sheet, "name"),
                field(sheet, "rows"),
                field(sheet, "columns"),
            ) else {
                panic!("{sheet:?} is not a sheet's shape");
            };
            (name.clone(), *rows, *columns)
        })
        .collect()
}

#[test]
fn a_row_of_formulas_without_cached_values_reads_back() {
    // Row 2 is a totals row as a writer writes it: formulas, and no cached value. Row 3 has a
    // styled cell with no value, which is still an empty row.
    let data = [
        row(1, &[("", 0, "<v>2</v>"), ("", 0, "<v>3</v>")]),
        row(2, &[("", 0, "<f>SUM(A1)</f>"), ("", 0, "<f>B1*2</f>")]),
        row(3, &[("", 0, "")]),
        row(4, &[("", 0, "<v>5</v>")]),
    ]
    .concat();
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![
            (1, vec![(1, integer(2)), (2, integer(3))]),
            (2, vec![(1, Value::Null), (2, Value::Null)]),
            (4, vec![(1, integer(5))]),
        ]
    );
    let formulas = Options {
        formulas: true,
        ..options("Shop")
    };
    let batch = read.batch(formulas.value(), 10);
    let rows = entries(field(&batch, "rows"));
    assert_eq!(rows.len(), 3);
    let totals: Vec<(&Value, &Value)> = entries(field(rows[1], "cells"))
        .into_iter()
        .map(|cell| (field(cell, "value"), field(cell, "formula")))
        .collect();
    assert_eq!(
        totals,
        vec![
            (&Value::Null, &string("SUM(A1)")),
            (&Value::Null, &string("B1*2")),
        ]
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn sheets_counts_a_sheet_with_no_dimension() {
    let three = [
        row(1, &[("", 0, "<v>1</v>")]),
        row(
            3,
            &[
                ("", 0, "<v>1</v>"),
                ("", 0, "<v>2</v>"),
                ("", 0, "<v>3</v>"),
            ],
        ),
    ]
    .concat();
    let read = Read::open(xlsx(
        &[
            // No dimension, as this component's writer writes a sheet.
            sheet("Shop", three.clone()),
            // `A1` over a sheet with more cells.
            Sheet {
                dimension: Some("A1"),
                ..sheet("Blog", three)
            },
            // `A1` over one cell.
            Sheet {
                dimension: Some("A1"),
                ..sheet("One", row(1, &[("", 0, "<v>1</v>")]))
            },
            // A dimension the file declares is the size.
            Sheet {
                dimension: Some("A1:D20"),
                ..sheet("Lists", row(1, &[("", 0, "<v>1</v>")]))
            },
        ],
        &[],
    ));
    assert_eq!(
        sizes(&read),
        vec![
            ("Shop".to_owned(), 3, 3),
            ("Blog".to_owned(), 3, 3),
            ("One".to_owned(), 1, 1),
            ("Lists".to_owned(), 20, 4),
        ]
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn sheets_reads_each_sheet_once_per_reader() {
    // The sheet has no dimension, so the first call reads all of its rows.
    let mut data = String::new();
    for n in 1..=20_000u64 {
        data.push_str(&row(n, &[("", 0, &format!("<v>{n}</v>"))]));
    }
    let bytes = xlsx(&[sheet("Shop", data)], &[]);
    let size = bytes.len() as u64;
    let host = Host::new(2, |_| Ok(())).expect("the host starts");
    let extension = spreadsheet(&host);
    let lends = Arc::new(Lends {
        meter: Meter::new(CPU, None),
        source: bytes,
        reads: Mutex::new(Vec::new()),
    });
    let request = host.request(lends.clone());
    let source = Value::Lent { id: 0, size };
    let reader =
        block_on(request.call_values(&extension, "readerOpen", vec![source.clone(), shipped()]))
            .unwrap_or_else(|err| panic!("`readerOpen` answers: {err}"))
            .unwrap();
    let sheets = || {
        let before = lends.reads.lock().len();
        let args = vec![reader.clone(), source.clone()];
        let sheets = block_on(request.call_values(&extension, "readerSheets", args))
            .unwrap_or_else(|err| panic!("`readerSheets` answers: {err}"))
            .unwrap();
        let reads = lends.reads.lock()[before..].to_vec();
        (sheets, reads)
    };
    let (first, reads) = sheets();
    assert_eq!(field(entries(&first)[0], "rows"), &Value::Uint(20_000));
    assert!(
        reads.len() > 2,
        "the first call read {} ranges",
        reads.len()
    );
    for _ in 0..2 {
        // A later call reads only the two ends of the file, to check it is the same file.
        let (again, reads) = sheets();
        assert_eq!(again, first);
        assert_eq!(reads.len(), 2, "{reads:?}");
        assert!(reads.iter().all(|(_, length)| *length <= 512), "{reads:?}");
    }
    block_on(request.end()).expect("the request ends");
}

#[test]
fn a_merged_fill_copies_the_text() {
    // A1:B2 is merged, and A1 is a date with the format `dd/mm/yyyy`. Row 3 ends the sheet
    // after the range.
    let data = [
        row(1, &[("", 5, "<v>45306</v>")]),
        row(3, &[("", 0, "<v>7</v>")]),
    ]
    .concat();
    let read = Read::open(xlsx(
        &[Sheet {
            tail: r#"<mergeCells count="1"><mergeCell ref="A1:B2"/></mergeCells>"#.to_owned(),
            ..sheet("Shop", data)
        }],
        &[],
    ));
    let fill = Options {
        fill_merged: true,
        ..options("Shop")
    };
    let displays = |asked: Value| -> Vec<Vec<Value>> {
        entries(field(&read.batch(asked, 10), "rows"))
            .into_iter()
            .take(2)
            .map(|row| {
                entries(field(row, "cells"))
                    .into_iter()
                    .map(|cell| field(cell, "display").clone())
                    .collect()
            })
            .collect()
    };
    let date = string("15/01/2024");
    assert_eq!(
        displays(with(&fill, &[("textAll", Value::Bool(true))])),
        vec![
            vec![date.clone(), date.clone()],
            vec![date.clone(), date.clone()]
        ]
    );
    // Only a column `text` names gets the text.
    assert_eq!(
        displays(with(&fill, &[("text", strings(&["B"]))])),
        vec![vec![Value::Null, date.clone()], vec![Value::Null, date]]
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn a_note_decodes_its_escapes() {
    let comments = r#"<?xml version="1.0"?><comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><authors><author>Ann_x0020_Lee</author></authors><commentList><comment ref="A1" authorId="0"><text><t xml:space="preserve">one_x000D_
two_x0000_</t></text></comment></commentList></comments>"#;
    let read = Read::open(package(
        &[sheet("Shop", row(1, &[("", 0, "<v>1</v>")]))],
        &[],
        &[
            (
                "xl/worksheets/_rels/sheet1.xml.rels",
                rels(&[("rIdC", "comments", "../comments1.xml", false)]),
            ),
            ("xl/comments1.xml", comments.as_bytes().to_vec()),
        ],
    ));
    let notes = read.call("readerNotes", vec![string("Shop")]);
    let notes = entries(&notes);
    assert_eq!(field(notes[0], "note"), &string("one\r\ntwo\0"));
    assert_eq!(field(notes[0], "author"), &string("Ann Lee"));
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn builtin_formats_14_and_22_render_as_excel_shows_them_in_en_us() {
    // Style 1 is the built-in format 14, and style 2 is 22. Excel in en-US shows `m/d/yyyy`
    // and `m/d/yyyy h:mm`, whatever locale the read renders with.
    let read = Read::open(xlsx(
        &[sheet(
            "Shop",
            row(1, &[("", 1, "<v>45306</v>"), ("", 2, "<v>45306.75</v>")]),
        )],
        &[],
    ));
    for locale in ["en", "de", "fr-CH"] {
        let asked = with(
            &options("Shop"),
            &[
                ("textAll", Value::Bool(true)),
                ("locale", Value::String(locale.to_owned())),
            ],
        );
        let batch = read.batch(asked, 10);
        let shown: Vec<&Value> = entries(field(entries(field(&batch, "rows"))[0], "cells"))
            .into_iter()
            .map(|cell| field(cell, "display"))
            .collect();
        assert_eq!(
            shown,
            vec![&string("1/15/2024"), &string("1/15/2024 18:00")],
            "{locale}"
        );
    }
    block_on(read.request.end()).expect("the request ends");
}

/// A worksheet part whose `<sheetData>` is `data`.
fn sheet_part(data: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{data}</sheetData></worksheet>"#
    )
    .into_bytes()
}

/// A package whose workbook lists `sheets`, each as its name and the `Target` its relationship
/// names, and whose parts are `parts` as given. With `strings_rel`, the workbook's relationships
/// name `sharedStrings.xml`.
fn bare_book(sheets: &[(&str, &str)], strings_rel: bool, parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mut book =
        format!(r#"<?xml version="1.0"?><workbook xmlns="{main}" xmlns:r="{rel}"><sheets>"#);
    let mut book_rels = vec![("rIdS", "styles", "styles.xml", false)];
    let ids: Vec<String> = (1..=sheets.len()).map(|n| format!("rId{n}")).collect();
    for ((name, target), id) in sheets.iter().zip(&ids) {
        book.push_str(&format!(
            r#"<sheet name="{name}" sheetId="1" r:id="{id}"/>"#
        ));
        book_rels.push((id, "worksheet", target, false));
    }
    book.push_str("</sheets></workbook>");
    if strings_rel {
        book_rels.push(("rIdT", "sharedStrings", "sharedStrings.xml", false));
    }
    let mut all = vec![
        ("[Content_Types].xml", b"<Types/>".to_vec()),
        (
            "_rels/.rels",
            rels(&[("rId1", "officeDocument", "xl/workbook.xml", false)]),
        ),
        ("xl/workbook.xml", book.into_bytes()),
        ("xl/_rels/workbook.xml.rels", rels(&book_rels)),
        ("xl/styles.xml", STYLES.as_bytes().to_vec()),
    ];
    all.extend(parts.iter().map(|(name, data)| (*name, data.clone())));
    zip(&all)
}

// covers: Novis\Spreadsheet\Reader::open
#[test]
fn backslashes_and_percent_escapes_in_part_names_and_targets_resolve() {
    // One part is stored under a name with `\`, one is named by a `Target` with `\`, and one
    // by a `Target` with a `%20` escape.
    let read = Read::open(bare_book(
        &[
            ("Shop", "worksheets/sheet1.xml"),
            ("Blog", r"worksheets\sheet2.xml"),
            ("Prices", "worksheets/my%20prices.xml"),
        ],
        false,
        &[
            (
                r"xl\worksheets\sheet1.xml",
                sheet_part(&row(1, &[("", 0, "<v>1</v>")])),
            ),
            (
                "xl/worksheets/sheet2.xml",
                sheet_part(&row(1, &[("", 0, "<v>2</v>")])),
            ),
            (
                "xl/worksheets/my prices.xml",
                sheet_part(&row(1, &[("", 0, "<v>3</v>")])),
            ),
        ],
    ));
    for (name, value) in [("Shop", 1), ("Blog", 2), ("Prices", 3)] {
        assert_eq!(
            read.all(&options(name), 10),
            vec![(1, vec![(1, integer(value))])],
            "{name}"
        );
    }
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn shared_strings_missing_from_the_workbook_rels_are_found_at_their_usual_path() {
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let read = Read::open(bare_book(
        &[("Shop", "worksheets/sheet1.xml")],
        false,
        &[
            (
                "xl/worksheets/sheet1.xml",
                sheet_part(&row(1, &[("s", 0, "<v>1</v>")])),
            ),
            (
                "xl/sharedStrings.xml",
                format!(r#"<sst xmlns="{main}"><si><t>Tea</t></si><si><t>Coffee</t></si></sst>"#)
                    .into_bytes(),
            ),
        ],
    ));
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(1, vec![(1, text("Coffee"))])]
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn an_empty_value_reads_as_null_and_a_date_cell_reads_as_its_date_type() {
    let data = [
        row(
            1,
            &[
                ("", 0, "<v></v>"),
                ("", 0, "<v> </v>"),
                ("d", 0, "<v>2024-01-15</v>"),
                ("d", 0, "<v>2024-01-15T18:00:00Z</v>"),
                ("d", 0, "<v>12:30:00</v>"),
                ("d", 0, "<v></v>"),
            ],
        ),
        row(2, &[("", 0, "<v>7</v>")]),
    ]
    .concat();
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![
            (
                1,
                vec![
                    (3, shape(vec![("date", date(2024, 1, 15))])),
                    (
                        4,
                        shape(vec![("day", date(2024, 1, 15)), ("clock", time(18, 0, 0))])
                    ),
                    (5, shape(vec![("time", time(12, 30, 0))])),
                ]
            ),
            (2, vec![(1, integer(7))]),
        ]
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn a_number_cell_with_text_throws_naming_the_cell() {
    let read = Read::open(xlsx(
        &[
            sheet(
                "Shop",
                row(2, &[("", 0, "<v>7</v>"), ("", 0, "<v>many</v>")]),
            ),
            sheet("Blog", row(3, &[("d", 0, "<v>soon</v>")])),
        ],
        &[],
    ));
    for (name, cell, raw) in [("Shop", "B2", "many"), ("Blog", "A3", "soon")] {
        let failed = read.failure("readerRows", vec![options(name).value(), Value::Uint(10)]);
        assert!(
            failed.contains(&format!("the cell {cell} holds `{raw}`")),
            "{failed}"
        );
    }
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn an_escaped_surrogate_pair_reads_as_one_character() {
    let data = row(
        1,
        &[
            ("inlineStr", 0, "<is><t>Shop _xD83D__xDE00_</t></is>"),
            // A lone surrogate is not a character, so it stays as written.
            ("inlineStr", 0, "<is><t>_xD83D_ alone</t></is>"),
        ],
    );
    let read = Read::open(xlsx(&[sheet("Shop", data)], &["Blog _xD83D__xDE00_"]));
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(
            1,
            vec![(1, text("Shop \u{1F600}")), (2, text("_xD83D_ alone"))]
        )]
    );
    block_on(read.request.end()).expect("the request ends");
    let read = Read::open(xlsx(
        &[sheet("Shop", row(1, &[("s", 0, "<v>0</v>")]))],
        &["Blog _xD83D__xDE00_"],
    ));
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(1, vec![(1, text("Blog \u{1F600}"))])]
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn a_merged_range_written_with_dollar_signs_reads_as_the_range() {
    let read = Read::open(xlsx(
        &[Sheet {
            tail: r#"<mergeCells count="1"><mergeCell ref="$A$1:$B$2"/></mergeCells>"#.to_owned(),
            ..sheet("Shop", row(1, &[("", 0, "<v>1</v>")]))
        }],
        &[],
    ));
    assert_eq!(
        read.call("readerMerged", vec![string("Shop")]),
        strings(&["A1:B2"])
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn phonetic_text_in_a_note_is_not_part_of_the_note() {
    let comments = r#"<?xml version="1.0"?><comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><authors><author>Ann</author></authors><commentList><comment ref="A1" authorId="0"><text><r><t>Shop</t></r><rPh sb="0" eb="4"><t>shoppu</t></rPh><phoneticPr fontId="1"/></text></comment></commentList></comments>"#;
    let read = Read::open(package(
        &[sheet("Shop", row(1, &[("", 0, "<v>1</v>")]))],
        &[],
        &[
            (
                "xl/worksheets/_rels/sheet1.xml.rels",
                rels(&[("rIdC", "comments", "../comments1.xml", false)]),
            ),
            ("xl/comments1.xml", comments.as_bytes().to_vec()),
        ],
    ));
    let notes = read.call("readerNotes", vec![string("Shop")]);
    assert_eq!(field(entries(&notes)[0], "note"), &string("Shop"));
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn an_external_link_with_a_fragment_and_a_location_has_one_hash() {
    let read = Read::open(package(
        &[Sheet {
            tail: r#"<hyperlinks><hyperlink ref="A1" r:id="rIdL" location="Prices"/></hyperlinks>"#
                .to_owned(),
            ..sheet("Shop", row(1, &[("", 0, "<v>1</v>")]))
        }],
        &[],
        &[(
            "xl/worksheets/_rels/sheet1.xml.rels",
            rels(&[("rIdL", "hyperlink", "https://example.com/shop#old", true)]),
        )],
    ));
    let links = read.call("readerLinks", vec![string("Shop")]);
    assert_eq!(
        field(entries(&links)[0], "target"),
        &string("https://example.com/shop#Prices")
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn a_sheet_whose_part_is_missing_is_listed_with_no_size_and_throws_when_read() {
    let read = Read::open(bare_book(
        &[
            ("Shop", "worksheets/sheet1.xml"),
            ("Blog", "worksheets/sheet2.xml"),
        ],
        false,
        &[(
            "xl/worksheets/sheet1.xml",
            sheet_part(&row(1, &[("", 0, "<v>1</v>")])),
        )],
    ));
    let sheets = read.call("readerSheets", vec![]);
    let sizes: Vec<(&Value, &Value, &Value)> = entries(&sheets)
        .into_iter()
        .map(|sheet| {
            (
                field(sheet, "name"),
                field(sheet, "rows"),
                field(sheet, "columns"),
            )
        })
        .collect();
    assert_eq!(
        sizes,
        vec![
            (&string("Shop"), &Value::Uint(1), &Value::Uint(1)),
            (&string("Blog"), &Value::Null, &Value::Null),
        ]
    );
    let failed = read.failure("readerRows", vec![options("Blog").value(), Value::Uint(10)]);
    assert!(failed.contains("the sheet `Blog` has no part"), "{failed}");
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(1, vec![(1, integer(1))])]
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn serials_zero_and_sixty_read_as_plain_numbers() {
    // Style 1 is a date, 2 a date and time, and 3 a time. Serial 0 and serial 60 name no
    // real day in the 1900 system. A time alone has no day, so 0.5 is noon.
    let data = row(
        1,
        &[
            ("", 1, "<v>0</v>"),
            ("", 1, "<v>60</v>"),
            ("", 2, "<v>60.5</v>"),
            ("", 3, "<v>0.5</v>"),
            ("", 1, "<v>61</v>"),
        ],
    );
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    assert_eq!(
        read.all(&options("Shop"), 10)[0].1,
        vec![
            (1, integer(0)),
            (2, integer(60)),
            (3, number(60.5)),
            (4, shape(vec![("time", time(12, 0, 0))])),
            (5, shape(vec![("date", date(1900, 3, 1))])),
        ]
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn a_duration_serial_past_the_range_of_a_time_reads_as_its_number() {
    // Style 4 is `[h]:mm:ss`. 100,000 days fit in 64 bits of nanoseconds, and 200,000 do not.
    let data = row(1, &[("", 4, "<v>100000</v>"), ("", 4, "<v>200000</v>")]);
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    assert_eq!(
        read.all(&options("Shop"), 10)[0].1,
        vec![
            (
                1,
                shape(vec![(
                    "duration",
                    core(
                        "Core\\Time\\Duration",
                        &[("nanos", 100_000 * 86_400_000_000_000)]
                    ),
                )])
            ),
            (2, integer(200_000)),
        ]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// A record of `kind` whose text starts in one-byte characters and goes on in a `CONTINUE`
/// record in two-byte ones: `head` is the record's fields before the string, and the string is
/// `first` then `rest`.
fn biff_continued(kind: u16, head: &[u8], first: &str, rest: &str) -> Vec<u8> {
    let count = u16::try_from(first.len() + rest.encode_utf16().count()).unwrap();
    let mut body = head.to_vec();
    body.extend(count.to_le_bytes());
    body.push(0);
    body.extend(first.as_bytes());
    let mut more = vec![1u8];
    for unit in rest.encode_utf16() {
        more.extend(unit.to_le_bytes());
    }
    [biff(kind, &body), biff(0x003C, &more)].concat()
}

#[test]
fn an_xls_text_cell_continued_across_records_reads_whole() {
    // A `LABEL` in `A4` and the `STRING` result of a formula in `B4`, each 8,000 one-byte
    // characters and then more in a `CONTINUE` record.
    let first = "x".repeat(8000);
    let label = biff_continued(
        0x0204,
        &[3u16, 0, 0].map(u16::to_le_bytes).concat(),
        &first,
        "Crème",
    );
    let formula = biff(
        0x0006,
        &[
            &[3u16, 1, 0].map(u16::to_le_bytes).concat()[..],
            &[0, 0, 0, 0, 0, 0, 0xFF, 0xFF],
            &[0; 8],
        ]
        .concat(),
    );
    let string = biff_continued(0x0207, &[], &first, "Tea");
    let read = Read::open(xls_of(&[], &[label, formula, string].concat()));
    let rows = read.all(&options("Shop"), 10);
    let row = rows.iter().find(|(number, _)| *number == 4).expect("row 4");
    assert_eq!(
        row.1,
        vec![
            (1, text(&format!("{first}Crème"))),
            (2, text(&format!("{first}Tea"))),
        ]
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn xls_properties_decode_by_their_code_page() {
    // 0xD6 0xE5 0xED 0xFB is `Цены` in Windows-1251, and 0xA3 0xF3 0x64 0x9F is `Łódź` in
    // Windows-1250.
    let summary = property_stream_in(1251, &[(2, narrow_property(b"\xD6\xE5\xED\xFB"))]);
    let document = property_stream_in(1250, &[(15, narrow_property(b"\xA3\xF3d\x9F"))]);
    let read = Read::open(compound(&[
        ("Workbook", xls_stream(&[], &[])),
        ("\u{5}SummaryInformation", summary),
        ("\u{5}DocumentSummaryInformation", document),
    ]));
    let properties = read.call("readerProperties", vec![]);
    assert_eq!(field(&properties, "title"), &string("Цены"));
    assert_eq!(field(&properties, "company"), &string("Łódź"));
    block_on(read.request.end()).expect("the request ends");

    // UTF-8 reads as UTF-8. Shift JIS (932) has no table here, so its text is not read.
    let summary = property_stream_in(65001, &[(2, narrow_property("Цены".as_bytes()))]);
    let document = property_stream_in(932, &[(15, narrow_property(b"\x83\x56"))]);
    let read = Read::open(compound(&[
        ("Workbook", xls_stream(&[], &[])),
        ("\u{5}SummaryInformation", summary),
        ("\u{5}DocumentSummaryInformation", document),
    ]));
    let properties = read.call("readerProperties", vec![]);
    assert_eq!(field(&properties, "title"), &string("Цены"));
    assert_eq!(field(&properties, "company"), &Value::Null);
    block_on(read.request.end()).expect("the request ends");
}

/// An ods of one sheet, `Shop`, whose table holds `rows`.
fn ods_shop(rows: &str) -> Vec<u8> {
    ods_of(
        &format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content {ODS_NAMESPACES}><office:body><office:spreadsheet><table:table table:name="Shop">{rows}</table:table></office:spreadsheet></office:body></office:document-content>"#
        ),
        &[],
    )
}

#[test]
fn an_ods_date_with_an_offset_reads_as_the_wall_clock_in_the_zone() {
    let read = Read::open(ods_shop(
        r#"<table:table-row><table:table-cell office:value-type="date" office:date-value="2024-01-15T18:00:30+02:00"/><table:table-cell office:value-type="date" office:date-value="2024-01-15T07:45:10-05:00"/><table:table-cell office:value-type="date" office:date-value="2024-01-15T18:00:30Z"/></table:table-row>"#,
    ));
    let clock = |hour, minute, second| {
        shape(vec![
            ("day", date(2024, 1, 15)),
            ("clock", time(hour, minute, second)),
        ])
    };
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(
            1,
            vec![
                (1, clock(18, 0, 30)),
                (2, clock(7, 45, 10)),
                (3, clock(18, 0, 30))
            ]
        )]
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn an_ods_void_cell_reads_as_null_and_a_string_value_is_its_text() {
    // `A1` is void, whatever its paragraph says. `B1` has a `string-value` and no paragraph, and
    // `C1` has both, where the `string-value` is the value.
    let read = Read::open(ods_shop(
        r#"<table:table-row><table:table-cell office:value-type="void"><text:p>x</text:p></table:table-cell><table:table-cell office:value-type="string" office:string-value="Shop"/><table:table-cell office:value-type="string" office:string-value="Tea"><text:p>Tea…</text:p></table:table-cell></table:table-row>"#,
    ));
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(1, vec![(2, text("Shop")), (3, text("Tea"))])]
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn pretty_printed_ods_cells_read_without_the_layout_whitespace() {
    // White space between elements is layout. Inside a paragraph, a run of white space is one
    // space and none starts it. `text:s` is a space that stays.
    let read = Read::open(ods_shop(
        "<table:table-row>
          <table:table-cell office:value-type=\"string\">
            <text:p>  Tea   and
               cake </text:p>
          </table:table-cell>
          <table:table-cell office:value-type=\"string\">
            <text:p>Tea <text:span>and</text:span>  cake</text:p>
          </table:table-cell>
          <table:table-cell office:value-type=\"string\"><text:p>a<text:s text:c=\"2\"/>b</text:p></table:table-cell>
        </table:table-row>",
    ));
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(
            1,
            vec![
                (1, text("Tea and cake ")),
                (2, text("Tea and cake")),
                (3, text("a  b")),
            ]
        )]
    );
    block_on(read.request.end()).expect("the request ends");
}

#[test]
fn an_empty_ods_paragraph_is_a_line_of_the_cell() {
    let read = Read::open(ods_shop(
        r#"<table:table-row><table:table-cell office:value-type="string"><text:p>Tea</text:p><text:p/><text:p>cake</text:p></table:table-cell><table:table-cell office:value-type="string"><text:p/><text:p>cake</text:p></table:table-cell></table:table-row>"#,
    ));
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(1, vec![(1, text("Tea\n\ncake")), (2, text("\ncake"))])]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// A one-sheet xlsx whose workbook, sheet and shared strings parts use the spreadsheet namespace
/// `main`, the relationship namespace `rel`, and the element prefix `prefix` (empty for none).
fn namespaced_book(main: &str, rel: &str, prefix: &str) -> Vec<u8> {
    let p = if prefix.is_empty() {
        String::new()
    } else {
        format!("{prefix}:")
    };
    let declare = if prefix.is_empty() {
        format!(r#"xmlns="{main}""#)
    } else {
        format!(r#"xmlns:{prefix}="{main}""#)
    };
    let package = "http://schemas.openxmlformats.org/package/2006/relationships";
    let book = format!(
        r#"<?xml version="1.0"?><{p}workbook {declare} xmlns:r="{rel}"><{p}sheets><{p}sheet name="Shop" sheetId="1" r:id="rId1"/></{p}sheets></{p}workbook>"#
    );
    let data = format!(
        r#"<{p}row r="1"><{p}c r="A1" t="s"><{p}v>0</{p}v></{p}c><{p}c r="B1" s="1"><{p}v>45306</{p}v></{p}c></{p}row><{p}row r="2"><{p}c r="A2" t="inlineStr"><{p}is><{p}t>Tea</{p}t></{p}is></{p}c><{p}c r="B2"><{p}f>B1+1</{p}f><{p}v>45307</{p}v></{p}c></{p}row>"#
    );
    let worksheet = format!(
        r#"<?xml version="1.0"?><{p}worksheet {declare}><{p}sheetData>{data}</{p}sheetData></{p}worksheet>"#
    );
    let sst = format!(
        r#"<?xml version="1.0"?><{p}sst {declare}><{p}si><{p}t>Shop</{p}t></{p}si></{p}sst>"#
    );
    let styles = STYLES.replace(
        "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
        main,
    );
    zip(&[
        ("[Content_Types].xml", b"<Types/>".to_vec()),
        (
            "_rels/.rels",
            format!(r#"<?xml version="1.0"?><Relationships xmlns="{package}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#).into_bytes(),
        ),
        ("xl/workbook.xml", book.into_bytes()),
        (
            "xl/_rels/workbook.xml.rels",
            format!(r#"<?xml version="1.0"?><Relationships xmlns="{package}"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rIdS" Type="{rel}/styles" Target="styles.xml"/><Relationship Id="rIdT" Type="{rel}/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#).into_bytes(),
        ),
        ("xl/styles.xml", styles.into_bytes()),
        ("xl/sharedStrings.xml", sst.into_bytes()),
        ("xl/worksheets/sheet1.xml", worksheet.into_bytes()),
    ])
}

/// An `x:` prefix on the spreadsheet namespace and the Strict namespaces read as the transitional
/// form does: the same rows, values and formulas.
#[test]
fn prefixed_and_strict_namespaces_read_as_the_transitional_ones() {
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let strict_main = "http://purl.oclc.org/ooxml/spreadsheetml/main";
    let strict_rel = "http://purl.oclc.org/ooxml/officeDocument/relationships";
    let want = vec![
        (
            1,
            vec![
                (1, text("Shop")),
                (2, shape(vec![("date", date(2024, 1, 15))])),
            ],
        ),
        (2, vec![(1, text("Tea")), (2, integer(45_307))]),
    ];
    for (what, bytes) in [
        ("transitional", namespaced_book(main, rel, "")),
        ("prefixed", namespaced_book(main, rel, "x")),
        ("strict", namespaced_book(strict_main, strict_rel, "")),
        (
            "strict and prefixed",
            namespaced_book(strict_main, strict_rel, "x"),
        ),
    ] {
        let read = Read::open(bytes);
        let names: Vec<Value> = entries(&read.call("readerSheets", vec![]))
            .into_iter()
            .map(|sheet| field(sheet, "name").clone())
            .collect();
        assert_eq!(names, vec![string("Shop")], "{what}");
        assert_eq!(read.all(&options("Shop"), 10), want, "{what}");
        assert_eq!(
            formulas_of(&read, "Shop"),
            vec![
                vec![Value::Null, Value::Null],
                vec![Value::Null, string("B1+1")]
            ],
            "{what}"
        );
        block_on(read.request.end()).expect("the request ends");
    }
}

/// A `<c>` with no `r` takes the column after the cell before it, and a `<row>` with no `r` the
/// row after the one before it.
#[test]
fn cells_and_rows_without_a_reference_take_the_next_place() {
    let data = r#"<row><c><v>1</v></c><c><v>2</v></c></row><row><c r="C2"><v>3</v></c><c><v>4</v></c></row><row r="5"><c><v>5</v></c></row><row><c r="B6"><v>6</v></c><c t="inlineStr"><is><t>Shop</t></is></c></row>"#;
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![
            (1, vec![(1, integer(1)), (2, integer(2))]),
            (2, vec![(3, integer(3)), (4, integer(4))]),
            (5, vec![(1, integer(5))]),
            (6, vec![(2, integer(6)), (3, text("Shop"))]),
        ]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// A sheet with no `<dimension>`, and one whose `<dimension>` is smaller than its data, read every
/// row and cell. `sheets_counts_a_sheet_with_no_dimension` covers the sizes `sheets()` gives.
#[test]
fn a_missing_or_wrong_dimension_does_not_limit_the_rows() {
    let data: String = (1..=3)
        .map(|n| {
            let v = format!("<v>{n}</v>");
            row(n, &[("", 0, &v), ("", 0, &v)])
        })
        .collect();
    let read = Read::open(xlsx(
        &[
            sheet("Shop", data.clone()),
            Sheet {
                dimension: Some("A1:A1"),
                ..sheet("Blog", data)
            },
        ],
        &[],
    ));
    let want: Vec<(u64, Vec<(u64, Value)>)> = (1..=3u64)
        .map(|n| {
            let value = integer(i64::try_from(n).unwrap());
            (n, vec![(1, value.clone()), (2, value)])
        })
        .collect();
    for name in ["Shop", "Blog"] {
        assert_eq!(read.all(&options(name), 1), want, "{name}");
    }
    block_on(read.request.end()).expect("the request ends");
}

/// An empty `<si/>` and `<si></si>` read as empty text, the phonetic text of an `<si>` is not
/// part of it, and a `<sst>` with no `count` or `uniqueCount` reads.
#[test]
fn an_empty_shared_string_phonetic_text_and_a_missing_count_read_as_written() {
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let sst = format!(
        r#"<?xml version="1.0"?><sst xmlns="{main}"><si/><si><t>Shop</t><rPh sb="0" eb="4"><t>shoppu</t></rPh><phoneticPr fontId="1"/></si><si><t>Tea</t></si><si></si></sst>"#
    );
    let data = row(
        1,
        &[
            ("s", 0, "<v>0</v>"),
            ("s", 0, "<v>1</v>"),
            ("s", 0, "<v>2</v>"),
            ("s", 0, "<v>3</v>"),
        ],
    );
    let read = Read::open(bare_book(
        &[("Shop", "worksheets/sheet1.xml")],
        true,
        &[
            ("xl/worksheets/sheet1.xml", sheet_part(&data)),
            ("xl/sharedStrings.xml", sst.into_bytes()),
        ],
    ));
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(
            1,
            vec![
                (1, text("")),
                (2, text("Shop")),
                (3, text("Tea")),
                (4, text("")),
            ]
        )]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// An inline string written as several runs reads as one text.
#[test]
fn an_inline_string_of_several_runs_reads_as_one_text() {
    let data = row(
        1,
        &[
            (
                "inlineStr",
                0,
                "<is><r><t>Sh</t></r><r><rPr><b/></rPr><t>op</t></r></is>",
            ),
            (
                "inlineStr",
                0,
                r#"<is><r><t xml:space="preserve">Tea </t></r><r><t>&amp; cake</t></r></is>"#,
            ),
        ],
    );
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(1, vec![(1, text("Shop")), (2, text("Tea & cake"))])]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// A shared formula follower read with `from` past the group's first cell still gives the formula
/// moved to its own cell.
#[test]
fn a_shared_formula_whose_master_is_outside_the_read_rows_reads_its_formula() {
    let data = [
        row(
            1,
            &[
                ("", 0, "<v>1</v>"),
                (
                    "",
                    0,
                    r#"<f t="shared" ref="B1:B4" si="0">A1*2</f><v>2</v>"#,
                ),
            ],
        ),
        row(
            2,
            &[
                ("", 0, "<v>2</v>"),
                ("", 0, r#"<f t="shared" si="0"/><v>4</v>"#),
            ],
        ),
        row(
            3,
            &[
                ("", 0, "<v>3</v>"),
                ("", 0, r#"<f t="shared" si="0"/><v>6</v>"#),
            ],
        ),
        row(
            4,
            &[
                ("", 0, "<v>4</v>"),
                ("", 0, r#"<f t="shared" si="0"/><v>8</v>"#),
            ],
        ),
    ]
    .concat();
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    let read_from = |from: u64, limit: Option<u64>| -> Vec<(u64, Value, Value)> {
        let batch = read.batch(
            Options {
                from: Some(from),
                limit,
                formulas: true,
                ..options("Shop")
            }
            .value(),
            10,
        );
        entries(field(&batch, "rows"))
            .into_iter()
            .map(|row| {
                let Value::Uint(number) = field(row, "number") else {
                    panic!("a row number is a uint");
                };
                let cell = entries(field(row, "cells"))[1];
                (
                    *number,
                    field(cell, "formula").clone(),
                    field(cell, "value").clone(),
                )
            })
            .collect()
    };
    assert_eq!(
        read_from(3, None),
        vec![
            (3, string("A3*2"), integer(6)),
            (4, string("A4*2"), integer(8)),
        ]
    );
    assert_eq!(read_from(2, Some(1)), vec![(2, string("A2*2"), integer(4))]);
    block_on(read.request.end()).expect("the request ends");
}

/// The flags the reader reads, a `t="b"` value, a row's `hidden` and the workbook's `date1904`,
/// read alike written as `1` and `true`, and as `0` and `false`.
#[test]
fn flags_written_as_numbers_or_words_read_alike() {
    let data = [
        row(
            1,
            &[
                ("b", 0, "<v>1</v>"),
                ("b", 0, "<v>true</v>"),
                ("b", 0, "<v>0</v>"),
                ("b", 0, "<v>false</v>"),
            ],
        ),
        r#"<row r="2" hidden="1"><c r="A2"><v>2</v></c></row>"#.to_owned(),
        r#"<row r="3" hidden="true"><c r="A3"><v>3</v></c></row>"#.to_owned(),
        r#"<row r="4" hidden="0"><c r="A4"><v>4</v></c></row>"#.to_owned(),
        r#"<row r="5" hidden="false"><c r="A5"><v>5</v></c></row>"#.to_owned(),
    ]
    .concat();
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    let boolean = |b: bool| shape(vec![("boolean", Value::Bool(b))]);
    let shown = read.all(
        &Options {
            skip_hidden: true,
            ..options("Shop")
        },
        10,
    );
    assert_eq!(
        shown,
        vec![
            (
                1,
                vec![
                    (1, boolean(true)),
                    (2, boolean(true)),
                    (3, boolean(false)),
                    (4, boolean(false)),
                ]
            ),
            (4, vec![(1, integer(4))]),
            (5, vec![(1, integer(5))]),
        ]
    );
    block_on(read.request.end()).expect("the request ends");

    // Style 1 is a date. Serial 1 is 1900-01-01, and 1904-01-02 in the 1904 system.
    for (flag, day) in [
        ("1", date(1904, 1, 2)),
        ("true", date(1904, 1, 2)),
        ("0", date(1900, 1, 1)),
        ("false", date(1900, 1, 1)),
    ] {
        let read = Read::open(package_with(
            &[sheet("Shop", row(1, &[("", 1, "<v>1</v>")]))],
            &[],
            &[],
            &format!(r#"<workbookPr date1904="{flag}"/>"#),
        ));
        assert_eq!(
            read.all(&options("Shop"), 10),
            vec![(1, vec![(1, shape(vec![("date", day)]))])],
            "date1904=\"{flag}\""
        );
        block_on(read.request.end()).expect("the request ends");
    }
}

/// `sheets()` lists the sheets in the workbook part's order, whatever the order and names of
/// their parts.
#[test]
fn sheets_are_listed_in_workbook_order_not_part_order() {
    let read = Read::open(bare_book(
        &[
            ("Blog", "worksheets/sheet2.xml"),
            ("Shop", "worksheets/sheet1.xml"),
        ],
        false,
        &[
            (
                "xl/worksheets/sheet1.xml",
                sheet_part(&row(1, &[("", 0, "<v>1</v>")])),
            ),
            (
                "xl/worksheets/sheet2.xml",
                sheet_part(&row(1, &[("", 0, "<v>2</v>")])),
            ),
        ],
    ));
    let listed: Vec<(Value, Value)> = entries(&read.call("readerSheets", vec![]))
        .into_iter()
        .map(|sheet| {
            (
                field(sheet, "name").clone(),
                field(sheet, "position").clone(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        vec![
            (string("Blog"), Value::Uint(0)),
            (string("Shop"), Value::Uint(1)),
        ]
    );
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(1, vec![(1, integer(1))])]
    );
    assert_eq!(
        read.all(&options("Blog"), 10),
        vec![(1, vec![(1, integer(2))])]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// Bytes before an xlsx's zip make `Reader::open` throw that the file is not a spreadsheet.
#[test]
fn bytes_before_the_zip_throw_that_it_is_not_a_spreadsheet() {
    let book = xlsx(&[sheet("Shop", row(1, &[("", 0, "<v>1</v>")]))], &[]);
    for junk in [&b"Shop export\n"[..], &[0u8; 512][..], &b"\xEF\xBB\xBF"[..]] {
        let mut bytes = junk.to_vec();
        bytes.extend_from_slice(&book);
        let err = open_failure(bytes, shipped());
        assert!(
            err.contains(
                "The file is not a spreadsheet. `Reader::open` reads xlsx, xlsm, xlsb, xls, ods \
                 and CSV files."
            ),
            "{err}"
        );
    }
    // The same workbook without the bytes reads.
    let read = Read::open(book);
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(1, vec![(1, integer(1))])]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// An xlsb of one sheet, `Shop`, whose sheet part is `sheet` as given, with no styles and no
/// shared strings.
fn xlsb_of_sheet(sheet: Vec<u8>) -> Vec<u8> {
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let package = "http://schemas.openxmlformats.org/package/2006/relationships";
    let mut book = record(153, &[0; 12]);
    let mut listed = 0u32.to_le_bytes().to_vec();
    listed.extend(1u32.to_le_bytes());
    listed.extend(wide("rId1"));
    listed.extend(wide("Shop"));
    book.extend(record(156, &listed));
    zip(&[
        ("[Content_Types].xml", b"<Types/>".to_vec()),
        (
            "_rels/.rels",
            format!(r#"<Relationships xmlns="{package}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.bin"/></Relationships>"#).into_bytes(),
        ),
        ("xl/workbook.bin", book),
        (
            "xl/_rels/workbook.bin.rels",
            format!(r#"<Relationships xmlns="{package}"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.bin"/></Relationships>"#).into_bytes(),
        ),
        ("xl/worksheets/sheet1.bin", sheet),
    ])
}

/// An xlsb sheet part that ends inside its last record, in the record's body or in its header,
/// throws. `an_xlsb_record_whose_length_lies_throws` in the hostile tests covers a length that
/// runs past the records after it.
#[test]
fn a_truncated_xlsb_record_throws() {
    let start = [
        record(145, &[]),
        binary_row(1, false),
        binary_cell(5, 0, 0, &1.5f64.to_le_bytes()),
    ]
    .concat();
    // The part ends after a whole record, with no end-of-data record, and reads.
    let read = Read::open(xlsb_of_sheet(start.clone()));
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(1, vec![(1, number(1.5))])]
    );
    block_on(read.request.end()).expect("the request ends");

    let mut cut_body = binary_cell(5, 1, 0, &2.5f64.to_le_bytes());
    cut_body.truncate(cut_body.len() - 3);
    for (what, cut) in [("body", cut_body), ("header", vec![0x05])] {
        let read = Read::open(xlsb_of_sheet([start.clone(), cut].concat()));
        let failed = read.failure("readerRows", vec![options("Shop").value(), Value::Uint(10)]);
        assert!(
            failed.contains("a worksheet ends inside a record"),
            "{what}: {failed}"
        );
        block_on(read.request.end()).expect("the request ends");
    }
}

/// One xls `FORMULA` record for the cell `row` and `column`, from 0, with the parsed formula
/// `tokens` and its extra data `extra` after it.
fn biff_formula_with(row: u16, column: u16, tokens: &[u8], extra: &[u8]) -> Vec<u8> {
    let mut body = [row.to_le_bytes(), column.to_le_bytes(), 0u16.to_le_bytes()].concat();
    body.extend(0f64.to_le_bytes());
    body.extend([0; 6]);
    body.extend(u16::try_from(tokens.len()).unwrap().to_le_bytes());
    body.extend_from_slice(tokens);
    body.extend_from_slice(extra);
    biff(0x0006, &body)
}

/// xls formulas read as their text: an array constant from the formula's extra data, a string
/// with a `"`, a reference to a deleted sheet, and a deleted cell on a sheet that exists.
#[test]
fn xls_formulas_with_an_array_constant_a_quote_and_a_deleted_sheet_read() {
    // The workbook itself as a `SUPBOOK`, and the `XTI`s `Lists` and a deleted sheet.
    let mut globals = biff(0x01AE, &[2, 0, 0x01, 0x04]);
    let xti = [2u16, 0, 1, 1, 0, 0xFFFF, 0xFFFF]
        .map(u16::to_le_bytes)
        .concat();
    globals.extend(biff(0x0017, &xti));
    let a1 = column_bits(0, true, true).to_le_bytes();
    // `{1,"a""b"}`: one row of two columns, the number 1 and the string `a"b`.
    let array = [&[0x60][..], &[0; 7]].concat();
    let mut array_extra = vec![1, 0, 0, 0x01];
    array_extra.extend(1f64.to_le_bytes());
    array_extra.extend([0x02, 3, 0, 0]);
    array_extra.extend(b"a\"b");
    let quote = [&[0x17, 5, 0][..], b"Sh\"op"].concat();
    let deleted = [&[0x3A, 1, 0, 0, 0][..], &a1].concat();
    let gone_cell = [0x3C, 0, 0, 0, 0, 0, 0].to_vec();
    let lists = [&[0x3A, 0, 0, 0, 0][..], &a1].concat();
    let shop = [
        biff_formula_with(3, 0, &array, &array_extra),
        biff_formula_with(3, 1, &quote, &[]),
        biff_formula_with(3, 2, &deleted, &[]),
        biff_formula_with(3, 3, &gone_cell, &[]),
        biff_formula_with(3, 4, &lists, &[]),
    ]
    .concat();
    let read = Read::open(xls_of(&globals, &shop));
    let batch = read.batch(
        Options {
            formulas: true,
            ..options("Shop")
        }
        .value(),
        10,
    );
    let row = entries(field(&batch, "rows"))
        .into_iter()
        .find(|row| field(row, "number") == &Value::Uint(4))
        .expect("row 4");
    let formulas: Vec<Value> = entries(field(row, "cells"))
        .into_iter()
        .map(|cell| field(cell, "formula").clone())
        .collect();
    assert_eq!(
        formulas,
        vec![
            string("{1,\"a\"\"b\"}"),
            string("\"Sh\"\"op\""),
            string("#REF!A1"),
            string("Lists!#REF!"),
            string("Lists!A1"),
        ]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// An RK value of 0.07, stored as the whole number 7 or the float 7 with the divide-by-100 flag,
/// reads as exactly 0.07 in xls and in xlsb.
#[test]
fn an_rk_value_of_0_07_reads_exactly() {
    // 7.0 is `0x401C_0000_0000_0000`, so its high 30 bits are the RK float.
    let as_int = (7u32 << 2) | 3;
    let as_float = 0x401C_0000u32 | 1;
    let rk = |column: u16, value: u32| {
        biff(
            0x027E,
            &[
                &3u16.to_le_bytes()[..],
                &column.to_le_bytes(),
                &0u16.to_le_bytes(),
                &value.to_le_bytes(),
            ]
            .concat(),
        )
    };
    let read = Read::open(xls_of(&[], &[rk(0, as_int), rk(1, as_float)].concat()));
    let rows = read.all(&options("Shop"), 10);
    let row = rows.iter().find(|(number, _)| *number == 4).expect("row 4");
    assert_eq!(row.1, vec![(1, number(0.07)), (2, number(0.07))]);
    block_on(read.request.end()).expect("the request ends");

    let data = [
        binary_row(1, false),
        binary_cell(2, 0, 0, &as_int.to_le_bytes()),
        binary_cell(2, 1, 0, &as_float.to_le_bytes()),
    ]
    .concat();
    let read = Read::open(xlsb(&data, &[]));
    assert_eq!(
        read.all(&options("Shop"), 10)[0],
        (1, vec![(1, number(0.07)), (2, number(0.07))])
    );
    block_on(read.request.end()).expect("the request ends");
}

/// An ods package with no `mimetype` part reads by its `content.xml`.
#[test]
fn an_ods_without_a_mimetype_reads() {
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content {ODS_NAMESPACES}><office:body><office:spreadsheet><table:table table:name="Shop"><table:table-row><table:table-cell office:value-type="string"><text:p>Tea</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="7"/></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"#
    );
    let read = Read::open(zip(&[
        ("META-INF/manifest.xml", b"<manifest:manifest/>".to_vec()),
        ("content.xml", content.into_bytes()),
    ]));
    assert_eq!(sizes(&read), vec![("Shop".to_owned(), 1, 2)]);
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(1, vec![(1, text("Tea")), (2, integer(7))])]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// An ods sheet whose name has a dot is listed and read by that name.
#[test]
fn an_ods_sheet_name_with_a_dot_reads() {
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content {ODS_NAMESPACES}><office:body><office:spreadsheet><table:table table:name="Shop.2024"><table:table-row><table:table-cell office:value-type="float" office:value="7"/></table:table-row></table:table><table:table table:name="Blog"><table:table-row><table:table-cell office:value-type="float" office:value="2"/></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"#
    );
    let read = Read::open(ods_of(&content, &[]));
    assert_eq!(
        sizes(&read),
        vec![("Shop.2024".to_owned(), 1, 1), ("Blog".to_owned(), 1, 1)]
    );
    assert_eq!(
        read.all(&options("Shop.2024"), 10),
        vec![(1, vec![(1, integer(7))])]
    );
    let missing = read.failure("readerRows", vec![options("Shop").value(), Value::Uint(10)]);
    assert!(missing.contains("no sheet named `Shop`"), "{missing}");
    block_on(read.request.end()).expect("the request ends");
}

/// An ods number style of three minimum integer digits displays 7 as `007`, with and without
/// `decimal-places`.
#[test]
fn an_ods_number_style_with_three_leading_zeros_formats_as_written() {
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content {ODS_NAMESPACES}><office:automatic-styles>
<number:number-style style:name="N3"><number:number number:min-integer-digits="3"/></number:number-style>
<number:number-style style:name="N4"><number:number number:decimal-places="0" number:min-integer-digits="3"/></number:number-style>
<style:style style:name="ce1" style:family="table-cell" style:data-style-name="N3"/>
<style:style style:name="ce2" style:family="table-cell" style:data-style-name="N4"/>
</office:automatic-styles><office:body><office:spreadsheet>
<table:table table:name="Shop"><table:table-row><table:table-cell table:style-name="ce1" office:value-type="float" office:value="7"/><table:table-cell table:style-name="ce2" office:value-type="float" office:value="7"/></table:table-row></table:table>
</office:spreadsheet></office:body></office:document-content>"#
    );
    let read = Read::open(ods_of(&content, &[]));
    let batch = read.batch(
        with(&options("Shop"), &[("textAll", Value::Bool(true))]),
        10,
    );
    let cells = entries(field(entries(field(&batch, "rows"))[0], "cells"));
    let shown: Vec<(&Value, &Value)> = cells
        .into_iter()
        .map(|cell| (field(cell, "display"), field(cell, "value")))
        .collect();
    assert_eq!(
        shown,
        vec![(&string("007"), &integer(7)), (&string("007"), &integer(7)),]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// A time of day with its milliseconds.
fn time_ms(hour: i64, minute: i64, second: i64, ms: i64) -> Value {
    core(
        "Core\\Time\\TimeOfDay",
        &[
            ("hour", hour),
            ("minute", minute),
            ("second", second),
            ("nanos", ms * 1_000_000),
        ],
    )
}

/// A date and time in no zone, as the reader gives it.
fn clock(day: Value, time: Value) -> Value {
    shape(vec![("day", day), ("clock", time)])
}

/// In a workbook with `date1904="1"`, serial 0 is 1904-01-01. A date, a date and time and a time
/// read counted from that day.
#[test]
fn dates_in_a_1904_workbook_read_as_their_days() {
    // Style 1 is a date, 2 a date and time, and 3 a time. 43844 is 2024-01-15 in the 1904
    // system, and 45306 is the same day in the 1900 system.
    let data = row(
        1,
        &[
            ("", 1, "<v>0</v>"),
            ("", 1, "<v>43844</v>"),
            ("", 2, "<v>43844.75</v>"),
            ("", 2, "<v>0.5</v>"),
            ("", 3, "<v>0.5208333333333334</v>"),
        ],
    );
    let read = Read::open(package_with(
        &[sheet("Shop", data)],
        &[],
        &[],
        r#"<workbookPr date1904="1"/>"#,
    ));
    assert_eq!(
        read.all(&options("Shop"), 10),
        vec![(
            1,
            vec![
                (1, shape(vec![("date", date(1904, 1, 1))])),
                (2, shape(vec![("date", date(2024, 1, 15))])),
                (3, clock(date(2024, 1, 15), time(18, 0, 0))),
                (4, clock(date(1904, 1, 1), time(12, 0, 0))),
                (5, shape(vec![("time", time(12, 30, 0))])),
            ]
        )]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// The reader gives a date and time as the clock time the file stores, in no zone. A time that a
/// daylight saving change skips or repeats in `Europe/Vienna` is given unchanged. The `zone` a
/// read names is applied after this, by `Core\Time\DateTime::withTime`.
#[test]
fn a_date_time_in_a_daylight_saving_gap_or_overlap_reads_as_one_instant() {
    // 2024-03-31 02:30 does not exist in Vienna, and 2024-10-27 02:30 happens twice.
    let gap = format!("<v>{}</v>", 45_382.0 + 2.5 / 24.0);
    let overlap = format!("<v>{}</v>", 45_592.0 + 2.5 / 24.0);
    let data = row(1, &[("", 2, &gap), ("", 2, &overlap)]);
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    assert_eq!(
        read.all(&options("Shop"), 10)[0].1,
        vec![
            (1, clock(date(2024, 3, 31), time(2, 30, 0))),
            (2, clock(date(2024, 10, 27), time(2, 30, 0))),
        ]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// A serial is rounded to the nearest millisecond, and the milliseconds are kept in the time.
#[test]
fn milliseconds_in_a_serial_read_into_the_time_of_day() {
    // 45,296,789 ms is 12:34:56.789.
    let exact = format!("<v>{}</v>", 45_296_789.0 / 86_400_000.0);
    let rounded_up = format!("<v>{}</v>", 45_296_789.6 / 86_400_000.0);
    let dated = format!("<v>{}</v>", 45_306.0 + 45_296_789.0 / 86_400_000.0);
    let next_day = format!("<v>{}</v>", 45_306.0 + 86_399_999.6 / 86_400_000.0);
    let data = row(
        1,
        &[
            ("", 3, &exact),
            ("", 3, &rounded_up),
            ("", 2, &dated),
            ("", 2, &next_day),
        ],
    );
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    assert_eq!(
        read.all(&options("Shop"), 10)[0].1,
        vec![
            (1, shape(vec![("time", time_ms(12, 34, 56, 789))])),
            (2, shape(vec![("time", time_ms(12, 34, 56, 790))])),
            (3, clock(date(2024, 1, 15), time_ms(12, 34, 56, 789))),
            // 23:59:59.9996 rounds to midnight of the next day.
            (4, clock(date(2024, 1, 16), time(0, 0, 0))),
        ]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// A cell with a percent format reads as its stored fraction. Its text shows the percent.
#[test]
fn a_percent_cell_reads_as_its_fraction() {
    // Style 1 is the built-in format 9, `0%`. Style 2 is the custom format `0.00%`.
    let styles = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<numFmts count="1"><numFmt numFmtId="164" formatCode="0.00%"/></numFmts>
<cellXfs count="3"><xf numFmtId="0"/><xf numFmtId="9" applyNumberFormat="1"/><xf numFmtId="164" applyNumberFormat="1"/></cellXfs>
</styleSheet>"#;
    let data = row(
        1,
        &[
            ("", 1, "<v>0.25</v>"),
            ("", 2, "<v>0.25</v>"),
            ("", 1, "<v>1</v>"),
        ],
    );
    let read = Read::open(package_styled(&[sheet("Shop", data)], &[], &[], "", styles));
    let batch = read.batch(
        with(&options("Shop"), &[("textAll", Value::Bool(true))]),
        10,
    );
    let cells = entries(field(entries(field(&batch, "rows"))[0], "cells"));
    let shown: Vec<(&Value, &Value)> = cells
        .into_iter()
        .map(|cell| (field(cell, "value"), field(cell, "display")))
        .collect();
    assert_eq!(
        shown,
        vec![
            (&number(0.25), &string("25%")),
            (&number(0.25), &string("25.00%")),
            (&integer(1), &string("100%")),
        ]
    );
    block_on(read.request.end()).expect("the request ends");
}

/// A formula with a text result stores it as `t="str"`. The stored result reads as that text,
/// with its leading zeros.
#[test]
fn a_cached_text_result_keeps_its_leading_zeros() {
    let data = row(
        1,
        &[
            ("str", 0, r#"<f>TEXT(123,"00000")</f><v>00123</v>"#),
            ("str", 0, "<f>B2&amp;\"\"</f><v>0.50</v>"),
        ],
    );
    let read = Read::open(xlsx(&[sheet("Shop", data)], &[]));
    assert_eq!(
        read.all(&options("Shop"), 10)[0].1,
        vec![(1, text("00123")), (2, text("0.50"))]
    );
    let batch = read.batch(
        Options {
            formulas: true,
            ..options("Shop")
        }
        .value(),
        10,
    );
    let first = entries(field(entries(field(&batch, "rows"))[0], "cells"))[0];
    assert_eq!(field(first, "value"), &text("00123"));
    assert_eq!(
        field(first, "formula"),
        &Value::String(r#"TEXT(123,"00000")"#.to_owned())
    );
    block_on(read.request.end()).expect("the request ends");
}
