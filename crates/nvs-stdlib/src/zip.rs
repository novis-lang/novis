//! `Core\Zip` — the archive class: what an archive is allowed to
//! contain, decided when it is *read* and not when a program gets around to
//! writing it somewhere. This module reads. `write.rs` beside it writes an
//! archive as a stream to a file or to the browser, through the same name
//! predicate the reader judges with
//! (`rule:core-classes/zip-is-written-as-a-stream`).
//!
//! **Why this is Tier 0 rather than an extension.** A `../` entry, an
//! absolute-path entry and a symlink entry are the three ways an archive
//! written by an attacker reaches a file the program never named, and a
//! decompression bomb is the fourth thing an archive can do to a server. All
//! four are *policy*, and policy must be non-optional
//! (`rule:core-api/tier-roster`), so
//! the class that reads an archive is always present and there is no
//! configuration, argument or extension that turns one of the four off.
//!
//! **The refusals happen in the reader, which is the whole design.** PHP's
//! shape — `ZipArchive::open` answers a handle, `statIndex` hands out whatever
//! name the archive claimed, and `extractTo` is where somebody remembers to
//! check — makes safety a thing each caller does, and a caller that walks the
//! entries itself opts out of it by writing ordinary code. Here there is no
//! entry to walk that [`directory`] has not already judged: `entries` and
//! `read` both go through it, so a hostile entry has no spelling that reaches
//! a program at all. What is refused is refused for the whole archive rather
//! than skipped, because an archive carrying one traversing entry is not a
//! well-meaning archive with a bad row in it.
//!
//! **A name is judged by `Core\Path`'s grammar and never a second one.** The
//! absolute test is [`crate::path::parse`]'s own — a leading separator, or a
//! drive — on every platform in both directions, which is that module's "one
//! grammar everywhere". A copy of the predicate here would be a second
//! implementation of a comparison `rule:security/path-scope-canonicalise-then-prefix`
//! says there is exactly one of, and the way one of the two ends up accepting
//! something the other refuses.
//!
//! **The bomb is `Core\Compress`'s bound and not a second rule.**
//! [`crate::compress::Bound`] is the one arithmetic —
//! `min(input × ratio, ceiling)`, lowerable by a call and raisable by nobody —
//! and `rule:core-classes/decompression-bound` is stated once for both
//! classes. What is local here is only the read loop, so a refusal can say
//! `Core\Zip` and name the entry it stopped at; the numbers it compares
//! against are [`Bound::within`]'s and the operator's `[limits]`. Charging it
//! *across* the archive as well as per entry is [`Budget`], which hands each
//! entry a bound whose ceiling is what the archive has left — the same
//! arithmetic one level up rather than a second rule for the level above.
//!
//! **Extraction resolves before it creates, one level at a time.** Every
//! directory [`extract`](CLASS) needs is created and then resolved, and the
//! resolution is compared against the destination before anything is created
//! inside it — so a link planted between two entries is found at the level it
//! sits at and refused, rather than followed. That order is
//! `rule:security/path-scope-canonicalise-then-prefix`'s and is the opposite of
//! checking the name the archive wrote, which is a comparison against a string
//! the filesystem was never asked about. The file itself is created
//! exclusively: an entry whose name is already taken refuses rather than
//! overwriting, because what is already there may be a link somebody else wrote
//! and following it is the escape this paragraph exists to stop. A link planted
//! after a level's comparison is refused by the door that creates the next
//! level or the file, which opens every level from the handle above it and
//! follows no link (`rule:security/writes-open-beneath-a-handle`).
//!
//! **That order costs time quadratic in a folder's depth, so the depth is
//! bounded.** Resolving a level walks every level above it, and so does each
//! door's own walk from the root. So the reader refuses a name nesting more
//! than [`MAX_FOLDERS`] folders, which makes one entry's cost a constant and an
//! archive's linear in its size.
//!
//! **An extraction that refuses part way leaves the files it finished, and no
//! file cut off under an entry's name.** The refusals that are about the
//! archive all happen in [`directory`] before a directory is created, so what
//! can stop a call mid-way is the bound running out, a wrong CRC-32, the
//! deadline or the disk. Each entry is written a block at a time into a part
//! file, `<name>.<16 hex>.part`, created exclusively beside its target, and
//! renamed to the entry's name by [`nvs_runtime::capability::rename_new`] only
//! once the whole entry decoded and its CRC-32 matched. That rename never
//! replaces a name already there, so it refuses what the exclusive create
//! refused before it. On any failure the call removes its own part file, a name
//! it made a moment ago and never one the archive wrote. A truncated file that
//! looks complete is the failure `rule:core-classes/decompression-bound` exists
//! to prevent, so a streamed write may not leave one. The files of entries that
//! finished stay: an unwind over them is a second walk over paths that may have
//! changed again, and a caller that wants an all-or-nothing extraction has one,
//! an empty directory of its own to extract into.
//!
//! **Every refusal about the archive is a `ParseError` and never an `IOError`.** A hostile
//! archive and a failing disk are different questions, and a caller that
//! cannot tell them apart retries the one it should have refused.
//!
//! **Zip64 is read from the records that carry it.** An archive past 4 GiB or
//! past 65535 entries writes `0xFFFFFFFF` in the size and offset fields this
//! reader walks, puts the real values in a zip64 extra field on each record,
//! and hands its entry count and its directory's offset to a zip64 end record
//! that a locator in front of the ordinary end record points at. Both are
//! read, so such an archive is read rather than refused as malformed, and one
//! whose narrow field is the sentinel while the wide record it names is absent
//! is refused rather than walked from the sentinel itself. The bound is still
//! measured as the output grows rather than taken from either header, so
//! nothing here trusts a claimed size whichever record wrote it.
//!
//! **An entry's octets are checked against the CRC-32 the archive recorded**,
//! on the one route every member reads through, so a corrupt entry is refused
//! rather than answered or written. There is no argument that turns it off,
//! for the reason the four refusals have none, and it costs one pass over
//! output already in hand next to the decompression that produced it. A
//! *stored* entry is the half this catches: a deflate stream that has been
//! corrupted already fails to decode.
//!
//! **The archive is read by ranges, from every `Core\Bytes::Source`**
//! (`rule:core-api/a-member-takes-the-source-the-program-holds`). [`Archive`]
//! borrows a `bytes` value directly, and reads a file, an upload part or a
//! body stream through [`ByteSource::range`]: the end record from the last
//! bytes, the directory one window at a time, and each entry's compressed
//! octets one piece at a time through [`Archive::piece`]. A range that comes back
//! short is a `ParseError` naming the entry, so a file cut or changed while it
//! is read is refused and never a slice panic.
//!
//! **What this spends** (`rule:programs/memory-priority`): `read` holds one
//! entry's output, bounded by `[limits] max_decompressed` and attributable to
//! the request that asked for it. `extract` holds no entry: it decodes into one
//! [`BLOCK`] of 64 KiB and writes it to the entry's part file, so what it holds
//! is that block and the inflater's state whatever an entry's size. Its output
//! lands on the disk, and `[limits] max_decompressed_streamed` bounds the
//! whole call's total, a number the operator chose. `stream` holds the same
//! for as long as its walk lives, plus the chunk it last gave, and the same
//! key bounds its one entry ([`CHUNKS`] has the measured figure). A source that is not
//! `bytes` adds one directory window and one compressed piece, each about
//! [`READ_CHUNK`] bytes. The central directory
//! is walked into a `Vec` of entries whose size is the archive's own entry
//! count, and then a set of the names borrowed from those entries — one pointer
//! and length per entry, dropped when the check ends — which is what keeps the
//! repeated-name refusal one lookup per entry rather than a scan of every entry
//! before it. [`refuse_overlap`] then holds 16 bytes per entry while it sorts
//! where each one lies. Nothing holds the
//! decompressed archive. Zip64 adds no allocation to that — the wide values land in the
//! fields the narrow ones would have, and what a zip64 archive costs over a
//! narrow one is a bounded walk of one record's extra area per entry — and the
//! CRC is a rolling checksum over octets already held.

use std::borrow::Cow;
use std::collections::HashSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use nvs_runtime::budget::affords_growth;
use nvs_runtime::{Ctx, Fault, NvsArray, NvsStr, OwnedValue, ThrownClass, Value};

use crate::byte_source::{ByteSource, READ_CHUNK};
use crate::compress::{Bound, DEFAULT_MAX_BYTES, DEFAULT_MAX_RATIO, DEFAULT_MAX_STREAMED_BYTES};
use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreTy, ErrorDoc, MethodDoc, ParamDoc, Qual, TextOrigin,
};

pub(crate) mod write;

/// [`crate::fuzz`]'s door to the private reader of this module.
#[path = "fuzz/zip.rs"]
pub(crate) mod fuzz_door;

pub(crate) use write::{WRITER, WRITER_NAME, free_writer};

// ============================================================================
// Registration — this class's rows, and where its symbols live
// ============================================================================

/// `Core\Zip`'s fully-qualified name, written once so the registry row and
/// every message quoting it cannot drift apart.
pub(crate) const NAME: &str = r"Core\Zip";

/// `Core\Zip::extract`'s member name, as the capability doors and their
/// refusals both spell it.
const EXTRACT: &str = r"Core\Zip::extract";

/// `Core\Zip::entries`'s member name, as a read of its source names it.
const ENTRIES: &str = r"Core\Zip::entries";

/// `Core\Zip::read`'s member name, as a read of its source names it.
const READ: &str = r"Core\Zip::read";

/// `Core\Zip::stream`'s member name, as a read of its source and the walk's
/// deadline name it.
const STREAM: &str = r"Core\Zip::stream";

/// `Core\Zip\Chunks`' fully-qualified name: the walk `stream` returns.
pub(crate) const CHUNKS_NAME: &str = r"Core\Zip\Chunks";

/// The symbols behind the walk's `iterate()`, `advance()` and `current()`,
/// reached by name through [`crate::instance`]'s dispatch roster rather than
/// registered as members.
pub(crate) const CHUNKS_ITERATE_SYMBOL: &str = "nvs_core_zip_chunks_iterate";
/// See [`CHUNKS_ITERATE_SYMBOL`].
pub(crate) const CHUNKS_ADVANCE_SYMBOL: &str = "nvs_core_zip_chunks_advance";
/// See [`CHUNKS_ITERATE_SYMBOL`].
pub(crate) const CHUNKS_CURRENT_SYMBOL: &str = "nvs_core_zip_chunks_current";

/// [`CHUNKS`]' first slot: the key [`nvs_runtime::Ctx::hold_open_reader`]
/// filed the walk's [`Streaming`] under, and `0` once the walk has ended.
const CHUNKS_READER_AT: usize = 0;
/// [`CHUNKS`]' second slot: the archive, with a reference of its own. Every
/// step reads it, and the end of the walk clears it.
const CHUNKS_ARCHIVE_AT: usize = 1;
/// [`CHUNKS`]' third slot: the chunk the last `advance()` gave, `null` before
/// the first one and after the last.
const CHUNKS_CHUNK_AT: usize = 2;

/// An archive, as every member takes it
/// (`rule:core-api/a-member-takes-the-source-the-program-holds`). Its bytes are
/// [`Qual::Neutral`], because every name and every entry a member returns is
/// `tainted` whatever the archive was.
const SOURCE: CoreTy = CoreTy::Alias(
    r"Core\Bytes::Source",
    &CoreTy::Union(&[
        CoreTy::Blob(Qual::Neutral),
        CoreTy::Instance(crate::io::FILE_NAME),
        CoreTy::Instance(crate::request::PART_NAME),
        CoreTy::Instance(crate::request::BODY_STREAM_NAME),
    ]),
);

/// `Core\Zip`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Reads and writes zip archives. `entries` lists the names in an archive. `read` \
            returns one small file, such as a `config.json`, and has it all in memory. `stream` \
            returns one file in chunks of 64 KiB, so use it for a large file. `extract` writes the \
            files into a folder, one block at a time. Every archive is checked before any name or \
            file is returned. An archive with an unsafe name, such as `../config.php`, throws a \
            `ParseError`. `createForFile` and `createForDownload` return a `Core\\Zip\\Writer`. \
            It writes each file into the archive as it reads it.",
};

/// `Core\Zip`'s registry rows — the listing and the read, both of them through
/// the one reader that judges an entry before a program sees it.
///
/// The archive class, beside the codec class whose bound it applies and
/// the detection class. Tier 0 for the
/// reason both of those are: a `../` entry, an absolute-path entry, a
/// symlink entry and a bomb are what an archive is *allowed* to contain,
/// which is policy — and [`crate::zip`] owns why the refusals live in the
/// reader rather than in an extraction a caller can decline to use.
// rank: 1130
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "entries",
            names: &["archive"],
            params: &[SOURCE],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::TaintedStr),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_zip_entries",
            doc: Some(&ENTRIES_DOC),
        },
        CoreMethod {
            name: "read",
            names: &["archive", "name", "maxBytes", "maxRatio"],
            params: &[
                SOURCE,
                CoreTy::Text(Qual::Neutral),
                CoreTy::Uint,
                CoreTy::Uint,
            ],
            defaults: &[
                Const::Uint(DEFAULT_MAX_BYTES),
                Const::Uint(DEFAULT_MAX_RATIO),
            ],
            return_ty: CoreTy::TaintedBytes,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_zip_read",
            doc: Some(&READ_DOC),
        },
        CoreMethod {
            name: "stream",
            names: &["archive", "name", "maxBytes", "maxRatio"],
            params: &[
                SOURCE,
                CoreTy::Text(Qual::Neutral),
                CoreTy::Uint,
                CoreTy::Uint,
            ],
            defaults: &[
                Const::Uint(DEFAULT_MAX_STREAMED_BYTES),
                Const::Uint(DEFAULT_MAX_RATIO),
            ],
            return_ty: CoreTy::Instance(CHUNKS_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_zip_stream",
            doc: Some(&STREAM_DOC),
        },
        CoreMethod {
            name: "extract",
            names: &["archive", "destination", "maxBytes", "maxRatio"],
            params: &[SOURCE, CoreTy::Path(Qual::Sink), CoreTy::Uint, CoreTy::Uint],
            defaults: &[
                Const::Uint(DEFAULT_MAX_STREAMED_BYTES),
                Const::Uint(DEFAULT_MAX_RATIO),
            ],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_zip_extract",
            doc: Some(&EXTRACT_DOC),
        },
        write::CREATE_FOR_FILE_ROW,
        write::CREATE_FOR_DOWNLOAD_ROW,
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Zip::entries`'s reference card — `rule:core-api/reference-card`.
const ENTRIES_DOC: MethodDoc = MethodDoc {
    short: "Returns the names of the files and folders in a zip archive, in the order the archive \
            stores them. The whole list of files is checked first. If one file or folder is \
            unsafe, it throws an error and returns no names.",
    params: &[ParamDoc {
        name: "archive",
        desc: "The archive. It can be `bytes`, an open `Core\\IO\\File`, an uploaded \
               `Core\\Request\\Part` or a `Core\\Request\\BodyStream`. No file in \
               it is unpacked. Only the list of files at the end of the archive is used. An open \
               file is read in small pieces. An uploaded file or a request body is read into \
               memory as a whole.",
        shape: &[],
    }],
    ret: "One `tainted string` per file or folder. Tainted means that the value came from outside \
          the program. The names are always tainted, also when the archive is `bytes` that your \
          program created. Check a name before you use it.",
    errors: &[ErrorDoc {
        error: "ParseError",
        desc: "`$archive` is not a valid zip archive, or a file or folder in it is unsafe. An \
               absolute path, a drive such as `C:` and a `..` folder are unsafe. So are a `.` \
               folder, as in `./a.txt`, and two slashes in a row, as in `a//b.txt`. A path with \
               more than 64 folders is unsafe, and so is a name with a control character. A \
               symbolic link (a file that points to another file) is unsafe. Two files with the \
               same name are unsafe. So are two files whose content is stored in the same place \
               in the archive.",
    }],
};

/// `Core\Zip::read`'s reference card — `rule:core-api/reference-card`.
const READ_DOC: MethodDoc = MethodDoc {
    short: "Returns the decompressed bytes of one entry. **The output has a size limit that \
            cannot be switched off.**",
    params: &[
        ParamDoc {
            name: "archive",
            desc: "The archive, as `bytes` or any source `entries` takes. It is checked the same \
                   way as in `entries`. An unsafe entry anywhere in the archive makes this call \
                   throw too, whichever entry you read.",
            shape: &[],
        },
        ParamDoc {
            name: "name",
            desc: "The entry to read. It is compared with the names in the archive exactly, and it \
                   is never treated as a path. A name that `entries` returned works as it is.",
            shape: &[],
        },
        ParamDoc {
            name: "maxBytes",
            desc: "The largest output this call may produce, in bytes. The value you pass can be \
                   lower than `[limits] max_decompressed`, but not higher. `0` means zero bytes, not \
                   unlimited. To read an entry larger than `[limits] max_decompressed`, use \
                   `Core\\Zip::stream`.",
            shape: &[],
        },
        ParamDoc {
            name: "maxRatio",
            desc: "The largest output per byte of the compressed entry. This is the second part of \
                   the size limit, because a zip bomb is small before it is decompressed.",
            shape: &[],
        },
    ],
    ret: "All the bytes of the entry. The result is never cut short. An entry larger than either \
          limit throws an error. The bytes are `tainted`, because somebody else wrote the \
          archive.",
    errors: &[ErrorDoc {
        error: "ParseError",
        desc: "Every case where `entries` throws. It is also thrown when no entry has that name, \
               or the entry uses a compression method this class cannot read. Other causes are a \
               broken compressed stream, a wrong CRC-32, or output above either limit. When the \
               size limit stops the read, the message names `stream`.",
    }],
};

/// `Core\Zip::stream`'s reference card — `rule:core-api/reference-card`.
const STREAM_DOC: MethodDoc = MethodDoc {
    short: "Returns one entry of an archive as chunks of at most 64 KiB. Use it in a `foreach` \
            loop, or pass it to a method that takes chunks, such as `Core\\IO::writeStream`. \
            Only one chunk is in memory at a time, so the entry may be larger than the memory \
            limit.",
    params: &[
        ParamDoc {
            name: "archive",
            desc: "The archive, as `bytes` or any source `entries` takes. It is checked the same \
                   way as in `entries`, before this call returns. If any entry has an unsafe \
                   name, such as `../config.php`, this call throws, whichever entry you read.",
            shape: &[],
        },
        ParamDoc {
            name: "name",
            desc: "The entry to read. It is compared with the names in the archive exactly, and it \
                   is never treated as a path. A name that `entries` returned works as it is.",
            shape: &[],
        },
        ParamDoc {
            name: "maxBytes",
            desc: "The largest output of the entry, in bytes. The default is 1 GiB. It can be \
                   lower than `[limits] max_decompressed_streamed`, but not higher. `0` means \
                   zero bytes, not unlimited.",
            shape: &[],
        },
        ParamDoc {
            name: "maxRatio",
            desc: "The largest output per byte of the compressed entry. This is the second part of \
                   the size limit, because a zip bomb is small before it is decompressed.",
            shape: &[],
        },
    ],
    ret: "The chunks of the entry. Each chunk is decompressed when your loop reads it. The \
          chunks are `tainted bytes`, like the result of `read`, because somebody else wrote the \
          archive.",
    errors: &[ErrorDoc {
        error: "ParseError",
        desc: "`stream` throws it in every case where `entries` throws, and when no entry has \
               that name. Your loop throws it when the compressed data is broken. It also throws \
               it when the output passes either limit. The last step of the loop throws it when \
               the CRC-32 checksum of the entry is wrong. Your loop has then received every \
               earlier chunk. Use `extract` when a file must be complete before anybody reads it.",
    }],
};

/// `Core\Zip\Chunks`' own card — `rule:core-api/reference-card`.
const CHUNKS_CARD: ClassDoc = ClassDoc {
    short: "One entry of a zip archive in chunks of at most 64 KiB, which `Core\\Zip::stream` \
            returns. Use it in a `foreach` loop. Each step decompresses one chunk.",
};

/// What [`nvs_core_zip_stream`] returns: one entry's decode, as a walk a
/// `foreach` takes and a member that reads `Core\Bytes::Chunks` takes.
///
/// It is its own iterator, as `Core\Csv\Rows` is and for its reason: the next
/// chunk does not exist until the walk decodes it. Its state is native, the
/// [`Inflater`], the [`Budget`] and the source's window, so it is filed on the
/// request as a [`Streaming`] and the first slot holds its key. It is freed at
/// the end of the walk, by the `free` hook when the program drops the walk
/// early, and with the request otherwise.
///
/// **What it spends,** per walk and whatever the entry's size: the 64 KiB block
/// it decodes into, the decoder's state of about 43 KiB for a deflate entry,
/// and for a source that is not `bytes` one window of [`READ_CHUNK`] bytes. The
/// chunk it gives is one more 64 KiB `bytes` value, freed at the next step
/// unless the loop keeps it. Measured over a deflate entry held as `bytes`,
/// after the first step: 179,351 bytes for an entry of 1 MiB and the same for
/// one of 4 MiB. The test
/// `a_live_walk_holds_one_block_and_the_decoder_whatever_the_entry_size` holds
/// it under 192 KiB.
// rank: 1131
pub(crate) const CHUNKS: CoreClass = CoreClass {
    properties: &[],
    name: CHUNKS_NAME,
    doc: Some(&CHUNKS_CARD),
    methods: &[],
    instance: &[],
    slots: &["reader", "archive", "chunk"],
    constants: &[],
};

/// `Core\Zip::extract`'s reference card — `rule:core-api/reference-card`.
const EXTRACT_DOC: MethodDoc = MethodDoc {
    short: "Writes the entries of an archive under `$destination` and returns how many files it \
            wrote. Every name in the archive is checked before any byte is written. Each \
            directory is created and then checked to be inside `$destination`, before anything \
            is written into it. Each entry is written in blocks of 64 KiB, so an entry may be larger than \
            the memory limit. It is first written to a file whose name ends in `.part`. That \
            file gets the entry's name only when the whole entry is written and correct.",
    params: &[
        ParamDoc {
            name: "archive",
            desc: "The archive, as `bytes` or any source `Core\\Zip::entries` takes. It is checked \
                   the same way as in `Core\\Zip::entries`. An unsafe entry anywhere in the \
                   archive makes this call throw before it writes anything.",
            shape: &[],
        },
        ParamDoc {
            name: "destination",
            desc: "The directory to write the files to. It is created if it does not exist. The \
                   call needs `fs.write` and `fs.read` for it. `fs.read` is needed because the \
                   call checks that each folder it writes into is inside `$destination`.",
            shape: &[],
        },
        ParamDoc {
            name: "maxBytes",
            desc: "The largest output this call may produce **for the whole archive**, in bytes. \
                   It is not a limit per entry. Many small entries can add up to an attack too. \
                   The default is 1 GiB. The value you pass can be lower than `[limits] \
                   max_decompressed_streamed`, but not higher.",
            shape: &[],
        },
        ParamDoc {
            name: "maxRatio",
            desc: "The largest output per byte of a compressed entry. This limit is per entry, \
                   because each entry is decompressed on its own.",
            shape: &[],
        },
    ],
    ret: "The number of files written. A directory entry is created, but it is not counted. So \
          the number is the number of new files.",
    errors: &[
        ErrorDoc {
            error: "ParseError",
            desc: "Every case where `Core\\Zip::entries` throws. It is also thrown for a wrong \
                   CRC-32, or for output above either limit, per entry or for the whole archive. \
                   No file is left \
                   under the name of the entry that failed, and no `.part` file is left.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "`fs.read` or `fs.write` is not granted for the destination. It is also thrown \
                   when a directory inside it points outside it. This happens when somebody \
                   creates a link while the files are written.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "Creating or writing a file failed. A file with the name of an entry may already \
                   exist, because `extract` never overwrites a file. Or the disk failed. An unsafe \
                   archive throws a `ParseError`, and a missing permission throws a \
                   `RuntimeError`. The files of the entries written before the failure stay.",
        },
    ],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::address_of`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_zip_entries" => nvs_core_zip_entries::ENTRY,
        "nvs_core_zip_read" => nvs_core_zip_read::ENTRY,
        "nvs_core_zip_extract" => nvs_core_zip_extract::ENTRY,
        "nvs_core_zip_stream" => nvs_core_zip_stream::ENTRY,
        CHUNKS_ITERATE_SYMBOL => nvs_core_zip_chunks_iterate::ENTRY,
        CHUNKS_ADVANCE_SYMBOL => nvs_core_zip_chunks_advance::ENTRY,
        CHUNKS_CURRENT_SYMBOL => nvs_core_zip_chunks_current::ENTRY,
        _ => return write::address(symbol),
    }))
}

// ============================================================================
// The container
// ============================================================================

/// The end-of-central-directory record's signature.
const END_SIGNATURE: u32 = 0x0605_4b50;

/// A central-directory file header's signature.
const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;

/// A local file header's signature.
const LOCAL_SIGNATURE: u32 = 0x0403_4b50;

/// The end-of-central-directory record's width with an empty comment, which is
/// also the smallest an archive can be.
const END_WIDTH: usize = 22;

/// The widest comment that record can carry, which is how far back from the end
/// of the archive it can sit.
const MAX_COMMENT: usize = 0xFFFF;

/// The zip64 end-of-central-directory record's signature.
const ZIP64_END_SIGNATURE: u32 = 0x0606_4b50;

/// The zip64 *locator*'s signature — the record between the central directory
/// and the ordinary end record that says where the zip64 end record begins.
const ZIP64_LOCATOR_SIGNATURE: u32 = 0x0706_4b50;

/// The locator's width, which is fixed: it carries neither a name nor a
/// comment, so it sits exactly this far in front of the end record.
const ZIP64_LOCATOR_WIDTH: usize = 20;

/// The fixed part of a zip64 end record, which is as far as its two read
/// fields reach.
const ZIP64_END_WIDTH: u64 = 56;

/// The zip64 extended-information extra field's header id.
const ZIP64_EXTRA_ID: u16 = 0x0001;

/// The value a 32-bit field carries when the real one is in a zip64 record or
/// extra field instead.
const WIDE_U32: u32 = 0xFFFF_FFFF;

/// The same for the 16-bit field the end record counts entries in.
const WIDE_U16: u16 = 0xFFFF;

/// The stored method: the entry's octets are the entry.
const STORED: u16 = 0;

/// The deflate method — RFC 1951, the same stream `Core\Compress::Codec::Deflate` names.
const DEFLATE: u16 = 8;

/// The high nibble of a Unix mode, and the value of it that means symlink.
const MODE_KIND: u32 = 0xF000;

/// `S_IFLNK`.
const MODE_SYMLINK: u32 = 0xA000;

/// The most folders one entry's name may nest.
///
/// Extraction creates and resolves one level at a time, and resolving a level
/// is a walk of every level above it, so an entry costs time quadratic in its
/// depth. Without a bound that depth is whatever the name field holds — about
/// 32000 levels in 65535 octets — and one small entry holds a request for
/// minutes. This bound makes each entry's cost a constant and an archive's cost
/// linear in its size. It is well past what a real tree nests; a path this deep
/// is past what most hosts will open by name anyway.
const MAX_FOLDERS: usize = 64;

/// One central-directory record, as much of it as this class reads.
///
/// The sizes are the *central* directory's rather than the local header's,
/// which is what makes an entry written with a data descriptor readable at all:
/// a streaming writer leaves the local header's sizes zeroed and records them
/// only here.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    /// The entry's name, already judged by [`refuse_hostile`].
    pub(crate) name: String,
    /// The compression method, one of [`STORED`] or [`DEFLATE`].
    method: u16,
    /// The CRC-32 the archive recorded for the entry's decompressed octets,
    /// taken from the central directory rather than the local header for the
    /// reason the sizes are: a streaming writer leaves the local header's
    /// zeroed and records them only here.
    crc: u32,
    /// The entry's compressed size — the ratio half's input.
    compressed: usize,
    /// Where the entry's local header begins.
    at: u64,
}

/// The fixed part of a central-directory record, in front of its name.
const CENTRAL_WIDTH: usize = 46;

/// The fixed part of a local header, in front of its name.
const LOCAL_WIDTH: u64 = 30;

/// An archive this module reads by ranges: `bytes` the program holds, or any
/// other `Core\Bytes::Source`, read through [`ByteSource::range`].
///
/// `bytes` keeps its direct path. Every range of it is a borrow, so the common
/// call costs no more than a slice did. Any other source is read in pieces of
/// at most [`READ_CHUNK`] bytes, with the memory limit checked before each.
///
/// **What it spends:** per call, one window of about [`READ_CHUNK`] bytes for
/// the directory walk and one piece for each entry read, beside what
/// [`ByteSource`] holds. A part or a body stream is held whole by its first
/// range, under `[limits] request_body` (`crate::byte_source`).
pub(crate) struct Archive<'a> {
    /// Where the bytes are.
    backing: Backing<'a>,
    /// The member reading the archive, which a deadline's `FATAL` names.
    member: &'static str,
}

/// Where an [`Archive`]'s bytes are.
enum Backing<'a> {
    /// A `bytes` value.
    Slice(&'a [u8]),
    /// Any other source, and the window it is read through.
    Ranges {
        /// The value [`ByteSource::from_arg`] gave, with its own reference.
        /// It is the first field, so it is released before the source drops.
        holder: OwnedValue,
        /// The source and its window.
        ranged: Ranged,
    },
}

/// A source that is not `bytes`, and the last window read from it. It holds
/// no Novis value, so a `Core\Zip\Chunks` walk files it on the request
/// between two steps and lends it to an [`Archive`] for each step.
struct Ranged {
    /// The source.
    source: ByteSource,
    /// The bytes of the last window read.
    window: Vec<u8>,
    /// Where [`Ranged::window`] begins in the archive.
    window_at: u64,
}

impl<'a> Archive<'a> {
    /// An archive held whole by the program, read by `member`.
    pub(crate) fn slice(raw: &'a [u8], member: &'static str) -> Self {
        Self {
            backing: Backing::Slice(raw),
            member,
        }
    }

    /// The archive in `args[0]`: its own bytes, or the source it is.
    ///
    /// # Errors
    ///
    /// [`ByteSource::from_arg`]'s.
    fn of(ctx: &mut Ctx, args: &'a [Value], member: &'static str) -> Result<Self, Fault> {
        if let Some(raw) = args[0].as_bytes() {
            return Ok(Self::slice(raw, member));
        }
        let (source, holder) = ByteSource::from_arg(ctx, args[0], member)?;
        #[expect(
            unsafe_code,
            reason = "`from_arg` gave this archive its own reference to the holder"
        )]
        let holder = unsafe { OwnedValue::from_raw(holder) };
        Ok(Self {
            backing: Backing::Ranges {
                holder,
                ranged: Ranged {
                    source,
                    window: Vec::new(),
                    window_at: 0,
                },
            },
            member,
        })
    }

    /// The archive `holder` is, for one step of a walk: its own bytes when
    /// `ranged` is `None`, and otherwise read through `ranged`, which
    /// [`Archive::give_back`] returns.
    ///
    /// # Errors
    ///
    /// A [`Fault::fatal`] for a walk with no source whose archive is not
    /// `bytes`, which this module never builds.
    fn lend(
        holder: &'a Value,
        ranged: Option<Ranged>,
        member: &'static str,
    ) -> Result<Self, Fault> {
        let Some(ranged) = ranged else {
            let raw = holder.as_bytes().ok_or_else(|| {
                Fault::fatal(format!("{member}: a walk lost the source of its archive"))
            })?;
            return Ok(Self::slice(raw, member));
        };
        #[expect(
            unsafe_code,
            reason = "the walk's slot keeps its reference for this whole step, and the archive \
                      takes one of its own"
        )]
        let holder = unsafe { OwnedValue::retained(*holder) };
        Ok(Self {
            backing: Backing::Ranges { holder, ranged },
            member,
        })
    }

    /// What a walk keeps of this archive: the value it reads, with a reference
    /// of its own for the walk's slot, and the source and window, or `None`
    /// for an archive held as `bytes`. `arg` is the argument the archive was
    /// made from.
    fn into_walk(self, arg: Value) -> (Value, Option<Ranged>) {
        match self.backing {
            Backing::Slice(_) => {
                #[expect(
                    unsafe_code,
                    reason = "the argument is borrowed for this call, and the walk's slot keeps \
                              a reference of its own"
                )]
                let holder = unsafe { OwnedValue::retained(arg) };
                (holder.into_raw(), None)
            }
            Backing::Ranges { holder, ranged } => (holder.into_raw(), Some(ranged)),
        }
    }

    /// The source and window [`Archive::lend`] was given, or `None` for an
    /// archive held as `bytes`.
    fn give_back(self) -> Option<Ranged> {
        match self.backing {
            Backing::Slice(_) => None,
            Backing::Ranges { holder, ranged } => {
                drop(holder);
                Some(ranged)
            }
        }
    }

    /// The archive's length in bytes.
    fn size(&mut self, ctx: &mut Ctx) -> Result<u64, Fault> {
        match &mut self.backing {
            Backing::Slice(raw) => Ok(raw.len() as u64),
            Backing::Ranges { ranged, holder } => ranged.source.size(ctx, holder.get()),
        }
    }

    /// At most `len` bytes from `offset`, fewer where the archive ends first.
    fn range(&mut self, ctx: &mut Ctx, offset: u64, len: u64) -> Result<Cow<'a, [u8]>, Fault> {
        match &mut self.backing {
            Backing::Slice(raw) => Ok(Cow::Borrowed(clip(raw, offset, len))),
            Backing::Ranges { ranged, holder } => Ok(Cow::Owned(ranged.source.range(
                ctx,
                holder.get(),
                offset,
                len,
            )?)),
        }
    }

    /// At most `len` bytes from `offset`, read through a window that a walk
    /// moves forward. A window that does not cover the bytes is read again
    /// from `offset`, at least [`READ_CHUNK`] bytes of it.
    fn view(&mut self, ctx: &mut Ctx, offset: u64, len: usize) -> Result<&[u8], Fault> {
        match &mut self.backing {
            Backing::Slice(raw) => Ok(clip(raw, offset, len as u64)),
            Backing::Ranges { ranged, holder } => {
                let held = offset >= ranged.window_at
                    && offset.saturating_add(len as u64)
                        <= ranged.window_at + ranged.window.len() as u64;
                if !held {
                    ranged.read_window(ctx, holder.get(), offset, len.max(READ_CHUNK))?;
                }
                Ok(clip(&ranged.window, offset - ranged.window_at, len as u64))
            }
        }
    }

    /// At most `max` bytes from `offset`: what the window already holds from
    /// there, or the start of a new window of [`READ_CHUNK`] bytes read from
    /// `offset` when it holds none. An entry's compressed octets are read
    /// through this, so each byte of a file is read once. The result is empty
    /// only where the archive ends.
    fn piece(&mut self, ctx: &mut Ctx, offset: u64, max: u64) -> Result<&[u8], Fault> {
        match &mut self.backing {
            Backing::Slice(raw) => Ok(clip(raw, offset, max)),
            Backing::Ranges { ranged, holder } => {
                let held = offset >= ranged.window_at
                    && offset < ranged.window_at + ranged.window.len() as u64;
                if !held {
                    ranged.read_window(ctx, holder.get(), offset, READ_CHUNK)?;
                }
                Ok(clip(&ranged.window, offset - ranged.window_at, max))
            }
        }
    }

    /// Puts a file's position back where the reads found it.
    ///
    /// # Errors
    ///
    /// The `IOError` the seek back failed with.
    fn finish(&mut self) -> Result<(), Fault> {
        match &mut self.backing {
            Backing::Slice(_) => Ok(()),
            Backing::Ranges { ranged, .. } => ranged.source.finish(),
        }
    }
}

impl Ranged {
    /// Replaces the window with `len` bytes read from `offset`.
    fn read_window(
        &mut self,
        ctx: &mut Ctx,
        holder: Value,
        offset: u64,
        len: usize,
    ) -> Result<(), Fault> {
        // The old window is freed first, so two are never held.
        self.window = Vec::new();
        self.window = self.source.range(ctx, holder, offset, len as u64)?;
        self.window_at = offset;
        Ok(())
    }
}

/// At most `len` bytes of `raw` from `offset`.
fn clip(raw: &[u8], offset: u64, len: u64) -> &[u8] {
    let start = usize::try_from(offset).unwrap_or(usize::MAX).min(raw.len());
    let len = usize::try_from(len).unwrap_or(usize::MAX);
    &raw[start..start.saturating_add(len).min(raw.len())]
}

/// The little-endian `u16` at `at`, or `None` where the archive ends first.
fn u16_at(archive: &[u8], at: usize) -> Option<u16> {
    let raw = archive.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([raw[0], raw[1]]))
}

/// The little-endian `u32` at `at`, or `None` where the archive ends first.
fn u32_at(archive: &[u8], at: usize) -> Option<u32> {
    let raw = archive.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
}

/// The little-endian `u64` at `at`, or `None` where the archive ends first —
/// the width every value zip64 widens is recorded in.
fn u64_at(archive: &[u8], at: usize) -> Option<u64> {
    let raw = archive.get(at..at.checked_add(8)?)?;
    Some(u64::from_le_bytes([
        raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
    ]))
}

/// Where the end-of-central-directory record begins.
///
/// Backwards from the end, because the record is last and may be followed by a
/// comment of its own length. The search stops at the widest comment the format
/// allows, so a large archive costs a bounded scan rather than its own size.
fn end_record(archive: &[u8]) -> Option<usize> {
    let last = archive.len().checked_sub(END_WIDTH)?;
    let first = last.saturating_sub(MAX_COMMENT);
    (first..=last)
        .rev()
        .find(|at| u32_at(archive, *at) == Some(END_SIGNATURE))
}

/// How many entries the central directory holds, and where it begins.
///
/// The two are read together because they are written together: an archive
/// past either 32-bit limit writes the sentinel in whichever of the end
/// record's fields needs one and the real values in a zip64 end record, which
/// the locator immediately in front of the end record points at. Taking one
/// field narrow beside another wide is how a reader walks off the end of a
/// directory it half believed.
///
/// An end record that says it is zip64 and has no zip64 record behind it is
/// refused: the sentinel is not a value, and reading it as one would put the
/// walk at offset `0xFFFFFFFF` of an archive that never claimed to be that
/// large.
///
/// `tail` is the archive's last bytes, read from `tail_at`, and `end` is where
/// the end record begins inside it. The zip64 records are read by ranges of
/// their own, since they sit in front of the tail's start in a large archive.
fn span(
    ctx: &mut Ctx,
    archive: &mut Archive<'_>,
    tail: &[u8],
    end: usize,
    tail_at: u64,
) -> Result<(u64, u64), Fault> {
    let narrow = || malformed("its end record is truncated");
    let count = u16_at(tail, end + 10).ok_or_else(narrow)?;
    let begins = u32_at(tail, end + 16).ok_or_else(narrow)?;
    if count != WIDE_U16 && begins != WIDE_U32 {
        return Ok((u64::from(count), u64::from(begins)));
    }
    let no_locator =
        || malformed("its end record says it is zip64 and no zip64 locator precedes it");
    let locator_at = (tail_at + end as u64)
        .checked_sub(ZIP64_LOCATOR_WIDTH as u64)
        .ok_or_else(no_locator)?;
    let locator = archive.range(ctx, locator_at, ZIP64_LOCATOR_WIDTH as u64)?;
    if u32_at(&locator, 0) != Some(ZIP64_LOCATOR_SIGNATURE) {
        return Err(no_locator());
    }
    let record_at =
        u64_at(&locator, 8).ok_or_else(|| malformed("its zip64 locator is truncated"))?;
    let record = archive.range(ctx, record_at, ZIP64_END_WIDTH)?;
    if u32_at(&record, 0) != Some(ZIP64_END_SIGNATURE) {
        return Err(malformed(
            "its zip64 locator does not point at a zip64 end record",
        ));
    }
    let wide = || malformed("its zip64 end record is truncated");
    Ok((
        u64_at(&record, 32).ok_or_else(wide)?,
        u64_at(&record, 48).ok_or_else(wide)?,
    ))
}

/// The zip64 extended-information field's payload inside one record's extra
/// area, or `None` where the record carries no such field.
///
/// The area is a run of `(id, width, payload)` headers in no fixed order, so it
/// is walked rather than indexed. A header whose width runs past the area ends
/// the walk — a field that does not fit is not a field, and the record is then
/// read from whatever its narrow fields say, which is either a real value or a
/// sentinel [`Wide::field`] refuses.
fn zip64_extra(area: &[u8]) -> Option<&[u8]> {
    let mut at = 0;
    while let (Some(id), Some(width)) = (u16_at(area, at), u16_at(area, at + 2)) {
        let payload = area.get(at + 4..at + 4 + usize::from(width))?;
        if id == ZIP64_EXTRA_ID {
            return Some(payload);
        }
        at += 4 + usize::from(width);
    }
    None
}

/// The wide values a record's `0xFFFFFFFF` fields stand in for.
///
/// A cursor rather than a struct, because the payload holds only the fields
/// whose narrow half is the sentinel, in the order the format fixes them: the
/// uncompressed size, the compressed size, the local header's offset, then the
/// disk the entry starts on. So a caller asks for them in that order, wanted or
/// not, and one asked for out of order reads another field's octets.
struct Wide<'a> {
    /// The zip64 extra field's payload — empty where the record carries none.
    payload: &'a [u8],
    /// How much of it the fields already asked for have consumed.
    at: usize,
}

impl Wide<'_> {
    /// `narrow` where it is a value, and the next eight octets of the payload
    /// where it is the sentinel that says the value is here instead.
    fn field(&mut self, narrow: u32) -> Result<u64, Fault> {
        if narrow != WIDE_U32 {
            return Ok(u64::from(narrow));
        }
        let wide = u64_at(self.payload, self.at).ok_or_else(|| {
            malformed("a record's size or offset is a zip64 field its extra area does not carry")
        })?;
        self.at += 8;
        Ok(wide)
    }
}

/// What [`directory`] asks the memory limit for per entry before it judges the
/// whole list: up to 40 bytes in the set of names, whose room is a power of
/// two, and 16 in [`refuse_overlap`]'s list.
const JUDGED_COST: usize = 56;

/// The memory limit's `FATAL` for a growth that `member`'s request cannot
/// afford.
fn over_memory(member: &str) -> Fault {
    Fault::fatal(format!(
        "{member}: the archive does not fit in the request's memory limit"
    ))
}

/// Every entry the archive's central directory names, each already judged.
///
/// Each entry, its name and each growth of the list are asked of the memory
/// limit in front of the allocation, because a record of 46 bytes becomes an
/// entry of more than that. Cost: two thread-local compares per record.
///
/// This is the only route to an entry in this module, which is what makes the
/// three refusals total: `entries` and `read` are both callers of it, so there
/// is no member through which a program reaches an entry that has not been
/// through [`refuse_hostile`].
///
/// The end record is found in the archive's last bytes, and the directory is
/// walked one record at a time through [`Archive::view`]. So a file or an
/// upload costs one window of about [`READ_CHUNK`] bytes, whatever its size.
///
/// The records are walked through [`nvs_runtime::bounded_loop`], so the walk
/// polls the request's deadline once every
/// [`nvs_runtime::DEADLINE_POLL_BATCH`] records
/// (`rule:http-server/time-is-bounded-inside-a-helper`). Cost: one decrement
/// per record. An archive can name millions of entries, and each one is
/// parsed and judged.
pub(crate) fn directory(ctx: &mut Ctx, archive: &mut Archive<'_>) -> Result<Vec<Entry>, Fault> {
    let size = archive.size(ctx)?;
    let tail_at = size.saturating_sub((END_WIDTH + MAX_COMMENT) as u64);
    let tail = archive.range(ctx, tail_at, size - tail_at)?;
    let end =
        end_record(&tail).ok_or_else(|| malformed("it has no end-of-central-directory record"))?;
    let (entries, begins) = span(ctx, archive, &tail, end, tail_at)?;
    drop(tail);
    let count = usize::try_from(entries)
        .map_err(|_| malformed("its end record names more entries than this host can hold"))?;
    let mut at = begins;

    let member = archive.member;
    let room = count.min(4096);
    nvs_runtime::affordable(room.checked_mul(size_of::<Entry>()), member)?;
    let mut out: Vec<Entry> = Vec::with_capacity(room);
    nvs_runtime::bounded_loop(ctx, member, 0..count, |ctx, _| {
        let truncated = || malformed("a central-directory record is truncated");
        let head = archive.view(ctx, at, CENTRAL_WIDTH)?;
        if u32_at(head, 0) != Some(CENTRAL_SIGNATURE) {
            return Err(malformed(
                "a central-directory record is missing its signature",
            ));
        }
        let method = u16_at(head, 10).ok_or_else(truncated)?;
        let crc = u32_at(head, 16).ok_or_else(truncated)?;
        let compressed = u32_at(head, 20).ok_or_else(truncated)?;
        let uncompressed = u32_at(head, 24).ok_or_else(truncated)?;
        let name_len = usize::from(u16_at(head, 28).ok_or_else(truncated)?);
        let extra_len = usize::from(u16_at(head, 30).ok_or_else(truncated)?);
        let comment_len = usize::from(u16_at(head, 32).ok_or_else(truncated)?);
        let external = u32_at(head, 38).ok_or_else(truncated)?;
        let local = u32_at(head, 42).ok_or_else(truncated)?;
        let body = archive.view(ctx, at + CENTRAL_WIDTH as u64, name_len + extra_len)?;
        let raw = body
            .get(..name_len)
            .ok_or_else(|| malformed("an entry's name runs past the end of the archive"))?;
        let name = std::str::from_utf8(raw)
            .map_err(|_| malformed("an entry's name is not UTF-8, and a `string` is"))?;
        let extra = body
            .get(name_len..name_len + extra_len)
            .ok_or_else(|| malformed("an entry's extra field runs past the end of the archive"))?;
        // The uncompressed size is asked for and dropped rather than skipped:
        // it is this class's one unread field, and the two the class does read
        // sit behind it in the payload.
        let mut wide = Wide {
            payload: zip64_extra(extra).unwrap_or_default(),
            at: 0,
        };
        wide.field(uncompressed)?;
        let compressed = wide.field(compressed)?;
        let local = wide.field(local)?;

        refuse_hostile(name, external)?;
        if !nvs_runtime::budget::affords(name.len())
            || !affords_growth(out.len(), out.capacity(), 1, size_of::<Entry>())
        {
            return Err(over_memory(member));
        }
        out.push(Entry {
            name: name.to_owned(),
            method,
            crc,
            compressed: usize::try_from(compressed)
                .map_err(|_| malformed("an entry's compressed size does not fit this host"))?,
            at: local,
        });
        at += (CENTRAL_WIDTH + name_len + extra_len + comment_len) as u64;
        Ok(())
    })?;
    // The names already walked, borrowed from the entries, so a repeated one
    // is found by one lookup rather than a scan of every entry before it — a
    // scan an archive of many small entries turns into a hang. It runs after
    // the walk, because the walk's window does not keep a name it has passed.
    // The set and the list of `refuse_overlap` are asked for in front of both.
    nvs_runtime::affordable(out.len().checked_mul(JUDGED_COST), member)?;
    let mut seen: HashSet<&str> = HashSet::with_capacity(out.len());
    if let Some(twice) = out.iter().find(|entry| !seen.insert(&entry.name)) {
        return Err(refuses_entry(
            "the archive names it twice, and which of the two a reader answers is what the attack \
             turns on",
            &twice.name,
        ));
    }
    refuse_overlap(&out)?;
    Ok(out)
}

/// Refuses an archive that gives the same octets to two entries, which is how a
/// small archive decompresses to far more than its own size times the ratio.
///
/// Each entry covers at least its local header, its name and its compressed
/// octets, so no local header is read here. The compressed sizes then add up to
/// no more than the archive, except for a last entry that runs past its end,
/// which [`frame`] refuses. What it spends: 16 bytes per entry for the length of
/// the call, and one sort.
///
/// # Errors
///
/// A `ParseError` naming the entry that begins inside another one.
fn refuse_overlap(entries: &[Entry]) -> Result<(), Fault> {
    let mut spans: Vec<(u64, u64)> = entries
        .iter()
        .map(|entry| {
            let covers = LOCAL_WIDTH + entry.name.len() as u64;
            let end = entry
                .at
                .saturating_add(covers)
                .saturating_add(entry.compressed as u64);
            (entry.at, end)
        })
        .collect();
    spans.sort_unstable();
    let Some(inside) = spans
        .windows(2)
        .find(|pair| pair[1].0 < pair[0].1)
        .map(|pair| pair[1].0)
    else {
        return Ok(());
    };
    let name = entries
        .iter()
        .rfind(|entry| entry.at == inside)
        .map_or("", |entry| &entry.name);
    Err(refuses_entry(
        "it begins inside another entry, so the archive gives the same octets to both",
        name,
    ))
}

/// Why a name is one the reader refuses whatever else the archive says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BadName {
    /// The name is empty.
    Empty,
    /// The name starts with a separator or a drive.
    Absolute,
    /// The name has a `..` part.
    Traverses,
    /// The name nests this many folders, more than [`MAX_FOLDERS`].
    TooDeep(usize),
    /// The name has an empty or a `.` folder, so it is a second name for the
    /// file the same name without that folder names.
    SecondName,
    /// The name has a control character. No file system shows one, and Windows
    /// does not allow it in a file name.
    Control,
}

/// Judges `name` by the reader's rules about a name alone: not empty, not
/// absolute, no `..` part, at most [`MAX_FOLDERS`] folders, no empty or `.`
/// folder and no control character. One `/` at the end names a folder, and is
/// allowed here. The reader ([`refuse_hostile`]) and `Core\Zip\Writer::add`
/// both call it, so every archive Novis writes is one Novis reads.
///
/// # Errors
///
/// The first [`BadName`] the name is, in the order above.
pub(crate) fn judge_name(name: &str) -> Result<(), BadName> {
    if name.is_empty() {
        return Err(BadName::Empty);
    }
    // `Core\Path`'s grammar rather than a second one written here: a leading
    // separator, a drive and a UNC server are each absolute on every platform
    // in both directions, which is what makes this refusal the same on the
    // Windows leg and the WSL one.
    let parts = crate::path::parse(name);
    // A part such as `C:one.txt` has no separator after its drive, so the grammar
    // reads it as a plain name. Windows reads it as a file on that drive, in any
    // position once it is joined to a folder.
    let on_a_drive =
        |part: &str| matches!(part.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic());
    if parts.absolute
        || !matches!(parts.root, crate::path::Root::Unnamed)
        || parts.names().any(on_a_drive)
    {
        return Err(BadName::Absolute);
    }
    if parts.names().any(|part| part == "..") {
        return Err(BadName::Traverses);
    }
    // Judged here rather than in `extract`, which is the only member it costs,
    // for the reason every refusal is: a name is judged in one place, and an
    // archive the reader accepts is one every member can act on.
    let folders = parts
        .names()
        .count()
        .saturating_sub(usize::from(!name.ends_with('/')));
    if folders > MAX_FOLDERS {
        return Err(BadName::TooDeep(folders));
    }
    // `./a` and `b//c` name the files `a` and `b/c` once extracted, so a
    // second name for one file would pass the repeated-name check and then fail
    // the extraction's exclusive create. Both separators count, as they do in
    // `Core\Path`'s grammar.
    let separators = ['/', '\\'];
    if name
        .strip_suffix(separators)
        .unwrap_or(name)
        .split(separators)
        .any(|part| part.is_empty() || part == ".")
    {
        return Err(BadName::SecondName);
    }
    if name.chars().any(char::is_control) {
        return Err(BadName::Control);
    }
    Ok(())
}

/// The start of `name` for a message: a name can be 65535 octets, so a
/// message carries its first 60 characters and an ellipsis.
pub(crate) fn shown_name(name: &str) -> String {
    let shown = name
        .char_indices()
        .nth(60)
        .map_or(name, |(at, _)| &name[..at]);
    if shown.len() < name.len() {
        format!("{shown}…")
    } else {
        shown.to_owned()
    }
}

/// Everything an entry is refused for on its own, applied to every entry
/// before any of them is visible. A name the archive gives twice is
/// [`directory`]'s, once every name is read.
///
/// The order is the order the refusals are cheapest in and carries no other
/// meaning: an entry that is two of these at once is refused for whichever is
/// tested first, and it is refused either way.
fn refuse_hostile(name: &str, external: u32) -> Result<(), Fault> {
    match judge_name(name) {
        Ok(()) => {}
        Err(BadName::Empty) => return Err(malformed("an entry has no name at all")),
        Err(BadName::Absolute) => {
            return Err(refuses_path("it names an absolute path", name));
        }
        Err(BadName::Traverses) => {
            return Err(refuses_path(
                "it traverses out of the archive with a `..` component",
                name,
            ));
        }
        Err(BadName::TooDeep(folders)) => {
            return Err(refuses_entry(
                &format!(
                    "it nests {folders} folders and an archive may nest at most {MAX_FOLDERS}, \
                     because extracting a folder costs a walk of every folder above it"
                ),
                &shown_name(name),
            ));
        }
        Err(BadName::SecondName) => {
            return Err(refuses_entry(
                "its name has an empty or a `.` folder, so two names could be one file",
                &shown_name(name),
            ));
        }
        Err(BadName::Control) => {
            // Escaped, so the message and a log stay one line.
            let shown: String = shown_name(name)
                .chars()
                .flat_map(|ch| {
                    let escaped = ch.is_control().then(|| ch.escape_default());
                    let plain = escaped.is_none().then_some(ch);
                    escaped.into_iter().flatten().chain(plain)
                })
                .collect();
            return Err(refuses_entry(
                "its name has a control character, which a file name cannot have everywhere",
                &shown,
            ));
        }
    }
    // The Unix mode an archive records in the high half of its external
    // attributes. Read without asking which host wrote the archive, because a
    // writer that means `S_IFLNK` and a writer that wrote noise there are
    // indistinguishable from here, and refusing is the safe direction.
    if (external >> 16) & MODE_KIND == MODE_SYMLINK {
        return Err(refuses_path(
            "it is a symlink, whatever its name says",
            name,
        ));
    }
    Ok(())
}

/// Where one entry's compressed octets begin, read from its local header.
///
/// Each message names the entry, because a local header is read after the
/// directory: a header that is missing or short is most often a file that
/// changed or was cut after the directory was read.
fn frame(ctx: &mut Ctx, archive: &mut Archive<'_>, entry: &Entry) -> Result<u64, Fault> {
    let head = archive.range(ctx, entry.at, LOCAL_WIDTH)?;
    if u32_at(&head, 0) != Some(LOCAL_SIGNATURE) {
        return Err(malformed(&format!(
            "an entry's local header is missing its signature (\"{}\")",
            entry.name
        )));
    }
    let truncated = || {
        malformed(&format!(
            "an entry's local header is truncated (\"{}\")",
            entry.name
        ))
    };
    let name_len = u16_at(&head, 26).ok_or_else(truncated)?;
    let extra_len = u16_at(&head, 28).ok_or_else(truncated)?;
    let from = entry.at + LOCAL_WIDTH + u64::from(name_len) + u64::from(extra_len);
    // `compressed` is the archive's own claim, up to `u64::MAX` through a
    // zip64 field, so the end is a checked sum: a wrapping one is a range
    // somewhere else in the archive. An end past the archive's own is
    // [`short`], which names the entry.
    let to = from
        .checked_add(entry.compressed as u64)
        .ok_or_else(|| malformed("an entry's data runs past the end of the archive"))?;
    if to > archive.size(ctx)? {
        return Err(short(&entry.name));
    }
    Ok(from)
}

/// One archive's share of the bound, spent as its entries are decompressed.
///
/// `rule:core-classes/decompression-bound` is one rule with two halves, and
/// this type is the second of them: an archive whose entries are each within
/// the bound and whose total is not is the same attack one level up. So what an
/// entry decompresses under is not the bound the call named but a [`Bound`]
/// whose `bytes` is what the archive has left, which keeps the comparison
/// [`Bound::output_ceiling`]'s and leaves no second piece of arithmetic to hold
/// in step with the first.
///
/// Only the octet ceiling is spent. The ratio is a property of the entry being
/// read rather than of the archive, and an archive of many small
/// well-compressed entries is not the attack — the octets it lands on the
/// machine are. An entry [`Budget::stream_from`] writes and never holds spends
/// the same octets as one [`Budget::read_from`] holds. What differs is the
/// ceiling the budget was made with: [`Budget::new`] takes the held one and
/// [`Budget::streamed`] the streamed one, and a refusal names the key it came
/// from.
///
/// Every decompression this module does goes through [`Budget::stream_from`],
/// so there is no route by which an entry is read without being bounded.
///
/// It also keeps the one [`BLOCK`] every entry it reads is decompressed into,
/// so an extraction allocates that block once and not once per entry.
pub(crate) struct Budget {
    /// The bound the call runs under: what it asked for, lowered to the
    /// operator's `[limits]`.
    bound: Bound,
    /// What is left of `bound.bytes` once the entries already read are paid
    /// for.
    left: u64,
    /// Whether `bound.bytes` is `[limits] max_decompressed_streamed`'s, for
    /// the key a refusal names.
    streamed: bool,
    /// The block [`Inflater::next`] decompresses into, empty until the first entry.
    block: Vec<u8>,
}

impl Budget {
    /// The whole of `bound`, a held ceiling, with nothing of it spent.
    pub(crate) fn new(bound: Bound) -> Self {
        Self {
            bound,
            left: bound.bytes,
            streamed: false,
            block: Vec::new(),
        }
    }

    /// The whole of `bound`, a streamed ceiling from
    /// [`Bound::streamed_ceiling`], with nothing of it spent.
    pub(crate) fn streamed(bound: Bound) -> Self {
        Self {
            streamed: true,
            ..Self::new(bound)
        }
    }

    /// One entry's octets, held whole: [`Budget::stream_from`] into a buffer.
    /// Each growth of the buffer is asked of the memory limit first, because
    /// the entry's bound may be above what the request has left. Cost: one
    /// compare per block.
    pub(crate) fn read_from(
        &mut self,
        ctx: &mut Ctx,
        archive: &mut Archive<'_>,
        entry: &Entry,
    ) -> Result<Vec<u8>, Fault> {
        let member = archive.member;
        let mut out: Vec<u8> = Vec::new();
        self.stream_from(ctx, archive, entry, &mut |block: &[u8]| {
            if !affords_growth(out.len(), out.capacity(), block.len(), 1) {
                return Err(over_memory(member));
            }
            out.extend_from_slice(block);
            Ok(())
        })?;
        Ok(out)
    }

    /// One entry's octets, handed to `sink` a block at a time: decompressed by
    /// an [`Inflater`] under both halves of the bound, its ceiling what the
    /// archive has left, and charged against it. Returns the octets the entry
    /// decompressed to.
    ///
    /// The CRC-32 is compared once the decoder reaches the entry's end, before
    /// the last block is given. So `sink` has seen every octet but the last
    /// block's by the time a corrupt entry is refused. A caller that writes the
    /// octets somewhere a reader could see them writes them under a name it
    /// renames only once this returns, as `extract` does.
    pub(crate) fn stream_from(
        &mut self,
        ctx: &mut Ctx,
        archive: &mut Archive<'_>,
        entry: &Entry,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), Fault>,
    ) -> Result<u64, Fault> {
        let mut inflater = self.open(ctx, archive, entry)?;
        while let Some(block) = self.step(ctx, archive, &mut inflater)? {
            sink(block)?;
        }
        Ok(inflater.size)
    }

    /// The [`Inflater`] for `entry`, its ceiling what the archive has left.
    ///
    /// # Errors
    ///
    /// [`Inflater::new`]'s.
    fn open(
        &self,
        ctx: &mut Ctx,
        archive: &mut Archive<'_>,
        entry: &Entry,
    ) -> Result<Inflater, Fault> {
        let ceiling = Bound {
            bytes: self.left,
            ..self.bound
        }
        .output_ceiling(entry.compressed);
        Inflater::new(ctx, archive, entry, ceiling)
    }

    /// The next block of `inflater`'s entry, or `None` at its end, where the
    /// entry's octets are charged against what the archive has left. The block
    /// is this budget's own, so it is valid until the next step.
    ///
    /// # Errors
    ///
    /// [`Inflater::next`]'s, and [`over_bound`] once the output passes the
    /// entry's ceiling.
    fn step(
        &mut self,
        ctx: &mut Ctx,
        archive: &mut Archive<'_>,
        inflater: &mut Inflater,
    ) -> Result<Option<&[u8]>, Fault> {
        if self.block.len() < BLOCK {
            self.block.resize(BLOCK, 0);
        }
        match inflater.next(ctx, archive, &mut self.block)? {
            Step::Block(read) => Ok(Some(&self.block[..read])),
            Step::End => {
                self.left = self.left.saturating_sub(inflater.size);
                Ok(None)
            }
            Step::Over => Err(over_bound(
                &inflater.entry.name,
                inflater.entry.compressed,
                self,
                inflater.ceiling,
            )),
        }
    }
}

/// How many octets of an entry's output one [`Inflater::next`] gives at most.
/// Under Miri a block is 2 KiB, as [`READ_CHUNK`] is, so a test entry several
/// blocks long stays small enough for Miri to walk.
const BLOCK: usize = if cfg!(miri) { 2 << 10 } else { 64 << 10 };

/// What one [`Inflater::next`] made.
enum Step {
    /// This many octets at the start of the block.
    Block(usize),
    /// Nothing: the entry ended, and its CRC-32 matched.
    End,
    /// The output passed the entry's ceiling.
    Over,
}

/// One entry's decode, one block per call, with everything it needs between
/// two calls kept here: where the next compressed octets are, the decoder's
/// state, and the running size and CRC-32. It holds no archive, so `extract`
/// runs it in a loop and a `Core\Zip\Chunks` walk keeps it on the request.
///
/// The bound is applied **while** the output grows rather than to the size
/// the entry's own header claims, which is the difference between refusing a
/// bomb and surviving one: a hostile entry costs one block past the ceiling
/// and never the gigabyte it declared.
///
/// What came out is checked against the CRC-32 the archive recorded for it,
/// and a mismatch refuses rather than answers. That check is here because
/// this is the one route: `read` answers what it returns, `stream` gives it
/// and `extract` writes it, so a corrupt entry has no spelling that reaches
/// any of them whole.
///
/// **What it spends:** the decoder's state, about 43 KiB for a deflate entry
/// and nothing for a stored one, and the entry's name. The block it decodes
/// into and the window it reads through belong to the caller.
struct Inflater {
    /// The entry, for its CRC-32 and for every refusal's name.
    entry: Entry,
    /// Where the next compressed octets begin.
    at: u64,
    /// How many compressed octets are still to come.
    left: u64,
    /// The deflate decoder, or `None` for a stored entry.
    decoder: Option<flate2::Decompress>,
    /// The most octets the entry may come to.
    ceiling: u64,
    /// The octets given so far.
    size: u64,
    /// The CRC-32 of the octets given so far.
    sum: crc32fast::Hasher,
    /// Whether the entry has ended and its CRC-32 matched.
    ended: bool,
}

impl Inflater {
    /// The decode of `entry`, standing before its first octet.
    ///
    /// # Errors
    ///
    /// [`frame`]'s, and a `ParseError` for a compression method other than
    /// stored and deflate.
    fn new(
        ctx: &mut Ctx,
        archive: &mut Archive<'_>,
        entry: &Entry,
        ceiling: u64,
    ) -> Result<Self, Fault> {
        let decoder = match entry.method {
            STORED => None,
            DEFLATE => Some(flate2::Decompress::new(false)),
            other => {
                return Err(refuses_entry(
                    &format!(
                        "it is compressed by method {other}, and this class reads stored and \
                         deflate"
                    ),
                    &entry.name,
                ));
            }
        };
        Ok(Self {
            at: frame(ctx, archive, entry)?,
            left: entry.compressed as u64,
            entry: entry.clone(),
            decoder,
            ceiling,
            size: 0,
            sum: crc32fast::Hasher::new(),
            ended: false,
        })
    }

    /// Fills `block` with the entry's next octets, as many as fit.
    ///
    /// The deadline is read once per piece of input, which is at most
    /// [`READ_CHUNK`] octets, and once per call. A deflate stream can be read
    /// for a long time with no output, so a count of output alone would not
    /// cover it. Cost: one relaxed load each.
    ///
    /// # Errors
    ///
    /// The deadline's `FATAL`, naming the archive's member. A `ParseError` for
    /// a deflate stream that is not well formed or ends early, for an archive
    /// that ends before the entry, and for a CRC-32 that does not match. The
    /// last one is found before the last block is given.
    fn next(
        &mut self,
        ctx: &mut Ctx,
        archive: &mut Archive<'_>,
        block: &mut [u8],
    ) -> Result<Step, Fault> {
        if self.ended {
            return Ok(Step::End);
        }
        let mut filled = 0;
        let mut done = false;
        while filled < block.len() && !done {
            nvs_runtime::poll_deadline(ctx, archive.member)?;
            let room = &mut block[filled..];
            let piece = if self.left == 0 {
                &[][..]
            } else {
                let want = match self.decoder {
                    None => self.left.min(room.len() as u64),
                    Some(_) => self.left,
                };
                let piece = archive.piece(ctx, self.at, want)?;
                if piece.is_empty() {
                    return Err(short(&self.entry.name));
                }
                piece
            };
            let (used, made) = match &mut self.decoder {
                None => {
                    if piece.is_empty() {
                        done = true;
                    }
                    room[..piece.len()].copy_from_slice(piece);
                    (piece.len(), piece.len())
                }
                Some(decoder) => {
                    let (before_in, before_out) = (decoder.total_in(), decoder.total_out());
                    let status = decoder
                        .decompress(piece, room, flate2::FlushDecompress::None)
                        .map_err(|_| malformed_entry(&self.entry.name))?;
                    // Both counts are at most the length of the slice the
                    // decoder was given, so each fits a `usize`.
                    let used = usize::try_from(decoder.total_in() - before_in)
                        .map_or(piece.len(), |used| used.min(piece.len()));
                    let made = usize::try_from(decoder.total_out() - before_out)
                        .map_or(room.len(), |made| made.min(room.len()));
                    if status == flate2::Status::StreamEnd {
                        done = true;
                    } else if used == 0 && made == 0 {
                        // The input ran out, or the decoder can take no more
                        // of it, before the stream's last block.
                        return Err(malformed_entry(&self.entry.name));
                    }
                    (used, made)
                }
            };
            self.at += used as u64;
            self.left -= used as u64;
            filled += made;
        }
        self.size += filled as u64;
        if self.size > self.ceiling {
            return Ok(Step::Over);
        }
        self.sum.update(&block[..filled]);
        if done {
            let sum = self.sum.clone().finalize();
            if sum != self.entry.crc {
                return Err(refuses_entry(
                    &format!(
                        "its octets do not match the CRC-32 the archive recorded for them \
                         ({sum:#010x} against {:#010x}), so what is in the archive is not what \
                         was put there",
                        self.entry.crc
                    ),
                    &self.entry.name,
                ));
            }
            self.ended = true;
        }
        Ok(if filled == 0 {
            Step::End
        } else {
            Step::Block(filled)
        })
    }
}

/// The path one entry is written to, with every directory above it created and
/// proved to be inside `root` — or `None` for a directory entry, which is
/// created and has nothing to write.
///
/// **One level at a time, resolved after each one.** A directory is created
/// only inside a parent whose own resolution has already been compared against
/// `root`, so a link planted while the extraction is running is caught by the
/// resolution of the level it sits at, before anything is created beneath it.
/// Reading the name first and creating the whole chain afterwards is the order
/// that loses this race.
///
/// The components are [`crate::path::parse`]'s, which is the grammar
/// [`refuse_hostile`] judged the name under; splitting the name a second way
/// here is how the two end up disagreeing about what a component is.
///
/// The deadline is read before each level, because a level costs two calls to the disk and the
/// caller's own poll is once per batch of entries. Cost: one relaxed load per level.
///
/// # Errors
///
/// The deadline's `FATAL`, the door's for a folder it cannot create or resolve, and [`escapes`].
fn place(ctx: &Ctx, root: &Path, entry: &Entry) -> Result<Option<PathBuf>, Fault> {
    let is_dir = entry.name.ends_with('/');
    let mut parts = crate::path::parse(&entry.name).names().peekable();
    let mut at = root.to_path_buf();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() && !is_dir {
            return Ok(Some(at.join(part)));
        }
        nvs_runtime::poll_deadline(ctx, EXTRACT)?;
        at.push(part);
        nvs_runtime::capability::create_dir(ctx, &at, EXTRACT)?;
        at = nvs_runtime::capability::canonicalize(ctx, &at, EXTRACT)?;
        if !at.starts_with(root) {
            return Err(escapes(&entry.name, &at));
        }
    }
    Ok(None)
}

// ============================================================================
// The refusals
// ============================================================================

/// The refusal for a directory under the destination that resolved to
/// somewhere else.
///
/// A `RuntimeError` rather than a `ParseError`, and the split is the honest
/// one: nothing about the archive is wrong here. What changed is the disk — a
/// link appeared under the destination while the extraction was running — so
/// the caller's question is about its own filesystem rather than about the
/// octets it was handed.
fn escapes(name: &str, resolved: &Path) -> Fault {
    // no case can reach this: a conformance case cannot plant a link under the
    // destination between two entries of one call, and creating one at all
    // needs a privilege the Windows leg may not have. The `#[test]`
    // `extraction_cannot_escape_its_destination_when_a_symlink_appears_during_it`
    // asserts it instead, on the hosts that allow the link.
    Fault::thrown(format!(
        "Core\\Zip::extract(): a directory this archive asked for resolved outside the \
         destination, so the extraction stopped: \"{name}\" resolves to \"{}\". Nothing of \
         this entry was written to the disk.",
        resolved.display()
    ))
}

/// The refusal for octets that are not a zip archive, or not one this reader
/// can walk.
///
/// A `ParseError` for `Core\Compress`'s reason — input did not match a format
/// this code declared — and specifically **not** an `IOError`, so a caller
/// cannot confuse a hostile input with a failing disk.
fn malformed(why: &str) -> Fault {
    Fault::thrown_as(
        ThrownClass::Parse,
        format!("Core\\Zip: not a well-formed zip archive: {why}."),
    )
}

/// The refusal for an entry whose own stream is not what its method says.
///
/// The decoder's own words for *why* are deliberately not in it: they are the
/// compression library's, they change with a version of it, and a caller that
/// could act on them would be acting on a string this language does not
/// promise. What it can act on is that the entry is not readable, which is the
/// sentence.
fn malformed_entry(name: &str) -> Fault {
    Fault::thrown_as(
        ThrownClass::Parse,
        format!(
            "Core\\Zip cannot read an entry: its deflate stream is not well formed (\"{name}\")."
        ),
    )
}

/// The refusal for an entry that asks to leave the archive — the three Stage 4
/// names as one sentence, because they are one decision.
///
/// The message opens on its own words rather than on the entry, so the site is
/// one `tests/conformance_coverage.rs` can find a case for, and every caller
/// distinguishes the three by reading the sentence rather than by catching a
/// different class.
fn refuses_path(what: &str, name: &str) -> Fault {
    Fault::thrown_as(
        ThrownClass::Parse,
        format!(
            "Core\\Zip does not read an entry that could leave its folder: {what}: \"{name}\". \
             The archive is checked when it is read, before anything is extracted."
        ),
    )
}

/// The refusal for an entry whose octets end before its directory record says.
///
/// The archive was shorter when the entry was read than when its directory
/// was, so a file changed or was cut while it was read.
fn short(name: &str) -> Fault {
    Fault::thrown_as(
        ThrownClass::Parse,
        format!(
            "Core\\Zip: not a well-formed zip archive: the entry \"{name}\" ends before the size \
             its directory record gives. The archive may have changed while it was read."
        ),
    )
}

/// The entry of `entries` whose name is `name`, compared whole.
///
/// # Errors
///
/// A `ParseError` naming `member` when no entry has that name.
fn named<'e>(entries: &'e [Entry], name: &[u8], member: &str) -> Result<&'e Entry, Fault> {
    let wanted = String::from_utf8_lossy(name);
    entries
        .iter()
        .find(|entry| entry.name == wanted)
        .ok_or_else(|| {
            Fault::thrown_as(
                ThrownClass::Parse,
                format!(
                    "{member}(): the archive has no entry named \"{wanted}\". \
                     `Core\\Zip::entries()` is the list, and a name is compared whole rather than \
                     resolved as a path.",
                    wanted = nvs_runtime::quoted(&wanted)
                ),
            )
        })
}

/// The refusal for an entry this class will not read for a reason that is not
/// about its name.
fn refuses_entry(what: &str, name: &str) -> Fault {
    Fault::thrown_as(
        ThrownClass::Parse,
        format!("Core\\Zip will not read an entry: {what}: \"{name}\"."),
    )
}

/// The refusal for an entry whose output passes the bound.
///
/// It names what stopped it — the ratio, the ceiling, or what the archive had
/// left of the ceiling — for [`crate::compress`]'s reason: the first question a
/// caller asks is whether to lower its own argument or ask the operator about
/// `[limits]`, and only one of those two is ever the answer. An archive that
/// ran out part way says so rather than naming the remainder alone, which would
/// read as a ceiling nobody configured.
///
/// A held read that the ceiling stopped also names `Core\Zip::stream`, whose
/// ceiling is the larger streamed one: that is the call such an entry wants. A
/// read the ratio stopped does not, because `stream` keeps the same ratio.
fn over_bound(name: &str, input: usize, budget: &Budget, ceiling: u64) -> Fault {
    let by_ratio = ceiling < budget.left;
    let half = if by_ratio {
        format!("{} times its {input} bytes of input", budget.bound.ratio)
    } else if budget.left == budget.bound.bytes {
        format!("the limit of {} bytes", budget.bound.bytes)
    } else {
        format!(
            "the {} bytes left of this archive's limit of {} bytes",
            budget.left, budget.bound.bytes
        )
    };
    let key = if budget.streamed {
        "max_decompressed_streamed"
    } else {
        "max_decompressed"
    };
    let larger = if budget.streamed || by_ratio {
        ""
    } else {
        " To read a larger entry, use `Core\\Zip::stream`, which returns it in chunks."
    };
    Fault::thrown_as(
        ThrownClass::Parse,
        format!(
            "Core\\Zip: the entry \"{name}\" decompresses to more than {half}, so it is not \
             read. Lower `$maxBytes` or `$maxRatio` to read less. Neither can be raised past \
             `[limits] {key}` and `[limits] max_decompression_ratio`.{larger}"
        ),
    )
}

// ============================================================================
// Reading arguments
// ============================================================================

/// The `uint` in slot `at`.
///
/// # Errors
///
/// A [`Fault::fatal`] for a slot carrying anything but a non-negative integer.
fn uint_of(args: &[Value], at: usize, position: &str) -> Result<u64, Fault> {
    // unreachable from source: the parameter is `CoreTy::Uint`, so an argument
    // that is not a non-negative integer is `E0401` at the call site.
    args[at].as_uint().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Zip expected a non-negative `uint` for {position}, got tag {}",
            args[at].tag_byte()
        ))
    })
}

// ============================================================================
// The members
// ============================================================================

nvs_runtime::nvs_helper! {
    /// `Core\Zip::entries(Core\Bytes::Source $archive): array<tainted string>` — replacing
    /// `zip_read`/`zip_entry_name` and `ZipArchive::statIndex`.
    ///
    /// The listing is the whole archive's or nothing: [`directory`] refuses the
    /// archive rather than skipping the entry, so a program cannot receive a
    /// short list it has no way to know was short.
    fn nvs_core_zip_entries(ctx, args: [1]) {
        let mut archive = Archive::of(ctx, args, ENTRIES)?;
        let entries = directory(ctx, &mut archive)?;
        archive.finish()?;
        let mut out = NvsArray::new();
        for entry in entries {
            // The array asks for its own growth.
            nvs_runtime::affordable(Some(entry.name.len()), ENTRIES)?;
            out.append(Value::text(&entry.name));
        }
        Ok(Value::array(out))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Zip::read(Core\Bytes::Source $archive, string $name, uint $maxBytes = 67108864,
    /// uint $maxRatio = 1000): tainted bytes` — replacing `zip_entry_read` and
    /// `ZipArchive::getFromName`.
    ///
    /// The two bound arguments are **asks**, exactly as
    /// `Core\Compress::decompress`'s are: what the read runs under is
    /// [`Bound::within`], the smaller of the ask and what the operator
    /// configured, on each axis independently.
    fn nvs_core_zip_read(ctx, args: [4]) {
        // unreachable from source: the parameter is `CoreTy::Text`, so anything
        // that is not a `string` is `E0401` at the call site.
        let Some(name) = args[1].as_str_bytes() else {
            return Err(Fault::fatal(format!(
                "Core\\Zip expected a `string` entry name, got tag {}",
                args[1].tag_byte()
            )));
        };
        let asked = Bound {
            bytes: uint_of(args, 2, "`$maxBytes`")?,
            ratio: uint_of(args, 3, "`$maxRatio`")?,
        };
        let bound = Bound::ceiling(ctx).within(asked);

        let mut archive = Archive::of(ctx, args, READ)?;
        let entries = directory(ctx, &mut archive)?;
        let entry = named(&entries, name, READ)?;
        let octets = Budget::new(bound).read_from(ctx, &mut archive, entry)?;
        archive.finish()?;
        nvs_runtime::affordable(Some(octets.len()), READ)?;
        Ok(Value::bytes(NvsStr::new(&octets)))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Zip::extract(Core\Bytes::Source $archive, string $destination,
    /// uint $maxBytes = 1073741824, uint $maxRatio = 1000): uint` — replacing
    /// `ZipArchive::extractTo`.
    ///
    /// The order is the whole member: the archive is judged first, so a hostile
    /// entry refuses before any file exists; the destination is created and
    /// resolved once; and then each entry is placed by [`place`], which
    /// resolves every level before it creates anything inside it, and written
    /// by [`write_entry`]. The bound is one [`Budget::streamed`] for the whole
    /// call, so what a later entry decompresses under is what the archive has
    /// left of `[limits] max_decompressed_streamed`.
    fn nvs_core_zip_extract(ctx, args: [4]) {
        // unreachable from source: the parameter is `CoreTy::Text`, so anything
        // that is not a `string` is `E0401` at the call site.
        let Some(destination) = args[1].as_str_bytes() else {
            return Err(Fault::fatal(format!(
                "Core\\Zip expected a `string` destination, got tag {}",
                args[1].tag_byte()
            )));
        };
        let asked = Bound {
            bytes: uint_of(args, 2, "`$maxBytes`")?,
            ratio: uint_of(args, 3, "`$maxRatio`")?,
        };
        let mut budget = Budget::streamed(Bound::streamed_ceiling(ctx).within(asked));

        // Before the destination is even created: an archive that is refused
        // leaves nothing behind, which is what makes "the refusal is the
        // archive's rather than the extraction's" true of this member too.
        let mut archive = Archive::of(ctx, args, EXTRACT)?;
        let entries = directory(ctx, &mut archive)?;

        // A `string` is UTF-8, so this copies nothing before the door refuses a path that is too
        // long.
        let destination = String::from_utf8_lossy(destination);
        let named = Path::new(&*destination);
        nvs_runtime::capability::create_dir(ctx, named, EXTRACT)?;
        let root = nvs_runtime::capability::canonicalize(ctx, named, EXTRACT)?;

        // The entries are placed through `bounded_loop`, so the walk polls the
        // request's deadline once every 256 entries. `place` reads it once more
        // per folder level, and a file's decode once per block.
        let mut written = 0_u64;
        nvs_runtime::bounded_loop(ctx, EXTRACT, &entries, |ctx, entry| {
            let Some(target) = place(ctx, &root, entry)? else {
                return Ok(());
            };
            write_entry(ctx, &mut budget, &mut archive, entry, &target)?;
            written += 1;
            Ok(())
        })?;
        archive.finish()?;
        Ok(Value::uint(written))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Zip::stream(Core\Bytes::Source $archive, string $name,
    /// uint $maxBytes = 1073741824, uint $maxRatio = 1000): Core\Zip\Chunks` —
    /// one entry as a walk of chunks.
    ///
    /// The whole archive is judged by [`directory`] and the entry's local
    /// header read here, so a hostile archive throws at this call and not at
    /// the first step. Nothing is decompressed here: the first chunk is the
    /// first `advance()`. The bound is one [`Budget::streamed`] for the one
    /// entry.
    fn nvs_core_zip_stream(ctx, args: [4]) {
        // unreachable from source: the parameter is `CoreTy::Text`, so anything
        // that is not a `string` is `E0401` at the call site.
        let Some(name) = args[1].as_str_bytes() else {
            return Err(Fault::fatal(format!(
                "Core\\Zip expected a `string` entry name, got tag {}",
                args[1].tag_byte()
            )));
        };
        let asked = Bound {
            bytes: uint_of(args, 2, "`$maxBytes`")?,
            ratio: uint_of(args, 3, "`$maxRatio`")?,
        };
        let budget = Budget::streamed(Bound::streamed_ceiling(ctx).within(asked));

        let mut archive = Archive::of(ctx, args, STREAM)?;
        let entries = directory(ctx, &mut archive)?;
        let inflater = budget.open(ctx, &mut archive, named(&entries, name, STREAM)?)?;
        let (holder, ranged) = archive.into_walk(args[0]);
        let key = ctx.hold_open_reader(Box::new(Streaming {
            ranged,
            budget,
            inflater,
        }));
        Ok(crate::instance::build(
            &CHUNKS,
            [Value::uint(key), holder, Value::null()],
        ))
    }
}

/// One `Core\Zip\Chunks` walk's state, filed on the request under the key in
/// [`CHUNKS`]' first slot.
struct Streaming {
    /// The archive's source and window, `None` for an archive held as `bytes`
    /// and while a step has lent it to an [`Archive`].
    ranged: Option<Ranged>,
    /// The entry's bound, and the block it is decoded into.
    budget: Budget,
    /// The entry's decode.
    inflater: Inflater,
}

impl std::fmt::Debug for Streaming {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Streaming")
            .field("entry", &self.inflater.entry.name)
            .field("size", &self.inflater.size)
            .finish_non_exhaustive()
    }
}

impl nvs_runtime::HeldReader for Streaming {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl Streaming {
    /// The next chunk, as a fresh `bytes` value, or `None` at the entry's end,
    /// where a file's position is put back. `holder` is the archive the walk's
    /// slot keeps.
    ///
    /// # Errors
    ///
    /// [`Budget::step`]'s, and [`Archive::finish`]'s at the end.
    fn next(&mut self, ctx: &mut Ctx, holder: Value) -> Result<Option<Value>, Fault> {
        let mut archive = Archive::lend(&holder, self.ranged.take(), STREAM)?;
        let stepped = self
            .budget
            .step(ctx, &mut archive, &mut self.inflater)
            .map(|block| block.map(|block| Value::bytes(NvsStr::new(block))));
        let finished = match stepped {
            Ok(None) => archive.finish(),
            _ => Ok(()),
        };
        self.ranged = archive.give_back();
        let chunk = stepped?;
        finished?;
        Ok(chunk)
    }
}

/// One step of the walk `value`: the next chunk into [`CHUNKS_CHUNK_AT`] and
/// `true`, or `false` at its end. The end and a failure both drop the walk's
/// state and clear its slots, so the walk reads nothing more.
///
/// # Errors
///
/// [`Streaming::next`]'s, and a [`Fault::fatal`] for a receiver whose slots
/// hold the wrong shape, which compiled code cannot produce.
fn chunks_step(ctx: &mut Ctx, value: Value) -> Result<Value, Fault> {
    let member = nvs_runtime::sequence::ADVANCE;
    let receiver = crate::instance::receiver(value, &CHUNKS, member)?;
    let key = crate::instance::slot(receiver, CHUNKS_READER_AT)
        .as_uint()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{CHUNKS_NAME}::{member} expected a `uint` in its `{}` slot",
                CHUNKS.slots[CHUNKS_READER_AT]
            ))
        })?;
    if key == 0 {
        return Ok(Value::bool(false));
    }
    let holder = crate::instance::slot(receiver, CHUNKS_ARCHIVE_AT);
    let mut filed = ctx
        .take_open_reader(key)
        .ok_or_else(|| Fault::fatal(format!("{CHUNKS_NAME} has no walk under key {key}")))?;
    // The state is taken out of the request's table for the step, because the
    // step reads the archive under `ctx`, and filed again after.
    let stepped = match filed.as_any_mut().downcast_mut::<Streaming>() {
        Some(streaming) => streaming.next(ctx, holder),
        None => Err(Fault::fatal(format!(
            "{CHUNKS_NAME} found another reader under key {key}"
        ))),
    };
    match stepped {
        Ok(Some(chunk)) => {
            let again = ctx.hold_open_reader(filed);
            if again != key {
                crate::instance::set_slot(receiver, CHUNKS_READER_AT, Value::uint(again));
            }
            // `set_slot` releases the chunk the previous step gave, unless the
            // loop body still holds it.
            crate::instance::set_slot(receiver, CHUNKS_CHUNK_AT, chunk);
            Ok(Value::bool(true))
        }
        ended => {
            drop(filed);
            crate::instance::set_slot(receiver, CHUNKS_READER_AT, Value::uint(0));
            crate::instance::set_slot(receiver, CHUNKS_CHUNK_AT, Value::null());
            crate::instance::set_slot(receiver, CHUNKS_ARCHIVE_AT, Value::null());
            ended.map(|_| Value::bool(false))
        }
    }
}

/// The `free` hook of [`CHUNKS`] (`crate::instance`'s `FREES_STATE`): drops
/// the state of a walk the program let go of before its end.
pub(crate) fn free_chunks(ctx: &mut Ctx, object: Value) {
    let Some(receiver) = object.obj_ptr() else {
        return;
    };
    if let Some(key) = crate::instance::slot(receiver, CHUNKS_READER_AT).as_uint()
        && key != 0
    {
        drop(ctx.take_open_reader(key));
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterable<tainted bytes>::iterate(): Iterator<tainted bytes>` — the walk
    /// itself, because the next chunk does not exist when the walk is named.
    unsafe fn nvs_core_zip_chunks_iterate(_ctx, args: [1]) {
        crate::instance::receiver(args[0], &CHUNKS, nvs_runtime::sequence::ITERATE)?;
        Ok(args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<tainted bytes>::advance(): bool` — decompresses the next
    /// chunk, and answers `false` at the end of the entry.
    unsafe fn nvs_core_zip_chunks_advance(ctx, args: [1]), releases receiver {
        chunks_step(ctx, args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<tainted bytes>::current(): tainted bytes` — the chunk the last
    /// `advance()` gave, with a reference of its own.
    unsafe fn nvs_core_zip_chunks_current(_ctx, args: [1]), releases receiver {
        crate::instance::current_element(args[0], &CHUNKS, CHUNKS_CHUNK_AT, nvs_runtime::Tag::Null)
    }
}

/// Writes `entry` to `target` a block at a time, through a part file beside
/// it.
///
/// The part file is `<name>.<16 hex>.part`, created exclusively, so a name
/// already there throws and what is there is never followed. Once the whole
/// entry decoded and its CRC-32 matched, the part file is renamed to `target`
/// by [`nvs_runtime::capability::rename_new`], which throws when `target` is
/// already there. On any failure the part file is removed, and the first
/// failure is the one returned. Nothing is ever left under `target` that is
/// not the whole entry.
///
/// # Errors
///
/// [`Budget::stream_from`]'s `ParseError`s and the deadline's `FATAL`, and an
/// `IOError` when the part file cannot be created, written or renamed.
fn write_entry(
    ctx: &mut Ctx,
    budget: &mut Budget,
    archive: &mut Archive<'_>,
    entry: &Entry,
    target: &Path,
) -> Result<(), Fault> {
    let Some(name) = target.file_name() else {
        // unreachable from source: `place` joins a non-empty last component to
        // the folder, and an entry without one gives no path to write.
        return Err(Fault::fatal(format!(
            "Core\\Zip::extract(): the entry \"{}\" has no file name",
            entry.name
        )));
    };
    let tag = crate::random::draw(ctx, |rng| rand::Rng::next_u64(rng));
    let mut part_name = name.to_os_string();
    part_name.push(format!(".{tag:016x}.part"));
    let part = target.with_file_name(part_name);
    let mut file = nvs_runtime::capability::create(ctx, &part, false, EXTRACT)?;
    let streamed = budget.stream_from(ctx, archive, entry, &mut |block: &[u8]| {
        file.write_all(block)
            .map_err(|err| nvs_runtime::capability::io_failure(EXTRACT, target, &err))
    });
    drop(file);
    let renamed =
        streamed.and_then(|_| nvs_runtime::capability::rename_new(ctx, &part, target, EXTRACT));
    if renamed.is_err() {
        // The first failure is the one the caller reads. A part file that
        // cannot be removed is left, and it never has the entry's name.
        let _ = nvs_runtime::capability::remove_file(ctx, &part, EXTRACT);
    }
    renamed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The one fresh reference a helper call answered with, owned by the test.
    fn owned(answer: Value) -> OwnedValue {
        #[expect(
            unsafe_code,
            reason = "a helper call answers one fresh reference, which the test owns"
        )]
        unsafe {
            OwnedValue::from_raw(answer)
        }
    }

    /// A bound roomy enough not to be the subject of a test that is about
    /// something else.
    const ROOMY: Bound = Bound {
        bytes: 1 << 20,
        ratio: 1 << 20,
    };

    /// [`super::directory`] over an archive held as `bytes`.
    fn directory(raw: &[u8]) -> Result<Vec<Entry>, Fault> {
        super::directory(&mut Ctx::buffered(), &mut Archive::slice(raw, ENTRIES))
    }

    /// An entry's compressed octets in an archive held as `bytes`.
    fn frame<'r>(raw: &'r [u8], entry: &Entry) -> Result<&'r [u8], Fault> {
        let from = super::frame(&mut Ctx::buffered(), &mut Archive::slice(raw, READ), entry)?;
        Ok(clip(raw, from, entry.compressed as u64))
    }

    impl Budget {
        /// [`Budget::read_from`] over an archive held as `bytes`.
        fn read(&mut self, raw: &[u8], entry: &Entry) -> Result<Vec<u8>, Fault> {
            self.read_from(&mut Ctx::buffered(), &mut Archive::slice(raw, READ), entry)
        }

        /// [`Budget::stream_from`] over an archive held as `bytes`.
        fn stream(
            &mut self,
            raw: &[u8],
            entry: &Entry,
            sink: &mut dyn FnMut(&[u8]) -> Result<(), Fault>,
        ) -> Result<u64, Fault> {
            self.stream_from(
                &mut Ctx::buffered(),
                &mut Archive::slice(raw, READ),
                entry,
                sink,
            )
        }
    }

    /// One entry, as an archive builder takes it.
    struct Written<'a> {
        /// The entry's name, exactly as it goes on the wire.
        name: &'a str,
        /// The entry's octets, before they are compressed.
        data: Vec<u8>,
        /// The high half of the external attributes — the Unix mode, where the
        /// symlink bit lives.
        mode: u32,
        /// Whether [`archive`] deflates the entry. [`zip64`] stores every entry.
        deflate: bool,
    }

    impl<'a> Written<'a> {
        /// An ordinary stored entry.
        fn plain(name: &'a str, data: &str) -> Self {
            Self {
                name,
                data: data.as_bytes().to_vec(),
                mode: 0o100_644,
                deflate: false,
            }
        }

        /// The same entry with `S_IFLNK` set, which is how an archive says an
        /// entry is a symlink and its data is the target.
        fn symlink(name: &'a str, target: &str) -> Self {
            Self {
                name,
                data: target.as_bytes().to_vec(),
                mode: 0o120_777,
                deflate: false,
            }
        }

        /// An ordinary entry, deflated.
        fn deflated(name: &'a str, data: &str) -> Self {
            Self {
                deflate: true,
                ..Self::plain(name, data)
            }
        }
    }

    /// The CRC-32 an archive records for an entry's octets. A builder here has
    /// to get it right or every archive it writes is a corrupt one, which is
    /// the same fact `an_extracted_entry_whose_crc_mismatches_is_refused`
    /// asserts from the other side.
    fn crc_of(data: &[u8]) -> u32 {
        let mut sum = crc32fast::Hasher::new();
        sum.update(data);
        sum.finalize()
    }

    /// A zip archive carrying `written`, each entry stored unless it is
    /// [`Written::deflated`].
    ///
    /// Written here rather than fetched from a fixture directory so that a
    /// hostile archive is *derived from the attack* rather than from a blob
    /// somebody once produced: the name and the mode are the test's own
    /// arguments, so a refusal cannot pass by matching a file this repository
    /// happens to hold.
    fn archive(written: &[Written<'_>]) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        let mut directory: Vec<u8> = Vec::new();
        let mut count = 0_u16;
        for entry in written {
            let at = u32::try_from(out.len()).expect("a test archive is small");
            let name = entry.name.as_bytes();
            let size = u32::try_from(entry.data.len()).expect("a test entry is small");
            let crc = crc_of(&entry.data);
            let (method, body) = if entry.deflate {
                let mut encoder =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
                encoder
                    .write_all(&entry.data)
                    .expect("a Vec takes every write");
                (DEFLATE, encoder.finish().expect("a Vec takes every write"))
            } else {
                (STORED, entry.data.clone())
            };
            let packed = u32::try_from(body.len()).expect("a test entry is small");
            let [low, high] = method.to_le_bytes();
            out.extend_from_slice(&LOCAL_SIGNATURE.to_le_bytes());
            out.extend_from_slice(&[20, 0, 0, 0, low, high, 0, 0, 0, 0]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&packed.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(
                &u16::try_from(name.len())
                    .expect("a test entry's name is short")
                    .to_le_bytes(),
            );
            out.extend_from_slice(&0_u16.to_le_bytes());
            out.extend_from_slice(name);
            out.extend_from_slice(&body);

            directory.extend_from_slice(&CENTRAL_SIGNATURE.to_le_bytes());
            directory.extend_from_slice(&[20, 3, 20, 0, 0, 0, low, high, 0, 0, 0, 0]);
            directory.extend_from_slice(&crc.to_le_bytes());
            directory.extend_from_slice(&packed.to_le_bytes());
            directory.extend_from_slice(&size.to_le_bytes());
            directory.extend_from_slice(
                &u16::try_from(name.len())
                    .expect("a test entry's name is short")
                    .to_le_bytes(),
            );
            directory.extend_from_slice(&0_u16.to_le_bytes());
            directory.extend_from_slice(&0_u16.to_le_bytes());
            directory.extend_from_slice(&0_u16.to_le_bytes());
            directory.extend_from_slice(&0_u16.to_le_bytes());
            directory.extend_from_slice(&(entry.mode << 16).to_le_bytes());
            directory.extend_from_slice(&at.to_le_bytes());
            directory.extend_from_slice(name);
            count += 1;
        }

        let offset = u32::try_from(out.len()).expect("a test archive is small");
        let size = u32::try_from(directory.len()).expect("a test directory is small");
        out.extend_from_slice(&directory);
        out.extend_from_slice(&END_SIGNATURE.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out
    }

    /// A refusal's message, asserting on the way past that it is a
    /// `ParseError` — the goal's "a refusal is a diagnostic and never a failed
    /// I/O error", which every case below gets for free by reading its message
    /// through here.
    fn refusal(fault: Fault) -> String {
        match fault {
            Fault::Thrown(ThrownClass::Parse, message) => message.to_string(),
            Fault::Thrown(class, message) => {
                panic!("a `Core\\Zip` refusal is a `ParseError`, not {class:?}: {message}")
            }
            _ => panic!("a `Core\\Zip` refusal is a throw a program can catch"),
        }
    }

    /// The refusal `directory` answers for `written`, or a panic where it
    /// accepted the archive.
    fn refused(written: &[Written<'_>]) -> String {
        let raw = archive(written);
        match directory(&raw) {
            Ok(entries) => panic!(
                "an archive of {:?} was accepted, listing {:?}",
                written.iter().map(|entry| entry.name).collect::<Vec<_>>(),
                entries.iter().map(|entry| &entry.name).collect::<Vec<_>>()
            ),
            Err(fault) => refusal(fault),
        }
    }

    /// The reader is what refuses, so an ordinary archive still reads — the
    /// control every refusal below is measured against.
    #[test]
    fn an_ordinary_archive_lists_and_reads_its_entries() {
        let raw = archive(&[
            Written::plain("notes/one.txt", "first"),
            Written::plain("notes/two.txt", "second"),
        ]);
        let entries = directory(&raw).expect("an ordinary archive reads");
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            ["notes/one.txt", "notes/two.txt"]
        );
        assert_eq!(
            Budget::new(ROOMY)
                .read(&raw, &entries[1])
                .expect("a stored entry reads"),
            b"second"
        );
    }

    /// Two entries over the same octets are refused, whether both name one local
    /// header or the second one begins inside the data of the first. Two entries
    /// that only touch are read, in either order of the directory.
    // covers: Core\Zip::entries, Core\Zip::read, Core\Zip::extract, Core\Zip::stream
    #[test]
    fn an_archive_whose_entries_overlap_is_refused() {
        let entry = |name: &str, at: u64, compressed: usize| Entry {
            name: name.to_owned(),
            method: STORED,
            crc: 0,
            compressed,
            at,
        };
        // `a.txt` covers 30 + 5 + 10 octets.
        let first = entry("a.txt", 0, 10);
        for at in [0, 1, 44] {
            let read = refuse_overlap(&[first.clone(), entry("b.txt", at, 10)]);
            let message = refusal(read.expect_err("the entries overlap"));
            assert!(message.contains("begins inside another entry"), "{message}");
        }
        for pair in [
            [first.clone(), entry("b.txt", 45, 10)],
            [entry("b.txt", 45, usize::MAX), first],
        ] {
            assert!(refuse_overlap(&pair).is_ok(), "{pair:?}");
        }

        // The same through the reader: the second central record is pointed at
        // the first entry's local header.
        let mut raw = archive(&[
            Written::plain("a.txt", "one"),
            Written::plain("b.txt", "one"),
        ]);
        assert!(directory(&raw).is_ok());
        let second = raw
            .windows(4)
            .rposition(|four| four == CENTRAL_SIGNATURE.to_le_bytes())
            .expect("the archive has a directory");
        raw[second + 42..second + 46].fill(0);
        let message = refusal(directory(&raw).expect_err("both entries are the first one"));
        assert!(message.contains("begins inside another entry"), "{message}");
    }

    /// What `entries` returns for `written`, called the way a program calls it:
    /// the names in order, or `None` where the member threw.
    fn listed(ctx: &mut Ctx, written: &[Written<'_>]) -> Option<Vec<String>> {
        let raw = OwnedValue::bytes(NvsStr::new(&archive(written)));
        nvs_runtime::call(nvs_core_zip_entries::HELPER, ctx, &[raw.get()])
            .ok()
            .map(|answer| {
                let answer = owned(answer);
                crate::str::Elements::of(
                    answer
                        .get()
                        .array_ptr()
                        .expect("`entries` returns an array"),
                )
                .map(|name| name.as_text().expect("a name is a string").to_owned())
                .collect()
            })
    }

    /// The member answers the central directory's order, which is not sorted
    /// order, lists as many entries as a narrow end record can count without a
    /// scan per entry, and answers nothing at all for an archive with one
    /// hostile entry in it — never the entries around it. Under Miri the long
    /// directory has a hundred entries, because the scan it guards against is
    /// a speed question and Miri checks memory.
    // covers: Core\Zip::entries
    #[test]
    fn the_member_lists_the_directory_in_order_or_throws_for_the_whole_archive() {
        let mut ctx = Ctx::buffered();
        assert_eq!(
            listed(
                &mut ctx,
                &[
                    Written::plain("zeta.txt", "z"),
                    Written::plain("alpha/", ""),
                    Written::plain("alpha/beta.txt", "b"),
                ]
            ),
            Some(vec![
                "zeta.txt".to_owned(),
                "alpha/".to_owned(),
                "alpha/beta.txt".to_owned()
            ])
        );

        // Every name distinct and 65534 of them, the most a narrow end record
        // counts — `0xFFFF` there says the count is in a zip64 record. A
        // repeated-name check that scanned the entries before each one would
        // make this case the slow one in the binary.
        let count = if cfg!(miri) { 100 } else { WIDE_U16 - 1 };
        let names: Vec<String> = (0..count).map(|at| format!("{at:04x}")).collect();
        let many: Vec<Written<'_>> = names.iter().map(|name| Written::plain(name, "")).collect();
        let answer = listed(&mut ctx, &many).expect("distinct names list");
        assert_eq!(answer.len(), usize::from(count));
        assert_eq!(
            answer.last().map(String::as_str),
            Some(format!("{:04x}", count - 1).as_str())
        );

        for hostile in [
            Written::plain("../escape", "x"),
            Written::symlink("inside.txt", "/etc/passwd"),
            Written::plain("zeta.txt", "again"),
        ] {
            let written = [Written::plain("zeta.txt", "z"), hostile];
            assert_eq!(listed(&mut ctx, &written), None);
            assert!(
                ctx.take_pending().is_some(),
                "the refusal is a throw a program can catch"
            );
        }
    }

    /// The most bytes a call of `helper` held past its memory limit, over many
    /// limits, so one of them falls right before each growth. Each call either
    /// ends or is refused by the limit.
    fn most_past_the_limit(helper: nvs_runtime::Helper, args: &[Value]) -> usize {
        let mut most = 0;
        for limit in (1..=16).map(|step: usize| step << 20) {
            let mut ctx = Ctx::buffered();
            ctx.set_memory_limit(limit);
            if let Ok(answer) = nvs_runtime::call(helper, &mut ctx, args) {
                drop(owned(answer));
            }
            most = most.max(ctx.memory_peak().saturating_sub(limit));
        }
        most
    }

    /// The octets of an entry and the list of the entries ask the memory limit
    /// before they grow. A small archive can hold many times its size of both.
    // covers: Core\Zip::read, Core\Zip::entries
    #[test]
    #[cfg_attr(miri, ignore = "it decompresses 5 MiB many times")]
    fn an_archive_stops_at_the_memory_limit_while_it_is_read() {
        let zeros = "0".repeat(5 << 20);
        let raw = OwnedValue::bytes(NvsStr::new(&archive(&[Written::deflated("a", &zeros)])));
        let name = OwnedValue::text("a");
        let (bytes, ratio) = (OwnedValue::uint(64 << 20), OwnedValue::uint(1 << 20));
        let args = [raw.get(), name.get(), bytes.get(), ratio.get()];
        let read = most_past_the_limit(nvs_core_zip_read::HELPER, &args);

        let names: Vec<String> = (0..WIDE_U16 - 1).map(|at| format!("{at:04x}")).collect();
        let many: Vec<Written<'_>> = names.iter().map(|name| Written::plain(name, "")).collect();
        let raw = OwnedValue::bytes(NvsStr::new(&archive(&many)));
        let listed = most_past_the_limit(nvs_core_zip_entries::HELPER, &[raw.get()]);
        assert!(
            read < 256 << 10 && listed < 256 << 10,
            "past the limit: {read} bytes for `read`, {listed} for `entries`"
        );
    }

    /// What `read` returns for the entry `name` of `raw` under the bound
    /// `(bytes, ratio)`, called the way a program calls it: the octets, or the
    /// message of what it threw.
    fn read_from(
        ctx: &mut Ctx,
        raw: &[u8],
        name: &str,
        bytes: u64,
        ratio: u64,
    ) -> Result<Vec<u8>, String> {
        let args = [
            OwnedValue::bytes(NvsStr::new(raw)),
            OwnedValue::text(name),
            OwnedValue::uint(bytes),
            OwnedValue::uint(ratio),
        ];
        match nvs_runtime::call(
            nvs_core_zip_read::HELPER,
            ctx,
            &args.each_ref().map(OwnedValue::get),
        ) {
            Ok(answer) => {
                let answer = owned(answer);
                Ok(answer
                    .get()
                    .as_bytes()
                    .expect("`read` returns bytes")
                    .to_vec())
            }
            Err(_) => Err(ctx
                .take_pending()
                .expect("the refusal is a throw a program can catch")
                .into_owned()),
        }
    }

    /// The member reads one entry whole, and each half of the bound holds on
    /// both sides of its boundary: the last accepted value reads, the first
    /// refused one throws, and `0` is a bound of zero. A name is compared whole
    /// and never resolved as a path, and an entry whose zip64 size would carry
    /// its end past the address space is refused rather than summed.
    // covers: Core\Zip::read
    #[test]
    fn the_member_reads_one_entry_under_a_bound_held_on_both_sides() {
        let mut ctx = Ctx::buffered();
        let raw = archive(&[
            Written::plain("notes/one.txt", "first"),
            Written::plain("empty.txt", ""),
        ]);
        let big = u64::MAX;
        assert_eq!(
            read_from(&mut ctx, &raw, "notes/one.txt", big, big).as_deref(),
            Ok(&b"first"[..])
        );

        // The octet half: five octets read under a bound of five, and throw
        // under four.
        assert_eq!(
            read_from(&mut ctx, &raw, "notes/one.txt", 5, big).as_deref(),
            Ok(&b"first"[..])
        );
        let short = read_from(&mut ctx, &raw, "notes/one.txt", 4, big)
            .expect_err("four octets is one short of the entry");
        assert!(short.contains("\"notes/one.txt\""), "{short}");

        // Zero is a bound of zero: an empty entry fits it and nothing else does.
        assert_eq!(
            read_from(&mut ctx, &raw, "empty.txt", 0, big).as_deref(),
            Ok(&b""[..])
        );
        assert!(read_from(&mut ctx, &raw, "notes/one.txt", 0, big).is_err());

        // The ratio half: a stored entry is one octet out per octet in.
        assert!(read_from(&mut ctx, &raw, "notes/one.txt", big, 1).is_ok());
        assert!(read_from(&mut ctx, &raw, "notes/one.txt", big, 0).is_err());

        for missing in ["missing.txt", "./notes/one.txt", "notes\\one.txt", "notes"] {
            let message = read_from(&mut ctx, &raw, missing, big, big)
                .expect_err("a name the archive does not hold throws");
            assert!(message.contains("no entry named"), "{missing}: {message}");
        }

        let entries = directory(&raw).expect("an ordinary archive reads");
        let past = Entry {
            compressed: usize::MAX - 8,
            ..entries[0].clone()
        };
        assert!(
            refusal(frame(&raw, &past).expect_err("the end would wrap"))
                .contains("runs past the end")
        );
    }

    /// The same entries written the way a zip64 writer writes them: every size
    /// and every local-header offset is the `0xFFFFFFFF` sentinel with the real
    /// value in a zip64 extra field, and the end record hands its entry count
    /// and its directory's offset to a zip64 end record a locator points at.
    ///
    /// Written whole rather than by patching [`archive`]'s output, because what
    /// is asserted is that *every* one of those values comes out of the wide
    /// record: a patch that missed one would leave the narrow field it forgot
    /// readable, and the case would pass on the field it never widened.
    fn zip64(written: &[Written<'_>]) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        let mut directory: Vec<u8> = Vec::new();
        let mut count = 0_u64;
        for entry in written {
            let at = u64::try_from(out.len()).expect("a test archive is small");
            let name = entry.name.as_bytes();
            let size = u64::try_from(entry.data.len()).expect("a test entry is small");
            let crc = crc_of(&entry.data);
            let name_len = u16::try_from(name.len()).expect("a test entry's name is short");

            // The local header, carrying a zip64 extra field of its own. The
            // sizes here are never read — the central directory's are — so what
            // this pins is that an entry's data is found past its extra area
            // rather than at a fixed offset from its name.
            out.extend_from_slice(&LOCAL_SIGNATURE.to_le_bytes());
            out.extend_from_slice(&[45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&WIDE_U32.to_le_bytes());
            out.extend_from_slice(&WIDE_U32.to_le_bytes());
            out.extend_from_slice(&name_len.to_le_bytes());
            out.extend_from_slice(&20_u16.to_le_bytes());
            out.extend_from_slice(name);
            out.extend_from_slice(&ZIP64_EXTRA_ID.to_le_bytes());
            out.extend_from_slice(&16_u16.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&entry.data);

            // And the central record, whose extra field carries all three of
            // the values its narrow fields sentinel out, in the format's order.
            directory.extend_from_slice(&CENTRAL_SIGNATURE.to_le_bytes());
            directory.extend_from_slice(&[45, 3, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            directory.extend_from_slice(&crc.to_le_bytes());
            directory.extend_from_slice(&WIDE_U32.to_le_bytes());
            directory.extend_from_slice(&WIDE_U32.to_le_bytes());
            directory.extend_from_slice(&name_len.to_le_bytes());
            directory.extend_from_slice(&28_u16.to_le_bytes());
            directory.extend_from_slice(&0_u16.to_le_bytes());
            directory.extend_from_slice(&0_u16.to_le_bytes());
            directory.extend_from_slice(&0_u16.to_le_bytes());
            directory.extend_from_slice(&(entry.mode << 16).to_le_bytes());
            directory.extend_from_slice(&WIDE_U32.to_le_bytes());
            directory.extend_from_slice(name);
            directory.extend_from_slice(&ZIP64_EXTRA_ID.to_le_bytes());
            directory.extend_from_slice(&24_u16.to_le_bytes());
            directory.extend_from_slice(&size.to_le_bytes());
            directory.extend_from_slice(&size.to_le_bytes());
            directory.extend_from_slice(&at.to_le_bytes());
            count += 1;
        }

        let offset = u64::try_from(out.len()).expect("a test archive is small");
        let size = u64::try_from(directory.len()).expect("a test directory is small");
        out.extend_from_slice(&directory);

        // The zip64 end record, which is where the count and the offset the end
        // record below sentinels out actually are. Its declared width is what
        // follows the width field itself.
        let record = u64::try_from(out.len()).expect("a test archive is small");
        out.extend_from_slice(&ZIP64_END_SIGNATURE.to_le_bytes());
        out.extend_from_slice(&44_u64.to_le_bytes());
        out.extend_from_slice(&45_u16.to_le_bytes());
        out.extend_from_slice(&45_u16.to_le_bytes());
        out.extend_from_slice(&0_u32.to_le_bytes());
        out.extend_from_slice(&0_u32.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());

        // The locator, which is the only reason the record above can be found.
        out.extend_from_slice(&ZIP64_LOCATOR_SIGNATURE.to_le_bytes());
        out.extend_from_slice(&0_u32.to_le_bytes());
        out.extend_from_slice(&record.to_le_bytes());
        out.extend_from_slice(&1_u32.to_le_bytes());

        out.extend_from_slice(&END_SIGNATURE.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&WIDE_U16.to_le_bytes());
        out.extend_from_slice(&WIDE_U16.to_le_bytes());
        out.extend_from_slice(&WIDE_U32.to_le_bytes());
        out.extend_from_slice(&WIDE_U32.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out
    }

    /// An archive written the zip64 way reads: each entry's sizes and its local
    /// header's offset come out of its own extra field, and the entry count and
    /// the directory's offset out of the zip64 end record.
    ///
    /// Two entries, so the second's offset is a value the narrow field could
    /// not have carried by accident — a reader taking the sentinel for an
    /// offset lands nowhere, but one taking a zeroed field for one would find
    /// the *first* entry's header and answer the wrong octets while looking
    /// right. The refusals and the bound are the same reader's, so a hostile
    /// entry is refused here too, and an archive that says it is zip64 with no
    /// zip64 record behind it is refused rather than read from the sentinels.
    #[test]
    fn a_zip64_archive_is_read_through_its_extra_fields_and_end_record() {
        let raw = zip64(&[
            Written::plain("notes/one.txt", "first"),
            Written::plain("notes/two.txt", "second"),
        ]);
        let entries = directory(&raw).expect("a zip64 archive reads");
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            ["notes/one.txt", "notes/two.txt"]
        );
        assert_eq!(
            Budget::new(ROOMY)
                .read(&raw, &entries[0])
                .expect("the first entry reads"),
            b"first"
        );
        assert_eq!(
            Budget::new(ROOMY)
                .read(&raw, &entries[1])
                .expect("the second entry reads"),
            b"second"
        );

        let hostile = zip64(&[Written::plain("../escape", "x")]);
        let message = refusal(directory(&hostile).expect_err("a traversing entry is refused"));
        assert!(
            message.contains("traverses out of the archive"),
            "{message}"
        );

        let mut lying = raw.clone();
        let locator = lying.len() - END_WIDTH - ZIP64_LOCATOR_WIDTH;
        lying[locator..locator + 4].copy_from_slice(&0_u32.to_le_bytes());
        let message = refusal(
            directory(&lying).expect_err("a sentinel with no zip64 record behind it is refused"),
        );
        assert!(
            message.contains("no zip64 locator precedes it"),
            "{message}"
        );
    }

    /// An entry whose octets do not match the CRC-32 the archive recorded is
    /// refused rather than answered — and so never written, since `extract`
    /// reads through the same [`Budget::read`] this asserts on.
    ///
    /// The corruption is a flipped octet in a *stored* entry, which is the half
    /// a checksum is the only catch for: a deflate stream that has been
    /// corrupted already fails to decode, so a reader with no checksum at all
    /// still looks right on one. The archive lists either way, because its
    /// central directory is untouched.
    #[test]
    fn an_extracted_entry_whose_crc_mismatches_is_refused() {
        let sound = archive(&[Written::plain("notes/one.txt", "first")]);
        let at = sound
            .windows(5)
            .position(|window| window == b"first")
            .expect("the stored entry's octets are in the archive");
        let mut corrupt = sound.clone();
        corrupt[at] = b'F';

        let entries = directory(&corrupt).expect("the central directory is intact, so it lists");
        let message = refusal(
            Budget::new(ROOMY)
                .read(&corrupt, &entries[0])
                .expect_err("a corrupt entry is refused"),
        );
        assert!(message.contains("CRC-32"), "{message}");
        assert!(message.contains("notes/one.txt"), "{message}");

        // The same entry sound reads, so what is asserted is the mismatch and
        // not a reader that refuses whatever it is given.
        let entries = directory(&sound).expect("the archive reads");
        assert_eq!(
            Budget::new(ROOMY)
                .read(&sound, &entries[0])
                .expect("a sound entry reads"),
            b"first"
        );
    }

    /// Stage 4's first refusal: a `..` entry is refused when the archive is
    /// read, by the one sentence all three path refusals share.
    ///
    /// The archive is otherwise ordinary and the traversing entry is second, so
    /// a reader that judged only the first entry — or that judged at extraction
    /// time and let a listing through — fails here rather than passing on the
    /// happy path.
    #[test]
    fn a_traversing_entry_is_refused_at_read_time_by_the_diagnostic_that_names_the_rule() {
        let message = refused(&[
            Written::plain("notes/one.txt", "first"),
            Written::plain("../../etc/passwd", "root:x:0:0"),
        ]);
        assert!(
            message.contains("it traverses out of the archive with a `..` component"),
            "{message}"
        );
        assert!(
            message.contains("does not read an entry that could leave its folder"),
            "the refusal is the path refusal: {message}"
        );

        // A `..` anywhere in the name, not only at its front, and under either
        // separator — `Core\Path`'s grammar is one grammar on every platform,
        // which is what keeps this refusal the same on the Windows leg and the
        // WSL one.
        for name in ["notes/../../etc/passwd", r"notes\..\..\etc\passwd"] {
            let message = refused(&[Written {
                name,
                data: b"root:x:0:0".to_vec(),
                mode: 0o100_644,
                deflate: false,
            }]);
            assert!(message.contains("`..` component"), "{name}: {message}");
        }
    }

    /// Stage 4's second refusal, and the same way: an entry that names a root
    /// never becomes a path at all.
    ///
    /// A drive letter counts, on Linux as much as on Windows: an archive is
    /// read the same way everywhere, and an archive written to attack a Windows
    /// host is not something a Linux reader should hand over intact.
    #[test]
    fn an_absolute_path_entry_is_refused_the_same_way() {
        for name in [
            "/etc/passwd",
            r"\windows\system32\drivers\etc\hosts",
            r"C:\hosts",
            "C:hosts",
            "notes/E:hosts",
        ] {
            let message = refused(&[
                Written::plain("notes/one.txt", "first"),
                Written {
                    name,
                    data: b"pwned".to_vec(),
                    mode: 0o100_644,
                    deflate: false,
                },
            ]);
            assert!(
                message.contains("it names an absolute path"),
                "{name}: {message}"
            );
            assert!(
                message.contains("does not read an entry that could leave its folder"),
                "{name}: {message}"
            );
        }
    }

    /// A name with an empty or a `.` folder is a second name for another file,
    /// and a control character is in no portable file name. Each is refused
    /// when the archive is read, beside the name it would collide with or
    /// alone. A folder's own entry ends with one `/` and is still read.
    #[test]
    fn a_name_that_extracts_to_another_name_is_refused_at_read_time() {
        for (name, said) in [
            ("./a.txt", "an empty or a `.` folder"),
            ("a/./b.txt", "an empty or a `.` folder"),
            ("a//b.txt", "an empty or a `.` folder"),
            (r"a\.\b.txt", "an empty or a `.` folder"),
            ("a//", "an empty or a `.` folder"),
            ("a\0b.txt", r#""a\u{0}b.txt""#),
            ("a\nb.txt", r#""a\nb.txt""#),
        ] {
            let message = refused(&[
                Written::plain("a.txt", "first"),
                Written {
                    name,
                    data: b"second".to_vec(),
                    mode: 0o100_644,
                    deflate: false,
                },
            ]);
            assert!(message.contains(said), "{name:?}: {message}");
        }
        for name in ["a/", "a/b/", ".hidden", "a/.b", "a.", "a/..b"] {
            assert_eq!(judge_name(name), Ok(()), "{name:?}");
        }
    }

    /// Stage 4's third refusal, and the same way: a symlink entry is refused
    /// for what it *is*, whatever its name looks like.
    ///
    /// The name here is ordinary and would pass both path tests, so this can
    /// only pass by reading the mode — which is the point: a symlink entry
    /// whose target is `/etc/passwd` turns every later write through it into a
    /// write outside the destination, and the name gives no sign of it.
    #[test]
    fn a_symlink_entry_is_refused_the_same_way() {
        let message = refused(&[
            Written::plain("notes/one.txt", "first"),
            Written::symlink("notes/two.txt", "/etc/passwd"),
        ]);
        assert!(message.contains("it is a symlink"), "{message}");
        assert!(
            message.contains("does not read an entry that could leave its folder"),
            "{message}"
        );

        // The same entry without the symlink bit is ordinary, which is what
        // makes the assertion above about the mode rather than about the name.
        let raw = archive(&[Written::plain("notes/two.txt", "/etc/passwd")]);
        assert_eq!(
            directory(&raw).expect("an ordinary entry reads")[0].name,
            "notes/two.txt"
        );
    }

    /// The folder bound on both sides: 64 folders read, whether the entry is a
    /// file or a folder, and 65 are refused. A name that is only long is not
    /// deep, so a long file name under one folder reads too.
    // covers: Core\Zip::extract
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn an_entry_nesting_more_than_sixty_four_folders_is_refused() {
        let deepest_file = format!("{}f.txt", "d/".repeat(MAX_FOLDERS));
        let deepest_folder = "d/".repeat(MAX_FOLDERS);
        let long = format!("d/{}.txt", "n".repeat(1000));
        let raw = archive(&[
            Written::plain(&deepest_file, "x"),
            Written::plain(&deepest_folder, ""),
            Written::plain(&long, "x"),
        ]);
        assert_eq!(directory(&raw).expect("64 folders read").len(), 3);

        let too_deep_file = format!("{}f.txt", "d/".repeat(MAX_FOLDERS + 1));
        let message = refused(&[Written::plain(&too_deep_file, "x")]);
        assert!(
            message.contains("it nests 65 folders and an archive may nest at most 64"),
            "{message}"
        );
        // The message carries the start of the name and not all of it.
        assert!(message.len() < too_deep_file.len() + 250, "{message}");
        let too_deep_folder = "d/".repeat(MAX_FOLDERS + 1);
        assert!(refused(&[Written::plain(&too_deep_folder, "")]).contains("it nests 65 folders"));

        // Extraction reaches the deepest name the reader accepts, one level at
        // a time, and writes the file at the bottom of it.
        let (_dir, root) = temp_root("deepest");
        std::fs::create_dir_all(&root).expect("the scratch root is this test's to create");
        let mut ctx = granting(&root);
        let raw = archive(&[Written::plain(&deepest_file, "x")]);
        let into = root.join("out");
        assert_eq!(
            extract_into(&mut ctx, &raw, &into, u64::MAX, u64::MAX),
            Ok(1)
        );
        assert!(into.join(&deepest_file).is_file());
        std::fs::remove_dir_all(&root).ok();
    }

    /// An archive naming one entry twice is refused, because a reader that
    /// answers one of the two and a writer that wrote the other is the whole
    /// attack.
    #[test]
    fn an_archive_naming_the_same_entry_twice_is_refused() {
        let message = refused(&[
            Written::plain("notes/one.txt", "harmless"),
            Written::plain("notes/one.txt", "not"),
        ]);
        assert!(message.contains("the archive names it twice"), "{message}");
    }

    /// The bomb, both halves of the one rule: `Core\Compress`'s bound charged
    /// per entry, and the same bound charged across the whole archive.
    ///
    /// Each half is asserted on both sides of its boundary, so a reader that
    /// stops one octet early — or one that applies the bound to the size a
    /// header claimed rather than to what came out, or that gives every entry
    /// the whole ceiling again — fails rather than printing plausibly.
    #[test]
    fn a_decompression_bomb_is_refused_by_stage_twos_bound_per_entry_and_across_the_archive() {
        // Per entry, on both sides of the boundary: one octet past the ceiling
        // is refused and the ceiling itself reads, so a reader that stops one
        // entry early fails here rather than looking right.
        let raw = archive(&[Written::plain("big.txt", &"A".repeat(4096))]);
        let entries = directory(&raw).expect("the archive reads");

        let refused = Budget::new(Bound {
            bytes: 4095,
            ratio: 1 << 20,
        })
        .read(&raw, &entries[0])
        .expect_err("an entry past the ceiling is refused");
        let message = refusal(refused);
        assert!(message.contains("the limit of 4095 bytes"), "{message}");
        assert!(message.contains("decompresses to more than"), "{message}");

        assert_eq!(
            Budget::new(Bound {
                bytes: 4096,
                ratio: 1 << 20
            })
            .read(&raw, &entries[0])
            .expect("an entry at the ceiling reads")
            .len(),
            4096
        );

        // And across the archive: two entries each within a 6000 octet ceiling
        // whose total is not, which is the same attack one level up.
        let raw = archive(&[
            Written::plain("one", &"A".repeat(4096)),
            Written::plain("two", &"B".repeat(4096)),
        ]);
        let entries = directory(&raw).expect("the archive reads");
        let mut budget = Budget::new(Bound {
            bytes: 6000,
            ratio: 1 << 20,
        });
        assert_eq!(
            budget
                .read(&raw, &entries[0])
                .expect("the first entry is within the ceiling")
                .len(),
            4096
        );
        let message = refusal(
            budget
                .read(&raw, &entries[1])
                .expect_err("the archive's total passes the ceiling"),
        );
        assert!(
            message.contains("left of this archive's limit of 6000 bytes"),
            "{message}"
        );
        assert!(message.contains("decompresses to more than"), "{message}");

        // What is charged is the octets read and not the entry count: the same
        // two entries under a ceiling their total fits both read.
        let mut roomy = Budget::new(Bound {
            bytes: 8192,
            ratio: 1 << 20,
        });
        assert_eq!(
            roomy
                .read(&raw, &entries[0])
                .expect("the first reads")
                .len(),
            4096
        );
        assert_eq!(
            roomy
                .read(&raw, &entries[1])
                .expect("the second reads")
                .len(),
            4096
        );
    }

    /// The octets of [`sheet`]'s entry: one more than [`BLOCK`], so its
    /// output takes more than one block.
    const SHEET: usize = BLOCK + 1;

    /// A deflated entry of [`SHEET`] octets, its archive, its entry and its
    /// compressed length, for the tests of the two halves of the bound.
    fn sheet() -> (Vec<u8>, Entry, u64) {
        let raw = archive(&[Written::deflated("sheet.xml", &"A".repeat(SHEET))]);
        let entry = directory(&raw).expect("the archive reads").remove(0);
        let input = frame(&raw, &entry).expect("the entry has a frame").len() as u64;
        (raw, entry, input)
    }

    /// The octets `budget` streams out of `entry`, or its refusal.
    fn streamed(budget: &mut Budget, raw: &[u8], entry: &Entry) -> Result<usize, Fault> {
        let mut seen = 0;
        budget.stream(raw, entry, &mut |block| {
            seen += block.len();
            Ok(())
        })?;
        Ok(seen)
    }

    /// An entry streamed under the streamed ceiling stays under both halves of
    /// the bound, each on both sides of its boundary, and a refusal names
    /// `[limits] max_decompressed_streamed`.
    #[test]
    fn a_streamed_entry_stays_under_both_bounds_and_names_its_key() {
        let (raw, entry, input) = sheet();
        let size = SHEET as u64;
        let enough = size.div_ceil(input);
        let stream =
            |bytes, ratio| streamed(&mut Budget::streamed(Bound { bytes, ratio }), &raw, &entry);

        assert_eq!(stream(size, enough).expect("both halves fit"), SHEET);
        let message = refusal(stream(size - 1, enough).expect_err("one octet under the ceiling"));
        assert!(
            message.contains(&format!("the limit of {} bytes", size - 1)),
            "{message}"
        );
        assert!(
            message.contains("`[limits] max_decompressed_streamed`"),
            "{message}"
        );
        let message = refusal(stream(size, enough - 1).expect_err("one step under the ratio"));
        assert!(
            message.contains(&format!("{} times its {input} bytes", enough - 1)),
            "{message}"
        );

        // A held budget names the held key.
        let message = refusal(
            Budget::new(Bound {
                bytes: size - 1,
                ratio: enough,
            })
            .read(&raw, &entry)
            .expect_err("one octet under the held ceiling"),
        );
        assert!(message.contains("`[limits] max_decompressed`"), "{message}");
        // The held ceiling points to `stream`, and the streamed one and either
        // ratio never do, since `stream` would stop at the same place.
        assert!(message.contains("`Core\\Zip::stream`"), "{message}");
        for streamed_or_ratio in [
            refusal(stream(size - 1, enough).expect_err("streamed ceiling")),
            refusal(
                Budget::new(Bound {
                    bytes: size,
                    ratio: enough - 1,
                })
                .read(&raw, &entry)
                .expect_err("one step under the held ratio"),
            ),
        ] {
            assert!(
                !streamed_or_ratio.contains("Zip::stream"),
                "{streamed_or_ratio}"
            );
        }
    }

    /// A part held whole is refused by whichever half is smaller, each on both
    /// sides of its boundary.
    #[test]
    fn a_held_part_stays_under_both_bounds() {
        let (raw, entry, input) = sheet();
        let size = SHEET as u64;
        let enough = size.div_ceil(input);
        let read = |bytes, ratio| Budget::new(Bound { bytes, ratio }).read(&raw, &entry);

        assert_eq!(read(size, enough).expect("both halves fit").len(), SHEET);
        let message = refusal(read(size - 1, enough).expect_err("one octet under the ceiling"));
        assert!(
            message.contains(&format!("the limit of {} bytes", size - 1)),
            "{message}"
        );
        let message = refusal(read(size, enough - 1).expect_err("one step under the ratio"));
        assert!(
            message.contains(&format!("{} times its", enough - 1)),
            "{message}"
        );
    }

    /// A streamed entry spends what the archive has left, as a held one does,
    /// so the entry that passes the total is the one refused.
    #[test]
    fn a_streamed_entry_spends_what_the_archive_has_left() {
        let raw = archive(&[
            Written::deflated("sheet.xml", &"A".repeat(SHEET)),
            Written::plain("strings.xml", &"B".repeat(4096)),
        ]);
        let entries = directory(&raw).expect("the archive reads");
        let total = (SHEET + 4096) as u64;
        let mut budget = Budget::streamed(Bound {
            bytes: total,
            ratio: 1 << 20,
        });

        assert_eq!(
            streamed(&mut budget, &raw, &entries[0]).expect("a stream"),
            SHEET
        );
        assert_eq!(budget.left, 4096);
        assert_eq!(
            streamed(&mut budget, &raw, &entries[1]).expect("the second fits"),
            4096
        );
        assert_eq!(budget.left, 0);
        let message =
            refusal(streamed(&mut budget, &raw, &entries[1]).expect_err("nothing is left"));
        assert!(
            message.contains(&format!("left of this archive's limit of {total} bytes")),
            "{message}"
        );
    }

    /// Every refusal this module writes is a `ParseError`, so a caller never
    /// has to tell a hostile archive from a full disk by reading a message.
    ///
    /// A sweep with a count rather than four assertions: a refusal added to
    /// [`refuse_hostile`] and thrown as something else fails here without
    /// anyone remembering to add a line.
    #[test]
    fn a_refusal_is_a_diagnostic_and_never_a_failed_io_error() {
        let hostile: [&[Written<'_>]; 5] = [
            &[Written::plain("../escape", "x")],
            &[Written::plain("/etc/passwd", "x")],
            &[Written::symlink("link", "/etc/passwd")],
            &[Written::plain("same", "x"), Written::plain("same", "y")],
            &[Written {
                name: "",
                data: b"x".to_vec(),
                mode: 0o100_644,
                deflate: false,
            }],
        ];
        let mut refusals = 0;
        for written in hostile {
            // `refused` panics on anything that is not a caught `ParseError`,
            // so reaching the increment is the assertion.
            assert!(refused(written).starts_with("Core\\Zip"));
            refusals += 1;
        }
        assert_eq!(refusals, hostile.len());

        // And octets that are not an archive at all take the same route: a
        // `ParseError` saying so, rather than an `IOError` a caller would
        // retry.
        let message = refusal(directory(b"not an archive").expect_err("refused"));
        assert!(
            message.contains("not a well-formed zip archive"),
            "{message}"
        );
    }

    /// A path for this test's own directory, not created yet, and the guard
    /// that deletes the scratch directory it is in.
    pub(super) fn temp_root(what: &str) -> (nvs_repo::Scratch, PathBuf) {
        let dir = nvs_repo::scratch("zip");
        let at = dir.join(what);
        (dir, at)
    }

    /// A symlink at `link` pointing at the directory `target`, or `None` where
    /// the host will not make one.
    #[cfg(unix)]
    fn link_dir(target: &Path, link: &Path) -> Option<()> {
        std::os::unix::fs::symlink(target, link).ok()
    }

    /// See the `unix` twin. Windows needs `SeCreateSymbolicLinkPrivilege` or
    /// developer mode for this, and answers `None` without it.
    #[cfg(windows)]
    fn link_dir(target: &Path, link: &Path) -> Option<()> {
        std::os::windows::fs::symlink_dir(target, link).ok()
    }

    /// A context granting `fs.read` and `fs.write` under `root` and nothing
    /// else, with the roots canonicalized the way a real snapshot's are — a
    /// root still spelled the way this file typed it compares against the wrong
    /// thing.
    pub(super) fn granting(root: &Path) -> Ctx {
        let spelled = root.to_string_lossy().into_owned();
        let mut caps = nvs_config::tree::Capabilities {
            fs: Some(nvs_config::tree::CapFs {
                read: Some(nvs_config::tree::Setting::List(vec![spelled.clone()])),
                write: Some(nvs_config::tree::Setting::List(vec![spelled])),
            }),
            ..nvs_config::tree::Capabilities::default()
        };
        caps.canonicalize(&nvs_config::resolve::Disk);
        let mut ctx = Ctx::buffered();
        ctx.set_config(std::sync::Arc::new(nvs_config::Snapshot {
            config: nvs_config::tree::Config {
                capabilities: Some(caps),
                ..nvs_config::tree::Config::default()
            },
            ..nvs_config::Snapshot::default()
        }));
        ctx
    }

    /// The extraction's own half of
    /// `rule:security/path-scope-canonicalise-then-prefix`: a link that appears
    /// under the destination while the extraction is running is caught by the
    /// resolution of the level it sits at, and refused before anything is
    /// created inside it.
    ///
    /// **The grant is wider than the destination on purpose** — the whole
    /// temporary root, so the destination and the directory the link points at
    /// are both inside it. A grant narrowed to the destination refuses this at
    /// the door instead, which is the capability half of the same rule and is
    /// `crates/nvs-stdlib/tests/capability.rs`'s; what this asserts is the half
    /// that still has to hold once a program has been granted a tree.
    ///
    /// Creating a symlink on Windows needs a privilege the host may not have,
    /// and there is no fake to put in its place here: the door resolves through
    /// `nvs_config::resolve::Disk` and takes no resolver. So the case does the
    /// real thing where the platform allows it and says why it could not where
    /// it does not — the loop's WSL leg runs it either way.
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    #[expect(
        clippy::print_stderr,
        reason = "a host that will not make a symlink has to say so, or the half that did not \
                  run is a silent pass"
    )]
    fn extraction_cannot_escape_its_destination_when_a_symlink_appears_during_it() {
        let (_dir, root) = temp_root("escape");
        let dest = root.join("dest");
        let outside = root.join("outside");
        std::fs::create_dir_all(&dest).expect("the destination is this test's to create");
        std::fs::create_dir_all(&outside).expect("the sibling is this test's to create");
        if link_dir(&outside, &dest.join("notes")).is_none() {
            eprintln!(
                "extraction_cannot_escape_its_destination_when_a_symlink_appears_during_it: \
                 this host does not allow creating a symlink, so the link half did not run"
            );
            std::fs::remove_dir_all(&root).ok();
            return;
        }

        let ctx = granting(&root);
        let raw = archive(&[Written::plain("notes/one.txt", "first")]);
        let entries = directory(&raw).expect("the archive reads");
        let resolved = nvs_runtime::capability::canonicalize(&ctx, &dest, EXTRACT)
            .expect("the destination resolves");

        let refused = place(&ctx, &resolved, &entries[0])
            .expect_err("a level resolving outside the destination is refused");
        let message = match refused {
            Fault::Thrown(ThrownClass::Runtime, message) => message.to_string(),
            Fault::Thrown(class, message) => panic!(
                "an escape is a `RuntimeError` — the disk changed, not the archive — not \
                 {class:?}: {message}"
            ),
            _ => panic!("an escape is a throw a program can catch"),
        };
        assert!(
            message.contains("resolved outside the destination"),
            "{message}"
        );
        assert!(
            message.contains("Nothing of this entry was written to the disk"),
            "{message}"
        );

        // And it refused *before* creating anything: the link's target is as
        // empty as it was, which is the whole claim — a check after the
        // creation would have written the file and then complained.
        assert!(
            std::fs::read_dir(&outside)
                .expect("the sibling is still there")
                .next()
                .is_none(),
            "nothing is created outside the destination"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// Each level of an entry's folders costs a call to the disk, and an archive may nest 64 of
    /// them. So the deadline is read before each level, and not only once per batch of entries.
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn a_deep_entry_stops_at_an_expired_deadline_before_its_next_folder() {
        let (_dir, root) = temp_root("levels");
        std::fs::create_dir_all(&root).expect("the scratch root is this test's to create");
        let ctx = granting(&root);
        let raw = archive(&[Written::plain("a/b/c/", "")]);
        let entries = directory(&raw).expect("the archive reads");
        let resolved = nvs_runtime::capability::canonicalize(&ctx, &root, EXTRACT)
            .expect("the destination resolves");

        ctx.expire_deadline();
        let stopped = place(&ctx, &resolved, &entries[0]);
        assert!(matches!(stopped, Err(Fault::Fatal(_))), "{stopped:?}");
        assert!(!root.join("a").exists(), "no folder is created");
    }

    /// What `extract` returns for `raw` written under `destination` with the
    /// bound `(bytes, ratio)`, called the way a program calls it: the number of
    /// files written, or the message of what it threw.
    fn extract_into(
        ctx: &mut Ctx,
        raw: &[u8],
        destination: &Path,
        bytes: u64,
        ratio: u64,
    ) -> Result<u64, String> {
        let args = [
            OwnedValue::bytes(NvsStr::new(raw)),
            OwnedValue::text(&destination.to_string_lossy()),
            OwnedValue::uint(bytes),
            OwnedValue::uint(ratio),
        ];
        match nvs_runtime::call(
            nvs_core_zip_extract::HELPER,
            ctx,
            &args.each_ref().map(OwnedValue::get),
        ) {
            Ok(answer) => Ok(answer.as_uint().expect("`extract` returns a uint")),
            Err(_) => Err(ctx
                .take_pending()
                .expect("the refusal is a throw a program can catch")
                .into_owned()),
        }
    }

    /// The member writes every file under the destination and counts files
    /// rather than directories, and its one bound across the archive holds on
    /// both sides: the archive's whole size extracts, one octet less refuses
    /// the entry that crosses it and leaves the one before it written. A name
    /// already taken refuses rather than being replaced.
    // covers: Core\Zip::extract
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn the_member_extracts_under_one_bound_held_on_both_sides_across_the_archive() {
        let (_dir, root) = temp_root("extract");
        std::fs::create_dir_all(&root).expect("the scratch root is this test's to create");
        let mut ctx = granting(&root);
        let raw = archive(&[
            Written::plain("notes/", ""),
            Written::plain("notes/one.txt", "first"),
            Written::plain("notes/two.txt", "second"),
        ]);
        let big = u64::MAX;

        // Eleven octets is the whole archive: two files, and the directory
        // entry is created without being counted.
        let fits = root.join("fits");
        assert_eq!(extract_into(&mut ctx, &raw, &fits, 11, big), Ok(2));
        assert_eq!(
            std::fs::read(fits.join("notes").join("two.txt")).expect("the second file is written"),
            b"second"
        );

        // Ten is one short across the archive, though each entry fits it alone.
        let spent = root.join("spent");
        let message = extract_into(&mut ctx, &raw, &spent, 10, big)
            .expect_err("ten octets is one short of the archive");
        assert!(message.contains("\"notes/two.txt\""), "{message}");
        assert_eq!(
            std::fs::read(spent.join("notes").join("one.txt")).expect("the first file stays"),
            b"first"
        );
        assert!(
            message.contains("`[limits] max_decompressed_streamed`"),
            "{message}"
        );
        assert_eq!(listing(&spent.join("notes")), ["one.txt"]);

        // The same archive over `fits` again: the first name is taken, and the
        // part file the call wrote for it is removed.
        assert!(extract_into(&mut ctx, &raw, &fits, big, big).is_err());
        assert_eq!(
            std::fs::read(fits.join("notes").join("one.txt")).expect("the first file stays"),
            b"first"
        );
        assert_eq!(listing(&fits.join("notes")), ["one.txt", "two.txt"]);
        std::fs::remove_dir_all(&root).ok();
    }

    /// The names in the folder `at`, sorted.
    fn listing(at: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(at)
            .expect("the folder lists")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    }

    /// An entry `extract` stops part way leaves no file under its name and no
    /// part file: a bomb past the ratio, and an entry whose CRC-32 is wrong.
    /// The entry before it stays written.
    // covers: Core\Zip::extract
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn an_entry_extract_stops_leaves_no_file_and_no_part_file() {
        let (_dir, root) = temp_root("no-cut-off");
        std::fs::create_dir_all(&root).expect("the scratch root is this test's to create");
        let mut ctx = granting(&root);
        let big = u64::MAX;

        // More than one block of output, so the part file has octets in it
        // before the ratio stops the entry.
        let bomb = archive(&[
            Written::plain("first.txt", "first"),
            Written::deflated("bomb.txt", &"A".repeat(4 * BLOCK)),
        ]);
        let compressed = directory(&bomb).expect("the archive reads")[1].compressed as u64;
        let ratio = (2 * BLOCK as u64) / compressed;
        let into = root.join("bomb");
        let message =
            extract_into(&mut ctx, &bomb, &into, big, ratio).expect_err("the ratio stops the bomb");
        assert!(message.contains("\"bomb.txt\""), "{message}");
        assert!(message.contains("times its"), "{message}");
        assert_eq!(listing(&into), ["first.txt"]);

        let sound = archive(&[
            Written::plain("first.txt", "first"),
            Written::plain("second.txt", "payload"),
        ]);
        let at = sound
            .windows(7)
            .position(|window| window == b"payload")
            .expect("the stored entry's octets are in the archive");
        let mut corrupt = sound.clone();
        corrupt[at] = b'P';
        let into = root.join("crc");
        let message =
            extract_into(&mut ctx, &corrupt, &into, big, big).expect_err("the CRC-32 is wrong");
        assert!(message.contains("CRC-32"), "{message}");
        assert_eq!(listing(&into), ["first.txt"]);
        std::fs::remove_dir_all(&root).ok();
    }

    /// An open `Core\IO\File` over `path`, and the key its descriptor is filed
    /// under.
    pub(super) fn open_file(ctx: &mut Ctx, path: &Path) -> (u64, Value) {
        let file = std::fs::File::open(path).expect("the case opens its file");
        let key = ctx.hold_open_file(file);
        let handle = crate::io::file_handle(
            key,
            Value::text("archive.zip"),
            nvs_runtime::capability::Access::Read,
        );
        (key, handle)
    }

    /// Releases the one reference each of `values` was made with.
    fn release(values: &[Value]) {
        for value in values {
            #[expect(unsafe_code, reason = "the case owns each value's one reference")]
            drop(unsafe { OwnedValue::from_raw(*value) });
        }
    }

    /// An archive several reads long: a stored entry of four chunks between
    /// two small ones.
    fn long_archive() -> (Vec<u8>, String) {
        let big: String = "abcdefghijklmnopqrstuvwxyz"
            .chars()
            .cycle()
            .take(4 * READ_CHUNK)
            .collect();
        let raw = archive(&[
            Written::plain("first.txt", "first"),
            Written::plain("big.txt", &big),
            Written::deflated("last.txt", &big),
        ]);
        (raw, big)
    }

    /// `entries` lists an archive from a file, and the walk holds one window
    /// of it, not the whole file.
    #[test]
    fn zip_entries_reads_a_file_without_holding_it_whole() {
        let (raw, _) = long_archive();
        let (dir, _) = temp_root("entries-file");
        let path = dir.join("archive.zip");
        std::fs::write(&path, &raw).expect("the case writes");
        let mut ctx = Ctx::buffered();
        let (_, handle) = open_file(&mut ctx, &path);

        let args = [handle];
        let mut source = Archive::of(&mut ctx, &args, ENTRIES).expect("a file is a source");
        let entries = super::directory(&mut ctx, &mut source).expect("the archive reads");
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            ["first.txt", "big.txt", "last.txt"]
        );
        let Backing::Ranges {
            ranged: Ranged { window, .. },
            ..
        } = &source.backing
        else {
            panic!("a file is read by ranges");
        };
        assert!(
            raw.len() > 4 * READ_CHUNK,
            "the archive is several reads long"
        );
        assert!(
            window.len() <= READ_CHUNK,
            "the walk held {} bytes",
            window.len()
        );
        source.finish().expect("the position goes back");
        drop(source);

        let names = nvs_runtime::call(nvs_core_zip_entries::HELPER, &mut ctx, &args)
            .expect("the member lists a file");
        let listed: Vec<String> =
            crate::str::Elements::of(names.array_ptr().expect("`entries` returns an array"))
                .map(|name| name.as_text().expect("a name is a string").to_owned())
                .collect();
        assert_eq!(listed, ["first.txt", "big.txt", "last.txt"]);
        release(&[names, handle]);
    }

    /// `read` takes an entry from a file in pieces, gives what it gives for
    /// the same `bytes`, and puts the file's position back.
    #[test]
    fn zip_read_from_a_file_streams_the_entry_and_puts_the_position_back() {
        use std::io::{Seek as _, SeekFrom};

        let (raw, big) = long_archive();
        let (dir, _) = temp_root("read-file");
        let path = dir.join("archive.zip");
        std::fs::write(&path, &raw).expect("the case writes");
        let mut ctx = Ctx::buffered();
        let (key, handle) = open_file(&mut ctx, &path);
        ctx.open_file_mut(key)
            .expect("the case's file is open")
            .expect("nothing was read ahead")
            .seek(SeekFrom::Start(7))
            .expect("the case moves its position");

        for name in ["big.txt", "last.txt"] {
            let args = [
                handle,
                Value::text(name),
                Value::uint(u64::MAX),
                Value::uint(u64::MAX),
            ];
            let octets = nvs_runtime::call(nvs_core_zip_read::HELPER, &mut ctx, &args)
                .expect("the entry reads");
            assert_eq!(octets.as_bytes(), Some(big.as_bytes()), "{name}");
            release(&[octets, args[1]]);
        }
        let position = ctx
            .open_file_mut(key)
            .expect("the case's file is open")
            .expect("nothing was read ahead")
            .stream_position()
            .expect("the position reads");
        assert_eq!(position, 7, "the read puts the position back");
        release(&[handle]);
    }

    /// `extract` from a file keeps the bound across the archive and the ratio
    /// per entry, as it does for `bytes`.
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn zip_extract_from_a_file_keeps_both_bounds() {
        let (_dir, root) = temp_root("extract-file");
        std::fs::create_dir_all(&root).expect("the scratch root is this test's to create");
        let raw = archive(&[
            Written::plain("one.txt", "first"),
            Written::deflated("zeros.txt", &"0".repeat(100_000)),
        ]);
        let path = root.join("archive.zip");
        std::fs::write(&path, &raw).expect("the case writes");
        let mut ctx = granting(&root);
        let (_, handle) = open_file(&mut ctx, &path);
        let extract = |ctx: &mut Ctx, to: &Path, bytes: u64, ratio: u64| {
            let args = [
                handle,
                Value::text(&to.to_string_lossy()),
                Value::uint(bytes),
                Value::uint(ratio),
            ];
            let answer = match nvs_runtime::call(nvs_core_zip_extract::HELPER, ctx, &args) {
                Ok(count) => Ok(count.as_uint().expect("`extract` returns a uint")),
                Err(_) => Err(ctx
                    .take_pending()
                    .expect("the refusal is a throw")
                    .into_owned()),
            };
            release(&[args[1]]);
            answer
        };

        let fits = root.join("fits");
        assert_eq!(extract(&mut ctx, &fits, u64::MAX, u64::MAX), Ok(2));
        assert_eq!(
            std::fs::read(fits.join("zeros.txt")).expect("the second file is written"),
            "0".repeat(100_000).as_bytes()
        );

        let message = extract(&mut ctx, &root.join("spent"), 100_004, u64::MAX)
            .expect_err("one byte short across the archive");
        assert!(message.contains("\"zeros.txt\""), "{message}");
        assert!(
            message.contains("bytes left of this archive's limit"),
            "{message}"
        );

        let message = extract(&mut ctx, &root.join("steep"), u64::MAX, 2)
            .expect_err("the ratio stops the deflated entry");
        assert!(message.contains("2 times its"), "{message}");
        release(&[handle]);
    }

    /// A file cut after its directory was read is a `ParseError` naming the
    /// entry, never a slice panic.
    #[test]
    fn a_zip_file_truncated_after_its_directory_is_a_parse_error() {
        let (raw, _) = long_archive();
        let (dir, _) = temp_root("truncated-file");
        let path = dir.join("archive.zip");
        std::fs::write(&path, &raw).expect("the case writes");
        let mut ctx = Ctx::buffered();
        let (_, handle) = open_file(&mut ctx, &path);

        let args = [handle];
        let mut source = Archive::of(&mut ctx, &args, READ).expect("a file is a source");
        let entries = super::directory(&mut ctx, &mut source).expect("the archive reads");
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_len(2 * READ_CHUNK as u64))
            .expect("the case cuts its file");

        let fault = Budget::new(ROOMY)
            .read_from(&mut ctx, &mut source, &entries[1])
            .expect_err("the entry runs past the cut");
        let message = refusal(fault);
        assert!(message.contains("\"big.txt\""), "{message}");
        assert!(
            message.contains("may have changed while it was read"),
            "{message}"
        );
        drop(source);
        release(&[handle]);
    }

    /// `rule:http-server/time-is-bounded-inside-a-helper`: each walk over an
    /// archive polls the request's deadline. Under an expired deadline,
    /// `entries` over more records than one batch, `read` of a large entry and
    /// `extract` of many entries are the deadline's FATAL. A stream whose
    /// deadline passes part-way stops within one poll of output.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "inflates 4 MiB and walks hundreds of records, which Miri runs for minutes"
    )]
    fn every_zip_walk_stops_at_an_expired_deadline() {
        let names: Vec<String> = (0..nvs_runtime::DEADLINE_POLL_BATCH * 2)
            .map(|at| format!("e{at}.txt"))
            .collect();
        let many = archive(
            &names
                .iter()
                .map(|name| Written::plain(name, ""))
                .collect::<Vec<_>>(),
        );
        let large = archive(&[Written::deflated("large.txt", &"A".repeat(4 << 20))]);

        let listed = Value::bytes(NvsStr::new(&many));
        let mut ctx = Ctx::buffered();
        ctx.expire_deadline();
        assert_eq!(
            nvs_runtime::call(nvs_core_zip_entries::HELPER, &mut ctx, &[listed]).map(|_| ()),
            Err(nvs_runtime::FATAL),
            "entries"
        );

        let read = [
            Value::bytes(NvsStr::new(&large)),
            Value::text("large.txt"),
            Value::uint(u64::MAX),
            Value::uint(u64::MAX),
        ];
        let mut ctx = Ctx::buffered();
        ctx.expire_deadline();
        assert_eq!(
            nvs_runtime::call(nvs_core_zip_read::HELPER, &mut ctx, &read).map(|_| ()),
            Err(nvs_runtime::FATAL),
            "read"
        );

        let (dir, _) = temp_root("deadline");
        let extracted = [
            Value::bytes(NvsStr::new(&many)),
            Value::text(dir.join("out").to_str().expect("the case's path is UTF-8")),
            Value::uint(u64::MAX),
            Value::uint(u64::MAX),
        ];
        let mut ctx = Ctx::buffered();
        ctx.expire_deadline();
        assert_eq!(
            nvs_runtime::call(nvs_core_zip_extract::HELPER, &mut ctx, &extracted).map(|_| ()),
            Err(nvs_runtime::FATAL),
            "extract"
        );

        // The deadline passes after the first block of output. The input is a
        // few KiB, so the stop is the poll each block of output starts with.
        let entry = directory(&large).expect("the archive reads").remove(0);
        let mut ctx = Ctx::buffered();
        let word = ctx.deadline_word();
        let mut seen = 0_usize;
        let stopped = Budget::new(ROOMY).stream_from(
            &mut ctx,
            &mut Archive::slice(&large, READ),
            &entry,
            &mut |block| {
                seen += block.len();
                word.store(1, std::sync::atomic::Ordering::Relaxed);
                Ok(())
            },
        );
        assert!(
            matches!(stopped, Err(Fault::Fatal(_))),
            "a stream stops at the deadline: {stopped:?}"
        );
        assert!(
            seen <= BLOCK,
            "the stream stopped after one block of output, after {seen} octets"
        );
        assert!(seen < 4 << 20, "the stream did not run to its end");

        release(&[listed]);
        release(&read);
        release(&extracted);
    }

    /// The walk `stream` returns for the entry `name` of `source` under the
    /// bound `(bytes, ratio)`, called the way a program calls it, or the
    /// message of what the call threw. `source` stays the caller's.
    fn streaming(
        ctx: &mut Ctx,
        source: Value,
        name: &str,
        bytes: u64,
        ratio: u64,
    ) -> Result<OwnedValue, String> {
        let rest = [
            OwnedValue::text(name),
            OwnedValue::uint(bytes),
            OwnedValue::uint(ratio),
        ];
        let args = [source, rest[0].get(), rest[1].get(), rest[2].get()];
        match nvs_runtime::call(nvs_core_zip_stream::HELPER, ctx, &args) {
            Ok(walk) => Ok(owned(walk)),
            Err(_) => Err(ctx
                .take_pending()
                .expect("the refusal is a throw a program can catch")
                .into_owned()),
        }
    }

    /// The key a walk's state is filed under, `0` once it has ended.
    fn walk_key(walk: &OwnedValue) -> u64 {
        let receiver = walk.get().obj_ptr().expect("`stream` returns an object");
        crate::instance::slot(receiver, CHUNKS_READER_AT)
            .as_uint()
            .expect("the first slot is a key")
    }

    /// Every chunk a walk gives, in order, and the message of the step that
    /// threw, or `None` where the walk reached its end.
    fn drained(ctx: &mut Ctx, walk: &OwnedValue) -> (Vec<Vec<u8>>, Option<String>) {
        let receiver = walk.get().obj_ptr().expect("`stream` returns an object");
        let mut chunks = Vec::new();
        loop {
            match chunks_step(ctx, walk.get()) {
                Ok(more) if more.as_bool() == Some(true) => chunks.push(
                    crate::instance::slot(receiver, CHUNKS_CHUNK_AT)
                        .as_bytes()
                        .expect("a step gives `bytes`")
                        .to_vec(),
                ),
                Ok(_) => return (chunks, None),
                Err(fault) => return (chunks, Some(refusal(fault))),
            }
        }
    }

    /// `stream` gives an entry as chunks of at most one block, from `bytes`
    /// and from a file, and decompresses nothing before the first step. The
    /// end of the walk drops its state and clears its slots.
    // covers: Core\Zip::stream
    #[test]
    fn stream_gives_an_entry_in_blocks_and_frees_its_state_at_the_end() {
        let (raw, big) = long_archive();
        let mut ctx = Ctx::buffered();
        let source = OwnedValue::bytes(NvsStr::new(&raw));
        for name in ["big.txt", "last.txt"] {
            let walk = streaming(&mut ctx, source.get(), name, u64::MAX, u64::MAX)
                .expect("a sound entry streams");
            let key = walk_key(&walk);
            assert_ne!(key, 0, "the walk files its decode");
            let (chunks, threw) = drained(&mut ctx, &walk);
            assert_eq!(threw, None, "{name}");
            assert!(
                chunks.len() >= 4,
                "{name} comes in blocks: {}",
                chunks.len()
            );
            assert!(chunks.iter().all(|chunk| chunk.len() <= BLOCK), "{name}");
            assert_eq!(chunks.concat(), big.as_bytes(), "{name}");
            assert_eq!(walk_key(&walk), 0, "the end clears the key");
            let receiver = walk.get().obj_ptr().expect("an object");
            assert!(
                crate::instance::slot(receiver, CHUNKS_ARCHIVE_AT).tag()
                    == Some(nvs_runtime::Tag::Null),
                "the end frees the archive"
            );
            assert!(
                ctx.take_open_reader(key).is_none(),
                "the end drops the state"
            );
        }

        let (dir, _) = temp_root("stream-file");
        let path = dir.join("archive.zip");
        std::fs::write(&path, &raw).expect("the case writes");
        let (_, handle) = open_file(&mut ctx, &path);
        let walk = streaming(&mut ctx, handle, "last.txt", u64::MAX, u64::MAX)
            .expect("an entry streams from a file");
        let (chunks, threw) = drained(&mut ctx, &walk);
        assert_eq!(threw, None);
        assert_eq!(
            chunks.concat(),
            big.as_bytes(),
            "a file streams the same octets"
        );
        drop(walk);
        release(&[handle]);

        let missing = streaming(&mut ctx, source.get(), "big", u64::MAX, u64::MAX)
            .expect_err("a name is compared whole");
        assert!(
            missing.contains("Core\\Zip::stream(): the archive has no entry named"),
            "{missing}"
        );
    }

    /// A bomb stops at the ratio inside the walk, and an entry past the
    /// streamed ceiling stops at the ceiling. Both throw from a step, after no
    /// more than the bound's octets, and name `max_decompressed_streamed`.
    #[test]
    fn a_streamed_walk_stops_at_the_ratio_and_at_the_streamed_ceiling() {
        let (raw, _, input) = sheet();
        let mut ctx = Ctx::buffered();
        let source = OwnedValue::bytes(NvsStr::new(&raw));
        let size = SHEET as u64;

        let ratio = size.div_ceil(input) - 1;
        let walk = streaming(&mut ctx, source.get(), "sheet.xml", u64::MAX, ratio)
            .expect("the call decompresses nothing");
        let (chunks, threw) = drained(&mut ctx, &walk);
        let threw = threw.expect("the ratio stops the walk");
        assert!(
            threw.contains(&format!("{ratio} times its {input} bytes")),
            "{threw}"
        );
        assert!(threw.contains("max_decompressed_streamed"), "{threw}");
        assert!(chunks.concat().len() as u64 <= input * ratio);
        assert_eq!(walk_key(&walk), 0, "a failed step ends the walk");

        let walk = streaming(&mut ctx, source.get(), "sheet.xml", size - 1, u64::MAX)
            .expect("the call decompresses nothing");
        let (chunks, threw) = drained(&mut ctx, &walk);
        let threw = threw.expect("the ceiling stops the walk");
        assert!(
            threw.contains(&format!("the limit of {} bytes", size - 1)),
            "{threw}"
        );
        assert!(threw.contains("max_decompressed_streamed"), "{threw}");
        assert!(chunks.concat().len() < SHEET);

        let walk = streaming(&mut ctx, source.get(), "sheet.xml", size, u64::MAX)
            .expect("the call decompresses nothing");
        let (chunks, threw) = drained(&mut ctx, &walk);
        assert_eq!(threw, None, "the ceiling's own value streams");
        assert_eq!(chunks.concat().len(), SHEET);
    }

    /// A wrong CRC-32 throws from the step that reaches the entry's end,
    /// before that step gives its block, and after every block before it.
    #[test]
    fn a_wrong_crc_throws_from_the_last_read_of_a_walk() {
        let data = "B".repeat(3 * BLOCK + 100);
        let sound = archive(&[Written::plain("data.bin", &data)]);
        let at = sound
            .windows(5)
            .position(|window| window == b"BBBBB")
            .expect("the stored entry's octets are in the archive");
        let mut corrupt = sound.clone();
        corrupt[at] = b'b';

        let mut ctx = Ctx::buffered();
        let source = OwnedValue::bytes(NvsStr::new(&corrupt));
        let walk = streaming(&mut ctx, source.get(), "data.bin", u64::MAX, u64::MAX)
            .expect("the directory is intact");
        let (chunks, threw) = drained(&mut ctx, &walk);
        let threw = threw.expect("the CRC-32 does not match");
        assert!(threw.contains("CRC-32"), "{threw}");
        assert!(threw.contains("data.bin"), "{threw}");
        assert_eq!(chunks.len(), 3, "every block before the last is given");
        assert_eq!(walk_key(&walk), 0, "the throw ends the walk");

        let source = OwnedValue::bytes(NvsStr::new(&sound));
        let walk = streaming(&mut ctx, source.get(), "data.bin", u64::MAX, u64::MAX)
            .expect("the archive reads");
        let (chunks, threw) = drained(&mut ctx, &walk);
        assert_eq!(threw, None, "the same entry sound streams whole");
        assert_eq!(chunks.concat(), data.as_bytes());
    }

    /// A walk dropped before its last chunk frees its state through the
    /// class's `free` hook, and what a live walk holds is one block, one chunk
    /// and the decoder, the same for an entry four times the size.
    #[test]
    #[cfg_attr(miri, ignore = "inflates several MiB, which Miri runs for minutes")]
    fn a_live_walk_holds_one_block_and_the_decoder_whatever_the_entry_size() {
        let mut held = Vec::new();
        for size in [1 << 20, 4 << 20] {
            let raw = archive(&[Written::deflated("big.txt", &"A".repeat(size))]);
            let source = OwnedValue::bytes(NvsStr::new(&raw));
            let mut ctx = Ctx::buffered();
            let before = nvs_runtime::budget::thread_live_bytes();
            let walk = streaming(&mut ctx, source.get(), "big.txt", u64::MAX, u64::MAX)
                .expect("a sound entry streams");
            assert_eq!(
                chunks_step(&mut ctx, walk.get())
                    .ok()
                    .and_then(|more| more.as_bool()),
                Some(true),
                "the first step gives a chunk"
            );
            held.push(nvs_runtime::budget::thread_live_bytes() - before);

            let key = walk_key(&walk);
            free_chunks(&mut ctx, walk.get());
            assert!(
                ctx.take_open_reader(key).is_none(),
                "the hook drops the state"
            );
        }
        assert!(
            held[0].abs_diff(held[1]) < 1024,
            "the walk holds the same whatever the entry's size: {held:?}"
        );
        // The figure in `CHUNKS`' doc comment is 179,351 bytes on a 64-bit host.
        assert!(held[1] < 192 << 10, "the walk holds {held:?} bytes");
    }
}
