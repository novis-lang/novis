`Reader::open($source)` reads a `Core\Bytes::Source`: `bytes` the program holds, a `Core\IO\File` it
opened, an upload's `Core\Request\Part` or the request's `Core\Request\BodyStream`. xlsx and xlsb are
read as a stream of byte ranges, so a 100 MB file never enters the guest whole; xlsm, xls and ods
are read whole, and CSV goes to `Core\Csv::rows`.

**How the guest reads a range.** Every reader call lends the source as a `mixed` value, and the guest
reads ranges of it through a host import, an accessor of the `value` handle that returns the bytes at
an offset and length of the lent source. The source is lent by number and never copied as it
crosses. The host serves each range through `nvs_stdlib::extension_source_range`, a byte source of
its own per read: from the program's own `bytes`, from the file with the handle's position put back,
or from a part or body stream, which the first range holds whole under `[limits] request_body`, so
later ranges cost no wire read. It reads between two polls of the call, and gives at most 1 MiB
per range. The guest keeps a read-ahead
buffer, reads the zip directory from the end, and inflates each part as it parses it. The import
grants nothing: it reads only what the program lent to this call, and the handle stops being valid
when the call returns (`rule:packaging/values-cross-as-handles`), so the source is lent again on every
call. This is chosen against a pull loop in the Novis half, in which the guest would return "bytes
needed at offset N, length L" and the Novis code would read them and call again, for two reasons. On
request latency, the import costs one host call per read-ahead block and runs no Novis code between
them, where the pull loop costs a guest return, a Novis read and a guest call for every block. And
the parsers read synchronously, the readers of the whole formats included, and a pull loop would
need every parser rewritten as a resumable state machine.

**A reader reads only the file it opened.** `readerOpen` keeps the source's size and a 64-bit
FNV-1a hash of its first and last 512 bytes, and every other reader export checks them first
(`extensions/spreadsheet/src/read/mod.rs`'s `Reader::check`). Another source, or a file changed on
disk since the open, throws `LogicError`. A zip keeps its directory at its end and a compound file
its header at its start, so a replaced workbook changes its size or one of its ends. Cost: two
reads of 512 bytes per call, on a call that reads at least a batch of rows or a part. `readerRows`
with `max` 0 throws `LogicError`. `properties()` reads its parts at its first call and keeps them,
so they count against the byte bound once. Memory: the properties' text, per reader.

**Formats** are told apart by their bytes: a zip is xlsx or xlsm when its workbook part is XML,
xlsb when it is `xl/workbook.bin`, and ods when it has a `content.xml` and no workbook part. An OLE
compound file is xls. Other bytes are CSV when they are text: they start with a UTF-8 or UTF-16
byte order mark, `csv`'s `charset` names their charset, or their first 4 KiB have no NUL byte and no
control character but tab, line feed, form feed and carriage return. Anything else throws
`ParseError`, naming the formats the reader reads. CSV bytes that start with a UTF-32 byte order mark
throw `ParseError` when no `charset` is given, and CSV bytes that are not valid UTF-8 throw
`ParseError` naming the `charset` option; the first 4 KiB are judged at the open and the rest as
`Core\Csv::rows` reads them. When no `separator` is given, a first CSV line that is exactly `sep=` and one character,
which Excel writes and reads, sets the separator and is not a row; a line end or the quote is no
separator, so such a line is a row. Cost: one check of the first line per CSV open. An encrypted
file throws `RuntimeError` ("This file is encrypted with a password. Encrypted
files are not supported."): an xlsx saved with a password, which is a compound file with an
`EncryptedPackage` stream, and an xls with a `FILEPASS` record. No cipher text is decoded. Every XML
part of a zip package is UTF-8: a part whose first bytes are a UTF-16 or UTF-32 byte order mark or a
NUL, or whose declaration names another encoding, throws `ParseError` naming the part, and a
declared US-ASCII reads, because ASCII is UTF-8 (`extensions/spreadsheet/src/read/xml.rs`'s
`encoding`). Cost: one copy of 256 bytes per XML part. xls holds at most 65,536 rows, and an xls from
Excel 95 or earlier, BIFF5 and before, throws naming it. An xlsm's macros are listed by `macros()`
and never run: the VBA project's `dir` stream is decompressed and its module names read, and no
module's code is read. An xls's project is its `_VBA_PROJECT_CUR` storage, and an xlsm's is the part
the workbook's relationships name, or `xl/vbaProject.bin` when none does, so a file never hides one.

**xls and ods are read whole** when the reader opens: the file is held in the guest, and every
sheet's rows with it. An xls's formulas are decoded from their tokens when the file opens, as
**Formulas from every format** below says. An ods stores a formula as OpenFormula text, which the
reader translates to A1 text (`extensions/spreadsheet/src/openformula.rs`), so its cell gives a
`Formula` as an xlsx cell does; a formula the translator cannot read gives none. An ods cell carries its
type in its own attributes, and a time value in it reads as a `TimeOfDay` under 24 hours and a
`Duration` from 24 hours on. A date with a UTC offset reads as the clock time it was written with,
in `zone`; the offset is dropped, as an xlsx `t="d"` cell's `Z` is. A `void` cell reads as `null`,
and a string cell's `office:string-value`, when it has one, is its text. Otherwise the text is its
paragraphs, one line each, an empty `<text:p/>` included; white space follows ODF 1.2 part 1
§ 6.1.2: a run of it inside a paragraph is one space, none starts a paragraph, and white space
between the elements of a cell is layout and not text. A row or a cell with a repeat count is that many, an empty one costs
nothing, and a repeat past the grid throws. A repeated row with a value is kept once with its
count, and the cursor gives each copy as it reaches it, so it costs one row of memory however far it
repeats. An ods cell's `text` is rendered under the file's own
`number:*-style`, which the reader translates to a format code
(`extensions/spreadsheet/src/read/ods_styles.rs`), found through the cell's style, its row's or
its column's default style, and each style's parents. A `number:number` with no `decimal-places`
shows no decimals when it gives `min-integer-digits` or `grouping`, so `000` keeps its leading
zeros; with neither it is `General`. An Excel code cannot show "at least three whole digits and
the decimals `General` would", so a fraction under such a style is rounded in its `text` and kept
whole in its value.

**`rows($sheet, {...})`** takes the sheet by name or by position from 0 and yields one `Row` per row:
its `number` is the **row number in the file**, and its `values` the row's array. The row number is
not the `foreach` key, because a cursor carries no key (`rule:iteration/foreach-subjects`), and a
generator yields a class and not a shape. The generator reads each batch the engine returns and
yields its rows, so a read holds one batch at a time.

| Option | Default | What it does |
|---|---|---|
| `header` | `false` | `true` reads the first row with a value at or after `from` as the header; an `int` names the header's row number. The values are then keyed by header text |
| `from` | the first row | the first row number to read |
| `limit` | none | the most rows to yield |
| `columns` | every column | `['A:C', 'F']` |
| `zone` | `'UTC'` | the zone a read `DateTime` is in |
| `text` | none | the columns, by header or letter, that read as their displayed text; `true` for all |
| `formulas` | `false` | `true` reads a formula cell as its `Formula` |
| `emptyRows` | `'skip'` | `'keep'` yields an empty row. A row with no cell is empty; a formula cell with no cached value is a cell, which reads as `null`, or as its `Formula` with `cached` `null` under `formulas: true` |
| `merged` | `'first'` | `'fill'` gives every cell of a merged range its value |
| `hidden` | `'read'` | `'skip'` leaves hidden rows out |
| `locale` | `'en'` | the separators and the month and day names `text` renders with. A tag whose language the reader has no names for throws `LogicError` naming it. The built-in formats 14 and 22 render as Excel shows them in en-US, `m/d/yyyy` and `m/d/yyyy h:mm`, whatever the locale: Excel is the reference, and SheetJS's `m/d/yy` is not |

**Merged ranges.** `merged($sheet)` gives a sheet's ranges as A1 text, `'A1:C2'`, in the file's
order. An xlsx or xlsb sheet lists them after its rows, so the call reads the sheet's part to its
end; an xls or ods has them from the open. Without a fill, a range's value is in its top-left cell
only. **`merged: 'fill'` reads the ranges before the first row**, at that one more pass over the
part, and gives every cell of a range the top-left value, the cells outside `columns` dropped after.
A filled cell in a `text` column reads as the top-left cell's displayed text.
A row the file does not write is yielded when it lies in a range below its top row. A range whose
top-left cell is above `from` still fills the rows below it, because the cursor reads every row
from the first. A range past the grid throws. The fill keeps each range, 32 bytes, and the top-left
value of each range the read is inside, and drops a range once the read passes its last row, so a
row costs the ranges it is in and not every range of the sheet. The header row is never filled.

With a header, **every row has every header key**, and a missing cell is `null`; a duplicate header
gets ` (2)`, ` (3)` and on, and an empty header cell is its column letter. Without one, a row is keyed
by column letter. A CSV read takes the same options and gives the same row shape, and its cells are
all `string`.

**`sheets()`** gives one shape per sheet: `name`, `position`, `visibility` (`Reader::Visibility`), `rows`
and `columns` as the file declares them, and `kind` (`Reader::SheetKind`, `Worksheet` or `Chartsheet`).
A sheet that declares no dimension, or only `A1`, is counted from its rows: the last row with a cell
and the last column of any row. The first call reads every sheet's facts, and the reader keeps them
for every later call. Memory: a name and a few numbers per sheet, per reader. Every method that takes
a sheet takes `tainted string|int`, so a name from `sheets()` goes back as it is: the name is only
compared with the file's own sheet names. **The extras
read on request**, each for one sheet or the workbook: `merged`, `links`, `notes`, `names`, `tables`,
`images` (as bytes with their anchor), `properties` and `macros`. An external link, a linked image or a
data connection reads as data and is never followed (`rule:core-classes/spreadsheet-has-no-io`): a
hyperlink is its target's text with `external` set, a linked picture has no bytes and its target's
text in `link`, and a defined name over another workbook is its reference's text. A picture is listed
at the top-left cell of its anchor, and one anchored to no cell is not listed. `properties()` gives
`created` as an `Instant`. Hyperlinks are read from the sheet's part to its end, as `merged` is, and
the other extras from parts small enough to read whole. An ods's extras are read with its cells: a
link is a `text:a` in a cell, a note an `office:annotation`, a picture a `draw:frame` in a cell, a
name a `table:named-range` or `table:named-expression` (local to the sheet whose table holds it),
and a table a `table:database-range`, the range LibreOffice keeps for a sheet's own filter
excepted. Its properties are `meta.xml`'s, with the initial creator as the author.

**Shared strings are kept in one arena** with `u32` offsets, never one allocation per entry, and the
reader reads `styles.xml`'s number formats and each cell's style index, which the read table's date
rule and the `text` option need. **A part streamed and never held** — a sheet read row by row — is
bounded by the decompression ratio and by the streamed ceiling, `[limits] max_decompressed_streamed`;
a part held whole keeps the ratio and `[limits] max_decompressed`
(`rule:core-classes/decompression-bound`). The shared strings are read a block at a time, and their
arena, its text and four bytes per string, counts against the archive's byte ceiling as a part held
whole does: past what the archive has left, the read throws naming the part and
`[limits] max_decompressed`. **A part is scanned once:** a token the read-ahead block ends inside is
scanned on from where the last block stopped, and so is a sheet's row, so a token or a row longer
than many blocks costs its own length. Custom number formats are found by a map from their id, and a
format code is rendered from slices of its text, never copies; each costs one map per read and
nothing per cell.

**What a part writes loosely is read as Excel reads it.** A zip entry name or a relationship
`Target` with `\` is read with `/`, and a `Target` is percent-decoded before it is resolved. A
workbook whose relationships omit the shared strings has them read from `xl/sharedStrings.xml`. An
escaped surrogate pair, `_xD83D__xDE00_`, is joined into one character. A `$` in a merge
reference is stripped, and phonetic `<rPh>` text is not part of a note. An external link's
`location` replaces any fragment its `Target` already has, so the link has one `#`.

The tradeoffs. **Performance:** one host call per read-ahead block, one guest call per batch of rows,
and no Novis code between blocks. **Usability:** typed values, the header's keys on every row, and row
numbers to report errors by. **Simplicity:** one `Reader` for every format, CSV included. **Memory:**
spent on the shared strings, which a file may make large, and bounded by the archive's byte ceiling
and the request's cap.

- **Memory:** per reading request, the read-ahead buffer, the inflater's window, one batch of rows,
  the number formats, and the shared strings of the file being read in one arena; for xlsm, xls and
  ods, the whole file, with a repeated ods row held once; with `merged: 'fill'`, the sheet's ranges. All of it is inside the request's
  cap and freed when the request ends.

**The Novis half** asks for 1,000 rows a call, with `from` one past the last row it was given.
`header: true` costs one call more, for the number of the first row with a value. Text read from a
file is `tainted`, so a `Formula` read with `formulas: true` carries a number result and not a text
one. The engine's resource is `reading`, because a manifest's resource is a class in
`Novis\Spreadsheet` and `Reader` is the class over it.

**Formulas from every format.** With `formulas: true`, a formula cell of every format gives a
`Formula` with its A1 text. xls and xlsb store a formula as parsed tokens, which one decoder turns
into the text an xlsx cell writes (`extensions/spreadsheet/src/read/tokens.rs`): every operand and
operator token, Excel's built-in function table, an add-in call such as `_xlfn.XLOOKUP`, an array
constant, a defined name and a reference to another sheet. A reference into another workbook is
`[1]Shop!A1` and its name `[1]!Rate`, as an xlsx cell writes them, numbered in the order the file
lists the other workbooks. Their sheet names are an xls `SUPBOOK`'s, and for an xlsb the
`BrtSupTabs` of the external link part its `BrtSupBookSrc` names, read for those names alone. A
shared formula is decoded for each
cell it covers, with its relative references moved by that cell's distance from its first cell.
An xls is decoded when the file opens, and an xlsb as its rows are read. A token the decoder does
not know, a structured reference in an xlsb and a name it cannot find give no `Formula`, and the cell reads as its stored result. What it spends: the
text of each formula of an xls, held with its rows, and for an xlsb the sheets, the `XTI` list and
the names, read with the workbook part when the file opens.

**On disk.** `Reader::open`, `sheets()`, `rows()` and the extras read xlsx, xlsm, xlsb, xls, ods
and CSV, from every `Core\Bytes::Source` (`extensions/spreadsheet/nvs/Reader.nvs`,
`extensions/spreadsheet/src/read/`). A CSV is read by `Core\Csv` in the Novis half
(`rule:core-classes/spreadsheet-has-no-io`).

**The extras of an xlsb** are read from its records: a hyperlink is a `BrtHLink` of the sheet part,
a note is in a comments part of records, a table is the `BrtBeginList` of its part, and a defined
name is a `BrtName` of the workbook part, whose formula the token decoder turns into its text. The
drawing and the relationships are XML, as in an xlsx (`extensions/spreadsheet/src/read/extras.rs`).

**The extras of an xls** are read with its cells: a hyperlink is a `HLINK` record with its
`HLINKTOOLTIP`, a note is a `NOTE` whose text is the `TXO` after the `OBJ` of the same id, and a
defined name is a `NAME` of the globals, whose formula the token decoder turns into its text. A
picture is a shape of the sheet's `MSODRAWING` records, its bytes in the picture store of the
globals' `MSODRAWINGGROUP` and its cell its client anchor's. The properties are the
`\x05SummaryInformation` and `\x05DocumentSummaryInformation` streams, and a narrow text property is
decoded by its property set's `CODEPAGE`: UTF-8, UTF-16, ASCII, Latin-1 and the single-byte Windows
code pages 874 and 1250 to 1258 (`extensions/spreadsheet/src/read/codepage.rs`, ten tables of 256
bytes). A property in another code page, such as a multi-byte one, is `null`, so it is never read as
the wrong characters. A `LABEL` cell or a formula's `STRING` result longer than one record goes on in
`CONTINUE` records and is read across them, as the shared strings are. BIFF8 has no table part, so
`tables` gives an empty list for an xls (`extensions/spreadsheet/src/read/xls_extras.rs`). What it
spends: every extra and each picture's bytes, held with the rows until the reader is freed.

**Declined:**
- **A pull loop in the Novis half.** It costs a guest return and a Novis call per block on the request
  path, and rewrites every parser as a resumable machine (the paragraph above).
- **The multi-byte code pages (932, 936, 949, 950) for xls properties.** Their tables are hundreds of
  KiB in a component every reader instantiates, for metadata that is not a cell; such a property is
  `null`.
- **The whole file copied into the guest.** A 100 MB upload would cost 100 MB of guest memory beside
  the program's own copy.
- **A preopen for the uploaded file.** It is a grant to a parser of hostile bytes, and a range import
  on a lent value grants nothing (`rule:packaging/a-guest-has-no-ambient-authority`).
- **Whole-sheet reads into one block.** A large sheet would cost its size; a batch of rows costs the
  same for every size.
- **Rows with a decreasing or repeated `r` read in some order.** They throw "a worksheet's rows are
  out of order", a clear error, and the reader stays one forward pass with no row held back.
- **Bytes before a zip skipped to find it.** Such a file is not one any spreadsheet program wrote,
  and it throws that it is not a spreadsheet, naming the formats the reader reads
  (`bytes_before_the_zip_throw_that_it_is_not_a_spreadsheet`).
- **A per-cell accessor.** `rule:core-classes/spreadsheet-bulk-boundary` declines it for good.
