//! One parse per file text, kept for the whole editor session.
//!
//! A keystroke analyses the open document's graph again, and before this cache
//! every analysis parsed every file of that graph. [`ParseCache`] keeps the
//! last parse of each file under its canonical path, with the BLAKE3 hash of
//! the text it parsed. A file whose text hashes the same is not parsed again:
//! its statements are shared, and the diagnostics its parse and
//! `check_declarations` reported are reported again. So a keystroke parses the
//! file it edited, and every file it did not edit is a hash of its text.
//!
//! # Decision: a path is resolved once, and a file is read when it changed
//!
//! A path is made canonical when a document opens and when the index records
//! a file, and [`ParseCache`] keeps each path's key until the file leaves the
//! tree. A request reads the stored key and resolves no path again.
//!
//! The cache keeps each file's text as an analysis last read it from the disk,
//! with the file's size and modification time just before the read (a
//! [`Stamp`]). The editor's analyses load through [`ParseCache::map_known`],
//! which takes a kept text in place of a read while the file still has that
//! stamp. A change the client's watcher reports marks the file
//! (`crate::graph`), which forgets its text and any parse not of the text on
//! disk, so the next analysis reads it and parses it at most once. A worker's parse of it is then
//! filed, and the jobs after it read that parse. A write that leaves the
//! text the same costs one parse more.
//! An unchanged file then costs one `metadata` call per analysis, and no read.
//! A file written twice in one tick of the file system's clock with the same
//! size keeps its stamp. Only the mark sees that change, so a client that
//! cannot watch files misses it until the file changes again. `nvs check` and
//! `nvs serve` load through [`ParseCache::map`], which reads every file.
//! `nvs test --watch` loads through [`ParseCache::map_marked`]: its change
//! check marks each file whose stamp moved, so an unmarked file costs no
//! `metadata` call and no read.
//!
//! # Decision: an entry is valid for one text and one id
//!
//! A statement's spans name its file by [`SourceId`], and every analysis builds
//! a new [`SourceMap`]. The cache keeps one [`Pins`] table, so each map it
//! builds ([`ParseCache::map`]) loads a path at the id it had before, and an
//! entry is used only where the file's id is the id it was parsed at. A file
//! with no path, such as an extension's carried source, is keyed by its name
//! and is parsed again whenever its id moved.
//!
//! This is not an incremental reparse (`rule:ide/one-grammar-one-tree`): a
//! file whose text changed is parsed whole.
//!
//! # Decision: the workers read the server's parses, and nothing is locked
//!
//! The server's thread keeps the one cache. Before the index sends its first
//! job it pins every file of the tree ([`ParseCache::pin_keys`]), so a file
//! has the same id on every thread. Each job carries a [`Shared`]: the
//! server's pins and its map of parses, both behind an [`Arc`] and read-only.
//! A worker's cache reads a parse from it before it parses
//! ([`ParseCache::adopt`]), and returns the parses it made itself
//! ([`ParseCache::take_made`]). The server files them
//! ([`ParseCache::file`]), so the next job reads them too. The map is copied
//! on write: the server copies it only when it changes while a job still
//! reads the old one. A parse made at an id the server did not pin, such as
//! a file outside the tree, stays with the worker that made it.
//!
//! **Declined:** one cache behind a lock that every worker writes. A lock on
//! the analysis path costs latency, and the latency of the request path ranks
//! above memory.
//!
//! # What it costs
//!
//! Per file of the tree, for as long as the file is in it: the file's
//! statements, its trivia and syntax index (an analysis of the file as an open
//! document needs both, so a lean cache, which no editor reads, keeps
//! neither), the diagnostics its parse reported, the 32-byte hash
//! of its text, the rows of its declaration surface (`crate::surface`: a
//! symbol and two 32-byte hashes per declaration, and one hash of them all),
//! one pinned path and one copy of the file's text with its stamp. Every map
//! the cache builds holds one empty source file
//! per pinned path that analysis does not load, and the whole tree is pinned
//! once the workers run. [`ParseCache::retain`] frees a file once it leaves
//! the tree. On the generated tree of `tests/incremental.rs` (100 files of
//! about 220 bytes each) a parse is about 10 KB a file; `crate::session` gives
//! the whole session's figure.
//!
//! The workers share each parse, so the parses of the tree are kept once, on
//! the server's thread. While entries wait, the server copies its map of
//! parses, two pointers per file, each time it files a parse that a job in
//! flight did not see. A worker copies the server's pins once per change to
//! them. A parse a worker made stays in its own cache until the pool stops.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nvs_config::cache::Digest;
use nvs_diagnostics::{
    Diagnostic, Diagnostics, Known, Pins, SourceFile, SourceId, SourceMap, Stamp, canonical_key,
};
use nvs_hir::Parses;
use nvs_syntax::ast::Stmt;
use nvs_syntax::{SyntaxIndex, Trivia, check_declarations, parse, parse_with_trivia};

/// Each file's parse, keyed by canonical path.
type Files = HashMap<Arc<Path>, Arc<Entry>>;

/// Each file's text as an analysis last read it from the disk, keyed by
/// canonical path.
type Texts = HashMap<Arc<Path>, Kept>;

/// A file's text, the stamp the file had just before it was read, and the
/// text's BLAKE3 hash, which a map that takes the text takes too. **What it
/// spends:** 32 bytes per kept text.
#[derive(Debug, Clone)]
pub(crate) struct Kept {
    text: Arc<str>,
    stamp: Stamp,
    hash: [u8; 32],
}

/// The texts a map takes in place of a read: this cache's own, then the
/// server's on a worker. A text is used only while its file has the stamp it
/// was read at.
#[derive(Debug)]
struct KnownTexts {
    own: Arc<Texts>,
    server: Arc<Texts>,
}

impl Known for KnownTexts {
    fn text(&self, _: &Path, key: &Path) -> Option<(String, Stamp, [u8; 32])> {
        let kept = self.own.get(key).or_else(|| self.server.get(key))?;
        (Stamp::of(key) == Some(kept.stamp)).then(|| (kept.text.to_string(), kept.stamp, kept.hash))
    }
}

/// The texts a map takes in place of a read, with no `metadata` call: every
/// file that may have changed was marked before the map was made, and a mark
/// forgets the file's text ([`ParseCache::forget_text`]). A text kept here is
/// then still the file's.
#[derive(Debug)]
struct MarkedTexts(Arc<Texts>);

impl Known for MarkedTexts {
    fn text(&self, _: &Path, key: &Path) -> Option<(String, Stamp, [u8; 32])> {
        let kept = self.0.get(key)?;
        Some((kept.text.to_string(), kept.stamp, kept.hash))
    }
}

/// The texts a map takes in place of a read, with no `metadata` call, for a
/// caller that confirmed what each file holds since it last looked, as a
/// server's round does ([`crate::graph::Confirmed`]). A kept text is the
/// file's when its hash is the one the caller confirmed for the path the map
/// loads. Every other file is read, and its text kept with its stamp.
#[derive(Debug)]
struct ConfirmedTexts {
    texts: Arc<Texts>,
    confirmed: Arc<crate::graph::Confirmed>,
}

impl Known for ConfirmedTexts {
    fn text(&self, path: &Path, key: &Path) -> Option<(String, Stamp, [u8; 32])> {
        let hash = self.confirmed.get(path)?;
        let kept = self.texts.get(key).filter(|kept| kept.hash == *hash)?;
        Some((kept.text.to_string(), kept.stamp, kept.hash))
    }
}

/// The last parse of every file an analysis loaded, keyed by canonical path.
#[derive(Debug, Default)]
pub(crate) struct ParseCache {
    pins: Pins,
    /// The parses this cache made or filed. On the server's thread every job
    /// in flight shares it, and it is copied when it changes under one.
    files: Arc<Files>,
    /// Each path a parse was asked for, with the key it resolved to. A path is
    /// made canonical once, and [`retain`](Self::retain) clears this when the
    /// tree changes. **What it spends:** two paths per file of the tree.
    keys: HashMap<PathBuf, PathBuf>,
    /// How many files were parsed, because the cache held no entry for their
    /// text and id, since the cache was made.
    misses: usize,
    /// The pins [`share`](Self::share) gave out last, while they are the
    /// pins this cache has.
    shared_pins: Option<Arc<Pins>>,
    /// On a worker: the server's parses the job carried, read after
    /// [`files`](Self::files). Empty on the server's thread.
    server: Arc<Files>,
    /// On a worker: the pins it adopted last, so the next job that carries
    /// the same ones copies nothing.
    adopted: Option<Arc<Pins>>,
    /// On a worker: the keys of the files this cache parsed since the last
    /// [`take_made`](Self::take_made).
    made: Vec<Arc<Path>>,
    /// Each file's part of the class graph, and the graph the last walk
    /// folded from them (`nvs_hir::KeptLinks` gives what it costs).
    pub(crate) links: nvs_hir::KeptLinks,
    /// The names the walks over this cache declared, so every walk shares one
    /// copy of each (`nvs_hir::DeclaredNames` gives why and what it costs).
    /// [`crate::graph::Graph::forget_last_check`] frees the names nothing else
    /// holds.
    pub(crate) names: nvs_hir::DeclaredNames,
    /// The text of each file an analysis read from the disk, with its stamp.
    /// Copied on write, as [`files`](Self::files) is. **What it spends:** one
    /// copy of each file's text.
    texts: Arc<Texts>,
    /// On a worker: the server's texts the job carried.
    server_texts: Arc<Texts>,
    /// On a worker: the keys of the texts this cache kept since the last
    /// [`take_made`](Self::take_made).
    made_texts: Vec<Arc<Path>>,
    /// How many times [`forget_text`](Self::forget_text) ran. On a worker:
    /// the count the job it adopted last carried.
    forgets: u64,
    /// While jobs are in flight: each key forgotten since the first
    /// [`share`](Self::share), with the count of its last forget. A worker's
    /// text of that key read before then is not filed, because it may be the
    /// text before the change. Freed by [`unshare`](Self::unshare).
    /// **What it spends:** one path per file changed while entries wait.
    forgotten: HashMap<PathBuf, u64>,
    /// Whether a job may be in flight: from [`share`](Self::share) to
    /// [`unshare`](Self::unshare).
    sharing: bool,
    /// Whether an entry is made without its trivia and syntax index, which
    /// only an open document's analysis reads. `nvs serve`'s graph is lean.
    lean: bool,
}

/// One file's parse, valid while its text hashes to `hash` and it loads at
/// `id`.
#[derive(Debug)]
pub(crate) struct Entry {
    id: SourceId,
    hash: Digest,
    /// [`crate::surface::rows`] of the statements, computed once per text.
    rows: Arc<crate::surface::Rows>,
    stmts: Arc<Vec<Stmt>>,
    /// The trivia and syntax index an open document's analysis reads, or
    /// `None` in a lean cache.
    editing: Option<Box<(Vec<Trivia>, SyntaxIndex)>>,
    diags: Vec<Diagnostic>,
}

/// The server's pins and parses, read-only, for one job.
#[derive(Clone, Debug, Default)]
pub(crate) struct Shared {
    pins: Arc<Pins>,
    files: Arc<Files>,
    texts: Arc<Texts>,
    /// The server's forget count when it shared these.
    forgets: u64,
}

impl Shared {
    /// Whether the server holds a parse of the file under the canonical
    /// `key`, so a worker that loads it parses nothing.
    pub(crate) fn holds(&self, key: &Path) -> bool {
        self.files.contains_key(key)
    }
}

/// The parses a worker made for one job, and the texts it read, for the
/// server to file.
#[derive(Debug, Default)]
pub(crate) struct Made(
    Vec<(Arc<Path>, Arc<Entry>)>,
    Vec<(Arc<Path>, Kept)>,
    /// The server's forget count when it shared the job.
    u64,
);

impl Made {
    /// Whether the worker made no parse and read no text the server can file.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty() && self.1.is_empty()
    }
}

/// A job's parses go to a worker, and the worker's go back.
const _: () = {
    const fn sendable<T: Send>() {}
    sendable::<Shared>();
    sendable::<Made>();
};

/// A file's parse as an open document needs it.
pub(crate) struct Parsed {
    pub(crate) stmts: Arc<Vec<Stmt>>,
    pub(crate) trivia: Vec<Trivia>,
    pub(crate) index: SyntaxIndex,
}

impl ParseCache {
    /// A source map that loads every path at the id it had in the last map.
    /// Hand it back to [`keep_pins`](Self::keep_pins) once nothing more loads.
    pub(crate) fn map(&mut self) -> SourceMap {
        SourceMap::pinned(std::mem::take(&mut self.pins))
    }

    /// [`map`](Self::map) for the editor, which also takes each file's text
    /// from the texts this cache kept, while the file has the stamp it was
    /// read at and is not marked ([`forget_text`](Self::forget_text)). An
    /// unchanged file then costs one `metadata` call, and no read.
    pub(crate) fn map_known(&mut self) -> SourceMap {
        let mut map = self.map();
        map.know(Arc::new(KnownTexts {
            own: Arc::clone(&self.texts),
            server: Arc::clone(&self.server_texts),
        }));
        map
    }

    /// [`map`](Self::map) for a caller that marks every file it saw move
    /// before it asks, as `nvs test --watch` does: each unmarked file's kept
    /// text is its text, with no `metadata` call and no read. A file with no
    /// kept text is read, and its text is kept with the stamp taken before the
    /// read. A text the map takes keeps that stamp, so a trace built from the
    /// map compares the disk with the stamp of the text the analysis used.
    pub(crate) fn map_marked(&mut self) -> SourceMap {
        let mut map = self.map();
        map.know(Arc::new(MarkedTexts(Arc::clone(&self.texts))));
        map
    }

    /// [`map`](Self::map) that takes a kept text wherever its hash is the one
    /// `confirmed` names for the path, with no `metadata` call and no read.
    /// Every other file is read, and its text kept with the stamp taken before
    /// the read. With nothing confirmed, every file is read and kept, which a
    /// server's first compile of a program does.
    pub(crate) fn map_confirmed(&mut self, confirmed: Arc<crate::graph::Confirmed>) -> SourceMap {
        let mut map = self.map();
        map.know(Arc::new(ConfirmedTexts {
            texts: Arc::clone(&self.texts),
            confirmed,
        }));
        map
    }

    /// Forgets the kept text and the parse of the file under the canonical
    /// `key`, so the next analysis reads it from the disk and parses it. A
    /// parse of the old text would still make [`Shared::holds`] true. The
    /// index would then split the next job into parts, and each part would
    /// parse the new text again. It would also keep a worker's parse of the
    /// new text from being filed ([`file`](Self::file)).
    ///
    /// The parse goes only when it is of the kept text, and that text no
    /// longer has the stamp the file has now. A parse of another text was made
    /// after the kept text was read: a survey parses a changed file before
    /// the index marks it, and without this the analysis after the survey
    /// parsed the new text a second time. With no kept text, the parse goes.
    /// That costs one `metadata` call for each mark of a file with a kept
    /// parse whose kept text it is, since the kept text carries its hash. A parse that
    /// stays and is not of the text on disk costs nothing wrong, because the
    /// next load compares hashes and parses again.
    pub(crate) fn forget_text(&mut self, key: &Path) {
        self.forgets += 1;
        if self.sharing {
            self.forgotten.insert(key.to_path_buf(), self.forgets);
        }
        let current = self.files.get(key).is_some_and(|entry| {
            self.texts.get(key).is_some_and(|kept| {
                entry.hash != Digest::from_bytes(kept.hash) || Stamp::of(key) == Some(kept.stamp)
            })
        });
        if self.texts.contains_key(key) {
            Arc::make_mut(&mut self.texts).remove(key);
        }
        if !current && self.files.contains_key(key) {
            Arc::make_mut(&mut self.files).remove(key);
        }
    }

    /// Keeps `text` as the text of the file under the canonical `key`, read
    /// from the disk at `stamp`, so the next analysis takes it from here while
    /// the file keeps that stamp. Its hash is one counted
    /// [`nvs_diagnostics::work::Kind::Hashed`].
    pub(crate) fn keep_text(&mut self, key: &Path, text: &str, stamp: Stamp) {
        nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Hashed);

        self.keep_hashed_text(key, text, stamp, *blake3::hash(text.as_bytes()).as_bytes());
    }

    /// [`keep_text`](Self::keep_text) for a caller that already has the text's BLAKE3 hash,
    /// `hash`. It hashes nothing.
    pub(crate) fn keep_hashed_text(
        &mut self,
        key: &Path,
        text: &str,
        stamp: Stamp,
        hash: [u8; 32],
    ) {
        Arc::make_mut(&mut self.texts).insert(
            Arc::from(key),
            Kept {
                text: Arc::from(text),
                stamp,
                hash,
            },
        );
    }

    /// Takes back the pins `map` added to, and the texts [`map_known`](Self::map_known)
    /// gave it. A kept analysis keeps its map, and a map that still shared the
    /// texts kept a replaced text alive and made the next kept text copy the
    /// whole table.
    pub(crate) fn keep_pins(&mut self, map: &mut SourceMap) {
        self.pins = map.take_pins();
        map.forget_known();
        // Pins only grow between two calls to `retain`, so a table of the
        // same length is the table that was shared.
        if self
            .shared_pins
            .as_ref()
            .is_some_and(|shared| shared.len() != self.pins.len())
        {
            self.shared_pins = None;
        }
    }

    /// Pins each of `keys`, paths already under `canonical_key`, so a parse
    /// made on any thread loads them at the same id.
    pub(crate) fn pin_keys<'a>(&mut self, keys: impl IntoIterator<Item = &'a Path>) {
        let mut added = false;
        for key in keys {
            added |= self.pins.pin_key(key);
        }
        if added {
            self.shared_pins = None;
        }
    }

    /// The id the file under the canonical `key` is pinned at, if it is.
    pub(crate) fn pinned(&self, key: &Path) -> Option<SourceId> {
        self.pins.of_key(key)
    }

    /// The pins and parses a job reads. Two `Arc`s, and one copy of the pins
    /// when they changed since the last call.
    pub(crate) fn share(&mut self) -> Shared {
        let pins = self
            .shared_pins
            .get_or_insert_with(|| Arc::new(self.pins.clone()));
        self.sharing = true;
        Shared {
            pins: Arc::clone(pins),
            files: Arc::clone(&self.files),
            texts: Arc::clone(&self.texts),
            forgets: self.forgets,
        }
    }

    /// Frees the copy of the pins [`share`](Self::share) kept for the next
    /// job. The index calls it once no job is in flight. Kept, the copy was
    /// in the resting heap only when the last change happened to send a job,
    /// so the rest depended on timing (`rule:programs/memory-comes-back-to-its-baseline`).
    pub(crate) fn unshare(&mut self) {
        self.shared_pins = None;
        self.sharing = false;
        self.forgotten = HashMap::new();
    }

    /// Reads `shared` before parsing, from now on. The pins are copied only
    /// when they are not the ones adopted last.
    pub(crate) fn adopt(&mut self, shared: Shared) {
        let Shared {
            pins,
            files,
            texts,
            forgets,
        } = shared;
        self.server_texts = texts;
        self.forgets = forgets;
        if !self
            .adopted
            .as_ref()
            .is_some_and(|adopted| Arc::ptr_eq(adopted, &pins))
        {
            self.pins = Pins::clone(&pins);
            self.adopted = Some(pins);
        }
        self.server = files;
    }

    /// The parses this cache made since the last call, at the id the adopted
    /// pins give their file. Every other parse stays here.
    pub(crate) fn take_made(&mut self) -> Made {
        let made = std::mem::take(&mut self.made);
        let made_texts = std::mem::take(&mut self.made_texts);
        let Some(pins) = &self.adopted else {
            return Made::default();
        };
        Made(
            made.into_iter()
                .filter_map(|key| {
                    let entry = self.files.get(&key)?;
                    (pins.of_key(&key) == Some(entry.id)).then(|| (key, Arc::clone(entry)))
                })
                .collect(),
            made_texts
                .into_iter()
                .filter_map(|key| {
                    let kept = self.texts.get(&key)?.clone();
                    Some((key, kept))
                })
                .collect(),
            self.forgets,
        )
    }

    /// Files the parses a worker made, where this cache has none for the file
    /// and pins it at the id it was parsed at, and the texts it read.
    ///
    /// A file forgotten after the job was shared may have been read before
    /// the change. Kept, that text would replace the text read after it, so
    /// what stays at rest would depend on the order the jobs ended in, and a
    /// parse of it would make [`Shared::holds`] true again. So such a file's
    /// text is filed only while the file on disk still has the stamp the
    /// worker read it at, and its parse only with that text. That costs one
    /// `metadata` call for each file changed while the job ran. Without it,
    /// a job that started before a burst of changes and read their new text
    /// left every next job to parse that text again.
    ///
    /// A text that passes was read after the file's last mark, since the job
    /// was shared after it. So the text of a file in `marked` is kept too, and
    /// its key is returned for the caller to take the mark back, as
    /// [`keep_text`](Self::keep_text)'s caller does. A write the system reports
    /// as two events marks the file a second time after the server read it,
    /// and only a worker reads it again. The file is then neither marked nor
    /// without its text at rest, as after a write reported once. A load still
    /// takes a kept text only while the file has its stamp.
    pub(crate) fn file<S: std::hash::BuildHasher>(
        &mut self,
        made: Made,
        marked: &std::collections::HashSet<PathBuf, S>,
    ) -> Vec<Arc<Path>> {
        let Made(parses, texts, shared_at) = made;
        // Each file forgotten since the share, with the hash of the worker's
        // text where that text is still the one on disk.
        let changed: HashMap<&Path, Option<Digest>> = self
            .forgotten
            .iter()
            .filter(|&(_, &forgot)| forgot > shared_at)
            .map(|(key, _)| {
                let read = texts
                    .iter()
                    .find(|(made, _)| **made == **key)
                    .filter(|(_, kept)| Stamp::of(key) == Some(kept.stamp))
                    .map(|(_, kept)| Digest::from_bytes(kept.hash));
                (key.as_path(), read)
            })
            .collect();
        let current = |key: &Path, hash: Option<&Digest>| match changed.get(key) {
            None => true,
            Some(read) => read.is_some() && hash.is_none_or(|hash| read.as_ref() == Some(hash)),
        };
        let mut unmarked = Vec::new();
        let texts: Vec<(Arc<Path>, Kept)> = texts
            .into_iter()
            .filter(|(key, kept)| {
                current(key, None)
                    && self
                        .texts
                        .get(key)
                        .is_none_or(|own| own.stamp != kept.stamp)
            })
            .inspect(|(key, _)| {
                if marked.contains(&**key) {
                    unmarked.push(Arc::clone(key));
                }
            })
            .collect();
        if !texts.is_empty() {
            Arc::make_mut(&mut self.texts).extend(texts);
        }
        let fresh: Vec<(Arc<Path>, Arc<Entry>)> = parses
            .into_iter()
            .filter(|(key, entry)| {
                current(key, Some(&entry.hash))
                    && !self.files.contains_key(key)
                    && self.pins.of_key(key) == Some(entry.id)
            })
            .collect();
        if !fresh.is_empty() {
            Arc::make_mut(&mut self.files).extend(fresh);
        }
        unmarked
    }

    /// How many files were parsed since the cache was made.
    pub(crate) const fn misses(&self) -> usize {
        self.misses
    }

    /// `src` parsed with its trivia and index, which an open document's
    /// analysis reads, and its diagnostics reported into `diags`.
    /// A lean cache keeps no trivia or index, so it parses `src` again for them.
    pub(crate) fn parse_entry(&mut self, src: &SourceFile, diags: &mut Diagnostics) -> Parsed {
        let entry = self.entry(src, diags);
        let stmts = Arc::clone(&entry.stmts);
        if let Some(editing) = &entry.editing {
            let (trivia, index) = &**editing;
            return Parsed {
                stmts,
                trivia: trivia.clone(),
                index: index.clone(),
            };
        }
        self.misses += 1;
        let parsed = parse(src, &mut Diagnostics::new());
        Parsed {
            stmts,
            trivia: parsed.trivia,
            index: parsed.index,
        }
    }

    /// Makes every later entry without its trivia and syntax index.
    pub(crate) const fn make_lean(&mut self) {
        self.lean = true;
    }

    /// How many of the files the cache holds a parse of keep their trivia and
    /// syntax index.
    pub(crate) fn editing(&self) -> usize {
        self.files
            .values()
            .filter(|entry| entry.editing.is_some())
            .count()
    }

    /// How many files the cache holds a parse of.
    pub(crate) fn len(&self) -> usize {
        self.files.len()
    }

    /// Frees every file `keep` says is no longer in the tree, and returns the
    /// ids those files were pinned at.
    pub(crate) fn retain(&mut self, keep: impl Fn(&Path) -> bool) -> Vec<SourceId> {
        let gone: Vec<Arc<Path>> = self
            .files
            .keys()
            .filter(|path| !keep(path))
            .cloned()
            .collect();
        if gone.is_empty() {
            return Vec::new();
        }
        self.keys.clear();
        self.shared_pins = None;
        let files = Arc::make_mut(&mut self.files);
        let mut ids = Vec::with_capacity(gone.len());
        for path in &gone {
            if let Some(entry) = files.remove(path) {
                ids.push(entry.id);
            }
            self.pins.forget(path);
        }
        if gone.iter().any(|path| self.texts.contains_key(path)) {
            let texts = Arc::make_mut(&mut self.texts);
            for path in &gone {
                texts.remove(path);
            }
        }
        self.links.retain(|id| !ids.contains(&id));
        ids
    }

    /// The hash of `src`'s text and the rows of its declaration surface,
    /// where the cache holds the parse of that text at `src`'s id.
    ///
    /// A file keeps its id when its text changes, so a parse at that id may be
    /// of an older text. Such a parse is not `src`'s. A worker whose part
    /// checked a plan's resolution found the server's parse of the text before
    /// a write back, and filed that text's rows for good.
    pub(crate) fn hashes(&self, src: &SourceFile) -> Option<(Digest, &crate::surface::Rows)> {
        self.shared_rows(src).map(|(hash, rows)| (hash, &**rows))
    }

    /// The rows of the parse this cache keeps of `key`, of whatever text it
    /// last parsed there.
    pub(crate) fn rows_of(&self, key: &Path) -> Option<&crate::surface::Rows> {
        self.files.get(key).map(|entry| &*entry.rows)
    }

    /// [`hashes`](Self::hashes) with the rows' own `Arc`, which a reader keeps
    /// after this cache moves on.
    pub(crate) fn shared_rows(
        &self,
        src: &SourceFile,
    ) -> Option<(Digest, &Arc<crate::surface::Rows>)> {
        let key = self.key_of(src);
        let hash = Digest::from_bytes(src.text_hash());
        let entry = self.find(&key, src.id(), &hash)?;
        Some((entry.hash, &entry.rows))
    }

    /// The parse of `key` at `id` of the text that hashes to `hash`: this
    /// cache's own, else the server's.
    fn find(&self, key: &Path, id: SourceId, hash: &Digest) -> Option<&Arc<Entry>> {
        [&self.files, &self.server]
            .into_iter()
            .filter_map(|files| files.get(key))
            .find(|entry| entry.id == id && entry.hash == *hash)
    }

    /// The entry for `src`'s text and id, parsed now if the cache has none,
    /// with its diagnostics reported into `diags` either way.
    fn entry(&mut self, src: &SourceFile, diags: &mut Diagnostics) -> &Entry {
        let hash = Digest::from_bytes(src.text_hash());
        let key = self.key_of(src).into_owned();
        if let Some(path) = src.path()
            && !self.keys.contains_key(path)
        {
            self.keys.insert(path.to_path_buf(), key.clone());
        }
        // A text read from the disk is kept with its stamp, so the next
        // analysis takes it from here while the file keeps that stamp.
        if let Some(stamp) = src.stamp()
            && self
                .texts
                .get(key.as_path())
                .is_none_or(|kept| kept.stamp != stamp)
        {
            let at: Arc<Path> = Arc::from(key.as_path());
            Arc::make_mut(&mut self.texts).insert(
                Arc::clone(&at),
                Kept {
                    text: Arc::from(src.text()),
                    stamp,
                    hash: *hash.as_bytes(),
                },
            );
            if self.adopted.is_some() {
                self.made_texts.push(at);
            }
        } else if let Some(stamp) = src.stamp()
            && self.adopted.is_some()
            && self
                .server_texts
                .get(key.as_path())
                .is_none_or(|kept| kept.stamp != stamp)
            && !self.made_texts.iter().any(|made| **made == *key)
        {
            // A worker that kept this text from an earlier job still hands it
            // back when the server has none at this stamp. The server forgot
            // its own at a change on disk after it was read, and this job is
            // the only one that read the file since.
            self.made_texts.push(Arc::from(key.as_path()));
        }
        // This cache's own parse of an older text goes. Otherwise a parse of
        // the new text found in the server's parses left it here, and
        // [`hashes`](Self::hashes), which takes this cache's own parse first,
        // gave the old text's rows and hash. A worker that kept its parse from
        // a job that read the text before a change then filed the old rows,
        // and checked nothing again.
        if self
            .files
            .get(key.as_path())
            .is_some_and(|own| own.hash != hash)
        {
            Arc::make_mut(&mut self.files).remove(key.as_path());
        }
        if self.find(&key, src.id(), &hash).is_none() {
            self.misses += 1;
            let mut own = Diagnostics::new();
            // A lean cache keeps no index, so it builds none.
            let (stmts, trivia, index) = if self.lean {
                let (stmts, trivia) = parse_with_trivia(src, &mut own);
                (stmts, trivia, None)
            } else {
                let parsed = parse(src, &mut own);
                (parsed.stmts, parsed.trivia, Some(parsed.index))
            };
            check_declarations(&stmts, src, &mut own);
            let rows = Arc::new(crate::surface::rows(&stmts, &trivia, src.text()));
            let key: Arc<Path> = Arc::from(key.as_path());
            Arc::make_mut(&mut self.files).insert(
                Arc::clone(&key),
                Arc::new(Entry {
                    id: src.id(),
                    hash,
                    rows,
                    stmts: Arc::new(stmts),
                    editing: index.map(|index| Box::new((trivia, index))),
                    diags: own.iter().cloned().collect(),
                }),
            );
            // Only a worker hands its parses back.
            if self.adopted.is_some() {
                self.made.push(key);
            }
        }
        let entry = self
            .find(&key, src.id(), &hash)
            .expect("the parse was found or made above");
        for diagnostic in &entry.diags {
            diags.report(diagnostic.clone());
        }
        entry
    }

    /// The cache's key for `src`: its canonical path, or its name for a file
    /// with no path. A NUL is in no real path, so a file with no path never
    /// takes the key of one that has one. A path is not resolved again where
    /// the map that loaded `src` kept its key ([`SourceFile::key`]) or
    /// [`entry`](Self::entry) already resolved it.
    pub(crate) fn key_of<'a>(&'a self, src: &'a SourceFile) -> Cow<'a, Path> {
        if let Some(key) = src.key() {
            return Cow::Borrowed(key);
        }
        match src.path() {
            Some(path) => self.keys.get(path).map_or_else(
                || Cow::Owned(canonical_key(path)),
                |key| Cow::Borrowed(key.as_path()),
            ),
            None => Cow::Owned(PathBuf::from(format!("\0{}", src.name()))),
        }
    }
}

impl Parses for ParseCache {
    fn parse(&mut self, src: &SourceFile, diags: &mut Diagnostics) -> Arc<Vec<Stmt>> {
        Arc::clone(&self.entry(src, diags).stmts)
    }

    fn kept_links(&mut self) -> Option<&mut nvs_hir::KeptLinks> {
        Some(&mut self.links)
    }

    fn declared_names(&mut self) -> Option<&mut nvs_hir::DeclaredNames> {
        Some(&mut self.names)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvs_config::cache::content_hash;

    const BEFORE: &str =
        "class Helper {\n    public function twice(int $n): int { return $n * 2; }\n}\n";
    const AFTER: &str =
        "class Helper {\n    public function thrice(int $n): int { return $n * 2; }\n}\n";

    /// A map with one file, `Helper.nvs`, of `text`, at the first id.
    fn one_file(text: &str) -> (SourceMap, SourceId) {
        let mut map = SourceMap::new();
        let id = map.add("Helper.nvs", text);
        (map, id)
    }

    /// A worker kept its parse of a file from an earlier job. The file then
    /// changed, and the server parsed the new text. The worker's next load
    /// takes the server's parse, and its rows and hash are the new text's.
    #[test]
    fn a_worker_reads_the_hash_of_the_text_it_loaded_after_a_change() {
        let mut server = ParseCache::default();
        let mut worker = ParseCache::default();
        worker.adopt(server.share());
        let (before, at) = one_file(BEFORE);
        worker.entry(before.file(at), &mut Diagnostics::new());

        let (after, at) = one_file(AFTER);
        server.entry(after.file(at), &mut Diagnostics::new());
        worker.adopt(server.share());
        let misses = worker.misses();
        worker.entry(after.file(at), &mut Diagnostics::new());
        assert_eq!(
            worker.misses(),
            misses,
            "the worker takes the server's parse"
        );

        let (hash, rows) = worker
            .hashes(after.file(at))
            .expect("the worker has a parse of the file");
        assert_eq!(hash, content_hash(AFTER.as_bytes()));
        let (_, server_rows) = server.hashes(after.file(at)).expect("the server parsed it");
        assert_eq!(rows.digest(), server_rows.digest());
    }

    /// The server parsed a file's text before a write back. A worker then
    /// loads the new text at the same id and does not parse it, because its
    /// part checks a plan's resolution. The server's parse is of the older
    /// text, so it gives no hash and no rows for the new one.
    #[test]
    fn a_parse_of_an_older_text_at_the_same_id_gives_no_rows() {
        let mut server = ParseCache::default();
        let (before, at) = one_file(AFTER);
        server.entry(before.file(at), &mut Diagnostics::new());
        let mut worker = ParseCache::default();
        worker.adopt(server.share());

        let (after, at) = one_file(BEFORE);
        assert!(
            worker.hashes(after.file(at)).is_none(),
            "the rows of the text before the write back are not the file's"
        );
        assert!(server.hashes(after.file(at)).is_none());
        assert_eq!(
            after.file(at).text_hash(),
            *content_hash(BEFORE.as_bytes()).as_bytes()
        );
    }
}
