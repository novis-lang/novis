//! `Core\IO` — the first `Core` class that reaches the operating system, and
//! so the first one written entirely behind
//! `rule:security/capability-check-at-the-door` and `rule:security/capability-declaration-is-one-table`
//! 's doors.
//!
//! **There is no capability check in this file, and that is the design.** Every
//! body below calls a door in `nvs_runtime::capability`, which
//! asks before it acts; a member here that forgot to ask would have to name
//! `std::fs` to perform the effect at all, and
//! `nvs_stdlib_reaches_the_os_only_through_the_gate` reads this crate's sources
//! and fails on one. So the thing a reviewer would otherwise have to check —
//! did the author remember — is not a property of this module's care. What each
//! member needs is declared once in [`crate::registry::CAPABILITIES`], which
//! nothing consults at run time.
//!
//! **A path is a `string` and not a `Core\Path`.** That class is a pure
//! lexical splitter — it never touches a filesystem — so making it this
//! signature's type would force every caller to build one for a value they
//! already have, and would suggest a validation that class does not perform.
//! What decides whether a path is acceptable is the grant, checked at the door
//! against the canonical spelling.
//!
//! **Every path parameter in this class is a `Qual::Sink`, and `within` is the
//! one launderer that gets past them.** `rule:security/sink-predicate`'s table classifies a
//! filesystem path component as an instruction — `..` and the separators
//! *direct the resolver* — so every member of this class being a path sink is
//! that predicate applied rather than a second rule. The whole class carries the mark together: half of it marked
//! would be a class where the refusal a developer met at `read` did not
//! arrive at `remove`, which teaches the wrong rule more effectively than no
//! rule at all. `Core\Path` is deliberately *not* marked the same way — its
//! own module doc says why, and the difference is that nothing in `Core\Path`
//! resolves anything.
//!
//! **`read` answers with `string` rather than `bytes`.** Novis text is a byte
//! string, so the two would carry the same content, and every caller of a
//! whole-file read wants the thing it can concatenate. The other half — a
//! bounded read, a stream — is [`FILE`], reached through `open`, which is why
//! `open_read` hands back a handle rather than a `Vec`.
//!
//! **An open file is an object, and this class has two of them.**
//! `rule:core-api/shape-rules` R14 is that a `resource` is never exposed, so `open` answers [`FILE`] and
//! the mode it takes is [`FILE_MODE`] rather than `fopen`'s string (R11). Both
//! of those constants own their own reasoning; what belongs here is why the
//! handle members sit in this file at all rather than in one of their own,
//! which is that they are the same door: `Core\IO::read` and
//! `$file->read($n)` differ in how much they take and in nothing else, and a
//! second module would be a second place to look for that answer.
//!
//! **`readText` is that same read with `Core\Encoding`'s exact decode after it**, and not a
//! second reader: one door, one buffer, one ceiling, and the conversion is
//! `Core\Encoding`'s own, refusal included. `read` hands back the octets and
//! asks nothing about them; `readText` is where a caller says what they are and
//! gets a throw naming the first offset that is not, rather than a string with
//! U+FFFD in it. PHP's pair is `file_get_contents` plus a hand-written
//! `mb_convert_encoding`, and the failure is the half it leaves out.
//!
//! **`lines` is that same door split by `Core\Str::lines`' own rule**, and
//! answers [`LINES`], whose docs own the one decision this member rests on:
//! the file is opened at the call and read one line per step while the loop
//! runs. The three members share the door and the split; what differs between
//! them is when the octets are read and what happens to them afterwards, which
//! is the shape this class keeps rather than growing a reader per question.

use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};

use nvs_runtime::capability::Access;
use nvs_runtime::{Fault, NvsArray, OwnedValue, Tag, ThrownClass, Value};

use crate::byte_source::{read_bounded, read_up_to};
use crate::registry::{
    CaseDoc, ClassDoc, Const, CoreClass, CoreEnum, CoreMethod, CoreOption, CoreTy, EnumDoc,
    ErrorDoc, MethodDoc, ParamDoc, Qual, TextOrigin,
};

/// This class's fully-qualified name, in one place so the registry row and
/// every consumer that matches on it cannot drift apart.
pub(crate) const NAME: &str = "Core\\IO";

/// `Core\IO`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Reads, writes, copies and lists files and directories. Each method needs the `fs.read` \
            or `fs.write` capability for its path, and throws an error instead of returning \
            `false`. `open` gives a `Core\\IO\\File` to read or write part of a file.",
};

/// The registry row. See [`crate::registry::CLASSES`].
///
/// Here beside `Core\Path` because that is where a
/// reader looks for it: `Core\Path` splits a path lexically and this one
/// reaches the filesystem behind it. What it needs to do that is
/// [`CAPABILITIES`](crate::registry::CAPABILITIES), and `rule:security/capability-check-at-the-door`'s doors are what make it need one.
// rank: 140
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "read",
            names: &["path"],
            // A sink in the path, like every other path in this class: `rule:security/sink-predicate`
            // classifies a path component as an instruction, because `..`
            // and the separators direct the resolver. The module doc above owns
            // why the whole class carries the mark together, and `within` is
            // the row that makes it usable.
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Text(Qual::Neutral),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_read",
            doc: Some(&READ_DOC),
        },
        CoreMethod {
            name: "readBytes",
            names: &["path"],
            // `read`'s path, its door and its ceiling. Only the answer's type
            // differs, so a file that is not text is read as it is.
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Blob(Qual::Neutral),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_read_bytes",
            doc: Some(&READ_BYTES_DOC),
        },
        CoreMethod {
            name: "write",
            names: &["path", "content"],
            // The path is a sink and `$content` is not: `rule:security/sink-predicate`'s table
            // puts a file's *contents* on the data side, so bytes that arrived
            // from outside may be written to a path this program chose. A
            // file holds octets, so `bytes` that are not text are written as
            // they are, as `Core\IO\File::write` writes them.
            params: &[CoreTy::Path(Qual::Sink), CONTENT],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_write",
            doc: Some(&WRITE_DOC),
        },
        CoreMethod {
            name: "append",
            names: &["path", "content"],
            // `write`'s pair exactly, and for its reason: the path directs a
            // resolver and the content does not, so `rule:security/sink-predicate`'s table marks
            // the first and leaves the second alone.
            params: &[CoreTy::Path(Qual::Sink), CONTENT],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_append",
            doc: Some(&APPEND_DOC),
        },
        CoreMethod {
            name: "writeStream",
            names: &["path", "src"],
            // The path is a sink and the chunks are not, exactly as `write`'s
            // pair is and for the same reason: what arrives from outside here
            // is the *content*, which is what this member exists to accept.
            // `Iterated` is the `Iterable<bytes>` — `rule:iteration/foreach-subjects`'s
            // three shapes, so an `array<bytes>` a program already holds is
            // one of them and no caller has to build a generator to write.
            params: &[
                CoreTy::Path(Qual::Sink),
                CoreTy::Iterated(&CoreTy::Blob(Qual::Neutral)),
                CoreTy::Options(WRITE_STREAM_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_write_stream",
            doc: Some(&WRITE_STREAM_DOC),
        },
        CoreMethod {
            name: "exists",
            names: &["path"],
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_exists",
            doc: Some(&EXISTS_DOC),
        },
        CoreMethod {
            name: "isFile",
            names: &["path"],
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_is_file",
            doc: Some(&IS_FILE_DOC),
        },
        CoreMethod {
            name: "isDirectory",
            names: &["path"],
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_is_directory",
            doc: Some(&IS_DIR_DOC),
        },
        CoreMethod {
            name: "isReadable",
            names: &["path"],
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_is_readable",
            doc: Some(&IS_READABLE_DOC),
        },
        CoreMethod {
            name: "isWritable",
            names: &["path"],
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_is_writable",
            doc: Some(&IS_WRITABLE_DOC),
        },
        CoreMethod {
            name: "size",
            names: &["path"],
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            // `uint` rather than `int`, like `Core\Arr::count`: a byte count has
            // no negative half, and `Core`'s answer for "how big is it" is the
            // same shape wherever it is asked.
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_size",
            doc: Some(&SIZE_DOC),
        },
        CoreMethod {
            name: "modifiedAt",
            names: &["path"],
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            // `Core\Time\Instant` and never an epoch `int`: R12's "units are
            // types", and the one place PHP's `filemtime` leaks a number a
            // caller then has to remember the unit of.
            return_ty: CoreTy::Instance(crate::time::INSTANT_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_modified_at",
            doc: Some(&MODIFIED_AT_DOC),
        },
        CoreMethod {
            name: "metadata",
            names: &["path"],
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Instance(METADATA_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_metadata",
            doc: Some(&STAT_DOC),
        },
        CoreMethod {
            name: "copy",
            names: &["from", "to"],
            // Both paths are sinks: this class marks every path parameter it
            // has, and the module doc above owns why it is the whole class
            // together rather than the ones that happen to resolve.
            params: &[CoreTy::Path(Qual::Sink), CoreTy::Path(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_copy",
            doc: Some(&COPY_DOC),
        },
        CoreMethod {
            name: "move",
            names: &["from", "to"],
            params: &[CoreTy::Path(Qual::Sink), CoreTy::Path(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_move",
            doc: Some(&MOVE_DOC),
        },
        CoreMethod {
            name: "remove",
            names: &["path"],
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_remove",
            doc: Some(&REMOVE_DOC),
        },
        CoreMethod {
            name: "makeDirectory",
            names: &["path"],
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_make_directory",
            doc: Some(&MAKE_DIR_DOC),
        },
        CoreMethod {
            name: "removeDirectory",
            names: &["path"],
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_remove_directory",
            doc: Some(&REMOVE_DIR_DOC),
        },
        CoreMethod {
            name: "list",
            names: &["path"],
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            // `array<string>` and not `array<tainted string>`, which agrees
            // with `stdin`'s row comment below
            // that standard input is this class's one tainted answer. An entry
            // name is what the operating system reports for a directory this
            // program named and was granted; it did not cross a request
            // boundary, and the question a caller has about composing one back
            // into a path is containment, which is `within`'s.
            return_ty: CoreTy::Array(&CoreTy::Text(Qual::Neutral)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_list",
            doc: Some(&LIST_DOC),
        },
        CoreMethod {
            name: "walk",
            names: &["path"],
            // The path is a sink like every other in this class, and `skip` is
            // the trailing options shape, as `readText`'s `charset` is.
            params: &[CoreTy::Path(Qual::Sink), CoreTy::Options(WALK_OPTIONS)],
            defaults: &[],
            // `Core\IO\Walk`, an `Iterable<Core\IO\Entry>` that is its own
            // iterator, named because `CoreTy::Iterated` is parameter position
            // only. [`WALK`]'s own docs are the home of why this is a second
            // *question* rather than a second spelling of `list`'s: that row
            // reads one directory and this one reads the tree under it, which
            // is the only reading of the two that `rule:core-api/shape-rules`
            // R6 admits. An entry's strings are not tainted, for `list`'s
            // reason above.
            return_ty: CoreTy::Instance(WALK_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_walk",
            doc: Some(&WALK_DOC),
        },
        CoreMethod {
            name: "createTemporaryDirectory",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Text(Qual::Neutral),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_create_temporary_directory",
            doc: Some(&TEMPORARY_DIR_DOC),
        },
        CoreMethod {
            name: "canonicalize",
            names: &["path"],
            // A sink like every other path here, and its answer is
            // `CoreTy::Text(Qual::Neutral)` rather than `CoreTy::Str`: this
            // member resolves and does not *prove*, so it launders nothing.
            // `within` below is the row that removes a qualifier, and the two
            // sitting next to each other is the whole reason this comment is
            // here — reaching for the resolver when the question was
            // containment is the mistake `rule:security/launderers-are-sink-named` exists to prevent.
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            return_ty: CoreTy::Text(Qual::Neutral),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_canonicalize",
            doc: Some(&CANONICALIZE_DOC),
        },
        CoreMethod {
            name: "within",
            names: &["base", "path"],
            // The class's one laundering row, and the two marks are different
            // on purpose. `$base` is a path this program chose, so it is a
            // sink like every other; `$path` is the untrusted half the member
            // exists to accept, and `rule:security/launderers-are-sink-named` makes a launderer's answer the
            // plain, unqualified type.
            //
            // Only `$base` is a path parameter. `$path` is relative to
            // `$base` by design, so a string literal written there is not joined to
            // the calling file's folder
            // (`rule:programs/relative-paths-resolve-from-their-file`): it is
            // text, and the body joins it to `$base`.
            params: &[CoreTy::Path(Qual::Sink), CoreTy::Text(Qual::Launder)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_io_within",
            doc: Some(&WITHIN_DOC),
        },
        CoreMethod {
            name: "readText",
            names: &["path"],
            // The path is a sink like every other in this class, and the
            // charset is the one trailing options shape `rule:core-api/shape-rules` R3 allows —
            // which is why `names` carries one entry and `params` two.
            params: &[CoreTy::Path(Qual::Sink), CoreTy::Options(READ_TEXT_OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::Text(Qual::Neutral),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_read_text",
            doc: Some(&READ_TEXT_DOC),
        },
        CoreMethod {
            name: "lines",
            names: &["path"],
            params: &[CoreTy::Path(Qual::Sink)],
            defaults: &[],
            // The return is an `Iterable<string>`, and a *named class* is how
            // the registry spells one: `CoreTy::Iterated` is parameter
            // position only, by its own docs. [`LINES`] is that name, and
            // `crate::registry::ITERABLES` is where its element type is
            // declared.
            return_ty: CoreTy::Instance(LINES_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_lines",
            doc: Some(&LINES_DOC),
        },
        CoreMethod {
            name: "open",
            names: &["path", "mode"],
            // The path is a sink like every other in this class. The mode is
            // [`FILE_MODE`] and never a string, which is R11 and the whole of
            // what replaces `fopen`'s `"r+b"` grammar.
            params: &[CoreTy::Path(Qual::Sink), CoreTy::Enum(FILE_MODE_NAME)],
            defaults: &[],
            return_ty: CoreTy::Instance(FILE_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_open",
            doc: Some(&OPEN_DOC),
        },
        CoreMethod {
            name: "stdin",
            names: &[],
            params: &[],
            // The one member of this class whose answer is `tainted`, and the
            // only one whose bytes the program did not name a source for: they
            // are whatever the invoker piped in. [`nvs_core_io_stdin`] is the
            // home of that reading and of why the writing half is not here.
            defaults: &[],
            return_ty: CoreTy::TaintedStr,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_stdin",
            doc: Some(&STDIN_DOC),
        },
        CoreMethod {
            name: "stdinStream",
            names: &[],
            params: &[],
            // The byte half of `stdin`: the same input, as `tainted bytes`
            // chunks a `foreach` pulls one at a time. [`STDIN_STREAM`] is the
            // home of why it is its own iterator.
            defaults: &[],
            return_ty: CoreTy::Instance(STDIN_STREAM_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_stdin_stream",
            doc: Some(&STDIN_STREAM_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\IO::readText`'s `{charset?}` — the one option, and the whole of what
/// separates that member from [`nvs_core_io_read`].
///
/// UTF-8 by default because that is what Novis text already is
/// (`rule:types/bytes`): a caller who
/// says nothing gets the decode that is the identity on a file written the way
/// the language spells strings, and every other encoding has to name itself. A
/// default of "whatever the file looks like" is the guess this member exists to
/// refuse.
const READ_TEXT_OPTIONS: &[CoreOption] = &[CoreOption {
    name: "charset",
    ty: CoreTy::Enum(crate::encoding::CHARSET_NAME),
    default: Const::EnumCase(crate::encoding::CHARSET_NAME, "Utf8"),
}];

/// `Core\IO::walk`'s `{skip?}`: the patterns `Core\Path::matches` compares each
/// entry's relative path with. A matching entry is left out, and a matching
/// folder is never opened.
///
/// **A pattern may be tainted**, as `matches`' may: it only decides whether an
/// entry is left out, and it never names a path the walk opens.
///
/// **What it spends:** each pattern is parsed once, at the call, and kept for
/// the walk. One match per entry per pattern, each bounded by the pattern's
/// length times the path's.
const WALK_OPTIONS: &[CoreOption] = &[CoreOption {
    name: "skip",
    ty: CoreTy::Array(&CoreTy::Text(Qual::Neutral)),
    default: Const::EmptyArray,
}];

/// `write`'s and `append`'s `string|bytes` content.
const CONTENT: CoreTy = CoreTy::Union(&[CoreTy::Text(Qual::Neutral), CoreTy::Blob(Qual::Neutral)]);

/// `Core\IO::writeStream`'s `{max?, overwrite?}` — `rule:core-classes/io-write-stream`'s two rules,
/// and the whole of what this member decides that [`nvs_core_io_write`] does
/// not.
///
/// **`overwrite` defaults to `false`** because the destination is normally a
/// name a client claimed, which is the case the member was written for: a
/// default that replaced would make the safe spelling the one a caller has to
/// remember. `Core\IO::write` replaces without asking and keeps that default,
/// because a whole-buffer write is a path the program itself chose.
///
/// **`max` defaults to no ceiling at all**, unlike every other bound in this
/// class, because what is behind it bounds the other direction:
/// [`nvs_core_io_read`]'s doc holds a *read* to `[limits] max_output`, and this
/// member writes a stream a client is sending rather than filling a buffer the
/// request will hold. So a caller who means a limit is the only one who can say
/// what it is, and one who says nothing has said unbounded rather than
/// inherited a number.
///
/// **`Core\Request\Part::saveTo` is this same bag**, by naming this constant
/// rather than declaring a second one beside it: `rule:core-classes/io-write-stream` makes that member
/// a delegation to this one, and two spellings of one default are two things
/// that can disagree.
pub(crate) const WRITE_STREAM_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "max",
        ty: CoreTy::Uint,
        default: Const::Uint(u64::MAX),
    },
    CoreOption {
        name: "overwrite",
        ty: CoreTy::Bool,
        default: Const::Bool(false),
    },
];

/// `Core\IO::read`'s reference card — `rule:core-api/reference-card`.
const READ_DOC: MethodDoc = MethodDoc {
    short: "Returns the whole content of a file as text. It needs the `fs.read` capability for the \
            path. The check uses the resolved path, so a symlink or a `..` that leaves the allowed \
            folders throws an error.",
    params: &[ParamDoc {
        name: "path",
        desc: "The file to read. A relative path must be a string written directly in the code. It is joined to the folder of the file that contains it.",
        shape: &[],
    }],
    ret: "The file's content as a `string`, with nothing stripped. The content must be UTF-8 text; \
          `readText` reads a file written in another charset.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.read` for this path. The message names \
                   the capability the way `nvs.toml` writes it. Or the file is larger than \
                   `[limits] max_output`, the limit for a single read in a request. The same \
                   setting limits the captured output of a child process. Or the file is not \
                   valid UTF-8, and the message names the byte where the text stops.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but the operating system did not. The file \
                   does not exist, is a directory, or could not be read.",
        },
    ],
};

/// `Core\IO::readBytes`'s reference card — `rule:core-api/reference-card`.
const READ_BYTES_DOC: MethodDoc = MethodDoc {
    short: "Reads a whole file as `bytes`, exactly as it is on disk. Use it for a file that is not \
            text, such as an image or an archive. It needs the `fs.read` capability for the path.",
    params: &[ParamDoc {
        name: "path",
        desc: "The file to read. A relative path must be a string written directly in the code. It is joined to the folder of the file that contains it.",
        shape: &[],
    }],
    ret: "The file's content as `bytes`, with nothing changed.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.read` for this path. The message names \
                   the capability the way `nvs.toml` writes it. Or the file is larger than \
                   `[limits] max_output`, the limit for a single read in a request.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but the operating system did not. The file \
                   does not exist, is a directory, or could not be read.",
        },
    ],
};

/// `Core\IO::write`'s reference card — `rule:core-api/reference-card`.
const WRITE_DOC: MethodDoc = MethodDoc {
    short: "Replaces a file's whole content. It creates the file if it does not exist. It needs the \
            `fs.write` capability for the path. Permission to read a folder does not give \
            permission to write in it.",
    params: &[
        ParamDoc {
            name: "path",
            desc: "The file to write. A relative path must be a string written directly in the code. It is joined to the folder of the file that contains it.",
            shape: &[],
        },
        ParamDoc {
            name: "content",
            desc: "The text or bytes to write, written as they are. They become the file's \
                   entire content. `append` is the \
                   method that adds to what is already there.",
            shape: &[],
        },
    ],
    ret: "Nothing. A failure throws an error. It never returns `false`, so a caller that ignores \
          the result does not miss a failure.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.write` for this path. This is checked \
                   before anything is created, so the failed write leaves no file behind.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but the operating system did not. A \
                   directory is missing, the filesystem is read-only, or the process does not \
                   have permission.",
        },
    ],
};

/// `Core\IO::append`'s reference card — `rule:core-api/reference-card`.
const APPEND_DOC: MethodDoc = MethodDoc {
    short: "Adds content to the end of a file. It creates the file if it does not exist. It needs \
            the `fs.write` capability for the path.",
    params: &[
        ParamDoc {
            name: "path",
            desc: "The file to add to. A relative path must be a string written directly in the code. It is joined to the folder of the file that contains it.",
            shape: &[],
        },
        ParamDoc {
            name: "content",
            desc: "The text or bytes to add. The file's current content is kept, and these bytes come \
                   after it. The operating system finds the end of the file when it writes. \
                   The file is not read first.",
            shape: &[],
        },
    ],
    ret: "Nothing. A failure throws an error. It never returns `false`, so a caller that ignores \
          the result does not miss a failure.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.write` for this path. This is checked \
                   before anything is created, so the failed append leaves no file behind.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but the operating system did not. A \
                   directory is missing, the filesystem is read-only, or the path is a directory.",
        },
    ],
};

/// `Core\IO::writeStream`'s reference card — `rule:core-api/reference-card`.
const WRITE_STREAM_DOC: MethodDoc = MethodDoc {
    short: "Writes a sequence of `bytes` chunks to `$path` as they arrive. Only one chunk is in \
            memory at a time. Examples are an upload part, a response body or a decompressed \
            archive. It needs the `fs.write` capability for the path.",
    params: &[
        ParamDoc {
            name: "path",
            desc: "The file to write. It must not already exist unless `overwrite` says otherwise.",
            shape: &[],
        },
        ParamDoc {
            name: "src",
            desc: "The chunks, in order: an `array<bytes>`, an `Iterable<bytes>` or an \
                   `Iterator<bytes>`. Each chunk is written and then freed, so memory use does \
                   not grow with the length of the source.",
            shape: &[],
        },
        ParamDoc {
            name: "max",
            desc: "The most bytes to accept across the whole stream. When it is not given, there \
                   is no limit. Nothing else limits the size of a file on disk, so this is the \
                   only limit.",
            shape: &[],
        },
        ParamDoc {
            name: "overwrite",
            desc: "Whether an existing file may be replaced. It is `false` by default, because \
                   the file name usually comes from a client.",
            shape: &[],
        },
    ],
    ret: "Nothing. If a write fails part-way through, the partial file is removed before the error \
          is thrown. So a later reader never finds a partial file that looks complete.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.write` for this path, or the stream ran \
                   past `max` bytes.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "Something is already at the path and `overwrite` is `false`. Or the operating \
                   system did not allow the file to be created or written.",
        },
    ],
};

/// `Core\IO::exists`'s reference card — `rule:core-api/reference-card`.
const EXISTS_DOC: MethodDoc = MethodDoc {
    short: "Checks whether anything is at `$path`. The result is `true` for a directory as well as \
            a file. It needs the `fs.read` capability. The capability is checked before the path is \
            used, so a path outside it throws an error.",
    params: &[ParamDoc {
        name: "path",
        desc: "The name to look for. A relative path must be a string written directly in the code. It is joined to the folder of the file that contains it.",
        shape: &[],
    }],
    ret: "`true` if something is at the path, `false` if nothing is there. A missing path is a \
          normal result here and not an error. `size` throws an error for it.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.read` for this path. This error is \
                   different from `false`. A program without access to a folder cannot use this \
                   method to learn what is in it.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The operating system could not say whether the path exists. For example, the \
                   process may not open a parent directory. That is not the same as a missing \
                   path.",
        },
    ],
};

/// `Core\IO::isFile`'s reference card — `rule:core-api/reference-card`.
const IS_FILE_DOC: MethodDoc = MethodDoc {
    short: "Checks whether `$path` is a regular file. Symbolic links are followed, so a link to a \
            file gives `true`. It needs the `fs.read` capability, which is checked before the path \
            is used.",
    params: &[ParamDoc {
        name: "path",
        desc: "The path to check. A relative path must be a string written directly in the code. It is joined to the folder of the file that contains it.",
        shape: &[],
    }],
    ret: "`true` for a regular file. `false` for a directory, for any other kind of entry, and \
          for a path where nothing exists. A missing path gives `false` and does not throw an \
          error.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.read` for this path. This error is \
                   different from `false`, as it is for `exists`.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The operating system could not say whether the path is a file. For example, \
                   the process may not open a parent directory. That is not the same as a \
                   missing file.",
        },
    ],
};

/// `Core\IO::isDirectory`'s reference card — `rule:core-api/reference-card`.
const IS_DIR_DOC: MethodDoc = MethodDoc {
    short: "Checks whether `$path` is a directory. Symbolic links are followed, so a link to a \
            directory gives `true`. It needs the `fs.read` capability.",
    params: &[ParamDoc {
        name: "path",
        desc: "The path to check. A relative path must be a string written directly in the code. It is joined to the folder of the file that contains it.",
        shape: &[],
    }],
    ret: "`true` for a directory. `false` for a file, for any other kind of entry, and for a path \
          where nothing exists. A path can exist and still give `false` for both `isFile` and \
          `isDirectory`.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.read` for this path.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The operating system could not say whether the path is a directory. For \
                   example, the process may not open a parent directory.",
        },
    ],
};

/// `Core\IO::isReadable`'s reference card — `rule:core-api/reference-card`.
const IS_READABLE_DOC: MethodDoc = MethodDoc {
    short: "Checks whether this process can read what is at `$path` right now. It needs the \
            `fs.read` capability, which is checked first. A path outside that capability throws \
            an error.",
    params: &[ParamDoc {
        name: "path",
        desc: "The file or directory to check. A relative path must be a string written directly in the code. It is joined to the folder of the file that contains it.",
        shape: &[],
    }],
    ret: "`true` if the operating system would allow a read, `false` if it would not. A path \
          where nothing exists gives `false`. The result is only true at the moment of the call, \
          so a read after it can still fail.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The configuration does not grant `fs.read` for this path.",
    }],
};

/// `Core\IO::isWritable`'s reference card — `rule:core-api/reference-card`.
const IS_WRITABLE_DOC: MethodDoc = MethodDoc {
    short: "Checks whether this process can write to what is at `$path` right now. It needs the \
            `fs.write` capability. A program that may only read cannot check where it could write.",
    params: &[ParamDoc {
        name: "path",
        desc: "The file or directory to check. A relative path must be a string written directly in the code. It is joined to the folder of the file that contains it.",
        shape: &[],
    }],
    ret: "`true` if the operating system would allow a write, `false` if it would not. A path \
          where nothing exists gives `false`. As with `isReadable`, the result is only true at \
          the moment of the call.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The configuration does not grant `fs.write` for this path.",
    }],
};

/// `Core\IO::size`'s reference card — `rule:core-api/reference-card`.
const SIZE_DOC: MethodDoc = MethodDoc {
    short: "Returns the size of the file at `$path` in bytes, as the operating system reports it. \
            It needs the `fs.read` capability.",
    params: &[ParamDoc {
        name: "path",
        desc: "The file to measure. A relative path must be a string written directly in the code. It is joined to the folder of the file that contains it.",
        shape: &[],
    }],
    ret: "The byte count as a `uint`. For a text file this counts bytes, not characters. \
          `Core\\Str::length` gives the length of a `string` in graphemes (what a person counts \
          as one character).",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.read` for this path.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but the operating system did not. Nothing is \
                   at the path, or its metadata could not be read. A missing file has no size, so \
                   this method throws an error. `exists` returns `false` for it.",
        },
    ],
};

/// `Core\IO::modifiedAt`'s reference card — `rule:core-api/reference-card`.
const MODIFIED_AT_DOC: MethodDoc = MethodDoc {
    short: "Returns the time the file at `$path` was last written, as a `Core\\Time\\Instant`. It \
            needs the `fs.read` capability.",
    params: &[ParamDoc {
        name: "path",
        desc: "The file or directory to check. A relative path must be a string written directly in the code. It is joined to the folder of the file that contains it.",
        shape: &[],
    }],
    ret: "The modification time as an exact point in time, with no time zone. Call \
          `->in($zone)` to get a calendar date and time.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.read` for this path.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "Nothing is at the path, or its metadata could not be read. Or the platform \
                   does not record a modification time, or the recorded time is outside the \
                   range of a `Core\\Time\\Instant`.",
        },
    ],
};

/// `Core\IO::metadata`'s reference card — `rule:core-api/reference-card`.
const STAT_DOC: MethodDoc = MethodDoc {
    short: "Returns what the operating system reports about `$path`, as a `Core\\IO\\Metadata`. A \
            program that needs several facts about a file makes only one system call. It needs \
            the `fs.read` capability.",
    params: &[ParamDoc {
        name: "path",
        desc: "The file or directory to measure. A relative path must be a string written directly in the code. It is joined to the folder of the file that contains it.",
        shape: &[],
    }],
    ret: "A `Core\\IO\\Metadata`. Its values are from the moment of the call. They do not change \
          when the file changes later.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.read` for this path.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "Nothing is at the path, or its metadata could not be read. A missing file has \
                   no metadata, so this method throws an error. `exists` returns `false` for it.",
        },
    ],
};

/// `Core\IO::copy`'s reference card — `rule:core-api/reference-card`.
const COPY_DOC: MethodDoc = MethodDoc {
    short: "Copies a file. It needs `fs.read` for the source and `fs.write` for the destination. \
            Permission to read a folder never gives permission to write in it.",
    params: &[
        ParamDoc {
            name: "from",
            desc: "The file to read. It is left exactly as it was.",
            shape: &[],
        },
        ParamDoc {
            name: "to",
            desc: "The file to create. Anything already at this path is replaced, as `write` \
                   replaces it.",
            shape: &[],
        },
    ],
    ret: "Nothing. A failure throws an error. It never returns `false`, so a caller that ignores \
          the result does not miss a failure.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.read` for the source or `fs.write` for the \
                   destination. Both are checked before either is used, so a failed check copies \
                   nothing.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but the operating system did not. Nothing is \
                   at the source, the destination directory does not exist, or the process does \
                   not have permission. A destination that is the source file itself, however the \
                   path is written, also throws an error. The file stays as it was. The message \
                   names both paths.",
        },
    ],
};

/// `Core\IO::move`'s reference card — `rule:core-api/reference-card`.
const MOVE_DOC: MethodDoc = MethodDoc {
    short: "Moves a file by renaming it. It needs `fs.write` for **both** paths. The source needs \
            `fs.write` too, because a move removes the source file.",
    params: &[
        ParamDoc {
            name: "from",
            desc: "The path that stops existing.",
            shape: &[],
        },
        ParamDoc {
            name: "to",
            desc: "The new path of the file. Anything already there is replaced.",
            shape: &[],
        },
    ],
    ret: "Nothing. The operating system does the rename, so it is atomic. The destination always \
          has either the whole new file or the file it had before. A move between filesystems \
          fails. It is not done as a copy and a delete, because that is not atomic and needs \
          different capabilities. To do that, call `copy` and then `remove`.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.write` for one of the two paths. Both are \
                   checked before either is used.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but the operating system did not. Nothing is \
                   at the source, the destination directory does not exist, or the two paths are \
                   on different filesystems. The message names both paths.",
        },
    ],
};

/// `Core\IO::makeDirectory`'s reference card — `rule:core-api/reference-card`.
const MAKE_DIR_DOC: MethodDoc = MethodDoc {
    short: "Makes sure a directory exists at `$path`. It also creates every missing parent \
            directory. It needs the `fs.write` capability.",
    params: &[ParamDoc {
        name: "path",
        desc: "The directory that must exist. Every missing directory above it is created too. \
               All of them are inside the path the capability is checked for.",
        shape: &[],
    }],
    ret: "Nothing. A directory that already exists is a success, not an error. The method only \
          promises that the directory exists afterwards, so a caller needs no `exists` check \
          first. `removeDirectory` works differently. It does not delete directories recursively.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.write` for this path. This is checked \
                   before anything is created, so the failed call leaves no directory behind.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but the operating system did not. A part \
                   of the path exists and is a file, or the process may not create a directory \
                   there.",
        },
    ],
};

/// `Core\IO::remove`'s reference card — `rule:core-api/reference-card`.
const REMOVE_DOC: MethodDoc = MethodDoc {
    short: "Deletes the file at `$path`. It needs the `fs.write` capability, because deleting a \
            file is a write.",
    params: &[ParamDoc {
        name: "path",
        desc: "The file to delete. To delete a directory, use `removeDirectory`.",
        shape: &[],
    }],
    ret: "Nothing. Removing a path where nothing exists throws an error. A program that deleted \
          nothing is never told that it succeeded.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.write` for this path. Permission to read \
                   a folder does not give permission to delete from it.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but the operating system did not. Nothing is \
                   at the path, it is a directory, or the process may not delete it.",
        },
    ],
};

/// `Core\IO::removeDirectory`'s reference card — `rule:core-api/reference-card`.
const REMOVE_DIR_DOC: MethodDoc = MethodDoc {
    short: "Deletes the **empty** directory at `$path`. It needs the `fs.write` capability. There \
            is no recursive form, so one wrong argument cannot delete a whole tree. To empty a \
            directory, a program walks it and removes each entry.",
    params: &[ParamDoc {
        name: "path",
        desc: "The directory to delete. It must be empty.",
        shape: &[],
    }],
    ret: "Nothing. A failure throws an error. It never returns `false`.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.write` for this path.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but the operating system did not. Nothing is \
                   at the path, it is not a directory, or it still has entries in it.",
        },
    ],
};

/// `Core\IO::list`'s reference card — `rule:core-api/reference-card`.
const LIST_DOC: MethodDoc = MethodDoc {
    short: "Returns the names of the entries in the directory at `$path`, as an `array<string>`. \
            The list never contains `.` and `..`. It needs the `fs.read` capability. The names \
            come in the order of their bytes, so `B` comes before `a`. The order is the same on \
            every platform. The list leaves out every file and folder the program may not read.",
    params: &[ParamDoc {
        name: "path",
        desc: "The directory to read. If `$path` is a file, the call throws an `IOError`.",
        shape: &[],
    }],
    ret: "One `string` per entry. Each one is a name, not a path. To get a path, join the name \
          to `$path` with `Core\\Path::join`. If the name came from outside the program, use \
          `Core\\IO::within` for that join. It throws an error for a name that leads out of the \
          folder. The whole list is in memory at once. `walk` reads a tree one folder at a time.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.read` for this path.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but the operating system did not. Nothing is \
                   at the path, it is not a directory, or an entry could not be read partway \
                   through the listing.",
        },
    ],
};

/// `Core\IO::walk`'s reference card — `rule:core-api/reference-card`.
const WALK_DOC: MethodDoc = MethodDoc {
    short: "Returns every file and folder in the tree under `$path`, one `Core\\IO\\Entry` at a \
            time. `list` reads one folder, and this method reads the whole tree. The walk reads \
            each folder when the loop reaches it, so a large tree needs little memory. A \
            symbolic link is an entry, but the walk does not read what it points to. So a link \
            cannot make the walk run forever.",
    params: &[
        ParamDoc {
            name: "path",
            desc: "The folder the walk starts at. The call reads it at once. A file throws an \
                   error, as it does for `list`.",
            shape: &[],
        },
        ParamDoc {
            name: "skip",
            desc: "Patterns for the entries to leave out, in the syntax of \
                   `Core\\Path::matches`. Each pattern is compared with the entry's \
                   `relativePath()`. `['node_modules', '.git']` leaves out both folders, and the \
                   walk never opens them. `['*.tmp']` leaves out every `.tmp` file. The default \
                   is `[]`.",
            shape: &[],
        },
    ],
    ret: "A `Core\\IO\\Walk` to use in a `foreach` loop. Each step gives one `Core\\IO\\Entry`. \
          The order is depth-first. Each folder comes first, then everything inside it, and \
          then the next entry of the folder that contains it. The names in one folder come in \
          the order of their bytes, so `B` comes before \
          `a`. The walk leaves out every file and folder the program may not read, and it never \
          opens such a folder.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.read` for the start folder, or a `skip` \
                   pattern is not valid. For a pattern, the message gives the position of the \
                   problem. The call throws this error before the loop starts.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but the operating system did not. Nothing is \
                   at the path, or it is not a folder, and the call throws. A folder inside the \
                   tree that cannot be read throws this error in the loop, at the step that \
                   reaches it.",
        },
    ],
};

/// `Core\IO::createTemporaryDirectory`'s reference card — `rule:core-api/reference-card`.
const TEMPORARY_DIR_DOC: MethodDoc = MethodDoc {
    short: "Creates a new, empty folder for temporary files and returns its path. Novis deletes \
            the folder and every file in it when the script or the request ends.",
    params: &[],
    ret: "The full path of the new folder. Each call creates a different folder, and no other \
          program uses it. The folder is under `[io] temp_root`, or under the `tmp` folder in the \
          data folder. Novis also deletes it when the script stops with an uncaught error. You may \
          delete it earlier, and that is not an error. A file that must stay after the script ends \
          belongs in another folder.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "`nvs.toml` sets `[capabilities.fs] write`, and that list does not include the \
                   folder for temporary files. The message names the path the list must include.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but no directory could be created. The \
                   temporary folder is full, read-only or missing. Or there is no temporary \
                   folder, because `[io] temp_root` is not set and the data folder cannot be used.",
        },
    ],
};

/// `Core\IO::canonicalize`'s reference card — `rule:core-api/reference-card`.
const CANONICALIZE_DOC: MethodDoc = MethodDoc {
    short: "Returns the absolute path that `$path` resolves to. The operating system follows every \
            `.`, `..` and symbolic link. It needs the `fs.read` capability, because resolving a \
            name reads the directories on the way. **This is not a path traversal check.** Use \
            `within` for a path from outside: it resolves the path and checks that it stays inside \
            a folder.",
    params: &[ParamDoc {
        name: "path",
        desc: "The path to resolve. A relative path must be a string written directly in the code. It is joined to the folder of the file that contains it. Every \
               part of the path must exist, including the last one.",
        shape: &[],
    }],
    ret: "The resolved absolute path. Resolving the result again gives the same path, so you can \
          compare two results for equality. `Core\\Path::normalize` cannot do this. Two different \
          ways to write the path of one file normalize to different strings. They canonicalize \
          to the same string.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.read` for this path.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but the operating system did not. A part of \
                   the path does not exist or is not a directory, or a symbolic link loops. A \
                   missing path cannot be resolved, so this method throws an error. `exists` \
                   returns `false` for it.",
        },
    ],
};

/// `Core\IO::within`'s reference card — `rule:core-api/reference-card`.
const WITHIN_DOC: MethodDoc = MethodDoc {
    short: "Resolves `$path` against `$base` and then **checks** that the result is still inside \
            `$base`. A `tainted` string is text from outside the program that is not checked yet. \
            This method is the check for a file name, so its result is not `tainted`. \
            `Core\\Path::normalize` cannot make this check. It removes `..` from the text, but a \
            symbolic link in the path can still lead somewhere else. On a server, a path outside \
            the application folder needs the `fs.read` capability (a permission in `nvs.toml`). \
            This is true for `$base` and for the joined path.",
    params: &[
        ParamDoc {
            name: "base",
            desc: "The directory the result must stay inside. It must exist, because the check \
                   follows every symbolic link in it.",
            shape: &[],
        },
        ParamDoc {
            name: "path",
            desc: "The path to resolve against `$base`. This is the untrusted part, and the reason \
                   to use this method. A relative `$path` is joined to `$base`, also when it is \
                   written directly in the code. It is not joined to the folder of the file \
                   that calls `within`. An absolute path is resolved too, and then the same \
                   check makes it fail.",
            shape: &[],
        },
    ],
    ret: "The resolved absolute path, as a plain `string`. It has no `..`, no symbolic links and \
          no repeated separators. It is the path the operating system itself uses for the file.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The resolved path is not inside `$base`. The message names the base and the \
                   argument, but never the place the argument led to. So the error shows nothing \
                   about the target of a symbolic link. A `RuntimeError` is also thrown when the \
                   program may not read `$base` or the joined path, because `fs.read` is \
                   missing. A `$path` with more than 98,301 bytes throws one too.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but nothing could be resolved. `$base` does \
                   not exist or is not a directory, or no parent directory of the joined path \
                   exists.",
        },
    ],
};

/// `Core\IO::readText`'s reference card — `rule:core-api/reference-card`.
const READ_TEXT_DOC: MethodDoc = MethodDoc {
    short: "Returns the whole content of a file, converted from the charset it is written in. If a \
            byte cannot be converted exactly, it throws an error. It needs the `fs.read` capability \
            for the path, as `read` does.",
    params: &[
        ParamDoc {
            name: "path",
            desc: "The file to read. A relative path must be a string written directly in the code. It is joined to the folder of the file that contains it.",
            shape: &[],
        },
        ParamDoc {
            name: "charset",
            desc: "The encoding of the file's bytes. It is `Core\\Charset::Utf8` when it is not \
                   given. Novis strings are UTF-8, so UTF-8 text is read unchanged.",
            shape: &[],
        },
    ],
    ret: "The file's content as a `string`, converted from `$charset`. It never contains a \
          replacement character, because a conversion that cannot be exact throws an error.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.read` for this path. Or the file's bytes \
                   are not valid `$charset`. In that case the message names the offset of the \
                   first invalid sequence.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but the operating system did not. The file \
                   does not exist, is a directory, or could not be read.",
        },
    ],
};

/// `Core\IO::lines`'s reference card — `rule:core-api/reference-card`.
const LINES_DOC: MethodDoc = MethodDoc {
    short: "Returns the lines of a file, without their line endings. It opens the file when \
            you call it, and a loop reads one line at a time. The file is split into lines the \
            same way `Core\\Str::lines` splits a string. It needs the `fs.read` capability for \
            the path, like `Core\\IO::read`.",
    params: &[ParamDoc {
        name: "path",
        desc: "The file to read. A relative path must be a string written directly in the code. It is joined to the folder of the file that contains it.",
        shape: &[],
    }],
    ret: "A `Core\\IO\\Lines`. A `foreach` loop gives the lines in file order. After a `break`, \
          a second loop continues with the next line. `\\n`, `\\r\\n` and a single `\\r` each end a \
          line. A line ending at the end of the file does not add an empty last line. An \
          empty file has no lines. The file is closed at the end of the loop, or when the \
          program no longer uses the value.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.read` for this path. The loop also throws \
                   this error at a line that is not valid UTF-8. The loop has already given every \
                   line before it.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but the operating system did not. The file \
                   does not exist or could not be opened. Inside the loop: the file could not be \
                   read, or it is a directory.",
        },
    ],
};

/// `Core\IO::open`'s reference card — `rule:core-api/reference-card`.
const OPEN_DOC: MethodDoc = MethodDoc {
    short: "Opens a file and returns a handle to read and write it. The mode is an enum value. It \
            needs `fs.read` for `Read`, `fs.write` for `Write` and `Append`, and both for \
            `ReadWrite`.",
    params: &[
        ParamDoc {
            name: "path",
            desc: "The file to open. A relative path must be a string written directly in the code. It is joined to the folder of the file that contains it.",
            shape: &[],
        },
        ParamDoc {
            name: "mode",
            desc: "What the handle may do, as a `Core\\IO::FileMode` case.",
            shape: &[],
        },
    ],
    ret: "An open `Core\\IO\\File`. It is closed by `close`, and by the end of the request if the \
          program never calls it.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant a capability this mode needs for this path.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The capability allowed the call, but the operating system did not. The mode is \
                   `Read` and nothing is at the path, the path is a directory, or this process \
                   may not open it.",
        },
    ],
};

/// `Core\IO::stdin`'s reference card — `rule:core-api/reference-card`.
const STDIN_DOC: MethodDoc = MethodDoc {
    short: "Reads everything from the program's standard input in one call. The result is \
            `tainted`, because the bytes come from whoever started the program. It needs no \
            capability, because the program starts with its standard input already open.",
    params: &[],
    ret: "Every byte until the end of input, as one `tainted string`. It is the empty string when \
          the input is already closed. A program started with no input gets that. Input ends when \
          the writer closes it, so at a terminal this call waits for the user. To ask the user a \
          question, use the prompts in `Core\\Cli`, which have a time limit.",
    errors: &[
        ErrorDoc {
            error: "IOError",
            desc: "The read failed in the operating system. The process writing to the pipe \
                   stopped, or standard input was not open for reading.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The input is not valid UTF-8. The message gives the position of the first \
                   byte that is not text.",
        },
    ],
};

/// `Core\IO::stdinStream`'s reference card — `rule:core-api/reference-card`.
const STDIN_STREAM_DOC: MethodDoc = MethodDoc {
    short: "Reads the program's standard input in pieces, as bytes. Use it in a `foreach` loop. \
            Each piece is `tainted` bytes, so input that is not text is read as it is. The whole \
            input is never in memory at once.",
    params: &[],
    ret: "A `Core\\IO\\StdinStream`. Each loop step gives the next piece of the input, up to 64 KiB. \
          The loop ends when the input ends. It gives no piece when the input is already closed.",
    errors: &[ErrorDoc {
        error: "IOError",
        desc: "The read failed in the operating system. The process writing to the pipe stopped, \
               or standard input was not open for reading.",
    }],
};

/// `Core\IO::stdinStream`'s answer, as [`CoreTy::Instance`] spells it.
pub(crate) const STDIN_STREAM_NAME: &str = r"Core\IO\StdinStream";

/// The symbol behind `Iterable<tainted bytes>::iterate()`, reached by name
/// through [`crate::instance`]'s dispatch roster.
pub(crate) const STDIN_STREAM_ITERATE_SYMBOL: &str = "nvs_core_io_stdin_stream_iterate";
/// The symbol behind `Iterator<tainted bytes>::advance()`, which reads the
/// next chunk of standard input.
pub(crate) const STDIN_STREAM_ADVANCE_SYMBOL: &str = "nvs_core_io_stdin_stream_advance";
/// The symbol behind `Iterator<tainted bytes>::current()`.
pub(crate) const STDIN_STREAM_CURRENT_SYMBOL: &str = "nvs_core_io_stdin_stream_current";

/// [`STDIN_STREAM`]'s one slot: the chunk the last `advance()` read, and
/// `null` before the first one and after the last.
const STDIN_STREAM_CHUNK: usize = 0;

/// `Core\IO\StdinStream`'s class card — `rule:core-api/reference-card`.
const STDIN_STREAM_CARD: ClassDoc = ClassDoc {
    short: "The program's standard input, read in pieces. `Core\\IO::stdinStream` returns it. \
            Use it in a `foreach` loop to get each piece as `tainted` bytes.",
};

/// The class `stdinStream` answers with: its `Iterable<tainted bytes>`, given
/// the name the registry needs to write it.
///
/// # It is its own iterator, for `Core\Request\BodyStream`'s reason
///
/// The next chunk of standard input does not exist when the walk is named, so
/// `iterate()` answers the receiver and `advance()` reads one chunk of at most
/// [`STDIN_CHUNK`] bytes, through [`StdinUntil`] under a run's wall time.
/// `crate::request`'s `BODY_STREAM` docs are the argument, one source over.
///
/// **Taint comes from its `ITERABLES` row**, which fixes the element as
/// `tainted bytes`: `nvs_stdlib::registry::carries_tainted_bytes` reads every
/// such class as a carrier, so `Core\Hash::of(Core\IO::stdinStream(), …)`'s
/// contagious result is tainted, as `stdin`'s text is.
///
/// **A `#[Test]` run reads end of input** and gives no chunk, as
/// [`nvs_core_io_stdin`] does, so a test never waits for a person. The child
/// of a `Core\Test::run` reads the input the run gave it.
///
/// **What it spends:** one chunk, resident in the slot until the next pull,
/// and nothing that grows with the input. A loop that keeps every chunk keeps
/// what it chose to keep, under the request's memory limit.
// rank: 160
pub(crate) const STDIN_STREAM: CoreClass = CoreClass {
    properties: &[],
    name: STDIN_STREAM_NAME,
    doc: Some(&STDIN_STREAM_CARD),
    methods: &[],
    instance: &[],
    slots: &["chunk"],
    constants: &[],
};

/// `Core\IO::FileMode`'s fully-qualified name, in one place for the same reason
/// [`NAME`] is.
pub(crate) const FILE_MODE_NAME: &str = r"Core\IO::FileMode";

/// `Core\IO::FileMode` — `rule:core-api/shape-rules` R11's "an enum, never a mode
/// string".
///
/// Four cases where `fopen` has twelve spellings of six things, because the two
/// axes PHP's grammar crosses are not independent in any way a caller benefits
/// from: `b` is meaningless on every platform Novis targets, and `t` is a
/// translation this language does not perform, so the mode string's whole
/// remaining content is the access. What is left after that is `r`/`w`/`a` plus
/// one read-write case, and the `+` forms that differ only in whether they
/// truncate or create are folded into it — [`nvs_runtime::capability::Access`]
/// is the one home of what each does to the file.
///
/// The values are ordinals rather than anything meaningful, unlike
/// [`crate::log::LEVEL`]'s severities: nothing outside this language reads
/// them, so a number that looked like a `libc` flag would be a coincidence a
/// reader would then have to check.
pub(crate) const FILE_MODE: CoreEnum = CoreEnum {
    name: FILE_MODE_NAME,
    cases: &[("Read", 0), ("Write", 1), ("Append", 2), ("ReadWrite", 3)],
    doc: Some(&FILE_MODE_DOC),
};

/// [`FILE_MODE`]'s reference card — `rule:core-api/reference-card`.
const FILE_MODE_DOC: EnumDoc = EnumDoc {
    short: "What an open handle may do. There is no binary or text mode: every handle reads and \
            writes the bytes unchanged.",
    cases: &[
        CaseDoc {
            name: "Read",
            desc: "Reading only, from the start of a file that must already exist.",
        },
        CaseDoc {
            name: "Write",
            desc: "Writing only. The file is emptied first, and it is created if it does not \
                   exist.",
        },
        CaseDoc {
            name: "Append",
            desc: "Writing only, always at the end of the file, even if something else wrote to it \
                   since. The file is created if it does not exist.",
        },
        CaseDoc {
            name: "ReadWrite",
            desc: "Reading and writing. The file is created if it does not exist, and its content \
                   is kept.",
        },
    ],
};

/// `Core\IO::open`'s answer, as [`CoreTy::Instance`] spells it.
pub(crate) const FILE_NAME: &str = r"Core\IO\File";

/// [`FILE`]'s first slot: the key its open file is filed under in the request.
const FILE_SLOT: usize = 0;

/// [`FILE`]'s second slot: the path it was opened on, kept so that every
/// refusal a member of this class raises can name the file the way the program
/// wrote it.
///
/// **What it spends:** one `Value` and a shared reference to the string the
/// caller already passed, per open handle. The alternative is an `IOError`
/// saying only which member failed, which is the diagnostic a developer with
/// four open handles cannot act on.
const FILE_PATH_SLOT: usize = 1;

/// [`FILE`]'s third slot: the `Core\IO::FileMode` case it was opened in, as
/// [`file_handle`] writes it.
const FILE_MODE_SLOT: usize = 2;

/// How much [`nvs_core_io_file_read_line`] reads ahead at a time, and the size
/// its buffer stays at while lines are shorter than half of it. A longer line
/// costs one more read per this many bytes, and a larger buffer for the rest
/// of the handle's life.
const LINE_CHUNK: usize = 8 * 1024;

/// `Core\IO\File`'s class card — `rule:core-api/reference-card`.
const FILE_CARD: ClassDoc = ClassDoc {
    short: "An open file. `Core\\IO::open` returns one. It reads and writes a part of the file at a \
            time, and `seek` and `tell` move to a position and return it. `close` closes it, and a \
            handle that is still open is closed when the request ends.",
};

/// `Core\IO\File` — `rule:core-api/shape-rules` R14's "an open file is an object and
/// never a `resource`".
///
/// # Decision: the slot holds a key, and the request holds the descriptor
///
/// A `Core` instance's slots hold Novis values, so a `std::fs::File` cannot go
/// in one ([`crate::instance`]'s first decision is the home of why). The slot
/// holds an `int` instead — the key
/// [`Ctx::hold_open_file`](nvs_runtime::Ctx::hold_open_file) filed the
/// descriptor under, whose own doc comment owns the accounting and the reason
/// the table is the *request's*: a `Core` instance has no native drop, so a
/// table this module kept would never learn that the last handle to a file had
/// gone, and its footprint would be O(files opened by the process).
/// `Core\Script\Handle` is the same shape for the same reason and landed first.
///
/// **This is what R14 buys over a `resource`.** A `resource` is an integer with
/// a type tag that every function accepting one has to re-check, and PHP's
/// whole `fread`/`fgets`/`fwrite`/`fseek`/`flock` family is that check written
/// out ninety times. Here the *type* is the check: `nvs_types` refuses a
/// `Core\IO\File` where a `Core\Regex\Match` is wanted before the program runs,
/// and the only thing left for a body to ask is whether the handle is still
/// open — which is one question, answered in [`open_file`], and is the one thing
/// a static type genuinely cannot know.
///
/// # The handle roster is complete, and the standard streams are not on it
///
/// `read`, `readLine`, `write`, `seek`, `tell`, `truncate`, `flush`, `lock`
/// and `close`. `seek` and `tell` arrived when the handle became
/// random-access, since a position a caller can set is the whole difference
/// between this and a stream; `truncate` is the length half of the same idea,
/// and the only way a program shortens a file it is already holding open.
/// `lock` is the one member here that is not about this program's own view of
/// the file at all, and [`nvs_core_io_file_lock`] is the home of what it does
/// and does not promise.
///
/// **No instance of this class is ever a standard stream.** The standard streams
/// are [`nvs_core_io_stdin`] alone — a member answering a `tainted string` rather
/// than a handle — and that member's doc comment is the home of why the writing
/// half does not exist and why the reading half is not one of these.
///
/// `Core\IO`'s `File` — R14's "an open file is an object and never a
/// `resource`". Its slot holds a key into the request's own table of open
/// descriptors, which its own docs argue for; `Core\Script\Handle` is the
/// same shape and landed first.
// rank: 170
pub(crate) const FILE: CoreClass = CoreClass {
    properties: &[],
    name: FILE_NAME,
    doc: Some(&FILE_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "read",
            names: &["max"],
            params: &[CoreTy::Uint],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_io_file_read",
            doc: Some(&FILE_READ_DOC),
        },
        CoreMethod {
            name: "readBytes",
            names: &["max"],
            // No mark on the result: a file's octets are the program's own,
            // as `Core\IO::read`'s text is.
            params: &[CoreTy::Uint],
            defaults: &[],
            return_ty: CoreTy::Blob(Qual::Neutral),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_file_read_bytes",
            doc: Some(&FILE_READ_BYTES_DOC),
        },
        CoreMethod {
            name: "readLine",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Str),
            text: TextOrigin::Derived,
            symbol: "nvs_core_io_file_read_line",
            doc: Some(&FILE_READ_LINE_DOC),
        },
        CoreMethod {
            name: "write",
            names: &["data"],
            // `$data` is not a path, so it is not a sink — the same reading
            // `Core\IO::write`'s own `$content` carries. A union, as
            // `Core\Response\Stream::write`'s chunk is: a file holds octets, and
            // `bytes` that are not UTF-8 (an archive, an image) are written as
            // they are.
            params: &[CoreTy::Union(&[
                CoreTy::Text(Qual::Neutral),
                CoreTy::Blob(Qual::Neutral),
            ])],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_file_write",
            doc: Some(&FILE_WRITE_DOC),
        },
        CoreMethod {
            name: "seek",
            // No `whence`: R3 refuses a mode argument, and `$offset` is from the
            // start because that is the only origin a caller can name without
            // first asking where the handle already is.
            names: &["offset"],
            params: &[CoreTy::Uint],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_file_seek",
            doc: Some(&FILE_SEEK_DOC),
        },
        CoreMethod {
            name: "tell",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_file_tell",
            doc: Some(&FILE_TELL_DOC),
        },
        CoreMethod {
            name: "truncate",
            // A length is measured from the start of the file and from nowhere
            // else, so there is no origin to name here for `seek`'s reason.
            names: &["size"],
            params: &[CoreTy::Uint],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_file_truncate",
            doc: Some(&FILE_TRUNCATE_DOC),
        },
        CoreMethod {
            name: "flush",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_file_flush",
            doc: Some(&FILE_FLUSH_DOC),
        },
        CoreMethod {
            name: "lock",
            // No `LOCK_SH`/`LOCK_EX`/`LOCK_UN`: R3 refuses the mode argument,
            // `close` is what `LOCK_UN` was, and exclusive is the one a caller
            // reaching for a lock at all means.
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_file_lock",
            doc: Some(&FILE_LOCK_DOC),
        },
        CoreMethod {
            name: "close",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_file_close",
            doc: Some(&FILE_CLOSE_DOC),
        },
    ],
    slots: &["handle", "path", "mode"],
    constants: &[],
};

/// `Core\IO\File::readBytes`'s reference card — `rule:core-api/reference-card`.
const FILE_READ_BYTES_DOC: MethodDoc = MethodDoc {
    short: "Reads up to `$max` bytes from the handle's position and moves the position past them. \
            The bytes are returned as they are in the file.",
    params: &[ParamDoc {
        name: "max",
        desc: "The most bytes to read. Fewer are returned when the file ends first.",
        shape: &[],
    }],
    ret: "The bytes read. Empty `bytes` means the end of the file.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The handle has already been closed.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The read itself failed, or the handle was not opened for reading.",
        },
    ],
};

/// `Core\IO\File::read`'s reference card — `rule:core-api/reference-card`.
const FILE_READ_DOC: MethodDoc = MethodDoc {
    short: "Reads up to `$max` bytes from the handle's position and moves the position past them. \
            It needs no capability of its own, because `open` already checked it.",
    params: &[ParamDoc {
        name: "max",
        desc: "The most bytes to read. Fewer are returned when the file ends first.",
        shape: &[],
    }],
    ret: "The bytes read, as a `string`. The text always ends with a whole character. When `$max` \
          ends inside a character, that character stays in the file for the next read. An empty \
          string means the end of the file.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The handle has already been closed.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The bytes are not valid UTF-8, or the next character is longer than `$max`. \
                   The handle does not move, so the next read starts at the same byte.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The read itself failed, or the handle was not opened for reading.",
        },
    ],
};

/// `Core\IO\File::readLine`'s reference card — `rule:core-api/reference-card`.
const FILE_READ_LINE_DOC: MethodDoc = MethodDoc {
    short: "Reads the next line and moves the handle past it. The line ending is read but not \
            returned. `\\n`, `\\r\\n` and `\\r` all end a line, as they do for `Core\\Str::lines` \
            and `Core\\IO::lines`.",
    params: &[],
    ret: "The line without its line ending, or `null` at the end of the file. Because of the \
          `null`, there is no separate `eof` method. A last line with no line ending is still a \
          line.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The handle has already been closed.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The line is not valid UTF-8. The handle does not move, so the next call reads \
                   the same line.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The read itself failed, or the handle was not opened for reading.",
        },
    ],
};

/// `Core\IO\File::write`'s reference card — `rule:core-api/reference-card`.
const FILE_WRITE_DOC: MethodDoc = MethodDoc {
    short: "Writes `$data` at the handle's position and moves the position past it. It needs no \
            capability of its own, because `open` already checked it.",
    params: &[ParamDoc {
        name: "data",
        desc: "The data to write, as a `string` or as `bytes`. It is written exactly as it is.",
        shape: &[],
    }],
    ret: "How many bytes were written. This is always every byte of `$data`. A partial write is \
          retried until it is complete, so a caller never needs a loop.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The handle has already been closed.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The write itself failed, or the handle was not opened for writing.",
        },
    ],
};

/// `Core\IO\File::seek`'s reference card — `rule:core-api/reference-card`.
const FILE_SEEK_DOC: MethodDoc = MethodDoc {
    short: "Moves the handle to `$offset` bytes from the start of the file. You can move past the \
            end of the file. If you then write, the gap is filled with zeroes.",
    params: &[ParamDoc {
        name: "offset",
        desc: "How many bytes from the start of the file the next read or write happens at.",
        shape: &[],
    }],
    ret: "Nothing. Use `tell` to get the position.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The handle has already been closed.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The seek itself failed. For example, the handle is a pipe or a terminal, which \
                   has no position.",
        },
    ],
};

/// `Core\IO\File::tell`'s reference card — `rule:core-api/reference-card`.
const FILE_TELL_DOC: MethodDoc = MethodDoc {
    short: "Returns the handle's position, in bytes from the start of the file. The next `read` or \
            `write` happens at this position. Each `read`, `readBytes`, `readLine` and `write` \
            moves the position to just after the bytes it used.",
    params: &[],
    ret: "The position, as a `uint`. Zero on a handle nothing has read or written yet, unless \
          `FileMode::Append` put it at the end.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The handle has already been closed.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "Getting the position failed. For example, the handle is a pipe or a terminal, \
                   which has no position.",
        },
    ],
};

/// `Core\IO\File::truncate`'s reference card — `rule:core-api/reference-card`.
const FILE_TRUNCATE_DOC: MethodDoc = MethodDoc {
    short: "Sets the file's length to `$size` bytes. A smaller size deletes everything after it. A \
            larger size fills the new part with zeroes.",
    params: &[ParamDoc {
        name: "size",
        desc: "How long the file is to be afterwards, in bytes from its start.",
        shape: &[],
    }],
    ret: "Nothing. The handle's position does not move. After a file is shortened, the position \
          can be past its new end. `tell` still returns the old position. A write there leaves \
          a gap filled with zeroes before the written bytes.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The handle has already been closed.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The resize itself failed. The most common cause is a handle opened with \
                   `FileMode::Read`, which the operating system does not resize.",
        },
    ],
};

/// `Core\IO\File::flush`'s reference card — `rule:core-api/reference-card`.
const FILE_FLUSH_DOC: MethodDoc = MethodDoc {
    short: "Sends everything written on this handle to the operating system. Novis writes directly \
            to the operating system, so there is never data waiting in the handle.",
    params: &[],
    ret: "Nothing. This method does not wait until the data is on the disk.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The handle has already been closed.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The flush itself failed in the operating system. This is rare, because no \
                   data waits in the handle. The operating system may still report an error.",
        },
    ],
};

/// `Core\IO\File::lock`'s reference card — `rule:core-api/reference-card`.
const FILE_LOCK_DOC: MethodDoc = MethodDoc {
    short: "Takes an exclusive lock on the file. The lock lasts until the handle closes. It never \
            waits: if another handle has the lock, it throws an error at once.",
    params: &[],
    ret: "Nothing. There is no `unlock`. The lock lasts as long as the handle, so `close` \
          releases it, and so does the end of the request.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The handle has already been closed.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "Another handle already has the lock, or the operating system did not allow \
                   it. Whether the lock stops reads and writes by handles that do *not* have \
                   the lock depends on the platform.",
        },
    ],
};

/// `Core\IO\File::close`'s reference card — `rule:core-api/reference-card`.
const FILE_CLOSE_DOC: MethodDoc = MethodDoc {
    short: "Closes the handle and frees the file descriptor. Calling it is optional, because every \
            open handle is closed when the request ends.",
    params: &[],
    ret: "Nothing.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The handle has already been closed. Closing twice is a bug in the program, so it \
               throws an error and is not ignored.",
    }],
};

/// `Core\IO::lines`'s answer, as [`CoreTy::Instance`] spells it.
pub(crate) const LINES_NAME: &str = r"Core\IO\Lines";

/// The symbols behind this class's `iterate()`, `advance()` and `current()`,
/// reached by name through [`crate::instance`]'s dispatch roster, as
/// [`WALK`]'s three are.
pub(crate) const LINES_ITERATE_SYMBOL: &str = "nvs_core_io_lines_iterate";
/// See [`LINES_ITERATE_SYMBOL`].
pub(crate) const LINES_ADVANCE_SYMBOL: &str = "nvs_core_io_lines_advance";
/// See [`LINES_ITERATE_SYMBOL`].
pub(crate) const LINES_CURRENT_SYMBOL: &str = "nvs_core_io_lines_current";

/// [`LINES`]'s first slot: the key [`nvs_runtime::Ctx::hold_open_reader`]
/// filed the [`LineReader`] under, and `0` once the file is closed.
const LINES_READER_AT: usize = 0;
/// [`LINES`]'s second slot: the line the last `advance()` gave, `null` before
/// the first step and after the last.
const LINES_LINE_AT: usize = 1;

/// The size of [`LineReader`]'s buffer, and of each read from the file.
const LINES_CHUNK: usize = 64 * 1024;

/// `Core\IO\Lines`'s class card — `rule:core-api/reference-card`.
const LINES_CARD: ClassDoc = ClassDoc {
    short: "The lines of a file, which `Core\\IO::lines` returns. Use it in a `foreach` loop. \
            Each step reads the file up to the next line ending and gives that line as a \
            string. A second loop over the same value goes on where the first one stopped.",
};

/// The class `lines` answers with: a walk over the lines of an open file,
/// giving one `string` per step.
///
/// # Decision: the lines are read while the loop runs
///
/// `rule:core-classes/io-lines-reads-while-the-loop-runs` is the home. The
/// call opens the file through the door, so a missing or denied file throws at
/// the call. Each `advance()` reads the file through one buffer up to the next
/// line ending. The split is [`crate::str::line_pieces`], so a line is what
/// `Core\Str::lines` says it is. A `\r` at the end of the buffer waits for the
/// next read, so `\r\n` is one ending. Each line is checked to be UTF-8, and a
/// line that is not throws at that step, inside the loop.
///
/// **This class is its own iterator**, as [`WALK`] is: `iterate()` gives the
/// receiver back, so a second loop goes on where the first stopped, and after
/// the end it gives nothing. The open file is a [`LineReader`] filed on the
/// request. It is dropped, and the file closed, at the end of the file, at a
/// failure, and by the object's `free` hook when the program lets go of the
/// value after a `break` or a throw. So the value never crosses to another
/// task: the key means nothing in another request's table.
///
/// **What it spends:** one open file and one 64 KiB buffer per value until it
/// closes, plus the line being read. A line longer than the buffer grows it,
/// and each growth is asked of the request's memory limit, so one line is
/// bounded as a whole file read by `read` is.
///
/// # Why it has no members
///
/// Everything it does is the iteration trio, dispatched by name — so it is a
/// *handle* in the sense `registry`'s
/// `a_class_with_slots_has_instance_members_and_the_reverse` names.
///
/// What `Core\IO::lines` answers with: the lines of a file, read while the
/// loop runs, as a name a return type can write. Its own docs say why it
/// carries the iteration trio itself.
// rank: 150
pub(crate) const LINES: CoreClass = CoreClass {
    properties: &[],
    name: LINES_NAME,
    doc: Some(&LINES_CARD),
    methods: &[],
    instance: &[],
    slots: &["reader", "line"],
    constants: &[],
};

/// `Core\IO::walk`'s answer, as [`CoreTy::Instance`] spells it.
pub(crate) const WALK_NAME: &str = r"Core\IO\Walk";

/// The symbols behind this class's `iterate()`, `advance()` and `current()`,
/// reached by name through [`crate::instance`]'s dispatch roster, as
/// `Core\Csv\Rows`' three are.
pub(crate) const WALK_ITERATE_SYMBOL: &str = "nvs_core_io_walk_iterate";
/// See [`WALK_ITERATE_SYMBOL`].
pub(crate) const WALK_ADVANCE_SYMBOL: &str = "nvs_core_io_walk_advance";
/// See [`WALK_ITERATE_SYMBOL`].
pub(crate) const WALK_CURRENT_SYMBOL: &str = "nvs_core_io_walk_current";

/// [`WALK`]'s first slot: the key [`nvs_runtime::Ctx::hold_open_reader`] filed
/// the walk's [`Walker`] under, and `0` once the walk has ended.
const WALK_WALKER_AT: usize = 0;
/// [`WALK`]'s second slot: the start folder as the program wrote it, the one
/// `string` every [`ENTRY`] of this walk shares.
const WALK_ROOT_AT: usize = 1;
/// [`WALK`]'s third slot: the [`ENTRY`] the last `advance()` gave, `null`
/// before the first step and after the last.
const WALK_ENTRY_AT: usize = 2;

/// `Core\IO\Walk`'s class card — `rule:core-api/reference-card`.
const WALK_CARD: ClassDoc = ClassDoc {
    short: "Every file and folder under a folder, which `Core\\IO::walk` returns. Use it in a \
            `foreach` loop. Each step reads what it needs and gives one `Core\\IO\\Entry`. A \
            second loop over the same value goes on where the first one stopped.",
};

/// The class `walk` answers with — `Core\IO`'s walk over a tree, giving one
/// [`ENTRY`] per step.
///
/// # Decision: a tree, where `list` is a directory
///
/// `Core\IO` has `list(string $path): array<string>` and
/// `walk(string $path): Iterable<string>` next to each other, and the only
/// reading of that pair `rule:core-api/shape-rules`
/// R6 admits is two *questions*: a member that answered the same entries in a
/// second container would be one operation reachable two ways, which is the
/// shape that rule closes. So `list` reads one directory and this reads the
/// whole tree under it — which is also what makes the pair cover everything
/// the pair replaces, `RecursiveDirectoryIterator` and the rest of the
/// `DirectoryIterator` family included, rather than `scandir` twice.
///
/// **An entry is a [`ENTRY`], not a bare name.** `list`'s bare name is
/// unambiguous because there is one directory; here there is a tree, and a
/// name alone could not say which of two `config.toml`s it found. So an entry
/// carries its path relative to the root, its name, its kind as the listing
/// read it, and the root it joins onto for `path()`.
///
/// **A symbolic link is an entry and is never descended into.** `std::fs`'s
/// `DirEntry::file_type` reports the link rather than what it points at, which
/// is what this body asks — so a link that points back up its own tree makes
/// the walk finite instead of endless. That is a deliberate divergence from
/// [`nvs_core_io_is_directory`], whose whole partition follows links: a predicate
/// about one name is answering a question about what the name leads to, where
/// a walk that followed one would be enumerating a graph and calling it a
/// tree.
///
/// **Every directory the walk enters goes through the door**, rather than the
/// root alone standing for all of them, because the door is where a
/// `read_dir` is authorized. [`nvs_runtime::capability::read_dir`] also leaves
/// out each entry the program may not read, so a folder the grant does not
/// cover is never reached
/// (`rule:core-classes/io-a-listing-shows-what-the-program-may-read`).
///
/// # Decision: the walk reads while the loop runs
///
/// `rule:core-classes/io-walk-reads-while-the-loop-runs` is the home. The call
/// reads the start folder through the door, so a missing, denied or non-folder
/// start throws at the call. Each `advance()` gives the next entry, depth
/// first: an entry, then everything under it if it is a folder, then its next
/// sibling. A folder is read whole, sorted and filtered at the `advance()`
/// after the one that gave it, so a `break` reads no further folder, and its
/// handle is closed before that step returns. A folder that fails to read
/// throws at that step, inside the loop.
///
/// **This class is its own iterator**, as `Core\Csv\Rows` is: `iterate()`
/// gives the receiver back, so a second loop goes on where the first stopped,
/// and after the end the walk gives nothing. The state is a [`Walker`] filed on
/// the request, and the object's `free` hook drops it when the program lets go
/// of the value after a `break` or a throw. So the walk never crosses to
/// another task: the key means nothing in another request's table.
///
/// **What it spends:** the listings of the folders on the current path, each
/// asked of the request's memory limit as the door asks of every listing. That
/// is O(depth × folder size), where a walk held whole was O(tree), plus one
/// [`ENTRY`] per step while the program keeps it.
///
/// # Why it has no members
///
/// Everything it does is the iteration trio, dispatched by name — so it is a
/// *handle* in the sense `registry`'s
/// `a_class_with_slots_has_instance_members_and_the_reverse` names.
///
/// What `Core\IO::walk` answers with: a walk over a tree that reads each
/// folder when the loop reaches it, as a name a return type can write. Its
/// own docs say why a tree is a different question from `list`'s directory,
/// and why it carries the iteration trio itself.
// rank: 160
pub(crate) const WALK: CoreClass = CoreClass {
    properties: &[],
    name: WALK_NAME,
    doc: Some(&WALK_CARD),
    methods: &[],
    instance: &[],
    slots: &["walker", "root", "entry"],
    constants: &[],
};

/// One step of a `Core\IO::walk`, as [`CoreTy::Instance`] spells it.
pub(crate) const ENTRY_NAME: &str = r"Core\IO\Entry";

/// [`ENTRY`]'s first slot: the walk's start folder, as the program wrote it.
const ENTRY_ROOT_AT: usize = 0;
/// [`ENTRY`]'s second slot: the path relative to the start folder, written
/// with `Core\Path::SEPARATOR`.
const ENTRY_RELATIVE_AT: usize = 1;
/// [`ENTRY`]'s third slot: the kind the listing read, as [`kind_code`] writes
/// it.
const ENTRY_KIND_AT: usize = 2;

/// [`ENTRY_KIND_AT`]'s value for a regular file.
const KIND_FILE: i64 = 0;
/// [`ENTRY_KIND_AT`]'s value for a folder.
const KIND_DIR: i64 = 1;
/// [`ENTRY_KIND_AT`]'s value for a symbolic link, or a junction on Windows.
const KIND_LINK: i64 = 2;
/// [`ENTRY_KIND_AT`]'s value for a device, a socket or a pipe.
const KIND_OTHER: i64 = 3;

/// The `int` an [`ENTRY`] keeps for `kind`.
const fn kind_code(kind: nvs_runtime::capability::Kind) -> i64 {
    match kind {
        nvs_runtime::capability::Kind::File => KIND_FILE,
        nvs_runtime::capability::Kind::Dir => KIND_DIR,
        nvs_runtime::capability::Kind::Link => KIND_LINK,
        nvs_runtime::capability::Kind::Other => KIND_OTHER,
    }
}

/// `Core\IO\Entry`'s class card — `rule:core-api/reference-card`.
const ENTRY_CARD: ClassDoc = ClassDoc {
    short: "One file or folder that `Core\\IO::walk` found. It has the entry's path, its name \
            and its kind. For the size or the time it was changed, call \
            `Core\\IO::metadata($entry->path())`.",
};

/// `$entry->path()`'s reference card — `rule:core-api/reference-card`.
const ENTRY_PATH_DOC: MethodDoc = MethodDoc {
    short: "Returns the path of the entry: the folder the walk started at, joined to \
            `relativePath()`. You can pass it to `Core\\IO::readText`, `Core\\IO::open` or \
            `Core\\IO::metadata`.",
    params: &[],
    ret: "The start folder as you wrote it, joined to the relative path by the rules of \
          `Core\\Path::join`. For a walk of `photos`, the entry `2024/a.jpg` has the path \
          `photos/2024/a.jpg`. The parts are separated by `Core\\Path::SEPARATOR`, which is `\\` \
          on Windows.",
    errors: &[],
};

/// `$entry->relativePath()`'s reference card — `rule:core-api/reference-card`.
const ENTRY_RELATIVE_PATH_DOC: MethodDoc = MethodDoc {
    short: "Returns the path of the entry relative to the folder the walk started at.",
    params: &[],
    ret: "A path such as `2024/a.jpg`. It has the folders between the start folder and the \
          entry, then the entry's name. They are separated by `Core\\Path::SEPARATOR`. For an \
          entry directly in the start folder, the result is only its name.",
    errors: &[],
};

/// `$entry->name()`'s reference card — `rule:core-api/reference-card`.
const ENTRY_NAME_DOC: MethodDoc = MethodDoc {
    short: "Returns the name of the entry, without any folder.",
    params: &[],
    ret: "The last part of `relativePath()`. For `2024/a.jpg`, the result is `a.jpg`.",
    errors: &[],
};

/// `$entry->isFile()`'s reference card — `rule:core-api/reference-card`.
const ENTRY_IS_FILE_DOC: MethodDoc = MethodDoc {
    short: "Checks whether the entry is a regular file. The walk read this from the folder \
            listing, so the call does not read the disk.",
    params: &[],
    ret: "`true` for a regular file. A folder, a symbolic link, a device, a socket and a pipe \
          give `false`.",
    errors: &[],
};

/// `$entry->isDirectory()`'s reference card — `rule:core-api/reference-card`.
const ENTRY_IS_DIRECTORY_DOC: MethodDoc = MethodDoc {
    short: "Checks whether the entry is a folder. The walk read this from the folder listing, so \
            the call does not read the disk.",
    params: &[],
    ret: "`true` for a folder. A symbolic link to a folder gives `false`. So does a junction, \
          which is a kind of link to a folder on Windows.",
    errors: &[],
};

/// `$entry->isLink()`'s reference card — `rule:core-api/reference-card`.
const ENTRY_IS_LINK_DOC: MethodDoc = MethodDoc {
    short: "Checks whether the entry is a symbolic link, or a junction on Windows. A junction is \
            a kind of link to a folder. The walk does not read what a link points to.",
    params: &[],
    ret: "`true` for a link. Then `isFile()` and `isDirectory()` both give `false`.",
    errors: &[],
};

/// The value each step of `Core\IO::walk` gives: one name the folder listing
/// read, with where it is and what it is.
///
/// # Decision: the kind comes from the listing, and nothing else is on it
///
/// `isFile()`, `isDirectory()` and `isLink()` read the kind the folder listing
/// gave (`nvs_runtime::capability::Kind`), with no `stat`, and a link is
/// neither a file nor a folder. Size and modified time are not on it: on Linux
/// they need a `stat` per entry and on Windows the listing has them, so the
/// cost would differ by platform. A program asks `Core\IO::metadata` for them.
///
/// **The strings are not tainted**, for the reason `list`'s row gives: an
/// entry name is what the operating system reported for a folder this program
/// named and was granted.
///
/// **What it spends:** one object per entry while the program keeps it — a
/// reference on the walk's shared start folder, the relative path and the
/// kind. `path()` and `name()` build their strings when called.
///
/// What each step of `Core\IO::walk` gives: an entry's path, name and kind,
/// read from the folder listing. Its own docs say why size and time are not
/// on it.
// rank: 165
pub(crate) const ENTRY: CoreClass = CoreClass {
    properties: &[],
    name: ENTRY_NAME,
    doc: Some(&ENTRY_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "path",
            names: &[],
            params: &[],
            defaults: &[],
            // Not tainted, for `list`'s reason, and the start folder is a
            // `Qual::Sink` at the call, so it is never tainted either.
            return_ty: CoreTy::Text(Qual::Neutral),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_entry_path",
            doc: Some(&ENTRY_PATH_DOC),
        },
        CoreMethod {
            name: "relativePath",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Text(Qual::Neutral),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_entry_relative_path",
            doc: Some(&ENTRY_RELATIVE_PATH_DOC),
        },
        CoreMethod {
            name: "name",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Text(Qual::Neutral),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_entry_name",
            doc: Some(&ENTRY_NAME_DOC),
        },
        CoreMethod {
            name: "isFile",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_entry_is_file",
            doc: Some(&ENTRY_IS_FILE_DOC),
        },
        CoreMethod {
            name: "isDirectory",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_entry_is_directory",
            doc: Some(&ENTRY_IS_DIRECTORY_DOC),
        },
        CoreMethod {
            name: "isLink",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_entry_is_link",
            doc: Some(&ENTRY_IS_LINK_DOC),
        },
    ],
    slots: &["root", "relative", "kind"],
    constants: &[],
};

/// `Core\IO::metadata`'s answer, as [`CoreTy::Instance`] spells it.
pub(crate) const METADATA_NAME: &str = r"Core\IO\Metadata";

/// [`METADATA`]'s slots, in declaration order — the layout
/// [`nvs_core_io_metadata`] fills and every member of that class reads back.
const METADATA_SIZE_SLOT: usize = 0;
/// See [`METADATA_SIZE_SLOT`].
const METADATA_MODIFIED_AT_SLOT: usize = 1;
/// See [`METADATA_SIZE_SLOT`].
const METADATA_IS_FILE_SLOT: usize = 2;
/// See [`METADATA_SIZE_SLOT`].
const METADATA_IS_DIR_SLOT: usize = 3;

/// `Core\IO\Metadata`'s class card — `rule:core-api/reference-card`.
const METADATA_CARD: ClassDoc = ClassDoc {
    short: "What `Core\\IO::metadata` returns about one path: its size, when it was last changed, and \
            whether it is a file or a directory. All four are read at the same moment. They do not \
            change when the file changes later, so call `metadata` again to get new values.",
};

/// `Core\IO::metadata`, as the value it answers with: one `stat` call's whole
/// answer about one path, frozen at the moment it was asked.
///
/// # Decision: an instance, not a fixed-key shape
///
/// [`crate::instance`] can build either — an `rule:types/object-top` shape is an anonymous
/// methodless object whose fields a program reads with `->size`, and a
/// [`CoreClass`] is one with members and no reachable field. The shape reads
/// better at the call site and is the wrong one here for one reason:
/// [`CoreTy`] has no spelling for a shape *return*, so a member answering one
/// would need a new registry variant, a lowering for it in `nvs-types` and a
/// second way for the checker to learn a `Core` member's result type. `Core`
/// already answers with instances in 141 rows, and `Core\Time\Instant` — which
/// this class holds one of — is the same shape. A record is not worth a second
/// return-type mechanism.
///
/// # Decision: it answers the questions the single-question members answer
///
/// `size`, `modifiedAt`, `isFile` and `isDirectory` are all members of `Core\IO`
/// too, beside `metadata` on purpose.
/// **`rule:core-api/shape-rules` R17/R18 are not what that collides with**: R18 forbids a static
/// that *mirrors an object's own method* — `Time::format($instant, $fmt)`
/// beside `$instant->format($fmt)`, where the object is the static's own
/// subject. Here the subject of `Core\IO::size` is a `string` path and the
/// operation is a syscall; the subject of `$m->size()` is a snapshot already
/// taken and the operation is a slot read. They are not two spellings of one
/// operation and their answers can differ — a file that grew between the two
/// calls says so — which is exactly why a program that asks more than one
/// question asks `metadata` once instead.
///
/// # What it does not carry
///
/// **No permission member.** `fileperms` has no portable content: Windows
/// records one read-only attribute and Unix records nine mode bits, so a
/// member over `std::fs::Permissions::readonly` would answer the platform's
/// question rather than the language's, and no `Core` member sets permissions,
/// so no case could ever pin its `true` side. The question a program actually
/// asks is answered by `Core\IO`'s `isReadable` and `isWritable`, which are access
/// checks over the process, the path and the mount rather than a bit on the
/// inode.
///
/// **No created or accessed time.** Neither is recorded by every filesystem
/// Novis runs on, and a member whose answer is "this platform does not know"
/// is one every caller has to write a branch for. `Core\IO` has `modifiedAt`
/// alone, and that is the one every filesystem has.
///
/// **What it spends:** two allocations per `metadata` call — this instance and the
/// `Core\Time\Instant` in its second slot — charged to the request that asked,
/// released with it. The `Instant` is built eagerly rather than from a stored
/// pair of `int` slots so that its representation stays inside
/// [`crate::time`], which is where [`crate::time::instant_at_system_time`]'s
/// own doc argues it belongs.
///
/// What `Core\IO::metadata` answers with — every metadata question as one
/// value, so a program asking more than one question about a path pays for
/// one syscall. Its own docs argue why it is an instance rather than a
/// shape (`rule:types/shape-type`), and why the questions it answers are also members of
/// `Core\IO` without that being `rule:core-api/shape-rules` R17's two spellings.
// rank: 180
pub(crate) const METADATA: CoreClass = CoreClass {
    properties: &[],
    name: METADATA_NAME,
    doc: Some(&METADATA_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "size",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_metadata_size",
            doc: Some(&METADATA_SIZE_DOC),
        },
        CoreMethod {
            name: "modifiedAt",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Instance(crate::time::INSTANT_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_metadata_modified_at",
            doc: Some(&METADATA_MODIFIED_AT_DOC),
        },
        CoreMethod {
            name: "isFile",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_metadata_is_file",
            doc: Some(&METADATA_IS_FILE_DOC),
        },
        CoreMethod {
            name: "isDirectory",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_io_metadata_is_directory",
            doc: Some(&METADATA_IS_DIR_DOC),
        },
    ],
    slots: &["size", "modifiedAt", "isFile", "isDirectory"],
    constants: &[],
};

/// `Core\IO\Metadata::size`'s reference card — `rule:core-api/reference-card`.
const METADATA_SIZE_DOC: MethodDoc = MethodDoc {
    short: "The file's size in bytes at the moment `metadata` was called. It needs no capability, \
            because `metadata` already checked the path.",
    params: &[],
    ret: "The byte count as a `uint`. For a directory, the number depends on the platform and has \
          no portable meaning.",
    errors: &[],
};

/// `Core\IO\Metadata::modifiedAt`'s reference card — `rule:core-api/reference-card`.
const METADATA_MODIFIED_AT_DOC: MethodDoc = MethodDoc {
    short: "When the file was last written, as a `Core\\Time\\Instant`. It is the same value that \
            `Core\\IO::modifiedAt` returns, taken from this `metadata` result.",
    params: &[],
    ret: "The modification time as an exact point in time, with no time zone.",
    errors: &[],
};

/// `Core\IO\Metadata::isFile`'s reference card — `rule:core-api/reference-card`.
const METADATA_IS_FILE_DOC: MethodDoc = MethodDoc {
    short: "Whether the path was a regular file. Most paths are either a file or a directory, but \
            not all. A socket, a device node and a named pipe give `false` for both `isFile` and \
            `isDirectory`.",
    params: &[],
    ret: "`true` for a regular file, `false` for anything else that was there.",
    errors: &[],
};

/// `Core\IO\Metadata::isDirectory`'s reference card — `rule:core-api/reference-card`.
const METADATA_IS_DIR_DOC: MethodDoc = MethodDoc {
    short: "Whether the path was a directory. As with `isFile`, some paths are neither a file nor \
            a directory.",
    params: &[],
    ret: "`true` for a directory, `false` for anything else that was there.",
    errors: &[],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::address_of`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_io_read" => return Some(nvs_core_io_read::entry()),
        "nvs_core_io_read_text" => return Some(nvs_core_io_read_text::entry()),
        "nvs_core_io_write" => nvs_core_io_write::ENTRY,
        "nvs_core_io_append" => nvs_core_io_append::ENTRY,
        "nvs_core_io_write_stream" => nvs_core_io_write_stream::ENTRY,
        "nvs_core_io_exists" => nvs_core_io_exists::ENTRY,
        "nvs_core_io_is_file" => nvs_core_io_is_file::ENTRY,
        "nvs_core_io_is_directory" => nvs_core_io_is_directory::ENTRY,
        "nvs_core_io_is_readable" => nvs_core_io_is_readable::ENTRY,
        "nvs_core_io_is_writable" => nvs_core_io_is_writable::ENTRY,
        "nvs_core_io_list" => nvs_core_io_list::ENTRY,
        "nvs_core_io_canonicalize" => return Some(nvs_core_io_canonicalize::entry()),
        "nvs_core_io_size" => nvs_core_io_size::ENTRY,
        "nvs_core_io_modified_at" => nvs_core_io_modified_at::ENTRY,
        "nvs_core_io_metadata" => nvs_core_io_metadata::ENTRY,
        "nvs_core_io_metadata_size" => nvs_core_io_metadata_size::ENTRY,
        "nvs_core_io_metadata_modified_at" => nvs_core_io_metadata_modified_at::ENTRY,
        "nvs_core_io_metadata_is_file" => nvs_core_io_metadata_is_file::ENTRY,
        "nvs_core_io_metadata_is_directory" => nvs_core_io_metadata_is_directory::ENTRY,
        "nvs_core_io_copy" => nvs_core_io_copy::ENTRY,
        "nvs_core_io_move" => nvs_core_io_move::ENTRY,
        "nvs_core_io_make_directory" => nvs_core_io_make_directory::ENTRY,
        "nvs_core_io_remove" => nvs_core_io_remove::ENTRY,
        "nvs_core_io_remove_directory" => nvs_core_io_remove_directory::ENTRY,
        "nvs_core_io_create_temporary_directory" => nvs_core_io_create_temporary_directory::ENTRY,
        "nvs_core_io_within" => return Some(nvs_core_io_within::entry()),
        "nvs_core_io_lines" => nvs_core_io_lines::ENTRY,
        "nvs_core_io_walk" => nvs_core_io_walk::ENTRY,
        "nvs_core_io_open" => nvs_core_io_open::ENTRY,
        "nvs_core_io_stdin" => nvs_core_io_stdin::ENTRY,
        "nvs_core_io_stdin_stream" => nvs_core_io_stdin_stream::ENTRY,
        STDIN_STREAM_ITERATE_SYMBOL => nvs_core_io_stdin_stream_iterate::ENTRY,
        STDIN_STREAM_ADVANCE_SYMBOL => nvs_core_io_stdin_stream_advance::ENTRY,
        STDIN_STREAM_CURRENT_SYMBOL => nvs_core_io_stdin_stream_current::ENTRY,
        "nvs_core_io_file_read" => nvs_core_io_file_read::ENTRY,
        "nvs_core_io_file_read_bytes" => nvs_core_io_file_read_bytes::ENTRY,
        "nvs_core_io_read_bytes" => nvs_core_io_read_bytes::ENTRY,
        "nvs_core_io_file_read_line" => nvs_core_io_file_read_line::ENTRY,
        "nvs_core_io_file_write" => nvs_core_io_file_write::ENTRY,
        "nvs_core_io_file_seek" => nvs_core_io_file_seek::ENTRY,
        "nvs_core_io_file_tell" => nvs_core_io_file_tell::ENTRY,
        "nvs_core_io_file_truncate" => nvs_core_io_file_truncate::ENTRY,
        "nvs_core_io_file_flush" => nvs_core_io_file_flush::ENTRY,
        "nvs_core_io_file_lock" => nvs_core_io_file_lock::ENTRY,
        "nvs_core_io_file_close" => nvs_core_io_file_close::ENTRY,
        LINES_ITERATE_SYMBOL => nvs_core_io_lines_iterate::ENTRY,
        LINES_ADVANCE_SYMBOL => nvs_core_io_lines_advance::ENTRY,
        LINES_CURRENT_SYMBOL => nvs_core_io_lines_current::ENTRY,
        WALK_ITERATE_SYMBOL => nvs_core_io_walk_iterate::ENTRY,
        WALK_ADVANCE_SYMBOL => nvs_core_io_walk_advance::ENTRY,
        WALK_CURRENT_SYMBOL => nvs_core_io_walk_current::ENTRY,
        "nvs_core_io_entry_path" => nvs_core_io_entry_path::ENTRY,
        "nvs_core_io_entry_relative_path" => nvs_core_io_entry_relative_path::ENTRY,
        "nvs_core_io_entry_name" => nvs_core_io_entry_name::ENTRY,
        "nvs_core_io_entry_is_file" => nvs_core_io_entry_is_file::ENTRY,
        "nvs_core_io_entry_is_directory" => nvs_core_io_entry_is_directory::ENTRY,
        "nvs_core_io_entry_is_link" => nvs_core_io_entry_is_link::ENTRY,
        _ => return None,
    }))
}

/// One `string` argument, or the engine fault a wrongly-tagged one is: the
/// signature is checked at compile time, so a bad tag here is a lowering bug
/// and not something a program can provoke.
fn text<'a>(value: &'a Value, member: &str, what: &str) -> Result<&'a str, Fault> {
    value.as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\IO::{member} expected {:?} for its {what}, got tag {}",
            Tag::Str,
            value.tag_byte()
        ))
    })
}

/// The own-file word a member on [`crate::registry::OWN_FILE_READS`] takes as
/// its argument 0, through [`crate::registry::PREPARED_MEMBERS`]: the word of
/// the package file its literal path names, or `0` for a path the compiler did
/// not approve. The member runs its door inside [`nvs_runtime::Ctx::with_own_file`],
/// so the door passes `fs.read` for that one file
/// (`rule:packaging/a-package-carries-only-its-source-and-what-it-lists`).
fn own_word(args: &[Value]) -> i64 {
    args[0].as_int().unwrap_or(0)
}

/// `octets` as a `string`, or the error saying they are not text.
///
/// Every reader here answers `string`, and a `string` is well-formed UTF-8 by
/// `NvsStr`'s own invariant, while a file or a pipe holds whatever was written
/// to it. So the octets are checked before they become one, the way
/// `Core\Http\Response::text` checks a reply's body.
///
/// `hint` is the caller's sentence naming the read that gives the octets as
/// they are, such as `Core\IO::readBytes` for a whole file. Each sentence of
/// the message says one thing, so it holds AGENTS.md's prose rules.
fn text_of(octets: &[u8], member: &str, hint: &str) -> Result<Value, Fault> {
    match std::str::from_utf8(octets) {
        Ok(text) => Ok(Value::text(text)),
        Err(err) => Err(not_text(member, err.valid_up_to(), hint)),
    }
}

/// [`text_of`]'s message, for a read whose octets stop being UTF-8 at byte
/// `at`.
fn not_text(member: &str, at: usize, hint: &str) -> Fault {
    let message = format!(
        "{member}: the bytes read are not valid UTF-8 from byte {at}, so they are not a \
         `string`. {hint}"
    );
    Fault::thrown(message.trim_end().to_owned())
}

/// What a handle's text reads say to do with octets that are not UTF-8.
const FILE_HINT: &str = "Use `readBytes` to read them as bytes.";

nvs_runtime::nvs_helper! {
    /// `Core\IO::read(string $path): string` — replacing
    /// `file_get_contents`.
    ///
    /// The whole file into one buffer, with no size ceiling **of its own**:
    /// what bounds it is `[limits] max_output`, which
    /// `rule:core-classes/process-run` already reuses for the other member that
    /// fills a buffer from outside the request. A ceiling of this member's own
    /// would be a second number an operator has to keep in step with that one.
    /// [`slurp`] is where it is asked and
    /// [`nvs_runtime::Ctx::intake_limit`] owns the unit it is read in.
    ///
    /// Slot 2 is the call-site id that [`crate::registry::RECORDED_SITE_MEMBERS`]
    /// puts last, and a recorded request files one `file` event for the call.
    fn nvs_core_io_read(ctx, args: [3]) -> Value, owns nvs_runtime::NvsStr, at 1 {
        crate::site::watched_with(
            ctx,
            args[2],
            nvs_runtime::TraceKind::File,
            "Core\\IO::read",
            args[1].as_text(),
            |ctx| {
                let path = Path::new(text(&args[1], "read", "path")?);
                let raw =
                    ctx.with_own_file(own_word(args), |ctx| slurp(ctx, path, "Core\\IO::read"))?;
                text_of(&raw, "Core\\IO::read", READ_HINT)
            },
            read_outcome,
        )
    } apply(result, _subject) {
        result
    }
}

/// A whole-file read's `file` event outcome: the bytes it gives, and none for a read that
/// failed.
fn read_outcome(read: Option<&Value>) -> nvs_runtime::spool::Outcome {
    nvs_runtime::spool::Outcome {
        bytes: read.and_then(crate::site::length_of),
        ..nvs_runtime::spool::Outcome::default()
    }
}

/// A write's `file` event outcome: the bytes of `content`, and none for a write that failed.
fn written_outcome(done: Option<&Value>, content: Value) -> nvs_runtime::spool::Outcome {
    nvs_runtime::spool::Outcome {
        bytes: done.and_then(|_| crate::site::length_of(&content)),
        ..nvs_runtime::spool::Outcome::default()
    }
}

/// What a whole-file text read's message says to do with a file that is not
/// UTF-8.
const READ_HINT: &str = "Use `Core\\IO::readBytes` to read the file as bytes, or \
                         `Core\\IO::readText` to decode it.";

nvs_runtime::nvs_helper! {
    /// `Core\IO::readBytes(string $path): bytes` — `file_get_contents` for a
    /// file that is not text.
    ///
    /// [`slurp`], which is `read`'s door, buffer and ceiling, with no UTF-8
    /// check after it. [`read_bounded`] grows its buffer as the octets arrive
    /// and never from the size the file system states, so `/dev/zero` and a
    /// sparse file stop at the request's limit. **What it spends:** the file,
    /// once, as `read` does.
    ///
    /// Slot 2 is the call-site id that [`crate::registry::RECORDED_SITE_MEMBERS`]
    /// puts last, and a recorded request files one `file` event for the call.
    fn nvs_core_io_read_bytes(ctx, args: [3]) {
        crate::site::watched_with(
            ctx,
            args[2],
            nvs_runtime::TraceKind::File,
            "Core\\IO::readBytes",
            args[1].as_text(),
            |ctx| {
                let path = Path::new(text(&args[1], "readBytes", "path")?);
                let raw = ctx.with_own_file(own_word(args), |ctx| {
                    slurp(ctx, path, "Core\\IO::readBytes")
                })?;
                Ok(Value::bytes(nvs_runtime::NvsStr::new(&raw)))
            },
            read_outcome,
        )
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::readText(string $path, { charset?: Core\Charset }): string` —
    /// replacing `file_get_contents` followed by `mb_convert_encoding`.
    ///
    /// [`slurp`] and then [`crate::encoding::decode_argument`], which is the
    /// whole member: the door, the buffer and the ceiling are `read`'s, and
    /// `Core\Encoding` already owns what an exact conversion is. The decode runs *after* the
    /// capability check for the ordinary reason — a file this program was never
    /// granted must refuse the same way whatever its bytes are.
    ///
    /// Slot 3 is the call-site id that [`crate::registry::RECORDED_SITE_MEMBERS`]
    /// puts last, and a recorded request files one `file` event for the call.
    fn nvs_core_io_read_text(ctx, args: [4]) -> Value, owns nvs_runtime::NvsStr, at 1 {
        crate::site::watched_with(
            ctx,
            args[3],
            nvs_runtime::TraceKind::File,
            "Core\\IO::readText",
            args[1].as_text(),
            |ctx| {
                let path = Path::new(text(&args[1], "readText", "path")?);
                let raw = ctx
                    .with_own_file(own_word(args), |ctx| slurp(ctx, path, "Core\\IO::readText"))?;
                let text =
                    crate::encoding::decode_argument(ctx, &args[1..3], "Core\\IO::readText", &raw)?;
                Ok(Value::text(&text))
            },
            read_outcome,
        )
    } apply(result, _subject) {
        result
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::lines(string $path): Core\IO\Lines` — replacing `file()` and
    /// the `while (fgets(…))` loop.
    ///
    /// The door opens the file here, with the own-file rule [`slurp`] uses, so
    /// a missing or denied file throws at the call. Nothing is read yet: each
    /// `advance()` reads to the next line ending ([`lines_step`]). [`LINES`]'s
    /// own docs own the decisions, and
    /// `rule:core-classes/io-lines-reads-while-the-loop-runs` is their home.
    ///
    /// **No decode**, deliberately: this is `read`'s treatment of a file's
    /// octets and not `readText`'s, so a caller who knows what charset the
    /// file is in reads it with `readText` and splits it with
    /// `Core\Str::lines`. The three terminators are ASCII, so the split itself
    /// asks nothing of the bytes around them.
    ///
    /// Slot 2 is the call-site id that [`crate::registry::RECORDED_SITE_MEMBERS`]
    /// puts last, and a recorded request files one `file` event for the call.
    fn nvs_core_io_lines(ctx, args: [3]) {
        crate::site::watched(
            ctx,
            args[2],
            nvs_runtime::TraceKind::File,
            LINES_MEMBER,
            args[1].as_text(),
            |ctx| {
                let path = Path::new(text(&args[1], "lines", "path")?);
                let file = ctx.with_own_file(own_word(args), |ctx| {
                    nvs_runtime::capability::open_read(ctx, path, LINES_MEMBER)
                })?;
                let key = ctx.hold_open_reader(Box::new(LineReader {
                    file,
                    path: path.to_path_buf(),
                    buffer: Vec::new(),
                    start: 0,
                    searched: 0,
                    offset: 0,
                    ended: false,
                }));
                Ok(crate::instance::build(
                    &LINES,
                    [Value::uint(key), Value::null()],
                ))
            },
        )
    }
}

/// The member every message of a [`LINES`] walk names.
const LINES_MEMBER: &str = "Core\\IO::lines";

/// The state of one `Core\IO::lines`, filed on the request under the key in
/// [`LINES`]'s first slot. Dropping it closes the file.
///
/// **What it spends:** one open file and one buffer of [`LINES_CHUNK`] bytes,
/// or more while one line is longer than that.
#[derive(Debug)]
struct LineReader {
    /// The file, open for reading.
    file: nvs_runtime::capability::File,
    /// The path as the program wrote it, for the message of a failed read.
    path: PathBuf,
    /// The bytes read and not given yet, from [`Self::start`].
    buffer: Vec<u8>,
    /// Where the next line starts in [`Self::buffer`].
    start: usize,
    /// How many bytes from [`Self::start`] are known to have no line ending,
    /// so a line of many reads is searched once and not once per read.
    searched: usize,
    /// The file offset of [`Self::buffer`]'s first byte, for the message of a
    /// line that is not UTF-8.
    offset: usize,
    /// Whether the file has no more bytes.
    ended: bool,
}

impl nvs_runtime::HeldReader for LineReader {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn has_descriptor(&self) -> bool {
        true
    }
}

/// Why a [`LineReader`] step stopped without a line. The reader is borrowed
/// from the request while it reads, so the request builds the error after.
enum LinesStop {
    /// The line being read is longer than this many bytes, past the
    /// request's one-read limit.
    Over(usize),
    /// The buffer cannot grow inside the request's memory limit.
    Memory,
    /// Any other failure, already built.
    Failed(Fault),
}

impl LineReader {
    /// The next line's length and the length of its ending, or `None` where
    /// the bytes held do not end a line yet and the file has more.
    ///
    /// The split is [`crate::str::line_pieces`]'s, from the first byte not
    /// searched yet. A piece that runs to the end of the bytes held is not a
    /// line until the file has ended, and a `\r` at that end waits too,
    /// because a `\n` may follow it. That `\r` is searched again.
    fn split(&mut self) -> Option<(usize, usize)> {
        let held = &self.buffer[self.start..];
        let piece = crate::str::line_pieces(&held[self.searched..]).next();
        let line = self.searched + piece.map_or(0, <[u8]>::len);
        self.searched = line;
        match held.get(line) {
            None if self.ended && line > 0 => Some((line, 0)),
            None => None,
            Some(b'\r') if line + 1 == held.len() && !self.ended => None,
            Some(b'\r') if held.get(line + 1) == Some(&b'\n') => Some((line, 2)),
            Some(_) => Some((line, 1)),
        }
    }

    /// Reads the next bytes of the file onto the end of the buffer, after it
    /// moves the bytes not given yet to its start. `limit` is the request's
    /// one-read limit, `0` for none.
    ///
    /// # Errors
    ///
    /// [`LinesStop::Over`] where the line being read is already `limit` bytes
    /// long, [`LinesStop::Memory`] where the buffer cannot grow, and an
    /// `IOError` where the read fails.
    fn fill(&mut self, limit: usize) -> Result<(), LinesStop> {
        self.buffer.drain(..self.start);
        self.offset += self.start;
        self.start = 0;
        let held = self.buffer.len();
        if held + LINES_CHUNK > self.buffer.capacity() {
            if limit != 0 && held >= limit {
                return Err(LinesStop::Over(held.saturating_add(1)));
            }
            // The whole new block, because the old one is there until its bytes are moved.
            let grown = (held + LINES_CHUNK).max(self.buffer.capacity().saturating_mul(2));
            if !nvs_runtime::budget::affords(grown) {
                return Err(LinesStop::Memory);
            }
            self.buffer.reserve_exact(grown - held);
        }
        self.buffer.resize(held + LINES_CHUNK, 0);
        let read = loop {
            match self.file.read(&mut self.buffer[held..]) {
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                read => break read,
            }
        };
        self.buffer.truncate(held + *read.as_ref().unwrap_or(&0));
        let read = read.map_err(|err| {
            LinesStop::Failed(nvs_runtime::capability::io_failure(
                LINES_MEMBER,
                &self.path,
                &err,
            ))
        })?;
        self.ended = read == 0;
        Ok(())
    }

    /// The next line as a `string`, or `None` where the bytes held do not end
    /// one. The file is then at its end, or needs a [`Self::fill`].
    ///
    /// # Errors
    ///
    /// A thrown error for a line that is not UTF-8, naming its offset in the
    /// file.
    fn held_line(&mut self) -> Result<Option<Value>, LinesStop> {
        let Some((line, ending)) = self.split() else {
            return Ok(None);
        };
        let bytes = &self.buffer[self.start..self.start + line];
        let text = std::str::from_utf8(bytes).map_err(|err| {
            let at = self.offset + self.start + err.valid_up_to();
            LinesStop::Failed(not_text(LINES_MEMBER, at, READ_HINT))
        })?;
        let value = Value::text(text);
        self.start += line + ending;
        self.searched = 0;
        Ok(Some(value))
    }
}

/// The key in a [`LINES`]'s first slot, `0` once the file is closed.
///
/// # Errors
///
/// A [`Fault::fatal`] for a receiver that is not a [`LINES`], which compiled
/// code cannot produce.
fn lines_key(receiver: *mut nvs_runtime::ObjHeader, member: &str) -> Result<u64, Fault> {
    crate::instance::slot(receiver, LINES_READER_AT)
        .as_uint()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{LINES_NAME}::{member} expected {:?} in its `{}` slot",
                Tag::Uint,
                LINES.slots[LINES_READER_AT]
            ))
        })
}

/// The [`LineReader`] filed on the request under `key`.
///
/// # Errors
///
/// A [`Fault::fatal`] where nothing is filed there, which only a bug in this
/// module can cause.
fn line_reader(ctx: &mut nvs_runtime::Ctx, key: u64) -> Result<&mut LineReader, Fault> {
    ctx.open_reader_mut(key)
        .and_then(|held| held.as_any_mut().downcast_mut::<LineReader>())
        .ok_or_else(|| Fault::fatal(format!("{LINES_NAME} has no file filed under key {key}")))
}

/// The next line of the file `key` names, or `None` at its end.
///
/// The deadline is read once before each read of the file, so a line of any
/// length stops at the request's limits
/// (`rule:http-server/time-is-bounded-inside-a-helper`). A line already in the
/// buffer costs no such read.
///
/// # Errors
///
/// [`LineReader::fill`]'s and [`LineReader::held_line`]'s, built here: a thrown
/// error for a line past the one-read limit, as `read` throws for a file past
/// it, and the memory `FATAL`. Also [`nvs_runtime::poll_deadline`]'s `FATAL`,
/// and [`line_reader`]'s.
fn lines_step(ctx: &mut nvs_runtime::Ctx, key: u64) -> Result<Option<Value>, Fault> {
    let limit = ctx.intake_limit();
    let step = loop {
        let reader = line_reader(ctx, key)?;
        match reader.held_line() {
            Ok(None) if !reader.ended => {}
            step => break step,
        }
        nvs_runtime::poll_deadline(ctx, LINES_MEMBER)?;
        if let Err(stop) = line_reader(ctx, key)?.fill(limit) {
            break Err(stop);
        }
    };
    let over_memory = |ctx: &nvs_runtime::Ctx| {
        ctx.memory_breach().unwrap_or_else(|| {
            Fault::fatal(format!(
                "{LINES_MEMBER}: the line does not fit in the request's memory limit"
            ))
        })
    };
    step.map_err(|stop| match stop {
        LinesStop::Over(bytes) => ctx
            .intake_breach(LINES_MEMBER, bytes)
            .unwrap_or_else(|| over_memory(ctx)),
        LinesStop::Memory => over_memory(ctx),
        LinesStop::Failed(fault) => fault,
    })
}

/// One `advance()` of the lines `value`: the next line into the second slot
/// and `true`, or `false` at the end, where the file is closed.
///
/// # Errors
///
/// [`lines_step`]'s. A failure closes the file as the end does, so a later
/// loop over the same value gives nothing.
fn lines_advance(ctx: &mut nvs_runtime::Ctx, value: Value) -> Result<Value, Fault> {
    let member = nvs_runtime::sequence::ADVANCE;
    let receiver = crate::instance::receiver(value, &LINES, member)?;
    let key = lines_key(receiver, member)?;
    if key == 0 {
        return Ok(Value::bool(false));
    }
    match lines_step(ctx, key) {
        Ok(Some(line)) => {
            // `set_slot` releases the line the previous step gave, unless the
            // loop body still has it.
            crate::instance::set_slot(receiver, LINES_LINE_AT, line);
            Ok(Value::bool(true))
        }
        ended => {
            drop(ctx.take_open_reader(key));
            crate::instance::set_slot(receiver, LINES_READER_AT, Value::uint(0));
            crate::instance::set_slot(receiver, LINES_LINE_AT, Value::null());
            ended.map(|_| Value::bool(false))
        }
    }
}

/// The object's `free` hook (`crate::instance`'s `FREES_STATE`): closes the
/// file of a [`LINES`] the program let go of before its end, after a `break`
/// or a throw. The key is `0` once the file is closed, and then nothing is
/// filed.
pub(crate) fn free_lines(ctx: &mut nvs_runtime::Ctx, object: Value) {
    let Some(receiver) = object.obj_ptr() else {
        return;
    };
    if let Some(key) = crate::instance::slot(receiver, LINES_READER_AT).as_uint()
        && key != 0
    {
        drop(ctx.take_open_reader(key));
    }
}

/// The key a `Core\IO::lines` value's file is filed under on the request, or
/// `0` once the file is closed. A test reads it to check that the file closes:
/// [`nvs_runtime::Ctx::open_reader_mut`] gives `None` for a closed one.
#[doc(hidden)]
#[must_use]
pub fn lines_reader_key(value: Value) -> u64 {
    value
        .obj_ptr()
        .and_then(|receiver| crate::instance::slot(receiver, LINES_READER_AT).as_uint())
        .unwrap_or(0)
}

nvs_runtime::nvs_helper! {
    /// `Iterable<string>::iterate(): Iterator<string>` — the lines themselves,
    /// because the next line has not been read when the value is named.
    ///
    /// Not a registered member: it is reached by name through this class's
    /// method table, so its receiver is **transferred** rather than borrowed,
    /// and handing that reference straight back out is what makes a second
    /// loop go on where the first stopped.
    unsafe fn nvs_core_io_lines_iterate(_ctx, args: [1]) {
        crate::instance::receiver(args[0], &LINES, nvs_runtime::sequence::ITERATE)?;
        Ok(args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<string>::advance(): bool` — reads to the next line ending, and
    /// answers `false` at the end of the file.
    unsafe fn nvs_core_io_lines_advance(ctx, args: [1]), releases receiver {
        lines_advance(ctx, args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<string>::current(): string` — the line the last `advance()`
    /// gave, with a reference of its own.
    unsafe fn nvs_core_io_lines_current(_ctx, args: [1]), releases receiver {
        crate::instance::current_element(args[0], &LINES, LINES_LINE_AT, Tag::Null)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::stdin(): tainted string` — the standard streams, which are one
    /// member and not three.
    ///
    /// # Decision: the reading half is a value, and there is no writing half
    ///
    /// **Standard output and standard error are not here at all.**
    /// `rule:tooling/terminal-output-is-a-sink`
    /// makes both a sink whose substitution is uniform — not qualifier-dependent
    /// and, in that section's own words, not tty-dependent either, because a CI
    /// log is written to a pipe and read by a human afterwards. A
    /// `Core\IO\File` over descriptor 1 whose `write` is a `write_all` would be
    /// a raw door onto that stream, so the sink would hold only for the program
    /// that did not take the other door; and it would be a second spelling of
    /// `Core\Cli::write`, which
    /// `rule:core-api/shape-rules`'s "no
    /// operation is reachable two ways" refuses on its own. The consequence is
    /// recorded rather than hidden: a program cannot emit byte-exact binary on
    /// its standard output, and one that must emit bytes names a file.
    ///
    /// **The reading half is a `string` and not a handle**, unlike everything
    /// else this class opens. Six of [`FILE`]'s nine members are meaningless or
    /// destructive on a descriptor the process was handed rather than opened:
    /// `seek` and `tell` want a position a pipe does not have, `truncate` and
    /// `lock` want a file, and `close` would shut the *process's* standard
    /// input — which the request-scoped table
    /// ([`Ctx::hold_open_file`](nvs_runtime::Ctx::hold_open_file)) would then do
    /// again at the end of every request that read one, taking descriptor 0
    /// away from every later request sharing the process. A member that answers
    /// the bytes owns none of that.
    ///
    /// **A terminal is waited on, and this member does not pretend otherwise.**
    /// Input ends when the writer ends it, and at a terminal the writer is a
    /// person pressing Ctrl-D — the platform's contract, which a member that
    /// reads to end of input does not get to overrule. A refusal was written and
    /// taken back out: the condition can only be met by a program run at a
    /// terminal, so no conformance case could ever reach it, and
    /// `conformance_coverage`'s error-path gate is right that a message no case
    /// can provoke is the state to avoid. What that refusal was reaching for is
    /// a real hazard and belongs where it can be asserted: a *served request*
    /// calling this member parks its core on a descriptor the request never
    /// opened. Goal `server` is where a case can serve a request, and so where that
    /// decision is answerable rather than guessed at. The interactive half is
    /// `Core\Cli`'s prompts, which ask a question under a deadline
    /// (`rule:tooling/a-prompt-is-a-core-member`) and are what a program at a terminal actually wants.
    ///
    /// **What it spends:** one buffer the size of the input, charged to the
    /// request's memory limit like [`nvs_core_io_read`]'s and bounded by the
    /// same number rather than by a second one. [`read_bounded`] reads it, so
    /// input past that bound stops the read at the growth that does not fit.
    ///
    /// **A `#[Test]` method reads end of input**, so a test never stops
    /// `nvs test` to wait for a person (`rule:testing/tests-run-across-every-core`).
    /// The child of a `Core\Test::run` reads the run's `stdin` from where it
    /// stands, and end of input after it (`rule:testing/a-test-runs-a-command`).
    fn nvs_core_io_stdin(ctx, _args: [0]) {
        if let Some(input) = ctx.run_input_mut() {
            let rest = input.get_ref().get(cursor_at(input)..).unwrap_or_default().to_vec();
            input.set_position(u64::try_from(input.get_ref().len()).unwrap_or(u64::MAX));
            return read_to_text(ctx, &mut rest.as_slice());
        }
        if ctx.run_kind() == nvs_runtime::RunKind::Test {
            return text_of(&[], "Core\\IO::stdin", STDIN_HINT);
        }
        let Some(deadline) = ctx.off_core_deadline() else {
            return read_to_text(ctx, &mut std::io::stdin().lock());
        };
        read_to_text(ctx, &mut StdinUntil { deadline })
    }
}

/// The process's standard input, read on the blocking pool and given up at
/// `deadline`: [`nvs_core_io_stdin`]'s reader for a run with a `[limits]
/// wall_time` (`rule:http-server/time-is-bounded-inside-a-helper`). The pool
/// is off the core, where the scheduler's bound on a park does not reach, so
/// the deadline is `Ctx::off_core_deadline`. A read at the deadline fails with
/// `TimedOut`, and the helper boundary reports that error as the wall-time
/// `FATAL` (`rule:errors/on-limit`). Off a task the read runs inline and unbounded, as
/// every `run_until` job does there.
///
/// **What it spends:** one pool hop and one copy per chunk of at most
/// [`STDIN_CHUNK`] bytes. A run with no wall time reads inline and pays
/// neither. A read given up at the deadline leaves its pool thread waiting on
/// the descriptor until input or end of input arrives. That chunk is freed
/// there, and the run is ending on the `FATAL` anyway.
struct StdinUntil {
    deadline: std::time::Instant,
}

/// The most [`StdinUntil`] reads in one pool hop.
const STDIN_CHUNK: usize = 64 * 1024;

impl std::io::Read for StdinUntil {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let want = buf.len().min(STDIN_CHUNK);
        let chunk = nvs_host::blocking::run_until(self.deadline, move || {
            nvs_host::blocking::outside_the_bound();
            let mut chunk = vec![0; want];
            let got = std::io::Read::read(&mut std::io::stdin().lock(), &mut chunk)?;
            chunk.truncate(got);
            Ok::<_, std::io::Error>(chunk)
        })??;
        buf[..chunk.len()].copy_from_slice(&chunk);
        Ok(chunk.len())
    }
}

/// [`nvs_core_io_stdin`]'s whole answer, over any reader: every byte until end
/// of input, read by [`read_bounded`] and checked as text by [`text_of`]. The
/// member hands it the process's standard input; a test hands it a `Cursor`,
/// since a test cannot choose what its own process's standard input holds.
fn read_to_text(ctx: &nvs_runtime::Ctx, input: &mut impl std::io::Read) -> Result<Value, Fault> {
    let bytes = read_bounded(ctx, input, "Core\\IO::stdin", Path::new("<stdin>"))?;
    text_of(&bytes, "Core\\IO::stdin", STDIN_HINT)
}

/// Where `input` stands, as an index into its bytes.
fn cursor_at(input: &std::io::Cursor<Vec<u8>>) -> usize {
    usize::try_from(input.position()).unwrap_or(usize::MAX)
}

/// What `Core\IO::stdin`'s message says to do with input that is not UTF-8.
const STDIN_HINT: &str = "Use `Core\\IO::stdinStream` to read it as bytes.";

nvs_runtime::nvs_helper! {
    /// `Core\IO::stdinStream(): Iterable<tainted bytes>`, standard input as
    /// chunks. It reads nothing: `advance()` reads, one chunk at a time.
    /// [`STDIN_STREAM`]'s docs say why it is its own iterator.
    fn nvs_core_io_stdin_stream(_ctx, _args: [0]) {
        Ok(crate::instance::build(&STDIN_STREAM, [Value::null()]))
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterable<tainted bytes>::iterate(): Iterator<tainted bytes>`: the
    /// stream itself, with the receiver's transferred reference handed back.
    unsafe fn nvs_core_io_stdin_stream_iterate(_ctx, args: [1]) {
        crate::instance::receiver(args[0], &STDIN_STREAM, nvs_runtime::sequence::ITERATE)?;
        Ok(args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<tainted bytes>::advance(): bool`: reads the next chunk of
    /// standard input, and answers `false` at the end of input.
    unsafe fn nvs_core_io_stdin_stream_advance(ctx, args: [1]), releases receiver {
        if let Some(input) = ctx.run_input_mut() {
            stdin_stream_step(args[0], input)
        } else if ctx.run_kind() == nvs_runtime::RunKind::Test {
            stdin_stream_step(args[0], &mut std::io::empty())
        } else if let Some(deadline) = ctx.off_core_deadline() {
            stdin_stream_step(args[0], &mut StdinUntil { deadline })
        } else {
            stdin_stream_step(args[0], &mut std::io::stdin().lock())
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<tainted bytes>::current(): tainted bytes`: the chunk the last
    /// `advance()` read.
    unsafe fn nvs_core_io_stdin_stream_current(_ctx, args: [1]), releases receiver {
        stdin_stream_chunk(args[0])
    }
}

/// [`STDIN_STREAM_ADVANCE_SYMBOL`]'s body over any reader: one read of at most
/// [`STDIN_CHUNK`] bytes, stored in the receiver's slot, and whether there was
/// anything to store. The member hands it the process's standard input; a test
/// hands it a `Cursor`.
///
/// The slot is cleared to `null` at the end of input, so a stream the program
/// still holds after its loop holds no chunk.
///
/// # Errors
///
/// [`nvs_runtime::capability::io_failure`]'s `IOError` when the read fails, so
/// a short input is never reported as a complete one.
fn stdin_stream_step(value: Value, input: &mut impl std::io::Read) -> Result<Value, Fault> {
    let receiver = crate::instance::receiver(value, &STDIN_STREAM, nvs_runtime::sequence::ADVANCE)?;
    let mut chunk = vec![0; STDIN_CHUNK];
    let got = loop {
        match input.read(&mut chunk) {
            Ok(got) => break got,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(err) => {
                return Err(nvs_runtime::capability::io_failure(
                    "Core\\IO::stdinStream",
                    Path::new("<stdin>"),
                    &err,
                ));
            }
        }
    };
    chunk.truncate(got);
    let held = if got == 0 {
        Value::null()
    } else {
        Value::bytes(nvs_runtime::NvsStr::new(&chunk))
    };
    crate::instance::set_slot(receiver, STDIN_STREAM_CHUNK, held);
    Ok(Value::bool(got != 0))
}

/// [`STDIN_STREAM_CURRENT_SYMBOL`]'s body: the slot [`stdin_stream_step`] last
/// wrote.
///
/// # Errors
///
/// [`crate::instance::current_element`]'s.
fn stdin_stream_chunk(value: Value) -> Result<Value, Fault> {
    crate::instance::current_element(value, &STDIN_STREAM, STDIN_STREAM_CHUNK, Tag::Null)
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::open(string $path, Core\IO::FileMode $mode): Core\IO\File` —
    /// replacing `fopen`.
    ///
    /// The door decides which capability the mode needs, this decides nothing,
    /// and what comes back is filed against the request before the object that
    /// names it exists — so a failure between the two closes the descriptor by
    /// dropping it rather than stranding it in a table nothing points at.
    ///
    /// Slot 2 is the call-site id that [`crate::registry::RECORDED_SITE_MEMBERS`]
    /// puts last, and a recorded request files one `file` event for the call.
    fn nvs_core_io_open(ctx, args: [3]) {
        crate::site::watched(
            ctx,
            args[2],
            nvs_runtime::TraceKind::File,
            "Core\\IO::open",
            args[0].as_text(),
            |ctx| {
                let spelling = text(&args[0], "open", "path")?;
                let access = access_of(&args[1])?;
                let file = nvs_runtime::capability::open(
                    ctx,
                    Path::new(spelling),
                    access,
                    "Core\\IO::open",
                )?;
                let key = ctx.hold_open_file(file);
                #[expect(
                    unsafe_code,
                    reason = "the path is owned by the caller's argument, which outlives \
                              this call, so the copy this handle keeps for its refusals \
                              needs a reference of its own"
                )]
                let path = unsafe { OwnedValue::retained(args[0]) }.into_raw();
                Ok(file_handle(key, path, access))
            },
        )
    }
}

/// A [`FILE`] over the descriptor filed under `key`, opened on `path` for
/// `access`. It takes over `path`'s reference.
///
/// The mode is kept so that a reader given this handle can refuse a
/// write-only one by its mode, with one `LogicError` on every platform. The
/// operating system's own refusal differs by platform and comes only at the
/// first read. **What it spends:** one `int` slot per open handle.
pub(crate) fn file_handle(key: u64, path: Value, access: Access) -> Value {
    let mode = match access {
        Access::Read => 0,
        Access::Write => 1,
        Access::Append => 2,
        Access::ReadWrite => 3,
    };
    crate::instance::build(&FILE, [Value::uint(key), path, Value::int(mode)])
}

/// The mode a [`FILE`] receiver was opened in, as [`access_of`] reads a
/// `Core\IO::FileMode` case.
///
/// # Errors
///
/// [`handle_of`]'s fault for a value that is not a `Core\IO\File`.
pub(crate) fn mode_of(value: Value, member: &str) -> Result<Access, Fault> {
    let receiver = crate::instance::receiver(value, &FILE, member)?;
    access_of(&crate::instance::slot(receiver, FILE_MODE_SLOT))
}

/// The `LogicError` a reader throws for a handle opened only for writing.
///
/// It is a `LogicError` because nothing about the file went wrong. The
/// program gave a reader a handle it opened for writing.
pub(crate) fn write_only(member: &str, access: Access, path: &str) -> Fault {
    let mode = if access == Access::Append {
        "Append"
    } else {
        "Write"
    };
    Fault::thrown_as(
        ThrownClass::Logic,
        format!(
            "{member}: the file was opened with `{FILE_MODE_NAME}::{mode}`, so it cannot be read. \
             Open it with `Read` or `ReadWrite`: {path}"
        ),
    )
}

/// One `Core\IO::FileMode` case, as the access
/// [`nvs_runtime::capability::open`] asks for.
///
/// # Errors
///
/// A `Fault::fatal` for anything that is not one of [`FILE_MODE`]'s four
/// values, on [`crate::log`]'s `level_of` reading: the row's parameter is
/// `CoreTy::Enum`, so `E0401` refused every other spelling at the call site and
/// what is left is a lowering bug.
fn access_of(value: &Value) -> Result<Access, Fault> {
    match value.as_int() {
        Some(0) => Ok(Access::Read),
        Some(1) => Ok(Access::Write),
        Some(2) => Ok(Access::Append),
        Some(3) => Ok(Access::ReadWrite),
        // Unreachable from source: the row's parameter is `CoreTy::Enum`, so
        // `E0401` refuses anything that is not a case of this enum at the call
        // site, and a case of it is one of the four integers above. Fatal
        // rather than thrown for `crate::log`'s `level_of` reason.
        _ => Err(Fault::fatal(format!(
            "Core\\IO::open expected a `{FILE_MODE_NAME}` case, got tag {} value {:?}",
            value.tag_byte(),
            value.as_int()
        ))),
    }
}

/// The key and the path a [`FILE`] receiver holds — everything a member reads
/// out of that receiver, so that none of them spells the slot indices itself.
///
/// The path is **borrowed** from the receiver, which the caller owns for the
/// length of the call.
///
/// `pub(crate)` because a handle is an argument as well as a receiver:
/// [`crate::csv`]'s `rows` opens its walk on a file this class already has
/// open, and reads the descriptor back through the same table these members do.
/// A caller outside this module names its own member in `member`, since that is
/// what the messages below are for.
///
/// # Errors
///
/// A `Fault::fatal` if the receiver is not one of this class's instances or a
/// slot holds the wrong tag, on [`held_lines`]' reading: both slots are written
/// by [`nvs_core_io_open`] and by nothing else.
pub(crate) fn handle_of(value: Value, member: &str) -> Result<(u64, Value), Fault> {
    let receiver = crate::instance::receiver(value, &FILE, member)?;
    let key = crate::instance::slot(receiver, FILE_SLOT)
        .as_uint()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{FILE_NAME}::{member} expected {:?} in its `{}` slot",
                Tag::Uint,
                FILE.slots[FILE_SLOT]
            ))
        })?;
    Ok((key, crate::instance::slot(receiver, FILE_PATH_SLOT)))
}

/// The catchable `RuntimeError` every member of [`FILE`] raises on a handle
/// that has already been closed.
///
/// A `RuntimeError` and not an `IOError` because nothing about the file went
/// wrong: the program asked a question of something it had already given up,
/// which is a mistake in the program (`rule:errors/on-uncaught-throw`'s split).
fn already_closed(member: &str, path: &Value) -> Fault {
    Fault::thrown(format!(
        "{FILE_NAME}::{member}: this handle is closed — {}",
        path.as_text().unwrap_or("?")
    ))
}

nvs_runtime::nvs_helper! {
    /// `Core\IO\File::read(uint $max): string` — replacing `fread`.
    ///
    /// The buffer grows to what the file actually had, not to `$max`: a caller
    /// asking for a megabyte from a file with nine bytes left in it should not
    /// charge a megabyte to the request, and `Read::take` is what makes the
    /// argument a ceiling rather than a size.
    ///
    /// # Decision: a read is bounded by the request's memory
    ///
    /// `$max` is the program's number, so a huge one on a huge file would grow
    /// a Rust buffer the request's balance does not see to the size of the file.
    /// [`read_up_to`] reads the file, and asks the memory limit before its
    /// buffer grows. The text is a copy, which is asked for too. A refusal ends
    /// the request as that limit's `FATAL`. **What it spends:** the answer
    /// twice while it is copied, and one syscall per 64 KiB.
    ///
    /// # Decision: a read ends on a whole character, and a refused read does
    /// not move the handle
    ///
    /// The answer is a `string`, which is well-formed UTF-8 by `NvsStr`'s own
    /// invariant, while `$max` counts bytes and knows nothing of where a
    /// character ends. A read of fixed-size chunks over any text that is not
    /// ASCII therefore lands inside a character sooner or later. When it does,
    /// and the text before the cut is whole, that text is the answer and the
    /// cut character's first bytes — at most three — are given back by seeking,
    /// so the next read starts with them: the answer is up to three bytes
    /// short of `$max` while the file goes on, which the card already allows,
    /// since only the empty string means the end. When nothing whole fits
    /// under `$max`, or the octets are not UTF-8 at all, the read throws and
    /// the handle is put back where it was, so no byte is skipped and a caller
    /// that recovers reads the same bytes again.
    fn nvs_core_io_file_read(ctx, args: [2]) {
        let (key, path) = handle_of(args[0], "read")?;
        let max = args[1].as_uint().ok_or_else(|| {
            Fault::fatal(format!(
                "{FILE_NAME}::read expected {:?} for its max, got tag {}",
                Tag::Uint,
                args[1].tag_byte()
            ))
        })?;
        let failed = |err: &std::io::Error| {
            nvs_runtime::capability::io_failure(
                "Core\\IO\\File::read",
                Path::new(path.as_text().unwrap_or("?")),
                err,
            )
        };
        let file = ctx
            .open_file_mut(key)
            .ok_or_else(|| already_closed("read", &path))?
            .map_err(|err| failed(&err))?;
        let mut octets = Vec::new();
        let most = usize::try_from(max).unwrap_or(usize::MAX);
        read_up_to(file, &mut octets, most, "Core\\IO\\File::read", &failed)?;
        nvs_runtime::affordable(Some(octets.len()), "Core\\IO\\File::read")?;
        // Only a ceiling that was reached can have cut a character: fewer bytes
        // than `$max` means the file ended, and a character it ends inside is
        // not text.
        let reached = octets.len() as u64 == max;
        let whole = match std::str::from_utf8(&octets) {
            Ok(_) => octets.len(),
            Err(err) if err.error_len().is_none() && reached && err.valid_up_to() > 0 => {
                err.valid_up_to()
            }
            Err(err) => {
                let read = i64::try_from(octets.len())
                    .expect("a read the request's memory held fits an `i64`");
                file.seek(std::io::SeekFrom::Current(-read))
                    .map_err(|err| failed(&err))?;
                if err.error_len().is_none() && reached {
                    return Err(Fault::thrown(format!(
                        "{FILE_NAME}::read: the character here is longer than the {max} byte(s) \
                         asked for, so nothing was read — {}",
                        path.as_text().unwrap_or("?")
                    )));
                }
                return text_of(&octets, "Core\\IO\\File::read", FILE_HINT);
            }
        };
        let cut = i64::try_from(octets.len() - whole)
            .expect("a cut character is at most three bytes");
        if cut > 0 {
            file.seek(std::io::SeekFrom::Current(-cut))
                .map_err(|err| failed(&err))?;
            octets.truncate(whole);
        }
        text_of(&octets, "Core\\IO\\File::read", FILE_HINT)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO\File::readBytes(uint $max): bytes` — `fread` for a file that
    /// is not text.
    ///
    /// [`nvs_core_io_file_read`]'s read with no UTF-8 check after it, so
    /// nothing is given back and the position ends past every byte returned.
    /// **What it spends:** what that read does.
    fn nvs_core_io_file_read_bytes(ctx, args: [2]) {
        const MEMBER: &str = "Core\\IO\\File::readBytes";
        let (key, path) = handle_of(args[0], "readBytes")?;
        let max = args[1].as_uint().ok_or_else(|| {
            Fault::fatal(format!(
                "{MEMBER} expected {:?} for its max, got tag {}",
                Tag::Uint,
                args[1].tag_byte()
            ))
        })?;
        let failed = |err: &std::io::Error| {
            nvs_runtime::capability::io_failure(
                MEMBER,
                Path::new(path.as_text().unwrap_or("?")),
                err,
            )
        };
        let file = ctx
            .open_file_mut(key)
            .ok_or_else(|| already_closed("readBytes", &path))?
            .map_err(|err| failed(&err))?;
        let mut octets = Vec::new();
        let most = usize::try_from(max).unwrap_or(usize::MAX);
        read_up_to(file, &mut octets, most, MEMBER, &failed)?;
        nvs_runtime::affordable(Some(octets.len()), MEMBER)?;
        Ok(Value::bytes(nvs_runtime::NvsStr::new(&octets)))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO\File::readLine(): ?string` — replacing `fgets`.
    ///
    /// # Decision: a block is read ahead and kept, and what a line is comes
    /// from one place
    ///
    /// The descriptor lives in the request's table
    /// ([`nvs_runtime::Ctx::hold_open_file`]) beside a
    /// [`nvs_runtime::ReadAhead`]: the bytes the last call read past its line.
    /// A line is found in that buffer and copied once, into its result, and
    /// the descriptor is read once per [`LINE_CHUNK`] rather than read and
    /// seeked back once per line. Every other member borrows the descriptor
    /// through [`nvs_runtime::Ctx::open_file_mut`], which seeks back over the
    /// unread bytes first, so the position a caller interleaving
    /// [`nvs_core_io_file_read`] sees is the end of the line. **What it
    /// spends:** the buffer, usually [`LINE_CHUNK`] bytes, for the life of the
    /// handle, plus the line itself, charged to the request that asked.
    ///
    /// The terminator is **not** returned, which is where this parts company
    /// with `fgets` and joins [`crate::str::line_pieces`] — the one place that
    /// decides what a line is, so that `readLine` and `Core\IO::lines` cannot
    /// come to disagree about a `\r\n`. PHP's answer keeps the newline and every
    /// correct caller then writes the same `rtrim`, which is the shape `rule:core-api/shape-rules`
    /// R5 refuses: the end of the file is `null` and nothing else has to be
    /// looked for.
    ///
    /// # Decision: a line is bounded by the request's memory, and a refused
    /// line does not move the handle
    ///
    /// A line has no length of its own, so a file with no terminator in it is
    /// one line as long as the file. The line is gathered in a Rust buffer the
    /// request's balance does not see, so each chunk asks
    /// [`nvs_runtime::affordable`] for the line so far before it is added: a
    /// line past the memory limit ends the request as that limit's `FATAL`
    /// while the buffer is still within it, not after it has grown to the size
    /// of the file. A line that is not UTF-8 throws and stays unread in the
    /// buffer, the same promise [`nvs_core_io_file_read`] makes, so a caller
    /// that recovers is where it was.
    fn nvs_core_io_file_read_line(ctx, args: [1]) {
        let (key, path) = handle_of(args[0], "readLine")?;
        let failed = |err: &std::io::Error| {
            nvs_runtime::capability::io_failure(
                "Core\\IO\\File::readLine",
                Path::new(path.as_text().unwrap_or("?")),
                err,
            )
        };
        let (file, ahead) = ctx
            .open_file_ahead(key)
            .ok_or_else(|| already_closed("readLine", &path))?;

        // How many unread bytes have been searched for a terminator already.
        // It counts from `ahead.at`, so a read that moves the bytes keeps it.
        let mut scanned = 0usize;
        loop {
            let start = ahead.at + scanned;
            let found = ahead.bytes[start..ahead.end]
                .iter()
                .position(|byte| *byte == b'\n' || *byte == b'\r');
            let Some(offset) = found else {
                scanned = ahead.pending();
                if read_ahead(file, ahead, &failed)? == 0 {
                    // The end of the file. A last line with no terminator is
                    // still a line; nothing at all is the absence R5 spells
                    // `null`.
                    if ahead.pending() == 0 {
                        return Ok(Value::null());
                    }
                    let line = text_of(&ahead.bytes[ahead.at..ahead.end], "Core\\IO\\File::readLine", FILE_HINT)?;
                    ahead.at = ahead.end;
                    return Ok(line);
                }
                continue;
            };
            let mut end = start + offset;
            let mut next = end + 1;
            if ahead.bytes[end] == b'\r' {
                if next == ahead.end {
                    // A `\r` that ends what was read: one more byte decides
                    // whether this is a `\r\n` cluster or a lone `\r`. The read
                    // moves the unread bytes, so the `\r` is found again.
                    scanned = end - ahead.at;
                    if read_ahead(file, ahead, &failed)? > 0 {
                        continue;
                    }
                    end = ahead.at + scanned;
                    next = end + 1;
                } else if ahead.bytes[next] == b'\n' {
                    next += 1;
                }
            }
            let line = text_of(&ahead.bytes[ahead.at..end], "Core\\IO\\File::readLine", FILE_HINT)?;
            ahead.at = next;
            return Ok(line);
        }
    }
}

/// Reads the next block of `file` into `ahead`, after its unread bytes, and
/// returns how many bytes it read. `0` is the end of the file.
///
/// The unread bytes move to the front first, so the buffer keeps one
/// allocation while lines are shorter than half of [`LINE_CHUNK`]. Past that,
/// the buffer grows by a whole [`LINE_CHUNK`], so a long line costs one read
/// per [`LINE_CHUNK`] of it. Its block doubles, and the request's memory limit
/// is asked for the whole new block first. The buffer keeps its size and is zeroed only where it grows, so a
/// file of long lines grows it once and a read zeroes nothing.
fn read_ahead(
    file: &mut nvs_runtime::capability::File,
    ahead: &mut nvs_runtime::ReadAhead,
    failed: &dyn Fn(&std::io::Error) -> Fault,
) -> Result<usize, Fault> {
    let pending = ahead.pending();
    // A line longer than one read is still at the front, and is not moved
    // again, which keeps a long line's cost linear in its length.
    if ahead.at > 0 {
        ahead.bytes.copy_within(ahead.at..ahead.end, 0);
        ahead.at = 0;
        ahead.end = pending;
    }
    let room = if pending <= LINE_CHUNK / 2 {
        LINE_CHUNK
    } else {
        pending + LINE_CHUNK
    };
    if ahead.bytes.len() < room {
        let more = room - ahead.bytes.len();
        crate::regex::grow_bytes(&mut ahead.bytes, more, "Core\\IO\\File::readLine")?;
        ahead.bytes.resize(room, 0);
    }
    let read = file
        .read(&mut ahead.bytes[pending..])
        .map_err(|err| failed(&err))?;
    ahead.end = pending + read;
    Ok(read)
}

nvs_runtime::nvs_helper! {
    /// `Core\IO\File::write(string|bytes $data): uint` — replacing `fwrite`.
    ///
    /// `write_all` rather than one `write`, so the answer is always every byte
    /// of `$data`: PHP's short-write return is a number every correct caller
    /// turns into the same loop, and a member that returns it is a member whose
    /// contract is "you finish this". The two readers are asked in turn, as
    /// `Core\Response\Stream::write` asks them, because `Value::as_bytes`
    /// answers `None` for text.
    fn nvs_core_io_file_write(ctx, args: [2]) {
        let (key, path) = handle_of(args[0], "write")?;
        // Unreachable from source: the row's parameter is a union of exactly
        // these two, so `E0401` refuses every other one before this runs.
        let data = args[1]
            .as_str_bytes()
            .or_else(|| args[1].as_bytes())
            .ok_or_else(|| {
                Fault::fatal(format!(
                    "Core\\IO\\File::write expected a `string` or `bytes`, got tag {}",
                    args[1].tag_byte()
                ))
            })?;
        {
            ctx.open_file_mut(key)
                .ok_or_else(|| already_closed("write", &path))?
                .and_then(|file| file.write_all(data))
        }
        .map_err(|err| {
            nvs_runtime::capability::io_failure(
                "Core\\IO\\File::write",
                Path::new(path.as_text().unwrap_or("?")),
                &err,
            )
        })?;
        Ok(Value::uint(data.len() as u64))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO\File::seek(uint $offset): void` — replacing `fseek`, and half of
    /// what makes a handle random-access rather than a stream.
    ///
    /// # Decision: one origin, and it is the start of the file
    ///
    /// PHP's `fseek` takes a `$whence` of `SEEK_SET`, `SEEK_CUR` or `SEEK_END`,
    /// which is exactly the `int` mode argument `rule:core-api/shape-rules` R3 refuses: three
    /// unrelated operations reached through one member, chosen by a constant the
    /// signature cannot check. `SEEK_SET` is the one a caller can name on its
    /// own; the other two are `seek($file->tell() + $n)` and a size read, both
    /// spelled out of members this class already has, and both of which say at
    /// the call site which origin was meant. So the parameter is a `uint` and
    /// there is no negative offset to validate — the type refuses the seek
    /// before the file is asked.
    ///
    /// Seeking past the end is **not** an error, here or in the operating
    /// system: it is how a sparse file is written, and the hole becomes zeroes
    /// when a later write lands past it. `tell` will answer that position, and a
    /// read there returns nothing, which is `read`'s ordinary end-of-file.
    fn nvs_core_io_file_seek(ctx, args: [2]) {
        let (key, path) = handle_of(args[0], "seek")?;
        let offset = args[1].as_uint().ok_or_else(|| {
            Fault::fatal(format!(
                "{FILE_NAME}::seek expected {:?} for its offset, got tag {}",
                Tag::Uint,
                args[1].tag_byte()
            ))
        })?;
        {
            ctx.open_file_mut(key)
                .ok_or_else(|| already_closed("seek", &path))?
                .and_then(|file| file.seek(std::io::SeekFrom::Start(offset)))
        }
        .map_err(|err| {
            nvs_runtime::capability::io_failure(
                "Core\\IO\\File::seek",
                Path::new(path.as_text().unwrap_or("?")),
                &err,
            )
        })?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO\File::tell(): uint` — replacing `ftell`, and the other half of a
    /// random-access handle.
    ///
    /// `stream_position` rather than a zero-length `seek(Current(0))`: the two
    /// are the same syscall and the first says what it is for. The answer is a
    /// `uint` because a position is a distance from the start and cannot be
    /// negative — the same reading that gives [`nvs_core_io_file_seek`] its
    /// parameter type, so the two agree on what a position is and a round trip
    /// through them cannot lose a value.
    fn nvs_core_io_file_tell(ctx, args: [1]) {
        let (key, path) = handle_of(args[0], "tell")?;
        let at = {
            ctx.open_file_mut(key)
                .ok_or_else(|| already_closed("tell", &path))?
                .and_then(|file| file.stream_position())
        }
        .map_err(|err| {
            nvs_runtime::capability::io_failure(
                "Core\\IO\\File::tell",
                Path::new(path.as_text().unwrap_or("?")),
                &err,
            )
        })?;
        Ok(Value::uint(at))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO\File::truncate(uint $size): void` — replacing `ftruncate`.
    ///
    /// # Decision: no capability of its own, because the handle is the grant
    ///
    /// Every other door in this module opens on a *path*, and
    /// [`nvs_runtime::capability`] has no member that takes a descriptor —
    /// deliberately, because by the time one exists the question has already
    /// been answered. [`nvs_core_io_open`] asked for `fs.write` when the mode
    /// was `Write`, `Append` or `ReadWrite`, and the handle is the proof that
    /// it was granted. Re-checking the path here would be checking a *second*
    /// path: the name may have been renamed or replaced since the descriptor
    /// was opened, and the file this member resizes is the one the descriptor
    /// holds either way. `Core\Storage` reuses the same reading over the same
    /// `fs.*` grants, and [`crate::storage`]'s module doc is the home of it.
    ///
    /// A handle opened `Read` carries no such proof, and nothing in this body
    /// looks for one: the operating system refuses the resize, and the program
    /// sees the `IOError` every other failure of the file itself arrives as.
    /// The alternative — reading the mode back out of a third slot and raising
    /// a refusal of our own — spends a slot per open handle to restate an
    /// answer the descriptor already has.
    ///
    /// # Decision: the position is left where it was
    ///
    /// POSIX `ftruncate` does not move the file offset and neither does
    /// [`std::fs::File::set_len`], so a handle at byte 10 of a file cut to 4
    /// stays at 10, and the next write lands there over a zero hole. That is
    /// the state [`nvs_core_io_file_seek`] can already produce past the end, so
    /// a program has one rule to learn rather than two, and this member gains
    /// no answer of its own that a caller would have to check.
    fn nvs_core_io_file_truncate(ctx, args: [2]) {
        let (key, path) = handle_of(args[0], "truncate")?;
        let size = args[1].as_uint().ok_or_else(|| {
            Fault::fatal(format!(
                "{FILE_NAME}::truncate expected {:?} for its size, got tag {}",
                Tag::Uint,
                args[1].tag_byte()
            ))
        })?;
        {
            ctx.open_file_mut(key)
                .ok_or_else(|| already_closed("truncate", &path))?
                .and_then(|file| file.set_len(size))
        }
        .map_err(|err| {
            nvs_runtime::capability::io_failure(
                "Core\\IO\\File::truncate",
                Path::new(path.as_text().unwrap_or("?")),
                &err,
            )
        })?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO\File::flush(): void` — replacing `fflush`.
    ///
    /// Novis holds no buffer of its own in front of the descriptor: every
    /// [`nvs_core_io_file_write`] is a `write_all` that has already reached the
    /// operating system by the time it returns. So this is `Write::flush` and
    /// nothing more, and the member exists for two reasons that outlive that —
    /// a program porting from `fflush` should not have to know which layer
    /// buffered, and if a buffer is ever put in front of a handle this is
    /// already the place that empties it.
    ///
    /// **It is deliberately not `sync_data`.** Durability is a much stronger and
    /// much more expensive promise than the one `fflush` makes, and a member
    /// that quietly upgraded to it would price every port from PHP at an
    /// `fsync` per call. A member that means durability can be added when
    /// something asks for one; it will not be spelled `flush`.
    fn nvs_core_io_file_flush(ctx, args: [1]) {
        let (key, path) = handle_of(args[0], "flush")?;
        {
            ctx.open_file_mut(key)
                .ok_or_else(|| already_closed("flush", &path))?
                .and_then(|file| file.flush())
        }
        .map_err(|err| {
            nvs_runtime::capability::io_failure(
                "Core\\IO\\File::flush",
                Path::new(path.as_text().unwrap_or("?")),
                &err,
            )
        })?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO\File::lock(): void` — replacing `flock`, and the whole of it.
    ///
    /// # Decision: exclusive, and there is no mode argument
    ///
    /// PHP's `flock($h, LOCK_SH|LOCK_EX|LOCK_UN)` is three unrelated
    /// operations behind one `int`, which is exactly `rule:core-api/shape-rules` R3's refusal —
    /// and one of the three is not an operation on the lock at all. `LOCK_UN`
    /// is this class's [`nvs_core_io_file_close`]: closing a handle releases
    /// its lock, so a release member would be a second spelling for something
    /// that already happens. The close unlocks before the descriptor goes,
    /// because a child `Core\Process::spawn` is starting holds a copy of the
    /// descriptor until it runs `exec`, and the `flock` lock lives as long as
    /// any copy does (`nvs_runtime`'s `OpenFile`). What is left is shared against exclusive, and
    /// this is the exclusive one because it is what a caller reaching for a
    /// lock at all almost always means. A shared lock coordinates readers
    /// against a writer, which is a second question; it would arrive as R11's
    /// enum — a row in [`crate::registry::ENUMS`] and a parameter — rather
    /// than as the `bool` that would make this member two members.
    ///
    /// # Decision: it never waits, and contention throws
    ///
    /// `flock` without `LOCK_NB` waits for as long as the other holder cares
    /// to hold it, which on a request path is an unbounded wait governed by no
    /// timeout in this process. Every other member of this class blocks its
    /// core too, and that is not the same thing: a read finishes because the
    /// disk finishes, while a contended lock finishes when another *program*
    /// decides. That is the wait `rule:http-server/an-unsafe-or-unbounded-default-is-a-defect` leaves no spelling for on the
    /// outbound side, and the reading carries over, so this is `try_lock` and
    /// there is no waiting form of it anywhere.
    ///
    /// Contention is therefore an `IOError` and never a `false`: `rule:core-api/shape-rules`
    /// leaves no room for a falsy return, and `rule:errors/on-uncaught-throw`'s split puts this
    /// on the file's side of the line — nothing about the program is wrong,
    /// the file is held. A caller that wants to wait writes the wait it
    /// actually means, out of a task that sleeps between attempts and hands
    /// the core back while it does.
    ///
    /// # What this does not promise
    ///
    /// Whether the lock stops a *non-holder's* `read` or `write` is the
    /// operating system's answer and not this member's — advisory on Unix,
    /// mandatory on Windows, as [`std::fs::File::try_lock`] states — so no
    /// case in this tree freezes either behaviour. What is portable, and what
    /// the member is for, is that two handles cannot hold it at once. Locking
    /// a handle that already holds one is unspecified for the same reason, and
    /// the only thing that keeps that from being a hazard is that this member
    /// never blocks: the worst it can do is refuse.
    fn nvs_core_io_file_lock(ctx, args: [1]) {
        let (key, path) = handle_of(args[0], "lock")?;
        let taken = {
            let file = ctx
                .open_file_mut(key)
                .ok_or_else(|| already_closed("lock", &path))?
                .map_err(|err| {
                    nvs_runtime::capability::io_failure(
                        "Core\\IO\\File::lock",
                        Path::new(path.as_text().unwrap_or("?")),
                        &err,
                    )
                })?;
            file.try_lock()
        };
        // Through `io::Error` rather than matching the two arms of the lock's
        // own error type: naming that type means naming `std::fs`, which the
        // scan in `tests/capability.rs` forbids this crate outright, and the
        // conversion is the one std defines — contention becomes
        // `ErrorKind::WouldBlock` and nothing else does.
        match taken {
            Ok(()) => {
                ctx.note_open_file_locked(key);
                Ok(Value::null())
            }
            Err(refused) => {
                let refused = std::io::Error::from(refused);
                if refused.kind() == std::io::ErrorKind::WouldBlock {
                    Err(Fault::thrown_as(
                        ThrownClass::Io,
                        format!(
                            "Core\\IO\\File::lock: another handle already holds the lock on {}",
                            path.as_text().unwrap_or("?")
                        ),
                    ))
                } else {
                    Err(nvs_runtime::capability::io_failure(
                        "Core\\IO\\File::lock",
                        Path::new(path.as_text().unwrap_or("?")),
                        &refused,
                    ))
                }
            }
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO\File::close(): void` — replacing `fclose`.
    ///
    /// Taking the descriptor out of the request's table *is* the close: nothing
    /// else holds one, so dropping it is the syscall, with an unlock first when
    /// the handle took `Core\IO\File::lock`. A second `close`
    /// finds the slot empty and throws, rather than succeeding quietly — the
    /// key is never reused, so this can only be the same handle twice, and that
    /// is a bug worth naming.
    fn nvs_core_io_file_close(ctx, args: [1]) {
        let (key, path) = handle_of(args[0], "close")?;
        ctx.close_open_file(key).ok_or_else(|| already_closed("close", &path))?;
        Ok(Value::null())
    }
}

/// A whole file's octets, from behind [`nvs_runtime::capability::open_read`]'s
/// door — what [`nvs_core_io_read`] and [`nvs_core_io_read_text`] share, so
/// that the second is the first plus a conversion rather than a second reader
/// with its own idea of what a whole-file read is.
///
/// `member` is the fully-qualified spelling every refusal here names.
///
/// **Held to [`nvs_runtime::Ctx::intake_limit`]**, which is `[limits]
/// max_output` or else the memory limit, and refused through
/// [`nvs_runtime::Ctx::intake_breach`], as `Core\Process::run` bounds a child's
/// capture. One directive, one unit, one refusal, so a file and a child that
/// are each too big to hold answer a program the same way. [`read_bounded`]
/// reads it, and is also what `Core\IO::stdin` reads with. A request under no
/// ceiling reads the file whole.
///
/// # Errors
///
/// The door's catchable `RuntimeError` when `fs.read` does not cover `path`,
/// and every error [`read_bounded`] names.
pub(crate) fn slurp(
    ctx: &mut nvs_runtime::Ctx,
    path: &Path,
    member: &str,
) -> Result<Vec<u8>, Fault> {
    let mut file = nvs_runtime::capability::open_read(ctx, path, member)?;
    read_bounded(ctx, &mut file, member, path)
}

/// The octets of `write`'s or `append`'s `string|bytes` content, written as
/// they are.
fn content<'a>(value: &'a Value, member: &str) -> Result<&'a [u8], Fault> {
    value
        .as_bytes()
        .or_else(|| value.as_str_bytes())
        .ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\IO::{member} expected a `string` or `bytes` for its content, got tag {}",
                value.tag_byte()
            ))
        })
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::write(string $path, string|bytes $content): void` — replacing
    /// `file_put_contents`.
    ///
    /// Slot 2 is the call-site id that [`crate::registry::RECORDED_SITE_MEMBERS`]
    /// puts last, and a recorded request files one `file` event for the call.
    fn nvs_core_io_write(ctx, args: [3]) {
        crate::site::watched_with(
            ctx,
            args[2],
            nvs_runtime::TraceKind::File,
            "Core\\IO::write",
            args[0].as_text(),
            |ctx| {
                let path = Path::new(text(&args[0], "write", "path")?);
                let content = content(&args[1], "write")?;
                nvs_runtime::capability::write(ctx, path, content, "Core\\IO::write")?;
                Ok(Value::null())
            },
            |done| written_outcome(done, args[1]),
        )
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::append(string $path, string|bytes $content): void` — replacing
    /// `file_put_contents`'s `FILE_APPEND` flag, which is a member here for
    /// `rule:core-api/shape-rules` R6's reason: an option that changes *what a member does* is a
    /// second member.
    ///
    /// The handle door rather than [`nvs_runtime::capability::write`]'s
    /// finished effect, because this is the one whole-file write with no
    /// finished effect to hand across: [`Access::Append`] is `O_APPEND`, so
    /// the operating system places every write at the end **as it happens**,
    /// and a member that read the length first and wrote at it would race
    /// anything else appending to the same file for the bytes in between. The
    /// handle is dropped at the end of this call rather than filed against the
    /// request the way [`nvs_core_io_open`]'s is, so a program that appends
    /// twice has appended twice and holds nothing open between them.
    ///
    /// **What it spends:** one descriptor for the duration of the call, and no
    /// copy of the content — it is written straight out of the caller's
    /// argument.
    ///
    /// Slot 2 is the call-site id that [`crate::registry::RECORDED_SITE_MEMBERS`]
    /// puts last, and a recorded request files one `file` event for the call.
    fn nvs_core_io_append(ctx, args: [3]) {
        crate::site::watched_with(
            ctx,
            args[2],
            nvs_runtime::TraceKind::File,
            "Core\\IO::append",
            args[0].as_text(),
            |ctx| {
                let path = Path::new(text(&args[0], "append", "path")?);
                let content = content(&args[1], "append")?;
                let mut file =
                    nvs_runtime::capability::open(ctx, path, Access::Append, "Core\\IO::append")?;
                file.write_all(content).map_err(|err| {
                    nvs_runtime::capability::io_failure("Core\\IO::append", path, &err)
                })?;
                Ok(Value::null())
            },
            |done| written_outcome(done, args[1]),
        )
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::copy(string $from, string $to): void` — replacing `copy`.
    ///
    /// Two paths and two capabilities, both decided by
    /// [`nvs_runtime::capability::copy`] and neither by this: what is here is
    /// the argument reading, which is the whole of every body in this module.
    fn nvs_core_io_copy(ctx, args: [2]) {
        let from = Path::new(text(&args[0], "copy", "from")?);
        let to = Path::new(text(&args[1], "copy", "to")?);
        nvs_runtime::capability::copy(ctx, from, to, "Core\\IO::copy")?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::move(string $from, string $to): void` — replacing `rename`.
    ///
    /// `move` and not `rename`, because moving is what the caller is doing and
    /// renaming is how the operating system spells it: the member is named for
    /// the effect, and the same call moves a file across a directory
    /// and gives it another name in place.
    fn nvs_core_io_move(ctx, args: [2]) {
        let from = Path::new(text(&args[0], "move", "from")?);
        let to = Path::new(text(&args[1], "move", "to")?);
        nvs_runtime::capability::rename(ctx, from, to, "Core\\IO::move")?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::makeDirectory(string $path): void` — replacing `mkdir`, whose
    /// `$recursive` parameter is this member's only behaviour.
    ///
    /// [`nvs_runtime::capability::create_dir`]'s doc owns both decisions —
    /// why the parents come with it where `removeDirectory` refuses to recurse, and
    /// why a directory that is already there is success.
    fn nvs_core_io_make_directory(ctx, args: [1]) {
        let path = Path::new(text(&args[0], "makeDirectory", "path")?);
        nvs_runtime::capability::create_dir(ctx, path, "Core\\IO::makeDirectory")?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::writeStream(string $path, Iterable<bytes> $src, {max?, overwrite?}): void` —
    /// `rule:core-classes/io-write-stream`'s one way a stream reaches disk.
    ///
    /// Argument reading only; [`stream_to_disk`] is the member. The two
    /// options arrive already defaulted, so there is nothing here that decides
    /// what `overwrite` means when a caller says nothing — that is
    /// [`WRITE_STREAM_OPTIONS`], which is the one place it is written.
    fn nvs_core_io_write_stream(ctx, args: [4]) {
        let path = Path::new(text(&args[0], "writeStream", "path")?);
        // Both option reads below are unreachable from source, on `access_of`'s
        // reading: the rows in [`WRITE_STREAM_OPTIONS`] are `CoreTy::Uint` and
        // `CoreTy::Bool`, so `E0401` refuses anything else at the call site and
        // an absent option arrives as the row's own default. Fatal rather than
        // thrown, because what is left is a lowering bug.
        let max = args[2].as_uint().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\IO::writeStream expected {:?} for its max, got tag {}",
                Tag::Uint,
                args[2].tag_byte()
            ))
        })?;
        // Unreachable from source for the reason above: `E0401`.
        let overwrite = args[3].as_bool().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\IO::writeStream expected {:?} for its overwrite, got tag {}",
                Tag::Bool,
                args[3].tag_byte()
            ))
        })?;
        stream_to_disk(ctx, path, args[1], max, overwrite, WRITE_STREAM)?;
        Ok(Value::null())
    }
}

/// `Core\IO::writeStream`'s member name, in one place: five refusals name it
/// and one of them is raised from a Rust closure two frames down.
///
/// It is *handed* to [`stream_to_disk`] rather than read there, because
/// `Core\Request\Part::saveTo` drives the same function under `rule:core-classes/io-write-stream`'s
/// delegation and a program that called `saveTo` must not be told about a
/// member it never named.
const WRITE_STREAM: &str = "Core\\IO::writeStream";

/// `rule:core-classes/io-write-stream`'s member: the door, the drive, and the two rules that rule gives
/// this member of its own.
///
/// A plain function rather than the helper's body so that this module's own
/// cases can drive it with a source they built — what those cases assert is
/// the failure path, and reading four argument slots has nothing to do with
/// it.
///
/// **Nothing is materialised.** `nvs_runtime::sequence::for_each` hands over
/// one chunk at a time and this writes it and drops it, so what the call holds
/// is the largest single chunk rather than the length of the stream. That is
/// the whole difference from [`nvs_core_io_write`], which already has every
/// byte before it starts.
///
/// **A failure removes the partial file**, which `rule:core-classes/io-write-stream` asks for because a
/// truncated file the application believes it wrote is worse than a throw: the
/// caller learns from the error rather than from a later reader. The removal
/// is best effort and its own failure is swallowed — the fault that reaches
/// the program is the one that stopped the write, never a second one about the
/// cleanup. The handle is dropped first, because Windows refuses to remove a
/// file that is still open.
///
/// A sibling temporary renamed into place was the rejected alternative. It
/// makes the cleanup unnecessary, and buys that with two names where the
/// program chose one: the capability was granted for `path`, so the temporary
/// would need a grant of its own, and `overwrite: false` would become a check
/// followed by a rename — a window another process can create the file in.
/// `create_new` closes that window in the kernel, and the door's own docs say
/// so.
///
/// **`what` is the member the *program* called** — [`WRITE_STREAM`] here, and
/// `Core\Request\Part::saveTo` where `rule:core-classes/io-write-stream`'s delegation drives it. Every
/// refusal below quotes it, so the delegation is as invisible in a message as
/// that rule makes it in the language.
///
/// **`src` is borrowed, not consumed.** `for_each` retains the cursor it drives
/// and releases that reference itself, so the reference the caller handed in is
/// still the caller's when this returns — by either arm.
///
/// # Errors
///
/// The door's catchable `RuntimeError` when `fs.write` does not cover `path`,
/// a `RuntimeError` when the stream runs past `max`, or
/// [`nvs_runtime::capability::io_failure`]'s `IOError` when the create or a
/// write fails. Whatever the source's own `advance`/`current` threw reaches
/// the caller unchanged.
pub(crate) fn stream_to_disk(
    ctx: &mut nvs_runtime::Ctx,
    path: &Path,
    src: Value,
    max: u64,
    overwrite: bool,
    what: &'static str,
) -> Result<(), Fault> {
    let mut file = nvs_runtime::capability::create(ctx, path, overwrite, what)?;
    let mut written = 0_u64;
    let mut write = |chunk: Value| {
        #[expect(
            unsafe_code,
            reason = "`for_each`'s sink owns every value handed to it, on the \
                      failing call as much as on any other, and this one is \
                      written to the file rather than kept"
        )]
        let chunk = unsafe { OwnedValue::from_raw(chunk) };
        let outcome = write_chunk(&mut file, &mut written, max, chunk.get(), path, what);
        drop(chunk);
        outcome
    };
    let result = nvs_runtime::sequence::for_each(ctx, src, what, &mut write);
    // Before the removal below, and explicitly: Windows refuses to unlink a
    // file that is still open, so a handle left alive until the end of the
    // function would turn the cleanup into a no-op on one platform only.
    drop(file);
    if let Err(fault) = result {
        let _ = nvs_runtime::capability::remove_file(ctx, path, what);
        return Err(fault);
    }
    Ok(())
}

/// One chunk of [`stream_to_disk`]'s source, written and counted.
///
/// The ceiling is checked against the running total *before* the write rather
/// than after it, so a stream that would pass `max` never puts the byte that
/// passes it on disk — the file the cleanup removes is the one the earlier
/// chunks made, and nothing beyond the limit was ever there.
///
/// # Errors
///
/// A catchable `RuntimeError` when the total would pass `max`, or
/// [`nvs_runtime::capability::io_failure`]'s `IOError` when the write fails. A
/// `Fault::fatal` for a chunk that is not `bytes`, on [`text`]'s reading: the
/// row's parameter is an `Iterable<bytes>`, so anything else was refused at the
/// call site.
fn write_chunk<W: Write>(
    file: &mut W,
    written: &mut u64,
    max: u64,
    chunk: Value,
    path: &Path,
    what: &'static str,
) -> Result<(), Fault> {
    // Unreachable from source: the row's parameter is an `Iterable<bytes>`, so
    // `E0401` refuses a source of anything else at the call site.
    let octets = chunk.as_bytes().ok_or_else(|| {
        Fault::fatal(format!(
            "{what} expected {:?} from its src, got tag {}",
            Tag::Bytes,
            chunk.tag_byte()
        ))
    })?;
    let total = written.saturating_add(octets.len() as u64);
    if total > max {
        return Err(Fault::thrown(format!(
            "{what}: {} would pass the `max` of {max} bytes at {total}",
            path.display()
        )));
    }
    *written = total;
    file.write_all(octets)
        .map_err(|err| nvs_runtime::capability::io_failure(what, path, &err))
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::exists(string $path): bool` — replacing `file_exists`.
    ///
    /// One member for a file and a directory alike, where PHP has three
    /// (`file_exists`, `is_file`, `is_dir`) and the difference between them is
    /// the first thing a caller of the wrong one gets wrong. The kind of the
    /// thing found is a separate question, answered by the members beside this
    /// one, and asking it is never the same as asking whether the
    /// name resolves at all.
    ///
    /// The door refuses before it looks, so a `false` here means *not there*
    /// and never *not allowed* — the two are distinguishable to a program, and
    /// deliberately so: an ungranted path throws.
    fn nvs_core_io_exists(ctx, args: [2]) {
        let path = Path::new(text(&args[1], "exists", "path")?);
        let found = ctx.with_own_file(own_word(args), |ctx| {
            nvs_runtime::capability::exists(ctx, path, "Core\\IO::exists")
        })?;
        Ok(Value::bool(found))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::isReadable(string $path): bool` — replacing `is_readable`.
    ///
    /// **A guard and never a gate.** What it answers is a snapshot of the
    /// operating system's opinion, which anything may invalidate before the
    /// caller acts on it — so the shape a program should reach for is still a
    /// `read` inside a `try`, and this member is for the case where "cannot"
    /// is an ordinary branch rather than an error: a config file that may be
    /// absent, a directory a tool offers to use if it can.
    ///
    /// Absence is `false` here where `size` throws for it, and the difference
    /// is the question: a name that is not there is genuinely not readable,
    /// while it has no size for any answer to be about.
    fn nvs_core_io_is_readable(ctx, args: [2]) {
        let path = Path::new(text(&args[1], "isReadable", "path")?);
        let allowed = ctx.with_own_file(own_word(args), |ctx| {
            nvs_runtime::capability::readable(ctx, path, "Core\\IO::isReadable")
        })?;
        Ok(Value::bool(allowed))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::isWritable(string $path): bool` — replacing `is_writable`.
    ///
    /// [`nvs_core_io_is_readable`]'s doc is the home of what this pair is for,
    /// and the door [`nvs_runtime::capability::writable`] owns why the
    /// capability is `fs.write`.
    ///
    /// **A name that is not there is not writable, even where creating it
    /// would succeed.** The question is about the path as it is, not about
    /// what `write` would do with it. A program asking "can I create this
    /// file" is asking about the *directory*, and that is the path to hand
    /// over.
    fn nvs_core_io_is_writable(ctx, args: [1]) {
        let path = Path::new(text(&args[0], "isWritable", "path")?);
        let allowed =
            nvs_runtime::capability::writable(ctx, path, "Core\\IO::isWritable")?;
        Ok(Value::bool(allowed))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::size(string $path): uint` — replacing `filesize`.
    ///
    /// The operating system's number rather than the length of anything the
    /// program is holding: that is the whole reason a member exists for a
    /// question a caller could otherwise answer by reading the file and
    /// measuring the string, and the two differ the moment anything else is
    /// writing.
    fn nvs_core_io_size(ctx, args: [2]) {
        let path = Path::new(text(&args[1], "size", "path")?);
        let stat = ctx.with_own_file(own_word(args), |ctx| {
            nvs_runtime::capability::metadata(ctx, path, "Core\\IO::size")
        })?;
        Ok(Value::uint(stat.len()))
    }
}

/// The modification time in `stat` as a `Core\Time\Instant`, or the `IOError`
/// saying why there is not one.
///
/// One function because [`nvs_core_io_modified_at`] and [`nvs_core_io_metadata`]
/// ask the same thing of the same `stat` and must fail the same way: a
/// platform that does not record a modification time and one that recorded an
/// unnameable one are both `IOError`s here rather than a `null` either caller
/// would have to branch on. [`METADATA`]'s docs own why the second of those
/// fails the whole `stat` rather than only the member that would have read it.
///
/// # Errors
///
/// An `IOError` naming the member and the path, for either failure above.
fn modified_at(
    stat: &nvs_runtime::capability::Metadata,
    path: &Path,
    member: &str,
) -> Result<Value, Fault> {
    let at = stat
        .modified()
        .map_err(|err| nvs_runtime::capability::io_failure(member, path, &err))?;
    crate::time::instant_at_system_time(at).ok_or_else(|| {
        Fault::thrown_as(
            ThrownClass::Io,
            format!(
                "{member} failed on {}: its modification time is outside the range a \
                 `Core\\Time\\Instant` can name",
                path.display()
            ),
        )
    })
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::modifiedAt(string $path): Core\Time\Instant` — replacing
    /// `filemtime`.
    ///
    /// An `Instant` and not an epoch `int`, which is `rule:core-api/shape-rules` R12: `filemtime`
    /// hands back a number whose unit the caller has to remember, and every
    /// comparison against one is a chance to remember it wrong. What the type
    /// buys is that the answer can only be compared with another point on the
    /// timeline and can only be rendered through a zone the program names.
    fn nvs_core_io_modified_at(ctx, args: [2]) {
        let path = Path::new(text(&args[1], "modifiedAt", "path")?);
        let stat = ctx.with_own_file(own_word(args), |ctx| {
            nvs_runtime::capability::metadata(ctx, path, "Core\\IO::modifiedAt")
        })?;
        modified_at(&stat, path, "Core\\IO::modifiedAt")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::metadata(string $path): Core\IO\Metadata` — replacing `stat`,
    /// `lstat` and the whole `file*` family of one-question members.
    ///
    /// **One syscall, four answers.** That is the only reason this member
    /// exists beside `size`, `modifiedAt`, `isFile` and `isDirectory`: a program
    /// asking two of those questions about one path pays for two `stat`s, and
    /// the two can disagree because anything else may have written between
    /// them. [`METADATA`]'s own docs own why that is not the two-spellings
    /// `rule:core-api/shape-rules` R17 forbids.
    ///
    /// The result is a **snapshot** and never a live view — the door hands
    /// back a whole `std::fs::Metadata` for exactly this, and its doc comment
    /// is the home of why a second door per field would have been a second
    /// syscall for the same permission.
    fn nvs_core_io_metadata(ctx, args: [2]) {
        let path = Path::new(text(&args[1], "metadata", "path")?);
        let stat = ctx.with_own_file(own_word(args), |ctx| {
            nvs_runtime::capability::metadata(ctx, path, "Core\\IO::metadata")
        })?;
        let modified = modified_at(&stat, path, "Core\\IO::metadata")?;
        Ok(crate::instance::build(
            &METADATA,
            [
                Value::uint(stat.len()),
                modified,
                Value::bool(stat.is_file()),
                Value::bool(stat.is_dir()),
            ],
        ))
    }
}

/// Slot `index` of the `Core\IO\Metadata` receiver in argument slot 0,
/// retained for the caller.
///
/// Every member of that class is this and nothing else, which is
/// [`METADATA`]'s decision written out: the questions were all answered by the
/// one `stat` that built the value, so a member here computes nothing and can
/// fail at nothing.
///
/// # Errors
///
/// The [`crate::instance::receiver`] fault a wrongly-tagged receiver is, which
/// compiled code cannot produce.
fn metadata_slot(args: &[Value], index: usize, member: &str) -> Result<Value, Fault> {
    let object = crate::instance::receiver(args[0], &METADATA, member)?;
    let held = crate::instance::slot(object, index);
    #[expect(
        unsafe_code,
        reason = "the slot is owned by the receiver, which the argument slot holds a \
                  reference to for the length of the call, so the copy handed back to \
                  Novis code needs a reference of its own"
    )]
    let held = unsafe { OwnedValue::retained(held) }.into_raw();
    Ok(held)
}

nvs_runtime::nvs_helper! {
    /// `$m->size(): uint` — the byte count the `stat` behind this value read.
    fn nvs_core_io_metadata_size(_ctx, args: [1]) {
        metadata_slot(args, METADATA_SIZE_SLOT, "size")
    }
}

nvs_runtime::nvs_helper! {
    /// `$m->modifiedAt(): Core\Time\Instant` — the modification time the
    /// `stat` behind this value read, built when it was.
    fn nvs_core_io_metadata_modified_at(_ctx, args: [1]) {
        metadata_slot(args, METADATA_MODIFIED_AT_SLOT, "modifiedAt")
    }
}

nvs_runtime::nvs_helper! {
    /// `$m->isFile(): bool` — whether the path was a regular file.
    fn nvs_core_io_metadata_is_file(_ctx, args: [1]) {
        metadata_slot(args, METADATA_IS_FILE_SLOT, "isFile")
    }
}

nvs_runtime::nvs_helper! {
    /// `$m->isDirectory(): bool` — whether the path was a directory.
    fn nvs_core_io_metadata_is_directory(_ctx, args: [1]) {
        metadata_slot(args, METADATA_IS_DIR_SLOT, "isDirectory")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::isFile(string $path): bool` — replacing `is_file`.
    ///
    /// One `stat` and one question of it. The pair `isFile`/`isDirectory` partitions
    /// what [`nvs_core_io_exists`] answers `true` for — and does not cover it,
    /// because a socket, a device node and a named pipe are all names that
    /// exist and are neither. That is why this is not spelled as the negation
    /// of `isDirectory` anywhere: two members that each answer `false` for the same
    /// path is the honest shape, and one derived from the other would have to
    /// invent an answer for the third kind.
    ///
    /// Absence answers `false` rather than throwing, which is the door's
    /// choice and not this body's: `metadata_if_present` is the door precisely
    /// so that a missing name and an ungranted one stay distinguishable, the
    /// second still throwing.
    fn nvs_core_io_is_file(ctx, args: [2]) {
        let path = Path::new(text(&args[1], "isFile", "path")?);
        let found = ctx.with_own_file(own_word(args), |ctx| {
            nvs_runtime::capability::metadata_if_present(ctx, path, "Core\\IO::isFile")
        })?;
        Ok(Value::bool(found.is_some_and(|stat| stat.is_file())))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::isDirectory(string $path): bool` — replacing `is_dir`.
    ///
    /// The other half of [`nvs_core_io_is_file`]'s partition, over the same
    /// door and the same `stat`; that member's doc comment owns why the two are
    /// written separately rather than one as the negation of the other.
    ///
    /// Symbolic links are followed, because `std::fs::metadata` follows them
    /// and this class has no member that does not: a program asking whether it
    /// may `list` a name wants the answer about what the name leads to, and the
    /// one member that cares where a link points is `within`, whose whole job
    /// is that it resolves first.
    fn nvs_core_io_is_directory(ctx, args: [1]) {
        let path = Path::new(text(&args[0], "isDirectory", "path")?);
        let found = nvs_runtime::capability::metadata_if_present(ctx, path, "Core\\IO::isDirectory")?;
        Ok(Value::bool(found.is_some_and(|stat| stat.is_dir())))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::list(string $path): array<string>` — replacing `scandir`,
    /// `glob` and the `opendir`/`readdir`/`closedir` sequence.
    ///
    /// **`.` and `..` are not entries.** Every `scandir` caller in every PHP
    /// codebase filters those two out, and a member that hands them over is
    /// handing over the one thing nobody wanted: `std::fs::read_dir` omits
    /// them already, so what this body does is decline to add them back.
    ///
    /// **A bare name per entry, not a path.** Joining it onto `$path` is the
    /// caller's step, and it is the caller's step on purpose — the join is
    /// where an entry name that arrived from outside becomes a path this
    /// program is about to open, and `within` is the member for that. A
    /// listing that answered whole paths would read as though the composition
    /// had already been checked.
    ///
    /// **The names are sorted by their bytes, and an entry the program may
    /// not read is left out.** Both are the door's, so `walk` and every other
    /// listing get them too:
    /// `rule:core-classes/io-a-listing-shows-what-the-program-may-read`.
    fn nvs_core_io_list(ctx, args: [1]) {
        const MEMBER: &str = "Core\\IO::list";

        let path = Path::new(text(&args[0], "list", "path")?);
        let entries = nvs_runtime::capability::read_dir(ctx, path, MEMBER)?;
        let mut names = NvsArray::new();
        for entry in entries {
            // Lossy only where a name is not UTF-8, which a Novis `string`
            // cannot hold at all (`rule:types/bytes`) — the same reading as
            // [`nvs_core_io_create_temporary_directory`]'s.
            names.append(Value::text(&entry.name.to_string_lossy()));
        }
        Ok(Value::array(names))
    }
}

/// The member every refusal of the walk names.
const WALK_MEMBER: &str = "Core\\IO::walk";

/// One folder on the walk's current path: where it is, the path of it
/// relative to the start folder, and the names of it not given yet.
#[derive(Debug)]
struct Frame {
    /// The folder, the start folder as the program wrote it joined to the
    /// names below it.
    folder: PathBuf,
    /// The folder's path relative to the start folder, empty for the start
    /// folder itself.
    prefix: String,
    /// The sorted, filtered listing, from the next name on.
    names: std::vec::IntoIter<nvs_runtime::capability::Entry>,
}

/// The state of one `Core\IO::walk`, filed on the request under the key in
/// [`WALK`]'s first slot.
///
/// **What it spends:** one [`Frame`] per folder on the current path, each the
/// rest of that folder's listing. The door asked the request's memory limit
/// for each listing as it read it.
#[derive(Debug)]
struct Walker {
    /// The folders on the current path, the start folder first.
    frames: Vec<Frame>,
    /// The folder the last step gave, with its relative path, read at the next
    /// step. It waits so that a `break` after a folder's entry reads nothing.
    descend: Option<(PathBuf, String)>,
    /// `skip`'s patterns, parsed at the call. An entry whose relative path
    /// matches one is never given, and a matching folder is never read.
    skip: Vec<crate::path::pattern::Pattern>,
}

impl nvs_runtime::HeldReader for Walker {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// The [`Walker`] `key` names on `ctx`.
///
/// # Errors
///
/// A [`Fault::fatal`] where nothing of this type is filed under `key`, which
/// only a bug in this module can cause: the key is written by
/// [`nvs_core_io_walk`] and cleared, never reused, at the walk's end.
fn walker(ctx: &mut nvs_runtime::Ctx, key: u64) -> Result<&mut Walker, Fault> {
    ctx.open_reader_mut(key)
        .and_then(|held| held.as_any_mut().downcast_mut::<Walker>())
        .ok_or_else(|| Fault::fatal(format!("{WALK_NAME} has no walk filed under key {key}")))
}

/// The next entry of the walk `key` names, as its relative path and kind, or
/// `None` at the end of the tree.
///
/// A folder the previous step gave is read first, through the door, so a
/// folder is read at the step after the one that gave it, and a `break`
/// between the two reads nothing.
///
/// One step may pass over a whole folder whose entries `skip` leaves out, so
/// it reads the request's deadline once per pattern compared.
///
/// # Errors
///
/// The door's, for a folder the walk reaches and cannot read: an `IOError`,
/// or the memory `FATAL` when its listing does not fit the request's limit.
/// The deadline's `FATAL`.
fn walk_step(
    ctx: &mut nvs_runtime::Ctx,
    key: u64,
) -> Result<Option<(String, nvs_runtime::capability::Kind)>, Fault> {
    if let Some((folder, prefix)) = walker(ctx, key)?.descend.take() {
        let names = nvs_runtime::capability::read_dir(ctx, &folder, WALK_MEMBER)?;
        walker(ctx, key)?.frames.push(Frame {
            folder,
            prefix,
            names: names.into_iter(),
        });
    }
    let mut deadline = nvs_runtime::DeadlineBatch::new(ctx);
    let walk = walker(ctx, key)?;
    while let Some(frame) = walk.frames.last_mut() {
        let Some(entry) = frame.names.next() else {
            walk.frames.pop();
            continue;
        };
        // Lossy only where a name is not UTF-8, exactly as `list` is.
        let name = entry.name.to_string_lossy();
        let relative = if frame.prefix.is_empty() {
            name.into_owned()
        } else {
            format!("{}{}{name}", frame.prefix, std::path::MAIN_SEPARATOR)
        };
        // `Core\Path::matches` splits on both separators, so the native one
        // the relative path is written with needs no rewrite.
        let skipped = walk
            .skip
            .iter()
            .any(|pattern| pattern.matches(&relative, &mut deadline) || deadline.poll());
        if deadline.poll() {
            break;
        }
        if skipped {
            continue;
        }
        // A link is an entry and not a descent: its kind is read without
        // following it.
        if entry.kind == nvs_runtime::capability::Kind::Dir {
            walk.descend = Some((frame.folder.join(&entry.name), relative.clone()));
        }
        return Ok(Some((relative, entry.kind)));
    }
    deadline.finish(ctx, WALK_MEMBER)?;
    Ok(None)
}

/// `walk`'s `skip` option, each pattern parsed once.
///
/// # Errors
///
/// A thrown `RuntimeError` for a pattern that does not parse, with the message
/// `Core\Path::matches` gives it. A [`Fault::fatal`] for a value that is not an
/// `array<string>`, which the row's type rules out.
fn skip_patterns(value: &Value) -> Result<Vec<crate::path::pattern::Pattern>, Fault> {
    let array = value.array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "{WALK_MEMBER} expected {:?} for `skip`, got tag {}",
            Tag::Array,
            value.tag_byte()
        ))
    })?;
    // Each pattern asks for its own parts, and the list is asked for here.
    let count = crate::arr::borrowed(array).count();
    let list = count.saturating_mul(size_of::<crate::path::pattern::Pattern>());
    nvs_runtime::affordable(Some(list), WALK_MEMBER)?;
    let mut patterns = Vec::with_capacity(count);
    for element in crate::str::Elements::of(array) {
        let pattern = text(&element, "walk", "a skip pattern")?;
        patterns.push(
            crate::path::pattern::Pattern::parse(pattern)
                .map_err(|err| Fault::thrown(format!("{WALK_MEMBER}(): {err}")))?,
        );
    }
    Ok(patterns)
}

/// The key in a [`WALK`]'s first slot, `0` once the walk has ended.
///
/// # Errors
///
/// A [`Fault::fatal`] for a receiver that is not a walk, which compiled code
/// cannot produce.
fn walk_key(receiver: *mut nvs_runtime::ObjHeader, member: &str) -> Result<u64, Fault> {
    crate::instance::slot(receiver, WALK_WALKER_AT)
        .as_uint()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{WALK_NAME}::{member} expected {:?} in its `{}` slot",
                Tag::Uint,
                WALK.slots[WALK_WALKER_AT]
            ))
        })
}

/// One `advance()` of the walk `value`: the next [`ENTRY`] into the third
/// slot and `true`, or `false` at the end, where the walk's state is dropped.
///
/// # Errors
///
/// [`walk_step`]'s. A failure ends the walk as the end does, so a later loop
/// over the same value gives nothing.
fn walk_advance(ctx: &mut nvs_runtime::Ctx, value: Value) -> Result<Value, Fault> {
    let member = nvs_runtime::sequence::ADVANCE;
    let receiver = crate::instance::receiver(value, &WALK, member)?;
    let key = walk_key(receiver, member)?;
    if key == 0 {
        return Ok(Value::bool(false));
    }
    match walk_step(ctx, key) {
        Ok(Some((relative, kind))) => {
            let root = crate::instance::slot(receiver, WALK_ROOT_AT);
            #[expect(
                unsafe_code,
                reason = "the walk's slot keeps its reference to the start folder, so the \
                          entry that shares it needs one of its own"
            )]
            let root = unsafe { OwnedValue::retained(root) }.into_raw();
            let entry = crate::instance::build(
                &ENTRY,
                [root, Value::text(&relative), Value::int(kind_code(kind))],
            );
            // `set_slot` releases the entry the previous step gave, unless the
            // loop body still has it.
            crate::instance::set_slot(receiver, WALK_ENTRY_AT, entry);
            Ok(Value::bool(true))
        }
        ended => {
            drop(ctx.take_open_reader(key));
            crate::instance::set_slot(receiver, WALK_WALKER_AT, Value::uint(0));
            crate::instance::set_slot(receiver, WALK_ENTRY_AT, Value::null());
            ended.map(|_| Value::bool(false))
        }
    }
}

/// The object's `free` hook (`crate::instance`'s `FREES_STATE`): drops the
/// state of a walk the program let go of before its end, after a `break` or
/// a throw. The key is `0` once the walk has ended, and then nothing is filed.
pub(crate) fn free_walk(ctx: &mut nvs_runtime::Ctx, object: Value) {
    let Some(receiver) = object.obj_ptr() else {
        return;
    };
    if let Some(key) = crate::instance::slot(receiver, WALK_WALKER_AT).as_uint()
        && key != 0
    {
        drop(ctx.take_open_reader(key));
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::walk(string $path, { skip?: array<string> }): Core\IO\Walk` — replacing
    /// `RecursiveDirectoryIterator`, `RecursiveIteratorIterator` and the
    /// recursive half of `glob`.
    ///
    /// [`nvs_core_io_list`]'s door over the start folder, read here so that a
    /// missing, denied or non-folder start throws at the call. Every folder
    /// under it is read by the `advance()` that reaches it ([`walk_step`]).
    /// [`WALK`]'s own docs own the decisions that are this member's alone,
    /// and `rule:core-classes/io-walk-reads-while-the-loop-runs` is their home.
    ///
    /// Each folder's names come sorted by their bytes, and an entry the
    /// program may not read is left out, so a folder it may not read is
    /// never opened (`rule:core-classes/io-a-listing-shows-what-the-program-may-read`).
    ///
    /// Each `skip` pattern is parsed here, before the door, so a bad one throws
    /// at the call as `Core\Path::matches` throws for it.
    ///
    /// The path is a stack of frames and not recursion, so a tree deep enough
    /// to exhaust the native stack is a slow walk rather than a crash.
    fn nvs_core_io_walk(ctx, args: [2]) {
        let written = text(&args[0], "walk", "path")?;
        let skip = skip_patterns(&args[1])?;
        // The door refuses a path that is too long, so the copies are made after it.
        let root = Path::new(written);
        let names = nvs_runtime::capability::read_dir(ctx, root, WALK_MEMBER)?;
        let key = ctx.hold_open_reader(Box::new(Walker {
            frames: vec![Frame {
                folder: root.to_path_buf(),
                prefix: String::new(),
                names: names.into_iter(),
            }],
            descend: None,
            skip,
        }));
        Ok(crate::instance::build(
            &WALK,
            [Value::uint(key), Value::text(written), Value::null()],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterable<Core\IO\Entry>::iterate(): Iterator<Core\IO\Entry>` — the
    /// walk itself, because the next folder has not been read when the walk is
    /// named.
    ///
    /// Not a registered member: it is reached by name through this class's
    /// method table, so its receiver is **transferred** rather than borrowed,
    /// and handing that reference straight back out is what makes a second
    /// loop go on where the first stopped.
    unsafe fn nvs_core_io_walk_iterate(_ctx, args: [1]) {
        crate::instance::receiver(args[0], &WALK, nvs_runtime::sequence::ITERATE)?;
        Ok(args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<Core\IO\Entry>::advance(): bool` — gives the next entry,
    /// reading the folder the previous step gave first, and answers `false`
    /// at the end of the tree.
    unsafe fn nvs_core_io_walk_advance(ctx, args: [1]), releases receiver {
        walk_advance(ctx, args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<Core\IO\Entry>::current(): Core\IO\Entry` — the entry the
    /// last `advance()` gave, with a reference of its own.
    unsafe fn nvs_core_io_walk_current(_ctx, args: [1]), releases receiver {
        crate::instance::current_element(args[0], &WALK, WALK_ENTRY_AT, Tag::Null)
    }
}

/// One of an [`ENTRY`]'s slots, as the receiver keeps it, with no reference
/// of its own: it is read while the receiver is live and never handed out.
///
/// # Errors
///
/// A [`Fault::fatal`] for a receiver that is not an entry, which compiled
/// code cannot produce.
fn entry_slot(args: &[Value], index: usize, member: &str) -> Result<Value, Fault> {
    let object = crate::instance::receiver(args[0], &ENTRY, member)?;
    Ok(crate::instance::slot(object, index))
}

/// The text of one of an [`ENTRY`]'s `string` slots, `index`, handed to
/// `read` while the receiver keeps it, so nothing is copied.
///
/// # Errors
///
/// [`entry_slot`]'s, and a [`Fault::fatal`] for a slot that is not a
/// `string`, which only this module writes.
fn entry_text<R>(
    args: &[Value],
    index: usize,
    member: &str,
    read: impl FnOnce(&str) -> R,
) -> Result<R, Fault> {
    let held = entry_slot(args, index, member)?;
    held.as_text().map(read).ok_or_else(|| {
        Fault::fatal(format!(
            "{ENTRY_NAME}::{member} expected {:?} in its `{}` slot",
            Tag::Str,
            ENTRY.slots[index]
        ))
    })
}

/// Whether an [`ENTRY`]'s kind is `kind`.
///
/// # Errors
///
/// [`entry_slot`]'s.
fn entry_is(args: &[Value], kind: i64, member: &str) -> Result<Value, Fault> {
    let held = entry_slot(args, ENTRY_KIND_AT, member)?;
    Ok(Value::bool(held.as_int() == Some(kind)))
}

nvs_runtime::nvs_helper! {
    /// `$entry->path(): string` — the start folder joined to the relative
    /// path, by `Core\Path::join`'s rules.
    fn nvs_core_io_entry_path(_ctx, args: [1]) {
        entry_text(args, ENTRY_ROOT_AT, "path", |root| {
            entry_text(args, ENTRY_RELATIVE_AT, "path", |relative| {
                Value::text(&crate::path::joined::join(root, relative))
            })
        })?
    }
}

nvs_runtime::nvs_helper! {
    /// `$entry->relativePath(): string` — the path relative to the start
    /// folder, as the walk built it.
    fn nvs_core_io_entry_relative_path(_ctx, args: [1]) {
        crate::instance::read_slot(args, &ENTRY, ENTRY_RELATIVE_AT, "relativePath")
    }
}

nvs_runtime::nvs_helper! {
    /// `$entry->name(): string` — the last part of the relative path.
    fn nvs_core_io_entry_name(_ctx, args: [1]) {
        entry_text(args, ENTRY_RELATIVE_AT, "name", |relative| {
            Value::text(
                relative
                    .rsplit(std::path::MAIN_SEPARATOR)
                    .next()
                    .unwrap_or(relative),
            )
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `$entry->isFile(): bool` — whether the listing read a regular file.
    fn nvs_core_io_entry_is_file(_ctx, args: [1]) {
        entry_is(args, KIND_FILE, "isFile")
    }
}

nvs_runtime::nvs_helper! {
    /// `$entry->isDirectory(): bool` — whether the listing read a folder.
    fn nvs_core_io_entry_is_directory(_ctx, args: [1]) {
        entry_is(args, KIND_DIR, "isDirectory")
    }
}

nvs_runtime::nvs_helper! {
    /// `$entry->isLink(): bool` — whether the listing read a symbolic link, or
    /// a junction on Windows.
    fn nvs_core_io_entry_is_link(_ctx, args: [1]) {
        entry_is(args, KIND_LINK, "isLink")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::canonicalize(string $path): string` — replacing `realpath`.
    ///
    /// **It resolves and it does not prove.** `within` is the launderer and
    /// this is not, which is why the row's parameter is a sink and its answer
    /// is an ordinary `string` rather than `rule:security/launderers-are-sink-named`'s plain one. Reaching
    /// for this member when the question was containment is the mistake that
    /// rule exists to prevent, and the two rows sit next to each other in the
    /// registry so that the difference is read rather than remembered.
    ///
    /// The door is [`nvs_runtime::capability::resolve_existing`] rather than
    /// the `capability::canonicalize` [`nvs_core_io_within`] uses, and the two
    /// differ in exactly one thing: this one refuses a path that is not there,
    /// where that one answers by pinning the deepest existing ancestor. The
    /// *walk* is the same walk on purpose — this class would otherwise have two
    /// resolving members answering two different spellings of one file, which
    /// is the wrong answer for the one use this member has that
    /// `Core\Path::normalize` cannot serve: comparing two resolutions for
    /// equality. The door's own doc comment is the home of that reasoning.
    fn nvs_core_io_canonicalize(ctx, args: [1]) -> Value, owns nvs_runtime::NvsStr {
        let path = Path::new(text(&args[0], "canonicalize", "path")?);
        let resolved =
            nvs_runtime::capability::resolve_existing(ctx, path, "Core\\IO::canonicalize")?;
        Ok(Value::text(&resolved.to_string_lossy()))
    } apply(result, _subject) {
        result
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::remove(string $path): void` — replacing `unlink`.
    ///
    /// A file only. `removeDirectory` is the other half, and the split is the
    /// operating system's own rather than this class's invention: the two are
    /// different syscalls with different failure modes, and one member covering
    /// both would have to guess which the caller meant for a name that is not
    /// there at all.
    fn nvs_core_io_remove(ctx, args: [1]) {
        let path = Path::new(text(&args[0], "remove", "path")?);
        nvs_runtime::capability::remove_file(ctx, path, "Core\\IO::remove")?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::removeDirectory(string $path): void` — replacing `rmdir`.
    ///
    /// Empty directories only; the door's own doc comment carries why there is
    /// no recursive form, which is a security decision and not an omission.
    fn nvs_core_io_remove_directory(ctx, args: [1]) {
        let path = Path::new(text(&args[0], "removeDirectory", "path")?);
        nvs_runtime::capability::remove_dir(ctx, path, "Core\\IO::removeDirectory")?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::createTemporaryDirectory(): string` — replacing `sys_get_temp_dir`,
    /// `tempnam` and `tmpfile`, none of which survives on its own.
    ///
    /// One member instead of three, because the two PHP splits into are the
    /// bug: `sys_get_temp_dir` hands back a directory everything else on the
    /// machine is also writing into, and every use of it then races to pick a
    /// name nobody has taken. What a program wants is a place of its own, and
    /// the door creates it rather than proposing it.
    ///
    /// A directory rather than a file, for the same reason: a program that
    /// needs one temporary file needs somewhere to put the second one, and a
    /// directory it owns is removable in one call once both are gone.
    ///
    /// Removable, and removed without being asked:
    /// [`nvs_runtime::capability::temp_dir`] records what it created on the
    /// context and `rule:core-classes/temporary-directory-sweep`'s sweep deletes it when the script ends. So this member has no
    /// counterpart to call, no persist option to pass and nothing for the
    /// program to remember — which is why there is no `temporaryFile` either:
    /// a file that must outlive its script is storage.
    fn nvs_core_io_create_temporary_directory(ctx, _args: [0]) {
        let made = nvs_runtime::capability::temp_dir(ctx, "Core\\IO::createTemporaryDirectory")?;
        // Lossy only where a path is not UTF-8, which a Novis `string` cannot
        // hold at all (`rule:types/bytes`): the alternative is refusing to answer for a
        // temporary root this process did not choose.
        Ok(Value::text(&made.to_string_lossy()))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\IO::within(string $base, tainted string $path): string` — `rule:security/launderers-are-sink-named`
    /// 's path-traversal launderer, and the one member of this class that
    /// removes a qualifier rather than refusing one.
    ///
    /// **It resolves and *then* proves.** That order is the whole member.
    /// `Core\Path::normalize` reads the text alone, and `base/link/a.txt` is
    /// outside the base exactly when `link` points somewhere else, which no text
    /// shows. So containment is decided against what the operating system says
    /// the name resolves to and never against the string that came in. Each `..`
    /// is removed by text before that, so the answer does not tell whether a
    /// folder outside the base exists ([`nvs_config::capability::without_climbs`]).
    ///
    /// `nvs_runtime::capability::canonicalize` is the door, asked once per
    /// path. This body adds one `metadata_if_present` read of the resolved
    /// base through the same door, so a base that is missing or is a file
    /// throws an `IOError` rather than being pinned to an ancestor the way a
    /// missing `$path` is. The rest is one comparison: `Path::starts_with`,
    /// which compares whole components and so does not accept `/base-more`
    /// under `/base` the way a byte-wise prefix test would.
    ///
    /// The refusal names the base and the caller's own argument and never the
    /// path it resolved to. A symlink under the base pointing out of it is
    /// refused, and saying where it pointed would answer with one message the
    /// question the refusal exists to prevent being asked.
    fn nvs_core_io_within(ctx, args: [2]) -> Value, owns nvs_runtime::NvsStr {
        const MEMBER: &str = "Core\\IO::within";

        let given = Path::new(text(&args[0], "within", "base")?);
        let candidate = text(&args[1], "within", "path")?;
        // `$path` is judged by its own text first. Joined to an absolute base on
        // Linux or macOS, `\\host\share` no longer starts the path, and
        // canonicalizing the join would pass it.
        nvs_runtime::capability::alias_refusal(Path::new(candidate), MEMBER)?;
        let base = nvs_runtime::capability::canonicalize(ctx, given, MEMBER)?;
        // The resolution pins a missing name to its deepest existing ancestor,
        // which is right for `$path` and wrong for `$base`: a folder that is
        // not there contains nothing, so it throws rather than answering.
        let folder = nvs_runtime::capability::metadata_if_present(ctx, &base, MEMBER)?;
        if !folder.is_some_and(|stat| stat.is_dir()) {
            return Err(nvs_runtime::capability::io_failure(
                MEMBER,
                given,
                &std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "the base is not an existing directory",
                ),
            ));
        }
        let resolved =
            nvs_runtime::capability::canonicalize(ctx, &base.join(candidate), MEMBER)?;
        if !resolved.starts_with(&base) {
            return Err(Fault::thrown(format!(
                "a path must stay inside the base it is resolved against: {candidate:?} does not \
                 stay inside {} ({MEMBER})",
                base.display()
            )));
        }
        Ok(Value::text(&resolved.to_string_lossy()))
    } apply(result, _subject) {
        result
    }
}

#[cfg(test)]
mod tests {
    use nvs_runtime::{NvsStr, OwnedValue};

    use super::*;

    /// A context granting `fs.write` everywhere and nothing else: `read` is written empty, because
    /// a context with a configuration and no run kind reads every file when the key is not written.
    ///
    /// Everywhere rather than under a root because what these cases assert is
    /// on the far side of the door: `rule:security/capability-check-at-the-door`'s own suite
    /// (`crates/nvs-stdlib/tests/capability.rs`) is where the grant decides
    /// anything, and a root here would only add a way for them to fail for a
    /// reason they are not about.
    fn writing() -> nvs_runtime::Ctx {
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_config(std::sync::Arc::new(nvs_config::Snapshot {
            config: nvs_config::tree::Config {
                capabilities: Some(nvs_config::tree::Capabilities {
                    fs: Some(nvs_config::tree::CapFs {
                        read: Some(nvs_config::tree::Setting::List(Vec::new())),
                        write: Some(nvs_config::tree::Setting::Bool(true)),
                    }),
                    ..nvs_config::tree::Capabilities::default()
                }),
                ..nvs_config::tree::Config::default()
            },
            ..nvs_config::Snapshot::default()
        }));
        ctx
    }

    /// `chunks` as an `array<bytes>` — one of `rule:iteration/foreach-subjects`'s three iterable
    /// shapes, and the one a case can build with no compiler in front of it.
    /// The caller owns what this answers with.
    fn source(chunks: &[&[u8]]) -> Value {
        let mut array = NvsArray::new();
        for chunk in chunks {
            array.append(Value::bytes(NvsStr::new(chunk)));
        }
        Value::array(array)
    }

    /// Releases a value a case built, so the case leaves the counters where it
    /// found them.
    fn discard(src: Value) {
        #[expect(
            unsafe_code,
            reason = "the case owns one reference to `src`: each member it was \
                      passed to only borrowed it, and a reference that member \
                      took of its own is not this one"
        )]
        drop(unsafe { OwnedValue::from_raw(src) });
    }

    /// A path in a scratch directory one case owns, and the guard that
    /// deletes the directory when the case ends.
    fn scratch(name: &str) -> (nvs_repo::Scratch, std::path::PathBuf) {
        let dir = nvs_repo::scratch("io");
        let path = dir.join(name);
        (dir, path)
    }

    // covers: Core\Json::encodeEach
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn write_stream_writes_encode_each_pieces_that_decode_each_reads_back() {
        // Enough items for several 64 KiB pieces, so the file is written from
        // more than one chunk and every seam between two pieces is read back.
        let mut ctx = writing();
        let (_dir, path) = scratch("items.json");
        let expected: Vec<String> = (0..3000)
            .map(|at| format!("item-{at}-{}", "x".repeat(60)))
            .collect();
        let mut items = NvsArray::new();
        for item in &expected {
            items.append(Value::text(item));
        }
        let args = [Value::array(items), Value::bool(false)];
        let pieces = nvs_runtime::call(
            crate::json::nvs_core_json_encode_each::HELPER,
            &mut ctx,
            &args,
        )
        .expect("the walk starts");
        for arg in args {
            discard(arg);
        }
        stream_to_disk(&mut ctx, &path, pieces, u64::MAX, false, WRITE_STREAM)
            .expect("writeStream takes encodeEach's pieces");
        discard(pieces);

        let written = std::fs::read(&path).expect("the file");
        assert!(
            written.len() > 3 * 64 * 1024,
            "the document spans several pieces"
        );
        let chunks: Vec<&[u8]> = written.chunks(4096).collect();
        let args = [
            Value::null(),
            Value::bool(false),
            Value::null(),
            source(&chunks),
            Value::text(""),
            Value::bool(false),
            Value::uint(u64::from(crate::json::DEFAULT_MAX_DEPTH_U32)),
        ];
        let elements = nvs_runtime::call(
            crate::json::nvs_core_json_decode_each::HELPER,
            &mut ctx,
            &args,
        )
        .expect("the read starts");
        for arg in args {
            discard(arg);
        }
        let cursor = nvs_runtime::sequence::start(&mut ctx, elements, "the case").expect("a walk");
        let mut from = 0;
        let mut read = Vec::new();
        while let Some(element) =
            nvs_runtime::sequence::pull(&mut ctx, cursor, &mut from, "the case")
                .expect("valid JSON")
        {
            read.push(
                element
                    .as_text()
                    .expect("every element is a string")
                    .to_owned(),
            );
            discard(element);
        }
        discard(cursor);
        discard(elements);
        assert_eq!(read, expected, "every item comes back, in order");
        let _ = std::fs::remove_file(&path);
    }

    // covers: Core\IO::writeStream
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn write_stream_defaults_to_no_overwrite() {
        // `rule:core-classes/io-write-stream`'s first rule, in both places it has to hold. The row's
        // default alone would pass over a body that never read the option, and
        // the behaviour alone would pass over a row whose default was `true` —
        // it is the pair that says a caller who writes nothing is safe.
        let overwrite = WRITE_STREAM_OPTIONS
            .iter()
            .find(|option| option.name == "overwrite")
            .expect("`overwrite` is a row");
        assert!(
            matches!(overwrite.default, Const::Bool(false)),
            "a caller who says nothing must not replace what is there"
        );

        let mut ctx = writing();
        let (_dir, path) = scratch("existing.bin");
        std::fs::write(&path, b"already here").expect("the file the write must not replace");
        let src = source(&[b"one", b"two"]);

        let refused = stream_to_disk(&mut ctx, &path, src, u64::MAX, false, WRITE_STREAM)
            .expect_err("the default refuses a destination that already exists");
        let Fault::Thrown(_, message) = refused else {
            panic!("a destination that is already there is catchable, not a fatal");
        };
        assert!(
            message.contains("writeStream"),
            "the refusal names the member that raised it: {message}"
        );
        assert_eq!(
            std::fs::read(&path).expect("the file"),
            b"already here",
            "and the refusal happened before anything was written"
        );

        // The same call with the rule turned off, which is what makes the
        // refusal above a *default* rather than the only thing this member does.
        stream_to_disk(&mut ctx, &path, src, u64::MAX, true, WRITE_STREAM)
            .expect("`overwrite: true` replaces what is there");
        assert_eq!(
            std::fs::read(&path).expect("the file"),
            b"onetwo",
            "the chunks arrive in order and are the whole content"
        );

        discard(src);
        let _ = std::fs::remove_file(&path);
    }

    // covers: Core\IO::writeStream
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn a_write_stream_that_fails_midway_removes_the_partial_file() {
        // `rule:core-classes/io-write-stream`'s second rule. `max` is the failure the case reaches
        // for because it is the one this member can be made to raise part-way
        // through on any host and without a source that throws: two chunks
        // land, the third passes the ceiling, and the claim is that the two
        // that landed are gone.
        let mut ctx = writing();
        let (_dir, path) = scratch("partial.bin");
        let src = source(&[b"aaaa", b"bbbb", b"cccc"]);

        let refused = stream_to_disk(&mut ctx, &path, src, 10, false, WRITE_STREAM)
            .expect_err("twelve bytes do not fit under a ceiling of ten");
        let Fault::Thrown(_, message) = refused else {
            panic!("passing `max` is the program's own limit and so is catchable");
        };
        assert!(
            message.contains("max"),
            "the throw names the ceiling it passed: {message}"
        );
        assert!(
            !path.exists(),
            "a write that stopped part-way leaves nothing behind: {}",
            path.display()
        );

        // And the removal is the failure path and not something the member
        // does every time: the same stream under a ceiling that fits is on
        // disk afterwards, whole.
        stream_to_disk(&mut ctx, &path, src, 12, false, WRITE_STREAM)
            .expect("twelve bytes fit under twelve");
        assert_eq!(
            std::fs::read(&path).expect("the file"),
            b"aaaabbbbcccc",
            "the bound is asserted on both sides, and the accepted side is complete"
        );

        discard(src);
        let _ = std::fs::remove_file(&path);
    }

    /// A context granting `fs.read` everywhere and writing `write` empty, under one
    /// `[limits] max_output`, written as the
    /// TOML an operator writes rather than as the tree it parses into — the ceiling is what
    /// these cases are about, so the spelling that arms it is worth going through.
    ///
    /// Everywhere rather than under a root for [`writing`]'s reason, unchanged.
    fn reading(ceiling: &str) -> nvs_runtime::Ctx {
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_config(crate::tests::granting(&format!(
            "[capabilities.fs]\nread = true\nwrite = []\n\n[limits]\nmax_output = \"{ceiling}\"\n"
        )));
        ctx
    }

    /// `Core\IO::read(path)` driven as a program drives it, answering how many bytes came back
    /// or the message the refusal left in `ctx`.
    fn read_under(ctx: &mut nvs_runtime::Ctx, path: &std::path::Path) -> Result<usize, String> {
        let written = path
            .to_str()
            .expect("a scratch path this suite spelled itself");
        let owned = [
            OwnedValue::int(0),
            OwnedValue::text(written),
            OwnedValue::int(0),
        ];
        let args = owned.each_ref().map(OwnedValue::get);
        let answered = nvs_runtime::call(nvs_core_io_read::HELPER, ctx, &args);
        let refusal = ctx.take_pending().map(std::borrow::Cow::into_owned);
        drop(owned);
        match answered {
            Ok(value) => {
                #[expect(unsafe_code, reason = "the member handed back a reference of its own")]
                let value = unsafe { OwnedValue::from_raw(value) };
                let read = value
                    .get()
                    .as_text()
                    .expect("`read` answers a string")
                    .len();
                drop(value);
                Ok(read)
            }
            Err(_) => Err(refusal.expect("a non-zero status leaves its message in the context")),
        }
    }

    /// A file that is not UTF-8 is refused by every reader that answers a
    /// `string`, because a `string` is well-formed UTF-8 by `NvsStr`'s own
    /// invariant. `read` throws at the call, and `lines` throws inside the loop
    /// at the line with the bad byte, naming its offset. The same file with its
    /// one bad byte removed reads, so the refusal is about the octets and not
    /// the file.
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_read_and_lines_refuse_a_file_that_is_not_utf8() {
        let (_dir, path) = scratch("not-utf8.txt");
        std::fs::write(&path, b"ok\n\xff\n").expect("a file with one byte that is not text");
        let mut ctx = reading("1MiB");
        let refused = read_under(&mut ctx, &path).expect_err("`read` of a file that is not text");
        assert!(refused.contains("not valid UTF-8"), "{refused}");

        // `lines` opens the file at the call and throws inside the loop, at the line with the
        // bad byte, which starts at byte 3.
        let refused = lined(&mut ctx, &path).expect_err("`lines` of a file that is not text");
        assert!(refused.contains("not valid UTF-8 from byte 3"), "{refused}");

        std::fs::write(&path, b"ok\n\n").expect("the same file without the byte");
        assert_eq!(read_under(&mut ctx, &path), Ok(4));
        let _ = std::fs::remove_file(&path);
    }

    /// `rule:core-classes/process-run`'s reuse of `[limits] max_output`, read at *this* class's
    /// buffer — all three halves of what "the same directive and the same signature" is.
    ///
    /// The directive first: one key arms both the response ceiling and the per-call one, so an
    /// operator who raises what a read may hold cannot be raising a second number they never
    /// wrote. Then the bound on both sides over one file, since a member that refused everything
    /// passes the refusing half alone. Then the signature: both members refuse out of
    /// `Ctx::intake_breach`, so their two messages differ in the member they name and in nothing
    /// else, and a member that grew a message of its own fails here while still refusing.
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_read_is_bounded_by_the_same_directive_and_the_same_signature() {
        let (_dir, path) = scratch("bounded-by-max-output.txt");
        std::fs::write(&path, vec![b'x'; 4096]).expect("the file the ceilings are chosen around");

        let mut tight = reading("64");
        assert_eq!(
            tight.intake_limit(),
            tight.output_limit(),
            "the per-call ceiling and the response ceiling came off different keys, so an \
             operator now has two numbers to keep in step"
        );
        assert_eq!(
            tight.intake_limit(),
            64,
            "`[limits] max_output` never arrived"
        );

        let refused = read_under(&mut tight, &path).expect_err("4096 bytes do not fit under 64");
        assert!(
            refused.contains("max_output") && refused.contains(r"Core\IO::read"),
            "the refusal names neither the directive an operator would raise nor the member that \
             hit it: {refused}"
        );

        let mut roomy = reading("8M");
        assert_eq!(
            read_under(&mut roomy, &path).expect("4096 bytes fit under 8M"),
            4096,
            "the accepted side is the whole file, so the ceiling truncates nothing on its way \
             past"
        );

        let (Some(Fault::Thrown(here, mine)), Some(Fault::Thrown(there, theirs))) = (
            tight.intake_breach(r"Core\IO::read", 4096),
            tight.intake_breach(r"Core\Process::run", 4096),
        ) else {
            panic!(
                "a read past the ceiling is catchable, not a fatal — it is a refusal to hold \
                    a buffer and not a limit the request exceeded"
            );
        };
        assert_eq!(
            here, there,
            "the two members refuse as two different classes"
        );
        assert_eq!(
            mine.replace(r"Core\IO::read", "<member>"),
            theirs.replace(r"Core\Process::run", "<member>"),
            "a file too large to hold and a child too chatty to capture read differently to a \
             program, though one pair of methods answers both"
        );

        let _ = std::fs::remove_file(&path);
    }

    /// `member(args)` driven as a program drives it, answering what it returned or the message
    /// the refusal left in `ctx`. The caller releases a returned reference it keeps.
    fn call_with(
        member: nvs_runtime::Helper,
        ctx: &mut nvs_runtime::Ctx,
        texts: &[&str],
    ) -> Result<Value, String> {
        call_after(member, ctx, &[], texts)
    }

    /// [`call_with`] for a member on [`crate::registry::OWN_FILE_READS`], whose argument 0 is
    /// the own-file word. It passes `0`, the word of a path the compiler did not approve.
    fn call_read(
        member: nvs_runtime::Helper,
        ctx: &mut nvs_runtime::Ctx,
        texts: &[&str],
    ) -> Result<Value, String> {
        call_after(member, ctx, &[Value::int(0)], texts)
    }

    /// [`call_with`] for a member on [`crate::registry::RECORDED_SITE_MEMBERS`], whose last
    /// argument is the call-site word. It passes `0`, the word that names no site.
    fn call_sited(
        member: nvs_runtime::Helper,
        ctx: &mut nvs_runtime::Ctx,
        texts: &[&str],
    ) -> Result<Value, String> {
        call_around(member, ctx, &[], texts, &[Value::int(0)])
    }

    /// [`call_read`] for a member on [`crate::registry::RECORDED_SITE_MEMBERS`]: the own-file
    /// word `0` first, and the site word `0` last.
    fn call_sited_read(
        member: nvs_runtime::Helper,
        ctx: &mut nvs_runtime::Ctx,
        texts: &[&str],
    ) -> Result<Value, String> {
        call_around(member, ctx, &[Value::int(0)], texts, &[Value::int(0)])
    }

    /// [`call_with`], with `leading` ahead of the texts.
    fn call_after(
        member: nvs_runtime::Helper,
        ctx: &mut nvs_runtime::Ctx,
        leading: &[Value],
        texts: &[&str],
    ) -> Result<Value, String> {
        call_around(member, ctx, leading, texts, &[])
    }

    /// [`call_with`], with `leading` ahead of the texts and `trailing` after them.
    fn call_around(
        member: nvs_runtime::Helper,
        ctx: &mut nvs_runtime::Ctx,
        leading: &[Value],
        texts: &[&str],
        trailing: &[Value],
    ) -> Result<Value, String> {
        let mut args: Vec<Value> = leading.to_vec();
        args.extend(texts.iter().map(|text| Value::text(text)));
        args.extend_from_slice(trailing);
        let answered = nvs_runtime::call(member, ctx, &args);
        let refusal = ctx.take_pending().map(std::borrow::Cow::into_owned);
        for argument in args {
            #[expect(
                unsafe_code,
                reason = "the callers give up their reference to each value of the list, and `member` only borrowed them"
            )]
            drop(unsafe { OwnedValue::from_raw(argument) });
        }
        answered.map_err(|_| refusal.expect("a non-zero status leaves its message in the context"))
    }

    /// A scratch path as the `string` a program would pass.
    fn spelled(path: &std::path::Path) -> &str {
        path.to_str()
            .expect("a scratch path this suite spelled itself")
    }

    /// `Core\IO::write` creates a file, and a second write replaces its whole content, so a
    /// shorter text leaves nothing of the longer one behind and an empty text leaves an empty
    /// file. A path under a missing folder and a folder itself throw naming the member, and a
    /// context granting `fs.read` alone throws naming `fs.write` and creates nothing.
    // covers: Core\IO::write
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_write_replaces_the_whole_file_and_a_refusal_creates_nothing() {
        let (_dir, root) = scratch("write");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a folder to work in");
        let file = root.join("note.txt");
        let mut ctx = writing();
        for (content, left) in [
            ("a long first line\n", &b"a long first line\n"[..]),
            ("short\n", b"short\n"),
            ("", b""),
        ] {
            call_sited(
                nvs_core_io_write::HELPER,
                &mut ctx,
                &[spelled(&file), content],
            )
            .expect("`fs.write` is granted everywhere");
            assert_eq!(std::fs::read(&file).expect("the file the write left"), left);
        }

        let orphan = root.join("missing").join("note.txt");
        let failed = call_sited(
            nvs_core_io_write::HELPER,
            &mut ctx,
            &[spelled(&orphan), "x"],
        )
        .expect_err("the folder is not there");
        assert!(failed.contains(r"Core\IO::write"), "{failed}");
        assert!(!orphan.exists(), "a failed write created the file");
        call_sited(nvs_core_io_write::HELPER, &mut ctx, &[spelled(&root), "x"])
            .expect_err("a folder is not a file");
        assert!(root.is_dir(), "a failed write leaves the folder");

        let refused_path = root.join("refused.txt");
        let refused = call_sited(
            nvs_core_io_write::HELPER,
            &mut reading("1MiB"),
            &[spelled(&refused_path), "x"],
        )
        .expect_err("`fs.read` is not `fs.write`");
        assert!(refused.contains("fs.write"), "{refused}");
        assert!(!refused_path.exists(), "a refused write created the file");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// `Core\IO::append` keeps what the file has and adds after it, creating the file the first
    /// time, and an empty append adds nothing. A context that grants `fs.read` and not
    /// `fs.write` is refused before the file is created, and the message names the grant.
    // covers: Core\IO::append
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_append_adds_to_the_end_and_a_refusal_creates_nothing() {
        let (_dir, path) = scratch("append.log");
        let mut ctx = writing();
        for content in ["one\n", "", "two\n"] {
            call_sited(
                nvs_core_io_append::HELPER,
                &mut ctx,
                &[spelled(&path), content],
            )
            .expect("`fs.write` is granted everywhere");
        }
        assert_eq!(
            std::fs::read(&path).expect("the file the first append created"),
            b"one\ntwo\n"
        );

        let (_dir, refused_path) = scratch("append-refused.log");
        let mut reading_only = nvs_runtime::Ctx::buffered();
        reading_only.set_config(crate::tests::granting(
            "[capabilities.fs]\nread = true\nwrite = []\n",
        ));
        let refused = call_sited(
            nvs_core_io_append::HELPER,
            &mut reading_only,
            &[spelled(&refused_path), "x"],
        )
        .expect_err("`fs.read` is not `fs.write`");
        assert!(refused.contains("fs.write"), "{refused}");
        assert!(!refused_path.exists(), "a refused append created the file");

        let _ = std::fs::remove_file(&path);
    }

    /// `Core\IO::copy` duplicates its source and replaces what the destination had. A copy of a
    /// file onto itself throws and leaves it whole, which on Unix is the door's own check: the
    /// standard library's copy truncates the destination first and would empty the file. A
    /// context with `fs.read` and no `fs.write` is refused before the destination is created.
    // covers: Core\IO::copy
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_copy_duplicates_refuses_itself_and_needs_fs_write() {
        let (_dir, from) = scratch("copy-source.txt");
        let (_dir, to) = scratch("copy-destination.txt");
        std::fs::write(&from, b"the content").expect("the source");
        std::fs::write(&to, b"whatever was here before, and longer").expect("a taken destination");
        let mut both = nvs_runtime::Ctx::buffered();
        both.set_config(crate::tests::granting(
            "[capabilities.fs]\nread = true\nwrite = true\n",
        ));
        call_with(
            nvs_core_io_copy::HELPER,
            &mut both,
            &[spelled(&from), spelled(&to)],
        )
        .expect("both grants are there");
        assert_eq!(std::fs::read(&to).expect("the copy"), b"the content");
        assert_eq!(std::fs::read(&from).expect("the source"), b"the content");

        let refused = call_with(
            nvs_core_io_copy::HELPER,
            &mut both,
            &[spelled(&from), spelled(&from)],
        )
        .expect_err("a file copied onto itself");
        assert!(refused.contains(r"Core\IO::copy"), "{refused}");
        assert_eq!(
            std::fs::read(&from).expect("the source after the refusal"),
            b"the content",
            "a copy onto itself changed the file"
        );

        let (_dir, fresh) = scratch("copy-refused.txt");
        let mut reading_only = nvs_runtime::Ctx::buffered();
        reading_only.set_config(crate::tests::granting(
            "[capabilities.fs]\nread = true\nwrite = []\n",
        ));
        let refused = call_with(
            nvs_core_io_copy::HELPER,
            &mut reading_only,
            &[spelled(&from), spelled(&fresh)],
        )
        .expect_err("`fs.read` is not `fs.write`");
        assert!(refused.contains("fs.write"), "{refused}");
        assert!(!fresh.exists(), "a refused copy created the destination");

        let _ = std::fs::remove_file(&from);
        let _ = std::fs::remove_file(&to);
    }

    /// `Core\IO::canonicalize` answers one string for two spellings of one file, and that answer
    /// is a fixed point. A name with nothing at it throws, and a context with no `fs.read`
    /// is refused.
    // covers: Core\IO::canonicalize
    #[test]
    fn core_io_canonicalize_is_a_fixed_point_and_refuses_a_missing_name() {
        let (_dir, file) = scratch("canonical.txt");
        std::fs::write(&file, b"x").expect("the file to resolve");
        let dir = file.parent().expect("a scratch file has a directory");
        std::fs::create_dir_all(dir.join("sub")).expect("a directory to climb out of");
        let other = dir.join("sub").join("..").join("canonical.txt");

        let mut ctx = reading("1MiB");
        let mut resolve = |path: &str| -> Result<String, String> {
            let value = call_with(nvs_core_io_canonicalize::HELPER, &mut ctx, &[path])?;
            #[expect(unsafe_code, reason = "the member handed back a reference of its own")]
            let value = unsafe { OwnedValue::from_raw(value) };
            let text = value
                .get()
                .as_text()
                .expect("`canonicalize` answers a string")
                .to_owned();
            Ok(text)
        };
        let once = resolve(spelled(&file)).expect("the file is there");
        assert_eq!(resolve(spelled(&other)).as_deref(), Ok(once.as_str()));
        assert_eq!(
            resolve(&once).as_deref(),
            Ok(once.as_str()),
            "not a fixed point"
        );
        let missing = resolve(spelled(&dir.join("not-there.txt"))).expect_err("nothing is there");
        assert!(missing.contains(r"Core\IO::canonicalize"), "{missing}");

        let mut writing_only = writing();
        let refused = call_with(
            nvs_core_io_canonicalize::HELPER,
            &mut writing_only,
            &[spelled(&file)],
        )
        .expect_err("`fs.write` is not `fs.read`");
        assert!(refused.contains("fs.read"), "{refused}");

        let _ = std::fs::remove_file(&file);
    }

    /// A file, a directory and a missing name, each asked of `member` under a context granting
    /// `fs.read`, answering the three `bool`s in that order.
    /// The member is on [`crate::registry::OWN_FILE_READS`], so it is called through
    /// [`call_read`].
    fn kinds_of(member: nvs_runtime::Helper, name: &str) -> [bool; 3] {
        kinds_under(member, name, &mut reading("1MiB"), call_read)
    }

    /// [`kinds_of`] under the context the caller built and called through `call`, for a member
    /// whose grant is not `fs.read` or that takes no own-file word.
    fn kinds_under(
        member: nvs_runtime::Helper,
        name: &str,
        ctx: &mut nvs_runtime::Ctx,
        call: fn(nvs_runtime::Helper, &mut nvs_runtime::Ctx, &[&str]) -> Result<Value, String>,
    ) -> [bool; 3] {
        let (_dir, file) = scratch(&format!("{name}.txt"));
        std::fs::write(&file, b"x").expect("a file to ask about");
        let dir = file.with_extension("d");
        std::fs::create_dir_all(&dir).expect("a directory to ask about");
        let missing = file.with_extension("missing");
        let answers = [&file, &dir, &missing].map(|path| {
            call(member, ctx, &[spelled(path)])
                .expect("a granted path answers")
                .as_bool()
                .expect("the member answers a `bool`")
        });
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_dir(&dir);
        answers
    }

    /// `Core\IO::exists` answers `true` for a file and for a directory, and `false` for a name
    /// with nothing at it. A context with no `fs.read` throws, so `false` never means *not
    /// allowed*.
    // covers: Core\IO::exists
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_exists_finds_both_kinds_and_a_refusal_is_not_false() {
        assert_eq!(
            kinds_of(nvs_core_io_exists::HELPER, "exists"),
            [true, true, false]
        );
        let refused = call_read(
            nvs_core_io_exists::HELPER,
            &mut writing(),
            &[spelled(&scratch("x").1)],
        )
        .expect_err("`fs.write` is not `fs.read`");
        assert!(refused.contains("fs.read"), "{refused}");
        assert!(refused.contains(r"Core\IO::exists"), "{refused}");
    }

    /// `Core\IO::isFile` answers `true` for a file alone: a directory and a missing name are both
    /// `false`. A context with no `fs.read` throws.
    // covers: Core\IO::isFile
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_is_file_answers_true_for_a_file_alone_and_a_refusal_throws() {
        assert_eq!(
            kinds_of(nvs_core_io_is_file::HELPER, "is-file"),
            [true, false, false]
        );
        let refused = call_read(
            nvs_core_io_is_file::HELPER,
            &mut writing(),
            &[spelled(&scratch("x").1)],
        )
        .expect_err("`fs.write` is not `fs.read`");
        assert!(refused.contains("fs.read"), "{refused}");
    }

    /// `Core\IO::isDirectory` answers `true` for a directory alone: a file and a missing name are both
    /// `false`. A context with no `fs.read` throws.
    // covers: Core\IO::isDirectory
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_is_dir_answers_true_for_a_directory_alone_and_a_refusal_throws() {
        assert_eq!(
            kinds_under(
                nvs_core_io_is_directory::HELPER,
                "is-dir",
                &mut reading("1MiB"),
                call_with
            ),
            [false, true, false]
        );
        let refused = call_with(
            nvs_core_io_is_directory::HELPER,
            &mut writing(),
            &[spelled(&scratch("x").1)],
        )
        .expect_err("`fs.write` is not `fs.read`");
        assert!(refused.contains("fs.read"), "{refused}");
    }

    /// `Core\IO::isReadable` answers `true` for a file and for a directory, and `false` for a
    /// name with nothing at it. A context with no `fs.read` throws, so `false` never means *not
    /// allowed*.
    // covers: Core\IO::isReadable
    #[cfg_attr(miri, ignore = "calls `access`, which Miri does not emulate")]
    #[test]
    fn core_io_is_readable_answers_for_both_kinds_and_a_refusal_throws() {
        assert_eq!(
            kinds_of(nvs_core_io_is_readable::HELPER, "is-readable"),
            [true, true, false]
        );
        let refused = call_read(
            nvs_core_io_is_readable::HELPER,
            &mut writing(),
            &[spelled(&scratch("x").1)],
        )
        .expect_err("`fs.write` is not `fs.read`");
        assert!(refused.contains("fs.read"), "{refused}");
        assert!(refused.contains(r"Core\IO::isReadable"), "{refused}");
    }

    /// `Core\IO::isWritable` answers `true` for a file and for a directory, and `false` for a
    /// name with nothing at it, under a context granting `fs.write` alone. A context granting
    /// `fs.read` and not `fs.write` throws: the question is about writing.
    // covers: Core\IO::isWritable
    #[cfg_attr(miri, ignore = "calls `access`, which Miri does not emulate")]
    #[test]
    fn core_io_is_writable_needs_fs_write_and_answers_false_for_a_missing_name() {
        assert_eq!(
            kinds_under(
                nvs_core_io_is_writable::HELPER,
                "is-writable",
                &mut writing(),
                call_with
            ),
            [true, true, false]
        );
        let refused = call_with(
            nvs_core_io_is_writable::HELPER,
            &mut reading("1MiB"),
            &[spelled(&scratch("x").1)],
        )
        .expect_err("`fs.read` is not `fs.write`");
        assert!(refused.contains("fs.write"), "{refused}");
        assert!(refused.contains(r"Core\IO::isWritable"), "{refused}");
    }

    /// `Core\IO::size` counts bytes rather than characters, is `0` for an empty file, and throws
    /// for a name with nothing at it where `exists` answers `false`. A context with no `fs.read`
    /// throws before the operating system is asked.
    // covers: Core\IO::size
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_size_counts_bytes_and_throws_for_a_missing_file() {
        let (_dir, file) = scratch("size.txt");
        std::fs::write(&file, "Café".as_bytes()).expect("a file to measure");
        let (_dir, empty) = scratch("size-empty.txt");
        std::fs::write(&empty, b"").expect("an empty file to measure");
        let mut ctx = reading("1MiB");
        let size_of = |ctx: &mut nvs_runtime::Ctx, path: &std::path::Path| {
            call_read(nvs_core_io_size::HELPER, ctx, &[spelled(path)])
                .map(|value| value.as_uint().expect("`size` answers a `uint`"))
        };
        assert_eq!(
            size_of(&mut ctx, &file),
            Ok(5),
            "four characters, five bytes"
        );
        assert_eq!(size_of(&mut ctx, &empty), Ok(0));
        let missing = size_of(&mut ctx, &scratch("size-missing.txt").1).expect_err("no file");
        assert!(missing.contains(r"Core\IO::size"), "{missing}");

        let refused = size_of(&mut writing(), &file).expect_err("`fs.write` is not `fs.read`");
        assert!(refused.contains("fs.read"), "{refused}");

        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_file(&empty);
    }

    /// `Core\IO::metadata` answers the size in bytes and which kind of thing is at the path, a file
    /// or a folder, from one call. A name with nothing at it throws naming the member, and a
    /// context with no `fs.read` throws before the operating system is asked.
    // covers: Core\IO::metadata
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_stat_answers_size_and_kind_and_throws_for_a_missing_name() {
        let (_dir, file) = scratch("stat.txt");
        std::fs::write(&file, "Café".as_bytes()).expect("a file to measure");
        let dir = file.parent().expect("a scratch file sits in a directory");
        let mut ctx = reading("1MiB");
        let stat_of = |ctx: &mut nvs_runtime::Ctx, path: &std::path::Path| {
            call_read(nvs_core_io_metadata::HELPER, ctx, &[spelled(path)]).map(|value| {
                #[expect(unsafe_code, reason = "the member handed back a reference of its own")]
                let value = unsafe { OwnedValue::from_raw(value) };
                let slot = |index| {
                    metadata_slot(&[value.get()], index, "metadata")
                        .expect("a `Core\\IO\\Metadata`")
                };
                (
                    slot(0).as_uint().expect("the size is a `uint`"),
                    slot(2).as_bool().expect("`isFile` is a `bool`"),
                    slot(3).as_bool().expect("`isDirectory` is a `bool`"),
                )
            })
        };
        assert_eq!(
            stat_of(&mut ctx, &file),
            Ok((5, true, false)),
            "four characters, five bytes"
        );
        assert!(matches!(stat_of(&mut ctx, dir), Ok((_, false, true))));
        let missing = stat_of(&mut ctx, &scratch("stat-missing.txt").1).expect_err("no file");
        assert!(missing.contains(r"Core\IO::metadata"), "{missing}");

        let refused = stat_of(&mut writing(), &file).expect_err("`fs.write` is not `fs.read`");
        assert!(refused.contains("fs.read"), "{refused}");

        let _ = std::fs::remove_file(&file);
    }

    /// `Core\IO::metadata(path)` under `ctx`, as the `Core\IO\Metadata` a program holds. The caller
    /// owns the one reference returned.
    fn stat_on(ctx: &mut nvs_runtime::Ctx, path: &std::path::Path) -> Value {
        call_read(nvs_core_io_metadata::HELPER, ctx, &[spelled(path)])
            .expect("a path the case created")
    }

    /// One `Core\IO\Metadata` member on `metadata`, as a program calls it. The caller owns the
    /// one reference returned.
    fn asked(ctx: &mut nvs_runtime::Ctx, member: nvs_runtime::Helper, metadata: Value) -> Value {
        nvs_runtime::call(member, ctx, &[metadata]).expect("a member of a snapshot cannot fail")
    }

    /// `Core\IO\Metadata::size` returns the byte count `metadata` read, so "Café" is 5 and an
    /// empty file is 0. The value is a snapshot: after the file grows it still returns 5, however
    /// often it is asked, and only a new `metadata` call returns the new size.
    // covers: Core\IO\Metadata::size
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_metadata_size_counts_bytes_and_does_not_follow_the_file() {
        let (_dir, path) = scratch("metadata-size.txt");
        std::fs::write(&path, "Café".as_bytes()).expect("a file to measure");
        let mut ctx = reading("1MiB");
        let size_of = |ctx: &mut nvs_runtime::Ctx, metadata| {
            asked(ctx, nvs_core_io_metadata_size::HELPER, metadata)
                .as_uint()
                .expect("`size` returns a uint")
        };
        let before = stat_on(&mut ctx, &path);
        assert_eq!(size_of(&mut ctx, before), 5, "four characters, five bytes");
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .and_then(|mut file| std::io::Write::write_all(&mut file, b" au lait"))
            .expect("the file grows");
        assert_eq!(size_of(&mut ctx, before), 5);
        assert_eq!(
            size_of(&mut ctx, before),
            5,
            "asking twice reads the same snapshot"
        );
        let after = stat_on(&mut ctx, &path);
        assert_eq!(size_of(&mut ctx, after), 13);
        std::fs::write(&path, b"").expect("the file is emptied");
        let empty = stat_on(&mut ctx, &path);
        assert_eq!(size_of(&mut ctx, empty), 0);
        for metadata in [before, after, empty] {
            let_go(metadata);
        }
        let _ = std::fs::remove_file(&path);
    }

    /// `Core\IO\Metadata::modifiedAt` returns the time the operating system recorded when
    /// `metadata` ran, to the second a test set it to. Setting a later time leaves the held value
    /// on the old one, and a new `metadata` call returns the later one.
    // covers: Core\IO\Metadata::modifiedAt
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_metadata_modified_at_returns_the_recorded_time_of_its_own_stat() {
        let (_dir, path) = scratch("metadata-modified-at.txt");
        std::fs::write(&path, b"dated").expect("a file to date");
        let set = |seconds: u64| {
            std::fs::File::options()
                .write(true)
                .open(&path)
                .and_then(|handle| {
                    handle.set_modified(
                        std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds),
                    )
                })
                .expect("a modification time the test chose");
        };
        let mut ctx = reading("1MiB");
        let iso_of = |ctx: &mut nvs_runtime::Ctx, metadata| {
            let instant = asked(ctx, nvs_core_io_metadata_modified_at::HELPER, metadata);
            let iso = crate::time::instant_iso(instant).expect("`modifiedAt` returns an Instant");
            let_go(instant);
            iso
        };
        set(1_700_000_000);
        let before = stat_on(&mut ctx, &path);
        set(1_800_000_000);
        assert_eq!(iso_of(&mut ctx, before), "2023-11-14T22:13:20Z");
        let after = stat_on(&mut ctx, &path);
        assert_eq!(iso_of(&mut ctx, after), "2027-01-15T08:00:00Z");
        assert_eq!(
            iso_of(&mut ctx, before),
            "2023-11-14T22:13:20Z",
            "a new `metadata` call does not move the value taken before it"
        );
        let_go(before);
        let_go(after);
        let _ = std::fs::remove_file(&path);
    }

    /// `isFile` and `isDirectory` of one `Core\IO\Metadata`, in that order.
    fn kind_of(ctx: &mut nvs_runtime::Ctx, metadata: Value) -> (bool, bool) {
        (
            asked(ctx, nvs_core_io_metadata_is_file::HELPER, metadata)
                .as_bool()
                .expect("`isFile` returns a bool"),
            asked(ctx, nvs_core_io_metadata_is_directory::HELPER, metadata)
                .as_bool()
                .expect("`isDirectory` returns a bool"),
        )
    }

    /// `Core\IO\Metadata::isFile` is `true` for a regular file and `false` for a directory, and
    /// `isDirectory` gives the other answer. When the file is replaced by a directory of the
    /// same name, the value taken before still returns `true`, and a new `metadata` call returns
    /// `false`.
    // covers: Core\IO\Metadata::isFile
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_metadata_is_file_answers_the_kind_its_stat_saw() {
        let (_dir, path) = scratch("metadata-is-file");
        let _ = std::fs::remove_dir_all(&path);
        std::fs::write(&path, b"a file").expect("a file to ask about");
        let mut ctx = reading("1MiB");
        let before = stat_on(&mut ctx, &path);
        assert_eq!(kind_of(&mut ctx, before), (true, false));
        std::fs::remove_file(&path).expect("the file goes");
        std::fs::create_dir(&path).expect("a directory takes its name");
        assert_eq!(
            kind_of(&mut ctx, before),
            (true, false),
            "the snapshot keeps its kind"
        );
        let after = stat_on(&mut ctx, &path);
        assert_eq!(kind_of(&mut ctx, after), (false, true));
        let_go(before);
        let_go(after);
        let _ = std::fs::remove_dir(&path);
    }

    /// `Core\IO\Metadata::isDirectory` is `true` for a directory and `false` for a regular file, and
    /// `isFile` gives the other answer. When the directory is replaced by a file of the same
    /// name, the value taken before still returns `true`, and a new `metadata` call returns
    /// `false`.
    // covers: Core\IO\Metadata::isDirectory
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_metadata_is_dir_answers_the_kind_its_stat_saw() {
        let (_dir, path) = scratch("metadata-is-dir");
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).expect("a directory to ask about");
        let mut ctx = reading("1MiB");
        let before = stat_on(&mut ctx, &path);
        assert_eq!(kind_of(&mut ctx, before), (false, true));
        std::fs::remove_dir(&path).expect("the directory goes");
        std::fs::write(&path, b"a file").expect("a file takes its name");
        assert_eq!(
            kind_of(&mut ctx, before),
            (false, true),
            "the snapshot keeps its kind"
        );
        let after = stat_on(&mut ctx, &path);
        assert_eq!(kind_of(&mut ctx, after), (true, false));
        let_go(before);
        let_go(after);
        let _ = std::fs::remove_file(&path);
    }

    /// `Core\IO::modifiedAt` answers the time the operating system recorded, to the second a
    /// test set it to, for a file and for a directory, and throws for a name with nothing at it.
    /// A context with no `fs.read` throws before the operating system is asked.
    // covers: Core\IO::modifiedAt
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_modified_at_answers_the_recorded_time_and_throws_for_a_missing_name() {
        let (_dir, file) = scratch("modified-at.txt");
        std::fs::write(&file, b"dated").expect("a file to date");
        let recorded = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .and_then(|handle| handle.set_modified(recorded))
            .expect("a modification time the test chose");
        let mut ctx = reading("1MiB");
        let iso_of = |ctx: &mut nvs_runtime::Ctx, path: &std::path::Path| {
            call_read(nvs_core_io_modified_at::HELPER, ctx, &[spelled(path)]).map(|value| {
                #[expect(unsafe_code, reason = "the member handed back a reference of its own")]
                let value = unsafe { OwnedValue::from_raw(value) };
                crate::time::instant_iso(value.get()).expect("`modifiedAt` answers an Instant")
            })
        };
        assert_eq!(
            iso_of(&mut ctx, &file).as_deref(),
            Ok("2023-11-14T22:13:20Z")
        );
        let dir = file.parent().expect("a scratch file sits in a directory");
        assert!(iso_of(&mut ctx, dir).is_ok(), "a directory has a time too");
        let missing = iso_of(&mut ctx, &scratch("modified-at-missing.txt").1).expect_err("no file");
        assert!(missing.contains(r"Core\IO::modifiedAt"), "{missing}");

        let refused = iso_of(&mut writing(), &file).expect_err("`fs.write` is not `fs.read`");
        assert!(refused.contains("fs.read"), "{refused}");

        let _ = std::fs::remove_file(&file);
    }

    /// `Core\IO::move` takes the source away and puts its whole content at the destination,
    /// replacing a file already there. A missing source throws with a message naming both ends,
    /// and a context granting `fs.read` alone throws and leaves the source where it was.
    // covers: Core\IO::move
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_move_replaces_the_destination_and_names_both_ends_when_it_fails() {
        let (_dir, from) = scratch("move-from.txt");
        let (_dir, to) = scratch("move-to.txt");
        std::fs::write(&from, b"the new content").expect("a file to move");
        std::fs::write(&to, b"old").expect("a file to replace");
        let mut ctx = writing();
        call_with(
            nvs_core_io_move::HELPER,
            &mut ctx,
            &[spelled(&from), spelled(&to)],
        )
        .expect("a move under `fs.write`");
        assert!(!from.exists(), "the source is gone");
        assert_eq!(
            std::fs::read(&to).expect("the destination"),
            b"the new content"
        );

        let (_dir, missing) = scratch("move-missing.txt");
        let failed = call_with(
            nvs_core_io_move::HELPER,
            &mut ctx,
            &[spelled(&missing), spelled(&from)],
        )
        .expect_err("nothing to move");
        assert!(failed.contains("move-missing.txt"), "{failed}");
        assert!(failed.contains("move-from.txt"), "{failed}");

        let refused = call_with(
            nvs_core_io_move::HELPER,
            &mut reading("1MiB"),
            &[spelled(&to), spelled(&from)],
        )
        .expect_err("`fs.read` is not `fs.write`");
        assert!(refused.contains("fs.write"), "{refused}");
        assert!(to.exists(), "a refused move leaves the source");

        let _ = std::fs::remove_file(&to);
    }

    /// `Core\IO::makeDirectory` creates every missing folder on the path, and a second call for a
    /// folder that is already there succeeds. A path under a file throws, and a context granting
    /// `fs.read` alone throws and creates nothing.
    // covers: Core\IO::makeDirectory
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_make_dir_creates_the_parents_and_accepts_a_folder_already_there() {
        let (_dir, root) = scratch("make-dir");
        let _ = std::fs::remove_dir_all(&root);
        let nested = root.join("a").join("b").join("c");
        let mut ctx = writing();
        call_with(
            nvs_core_io_make_directory::HELPER,
            &mut ctx,
            &[spelled(&nested)],
        )
        .expect("a new tree");
        assert!(nested.is_dir(), "every missing parent was created");
        call_with(
            nvs_core_io_make_directory::HELPER,
            &mut ctx,
            &[spelled(&nested)],
        )
        .expect("a folder already there is success");

        let file = root.join("file.txt");
        std::fs::write(&file, b"x").expect("a file in the way");
        let failed = call_with(
            nvs_core_io_make_directory::HELPER,
            &mut ctx,
            &[spelled(&file.join("sub"))],
        )
        .expect_err("a file is not a folder");
        assert!(failed.contains(r"Core\IO::makeDirectory"), "{failed}");
        call_with(nvs_core_io_make_directory::HELPER, &mut ctx, &[""])
            .expect_err("an empty path names no folder, so none exists afterwards");

        let other = root.join("refused");
        let refused = call_with(
            nvs_core_io_make_directory::HELPER,
            &mut reading("1MiB"),
            &[spelled(&other)],
        )
        .expect_err("`fs.read` is not `fs.write`");
        assert!(refused.contains("fs.write"), "{refused}");
        assert!(!other.exists(), "a refused call creates nothing");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// `Core\IO::remove` deletes a file, and a second call for the same name throws naming the
    /// member and the path. A folder throws and is left in place, and a context granting
    /// `fs.read` alone throws naming `fs.write` and leaves the file.
    // covers: Core\IO::remove
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_remove_deletes_a_file_and_throws_for_a_missing_name_or_a_folder() {
        let (_dir, root) = scratch("remove");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a folder to work in");
        let file = root.join("gone.txt");
        std::fs::write(&file, b"x").expect("a file to delete");
        let mut ctx = writing();
        call_with(nvs_core_io_remove::HELPER, &mut ctx, &[spelled(&file)]).expect("a removal");
        assert!(!file.exists(), "the file is gone");

        let again = call_with(nvs_core_io_remove::HELPER, &mut ctx, &[spelled(&file)])
            .expect_err("nothing is left to delete");
        assert!(again.contains(r"Core\IO::remove"), "{again}");
        assert!(again.contains("gone.txt"), "{again}");

        call_with(nvs_core_io_remove::HELPER, &mut ctx, &[spelled(&root)])
            .expect_err("a folder is `removeDirectory`'s argument");
        assert!(root.is_dir(), "a refused removal leaves the folder");

        let kept = root.join("kept.txt");
        std::fs::write(&kept, b"x").expect("a file to keep");
        let refused = call_with(
            nvs_core_io_remove::HELPER,
            &mut reading("1MiB"),
            &[spelled(&kept)],
        )
        .expect_err("`fs.read` is not `fs.write`");
        assert!(refused.contains("fs.write"), "{refused}");
        assert!(kept.exists(), "a refused call deletes nothing");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// `Core\IO::removeDirectory` deletes an empty folder, and a folder with a file in it throws and
    /// keeps both. A file and a missing name throw, and a context granting `fs.read` alone throws
    /// naming `fs.write` and leaves the folder.
    // covers: Core\IO::removeDirectory
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_remove_dir_deletes_an_empty_folder_and_throws_for_one_with_entries() {
        let (_dir, root) = scratch("remove-dir");
        let _ = std::fs::remove_dir_all(&root);
        let empty = root.join("empty");
        std::fs::create_dir_all(&empty).expect("an empty folder");
        let mut ctx = writing();
        call_with(
            nvs_core_io_remove_directory::HELPER,
            &mut ctx,
            &[spelled(&empty)],
        )
        .expect("a removal");
        assert!(!empty.exists(), "the folder is gone");

        let full = root.join("full");
        let inside = full.join("keep.txt");
        std::fs::create_dir_all(&full).expect("a folder to fill");
        std::fs::write(&inside, b"x").expect("a file inside");
        let failed = call_with(
            nvs_core_io_remove_directory::HELPER,
            &mut ctx,
            &[spelled(&full)],
        )
        .expect_err("a folder with entries is not empty");
        assert!(failed.contains(r"Core\IO::removeDirectory"), "{failed}");
        assert!(
            inside.exists(),
            "a refused removal keeps what the folder has"
        );

        call_with(
            nvs_core_io_remove_directory::HELPER,
            &mut ctx,
            &[spelled(&inside)],
        )
        .expect_err("a file is `remove`'s argument");
        call_with(
            nvs_core_io_remove_directory::HELPER,
            &mut ctx,
            &[spelled(&empty)],
        )
        .expect_err("nothing is left to delete");

        let kept = root.join("kept");
        std::fs::create_dir_all(&kept).expect("a folder to keep");
        let refused = call_with(
            nvs_core_io_remove_directory::HELPER,
            &mut reading("1MiB"),
            &[spelled(&kept)],
        )
        .expect_err("`fs.read` is not `fs.write`");
        assert!(refused.contains("fs.write"), "{refused}");
        assert!(kept.is_dir(), "a refused call deletes nothing");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// `Core\IO::list(path)` under `ctx`, answering the names it returned in its order, or the
    /// message the refusal left.
    fn listed(ctx: &mut nvs_runtime::Ctx, path: &std::path::Path) -> Result<Vec<String>, String> {
        let answer = call_with(nvs_core_io_list::HELPER, ctx, &[spelled(path)])?;
        #[expect(
            unsafe_code,
            reason = "the case owns the one reference `list` returned"
        )]
        let answer = unsafe { OwnedValue::from_raw(answer) };
        let names: Vec<String> =
            crate::str::Elements::of(answer.get().array_ptr().expect("`list` returns an array"))
                .map(|name| {
                    name.as_text()
                        .expect("an entry name is a string")
                        .to_owned()
                })
                .collect();
        Ok(names)
    }

    /// `Core\IO::list` returns the bare name of every file and folder directly inside the
    /// directory, never `.` or `..` and never what a sub-folder has, and an empty directory
    /// returns an empty array. A file and a missing name throw, and a context granting
    /// `fs.write` alone throws naming `fs.read`.
    // covers: Core\IO::list
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_list_returns_bare_names_one_level_deep_and_refuses_a_file() {
        let (_dir, root) = scratch("list");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).expect("a folder to list");
        std::fs::write(root.join("a.txt"), b"x").expect("a file to list");
        std::fs::write(root.join("sub").join("inner.txt"), b"x").expect("a file one level down");
        std::fs::create_dir_all(root.join("empty")).expect("an empty folder");

        let mut ctx = reading("1MiB");
        assert_eq!(
            listed(&mut ctx, &root).expect("a granted directory answers"),
            ["a.txt", "empty", "sub"],
            "bare names, one level deep, with neither `.` nor `..`"
        );
        assert_eq!(
            listed(&mut ctx, &root.join("empty")).expect("an empty directory answers"),
            Vec::<String>::new()
        );

        let file = listed(&mut ctx, &root.join("a.txt")).expect_err("a file is not a directory");
        assert!(file.contains(r"Core\IO::list"), "{file}");
        let missing = listed(&mut ctx, &root.join("missing")).expect_err("nothing to list");
        assert!(missing.contains(r"Core\IO::list"), "{missing}");

        let refused = listed(&mut writing(), &root).expect_err("`fs.write` is not `fs.read`");
        assert!(refused.contains("fs.read"), "{refused}");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// `Core\IO::walk(path)` under `ctx`, driven as a `foreach` drives it, answering each
    /// entry's relative path, spelled with `/`, in the order the steps gave them, or the message
    /// the refusal left.
    fn walked(ctx: &mut nvs_runtime::Ctx, path: &std::path::Path) -> Result<Vec<String>, String> {
        let skip = Value::array(nvs_runtime::NvsArray::new());
        let answer = call_around(
            nvs_core_io_walk::HELPER,
            ctx,
            &[],
            &[spelled(path)],
            &[skip],
        )?;
        #[expect(
            unsafe_code,
            reason = "the case owns the one reference `walk` returned"
        )]
        let answer = unsafe { OwnedValue::from_raw(answer) };
        assert!(
            crate::instance::is_instance(answer.get(), &WALK),
            "`walk` returns its own class"
        );
        let mut entries = Vec::new();
        loop {
            // The trio takes over one reference per call, as a virtual call does, so each call
            // gets a clone of the handle.
            let stepped = crate::cursor::step(nvs_core_io_walk_advance, ctx, answer.clone())
                .map_err(|_| ctx.take_pending().map(std::borrow::Cow::into_owned));
            match stepped {
                Ok(more) if more.as_bool() == Some(true) => {}
                Ok(_) => break,
                Err(message) => return Err(message.unwrap_or_default()),
            }
            let entry = crate::cursor::step(nvs_core_io_walk_current, ctx, answer.clone())
                .expect("a step that gave `true` has an entry");
            #[expect(unsafe_code, reason = "`current` returned a reference of its own")]
            let entry = unsafe { OwnedValue::from_raw(entry) };
            let relative =
                call_with_value(nvs_core_io_entry_relative_path::HELPER, ctx, entry.get());
            entries.push(relative.replace(std::path::MAIN_SEPARATOR, "/"));
        }
        Ok(entries)
    }

    /// The `string` `member` returns for the borrowed receiver `entry`.
    fn call_with_value(
        member: nvs_runtime::Helper,
        ctx: &mut nvs_runtime::Ctx,
        entry: Value,
    ) -> String {
        let answer =
            nvs_runtime::call(member, ctx, &[entry]).expect("an entry member never throws");
        #[expect(unsafe_code, reason = "the member returned a reference of its own")]
        let answer = unsafe { OwnedValue::from_raw(answer) };
        answer
            .get()
            .as_text()
            .expect("the member returns a string")
            .to_owned()
    }

    /// `Core\IO::walk` gives every file and folder under the root as a path relative to it,
    /// depth-first: a folder, then everything under it, then its next sibling, with siblings in
    /// name order. An empty folder walks to nothing, a file and a missing name throw at the call
    /// naming the member, and a context granting `fs.write` alone throws naming `fs.read`.
    // covers: Core\IO::walk
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_walk_is_depth_first_in_name_order_and_refuses_a_file() {
        let (_dir, root) = scratch("walk");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub").join("deep")).expect("a tree to walk");
        std::fs::create_dir_all(root.join("empty")).expect("an empty folder");
        std::fs::write(root.join("a.txt"), b"x").expect("a file at the top");
        std::fs::write(root.join("sub").join("b.txt"), b"x").expect("a file one level down");
        std::fs::write(root.join("sub").join("deep").join("c.txt"), b"x").expect("two levels down");

        let mut ctx = reading("1MiB");
        let entries = walked(&mut ctx, &root).expect("a granted tree answers");
        assert_eq!(
            entries,
            [
                "a.txt",
                "empty",
                "sub",
                "sub/b.txt",
                "sub/deep",
                "sub/deep/c.txt"
            ],
            "every entry once, relative to the root, depth-first in name order"
        );
        std::fs::write(root.join("z.txt"), b"x").expect("a file after the folder");
        assert_eq!(
            walked(&mut ctx, &root.join("sub")).expect("a granted tree answers"),
            ["b.txt", "deep", "deep/c.txt"],
            "a folder's entries come before its next sibling"
        );
        assert_eq!(
            walked(&mut ctx, &root)
                .expect("a granted tree answers")
                .last()
                .map(String::as_str),
            Some("z.txt"),
            "the sibling after a folder comes after everything under it"
        );
        assert_eq!(
            walked(&mut ctx, &root.join("empty")).expect("an empty folder answers"),
            Vec::<String>::new()
        );

        let file = walked(&mut ctx, &root.join("a.txt")).expect_err("a file is not a directory");
        assert!(file.contains(r"Core\IO::walk"), "{file}");
        let missing = walked(&mut ctx, &root.join("missing")).expect_err("nothing to walk");
        assert!(missing.contains(r"Core\IO::walk"), "{missing}");

        let refused = walked(&mut writing(), &root).expect_err("`fs.write` is not `fs.read`");
        assert!(refused.contains("fs.read"), "{refused}");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// `Core\IO::createTemporaryDirectory` creates a folder that exists and is empty when the call returns,
    /// and a second call creates a second folder. A context granting `fs.read` alone throws
    /// naming `fs.write`.
    // covers: Core\IO::createTemporaryDirectory
    #[test]
    fn core_io_temporary_dir_makes_a_new_empty_folder_each_call_and_needs_fs_write() {
        let made = |ctx: &mut nvs_runtime::Ctx| {
            call_with(nvs_core_io_create_temporary_directory::HELPER, ctx, &[]).map(|value| {
                #[expect(unsafe_code, reason = "the member handed back a reference of its own")]
                let value = unsafe { OwnedValue::from_raw(value) };
                std::path::PathBuf::from(value.get().as_text().expect("a path is a string"))
            })
        };
        let mut ctx = writing();
        let first = made(&mut ctx).expect("a granted context gets a folder");
        let second = made(&mut ctx).expect("and a second one");
        for dir in [&first, &second] {
            assert!(dir.is_absolute(), "{}", dir.display());
            assert!(
                dir.is_dir(),
                "the folder is made, not only named: {}",
                dir.display()
            );
            assert_eq!(
                std::fs::read_dir(dir).expect("a folder to read").count(),
                0,
                "a new folder is empty"
            );
        }
        assert_ne!(first, second, "each call makes its own folder");

        let refused = made(&mut reading("1MiB")).expect_err("`fs.read` is not `fs.write`");
        assert!(refused.contains("fs.write"), "{refused}");

        let _ = std::fs::remove_dir_all(&first);
        let _ = std::fs::remove_dir_all(&second);
    }

    /// `Core\IO::within` returns the resolved path of a name inside the base, the same one
    /// through a `..` that comes back, and one for a name not created yet. A `..` past the base
    /// and a sibling whose name starts like the base throw naming the rule. A base that is
    /// missing or is a file throws naming the member, and a context granting `fs.write` alone
    /// throws naming `fs.read`.
    // covers: Core\IO::within
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_within_resolves_inside_the_base_and_refuses_an_escape_or_a_missing_base() {
        let (_dir, root) = scratch("within");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).expect("a base with a folder in it");
        std::fs::write(root.join("sub").join("a.txt"), b"x").expect("a file inside the base");
        let within = |ctx: &mut nvs_runtime::Ctx, base: &std::path::Path, path: &str| {
            call_with(nvs_core_io_within::HELPER, ctx, &[spelled(base), path]).map(|value| {
                #[expect(unsafe_code, reason = "the member handed back a reference of its own")]
                let value = unsafe { OwnedValue::from_raw(value) };
                value
                    .get()
                    .as_text()
                    .expect("a path is a string")
                    .to_owned()
            })
        };

        let mut ctx = reading("1MiB");
        let file = within(&mut ctx, &root, "sub/a.txt").expect("a name inside the base");
        let file = std::path::PathBuf::from(file);
        assert!(file.is_absolute(), "{}", file.display());
        assert!(file.ends_with("sub/a.txt"), "{}", file.display());
        assert_eq!(
            within(&mut ctx, &root, "sub/../sub/a.txt").expect("a detour that comes back"),
            file.to_string_lossy(),
            "a `..` that stays inside resolves to the same path"
        );
        let fresh = within(&mut ctx, &root, "sub/new.txt").expect("a name not created yet");
        assert!(fresh.ends_with("new.txt"), "{fresh}");
        assert!(
            !std::path::Path::new(&fresh).exists(),
            "answering creates nothing"
        );

        for escape in [
            "../outside.txt",
            "sub/../../outside.txt",
            "../within-more/a.txt",
        ] {
            let refused = within(&mut ctx, &root, escape).expect_err("a name outside the base");
            assert!(
                refused.contains("a path must stay inside the base"),
                "{escape}: {refused}"
            );
        }

        for base in [root.join("missing"), root.join("sub").join("a.txt")] {
            let refused = within(&mut ctx, &base, "x.txt").expect_err("not a folder to stay in");
            assert!(refused.contains(r"Core\IO::within"), "{refused}");
            assert!(
                !refused.contains("must stay inside"),
                "a missing base is not an escape: {refused}"
            );
        }

        let refused = within(&mut writing(), &root, "sub/a.txt").expect_err("`fs.write` only");
        assert!(refused.contains("fs.read"), "{refused}");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// A name that leaves the base, goes through a folder outside it and comes back gives the
    /// same answer whether that folder exists, is a file, or is not there. Otherwise a visitor
    /// who chooses the name learns which folders the host has.
    // covers: Core\IO::within
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_within_does_not_tell_which_folders_exist_outside_the_base() {
        let (_dir, root) = scratch("within-outside");
        let _ = std::fs::remove_dir_all(&root);
        let base = root.join("base");
        std::fs::create_dir_all(&base).expect("a base");
        std::fs::create_dir_all(root.join("there")).expect("a folder outside the base");
        std::fs::write(root.join("file"), b"x").expect("a file outside the base");
        std::fs::write(base.join("a.txt"), b"x").expect("a file inside the base");

        let mut ctx = reading("1MiB");
        let mut answer = |outside: &str| {
            let name = format!("../{outside}/../base/a.txt");
            call_with(
                nvs_core_io_within::HELPER,
                &mut ctx,
                &[spelled(&base), &name],
            )
            .map(|value| {
                #[expect(unsafe_code, reason = "the member handed back a reference of its own")]
                let value = unsafe { OwnedValue::from_raw(value) };
                value
                    .get()
                    .as_text()
                    .expect("a path is a string")
                    .to_owned()
            })
        };
        let there = answer("there");
        assert!(there.is_ok(), "{there:?}");
        assert_eq!(answer("missing"), there, "a folder that is not there");
        assert_eq!(answer("file"), there, "a file in the folder's place");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// SINK-1 and SINK-3's attack: a network, device or verbatim path, a stream, a trailing dot
    /// or space and an 8.3 short name are each refused by `Core\IO::within` on every platform,
    /// by their text.
    ///
    /// The case checks the order of events, not how long the refusals took. Every path is
    /// resolved on disk only after the grant is asked about it, and `writing()` grants no
    /// `fs.read`. So if an alias got past the text check, resolving the base would throw the
    /// `fs.read` denial first. Each alias throws its own refusal under that context, so it was
    /// refused before the base was resolved: no path was resolved and no packet was sent. The
    /// granting context then checks that a grant does not change the refusal. The time bound is
    /// only a hang guard as large as the hostile timeout, and Miri, which interprets the loop
    /// far slower, skips it.
    #[test]
    fn a_windows_alias_is_refused_by_its_text_before_any_network_attempt() {
        let (_dir, root) = scratch("within-alias");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a base");
        let started = std::time::Instant::now();
        for (mut ctx, granted) in [(writing(), false), (reading("1MiB"), true)] {
            // A granted plain name resolves the base with `openat`, which Miri does not
            // emulate. The aliases are refused by their text, so Miri still checks those.
            if !(cfg!(miri) && granted) {
                let plain = call_with(
                    nvs_core_io_within::HELPER,
                    &mut ctx,
                    &[spelled(&root), "x.txt"],
                )
                .map(|value| {
                    #[expect(
                        unsafe_code,
                        reason = "the member handed back a reference of its own"
                    )]
                    drop(unsafe { OwnedValue::from_raw(value) });
                });
                assert_eq!(
                    plain.is_ok(),
                    granted,
                    "a plain name under the base is answered only with `fs.read`: {plain:?}"
                );
            }
            refuse_every_alias(&mut ctx, &root);
        }
        assert!(
            cfg!(miri) || started.elapsed() < std::time::Duration::from_secs(10),
            "twenty refusals took {:?}, so the case hung on the network",
            started.elapsed()
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Asks `Core\IO::within` under `ctx` about each Windows alias joined to `root`, and checks
    /// that each one throws the text refusal and never the `fs.read` denial.
    fn refuse_every_alias(ctx: &mut nvs_runtime::Ctx, root: &std::path::Path) {
        for alias in [
            r"\\10.255.255.1\share\x.txt",
            "//10.255.255.1/share/x.txt",
            r"\\?\GLOBALROOT\Device\Mup\10.255.255.1\share",
            r"\\.\pipe\probe",
            r"\\?\UNC\10.255.255.1\share",
            "probe.nvs::$DATA",
            "probe.nvs.",
            "new.txt ",
            "PROBE~1.NVS",
            "PROGRA~12/x.txt",
        ] {
            let refused = call_with(nvs_core_io_within::HELPER, ctx, &[spelled(root), alias])
                .map(|value| {
                    #[expect(
                        unsafe_code,
                        reason = "the member handed back a reference of its own"
                    )]
                    drop(unsafe { OwnedValue::from_raw(value) });
                })
                .expect_err(alias);
            assert!(refused.contains("on any platform"), "{alias}: {refused}");
            assert!(
                !refused.contains("fs.read"),
                "the base was resolved before the alias was refused: {alias}: {refused}"
            );
        }
    }

    /// `Core\IO::lines(path)` under `ctx`, read to the end through its `advance()` and
    /// `current()`: the lines in file order, or the message of the call's throw or of a throw
    /// inside the loop.
    fn lined(ctx: &mut nvs_runtime::Ctx, path: &std::path::Path) -> Result<Vec<String>, String> {
        let answer = call_sited_read(nvs_core_io_lines::HELPER, ctx, &[spelled(path)])?;
        #[expect(
            unsafe_code,
            reason = "the case owns the one reference `lines` returned"
        )]
        let answer = unsafe { OwnedValue::from_raw(answer) };
        assert!(
            crate::instance::is_instance(answer.get(), &LINES),
            "`lines` returns its own class"
        );
        let mut lines = Vec::new();
        let ended = loop {
            // Each call below takes over one reference, so each gets a clone of the handle.
            let stepped = crate::cursor::step(nvs_core_io_lines_advance, ctx, answer.clone())
                .map_err(|_| ctx.take_pending().map(std::borrow::Cow::into_owned));
            match stepped {
                Ok(more) if more.as_bool() == Some(true) => {}
                Ok(_) => break Ok(()),
                Err(message) => break Err(message.unwrap_or_default()),
            }
            let line = crate::cursor::step(nvs_core_io_lines_current, ctx, answer.clone())
                .expect("a step that gave `true` has a line");
            #[expect(unsafe_code, reason = "`current` returned a reference of its own")]
            let line = unsafe { OwnedValue::from_raw(line) };
            lines.push(line.get().as_text().expect("a line is a string").to_owned());
        };
        drop(answer);
        ended.map(|()| lines)
    }

    /// `Core\IO::lines` splits on `\n`, `\r\n` and a lone `\r`, keeps an empty line in the
    /// middle, and opens no empty last line after a trailing terminator. An empty file has no
    /// lines, a missing file throws naming the member, and a context granting `fs.write` alone
    /// throws naming `fs.read`.
    // covers: Core\IO::lines
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_lines_splits_on_all_three_terminators_and_refuses_without_fs_read() {
        let (_dir, path) = scratch("lines.txt");
        std::fs::write(&path, b"a\r\nb\rc\n\nd\n").expect("a file with every terminator");
        let mut ctx = reading("1MiB");
        assert_eq!(
            lined(&mut ctx, &path).expect("a granted file answers"),
            ["a", "b", "c", "", "d"]
        );

        std::fs::write(&path, b"last line has no terminator").expect("one unterminated line");
        assert_eq!(
            lined(&mut ctx, &path).expect("one line"),
            ["last line has no terminator"]
        );

        std::fs::write(&path, b"").expect("an empty file");
        assert_eq!(
            lined(&mut ctx, &path).expect("an empty file answers"),
            Vec::<String>::new()
        );

        let missing = lined(&mut ctx, &path.with_extension("missing")).expect_err("no file");
        assert!(missing.contains(r"Core\IO::lines"), "{missing}");
        let refused = lined(&mut writing(), &path).expect_err("`fs.write` is not `fs.read`");
        assert!(refused.contains("fs.read"), "{refused}");

        let _ = std::fs::remove_file(&path);
    }

    /// `Core\IO::read` returns the file exactly as it is on disk: line breaks of every kind,
    /// a trailing one, leading spaces and a byte-order mark are all kept, and an empty file is
    /// the empty string. A missing file and a directory throw naming the member, and a context
    /// granting `fs.write` alone throws naming `fs.read`.
    // covers: Core\IO::read
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_read_returns_the_file_unchanged_and_refuses_without_fs_read() {
        let (_dir, path) = scratch("read.txt");
        let mut ctx = reading("1MiB");
        let read = |ctx: &mut nvs_runtime::Ctx, path: &std::path::Path| {
            call_sited_read(nvs_core_io_read::HELPER, ctx, &[spelled(path)]).map(|value| {
                #[expect(
                    unsafe_code,
                    reason = "the case owns the one reference `read` returned"
                )]
                let value = unsafe { OwnedValue::from_raw(value) };
                value
                    .get()
                    .as_text()
                    .expect("`read` returns a string")
                    .to_owned()
            })
        };

        let content = "\u{feff}  first\r\nsecond\rthird\n\n";
        std::fs::write(&path, content).expect("a file with every line break");
        assert_eq!(
            read(&mut ctx, &path).expect("a granted file answers"),
            content
        );
        std::fs::write(&path, b"").expect("an empty file");
        assert_eq!(read(&mut ctx, &path).expect("an empty file answers"), "");

        let missing = read(&mut ctx, &path.with_extension("missing")).expect_err("no file");
        assert!(missing.contains(r"Core\IO::read"), "{missing}");
        let folder = path.parent().expect("the scratch folder");
        let directory = read(&mut ctx, folder).expect_err("a directory is not a file");
        assert!(directory.contains(r"Core\IO::read"), "{directory}");
        let refused = read(&mut writing(), &path).expect_err("`fs.write` is not `fs.read`");
        assert!(refused.contains("fs.read"), "{refused}");

        let _ = std::fs::remove_file(&path);
    }

    /// `Core\IO::readText` decodes the file under the charset it is given: the same octets are
    /// `café` under `Latin1` and are refused at offset 3 under `Utf8`, the default, while
    /// `Utf16Le` reads two octets per character. A missing file throws naming the member, and a
    /// context granting `fs.write` alone throws naming `fs.read` before any byte is decoded.
    // covers: Core\IO::readText
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_read_text_decodes_under_the_charset_given_and_refuses_without_fs_read() {
        const UTF8: i64 = 0;
        const UTF16LE: i64 = 1;
        const LATIN1: i64 = 4;
        let (_dir, path) = scratch("read-text.txt");
        let read_text = |ctx: &mut nvs_runtime::Ctx, path: &std::path::Path, charset: i64| {
            let owned = [
                OwnedValue::int(0),
                OwnedValue::text(spelled(path)),
                OwnedValue::int(charset),
                OwnedValue::int(0),
            ];
            let args = owned.each_ref().map(OwnedValue::get);
            let answered = nvs_runtime::call(nvs_core_io_read_text::HELPER, ctx, &args);
            let refusal = ctx.take_pending().map(std::borrow::Cow::into_owned);
            drop(owned);
            answered
                .map(|value| {
                    #[expect(unsafe_code, reason = "the case owns the one reference returned")]
                    let value = unsafe { OwnedValue::from_raw(value) };
                    value
                        .get()
                        .as_text()
                        .expect("`readText` returns a string")
                        .to_owned()
                })
                .map_err(|_| refusal.expect("a non-zero status leaves its message in the context"))
        };
        let mut ctx = reading("1MiB");

        std::fs::write(&path, b"caf\xe9\n").expect("a Latin-1 file");
        assert_eq!(
            read_text(&mut ctx, &path, LATIN1).expect("Latin-1 reads"),
            "café\n"
        );
        let refused = read_text(&mut ctx, &path, UTF8).expect_err("0xE9 alone is not UTF-8");
        assert!(
            refused.contains(r"Core\IO::readText") && refused.contains("offset 3"),
            "{refused}"
        );

        std::fs::write(&path, b"h\0i\0").expect("a UTF-16LE file");
        assert_eq!(
            read_text(&mut ctx, &path, UTF16LE).expect("UTF-16LE reads"),
            "hi"
        );
        std::fs::write(&path, "café\n").expect("a UTF-8 file");
        assert_eq!(
            read_text(&mut ctx, &path, UTF8).expect("UTF-8 reads"),
            "café\n"
        );

        let missing =
            read_text(&mut ctx, &path.with_extension("missing"), UTF8).expect_err("no file");
        assert!(missing.contains(r"Core\IO::readText"), "{missing}");
        std::fs::write(&path, b"caf\xe9\n").expect("a file UTF-8 cannot read");
        let refused = read_text(&mut writing(), &path, UTF8).expect_err("`fs.write` only");
        assert!(refused.contains("fs.read"), "{refused}");

        let _ = std::fs::remove_file(&path);
    }

    /// `Core\IO::open(path, mode)` under `ctx`, with `mode` as the `Core\IO::FileMode` case
    /// index a call site passes, closing the handle it returned, or the message the refusal
    /// left in `ctx`.
    fn opened(ctx: &mut nvs_runtime::Ctx, path: &std::path::Path, mode: i64) -> Result<(), String> {
        let owned = [
            OwnedValue::text(spelled(path)),
            OwnedValue::int(mode),
            OwnedValue::int(0),
        ];
        let args = owned.each_ref().map(OwnedValue::get);
        let answered = nvs_runtime::call(nvs_core_io_open::HELPER, ctx, &args);
        let refusal = ctx.take_pending().map(std::borrow::Cow::into_owned);
        let outcome = match answered {
            Ok(handle) => {
                #[expect(
                    unsafe_code,
                    reason = "a member returned `handle` with one reference, which the case owns"
                )]
                let handle = unsafe { OwnedValue::from_raw(handle) };
                assert!(
                    crate::instance::is_instance(handle.get(), &FILE),
                    "`open` returns a `Core\\IO\\File`"
                );
                nvs_runtime::call(nvs_core_io_file_close::HELPER, ctx, &[handle.get()])
                    .expect("a handle `open` just returned closes");
                drop(handle);
                Ok(())
            }
            Err(_) => Err(refusal.expect("a non-zero status leaves its message in the context")),
        };
        drop(owned);
        outcome
    }

    /// `Core\IO::open`'s four modes each do one thing to the file on open: `Read` needs the
    /// file to exist, `Write` creates it or empties it, and `Append` and `ReadWrite` create it
    /// and keep what it has. Each mode asks for its own capability before the file is touched,
    /// so a refused `Write` creates nothing, and `ReadWrite` needs both.
    // covers: Core\IO::open
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_open_does_one_thing_per_mode_and_asks_for_each_modes_capability() {
        const READ: i64 = 0;
        const WRITE: i64 = 1;
        const APPEND: i64 = 2;
        const READ_WRITE: i64 = 3;
        let (_dir, path) = scratch("open.txt");
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_config(crate::tests::granting(
            "[capabilities.fs]\nread = true\nwrite = true\n",
        ));

        let missing = opened(&mut ctx, &path, READ).expect_err("`Read` creates nothing");
        assert!(missing.contains(r"Core\IO::open"), "{missing}");
        assert!(!path.exists(), "a refused `Read` left no file behind");

        for creating in [WRITE, APPEND, READ_WRITE] {
            let _ = std::fs::remove_file(&path);
            opened(&mut ctx, &path, creating).expect("a writing mode creates the file");
            assert_eq!(
                std::fs::read(&path).expect("the created file"),
                b"",
                "mode {creating}"
            );
        }

        for keeping in [READ, APPEND, READ_WRITE] {
            std::fs::write(&path, b"kept").expect("a file with content");
            opened(&mut ctx, &path, keeping).expect("an existing file opens");
            assert_eq!(
                std::fs::read(&path).expect("the file"),
                b"kept",
                "mode {keeping}"
            );
        }
        opened(&mut ctx, &path, WRITE).expect("`Write` opens an existing file");
        assert_eq!(
            std::fs::read(&path).expect("the file"),
            b"",
            "`Write` empties on open"
        );

        let _ = std::fs::remove_file(&path);
        for writing_mode in [WRITE, APPEND, READ_WRITE] {
            let refused =
                opened(&mut reading("1MiB"), &path, writing_mode).expect_err("no `fs.write`");
            assert!(refused.contains("fs.write"), "{refused}");
            assert!(
                !path.exists(),
                "a refused mode {writing_mode} created the file"
            );
        }
        std::fs::write(&path, b"kept").expect("a file to read");
        for reading_mode in [READ, READ_WRITE] {
            let refused = opened(&mut writing(), &path, reading_mode).expect_err("no `fs.read`");
            assert!(refused.contains("fs.read"), "{refused}");
        }
        assert_eq!(std::fs::read(&path).expect("the file"), b"kept");

        let _ = std::fs::remove_file(&path);
    }

    /// `Core\IO::stdin` returns every byte of its input as one string, and an input that has
    /// already ended gives the empty string. Input that is not UTF-8 throws a `RuntimeError`
    /// naming the byte where the text stops, and a failed read throws an `IOError` naming the
    /// member.
    // covers: Core\IO::stdin
    #[test]
    fn core_io_stdin_reads_to_the_end_and_refuses_input_that_is_not_text() {
        let ctx = nvs_runtime::Ctx::buffered();
        let text_of_input = |input: &[u8]| {
            let value = read_to_text(&ctx, &mut std::io::Cursor::new(input.to_vec()))
                .unwrap_or_else(|fault| panic!("{input:?} is text: {fault:?}"));
            #[expect(unsafe_code, reason = "the reader handed back a reference of its own")]
            let value = unsafe { OwnedValue::from_raw(value) };
            value
                .get()
                .as_text()
                .expect("the answer is a string")
                .to_owned()
        };
        assert_eq!(
            text_of_input(b"one\ntwo\nCaf\xc3\xa9\n"),
            "one\ntwo\nCafé\n"
        );
        assert_eq!(text_of_input(b""), "");

        let mut once = std::io::Cursor::new(b"only once".to_vec());
        let first = read_to_text(&ctx, &mut once).expect("the whole input");
        #[expect(unsafe_code, reason = "the read handed back a reference of its own")]
        let first = unsafe { OwnedValue::from_raw(first) };
        let second = read_to_text(&ctx, &mut once).expect("an input that has ended");
        #[expect(unsafe_code, reason = "the read handed back a reference of its own")]
        let second = unsafe { OwnedValue::from_raw(second) };
        assert_eq!(first.get().as_text(), Some("only once"));
        assert_eq!(second.get().as_text(), Some(""));
        drop(first);
        drop(second);

        let refused = read_to_text(&ctx, &mut std::io::Cursor::new(b"ok\0ok\xff".to_vec()))
            .expect_err("a byte that is never UTF-8 is not text");
        let Fault::Thrown(nvs_runtime::ThrownClass::Runtime, message) = refused else {
            panic!("input that is not text is a catchable `RuntimeError`: {refused:?}");
        };
        assert!(
            message.contains("Core\\IO::stdin") && message.contains("byte 5"),
            "{message}"
        );

        struct Broken;
        impl std::io::Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("the writer went away"))
            }
        }
        let failed =
            read_to_text(&ctx, &mut Broken).expect_err("a failed read is not an empty input");
        let Fault::Thrown(nvs_runtime::ThrownClass::Io, message) = failed else {
            panic!("a failed read is an `IOError`: {failed:?}");
        };
        assert!(
            message.contains("Core\\IO::stdin") && message.contains("the writer went away"),
            "{message}"
        );
    }

    /// `Core\IO::stdinStream` gives its input as `tainted bytes` chunks of at most
    /// `STDIN_CHUNK` bytes, octets that are not UTF-8 as they are, and no chunk at the end.
    /// A failed read throws an `IOError` naming the member.
    // covers: Core\IO::stdinStream
    #[test]
    fn stdin_stream_gives_tainted_chunks() {
        assert!(
            crate::registry::ITERABLES
                .iter()
                .any(|(class, element)| *class == STDIN_STREAM_NAME
                    && matches!(element, CoreTy::TaintedBytes)),
            "a chunk of standard input is `tainted bytes`"
        );

        let mut input = vec![b'a'; STDIN_CHUNK];
        input.extend_from_slice(b"\x00\xff\xfe");
        let mut source = std::io::Cursor::new(input);
        let stream = crate::instance::build(&STDIN_STREAM, [Value::null()]);
        #[expect(
            unsafe_code,
            reason = "the test built the stream and owns its reference"
        )]
        let stream = unsafe { OwnedValue::from_raw(stream) };
        let mut chunks: Vec<Vec<u8>> = Vec::new();
        loop {
            let more = stdin_stream_step(stream.get(), &mut source).expect("the read");
            let chunk = stdin_stream_chunk(stream.get());
            if more.as_bool() != Some(true) {
                assert!(
                    matches!(
                        chunk,
                        Err(Fault::Thrown(nvs_runtime::ThrownClass::Logic, _))
                    ),
                    "the slot is cleared at the end of input, and `current` throws there"
                );
                break;
            }
            let chunk = chunk.expect("the slot");
            #[expect(unsafe_code, reason = "`current` handed back a reference of its own")]
            let chunk = unsafe { OwnedValue::from_raw(chunk) };
            chunks.push(chunk.get().as_bytes().expect("a chunk is bytes").to_vec());
        }
        assert_eq!(chunks.len(), 2, "one full chunk and the rest");
        assert_eq!(chunks[0].len(), STDIN_CHUNK);
        assert_eq!(chunks[1], b"\x00\xff\xfe");

        struct Broken;
        impl std::io::Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("the writer went away"))
            }
        }
        let failed = stdin_stream_step(stream.get(), &mut Broken).expect_err("a failed read");
        let Fault::Thrown(nvs_runtime::ThrownClass::Io, message) = failed else {
            panic!("a failed read is an `IOError`: {failed:?}");
        };
        assert!(
            message.contains("Core\\IO::stdinStream") && message.contains("the writer went away"),
            "{message}"
        );
        drop(stream);
    }

    /// `Core\IO::FileMode::ReadWrite`'s case index, as a call site passes it.
    const READ_WRITE: i64 = 3;

    /// A context granting `fs.read` and `fs.write` everywhere, for the handle members, whose
    /// capability was checked when `open` produced the handle.
    fn handling() -> nvs_runtime::Ctx {
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_config(crate::tests::granting(
            "[capabilities.fs]\nread = true\nwrite = true\n",
        ));
        ctx
    }

    /// `Core\IO::open(path, ReadWrite)` under `ctx`, as the handle a program holds. The caller
    /// owns the one reference returned.
    fn handle_on(ctx: &mut nvs_runtime::Ctx, path: &std::path::Path) -> Value {
        let owned = [
            OwnedValue::text(spelled(path)),
            OwnedValue::int(READ_WRITE),
            OwnedValue::int(0),
        ];
        let args = owned.each_ref().map(OwnedValue::get);
        let handle =
            nvs_runtime::call(nvs_core_io_open::HELPER, ctx, &args).expect("a scratch file opens");
        drop(owned);
        handle
    }

    /// One of `Core\IO\File`'s members on `handle` with `rest` after the receiver, or the
    /// message its refusal left in `ctx`.
    fn on_handle(
        ctx: &mut nvs_runtime::Ctx,
        member: nvs_runtime::Helper,
        handle: Value,
        rest: &[Value],
    ) -> Result<(), String> {
        let mut args = vec![handle];
        args.extend_from_slice(rest);
        let answered = nvs_runtime::call(member, ctx, &args);
        let refusal = ctx.take_pending().map(std::borrow::Cow::into_owned);
        answered
            .map(|_| ())
            .map_err(|_| refusal.expect("a non-zero status leaves its message in the context"))
    }

    /// Releases what a member returned to a case, such as the handle of
    /// [`handle_on`].
    fn let_go(handle: Value) {
        #[expect(
            unsafe_code,
            reason = "a member returned `handle` with one reference, which the case owns"
        )]
        drop(unsafe { OwnedValue::from_raw(handle) });
    }

    /// `Core\IO\File::close` releases the descriptor with what was written already on disk,
    /// and every later use of the handle throws naming the member and the path, a second
    /// `close` included.
    // covers: Core\IO\File::close
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_file_close_releases_the_handle_and_a_second_close_throws() {
        let (_dir, path) = scratch("file-close.txt");
        let mut ctx = handling();
        let file = handle_on(&mut ctx, &path);
        let text = OwnedValue::text("kept");
        on_handle(
            &mut ctx,
            nvs_core_io_file_write::HELPER,
            file,
            &[text.get()],
        )
        .expect("an open handle writes");
        drop(text);
        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, file, &[])
            .expect("an open handle closes");
        assert_eq!(std::fs::read(&path).expect("the closed file"), b"kept");

        let twice = on_handle(&mut ctx, nvs_core_io_file_close::HELPER, file, &[])
            .expect_err("a second close is a bug in the program");
        assert!(
            twice.contains(r"Core\IO\File::close: this handle is closed")
                && twice.contains(spelled(&path)),
            "{twice}"
        );
        let after = on_handle(&mut ctx, nvs_core_io_file_flush::HELPER, file, &[])
            .expect_err("a closed handle does nothing");
        assert!(after.contains(r"Core\IO\File::flush"), "{after}");

        let_go(file);
        let _ = std::fs::remove_file(&path);
    }

    /// `Core\IO\File::flush` changes nothing a reader can see, because a write has already
    /// reached the operating system when it returns: the bytes are in the file before the
    /// flush and the same bytes are there after two of them. A closed handle throws naming
    /// the member.
    // covers: Core\IO\File::flush
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_file_flush_changes_nothing_a_reader_sees_and_a_closed_handle_throws() {
        let (_dir, path) = scratch("file-flush.txt");
        let mut ctx = handling();
        let file = handle_on(&mut ctx, &path);
        on_handle(&mut ctx, nvs_core_io_file_flush::HELPER, file, &[])
            .expect("nothing written flushes");
        let text = OwnedValue::text("line one\n");
        on_handle(
            &mut ctx,
            nvs_core_io_file_write::HELPER,
            file,
            &[text.get()],
        )
        .expect("an open handle writes");
        drop(text);
        assert_eq!(std::fs::read(&path).expect("the file"), b"line one\n");
        for _ in 0..2 {
            on_handle(&mut ctx, nvs_core_io_file_flush::HELPER, file, &[])
                .expect("an open handle flushes");
            assert_eq!(std::fs::read(&path).expect("the file"), b"line one\n");
        }

        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, file, &[])
            .expect("an open handle closes");
        let closed = on_handle(&mut ctx, nvs_core_io_file_flush::HELPER, file, &[])
            .expect_err("a closed handle has nothing to flush");
        assert!(
            closed.contains(r"Core\IO\File::flush: this handle is closed"),
            "{closed}"
        );

        let_go(file);
        let _ = std::fs::remove_file(&path);
    }

    /// `Core\IO\File::lock` is exclusive and never waits: a second handle on the same file is
    /// refused at once while the first holds it, and takes it once the first closes. A lock on
    /// another file is not affected, and a closed handle throws naming the member.
    // covers: Core\IO\File::lock
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_file_lock_refuses_a_second_holder_until_the_first_closes() {
        let (_dir, path) = scratch("file-lock.txt");
        let (_dir, other) = scratch("file-lock-other.txt");
        let mut ctx = handling();
        let first = handle_on(&mut ctx, &path);
        let second = handle_on(&mut ctx, &path);
        let elsewhere = handle_on(&mut ctx, &other);

        on_handle(&mut ctx, nvs_core_io_file_lock::HELPER, first, &[]).expect("a free file locks");
        let busy = on_handle(&mut ctx, nvs_core_io_file_lock::HELPER, second, &[])
            .expect_err("two handles never hold one lock");
        assert!(
            busy.contains(r"Core\IO\File::lock: another handle already holds the lock on")
                && busy.contains(spelled(&path)),
            "{busy}"
        );
        on_handle(&mut ctx, nvs_core_io_file_lock::HELPER, elsewhere, &[])
            .expect("a lock on one file leaves another file free");

        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, first, &[]).expect("the holder closes");
        on_handle(&mut ctx, nvs_core_io_file_lock::HELPER, second, &[])
            .expect("closing the holder frees the lock");

        let closed = on_handle(&mut ctx, nvs_core_io_file_lock::HELPER, first, &[])
            .expect_err("a closed handle cannot lock");
        assert!(
            closed.contains(r"Core\IO\File::lock: this handle is closed"),
            "{closed}"
        );

        for file in [second, elsewhere] {
            on_handle(&mut ctx, nvs_core_io_file_close::HELPER, file, &[])
                .expect("an open handle closes");
        }
        for file in [first, second, elsewhere] {
            let_go(file);
        }
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&other);
    }

    /// A lock is free once its handle closes, even while another copy of the descriptor is
    /// open. A child that `Core\Process::spawn` is starting holds such a copy until it runs
    /// `exec`. The case makes that copy itself, so it does not depend on timing. It checks
    /// both ways a handle ends: `close`, and the end of the request that opened it.
    // covers: Core\IO\File::lock
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_file_lock_is_free_after_close_while_a_copy_of_the_descriptor_is_open() {
        let (_dir, path) = scratch("file-lock-copy.txt");
        let mut ctx = handling();
        let later = handle_on(&mut ctx, &path);

        // `close`.
        let holder = handle_on(&mut ctx, &path);
        on_handle(&mut ctx, nvs_core_io_file_lock::HELPER, holder, &[]).expect("a free file locks");
        let Ok((key, _)) = handle_of(holder, "lock") else {
            panic!("an open handle has a key");
        };
        let copy = ctx
            .open_file_mut(key)
            .expect("the handle is open")
            .expect("nothing was read ahead")
            .try_clone()
            .expect("the descriptor copies");
        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, holder, &[])
            .expect("the holder closes");
        on_handle(&mut ctx, nvs_core_io_file_lock::HELPER, later, &[])
            .expect("closing the holder frees the lock while a copy is open");
        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, later, &[]).expect("it closes");
        drop(copy);

        // The end of the request.
        let mut ending = handling();
        let held = handle_on(&mut ending, &path);
        on_handle(&mut ending, nvs_core_io_file_lock::HELPER, held, &[])
            .expect("the file is free again");
        let Ok((key, _)) = handle_of(held, "lock") else {
            panic!("an open handle has a key");
        };
        let copy = ending
            .open_file_mut(key)
            .expect("the handle is open")
            .expect("nothing was read ahead")
            .try_clone()
            .expect("the descriptor copies");
        let_go(held);
        drop(ending);
        let after = handle_on(&mut ctx, &path);
        on_handle(&mut ctx, nvs_core_io_file_lock::HELPER, after, &[])
            .expect("the end of the request frees the lock while a copy is open");
        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, after, &[]).expect("it closes");
        drop(copy);

        for file in [later, holder, after] {
            let_go(file);
        }
        let _ = std::fs::remove_file(&path);
    }

    /// `Core\IO\File::read(max)` on `handle`: the text it returned, or the message its
    /// refusal left in `ctx`.
    fn read_on(ctx: &mut nvs_runtime::Ctx, handle: Value, max: u64) -> Result<String, String> {
        let args = [handle, Value::uint(max)];
        let answered = nvs_runtime::call(nvs_core_io_file_read::HELPER, ctx, &args);
        let refusal = ctx.take_pending().map(std::borrow::Cow::into_owned);
        match answered {
            Ok(text) => {
                #[expect(unsafe_code, reason = "the case owns the string `read` returned")]
                let text = unsafe { OwnedValue::from_raw(text) };
                Ok(text
                    .get()
                    .as_text()
                    .expect("`read` returns a string")
                    .to_owned())
            }
            Err(_) => Err(refusal.expect("a non-zero status leaves its message in the context")),
        }
    }

    /// `Core\IO\File::read` ends on a whole character: a `$max` that falls inside `é` returns
    /// the text before it and leaves `é` for the next read, a `$max` smaller than the next
    /// character throws without moving the handle, and bytes that are not UTF-8 throw
    /// without moving it either. The end of the file is the empty string, every time. A
    /// read larger than the request can afford is refused by the member itself, before its
    /// buffer holds the file.
    // covers: Core\IO\File::read
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_file_read_never_cuts_a_character_and_a_refused_read_does_not_move() {
        let (_dir, path) = scratch("file-read.txt");
        std::fs::write(&path, "café au lait").expect("a scratch file");
        let mut ctx = handling();
        let file = handle_on(&mut ctx, &path);

        assert_eq!(read_on(&mut ctx, file, 4).as_deref(), Ok("caf"));
        let short = read_on(&mut ctx, file, 1).expect_err("`é` is two bytes");
        assert!(
            short.contains(r"Core\IO\File::read: the character here is longer than the 1 byte(s)"),
            "{short}"
        );
        assert_eq!(read_on(&mut ctx, file, 2).as_deref(), Ok("é"));
        assert_eq!(read_on(&mut ctx, file, 100).as_deref(), Ok(" au lait"));
        for _ in 0..2 {
            assert_eq!(read_on(&mut ctx, file, 100).as_deref(), Ok(""));
        }
        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, file, &[])
            .expect("an open handle closes");
        let closed = read_on(&mut ctx, file, 1).expect_err("a closed handle reads nothing");
        assert!(
            closed.contains(r"Core\IO\File::read: this handle is closed"),
            "{closed}"
        );
        let_go(file);

        std::fs::write(&path, b"ok\xffok").expect("a file that is not text");
        let file = handle_on(&mut ctx, &path);
        for _ in 0..2 {
            let refused = read_on(&mut ctx, file, 100).expect_err("0xFF is never UTF-8");
            assert!(refused.contains("not valid UTF-8"), "{refused}");
        }
        assert_eq!(read_on(&mut ctx, file, 2).as_deref(), Ok("ok"));
        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, file, &[])
            .expect("an open handle closes");
        let_go(file);

        std::fs::write(&path, "x".repeat(4 << 20)).expect("a file of four megabytes");
        let file = handle_on(&mut ctx, &path);
        ctx.set_memory_limit(1 << 20);
        let over = read_on(&mut ctx, file, u64::MAX).expect_err("the file is past the limit");
        assert!(over.contains("exceeded its memory limit"), "{over}");
        // The buffer is not on the balance, so where the handle stopped is what shows the
        // member asked in time: a member that read the whole file first stands at its end.
        // `tell` is itself refused past the limit, so the descriptor is asked directly.
        let (key, _) = handle_of(file, "tell").expect("a handle `open` built");
        let at = ctx
            .open_file_mut(key)
            .expect("the handle is still open")
            .expect("nothing was read ahead")
            .stream_position()
            .expect("an open file has a position");
        assert!(
            at <= 1 << 20,
            "the member read {at} bytes it could not afford"
        );
        // A request past its limit reaches no member, `close` included; ending it closes
        // the descriptor.
        let_go(file);
        drop(ctx);
        let _ = std::fs::remove_file(&path);
    }

    /// Each reader of an open file asks for the block its buffer grows into, not for the bytes
    /// it has. So a file larger than the request may hold ends the read at the memory limit.
    // covers: Core\IO\File::read
    // covers: Core\IO\File::readBytes
    // covers: Core\IO\File::readLine
    #[cfg_attr(miri, ignore = "reads megabytes 48 times")]
    #[test]
    fn a_reader_of_an_open_file_stops_at_the_memory_limit() {
        use crate::tests::limit::most_past_the_limit_in;

        let (_dir, path) = scratch("file-limit.txt");
        std::fs::write(&path, vec![b'x'; 6 << 20]).expect("a file of one long line");
        let past = |helper: nvs_runtime::Helper, rest: &[Value]| {
            most_past_the_limit_in(|ctx| {
                let key = ctx.hold_open_file(std::fs::File::open(&path).expect("the file opens"));
                let file = file_handle(key, Value::text("file-limit.txt"), Access::Read);
                let mut args = vec![file];
                args.extend_from_slice(rest);
                if let Ok(read) = nvs_runtime::call(helper, ctx, &args) {
                    let_go(read);
                }
                let_go(file);
            })
        };
        let text = past(nvs_core_io_file_read::HELPER, &[Value::uint(u64::MAX)]);
        let bytes = past(
            nvs_core_io_file_read_bytes::HELPER,
            &[Value::uint(u64::MAX)],
        );
        let line = past(nvs_core_io_file_read_line::HELPER, &[]);
        assert!(
            text < 1 << 20 && bytes < 1 << 20 && line < 1 << 20,
            "past the limit: `read` {text} bytes, `readBytes` {bytes}, `readLine` {line}"
        );
    }

    /// `Core\IO::lines` asks for the block its buffer grows into, not for the next read alone. So
    /// a file of one long line ends the walk at the memory limit.
    // covers: Core\IO::lines
    #[cfg_attr(miri, ignore = "reads megabytes 16 times")]
    #[test]
    fn a_long_line_of_a_file_stops_at_the_memory_limit() {
        use crate::tests::limit::most_past_the_limit_in;

        let (_dir, path) = scratch("lines-limit.txt");
        std::fs::write(&path, vec![b'x'; 12 << 20]).expect("a file of one long line");
        let past = most_past_the_limit_in(|ctx| {
            let key = ctx.hold_open_reader(Box::new(LineReader {
                file: std::fs::File::open(&path).expect("the file opens"),
                path: path.clone(),
                buffer: Vec::new(),
                start: 0,
                searched: 0,
                offset: 0,
                ended: false,
            }));
            if let Ok(Some(line)) = lines_step(ctx, key) {
                let_go(line);
            }
            drop(ctx.take_open_reader(key));
        });
        assert!(past < 1 << 20, "past the limit: {past} bytes");
    }

    /// The parsed `skip` patterns of `Core\IO::walk` ask the memory limit for their list.
    // covers: Core\IO::walk
    #[cfg_attr(miri, ignore = "parses many patterns 16 times")]
    #[test]
    fn a_long_skip_list_stops_at_the_memory_limit() {
        use crate::tests::limit::most_past_the_limit_in;

        let mut patterns = nvs_runtime::NvsArray::new();
        for _ in 0..70_000 {
            patterns.append(Value::text("a"));
        }
        let patterns = OwnedValue::from(patterns);
        let past = most_past_the_limit_in(|_| drop(skip_patterns(&patterns.get())));
        assert!(past < 64 << 10, "past the limit: {past} bytes");
    }

    /// A path longer than any system opens is refused before a member copies it, splits it into its
    /// folders or quotes it. Each of these paths has megabytes, as a visitor may send them.
    // covers: Core\IO::within
    // covers: Core\IO::exists
    // covers: Core\IO::walk
    #[cfg_attr(miri, ignore = "reads megabytes 144 times")]
    #[test]
    fn a_long_path_stops_before_it_is_copied() {
        use crate::tests::limit::most_past_the_limit_under;

        let config = crate::tests::granting("[capabilities.fs]\nread = true\nwrite = []\n");
        let (_dir, path) = scratch("long-path.txt");
        let base = path.parent().expect("a file has a folder");
        let base = OwnedValue::text(spelled(base));
        let no_patterns = OwnedValue::from(nvs_runtime::NvsArray::new());
        let mut past = Vec::new();
        for (what, text) in [
            ("many folders", "a/".repeat(1 << 20)),
            ("one name", "a".repeat(2 << 20)),
            ("an alias", format!("{}:b", "a".repeat(2 << 20))),
        ] {
            let inside = OwnedValue::text(&text);
            let whole = OwnedValue::text(&format!("/{text}"));
            past.push((
                "within",
                what,
                most_past_the_limit_under(
                    &config,
                    nvs_core_io_within::HELPER,
                    &[base.get(), inside.get()],
                ),
            ));
            past.push((
                "exists",
                what,
                most_past_the_limit_under(
                    &config,
                    nvs_core_io_exists::HELPER,
                    &[Value::int(0), whole.get()],
                ),
            ));
            past.push((
                "walk",
                what,
                most_past_the_limit_under(
                    &config,
                    nvs_core_io_walk::HELPER,
                    &[whole.get(), no_patterns.get()],
                ),
            ));
        }
        assert!(
            past.iter().all(|(_, _, past)| *past < 64 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// `Core\IO\File::readLine` on `handle`: the line it returned, `None` at the end of the
    /// file, or the message its refusal left in `ctx`.
    fn read_line_on(ctx: &mut nvs_runtime::Ctx, handle: Value) -> Result<Option<String>, String> {
        let answered = nvs_runtime::call(nvs_core_io_file_read_line::HELPER, ctx, &[handle]);
        let refusal = ctx.take_pending().map(std::borrow::Cow::into_owned);
        match answered {
            Ok(line) if line.tag() == Some(Tag::Null) => Ok(None),
            Ok(line) => {
                #[expect(unsafe_code, reason = "the case owns the string `readLine` returned")]
                let line = unsafe { OwnedValue::from_raw(line) };
                Ok(Some(
                    line.get()
                        .as_text()
                        .expect("`readLine` returns a string")
                        .to_owned(),
                ))
            }
            Err(_) => Err(refusal.expect("a non-zero status leaves its message in the context")),
        }
    }

    /// `Core\IO\File::readLine` takes a `\r\n` whose `\r` ends one chunk and whose `\n`
    /// starts the next as one terminator, and gives back the byte after a lone `\r` there. A
    /// line that is not UTF-8 throws and leaves the handle at its start, and a line longer
    /// than the request can afford is refused by the member itself, before its buffer holds
    /// the file.
    // covers: Core\IO\File::readLine
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_file_read_line_crosses_a_chunk_and_a_refused_line_does_not_move() {
        let (_dir, path) = scratch("file-read-line.txt");
        let before = "x".repeat(LINE_CHUNK - 1);
        std::fs::write(&path, format!("{before}\r\nnext\r{before}\ry\r")).expect("a scratch file");
        let mut ctx = handling();
        let file = handle_on(&mut ctx, &path);
        assert_eq!(read_line_on(&mut ctx, file), Ok(Some(before.clone())));
        assert_eq!(read_line_on(&mut ctx, file), Ok(Some("next".to_owned())));
        assert_eq!(read_line_on(&mut ctx, file), Ok(Some(before.clone())));
        assert_eq!(read_line_on(&mut ctx, file), Ok(Some("y".to_owned())));
        for _ in 0..2 {
            assert_eq!(read_line_on(&mut ctx, file), Ok(None));
        }
        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, file, &[])
            .expect("an open handle closes");
        let closed = read_line_on(&mut ctx, file).expect_err("a closed handle reads nothing");
        assert!(
            closed.contains(r"Core\IO\File::readLine: this handle is closed"),
            "{closed}"
        );
        let_go(file);

        std::fs::write(&path, b"ok\xff\r\nok").expect("a file that is not text");
        let file = handle_on(&mut ctx, &path);
        for _ in 0..2 {
            let refused = read_line_on(&mut ctx, file).expect_err("0xFF is never UTF-8");
            assert!(refused.contains("not valid UTF-8"), "{refused}");
        }
        on_handle(
            &mut ctx,
            nvs_core_io_file_seek::HELPER,
            file,
            &[Value::uint(5)],
        )
        .expect("a position inside the file");
        assert_eq!(read_line_on(&mut ctx, file), Ok(Some("ok".to_owned())));
        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, file, &[])
            .expect("an open handle closes");
        let_go(file);

        std::fs::write(&path, "x".repeat(4 << 20)).expect("a line of four megabytes");
        let file = handle_on(&mut ctx, &path);
        ctx.set_memory_limit(1 << 20);
        let over = read_line_on(&mut ctx, file).expect_err("the line is past the limit");
        assert!(over.contains("exceeded its memory limit"), "{over}");
        // The buffer is not on the balance, so where the descriptor stopped is what shows the
        // member asked in time: a member that read the whole line first stands at its end.
        // `tell` is itself refused past the limit, and it would give the unread bytes back,
        // so the descriptor is asked directly.
        let (key, _) = handle_of(file, "tell").expect("a handle `open` built");
        let at = ctx
            .open_file_ahead(key)
            .expect("the handle is still open")
            .0
            .stream_position()
            .expect("an open file has a position");
        assert!(
            at <= 1 << 20,
            "the member read {at} bytes of a line it could not afford"
        );
        // A request past its limit reaches no member, `close` included; ending it closes
        // the descriptor.
        let_go(file);
        drop(ctx);
        let _ = std::fs::remove_file(&path);
    }

    /// `Core\IO\File::readLine` reads past its line into the handle's buffer, and every other
    /// member still sees the position at the end of that line: `tell` reports it, `read` and
    /// `write` start there, and a `seek` back reads the line again.
    // covers: Core\IO\File::readLine
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn a_line_read_ahead_leaves_every_other_member_at_the_line_end() {
        let (_dir, path) = scratch("file-read-ahead.txt");
        std::fs::write(&path, "one\r\ntwo\nthree\nfour").expect("a scratch file");
        let mut ctx = handling();
        let file = handle_on(&mut ctx, &path);
        let tell = |ctx: &mut nvs_runtime::Ctx| {
            nvs_runtime::call(nvs_core_io_file_tell::HELPER, ctx, &[file])
                .expect("an open handle has a position")
                .as_uint()
        };
        assert_eq!(read_line_on(&mut ctx, file), Ok(Some("one".to_owned())));
        let (key, _) = handle_of(file, "readLine").expect("a handle `open` built");
        let (_, ahead) = ctx.open_file_ahead(key).expect("the handle is open");
        assert_eq!(
            ahead.pending(),
            "two\nthree\nfour".len(),
            "the rest was read ahead"
        );
        assert_eq!(tell(&mut ctx), Some(5));
        assert_eq!(read_on(&mut ctx, file, 3).as_deref(), Ok("two"));
        assert_eq!(read_line_on(&mut ctx, file), Ok(Some(String::new())));
        assert_eq!(read_line_on(&mut ctx, file), Ok(Some("three".to_owned())));
        let four = OwnedValue::text("FOUR");
        on_handle(
            &mut ctx,
            nvs_core_io_file_write::HELPER,
            file,
            &[four.get()],
        )
        .expect("the handle writes");
        drop(four);
        assert_eq!(read_line_on(&mut ctx, file), Ok(None));
        on_handle(
            &mut ctx,
            nvs_core_io_file_seek::HELPER,
            file,
            &[Value::uint(0)],
        )
        .expect("a position inside the file");
        assert_eq!(read_line_on(&mut ctx, file), Ok(Some("one".to_owned())));
        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, file, &[])
            .expect("an open handle closes");
        let_go(file);
        drop(ctx);
        assert_eq!(
            std::fs::read_to_string(&path).expect("the scratch file reads"),
            "one\r\ntwo\nthree\nFOUR",
            "the write landed where the last line ended"
        );
    }

    /// `Core\IO\File::write($data)` on `handle`: the count it returned, or the message its
    /// refusal left in `ctx`.
    fn write_on(ctx: &mut nvs_runtime::Ctx, handle: Value, data: &str) -> Result<u64, String> {
        let text = OwnedValue::text(data);
        let answered =
            nvs_runtime::call(nvs_core_io_file_write::HELPER, ctx, &[handle, text.get()]);
        let refusal = ctx.take_pending().map(std::borrow::Cow::into_owned);
        drop(text);
        match answered {
            Ok(count) => Ok(count.as_uint().expect("`write` returns a uint")),
            Err(_) => Err(refusal.expect("a non-zero status leaves its message in the context")),
        }
    }

    /// `Core\IO\File::write` returns every byte of `$data`, not every character, and an empty
    /// write returns 0 and moves nothing. A handle opened only for reading throws and leaves
    /// the file as it was, and a closed handle throws.
    // covers: Core\IO\File::write
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_file_write_counts_bytes_and_refuses_a_handle_that_cannot_write() {
        let (_dir, path) = scratch("file-write.txt");
        let mut ctx = handling();
        let file = handle_on(&mut ctx, &path);
        assert_eq!(write_on(&mut ctx, file, "café"), Ok(5));
        assert_eq!(write_on(&mut ctx, file, ""), Ok(0));
        assert_eq!(write_on(&mut ctx, file, " au lait"), Ok(8));
        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, file, &[])
            .expect("an open handle closes");
        let closed = write_on(&mut ctx, file, "x").expect_err("a closed handle writes nothing");
        assert!(
            closed.contains(r"Core\IO\File::write: this handle is closed"),
            "{closed}"
        );
        let_go(file);
        assert_eq!(
            std::fs::read_to_string(&path).as_deref().ok(),
            Some("café au lait")
        );

        let owned = [
            OwnedValue::text(spelled(&path)),
            OwnedValue::int(0),
            OwnedValue::int(0),
        ];
        let args = owned.each_ref().map(OwnedValue::get);
        let reader =
            nvs_runtime::call(nvs_core_io_open::HELPER, &mut ctx, &args).expect("a file opens");
        drop(owned);
        let refused = write_on(&mut ctx, reader, "lost").expect_err("a reader cannot write");
        assert!(refused.contains(r"Core\IO\File::write"), "{refused}");
        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, reader, &[])
            .expect("an open handle closes");
        let_go(reader);
        assert_eq!(
            std::fs::read_to_string(&path).as_deref().ok(),
            Some("café au lait")
        );
        let _ = std::fs::remove_file(&path);
    }

    /// `Core\IO\File::tell` on `handle`: the position it returned, or the message its
    /// refusal left in `ctx`.
    fn tell_on(ctx: &mut nvs_runtime::Ctx, handle: Value) -> Result<u64, String> {
        let answered = nvs_runtime::call(nvs_core_io_file_tell::HELPER, ctx, &[handle]);
        let refusal = ctx.take_pending().map(std::borrow::Cow::into_owned);
        match answered {
            Ok(at) => Ok(at.as_uint().expect("`tell` returns a uint")),
            Err(_) => Err(refusal.expect("a non-zero status leaves its message in the context")),
        }
    }

    /// `Core\IO\File::seek` counts from the start of the file whatever the handle's position
    /// was, so a read after it starts at that byte. An offset past the end is allowed: a read
    /// there returns the empty string, and a write there leaves zeroes in the gap. A closed
    /// handle throws.
    // covers: Core\IO\File::seek
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_file_seek_counts_from_the_start_and_may_pass_the_end() {
        let (_dir, path) = scratch("file-seek.txt");
        std::fs::write(&path, "café au lait").expect("a scratch file");
        let mut ctx = handling();
        let file = handle_on(&mut ctx, &path);
        on_handle(
            &mut ctx,
            nvs_core_io_file_seek::HELPER,
            file,
            &[Value::uint(6)],
        )
        .expect("a position inside the file");
        assert_eq!(read_on(&mut ctx, file, 2).as_deref(), Ok("au"));
        on_handle(
            &mut ctx,
            nvs_core_io_file_seek::HELPER,
            file,
            &[Value::uint(0)],
        )
        .expect("the start of the file");
        assert_eq!(read_on(&mut ctx, file, 3).as_deref(), Ok("caf"));
        on_handle(
            &mut ctx,
            nvs_core_io_file_seek::HELPER,
            file,
            &[Value::uint(20)],
        )
        .expect("a position past the end");
        assert_eq!(read_on(&mut ctx, file, 5).as_deref(), Ok(""));
        assert_eq!(write_on(&mut ctx, file, "!"), Ok(1));
        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, file, &[])
            .expect("an open handle closes");
        let closed = on_handle(
            &mut ctx,
            nvs_core_io_file_seek::HELPER,
            file,
            &[Value::uint(0)],
        )
        .expect_err("a closed handle has no position");
        assert!(
            closed.contains(r"Core\IO\File::seek: this handle is closed"),
            "{closed}"
        );
        let_go(file);
        let written = std::fs::read(&path).expect("the file is still there");
        assert_eq!(written.len(), 21);
        assert_eq!(&written[..13], "café au lait".as_bytes());
        assert!(written[13..20].iter().all(|byte| *byte == 0), "{written:?}");
        assert_eq!(written[20], b'!');
        let _ = std::fs::remove_file(&path);
    }

    /// `Core\IO\File::tell` returns bytes from the start of the file: 0 on a new handle, the
    /// byte count of what `read` and `write` touched after them, and exactly what `seek` set,
    /// past the end included. A closed handle throws.
    // covers: Core\IO\File::tell
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_file_tell_counts_bytes_from_the_start_and_agrees_with_seek() {
        let (_dir, path) = scratch("file-tell.txt");
        std::fs::write(&path, "café au lait").expect("a scratch file");
        let mut ctx = handling();
        let file = handle_on(&mut ctx, &path);
        assert_eq!(tell_on(&mut ctx, file), Ok(0));
        assert_eq!(read_on(&mut ctx, file, 5).as_deref(), Ok("café"));
        assert_eq!(tell_on(&mut ctx, file), Ok(5));
        assert_eq!(write_on(&mut ctx, file, "-"), Ok(1));
        assert_eq!(tell_on(&mut ctx, file), Ok(6));
        for at in [0, 13, u64::from(u32::MAX) + 1] {
            on_handle(
                &mut ctx,
                nvs_core_io_file_seek::HELPER,
                file,
                &[Value::uint(at)],
            )
            .expect("any offset from the start");
            assert_eq!(tell_on(&mut ctx, file), Ok(at));
        }
        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, file, &[])
            .expect("an open handle closes");
        let closed = tell_on(&mut ctx, file).expect_err("a closed handle has no position");
        assert!(
            closed.contains(r"Core\IO\File::tell: this handle is closed"),
            "{closed}"
        );
        let_go(file);
        let _ = std::fs::remove_file(&path);
    }

    /// `Core\IO\File::truncate` sets the length in both directions: a smaller size drops the
    /// tail and a larger one adds zeroes. The handle's position does not move, even when the
    /// new end is before it. A handle opened only for reading throws and leaves the file as
    /// it was, and a closed handle throws.
    // covers: Core\IO\File::truncate
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn core_io_file_truncate_sets_a_length_and_leaves_the_position() {
        let (_dir, path) = scratch("file-truncate.txt");
        std::fs::write(&path, "café au lait").expect("a scratch file");
        let mut ctx = handling();
        let file = handle_on(&mut ctx, &path);
        on_handle(
            &mut ctx,
            nvs_core_io_file_seek::HELPER,
            file,
            &[Value::uint(10)],
        )
        .expect("a position inside the file");
        on_handle(
            &mut ctx,
            nvs_core_io_file_truncate::HELPER,
            file,
            &[Value::uint(5)],
        )
        .expect("a shorter length");
        assert_eq!(
            std::fs::read(&path).ok().as_deref(),
            Some("café".as_bytes())
        );
        assert_eq!(tell_on(&mut ctx, file), Ok(10));
        on_handle(
            &mut ctx,
            nvs_core_io_file_truncate::HELPER,
            file,
            &[Value::uint(8)],
        )
        .expect("a longer length");
        assert_eq!(
            std::fs::read(&path).ok().as_deref(),
            Some(&b"caf\xc3\xa9\0\0\0"[..])
        );
        on_handle(
            &mut ctx,
            nvs_core_io_file_truncate::HELPER,
            file,
            &[Value::uint(0)],
        )
        .expect("an empty file");
        assert_eq!(std::fs::read(&path).map(|bytes| bytes.len()).ok(), Some(0));
        assert_eq!(tell_on(&mut ctx, file), Ok(10));
        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, file, &[])
            .expect("an open handle closes");
        let closed = on_handle(
            &mut ctx,
            nvs_core_io_file_truncate::HELPER,
            file,
            &[Value::uint(0)],
        )
        .expect_err("a closed handle resizes nothing");
        assert!(
            closed.contains(r"Core\IO\File::truncate: this handle is closed"),
            "{closed}"
        );
        let_go(file);

        std::fs::write(&path, "kept").expect("a scratch file");
        let owned = [
            OwnedValue::text(spelled(&path)),
            OwnedValue::int(0),
            OwnedValue::int(0),
        ];
        let args = owned.each_ref().map(OwnedValue::get);
        let reader =
            nvs_runtime::call(nvs_core_io_open::HELPER, &mut ctx, &args).expect("a file opens");
        drop(owned);
        let refused = on_handle(
            &mut ctx,
            nvs_core_io_file_truncate::HELPER,
            reader,
            &[Value::uint(0)],
        )
        .expect_err("a reader cannot resize");
        assert!(refused.contains(r"Core\IO\File::truncate"), "{refused}");
        on_handle(&mut ctx, nvs_core_io_file_close::HELPER, reader, &[])
            .expect("an open handle closes");
        let_go(reader);
        assert_eq!(std::fs::read_to_string(&path).as_deref().ok(), Some("kept"));
        let _ = std::fs::remove_file(&path);
    }

    /// The octets a returned `bytes` value has, released.
    fn octets_of(value: Value) -> Vec<u8> {
        #[expect(unsafe_code, reason = "the case owns the value the member returned")]
        let value = unsafe { OwnedValue::from_raw(value) };
        value
            .get()
            .as_bytes()
            .expect("the member returns `bytes`")
            .to_vec()
    }

    /// `Core\IO\File::readBytes(max)` on `handle`: the octets it returned.
    fn read_bytes_on(ctx: &mut nvs_runtime::Ctx, handle: Value, max: u64) -> Vec<u8> {
        let args = [handle, Value::uint(max)];
        octets_of(
            nvs_runtime::call(nvs_core_io_file_read_bytes::HELPER, ctx, &args)
                .expect("`readBytes` reads"),
        )
    }

    /// `Core\IO\File::readBytes` gives a file's octets as they are, a PNG
    /// signature and two bytes that are not UTF-8 included, and moves the
    /// handle past exactly what it gave.
    // covers: Core\IO\File::readBytes
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn file_read_bytes_gives_octets_that_are_not_utf8_as_they_are() {
        let (_dir, path) = scratch("binary.bin");
        std::fs::write(&path, b"\x89PNG\r\n\x1a\n\xff\xfe").expect("the case writes its file");
        let mut ctx = handling();
        let handle = handle_on(&mut ctx, &path);
        assert_eq!(read_bytes_on(&mut ctx, handle, 4), b"\x89PNG");
        assert_eq!(read_bytes_on(&mut ctx, handle, 100), b"\r\n\x1a\n\xff\xfe");
        let_go(handle);
    }

    /// At the end of the file `readBytes` gives empty `bytes`, and goes on
    /// giving them.
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn file_read_bytes_gives_empty_bytes_at_the_end() {
        let (_dir, path) = scratch("two.bin");
        std::fs::write(&path, b"ab").expect("the case writes its file");
        let mut ctx = handling();
        let handle = handle_on(&mut ctx, &path);
        assert_eq!(read_bytes_on(&mut ctx, handle, 2), b"ab");
        assert!(read_bytes_on(&mut ctx, handle, 8).is_empty());
        assert!(read_bytes_on(&mut ctx, handle, 8).is_empty());
        let_go(handle);
    }

    /// `Core\IO::readBytes` gives a whole file larger than one read chunk,
    /// every byte value included.
    // covers: Core\IO::readBytes
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn io_read_bytes_reads_a_whole_binary_file() {
        let (_dir, path) = scratch("whole.bin");
        let content: Vec<u8> = (0..=255u8).cycle().take(3 * 64 * 1024 + 7).collect();
        std::fs::write(&path, &content).expect("the case writes its file");
        let mut ctx = reading("1MiB");
        let read = call_sited_read(nvs_core_io_read_bytes::HELPER, &mut ctx, &[spelled(&path)])
            .expect("`readBytes` reads a granted file");
        assert_eq!(octets_of(read), content);
    }

    /// `Core\IO::write` and `Core\IO::append` take `bytes` and write them as
    /// they are, and `append` still takes a `string` after them.
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn io_write_and_append_take_bytes() {
        let (_dir, path) = scratch("written.bin");
        let mut ctx = writing();
        let target = OwnedValue::text(spelled(&path));
        let first = OwnedValue::bytes(nvs_runtime::NvsStr::new(b"\x00\xff"));
        let site = Value::int(0);
        nvs_runtime::call(
            nvs_core_io_write::HELPER,
            &mut ctx,
            &[target.get(), first.get(), site],
        )
        .expect("`write` writes");
        let more = OwnedValue::bytes(nvs_runtime::NvsStr::new(b"\x01"));
        nvs_runtime::call(
            nvs_core_io_append::HELPER,
            &mut ctx,
            &[target.get(), more.get(), site],
        )
        .expect("`append` adds");
        let text = OwnedValue::text("z");
        nvs_runtime::call(
            nvs_core_io_append::HELPER,
            &mut ctx,
            &[target.get(), text.get(), site],
        )
        .expect("`append` adds");
        assert_eq!(
            std::fs::read(&path).expect("the file exists"),
            b"\x00\xff\x01z"
        );
        drop([target, first, more, text]);
    }

    /// A `write` in a recorded request files one `file` event under the member's name.
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn a_recorded_file_write_files_one_file_event() {
        let (_dir, path) = scratch("recorded.txt");
        let mut ctx = writing();
        ctx.set_debug_flags(nvs_runtime::DebugFlags::TRACE);
        let mut sites = nvs_runtime::QuerySites::new();
        sites.push("shop.nvs", 4, "aa");
        ctx.set_query_sites(std::sync::Arc::new(sites));
        let target = OwnedValue::text(spelled(&path));
        let content = OwnedValue::text("recorded");

        nvs_runtime::call(
            nvs_core_io_write::HELPER,
            &mut ctx,
            &[target.get(), content.get(), Value::int(1)],
        )
        .expect("`fs.write` is granted everywhere");

        let filed = ctx
            .trace()
            .iter()
            .filter(|event| {
                event.kind == nvs_runtime::TraceKind::File && event.callee == r"Core\IO::write"
            })
            .count();
        assert_eq!(
            filed, 1,
            "the write files one `file` event named after the member"
        );

        drop(target);
        drop(content);
        let _ = std::fs::remove_file(&path);
    }

    /// Every text read of a file that is not UTF-8 throws a message that
    /// names the read giving the octets as they are.
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn a_text_read_of_a_binary_file_names_read_bytes() {
        let (_dir, path) = scratch("image.bin");
        std::fs::write(&path, b"\x89PNG\xff").expect("the case writes its file");
        let mut ctx = reading("1MiB");
        let whole = read_under(&mut ctx, &path).expect_err("`read` of a file that is not text");
        assert!(
            whole.contains("from byte 0") && whole.contains("Core\\IO::readBytes"),
            "{whole}"
        );

        let lines = lined(&mut ctx, &path).expect_err("`lines` of a file that is not text");
        assert!(lines.contains("Core\\IO::readBytes"), "{lines}");

        let mut ctx = handling();
        let handle = handle_on(&mut ctx, &path);
        let piece =
            read_on(&mut ctx, handle, 5).expect_err("`File::read` of octets that are not text");
        assert!(piece.contains("`readBytes`"), "{piece}");
        let_go(handle);
    }

    /// A line of several reads is searched once: after each read the search
    /// goes on where it stopped. Only a `\r` at the end of the bytes read is
    /// looked at again, and a `\r\n` that two reads split is one ending.
    // covers: Core\IO::lines
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn a_long_line_is_searched_once_however_many_reads_it_takes() {
        let (_dir, path) = scratch("long-line.txt");
        let first = "x".repeat(LINES_CHUNK - 1);
        let second = "y".repeat(3 * LINES_CHUNK);
        std::fs::write(&path, format!("{first}\r\n{second}\rz")).expect("the case writes its file");
        let ctx = reading("64M");
        let mut reader = LineReader {
            file: nvs_runtime::capability::open_read(&ctx, &path, LINES_MEMBER)
                .expect("the scratch file opens"),
            path,
            buffer: Vec::new(),
            start: 0,
            searched: 0,
            offset: 0,
            ended: false,
        };
        let (mut lines, mut waits) = (Vec::new(), 0);
        loop {
            match reader.held_line() {
                Ok(Some(line)) => {
                    lines.push(line.as_text().expect("a line is a string").to_owned());
                    let_go(line);
                    assert_eq!(reader.searched, 0, "the next line is not searched yet");
                }
                Ok(None) if reader.ended => break,
                Ok(None) => {
                    let held = &reader.buffer[reader.start..];
                    let waiting = usize::from(held.last() == Some(&b'\r'));
                    assert_eq!(
                        reader.searched,
                        held.len() - waiting,
                        "all of it is searched"
                    );
                    waits += 1;
                    assert!(reader.fill(0).is_ok(), "the file reads");
                }
                Err(_) => panic!("each line is text"),
            }
        }
        assert_eq!(lines, [first, second, "z".to_owned()]);
        assert!(waits > 4, "the long line took {waits} reads");
    }

    /// A line longer than the bytes read stops at the request's deadline, and
    /// the file is closed after it. A line that is already read is still given.
    // covers: Core\IO::lines
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn a_long_line_stops_at_an_expired_deadline() {
        let (_dir, path) = scratch("deadline-line.txt");
        let long = "x".repeat(5 * LINES_CHUNK);
        std::fs::write(&path, format!("one\ntwo\n{long}")).expect("the case writes its file");
        let mut ctx = reading("64M");
        let owned = [
            OwnedValue::int(0),
            OwnedValue::text(spelled(&path)),
            OwnedValue::int(0),
        ];
        let args = owned.each_ref().map(OwnedValue::get);
        let read = nvs_runtime::call(nvs_core_io_lines::HELPER, &mut ctx, &args)
            .expect("the file is there");
        let key = lines_reader_key(read);
        for _ in 0..2 {
            let more = lines_advance(&mut ctx, read).expect("a line");
            assert_eq!(more.as_bool(), Some(true));
            ctx.expire_deadline();
        }
        match lines_advance(&mut ctx, read) {
            Err(Fault::Fatal(message)) => assert!(message.contains(LINES_MEMBER), "{message}"),
            other => panic!("the long line ended with {other:?}"),
        }
        assert!(
            ctx.open_reader_mut(key).is_none(),
            "the stop closed the file"
        );
        ctx.enter(|| let_go(read));
    }

    /// A handle opened with `Write` or with `Append` and given to a reader
    /// throws the same `LogicError` naming its mode, before anything is read.
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn a_write_only_file_given_to_a_reader_throws_one_logic_error() {
        let (_dir, path) = scratch("write-only.bin");
        let mut ctx = handling();
        for (mode, name) in [(1, "FileMode::Write"), (2, "FileMode::Append")] {
            let owned = [
                OwnedValue::text(spelled(&path)),
                OwnedValue::int(mode),
                OwnedValue::int(0),
            ];
            let args = owned.each_ref().map(OwnedValue::get);
            let handle = nvs_runtime::call(nvs_core_io_open::HELPER, &mut ctx, &args)
                .expect("a scratch file opens");
            let made =
                crate::byte_source::ByteSource::from_arg(&mut ctx, handle, "Core\\Csv::rows");
            match made {
                Err(Fault::Thrown(ThrownClass::Logic, message)) => {
                    assert!(message.contains(name), "{message}");
                }
                Err(other) => panic!("a write-only handle threw {other:?}"),
                Ok(_) => panic!("a write-only handle became a source"),
            }
            let_go(handle);
            drop(owned);
        }
    }
}
