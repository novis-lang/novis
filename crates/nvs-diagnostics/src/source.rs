//! The source map: every file the compiler has read, addressable by [`SourceId`].

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

use crate::span::{BytePos, SourceId, Span};

/// How a column is counted, which LSP 3.17 calls a `PositionEncodingKind`.
///
/// A server negotiates `Utf8` or `Utf16` and nothing else
/// (`rule:ide/positions-have-one-home`). `Utf32` is here because it is what
/// [`SourceFile::line_col`] already counts, so one conversion inverts every
/// column this crate hands out rather than most of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionEncoding {
    /// Columns are byte offsets into the line.
    Utf8,
    /// Columns are UTF-16 code units, which is what VS Code sends.
    Utf16,
    /// Columns are `char`s — Unicode scalar values.
    Utf32,
}

impl PositionEncoding {
    /// How many columns `ch` occupies in this encoding, which is never zero.
    const fn width(self, ch: char) -> usize {
        match self {
            Self::Utf8 => ch.len_utf8(),
            Self::Utf16 => ch.len_utf16(),
            Self::Utf32 => 1,
        }
    }
}

/// A file's size and modification time, read just before its text.
///
/// A text kept with the stamp its file had is that file's text while the file
/// still has that stamp. A file written twice within one tick of the file
/// system's clock with the same size keeps its stamp, so a caller that keeps
/// texts also needs to learn of a change another way, such as a watcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    len: u64,
    modified: SystemTime,
}

impl Stamp {
    /// The stamp of a file of `len` bytes modified at `modified`, for a caller
    /// that took both from one `stat`.
    #[must_use]
    pub const fn new(modified: SystemTime, len: u64) -> Self {
        Self { len, modified }
    }

    /// The file's modification time.
    #[must_use]
    pub const fn modified(&self) -> SystemTime {
        self.modified
    }

    /// The file's size in bytes.
    #[must_use]
    pub const fn size(&self) -> u64 {
        self.len
    }

    /// The stamp of the file at `path` now, where its metadata has a
    /// modification time.
    #[must_use]
    pub fn of(path: &Path) -> Option<Self> {
        Self::of_metadata(&std::fs::metadata(path).ok()?)
    }

    /// The stamp `meta` gives, where it has a modification time. A caller that
    /// takes `meta` from an open handle before it reads the file gets a stamp
    /// that is never newer than the bytes it reads.
    #[must_use]
    pub fn of_metadata(meta: &std::fs::Metadata) -> Option<Self> {
        Some(Self {
            len: meta.len(),
            modified: meta.modified().ok()?,
        })
    }
}

/// The texts a caller already read, which a [`SourceMap`] takes in place of a
/// read of the disk ([`SourceMap::know`]).
pub trait Known: Send + Sync + std::fmt::Debug {
    /// The text of the file loaded at `path`, whose [`canonical_key`] is
    /// `key`, with the stamp it was read at and its BLAKE3 hash, where that
    /// text is still the file's. The hash becomes the loaded file's
    /// [`SourceFile::text_hash`], so a kept text is hashed once, when it is
    /// kept, and not at each load.
    fn text(&self, path: &Path, key: &Path) -> Option<(String, Stamp, [u8; 32])>;
}

/// One source file, with a precomputed line index.
#[derive(Debug)]
pub struct SourceFile {
    id: SourceId,
    name: String,
    path: Option<PathBuf>,
    text: String,
    /// Byte offset of the first character of each line. Always starts with 0,
    /// so `line_starts.len()` is the number of lines.
    line_starts: Vec<BytePos>,
    /// The file's stamp just before its text was read, in a map that keeps
    /// texts ([`SourceMap::know`]). `None` for every other file.
    stamp: Option<Stamp>,
    /// The file's [`canonical_key`], where the map was given it or resolved it
    /// while it loaded the file ([`SourceMap::load_keyed`]). A reader that keys
    /// files by path reads this before it resolves the path again. It costs
    /// one path per file loaded with a key.
    key: Option<PathBuf>,
    /// Whether the text was read from the disk, directly or as a text the
    /// caller kept ([`SourceMap::know`]). Then the file exists, and its
    /// [`key`](Self::key) is the path the disk resolves it to.
    on_disk: bool,
    /// The BLAKE3 hash of [`text`](Self::text), once a reader asked for it
    /// ([`text_hash`](Self::text_hash)). The text never changes, so the hash
    /// is taken at most once per file. **What it spends:** 36 bytes per file.
    hash: OnceLock<[u8; 32]>,
}

impl SourceFile {
    /// Every constructor in [`SourceMap`] rejects text longer than
    /// [`MAX_SOURCE_LEN`] before calling this, which is what makes the offset
    /// arithmetic below infallible.
    fn new(id: SourceId, name: String, path: Option<PathBuf>, text: String) -> Self {
        debug_assert!(text.len() <= MAX_SOURCE_LEN);
        // The lines are counted first, so the index is one allocation of exactly
        // its length and never regrows. A guess from the text's length regrew
        // several times for a file of short lines.
        let lines = text.bytes().filter(|&b| b == b'\n').count();
        let mut line_starts = Vec::with_capacity(lines + 1);
        line_starts.push(0);
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "text.len() <= u32::MAX is enforced by both callers"
                )]
                line_starts.push(i as u32 + 1);
            }
        }
        Self {
            id,
            name,
            path,
            text,
            line_starts,
            stamp: None,
            key: None,
            on_disk: false,
            hash: OnceLock::new(),
        }
    }

    /// This file's id.
    #[must_use]
    pub const fn id(&self) -> SourceId {
        self.id
    }

    /// Display name, as it should appear in diagnostics.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The path this file was read from, if it came from disk.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The full text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The BLAKE3 hash of [`text`](Self::text). The first call hashes the
    /// text, counted as one [`crate::work::Kind::Hashed`], and every later
    /// call returns the same bytes without hashing.
    #[must_use]
    pub fn text_hash(&self) -> [u8; 32] {
        *self.hash.get_or_init(|| {
            crate::work::count(crate::work::Kind::Hashed);
            *blake3::hash(self.text.as_bytes()).as_bytes()
        })
    }

    /// The file's stamp when its text was read, in a map that keeps texts.
    #[must_use]
    pub const fn stamp(&self) -> Option<Stamp> {
        self.stamp
    }

    /// The file's [`canonical_key`], where the map that loaded it already had
    /// it. `None` means the key was never resolved, not that it has none.
    #[must_use]
    pub fn key(&self) -> Option<&Path> {
        self.key.as_deref()
    }

    /// The kept [`key`](Self::key) of a file read from the disk. It is the
    /// path `std::fs::canonicalize` gives for the file. `None` for a file
    /// whose text came from an editor's buffer, a bundle or the caller.
    #[must_use]
    pub fn disk_key(&self) -> Option<&Path> {
        self.key.as_deref().filter(|_| self.on_disk)
    }

    /// The file's [`canonical_key`]: the kept [`key`](Self::key), else its
    /// path resolved now. `None` for a file with no path.
    #[must_use]
    pub fn canonical(&self) -> Option<std::borrow::Cow<'_, Path>> {
        match (&self.key, &self.path) {
            (Some(key), _) => Some(std::borrow::Cow::Borrowed(key)),
            (None, Some(path)) => Some(std::borrow::Cow::Owned(canonical_key(path))),
            (None, None) => None,
        }
    }

    /// Number of lines. A file always has at least one line, even when empty.
    #[must_use]
    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// The 0-based line containing `pos`.
    ///
    /// An offset at or past the end of the file is clamped to the last line, so
    /// diagnostics about a truncated file still render somewhere sensible.
    #[must_use]
    pub fn line_index(&self, pos: BytePos) -> usize {
        match self.line_starts.binary_search(&pos) {
            Ok(exact) => exact,
            // `Err(i)` is the insertion point, so the containing line is i - 1.
            // i is never 0 because line_starts[0] == 0 and pos >= 0.
            Err(i) => i - 1,
        }
    }

    /// The 0-based line and column of `pos`, counted in `encoding`.
    ///
    /// The inverse of [`offset_of`](Self::offset_of), and the direction a
    /// language server converts in when it answers with a position rather than
    /// being asked about one. [`line_col`](Self::line_col) and
    /// [`utf16_col`](Self::utf16_col) are this walk with the encoding written
    /// into the name, because a diagnostic asks for one of them by name; a
    /// caller that negotiated its encoding passes it as a value instead
    /// (`rule:ide/positions-have-one-home`).
    #[must_use]
    pub fn line_col_in(&self, pos: BytePos, encoding: PositionEncoding) -> (usize, usize) {
        let line = self.line_index(pos);
        let line_start = self.line_starts[line] as usize;
        let upto = &self.text[line_start..(pos as usize).min(self.text.len())];
        (line, upto.chars().map(|ch| encoding.width(ch)).sum())
    }

    /// [`line_col_in`](Self::line_col_in) for every offset in `positions`,
    /// answered in the order they were given.
    ///
    /// One sweep over the text in offset order, so a caller asking about every
    /// node of a tree pays O(text + n log n) rather than one scan from the
    /// line's start per offset — which on a file written as one long line is
    /// the square of that line's length. Each answer equals `line_col_in`'s.
    #[must_use]
    pub fn line_cols_in(
        &self,
        positions: &[BytePos],
        encoding: PositionEncoding,
    ) -> Vec<(usize, usize)> {
        let mut order: Vec<usize> = (0..positions.len()).collect();
        // Equal offsets have equal answers, so their order does not matter, and
        // this sort allocates nothing.
        order.sort_unstable_by_key(|&i| positions[i]);
        let mut out = vec![(0, 0); positions.len()];
        let (mut line, mut at, mut col) = (0, 0, 0);
        for i in order {
            let pos = (positions[i] as usize).min(self.text.len());
            while let Some(&start) = self.line_starts.get(line + 1) {
                if start as usize > pos {
                    break;
                }
                line += 1;
                at = start as usize;
                col = 0;
            }
            col += self.text[at..pos]
                .chars()
                .map(|ch| encoding.width(ch))
                .sum::<usize>();
            at = pos;
            out[i] = (line, col);
        }
        out
    }

    /// The 0-based line and *character* column of `pos`.
    ///
    /// The column counts `char`s, not bytes, so a diagnostic on a line
    /// containing multi-byte UTF-8 points at the right place.
    #[must_use]
    pub fn line_col(&self, pos: BytePos) -> (usize, usize) {
        self.line_col_in(pos, PositionEncoding::Utf32)
    }

    /// The 0-based line and *UTF-16 code unit* column of `pos`, which is the
    /// position an LSP client speaking `utf-16` sends and expects.
    ///
    /// This is not [`line_col`](Self::line_col) with a different name: that one
    /// counts `char`s, so it agrees here on a `ß` — one `char`, one code unit,
    /// two bytes — and disagrees on anything outside the basic multilingual
    /// plane, where one `char` is a surrogate pair and counts twice.
    #[must_use]
    pub fn utf16_col(&self, pos: BytePos) -> (usize, usize) {
        self.line_col_in(pos, PositionEncoding::Utf16)
    }

    /// The text of a 0-based line, without its trailing newline.
    ///
    /// Returns `None` if `line` is out of range.
    #[must_use]
    pub fn line_text(&self, line: usize) -> Option<&str> {
        let start = *self.line_starts.get(line)? as usize;
        let end = self
            .line_starts
            .get(line + 1)
            .map_or(self.text.len(), |&e| e as usize);
        Some(self.text[start..end].trim_end_matches(['\n', '\r']))
    }

    /// The byte offset of a 0-based `line` and `col`, where `col` is counted in
    /// `encoding` — the inverse of [`line_col`](Self::line_col) under
    /// [`Utf32`](PositionEncoding::Utf32) and of
    /// [`utf16_col`](Self::utf16_col) under [`Utf16`](PositionEncoding::Utf16).
    ///
    /// A position that does not name a boundary is clamped rather than refused,
    /// because it arrives from an editor whose buffer can be a keystroke ahead
    /// of this one: a line past the last is the end of the file, a column past
    /// its line's content is the end of that content — before the line
    /// terminator, so a CRLF document answers what an LF one does — and a
    /// column falling inside a character is that character's start.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "every offset here is within text.len() <= MAX_SOURCE_LEN"
    )]
    pub fn offset_of(&self, line: usize, col: usize, encoding: PositionEncoding) -> BytePos {
        let Some(line_text) = self.line_text(line) else {
            return self.text.len() as BytePos;
        };
        let start = self.line_starts[line] as usize;
        (start + column_offset(line_text, col, encoding)) as BytePos
    }

    /// [`offset_of`](Self::offset_of) over a text that is not a loaded file,
    /// such as an open document a range edit is applied to. It walks the text
    /// to the line once and builds no line table, so one edit costs one pass
    /// over the lines before it.
    #[must_use]
    pub fn offset_in(text: &str, line: usize, col: usize, encoding: PositionEncoding) -> usize {
        let mut start = 0;
        for _ in 0..line {
            match text[start..].find('\n') {
                Some(at) => start += at + 1,
                None => return text.len(),
            }
        }
        let end = text[start..].find('\n').map_or(text.len(), |at| start + at);
        let line_text = text[start..end].trim_end_matches(['\n', '\r']);
        start + column_offset(line_text, col, encoding)
    }

    /// The byte offset at which a 0-based line begins.
    #[must_use]
    pub fn line_start(&self, line: usize) -> Option<BytePos> {
        self.line_starts.get(line).copied()
    }

    /// The source text a span covers.
    ///
    /// Returns `None` if the span belongs to another file or runs out of bounds.
    #[must_use]
    pub fn span_text(&self, span: Span) -> Option<&str> {
        if span.file != self.id {
            return None;
        }
        self.text.get(span.range())
    }

    /// The source text `span` covers with every byte of `concealed` on it
    /// replaced by [`MASK`], one per character, so a column still names the same
    /// character. A string's opening and closing quote stay, so the text still
    /// reads as code. A range of another file conceals nothing. `""` for a span
    /// of another file or one out of bounds, as [`span_text`] gives.
    ///
    /// Every tool that prints source text a `secret` can be written in reads it
    /// here (`rule:security/redaction-reaches-the-tools-own-renderings`).
    #[must_use]
    pub fn shown_text(&self, span: Span, concealed: &[Span]) -> std::borrow::Cow<'_, str> {
        let text = span_text(self, span);
        let hidden = self.hidden_ranges(span, concealed);
        if hidden.is_empty() {
            return std::borrow::Cow::Borrowed(text);
        }
        let start = span.start as usize;
        std::borrow::Cow::Owned(
            text.char_indices()
                .map(|(at, ch)| {
                    if hidden.iter().any(|range| range.contains(&(start + at))) {
                        MASK
                    } else {
                        ch
                    }
                })
                .collect(),
        )
    }

    /// A copy of this file with every byte of `concealed` replaced by [`MASK`],
    /// or `None` when no range is in this file. The copy keeps this file's id
    /// and its length, so a span of this file names the same place in it. A
    /// character of several bytes is therefore several masks. A line feed stays.
    ///
    /// For a tool that renders a whole file's declarations, so no part of it can
    /// read the text of a `secret`.
    #[must_use]
    pub fn masked(&self, concealed: &[Span]) -> Option<Self> {
        let whole = Span::new(self.id, 0, u32::try_from(self.text.len()).ok()?);
        let hidden = self.hidden_ranges(whole, concealed);
        if hidden.is_empty() {
            return None;
        }
        let mut copy = String::with_capacity(self.text.len());
        for (at, ch) in self.text.char_indices() {
            if ch != '\n' && hidden.iter().any(|range| range.contains(&at)) {
                copy.extend(std::iter::repeat_n(MASK, ch.len_utf8()));
            } else {
                copy.push(ch);
            }
        }
        Some(Self::new(
            self.id,
            self.name.clone(),
            self.path.clone(),
            copy,
        ))
    }

    /// The byte ranges of `concealed` that touch `span`, each without the
    /// quotes around it.
    fn hidden_ranges(&self, span: Span, concealed: &[Span]) -> Vec<std::ops::Range<usize>> {
        let quote = |at: usize| matches!(self.text.as_bytes().get(at), Some(b'"' | b'\''));
        concealed
            .iter()
            .filter(|hidden| {
                hidden.file == self.id
                    && span.file == self.id
                    && hidden.start < span.end
                    && span.start < hidden.end
            })
            .map(|hidden| {
                let (lo, hi) = (hidden.start as usize, hidden.end as usize);
                let from = if quote(lo) { lo + 1 } else { lo };
                let to = if hi > lo + 1 && quote(hi - 1) {
                    hi - 1
                } else {
                    hi
                };
                from..to
            })
            .collect()
    }

    /// A copy of this file in which `text`, written at `at`, is the only code:
    /// every byte before it is blank, after a first line of `#!` that opens
    /// the lexer in code mode (`rule:tooling/shebang-opens-code-mode`), and
    /// nothing follows it. The copy keeps this file's id, so a span its parse
    /// gives names the offsets `text` has here — the same bytes in both files
    /// wherever `text` is this file's own text at `at`.
    ///
    /// Built for code written inside a string literal, which is parsed on its
    /// own and still reported where it was written
    /// (`rule:attributes/a-deprecation-names-its-replacement-as-code`). `None`
    /// when `at` leaves no room for the first line.
    #[must_use]
    pub fn code_at(&self, at: BytePos, text: &str) -> Option<Self> {
        Self::code_in(self.id, &self.name, at, text)
    }

    /// [`Self::code_at`] for a file the caller holds only the id and the name of, such as a
    /// `package.toml` whose `[[restrict]]` entry writes code in a string
    /// (`rule:packaging/a-restriction-limits-where-a-declaration-is-used`). `None` when `at`
    /// leaves no room for the first line, or the copy would be longer than [`MAX_SOURCE_LEN`].
    #[must_use]
    pub fn code_in(id: SourceId, name: &str, at: BytePos, text: &str) -> Option<Self> {
        const LEAD: &str = "#!\n";
        let pad = (at as usize).checked_sub(LEAD.len())?;
        if LEAD.len() + pad + text.len() > MAX_SOURCE_LEN {
            return None;
        }
        let mut copy = String::with_capacity(LEAD.len() + pad + text.len());
        copy.push_str(LEAD);
        copy.extend(std::iter::repeat_n(' ', pad));
        copy.push_str(text);
        Some(Self::new(id, name.to_owned(), None, copy))
    }
}

/// The byte offset in `line_text`, a line without its terminator, of column
/// `col` counted in `encoding`. A column past the line's content is its end,
/// and a column inside a character is that character's start.
fn column_offset(line_text: &str, col: usize, encoding: PositionEncoding) -> usize {
    let mut units = 0usize;
    for (i, ch) in line_text.char_indices() {
        // A width is at least 1, so this also catches `units == col`.
        if units + encoding.width(ch) > col {
            return i;
        }
        units += encoding.width(ch);
    }
    line_text.len()
}

/// Every file the compiler has read.
///
/// Ids are indices, so lookup is a bounds check. The map only grows, which lets
/// spans stay valid for the whole compilation.
#[derive(Debug, Default)]
pub struct SourceMap {
    files: Vec<SourceFile>,
    /// Text that stands in for a path's bytes, keyed by [`canonical_key`].
    /// Empty for every batch compilation — see [`SourceMap::overlay`].
    overlays: HashMap<PathBuf, String>,
    /// Every path a load asked for and got no file from, in the order asked —
    /// see [`SourceMap::missed`].
    missed: Vec<PathBuf>,
    /// Every path that led through a link — see [`SourceMap::links`].
    links: Vec<Link>,
    /// Bytes no snippet prints — see [`SourceMap::conceal`].
    concealed: Vec<Span>,
    /// The ids a loaded path keeps across maps — see [`SourceMap::pinned`].
    pins: Option<Pins>,
    /// The id each path a load read got, keyed by the path as the load was
    /// given it — see [`SourceMap::loading_once`]. `None` for every other map.
    once: Option<HashMap<PathBuf, SourceId>>,
    /// The texts a caller already read — see [`SourceMap::know`].
    known: Option<Arc<dyn Known>>,
}

/// Which [`SourceId`] each file keeps from one [`SourceMap`] to the next.
///
/// An editor analyses the same files again on every keystroke, each time in a
/// new map, and keeps what an earlier analysis parsed. A parsed statement's
/// spans name its file by id, so a cached parse is only right in a map that
/// gives the file the same id. [`SourceMap::pinned`] is that map: a path in
/// this table loads at its pinned id, and a path that is not gets the next free
/// id and is added.
///
/// It costs one path and one id per file, and each map built from it holds one
/// empty file for every pinned id it does not load. A forgotten id is reused.
///
/// A copy shares the table of paths, and copies it only when it pins a path the
/// table does not have or forgets one. A language server's worker copies the
/// server's pins for each change, and loads only paths the server pinned, so
/// its copy is two counts and the free list. **Cost:** one `Arc` header per
/// table.
#[derive(Debug, Default, Clone)]
pub struct Pins {
    ids: Arc<HashMap<PathBuf, SourceId>>,
    /// One past the highest id ever pinned.
    next: u32,
    /// Ids whose path was forgotten, and which a new path takes first.
    free: Vec<SourceId>,
}

impl Pins {
    /// An empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The id `path` is pinned to, keyed by [`canonical_key`].
    #[must_use]
    pub fn get(&self, path: &Path) -> Option<SourceId> {
        self.ids.get(&canonical_key(path)).copied()
    }

    /// The id `key`, a path already under [`canonical_key`], is pinned to.
    /// It resolves no path.
    #[must_use]
    pub fn of_key(&self, key: &Path) -> Option<SourceId> {
        self.ids.get(key).copied()
    }

    /// Pins `key`, a path already under [`canonical_key`], to the next free id
    /// unless it is pinned already. Returns whether it was added. A map built
    /// from this table later loads the path at that id.
    pub fn pin_key(&mut self, key: &Path) -> bool {
        if self.ids.contains_key(key) {
            return false;
        }
        let id = self.free.pop().unwrap_or_else(|| {
            let at = self.next;
            self.next += 1;
            SourceId(at)
        });
        Arc::make_mut(&mut self.ids).insert(key.to_path_buf(), id);
        true
    }

    /// Unpins `path`, so a later path may take its id.
    pub fn forget(&mut self, path: &Path) {
        let key = canonical_key(path);
        if !self.ids.contains_key(&key) {
            return;
        }
        if let Some(id) = Arc::make_mut(&mut self.ids).remove(&key) {
            self.free.push(id);
        }
    }

    /// How many paths are pinned.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether no path is pinned.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

/// What a snippet prints for each character of a concealed literal.
pub const MASK: char = '*';

/// The source text `span` covers in `src`, or `""` for a span of another file
/// or one out of bounds. The callers that read a name from a node of a file
/// they parsed use this, since an empty name there is never a match.
#[must_use]
pub fn span_text(src: &SourceFile, span: Span) -> &str {
    src.span_text(span).unwrap_or_default()
}

/// The form a path is keyed and compared under, for a file that exists and for
/// one that does not.
///
/// `std::fs::canonicalize` where the path resolves. Where it does not, the
/// [`folder_key`]: the nearest folder that resolves, with the rest of the path
/// joined to it. That is the key the file had while it existed and the key it
/// gets once it is created. So a read recorded before a file was deleted, or
/// before it was written, is found under the key of the change that names it,
/// and a buffer for a file nobody has saved yet keeps its key once saved. On
/// Windows a resolved path carries `\\?\` and the case of its folders on disk,
/// so the path as written would be a second key for the same file.
///
/// One function because two would disagree the first time one was handed
/// `./b.nvs` and the other `/home/x/b.nvs`: `nvs-hir`'s graph walk
/// canonicalizes every `require` target before it loads it, so an overlay
/// registered under the path an editor sent would never be found. **Cost:**
/// one `canonicalize`, and for a path that does not resolve one more per
/// missing folder on the way.
#[must_use]
pub fn canonical_key(path: &Path) -> PathBuf {
    resolved_key(path).unwrap_or_else(|| folder_key(path))
}

/// The [`canonical_key`] of a path that does not resolve: the nearest folder
/// on its way that resolves, with the rest of the path joined to it, and the
/// path itself where no folder resolves.
///
/// A caller that has already learned the path does not resolve, from
/// [`resolved_key`], takes this for its key. Cost: one `canonicalize` per
/// missing folder on the way.
#[must_use]
pub fn folder_key(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut at = path;
    while let (Some(parent), Some(name)) = (at.parent(), at.file_name()) {
        rest.push(name);
        if parent.as_os_str().is_empty() {
            break;
        }
        if let Ok(mut key) = parent.canonicalize() {
            key.extend(rest.iter().rev());
            return key;
        }
        at = parent;
    }
    path.to_path_buf()
}

/// [`canonical_key`] where `path` resolves, and `None` where it does not.
///
/// A caller that keeps keys needs the difference: a path that resolved names
/// a file that exists, so its key moves only when that file or a folder on its
/// way moves. A path that did not resolve may be created later under another
/// key. On Linux and macOS an existing canonical path is its own key, so the
/// key alone does not tell the two apart.
#[must_use]
pub fn resolved_key(path: &Path) -> Option<PathBuf> {
    crate::work::count(crate::work::Kind::Resolved);
    path.canonicalize().ok()
}

/// `path` without the verbatim `\\?\` prefix a canonical Windows path carries,
/// which no reader is ever shown. A verbatim UNC path, `\\?\UNC\host\share`,
/// is the ordinary `\\host\share`. Every other platform has no such prefix, so
/// there the path is returned as it is. It is the name a person reads and never
/// a key: [`canonical_key`] stays verbatim, so file identity does not move.
#[must_use]
pub fn plain_path(path: &Path) -> std::borrow::Cow<'_, Path> {
    unverbatim(path, cfg!(windows))
}

/// [`plain_path`] with the platform as an argument, so its cases run everywhere.
fn unverbatim(path: &Path, windows: bool) -> std::borrow::Cow<'_, Path> {
    use std::borrow::Cow;
    let Some(rest) = windows
        .then(|| path.to_str().and_then(|text| text.strip_prefix(r"\\?\")))
        .flatten()
    else {
        return Cow::Borrowed(path);
    };
    match rest.strip_prefix(r"UNC\") {
        Some(share) => Cow::Owned(PathBuf::from(format!(r"\\{share}"))),
        None => Cow::Borrowed(Path::new(rest)),
    }
}

/// A path a compilation resolved through a symbolic link or a junction, and the path it found.
///
/// A program is keyed and read by the paths it found, so a link that names another folder later
/// moves none of them. Whoever reuses a compile resolves each link again ([`Self::holds`]).
/// **Cost:** two paths per path that leads through a link, and nothing for any other path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// The path the program led to, with the link in it.
    pub written: PathBuf,
    /// The canonical path it resolved to.
    pub found: PathBuf,
}

impl Link {
    /// The link `written` led through to its canonical path `found`, or `None` where `found` is
    /// `written` with its `.` and `..` steps folded.
    ///
    /// It asks the disk nothing. A path that differs for another reason, such as a relative one
    /// under a working directory that is itself a link, counts as a link, which costs one more
    /// resolve at a later start and is never wrong.
    #[must_use]
    pub fn crossed(written: &Path, found: &Path) -> Option<Self> {
        if written == found || crate::embedded::is_active() {
            return None;
        }
        let same = std::path::absolute(written).is_ok_and(|whole| {
            let mut folded = PathBuf::new();
            for part in plain_path(&whole).components() {
                match part {
                    std::path::Component::CurDir => {}
                    std::path::Component::ParentDir => {
                        folded.pop();
                    }
                    other => folded.push(other),
                }
            }
            let found = plain_path(found);
            if cfg!(windows) {
                folded.as_os_str().eq_ignore_ascii_case(found.as_os_str())
            } else {
                folded == *found
            }
        });
        (!same).then(|| Self {
            written: written.to_path_buf(),
            found: found.to_path_buf(),
        })
    }

    /// Whether the written path still resolves to the path it found. Cost: one `canonicalize`.
    #[must_use]
    pub fn holds(&self) -> bool {
        nvs_footprint::exists(&self.written);
        crate::work::count(crate::work::Kind::Resolved);
        self.written
            .canonicalize()
            .is_ok_and(|now| now == self.found)
    }
}

/// Largest source file Novis will load.
///
/// Spans use `u32` offsets; refusing oversized input at the boundary is what
/// makes every later cast infallible.
pub const MAX_SOURCE_LEN: usize = u32::MAX as usize;

impl SourceMap {
    /// An empty map.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The id the next file pushed will be given.
    fn next_id(&self) -> SourceId {
        SourceId(u32::try_from(self.files.len()).expect("too many source files"))
    }

    /// An empty map that loads each path in `pins` at its pinned id, and pins
    /// every other path it loads to the next free id.
    ///
    /// Every pinned id starts as an empty file with no path, so an id a
    /// [`load`](Self::load) never fills is still a valid lookup.
    /// [`take_pins`](Self::take_pins) returns the table with the new paths in
    /// it. [`add`](Self::add) pins nothing: a file with no path has nothing to
    /// be pinned by.
    #[must_use]
    pub fn pinned(pins: Pins) -> Self {
        let files = (0..pins.next)
            .map(|at| SourceFile::new(SourceId(at), String::new(), None, String::new()))
            .collect();
        Self {
            files,
            pins: Some(pins),
            ..Self::default()
        }
    }

    /// The table [`pinned`](Self::pinned) was given, with every path this map
    /// pinned since. The map loads like an unpinned one afterwards.
    pub fn take_pins(&mut self) -> Pins {
        self.pins.take().unwrap_or_default()
    }

    /// Makes each [`load`](Self::load) take a file's text from `known` where
    /// it has one, and read the disk only where it has none. An open buffer
    /// ([`overlay`](Self::overlay)) still comes first.
    ///
    /// Every file this map reads from the disk then records its [`Stamp`],
    /// taken just before the read, so the caller can keep the text. That is
    /// one `metadata` call per read, and a map without `known` makes none.
    pub fn know(&mut self, known: Arc<dyn Known>) {
        self.known = Some(known);
    }

    /// Drops what [`know`](Self::know) gave, so a map kept after its last
    /// load holds no copy of the caller's texts. A later load reads the disk.
    pub fn forget_known(&mut self) {
        self.known = None;
    }

    /// Adds the file `path` read as: at its pinned id when this map is pinned
    /// and that slot is still empty, and at the next id otherwise.
    ///
    /// `key` is `path`'s [`canonical_key`] where the caller resolved it
    /// already, so one read resolves its path once.
    fn place(&mut self, name: String, path: &Path, key: Option<PathBuf>, text: String) -> SourceId {
        let len = u32::try_from(self.files.len()).expect("too many source files");
        let mut key = key;
        let pinned = self.pins.as_mut().map(|pins| {
            let key = key.get_or_insert_with(|| canonical_key(path));
            if let Some(&id) = pins.ids.get(key.as_path()) {
                return id;
            }
            let id = pins.free.pop().unwrap_or_else(|| {
                let at = pins.next.max(len);
                pins.next = at + 1;
                SourceId(at)
            });
            Arc::make_mut(&mut pins.ids).insert(key.clone(), id);
            id
        });
        if let Some(id) = pinned {
            while self.files.len() <= id.index() {
                let at = self.next_id();
                self.files
                    .push(SourceFile::new(at, String::new(), None, String::new()));
            }
            if self.files[id.index()].path().is_none() {
                let mut file = SourceFile::new(id, name, Some(path.to_path_buf()), text);
                file.key = key;
                self.files[id.index()] = file;
                return id;
            }
        }
        let id = self.next_id();
        let mut file = SourceFile::new(id, name, Some(path.to_path_buf()), text);
        file.key = key;
        self.files.push(file);
        id
    }

    /// Overlays `text` on `path`, so every later [`load`](Self::load) of that
    /// file reads this text and never touches the disk.
    ///
    /// This is how an editor's unsaved buffer reaches the compiler
    /// (`rule:ide/an-open-document-is-its-own-entry-point`): the `require`
    /// graph is resolved exactly as `nvs check` resolves it, so a class edited
    /// in one tab and named in another has to be the class the *buffer*
    /// declares. The substitution lives here rather than in the language server
    /// because the walk that reads the graph loads by path and is the only
    /// thing that knows which paths a program reads.
    ///
    /// A batch compilation registers none and pays one emptiness check per
    /// file for the possibility.
    ///
    /// # Panics
    ///
    /// Panics if `text` exceeds [`MAX_SOURCE_LEN`], as [`add`](Self::add) does.
    pub fn overlay(&mut self, path: impl AsRef<Path>, text: impl Into<String>) {
        self.overlay_key(canonical_key(path.as_ref()), text);
    }

    /// [`overlay`](Self::overlay) for a path that is a [`canonical_key`]
    /// already, so it is not resolved again. A caller that overlays the same
    /// buffers on many maps resolves each buffer's path once.
    ///
    /// # Panics
    ///
    /// Panics if `text` exceeds [`MAX_SOURCE_LEN`], as [`add`](Self::add) does.
    pub fn overlay_key(&mut self, key: PathBuf, text: impl Into<String>) {
        let text = text.into();
        assert!(text.len() <= MAX_SOURCE_LEN, "source file exceeds 4 GiB");
        self.overlays.insert(key, text);
    }

    /// Adds a file with an explicit display name, for input not read from disk
    /// (a REPL line, a test fixture, generated code).
    ///
    /// # Panics
    ///
    /// Panics if `text` exceeds [`MAX_SOURCE_LEN`].
    pub fn add(&mut self, name: impl Into<String>, text: impl Into<String>) -> SourceId {
        let text = text.into();
        assert!(text.len() <= MAX_SOURCE_LEN, "source file exceeds 4 GiB");
        let id = self.next_id();
        self.files
            .push(SourceFile::new(id, name.into(), None, text));
        id
    }

    /// An empty map in which each path is read once: a second
    /// [`load`](Self::load) of a path an earlier load read returns the same
    /// id, and reads nothing.
    ///
    /// This is for a caller that walks many programs over one shared library,
    /// such as the search for the program that lends an `autoload` map
    /// (`nvs_hir::lenders`). The key is the path exactly as the load was given
    /// it, so a lookup resolves nothing. Two spellings of one file are read
    /// once each. A failed load is not kept. It costs one path and one id per
    /// file read, and every text read stays in the map until the map is
    /// dropped.
    #[must_use]
    pub fn loading_once() -> Self {
        Self::default().reading_once()
    }

    /// This map, from now on reading each path once, as a
    /// [`loading_once`](Self::loading_once) map does. A [`pinned`](Self::pinned)
    /// map keeps its pins, so a kept session's ids hold too.
    #[must_use]
    pub fn reading_once(mut self) -> Self {
        self.once = Some(HashMap::new());
        self
    }

    /// Whether this map loads each path at a pinned id ([`pinned`](Self::pinned)).
    #[must_use]
    pub const fn is_pinned(&self) -> bool {
        self.pins.is_some()
    }

    /// Adds a file another map already read, with its name, its path and its
    /// text, and reads nothing.
    ///
    /// `nvs check` checks a class file a second time, in a new map, once it
    /// has found the program that lends the file its `autoload` map. This keeps
    /// the text the first check read. It costs one copy of the text.
    pub fn adopt(&mut self, file: &SourceFile) -> SourceId {
        match file.path() {
            Some(path) => self.place(file.name().to_owned(), path, None, file.text().to_owned()),
            None => self.add(file.name(), file.text()),
        }
    }

    /// Adds a file the caller read from the disk itself: `name` is the name a
    /// diagnostic prints, `canonical` is the path's [`canonical_key`], and
    /// `text` is what the read found. Nothing is read again.
    ///
    /// A program's manifest reads and hashes every source file before a start
    /// that checks nothing, and those texts become that start's map, named as
    /// the start that wrote the manifest named them.
    ///
    /// # Panics
    ///
    /// Panics if `text` exceeds [`MAX_SOURCE_LEN`], as [`add`](Self::add) does.
    pub fn add_read(
        &mut self,
        name: impl Into<String>,
        canonical: &Path,
        text: impl Into<String>,
    ) -> SourceId {
        let text = text.into();
        assert!(text.len() <= MAX_SOURCE_LEN, "source file exceeds 4 GiB");
        let id = self.place(name.into(), canonical, Some(canonical.to_path_buf()), text);
        self.files[id.index()].on_disk = true;
        id
    }

    /// In a map made by [`loading_once`](Self::loading_once), makes the next
    /// [`load`](Self::load) of `path` read it again, under a new id.
    ///
    /// `nvs test` of a directory walks a generated entry to learn which file
    /// requires which, then compiles in the same map with a different entry
    /// text at the same path. The file the first load added stays in the map.
    pub fn forget(&mut self, path: &Path) {
        if let Some(once) = &mut self.once {
            once.remove(path);
        }
    }

    /// Reads a file from disk and adds it.
    ///
    /// In a map made by [`loading_once`](Self::loading_once), a path read
    /// before returns the id it got then.
    ///
    /// # Errors
    ///
    /// Returns any I/O error from reading the path, and
    /// [`io::ErrorKind::InvalidData`] if the file is not valid UTF-8 or exceeds
    /// [`MAX_SOURCE_LEN`].
    pub fn load(&mut self, path: impl AsRef<Path>) -> io::Result<SourceId> {
        self.load_with(path.as_ref(), None)
    }

    /// [`load`](Self::load) of a path that is already its own
    /// [`canonical_key`], such as one the `require` walk resolved. The file
    /// keeps the path as its [`SourceFile::key`], so no reader resolves it
    /// again.
    ///
    /// # Errors
    ///
    /// As [`load`](Self::load).
    pub fn load_keyed(&mut self, canonical: &Path) -> io::Result<SourceId> {
        self.load_with(canonical, Some(canonical.to_path_buf()))
    }

    /// [`load`](Self::load), with the path's key where the caller has it.
    fn load_with(&mut self, path: &Path, key: Option<PathBuf>) -> io::Result<SourceId> {
        let Some(once) = &self.once else {
            return self.read(path, key);
        };
        if let Some(&id) = once.get(path) {
            let file = &mut self.files[id.index()];
            if file.key.is_none() {
                file.key = key;
            }
            return Ok(id);
        }
        let id = self.read(path, key)?;
        if let Some(once) = &mut self.once {
            once.insert(path.to_path_buf(), id);
        }
        Ok(id)
    }

    /// [`load`](Self::load) without the check for a path read before.
    fn read(&mut self, path: &Path, key: Option<PathBuf>) -> io::Result<SourceId> {
        // An open buffer stands in for the file's bytes, and stands in front of
        // the embedded payload because the two can never answer for one path: a
        // bundled executable has no editor attached to it.
        // The key the overlay is looked up by is the key the file is pinned
        // under, so it is resolved once for both, and not at all where the
        // caller gave it.
        let key = key.or_else(|| {
            (!self.overlays.is_empty() || self.known.is_some()).then(|| canonical_key(path))
        });
        if let Some(key) = &key
            && let Some(text) = self.overlays.get(key).cloned()
        {
            let name = plain_path(path).display().to_string();
            return Ok(self.place(name, path, Some(key.clone()), text));
        }
        // A text the caller kept, while its file still has the stamp it was
        // read at, is the file's text, and no read of the disk is counted.
        if let Some(key) = &key
            && let Some((text, stamp, hash)) =
                self.known.as_ref().and_then(|known| known.text(path, key))
        {
            let name = plain_path(path).display().to_string();
            let id = self.place(name, path, Some(key.clone()), text);
            let file = &mut self.files[id.index()];
            file.stamp = Some(stamp);
            file.on_disk = true;
            file.hash = OnceLock::from(hash);
            return Ok(id);
        }
        // `rule:packaging/a-bundle-is-found-by-its-footer-before-argv-is-read`: inside a bundled executable the payload is the byte
        // source, and the name a diagnostic prints is the path the *build* saw
        // rather than the synthetic one this process resolves against.
        if let Some((name, text)) = crate::embedded::text(path) {
            return Ok(self.place(name.to_owned(), path, key, text.to_owned()));
        }
        crate::work::count(crate::work::Kind::Read);
        // Taken before the read, so a write after it moves the stamp.
        let stamp = self.known.as_ref().and_then(|_| Stamp::of(path));
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                self.note_missing(path);
                return Err(error);
            }
        };
        nvs_footprint::file(path);
        if text.len() > MAX_SOURCE_LEN {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "source file exceeds 4 GiB",
            ));
        }
        let name = plain_path(path).display().to_string();
        let id = self.place(name, path, key, text);
        let file = &mut self.files[id.index()];
        file.stamp = stamp;
        file.on_disk = true;
        Ok(id)
    }

    /// Looks up a file.
    ///
    /// # Panics
    ///
    /// Panics if the id did not come from this map. Ids are only produced by
    /// [`add`](Self::add) and [`load`](Self::load), so this is a bug, not input
    /// validation.
    #[must_use]
    pub fn file(&self, id: SourceId) -> &SourceFile {
        &self.files[id.index()]
    }

    /// Looks up a file, returning `None` for an unknown id.
    #[must_use]
    pub fn get(&self, id: SourceId) -> Option<&SourceFile> {
        self.files.get(id.index())
    }

    /// Every file, in insertion order.
    pub fn files(&self) -> impl ExactSizeIterator<Item = &SourceFile> {
        self.files.iter()
    }

    /// Records `spans` as bytes no snippet prints, which is how a `secret`
    /// literal stays out of a diagnostic
    /// (`rule:security/redaction-reaches-the-tools-own-renderings`).
    ///
    /// The compile path calls it once the checker has said which literals are
    /// `secret`, and [`shown_line`](Self::shown_line) applies it. It costs one
    /// [`Span`] per concealed literal, for as long as the map lives.
    pub fn conceal(&mut self, spans: impl IntoIterator<Item = Span>) {
        self.concealed.extend(spans);
    }

    /// Every span [`conceal`](Self::conceal) recorded, in the order it was given. A program's
    /// manifest stores them, so a start that checks nothing hides the same literals.
    #[must_use]
    pub fn concealed(&self) -> &[Span] {
        &self.concealed
    }

    /// Whether `span` touches a concealed byte. An empty span counts when it
    /// sits strictly inside a concealed range.
    #[must_use]
    pub fn is_concealed(&self, span: Span) -> bool {
        self.concealed.iter().any(|hidden| {
            hidden.file == span.file
                && span.start < hidden.end
                && if span.start < span.end {
                    hidden.start < span.end
                } else {
                    hidden.start < span.start
                }
        })
    }

    /// The text of `file`'s 0-based `line` as a snippet prints it: every
    /// concealed byte on it is [`MASK`], one per character, so a column still
    /// points at the same character. A string's opening and closing quote stay,
    /// so the line still reads as code.
    ///
    /// `None` when the map does not hold `file` or `line` is out of range.
    #[must_use]
    pub fn shown_line(&self, file: SourceId, line: usize) -> Option<std::borrow::Cow<'_, str>> {
        let source = self.get(file)?;
        let start = source.line_starts.get(line).copied()?;
        let len = u32::try_from(source.line_text(line)?.len()).ok()?;
        Some(source.shown_text(Span::new(file, start, start + len), &self.concealed))
    }

    /// Records `path` as a file this compilation looked for and did not find.
    ///
    /// [`load`](Self::load) records its own failures. A caller that decides a
    /// path is missing before it loads anything — `nvs-hir`'s `require` walk,
    /// whose canonicalize fails first — records it here.
    pub fn note_missing(&mut self, path: &Path) {
        nvs_footprint::exists(path);
        self.missed.push(path.to_path_buf());
    }

    /// Every path this compilation looked for and did not find, in the order it
    /// looked.
    ///
    /// A server that keeps a compiled program watches these beside the files
    /// that were read: a file created at one of them changes what the next
    /// compile of the same sources reads, with no file already read having
    /// changed (`rule:config/an-edit-reaches-the-next-request-without-a-restart`).
    #[must_use]
    pub fn missed(&self) -> &[PathBuf] {
        &self.missed
    }

    /// Records that `written` resolved to `found`, where it led through a link
    /// ([`Link::crossed`]).
    pub fn note_link(&mut self, written: &Path, found: &Path) {
        self.links.extend(Link::crossed(written, found));
    }

    /// Every path this compilation resolved through a link, in the order it resolved them. A
    /// caller that reuses the compile checks that each one still holds.
    #[must_use]
    pub fn links(&self) -> &[Link] {
        &self.links
    }

    /// How many files have been added.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether no files have been added.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A map overlaid with `files`, pinned to `pins`.
    fn pinned_over(pins: Pins, files: &[(&str, &str)]) -> SourceMap {
        let mut map = SourceMap::pinned(pins);
        for (path, text) in files {
            map.overlay(path, *text);
        }
        map
    }

    /// A path loads at the id it had in the last map, in whatever order it is
    /// loaded, and a forgotten id goes to the next new path.
    #[test]
    fn a_pinned_map_loads_a_path_at_its_earlier_id() {
        let files = [
            ("/pins/a.nvs", "a"),
            ("/pins/b.nvs", "b"),
            ("/pins/c.nvs", "c"),
        ];
        let mut first = pinned_over(Pins::new(), &files);
        let a = first.load("/pins/a.nvs").expect("an overlay loads");
        let b = first.load("/pins/b.nvs").expect("an overlay loads");
        let pins = first.take_pins();
        assert_eq!(pins.len(), 2);

        let mut second = pinned_over(pins, &files);
        assert_eq!(second.load("/pins/b.nvs").ok(), Some(b));
        let added = second.add("carried", "x");
        assert_eq!(second.load("/pins/a.nvs").ok(), Some(a));
        assert_eq!(second.file(a).text(), "a");
        assert_eq!(second.file(b).text(), "b");
        let c = second.load("/pins/c.nvs").expect("an overlay loads");
        assert!(c != a && c != b && c != added, "a new path takes a free id");
        let mut pins = second.take_pins();

        pins.forget(Path::new("/pins/a.nvs"));
        let mut third = pinned_over(pins, &[("/pins/d.nvs", "d")]);
        assert_eq!(
            third.load("/pins/d.nvs").ok(),
            Some(a),
            "a forgotten id is reused"
        );
        assert_eq!(
            third.file(b).text(),
            "",
            "an id this map did not load is empty"
        );
    }

    /// A verbatim drive path is shown as the drive path, and a verbatim UNC
    /// path as the share it names.
    #[test]
    fn a_verbatim_windows_path_is_shown_without_its_prefix() {
        assert_eq!(
            unverbatim(Path::new(r"\\?\E:\app\Blog.nvs"), true),
            Path::new(r"E:\app\Blog.nvs")
        );
        assert_eq!(
            unverbatim(Path::new(r"\\?\UNC\host\share\Blog.nvs"), true),
            Path::new(r"\\host\share\Blog.nvs")
        );
        assert_eq!(
            unverbatim(Path::new(r"E:\app\Blog.nvs"), true),
            Path::new(r"E:\app\Blog.nvs")
        );
    }

    /// Outside Windows `\\?\` is ordinary file name text, so nothing is stripped.
    #[test]
    fn a_path_off_windows_is_shown_as_it_is() {
        assert_eq!(
            unverbatim(Path::new(r"\\?\E:\app\Blog.nvs"), false),
            Path::new(r"\\?\E:\app\Blog.nvs")
        );
        assert_eq!(
            unverbatim(Path::new("/srv/app/Blog.nvs"), false),
            Path::new("/srv/app/Blog.nvs")
        );
    }

    /// A concealed literal is one mask per character between its quotes, so a
    /// column past it still names the same character; a line it does not touch
    /// is the text as written, and so is another file's line.
    #[test]
    fn a_concealed_literal_is_masked_on_its_line() {
        let mut map = SourceMap::new();
        //                         0         1         2
        //                         0123456789012345678901 2345
        let f = map.add("t.nvs", "$k = \"pässwort\"; $j;\nx = 'a';\n");
        let other = map.add("u.nvs", "$k = \"pässwort\";\n");
        map.conceal([Span::new(f, 5, 16), Span::new(f, 26, 29)]);

        assert_eq!(
            map.shown_line(f, 0).as_deref(),
            Some("$k = \"********\"; $j;")
        );
        assert_eq!(map.shown_line(f, 1).as_deref(), Some("x = '*';"));
        assert_eq!(
            map.shown_line(other, 0).as_deref(),
            Some("$k = \"pässwort\";")
        );
        assert_eq!(map.shown_line(f, 9), None);
        assert_eq!(map.shown_line(SourceId(9), 0), None);
    }

    /// A masked copy has the same length and lines, so a span of the file still
    /// names its place, and a file no range is in gets no copy.
    #[test]
    fn a_masked_copy_keeps_every_offset() {
        let mut map = SourceMap::new();
        let f = map.add("t.nvs", "$k = \"p\u{e4}ss\"; $j;\n");
        let other = map.add("u.nvs", "$k = 'a';\n");
        let hidden = [Span::new(f, 5, 12)];

        let copy = map.file(f).masked(&hidden).expect("a range is in the file");
        assert_eq!(copy.text(), "$k = \"*****\"; $j;\n");
        assert_eq!(copy.span_text(Span::new(f, 14, 16)), Some("$j"));
        assert!(map.file(other).masked(&hidden).is_none());
    }

    /// A span touching a concealed byte is concealed; one beside it is not,
    /// and an empty span only when it sits strictly inside.
    #[test]
    fn a_span_touching_a_concealed_byte_is_concealed() {
        let mut map = SourceMap::new();
        let f = map.add("t.nvs", "$k = \"secret\";\n");
        map.conceal([Span::new(f, 5, 13)]);

        assert!(map.is_concealed(Span::new(f, 0, 6)));
        assert!(map.is_concealed(Span::new(f, 7, 7)));
        assert!(!map.is_concealed(Span::new(f, 0, 5)));
        assert!(!map.is_concealed(Span::new(f, 5, 5)));
        assert!(!map.is_concealed(Span::new(f, 13, 14)));
    }

    #[test]
    fn line_index_finds_the_containing_line() {
        let mut map = SourceMap::new();
        //                        0123 4567 89
        let id = map.add("t.nvs", "ab\ncd\nef");
        let f = map.file(id);

        assert_eq!(f.line_count(), 3);
        assert_eq!(f.line_index(0), 0);
        assert_eq!(f.line_index(1), 0);
        assert_eq!(
            f.line_index(2),
            0,
            "the newline belongs to the line it ends"
        );
        assert_eq!(f.line_index(3), 1);
        assert_eq!(f.line_index(6), 2);
    }

    #[test]
    fn empty_file_has_one_line() {
        let mut map = SourceMap::new();
        let id = map.add("empty.nvs", "");
        let f = map.file(id);
        assert_eq!(f.line_count(), 1);
        assert_eq!(f.line_text(0), Some(""));
        assert_eq!(f.line_col(0), (0, 0));
    }

    #[test]
    fn trailing_newline_creates_a_final_empty_line() {
        let mut map = SourceMap::new();
        let id = map.add("t.nvs", "a\n");
        let f = map.file(id);
        assert_eq!(f.line_count(), 2);
        assert_eq!(f.line_text(1), Some(""));
    }

    #[test]
    fn a_batch_of_offsets_answers_what_one_offset_at_a_time_does() {
        let mut map = SourceMap::new();
        let text = "ä€x\nab\n\n😀c\n";
        let id = map.add("t.nvs", text);
        let f = map.file(id);
        let mut positions: Vec<BytePos> = text
            .char_indices()
            .map(|(i, _)| u32::try_from(i).unwrap())
            .collect();
        positions.push(u32::try_from(text.len()).unwrap());
        positions.push(u32::try_from(text.len()).unwrap() + 5);
        positions.reverse();
        positions.push(7);
        for encoding in [
            PositionEncoding::Utf8,
            PositionEncoding::Utf16,
            PositionEncoding::Utf32,
        ] {
            let each: Vec<_> = positions
                .iter()
                .map(|&pos| f.line_col_in(pos, encoding))
                .collect();
            assert_eq!(f.line_cols_in(&positions, encoding), each, "{encoding:?}");
        }
    }

    #[test]
    fn columns_count_chars_not_bytes() {
        let mut map = SourceMap::new();
        // 'ä' and '€' are 2 and 3 bytes respectively.
        let id = map.add("t.nvs", "ä€x");
        let f = map.file(id);
        assert_eq!(f.line_col(0), (0, 0));
        assert_eq!(f.line_col(2), (0, 1), "after the 2-byte ä");
        assert_eq!(f.line_col(5), (0, 2), "after the 3-byte €");
    }

    #[test]
    fn utf16_col_counts_code_units_not_chars() {
        let mut map = SourceMap::new();
        // 'ß' is 2 bytes and one code unit; '😀' is 4 bytes and a surrogate
        // pair, so it is where the two columns part company.
        let id = map.add("t.nvs", "ß😀x");
        let f = map.file(id);

        assert_eq!(f.utf16_col(0), (0, 0));
        assert_eq!(f.utf16_col(2), (0, 1), "after the 2-byte ß");
        assert_eq!(f.line_col(2), (0, 1), "one char, one code unit");

        assert_eq!(f.utf16_col(6), (0, 3), "the emoji counted twice");
        assert_eq!(f.line_col(6), (0, 2), "the emoji counted once");
    }

    #[test]
    fn offset_of_inverts_line_col_on_a_multibyte_line() {
        let mut map = SourceMap::new();
        //                        a0 b1 \n2 ß3 x5 😀6 \n10 c11 d12
        let id = map.add("t.nvs", "ab\nßx😀\ncd");
        let f = map.file(id);

        // The emoji starts at byte 6: two chars into its line, two code units
        // into it, and three bytes into it.
        assert_eq!(f.line_col(6), (1, 2));
        assert_eq!(f.utf16_col(6), (1, 2));
        assert_eq!(f.offset_of(1, 2, PositionEncoding::Utf32), 6);
        assert_eq!(f.offset_of(1, 2, PositionEncoding::Utf16), 6);
        assert_eq!(
            f.offset_of(1, 2, PositionEncoding::Utf8),
            5,
            "two bytes in is the x"
        );

        assert_eq!(
            f.offset_of(1, 1, PositionEncoding::Utf8),
            3,
            "a byte column inside the ß is the ß"
        );
        assert_eq!(
            f.offset_of(1, 99, PositionEncoding::Utf16),
            10,
            "past the content is the end of the content"
        );
    }

    #[test]
    fn a_position_round_trips_through_utf16_and_utf8() {
        // A BOM is one char, one code unit and three bytes, and it is left in
        // the text: every offset after it still has to land.
        let src = "\u{feff}let $x = \"ß\";\n// 😀 a comment\n$y = 1;\n";
        let mut map = SourceMap::new();
        let id = map.add("t.nvs", src);
        let f = map.file(id);

        for (pos, _) in src.char_indices().chain([(src.len(), ' ')]) {
            let pos = BytePos::try_from(pos).unwrap();
            let (line, units) = f.utf16_col(pos);
            assert_eq!(
                f.offset_of(line, units, PositionEncoding::Utf16),
                pos,
                "utf-16 round trip at {pos}"
            );

            let bytes = pos as usize - f.line_start(line).unwrap() as usize;
            assert_eq!(
                f.offset_of(line, bytes, PositionEncoding::Utf8),
                pos,
                "utf-8 round trip at {pos}"
            );

            let (_, chars) = f.line_col(pos);
            assert_eq!(
                f.offset_of(line, chars, PositionEncoding::Utf32),
                pos,
                "char round trip at {pos}"
            );
        }
    }

    #[test]
    fn a_crlf_documents_columns_match_an_lf_ones() {
        let mut map = SourceMap::new();
        //                    a0 ß1 \n3 b4 😀5 c9
        let lf = map.add("lf.nvs", "aß\nb😀c");
        //                        a0 ß1 \r3 \n4 b5 😀6 c10
        let crlf = map.add("crlf.nvs", "aß\r\nb😀c");

        let (lf, crlf) = (map.file(lf), map.file(crlf));
        assert_eq!(lf.utf16_col(9), (1, 3));
        assert_eq!(crlf.utf16_col(10), (1, 3), "the same c, the same column");
        assert_eq!(lf.offset_of(1, 3, PositionEncoding::Utf16), 9);
        assert_eq!(crlf.offset_of(1, 3, PositionEncoding::Utf16), 10);

        assert_eq!(
            lf.offset_of(0, 99, PositionEncoding::Utf16),
            crlf.offset_of(0, 99, PositionEncoding::Utf16),
            "a column past the content stops before the terminator in both"
        );
    }

    #[test]
    fn an_offset_past_the_last_line_is_clamped_rather_than_panicking() {
        let mut map = SourceMap::new();
        //                        a0 b1 \n2 ß3 😀5, len 9
        let id = map.add("t.nvs", "ab\nß😀");
        let f = map.file(id);

        assert_eq!(f.utf16_col(999), (1, 3), "the end of the last line");
        assert_eq!(
            f.offset_of(9, 0, PositionEncoding::Utf16),
            9,
            "a line past the last is the end of the file"
        );
        assert_eq!(
            f.offset_of(1, 999, PositionEncoding::Utf8),
            9,
            "a column past the last is the end of its line"
        );
        assert_eq!(f.offset_of(999, 999, PositionEncoding::Utf32), 9);
    }

    #[test]
    fn line_text_strips_crlf() {
        let mut map = SourceMap::new();
        let id = map.add("t.nvs", "a\r\nb");
        let f = map.file(id);
        assert_eq!(f.line_text(0), Some("a"));
        assert_eq!(f.line_text(1), Some("b"));
        assert_eq!(f.line_text(2), None);
    }

    #[test]
    fn offset_past_end_clamps_to_last_line() {
        let mut map = SourceMap::new();
        let id = map.add("t.nvs", "ab\ncd");
        let f = map.file(id);
        assert_eq!(f.line_index(999), 1);
        assert_eq!(f.line_col(999), (1, 2));
    }

    #[test]
    fn span_text_rejects_a_foreign_span() {
        let mut map = SourceMap::new();
        let a = map.add("a.nvs", "hello");
        let b = map.add("b.nvs", "world");
        let span_in_b = Span::new(b, 0, 5);
        assert_eq!(map.file(b).span_text(span_in_b), Some("world"));
        assert_eq!(map.file(a).span_text(span_in_b), None);
    }
}
