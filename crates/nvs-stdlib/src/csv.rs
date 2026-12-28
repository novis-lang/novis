//! `Core\Csv`: `parse`, replacing PHP's `str_getcsv` and the parsing
//! half of `fgetcsv`; `format`, replacing `fputcsv`'s formatting half; and
//! `rows`, which walks a document a record at a time and is the
//! `while (fgetcsv($handle))` loop. `parse` and `format` take and answer a
//! whole document as a `string`; `rows` is the member here that reads octets
//! itself, from any `Core\Bytes::Source` or `Core\Bytes::Chunks` through
//! [`crate::byte_source`]. A file's door was passed at `Core\IO::open`.
//!
//! # The reader is a dependency and the writer is not
//!
//! `csv-core` is bound for [`nvs_core_csv_parse`] and for the walk
//! [`nvs_core_csv_rows`] opens, and nothing is bound for
//! [`nvs_core_csv_format`]. That asymmetry is
//! [ground-rules.md](/docs/ground-rules.md)'s "an external
//! specification is a dependency rather than a hand-written parser" applied
//! where it actually bites: reading. RFC 4180's corners — a quoted field
//! holding the separator, a quoted field holding a bare `CRLF`, a doubled
//! quote inside one, a document that ends in the middle of a quoted field, a
//! `CRLF` terminator against a lone `LF` one — are each individually obvious
//! and are collectively what a hand-written scanner gets wrong one release at
//! a time. Writing has no such corners: the whole rule is *quote a field when
//! a byte in it would otherwise change the parse*, it is stated in full three
//! paragraphs down, and a writer cannot silently accept a document that means
//! something else.
//!
//! `rule:packaging/a-c-dependency-answers-two-questions`'s first
//! question is **yes** — an uploaded spreadsheet is attacker-controlled text
//! reaching this member directly — so under that rule a C dependency here would
//! need question 2's exceptional verification record and would not have one.
//! It does not arise: `csv-core` is pure Rust, `no_std`, has no build script,
//! and its one dependency is `memchr`, which this tree already carries under
//! `regex`. It is the parsing core of the `csv` crate the Rust ecosystem
//! reads for this, split out precisely so the caller owns the buffers — which
//! is what lets this module copy each field once, into the [`NvsStr`] it is
//! going to answer with, instead of through a `String` it would then copy
//! again.
//!
//! `parse`'s text is `Contagious` under
//! `rule:security/unclassified-parameter-refuses-tainted`, as
//! `Core\Json::decode`'s is: every cell is a slice of the document, so a
//! tainted upload parses and each cell comes back `tainted string`.
//! `format`'s rows are `Contagious` the same way, as `Core\Str::join`'s
//! parts are: a tainted field, such as a row read from a database, writes a
//! `tainted string` document.
//!
//! # The dialect: three bytes, and each one is the caller's
//!
//! `{separator?, quote?, escape?}` are the three knobs every real CSV dialect
//! turns, and each is a **single ASCII byte** written as a one-character
//! `string`. A multi-byte separator has no meaning to a byte-oriented reader,
//! and a non-ASCII one would cut a UTF-8 sequence in half, so both throw
//! rather than being silently truncated to a first byte. `CR` and `LF` are
//! refused for the same reason in reverse: they already terminate a record,
//! and a dialect that made one a separator would have no records at all. The
//! three must also name three different bytes.
//!
//! The defaults are RFC 4180's: `,` and `"`, and **no escape character at
//! all** — `escape` defaults to the empty string, which means a quote inside a
//! quoted field is written by doubling it and nothing else is special. That is
//! PHP 8.5's default too, after PHP spent a major version deprecating the `\`
//! it had inherited from nowhere in particular; `{ escape: "\\" }` asks for the
//! old behaviour explicitly, and doubling keeps working alongside it.
//!
//! # `{ header: true }` keys the rows and is not one of them
//!
//! The first record becomes the column names, every later record is keyed by
//! them, and the header record itself is not returned. The return type does
//! not change — it is `array<array<string>>` either way — because every Novis
//! array key is a `string` already, which is the whole reason this is an
//! option rather than a second member with a second return type.
//!
//! Two things a ragged document forces, both decided in favour of answering
//! rather than throwing, because this member sits at the edge of a request
//! where the caller is going to validate the rows anyway:
//!
//! - **A record with more fields than the header keys the surplus by its
//!   column index** — `"3"` for the fourth field of a three-column document —
//!   which is exactly the key that field would have had with no header at all.
//!   Nothing is dropped, and the row still says where each value came from.
//! - **A record with fewer fields than the header simply has fewer keys.** It
//!   is not padded with empty strings, because an absent column and a column
//!   holding `""` are different facts and a reader can tell them apart.
//!
//! A repeated column name keeps the **last** field under that name, which is
//! what any keyed structure over duplicate keys must do and what PHP's own
//! `array_combine` would answer.
//!
//! A blank line is not a record. `csv-core` discards a terminator seen at the
//! start of a record, so `a\n\nb\n` is two rows rather than three, and the
//! trailing newline every generator writes does not produce a phantom row of
//! one empty field.
//!
//! # Writing: one rule, four bytes and the edges
//!
//! [`nvs_core_csv_format`] quotes a field exactly when it holds the separator,
//! the quote, `CR` or `LF` — the four bytes whose presence would otherwise
//! change how the field parses back — or starts or ends with a space, and
//! doubles the quote inside one. RFC 4180 § 2.4 keeps a field's spaces, but
//! Excel, LibreOffice and many hand-written readers trim them from an unquoted
//! field, so a quoted edge space reads back the same everywhere; every reader
//! reads the quoted field as the same text, so this changes no data. Every
//! record ends with `lineEnd`, `LF` by default and `CRLF` on request, including
//! the last, so `parse(format($rows))` is `$rows` again. `lineEnd` is an option
//! rather than a rewrite of the answer, because a rewrite of `LF` would also
//! change the line breaks inside quoted fields; it costs nothing unused.
//!
//! This does **not** reproduce `fputcsv`'s habit of quoting a field that holds
//! a space or a tab inside it. Neither changes a parse or is trimmed by any
//! reader, and quoting on them makes a diff of two exports noisy for no
//! reader's benefit.
//!
//! `{ header: [...] }` writes those names as the first record and is otherwise
//! independent of the rows — a row is written by its **values in order**, its
//! keys ignored, which is what makes `format(parse($t, {header: true}),
//! {header: $names})` a round trip rather than a rekeying.
//!
//! `rule:classes/an-encoder-ends-a-cycle-by-identity` has nothing to carry
//! here, because this writer cannot reach an object graph at all: its walk is
//! exactly two levels and neither level recurses — [`nvs_core_csv_format`]
//! walks the rows, [`write_record`] walks one record's cells, and a cell is
//! required to be a `string` by its tag alone, which reads no member and
//! renders no object. There is therefore no path from the root long enough to
//! meet a value twice, and a value that is not a field is refused where it
//! sits rather than descended into.
//!
//! # `rows` walks a source, and holds one record
//!
//! [`nvs_core_csv_rows`] takes the same dialect and the same `{ header: true }`
//! as `parse`, plus `charset`, and answers a [`ROWS`] the program walks with
//! `foreach`. What it reads is any `Core\Bytes::Source` or `Core\Bytes::Chunks`
//! — `bytes`, a `Core\IO\File`, an upload's part, the body stream or a walk of
//! chunks — through [`crate::byte_source`]. A file's descriptor stays in the
//! request's own table where `Core\IO::open` filed it, so this member opens
//! nothing and asks for no capability of its own. A file is read from its
//! first byte, whatever `$file->tell()` was, and the walk leaves the position
//! at the end of what it read ([`crate::byte_source`] owns why).
//! A record is keyed exactly as `parse` keys one, ragged rows and repeated
//! column names included, because [`row`] is the one function that decides so.
//!
//! # Decision: the walk takes the handle, and R14 admits exactly this shape
//!
//! `rule:core-api/a-lifetime-is-an-object` refuses the `$link`-first calling
//! convention — `fread($handle, 8)` as a shape — and this member takes a
//! handle as parameter 1. What that rule is protecting is named in it: a
//! handle-first free function has nowhere to enforce a capability and nothing
//! to hang an API on. Neither applies here. The capability was enforced at the
//! door this handle came through, and the API hangs on the class that owns the
//! grammar, because what `rows` knows is CSV and not files.
//!
//! The alternative is the one the rule's own reasoning points at, and it is
//! worse: `Core\IO\File::csvRows()` puts a format's grammar on the class whose
//! subject is a descriptor, and then every format that can be read
//! incrementally asks for a member there too. `Core\Csv::rows(string $path)`
//! is worse still — it would be a second door onto the filesystem beside
//! `Core\IO::open`, and `rule:security/capability-check-at-the-door` has one.
//! So the member takes the handle and **neither opens nor closes it**: it
//! reads forward from the file's start, which is the whole of what it does to
//! something it does not own.
//!
//! **A walk is taken once.** Each `advance()` reads forward, so the walk ends
//! where the file does and a second `foreach` over the same value answers no
//! records — the difference from `Core\IO::lines`, which holds a list it can
//! hand out again, and the difference that buys the footprint below. A program
//! that wants a file twice calls `rows` on it a second time, which reads from
//! the first byte again; a body stream or a walk of chunks can be read once.
//!
//! The parse state a record boundary cannot live without — `csv-core`'s DFA,
//! the chunk last read, the field in progress — is native, so it is parked on
//! the request through [`nvs_runtime::Ctx::hold_open_reader`] and the walk's
//! slot holds the key ([`crate::instance`]'s first decision is why a `Core`
//! slot cannot hold it directly). It is released when the walk reaches the end
//! of the file, and with the request otherwise.
//!
//! # What it spends
//!
//! `parse` holds one output buffer the size of its input for the whole call,
//! plus the answer: one array per record, and one [`NvsStr`] per cell. Both
//! are freed with the request that produced them. Between calls a thread keeps
//! one `csv_core::Reader`, for the last dialect it parsed ([`READER`]): about
//! 1 KB per thread, never per request, and it holds no text. A call in the same
//! dialect resets that reader, so it skips building the reader's DFA, which
//! costs more than parsing a short document. `csv-core`'s DFA is a single forward pass with no
//! backtracking, so a hostile document costs O(n) in time and O(n) in memory
//! and cannot be made to cost more — there is no input that makes the reader
//! re-scan. Unescaping only ever removes bytes, so the one buffer is sized
//! once and never grows.
//!
//! `format` spends the string it answers and one column-name copy per cell it
//! keys, walking the rows with a borrowed handle apiece rather than retaining
//! them.
//!
//! `rows` spends, per open walk, the source's own chunk
//! ([`crate::byte_source`]'s cost), a copy of the chunk being parsed, and
//! [`CELL`] bytes the field is unescaped into, plus the header's names, the
//! record being assembled and the one record the walk is standing on. The
//! copy is there because the source lends a chunk only until its next read,
//! and a record can end part way through one: one chunk, at most
//! `byte_source::READ_CHUNK` bytes. That is O(1) in the document's size and
//! O(1) in its record count, charged to the request that opened the walk and
//! released at the end of the source; a field or a record longer than a
//! buffer costs another pass and not another buffer. **The document is never
//! held**, which is the whole difference from composing `Core\IO::read` with
//! `parse`.
//!
//! **The cells follow the source's taint.** The source is `Contagious`, and
//! the walk is `Core\Csv\Rows<T>` with `T` its cell type: `string` for a
//! file, `tainted string` for a part, a body stream or tainted chunks
//! (`nvs_stdlib::registry::CELL_CLASSES`).

/// [`crate::fuzz`]'s door to the private readers of this module.
#[path = "fuzz/csv.rs"]
pub(crate) mod fuzz_door;

use std::cell::RefCell;

use nvs_runtime::budget::ByteWriter;
use nvs_runtime::{Fault, NvsArray, NvsStr, Tag, Value};

use crate::byte_source::ByteSource;

use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreOption, CoreTy, ErrorDoc, MethodDoc, ParamDoc,
    Qual, TextOrigin,
};

// ============================================================================
// Registration — this class's rows, and where its symbols live
// ============================================================================

/// `Core\Csv`'s fully-qualified name, written once so the registry row and
/// every diagnostic naming the class cannot drift apart.
pub(crate) const NAME: &str = r"Core\Csv";

/// `Core\Csv`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Reads CSV text into rows of strings, and writes rows back as CSV. It can use a header \
            row, and a different separator or quote character.",
};

/// `Core\Csv\Rows`'s class card — `rule:core-api/reference-card`.
const ROWS_CARD: ClassDoc = ClassDoc {
    short: "The rows of a CSV file, read one at a time while a `foreach` loop runs. The whole \
            file is never in memory at once.",
};

/// `Core\Csv`'s registry rows.
// rank: 400
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "parse",
            names: &["text"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Options(PARSE_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Array(&CoreTy::Str)),
            text: TextOrigin::Derived,
            symbol: "nvs_core_csv_parse",
            doc: Some(&PARSE_DOC),
        },
        CoreMethod {
            name: "format",
            names: &["rows"],
            // Every field's bytes are in the document, so a tainted field is
            // admitted and taints the answer, as `Core\Str::join`'s parts do.
            params: &[
                CoreTy::Array(&CoreTy::Array(&CoreTy::Text(Qual::Contagious))),
                CoreTy::Options(FORMAT_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_csv_format",
            doc: Some(&FORMAT_DOC),
        },
        CoreMethod {
            name: "rows",
            names: &["source"],
            // The subject is the bytes, wherever the program holds them — R1 —
            // and the options are `parse`'s own slice rather than a copy of
            // it, because a dialect that could differ between the two members
            // would be two grammars for one format. Every cell is a slice of
            // the source, so the source is `Contagious` as `parse`'s text is:
            // a part, a body stream or a walk of tainted chunks gives
            // `Rows<tainted string>`, and a file gives `Rows<string>`.
            params: &[
                CoreTy::Union(&[
                    CoreTy::Alias(
                        r"Core\Bytes::Source",
                        &CoreTy::Union(&[
                            CoreTy::Blob(Qual::Contagious),
                            CoreTy::Instance(crate::io::FILE_NAME),
                            CoreTy::Instance(crate::request::PART_NAME),
                            CoreTy::Instance(crate::request::BODY_STREAM_NAME),
                        ]),
                    ),
                    CoreTy::Alias(
                        r"Core\Bytes::Chunks",
                        &CoreTy::Iterated(&CoreTy::TaintedBytes),
                    ),
                ]),
                CoreTy::Options(ROWS_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::InstanceAt(ROWS_NAME, &[CoreTy::Str]),
            text: TextOrigin::Derived,
            symbol: "nvs_core_csv_rows",
            doc: Some(&ROWS_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Csv\Rows`'s fully-qualified name, written once for the reason
/// [`NAME`] is.
pub(crate) const ROWS_NAME: &str = r"Core\Csv\Rows";

/// The symbols behind this walk's `iterate()`, `advance()` and `current()`,
/// reached by name through [`crate::instance`]'s dispatch roster rather than
/// registered as members — `Core\Db\Stream`'s three, for its reason.
pub(crate) const ROWS_ITERATE_SYMBOL: &str = "nvs_core_csv_rows_iterate";
/// See [`ROWS_ITERATE_SYMBOL`].
pub(crate) const ROWS_ADVANCE_SYMBOL: &str = "nvs_core_csv_rows_advance";
/// See [`ROWS_ITERATE_SYMBOL`].
pub(crate) const ROWS_CURRENT_SYMBOL: &str = "nvs_core_csv_rows_current";

/// [`ROWS`]'s first slot: the key [`nvs_runtime::Ctx::hold_open_reader`] filed
/// this walk's parse state under, and `0` once the walk has reached the end of
/// the file.
const ROWS_READER_AT: usize = 0;
/// [`ROWS`]'s second slot: the value [`ByteSource::from_arg`] gave, which
/// every read is handed. The slot owns its reference, so the request's own
/// release frees it, and the end of the walk clears it.
const ROWS_SOURCE_AT: usize = 1;
/// [`ROWS`]'s third slot: the record the last `advance()` read, `null` before
/// the first one and after the last. This is where the member's promise is
/// kept — one record, whatever the document's size.
const ROWS_RECORD_AT: usize = 2;

/// What [`nvs_core_csv_rows`] answers with: the streaming read, as a class a
/// return type can name.
///
/// # Why it carries `advance()` and `current()` itself
///
/// Every `Core` collection that answers `iterate()` with a [`crate::cursor`]
/// is walking a snapshot it already holds. A streamed record is not in one —
/// it does not exist until the file is read that far — so this class *is* its
/// own iterator, exactly as `Core\Db\Stream` and `Core\Request\BodyStream`
/// are and for the same reason: naming the walk is not reading it. Nothing is
/// read by `rows` itself, so a program that names a walk and never takes it
/// has read no records at all.
///
/// # Why it has no members
///
/// Everything it does is the iteration trio, dispatched by name — so it is a
/// *handle* in the sense `registry`'s
/// `a_class_with_slots_has_instance_members_and_the_reverse` names, beside
/// `Core\IO\Lines`: its slots are read, just not through a member of its own.
///
/// What `Core\Csv::rows` answers with: the streaming read, as a name a
/// return type can write. Its own docs say why it carries the iteration trio
/// itself where `Core\IO\Lines` hands back a cursor — a record that has not
/// been read yet cannot be in a snapshot.
// rank: 410
pub(crate) const ROWS: CoreClass = CoreClass {
    properties: &[],
    name: ROWS_NAME,
    doc: Some(&ROWS_CARD),
    methods: &[],
    instance: &[],
    slots: &["reader", "source", "record"],
    constants: &[],
};

/// `Core\Csv::parse`'s reference card — `rule:core-api/reference-card`.
const PARSE_DOC: MethodDoc = MethodDoc {
    short: "Parses the whole CSV document `$text` into records, with the grammar of RFC 4180. A \
            field may be quoted. Inside a quoted field, two quotes are read as one quote. A \
            record ends at `LF` or `CRLF`, and a blank line is not a record.",
    params: &[
        ParamDoc {
            name: "text",
            desc: "The whole CSV document.",
            shape: &[],
        },
        ParamDoc {
            name: "separator",
            desc: "The one ASCII character between fields. The default is `,`.",
            shape: &[],
        },
        ParamDoc {
            name: "quote",
            desc: "The one ASCII character that quotes a field. The default is `\"`.",
            shape: &[],
        },
        ParamDoc {
            name: "escape",
            desc: "The one ASCII character that escapes a quote inside a quoted field. The \
                   default is the empty string, which means no escape character. Then two quotes \
                   are read as one quote, as RFC 4180 says.",
            shape: &[],
        },
        ParamDoc {
            name: "header",
            desc: "When `true`, the first record is read as column names, and every returned row \
                   uses them as keys. By default, each field has its column number as the key.",
            shape: &[],
        },
    ],
    ret: "One array per record, and every field is a `string`. The keys are the column numbers. \
          With `header`, the keys are the names from the header. When a record has more \
                   fields than the header, each extra field has its column number as the \
                   key. The header row is not in the result. The document never \
          fails to parse, and an empty document gives an empty array.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`separator` or `quote` is empty. Or one of `separator`, `quote` and `escape` is \
                   longer than one ASCII character, or is `CR` or `LF`. It is also thrown when two \
                   of these three options are the same character.",
    }],
};

/// `Core\Csv::format`'s reference card — `rule:core-api/reference-card`.
const FORMAT_DOC: MethodDoc = MethodDoc {
    short: "Writes `$rows` as a CSV document. A field is quoted only when it contains the \
            separator, the quote, `CR` or `LF`, or when it starts or ends with a space. A quote \
            inside a quoted field is doubled. Every record ends with `lineEnd`, so \
            `parse(format($rows))` returns `$rows`.",
    params: &[
        ParamDoc {
            name: "rows",
            desc: "The records to write. Each record is an array of `string` fields, written in \
                   order, and its keys are ignored. A field can be a `tainted string`, such as a \
                   value read from a database. Then the result is a `tainted string` too.",
            shape: &[],
        },
        ParamDoc {
            name: "separator",
            desc: "The one ASCII character written between fields. The default is `,`.",
            shape: &[],
        },
        ParamDoc {
            name: "quote",
            desc: "The one ASCII character that quotes a field. The default is `\"`.",
            shape: &[],
        },
        ParamDoc {
            name: "header",
            desc: "Column names, written as the first record. The default is `null`, which writes \
                   no header row.",
            shape: &[],
        },
        ParamDoc {
            name: "lineEnd",
            desc: "The characters at the end of each record: `\"\\n\"` or `\"\\r\\n\"`. The \
                   default is `\"\\n\"`. Excel and RFC 4180 use `\"\\r\\n\"`.",
            shape: &[],
        },
    ],
    ret: "The CSV document. It is an empty string when there are no rows and no header.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "An option for the CSV format is empty, longer than one ASCII character, or `CR` \
               or `LF`. It is also thrown when `separator` and `quote` are the same character, \
               and when `lineEnd` is not `\"\\n\"` or `\"\\r\\n\"`.",
    }],
};

/// `Core\Csv::rows`'s reference card — `rule:core-api/reference-card`.
const ROWS_DOC: MethodDoc = MethodDoc {
    short: "Reads CSV one record at a time, in a `foreach` loop. It reads an open file, `bytes`, \
            an uploaded file, the request body or a loop over `bytes` pieces. It uses the same \
            RFC 4180 rules and the same options as `parse`. Only one record is in memory at a \
            time, so a file larger than memory works. You can loop over it only once.",
    params: &[
        ParamDoc {
            name: "source",
            desc: "The bytes to read. An open file is read from its first byte, whatever its \
                   current position is. A loop over `bytes` pieces is read once, from the first \
                   piece to the last.",
            shape: &[],
        },
        ParamDoc {
            name: "separator",
            desc: "The one ASCII character between fields. The default is `,`.",
            shape: &[],
        },
        ParamDoc {
            name: "quote",
            desc: "The one ASCII character that quotes a field. The default is `\"`.",
            shape: &[],
        },
        ParamDoc {
            name: "escape",
            desc: "The one ASCII character that escapes a quote inside a quoted field. The \
                   default is the empty string, which means no escape character. Then two quotes \
                   are read as one quote, as RFC 4180 says.",
            shape: &[],
        },
        ParamDoc {
            name: "header",
            desc: "When `true`, the first record is read as column names, and every record uses \
                   them as keys. By default, each field has its column number as the key.",
            shape: &[],
        },
        ParamDoc {
            name: "charset",
            desc: "The charset of the bytes, such as `Core\\Charset::Windows1252`. The default is \
                   `Core\\Charset::Utf8`. The bytes are converted to text one piece at a time, so \
                   the whole file is never in memory. When the bytes start with a byte order mark \
                   for UTF-8 or UTF-16, that mark sets the charset, and it is not part of the \
                   first field.",
            shape: &[],
        },
    ],
    ret: "The records, one at a time. Each record is an array of `string` fields with the same \
          keys that `parse` gives. The fields are `tainted string` when the bytes come from the \
          request. Nothing is read until the loop starts.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "`separator` or `quote` is empty. Or one of `separator`, `quote` and `escape` is \
                   longer than one ASCII character, or is `CR` or `LF`. It is also thrown when two \
                   of these three options are the same character, or the file was closed before or during the loop.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The operating system could not read the file during the loop. The call to \
                   `rows` itself throws it when the request already has too many files, \
                   connections and pipes open.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "A function of your program gives the `bytes` pieces, and it calls \
                   `advance()` on the result of `rows`. `advance()` reads the next record, \
                   and that needs the next piece from the same function.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "A field is not valid UTF-8. The message gives the line where the field ends, \
                   and the loop stops there. With another `charset`, the bytes are not text in \
                   that charset. Then the message gives the position of the first wrong byte.",
        },
    ],
};

/// The reading dialect and its one structural option, shared by `parse` and
/// `rows` — one slice rather than two rosters, because the two members read
/// one grammar and an option either of them did not have would be the other's
/// document read a second way.
///
/// The three byte options are RFC 4180's defaults; this module's own docs own
/// why `escape` defaults to *none* rather than to PHP's historical `\`.
///
/// Each of them is [`Qual::Neutral`] under
/// `rule:security/unclassified-parameter-refuses-tainted`: a dialect byte is
/// compared against the document and never written into what either member
/// answers, so the records carry the *document's* qualifier and never a
/// separator's.
const PARSE_OPTIONS: &[CoreOption] = ROWS_OPTIONS.split_at(4).0;

/// `Core\Csv::rows`'s options: [`PARSE_OPTIONS`], written once here, and
/// `charset`, which only a member that reads bytes takes
/// (`rule:core-api/no-encoding-argument`). `parse` takes text, which is already
/// decoded. UTF-8 by default, for `Core\IO::readText`'s reason.
const ROWS_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "separator",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Str(","),
    },
    CoreOption {
        name: "quote",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Str("\""),
    },
    CoreOption {
        name: "escape",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Str(""),
    },
    CoreOption {
        name: "header",
        ty: CoreTy::Bool,
        default: Const::Bool(false),
    },
    CoreOption {
        name: "charset",
        ty: CoreTy::Enum(crate::encoding::CHARSET_NAME),
        default: Const::EnumCase(crate::encoding::CHARSET_NAME, "Utf8"),
    },
];

/// `Core\Csv::format`'s two dialect bytes and its column names.
///
/// There is no `escape` here: a writer that doubles the quote never needs one,
/// and offering the choice would let a caller emit a document this crate's own
/// `parse` reads back differently.
///
/// `header` defaults to [`Const::Null`] rather than to an empty array, since
/// "no header row" and "a header row of no columns" are different documents —
/// the same reason `Core\Arr::sort`'s `{ by?: callable }` defaults that way.
const FORMAT_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "separator",
        ty: CoreTy::Str,
        default: Const::Str(","),
    },
    CoreOption {
        name: "quote",
        ty: CoreTy::Str,
        default: Const::Str("\""),
    },
    CoreOption {
        name: "header",
        ty: CoreTy::Array(&CoreTy::Str),
        default: Const::Null,
    },
    CoreOption {
        name: "lineEnd",
        ty: CoreTy::Str,
        default: Const::Str("\n"),
    },
];

/// `Core\Csv::format`'s `lineEnd`: `LF` or `CRLF`.
///
/// # Errors
///
/// A [`Fault::thrown`] for any other text.
fn line_end(value: &Value) -> Result<&'static [u8], Fault> {
    match text_of(value, "format", "lineEnd")?.as_bytes() {
        b"\n" => Ok(b"\n"),
        b"\r\n" => Ok(b"\r\n"),
        _ => Err(Fault::thrown(
            "Core\\Csv::format(): the `lineEnd` option is not \"\\n\" or \"\\r\\n\". A record ends \
             with one of these two"
                .to_owned(),
        )),
    }
}

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::symbols`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_csv_parse" => nvs_core_csv_parse::ENTRY,
        "nvs_core_csv_format" => nvs_core_csv_format::ENTRY,
        "nvs_core_csv_rows" => nvs_core_csv_rows::ENTRY,
        // The walk's three, which no registry row names: they are reached by
        // name through the dispatch roster, which resolves them through this
        // same function.
        ROWS_ITERATE_SYMBOL => nvs_core_csv_rows_iterate::ENTRY,
        ROWS_ADVANCE_SYMBOL => nvs_core_csv_rows_advance::ENTRY,
        ROWS_CURRENT_SYMBOL => nvs_core_csv_rows_current::ENTRY,
        _ => return None,
    }))
}

// ============================================================================
// Arguments — the dialect, read the same way by both members
// ============================================================================

/// One `string` argument as text.
///
/// # Errors
///
/// One failure, and it is a [`Fault::fatal`]: a value that is not a `string`
/// at all, which the checker has already refused — this is the ABI's own
/// assertion, not a program-visible outcome. There is no *encoding* failure to
/// report, because the tag [`Value::as_text`] checks is itself `rule:types/bytes`'s
/// UTF-8 guarantee; `crate::str`'s own `text` states why re-deriving it here
/// would be an O(n) pass over a buffer the runtime already knows the answer
/// for.
fn text_of<'a>(value: &'a Value, member: &str, position: &str) -> Result<&'a str, Fault> {
    value.as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Csv::{member} expected {:?} for {position}, got tag {}",
            Tag::Str,
            value.tag_byte()
        ))
    })
}

/// One `bool` argument.
///
/// # Errors
///
/// A [`Fault::fatal`] for a value that is not a `bool`, as [`text_of`].
fn boolean(value: &Value, member: &str, position: &str) -> Result<bool, Fault> {
    value.as_bool().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Csv::{member} expected {:?} for {position}, got tag {}",
            Tag::Bool,
            value.tag_byte()
        ))
    })
}

/// One dialect option as the single ASCII byte it names.
///
/// # Errors
///
/// A [`Fault::thrown`] where the option is not exactly one ASCII character, or
/// is `CR` or `LF`. This is caller-supplied data rather than a compiler
/// oversight — the type is `string` and only its *value* can be wrong — so it
/// throws where [`text_of`]'s tag mismatch aborts.
fn dialect_byte(value: &Value, member: &str, option: &str) -> Result<u8, Fault> {
    let text = text_of(value, member, option)?;
    let refuse = |why: &str| {
        Fault::thrown(format!(
            "Core\\Csv::{member}(): the `{option}` option is {why}. A CSV dialect is written in \
             single ASCII bytes, since the separator, the quote and the escape are each compared \
             against one byte of the document"
        ))
    };
    match text.as_bytes() {
        [byte] if byte.is_ascii() && *byte != b'\r' && *byte != b'\n' => Ok(*byte),
        [b'\r' | b'\n'] => Err(refuse(
            "a carriage return or a line feed, which already ends a record",
        )),
        [] => Err(refuse("empty")),
        _ => Err(refuse("longer than one ASCII character")),
    }
}

/// `Core\Csv::parse`'s `{escape}`, where the empty string means *no escape
/// character*.
///
/// # Errors
///
/// [`dialect_byte`]'s, for a non-empty option that is not one ASCII byte.
fn optional_dialect_byte(value: &Value, member: &str, option: &str) -> Result<Option<u8>, Fault> {
    if text_of(value, member, option)?.is_empty() {
        return Ok(None);
    }
    dialect_byte(value, member, option).map(Some)
}

/// The three dialect bytes, checked against each other.
///
/// # Errors
///
/// A [`Fault::thrown`] where two of them are the same byte, which would make
/// the document's grammar ambiguous rather than merely unusual.
fn distinct(bytes: &[u8], member: &str) -> Result<(), Fault> {
    for (at, byte) in bytes.iter().enumerate() {
        if bytes[..at].contains(byte) {
            return Err(Fault::thrown(format!(
                "Core\\Csv::{member}(): two of the dialect options name the same byte, {:?}. A \
                 separator that is also the quote — or the escape — has no reading that recovers \
                 the fields",
                *byte as char
            )));
        }
    }
    Ok(())
}

/// One argument's array, borrowed for the length of the call.
///
/// # Errors
///
/// A [`Fault::fatal`] for a value that is not an array, as [`text_of`].
fn array_of(
    value: &Value,
    member: &str,
    position: &str,
) -> Result<std::mem::ManuallyDrop<NvsArray>, Fault> {
    let raw = value.array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Csv::{member} expected {:?} for {position}, got tag {}",
            Tag::Array,
            value.tag_byte()
        ))
    })?;
    Ok(crate::arr::borrowed(raw))
}

// ============================================================================
// The members
// ============================================================================

nvs_runtime::nvs_helper! {
    /// `Core\Csv::parse(string $text, {separator?, quote?, escape?, header?: bool}):
    /// array<array<string>>` — replacing PHP's `str_getcsv` and the parsing
    /// half of `fgetcsv`, over a whole document rather than one line.
    ///
    /// The grammar is RFC 4180's, read by `csv-core`: a field is quoted or it
    /// is not, a doubled quote inside a quoted field is one quote, a record
    /// ends at `LF` or `CRLF`, and a blank line is not a record. This module's
    /// own docs own the dialect defaults, what `{ header: true }` does to the
    /// keys, and what a ragged record answers.
    ///
    /// # Errors
    ///
    /// [`dialect_byte`]'s and [`distinct`]'s, for a dialect that is not three
    /// distinct single ASCII bytes. The document itself never throws: this
    /// reader prefers *a* parse over *no* parse, which is the right side to
    /// err on at the edge of a request, where a malformed upload should be
    /// rejected by the code that knows what the columns mean rather than by
    /// the decoder.
    ///
    /// Nor can a field fail `rule:types/string-is-utf8`, so none is checked.
    /// The document is a `string` and already UTF-8. The reader cuts it only
    /// at the three dialect bytes and takes out only quote and escape bytes,
    /// and [`dialect_byte`] makes each one ASCII, which no multi-byte sequence
    /// contains. [`nvs_core_csv_rows`] reads bytes from a source, so it checks.
    ///
    /// [`over_memory`]'s `FATAL` where the rows need more than the request's
    /// memory limit. Each field, row and record asks the budget before it
    /// grows, so the parse stops at the limit and not after the document.
    ///
    /// The deadline's `FATAL` once the request's deadline has passed. Each call
    /// into the reader is one step of a [`nvs_runtime::DeadlineBatch`], and
    /// [`DFA_INPUT`] owns how often that polls.
    fn nvs_core_csv_parse(ctx, args: [5]) {
        let text = text_of(&args[0], "parse", "the text")?;
        let separator = dialect_byte(&args[1], "parse", "separator")?;
        let quote = dialect_byte(&args[2], "parse", "quote")?;
        let escape = optional_dialect_byte(&args[3], "parse", "escape")?;
        let header = boolean(&args[4], "parse", "the `header` option")?;
        let dialect = Dialect {
            separator,
            quote,
            escape,
        };
        let mut given = [separator, quote, 0];
        let named = match escape {
            Some(escape) => {
                given[2] = escape;
                3
            }
            None => 2,
        };
        distinct(&given[..named], "parse")?;

        let mut reader = reader_for(dialect);

        // Unescaping only ever removes bytes, so a buffer as long as one
        // slice of input has room for what one call into the reader writes.
        // Never empty, because `csv-core` reads an empty output buffer as
        // `OutputFull`.
        let mut cell = vec![0_u8; text.len().clamp(1, DFA_INPUT)];
        let mut field: Vec<u8> = Vec::new();
        let mut record: Vec<Vec<u8>> = Vec::new();
        let mut names: Vec<NvsStr> = Vec::new();
        let mut rows = NvsArray::new();
        let mut read = 0;
        let mut deadline = nvs_runtime::DeadlineBatch::new(ctx);

        loop {
            if deadline.stopped() {
                break;
            }
            let input = &text.as_bytes()[read..text.len().min(read + DFA_INPUT)];
            let (result, taken, written) = reader.read_field(input, &mut cell);
            read += taken;
            crate::regex::grow_bytes(&mut field, written, PARSE_MEMBER)?;
            field.extend_from_slice(&cell[..written]);
            match result {
                // The document is exhausted mid-field, or one field is longer
                // than the buffer: feed again, keeping what has been written.
                // Reading past the end is how the reader is told the document
                // has ended, which is what closes the final record.
                csv_core::ReadFieldResult::InputEmpty
                | csv_core::ReadFieldResult::OutputFull => {}
                csv_core::ReadFieldResult::Field { record_end } => {
                    if !affords_field(&record) {
                        return Err(over_memory("parse"));
                    }
                    record.push(std::mem::take(&mut field));
                    if record_end {
                        if header && names.is_empty() {
                            names = header_names(&mut record)
                                .ok_or_else(|| over_memory("parse"))?;
                        } else {
                            let built = row(&record, &names).ok_or_else(|| over_memory("parse"))?;
                            if !nvs_runtime::budget::affords(size_of::<Value>())
                                || !rows.affords_write()
                            {
                                return Err(over_memory("parse"));
                            }
                            rows.append(Value::array(built));
                            record.clear();
                        }
                    }
                }
                csv_core::ReadFieldResult::End => break,
            }
        }
        deadline.finish(ctx, PARSE_MEMBER)?;

        READER.with_borrow_mut(|kept| *kept = Some((dialect, reader)));
        Ok(Value::array(rows))
    }
}

/// The three bytes a `parse` reader is built from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Dialect {
    separator: u8,
    quote: u8,
    escape: Option<u8>,
}

thread_local! {
    /// The reader the last `parse` on this thread used, with its dialect.
    ///
    /// One reader and not one per dialect: a program parses most documents in
    /// one dialect, and a second dialect costs one build, as every call did
    /// without the cache. A reader holds no document text, and
    /// `csv_core::Reader::reset` returns it to its start state, so no call can
    /// see what an earlier one read.
    static READER: RefCell<Option<(Dialect, csv_core::Reader)>> = const { RefCell::new(None) };
}

/// A reader for `dialect` at the start of a document: this thread's kept one,
/// reset, when its dialect matches, and a new one otherwise.
///
/// The kept reader is taken out of [`READER`] for the length of the call, so a
/// call that throws leaves the cell empty and the next call builds again.
fn reader_for(dialect: Dialect) -> csv_core::Reader {
    if let Some((kept, mut reader)) = READER.with_borrow_mut(Option::take)
        && kept == dialect
    {
        reader.reset();
        return reader;
    }
    csv_core::ReaderBuilder::new()
        .delimiter(dialect.separator)
        .quote(dialect.quote)
        .escape(dialect.escape)
        .build()
}

/// The `FATAL` a parse or a walk stops with once the request cannot afford its
/// next step. The budget has already recorded the breach, so the program sees
/// [`nvs_runtime::Ctx::memory_breach`]'s wording and not this one.
fn over_memory(member: &str) -> Fault {
    Fault::fatal(format!(
        "Core\\Csv::{member}: the document does not fit in the request's memory limit"
    ))
}

/// Whether the request can afford `record` taking one more field.
///
/// A full record's storage doubles, and that is the largest single step a
/// parse takes, so the doubling is asked for in front of itself. A field's own
/// bytes were asked for as the field grew. `rule:errors/an-allocation-past-the-ceiling-is-refused-in-front-of-itself`
/// is the rule, and says why every ask here is the size of its step and never
/// zero: here, the field's place in the record.
fn affords_field(record: &Vec<Vec<u8>>) -> bool {
    let growth = if record.len() == record.capacity() {
        record.capacity().saturating_mul(2).max(4)
    } else {
        1
    };
    nvs_runtime::budget::affords(growth.saturating_mul(size_of::<Vec<u8>>()))
}

/// One parsed record as an array, keyed by `names` where it has them, or
/// `None` where the request cannot afford the next entry.
///
/// A field past the end of `names` is keyed by its own column index, which is
/// the key it would have had with no header at all; this module's docs own why
/// that is answered rather than thrown. A `None` has already recorded the
/// breach, and the part of the row built so far is freed. Each field asks for
/// its entry and its string's bytes, then for the row's growth.
///
/// A key from `names` is that name's string, retained, so a keyed row
/// allocates no key of its own.
fn row(record: &[Vec<u8>], names: &[NvsStr]) -> Option<NvsArray> {
    let mut out = NvsArray::new();
    for (column, field) in record.iter().enumerate() {
        if !nvs_runtime::budget::affords(size_of::<Value>().saturating_add(field.len()))
            || !out.affords_write()
        {
            return None;
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "`parse` cuts each field from a `string` at ASCII bytes, and `rows` checks it"
        )]
        let value = Value::str(NvsStr::new(field));
        match names.get(column) {
            Some(name) => out.set(name.clone(), value),
            None if names.is_empty() => out.append(value),
            None => out.set(NvsStr::new(column.to_string().as_bytes()), value),
        }
    }
    Some(out)
}

/// The header record's fields as the strings every keyed row shares, built
/// once, or `None` where the request cannot afford their list. `record` is then
/// left empty, ready for the next record.
///
/// The list is asked for whole, and each name's string asks for itself. A
/// `None` has already recorded the breach.
fn header_names(record: &mut Vec<Vec<u8>>) -> Option<Vec<NvsStr>> {
    nvs_runtime::budget::affords(record.len().saturating_mul(size_of::<NvsStr>()))
        .then(|| record.drain(..).map(|name| NvsStr::new(&name)).collect())
}

nvs_runtime::nvs_helper! {
    /// `Core\Csv::format(array<array<string>> $rows, {separator?, quote?,
    /// header?: array<string>}): string` — replacing `fputcsv`'s formatting
    /// half, over a whole document rather than one line.
    ///
    /// A field is quoted exactly when it holds the separator, the quote, `CR`
    /// or `LF`, or starts or ends with a space, and a quote inside one is
    /// doubled. Every record ends with `lineEnd`, `LF` by default, so
    /// `parse(format($rows))` answers `$rows`. A row is written by
    /// its values in order and its keys are ignored — the module docs own why,
    /// and own why there is no `escape` option here.
    ///
    /// # Errors
    ///
    /// [`dialect_byte`]'s and [`distinct`]'s for the dialect, and a
    /// [`Fault::thrown`] for a row that is not an array of `string`s — which
    /// [`write_record`] holds no source program can produce, and says why. A
    /// `FATAL` where the document does not fit in the request's memory limit:
    /// the buffer is a [`ByteWriter`], so each growth asks the budget first.
    ///
    /// **What it spends:** the buffer, at most twice the document, and one copy
    /// of the document as the answer, both charged to the request.
    fn nvs_core_csv_format(ctx, args: [5]) {
        let rows = array_of(&args[0], "format", "the rows")?;
        let separator = dialect_byte(&args[1], "format", "separator")?;
        let quote = dialect_byte(&args[2], "format", "quote")?;
        distinct(&[separator, quote], "format")?;
        let end = line_end(&args[4])?;

        let mut out = ByteWriter::new();
        // Each row and each field is one step of the batch, which reads the
        // request's deadline once every 256 steps. Cost: one decrement per
        // field.
        let mut deadline = nvs_runtime::DeadlineBatch::new(ctx);
        if args[3].tag() != Some(Tag::Null) {
            let names = array_of(&args[3], "format", "the `header` option")?;
            write_record(&mut out, &mut deadline, &names, separator, quote, end)?;
        }

        let mut slot = 0;
        while let Some(live) = rows.next_slot(slot) {
            // A refusal stops the walk and not only the writes, so a list that
            // repeats one long row many times costs no more rows.
            if out.stopped().is_some() || deadline.stopped() {
                break;
            }
            slot = live + 1;
            let value = rows.value_at(live).expect("a live slot has a value");
            let record = array_of(&value, "format", "a row")?;
            write_record(&mut out, &mut deadline, &record, separator, quote, end)?;
        }
        deadline.finish(ctx, FORMAT_MEMBER)?;
        // The document is copied once more into the string, so that copy asks
        // too. The breach is read before the buffer is freed, so it names the
        // reading the request reached.
        let out = match out.finish() {
            Ok(out) if nvs_runtime::budget::affords(out.len()) => out,
            _ => return Err(ctx.memory_breach().unwrap_or_else(|| over_memory("format"))),
        };

        // Every byte written is either one of the argument's — which are UTF-8
        // by `rule:types/bytes` — or the separator, the quote or the line end, each of which
        // `dialect_byte` and `line_end` have already held to ASCII.
        #[expect(
            clippy::disallowed_methods,
            reason = "the arguments' strings joined by ASCII bytes"
        )]
        let document = Value::str(NvsStr::new(&out));
        Ok(document)
    }
}

/// One record's fields, in slot order, terminated with `end`.
///
/// Each field is one step of `deadline`. Once it has stopped, the record is
/// left unfinished, and the member's `finish` of the batch ends the call.
///
/// # Errors
///
/// A [`Fault::thrown`] naming the column, for a cell that is not a `string` —
/// which no source program produces, for the reason the guard itself states.
fn write_record(
    out: &mut ByteWriter,
    deadline: &mut nvs_runtime::DeadlineBatch,
    record: &NvsArray,
    separator: u8,
    quote: u8,
    end: &[u8],
) -> Result<(), Fault> {
    let mut slot = 0;
    let mut column = 0;
    while let Some(live) = record.next_slot(slot) {
        if out.stopped().is_some() || deadline.stopped() {
            return Ok(());
        }
        slot = live + 1;
        let value = record.value_at(live).expect("a live slot has a value");
        // Both call sites are `array<string>` — `format`'s rows are
        // `array<array<string>>` and its `header` option is `array<string>` —
        // so a `mixed` cell is `E0401` at the argument, and the one spelling
        // that fills such a binding from untyped data, `Core\Json::decode(…)
        // as array<string>`, refuses per *element* at the conversion. Probed
        // with `nvs run` at one level and at two: unreachable from source, and
        // kept because it is what makes `as_str_bytes` safe to unwrap here.
        let field = value.as_str_bytes().ok_or_else(|| {
            Fault::thrown(format!(
                "Core\\Csv::format(): column {column} of a row holds a value that is not a \
                 `string`, so there is no field a CSV record could write it as"
            ))
        })?;
        if column > 0 {
            out.put_byte(separator);
        }
        write_field(out, field, separator, quote);
        column += 1;
    }
    out.put(end);
    Ok(())
}

/// One field, quoted only where a byte in it would otherwise change the parse,
/// or where it starts or ends with a space, which many readers trim.
///
/// A quoted field is written a run at a time, cut after each quote, so the
/// writer is asked once per quote and not once per byte.
fn write_field(out: &mut ByteWriter, field: &[u8], separator: u8, quote: u8) {
    let structural =
        |byte: u8| byte == separator || byte == quote || byte == b'\r' || byte == b'\n';
    let edge = field.first() == Some(&b' ') || field.last() == Some(&b' ');
    if !edge && !field.iter().copied().any(structural) {
        out.put(field);
        return;
    }
    out.put_byte(quote);
    for run in field.split_inclusive(|&byte| byte == quote) {
        out.put(run);
        if run.last() == Some(&quote) {
            out.put_byte(quote);
        }
    }
    out.put_byte(quote);
}

// ============================================================================
// The walk — `rows`, and the three names a `foreach` reaches it by
// ============================================================================

/// The buffer one field is unescaped through. A field longer than this is read
/// in several turns — `csv-core` answers `OutputFull` and the bytes already
/// written are kept — so it bounds the copy and not the field.
const CELL: usize = 8 * 1024;

/// The most input one call into `csv-core`'s reader is given.
///
/// `rule:http-server/time-is-bounded-inside-a-helper`: the reader is another
/// crate's, and one call reads until a field ends or its input runs out. A
/// field can be the whole document, and so can a run of blank lines. So
/// [`nvs_core_csv_parse`] and [`RowReader::step`] give each call at most this
/// much, and count each call as one step of a [`nvs_runtime::DeadlineBatch`].
/// The batch reads the deadline once every
/// [`nvs_runtime::DEADLINE_POLL_BATCH`] steps. That is at least once per MiB
/// of input, and more often where the fields are short. Cost: one decrement
/// per call.
const DFA_INPUT: usize = 4096;

/// The member a deadline's `FATAL` names when `parse` stops.
const PARSE_MEMBER: &str = "Core\\Csv::parse";

/// The member a deadline's `FATAL` names when `format` stops.
const FORMAT_MEMBER: &str = "Core\\Csv::format";

/// The parse state one open walk parks on the request: everything a record
/// boundary needs that outlives a single `advance()` and that a `Core` slot
/// cannot hold.
#[derive(Debug)]
struct RowReader {
    /// The bytes the records are read from. It is taken out for one read,
    /// because the read needs the context this state is filed in, and it is
    /// `None` once the walk has ended.
    source: Option<ByteSource>,
    /// What a message calls the source: the file's path, or `the source`.
    origin: String,
    /// `csv-core`'s DFA, left mid-document between two `advance()` calls.
    reader: csv_core::Reader,
    /// Whether [`RowReader::reader`] has been given its first byte.
    ///
    /// `csv-core` drops a byte order mark that its first input has whole.
    /// [`RowReader::feed`] has dropped the source's one by then, and a second
    /// one is text. So the first input is one byte, wherever the source is cut.
    begun: bool,
    /// The chunk last read off the source, as UTF-8. The source lends a chunk
    /// only until its next read, and a record can end part way through one.
    pending: Vec<u8>,
    /// The source's first bytes, kept until there are enough to tell its byte
    /// order mark, and `None` from then on.
    head: Option<Vec<u8>>,
    /// The `Core\Charset` case the program asked for, read once the start is
    /// known.
    asked: Value,
    /// The source's charset, decoded one chunk at a time, or `None` where the
    /// octets are UTF-8 already and each field is checked as it ends.
    decoder: Option<crate::encoding::StreamDecoder>,
    /// How much of [`RowReader::pending`] the DFA has taken.
    at: usize,
    /// The field being unescaped, across as many turns as it takes.
    field: Vec<u8>,
    /// The buffer [`RowReader::field`] is unescaped through, [`CELL`] wide.
    cell: Vec<u8>,
    /// The record being assembled, one field per column read so far.
    record: Vec<Vec<u8>>,
    /// The header's names, where `{ header: true }` asked for them.
    names: Vec<NvsStr>,
    /// Whether the first record is the header rather than a row.
    header: bool,
    /// Whether the source has reached its end.
    eof: bool,
    /// Whether the DFA has answered its last record, after which this reader
    /// holds no buffers at all.
    done: bool,
}

/// What one turn of [`RowReader::step`] produced.
enum Step {
    /// A whole record, keyed as [`row`] keys one.
    Record(NvsArray),
    /// Everything fed so far is taken, and the file has not ended yet.
    NeedInput,
    /// The document is over.
    End,
    /// A field that is not UTF-8, ending on this line. The reader has given up
    /// its buffers, as at [`Step::End`].
    NotText(u64),
    /// The request cannot afford the next field or row. The reader has given
    /// up its buffers, as at [`Step::End`].
    OverMemory,
    /// The request's deadline has passed. The reader has given up its
    /// buffers, as at [`Step::End`].
    Stopped,
}

/// Why [`RowReader::feed`] could not take a chunk.
enum Unfed {
    /// The byte at this offset in the source is not text in the charset.
    NotText(u64),
    /// The decoder's `FATAL` for a charset value that is no case, or the
    /// memory limit's.
    Fault(Fault),
}

impl RowReader {
    /// The next record out of the bytes this reader already holds, or what it
    /// needs in order to answer one.
    ///
    /// A header record is consumed here rather than answered, so the first
    /// record a `{ header: true }` walk hands out is the first data row — which
    /// is `parse`'s rule, kept in the one place either member decides it.
    ///
    /// Each call into the reader, and each request for more input, is one step
    /// of `deadline`. A call into the reader is given at most [`DFA_INPUT`]
    /// bytes. Once `deadline` has stopped, the walk ends as at
    /// [`Step::OverMemory`].
    fn step(&mut self, deadline: &mut nvs_runtime::DeadlineBatch) -> Step {
        loop {
            if self.done {
                return Step::End;
            }
            if deadline.stopped() {
                self.finish();
                return Step::Stopped;
            }
            if self.at >= self.pending.len() && !self.eof {
                return Step::NeedInput;
            }
            let most = if self.begun { DFA_INPUT } else { 1 };
            let input = &self.pending[self.at..self.pending.len().min(self.at + most)];
            self.begun = true;
            let (result, taken, written) = self.reader.read_field(input, &mut self.cell);
            self.at += taken;
            // A field that never ends grows for as long as the source lasts.
            if crate::regex::grow_bytes(&mut self.field, written, ROWS_MEMBER).is_err() {
                self.finish();
                return Step::OverMemory;
            }
            self.field.extend_from_slice(&self.cell[..written]);
            match result {
                // The chunk ended mid-field, or the field is longer than the
                // buffer: keep what has been written and go round for more.
                // Reading past the end is how the reader is told the document
                // has ended, which is what closes the final record.
                csv_core::ReadFieldResult::InputEmpty | csv_core::ReadFieldResult::OutputFull => {}
                csv_core::ReadFieldResult::Field { record_end } => {
                    // The file's bytes are checked here, where they become a
                    // `string` (`rule:types/string-is-utf8`). `line()` counts
                    // every `LF` taken, so the terminator this call took is
                    // taken back out to name the line the field ends on.
                    if std::str::from_utf8(&self.field).is_err() {
                        let ended = taken > 0 && self.pending[self.at - 1] == b'\n';
                        let line = self.reader.line() - u64::from(ended);
                        self.finish();
                        return Step::NotText(line);
                    }
                    if !affords_field(&self.record) {
                        self.finish();
                        return Step::OverMemory;
                    }
                    self.record.push(std::mem::take(&mut self.field));
                    if record_end {
                        if self.header && self.names.is_empty() {
                            let Some(names) = header_names(&mut self.record) else {
                                self.finish();
                                return Step::OverMemory;
                            };
                            self.names = names;
                        } else {
                            let Some(built) = row(&self.record, &self.names) else {
                                self.finish();
                                return Step::OverMemory;
                            };
                            // Cleared rather than taken, so the next record
                            // reuses the fields' own allocation.
                            self.record.clear();
                            return Step::Record(built);
                        }
                    }
                }
                csv_core::ReadFieldResult::End => {
                    self.finish();
                    return Step::End;
                }
            }
        }
    }

    /// Takes the bytes just read off the file — or, where `chunk` is empty,
    /// marks the end of it, which is how `csv-core` is told to flush the record
    /// it is part way through.
    ///
    /// The first [`StreamDecoder::MARK`](crate::encoding::StreamDecoder::MARK)
    /// bytes are kept until the byte order mark can be told, and then the
    /// charset is chosen once. A chunk in another charset is decoded here, so
    /// the DFA only ever reads UTF-8.
    fn feed(&mut self, chunk: &[u8]) -> Result<(), Unfed> {
        self.pending.clear();
        self.at = 0;
        let last = chunk.is_empty();
        if let Some(head) = &mut self.head {
            crate::regex::grow_bytes(head, chunk.len(), ROWS_MEMBER).map_err(Unfed::Fault)?;
            head.extend_from_slice(chunk);
            if head.len() < crate::encoding::StreamDecoder::MARK && !last {
                return Ok(());
            }
            let head = self.head.take().unwrap_or_default();
            let (skip, decoder) =
                crate::encoding::StreamDecoder::start(&self.asked, &head, ROWS_MEMBER)
                    .map_err(Unfed::Fault)?;
            self.decoder = decoder;
            self.take(&head[skip..], false)?;
            if last {
                self.take(&[], true)?;
            }
        } else {
            self.take(chunk, last)?;
        }
        self.eof = last;
        Ok(())
    }

    /// Appends `raw` to [`RowReader::pending`], decoded where the source is
    /// not UTF-8. A chunk of the program's own may be a whole document, so its
    /// room is asked of the request's memory limit first.
    fn take(&mut self, raw: &[u8], last: bool) -> Result<(), Unfed> {
        let room = self
            .decoder
            .as_ref()
            .map_or(Some(raw.len()), |decoder| decoder.room(raw.len()))
            .unwrap_or(usize::MAX);
        crate::regex::grow_bytes(&mut self.pending, room, ROWS_MEMBER).map_err(Unfed::Fault)?;
        match &mut self.decoder {
            None => {
                self.pending.extend_from_slice(raw);
                Ok(())
            }
            Some(decoder) => decoder
                .decode(raw, last, &mut self.pending)
                .map_err(Unfed::NotText),
        }
    }

    /// Gives up every buffer at the end of the walk, leaving a reader that
    /// answers [`Step::End`] to anything asked of it.
    ///
    /// The entry stays in the request's table rather than being taken out of
    /// it, so a `foreach` over a drained walk answers no records where a
    /// missing reader would be a fault. What that costs is the table's own
    /// `Option<Box<…>>`, which a key that is never reused costs anyway.
    fn finish(&mut self) {
        self.done = true;
        self.source = None;
        self.head = None;
        self.decoder = None;
        self.pending = Vec::new();
        self.cell = Vec::new();
        self.field = Vec::new();
        self.record = Vec::new();
        self.names = Vec::new();
    }
}

impl nvs_runtime::HeldReader for RowReader {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// The member every message of the walk names.
const ROWS_MEMBER: &str = "Core\\Csv::rows";

/// The catchable `ParseError` a walk raises for a field that is not UTF-8,
/// naming the file's path, or `the source` for bytes and chunks.
///
/// `ParseError` because the source does not match the format the program asked
/// for, which is what `Core\Json::decode` throws for a document that is not
/// JSON. Replacing the bad bytes with U+FFFD is declined: it changes the data
/// without a word, and a later check could still be fooled by an overlong form.
fn not_text(origin: &str, line: u64) -> Fault {
    Fault::thrown_as(
        nvs_runtime::ThrownClass::Parse,
        format!("{ROWS_MEMBER}: line {line} of {origin} has a field that is not valid UTF-8"),
    )
}

/// The catchable `ParseError` for a source that is not text in its charset,
/// naming the offset of the first wrong byte, as `Core\Encoding::decodeText`
/// names it, and the charset.
fn not_in_charset(origin: &str, offset: u64, case: &str) -> Fault {
    Fault::thrown_as(
        nvs_runtime::ThrownClass::Parse,
        format!(
            "{ROWS_MEMBER}: byte {offset} of {origin} is not text in `Core\\Charset::{case}`. \
             Set the `charset` option to the charset the file is written in"
        ),
    )
}

/// The walk's parked parse state, as the type this module filed it as.
///
/// # Errors
///
/// A [`Fault::fatal`] where the task holds no such reader. The key is written by
/// [`nvs_core_csv_rows`] and by nothing else, and a drained walk keeps its entry
/// rather than giving it up, so the one way to reach it is a walk a child task
/// returned: handle keys are unique in the process.
fn reader_at(ctx: &mut nvs_runtime::Ctx, key: u64) -> Result<&mut RowReader, Fault> {
    ctx.open_reader_mut(key)
        .and_then(|reader| reader.as_any_mut().downcast_mut::<RowReader>())
        .ok_or_else(|| {
            Fault::fatal(format!(
                "A `{ROWS_NAME}` walk was read in a task other than the one that called \
                 `Core\\Csv::rows`. A walk works only in that task."
            ))
        })
}

/// The next record of `key`'s walk, reading the source wherever the parked
/// state has run out — `None` at the end of the document. `holder` is the
/// value [`ByteSource::from_arg`] gave.
///
/// **The source is taken out of the parse state for one read**, because the
/// read needs the context the state is filed in. The chunk it lends is copied
/// into [`RowReader::pending`], and the source goes back before the next step.
/// A read that fails ends the walk, so a later `advance()` answers `false`.
///
/// # Errors
///
/// [`ByteSource::next_chunk`]'s: a `RuntimeError` for a file closed under the
/// walk, an `IOError` for a read the operating system refused, and whatever a
/// walk of chunks throws. [`not_text`]'s `ParseError`, and [`reader_at`]'s
/// fatal for a key no walk filed.
///
/// The deadline's `FATAL` once the request's deadline has passed. One record
/// can span the whole source, so one `advance()` can read all of it.
/// [`RowReader::step`] counts its work on a [`nvs_runtime::DeadlineBatch`]
/// made for this call, and [`DFA_INPUT`] owns how often that polls. A stop
/// ends the walk.
fn next_record(
    ctx: &mut nvs_runtime::Ctx,
    key: u64,
    holder: Value,
) -> Result<Option<NvsArray>, Fault> {
    let mut deadline = nvs_runtime::DeadlineBatch::new(ctx);
    loop {
        let reader = reader_at(ctx, key)?;
        match reader.step(&mut deadline) {
            Step::Record(record) => return Ok(Some(record)),
            Step::End => return Ok(None),
            Step::NotText(line) => return Err(not_text(&reader.origin, line)),
            Step::OverMemory => return Err(over_memory("rows")),
            Step::Stopped => return deadline.finish(ctx, ROWS_MEMBER).map(|()| None),
            Step::NeedInput => {}
        }
        // Unreachable from source, with no diagnostic to name: [`rows_step`]
        // refuses a walk whose source is out for the read below.
        let mut source = reader.source.take().ok_or_else(|| {
            Fault::fatal(format!(
                "internal error: a `{ROWS_NAME}` walk lost its source"
            ))
        })?;
        let fed = match source.next_chunk(ctx, holder) {
            // An empty chunk of a walk is not the end, so it is not fed: the
            // next step asks for more input again.
            Ok(Some(chunk)) if chunk.bytes().is_empty() => Ok(()),
            // An empty feed is how the DFA is told the document has ended.
            Ok(chunk) => reader_at(ctx, key).and_then(|reader| {
                match reader.feed(chunk.as_ref().map_or(&[], |chunk| chunk.bytes())) {
                    Ok(()) => Ok(()),
                    Err(Unfed::Fault(fault)) => Err(fault),
                    Err(Unfed::NotText(offset)) => {
                        let case = reader.decoder.as_ref().map_or("Utf8", |d| d.case());
                        Err(not_in_charset(&reader.origin, offset, case))
                    }
                }
            }),
            Err(fault) => Err(fault),
        };
        let reader = reader_at(ctx, key)?;
        match fed {
            Ok(()) => reader.source = Some(source),
            Err(fault) => {
                drop(source);
                reader.finish();
                return Err(fault);
            }
        }
    }
}

/// One step of the walk: the next record parked into [`ROWS_RECORD_AT`], and
/// whether there was one.
///
/// # Errors
///
/// [`next_record`]'s, a `LogicError` where the walk's own source calls this
/// ([`crate::instance::inside_its_own_step`]), and a [`Fault::fatal`] for a
/// receiver whose slots hold
/// the wrong shape — this crate's paste error rather than a program's.
fn rows_step(ctx: &mut nvs_runtime::Ctx, value: Value) -> Result<Value, Fault> {
    let member = nvs_runtime::sequence::ADVANCE;
    let receiver = crate::instance::receiver(value, &ROWS, member)?;
    let key = crate::instance::slot(receiver, ROWS_READER_AT)
        .as_uint()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{ROWS_NAME}::{member} expected {:?} in its `{}` slot",
                Tag::Uint,
                ROWS.slots[ROWS_READER_AT]
            ))
        })?;
    // The source is out of the parse state only while a read of it runs.
    // The refusal comes before any slot is written, so nothing the running
    // `advance()` borrowed from the receiver's slots is freed under it.
    let reader = reader_at(ctx, key)?;
    if reader.source.is_none() && !reader.done {
        return Err(crate::instance::inside_its_own_step(&ROWS));
    }
    let holder = crate::instance::slot(receiver, ROWS_SOURCE_AT);
    // `set_slot` releases what it displaces, so the record the previous
    // `advance()` parked is freed right here unless the loop body is still
    // holding it — and the end of the walk clears the slot rather than leaving
    // the last record in it, which is what makes the footprint one record
    // whatever the document held. The end and a failure both free the source
    // value too: the walk reads nothing more.
    match next_record(ctx, key, holder) {
        Ok(Some(record)) => {
            crate::instance::set_slot(receiver, ROWS_RECORD_AT, Value::array(record));
            Ok(Value::bool(true))
        }
        ended => {
            crate::instance::set_slot(receiver, ROWS_RECORD_AT, Value::null());
            crate::instance::set_slot(receiver, ROWS_SOURCE_AT, Value::null());
            ended.map(|_| Value::bool(false))
        }
    }
}

/// The record the last `advance()` read, with a reference of its own: the slot
/// keeps its until the next step, so a loop body that keeps a record keeps a
/// value nothing can invalidate.
///
/// # Errors
///
/// A [`Fault::fatal`] for a receiver that is not one of this class's
/// instances, which compiled code cannot produce.
fn rows_record(value: Value) -> Result<Value, Fault> {
    crate::instance::current_element(value, &ROWS, ROWS_RECORD_AT, Tag::Null)
}

nvs_runtime::nvs_helper! {
    /// `Core\Csv::rows(Core\Bytes::Source|Core\Bytes::Chunks $source,
    /// {separator?, quote?, escape?, header?: bool, charset?: Core\Charset}):
    /// Core\Csv\Rows<string>` —
    /// `fgetcsv`'s other half, as a value a `foreach` walks.
    ///
    /// **Nothing is read here.** The dialect is checked, the source is taken
    /// (`crate::byte_source`), the parse state is parked on the request, and
    /// the walk is answered standing on no record — so the first read is the
    /// first `advance()`, and a program that names a walk and never takes it
    /// has read nothing. This module's docs own what the walk holds, why it is
    /// taken once, and why it needs no capability of its own: a file's door is
    /// `Core\IO::open`'s and this handle has been through it, and every other
    /// source is bytes the request already holds or reads.
    ///
    /// # Errors
    ///
    /// [`dialect_byte`]'s and [`distinct`]'s, for a dialect that is not
    /// distinct single ASCII bytes, and [`ByteSource::from_arg`]'s, such as
    /// the `RuntimeError` for a file that is already closed.
    fn nvs_core_csv_rows(ctx, args: [6]) {
        let separator = dialect_byte(&args[1], "rows", "separator")?;
        let quote = dialect_byte(&args[2], "rows", "quote")?;
        let escape = optional_dialect_byte(&args[3], "rows", "escape")?;
        let header = boolean(&args[4], "rows", "the `header` option")?;
        distinct(
            &[Some(separator), Some(quote), escape]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>(),
            "rows",
        )?;
        // A closed file is refused here, where the program can still see which
        // call was wrong, rather than at the first `advance()` inside a
        // `foreach` header. The holder's reference goes into the walk's slot.
        let (source, holder) = ByteSource::from_arg(ctx, args[0], ROWS_MEMBER)?;
        let origin = source.path().unwrap_or("the source").to_owned();
        let key = ctx.hold_open_reader(Box::new(RowReader {
            source: Some(source),
            origin,
            reader: csv_core::ReaderBuilder::new()
                .delimiter(separator)
                .quote(quote)
                .escape(escape)
                .build(),
            begun: false,
            pending: Vec::new(),
            head: Some(Vec::new()),
            asked: args[5],
            decoder: None,
            at: 0,
            field: Vec::new(),
            cell: vec![0_u8; CELL],
            record: Vec::new(),
            names: Vec::new(),
            header,
            eof: false,
            done: false,
        }));
        Ok(crate::instance::build(
            &ROWS,
            [Value::uint(key), holder, Value::null()],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterable<array<string>>::iterate(): Iterator<array<string>>` — the walk
    /// itself, because the next record does not exist when the walk is named.
    ///
    /// Not a registered member: it is reached by name through this class's
    /// method table, so its receiver is **transferred** rather than borrowed,
    /// and handing that reference straight back out is what makes the cursor
    /// the open walk rather than a copy of it.
    unsafe fn nvs_core_csv_rows_iterate(_ctx, args: [1]) {
        crate::instance::receiver(args[0], &ROWS, nvs_runtime::sequence::ITERATE)?;
        Ok(args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<array<string>>::advance(): bool` — reads the next record off
    /// the file, answering `false` at the end of the document and giving up
    /// the walk's buffers there.
    unsafe fn nvs_core_csv_rows_advance(ctx, args: [1]), releases receiver {
        rows_step(ctx, args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<array<string>>::current(): array<string>` — the record the
    /// last `advance()` read, and the only one this walk is holding.
    unsafe fn nvs_core_csv_rows_current(_ctx, args: [1]), releases receiver {
        rows_record(args[0])
    }
}

#[cfg(test)]
mod tests {
    use nvs_runtime::{Ctx, OutputSink, OwnedValue, call};

    use super::{NvsArray, NvsStr, Tag, Value, dialect_byte, distinct, write_field};

    /// Runs one member through the `rule:errors/propagation` boundary compiled code reaches it
    /// at, releasing every value this test built afterwards — the helper
    /// convention borrows, so the caller still owns them.
    fn run(member: nvs_runtime::Helper, args: &[Value]) -> Result<Value, i32> {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let result = call(member, &mut ctx, args);
        for arg in args {
            #[expect(
                unsafe_code,
                reason = "this test owns the one reference it built for each \
                          argument, and the helper borrowed rather than \
                          consumed it"
            )]
            drop(unsafe { OwnedValue::from_raw(*arg) });
        }
        result
    }

    /// A `string` argument.
    fn s(text: &str) -> Value {
        Value::text(text)
    }

    /// `parse` over the default dialect, as the key/value pairs of each row.
    fn parse(text: &str, header: bool) -> Vec<Vec<(String, String)>> {
        let answer = run(
            super::nvs_core_csv_parse::HELPER,
            &[s(text), s(","), s("\""), s(""), Value::bool(header)],
        )
        .expect("the default dialect never throws");
        let out = read(&answer);
        #[expect(
            unsafe_code,
            reason = "a returned heap value carries one fresh reference, which \
                      the caller owns"
        )]
        drop(unsafe { OwnedValue::from_raw(answer) });
        out
    }

    /// A reader kept from a call that stopped inside a quoted field starts the
    /// next document at its first record, and a call in another dialect builds
    /// its own reader.
    #[test]
    fn a_kept_reader_starts_each_document_at_its_start() {
        let first = parse("a,\"open\n", false);
        assert_eq!(first.len(), 1);
        assert_eq!(parse("x,y\n", false), parse_fresh("x,y\n"));

        let semicolons = run(
            super::nvs_core_csv_parse::HELPER,
            &[s("x;y\n"), s(";"), s("\""), s(""), Value::bool(false)],
        )
        .expect("a semicolon dialect parses");
        assert_eq!(read(&semicolons), parse_fresh("x,y\n"));
        #[expect(
            unsafe_code,
            reason = "a returned heap value carries one fresh reference, which \
                      the caller owns"
        )]
        drop(unsafe { OwnedValue::from_raw(semicolons) });
        assert_eq!(parse("x,y\n", false), parse_fresh("x,y\n"));
    }

    /// `parse` over the default dialect with no reader kept on this thread.
    fn parse_fresh(text: &str) -> Vec<Vec<(String, String)>> {
        super::READER.with_borrow_mut(|kept| *kept = None);
        parse(text, false)
    }

    /// One record's key/value pairs, in slot order — the shape both members
    /// that answer records are read through, so a walked record and a parsed
    /// one are compared as they are rather than as two shapes.
    fn cells(record: &Value) -> Vec<(String, String)> {
        let record = crate::arr::borrowed(record.array_ptr().expect("every record is an array"));
        let mut out = Vec::new();
        let mut slot = 0;
        while let Some(live) = record.next_slot(slot) {
            slot = live + 1;
            let key = record.key_at(live).expect("a live slot has a key");
            let value = record.value_at(live).expect("a live slot has a value");
            out.push((
                String::from_utf8(key.as_bytes().to_vec()).expect("a key is text"),
                String::from_utf8(
                    value
                        .as_str_bytes()
                        .expect("every cell is a string")
                        .to_vec(),
                )
                .expect("a cell is text"),
            ));
        }
        out
    }

    /// Every row of a `parse` answer, as its key/value pairs in order.
    fn read(answer: &Value) -> Vec<Vec<(String, String)>> {
        let rows = crate::arr::borrowed(answer.array_ptr().expect("`parse` answers an array"));
        let mut out = Vec::new();
        let mut slot = 0;
        while let Some(live) = rows.next_slot(slot) {
            slot = live + 1;
            out.push(cells(
                &rows.value_at(live).expect("a live slot has a value"),
            ));
        }
        out
    }

    /// The fields a row holds, without their keys.
    fn fields(row: &[(String, String)]) -> Vec<&str> {
        row.iter().map(|(_, value)| value.as_str()).collect()
    }

    /// The keys a row holds.
    fn keys(row: &[(String, String)]) -> Vec<&str> {
        row.iter().map(|(key, _)| key.as_str()).collect()
    }

    #[test]
    fn a_trailing_newline_does_not_add_a_row() {
        let rows = parse("a,b\nc,d\n", false);
        assert_eq!(rows.len(), 2);
        assert_eq!(fields(&rows[1]), ["c", "d"]);
        assert_eq!(keys(&rows[0]), ["0", "1"]);
    }

    #[test]
    fn a_document_without_a_trailing_newline_still_ends_its_record() {
        let rows = parse("a,b", false);
        assert_eq!(rows.len(), 1);
        assert_eq!(fields(&rows[0]), ["a", "b"]);
    }

    #[test]
    fn a_blank_line_is_not_a_record() {
        assert_eq!(parse("a\n\nb\n", false).len(), 2);
    }

    #[test]
    fn empty_text_is_no_rows_at_all() {
        assert!(parse("", false).is_empty());
    }

    /// RFC 4180 § 2.5-2.7, the three things a quoted field is for.
    // covers: Core\Csv::parse
    #[test]
    fn a_quoted_field_holds_the_separator_a_newline_and_a_doubled_quote() {
        let rows = parse("\"a,b\",\"c\r\nd\",\"e\"\"f\"\n", false);
        assert_eq!(fields(&rows[0]), ["a,b", "c\r\nd", "e\"f"]);
    }

    #[test]
    fn crlf_terminates_a_record_as_lf_does() {
        let rows = parse("a,b\r\nc,d\r\n", false);
        assert_eq!(rows.len(), 2);
        assert_eq!(fields(&rows[1]), ["c", "d"]);
    }

    // covers: Core\Csv::parse
    #[test]
    fn a_header_keys_every_later_row_and_is_not_one() {
        let rows = parse("name,qty\nfig,2\n", true);
        assert_eq!(rows.len(), 1);
        assert_eq!(keys(&rows[0]), ["name", "qty"]);
        assert_eq!(fields(&rows[0]), ["fig", "2"]);
    }

    /// This module's docs own both halves of the ragged rule.
    #[test]
    fn a_ragged_row_keys_its_surplus_by_column_and_pads_nothing() {
        let rows = parse("a,b\n1,2,3\n4\n", true);
        assert_eq!(keys(&rows[0]), ["a", "b", "2"]);
        assert_eq!(keys(&rows[1]), ["a"]);
        assert_eq!(fields(&rows[1]), ["4"]);
    }

    #[test]
    fn a_repeated_column_name_keeps_the_last_field() {
        let rows = parse("a,a\n1,2\n", true);
        assert_eq!(keys(&rows[0]), ["a"]);
        assert_eq!(fields(&rows[0]), ["2"]);
    }

    /// The writer's one rule, over every byte that triggers it.
    #[test]
    fn a_field_is_quoted_only_where_a_byte_would_change_the_parse() {
        let mut out = nvs_runtime::budget::ByteWriter::new();
        write_field(&mut out, b"plain text", b',', b'"');
        write_field(&mut out, b"|", b',', b'"');
        write_field(&mut out, b"a,b", b',', b'"');
        write_field(&mut out, b"a\"b", b',', b'"');
        write_field(&mut out, b"a\nb", b',', b'"');
        write_field(&mut out, b"\"\"", b',', b'"');
        assert_eq!(
            String::from_utf8(out.finish().expect("no ceiling")).expect("ascii"),
            "plain text|\"a,b\"\"a\"\"b\"\"a\nb\"\"\"\"\"\"\""
        );
    }

    /// One record as a list of fields, keyed by position.
    fn list(fields: &[&str]) -> Value {
        let mut out = NvsArray::new();
        for field in fields {
            out.append(s(field));
        }
        Value::array(out)
    }

    /// A `string` answer as text.
    fn text(value: &Value) -> String {
        String::from_utf8(
            value
                .as_str_bytes()
                .expect("`format` answers a string")
                .to_vec(),
        )
        .expect("the document is text")
    }

    /// `Core\Csv::format` as a program reaches it — through the symbol the
    /// registry row names, with the rows in slot 0, the dialect in slots 1 and
    /// 2 and the column names in slot 3.
    ///
    /// The quoting rule itself is pinned above over [`write_field`], and the
    /// round trip is pinned from Novis. What the member can get wrong is the
    /// seam: a dialect byte read out of the other slot, a header written as a
    /// row rather than before them, a record rendered by its keys instead of
    /// its values, and a refusal that answers a document anyway. Neither
    /// dialect byte here is the default, so any of those renders a document
    /// that is visibly not this one.
    // covers: Core\Csv::format
    #[test]
    fn the_member_writes_the_header_first_and_takes_every_row_by_its_values() {
        // A record keyed by column names, as `parse({ header: true })` answers
        // one: its values are written in slot order and its keys nowhere,
        // which is what makes a parsed document safe to write straight back.
        let mut keyed = NvsArray::new();
        keyed.set(NvsStr::new(b"qty"), s("2"));
        keyed.set(NvsStr::new(b"name"), s("a'b"));
        let mut rows = NvsArray::new();
        rows.append(Value::array(keyed));
        rows.append(list(&["10", "plain"]));

        let document = run(
            super::nvs_core_csv_format::HELPER,
            &[
                Value::array(rows),
                s(";"),
                s("'"),
                list(&["qty", "name"]),
                s("\n"),
            ],
        )
        .expect("two distinct ASCII bytes are a dialect");
        assert_eq!(text(&document), "qty;name\n2;'a''b'\n10;plain\n");
        released(document);

        // No `header` option writes no header record, and no rows at all is
        // the empty document rather than a bare terminator.
        let empty = run(
            super::nvs_core_csv_format::HELPER,
            &[
                Value::array(NvsArray::new()),
                s(","),
                s("\""),
                Value::null(),
                s("\n"),
            ],
        )
        .expect("an empty table writes");
        assert_eq!(text(&empty), "");
        released(empty);

        // The separator and the quote must name two bytes, which is the one
        // refusal a source program reaches this member's own guard for.
        assert!(
            run(
                super::nvs_core_csv_format::HELPER,
                &[
                    Value::array(NvsArray::new()),
                    s(";"),
                    s(";"),
                    Value::null(),
                    s("\n"),
                ],
            )
            .is_err(),
            "one byte cannot be both the separator and the quote"
        );
    }

    /// A dialect option is one ASCII byte, and every other spelling throws
    /// rather than being truncated to a first byte.
    #[test]
    fn a_multi_byte_or_empty_separator_throws() {
        for spelling in ["", ";;", "€", "\n"] {
            let value = OwnedValue::text(spelling);
            assert!(dialect_byte(&value.get(), "parse", "separator").is_err());
        }
    }

    #[test]
    fn two_dialect_options_naming_one_byte_throw() {
        assert!(distinct(b",,", "parse").is_err());
        assert!(distinct(b",\"\\", "parse").is_ok());
    }

    /// A path in a scratch directory one case owns, and the guard that
    /// deletes the directory when the case ends.
    fn scratch(name: &str) -> (nvs_repo::Scratch, std::path::PathBuf) {
        let dir = nvs_repo::scratch("csv-rows");
        let path = dir.join(name);
        (dir, path)
    }

    /// A `Core\IO\File` over `path`, filed on `ctx` exactly as `Core\IO::open`
    /// files one, and the key it went in under.
    ///
    /// The door is that member's and not this one's, which is why a case here
    /// opens a descriptor without a capability: `rows` reads a handle that has
    /// already been through it.
    fn handle(ctx: &mut Ctx, path: &std::path::Path) -> (Value, u64) {
        let file = std::fs::File::open(path).expect("the case wrote this file");
        let key = ctx.hold_open_file(file);
        let opened = crate::io::file_handle(
            key,
            s(&path.display().to_string()),
            nvs_runtime::capability::Access::Read,
        );
        (opened, key)
    }

    /// The walk `rows` answers over an open handle, at the default dialect —
    /// taking over the handle's reference, as the member's caller does.
    fn walk(ctx: &mut Ctx, file: Value, header: bool) -> Value {
        walk_in(ctx, file, header, UTF8)
    }

    /// `Core\Charset::Utf8`'s, `Utf16Le`'s and `Latin1`'s integers.
    const UTF8: i64 = 0;
    const UTF16LE: i64 = 1;
    const LATIN1: i64 = 4;

    /// [`walk`], with the `Core\Charset` case `charset`.
    fn walk_in(ctx: &mut Ctx, file: Value, header: bool, charset: i64) -> Value {
        let args = [
            file,
            s(","),
            s("\""),
            s(""),
            Value::bool(header),
            Value::int(charset),
        ];
        let answer = call(super::nvs_core_csv_rows::HELPER, ctx, &args)
            .expect("the default dialect over an open handle never throws");
        for arg in &args {
            #[expect(
                unsafe_code,
                reason = "this case owns the one reference it built for each \
                          argument, and the helper borrowed rather than \
                          consumed it"
            )]
            drop(unsafe { OwnedValue::from_raw(*arg) });
        }
        answer
    }

    /// One `advance()` of a walk.
    fn advanced(ctx: &mut Ctx, rows: Value) -> bool {
        super::rows_step(ctx, rows)
            .expect("a walk over a readable file answers every step")
            .as_bool()
            .expect("`advance` answers a `bool`")
    }

    /// The record a walk is standing on, with the reference `current()` hands
    /// its caller.
    fn standing(rows: Value) -> Value {
        super::rows_record(rows).expect("a walk answers the record it is standing on")
    }

    /// Drops the one reference this frame owns, exactly as a member's caller
    /// would.
    fn released(value: Value) {
        #[expect(
            unsafe_code,
            reason = "the reference released here is the one the case owns, and \
                      every other one is accounted for where it was taken"
        )]
        unsafe {
            drop(OwnedValue::from_raw(value));
        }
    }

    /// How many owners hold `record` — the case's own reference plus whatever
    /// the walk is still holding.
    fn owners(record: &Value) -> usize {
        let ptr = record.array_ptr().expect("every record is an array");
        #[expect(
            unsafe_code,
            reason = "the case keeps a reference of its own to every record it \
                      asks about, so each one is live for the whole test"
        )]
        unsafe {
            nvs_runtime::NvsArray::refcount_of(ptr)
        }
    }

    /// The walk is a read rather than a parse of something already read:
    /// naming it takes no octets at all, each `advance()` answers the next
    /// record, and what it answers is `parse`'s reading of the same document —
    /// quoted field holding a separator and a terminator included, which is
    /// what a reader fed a chunk at a time is liable to get wrong.
    // covers: Core\Csv::rows
    #[test]
    fn csv_rows_reads_a_file_one_record_at_a_time() {
        const DOCUMENT: &str = "name,note,qty\nfig,\"a, b\nc\",2\nplum,plain,7\n";

        let (_dir, path) = scratch("orders.csv");
        std::fs::write(&path, DOCUMENT).expect("the document this case walks");

        let mut ctx = Ctx::new(OutputSink::Sink);
        let (file, _) = handle(&mut ctx, &path);
        let rows = walk(&mut ctx, file, true);
        let receiver = rows.obj_ptr().expect("`rows` answers an object");
        let key = crate::instance::slot(receiver, super::ROWS_READER_AT)
            .as_uint()
            .expect("the walk files its parse state under a key");

        // Nothing is read by `rows` itself: no chunk taken, no end of file
        // seen, and no header consumed.
        let parked = super::reader_at(&mut ctx, key).expect("the walk parks its state");
        assert!(
            parked.pending.is_empty() && !parked.eof && parked.names.is_empty(),
            "naming a walk reads no octets — the first read is the first `advance`"
        );

        let mut seen = Vec::new();
        while advanced(&mut ctx, rows) {
            let record = standing(rows);
            seen.push(cells(&record));
            released(record);
        }

        assert_eq!(
            seen,
            parse(DOCUMENT, true),
            "a walked document and a parsed one are one reading of the same bytes"
        );
        assert_eq!(seen.len(), 2, "the header is consumed and is not a record");
        assert_eq!(keys(&seen[0]), ["name", "note", "qty"]);
        assert_eq!(fields(&seen[0]), ["fig", "a, b\nc", "2"]);
        assert_eq!(fields(&seen[1]), ["plum", "plain", "7"]);

        assert_eq!(
            crate::instance::slot(receiver, super::ROWS_RECORD_AT).tag(),
            Some(Tag::Null),
            "the end of the walk clears the record rather than leaving the last one in it"
        );
        released(rows);
    }

    /// The member's promise, measured where [`super::rows_step`] keeps it: a
    /// walk over a document of any size holds one record and a bounded read
    /// buffer, never the document.
    ///
    /// **Asserted by weighing the parked reader after every step and by
    /// counting the records the walk still owns**, rather than by reading the
    /// slot: a member that read the file in and parsed it would answer every
    /// record correctly and fail the first weighing, and one that cleared
    /// nothing at the end would pass both and fail the line after them. A
    /// document many reads long, because the number the answer must not depend
    /// on is the document's size. Under Miri the reads are smaller and the
    /// document is fewer, wider records, because each record is a call and
    /// each byte is parsed, and Miri pays for every one.
    // covers: Core\Csv::rows
    #[test]
    fn csv_rows_holds_one_record_and_never_the_document() {
        let (records, pad) = if cfg!(miri) { (48, 190) } else { (40_000, 0) };

        let zeros = "0".repeat(pad);
        let mut document = String::from("id,amount\n");
        for n in 0..records {
            document.push_str(&format!("{n},{zeros}{}\n", n * 3));
        }
        assert!(
            document.len() > crate::byte_source::READ_CHUNK * 4,
            "the document has to be several reads long for the bound below to mean anything"
        );
        let (_dir, path) = scratch("ledger.csv");
        std::fs::write(&path, &document).expect("the document this case walks");

        let mut ctx = Ctx::new(OutputSink::Sink);
        let (file, _) = handle(&mut ctx, &path);
        let rows = walk(&mut ctx, file, true);
        let receiver = rows.obj_ptr().expect("`rows` answers an object");
        let key = crate::instance::slot(receiver, super::ROWS_READER_AT)
            .as_uint()
            .expect("the walk files its parse state under a key");

        // One reference of the case's own per record, so that a record the
        // walk has let go of is still live enough to be counted.
        let mut held: Vec<Value> = Vec::new();
        let mut heaviest = 0;
        while advanced(&mut ctx, rows) {
            let record = standing(rows);
            assert_eq!(
                owners(&record),
                2,
                "the slot and the caller of `current` are a record's two owners"
            );
            if let Some(previous) = held.last() {
                assert_eq!(
                    owners(previous),
                    1,
                    "parking a record releases the one before it"
                );
            }
            held.push(record);

            let parked = super::reader_at(&mut ctx, key).expect("the walk parks its state");
            heaviest = heaviest.max(
                parked.pending.len()
                    + parked.cell.len()
                    + parked.field.len()
                    + parked.record.iter().map(Vec::len).sum::<usize>()
                    + parked
                        .names
                        .iter()
                        .map(|name| name.as_bytes().len())
                        .sum::<usize>(),
            );
        }

        assert_eq!(
            held.len(),
            records,
            "every record of the document is walked"
        );
        assert!(
            heaviest <= crate::byte_source::READ_CHUNK + super::CELL + 128,
            "a walk holds one chunk, one field's buffer and one record — it held {heaviest} \
             bytes over a document of {}",
            document.len()
        );
        assert!(
            held.iter().all(|record| owners(record) == 1),
            "the end of the walk holds no record at all"
        );

        let parked = super::reader_at(&mut ctx, key).expect("the entry outlives the walk");
        assert!(
            parked.done && parked.pending.is_empty() && parked.cell.is_empty(),
            "the end of the walk gives up its buffers rather than holding them for the request"
        );
        assert!(
            !advanced(&mut ctx, rows),
            "a drained walk answers no records rather than faulting"
        );

        for record in held {
            released(record);
        }
        released(rows);
    }

    /// A `bytes` value per chunk, as an `array<bytes>` gives them.
    fn chunked(pieces: &[&[u8]]) -> Value {
        let mut array = NvsArray::new();
        for piece in pieces {
            array.append(Value::bytes(NvsStr::new(piece)));
        }
        Value::array(array)
    }

    /// Every record of a walk over `source`, as the key/value pairs of each.
    fn walked(source: Value, header: bool) -> Vec<Vec<(String, String)>> {
        walked_in(source, header, UTF8)
    }

    /// [`walked`], with the `Core\Charset` case `charset`.
    fn walked_in(source: Value, header: bool, charset: i64) -> Vec<Vec<(String, String)>> {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let rows = walk_in(&mut ctx, source, header, charset);
        let mut seen = Vec::new();
        while advanced(&mut ctx, rows) {
            let record = standing(rows);
            seen.push(cells(&record));
            released(record);
        }
        let receiver = rows.obj_ptr().expect("`rows` answers an object");
        assert_eq!(
            crate::instance::slot(receiver, super::ROWS_SOURCE_AT).tag(),
            Some(Tag::Null),
            "the end of the walk frees the source"
        );
        released(rows);
        seen
    }

    /// A walk of chunks gives `parse`'s reading of the document the chunks
    /// make, one record per `advance()`, and nothing is read before the first.
    // covers: Core\Csv::rows
    #[test]
    fn csv_rows_reads_an_iterable_of_chunks_one_record_at_a_time() {
        const DOCUMENT: &str = "name,note,qty\nfig,\"a, b\nc\",2\nplum,plain,7\n";
        let pieces: Vec<&[u8]> = DOCUMENT.as_bytes().chunks(5).collect();

        let mut ctx = Ctx::new(OutputSink::Sink);
        let rows = walk(&mut ctx, chunked(&pieces), true);
        let receiver = rows.obj_ptr().expect("`rows` answers an object");
        let key = crate::instance::slot(receiver, super::ROWS_READER_AT)
            .as_uint()
            .expect("the walk files its parse state under a key");
        let parked = super::reader_at(&mut ctx, key).expect("the walk parks its state");
        assert!(
            parked.pending.is_empty() && !parked.eof,
            "naming a walk takes no chunk"
        );
        assert!(advanced(&mut ctx, rows), "the walk gives its first record");
        let first = standing(rows);
        assert_eq!(fields(&cells(&first)), ["fig", "a, b\nc", "2"]);
        released(first);
        let parked = super::reader_at(&mut ctx, key).expect("the walk parks its state");
        assert!(
            !parked.eof,
            "the first record is given before the last chunk is taken"
        );
        released(rows);

        assert_eq!(walked(chunked(&pieces), true), parse(DOCUMENT, true));
        assert_eq!(walked(chunked(&pieces), false), parse(DOCUMENT, false));
    }

    /// A record, a quoted field and a UTF-8 character cut across two chunks
    /// read as they do in one piece, from chunks and from one `bytes` value.
    // covers: Core\Csv::rows
    #[test]
    fn csv_rows_reads_a_record_cut_across_two_chunks() {
        let document = "id,name\n1,\"Zoë, \"\"the\"\" first\"\n2,last\n".as_bytes();
        let cut = document
            .iter()
            .position(|&byte| byte == 0xC3)
            .expect("the document has a two-byte character");
        let expected = parse(std::str::from_utf8(document).expect("UTF-8"), true);
        assert_eq!(fields(&expected[0]), ["1", "Zoë, \"the\" first"]);

        // Cut inside the character, inside the quoted field.
        let inside = [&document[..=cut], &document[cut + 1..]];
        assert_eq!(walked(chunked(&inside), true), expected);
        // Cut at every byte, so each one is its own chunk.
        let bytewise: Vec<&[u8]> = document.chunks(1).collect();
        assert_eq!(walked(chunked(&bytewise), true), expected);
        // An empty chunk is not the end of the document.
        let gapped = [&document[..4], &b""[..], &document[4..]];
        assert_eq!(walked(chunked(&gapped), true), expected);
        // One `bytes` value is the same document.
        assert_eq!(walked(Value::bytes(NvsStr::new(document)), true), expected);
    }

    /// The message of the step that throws, after `good` records.
    fn thrown_after(source: Value, charset: i64, good: usize) -> String {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let rows = walk_in(&mut ctx, source, false, charset);
        for _ in 0..good {
            assert!(advanced(&mut ctx, rows), "a record before the wrong byte");
        }
        let thrown = super::rows_step(&mut ctx, rows).expect_err("the wrong byte throws");
        released(rows);
        match thrown {
            nvs_runtime::Fault::Thrown(_, message) => message.into_owned(),
            other => panic!("a catchable error, not {other:?}"),
        }
    }

    /// A Latin-1 document is decoded one chunk at a time: the first record is
    /// given before the last chunk is read, and the walk never holds more than
    /// one decoded chunk. Without the option, the same bytes are not UTF-8.
    // covers: Core\Csv::rows
    #[test]
    fn csv_rows_decodes_latin1_one_chunk_at_a_time() {
        const DOCUMENT: &str = "name,city\nRenée,Zürich\nJosé,\"Málaga, Spain\"\nÅsa,Øresund\n";
        let latin1: Vec<u8> = DOCUMENT
            .chars()
            .map(|ch| u8::try_from(u32::from(ch)).expect("a Latin-1 character"))
            .collect();
        let pieces: Vec<&[u8]> = latin1.chunks(4).collect();
        let expected = parse(DOCUMENT, true);
        assert_eq!(fields(&expected[0]), ["Renée", "Zürich"]);
        assert_eq!(walked_in(chunked(&pieces), true, LATIN1), expected);
        assert_eq!(
            walked_in(Value::bytes(NvsStr::new(&latin1)), true, LATIN1),
            expected
        );

        let mut ctx = Ctx::new(OutputSink::Sink);
        let rows = walk_in(&mut ctx, chunked(&pieces), true, LATIN1);
        let receiver = rows.obj_ptr().expect("`rows` answers an object");
        let key = crate::instance::slot(receiver, super::ROWS_READER_AT)
            .as_uint()
            .expect("the walk files its parse state under a key");
        assert!(advanced(&mut ctx, rows), "the walk gives its first record");
        let first = standing(rows);
        assert_eq!(fields(&cells(&first)), ["Renée", "Zürich"]);
        released(first);
        let parked = super::reader_at(&mut ctx, key).expect("the walk parks its state");
        assert!(
            !parked.eof,
            "the first record is given before the last chunk"
        );
        assert!(
            parked.pending.len() <= 2 * 4,
            "one decoded chunk is held: {} bytes",
            parked.pending.len()
        );
        released(rows);

        let message = thrown_after(chunked(&pieces), UTF8, 1);
        assert!(message.contains("not valid UTF-8"), "{message}");
    }

    /// A UTF-16 character cut between two chunks, a surrogate pair included,
    /// reads as it does in one piece. A cut that the source never ends is not
    /// text, and the message gives its offset and the charset.
    // covers: Core\Csv::rows
    #[test]
    fn csv_rows_decodes_a_utf16_character_cut_across_two_chunks() {
        const DOCUMENT: &str = "id,name\n1,\"Zoë 😀, first\"\n2,last\n";
        let utf16: Vec<u8> = DOCUMENT.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let expected = parse(DOCUMENT, true);
        assert_eq!(fields(&expected[0]), ["1", "Zoë 😀, first"]);
        // Each byte is its own chunk, so every code unit and the pair are cut.
        let bytewise: Vec<&[u8]> = utf16.chunks(1).collect();
        assert_eq!(walked_in(chunked(&bytewise), true, UTF16LE), expected);
        let odd: Vec<&[u8]> = utf16.chunks(3).collect();
        assert_eq!(walked_in(chunked(&odd), true, UTF16LE), expected);

        // A high surrogate with nothing after it ends the source.
        let mut cut = "a\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<u8>>();
        cut.extend_from_slice(&0xD83D_u16.to_le_bytes());
        let message = thrown_after(Value::bytes(NvsStr::new(&cut)), UTF16LE, 1);
        assert!(
            message.contains("byte 4") && message.contains("Utf16Le"),
            "{message}"
        );
    }

    /// A UTF-8 or UTF-16 byte order mark is not part of the first field, and it
    /// sets the charset, whatever the option says. A source shorter than a mark
    /// is read as it is.
    // covers: Core\Csv::rows
    #[test]
    fn csv_rows_drops_a_byte_order_mark() {
        const DOCUMENT: &str = "name,qty\nfig,2\n";
        let expected = parse(DOCUMENT, true);
        let mut utf8 = b"\xEF\xBB\xBF".to_vec();
        utf8.extend_from_slice(DOCUMENT.as_bytes());
        let bytewise: Vec<&[u8]> = utf8.chunks(1).collect();
        assert_eq!(walked_in(chunked(&bytewise), true, UTF8), expected);
        assert_eq!(
            walked_in(Value::bytes(NvsStr::new(&utf8)), true, LATIN1),
            expected,
            "the mark sets the charset"
        );

        let mut utf16 = b"\xFE\xFF".to_vec();
        utf16.extend(DOCUMENT.encode_utf16().flat_map(u16::to_be_bytes));
        assert_eq!(
            walked_in(Value::bytes(NvsStr::new(&utf16)), true, UTF8),
            expected
        );
        // A second mark is text of the first field, wherever the source is cut.
        let twice = "\u{FEFF}\u{FEFF}a\n".as_bytes();
        let expected = parse("\u{FEFF}\u{FEFF}a\n", false);
        for piece in 1..=twice.len() {
            let pieces: Vec<&[u8]> = twice.chunks(piece).collect();
            assert_eq!(
                walked_in(chunked(&pieces), false, UTF8),
                expected,
                "in pieces of {piece}"
            );
        }
        assert_eq!(
            walked_in(Value::bytes(NvsStr::new(b"a")), false, UTF8),
            parse("a", false)
        );
        assert_eq!(
            walked_in(Value::bytes(NvsStr::new(b"")), false, UTF8),
            parse("", false)
        );
    }

    /// Records past the request's memory limit stop the parse at the limit.
    ///
    /// Two hundred thousand short lines are 400 KB of text and many megabytes
    /// of rows. One record of two hundred thousand empty fields is the same
    /// size again, in one row. Each is refused under a 1 MiB limit, and the
    /// peak the parse leaves on its context stays near that limit. The peak
    /// tells a parse stopped at the limit from one that built every row first.
    // covers: Core\Csv::parse
    #[test]
    fn records_past_the_memory_limit_stop_the_parse_at_the_limit() {
        let (count, limit) = if cfg!(miri) {
            (50_000, 256 << 10)
        } else {
            (200_000, 1 << 20)
        };
        for (document, shape) in [
            ("a\n".repeat(count), "short lines"),
            (",".repeat(count), "one wide record"),
        ] {
            // Made before the context, so the text is not on its balance.
            let args = [s(&document), s(","), s("\""), s(""), Value::bool(false)];
            drop(document);
            let mut ctx = Ctx::new(OutputSink::Sink);
            ctx.set_memory_limit(limit);
            let answered = call(super::nvs_core_csv_parse::HELPER, &mut ctx, &args);
            let refusal = ctx.take_pending().map(std::borrow::Cow::into_owned);
            assert!(
                answered.is_err(),
                "{shape}: the parse refuses rows past the limit"
            );
            let refusal = refusal.expect("a refusal leaves its message in the context");
            assert!(refusal.contains("memory limit"), "{shape}: {refusal}");
            assert!(
                ctx.memory_peak() < 2 * limit,
                "{shape}: the parse stopped at the limit rather than after every row: peak {}",
                ctx.memory_peak()
            );
            drop(ctx);
            for arg in args {
                released(arg);
            }
        }
    }

    /// A field asks for the block its buffer grows into, and a chunk for the block its text grows
    /// into. So a document with a quote that never closes ends at the memory limit.
    // covers: Core\Csv::parse, Core\Csv::rows
    #[test]
    #[cfg_attr(miri, ignore = "it reads megabytes 16 times")]
    fn a_field_that_never_ends_stops_at_the_memory_limit() {
        use crate::tests::limit::{most_past_the_limit, most_past_the_limit_in};

        let text = format!("\"{}", "x".repeat(12 << 20));
        let args = [s(&text), s(","), s("\""), s(""), Value::bool(false)];
        let mut past = vec![(
            "parse",
            most_past_the_limit(super::nvs_core_csv_parse::HELPER, &args),
        )];
        for arg in args {
            released(arg);
        }

        let one = |size: usize| {
            let mut chunks = NvsArray::new();
            for piece in text.as_bytes().chunks(size) {
                chunks.append(Value::bytes(NvsStr::new(piece)));
            }
            OwnedValue::from(chunks)
        };
        for (what, source, charset) in [
            ("small chunks", one(64 << 10), UTF8),
            ("one chunk", one(text.len()), UTF8),
            ("one chunk to decode", one(text.len()), LATIN1),
        ] {
            let most = most_past_the_limit_in(|ctx| {
                let rows = walk_in(ctx, source.clone().into_raw(), false, charset);
                drop(super::rows_step(ctx, rows));
                released(rows);
            });
            past.push((what, most));
        }
        assert!(
            past.iter().all(|(_, most)| *most < 512 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// The names of a header record are one list and one text per column, and each is counted
    /// against the memory limit before it is made. The file chooses how many columns there are.
    // covers: Core\Csv::parse, Core\Csv::rows
    #[test]
    #[cfg_attr(miri, ignore = "it reads a header of 262,144 columns 16 times")]
    fn the_names_of_a_wide_header_stop_at_the_memory_limit() {
        use crate::tests::limit::{most_past_the_limit, most_past_the_limit_in};

        // The texts take more room than the record's last growth did, so the list of the names is
        // what passes the limit.
        let text = format!("{}\n", vec!["x".repeat(20); 1 << 18].join(","));
        let args = [s(&text), s(","), s("\""), s(""), Value::bool(true)];
        let parsed = most_past_the_limit(super::nvs_core_csv_parse::HELPER, &args);
        for arg in args {
            released(arg);
        }

        let mut chunks = NvsArray::new();
        chunks.append(Value::bytes(NvsStr::new(text.as_bytes())));
        let chunks = OwnedValue::from(chunks);
        let walked = most_past_the_limit_in(|ctx| {
            let rows = walk_in(ctx, chunks.clone().into_raw(), true, UTF8);
            drop(super::rows_step(ctx, rows));
            released(rows);
        });
        assert!(
            parsed < 512 << 10 && walked < 512 << 10,
            "bytes past the limit, of `parse` and of `rows`: {parsed}, {walked}"
        );
    }

    /// The reader is given its input in slices of `DFA_INPUT` bytes, and a
    /// slice can end inside a field, a doubled quote, a `CRLF` or a run of
    /// blank lines. `parse` and a walk of one chunk read the same records as
    /// the document says.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "parses several 4 KiB slices, which Miri runs for minutes"
    )]
    fn a_document_read_in_slices_reads_the_same_records() {
        let long = "x".repeat(super::DFA_INPUT - 2);
        let document = format!(
            "{long},\"a\"\"b\"\r\nc,d\n{}e,\"{}\"\n",
            "\n".repeat(super::DFA_INPUT * 3),
            ",".repeat(super::DFA_INPUT * 2)
        );
        let wide = ",".repeat(super::DFA_INPUT * 2);
        let expected = vec![
            vec![long.as_str(), "a\"b"],
            vec!["c", "d"],
            vec!["e", wide.as_str()],
        ];
        let parsed = parse(&document, false);
        let read: Vec<Vec<&str>> = parsed.iter().map(|row| fields(row.as_slice())).collect();
        assert_eq!(read, expected);
        let walked = walked(chunked(&[document.as_bytes()]), false);
        assert_eq!(walked, parsed, "a walk reads what `parse` reads");
    }

    /// `rule:http-server/time-is-bounded-inside-a-helper`: each walk over a
    /// document polls the request's deadline. Under an expired deadline,
    /// `parse` of many short fields and of one long field, `format` of many
    /// rows, and an `advance()` over one long field are the deadline's FATAL.
    #[test]
    #[cfg_attr(miri, ignore = "parses 2 MiB of fields, which Miri runs for minutes")]
    fn every_csv_walk_stops_at_an_expired_deadline() {
        let many = nvs_runtime::DEADLINE_POLL_BATCH * 4;
        let long = "x".repeat(super::DFA_INPUT * nvs_runtime::DEADLINE_POLL_BATCH * 2);
        for (document, shape) in [
            ("a\n".repeat(many), "short fields"),
            (long.clone(), "one long field"),
        ] {
            let args = [s(&document), s(","), s("\""), s(""), Value::bool(false)];
            let mut ctx = Ctx::new(OutputSink::Sink);
            ctx.expire_deadline();
            assert_eq!(
                call(super::nvs_core_csv_parse::HELPER, &mut ctx, &args).map(|_| ()),
                Err(nvs_runtime::FATAL),
                "parse of {shape}"
            );
            for arg in args {
                released(arg);
            }
        }

        let mut rows = NvsArray::new();
        for _ in 0..many {
            rows.append(list(&["a"]));
        }
        let args = [Value::array(rows), s(","), s("\""), Value::null(), s("\n")];
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.expire_deadline();
        assert_eq!(
            call(super::nvs_core_csv_format::HELPER, &mut ctx, &args).map(|_| ()),
            Err(nvs_runtime::FATAL),
            "format"
        );
        for arg in args {
            released(arg);
        }

        let mut ctx = Ctx::new(OutputSink::Sink);
        let rows = walk(&mut ctx, chunked(&[long.as_bytes()]), false);
        ctx.expire_deadline();
        let stopped = super::rows_step(&mut ctx, rows);
        assert!(
            matches!(stopped, Err(nvs_runtime::Fault::Fatal(_))),
            "an `advance()` over one long field stops at the deadline: {stopped:?}"
        );
        assert!(!advanced(&mut ctx, rows), "a stopped walk has ended");
        released(rows);
    }
}
