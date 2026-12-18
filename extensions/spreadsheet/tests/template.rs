//! Template fill (`rule:core-classes/spreadsheet-template-fill`): a template built here part by
//! part, filled, and each part of the result read back as text.

use std::collections::BTreeMap;

use nvs_spreadsheet::read::Source;
use nvs_spreadsheet::read::zip::{Bound, Directory};
use nvs_spreadsheet::template::shift::{self, Shift};
use nvs_spreadsheet::template::{Placeholder, Template};
use nvs_zip_frame::{Archive, DEFAULT_LEVEL, Options};
use nvs_spreadsheet::{Date, Error, Value};

struct Bytes(Vec<u8>);

impl Source for Bytes {
    fn size(&self) -> Result<u64, Error> {
        self.0.as_slice().size()
    }

    fn range(&self, offset: u64, length: u64) -> Result<Vec<u8>, Error> {
        self.0.as_slice().range(offset, length)
    }
}

const STRINGS: [&str; 6] = [
    "Invoice {{number}}",
    "{{customer.name}}",
    "{{items.name}}",
    "{{items.qty}}",
    "Item",
    "Sum",
];

/// The invoice: a header with placeholders, the item row 5, and its sum on row 6.
const INVOICE: &str = concat!(
    r#"<row r="1" spans="1:4"><c r="A1" t="s"><v>0</v></c><c r="B1" s="1" t="s"><v>1</v></c></row>"#,
    r#"<row r="2"><c r="A2" s="3" t="inlineStr"><is><t>{{total}}</t></is></c><c r="B2" t="inlineStr"><is><t>{{note}}</t></is></c></row>"#,
    r#"<row r="4"><c r="A4" t="s"><v>4</v></c></row>"#,
    r#"<row r="5" ht="20" customHeight="1"><c r="A5" t="s"><v>2</v></c><c r="B5" s="1" t="s"><v>3</v></c><c r="D5" s="2"><f>B5*C5</f><v>0</v></c></row>"#,
    r#"<row r="6"><c r="A6" t="s"><v>5</v></c><c r="D6"><f>SUM(D5:D5)</f><v>0</v></c></row>"#,
    r#"<row r="7"><c r="A7"><f>D6+Summary!B2</f><v>0</v></c></row>"#,
);

/// A sheet with only fixed cells and one placeholder, for the parts copied as they are.
const PLAIN: &str = concat!(
    r#"<row r="1" spans="1:4"><c r="A1" t="s"><v>4</v></c><c r="B1" s="1" t="s"><v>1</v></c></row>"#,
    r#"<row r="5"><c r="D5" s="2"><f>B5*C5</f><v>0</v></c></row>"#,
    r#"<row r="6"><c r="D6"><f>SUM(D5:D5)</f><v>0</v></c></row>"#,
);

const SHEET_TAIL: &str = concat!(
    r#"<mergeCells count="1"><mergeCell ref="A6:C6"/></mergeCells>"#,
    r#"<conditionalFormatting sqref="D5:D6"><cfRule type="expression" dxfId="0" priority="1"><formula>D5&gt;100</formula></cfRule></conditionalFormatting>"#,
    r#"<dataValidations count="1"><dataValidation type="whole" sqref="B7"><formula1>0</formula1></dataValidation></dataValidations>"#,
    r#"<drawing r:id="rId1"/><tableParts count="1"><tablePart r:id="rId2"/></tableParts>"#,
    r#"<extLst><ext uri="{78C0D931-6437-407d-A8EE-F0AAD7539E65}" xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><x14:conditionalFormattings><x14:conditionalFormatting xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:cfRule type="expression" priority="2" id="{00000000-0000-0000-0000-000000000001}"><xm:f>A7&gt;D6</xm:f></x14:cfRule><xm:sqref>D5:D6 A7</xm:sqref></x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst></worksheet>"#,
);

fn sheet(rows: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><dimension ref="A1:D7"/><sheetData>{rows}</sheetData>{SHEET_TAIL}"#
    )
}

/// The sheet `Summary`'s rows: a formula over the invoice's sum, and a number.
const SUMMARY: &str = concat!(
    r#"<row r="1"><c r="B1"><f>Invoice!D6</f><v>0</v></c></row>"#,
    r#"<row r="2"><c r="B2"><v>10</v></c></row>"#,
);

/// A template with `rows` on the sheet `Invoice`, the defined names `names`, and a VBA project
/// when `macros` is true.
fn template(rows: &str, names: &str, macros: bool) -> Vec<u8> {
    template_with(rows, SUMMARY, names, macros)
}

/// A template as [`template`] makes it, with `summary` as the rows of the sheet `Summary`.
fn template_with(rows: &str, summary: &str, names: &str, macros: bool) -> Vec<u8> {
    let main = if macros {
        "application/vnd.ms-excel.sheet.macroEnabled.main+xml"
    } else {
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"
    };
    let vba_type = if macros {
        r#"<Default Extension="bin" ContentType="application/vnd.ms-office.vbaProject"/>"#
    } else {
        ""
    };
    let vba_rel = if macros {
        r#"<Relationship Id="rId9" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/>"#
    } else {
        ""
    };
    let strings: String = STRINGS
        .iter()
        .map(|s| format!("<si><t>{s}</t></si>"))
        .collect();
    let mut parts: Vec<(&str, String)> = vec![
        ("[Content_Types].xml", format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>{vba_type}<Override PartName="/xl/workbook.xml" ContentType="{main}"/><Override PartName="/xl/calcChain.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.calcChain+xml"/></Types>"#
        )),
        ("_rels/.rels", r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.to_owned()),
        ("xl/workbook.xml", format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Invoice" sheetId="1" r:id="rId1"/><sheet name="Summary" sheetId="2" r:id="rId2"/></sheets><definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">Invoice!$A$1:$D$8</definedName>{names}</definedNames><calcPr calcId="191029"/></workbook>"#
        )),
        ("xl/_rels/workbook.xml.rels", format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/><Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rId5" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/calcChain" Target="calcChain.xml"/>{vba_rel}</Relationships>"#
        )),
        ("xl/worksheets/sheet1.xml", sheet(rows)),
        ("xl/worksheets/_rels/sheet1.xml.rels", r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/></Relationships>"#.to_owned()),
        ("xl/worksheets/sheet2.xml", format!(r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{summary}</sheetData></worksheet>"#)),
        ("xl/sharedStrings.xml", format!(r#"<?xml version="1.0" encoding="UTF-8"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="6" uniqueCount="6">{strings}</sst>"#)),
        ("xl/styles.xml", r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cellXfs count="4"><xf/><xf/><xf/><xf/></cellXfs></styleSheet>"#.to_owned()),
        ("xl/tables/table1.xml", r#"<?xml version="1.0" encoding="UTF-8"?><table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="Items" displayName="Items" ref="A4:D5"><autoFilter ref="A4:D5"/><tableColumns count="4"><tableColumn id="1" name="Item"/><tableColumn id="2" name="Qty"/><tableColumn id="3" name="Price"/><tableColumn id="4" name="Total"/></tableColumns></table>"#.to_owned()),
        ("xl/drawings/drawing1.xml", r#"<?xml version="1.0" encoding="UTF-8"?><xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"><xdr:twoCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>7</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>4</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>12</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to></xdr:twoCellAnchor></xdr:wsDr>"#.to_owned()),
        ("xl/charts/chart1.xml", r#"<?xml version="1.0" encoding="UTF-8"?><c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart><c:plotArea><c:barChart><c:ser><c:val><c:numRef><c:f>Invoice!$D$5:$D$5</c:f></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#.to_owned()),
        ("xl/calcChain.xml", r#"<?xml version="1.0" encoding="UTF-8"?><calcChain xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><c r="D5" i="1"/></calcChain>"#.to_owned()),
    ];
    if macros {
        parts.push(("xl/vbaProject.bin", "not really a VBA project".to_owned()));
    }
    let mut archive = Archive::new(Options::reproducible());
    for (name, text) in &parts {
        archive.begin(name, DEFAULT_LEVEL, None).unwrap();
        archive.write(text.as_bytes()).unwrap();
        archive.end().unwrap();
    }
    archive.close().unwrap();
    archive.take()
}

/// Every part of the zip `bytes`, by name, as text.
fn parts(bytes: &[u8]) -> BTreeMap<String, String> {
    let source = Bytes(bytes.to_vec());
    let directory = Directory::read(&source, Bound::default()).unwrap();
    directory
        .entries()
        .iter()
        .map(|entry| {
            let text = String::from_utf8(directory.whole(&source, entry).unwrap()).unwrap();
            (entry.name.clone(), text)
        })
        .collect()
}

fn text(value: &str) -> Option<Value> {
    Some(Value::Text(value.to_owned()))
}

fn values(pairs: &[(&str, Option<Value>)]) -> Vec<Placeholder> {
    pairs
        .iter()
        .map(|(path, value)| ((*path).to_owned(), value.clone()))
        .collect()
}

fn header() -> Vec<Placeholder> {
    values(&[
        ("number", Some(Value::Integer(42))),
        ("customer.name", text("Shop")),
        ("total", Some(Value::Number(12.5))),
        ("note", text("=1+1")),
    ])
}

fn item(index: usize) -> Vec<Placeholder> {
    values(&[
        ("name", text(&format!("Item {index}"))),
        ("qty", Some(Value::Integer(index as i64))),
    ])
}

/// Fills `template` and returns the whole file: `lists` each with its items, in batches of 10.
fn fill(
    template: &[u8],
    sets: &[(&str, Option<Value>)],
    placeholders: Vec<Placeholder>,
    lists: &[(&str, Vec<Vec<Placeholder>>)],
) -> Result<Vec<u8>, Error> {
    let source = Bytes(template.to_vec());
    let mut filled = Template::open(&source, Bound::default())?;
    for (address, value) in sets {
        filled.set(address, value.clone())?;
    }
    let names: Vec<String> = lists.iter().map(|(name, _)| (*name).to_owned()).collect();
    let (mut out, order) = filled.fill(placeholders, &names)?;
    for name in order {
        let (_, items) = lists.iter().find(|(list, _)| *list == name).unwrap();
        for batch in items.chunks(10) {
            out.extend(filled.items(&name, batch.to_vec())?);
        }
    }
    let finished = filled.finish(&source)?;
    out.extend(finished.data);
    assert_eq!(out.len() as u64, finished.size);
    Ok(out)
}

fn invoice(items: usize) -> BTreeMap<String, String> {
    let items = (1..=items).map(item).collect();
    let out = fill(
        &template(INVOICE, "", false),
        &[],
        header(),
        &[("items", items)],
    )
    .unwrap();
    parts(&out)
}

#[test]
fn every_part_but_the_filled_cells_is_copied_unchanged() {
    let before = parts(&template(PLAIN, "", false));
    let out = fill(&template(PLAIN, "", false), &[], header(), &[]).unwrap();
    let after = parts(&out);
    assert!(!after.contains_key("xl/calcChain.xml"));
    for (name, text) in &before {
        match name.as_str() {
            "xl/calcChain.xml" => {}
            "[Content_Types].xml" | "xl/_rels/workbook.xml.rels" => {
                assert!(!after[name].contains("calcChain"), "{name}");
            }
            // The workbook recalculates on open, and is otherwise unchanged.
            "xl/workbook.xml" => {
                assert_eq!(
                    after[name],
                    text.replace(
                        "calcId=\"191029\"",
                        "calcId=\"191029\" fullCalcOnLoad=\"1\""
                    )
                );
            }
            "xl/worksheets/sheet1.xml" => {
                let filled = text.replace(
                    r#"<c r="B1" s="1" t="s"><v>1</v></c>"#,
                    r#"<c r="B1" s="1" t="inlineStr"><is><t>Shop</t></is></c>"#,
                );
                assert_eq!(after[name], filled);
            }
            _ => assert_eq!(&after[name], text, "{name}"),
        }
    }
}

#[test]
fn a_lone_placeholder_keeps_the_value_type_and_text_around_it_makes_text() {
    let sheet = &invoice(1)["xl/worksheets/sheet1.xml"];
    assert!(
        sheet.contains(r#"<c r="A1" t="inlineStr"><is><t>Invoice 42</t></is></c>"#),
        "{sheet}"
    );
    assert!(
        sheet.contains(r#"<c r="A2" s="3"><v>12.5</v></c>"#),
        "{sheet}"
    );
    assert!(sheet.contains(r#"<c r="B5" s="1"><v>1</v></c>"#), "{sheet}");

    let dated = fill(
        &template(PLAIN, "", false),
        &[],
        values(&[(
            "customer.name",
            Some(Value::Date(Date {
                year: 2024,
                month: 3,
                day: 1,
            })),
        )]),
        &[],
    )
    .unwrap();
    let sheet = &parts(&dated)["xl/worksheets/sheet1.xml"];
    assert!(
        sheet.contains(r#"<c r="B1" s="4"><v>45352</v></c>"#),
        "{sheet}"
    );
    let empty = fill(
        &template(PLAIN, "", false),
        &[],
        values(&[("customer.name", None)]),
        &[],
    )
    .unwrap();
    assert!(parts(&empty)["xl/worksheets/sheet1.xml"].contains(r#"<c r="B1" s="1"/>"#));
}

#[test]
fn a_value_beginning_with_equals_stays_text() {
    let sheet = &invoice(1)["xl/worksheets/sheet1.xml"];
    assert!(
        sheet.contains(r#"<c r="B2" t="inlineStr"><is><t>=1+1</t></is></c>"#),
        "{sheet}"
    );
}

#[test]
fn a_placeholder_the_data_lacks_throws_naming_it_and_its_cell() {
    let missing = values(&[("number", Some(Value::Integer(1)))]);
    let err = fill(
        &template(INVOICE, "", false),
        &[],
        missing,
        &[("items", vec![item(1)])],
    )
    .unwrap_err();
    let Error::Invalid(message) = err else {
        panic!("{err:?}")
    };
    assert!(
        message.contains("`{{customer.name}}`") && message.contains("`Invoice!B1`"),
        "{message}"
    );

    let err = fill(
        &template(INVOICE, "", false),
        &[],
        header(),
        &[("items", vec![values(&[("name", text("x"))])])],
    )
    .unwrap_err();
    let Error::Invalid(message) = err else {
        panic!("{err:?}")
    };
    assert!(
        message.contains("`{{items.qty}}`") && message.contains("`Invoice!B5`"),
        "{message}"
    );
}

#[test]
fn a_list_placeholder_repeats_its_row_with_its_style() {
    let sheet = &invoice(3)["xl/worksheets/sheet1.xml"];
    for row in 5..=7 {
        let index = row - 4;
        assert!(sheet.contains(&format!(r#"<row r="{row}" ht="20" customHeight="1"><c r="A{row}" t="inlineStr"><is><t>Item {index}</t></is></c><c r="B{row}" s="1"><v>{index}</v></c><c r="D{row}" s="2"><f>B{row}*C{row}</f><v>0</v></c></row>"#)), "{sheet}");
    }
    assert!(sheet.contains(r#"<row r="4"><c r="A4" t="s"><v>4</v></c></row>"#));
    assert!(
        sheet.contains(r#"<row r="8"><c r="A8" t="s"><v>5</v></c><c r="D8"><f>SUM(D5:D7)</f>"#),
        "{sheet}"
    );
    assert!(!sheet.contains("<dimension"));
}

#[test]
fn a_defined_name_repeats_a_block_of_rows() {
    let rows = concat!(
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>Lines</t></is></c></row>"#,
        r#"<row r="5"><c r="A5" t="inlineStr"><is><t>{{lines.name}}</t></is></c></row>"#,
        r#"<row r="6"><c r="B6" t="inlineStr"><is><t>{{lines.note}}</t></is></c></row>"#,
        r#"<row r="7"><c r="A7"><f>COUNTA(A5:A6)</f></c></row>"#,
    );
    let names = r#"<definedName name="lines">Invoice!$A$5:$B$6</definedName>"#;
    let lines = (1..=2)
        .map(|i| {
            values(&[
                ("name", text(&format!("Line {i}"))),
                ("note", text(&format!("Note {i}"))),
            ])
        })
        .collect();
    let out = fill(
        &template(rows, names, false),
        &[],
        vec![],
        &[("lines", lines)],
    )
    .unwrap();
    let parts = parts(&out);
    let sheet = &parts["xl/worksheets/sheet1.xml"];
    assert!(
        sheet.contains(concat!(
            r#"<row r="5"><c r="A5" t="inlineStr"><is><t>Line 1</t></is></c></row>"#,
            r#"<row r="6"><c r="B6" t="inlineStr"><is><t>Note 1</t></is></c></row>"#,
            r#"<row r="7"><c r="A7" t="inlineStr"><is><t>Line 2</t></is></c></row>"#,
            r#"<row r="8"><c r="B8" t="inlineStr"><is><t>Note 2</t></is></c></row>"#,
            r#"<row r="9"><c r="A9"><f>COUNTA(A5:A8)</f></c></row>"#,
        )),
        "{sheet}"
    );
    assert!(
        parts["xl/workbook.xml"]
            .contains(r#"<definedName name="lines">Invoice!$A$5:$B$8</definedName>"#)
    );
}

#[test]
fn a_list_inside_a_list_throws() {
    let rows = r#"<row r="5"><c r="A5" t="inlineStr"><is><t>{{orders.id}}</t></is></c><c r="B5" t="inlineStr"><is><t>{{lines.id}}</t></is></c></row>"#;
    let err = fill(
        &template(rows, "", false),
        &[],
        vec![],
        &[("orders", vec![]), ("lines", vec![])],
    )
    .unwrap_err();
    let Error::Invalid(message) = err else {
        panic!("{err:?}")
    };
    assert!(
        message.contains("`lines`") && message.contains("`orders`") && message.contains("inside"),
        "{message}"
    );

    let names = r#"<definedName name="orders">Invoice!$A$4:$B$6</definedName>"#;
    let err = fill(
        &template(rows.replace("orders.id", "x").as_str(), names, false),
        &[],
        vec![],
        &[("orders", vec![]), ("lines", vec![])],
    )
    .unwrap_err();
    let Error::Invalid(message) = err else {
        panic!("{err:?}")
    };
    assert!(
        message.contains("`lines` is inside the list `orders`"),
        "{message}"
    );
}

#[test]
fn rows_below_a_block_move_with_every_part_that_points_at_them() {
    let parts = invoice(3);
    let sheet = &parts["xl/worksheets/sheet1.xml"];
    assert!(
        sheet.contains(r#"<row r="9"><c r="A9"><f>D8+Summary!B2</f>"#),
        "{sheet}"
    );
    assert!(sheet.contains(r#"<mergeCell ref="A8:C8"/>"#));
    assert!(sheet.contains(r#"<conditionalFormatting sqref="D5:D8"><cfRule type="expression" dxfId="0" priority="1"><formula>D5&gt;100</formula>"#), "{sheet}");
    assert!(sheet.contains(r#"<dataValidation type="whole" sqref="B9">"#));
    assert!(parts["xl/worksheets/sheet2.xml"].contains("<f>Invoice!D8</f>"));
    assert!(
        parts["xl/workbook.xml"].contains(r#"localSheetId="0">Invoice!$A$1:$D$10</definedName>"#)
    );
    assert!(parts["xl/workbook.xml"].contains(r#"fullCalcOnLoad="1""#));
    let drawing = &parts["xl/drawings/drawing1.xml"];
    assert!(
        drawing.contains("<xdr:row>9</xdr:row>") && drawing.contains("<xdr:row>14</xdr:row>"),
        "{drawing}"
    );
    assert!(!parts.contains_key("xl/calcChain.xml"));
}

#[test]
fn lists_on_two_sheets_each_repeat_and_shift_every_reference_to_their_sheet() {
    // `Summary` repeats row 3 for `lines`, below the formula over the invoice's sum.
    let summary = concat!(
        r#"<row r="1"><c r="B1"><f>Invoice!D6</f><v>0</v></c></row>"#,
        r#"<row r="2"><c r="B2"><v>10</v></c></row>"#,
        r#"<row r="3"><c r="A3" t="inlineStr"><is><t>{{lines.label}}</t></is></c><c r="B3" t="inlineStr"><is><t>{{lines.amount}}</t></is></c></row>"#,
        r#"<row r="4"><c r="B4"><f>SUM(B3:B3)</f><v>0</v></c></row>"#,
    );
    let line = |at: i64| {
        values(&[
            ("label", text(&format!("Line {at}"))),
            ("amount", Some(Value::Integer(at))),
        ])
    };
    // The first run has the invoice name only a `Summary` row above its block, so the invoice
    // streams. The second adds a row naming the sum below it, so the invoice waits for `lines`.
    let names_the_sum = r#"<row r="8"><c r="A8"><f>Summary!B4</f><v>0</v></c></row>"#;
    for invoice_rows in [INVOICE.to_owned(), format!("{INVOICE}{names_the_sum}")] {
        let source = template_with(&invoice_rows, summary, "", false);
        let template = Bytes(source.clone());
        let mut filled = Template::open(&template, Bound::default()).unwrap();
        let lists = ["lines".to_owned(), "items".to_owned()];
        let (_, order) = filled.fill(header(), &lists).unwrap();
        assert_eq!(order, ["items", "lines"]);
        let out = fill(
            &source,
            &[],
            header(),
            &[
                ("lines", (1..=2).map(line).collect()),
                ("items", (1..=3).map(item).collect()),
            ],
        )
        .unwrap();
        let parts = parts(&out);
        let invoice = &parts["xl/worksheets/sheet1.xml"];
        assert!(invoice.contains("<f>SUM(D5:D7)</f>"), "{invoice}");
        assert!(
            invoice.contains(r#"<c r="A9"><f>D8+Summary!B2</f>"#),
            "{invoice}"
        );
        if invoice_rows.len() > INVOICE.len() {
            assert!(
                invoice.contains(r#"<c r="A10"><f>Summary!B5</f>"#),
                "{invoice}"
            );
        }
        let summary = &parts["xl/worksheets/sheet2.xml"];
        assert!(summary.contains("<f>Invoice!D8</f>"), "{summary}");
        assert!(summary.contains(r#"<c r="A4" t="inlineStr">"#), "{summary}");
        assert!(summary.contains("Line 2"), "{summary}");
        assert!(
            summary.contains(r#"<c r="B5"><f>SUM(B3:B4)</f>"#),
            "{summary}"
        );
        assert!(
            parts["xl/workbook.xml"]
                .contains(r#"localSheetId="0">Invoice!$A$1:$D$10</definedName>"#)
        );
    }
}

#[test]
fn a_shared_formula_in_a_repeated_row_gets_its_own_group_per_copy() {
    // Row 5 shares `B5*C5` over D5:E5 as group 0, and row 7 shares `A6` over B7:C7 as group 3.
    let rows = INVOICE
        .replace(
            r#"<c r="D5" s="2"><f>B5*C5</f><v>0</v></c>"#,
            r#"<c r="D5" s="2"><f t="shared" ref="D5:E5" si="0">B5*C5</f><v>0</v></c><c r="E5"><f t="shared" si="0"/><v>0</v></c>"#,
        )
        .replace(
            r#"<c r="A7"><f>D6+Summary!B2</f><v>0</v></c>"#,
            r#"<c r="A7"><f>D6+Summary!B2</f><v>0</v></c><c r="B7"><f t="shared" ref="B7:C7" si="3">A6</f><v>0</v></c><c r="C7"><f t="shared" si="3"/><v>0</v></c>"#,
        );
    let items = (1..=3).map(item).collect();
    let out = fill(
        &template(&rows, "", false),
        &[],
        header(),
        &[("items", items)],
    )
    .unwrap();
    let sheet = &parts(&out)["xl/worksheets/sheet1.xml"];
    // The first copy keeps group 0, and each later copy takes the next free number.
    for (row, group) in [(5, 0), (6, 4), (7, 5)] {
        let master = format!(
            r#"<c r="D{row}" s="2"><f t="shared" ref="D{row}:E{row}" si="{group}">B{row}*C{row}</f>"#
        );
        let follower = format!(r#"<c r="E{row}"><f t="shared" si="{group}"/>"#);
        assert!(
            sheet.contains(&master) && sheet.contains(&follower),
            "{sheet}"
        );
    }
    // A group below the block moves with its rows and keeps its number.
    assert!(
        sheet.contains(r#"<c r="B9"><f t="shared" ref="B9:C9" si="3">A8</f>"#)
            && sheet.contains(r#"<c r="C9"><f t="shared" si="3"/>"#),
        "{sheet}"
    );
}

#[test]
fn an_x14_conditional_format_moves_with_its_rows() {
    let sheet = &invoice(3)["xl/worksheets/sheet1.xml"];
    assert!(sheet.contains("<xm:f>A9&gt;D8</xm:f>"), "{sheet}");
    assert!(sheet.contains("<xm:sqref>D5:D8 A9</xm:sqref>"), "{sheet}");
}

#[test]
fn a_nul_in_a_filled_value_is_escaped_as_every_written_cell_is() {
    // `note` fills B2 with a NUL, text that looks like an escape, and a carriage return.
    let data = header()
        .into_iter()
        .map(|(path, value)| match path.as_str() {
            "note" => (path, text("a\0b_x0041_\r")),
            _ => (path, value),
        })
        .collect();
    let out = fill(
        &template(INVOICE, "", false),
        &[],
        data,
        &[("items", vec![item(1)])],
    )
    .unwrap();
    let sheet = &parts(&out)["xl/worksheets/sheet1.xml"];
    assert!(
        sheet.contains(r#"<c r="B2" t="inlineStr"><is><t xml:space="preserve">a_x0000_b_x005F_x0041__x000D_</t></is></c>"#),
        "{sheet}"
    );
}

/// The message of the error `result` holds.
fn invalid_message<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Invalid(message)) => message,
        other => panic!("{other:?}"),
    }
}

/// The zip `bytes` with the part `name` replaced by `text`.
fn replaced(bytes: &[u8], name: &str, text: &str) -> Vec<u8> {
    let mut archive = Archive::new(Options::reproducible());
    for (part, old) in parts(bytes) {
        archive.begin(&part, DEFAULT_LEVEL, None).unwrap();
        let new = if part == name { text } else { old.as_str() };
        archive.write(new.as_bytes()).unwrap();
        archive.end().unwrap();
    }
    archive.close().unwrap();
    archive.take()
}

#[test]
fn a_flat_key_and_a_nested_path_to_the_same_name_throw() {
    // The Novis half sends `'customer.name'` and `customer` → `name` as two values for one path.
    let mut data = header();
    data.push(("customer.name".to_owned(), text("Other")));
    let source = Bytes(template(PLAIN, "", false));
    let mut filled = Template::open(&source, Bound::default()).unwrap();
    let message = invalid_message(filled.fill(data, &[]));
    assert!(message.contains("`{{customer.name}}`"), "{message}");
}

#[test]
fn a_date_into_a_cell_with_no_date_format_gets_its_types_format() {
    let date = || {
        Some(Value::Date(Date {
            year: 2024,
            month: 3,
            day: 1,
        }))
    };
    // No style of the template shows a date. A1 has no style, so it copies entry 0; B1 copies
    // entry 1. A date and a duration each add their format once.
    let out = fill(
        &template(PLAIN, "", false),
        &[
            ("A1", Some(Value::Duration(90 * 60 * 1_000_000_000))),
            ("Summary!B2", date()),
        ],
        values(&[("customer.name", date())]),
        &[],
    )
    .unwrap();
    let after = parts(&out);
    let sheet = &after["xl/worksheets/sheet1.xml"];
    assert!(
        sheet.contains(r#"<c r="A1" s="4"><v>0.0625</v></c>"#),
        "{sheet}"
    );
    assert!(
        sheet.contains(r#"<c r="B1" s="5"><v>45352</v></c>"#),
        "{sheet}"
    );
    let summary = &after["xl/worksheets/sheet2.xml"];
    assert!(
        summary.contains(r#"<c r="B2" s="6"><v>45352</v></c>"#),
        "{summary}"
    );
    assert_eq!(
        after["xl/styles.xml"],
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
            r#"<numFmts count="2"><numFmt numFmtId="164" formatCode="[h]:mm:ss"/><numFmt numFmtId="165" formatCode="yyyy-mm-dd"/></numFmts>"#,
            r#"<cellXfs count="7"><xf/><xf/><xf/><xf/>"#,
            r#"<xf numFmtId="164" applyNumberFormat="1"/><xf numFmtId="165" applyNumberFormat="1"/><xf numFmtId="165" applyNumberFormat="1"/>"#,
            r#"</cellXfs></styleSheet>"#,
        )
    );

    // B1's style shows a date already, so it keeps its style. A1 gets a new entry, and the
    // format's id follows the template's highest.
    let dated = replaced(
        &template(PLAIN, "", false),
        "xl/styles.xml",
        r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="1"><numFmt numFmtId="170" formatCode="dd.mm.yyyy"/></numFmts><cellXfs count="2"><xf numFmtId="0" applyNumberFormat="0"/><xf numFmtId="170" applyNumberFormat="1"/></cellXfs></styleSheet>"#,
    );
    let out = fill(
        &dated,
        &[("A1", date())],
        values(&[("customer.name", date())]),
        &[],
    )
    .unwrap();
    let after = parts(&out);
    let sheet = &after["xl/worksheets/sheet1.xml"];
    assert!(
        sheet.contains(r#"<c r="A1" s="2"><v>45352</v></c>"#),
        "{sheet}"
    );
    assert!(
        sheet.contains(r#"<c r="B1" s="1"><v>45352</v></c>"#),
        "{sheet}"
    );
    let styles = &after["xl/styles.xml"];
    assert!(
        styles.contains(r#"<numFmts count="2"><numFmt numFmtId="170" formatCode="dd.mm.yyyy"/><numFmt numFmtId="171" formatCode="yyyy-mm-dd"/></numFmts>"#),
        "{styles}"
    );
    assert!(
        styles.contains(r#"<cellXfs count="3"><xf numFmtId="0" applyNumberFormat="0"/><xf numFmtId="170" applyNumberFormat="1"/><xf numFmtId="171" applyNumberFormat="1"/></cellXfs>"#),
        "{styles}"
    );
}

#[test]
fn a_missing_placeholder_throws_at_fill_whatever_the_sheet_holds() {
    // A sheet with no list: `fill` itself throws.
    let source = Bytes(template(PLAIN, "", false));
    let mut filled = Template::open(&source, Bound::default()).unwrap();
    let message = invalid_message(filled.fill(values(&[("number", Some(Value::Integer(1)))]), &[]));
    assert!(
        message.contains("`{{customer.name}}`") && message.contains("`Invoice!B1`"),
        "{message}"
    );

    // A placeholder on a sheet after the list's sheet throws at `fill` too, before any byte.
    let summary = concat!(
        r#"<row r="1"><c r="B1"><f>Invoice!D6</f><v>0</v></c></row>"#,
        r#"<row r="3"><c r="A3" t="inlineStr"><is><t>{{late}}</t></is></c></row>"#,
    );
    let source = Bytes(template_with(INVOICE, summary, "", false));
    let mut filled = Template::open(&source, Bound::default()).unwrap();
    let message = invalid_message(filled.fill(header(), &["items".to_owned()]));
    assert!(
        message.contains("`{{late}}`") && message.contains("`Summary!A3`"),
        "{message}"
    );

    // With `late` in the data, `fill` passes. A list's own placeholders are checked as its
    // items are written.
    let mut filled = Template::open(&source, Bound::default()).unwrap();
    let mut data = header();
    data.push(("late".to_owned(), text("x")));
    assert!(filled.fill(data, &["items".to_owned()]).is_ok());
}

#[test]
fn the_same_list_named_twice_throws_naming_it() {
    let source = Bytes(template(INVOICE, "", false));
    let mut filled = Template::open(&source, Bound::default()).unwrap();
    let message = invalid_message(filled.fill(header(), &["items".to_owned(), "items".to_owned()]));
    assert!(
        message.contains("`items`") && message.contains("twice"),
        "{message}"
    );
}

#[test]
fn items_for_a_list_the_fill_did_not_return_throw_naming_it() {
    let source = Bytes(template(INVOICE, "", false));
    let mut filled = Template::open(&source, Bound::default()).unwrap();
    let (_, order) = filled.fill(header(), &["items".to_owned()]).unwrap();
    assert_eq!(order, ["items"]);
    let message = invalid_message(filled.items("lines", vec![item(1)]));
    assert!(message.contains("`lines`"), "{message}");
}

#[test]
fn a_range_over_the_template_row_grows_with_the_block() {
    let hundred = invoice(100);
    assert!(hundred["xl/worksheets/sheet1.xml"].contains("<f>SUM(D5:D104)</f>"));
    assert!(
        hundred["xl/tables/table1.xml"].contains(r#"ref="A4:D104"><autoFilter ref="A4:D104"/>"#)
    );
    assert!(hundred["xl/charts/chart1.xml"].contains("<c:f>Invoice!$D$5:$D$104</c:f>"));

    // A formula above the block that names its rows: the sheet waits for every item.
    let above = INVOICE.replace(
        r#"<row r="4">"#,
        r#"<row r="3"><c r="D3"><f>SUM(D5:D5)+D6</f></c></row><row r="4">"#,
    );
    let items = (1..=25).map(item).collect();
    let out = fill(
        &template(&above, "", false),
        &[],
        header(),
        &[("items", items)],
    )
    .unwrap();
    let sheet = &parts(&out)["xl/worksheets/sheet1.xml"];
    assert!(sheet.contains("<f>SUM(D5:D29)+D30</f>"), "{sheet}");
    assert!(sheet.contains(r#"<row r="29" ht="20""#) && sheet.contains("<f>SUM(D5:D29)</f>"));
}

#[test]
fn the_shifter_moves_every_a1_reference_form_and_nothing_else() {
    let shifts = [Shift {
        sheet: "Data".to_owned(),
        top: 5,
        bottom: 5,
        delta: 10,
        copy: None,
    }];
    let cases = [
        ("A1+A6", "A1+A16"),
        ("$A$6*$B6", "$A$16*$B16"),
        ("SUM(A5:B6)", "SUM(A5:B16)"),
        ("SUM(A5:A5)", "SUM(A5:A15)"),
        ("A5", "A5"),
        ("SUM(6:7)", "SUM(16:17)"),
        ("SUM($6:$6)", "SUM($16:$16)"),
        ("SUM(C:D)", "SUM(C:D)"),
        ("Data!A6", "Data!A16"),
        ("'Data'!A6+'It''s'!A6", "'Data'!A16+'It''s'!A6"),
        ("Other!A6", "Other!A6"),
        ("\"A6\"&A6", "\"A6\"&A16"),
        ("LOG10(A6)", "LOG10(A16)"),
        ("Items[A6]+TAX1_RATE+A6", "Items[A6]+TAX1_RATE+A16"),
        ("1.5*A7", "1.5*A17"),
        ("Jan:Mar!A6", "Jan:Mar!A6"),
    ];
    for (before, after) in cases {
        assert_eq!(shift::apply(before, "Data", &shifts), after, "{before}");
    }
    assert_eq!(shift::apply("A6+Data!A6", "Other", &shifts), "A6+Data!A16");
    let copy = [Shift {
        copy: Some(3),
        ..shifts[0].clone()
    }];
    assert_eq!(shift::apply("A5*$A$5+A9", "Data", &copy), "A8*$A$5+A19");
}

#[test]
fn set_writes_one_cell_by_address() {
    let sets = [
        ("Summary!B2", Some(Value::Integer(99))),
        ("C1", text("Paid")),
        ("Invoice!E9", Some(Value::Boolean(true))),
    ];
    let out = fill(&template(PLAIN, "", false), &sets, header(), &[]).unwrap();
    let parts = parts(&out);
    assert!(parts["xl/worksheets/sheet2.xml"].contains(r#"<c r="B2"><v>99</v></c>"#));
    let sheet = &parts["xl/worksheets/sheet1.xml"];
    assert!(
        sheet.contains(r#"<c r="C1" t="inlineStr"><is><t>Paid</t></is></c></row>"#),
        "{sheet}"
    );
    assert!(
        sheet.contains(r#"<row r="9"><c r="E9" t="b"><v>1</v></c></row></sheetData>"#),
        "{sheet}"
    );

    let source = Bytes(template(PLAIN, "", false));
    let mut filled = Template::open(&source, Bound::default()).unwrap();
    assert!(
        matches!(filled.set("Nowhere!A1", None), Err(Error::Invalid(m)) if m.contains("`Nowhere`"))
    );
}

#[test]
fn an_xlsm_template_gives_xlsx_without_its_macros() {
    let out = fill(&template(PLAIN, "", true), &[], header(), &[]).unwrap();
    let parts = parts(&out);
    assert!(!parts.keys().any(|name| name.contains("vbaProject")));
    let types = &parts["[Content_Types].xml"];
    assert!(
        !types.contains("vbaProject") && !types.contains("macroEnabled"),
        "{types}"
    );
    assert!(types.contains("spreadsheetml.sheet.main+xml"));
    assert!(!parts["xl/_rels/workbook.xml.rels"].contains("vbaProject"));
}

#[test]
fn two_fills_of_equal_input_are_byte_equal() {
    let once = fill(
        &template(INVOICE, "", false),
        &[],
        header(),
        &[("items", (1..=30).map(item).collect())],
    )
    .unwrap();
    let twice = fill(
        &template(INVOICE, "", false),
        &[],
        header(),
        &[("items", (1..=30).map(item).collect())],
    )
    .unwrap();
    assert_eq!(once, twice);
}

/// The zip `bytes` with each `(name, text)` in `changes` replacing its part, or added.
fn with_parts(bytes: &[u8], changes: &[(&str, String)]) -> Vec<u8> {
    let mut all = parts(bytes);
    for (name, text) in changes {
        all.insert((*name).to_owned(), text.clone());
    }
    let mut archive = Archive::new(Options::reproducible());
    for (part, text) in all {
        archive.begin(&part, DEFAULT_LEVEL, None).unwrap();
        archive.write(text.as_bytes()).unwrap();
        archive.end().unwrap();
    }
    archive.close().unwrap();
    archive.take()
}

/// The invoice template's `Invoice` sheet with `extra` before its drawing, and its relationships
/// with `rels` added.
fn invoice_with(extra: &str, rels: &str, more: &[(&str, String)]) -> BTreeMap<String, String> {
    let base = template(INVOICE, "", false);
    let sheet = sheet(INVOICE).replace("<drawing ", &format!("{extra}<drawing "));
    let rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/>{rels}</Relationships>"#
    );
    let mut changes = vec![
        ("xl/worksheets/sheet1.xml", sheet),
        ("xl/worksheets/_rels/sheet1.xml.rels", rels),
    ];
    changes.extend(more.iter().cloned());
    let items = (1..=3).map(item).collect();
    let out = fill(
        &with_parts(&base, &changes),
        &[],
        header(),
        &[("items", items)],
    )
    .unwrap();
    parts(&out)
}

#[test]
fn notes_page_breaks_and_link_locations_move_with_their_rows() {
    // Three items add two rows below row 5, so row 7 becomes row 9.
    let extra = concat!(
        r#"<hyperlinks><hyperlink ref="A7" location="Invoice!A6" display="Sum"/><hyperlink ref="B7" location="'Invoice'!B7"/><hyperlink ref="C7" location="Summary!A6"/></hyperlinks>"#,
        r#"<rowBreaks count="1" manualBreakCount="1"><brk id="6" max="16383" man="1"/></rowBreaks>"#,
        r#"<colBreaks count="1" manualBreakCount="1"><brk id="6" max="1048575" man="1"/></colBreaks>"#,
        r#"<legacyDrawing r:id="rId3"/>"#,
    );
    let rels = concat!(
        r#"<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/>"#,
        r#"<Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/>"#,
    );
    let comments = r#"<?xml version="1.0" encoding="UTF-8"?><comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><authors><author>Shop</author></authors><commentList><comment ref="A7" authorId="0"><text><t>Check</t></text></comment><comment ref="A1" authorId="0"><text><t>Top</t></text></comment></commentList></comments>"#;
    let vml = r##"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:x="urn:schemas-microsoft-com:office:excel"><v:shape type="#_x0000_t202"><x:ClientData ObjectType="Note"><x:Anchor>1, 15, 6, 2, 3, 15, 10, 16</x:Anchor><x:Row>6</x:Row><x:Column>0</x:Column></x:ClientData></v:shape></xml>"##;
    let out = invoice_with(
        extra,
        rels,
        &[
            ("xl/comments1.xml", comments.to_owned()),
            ("xl/drawings/vmlDrawing1.vml", vml.to_owned()),
        ],
    );
    let sheet = &out["xl/worksheets/sheet1.xml"];
    assert!(
        sheet.contains(r#"<hyperlink ref="A9" location="Invoice!A8" display="Sum"/>"#)
            && sheet.contains(r#"<hyperlink ref="B9" location="'Invoice'!B9"/>"#)
            && sheet.contains(r#"<hyperlink ref="C9" location="Summary!A6"/>"#),
        "{sheet}"
    );
    // A row break moves with the row after it, and a column break stays.
    assert!(
        sheet.contains(r#"<rowBreaks count="1" manualBreakCount="1"><brk id="8" max="16383""#)
            && sheet
                .contains(r#"<colBreaks count="1" manualBreakCount="1"><brk id="6" max="1048575""#),
        "{sheet}"
    );
    let comments = &out["xl/comments1.xml"];
    assert!(
        comments.contains(r#"<comment ref="A9" authorId="0">"#)
            && comments.contains(r#"<comment ref="A1" authorId="0">"#),
        "{comments}"
    );
    let vml = &out["xl/drawings/vmlDrawing1.vml"];
    assert!(
        vml.contains("<x:Anchor>1, 15, 8, 2, 3, 15, 12, 16</x:Anchor><x:Row>8</x:Row>"),
        "{vml}"
    );
}

#[test]
fn threaded_comments_and_pivot_references_move_with_their_rows() {
    let rels = concat!(
        r#"<Relationship Id="rId3" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" Target="../threadedComments/threadedComment1.xml"/>"#,
        r#"<Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable" Target="../pivotTables/pivotTable1.xml"/>"#,
    );
    let threaded = r#"<?xml version="1.0" encoding="UTF-8"?><ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments"><threadedComment ref="A7" dT="2024-01-15T10:00:00.00" personId="{00000000-0000-0000-0000-000000000001}" id="{00000000-0000-0000-0000-000000000002}"><text>Check</text></threadedComment></ThreadedComments>"#;
    let pivot = r#"<?xml version="1.0" encoding="UTF-8"?><pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="Pivot" cacheId="1"><location ref="A10:B12" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/></pivotTableDefinition>"#;
    let cache = r#"<?xml version="1.0" encoding="UTF-8"?><pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cacheSource type="worksheet"><worksheetSource ref="A4:D6" sheet="Invoice"/></cacheSource></pivotCacheDefinition>"#;
    let other = r#"<?xml version="1.0" encoding="UTF-8"?><pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cacheSource type="worksheet"><worksheetSource ref="A4:D6" sheet="Summary"/></cacheSource></pivotCacheDefinition>"#;
    let out = invoice_with(
        "",
        rels,
        &[
            (
                "xl/threadedComments/threadedComment1.xml",
                threaded.to_owned(),
            ),
            ("xl/pivotTables/pivotTable1.xml", pivot.to_owned()),
            ("xl/pivotCache/pivotCacheDefinition1.xml", cache.to_owned()),
            ("xl/pivotCache/pivotCacheDefinition2.xml", other.to_owned()),
        ],
    );
    let threaded = &out["xl/threadedComments/threadedComment1.xml"];
    assert!(
        threaded.contains(r#"<threadedComment ref="A9" "#),
        "{threaded}"
    );
    let pivot = &out["xl/pivotTables/pivotTable1.xml"];
    assert!(pivot.contains(r#"<location ref="A12:B14" "#), "{pivot}");
    let cache = &out["xl/pivotCache/pivotCacheDefinition1.xml"];
    assert!(
        cache.contains(r#"<worksheetSource ref="A4:D8" sheet="Invoice"/>"#),
        "{cache}"
    );
    let other = &out["xl/pivotCache/pivotCacheDefinition2.xml"];
    assert!(
        other.contains(r#"<worksheetSource ref="A4:D6" sheet="Summary"/>"#),
        "{other}"
    );
}

#[test]
fn a_shared_formula_group_across_the_repeated_block_is_written_unshared() {
    // E4 shares `D3` over E4:E6, so E5 is `D4` and E6 is `D5`. The block is row 5.
    let rows = INVOICE
        .replace(
            r#"<row r="4"><c r="A4" t="s"><v>4</v></c></row>"#,
            r#"<row r="4"><c r="A4" t="s"><v>4</v></c><c r="E4"><f t="shared" ref="E4:E6" si="1">D3</f><v>0</v></c></row>"#,
        )
        .replace(
            r#"<f>B5*C5</f><v>0</v></c></row>"#,
            r#"<f>B5*C5</f><v>0</v></c><c r="E5"><f t="shared" si="1"/><v>0</v></c></row>"#,
        )
        .replace(
            r#"<f>SUM(D5:D5)</f><v>0</v></c></row>"#,
            r#"<f>SUM(D5:D5)</f><v>0</v></c><c r="E6"><f t="shared" si="1"/><v>0</v></c></row>"#,
        );
    let items = (1..=3).map(item).collect();
    let out = fill(
        &template(&rows, "", false),
        &[],
        header(),
        &[("items", items)],
    )
    .unwrap();
    let sheet = &parts(&out)["xl/worksheets/sheet1.xml"];
    // The first copy of E5 still reads `D4`, as sharing gives it, inside the group's range.
    // Every other follower would read the wrong row from E4, so it has its own formula.
    for cell in [
        r#"<c r="E4"><f t="shared" ref="E4:E6" si="1">D3</f>"#,
        r#"<c r="E5"><f t="shared" si="1"/>"#,
        r#"<c r="E6"><f>D4</f>"#,
        r#"<c r="E7"><f>D4</f>"#,
        r#"<c r="E8"><f>D5</f>"#,
    ] {
        assert!(sheet.contains(cell), "{cell} in {sheet}");
    }
}

#[test]
fn a_filled_template_always_recalculates_on_load() {
    let base = template(INVOICE, "", false);
    let workbook = parts(&base)["xl/workbook.xml"].replace(
        r#"<calcPr calcId="191029"/>"#,
        r#"<calcPr calcId="191029" fullCalcOnLoad="0"/>"#,
    );
    let out = fill(
        &replaced(&base, "xl/workbook.xml", &workbook),
        &[],
        header(),
        &[("items", vec![item(1)])],
    )
    .unwrap();
    let workbook = &parts(&out)["xl/workbook.xml"];
    assert!(
        workbook.contains(r#"<calcPr calcId="191029" fullCalcOnLoad="1"/>"#),
        "{workbook}"
    );
    let plain = &invoice(1)["xl/workbook.xml"];
    assert!(
        plain.contains(r#"<calcPr calcId="191029" fullCalcOnLoad="1"/>"#),
        "{plain}"
    );
}

#[test]
fn an_external_reference_is_never_shifted() {
    let shifts = [Shift {
        sheet: "Data".to_owned(),
        top: 5,
        bottom: 5,
        delta: 10,
        copy: None,
    }];
    let cases = [
        ("[1]Data!A6+A6", "[1]Data!A6+A16"),
        ("SUM([1]Data!A6:A7)*A6", "SUM([1]Data!A6:A7)*A16"),
        ("'[Book.xlsx]Data'!A6+A6", "'[Book.xlsx]Data'!A6+A16"),
        (
            "SUM('[Book.xlsx]Data'!$A$6:A7)",
            "SUM('[Book.xlsx]Data'!$A$6:A7)",
        ),
    ];
    for (before, after) in cases {
        assert_eq!(shift::apply(before, "Data", &shifts), after, "{before}");
    }
}

#[test]
fn a_lower_case_reference_in_a_template_formula_is_shifted() {
    let shifts = [Shift {
        sheet: "Data".to_owned(),
        top: 5,
        bottom: 5,
        delta: 10,
        copy: None,
    }];
    assert_eq!(
        shift::apply("a6+$b$6+sum(a5:b6)+log10(c6)", "Data", &shifts),
        "a16+$b$16+sum(a5:b16)+log10(c16)"
    );
    // Row 7's `d6` is the sum row, which three items move to row 8.
    let rows = INVOICE.replace("<f>D6+Summary!B2</f>", "<f>d6+Summary!b2</f>");
    let out = fill(
        &template(&rows, "", false),
        &[],
        header(),
        &[("items", (1..=3).map(item).collect())],
    )
    .unwrap();
    let sheet = &parts(&out)["xl/worksheets/sheet1.xml"];
    assert!(sheet.contains("<f>d8+Summary!b2</f>"), "{sheet}");
}

#[test]
fn relative_and_quoted_sheet_names_are_shifted() {
    let on = |sheet: &str| {
        [Shift {
            sheet: sheet.to_owned(),
            top: 5,
            bottom: 5,
            delta: 10,
            copy: None,
        }]
    };
    let shop = on("Shop");
    let cases = [
        ("A6", "A16"),
        ("Shop!A6", "Shop!A16"),
        ("'Shop'!A6", "'Shop'!A16"),
        ("shop!$A$6", "shop!$A$16"),
        ("SUM('Shop'!A5:A5)", "SUM('Shop'!A5:A15)"),
        ("'Shop Data'!A6", "'Shop Data'!A6"),
        ("Other!A6", "Other!A6"),
    ];
    for (before, after) in cases {
        assert_eq!(shift::apply(before, "Shop", &shop), after, "{before}");
    }
    assert_eq!(
        shift::apply("A6+'Shop'!A6", "Other", &shop),
        "A6+'Shop'!A16"
    );
    assert_eq!(
        shift::apply("A6+'Shop Data'!$A$6+Shop!A6", "Shop Data", &on("Shop Data")),
        "A16+'Shop Data'!$A$16+Shop!A6"
    );

    // The filled sheet is named `Shop Data`, so every reference to it needs quotes.
    let summary = concat!(
        r#"<row r="1"><c r="B1"><f>'Shop Data'!D6</f><v>0</v></c></row>"#,
        r#"<row r="2"><c r="B2"><v>10</v></c></row>"#,
        r#"<row r="3"><c r="B3"><f>SUM('Shop Data'!D5:D5)+Shop!D6</f><v>0</v></c></row>"#,
    );
    let rows = INVOICE.replace(
        "<f>D6+Summary!B2</f>",
        "<f>D6+'Shop Data'!D6+'Summary'!B2</f>",
    );
    let base = template_with(&rows, summary, "", false);
    let workbook = parts(&base)["xl/workbook.xml"]
        .replace(r#"name="Invoice""#, r#"name="Shop Data""#)
        .replace(">Invoice!$A$1:$D$8<", ">'Shop Data'!$A$1:$D$8<");
    let out = fill(
        &replaced(&base, "xl/workbook.xml", &workbook),
        &[],
        header(),
        &[("items", (1..=3).map(item).collect())],
    )
    .unwrap();
    let parts = parts(&out);
    let sheet = &parts["xl/worksheets/sheet1.xml"];
    assert!(
        sheet.contains("<f>D8+'Shop Data'!D8+'Summary'!B2</f>"),
        "{sheet}"
    );
    let summary = &parts["xl/worksheets/sheet2.xml"];
    assert!(
        summary.contains("<f>'Shop Data'!D8</f>")
            && summary.contains("<f>SUM('Shop Data'!D5:D7)+Shop!D6</f>"),
        "{summary}"
    );
    let workbook = &parts["xl/workbook.xml"];
    assert!(
        workbook.contains(r#"localSheetId="0">'Shop Data'!$A$1:$D$10</definedName>"#),
        "{workbook}"
    );
}

#[test]
fn a_quoted_sheet_name_that_looks_like_a_cell_is_not_shifted_as_a_cell() {
    let on = |sheet: &str| {
        [Shift {
            sheet: sheet.to_owned(),
            top: 5,
            bottom: 5,
            delta: 10,
            copy: None,
        }]
    };
    // The filled sheet is `Data`: a sheet named like a cell is another sheet, and stays.
    let data = on("Data");
    let cases = [
        ("'A1'!B6", "'A1'!B6"),
        ("'R2C3'!B6+B6", "'R2C3'!B6+B16"),
        ("'A6'!A6", "'A6'!A6"),
        ("SUM('A6'!A5:A6)*A6", "SUM('A6'!A5:A6)*A16"),
    ];
    for (before, after) in cases {
        assert_eq!(shift::apply(before, "Data", &data), after, "{before}");
    }
    // The filled sheet is named `A6`: only the cell part after `!` moves.
    let a6 = on("A6");
    let cases = [
        ("'A6'!A6", "'A6'!A16"),
        ("'a6'!B6:B7", "'a6'!B16:B17"),
        ("'A6'!A5", "'A6'!A5"),
        ("A6", "A6"),
    ];
    for (before, after) in cases {
        assert_eq!(shift::apply(before, "Data", &a6), after, "{before}");
    }
    assert_eq!(shift::apply("A6+'A1'!A6", "A6", &a6), "A16+'A1'!A6");

    // In a fill, the sheet `Summary` is renamed `A6`, and the invoice is the filled sheet.
    let rows = INVOICE.replace("<f>D6+Summary!B2</f>", "<f>D6+'A6'!D6</f>");
    let base = template(&rows, "", false);
    let workbook = parts(&base)["xl/workbook.xml"].replace(r#"name="Summary""#, r#"name="A6""#);
    let out = fill(
        &replaced(&base, "xl/workbook.xml", &workbook),
        &[],
        header(),
        &[("items", (1..=3).map(item).collect())],
    )
    .unwrap();
    let parts = parts(&out);
    let sheet = &parts["xl/worksheets/sheet1.xml"];
    assert!(sheet.contains("<f>D8+'A6'!D6</f>"), "{sheet}");
    let summary = &parts["xl/worksheets/sheet2.xml"];
    assert!(summary.contains("<f>Invoice!D8</f>"), "{summary}");
}

/// Every part of the zip `bytes`, by name, as its bytes.
fn binary_parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let source = Bytes(bytes.to_vec());
    let directory = Directory::read(&source, Bound::default()).unwrap();
    directory
        .entries()
        .iter()
        .map(|entry| (entry.name.clone(), directory.whole(&source, entry).unwrap()))
        .collect()
}

#[test]
fn media_header_images_and_note_drawings_are_copied_unchanged() {
    // The image bytes are not UTF-8, as a real image's are not.
    let png: Vec<u8> = vec![
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0xff, 0xfe, 0x80,
        0x00,
    ];
    let header_vml = r##"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office"><o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="2"/></o:shapelayout><v:shape id="CH" o:spid="_x0000_s2049" type="#_x0000_t75" style="position:absolute;margin-left:0;margin-top:0;width:96pt;height:48pt;z-index:1"><v:imagedata o:relid="rId1" o:title="logo"/><o:lock v:ext="edit" rotation="t"/></v:shape></xml>"##;
    let header_rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/image1.png"/></Relationships>"#;
    // A note on A1, above the repeated row 5: its rows 0 to 3 do not move.
    let note_vml = r##"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:x="urn:schemas-microsoft-com:office:excel"><v:shape type="#_x0000_t202"><x:ClientData ObjectType="Note"><x:Anchor>1, 15, 0, 2, 3, 15, 3, 16</x:Anchor><x:Row>0</x:Row><x:Column>0</x:Column></x:ClientData></v:shape></xml>"##;
    let comments = r#"<?xml version="1.0" encoding="UTF-8"?><comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><authors><author>Shop</author></authors><commentList><comment ref="A1" authorId="0"><text><t>Top</t></text></comment></commentList></comments>"#;
    let extra = concat!(
        r#"<headerFooter><oddHeader>&amp;C&amp;G</oddHeader></headerFooter>"#,
        r#"<legacyDrawing r:id="rId3"/><legacyDrawingHF r:id="rId5"/>"#,
    );
    let sheet_rels = concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/>"#,
        r#"<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/>"#,
        r#"<Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/>"#,
        r#"<Relationship Id="rId5" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vmlDrawing2.vml"/>"#,
        r#"</Relationships>"#,
    );
    let mut all = binary_parts(&template(INVOICE, "", false));
    let added: [(&str, Vec<u8>); 7] = [
        (
            "xl/worksheets/sheet1.xml",
            sheet(INVOICE)
                .replace("<drawing ", &format!("{extra}<drawing "))
                .into_bytes(),
        ),
        (
            "xl/worksheets/_rels/sheet1.xml.rels",
            sheet_rels.as_bytes().to_vec(),
        ),
        ("xl/comments1.xml", comments.as_bytes().to_vec()),
        ("xl/drawings/vmlDrawing1.vml", note_vml.as_bytes().to_vec()),
        (
            "xl/drawings/vmlDrawing2.vml",
            header_vml.as_bytes().to_vec(),
        ),
        (
            "xl/drawings/_rels/vmlDrawing2.vml.rels",
            header_rels.as_bytes().to_vec(),
        ),
        ("xl/media/image1.png", png.clone()),
    ];
    for (name, bytes) in &added {
        all.insert((*name).to_owned(), bytes.clone());
    }
    let mut archive = Archive::new(Options::reproducible());
    for (name, bytes) in &all {
        archive.begin(name, DEFAULT_LEVEL, None).unwrap();
        archive.write(bytes).unwrap();
        archive.end().unwrap();
    }
    archive.close().unwrap();
    let out = fill(
        &archive.take(),
        &[],
        header(),
        &[("items", (1..=3).map(item).collect())],
    )
    .unwrap();
    let after = binary_parts(&out);
    for name in [
        "xl/media/image1.png",
        "xl/drawings/vmlDrawing1.vml",
        "xl/drawings/vmlDrawing2.vml",
        "xl/drawings/_rels/vmlDrawing2.vml.rels",
        "xl/comments1.xml",
    ] {
        assert_eq!(after.get(name), all.get(name), "{name}");
    }
    let sheet = String::from_utf8(after["xl/worksheets/sheet1.xml"].clone()).unwrap();
    assert!(sheet.contains(extra), "{sheet}");
    let rels = String::from_utf8(after["xl/worksheets/_rels/sheet1.xml.rels"].clone()).unwrap();
    assert!(
        rels.contains(r#"Id="rId5""#) && rels.contains("vmlDrawing2.vml"),
        "{rels}"
    );
}
