//! The symbol index on disk: one file per workspace root, written when the
//! server is idle and read once when it starts.
//!
//! A start that finds a valid file trusts every entry whose file did not
//! change, and analyses only the entries that are stale
//! ([`crate::SymbolIndex::load_from`]). So opening the editor on a project it
//! saw before costs the analysis of the open document's graph and of the
//! files that changed, and not one analysis of every file under the root.
//!
//! # The format
//!
//! Written by hand over the index's own types, with no serialisation crate
//! (`rule:ide/dependencies-are-allowlisted`). Every integer is little-endian.
//!
//! ```text
//! "NVSIDX"   u32 FORMAT   32-byte build stamp   root
//! u32 paths, each a string
//! u32 files, each a path index and one entry
//! u32 reads, each an entry's path index, then u32 n and n path indices
//! u32 programs, each an entry's path index, then u32 n and n folders, each
//!     a path index and a u8 of the folder's autoload features
//! u32 inputs, each a path index, a u8 kind and, for a file or a
//!     directory, a 32-byte BLAKE3
//! u8 0, or 1 and u32 lenders, each an entry, u32 n and n declaring files,
//!     u32 n and n read files, u32 n and n requiring files (all path
//!     indices), a dir path index, u32 n and n autoload sites
//! 32-byte BLAKE3 of everything before it
//! ```
//!
//! **The lenders** are the survey's answer ([`nvs_hir::lenders::Lender`]):
//! each program under the root whose `require` chain declares `autoload`,
//! with the files its walk read and the declarations it wrote. A site is its
//! base directory's path index, a kind byte (`0` a prefix with its string,
//! literal and roots, `1` a glob with an optional prefix, `2` a path with no
//! prefix), its span, its keys (a name, two spans and a value byte), its
//! listed byte, and its `routePath` (a presence byte, then its text and three
//! spans). A span is a source id and two offsets. The source id names a
//! file only in the survey that wrote it, and no reader of a lent site reads
//! it. `0` means the writer had no survey, and a load then surveys.
//!
//! A string is a `u32` length and its UTF-8 bytes. A path is a `u32` length
//! and its bytes as this platform writes them ([`path_bytes`]): its UTF-8
//! where it has one, the raw bytes on Unix, and on Windows WTF-8, which is
//! UTF-8 that may also hold a lone surrogate. So a path that is not UTF-8 is
//! written like any other, and one such path never stops a save. Every path
//! is written once, in the path table, and referred to by its index, because one file's sites
//! all name the same path. An entry carries the file's content hash, its size
//! and modification time when they can be trusted ([`Stamp`]), its surface
//! rows (each a symbol, a kind byte, a visibility byte and two 32-byte
//! hashes), the names its check used and missed when it recorded them, and
//! every field of the entry, among them each path a doc tag looked for with
//! what was there, written as an input is. A load compares the rows of a file
//! that changed on disk, and the names say which files a changed row reaches.
//! A load also reads each path a doc tag looked for, and queues again each
//! file whose tag found something else there.
//!
//! An input is a path outside the `.nvs` files that the analyses read to find
//! their configuration and extension set (`crate::tree_cache::inputs`):
//! `nvs.toml`, the data folder's file, an included settings file or
//! directory, and each `.nvsx`. Its kind is absent, a file with the hash of
//! its bytes, a directory with the hash of its sorted names, or a file that
//! cannot be read ([`Input`]). A load that finds any input different from
//! what is recorded discards the whole file, since a change to one usually
//! reaches every entry.
//!
//! # A file is untrusted input
//!
//! [`decode`] checks every length against the bytes that remain before it
//! allocates, a count times the fewest bytes one of its items takes
//! ([`Reader::count`]), so a list reserves room only for the items the file
//! could hold. It checks every path index against the table, and gives `None` for
//! any error at all, which discards the whole file. A wrong magic, format
//! version, build stamp, root or checksum discards it too. A file in the
//! directory can come from another build, another server or a torn write, and
//! nothing it says changes what is compiled: it only feeds editor answers,
//! and those are replaced as soon as an entry is analysed again.
//!
//! # What it costs
//!
//! One file per workspace root, about the size of the index's entries in
//! memory without the postings. A write is one encode and one rename, in one
//! idle turn. The body is written as it was built, after the header and the
//! path table, so a save holds one copy of it. A load is one read, one BLAKE3 pass over the file, one read and
//! hash of each input, and one `metadata` call per indexed file. A file whose
//! size or modification time moved, or has none recorded, is read and hashed
//! as well, and no file is parsed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nvs_config::cache::{Digest, content_hash};
use nvs_diagnostics::{BytePos, SourceId, Span};
use nvs_hir::autoload::{Features, Key, RoutePathKey, Site as Declared, SiteKind};
use nvs_hir::lenders::Lender;
use rustc_hash::FxHashMap;

use crate::index::{
    Construction, DeclKind, Declaration, FirstError, Import, Indexed, Linked, LookedUp, Mention,
    NamePlace, Occurrence, Parameter, Site, Visibility, names_of,
};
use crate::surface::{Kind, Row, Rows};

/// The first six bytes of every index file.
const MAGIC: &[u8; 6] = b"NVSIDX";

/// The layout's version. A change to what is written raises it, and a file of
/// another version is discarded.
pub(crate) const FORMAT: u32 = 18;

/// The length of a digest on disk.
const DIGEST: usize = 32;

/// How close to the start of an analysis a file's modification time may be
/// and still be trusted. A file written that close to its read may have been
/// written after it, inside one tick of a coarse clock, so its time says
/// nothing about the text the analysis read. Two seconds covers the coarsest
/// file system clock in use.
const SETTLE: Duration = Duration::from_secs(2);

/// A file's size and modification time, recorded only when they identify the
/// text an analysis read. A load trusts an entry whose file still has them,
/// and reads and hashes the file of every other entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    /// The file's length in bytes.
    pub(crate) size: u64,
    /// Its modification time, in nanoseconds since the Unix epoch.
    pub(crate) modified: u64,
}

impl Stamp {
    /// The stamp of the file `metadata` describes, whose text an analysis
    /// that started at `started` read as `len` bytes. `None` when the size
    /// differs or the file changed too close to `started` to tell the two
    /// apart.
    pub(crate) fn of(
        metadata: &std::fs::Metadata,
        len: usize,
        started: SystemTime,
    ) -> Option<Self> {
        let modified = metadata.modified().ok()?;
        if modified + SETTLE >= started || metadata.len() != len as u64 {
            return None;
        }
        Some(Self {
            size: metadata.len(),
            modified: nanos(modified)?,
        })
    }

    /// Whether `metadata` still has this size and modification time.
    pub(crate) fn matches(self, metadata: &std::fs::Metadata) -> bool {
        metadata.len() == self.size
            && metadata
                .modified()
                .ok()
                .and_then(nanos)
                .is_some_and(|at| at == self.modified)
    }
}

/// What one configuration input was when the index was built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Input {
    /// Nothing is at the path.
    Absent,
    /// A file, with the BLAKE3 hash of its bytes.
    File(Digest),
    /// A directory, with the BLAKE3 hash of its entries' names, sorted, each
    /// followed by a zero byte.
    Dir(Digest),
    /// Something is at the path that cannot be read.
    Unreadable,
}

impl Input {
    /// What is at `path` now.
    pub(crate) fn of(path: &Path) -> Self {
        let Ok(metadata) = std::fs::metadata(path) else {
            return Self::Absent;
        };
        if metadata.is_dir() {
            let Ok(listing) = std::fs::read_dir(path) else {
                return Self::Unreadable;
            };
            let mut names: Vec<_> = listing
                .filter_map(Result::ok)
                .map(|entry| entry.file_name())
                .collect();
            names.sort();
            let mut hasher = blake3::Hasher::new();
            for name in names {
                hasher.update(name.as_encoded_bytes());
                hasher.update(&[0]);
            }
            return Self::Dir(Digest::from_bytes(*hasher.finalize().as_bytes()));
        }
        std::fs::read(path).map_or(Self::Unreadable, |bytes| Self::File(content_hash(&bytes)))
    }

    const fn tag(self) -> u8 {
        match self {
            Self::Absent => 0,
            Self::File(_) => 1,
            Self::Dir(_) => 2,
            Self::Unreadable => 3,
        }
    }
}

/// `at` in nanoseconds since the Unix epoch, where that fits a `u64`.
fn nanos(at: SystemTime) -> Option<u64> {
    u64::try_from(at.duration_since(UNIX_EPOCH).ok()?.as_nanos()).ok()
}

/// The index file for the workspace `root` in the directory `dir`: the first
/// 16 hex digits of the BLAKE3 hash of the canonical root, and `.idx`.
#[must_use]
pub(crate) fn file_for(dir: &Path, root: &Path) -> PathBuf {
    let root = nvs_diagnostics::canonical_key(root);
    let hash = content_hash(root.as_os_str().as_encoded_bytes()).to_string();
    dir.join(format!("{}.idx", &hash[..16]))
}

/// Writes `pieces`, one after another, to `path` through a temporary file
/// beside it, which is renamed over `path`. Every way out of a failed write
/// deletes the temporary file.
///
/// The temporary name has the process id and a counter, so two writers never
/// share one, in one process or in two.
pub(crate) fn write(path: &Path, pieces: &[&[u8]]) -> std::io::Result<()> {
    use std::io::Write as _;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "an index file needs a directory and a name",
        ));
    };
    let temp = dir.join(format!(
        "{}.{}.{}.tmp",
        name.to_string_lossy(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let written = std::fs::File::create(&temp)
        .and_then(|mut file| pieces.iter().try_for_each(|piece| file.write_all(piece)))
        .and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        drop(std::fs::remove_file(&temp));
    }
    written
}

/// What a valid index file holds.
pub(crate) struct Saved {
    /// Every entry, under its file's canonical key.
    pub(crate) files: Vec<(PathBuf, Indexed)>,
    /// Every entry point's reads.
    pub(crate) reads: Vec<(PathBuf, Vec<PathBuf>)>,
    /// Every program's folders, each with its autoload features.
    pub(crate) programs: Vec<(PathBuf, Vec<(PathBuf, Features)>)>,
    /// Every configuration input, as it was when the entries were built.
    pub(crate) inputs: Vec<(PathBuf, Input)>,
    /// The lenders the writer's survey found, where it had one.
    pub(crate) lenders: Option<Vec<Lender>>,
}

/// The bytes of an index file over `files`, `reads`, `programs`, `inputs` and `lenders`, for the
/// build `stamp` and the canonical workspace `root`. `None` when a count or a length does not
/// fit a `u32`.
pub(crate) fn encode<'a>(
    files: impl Iterator<Item = (&'a PathBuf, &'a Indexed)>,
    reads: impl Iterator<Item = (&'a PathBuf, &'a Vec<PathBuf>)>,
    programs: impl Iterator<Item = (&'a PathBuf, &'a Vec<(PathBuf, Features)>)>,
    inputs: impl Iterator<Item = (&'a PathBuf, &'a Input)>,
    lenders: Option<&[Lender]>,
    stamp: Digest,
    root: &Path,
) -> Option<Encoded> {
    let mut body = Writer::default();
    let files: Vec<_> = files.collect();
    body.u32(u32::try_from(files.len()).ok()?);
    for (path, indexed) in files {
        body.path(path)?;
        body.indexed(indexed)?;
    }
    let reads: Vec<_> = reads.collect();
    body.u32(u32::try_from(reads.len()).ok()?);
    for (entry, read) in reads {
        body.path(entry)?;
        body.u32(u32::try_from(read.len()).ok()?);
        for path in read {
            body.path(path)?;
        }
    }
    let programs: Vec<_> = programs.collect();
    body.u32(u32::try_from(programs.len()).ok()?);
    for (entry, folders) in programs {
        body.path(entry)?;
        body.u32(u32::try_from(folders.len()).ok()?);
        for (folder, features) in folders {
            body.path(folder)?;
            body.u8(features.bits());
        }
    }
    let inputs: Vec<_> = inputs.collect();
    body.u32(u32::try_from(inputs.len()).ok()?);
    for (path, input) in inputs {
        body.path(path)?;
        body.input(*input);
    }
    body.bool(lenders.is_some());
    if let Some(lenders) = lenders {
        body.len(lenders.len())?;
        for lender in lenders {
            body.lender(lender)?;
        }
    }

    let mut head = Writer::default();
    head.out.extend_from_slice(MAGIC);
    head.u32(FORMAT);
    head.out.extend_from_slice(stamp.as_bytes());
    head.bytes(&path_bytes(root))?;
    head.u32(u32::try_from(body.paths.len()).ok()?);
    for path in &body.table {
        head.bytes(path)?;
    }
    drop(body.table);
    drop(body.paths);
    let mut hasher = blake3::Hasher::new();
    hasher.update(&head.out);
    hasher.update(&body.out);
    Some(Encoded {
        head: head.out,
        body: body.out,
        checksum: Digest::from_bytes(*hasher.finalize().as_bytes()),
    })
}

/// An index file's bytes in three pieces, in file order: the header with the
/// path table, the body, and the checksum of the two. The body is the largest
/// piece, and it is written as it was built, never copied after the header.
pub(crate) struct Encoded {
    head: Vec<u8>,
    body: Vec<u8>,
    checksum: Digest,
}

impl Encoded {
    /// The pieces in file order.
    pub(crate) fn pieces(&self) -> [&[u8]; 3] {
        [&self.head, &self.body, self.checksum.as_bytes()]
    }

    /// The whole file in one list, for a test that decodes it.
    #[cfg(test)]
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        self.pieces().concat()
    }
}

/// What `bytes` holds, when it is a whole index file of this format, for the
/// build `stamp` and the canonical workspace `root`. `None` for anything else.
pub(crate) fn decode(bytes: &[u8], stamp: Digest, root: &Path) -> Option<Saved> {
    let (body, checksum) = bytes.split_at_checked(bytes.len().checked_sub(DIGEST)?)?;
    if content_hash(body).as_bytes() != checksum {
        return None;
    }
    let mut reader = Reader {
        bytes: body,
        paths: Vec::new(),
    };
    if reader.take(MAGIC.len())? != MAGIC
        || reader.u32()? != FORMAT
        || reader.digest()? != stamp
        || path_of(reader.bytes()?)? != root
    {
        return None;
    }
    let paths = reader.count(least::STR)?;
    let mut table = Vec::with_capacity(paths);
    for _ in 0..paths {
        table.push(Arc::from(path_of(reader.bytes()?)?));
    }
    reader.paths = table;

    let count = reader.count(least::FILE)?;
    let mut files = Vec::with_capacity(count);
    for _ in 0..count {
        let path = reader.path()?;
        files.push((path, reader.indexed()?));
    }
    let count = reader.count(least::LIST)?;
    let mut reads = Vec::with_capacity(count);
    for _ in 0..count {
        let entry = reader.path()?;
        let n = reader.count(least::PATH)?;
        let mut read = Vec::with_capacity(n);
        for _ in 0..n {
            read.push(reader.path()?);
        }
        reads.push((entry, read));
    }
    let count = reader.count(least::LIST)?;
    let mut programs = Vec::with_capacity(count);
    for _ in 0..count {
        let entry = reader.path()?;
        let n = reader.count(least::FOLDER)?;
        let mut folders = Vec::with_capacity(n);
        for _ in 0..n {
            let folder = reader.path()?;
            folders.push((folder, Features::from_bits(reader.u8()?)));
        }
        programs.push((entry, folders));
    }
    let count = reader.count(least::INPUT)?;
    let mut inputs = Vec::with_capacity(count);
    for _ in 0..count {
        let path = reader.path()?;
        let input = reader.input()?;
        inputs.push((path, input));
    }
    let lenders = if reader.present()? {
        let count = reader.count(least::LENDER)?;
        let mut lenders = Vec::with_capacity(count);
        for _ in 0..count {
            lenders.push(reader.lender()?);
        }
        Some(lenders)
    } else {
        None
    };
    reader.bytes.is_empty().then_some(Saved {
        files,
        reads,
        programs,
        inputs,
        lenders,
    })
}

/// The bytes being written, and the path table they refer to.
#[derive(Default)]
struct Writer {
    out: Vec<u8>,
    /// Each path's index in `table`.
    paths: FxHashMap<PathBuf, u32>,
    /// Every path written, in the order it was first written, as
    /// [`path_bytes`] writes it.
    table: Vec<Vec<u8>>,
}

/// `path` as the index file writes it: its UTF-8 bytes where it is UTF-8,
/// and otherwise the raw bytes on Unix and WTF-8 on Windows. [`path_of`]
/// reads it back.
fn path_bytes(path: &Path) -> Vec<u8> {
    if let Some(text) = path.to_str() {
        return text.as_bytes().to_vec();
    }
    platform_bytes(path)
}

#[cfg(unix)]
fn platform_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

/// WTF-8: each UTF-16 unit pair as its UTF-8 character, and a lone surrogate
/// as the three bytes UTF-8 would give its code point.
#[cfg(windows)]
fn platform_bytes(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    let mut out = Vec::new();
    for unit in char::decode_utf16(path.as_os_str().encode_wide()) {
        match unit {
            Ok(c) => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
            Err(lone) => {
                let code = lone.unpaired_surrogate();
                out.extend_from_slice(&[
                    0xE0 | (code >> 12).to_le_bytes()[0],
                    0x80 | ((code >> 6) & 0x3F).to_le_bytes()[0],
                    0x80 | (code & 0x3F).to_le_bytes()[0],
                ]);
            }
        }
    }
    out
}

/// A platform with neither form writes the lossy text.
#[cfg(not(any(unix, windows)))]
fn platform_bytes(path: &Path) -> Vec<u8> {
    path.to_string_lossy().as_bytes().to_vec()
}

/// The path [`path_bytes`] wrote as `bytes`. `None` for bytes this platform
/// cannot have written.
fn path_of(bytes: &[u8]) -> Option<PathBuf> {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Some(PathBuf::from(text));
    }
    platform_path(bytes)
}

#[cfg(unix)]
fn platform_path(bytes: &[u8]) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(bytes)))
}

/// WTF-8 back to UTF-16: UTF-8 decoding that also takes a surrogate's code
/// point. An overlong form, a code point past U+10FFFF and a broken sequence
/// are `None`, since the bytes are untrusted.
#[cfg(windows)]
fn platform_path(bytes: &[u8]) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut wide = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&lead) = bytes.get(at) {
        let (len, first, least) = match lead {
            0x00..=0x7F => (1, u32::from(lead), 0),
            0xC2..=0xDF => (2, u32::from(lead & 0x1F), 0x80),
            0xE0..=0xEF => (3, u32::from(lead & 0x0F), 0x800),
            0xF0..=0xF4 => (4, u32::from(lead & 0x07), 0x1_0000),
            _ => return None,
        };
        let mut code = first;
        for &byte in bytes.get(at + 1..at + len)? {
            if byte & 0xC0 != 0x80 {
                return None;
            }
            code = (code << 6) | u32::from(byte & 0x3F);
        }
        if code < least || code > 0x10_FFFF {
            return None;
        }
        if let Some(over) = code.checked_sub(0x1_0000) {
            wide.push(0xD800 | u16::try_from(over >> 10).ok()?);
            wide.push(0xDC00 | u16::try_from(over & 0x3FF).ok()?);
        } else {
            wide.push(u16::try_from(code).ok()?);
        }
        at += len;
    }
    Some(PathBuf::from(std::ffi::OsString::from_wide(&wide)))
}

#[cfg(not(any(unix, windows)))]
fn platform_path(_bytes: &[u8]) -> Option<PathBuf> {
    None
}

impl Writer {
    fn u8(&mut self, value: u8) {
        self.out.push(value);
    }

    fn u32(&mut self, value: u32) {
        self.out.extend_from_slice(&value.to_le_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.out.extend_from_slice(&value.to_le_bytes());
    }

    fn bool(&mut self, value: bool) {
        self.u8(u8::from(value));
    }

    fn digest(&mut self, value: Digest) {
        self.out.extend_from_slice(value.as_bytes());
    }

    /// One [`Input`]: its tag, and for a file or a directory its hash.
    fn input(&mut self, input: Input) {
        self.u8(input.tag());
        if let Input::File(digest) | Input::Dir(digest) = input {
            self.digest(digest);
        }
    }

    fn len(&mut self, len: usize) -> Option<()> {
        self.u32(u32::try_from(len).ok()?);
        Some(())
    }

    fn str(&mut self, value: &str) -> Option<()> {
        self.bytes(value.as_bytes())
    }

    /// A `u32` length and `value`.
    fn bytes(&mut self, value: &[u8]) -> Option<()> {
        self.len(value.len())?;
        self.out.extend_from_slice(value);
        Some(())
    }

    fn strs(&mut self, values: &[impl AsRef<str>]) -> Option<()> {
        self.len(values.len())?;
        for value in values {
            self.str(value.as_ref())?;
        }
        Some(())
    }

    fn opt_str(&mut self, value: Option<&str>) -> Option<()> {
        match value {
            Some(value) => {
                self.u8(1);
                self.str(value)
            }
            None => {
                self.u8(0);
                Some(())
            }
        }
    }

    /// Writes `path`'s index in the path table, adding it there first.
    fn path(&mut self, path: &Path) -> Option<()> {
        let at = match self.paths.get(path) {
            Some(at) => *at,
            None => {
                let at = u32::try_from(self.table.len()).ok()?;
                self.table.push(path_bytes(path));
                self.paths.insert(path.to_path_buf(), at);
                at
            }
        };
        self.u32(at);
        Some(())
    }

    fn span(&mut self, (start, end): (BytePos, BytePos)) {
        self.u32(start);
        self.u32(end);
    }

    /// A span with its source id.
    fn whole_span(&mut self, span: Span) {
        self.u32(span.file.raw());
        self.span((span.start, span.end));
    }

    fn paths(&mut self, paths: &[PathBuf]) -> Option<()> {
        self.len(paths.len())?;
        for path in paths {
            self.path(path)?;
        }
        Some(())
    }

    fn lender(&mut self, lender: &Lender) -> Option<()> {
        self.path(lender.entry())?;
        self.paths(lender.declaring())?;
        self.paths(lender.reads())?;
        self.paths(lender.requiring())?;
        self.path(lender.dir())?;
        self.len(lender.sites().len())?;
        for site in lender.sites() {
            self.declared(site)?;
        }
        Some(())
    }

    fn declared(&mut self, site: &Declared) -> Option<()> {
        self.path(&site.base_dir)?;
        match &site.kind {
            SiteKind::Prefix {
                prefix,
                literal,
                roots,
            } => {
                self.u8(0);
                self.str(prefix)?;
                self.whole_span(*literal);
                self.len(roots.len())?;
                for (root, span) in roots {
                    self.str(root)?;
                    self.whole_span(*span);
                }
            }
            SiteKind::Discover {
                prefix,
                glob,
                literal,
            } => {
                self.u8(1);
                self.bool(prefix.is_some());
                if let Some((prefix, span)) = prefix {
                    self.str(prefix)?;
                    self.whole_span(*span);
                }
                self.str(glob)?;
                self.whole_span(*literal);
            }
            SiteKind::NoPrefix { literal } => {
                self.u8(2);
                self.whole_span(*literal);
            }
        }
        self.whole_span(site.span);
        self.len(site.keys.len())?;
        for key in &site.keys {
            self.str(&key.name)?;
            self.whole_span(key.span);
            self.whole_span(key.removal);
            self.bool(key.value);
        }
        self.bool(site.listed);
        self.bool(site.route_path.is_some());
        if let Some(key) = &site.route_path {
            self.str(&key.text)?;
            self.whole_span(key.value);
            self.whole_span(key.span);
            self.whole_span(key.removal);
        }
        Some(())
    }

    fn site(&mut self, site: &Site) -> Option<()> {
        self.path(&site.path)?;
        self.span((site.start, site.end));
        Some(())
    }

    fn occurrence(&mut self, used: &Occurrence) -> Option<()> {
        self.str(&used.symbol)?;
        self.site(&used.site)?;
        self.opt_str(used.caller.as_deref())
    }

    fn occurrences(&mut self, values: &[Occurrence]) -> Option<()> {
        self.len(values.len())?;
        for used in values {
            self.occurrence(used)?;
        }
        Some(())
    }

    fn declaration(&mut self, declared: &Declaration) -> Option<()> {
        self.str(&declared.symbol)?;
        self.u8(kind_tag(declared.kind));
        self.site(&declared.site)?;
        self.u8(visibility_tag(declared.visibility));
        self.strs(&declared.supertypes)?;
        match declared.construction {
            Some(construction) => {
                self.u8(1);
                self.bool(construction.is_abstract);
                match construction.parameters {
                    Some(n) => {
                        self.u8(1);
                        self.u64(u64::try_from(n).ok()?);
                    }
                    None => self.u8(0),
                }
            }
            None => self.u8(0),
        }
        self.len(declared.parameters.len())?;
        for parameter in &declared.parameters {
            self.str(&parameter.name)?;
            self.bool(parameter.takes_a_string);
        }
        self.strs(&declared.routes)?;
        self.bool(declared.test);
        self.u8(declared.serves.bits());
        self.bool(declared.attributed);
        match declared.extent {
            Some(extent) => {
                self.u8(1);
                self.span(extent);
            }
            None => self.u8(0),
        }
        Some(())
    }

    fn indexed(&mut self, indexed: &Indexed) -> Option<()> {
        self.digest(indexed.content);
        match indexed.stamp {
            Some(stamp) => {
                self.u8(1);
                self.u64(stamp.size);
                self.u64(stamp.modified);
            }
            None => self.u8(0),
        }
        let rows: Vec<&Row> = indexed.rows.iter().collect();
        self.len(rows.len())?;
        for row in rows {
            self.str(&row.symbol)?;
            self.u8(row.kind as u8);
            self.u8(visibility_tag(row.visibility));
            self.digest(row.text);
            self.digest(row.attributes);
        }
        match &indexed.uses {
            Some(uses) => {
                self.u8(1);
                self.strs(&uses.used)?;
                self.strs(&uses.missed)?;
            }
            None => self.u8(0),
        }
        self.path(&indexed.entry)?;
        self.len(indexed.decls.len())?;
        for declared in &indexed.decls {
            self.declaration(declared)?;
        }
        if indexed.places.len() != indexed.decls.len() {
            return None;
        }
        for place in &indexed.places {
            for at in place {
                self.u32(at.line);
                self.u32(at.utf8);
                self.u32(at.utf16);
                self.u32(at.utf32);
            }
        }
        self.occurrences(&indexed.occurrences)?;
        self.len(indexed.imports.len())?;
        for import in &indexed.imports {
            self.str(&import.symbol)?;
            self.site(&import.site)?;
        }
        self.len(indexed.mentions.len())?;
        for mention in &indexed.mentions {
            self.str(&mention.symbol)?;
            self.site(&mention.site)?;
        }
        self.len(indexed.linked.len())?;
        for linked in &indexed.linked {
            self.path(&linked.target)?;
            self.site(&linked.site)?;
        }
        self.len(indexed.docs.len())?;
        for (path, input) in &indexed.docs {
            self.path(path)?;
            self.input(*input);
        }
        self.occurrences(&indexed.requests)?;
        self.occurrences(&indexed.unfollowed)?;
        self.occurrences(&indexed.constructs)?;
        self.strs(&indexed.written)?;
        self.len(indexed.queries.len())?;
        for query in &indexed.queries {
            self.span(*query);
        }
        self.u8(indexed.sole.map_or(0, |kind| kind_tag(kind) + 1));
        self.bool(indexed.errors);
        self.bool(indexed.broken);
        match &indexed.first_error {
            Some(first) => {
                self.u8(1);
                self.opt_str(first.code.as_deref())?;
                self.u32(first.start);
                self.str(&first.message)?;
            }
            None => self.u8(0),
        }
        self.len(indexed.error_counts.len())?;
        for (kind, count) in &indexed.error_counts {
            self.str(kind)?;
            self.u32(*count);
        }
        Some(())
    }
}

/// The byte a [`Visibility`] is written as.
const fn visibility_tag(visibility: Visibility) -> u8 {
    match visibility {
        Visibility::Public => 0,
        Visibility::Protected => 1,
        Visibility::Private => 2,
    }
}

/// The [`Visibility`] written as `tag`.
const fn visibility_of(tag: u8) -> Option<Visibility> {
    Some(match tag {
        0 => Visibility::Public,
        1 => Visibility::Protected,
        2 => Visibility::Private,
        _ => return None,
    })
}

/// Every [`Kind`] a row can have, at the index of the byte it is written as,
/// which is its discriminant.
const ROW_KINDS: [Kind; 9] = [
    Kind::Graph,
    Kind::Header,
    Kind::Cases,
    Kind::Properties,
    Kind::Method,
    Kind::AbstractMethod,
    Kind::Property,
    Kind::Constant,
    Kind::Case,
];

/// The byte a [`DeclKind`] is written as.
const fn kind_tag(kind: DeclKind) -> u8 {
    match kind {
        DeclKind::Class => 0,
        DeclKind::Interface => 1,
        DeclKind::Enum => 2,
        DeclKind::TypeAlias => 3,
        DeclKind::Method => 4,
        DeclKind::Property => 5,
        DeclKind::Const => 6,
        DeclKind::EnumCase => 7,
        DeclKind::Attribute => 8,
        DeclKind::Field => 9,
        DeclKind::Extend => 10,
    }
}

/// The [`DeclKind`] written as `tag`.
const fn kind_of(tag: u8) -> Option<DeclKind> {
    Some(match tag {
        0 => DeclKind::Class,
        1 => DeclKind::Interface,
        2 => DeclKind::Enum,
        3 => DeclKind::TypeAlias,
        4 => DeclKind::Method,
        5 => DeclKind::Property,
        6 => DeclKind::Const,
        7 => DeclKind::EnumCase,
        8 => DeclKind::Attribute,
        9 => DeclKind::Field,
        10 => DeclKind::Extend,
        _ => return None,
    })
}

/// The fewest bytes each kind of counted item takes encoded, which
/// [`Reader::count`] checks a count against. A `u32` length or count, a path
/// index, a span and a site are 4, 4, 8 and 12 bytes.
mod least {
    use super::DIGEST;

    /// A string: its length.
    pub(super) const STR: usize = 4;
    /// A path index.
    pub(super) const PATH: usize = 4;
    /// A span: two offsets.
    pub(super) const SPAN: usize = 8;
    /// A site: a path index and a span.
    pub(super) const SITE: usize = PATH + SPAN;
    /// A file: its path index and an entry with every list empty and no
    /// optional part (content hash, two tags, rows, entry path, twelve lists,
    /// the sole kind, two flags, the first-error tag and the error counts).
    pub(super) const FILE: usize = PATH + DIGEST + 1 + 4 + 1 + PATH + 4 * 10 + 1 + 1 + 1 + 1 + 4;
    /// A list of path indices with its owner: a path index and a count.
    pub(super) const LIST: usize = PATH + 4;
    /// A program's folder: a path index and its features byte.
    pub(super) const FOLDER: usize = PATH + 1;
    /// An input: a path index and its kind byte.
    pub(super) const INPUT: usize = PATH + 1;
    /// An error count: a key and its count.
    pub(super) const ERROR_COUNT: usize = STR + 4;
    /// An occurrence: a symbol, a site and the caller's tag.
    pub(super) const OCCURRENCE: usize = STR + SITE + 1;
    /// A declaration: a symbol, its kind, site and visibility, its
    /// supertypes, the construction tag, its parameters, routes, three flags
    /// and the extent's tag.
    pub(super) const DECLARATION: usize = STR + 1 + SITE + 1 + 4 + 1 + 4 + 4 + 1 + 1 + 1 + 1;
    /// A parameter: a name and a flag.
    pub(super) const PARAMETER: usize = STR + 1;
    /// A surface row: a symbol, kind and visibility bytes and two hashes.
    pub(super) const ROW: usize = STR + 1 + 1 + DIGEST + DIGEST;
    /// An import, a mention or a link: a string or path and a site.
    pub(super) const NAMED_SITE: usize = STR + SITE;
    /// A span with its source id.
    pub(super) const WHOLE_SPAN: usize = 4 + SPAN;
    /// A lender: its entry, three empty lists, its dir and no site.
    pub(super) const LENDER: usize = PATH + 4 + 4 + 4 + PATH + 4;
    /// An autoload site: its base dir, the kind with the fewest bytes (a
    /// path with no prefix), its span, no key, the listed byte and no
    /// `routePath`.
    pub(super) const DECLARED: usize = PATH + 1 + WHOLE_SPAN + WHOLE_SPAN + 4 + 1 + 1;
    /// A prefix's root: its string and span.
    pub(super) const ROOT: usize = STR + WHOLE_SPAN;
    /// A site's key: its name, two spans and its value byte.
    pub(super) const KEY: usize = STR + WHOLE_SPAN + WHOLE_SPAN + 1;
}

/// The bytes not read yet, and the path table read so far.
struct Reader<'a> {
    bytes: &'a [u8],
    paths: Vec<Arc<Path>>,
}

impl<'a> Reader<'a> {
    /// The next `n` bytes, when that many remain.
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.bytes.split_at_checked(n)?;
        self.bytes = rest;
        Some(taken)
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn bool(&mut self) -> Option<bool> {
        match self.u8()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    /// A tag that says whether an optional value follows.
    fn present(&mut self) -> Option<bool> {
        self.bool()
    }

    fn digest(&mut self) -> Option<Digest> {
        Some(Digest::from_bytes(self.take(DIGEST)?.try_into().ok()?))
    }

    /// One [`Input`] as [`Writer::input`] wrote it.
    fn input(&mut self) -> Option<Input> {
        Some(match self.u8()? {
            0 => Input::Absent,
            1 => Input::File(self.digest()?),
            2 => Input::Dir(self.digest()?),
            3 => Input::Unreadable,
            _ => return None,
        })
    }

    /// A count of items that follow, each at least `item` bytes encoded. A
    /// count whose items cannot fit in the bytes that remain is an error
    /// before anything is allocated for it. So a hostile count reserves at
    /// most the items the file could hold, never `n` items of the decoded
    /// type's size for an `n` that only fits as single bytes.
    fn count(&mut self, item: usize) -> Option<usize> {
        let n = usize::try_from(self.u32()?).ok()?;
        (n.checked_mul(item)? <= self.bytes.len()).then_some(n)
    }

    fn str(&mut self) -> Option<&'a str> {
        std::str::from_utf8(self.bytes()?).ok()
    }

    /// A `u32` length and that many bytes.
    fn bytes(&mut self) -> Option<&'a [u8]> {
        let len = usize::try_from(self.u32()?).ok()?;
        self.take(len)
    }

    fn string(&mut self) -> Option<String> {
        self.str().map(str::to_owned)
    }

    /// An erring file's first error, or `None` inside `Some` where none was
    /// written.
    fn first_error(&mut self) -> Option<Option<FirstError>> {
        if !self.present()? {
            return Some(None);
        }
        let code = if self.present()? {
            Some(self.string()?)
        } else {
            None
        };
        let start = self.u32()?;
        // A message written by another tool may hold a line break, and a
        // warning line must not.
        let message = crate::index::one_line(self.str()?);
        Some(Some(FirstError {
            code,
            start,
            message,
        }))
    }

    /// A file's error counts, each a key and its count.
    fn error_counts(&mut self) -> Option<Vec<(String, u32)>> {
        let n = self.count(least::ERROR_COUNT)?;
        let mut counts = Vec::with_capacity(n);
        for _ in 0..n {
            counts.push((self.string()?, self.u32()?));
        }
        Some(counts)
    }

    fn strings(&mut self) -> Option<Vec<String>> {
        let n = self.count(least::STR)?;
        let mut values = Vec::with_capacity(n);
        for _ in 0..n {
            values.push(self.string()?);
        }
        Some(values)
    }

    /// A list of strings, each one allocation, as [`Self::strings`] reads it.
    fn shared_strings(&mut self) -> Option<Vec<Arc<str>>> {
        let n = self.count(least::STR)?;
        let mut values = Vec::with_capacity(n);
        for _ in 0..n {
            values.push(Arc::from(self.str()?));
        }
        Some(values)
    }

    /// The next path, shared with every other read of it.
    fn shared_path(&mut self) -> Option<Arc<Path>> {
        let at = usize::try_from(self.u32()?).ok()?;
        self.paths.get(at).cloned()
    }

    fn path(&mut self) -> Option<PathBuf> {
        let at = usize::try_from(self.u32()?).ok()?;
        self.paths.get(at).map(|path| path.to_path_buf())
    }

    fn span(&mut self) -> Option<(BytePos, BytePos)> {
        let start = self.u32()?;
        let end = self.u32()?;
        (start <= end).then_some((start, end))
    }

    /// A span with its source id.
    fn whole_span(&mut self) -> Option<Span> {
        let file = SourceId::from_raw(self.u32()?);
        let (start, end) = self.span()?;
        Some(Span::new(file, start, end))
    }

    fn paths(&mut self) -> Option<Vec<PathBuf>> {
        let n = self.count(least::PATH)?;
        let mut paths = Vec::with_capacity(n);
        for _ in 0..n {
            paths.push(self.path()?);
        }
        Some(paths)
    }

    fn lender(&mut self) -> Option<Lender> {
        let entry = self.path()?;
        let declaring = self.paths()?;
        let reads = self.paths()?;
        let requiring = self.paths()?;
        let dir = self.path()?;
        let n = self.count(least::DECLARED)?;
        let mut sites = Vec::with_capacity(n);
        for _ in 0..n {
            sites.push(self.declared()?);
        }
        Some(Lender::stored(
            entry, declaring, reads, requiring, dir, &sites,
        ))
    }

    fn declared(&mut self) -> Option<Declared> {
        let base_dir = self.path()?;
        let kind = match self.u8()? {
            0 => {
                let prefix = self.string()?;
                let literal = self.whole_span()?;
                let n = self.count(least::ROOT)?;
                let mut roots = Vec::with_capacity(n);
                for _ in 0..n {
                    let root = self.string()?;
                    roots.push((root, self.whole_span()?));
                }
                SiteKind::Prefix {
                    prefix,
                    literal,
                    roots,
                }
            }
            1 => {
                let prefix = if self.present()? {
                    let prefix = self.string()?;
                    Some((prefix, self.whole_span()?))
                } else {
                    None
                };
                let glob = self.string()?;
                SiteKind::Discover {
                    prefix,
                    glob,
                    literal: self.whole_span()?,
                }
            }
            2 => SiteKind::NoPrefix {
                literal: self.whole_span()?,
            },
            _ => return None,
        };
        let span = self.whole_span()?;
        let n = self.count(least::KEY)?;
        let mut keys = Vec::with_capacity(n);
        for _ in 0..n {
            keys.push(Key {
                name: self.string()?,
                span: self.whole_span()?,
                removal: self.whole_span()?,
                value: self.bool()?,
            });
        }
        let listed = self.bool()?;
        let route_path = if self.present()? {
            Some(RoutePathKey {
                text: self.string()?,
                value: self.whole_span()?,
                span: self.whole_span()?,
                removal: self.whole_span()?,
            })
        } else {
            None
        };
        Some(Declared {
            base_dir,
            kind,
            span,
            keys,
            listed,
            route_path,
        })
    }

    fn at(&mut self) -> Option<NamePlace> {
        Some(NamePlace {
            line: self.u32()?,
            utf8: self.u32()?,
            utf16: self.u32()?,
            utf32: self.u32()?,
        })
    }

    fn site(&mut self) -> Option<Site> {
        let path = self.shared_path()?;
        let (start, end) = self.span()?;
        Some(Site { path, start, end })
    }

    fn occurrence(&mut self) -> Option<Occurrence> {
        let symbol = Arc::from(self.str()?);
        let site = self.site()?;
        let caller = if self.present()? {
            Some(Arc::from(self.string()?))
        } else {
            None
        };
        Some(Occurrence {
            symbol,
            site,
            caller,
        })
    }

    fn occurrences(&mut self) -> Option<Vec<Occurrence>> {
        let n = self.count(least::OCCURRENCE)?;
        let mut values = Vec::with_capacity(n);
        for _ in 0..n {
            values.push(self.occurrence()?);
        }
        Some(values)
    }

    fn declaration(&mut self) -> Option<Declaration> {
        let symbol = Arc::from(self.str()?);
        let kind = kind_of(self.u8()?)?;
        let site = self.site()?;
        let visibility = visibility_of(self.u8()?)?;
        let supertypes = self.strings()?;
        let construction = if self.present()? {
            let is_abstract = self.bool()?;
            let parameters = if self.present()? {
                Some(usize::try_from(self.u64()?).ok()?)
            } else {
                None
            };
            Some(Construction {
                is_abstract,
                parameters,
            })
        } else {
            None
        };
        let n = self.count(least::PARAMETER)?;
        let mut parameters = Vec::with_capacity(n);
        for _ in 0..n {
            parameters.push(Parameter {
                name: self.string()?,
                takes_a_string: self.bool()?,
            });
        }
        let routes = self.strings()?;
        let test = self.bool()?;
        let serves = Features::from_bits(self.u8()?);
        let attributed = self.bool()?;
        let extent = if self.present()? {
            Some(self.span()?)
        } else {
            None
        };
        Some(Declaration {
            symbol,
            kind,
            site,
            visibility,
            supertypes,
            construction,
            parameters,
            routes,
            test,
            serves,
            attributed,
            extent,
        })
    }

    fn indexed(&mut self) -> Option<Indexed> {
        let content = self.digest()?;
        let stamp = if self.present()? {
            Some(Stamp {
                size: self.u64()?,
                modified: self.u64()?,
            })
        } else {
            None
        };
        let n = self.count(least::ROW)?;
        let mut rows = Vec::with_capacity(n);
        for _ in 0..n {
            rows.push(Row {
                symbol: self.string()?,
                kind: *ROW_KINDS.get(usize::from(self.u8()?))?,
                visibility: visibility_of(self.u8()?)?,
                text: self.digest()?,
                attributes: self.digest()?,
            });
        }
        let rows = Rows::from_rows(rows)?;
        let uses = if self.present()? {
            let used = self.shared_strings()?;
            let missed = self.shared_strings()?;
            let sorted = |names: &[Arc<str>]| names.windows(2).all(|pair| pair[0] < pair[1]);
            if !sorted(&used) || !sorted(&missed) {
                return None;
            }
            Some(LookedUp { used, missed })
        } else {
            None
        };
        let entry = self.path()?;
        let n = self.count(least::DECLARATION)?;
        let mut decls = Vec::with_capacity(n);
        for _ in 0..n {
            decls.push(self.declaration()?);
        }
        let mut places = Vec::with_capacity(n);
        for _ in 0..n {
            places.push([self.at()?, self.at()?]);
        }
        let names = names_of(&decls);
        let occurrences = self.occurrences()?;
        let n = self.count(least::NAMED_SITE)?;
        let mut imports = Vec::with_capacity(n);
        for _ in 0..n {
            imports.push(Import {
                symbol: self.string()?,
                site: self.site()?,
            });
        }
        let n = self.count(least::NAMED_SITE)?;
        let mut mentions = Vec::with_capacity(n);
        for _ in 0..n {
            mentions.push(Mention {
                symbol: self.string()?,
                site: self.site()?,
            });
        }
        let n = self.count(least::NAMED_SITE)?;
        let mut linked = Vec::with_capacity(n);
        for _ in 0..n {
            linked.push(Linked {
                target: self.path()?,
                site: self.site()?,
            });
        }
        let n = self.count(least::INPUT)?;
        let mut docs = Vec::with_capacity(n);
        for _ in 0..n {
            docs.push((self.path()?, self.input()?));
        }
        let requests = self.occurrences()?;
        let unfollowed = self.occurrences()?;
        let constructs = self.occurrences()?;
        let written = self.shared_strings()?;
        let n = self.count(least::SPAN)?;
        let mut queries = Vec::with_capacity(n);
        for _ in 0..n {
            queries.push(self.span()?);
        }
        let sole = match self.u8()? {
            0 => None,
            tag => Some(kind_of(tag - 1)?),
        };
        Some(Indexed {
            decls,
            places,
            names,
            occurrences,
            imports,
            mentions,
            linked,
            docs,
            requests,
            unfollowed,
            constructs,
            written,
            queries,
            sole,
            errors: self.bool()?,
            broken: self.bool()?,
            first_error: self.first_error()?,
            error_counts: self.error_counts()?,
            rows,
            uses,
            content,
            stamp,
            from_buffer: false,
            entry,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A survey's lenders, written into an index file and read back, are the lenders the survey
    /// found: the same entry, files, folder and declarations, and a map with the same prefixes.
    #[test]
    fn the_surveys_lenders_decode_as_they_were_encoded() {
        let dir = nvs_repo::scratch("lsp-disk-index-lenders");
        for folder in ["public", "src", "vendor/pkg/src"] {
            std::fs::create_dir_all(dir.join(folder)).expect("make the fixture's folders");
        }
        let write = |name: &str, text: &str| {
            std::fs::write(dir.join(name), text).expect("write the fixture");
        };
        write(
            "public/a.nvs",
            "<?nvs\nrequire 'boot.nvs';\n\nuse Shop\\Item;\n\nnew Item();\n",
        );
        write(
            "public/boot.nvs",
            "<?nvs\nautoload('../src', {prefix: 'Shop', code: true, routes: true});\n",
        );
        write(
            "public/b.nvs",
            "<?nvs\nautoload('../vendor/*/src', {prefix: 'Lib', code: true});\n",
        );
        write("src/Item.nvs", "<?nvs\nnamespace Shop;\n\nclass Item {}\n");
        write(
            "vendor/pkg/src/Tool.nvs",
            "<?nvs\nnamespace Lib\\pkg;\n\nclass Tool {}\n",
        );
        let mut documents = crate::Documents::new();
        documents.survey(crate::CheckScope::Workspace, Some(&dir));
        let found = documents.lenders();
        assert!(found.len() >= 2, "both programs lend a map: {found:?}");

        let stamp = Digest::from_bytes([7; DIGEST]);
        let root = nvs_diagnostics::canonical_key(&dir);
        let bytes = encode(
            std::iter::empty::<(&PathBuf, &Indexed)>(),
            std::iter::empty(),
            std::iter::empty(),
            std::iter::empty(),
            Some(found),
            stamp,
            &root,
        )
        .expect("the fixture's paths are UTF-8");
        let read = decode(&bytes.to_bytes(), stamp, &root)
            .and_then(|saved| saved.lenders)
            .expect("the file decodes with its lenders");
        assert_eq!(read.len(), found.len());
        for (read, found) in read.iter().zip(found) {
            assert_eq!(read.entry(), found.entry());
            assert_eq!(read.declaring(), found.declaring());
            assert_eq!(read.reads(), found.reads());
            assert_eq!(read.requiring(), found.requiring());
            assert_eq!(read.dir(), found.dir());
            assert_eq!(
                format!("{:?}", read.sites()),
                format!("{:?}", found.sites())
            );
            assert_eq!(read.map().prefixes(), found.map().prefixes());
        }

        let without = encode(
            std::iter::empty::<(&PathBuf, &Indexed)>(),
            std::iter::empty(),
            std::iter::empty(),
            std::iter::empty(),
            None,
            stamp,
            &root,
        )
        .expect("an empty index encodes");
        assert!(
            decode(&without.to_bytes(), stamp, &root).is_some_and(|saved| saved.lenders.is_none()),
            "a file written with no survey has no lenders"
        );
    }

    /// A path that is not UTF-8, on this platform's own terms.
    #[cfg(unix)]
    fn not_utf8(dir: &Path) -> PathBuf {
        use std::os::unix::ffi::OsStrExt;
        dir.join(std::ffi::OsStr::from_bytes(b"caf\xff.nvs"))
    }

    /// A path that is not UTF-8, on this platform's own terms: a lone surrogate.
    #[cfg(windows)]
    fn not_utf8(dir: &Path) -> PathBuf {
        use std::os::windows::ffi::OsStringExt;
        dir.join(std::ffi::OsString::from_wide(&[
            u16::from(b'c'),
            0xD800,
            u16::from(b'.'),
            u16::from(b'n'),
        ]))
    }

    /// One path that is not UTF-8, as an entry, as a read and as the root, is
    /// written into the index file and read back as it was, beside a path
    /// that is UTF-8.
    #[test]
    fn an_index_with_a_path_that_is_not_utf8_is_saved() {
        let dir = PathBuf::from(if cfg!(windows) { r"C:\shop" } else { "/shop" });
        let odd = not_utf8(&dir);
        assert!(odd.to_str().is_none(), "the fixture is not UTF-8: {odd:?}");
        let plain = dir.join("Cart.nvs");
        let stamp = Digest::from_bytes([7; DIGEST]);
        for root in [dir.clone(), odd.clone()] {
            let reads = [
                (odd.clone(), vec![plain.clone(), odd.clone()]),
                (plain.clone(), vec![odd.clone()]),
            ];
            let bytes = encode(
                std::iter::empty::<(&PathBuf, &Indexed)>(),
                reads.iter().map(|(entry, read)| (entry, read)),
                std::iter::empty(),
                std::iter::empty(),
                None,
                stamp,
                &root,
            )
            .expect("a path that is not UTF-8 is written");
            let saved = decode(&bytes.to_bytes(), stamp, &root).expect("the file reads back");
            assert_eq!(saved.reads, reads.to_vec(), "under the root {root:?}");
        }
    }
}
