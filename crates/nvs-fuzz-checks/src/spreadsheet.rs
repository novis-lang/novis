use nvs_spreadsheet::Error;
use nvs_spreadsheet::read::zip::Bound;
use nvs_spreadsheet::read::{Read, ReadOptions, ReadRow, Reader, SheetKind, Source};

/// The decompression bound each input is read under. It is far below the shipped one, so a small
/// input can reach each part of it.
pub(crate) const BOUND: Bound = Bound {
    bytes: 1 << 20,
    ratio: 100,
    streamed: 4 << 20,
};

/// How many sheets of an input are read, and how many rows of each.
const SHEETS: usize = 4;
const ROWS: u64 = 12;

/// The largest number of cells in merged ranges a read with `fill_merged` is tried on. A fill
/// copies a value into every cell of its range, which only the request's memory limit bounds.
const FILLED: u64 = 1 << 10;

/// The grid of Excel and of LibreOffice.
const MOST_ROWS: u64 = 1_048_576;
const MOST_COLUMNS: u64 = 16_384;

/// The bytes of a file as the source a program lends the reader.
pub(crate) struct File<'a>(pub(crate) &'a [u8]);

impl Source for File<'_> {
    fn size(&self) -> Result<u64, Error> {
        self.0.size()
    }

    fn range(&self, offset: u64, length: u64) -> Result<Vec<u8>, Error> {
        self.0.range(offset, length)
    }
}

/// The spreadsheet reader must not panic on any bytes: the zip, XML, xlsb record, compound file,
/// xls record, ods and VBA readers behind it included. A workbook it opens must hold these
/// properties. Each one is something an attacker could use:
///
/// - The shared strings and the pictures of a zip package that are held stay under the byte limit.
///   Past it, they are a decompression bomb.
/// - Each row has a larger number than the row before it, and no row is outside the grid. A row that
///   comes again keeps a program's loop running.
/// - No cell is outside the grid. A program that makes one array slot per column would take as much
///   memory as the file says.
/// - Every number is finite. A NaN is neither above nor below any limit a program compares it with.
/// - Rows read in batches of any size are the rows of one large batch, with every option. Otherwise
///   a check that reads a sheet and an import that reads it again could see different cells.
///
/// The input is the file. Formulas are read as text here, and [`Reader::evaluate`] is not called.
pub fn spreadsheet(data: &[u8]) {
    let file = File(data);
    let Ok(mut reader) = Reader::open(&file, BOUND) else {
        return;
    };
    let zip = data.starts_with(b"PK");
    let _ = reader.properties(&file);
    let _ = reader.macros(&file);
    let _ = reader.names(&file);
    if let Ok(strings) = reader.strings(&file) {
        assert!(
            strings.held() <= BOUND.bytes,
            "the shared strings hold {} bytes under a limit of {}",
            strings.held(),
            BOUND.bytes
        );
    }
    let Ok(sheets) = reader.sheets(&file) else {
        return;
    };
    for sheet in sheets.iter().take(SHEETS) {
        let name = &sheet.name;
        let _ = reader.links(&file, name);
        let _ = reader.notes(&file, name);
        let _ = reader.tables(&file, name);
        if let Ok(images) = reader.images(&file, name)
            && zip
        {
            let held: usize = images.iter().map(|image| image.image.len()).sum();
            assert!(
                held as u64 <= BOUND.bytes,
                "the pictures of {name:?} hold {held} bytes under a limit of {}",
                BOUND.bytes
            );
        }
        let merged = reader.merged(&file, name);
        if sheet.kind == SheetKind::Chartsheet {
            continue;
        }
        let filled = merged.is_ok_and(|ranges| {
            ranges
                .iter()
                .map(|range| {
                    let rows = range.last_row - range.first_row + 1;
                    rows * (range.last_column - range.first_column + 1)
                })
                .fold(0, u64::saturating_add)
                <= FILLED
        });
        let plain = ReadOptions {
            sheet: name.clone(),
            ..ReadOptions::default()
        };
        let _ = reader.header(&file, &plain);
        assert_batches(&mut reader, &file, &plain);
        assert_batches(
            &mut reader,
            &file,
            &ReadOptions {
                formulas: true,
                keep_empty_rows: true,
                fill_merged: filled,
                ..plain
            },
        );
    }
}

/// Asserts that the first [`ROWS`] rows are in the grid and in order, and that batches of one and
/// of five rows give the same rows as one batch.
fn assert_batches(reader: &mut Reader, file: &File<'_>, options: &ReadOptions) {
    let whole = rows(reader, file, options, ROWS);
    if let Ok(rows) = &whole {
        let mut last = 0;
        for row in rows {
            assert!(
                row.number > last && row.number <= MOST_ROWS,
                "row {} comes after row {last}",
                row.number
            );
            last = row.number;
            for cell in &row.cells {
                assert!(
                    (1..=MOST_COLUMNS).contains(&cell.column),
                    "row {} has a cell in column {}",
                    row.number,
                    cell.column
                );
                if let Some(Read::Number(number)) = &cell.value {
                    assert!(
                        number.is_finite(),
                        "row {} has a cell of {number}",
                        row.number
                    );
                }
            }
        }
    }
    for max in [1, 5] {
        let parts = rows(reader, file, options, max);
        assert_eq!(
            parts, whole,
            "batches of {max} give other rows than one batch"
        );
    }
}

/// The first [`ROWS`] rows, read from the sheet's start in batches of at most `max`, each batch from
/// one past the last row of the batch before, as `Reader.nvs` reads them.
fn rows(
    reader: &mut Reader,
    file: &File<'_>,
    options: &ReadOptions,
    max: u64,
) -> Result<Vec<ReadRow>, Error> {
    let mut out: Vec<ReadRow> = Vec::new();
    let mut options = options.clone();
    while (out.len() as u64) < ROWS {
        options.from = Some(out.last().map_or(1, |row| row.number + 1));
        let left = ROWS - out.len() as u64;
        let batch = reader.rows(file, &options, max.min(left))?;
        out.extend(batch.rows);
        if batch.done {
            break;
        }
    }
    Ok(out)
}
