use nvs_spreadsheet::eval::parse::Rect;
use nvs_spreadsheet::eval::{Book, Name, Table, Value};
use nvs_spreadsheet::read::CellError;

/// How many columns the cells of an input fill, from `A`.
const COLUMNS: u32 = 4;

/// The most cells and names of one input. Each formula may read every cell, so the work grows with
/// the square of this number.
const LINES: usize = 128;

/// Excel's longest text, in UTF-16 units.
const LONGEST: usize = 32_767;

/// A formula of an uploaded workbook must not panic when a program calls `evaluate`, whatever its
/// text is. The results must hold these properties. Each one is something an attacker could use:
///
/// - No computed text is longer than Excel's limit or the input, whichever is longer. Otherwise a
///   chain of cells that each double a text fills the memory.
/// - Every computed number is finite, because a program compares and adds it.
/// - The list of cells that were not computed has each of them, and no other. Otherwise a program
///   that rejects a workbook by the list accepts a value the file made up.
///
/// The input is one line per cell, along the rows of `A` to `D`. A line that starts with `=` is a
/// formula, `@name=text` defines a name, and any other line is a value. The table `Sales` covers
/// `A1:D4`, row 2 is hidden, and the sheet `Q1 sales` has two cells.
pub fn formulas(data: &[u8]) {
    let text = String::from_utf8_lossy(data);
    let (mut book, cells) = book(&text);
    let missed = book.evaluate();
    let most = LONGEST.max(text.len());
    let mut uncomputed = Vec::new();
    for &(row, col) in &cells {
        match book.computed(0, row, col) {
            None => uncomputed.push(format!("Sheet1!{}", Rect::cell(row, col).a1())),
            Some(Value::Number(n)) => assert!(n.is_finite(), "a formula gave {n}"),
            Some(Value::Text(t)) => {
                let units = t.encode_utf16().count();
                assert!(units <= most, "a formula gave a text of {units} units");
            }
            Some(_) => {}
        }
    }
    let listed: Vec<String> = missed.into_iter().map(|missed| missed.cell).collect();
    assert_eq!(listed, uncomputed, "the list names other cells");
}

/// The workbook an input describes, and the row and column of each formula cell on its first sheet.
pub(crate) fn book(text: &str) -> (Book, Vec<(u32, u32)>) {
    let mut book = Book::new();
    let sheet = book.sheet("Sheet1");
    let other = book.sheet("Q1 sales");
    book.set(other, 1, 1, Value::Number(12.5));
    book.set(other, 2, 1, Value::Text("north".to_owned()));
    book.hide_row(sheet, 2);
    let mut formulas = Vec::new();
    let mut columns = vec![String::new(); COLUMNS as usize];
    let mut at = 0;
    for line in text.split('\n').take(LINES) {
        if let Some((name, text)) = line.strip_prefix('@').and_then(|rest| rest.split_once('=')) {
            book.define(Name {
                name: name.to_owned(),
                sheet: None,
                text: text.to_owned(),
            });
            continue;
        }
        let row = at / COLUMNS + 1;
        let col = at % COLUMNS + 1;
        if line.starts_with('=') {
            book.formula(sheet, row, col, Some(line), Value::Blank);
            formulas.push((row, col));
        } else {
            if row == 1 {
                columns[at as usize] = line.to_owned();
            }
            book.set(sheet, row, col, value(line));
        }
        at += 1;
    }
    book.table(Table {
        name: "Sales".to_owned(),
        sheet: "Sheet1".to_owned(),
        rect: Rect {
            top: 1,
            left: 1,
            bottom: 4,
            right: COLUMNS,
        },
        header: true,
        totals: false,
        columns,
    });
    (book, formulas)
}

/// The value of a line that is not a formula.
fn value(line: &str) -> Value {
    match line {
        "" => Value::Blank,
        "TRUE" => Value::Bool(true),
        "FALSE" => Value::Bool(false),
        "#N/A" => Value::Error(CellError::NotAvailable),
        "#VALUE!" => Value::Error(CellError::Value),
        _ => match line.parse::<f64>() {
            Ok(n) if n.is_finite() => Value::Number(n),
            _ => Value::Text(line.to_owned()),
        },
    }
}
