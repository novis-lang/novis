//! `Core\Zip` — the archive class: what an archive is allowed to
//! contain, decided when it is *read* and not when a program gets around to
//! writing it somewhere.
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
//! octets one piece at a time through [`Window`]. A range that comes back
//! short is a `ParseError` naming the entry, so a file cut or changed while it
//! is read is refused and never a slice panic.
//!
//! **What this spends** (`rule:programs/memory-priority`): `read` holds one
//! entry's output, bounded by `[limits] max_decompressed` and attributable to
//! the request that asked for it. `extract` holds no entry: it decodes into one
//! [`BLOCK`] of 64 KiB and writes it to the entry's part file, so what it holds
//! is that block and the inflater's state whatever an entry's size. Its output
//! lands on the disk, and `[limits] max_decompressed_streamed` bounds the
//! whole call's total, a number the operator chose. A source that is not
//! `bytes` adds one directory window and one compressed piece, each about
//! [`READ_CHUNK`] bytes. The central directory
//! is walked into a `Vec` of entries whose size is the archive's own entry
//! count, and then a set of the names borrowed from those entries — one pointer
//! and length per entry, dropped when the check ends — which is what keeps the
//! repeated-name refusal one lookup per entry rather than a scan of every entry
//! before it. Nothing holds the
//! decompressed archive. Zip64 adds no allocation to that — the wide values land in the
//! fields the narrow ones would have, and what a zip64 archive costs over a
//! narrow one is a bounded walk of one record's extra area per entry — and the
//! CRC is a rolling checksum over octets already held.

use std::borrow::Cow;
use std::collections::HashSet;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use nvs_runtime::{Ctx, Fault, NvsArray, NvsStr, OwnedValue, ThrownClass, Value};

use crate::byte_source::{ByteSource, READ_CHUNK};
use crate::compress::{Bound, DEFAULT_MAX_BYTES, DEFAULT_MAX_RATIO, DEFAULT_MAX_STREAMED_BYTES};
use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreTy, ErrorDoc, MethodDoc, ParamDoc, Qual, TextOrigin,
};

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
    short: "Reads zip archives. `entries` lists the names in an archive, `read` returns one file \
            from it, and `extract` writes its files into a folder. Every archive is checked \
            before any name or file is returned. An archive with an unsafe name, such as \
            `../config.php`, throws a `ParseError`.",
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
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Zip::entries`'s reference card — `rule:core-api/reference-card`.
const ENTRIES_DOC: MethodDoc = MethodDoc {
    short: "Returns the names of the entries in an archive, in the order its central directory \
            lists them. The whole archive is checked first. If one entry uses `..`, an absolute \
            path or a symlink, it throws an error and lists nothing.",
    params: &[ParamDoc {
        name: "archive",
        desc: "The archive. It can be `bytes`, an open `Core\\IO\\File`, an uploaded \
               `Core\\Request\\Part` or a `Core\\Request\\BodyStream`. Only its central directory \
               is read. So the time to list an archive depends on the number of entries, not on \
               the size of the archive. A file is read in small pieces and is never held whole.",
        shape: &[],
    }],
    ret: "One `tainted string` per entry. A name is always tainted, whatever the type of the \
          archive was. The name was written by whoever built the archive. An archive written \
          directly in a test is no safer than a downloaded one.",
    errors: &[ErrorDoc {
        error: "ParseError",
        desc: "`$archive` is not a valid zip archive, or one of its entries is unsafe. An entry is \
               unsafe when it has an absolute path or a `..` part, or is a symlink. It is also \
               unsafe when it is nested in more than 64 folders, or repeats a name. A bad archive \
               never throws an `IOError`. That error is for a failing disk.",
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
            desc: "The largest output this call may produce, in bytes. It can be lower than \
                   `[limits] max_decompressed`, but not higher. `0` means zero bytes, not \
                   unlimited.",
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
          limit throws an error. The bytes are `tainted`, like the names, because somebody else \
          wrote the archive.",
    errors: &[ErrorDoc {
        error: "ParseError",
        desc: "Every case where `entries` throws. It is also thrown when no entry has that name, \
               or the entry uses a compression method this class cannot read. Other causes are a \
               broken compressed stream, a wrong CRC-32, or output above either limit.",
    }],
};

/// `Core\Zip::extract`'s reference card — `rule:core-api/reference-card`.
const EXTRACT_DOC: MethodDoc = MethodDoc {
    short: "Writes the entries of an archive under `$destination` and returns how many files it \
            wrote. The whole archive is checked before any byte is written. Each directory is \
            created and then checked to be inside `$destination`, before anything is written \
            into it. Each entry is written in blocks of 64 KiB, so an entry may be larger than \
            the memory limit. It is first written to a file whose name ends in `.part`. That \
            file gets the entry's name only when the whole entry is written and correct.",
    params: &[
        ParamDoc {
            name: "archive",
            desc: "The archive, as `bytes` or any source `entries` takes. It is checked the same \
                   way as in `entries`. An unsafe entry anywhere in the archive makes this call \
                   throw before it writes anything.",
            shape: &[],
        },
        ParamDoc {
            name: "destination",
            desc: "The directory to write the files to. It is created if it does not exist. The \
                   call needs `fs.write` and also `fs.read` for it, because Novis reads the \
                   directories above a name to find where it points.",
            shape: &[],
        },
        ParamDoc {
            name: "maxBytes",
            desc: "The largest output this call may produce **for the whole archive**, in bytes. \
                   It is not a limit per entry. Many small entries can add up to an attack too. \
                   The default is 1 GiB. It can be lower than `[limits] max_decompressed_streamed`, \
                   but not higher.",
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
            desc: "Every case where `entries` throws. It is also thrown for a wrong CRC-32, or for \
                   output above either limit, per entry or for the whole archive. No file is left \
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
                   exist, because `extract` never overwrites a file. Or the disk failed. The safety \
                   checks of this class throw a `ParseError` or a `RuntimeError` instead. The files \
                   of the entries written before the failure stay.",
        },
    ],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::address_of`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_zip_entries" => (nvs_core_zip_entries as *const ()).cast(),
        "nvs_core_zip_read" => (nvs_core_zip_read as *const ()).cast(),
        "nvs_core_zip_extract" => (nvs_core_zip_extract as *const ()).cast(),
        _ => return None,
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
    /// Any other source, and the window the directory walk reads through.
    Ranges {
        /// The value [`ByteSource::from_arg`] gave, with its own reference.
        /// It is the first field, so it is released before the source drops.
        holder: OwnedValue,
        /// The source.
        source: ByteSource,
        /// The bytes of the last window read.
        window: Vec<u8>,
        /// Where [`Backing::Ranges::window`] begins in the archive.
        window_at: u64,
    },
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
                source,
                window: Vec::new(),
                window_at: 0,
            },
            member,
        })
    }

    /// The archive's length in bytes.
    fn size(&mut self, ctx: &mut Ctx) -> Result<u64, Fault> {
        match &mut self.backing {
            Backing::Slice(raw) => Ok(raw.len() as u64),
            Backing::Ranges { source, holder, .. } => source.size(ctx, holder.get()),
        }
    }

    /// At most `len` bytes from `offset`, fewer where the archive ends first.
    fn range(&mut self, ctx: &mut Ctx, offset: u64, len: u64) -> Result<Cow<'a, [u8]>, Fault> {
        match &mut self.backing {
            Backing::Slice(raw) => Ok(Cow::Borrowed(clip(raw, offset, len))),
            Backing::Ranges { source, holder, .. } => {
                Ok(Cow::Owned(source.range(ctx, holder.get(), offset, len)?))
            }
        }
    }

    /// At most `len` bytes from `offset`, read through a window that a walk
    /// moves forward. A window that does not cover the bytes is read again
    /// from `offset`, at least [`READ_CHUNK`] bytes of it.
    fn view(&mut self, ctx: &mut Ctx, offset: u64, len: usize) -> Result<&[u8], Fault> {
        match &mut self.backing {
            Backing::Slice(raw) => Ok(clip(raw, offset, len as u64)),
            Backing::Ranges {
                source,
                holder,
                window,
                window_at,
            } => {
                let held = offset >= *window_at
                    && offset.saturating_add(len as u64) <= *window_at + window.len() as u64;
                if !held {
                    // The old window is freed first, so two are never held.
                    *window = Vec::new();
                    *window =
                        source.range(ctx, holder.get(), offset, len.max(READ_CHUNK) as u64)?;
                    *window_at = offset;
                }
                Ok(clip(window, offset - *window_at, len as u64))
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
            Backing::Ranges { source, .. } => source.finish(),
        }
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

/// Every entry the archive's central directory names, each already judged.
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

    let mut out: Vec<Entry> = Vec::with_capacity(count.min(4096));
    let member = archive.member;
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
    let mut seen: HashSet<&str> = HashSet::with_capacity(out.len());
    if let Some(twice) = out.iter().find(|entry| !seen.insert(&entry.name)) {
        return Err(refuses_entry(
            "the archive names it twice, and which of the two a reader answers is what the attack \
             turns on",
            &twice.name,
        ));
    }
    Ok(out)
}

/// The four things an entry is refused for on its own, applied to every entry
/// before any of them is visible. The fifth, a name the archive gives twice,
/// is [`directory`]'s, once every name is read.
///
/// The order is the order the refusals are cheapest in and carries no other
/// meaning: an entry that is two of these at once is refused for whichever is
/// tested first, and it is refused either way.
fn refuse_hostile(name: &str, external: u32) -> Result<(), Fault> {
    if name.is_empty() {
        return Err(malformed("an entry has no name at all"));
    }
    // `Core\Path`'s grammar rather than a second one written here: a leading
    // separator, a drive and a UNC server are each absolute on every platform
    // in both directions, which is what makes this refusal the same on the
    // Windows leg and the WSL one.
    let parts = crate::path::parse(name);
    if parts.absolute || !matches!(parts.root, crate::path::Root::Unnamed) {
        return Err(refuses_path("it names an absolute path", name));
    }
    if parts.components.contains(&"..") {
        return Err(refuses_path(
            "it traverses out of the archive with a `..` component",
            name,
        ));
    }
    // Judged here rather than in `extract`, which is the only member it costs,
    // for the reason every refusal is: a name is judged in one place, and an
    // archive the reader accepts is one every member can act on.
    let folders = parts
        .components
        .len()
        .saturating_sub(usize::from(!name.ends_with('/')));
    if folders > MAX_FOLDERS {
        // The name can be 65535 octets, so the message carries its start.
        let shown = name
            .char_indices()
            .nth(60)
            .map_or(name, |(at, _)| &name[..at]);
        return Err(refuses_entry(
            &format!(
                "it nests {folders} folders and an archive may nest at most {MAX_FOLDERS}, because \
                 extracting a folder costs a walk of every folder above it"
            ),
            &if shown.len() < name.len() {
                format!("{shown}…")
            } else {
                shown.to_owned()
            },
        ));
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
    /// The block [`pump`] decompresses into, empty until the first entry.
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
    pub(crate) fn read_from(
        &mut self,
        ctx: &mut Ctx,
        archive: &mut Archive<'_>,
        entry: &Entry,
    ) -> Result<Vec<u8>, Fault> {
        let mut out = Vec::new();
        self.stream_from(ctx, archive, entry, &mut |block: &[u8]| {
            out.extend_from_slice(block);
            Ok(())
        })?;
        Ok(out)
    }

    /// One entry's octets, handed to `sink` a block at a time: decompressed by
    /// [`inflate`] under both halves of the bound, its ceiling what the archive
    /// has left, and charged against it. Returns the octets the entry
    /// decompressed to.
    ///
    /// The CRC-32 is compared after the last block, so `sink` has seen every
    /// octet by the time a corrupt entry is refused. A caller that writes the
    /// octets somewhere a reader could see them writes them under a name it
    /// renames only once this returns, as `extract` does.
    pub(crate) fn stream_from(
        &mut self,
        ctx: &mut Ctx,
        archive: &mut Archive<'_>,
        entry: &Entry,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), Fault>,
    ) -> Result<u64, Fault> {
        let from = frame(ctx, archive, entry)?;
        let ceiling = Bound {
            bytes: self.left,
            ..self.bound
        }
        .output_ceiling(entry.compressed);
        let mut input = Window::new(ctx, archive, entry, from);
        let Some(size) = inflate(&mut input, entry, ceiling, &mut self.block, sink)? else {
            return Err(over_bound(&entry.name, entry.compressed, self, ceiling));
        };
        self.left = self.left.saturating_sub(size);
        Ok(size)
    }
}

/// One entry's compressed octets as an [`std::io::Read`], taken from the
/// archive in ranges of at most [`READ_CHUNK`] bytes.
///
/// A range that comes back empty before the entry's end is an archive shorter
/// than its directory says, such as a file cut while it is read. The window
/// keeps that fault, and [`inflate`] gives it in place of the decoder's error,
/// so the program gets a `ParseError` naming the entry.
struct Window<'w, 'a> {
    /// The context every range is read under.
    ctx: &'w mut Ctx,
    /// The archive the entry is in.
    archive: &'w mut Archive<'a>,
    /// The entry's name, for the fault.
    name: &'w str,
    /// Where the next range begins.
    at: u64,
    /// How many compressed octets are still to come.
    left: u64,
    /// The fault a range ended with, which wins over the decoder's error.
    fault: Option<Fault>,
}

impl<'w, 'a> Window<'w, 'a> {
    /// The window over `entry`'s octets, which begin at `from`.
    fn new(ctx: &'w mut Ctx, archive: &'w mut Archive<'a>, entry: &'w Entry, from: u64) -> Self {
        Self {
            ctx,
            archive,
            name: &entry.name,
            at: from,
            left: entry.compressed as u64,
            fault: None,
        }
    }
}

impl std::io::Read for Window<'_, '_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.left == 0 || buf.is_empty() {
            return Ok(0);
        }
        // One poll per range of compressed input, which is at most
        // [`READ_CHUNK`] bytes. Cost: one relaxed load per range. A deflate
        // stream can be read for a long time with no output, so [`pump`]'s
        // count of output does not cover this.
        if let Err(fault) = nvs_runtime::poll_deadline(self.ctx, self.archive.member) {
            self.fault = Some(fault);
            return Err(std::io::Error::other("the request's deadline passed"));
        }
        let want = (buf.len() as u64).min(self.left).min(READ_CHUNK as u64);
        let piece = match self.archive.range(self.ctx, self.at, want) {
            Ok(piece) if !piece.is_empty() => piece,
            Ok(_) => {
                self.fault = Some(short(self.name));
                return Err(std::io::Error::other("the archive ended before the entry"));
            }
            Err(fault) => {
                self.fault = Some(fault);
                return Err(std::io::Error::other("the archive's source failed"));
            }
        };
        buf[..piece.len()].copy_from_slice(&piece);
        self.at += piece.len() as u64;
        self.left -= piece.len() as u64;
        Ok(piece.len())
    }
}

/// Decompresses `entry`'s `frame` a block at a time into `sink`, and returns
/// the octets it came to, or `None` once they pass `ceiling`.
///
/// The bound is applied **while** the output grows rather than to the size
/// the entry's own header claims, which is the difference between refusing a
/// bomb and surviving one: a hostile entry costs one block past the ceiling
/// and never the gigabyte it declared.
///
/// What came out is then checked against the CRC-32 the archive recorded for
/// it, and a mismatch refuses rather than answers. That check is here because
/// this is the one route: `read` answers what it returns and `extract` writes
/// it, so a corrupt entry has no spelling that reaches either.
fn inflate(
    input: &mut Window<'_, '_>,
    entry: &Entry,
    ceiling: u64,
    block: &mut Vec<u8>,
    sink: &mut dyn FnMut(&[u8]) -> Result<(), Fault>,
) -> Result<Option<u64>, Fault> {
    let pumped = pump(input, entry, ceiling, block, sink);
    // A range that failed or came back short wins over what the decoder made
    // of it: the archive's source is the cause, not the deflate stream.
    if let Some(fault) = input.fault.take() {
        return Err(fault);
    }
    let Some((size, sum)) = pumped? else {
        return Ok(None);
    };
    if sum != entry.crc {
        return Err(refuses_entry(
            &format!(
                "its octets do not match the CRC-32 the archive recorded for them ({sum:#010x} \
                 against {:#010x}), so what is in the archive is not what was put there",
                entry.crc
            ),
            &entry.name,
        ));
    }
    Ok(Some(size))
}

/// How many octets of an entry's output count as one step of [`pump`]'s
/// deadline poll.
///
/// `rule:http-server/time-is-bounded-inside-a-helper`: the decoder is
/// `flate2`'s, and it holds the [`Window`] and its context while it runs. So
/// [`pump`] counts its output on a [`nvs_runtime::DeadlineBatch`], one step per
/// 4 KiB, and the batch reads the deadline once every
/// [`nvs_runtime::DEADLINE_POLL_BATCH`] steps: once per MiB of output. Inflating
/// and summing a MiB takes about a millisecond. Cost: one decrement per 4 KiB.
const PIECE: usize = 4096;

/// How many octets of an entry's output [`pump`] reads in one call.
const BLOCK: usize = 64 * 1024;

/// Counts `octets` of output on `deadline`, one step per [`PIECE`], and
/// returns whether the deadline has passed.
fn spent(deadline: &mut nvs_runtime::DeadlineBatch, octets: usize) -> bool {
    let mut stopped = false;
    for _ in 0..octets.div_ceil(PIECE) {
        stopped = deadline.stopped();
    }
    stopped
}

/// [`inflate`]'s loop: the octets the entry came to and their CRC-32, or
/// `None` once they pass `ceiling`. It decompresses into `block`, which it
/// grows to [`BLOCK`] the first time.
///
/// # Errors
///
/// The deadline's `FATAL`, naming the archive's member, once [`spent`] finds
/// the deadline passed. The octets already given to `sink` are part of an
/// entry that is never finished.
fn pump(
    input: &mut Window<'_, '_>,
    entry: &Entry,
    ceiling: u64,
    block: &mut Vec<u8>,
    sink: &mut dyn FnMut(&[u8]) -> Result<(), Fault>,
) -> Result<Option<(u64, u32)>, Fault> {
    let mut deadline = nvs_runtime::DeadlineBatch::new(input.ctx);
    let mut decoder: Box<dyn std::io::Read + '_> = match entry.method {
        STORED => Box::new(&mut *input),
        DEFLATE => Box::new(flate2::read::DeflateDecoder::new(&mut *input)),
        other => {
            return Err(refuses_entry(
                &format!(
                    "it is compressed by method {other}, and this class reads stored and deflate"
                ),
                &entry.name,
            ));
        }
    };
    if block.len() < BLOCK {
        block.resize(BLOCK, 0);
    }
    let mut size = 0_u64;
    let mut sum = crc32fast::Hasher::new();
    loop {
        let read = decoder
            .read(block)
            .map_err(|_| malformed_entry(&entry.name))?;
        if read == 0 {
            break;
        }
        size += read as u64;
        if size > ceiling {
            return Ok(None);
        }
        if spent(&mut deadline, read) {
            break;
        }
        sum.update(&block[..read]);
        sink(&block[..read])?;
    }
    drop(decoder);
    deadline.finish(input.ctx, input.archive.member)?;
    Ok(Some((size, sum.finalize())))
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
fn place(ctx: &Ctx, root: &Path, entry: &Entry) -> Result<Option<PathBuf>, Fault> {
    let is_dir = entry.name.ends_with('/');
    let components = crate::path::parse(&entry.name).components;
    let mut at = root.to_path_buf();
    for (index, part) in components.iter().enumerate() {
        if index + 1 == components.len() && !is_dir {
            return Ok(Some(at.join(part)));
        }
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
fn over_bound(name: &str, input: usize, budget: &Budget, ceiling: u64) -> Fault {
    let half = if ceiling < budget.left {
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
    Fault::thrown_as(
        ThrownClass::Parse,
        format!(
            "Core\\Zip: the entry \"{name}\" decompresses to more than {half}, so it is not \
             read. Lower `$maxBytes` or `$maxRatio` to read less. Neither can be raised past \
             `[limits] {key}` and `[limits] max_decompression_ratio`."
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
        let wanted = String::from_utf8_lossy(name).into_owned();
        let Some(entry) = entries.iter().find(|entry| entry.name == wanted) else {
            return Err(Fault::thrown_as(
                ThrownClass::Parse,
                format!(
                    "Core\\Zip::read(): the archive has no entry named \"{wanted}\". \
                     `Core\\Zip::entries()` is the list, and a name is compared whole rather than \
                     resolved as a path."
                ),
            ));
        };
        let octets = Budget::new(bound).read_from(ctx, &mut archive, entry)?;
        archive.finish()?;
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

        let named = PathBuf::from(String::from_utf8_lossy(destination).into_owned());
        nvs_runtime::capability::create_dir(ctx, &named, EXTRACT)?;
        let root = nvs_runtime::capability::canonicalize(ctx, &named, EXTRACT)?;

        // The entries are placed through `bounded_loop`, so the walk polls the
        // request's deadline once every 256 entries. An archive of many empty
        // entries creates one directory or file for each.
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
        // unreachable: `place` joins a non-empty last component to the folder.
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
    fn temp_root(what: &str) -> (nvs_repo::Scratch, PathBuf) {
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
    fn granting(root: &Path) -> Ctx {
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
    fn open_file(ctx: &mut Ctx, path: &Path) -> (u64, Value) {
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
        let Backing::Ranges { window, .. } = &source.backing else {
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
        // few KiB, so the stop is the count of output in `pump`.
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
            seen <= (PIECE * nvs_runtime::DEADLINE_POLL_BATCH) + (64 << 10),
            "the stream stopped within one poll of output, after {seen} octets"
        );
        assert!(seen < 4 << 20, "the stream did not run to its end");

        release(&[listed]);
        release(&read);
        release(&extracted);
    }
}
