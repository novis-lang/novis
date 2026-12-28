//! `Core\Zip::createForFile`, `Core\Zip::createForDownload` and
//! `Core\Zip\Writer`: an archive written as a stream
//! (`rule:core-classes/zip-is-written-as-a-stream`).
//!
//! **A download target writes to this request's response stream.**
//! `createForDownload` sets `Content-Disposition`, opens the stream as
//! `Core\Response::startStream` opens one, with `$mustEnd` set to the name,
//! and `finish` ends it. A writer that stops before `finish` leaves the stream
//! open, so the request's end cuts the download off and logs its name. Ending
//! it would send a short archive as a complete one.
//!
//! **The writer frames through `nvs_zip_frame`, the one writer of zip records
//! in the tree.** The spreadsheet component frames its xlsx and ods files
//! there too. What this module adds is the program's side: the target, the
//! name check, the level check and the request's state.
//!
//! **A name is judged by the reader's own predicate.** [`super::judge_name`] is
//! the function `Core\Zip::entries` refuses an archive with, so every archive
//! this writer finishes is one the reader opens. The writer adds three checks
//! the reader cannot make about one name: a name already added, a `\` in a
//! name, and a name ending in `/`. Each throws before a byte of the entry is
//! written, and the writer stays usable.
//!
//! **Every entry is written as it is read.** A `bytes` value at level 0 is
//! stored (method 0), with its size and CRC-32 in its local header, which
//! an EPUB's `mimetype` needs. Its bytes go to the target with no copy in the
//! framing. Every other entry is deflated a chunk at a time
//! and closed with a data descriptor, so the writer never seeks back. The
//! output is written to the target after each chunk. A source whose size is
//! known before it is read, `bytes` or a file that can seek, passes that size
//! to the framing, so an entry past 4 GiB is written with zip64.
//!
//! **A file target writes to `<path>.<16 hex>.part`** beside the path, created
//! exclusively, and `finish` renames it to the path, replacing what was there.
//! A failed `add` or `finish`, and a writer the program drops before `finish`,
//! delete the part file, so the path never holds an archive cut short. A
//! failure stops the writer: its later calls throw a `LogicError`.
//!
//! **What it spends** (`rule:programs/memory-priority`), per open writer and
//! filed on the request that made it: one deflate compressor, reused for every
//! entry, which with the rest of an empty writer measures about 312 KiB (see
//! [`WRITER`]); one output buffer of
//! about one compressed chunk; and per entry its name twice, once in the set of
//! names added and once in its central directory row of about 60 bytes. Both
//! are freed at `finish`, which builds the directory's bytes once. Each is
//! asked of the memory limit first. Nothing grows with the size of an entry's
//! data.

use std::collections::HashSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use nvs_runtime::capability::File;
use nvs_runtime::{Ctx, Fault, ObjHeader, OwnedValue, ThrownClass, Value};
use nvs_zip_frame::{Archive as Frame, Limits, Options, Time};

use super::{BadName, MAX_FOLDERS, SOURCE, judge_name, shown_name};
use crate::byte_source::{ByteSource, READ_CHUNK};
use crate::compress::Codec;
use crate::registry::{ClassDoc, CoreClass, CoreMethod, CoreTy, ErrorDoc, MethodDoc, ParamDoc};
use crate::registry::{Const, Qual, TextOrigin};

// ============================================================================
// Registration
// ============================================================================

/// `Core\Zip\Writer`'s fully-qualified name.
pub(crate) const WRITER_NAME: &str = r"Core\Zip\Writer";

/// `Core\Zip::createForFile`'s member name, as its door and its errors spell it.
pub(super) const CREATE_FOR_FILE: &str = r"Core\Zip::createForFile";

/// `Core\Zip::createForDownload`'s member name, as its errors spell it.
const CREATE_FOR_DOWNLOAD: &str = r"Core\Zip::createForDownload";

/// The media type a download is sent with.
const ZIP_MEDIA_TYPE: &str = "application/zip";

/// `$writer->add`'s member name.
const ADD: &str = r"Core\Zip\Writer::add";

/// `$writer->finish`'s member name.
const FINISH: &str = r"Core\Zip\Writer::finish";

/// [`WRITER`]'s first slot: the key its [`Writing`] is filed under, and `0`
/// once the writer is finished or stopped.
const KEY_AT: usize = 0;
/// [`WRITER`]'s second slot: `true` once `finish` wrote the archive, so a
/// later call says the archive is finished and not that it failed.
const FINISHED_AT: usize = 1;

/// The level a writer uses when `createForFile` names none: deflate's own
/// default, as `gzip` uses it.
const DEFAULT_LEVEL: u64 = nvs_zip_frame::DEFAULT_LEVEL as u64;

/// The `$content` of an entry: every source
/// `rule:core-api/a-member-takes-the-source-the-program-holds` names, read
/// once, forward.
const CONTENT: CoreTy = CoreTy::Union(&[
    SOURCE,
    CoreTy::Alias(
        r"Core\Bytes::Chunks",
        &CoreTy::Iterated(&CoreTy::TaintedBytes),
    ),
]);

/// `Core\Zip::createForFile`'s registry row, which [`super::CLASS`] lists.
pub(super) const CREATE_FOR_FILE_ROW: CoreMethod = CoreMethod {
    name: "createForFile",
    names: &["path", "level"],
    params: &[CoreTy::Path(Qual::Sink), CoreTy::Uint],
    defaults: &[Const::Uint(DEFAULT_LEVEL)],
    return_ty: CoreTy::Instance(WRITER_NAME),
    text: TextOrigin::Unmarked,
    symbol: "nvs_core_zip_create_for_file",
    doc: Some(&CREATE_FOR_FILE_DOC),
};

/// `Core\Zip::createForFile`'s reference card — `rule:core-api/reference-card`.
const CREATE_FOR_FILE_DOC: MethodDoc = MethodDoc {
    short: "Starts a zip archive that is written to the file `$path`. Add each file with `add`, \
            and call `finish` at the end. The archive is written to a temporary file in the same \
            folder, and `finish` renames it to `$path`.",
    params: &[
        ParamDoc {
            name: "path",
            desc: "The file to write. If it exists, `finish` replaces it. The program needs \
                   permission to write in the folder of the file, which is the capability \
                   `fs.write`. Until `finish`, the archive is in a temporary file in that \
                   folder. Its name is `$path` with a random part and `.part` at the end.",
            shape: &[],
        },
        ParamDoc {
            name: "level",
            desc: "The compression level of every file, from `0` to `9`. `1` is the fastest, `9` \
                   gives the smallest archive, and `0` does not compress. These are the levels of \
                   `gzip`. `add` can set another level for one file.",
            shape: &[],
        },
    ],
    ret: "The writer. Nothing is in the archive until you call `add`.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "`fs.write` is not granted for the path, or the level is not from `0` to `9`.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The temporary file cannot be created. For example, the folder does not exist.",
        },
    ],
};

/// `Core\Zip::createForDownload`'s registry row, which [`super::CLASS`] lists.
pub(super) const CREATE_FOR_DOWNLOAD_ROW: CoreMethod = CoreMethod {
    name: "createForDownload",
    names: &["name", "level"],
    params: &[CoreTy::Text(Qual::Neutral), CoreTy::Uint],
    defaults: &[Const::Uint(DEFAULT_LEVEL)],
    return_ty: CoreTy::Instance(WRITER_NAME),
    text: TextOrigin::Unmarked,
    symbol: "nvs_core_zip_create_for_download",
    doc: Some(&CREATE_FOR_DOWNLOAD_DOC),
};

/// `Core\Zip::createForDownload`'s reference card — `rule:core-api/reference-card`.
const CREATE_FOR_DOWNLOAD_DOC: MethodDoc = MethodDoc {
    short: "Starts a zip archive that is sent to the browser as a download. The headers are sent \
            at once, and each file is sent while `add` compresses it. Call `finish` at the end. If \
            the program stops before `finish`, the download is cut off and the error log names it.",
    params: &[
        ParamDoc {
            name: "name",
            desc: "The file name the browser saves the download as, such as `photos.zip`. It is \
                   sent in the `Content-Disposition` header, and any character is allowed.",
            shape: &[],
        },
        ParamDoc {
            name: "level",
            desc: "The compression level of every file, from `0` to `9`. `1` is the fastest, `9` \
                   gives the smallest archive, and `0` does not compress. These are the levels of \
                   `gzip`. `add` can set another level for one file.",
            shape: &[],
        },
    ],
    ret: "The writer. The response has the type `application/zip`, and its body is empty until \
          you call `add`.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The level is not from `0` to `9`.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "This request already sends its response body in parts. For example, it \
                   called `createForDownload` or `Core\\Response::startStream` before.",
        },
    ],
};

/// `Core\Zip\Writer`'s class card — `rule:core-api/reference-card`.
const WRITER_CARD: ClassDoc = ClassDoc {
    short: "A zip archive that your program writes one file at a time. `Core\\Zip::createForFile` \
            and `Core\\Zip::createForDownload` return it. Each file is compressed and written while it is read, so the archive can \
            be larger than the memory limit.",
};

/// What `Core\Zip::createForFile` and `::createForDownload` return: one
/// archive being written.
///
/// Its state is native, a [`Writing`], filed on the request with
/// [`Ctx::hold_open_reader`], and the first slot has its key. The `free` hook
/// deletes the part file of a writer the program drops before `finish`.
///
/// **What it spends,** per open writer: the deflate compressor and the rest of
/// an empty writer, measured at 319,995 bytes on a 64-bit Windows host (the
/// test `an_open_writer_holds_the_compressor_and_nothing_per_byte` holds it
/// under 352 KiB); one output buffer, about one compressed chunk of at most
/// 64 KiB; and per entry its name twice and a directory row of about 60 bytes,
/// until `finish`. An entry of 1 MiB and one of 4 MiB each left about 6 KiB
/// more held, the same for both.
// rank: 1132
pub(crate) const WRITER: CoreClass = CoreClass {
    properties: &[],
    name: WRITER_NAME,
    doc: Some(&WRITER_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "add",
            names: &["name", "content", "level"],
            params: &[
                CoreTy::Text(Qual::Neutral),
                CONTENT,
                CoreTy::Nullable(&CoreTy::Uint),
            ],
            defaults: &[Const::Null],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_zip_writer_add",
            doc: Some(&ADD_DOC),
        },
        CoreMethod {
            name: "finish",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_zip_writer_finish",
            doc: Some(&FINISH_DOC),
        },
    ],
    slots: &["writer", "finished"],
    constants: &[],
};

/// `$writer->add`'s reference card — `rule:core-api/reference-card`.
const ADD_DOC: MethodDoc = MethodDoc {
    short: "Adds one file to the archive. The content is read once, from start to end. Each part \
            is compressed and written right after it is read. The name `images/logo.png` puts \
            the file in the folder `images`. There is no separate entry for a folder.",
    params: &[
        ParamDoc {
            name: "name",
            desc: "The name of the file in the archive. Use `/` between folders. The name is \
                   checked before anything is written. It must not be empty or start with `/` or \
                   a drive such as `C:`. It must not contain `..`, `\\` or more than 64 folders. \
                   It must not contain a `.` folder, `//` or a control character. It must not end \
                   with `/` or repeat a name that is already in the archive. You can pass a name \
                   that comes from a user, because these checks apply to it too.",
            shape: &[],
        },
        ParamDoc {
            name: "content",
            desc: "The content of the file. It can be `bytes`, an open `Core\\IO\\File`, an \
                   uploaded `Core\\Request\\Part`, the `Core\\Request\\BodyStream`, or any loop \
                   over `bytes` values, such as an array or a generator.",
            shape: &[],
        },
        ParamDoc {
            name: "level",
            desc: "The compression level of this file, from `0` to `9`. `null` uses the level of \
                   the writer. Use `0` for a file that is already compressed, such as a JPEG. \
                   With `0`, a `bytes` value is stored unchanged. The file `mimetype` in an EPUB \
                   book must be stored this way.",
            shape: &[],
        },
    ],
    ret: "Nothing.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The name is not allowed, or the level is not from `0` to `9`. Nothing was \
                   written, and you can still add other files. It is also thrown when an array \
                   or a generator gives more than 4 GB. For a file that large, pass an open \
                   `Core\\IO\\File`. The archive needs the size of such a file before its \
                   content.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "`finish` was already called, or an earlier call failed.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "Writing the archive failed. The temporary file is deleted, and the writer \
                   throws a `LogicError` for every later call. A download is cut off when the \
                   request ends.",
        },
    ],
};

/// `$writer->finish`'s reference card — `rule:core-api/reference-card`.
const FINISH_DOC: MethodDoc = MethodDoc {
    short: "Writes the list of files at the end of the archive. Call it once, after the last \
            `add`. For `createForFile`, it then renames the temporary file to the `$path` you \
            passed. For `createForDownload`, it ends the download.",
    params: &[],
    ret: "The size of the archive in bytes.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "`finish` was already called, or an earlier call failed.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "Writing or renaming the file failed. The temporary file is deleted, and the \
                   file at the path is not changed.",
        },
    ],
};

/// The address of one of this module's symbols, or `None`.
pub(super) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_zip_create_for_file" => nvs_core_zip_create_for_file::ENTRY,
        "nvs_core_zip_create_for_download" => nvs_core_zip_create_for_download::ENTRY,
        "nvs_core_zip_writer_add" => nvs_core_zip_writer_add::ENTRY,
        "nvs_core_zip_writer_finish" => nvs_core_zip_writer_finish::ENTRY,
        _ => return None,
    }))
}

// ============================================================================
// The state
// ============================================================================

/// Where the archive's bytes go.
#[derive(Debug)]
enum Target {
    /// A part file beside the path, renamed to it by `finish`.
    File {
        /// The open part file, `None` once it is closed.
        file: Option<File>,
        /// The part file's path.
        part: PathBuf,
        /// The path the program named.
        path: PathBuf,
    },
    /// This request's response body stream, ended by `finish`. A writer
    /// stopped before `finish` leaves it open, so the request's end cuts it
    /// off and logs the download's name.
    Download,
}

/// One open `Core\Zip\Writer`, filed on the request under [`WRITER`]'s key.
#[derive(Debug)]
struct Writing {
    /// The archive's framing and its compressor.
    frame: Frame,
    /// Where the framing's bytes go.
    target: Target,
    /// The level an `add` without one uses.
    level: u8,
    /// Every name added so far, for the repeated-name check.
    names: HashSet<String>,
}

impl nvs_runtime::HeldReader for Writing {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn has_descriptor(&self) -> bool {
        matches!(self.target, Target::File { .. })
    }
}

impl Target {
    /// Writes `bytes`. A download gets them in pieces of [`READ_CHUNK`], because the connection
    /// takes a copy of each piece and refuses one over its message bound.
    fn write(&mut self, ctx: &mut Ctx, bytes: &[u8], member: &str) -> Result<(), Fault> {
        match self {
            Self::File { file, path, .. } => {
                let Some(file) = file.as_mut() else {
                    return Err(Fault::fatal(format!("{member}: the part file is closed")));
                };
                file.write_all(bytes)
                    .map_err(|err| nvs_runtime::capability::io_failure(member, path, &err))
            }
            Self::Download => {
                for piece in bytes.chunks(READ_CHUNK) {
                    crate::response::write_stream(ctx, piece)?;
                    nvs_runtime::poll_deadline(ctx, member)?;
                }
                Ok(())
            }
        }
    }
}

impl Writing {
    /// Writes the bytes the framing produced to the target.
    fn flush(&mut self, ctx: &mut Ctx, member: &str) -> Result<(), Fault> {
        let target = &mut self.target;
        self.frame.flush_to(|out| target.write(ctx, out, member))
    }

    /// The most bytes that one more entry named `name` allocates for its names and the tables
    /// they are in.
    fn entry_cost(&self, name: &str) -> usize {
        // Beside its name, a local header has 59 bytes at most, and a descriptor 24.
        const HEADER: usize = 128;
        let entries = self.names.len();
        let set =
            nvs_runtime::budget::table_growth(entries, self.names.capacity(), size_of::<String>());
        // A vector doubles at each power of two.
        let rows = if entries == 0 || entries.is_power_of_two() {
            entries.max(4).saturating_mul(2 * Frame::ROW_BYTES)
        } else {
            0
        };
        // One copy in the set and one in the row.
        name.len()
            .saturating_mul(2)
            .saturating_add(self.frame.growth(name.len().saturating_add(HEADER)))
            .saturating_add(set)
            .saturating_add(rows)
    }

    /// Writes the entry `name` from `content` at `level`.
    fn add(&mut self, ctx: &mut Ctx, name: &str, content: Value, level: u8) -> Result<(), Fault> {
        nvs_runtime::affordable(Some(self.entry_cost(name)), ADD)?;
        self.names.insert(name.to_owned());
        if level == 0
            && let Some(data) = content.as_bytes().or_else(|| content.as_str_bytes())
        {
            self.frame
                .stored_head(name, data)
                .map_err(|err| frame_error(&err, name, ADD))?;
            self.flush(ctx, ADD)?;
            self.target.write(ctx, data, ADD)?;
            self.frame.passed(data.len());
            return Ok(());
        }
        let (mut source, holder) = ByteSource::from_arg(ctx, content, ADD)?;
        #[expect(
            unsafe_code,
            reason = "`from_arg` gave this call a reference of its own, and nothing keeps it past \
                      the read"
        )]
        let holder = unsafe { OwnedValue::from_raw(holder) };
        let written = (|| {
            // Only a source that can be read again has its size without being
            // held whole: `bytes`, and a file that can seek.
            let size = if source.can_restart() {
                Some(source.size(ctx, holder.get())?)
            } else {
                None
            };
            self.frame
                .begin(name, level, size)
                .map_err(|err| frame_error(&err, name, ADD))?;
            while let Some(chunk) = source.next_chunk(ctx, holder.get())? {
                // A chunk of the program's own may be a whole document. In pieces, the
                // compressed bytes never pile up in the framing's buffer.
                for piece in chunk.bytes().chunks(READ_CHUNK) {
                    self.frame
                        .write(piece)
                        .map_err(|err| frame_error(&err, name, ADD))?;
                    self.flush(ctx, ADD)?;
                    nvs_runtime::poll_deadline(ctx, ADD)?;
                }
            }
            self.frame
                .end()
                .map_err(|err| frame_error(&err, name, ADD))?;
            self.flush(ctx, ADD)
        })();
        let finished = source.finish();
        drop(source);
        drop(holder);
        written?;
        finished
    }

    /// Writes the directory and the end record, closes the target, and
    /// returns the archive's size.
    fn finish(&mut self, ctx: &mut Ctx) -> Result<u64, Fault> {
        let directory = self.frame.growth(self.frame.directory_bytes());
        nvs_runtime::affordable(Some(directory), FINISH)?;
        self.frame
            .close()
            .map_err(|err| frame_error(&err, "", FINISH))?;
        self.flush(ctx, FINISH)?;
        let size = self.frame.size();
        match &mut self.target {
            Target::File { file, part, path } => {
                // Closed before the rename, which Windows refuses on an open file.
                drop(file.take());
                nvs_runtime::capability::rename(ctx, part, path, FINISH)?;
                // The part file has the path's name now, so nothing is left to delete.
                part.clear();
            }
            Target::Download => ctx.end_body_stream(),
        }
        Ok(size)
    }

    /// Closes the target and deletes the part file. A part file that cannot
    /// be deleted is left, and it never has the path's name.
    fn discard(&mut self, ctx: &mut Ctx, member: &str) {
        match &mut self.target {
            Target::File { file, part, .. } => {
                drop(file.take());
                if !part.as_os_str().is_empty() {
                    let _ = nvs_runtime::capability::remove_file(ctx, part, member);
                    part.clear();
                }
            }
            // The stream stays open, so the request's end cuts it off and
            // logs it. Ending it here would send a short archive as complete.
            Target::Download => {}
        }
    }
}

/// A framing error as the program reads it.
fn frame_error(error: &nvs_zip_frame::Error, name: &str, member: &str) -> Fault {
    match error {
        nvs_zip_frame::Error::EntryTooLarge => Fault::thrown(format!(
            "{member}: the file \"{}\" is larger than 4 GB, and its size was not known before \
             it was read. Pass it as a `Core\\IO\\File`. The size of a file is known, so the \
             archive can store it.",
            shown_name(name)
        )),
        other => Fault::thrown(format!("{member}: {other}.")),
    }
}

/// `asked` as a deflate level, checked against deflate's range in
/// `rule:core-classes/a-compression-level-is-the-codec-s-own-number`.
fn level_of(asked: u64, member: &str) -> Result<u8, Fault> {
    let (low, high) = Codec::Deflate.levels();
    match u8::try_from(asked) {
        Ok(level) if (u64::from(low)..=u64::from(high)).contains(&asked) => Ok(level),
        _ => Err(Fault::thrown(format!(
            "{member}: a zip level is from {low} to {high}, and {asked} is not."
        ))),
    }
}

/// `name` checked as an entry name, before the writer's state is touched:
/// valid UTF-8, the reader's [`judge_name`], and the writer's own checks
/// that need no state: no `\` and no trailing `/`. A repeated name needs the
/// state, so `add` checks it.
fn entry_name(name: &[u8]) -> Result<&str, Fault> {
    let Ok(name) = std::str::from_utf8(name) else {
        return Err(Fault::thrown(format!(
            "{ADD}: a name in a zip archive must be UTF-8, and \"{}\" is not.",
            String::from_utf8_lossy(name)
        )));
    };
    let refused = |why: &str| {
        Fault::thrown(format!(
            "{ADD}: the name \"{}\" is not allowed, because {why}.",
            shown_name(name)
        ))
    };
    if name.len() > usize::from(u16::MAX) {
        return Err(refused("a name in a zip archive has at most 65,535 bytes"));
    }
    match judge_name(name) {
        Ok(()) => {}
        Err(BadName::Empty) => {
            return Err(Fault::thrown(format!(
                "{ADD}: a name in a zip archive must not be empty."
            )));
        }
        Err(BadName::Absolute) => {
            return Err(refused(
                "it is an absolute path. Start the name with a folder or a file name",
            ));
        }
        Err(BadName::Traverses) => return Err(refused("it contains a `..` part")),
        Err(BadName::TooDeep(folders)) => {
            return Err(refused(&format!(
                "it has {folders} folders, and a name may have at most {MAX_FOLDERS}"
            )));
        }
        Err(BadName::SecondName) => {
            return Err(refused(
                "it contains an empty or a `.` folder. Write the folders without them",
            ));
        }
        Err(BadName::Control) => return Err(refused("it contains a control character")),
    }
    if name.contains('\\') {
        return Err(refused("it contains `\\`. Use `/` between folders"));
    }
    if name.ends_with('/') {
        return Err(refused(
            "it ends with `/`. A folder is created by the name of a file in it",
        ));
    }

    Ok(name)
}

/// The key in `receiver`'s first slot, or the `LogicError` for a writer that
/// is finished or stopped.
fn open_key(receiver: *mut ObjHeader, member: &str) -> Result<u64, Fault> {
    let key = crate::instance::slot(receiver, KEY_AT)
        .as_uint()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{member} expected a `uint` in its `{}` slot",
                WRITER.slots[KEY_AT]
            ))
        })?;
    if key != 0 {
        return Ok(key);
    }
    let finished = crate::instance::slot(receiver, FINISHED_AT).as_bool() == Some(true);
    Err(Fault::thrown_as(
        ThrownClass::Logic,
        if finished {
            format!(
                "{member}: the archive is already finished. Create a new writer for another archive."
            )
        } else {
            format!(
                "{member}: an earlier error stopped this archive, and nothing more is written \
                 to it. Create a new writer."
            )
        },
    ))
}

/// The writer's state, taken out of the request for one call.
///
/// # Errors
///
/// A `LogicError` when another call of this writer has the state, which is
/// an `add` whose content is a generator that calls the writer again.
fn take_writing(
    ctx: &mut Ctx,
    key: u64,
    member: &str,
) -> Result<Box<dyn nvs_runtime::HeldReader>, Fault> {
    let Some(mut filed) = ctx.take_open_reader(key) else {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{member}: the writer is busy. The content of an `add` called this writer \
                 before that `add` ended."
            ),
        ));
    };
    if filed.as_any_mut().downcast_mut::<Writing>().is_none() {
        return Err(Fault::fatal(format!(
            "{WRITER_NAME} found another reader under key {key}"
        )));
    }
    Ok(filed)
}

/// The [`Writing`] inside a box [`take_writing`] checked.
fn writing(filed: &mut Box<dyn nvs_runtime::HeldReader>) -> &mut Writing {
    filed
        .as_any_mut()
        .downcast_mut::<Writing>()
        .unwrap_or_else(|| unreachable!("`take_writing` checked the type"))
}

/// Files the state again after a call, and keeps the slot's key current.
fn file_again(
    ctx: &mut Ctx,
    receiver: *mut ObjHeader,
    key: u64,
    filed: Box<dyn nvs_runtime::HeldReader>,
) {
    let again = ctx.hold_open_reader(filed);
    if again != key {
        crate::instance::set_slot(receiver, KEY_AT, Value::uint(again));
    }
}

/// The `free` hook of [`WRITER`]: deletes the part file of a writer the
/// program dropped before `finish`.
pub(crate) fn free_writer(ctx: &mut Ctx, object: Value) {
    let Some(receiver) = object.obj_ptr() else {
        return;
    };
    if let Some(key) = crate::instance::slot(receiver, KEY_AT).as_uint()
        && key != 0
        && let Some(mut filed) = ctx.take_open_reader(key)
        && let Some(writing) = filed.as_any_mut().downcast_mut::<Writing>()
    {
        writing.discard(ctx, WRITER_NAME);
    }
}

/// `createForFile`'s body, with the framing's `limits`. The member passes
/// [`Limits::ZIP`], and a test passes smaller ones to reach zip64.
fn create_for_file(ctx: &mut Ctx, args: &[Value], limits: Limits) -> Result<Value, Fault> {
    // unreachable from source: the parameter is `CoreTy::Path`, so anything
    // that is not a `string` is `E0401` at the call site.
    let Some(path) = args[0].as_str_bytes() else {
        return Err(Fault::fatal(format!(
            "{CREATE_FOR_FILE} expected a `string` path, got tag {}",
            args[0].tag_byte()
        )));
    };
    // unreachable from source: the parameter is `CoreTy::Uint`.
    let asked = args[1].as_uint().ok_or_else(|| {
        Fault::fatal(format!(
            "{CREATE_FOR_FILE} expected a `uint` level, got tag {}",
            args[1].tag_byte()
        ))
    })?;
    let level = level_of(asked, CREATE_FOR_FILE)?;
    // A `string` is UTF-8, so this copies nothing. The name of the part file is made of copies of
    // the path, so its length is judged before the door sees that name.
    let path = String::from_utf8_lossy(path);
    if let Some(message) = nvs_runtime::capability::relative(Path::new(&*path), CREATE_FOR_FILE) {
        return Err(Fault::thrown(message));
    }
    let path = PathBuf::from(path.into_owned());
    let Some(file_name) = path.file_name() else {
        return Err(Fault::thrown(format!(
            "{CREATE_FOR_FILE}: the path \"{}\" does not end with a file name.",
            path.display()
        )));
    };
    let tag = crate::random::draw(ctx, |rng| rand::Rng::next_u64(rng));
    let mut part_name = file_name.to_os_string();
    part_name.push(format!(".{tag:016x}.part"));
    let part = path.with_file_name(part_name);
    let file = nvs_runtime::capability::create(ctx, &part, false, CREATE_FOR_FILE)?;
    let now = crate::time::wall_clock(ctx).map_or(0, |at| at.as_second());
    let writing = Writing {
        frame: Frame::new(Options {
            time: Time::from_unix(now),
            zip64: true,
            unix_mode: true,
            limits,
        }),
        target: Target::File {
            file: Some(file),
            part,
            path,
        },
        level,
        names: HashSet::new(),
    };
    let key = ctx.hold_open_reader(Box::new(writing));
    Ok(crate::instance::build(
        &WRITER,
        [Value::uint(key), Value::bool(false)],
    ))
}

/// `createForDownload`'s body: sets `Content-Disposition`, opens the
/// response stream with `$mustEnd` set to the name, and files the writer.
fn create_for_download(ctx: &mut Ctx, args: &[Value]) -> Result<Value, Fault> {
    crate::response::head_open(ctx, CREATE_FOR_DOWNLOAD)?;
    // unreachable from source: the parameter is `CoreTy::Text`.
    let Some(name) = args[0].as_text() else {
        return Err(Fault::fatal(format!(
            "{CREATE_FOR_DOWNLOAD} expected a `string` name, got tag {}",
            args[0].tag_byte()
        )));
    };
    // unreachable from source: the parameter is `CoreTy::Uint`.
    let asked = args[1].as_uint().ok_or_else(|| {
        Fault::fatal(format!(
            "{CREATE_FOR_DOWNLOAD} expected a `uint` level, got tag {}",
            args[1].tag_byte()
        ))
    })?;
    let level = level_of(asked, CREATE_FOR_DOWNLOAD)?;
    // Two copies: this one, and the one the stream keeps as its `$mustEnd`.
    nvs_runtime::affordable(Some(name.len().saturating_mul(2)), CREATE_FOR_DOWNLOAD)?;
    let name = name.to_owned();
    // The header goes with the head, so it is declared before the stream opens.
    let disposition = crate::response::content_disposition(&name)?;
    ctx.declare_header("Content-Disposition", &disposition);
    drop(disposition);
    crate::response::open_stream(
        ctx,
        CREATE_FOR_DOWNLOAD,
        ZIP_MEDIA_TYPE,
        None,
        None,
        Some(name.into()),
    )?;
    let now = crate::time::wall_clock(ctx).map_or(0, |at| at.as_second());
    let writing = Writing {
        frame: Frame::new(Options {
            time: Time::from_unix(now),
            zip64: true,
            unix_mode: true,
            limits: Limits::ZIP,
        }),
        target: Target::Download,
        level,
        names: HashSet::new(),
    };
    let key = ctx.hold_open_reader(Box::new(writing));
    Ok(crate::instance::build(
        &WRITER,
        [Value::uint(key), Value::bool(false)],
    ))
}

/// `add`'s body.
fn add(ctx: &mut Ctx, args: &[Value]) -> Result<Value, Fault> {
    let receiver = crate::instance::receiver(args[0], &WRITER, "add")?;
    let key = open_key(receiver, ADD)?;
    // unreachable from source: the parameter is `CoreTy::Text`.
    let Some(name) = args[1].as_str_bytes() else {
        return Err(Fault::fatal(format!(
            "{ADD} expected a `string` name, got tag {}",
            args[1].tag_byte()
        )));
    };
    let name = entry_name(name)?;
    let asked = if args[3].tag() == Some(nvs_runtime::Tag::Null) {
        None
    } else {
        // unreachable from source: the parameter is `?uint`.
        Some(args[3].as_uint().ok_or_else(|| {
            Fault::fatal(format!(
                "{ADD} expected a `?uint` level, got tag {}",
                args[3].tag_byte()
            ))
        })?)
    };
    let asked = asked.map(|asked| level_of(asked, ADD)).transpose()?;
    let mut filed = take_writing(ctx, key, ADD)?;
    let state = writing(&mut filed);
    if state.names.contains(name) {
        file_again(ctx, receiver, key, filed);
        return Err(Fault::thrown(format!(
            "{ADD}: the archive already has a file named \"{}\".",
            shown_name(name)
        )));
    }
    let level = asked.unwrap_or(state.level);
    match state.add(ctx, name, args[2], level) {
        Ok(()) => {
            file_again(ctx, receiver, key, filed);
            Ok(Value::null())
        }
        Err(fault) => {
            state.discard(ctx, ADD);
            drop(filed);
            crate::instance::set_slot(receiver, KEY_AT, Value::uint(0));
            Err(fault)
        }
    }
}

/// `finish`'s body.
fn finish(ctx: &mut Ctx, args: &[Value]) -> Result<Value, Fault> {
    let receiver = crate::instance::receiver(args[0], &WRITER, "finish")?;
    let key = open_key(receiver, FINISH)?;
    let mut filed = take_writing(ctx, key, FINISH)?;
    let state = writing(&mut filed);
    let finished = state.finish(ctx);
    if finished.is_err() {
        state.discard(ctx, FINISH);
    }
    drop(filed);
    crate::instance::set_slot(receiver, KEY_AT, Value::uint(0));
    let size = finished?;
    crate::instance::set_slot(receiver, FINISHED_AT, Value::bool(true));
    Ok(Value::uint(size))
}

nvs_runtime::nvs_helper! {
    /// `Core\Zip::createForFile(#[Core\Path] string $path, uint $level = 6): Core\Zip\Writer`.
    fn nvs_core_zip_create_for_file(ctx, args: [2]) {
        create_for_file(ctx, args, Limits::ZIP)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Zip::createForDownload(string $name, uint $level = 6): Core\Zip\Writer`.
    fn nvs_core_zip_create_for_download(ctx, args: [2]) {
        create_for_download(ctx, args)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Zip\Writer::add(string $name, Core\Bytes::Source|Core\Bytes::Chunks $content,
    /// ?uint $level = null): void`.
    fn nvs_core_zip_writer_add(ctx, args: [4]) {
        add(ctx, args)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Zip\Writer::finish(): uint`.
    fn nvs_core_zip_writer_finish(ctx, args: [1]) {
        finish(ctx, args)
    }
}

#[cfg(test)]
mod tests {
    use nvs_runtime::NvsStr;

    use super::*;
    use crate::zip::tests::{granting, open_file, temp_root};

    /// The one fresh reference a call returned, owned by the test.
    fn owned(answer: Value) -> OwnedValue {
        #[expect(
            unsafe_code,
            reason = "a helper call returns one fresh reference, which the test owns"
        )]
        unsafe {
            OwnedValue::from_raw(answer)
        }
    }

    /// A writer for `path` at `level`, under `limits`.
    fn create(ctx: &mut Ctx, path: &Path, level: u64, limits: Limits) -> Result<OwnedValue, Fault> {
        let args = [
            OwnedValue::text(&path.to_string_lossy()),
            OwnedValue::uint(level),
        ];
        create_for_file(ctx, &[args[0].get(), args[1].get()], limits).map(owned)
    }

    /// `$writer->add($name, $content, $level)`.
    fn add_to(
        ctx: &mut Ctx,
        writer: &OwnedValue,
        name: &str,
        content: Value,
        level: Option<u64>,
    ) -> Result<(), Fault> {
        let name = OwnedValue::text(name);
        let level = level.map_or_else(OwnedValue::null, OwnedValue::uint);
        add(ctx, &[writer.get(), name.get(), content, level.get()]).map(drop)
    }

    /// `$writer->finish()`.
    fn finish_of(ctx: &mut Ctx, writer: &OwnedValue) -> Result<u64, Fault> {
        finish(ctx, &[writer.get()]).map(|size| size.as_uint().expect("a size"))
    }

    /// The entries of the archive `raw`, each read whole.
    fn read_back(raw: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut ctx = Ctx::buffered();
        let mut archive = super::super::Archive::slice(raw, super::super::READ);
        let entries = super::super::directory(&mut ctx, &mut archive).expect("the reader opens it");
        entries
            .iter()
            .map(|entry| {
                let data = super::super::Budget::new(super::super::Bound {
                    bytes: 1 << 30,
                    ratio: 1 << 20,
                })
                .read_from(&mut ctx, &mut archive, entry)
                .expect("each entry reads back");
                (entry.name.clone(), data)
            })
            .collect()
    }

    /// Every file under `dir` whose name ends in `.part`.
    fn parts(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .map(|found| {
                found
                    .filter_map(Result::ok)
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .filter(|name| name.ends_with(".part"))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Text that compresses, of `len` bytes.
    fn text(len: usize) -> Vec<u8> {
        b"the quick brown fox jumps over the lazy dog\n"
            .iter()
            .copied()
            .cycle()
            .take(len)
            .collect()
    }

    /// `bytes`, a string, an open file, an array of chunks and a generator-like
    /// array each round-trip, at levels 0, 1 and 9, and the part file is gone.
    // covers: Core\Zip::createForFile, Core\Zip\Writer::add
    #[test]
    #[cfg_attr(miri, ignore = "writes files")]
    fn every_source_kind_round_trips_at_every_level() {
        let (_dir, root) = temp_root("writer-round-trip");
        std::fs::create_dir_all(&root).expect("the scratch root is this test's to create");
        let source_path = root.join("source.txt");
        let big = text(200_000);
        std::fs::write(&source_path, &big).expect("the source file is written");
        for level in [0, 1, 9] {
            let mut ctx = granting(&root);
            let out = root.join(format!("out-{level}.zip"));
            let writer = create(&mut ctx, &out, level, Limits::ZIP).expect("a writer opens");
            let bytes = OwnedValue::bytes(NvsStr::new(&big));
            add_to(&mut ctx, &writer, "a/bytes.txt", bytes.get(), None).expect("bytes are added");
            let string = OwnedValue::text("hello");
            add_to(&mut ctx, &writer, "string.txt", string.get(), Some(0))
                .expect("a string is added");
            let (_, file) = open_file(&mut ctx, &source_path);
            let file = owned(file);
            add_to(&mut ctx, &writer, "file.txt", file.get(), None).expect("a file is added");
            let mut chunks = nvs_runtime::NvsArray::new();
            chunks.append(Value::bytes(NvsStr::new(b"one ")));
            chunks.append(Value::bytes(NvsStr::new(b"two")));
            let chunks = owned(Value::array(chunks));
            add_to(&mut ctx, &writer, "chunks.txt", chunks.get(), None).expect("chunks are added");
            let empty = OwnedValue::bytes(NvsStr::new(b""));
            add_to(&mut ctx, &writer, "empty", empty.get(), None).expect("an empty entry");
            let size = finish_of(&mut ctx, &writer).expect("the archive finishes");

            let raw = std::fs::read(&out).expect("the archive is at its path");
            assert_eq!(raw.len() as u64, size, "finish returns the archive's size");
            let entries = read_back(&raw);
            let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
            assert_eq!(
                names,
                [
                    "a/bytes.txt",
                    "string.txt",
                    "file.txt",
                    "chunks.txt",
                    "empty"
                ]
            );
            assert_eq!(entries[0].1, big);
            assert_eq!(entries[1].1, b"hello");
            assert_eq!(entries[2].1, big);
            assert_eq!(entries[3].1, b"one two");
            assert!(entries[4].1.is_empty());
            assert!(
                parts(&root).is_empty(),
                "no part file is left: {:?}",
                parts(&root)
            );
            if level == 9 {
                assert!(
                    raw.len() < big.len() / 4,
                    "level 9 compresses: {}",
                    raw.len()
                );
            }
        }
    }

    /// Every name the reader refuses, and each of the writer's own, throws a
    /// `RuntimeError` before a byte is written, and the writer stays open.
    #[test]
    #[cfg_attr(miri, ignore = "writes files")]
    fn a_refused_name_throws_before_a_byte_and_the_writer_stays_open() {
        let (_dir, root) = temp_root("writer-names");
        std::fs::create_dir_all(&root).expect("the scratch root is this test's to create");
        let mut ctx = granting(&root);
        let out = root.join("names.zip");
        let writer = create(&mut ctx, &out, 6, Limits::ZIP).expect("a writer opens");
        let data = OwnedValue::bytes(NvsStr::new(b"x"));
        add_to(&mut ctx, &writer, "kept.txt", data.get(), None).expect("a sound name");
        let deep = format!("{}f.txt", "d/".repeat(MAX_FOLDERS + 1));
        for (name, said) in [
            ("", "must not be empty"),
            ("/etc/passwd", "absolute path"),
            ("C:/x.txt", "absolute path"),
            ("a/../../x.txt", "`..`"),
            (deep.as_str(), "65 folders"),
            ("a\\b.txt", "`\\`"),
            ("folder/", "ends with `/`"),
            ("./kept.txt", "a `.` folder"),
            ("a//b.txt", "a `.` folder"),
            ("a\0b.txt", "control character"),
            ("a\nb.txt", "control character"),
            ("kept.txt", "already has a file"),
        ] {
            let before = std::fs::metadata(
                parts(&root)
                    .first()
                    .map(|part| root.join(part))
                    .expect("the part file"),
            )
            .expect("the part file")
            .len();
            match add_to(&mut ctx, &writer, name, data.get(), None) {
                Err(Fault::Thrown(ThrownClass::Runtime, message)) => {
                    assert!(message.contains(said), "{name:?}: {message}");
                }
                other => panic!("{name:?} was not refused: {other:?}"),
            }
            let after = std::fs::metadata(root.join(&parts(&root)[0]))
                .expect("the part file")
                .len();
            assert_eq!(before, after, "{name:?} wrote nothing");
        }
        add_to(&mut ctx, &writer, "after.txt", data.get(), None).expect("the writer stays open");
        finish_of(&mut ctx, &writer).expect("the archive finishes");
        let raw = std::fs::read(&out).expect("the archive is at its path");
        let names: Vec<String> = read_back(&raw).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["kept.txt", "after.txt"]);
    }

    /// A level outside 0 to 9 throws, and a second `finish` or an `add` after
    /// it throws a `LogicError`.
    // covers: Core\Zip\Writer::finish
    #[test]
    #[cfg_attr(miri, ignore = "writes files")]
    fn a_bad_level_and_a_finished_writer_throw() {
        let (_dir, root) = temp_root("writer-levels");
        std::fs::create_dir_all(&root).expect("the scratch root is this test's to create");
        let mut ctx = granting(&root);
        let out = root.join("levels.zip");
        assert!(matches!(
            create(&mut ctx, &out, 10, Limits::ZIP),
            Err(Fault::Thrown(ThrownClass::Runtime, message)) if message.contains("from 0 to 9")
        ));
        let writer = create(&mut ctx, &out, 6, Limits::ZIP).expect("a writer opens");
        let data = OwnedValue::bytes(NvsStr::new(b"x"));
        assert!(matches!(
            add_to(&mut ctx, &writer, "x", data.get(), Some(12)),
            Err(Fault::Thrown(ThrownClass::Runtime, message)) if message.contains("from 0 to 9")
        ));
        finish_of(&mut ctx, &writer).expect("an empty archive finishes");
        assert!(read_back(&std::fs::read(&out).expect("the archive")).is_empty());
        assert!(matches!(
            finish_of(&mut ctx, &writer),
            Err(Fault::Thrown(ThrownClass::Logic, message)) if message.contains("already finished")
        ));
        assert!(matches!(
            add_to(&mut ctx, &writer, "y", data.get(), None),
            Err(Fault::Thrown(ThrownClass::Logic, _))
        ));
    }

    /// A failed `add` deletes the part file, leaves the path alone, and
    /// stops the writer. A writer dropped before `finish` deletes its part
    /// file through the `free` hook.
    #[test]
    #[cfg_attr(miri, ignore = "writes files")]
    fn a_failed_write_leaves_no_part_file() {
        let (_dir, root) = temp_root("writer-fails");
        std::fs::create_dir_all(&root).expect("the scratch root is this test's to create");
        let mut ctx = granting(&root);
        let out = root.join("fails.zip");
        std::fs::write(&out, b"before").expect("the old file");
        // A chunk that is not `bytes` stops the read part way.
        let writer = create(&mut ctx, &out, 6, Limits::ZIP).expect("a writer opens");
        let mut chunks = nvs_runtime::NvsArray::new();
        chunks.append(Value::bytes(NvsStr::new(b"one")));
        chunks.append(Value::int(2));
        let chunks = owned(Value::array(chunks));
        assert!(add_to(&mut ctx, &writer, "bad.txt", chunks.get(), None).is_err());
        assert!(
            parts(&root).is_empty(),
            "the part file is deleted: {:?}",
            parts(&root)
        );
        assert_eq!(std::fs::read(&out).expect("the old file"), b"before");
        assert!(matches!(
            finish_of(&mut ctx, &writer),
            Err(Fault::Thrown(ThrownClass::Logic, message)) if message.contains("earlier error")
        ));

        let dropped = create(&mut ctx, &out, 6, Limits::ZIP).expect("a writer opens");
        assert_eq!(parts(&root).len(), 1, "the writer has a part file");
        free_writer(&mut ctx, dropped.get());
        assert!(parts(&root).is_empty(), "the hook deletes the part file");
        assert_eq!(std::fs::read(&out).expect("the old file"), b"before");
    }

    /// Small limits reach zip64 the way 65,535 entries and 4 GiB do, and the
    /// reader opens the archive.
    #[test]
    #[cfg_attr(miri, ignore = "writes files")]
    fn small_limits_write_zip64_that_reads_back() {
        let (_dir, root) = temp_root("writer-zip64");
        std::fs::create_dir_all(&root).expect("the scratch root is this test's to create");
        let mut ctx = granting(&root);
        let out = root.join("wide.zip");
        let limits = Limits {
            entries: 3,
            field: 1000,
            streamed: 900,
        };
        let writer = create(&mut ctx, &out, 6, limits).expect("a writer opens");
        let big = text(5000);
        for at in 0..5 {
            let data = OwnedValue::bytes(NvsStr::new(&big));
            add_to(&mut ctx, &writer, &format!("{at}.txt"), data.get(), Some(0))
                .expect("an entry is added");
        }
        let size = finish_of(&mut ctx, &writer).expect("the archive finishes");
        let raw = std::fs::read(&out).expect("the archive");
        assert_eq!(raw.len() as u64, size);
        assert!(
            raw.windows(4)
                .any(|four| four == 0x0606_4b50_u32.to_le_bytes()),
            "the zip64 end record is written"
        );
        let entries = read_back(&raw);
        assert_eq!(entries.len(), 5);
        assert!(entries.iter().all(|(_, data)| *data == big));

        // An entry of unknown size stops at the streamed limit and names a file.
        let writer = create(&mut ctx, &root.join("stops.zip"), 0, limits).expect("a writer");
        let mut chunks = nvs_runtime::NvsArray::new();
        chunks.append(Value::bytes(NvsStr::new(&big)));
        let chunks = owned(Value::array(chunks));
        assert!(matches!(
            add_to(&mut ctx, &writer, "big.txt", chunks.get(), None),
            Err(Fault::Thrown(ThrownClass::Runtime, message)) if message.contains("Core\\IO\\File")
        ));
    }

    /// An entry stored at level 0 is not copied, a large chunk is compressed in pieces, and the
    /// names and the central directory are asked of the memory limit.
    #[test]
    #[cfg_attr(miri, ignore = "writes files")]
    fn a_writer_stops_at_the_memory_limit() {
        use crate::tests::limit::most_past_each_limit;
        let (_dir, root) = temp_root("writer-limit");
        std::fs::create_dir_all(&root).expect("the scratch root is this test's to create");
        let config = std::sync::Arc::clone(
            granting(&root)
                .config()
                .expect("the grants are configured")
                .snapshot(),
        );
        let path = root.join("limit.zip");
        let large = OwnedValue::bytes(NvsStr::new(&vec![7; 24 << 20]));
        let small = OwnedValue::bytes(NvsStr::new(b"1"));
        // Bytes that deflate makes no shorter, from a xorshift generator, as one chunk of a walk.
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let noise: Vec<u8> = (0..(3 << 20) / 8)
            .flat_map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state.to_le_bytes()
            })
            .collect();
        let mut chunks = nvs_runtime::NvsArray::new();
        chunks.append(Value::bytes(NvsStr::new(&noise)));
        let chunks = owned(Value::array(chunks));
        let names: Vec<String> = (0..160)
            .map(|at| format!("{at:03}{}", "n".repeat(60_000)))
            .collect();
        let past = [
            (
                "a stored entry",
                most_past_each_limit(Some(&config), |ctx| {
                    if let Ok(writer) = create(ctx, &path, 0, Limits::ZIP) {
                        drop(add_to(ctx, &writer, "large.bin", large.get(), None));
                    }
                }),
            ),
            (
                "one large chunk",
                most_past_each_limit(Some(&config), |ctx| {
                    if let Ok(writer) = create(ctx, &path, 6, Limits::ZIP) {
                        drop(add_to(ctx, &writer, "large.bin", chunks.get(), None));
                    }
                }),
            ),
            (
                "many long names",
                most_past_each_limit(Some(&config), |ctx| {
                    let Ok(writer) = create(ctx, &path, 0, Limits::ZIP) else {
                        return;
                    };
                    for name in &names {
                        if add_to(ctx, &writer, name, small.get(), None).is_err() {
                            return;
                        }
                    }
                    drop(finish_of(ctx, &writer));
                }),
            ),
        ];
        assert!(
            past.iter().all(|(_, past)| *past < 512 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// A path longer than any system opens is refused before `extract` or `createForFile` copies
    /// it. The path has 2 MiB, and an archive with no entry is enough to reach the destination.
    // covers: Core\Zip::extract
    // covers: Core\Zip::createForFile
    #[test]
    #[cfg_attr(miri, ignore = "reads megabytes 32 times")]
    fn a_long_path_of_an_archive_stops_before_it_is_copied() {
        use crate::tests::limit::most_past_the_limit_under;

        let config = crate::tests::granting("[capabilities.fs]\nread = true\nwrite = true\n");
        let path = OwnedValue::text(&format!("/{}", "a".repeat(2 << 20)));
        let mut empty = b"PK\x05\x06".to_vec();
        empty.resize(22, 0);
        let archive = OwnedValue::bytes(NvsStr::new(&empty));
        let bound = Value::uint(1000);
        let past = [
            (
                "extract",
                most_past_the_limit_under(
                    &config,
                    crate::zip::nvs_core_zip_extract::HELPER,
                    &[archive.get(), path.get(), bound, bound],
                ),
            ),
            (
                "createForFile",
                most_past_the_limit_under(
                    &config,
                    nvs_core_zip_create_for_file::HELPER,
                    &[path.get(), Value::uint(6)],
                ),
            ),
        ];
        assert!(
            past.iter().all(|(_, past)| *past < 64 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// What an open writer holds is the compressor, and an entry of four times
    /// the size adds nothing.
    #[test]
    #[cfg_attr(miri, ignore = "allocates a compressor, which Miri runs for minutes")]
    fn an_open_writer_holds_the_compressor_and_nothing_per_byte() {
        let (_dir, root) = temp_root("writer-memory");
        std::fs::create_dir_all(&root).expect("the scratch root is this test's to create");
        let mut ctx = granting(&root);
        let before = nvs_runtime::budget::thread_live_bytes();
        let writer = create(&mut ctx, &root.join("memory.zip"), 6, Limits::ZIP).expect("a writer");
        let open = nvs_runtime::budget::thread_live_bytes() - before;
        let mut held = Vec::new();
        for (at, size) in [1 << 20, 4 << 20].into_iter().enumerate() {
            let data = OwnedValue::bytes(NvsStr::new(&text(size)));
            let start = nvs_runtime::budget::thread_live_bytes();
            add_to(&mut ctx, &writer, &format!("{at}.txt"), data.get(), None).expect("added");
            held.push(nvs_runtime::budget::thread_live_bytes() - start);
        }
        finish_of(&mut ctx, &writer).expect("finished");
        // The figure in `WRITER`'s doc comment.
        assert!(open < 352 << 10, "an open writer holds {open} bytes");
        assert!(
            held.iter().all(|added| *added < 64 << 10),
            "an entry adds {held:?} bytes"
        );
    }
}
