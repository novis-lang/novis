//! The open documents, and the buffers that shadow the files under them.
//!
//! `rule:ide/an-open-document-is-its-own-entry-point` is this module in one
//! sentence: the client pushes a whole document per keystroke
//! (`TextDocumentSyncKind::FULL`, which [`crate::server_capabilities`]
//! declares), the store holds it under its URI with the version the client
//! stamped it with, and an analysis resolves one open document's
//! `require`/`autoload` graph **with the open buffers overlaid on disk**. A
//! class edited in one tab and named in another therefore resolves to the
//! unsaved text, which is what the person typing is looking at.
//!
//! The overlay itself is `nvs_diagnostics::SourceMap::overlay`'s rather than
//! this crate's: the graph walk loads by path and is the only thing that knows
//! which paths a program reads, so the substitution has to happen where the
//! read is. This module decides *what* is overlaid, and [`analyse`] is the one
//! place a graph is walked with the buffers in front of it.
//!
//! **A file a program autoloads or requires borrows that program's `autoload`
//! map, and so does a plain file under the directory of that program's entry**
//! (`rule:ide/an-autoloaded-file-borrows-its-programs-map`). An autoloaded
//! file may not declare one, and a required file usually does not, so as its
//! own entry point either would resolve none of the names its program
//! resolves; a plain file beside a bootstrap is what `nvs test` runs as part
//! of a directory. What a lender is, and which files it lends to, is
//! `nvs_hir::lenders`', which `nvs check` asks too. [`Documents::survey`]
//! finds the programs that declare a map, [`Documents::resurvey`] keeps that
//! current, and [`analyse_file`] is the one place a map is lent.
//!
//! **Diagnostics are published only for open documents.** Publishing for a file
//! nobody opened would be workspace-wide analysis, which this server does not
//! do, and [`Documents::to_republish`] is where that boundary sits. It answers the
//! other half of the rule too — editing one document re-analyses every open
//! document whose graph contains it — out of the reverse index
//! [`Documents::record_graph`] builds from the analysis that has just run,
//! rather than by re-walking anything.
//!
//! **An answer computed for a version the client has already replaced is
//! dropped rather than sent**, which is what
//! `rule:ide/the-server-is-synchronous` asks of this stage:
//! [`analyse_current`] refuses to start one and [`Documents::is_current`] is
//! asked again before an answer goes out. The analysis thread that rule also
//! names arrives with the first answer that has somewhere to go — spawning it
//! before there is a diagnostic to publish buys a channel and an ownership
//! question and nothing else, and the policy above is about versions rather
//! than about threads.
//!
//! A URI is a document's identity on the wire and a path is its identity to the
//! compiler, so [`path_of`] and [`uri_of`] convert between the two here and
//! nowhere else. Only a `file:` URI has a path: a document opened under any
//! other scheme is held and analysed as nothing, because its `require` targets
//! have no directory to resolve against.
//!
//! # What it costs
//!
//! [`Documents::overlay`] copies the text of every open buffer into the source
//! map on each call, so one analysis costs the size of all open buffers.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use lsp_types::Uri;
use nvs_diagnostics::{BytePos, Diagnostics, SourceFile, SourceId, SourceMap, Span, canonical_key};
use nvs_hir::lenders::Survey;
use nvs_hir::{AutoloadMap, Lender, Loaded, Module, resolve_program_linted};
use nvs_syntax::{SyntaxIndex, Trivia};
use nvs_types::deprecated::Notices;
use nvs_types::{ExprTypeTable, LocalBinding, TypeId, TypeInterner};
use rustc_hash::FxHashMap;

use crate::session::Session;
use crate::stubs::Stubs;

/// One open buffer: what the editor holds, which is not what is on disk.
#[derive(Debug, Clone)]
pub struct Document {
    uri: Uri,
    path: Option<PathBuf>,
    /// `path` under `canonical_key`, resolved once when the document opens.
    key: Option<PathBuf>,
    /// Whether `path` resolved when the document opened, so its file exists
    /// and [`Documents::raise`] keeps its key for [`key_of`].
    resolved: bool,
    version: i32,
    text: String,
}

impl Document {
    /// Its identity on the wire.
    #[must_use]
    pub const fn uri(&self) -> &Uri {
        &self.uri
    }

    /// The file it is a buffer for, when its URI names one.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The version the client stamped this text with.
    #[must_use]
    pub const fn version(&self) -> i32 {
        self.version
    }

    /// The text, byte for byte as the client sent it.
    ///
    /// Nothing is normalised on the way in: a CRLF document keeps its CRLFs and
    /// a leading BOM stays where it is, because spans are byte offsets and
    /// rewriting a line ending server-side would shift every column in the file
    /// (`rule:ide/positions-have-one-home`).
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// Every document the client has opened and not yet closed.
#[derive(Debug, Default)]
pub struct Documents {
    buffers: HashMap<Uri, Document>,
    /// For each open document, every file its last analysis read, under
    /// `canonical_key`. The reverse index the rule's last paragraph asks for:
    /// the graph is already in hand from the analysis that produced that
    /// document's diagnostics, so keeping it is cheaper than deriving it.
    graphs: HashMap<Uri, Vec<PathBuf>>,
    /// Every program [`survey`](Self::survey) found that declares `autoload`,
    /// in entry-path order, which is what makes [`lender_for`](Self::lender_for)
    /// a deterministic choice. One resolved map per such program, held for the
    /// session. Shared with every [`Snapshot`], and copied on write only while
    /// one is alive.
    lenders: Arc<Vec<Lender>>,
    /// The root the last [`survey`](Self::survey) walked, under its
    /// `canonical_key`, or `None` when it walked the open documents alone.
    /// [`open`](Self::open) searches the folder this walk skipped on the way
    /// to an opened file.
    walked: Option<PathBuf>,
    /// Every file a search around an opened file walked since the last survey,
    /// so opening a file in the same skipped folder again reads nothing. It
    /// spends one path per `.nvs` file under each skipped folder a file was
    /// opened in, and the next survey empties it.
    around: HashSet<PathBuf>,
    /// Where the `Core` stub tree is written, for a jump to a name no source
    /// file declares (`crate::stubs`); `None` is a server nobody told and no
    /// cache directory to fall back to, whose `Core` jumps open nothing.
    stubs: Option<Stubs>,
    /// The last analysis of each open document, which every request about
    /// that document reads through [`analysed`](Self::analysed). It spends one
    /// [`Analysed`] per open document. Every change to the store empties it,
    /// because an open buffer is overlaid on every other document's graph.
    kept: RefCell<HashMap<Uri, Kept>>,
    /// The store's revision. Every change the server learns of raises it: an
    /// edit, an open, a close, and a file changed on disk ([`raise`](Self::raise)).
    /// A kept analysis is used again only at the revision it was kept at, so a
    /// request stats no file to learn that nothing changed.
    revision: Cell<u64>,
    /// The hash of the last diagnostics sent for each open document, with the
    /// version they were about ([`sent_moved`](Self::sent_moved)). A settle
    /// sends a document again only where it moved. It spends 32 bytes per
    /// open document, freed when the document closes.
    sent: RefCell<HashMap<Uri, blake3::Hash>>,
    /// The last semantic tokens answer for each open document, under the
    /// result id it was sent with, so a `semanticTokens/full/delta` request
    /// answers only the tokens that changed
    /// ([`tokens_since`](Self::tokens_since)). It spends one token array per
    /// open document, freed when the document closes.
    tokens: RefCell<HashMap<Uri, (String, Vec<lsp_types::SemanticToken>)>>,
    /// The last `nvs/fileKinds` list sent, under its revision, so the next
    /// answer sends only what changed ([`crate::file_kinds::Sent`] says what
    /// it spends).
    file_kinds: RefCell<crate::file_kinds::Sent>,
    /// The last parse and checked output of every file an analysis loaded,
    /// and the interner they name types against, so a file whose inputs did
    /// not change is neither parsed nor checked again. [`Session`] says what
    /// it spends.
    session: RefCell<Session>,
    /// The configuration tree of each directory an analysis ran in, and each
    /// extension set, kept until a file they were read from changes.
    /// [`crate::tree_cache`] says what it spends.
    trees: RefCell<crate::tree_cache::TreeCache>,
    /// Every entry analysed against the session, under `canonical_key`, which
    /// a rebuild of the type table checks again ([`rebuild`](Self::rebuild)).
    /// `true` where an analysis checked its program ([`analyse_file`] and the
    /// index's analysis on the server's thread), and `false` where it checked
    /// the open document alone ([`analyse`]).
    /// It spends one path per entry analysed on the server's thread, and an
    /// entry is freed once it leaves the tree.
    entries: RefCell<std::collections::BTreeMap<PathBuf, bool>>,
    /// Where each file's record is kept between analyses (`crate::records`),
    /// or `None` for a server nobody gave a store.
    store: Option<Arc<dyn crate::Store>>,
    /// Each file an analysis on this thread checked since its record was last
    /// written, with its canonical path, its text digest and the front-end key
    /// it was checked under. A settle's end writes the record of each one whose
    /// text is the disk's ([`save_settled`](Self::save_settled)), and keeps
    /// the rest: the files of an unsaved buffer. The short and the long idle
    /// write what is the disk's by then and drop the rest. It spends one path
    /// and 64 bytes per file checked and not written, at most one per open
    /// buffer between two idles.
    unsaved: RefCell<FxHashMap<SourceId, Unsaved>>,
    /// The declarations of its test folder, for each plain file whose analysis
    /// needed them (`nvs_hir::lenders::Lent`). Shared with every [`Snapshot`],
    /// so a worker's analysis keeps what it gathered. It spends one path per
    /// name, and one path and 32 bytes per file of the folder, for each such
    /// file. [`resurvey`](Self::resurvey) frees each table the changed file
    /// touches.
    siblings: Siblings,
    /// The files a survey parsed through the session's cache since the index
    /// last took the count ([`take_surveyed_parses`](Self::take_surveyed_parses)).
    /// An analysis then reads that parse and counts none, so the index adds
    /// these to its own work.
    surveyed_parses: Cell<usize>,
}

/// The test-folder tables of [`Documents::siblings`], under each plain file's
/// `canonical_key`, as one reader sees them. The store and every [`Snapshot`]
/// share the tables.
///
/// Each reader also has the number of changes the tables had seen when it was
/// taken. A worker that started before a change read the files as they were. Its
/// table may come after the change freed the older ones, so
/// [`keep`](Self::keep) drops it, and the file's next analysis gathers again.
#[derive(Clone, Debug, Default)]
pub(crate) struct Siblings {
    shared: Arc<parking_lot::Mutex<SiblingTables>>,
    seen: u64,
}

/// The shared half of [`Siblings`]: the tables, and how many changes they have
/// seen.
#[derive(Debug, Default)]
struct SiblingTables {
    of: HashMap<PathBuf, Arc<SiblingTable>>,
    changes: u64,
}

/// The table of a test folder, with the text it read of each file.
#[derive(Debug)]
struct SiblingTable {
    lent: nvs_hir::lenders::Lent,
    /// The hash of each file's text, in the order of
    /// [`read`](nvs_hir::lenders::Lent::read). A file the table could not read
    /// has none.
    texts: Vec<Option<[u8; 32]>>,
}

impl SiblingTable {
    /// The table for the file `entry`, whose project is `root`, read through
    /// the open buffers of `reads`.
    fn gather(reads: &impl Reads, root: &Path, entry: &Path) -> Self {
        let mut map = SourceMap::new();
        reads.overlay(&mut map);
        let (lent, map) =
            nvs_hir::lenders::Lent::gather_in(root, entry, reads.lender_for(entry), map);
        let mut table = Self {
            texts: vec![None; lent.read().len()],
            lent,
        };
        for file in map.files() {
            if let Some(at) = table.place_of(file) {
                table.texts[at] = Some(file.text_hash());
            }
        }
        table
    }

    /// Where `file` is in the list of the files this table read.
    fn place_of(&self, file: &SourceFile) -> Option<usize> {
        let key = file.canonical()?;
        self.lent
            .read()
            .binary_search_by(|read| read.as_path().cmp(&*key))
            .ok()
    }

    /// Whether every file that both `analysed` and this table read had the same
    /// text each time. A save is a truncate and a write, so a file can be empty
    /// at one read and whole at the next.
    fn agrees(&self, analysed: &Analysed) -> bool {
        analysed.map.files().all(|file| {
            self.place_of(file)
                .is_none_or(|at| self.texts[at] == Some(file.text_hash()))
        })
    }
}

impl Siblings {
    /// The table kept for the file under `key`.
    fn table_of(&self, key: &Path) -> Option<Arc<SiblingTable>> {
        self.shared.lock().of.get(key).cloned()
    }

    /// Keeps `table` for the file under `key`, unless a change came since this
    /// reader was taken.
    fn keep(&self, key: &Path, table: &Arc<SiblingTable>) {
        let mut tables = self.shared.lock();
        if tables.changes == self.seen {
            tables.of.insert(key.to_path_buf(), Arc::clone(table));
        }
    }

    /// Frees each table `stale` names, and counts one change.
    fn forget(&mut self, stale: impl Fn(&nvs_hir::lenders::Lent) -> bool) {
        let mut tables = self.shared.lock();
        tables.of.retain(|_, table| !stale(&table.lent));
        tables.changes += 1;
        self.seen = tables.changes;
    }

    /// Frees `table`, the one kept for the file under `key`, unless another
    /// reader kept a newer one since.
    fn free(&self, key: &Path, table: &Arc<SiblingTable>) {
        let mut tables = self.shared.lock();
        if tables
            .of
            .get(key)
            .is_some_and(|kept| Arc::ptr_eq(kept, table))
        {
            tables.of.remove(key);
        }
    }
}

/// A file whose record is not written yet: its canonical path, its text
/// digest and the front-end key it was checked under.
type Unsaved = (PathBuf, [u8; 32], [u8; 32]);

/// One kept analysis, and the revision of the store it was kept at.
#[derive(Debug)]
struct Kept {
    analysed: Rc<Analysed>,
    revision: u64,
}

thread_local! {
    /// Each path [`key_of`] resolved on this thread since the store's revision
    /// last rose, with its `canonical_key`. It spends one pair of paths per
    /// distinct path a request names, at most one per file of the tree, and
    /// every [`Documents::raise`] frees it.
    static KEYS: RefCell<HashMap<PathBuf, PathBuf>> = RefCell::new(HashMap::new());
}

/// `path` under `canonical_key`, resolved once per revision of the store
/// where the path names a file that exists.
///
/// A request names the open document by the path its URI spells, and the
/// index keys every file under `canonical_key`. Resolving that path is one
/// `canonicalize` call per lookup, so a request reads the key resolved at this
/// revision and touches no file. A path's key changes only when a file or a
/// folder on its way is created, moved or deleted, and each of those reaches
/// the store as a watched change, which raises the revision.
#[must_use]
pub(crate) fn key_of(path: &Path) -> PathBuf {
    KEYS.with_borrow_mut(|keys| {
        if let Some(key) = keys.get(path) {
            return key.clone();
        }
        // A path that does not resolve is not kept: it may be a file that
        // does not exist yet, and its folders may be created later, which
        // moves its key. A path that resolves names a file that exists, so it
        // is kept, and so is its key, as its own key. On Linux and macOS the
        // two are often the same path.
        let Some(key) = nvs_diagnostics::resolved_key(path) else {
            return nvs_diagnostics::folder_key(path);
        };
        keys.insert(path.to_path_buf(), key.clone());
        keys.insert(key.clone(), key.clone());
        key
    })
}

/// Only the parses of the session's cache, so a survey's walk keeps no class
/// graph in it: the cache's graph is the last analysis's.
struct ParsesOnly<'a>(&'a mut crate::parse_cache::ParseCache);

impl nvs_hir::Parses for ParsesOnly<'_> {
    fn parse(
        &mut self,
        src: &SourceFile,
        diags: &mut Diagnostics,
    ) -> Arc<Vec<nvs_syntax::ast::Stmt>> {
        nvs_hir::Parses::parse(self.0, src, diags)
    }
}

impl Documents {
    /// Every lender among `paths`, found by one search with the open buffers in
    /// front of the files under them. Every program the search walks shares
    /// it, so a library many programs reach is read and parsed once per
    /// search.
    ///
    /// The search loads each file at the id the session's parse cache pins it
    /// at, and parses through that cache. So the index's analyses read the
    /// survey's parses, and a cold index parses each file once. **What it
    /// spends:** nothing more. A file the survey reads and no analysis reads
    /// keeps its parse until the index's next settle frees it.
    fn surveyed<'a>(&self, paths: impl IntoIterator<Item = &'a Path>) -> Vec<Lender> {
        let mut session = self.session.borrow_mut();
        let parses = &mut session.parses;
        let mut survey = Survey::over(parses.map());
        self.overlay(survey.map_mut());
        let misses = parses.misses();
        let mut cache = ParsesOnly(parses);
        let found = paths
            .into_iter()
            .filter_map(|path| Lender::walk_through(&mut survey, path, &mut cache))
            .collect();
        parses.keep_pins(&mut survey.into_map());
        self.surveyed_parses
            .set(self.surveyed_parses.get() + (parses.misses() - misses));
        found
    }

    /// How many files the surveys parsed since the last call, and the count
    /// starts again from zero. The index adds it to its work.
    pub(crate) fn take_surveyed_parses(&self) -> usize {
        self.surveyed_parses.replace(0)
    }
}

impl Documents {
    /// A store with nothing open.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Frees the kept parse and checked output of every file `keep` says has
    /// left the tree. The index calls it once every waiting entry is settled.
    pub fn settled(&self, keep: impl Fn(&Path) -> bool) {
        self.entries.borrow_mut().retain(|entry, _| keep(entry));
        self.session.borrow_mut().settled(keep);
    }

    /// Frees the lists of the last check, which only the caller right after
    /// it reads ([`crate::graph::Graph::forget_last_check`]). The server
    /// calls it when it rests after work.
    pub fn rested(&self) {
        self.session.borrow_mut().forget_last_check();
    }

    /// Frees the parse, the checked output and the recorded reads of every
    /// file no open document's program reads, and returns how many files the
    /// change graph still keeps a parse of. It is the short idle's step
    /// (`rule:programs/memory-comes-back-to-its-baseline`). An open document's
    /// kept analysis and the files of its program stay, because the developer
    /// is looking at them. The next analysis that reads a freed file parses
    /// and checks it again, as a cold one does.
    pub fn idle(&self) -> usize {
        self.save_settled();
        self.unsaved.borrow_mut().clear();
        let needed: HashSet<&Path> = self
            .graphs
            .values()
            .flatten()
            .map(PathBuf::as_path)
            .chain(
                self.buffers
                    .values()
                    .filter_map(|document| document.key.as_deref()),
            )
            .collect();
        let mut session = self.session.borrow_mut();
        session.settled(|path| needed.contains(path));
        session.files_kept()
    }

    /// Frees the whole analysis state: every parse, checked output and recorded
    /// read, the interner, the configuration trees, each open document's kept
    /// analysis and its last semantic tokens, and the paths resolved this
    /// revision. It is the long idle's step
    /// (`rule:programs/memory-comes-back-to-its-baseline`). What stays is a
    /// function of the tree and of the open buffers alone: the buffers, the
    /// files each one's program read, the lenders and the hashes last sent.
    /// The record of each file checked since the last settle whose text is the
    /// disk's is written to the store first, as a settle writes it, so the next
    /// analysis reads the outputs of the files it does not change back from the
    /// store, and checks only the files it changed, as a warm one does. An
    /// unsaved buffer's file has no record, so the next analysis checks it
    /// again. It parses each file it reads again, and the next tokens request
    /// answers in full.
    ///
    /// The lenders are copied into a new list. A walk grows each list it
    /// fills, and a shared list that changes is copied at its length, so
    /// their room depends on which files changed before. The copy gives each
    /// list the room of its length, so the rest depends on the tree alone.
    /// Cost: one copy of the lenders per long idle.
    pub fn long_idle(&mut self) {
        self.lenders = Arc::new(self.lenders.iter().cloned().collect());
        self.save_settled();
        *self.unsaved.borrow_mut() = FxHashMap::default();
        *self.session.borrow_mut() = Session::default();
        *self.trees.borrow_mut() = crate::tree_cache::TreeCache::default();
        *self.kept.borrow_mut() = HashMap::new();
        *self.tokens.borrow_mut() = HashMap::new();
        *self.entries.borrow_mut() = std::collections::BTreeMap::new();
        KEYS.with_borrow_mut(|keys| *keys = HashMap::new());
        crate::free_thread_spares();
    }

    /// Gives the server the store each file's record is kept in between
    /// analyses (`crate::records`).
    pub fn set_store(&mut self, store: Arc<dyn crate::Store>) {
        self.store = Some(store);
    }

    /// Writes the record of each file checked since the last write whose text
    /// is the file on disk (`rule:ide/one-change-graph-answers-every-caller`).
    /// The server calls it once a settle's diagnostics are published, so a
    /// request waits on no disk write, and `nvs check` after a save reads what
    /// the editor proved. A file in no open buffer was read from disk. An open
    /// buffer's file is written only where the disk's bytes hash to the text
    /// it was checked with, so an unsaved buffer writes no record and the store
    /// does not grow with edits. **Cost:** one read and one hash of the file
    /// under each open buffer the settle checked, and one encode and one store
    /// write per file written.
    pub fn save_settled(&self) {
        if self.store.is_none() || self.unsaved.borrow().is_empty() {
            return;
        }
        let open: HashSet<&Path> = self
            .buffers
            .values()
            .filter_map(|document| document.key.as_deref())
            .collect();
        self.save_records(|path, text| {
            !open.contains(path)
                || std::fs::read(path).is_ok_and(|bytes| blake3::hash(&bytes).as_bytes() == text)
        });
    }

    /// Writes the record of each file checked since the last write that
    /// `write` accepts, whose output the session still keeps and names no
    /// other file, and keeps the files `write` turns down for a later write.
    /// A file whose output names another file has no record, and is checked
    /// again after the long idle.
    fn save_records(&self, write: impl Fn(&Path, &[u8; 32]) -> bool) {
        let Some(store) = &self.store else { return };
        let mut unsaved = self.unsaved.borrow_mut();
        let session = self.session.borrow();
        unsaved.retain(|&id, (path, text, front)| {
            if !write(path, text) {
                return true;
            }
            if let Some((key, payload)) = crate::records::of_file(&session, id, path, text, front) {
                crate::records::put(store.as_ref(), &key, &payload);
            }
            false
        });
    }

    /// Checks every entry the session analysed into the second type table a
    /// rebuild started, then moves the session to it in one step
    /// ([`crate::graph`]). Every request before the move read the first
    /// table. Returns how many files it checked, `0` when no rebuild waits.
    pub fn rebuild(&self) -> usize {
        if !self.session.borrow_mut().enter_next() {
            return 0;
        }
        let entries: Vec<(PathBuf, bool)> = self
            .entries
            .borrow()
            .iter()
            .map(|(entry, whole)| (entry.clone(), *whole))
            .collect();
        let mut checked = 0;
        for (entry, whole) in entries {
            let (mut session, mut trees) = self.caches();
            let at = Entry {
                path: &entry,
                key: &entry,
            };
            // A program that cannot be loaded any more has nothing to check.
            let _ = analyse_through(
                self,
                &mut session,
                &mut trees,
                at,
                0,
                None,
                &|file| !whole && file != entry.as_path(),
                true,
            );
            checked += session.recomputed().len();
        }
        self.session.borrow_mut().move_to_next();
        checked
    }

    /// Records that the entry under the canonical `key` was analysed against
    /// the session, so a rebuild checks its whole program again. Two entries
    /// that read one file check it once: the second finds its output current.
    pub(crate) fn analysed_whole(&self, key: &Path) {
        self.entries.borrow_mut().insert(key.to_path_buf(), true);
    }

    /// Whether a rebuild of the session's type table waits for
    /// [`rebuild`](Self::rebuild).
    #[must_use]
    pub fn rebuilding(&self) -> bool {
        self.session.borrow().rebuilding()
    }

    /// How many types the session's interner has interned, not counting the
    /// ones every check shares.
    #[must_use]
    pub fn interner_len(&self) -> usize {
        self.session.borrow().interner_len()
    }

    /// Marks the file at `path` in the change graph ([`crate::graph`]). Nothing
    /// is read or computed until an analysis loads the file.
    pub fn mark(&self, path: &Path) {
        self.raise();
        self.session.borrow_mut().mark(path);
    }

    /// Raises the store's revision, because a change the server learned of may
    /// have moved what a kept analysis or a resolved key read.
    ///
    /// Every edit, open and close raises it, and so does every file a watcher
    /// reports changed on disk, whoever watches. Nothing else does, so a
    /// request on a settled tree reads one number in place of one `stat` per
    /// file it depends on.
    ///
    /// It frees every key [`key_of`] kept, except each open document's that
    /// resolved when it opened. A request names an open document far more
    /// often than any other file, so it then resolves no path after a change.
    pub fn raise(&self) {
        self.revision.set(self.revision.get() + 1);
        KEYS.with_borrow_mut(|keys| {
            keys.clear();
            for document in self.buffers.values().filter(|document| document.resolved) {
                if let (Some(path), Some(key)) = (&document.path, &document.key) {
                    keys.insert(path.clone(), key.clone());
                    keys.insert(key.clone(), key.clone());
                }
            }
        });
    }

    /// The store's revision, which every [`raise`](Self::raise) moves.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision.get()
    }

    /// Takes back the mark of the file at `path`, whose text read from the
    /// disk at `stamp` is `text` ([`crate::graph::Graph::unmark`]).
    pub fn unmark(&self, path: &Path, text: &str, stamp: nvs_diagnostics::Stamp) {
        self.session.borrow_mut().unmark(path, text, stamp);
    }

    /// Forgets the file at `path`, which is gone from the disk, in the change
    /// graph ([`crate::graph::Graph::forget`]), and raises the revision.
    pub fn forget(&self, path: &Path) {
        self.raise();
        self.session.borrow_mut().forget(path);
    }

    /// The canonical path of every file marked since an analysis loaded it,
    /// sorted.
    #[must_use]
    pub fn marked(&self) -> Vec<PathBuf> {
        self.session.borrow().marked()
    }

    /// The files the last analysis checked again, each with the first of its
    /// recorded reads that moved.
    #[must_use]
    pub fn recomputed(&self) -> Vec<crate::graph::Recomputed> {
        self.session.borrow().recomputed().to_vec()
    }

    /// How many files the change graph parsed since the store was made.
    #[must_use]
    pub fn parsed(&self) -> usize {
        self.session.borrow().parsed()
    }

    /// How many files' parts of the signatures the change graph collected,
    /// and how many times it folded them whole, since its current tables
    /// were made.
    #[must_use]
    pub fn signature_work(&self) -> (usize, usize) {
        let session = self.session.borrow();
        (
            session.checks.signature_parts(),
            session.checks.signature_folds(),
        )
    }

    /// How many times each whole-program table the change graph keeps as a
    /// fold ran its passes, since its current tables were made.
    #[must_use]
    pub fn table_work(&self) -> nvs_types::partial::TableFolds {
        self.session.borrow().checks.table_folds()
    }

    /// How many times the server's own analyses computed an entry's
    /// unused-`use` warnings and its copy warnings, since the store was made.
    #[must_use]
    pub fn warning_work(&self) -> (usize, usize) {
        self.session.borrow().warning_work()
    }

    /// How many files' parts of the class graph the server's own analyses
    /// resolved, and how many times they folded the parts into a graph,
    /// since the store was made.
    #[must_use]
    pub fn class_graph_work(&self) -> (usize, usize) {
        let session = self.session.borrow();
        (
            session.parses.links.resolved(),
            session.parses.links.folds(),
        )
    }

    /// How many times the session dropped its interner, and every checked
    /// output with it, because the interner had doubled since its first
    /// settle.
    #[must_use]
    pub fn interner_rebuilds(&self) -> usize {
        self.session.borrow().rebuilds()
    }

    /// Names the stub tree every analysis out of this store answers `Core`
    /// jumps from.
    pub fn set_stubs(&mut self, stubs: Option<Stubs>) {
        self.kept.get_mut().clear();
        self.raise();
        self.stubs = stubs;
    }

    /// The stub tree, if one was named.
    #[must_use]
    pub fn stubs(&self) -> Option<&Stubs> {
        self.stubs.as_ref()
    }

    /// `textDocument/didOpen`.
    ///
    /// Opening a URI that is already open replaces the buffer, which is what a
    /// client that reopened a document without closing it means.
    ///
    /// A file in a folder the survey skipped, such as one `.gitignore` names,
    /// also searches that folder for the program that loads it
    /// ([`nvs_hir::lenders::around`]).
    pub fn open(&mut self, uri: Uri, version: i32, text: String) {
        self.kept.get_mut().clear();
        self.raise();
        let path = path_of(&uri);
        let resolved = path.as_deref().and_then(nvs_diagnostics::resolved_key);
        let key = resolved
            .clone()
            .or_else(|| path.as_deref().map(nvs_diagnostics::folder_key));
        if let Some(key) = &key {
            self.survey_around(key);
        }
        self.buffers.insert(
            uri.clone(),
            Document {
                uri,
                path,
                key,
                resolved: resolved.is_some(),
                version,
                text,
            },
        );
    }

    /// Adds the programs in the folder the survey skipped on the way to the
    /// file under `key`, a `canonical_key`, and in each folder skipped inside
    /// that one, to the lenders.
    ///
    /// Nothing is read when the survey walked no root, when nothing above
    /// the file was skipped, or when every file there was walked already.
    fn survey_around(&mut self, key: &Path) {
        let Some(root) = self.walked.clone() else {
            return;
        };
        let fresh: Vec<PathBuf> = nvs_hir::lenders::around(&root, key)
            .into_iter()
            .filter(|file| !self.around.contains(file))
            .collect();
        if fresh.is_empty() {
            return;
        }
        let found = self.surveyed(fresh.iter().map(PathBuf::as_path));
        self.around.extend(fresh);
        self.kept.get_mut().clear();
        self.raise();
        let lenders = Arc::make_mut(&mut self.lenders);
        lenders.retain(|lender| !found.iter().any(|new| new.entry() == lender.entry()));
        lenders.extend(found);
        lenders.sort_by(|a, b| a.entry().cmp(b.entry()));
        // `make_mut` clones the list when a job shares it, and a clone has no spare room. So
        // the list keeps none either way, and the resting heap does not depend on whether a job
        // shared the list at this change. Each lender is built in its clone's layout
        // (`Lender::walk`). Cost: a move of the list only when it grew past its room.
        lenders.shrink_to_fit();
    }

    /// `textDocument/didChange` with no range, where `text` is the whole
    /// document.
    ///
    /// A change for a document nobody opened is dropped rather than opening
    /// one: the protocol sends `didOpen` first, and a store that invented a
    /// document here would hold a buffer no `didClose` ever removes. Versions
    /// are not compared, because one connection delivers its notifications in
    /// order and the last to arrive is the newest by construction.
    ///
    /// Returns whether a buffer was there to change.
    pub fn change(&mut self, uri: &Uri, version: i32, text: String) -> bool {
        if !self.buffers.contains_key(uri) {
            return false;
        }
        self.kept.get_mut().clear();
        self.raise();
        let Some(document) = self.buffers.get_mut(uri) else {
            return false;
        };
        document.version = version;
        document.text = text;
        true
    }

    /// `textDocument/didChange` under `INCREMENTAL` sync: `text` replaces the
    /// part of the document `range` covers, in the negotiated `encoding`.
    ///
    /// The offsets are `nvs_diagnostics`'s, which owns every position
    /// conversion (`rule:ide/positions-have-one-home`), and a position past the
    /// end is clamped as that conversion clamps one. A change for a document
    /// nobody opened is dropped, as [`change`](Self::change) drops one.
    ///
    /// Returns whether a buffer was there to change.
    pub fn change_range(
        &mut self,
        uri: &Uri,
        version: i32,
        range: lsp_types::Range,
        text: &str,
        encoding: nvs_diagnostics::PositionEncoding,
    ) -> bool {
        if !self.buffers.contains_key(uri) {
            return false;
        }
        self.kept.get_mut().clear();
        self.raise();
        let Some(document) = self.buffers.get_mut(uri) else {
            return false;
        };
        splice(&mut document.text, range, text, encoding);
        document.version = version;
        true
    }

    /// `textDocument/didClose`, which drops the buffer and its recorded graph.
    ///
    /// The graph goes with it: nothing is published for a closed document, so
    /// the reverse index has nothing left to answer about it, and an entry per
    /// file ever opened is a store that grows with the session rather than with
    /// what is open.
    ///
    /// Returns whether a buffer was there to close.
    pub fn close(&mut self, uri: &Uri) -> bool {
        self.kept.get_mut().clear();
        self.raise();
        self.graphs.remove(uri);
        self.sent.get_mut().remove(uri);
        self.tokens.get_mut().remove(uri);
        self.buffers.remove(uri).is_some()
    }

    /// Keeps `data` as the semantic tokens last sent for `uri`, and gives the
    /// result id to send with it. The id is the store's revision, because two
    /// answers at one revision are the same. A document that is not open keeps
    /// nothing and gets no id.
    pub(crate) fn keep_tokens(
        &self,
        uri: &Uri,
        data: &[lsp_types::SemanticToken],
    ) -> Option<String> {
        if !self.buffers.contains_key(uri) {
            return None;
        }
        let id = self.revision.get().to_string();
        self.tokens
            .borrow_mut()
            .insert(uri.clone(), (id.clone(), data.to_vec()));
        Some(id)
    }

    /// Takes the semantic tokens last sent for `uri`, when they were sent under
    /// `result_id`. The answer that reads them keeps its own in their place.
    pub(crate) fn tokens_since(
        &self,
        uri: &Uri,
        result_id: &str,
    ) -> Option<Vec<lsp_types::SemanticToken>> {
        let mut tokens = self.tokens.borrow_mut();
        if tokens.get(uri)?.0 != result_id {
            return None;
        }
        tokens.remove(uri).map(|(_, data)| data)
    }

    /// The `nvs/fileKinds` list last sent, which [`crate::file_kinds::delta`]
    /// compares the current list with and then replaces.
    pub(crate) fn file_kinds_sent(&self) -> std::cell::RefMut<'_, crate::file_kinds::Sent> {
        self.file_kinds.borrow_mut()
    }

    /// Whether `sent` is not the hash last recorded for `uri`. It is then
    /// recorded, so the caller sends the diagnostics it hashed. A document that
    /// is not open records nothing, and is reported as moved.
    pub(crate) fn sent_moved(&self, uri: &Uri, sent: blake3::Hash) -> bool {
        if !self.buffers.contains_key(uri) {
            return true;
        }
        self.sent.borrow_mut().insert(uri.clone(), sent) != Some(sent)
    }

    /// The buffer for `uri`, if it is open.
    #[must_use]
    pub fn get(&self, uri: &Uri) -> Option<&Document> {
        self.buffers.get(uri)
    }

    /// Every open document, in no particular order.
    pub fn iter(&self) -> impl Iterator<Item = &Document> {
        self.buffers.values()
    }

    /// How many documents are open.
    #[must_use]
    pub fn len(&self) -> usize {
        self.buffers.len()
    }

    /// Whether nothing is open.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.buffers.is_empty()
    }

    /// Registers every open buffer on `map`, so a graph resolved through it
    /// reads the unsaved text rather than the file under it.
    ///
    /// Every buffer, not the entry document's alone: the file being edited in
    /// another tab is exactly the one whose staleness would be visible.
    pub fn overlay(&self, map: &mut SourceMap) {
        for document in self.buffers.values() {
            if let Some(key) = &document.key {
                map.overlay_key(key.clone(), document.text.clone());
            }
        }
    }

    /// Finds every program under the tree `scope` selects that declares
    /// `autoload`, replacing whatever an earlier survey found.
    ///
    /// Run once, before the first analysis, so an autoloaded file already
    /// resolves through its program's map the first time it is read —
    /// [`crate::SymbolIndex::build`] included, which is why this comes before
    /// it. [`resurvey`](Self::resurvey) keeps the answer current after that.
    pub fn survey(&mut self, scope: crate::CheckScope, root: Option<&Path>) {
        let tree = crate::index::tree(self, scope, root);
        self.survey_tree(
            &tree,
            root.filter(|_| scope == crate::CheckScope::Workspace),
        );
    }

    /// [`survey`](Self::survey) over a tree [`crate::index::tree`] already
    /// walked, so a start that builds its index from the same tree walks the
    /// workspace once. `walked` is the root that tree walked, if it walked one.
    /// Each open document in a folder that walk skipped then searches that
    /// folder, as [`open`](Self::open) does.
    pub(crate) fn survey_tree(&mut self, tree: &[(PathBuf, i32)], walked: Option<&Path>) {
        let mut lenders = self.surveyed(tree.iter().map(|(path, _)| path.as_path()));
        // No spare room, the room `resurvey` leaves and the room a clone of the list has.
        lenders.shrink_to_fit();
        self.kept.get_mut().clear();
        self.raise();
        self.lenders = Arc::new(lenders);
        self.walked = walked.map(canonical_key);
        self.around.clear();
        self.siblings.forget(|_| true);
        let open: Vec<PathBuf> = self
            .buffers
            .values()
            .filter_map(|document| document.key.clone())
            .collect();
        for path in open {
            self.survey_around(&path);
        }
    }

    /// [`survey`](Self::survey)'s answer, taken from an index file that stored
    /// it, so no file is read. `lenders` is what a survey of the workspace
    /// `root` found, sorted by entry, as [`crate::SymbolIndex::take_lenders`]
    /// gives it. The store must have no open document.
    pub fn lend(&mut self, mut lenders: Vec<Lender>, root: &Path) {
        debug_assert!(
            self.buffers.is_empty(),
            "a stored survey read the disk, not an open buffer"
        );
        lenders.shrink_to_fit();
        self.kept.get_mut().clear();
        self.raise();
        self.lenders = Arc::new(lenders);
        self.walked = Some(canonical_key(root));
        self.around.clear();
        self.siblings.forget(|_| true);
    }

    /// The lenders the last survey found, sorted by entry.
    #[must_use]
    pub fn lenders(&self) -> &[Lender] {
        &self.lenders
    }

    /// [`survey`](Self::survey), for the one file that changed: `changed`
    /// itself, every lender whose declarations it wrote, and — when its text
    /// holds `require` — every lender whose walk read it, are walked again,
    /// and no other file is read.
    ///
    /// The `require` test is what keeps an edit to a required class cheap:
    /// only a `require` can change what a lender reads, so a file holding none
    /// costs one search of its text. A file that stops holding the keyword
    /// leaves the lender's read set stale until its next walk, which lends a
    /// map to a file no longer required and nothing else.
    ///
    /// Each test-folder table the changed file touches is freed too, so the
    /// next analysis of a file that used it gathers it again.
    pub fn resurvey(&mut self, changed: &Path) {
        self.kept.get_mut().clear();
        self.raise();
        let key = canonical_key(changed);
        self.siblings.forget(|lent| lent.touches(&key));
        let requires = self.holds(&key, "require");
        let mut entries: Vec<PathBuf> = self
            .lenders
            .iter()
            .filter(|lender| {
                lender.entry() == key
                    || lender.declaring().contains(&key)
                    || (requires && lender.reads().contains(&key))
            })
            .map(|lender| lender.entry().to_path_buf())
            .collect();
        entries.push(key);
        entries.sort();
        entries.dedup();

        Arc::make_mut(&mut self.lenders)
            .retain(|lender| !entries.iter().any(|entry| entry == lender.entry()));
        let found = self.surveyed(entries.iter().map(PathBuf::as_path));
        let lenders = Arc::make_mut(&mut self.lenders);
        lenders.extend(found);
        lenders.sort_by(|a, b| a.entry().cmp(b.entry()));
        // `make_mut` clones the list when a job shares it, and a clone has no spare room. So
        // the list keeps none either way, and the resting heap does not depend on whether a job
        // shared the list at this change. Each lender is built in its clone's layout
        // (`Lender::walk`). Cost: a move of the list only when it grew past its room.
        lenders.shrink_to_fit();
    }

    /// The program `path` borrows its `autoload` map from, as
    /// [`nvs_hir::lenders::choose`] picks it in entry-path order: the first
    /// that owns the file, else the first that lends to it by the directory
    /// test.
    ///
    /// One program and not a union, because two programs sharing a source tree
    /// may give one prefix different roots, and a union of their maps is a map
    /// neither of them runs with. A lender never borrows: it has a map of its
    /// own, and `nvs check` analyses it through exactly that one. The
    /// directory test is the editor's half of a directory run under
    /// `nvs test`, which requires every file under the directory into one
    /// program, and it is held to plain files because a file that requires or
    /// declares anything starts a program of its own.
    ///
    /// `key` is the file's `canonical_key`, which the caller resolved once.
    fn lender_for(&self, key: &Path) -> Option<&Lender> {
        lender_among(&self.lenders, key, || self.text_of(key))
    }

    /// Whether the text of the file under `key`, a `canonical_key` — the open
    /// buffer, or the file under it — holds `keyword`.
    fn holds(&self, key: &Path, keyword: &str) -> bool {
        self.text_of(key).is_some_and(|text| text.contains(keyword))
    }

    /// The text of the file under `key`, a `canonical_key`: the open buffer
    /// for it, or the file on disk. Only that one buffer is copied.
    fn text_of(&self, key: &Path) -> Option<String> {
        if let Some(document) = self
            .buffers
            .values()
            .find(|document| document.key.as_deref() == Some(key))
        {
            return Some(document.text.clone());
        }
        let mut map = SourceMap::new();
        map.load(key).ok().map(|id| map.file(id).text().to_owned())
    }

    /// Records every file `uri`'s last analysis read.
    ///
    /// The walk loads every file under its `canonical_key` but the entry,
    /// which it loads by the document's path. So the entry takes the key the
    /// document stored when it opened, and no path is resolved here.
    ///
    /// A document that is not open records nothing, so the index never holds a
    /// graph for something [`close`](Self::close) will not clear.
    pub fn record_graph(&mut self, uri: &Uri, files: impl IntoIterator<Item = PathBuf>) {
        if !self.buffers.contains_key(uri) {
            return;
        }
        let document = &self.buffers[uri];
        let files = files
            .into_iter()
            .map(|file| match (&document.path, &document.key) {
                (Some(path), Some(key)) if file == *path => key.clone(),
                _ => file,
            })
            .collect();
        self.graphs.insert(uri.clone(), files);
    }

    /// Whether every open document whose last analysis read the file at the
    /// canonical `key` has that analysis kept, and it loaded the text that
    /// hashes to `content`.
    ///
    /// An open reader's diagnostics come from its kept analysis, which may
    /// have loaded the file at another moment than the analysis that built
    /// the file's index record. A watcher event is skipped only when both
    /// loaded the text on disk ([`crate::server`]'s `moved_sources`). A reader
    /// with no kept analysis, after the long idle, is never taken to agree.
    /// **Cost:** one hash of the file's text per open reader of it, on a
    /// watcher event only.
    pub(crate) fn readers_loaded(&self, key: &Path, content: nvs_config::cache::Digest) -> bool {
        let kept = self.kept.borrow();
        self.graphs
            .iter()
            .filter(|(_, files)| files.iter().any(|file| file == key))
            .all(|(uri, _)| {
                kept.get(uri).is_some_and(|kept| {
                    kept.analysed
                        .map
                        .files()
                        .find(|file| file.canonical().is_some_and(|loaded| *loaded == *key))
                        .is_some_and(|file| file.text_hash() == *content.as_bytes())
                })
            })
    }

    /// [`analyse`] of `uri`, or the analysis already kept for the version on
    /// screen.
    ///
    /// A kept analysis is used again only at the revision it was kept at, so
    /// the check reads one number and no file. A file another program writes
    /// reaches the store as a watched change, which raises the revision
    /// ([`raise`](Self::raise)), and the next request analyses again.
    #[must_use]
    pub fn analysed(&self, uri: &Uri) -> Option<Rc<Analysed>> {
        let version = self.get(uri)?.version;
        if let Some(kept) = self.kept.borrow().get(uri)
            && kept.analysed.version == version
            && kept.revision == self.revision.get()
        {
            return Some(Rc::clone(&kept.analysed));
        }
        Some(self.keep(uri, analyse(self, uri)?))
    }

    /// Keeps `analysed` as the analysis of `uri` that [`analysed`](Self::analysed)
    /// returns until the store changes, and returns it.
    ///
    /// The server keeps each analysis it published diagnostics from, so the
    /// request that follows an edit does not walk the same version again.
    pub fn keep(&self, uri: &Uri, analysed: Analysed) -> Rc<Analysed> {
        let revision = self.revision.get();
        let analysed = Rc::new(analysed);
        if self.is_current(uri, analysed.version) {
            self.kept.borrow_mut().insert(
                uri.clone(),
                Kept {
                    analysed: Rc::clone(&analysed),
                    revision,
                },
            );
        }
        analysed
    }

    /// Whether `version` is still the version of `uri` the client is looking
    /// at, which is what makes an answer worth sending.
    ///
    /// A second edit arriving while the first is being analysed makes the first
    /// answer one about a document nobody has on screen any more
    /// (`rule:ide/the-server-is-synchronous`), and the version it ran for is
    /// the only thing that says so. Asked twice: before a walk starts, by
    /// [`analyse_current`], and again before its answer is sent, because the
    /// keystroke that supersedes it can land at either moment.
    ///
    /// A document that has been closed is current at no version at all.
    #[must_use]
    pub fn is_current(&self, uri: &Uri, version: i32) -> bool {
        self.get(uri)
            .is_some_and(|document| document.version == version)
    }

    /// Every open document that has to be analysed again now `changed` has been
    /// edited, sorted by URI so a publish order is deterministic.
    ///
    /// That is the edited document itself when it is open, and every open
    /// document whose last analysis read it — an open `a.nvs` that requires the
    /// edited `b.nvs` is stale until touched otherwise, which reads as the
    /// server being wrong. Nothing else: a document nobody opened is not
    /// published for at all.
    #[must_use]
    pub fn to_republish(&self, changed: &Path) -> Vec<&Uri> {
        let changed = canonical_key(changed);
        let mut republish: Vec<&Uri> = self
            .buffers
            .values()
            .filter(|document| {
                document.key.as_ref() == Some(&changed)
                    || self
                        .graphs
                        .get(&document.uri)
                        .is_some_and(|files| files.contains(&changed))
            })
            .map(Document::uri)
            .collect();
        republish.sort();
        republish
    }

    /// Every open document whose last analysis read `key`, or a path under
    /// it, sorted by URI. `key` is a `canonical_key`, so a file
    /// that is gone and a file that was never there are found as they were
    /// recorded ([`crate::index::reads_under`]). A folder's key finds every
    /// path under it, because a watcher names a renamed folder and not the
    /// files in it. **Cost:** one pass over each open document's graph.
    #[must_use]
    pub fn reading(&self, key: &Path) -> Vec<&Uri> {
        let mut readers: Vec<&Uri> = self
            .buffers
            .values()
            .filter(|document| {
                self.graphs.get(&document.uri).is_some_and(|files| {
                    files
                        .iter()
                        .any(|file| crate::index::reads_under(file, key))
                })
            })
            .map(Document::uri)
            .collect();
        readers.sort();
        readers
    }
}

impl Documents {
    /// What one analysis reads from this store, copied so another thread can
    /// own it. The index takes one per entry it settles.
    ///
    /// It costs one copy of every open buffer's text and key, and resolves no
    /// path. The lenders are shared, not copied.
    #[must_use]
    pub(crate) fn snapshot(&self) -> Snapshot {
        let buffers = self
            .buffers
            .values()
            .filter_map(|document| {
                Some(Buffer {
                    key: document.key.clone()?,
                    version: document.version,
                    text: document.text.clone(),
                })
            })
            .collect();
        Snapshot {
            buffers,
            lenders: Arc::clone(&self.lenders),
            stubs: self.stubs.clone(),
            walked: self.walked.clone(),
            siblings: self.siblings.clone(),
        }
    }

    /// The session's parses for a worker's job, with each of `pin`, paths
    /// under `canonical_key`, pinned first so every thread loads it at one id.
    pub(crate) fn share_parses<'a>(
        &self,
        pin: impl IntoIterator<Item = &'a Path>,
    ) -> crate::parse_cache::Shared {
        let parses = &mut self.session.borrow_mut().parses;
        parses.pin_keys(pin);
        parses.share()
    }

    /// Frees what [`share_parses`](Self::share_parses) kept for the next job,
    /// once no job is in flight.
    pub(crate) fn unshare_parses(&self) {
        self.session.borrow_mut().parses.unshare();
    }

    /// The reads the session's graph recorded for the files under the
    /// canonical `keys`, for a worker's part.
    pub(crate) fn carry_reads<'a>(
        &self,
        keys: impl IntoIterator<Item = &'a Path>,
    ) -> crate::graph::Carried {
        self.session.borrow().carry(keys)
    }

    /// Files the reads a worker recorded into the session's graph.
    pub(crate) fn file_reads(&self, reads: crate::graph::Carried) {
        self.session.borrow_mut().file(reads);
    }

    /// Files the parses a worker made into the session's cache.
    pub(crate) fn file_parses(&self, made: crate::parse_cache::Made) {
        self.session.borrow_mut().file_parses(made);
    }

    /// Points each of `rows` at the session's parse of its file, where that
    /// parse has the same rows ([`crate::surface::Rows::share_with`]).
    pub(crate) fn share_cached_rows<'a>(
        &self,
        rows: impl IntoIterator<Item = (&'a Path, &'a mut crate::surface::Rows)>,
    ) {
        let session = self.session.borrow();
        for (key, rows) in rows {
            if let Some(cached) = session.parses.rows_of(key) {
                rows.share_with(cached);
            }
        }
    }

    /// The parse and check session and the configuration cache every analysis
    /// out of this store writes, for an analysis that reads a [`Snapshot`].
    pub(crate) fn caches(
        &self,
    ) -> (
        std::cell::RefMut<'_, Session>,
        std::cell::RefMut<'_, crate::tree_cache::TreeCache>,
    ) {
        (self.session.borrow_mut(), self.trees.borrow_mut())
    }
}

/// What one analysis reads besides the files on disk and the caches it
/// writes: the open buffers, the programs that lend an `autoload` map, and the
/// stub tree.
///
/// [`Documents`] is one, read in place. [`Snapshot`] is a copy of it that
/// another thread can own.
pub(crate) trait Reads {
    /// Registers every open buffer on `map`, as [`Documents::overlay`] does.
    fn overlay(&self, map: &mut SourceMap);
    /// The program the file under `key`, a `canonical_key`, borrows its
    /// `autoload` map from ([`Documents::lender_for`]).
    fn lender_for(&self, key: &Path) -> Option<&Lender>;
    /// The stub tree, if one was named.
    fn stubs(&self) -> Option<&Stubs>;
    /// The `canonical_key` of every open buffer that names a file.
    fn open_keys(&self) -> Vec<PathBuf>;
    /// The root the last survey walked, under `canonical_key`, if it walked one.
    fn walked(&self) -> Option<&Path>;
    /// The test-folder tables gathered so far, or `None` where a table is
    /// gathered for one analysis and kept by none: an edit's preview reads
    /// text that is not on disk, and a table from it would outlive it.
    fn siblings(&self) -> Option<&Siblings>;
    /// Gives each of `files` that has no output in `session` the output its
    /// record in the store keeps, checked under the front-end key `front`.
    /// Only the server's own thread has a store.
    fn seed(&self, _session: &mut Session, _files: &[&SourceFile], _front: &crate::records::Front) {
    }
    /// Notes each file the last check of `session` checked again among
    /// `files`, so its record is written at the next idle.
    fn checked(&self, _session: &Session, _files: &[&SourceFile], _front: &crate::records::Front) {}
}

impl Reads for Documents {
    fn overlay(&self, map: &mut SourceMap) {
        Self::overlay(self, map);
    }

    fn lender_for(&self, key: &Path) -> Option<&Lender> {
        Self::lender_for(self, key)
    }

    fn stubs(&self) -> Option<&Stubs> {
        self.stubs.as_ref()
    }

    fn open_keys(&self) -> Vec<PathBuf> {
        self.buffers
            .values()
            .filter_map(|document| document.key.clone())
            .collect()
    }

    fn walked(&self) -> Option<&Path> {
        self.walked.as_deref()
    }

    fn siblings(&self) -> Option<&Siblings> {
        Some(&self.siblings)
    }

    fn seed(&self, session: &mut Session, files: &[&SourceFile], front: &crate::records::Front) {
        if let Some(store) = &self.store {
            crate::records::seed(session, store.as_ref(), files, front);
        }
    }

    fn checked(&self, session: &Session, files: &[&SourceFile], front: &crate::records::Front) {
        if self.store.is_none() {
            return;
        }
        let rechecked = session.rechecked();
        let mut unsaved = self.unsaved.borrow_mut();
        for src in files.iter().filter(|src| rechecked.contains(&src.id())) {
            if let Some((path, text)) = session.file_key(src) {
                unsaved.insert(src.id(), (path, text, front.of(src.id())));
            }
        }
    }
}

/// One open buffer, as a [`Snapshot`] copied it.
#[derive(Debug)]
struct Buffer {
    /// The file it is a buffer for, under `canonical_key`.
    key: PathBuf,
    /// The version the client stamped it with.
    version: i32,
    /// Its text.
    text: String,
}

/// What one analysis reads from the store, taken at one moment and owned.
///
/// The index analyses an entry through one, so the analysis reads nothing the
/// store can change under it. It is `Send`, so a thread other than the
/// store's can own it. It has no session: a session shares its interner
/// through an `Rc`, so each thread that analyses keeps its own.
#[derive(Debug)]
pub(crate) struct Snapshot {
    /// Each open buffer that names a file.
    buffers: Vec<Buffer>,
    /// The store's lenders, shared.
    lenders: Arc<Vec<Lender>>,
    /// The stub tree, if one was named.
    stubs: Option<Stubs>,
    /// The root the store's last survey walked ([`Documents::walked`]).
    walked: Option<PathBuf>,
    /// The store's test-folder tables, shared.
    siblings: Siblings,
}

/// A snapshot is sent to the thread that analyses it.
const _: () = {
    const fn sendable<T: Send>() {}
    sendable::<Snapshot>();
};

impl Snapshot {
    /// The version of the open buffer for `key`, a `canonical_key`, or `None`
    /// when no buffer is open for it.
    #[must_use]
    pub(crate) fn version_of(&self, key: &Path) -> Option<i32> {
        self.buffers
            .iter()
            .find(|buffer| buffer.key == key)
            .map(|buffer| buffer.version)
    }
}

impl Reads for Snapshot {
    fn overlay(&self, map: &mut SourceMap) {
        for buffer in &self.buffers {
            map.overlay_key(buffer.key.clone(), buffer.text.clone());
        }
    }

    fn lender_for(&self, key: &Path) -> Option<&Lender> {
        lender_among(&self.lenders, key, || {
            let mut map = SourceMap::new();
            self.overlay(&mut map);
            map.load(key).ok().map(|id| map.file(id).text().to_owned())
        })
    }

    fn stubs(&self) -> Option<&Stubs> {
        self.stubs.as_ref()
    }

    fn open_keys(&self) -> Vec<PathBuf> {
        self.buffers
            .iter()
            .map(|buffer| buffer.key.clone())
            .collect()
    }

    fn walked(&self) -> Option<&Path> {
        self.walked.as_deref()
    }

    fn siblings(&self) -> Option<&Siblings> {
        Some(&self.siblings)
    }
}

/// The lender among `lenders` for the file under `key`, a `canonical_key`, as
/// [`Documents::lender_for`] says. `text` is the file's text, read only when
/// the directory test needs it.
fn lender_among<'a>(
    lenders: &'a [Lender],
    key: &Path,
    text: impl FnOnce() -> Option<String>,
) -> Option<&'a Lender> {
    if lenders.iter().any(|lender| lender.entry() == key) {
        return None;
    }
    nvs_hir::lenders::choose_key(lenders, key, || {
        text().is_some_and(|text| nvs_hir::lenders::is_plain(&text))
    })
}

/// How much front-end work one or more analyses did, counted and never
/// timed, so a test can say what a keystroke costs on any machine.
///
/// [`Analysed::work`] is one analysis's own, and [`crate::SymbolIndex::work`]
/// sums every analysis the index ran since its last
/// [`take_work`](crate::SymbolIndex::take_work). The counts live in the
/// analysis and in the index and never in a global, so two analyses never
/// share one.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Work {
    /// The files whose text was lexed and parsed.
    pub parsed: usize,
    /// The files whose bodies the type phase checked.
    pub checked: usize,
    /// The files lowered to find the copy and form warnings: every file of the
    /// program, for each analysis that lowered it, and `0` where the warnings
    /// were kept from an earlier analysis.
    pub lowered: usize,
    /// The most plans the index's workers ran at once, and `0` where no
    /// worker planned. Summing two counts keeps the larger.
    pub planned: usize,
    /// The file-system work: paths resolved, files read, directories listed,
    /// settings files parsed and programs walked
    /// ([`nvs_diagnostics::work`]). An analysis counts its own walk, and the
    /// index adds what it did to file the result.
    pub files: nvs_diagnostics::work::FileWork,
}

impl std::ops::AddAssign for Work {
    fn add_assign(&mut self, other: Self) {
        self.parsed += other.parsed;
        self.checked += other.checked;
        self.lowered += other.lowered;
        self.planned = self.planned.max(other.planned);
        self.files += other.files;
    }
}

/// One open document, analysed as its own entry point.
#[derive(Debug)]
pub struct Analysed {
    /// Every file the walk read, with the open buffers overlaid — so the text
    /// here is not necessarily the text on disk.
    pub map: Arc<SourceMap>,
    /// The entry document, as [`map`](Self::map) knows it.
    pub entry: SourceId,
    /// The version of the entry document this walk read, which is what says
    /// whether the answer is still wanted — see [`Documents::is_current`].
    pub version: i32,
    /// The names the whole graph declares, resolved.
    pub module: Arc<Module>,
    /// Each file the graph reached, entry first, with the statements the walk
    /// parsed once and every later phase needs again.
    pub loaded: Arc<Vec<Loaded>>,
    /// The files whose `autoload` declarations this walk borrowed, and empty
    /// for an entry no other program autoloads. They are not in
    /// [`loaded`](Self::loaded) — the walk never opened them — and an edit to
    /// one still changes what this analysis resolves, which is why
    /// [`files`](Self::files) names them.
    pub lent: Vec<PathBuf>,
    /// The entry of the program whose `autoload` map this walk borrowed, and
    /// `None` for a document that is its own program's entry. It is the file
    /// `nvs run` is handed, so the program's configuration is found from its
    /// directory and not from the document's
    /// (`rule:ide/a-route-hover-shows-the-programs-grants`).
    pub program: Option<PathBuf>,
    /// The `autoload` declarations the **entry** document wrote, as the walk
    /// cooked them, each with its directory and its literals' spans.
    ///
    /// [`crate::links`] asks each one which directories its literals name
    /// ([`Site::directories`](nvs_hir::autoload::Site::directories)), so the
    /// answer comes from the code that resolves a root and not from a copy of
    /// it here. A declaration the walk rejected is not in this list.
    pub autoloads: Vec<nvs_hir::autoload::Site>,
    /// The `autoload` map the walk resolved names through, the borrowed
    /// declarations included.
    ///
    /// [`crate::completion`] lists every class it can load from it, because
    /// the operand of `as class<T>` may name a class nothing else loads
    /// (`rule:types/class-reference`).
    pub autoload: Arc<AutoloadMap>,
    /// Every whitespace run and every comment of the **entry** document, in
    /// source order — the other two thirds of the one parse that produced
    /// `loaded`'s first entry (`rule:ide/one-grammar-one-tree`).
    ///
    /// Only the entry has them, because only the entry is parsed here: a
    /// `require`d file is read by the graph walk, which takes the strict entry
    /// point, and a cursor is only ever in the open document.
    pub trivia: Vec<Trivia>,
    /// Which node of the entry document a byte offset is inside, and what that
    /// node is inside (`rule:ide/the-index-answers-the-cursor`).
    ///
    /// Scoped to the entry for the same reason [`trivia`](Self::trivia) is.
    pub index: SyntaxIndex,
    /// What the type phase resolved at each expression it recorded, keyed by
    /// that expression's span — the whole graph's, not the entry's alone,
    /// because a class the cursor names may be declared in a required file.
    ///
    /// This is the other half of a cursor answer: [`index`](Self::index) says
    /// which node an offset is in, and this says what that node's name and type
    /// resolved to (`rule:ide/the-index-answers-the-cursor`). It is
    /// `nvs_types`' own narrow table rather than a typed AST, so an expression
    /// shape it records nothing for is a cursor question this server cannot
    /// answer — which is the table's own documented shape and not a gap here.
    pub exprs: ExprTypeTable,
    /// The interner every [`TypeId`](nvs_types::TypeId) in
    /// [`exprs`](Self::exprs) was interned against.
    ///
    /// Kept beside the table because a type id read against any other interner
    /// is a different type, or none: an id is an index into exactly this run's
    /// table, so the two travel together or neither is readable.
    ///
    /// It is the session's interner as the check left it (`crate::session`),
    /// shared until the next check interns a type.
    pub interner: std::sync::Arc<TypeInterner>,
    /// Every declaration in the graph that carries `#[Core\Deprecated]`, with
    /// what its payload wrote — the whole graph's, for
    /// [`exprs`](Self::exprs)' reason. A completion item is tagged from it, and
    /// a hover shows the replacement from it
    /// (`rule:attributes/a-deprecation-names-its-replacement-as-code`).
    pub deprecated: Notices,
    /// Every diagnostic the front end reported, ungated: the lexer's, the
    /// parser's, `check_declarations`', name resolution's and the type
    /// phase's.
    ///
    /// `rule:ide/diagnostics-are-phase-gated`'s gate is not applied here.
    /// It is presentation rather than analysis, so it belongs on the way to
    /// the wire — [`crate::diagnostics::phase_gated`] — and a case asking
    /// `phase=all` is one that wants exactly what the gate would have held
    /// back.
    pub diags: Diagnostics,
    /// The stub tree a `Core` name is answered from, as the store named it.
    pub stubs: Option<Stubs>,
    /// The manifests of the extension set the document's tree pins, which the
    /// walk and the type phase read. An extension class has no declaration to
    /// answer a cursor from, so completion and hover read its manifest.
    pub extensions: std::sync::Arc<Vec<std::sync::Arc<nvs_ext::manifest::Manifest>>>,
    /// Every `[[restrict]]` entry the check read: the program's `package.toml`
    /// first, then each loaded package's. A hover names the entries on a
    /// declaration from it
    /// (`rule:packaging/a-restriction-limits-where-a-declaration-is-used`).
    pub restrictions: nvs_config::restrict::Restrictions,
    /// The `package.toml` files the restrictions were read from: the
    /// program's, when it has one, and each loaded package's, with or without
    /// a `[[restrict]]` table. [`files`](Self::files) names them, so an edit to
    /// one checks this document again.
    pub manifests: Vec<PathBuf>,
    /// The files with an error of their own: one their parse, their
    /// declarations or their own bodies reported. An error a pass over
    /// several files reported, such as a link to a method with no route, is
    /// not one. Those passes read the rows of every file, and an analysis
    /// that left a file out has only some of them, so the index records this
    /// set alone (`crate::index`).
    pub(crate) erring: rustc_hash::FxHashSet<SourceId>,
    /// The files this analysis parsed and the files whose bodies it checked.
    /// It parsed only the files whose text the store's parse cache did not
    /// hold, and it checked the bodies of every file of the graph.
    pub work: Work,
}

impl Analysed {
    /// The manifest of the extension class `class`, if the set has one.
    #[must_use]
    pub fn extension(&self, class: &str) -> Option<&nvs_ext::manifest::Manifest> {
        self.extensions
            .iter()
            .find(|manifest| manifest.class.eq_ignore_ascii_case(class))
            .map(|manifest| &**manifest)
    }

    /// The path of every file this analysis depends on: the graph it read,
    /// entry first, then each file it borrowed an `autoload` declaration from,
    /// each `package.toml` it read, each path a doc tag of the entry looked
    /// for, and each file the walk looked for and did not find, such as a
    /// `require` target that is missing, each as `canonical_key` keys it.
    ///
    /// This is what [`Documents::record_graph`] is handed: a file with no path
    /// cannot be edited, so it cannot be what a later change names. A missing
    /// file is under the key it has once it is created, so the change that
    /// creates it finds this analysis. A doc tag of another file of the graph
    /// is not here, because the entry's diagnostics do not read it.
    pub fn files(&self) -> impl Iterator<Item = PathBuf> {
        self.loaded
            .iter()
            .filter_map(|file| self.map.file(file.id).path().map(Path::to_path_buf))
            .chain(self.lent.iter().cloned())
            .chain(self.manifests.iter().cloned())
            .chain(
                self.module
                    .doc_targets
                    .reads_in(self.entry)
                    .map(|path| canonical_key(path)),
            )
            .chain(self.map.missed().iter().map(|path| canonical_key(path)))
    }

    /// Whether the entry declares no `autoload` map and reports a name another
    /// file of its test folder could declare
    /// ([`nvs_hir::lenders::a_sibling_could_declare`]), which is when
    /// [`analyse_through`] gathers that folder's table. A lender never
    /// borrows, and it gathers nothing either.
    fn wants_siblings(&self) -> bool {
        self.autoload.sites().is_empty()
            && self
                .diags
                .iter()
                .any(nvs_hir::lenders::a_sibling_could_declare)
    }

    /// Every body whose span covers `offset` in the entry document, innermost
    /// first.
    ///
    /// An anonymous function's body is inside the body that wrote it and shares none of its
    /// bindings, and a method's is inside the file's own script frame on the
    /// same terms — so which of them a reader takes is its own question, and
    /// this orders them rather than answering it.
    ///
    /// **A cursor past the end of every body is in the script frame.** A span is
    /// half-open, so the cursor at the last byte of a file with no trailing
    /// newline is outside the frame that covers the whole file — and that is
    /// where a developer types in a file they have just started. Nothing else
    /// can be there: a method or an anonymous function ends at a `}` that the frame still
    /// covers. So where no body covers `offset`, the widest body that starts
    /// before it answers, which is that frame.
    ///
    /// [`nvs_types::ExprTypeTable::bodies_at`] is the lookup, over the entry.
    pub(crate) fn bodies_at(&self, offset: BytePos) -> Vec<&[LocalBinding]> {
        self.exprs.bodies_at(self.entry, offset)
    }

    /// The type the binding named at `span` was declared with, `offset` being
    /// the position whose bodies are in scope, which
    /// [`nvs_types::ExprTypeTable::local_ty`] answers over the entry.
    ///
    /// [`crate::completion`] resolves the members off `$u->` through it, and
    /// [`crate::semantic`] reads a qualifier off every use of a name.
    pub(crate) fn local_ty(&self, span: Span, offset: BytePos) -> Option<TypeId> {
        let text = self.map.file(self.entry).text();
        let name = text.get(span.range())?.strip_prefix('$')?;
        self.exprs.local_ty(self.entry, name, offset)
    }
}

/// Analyses `uri` as its own entry point, with every open buffer overlaid on
/// the files under them.
///
/// `None` when `uri` is not open, when it names no file, or when the entry
/// itself will not load — a URI whose bytes are not valid UTF-8 is refused
/// here rather than panicking further in (`rule:ide/positions-have-one-home`).
///
/// The walk is `nvs check`'s, called the way `nvs-cli`'s `front_end` calls it,
/// because a graph an editor resolves differently from the compiler is a server
/// that disagrees with the build.
///
/// Every call re-reads the whole graph, and parses each file whose text the
/// store's parse cache does not hold (`crate::parse_cache`). A file whose text
/// changed is parsed whole, which is the price `rule:ide/one-grammar-one-tree`
/// paid for having one tree instead of a `rowan`-shaped second one.
/// `tests/latency.rs` names the bound a ~1,000-line document's analysis stays
/// under, what it was measured on, and what to do first if it ever goes red.
///
/// The bodies of the document alone are checked. Every other file of the
/// graph is taken from the session where its checked output is current, and
/// is left out where it is not: the index's analyses check it. So a keystroke
/// checks one file's bodies, and the result has the expressions, diagnostics
/// and rows of the document and of every file whose output is current.
#[must_use]
pub fn analyse(documents: &Documents, uri: &Uri) -> Option<Analysed> {
    let document = documents.get(uri)?;
    let path = document.path()?;
    let (mut session, mut trees) = documents.caches();
    let key = canonical_key(path);
    documents
        .entries
        .borrow_mut()
        .entry(key.clone())
        .or_insert(false);
    let entry = Entry { path, key: &key };
    analyse_through(
        documents,
        &mut session,
        &mut trees,
        entry,
        document.version,
        None,
        &|file| file != key.as_path(),
        true,
    )
}

/// [`analyse`], for a file that need not be open.
///
/// The walk itself, with the entry named by path rather than by URI and its
/// `version` handed in. Both callers have one to hand: a request analyses the
/// document a client opened and stamped, and [`crate::index`] analyses whatever
/// file the scope selected — which for a file no client has open has no client
/// version at all, and records the one it is given. Nothing compares that
/// version: [`Documents::is_current`] is asked about open documents, and
/// nothing is published for a file nobody opened.
///
/// The open buffers are overlaid either way, so a file read from disk still
/// resolves its graph against the text an editor holds
/// (`rule:ide/an-open-document-is-its-own-entry-point`).
#[must_use]
pub fn analyse_file(documents: &Documents, path: &Path, version: i32) -> Option<Analysed> {
    documents.analysed_whole(&canonical_key(path));
    analyse_over(documents, path, version, None)
}

/// [`analyse_file`] for the entry of `analysed`, with `text` in place of that
/// entry's text.
///
/// [`crate::extract`] checks an edit by analysing the text the edit writes,
/// before it offers the edit. Every other file of the graph is read exactly as
/// the first analysis read it.
#[must_use]
pub(crate) fn analyse_rewritten(
    documents: &Documents,
    analysed: &Analysed,
    text: String,
) -> Option<Analysed> {
    let path = analysed.map.file(analysed.entry).path()?.to_path_buf();
    analyse_over(documents, &path, analysed.version, Some(text))
}

/// The walk behind [`analyse_file`] and [`analyse_rewritten`]: `entry_text`,
/// when given, is overlaid on the entry after every open buffer is.
fn analyse_over(
    documents: &Documents,
    path: &Path,
    version: i32,
    entry_text: Option<String>,
) -> Option<Analysed> {
    let (mut session, mut trees) = documents.caches();
    let entry = Entry {
        path,
        key: &canonical_key(path),
    };
    analyse_through(
        documents,
        &mut session,
        &mut trees,
        entry,
        version,
        entry_text,
        &|_| false,
        true,
    )
}

/// The file an analysis starts from: the path it is loaded by, and its
/// `canonical_key`, resolved once by the caller.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry<'a> {
    /// The path the entry is loaded by, which names it in every diagnostic.
    pub(crate) path: &'a Path,
    /// `path` under `canonical_key`.
    pub(crate) key: &'a Path,
}

/// The walk itself, reading the open buffers and the lenders through `reads`
/// and keeping its parses and checked outputs in `session`.
///
/// `absent` names, by `canonical_key`, the files whose bodies another
/// analysis checks, and is asked about the entry by its key. Such a file is
/// not checked here. Its
/// checked output is used where it is current, and otherwise the file is left
/// out of the result's expressions, diagnostics and rows, and no key is
/// stored for it, so the next analysis that needs it checks it
/// (`crate::session`).
///
/// A file a loaded extension carries has no path, so `absent` is never asked
/// about it. `checks_carried` says whether this analysis checks the bodies of
/// those files, and they are left out like an absent file where it is
/// `false`. A worker's plan and every part but the first leave them out, so
/// each is checked once per graph ([`crate::workers`]).
///
/// **A plain file sees the declarations of its test folder**, as `nvs check`
/// of the file does (`rule:ide/an-autoloaded-file-borrows-its-programs-map`).
/// Where the file's analysis reports a type no file declares, or a `use` that
/// does not resolve, the table of its test folder
/// ([`nvs_hir::lenders::Lent`]) is gathered and the file is analysed again
/// through it. The table is kept for the file, so the next analysis uses it at
/// once, until a file it read changes ([`Documents::resurvey`]). A table is
/// used only where it read the text the analysis read
/// ([`SiblingTable::agrees`]). Where a file changed between the two, the
/// analysis starts again with no table, at most [`MOVED_AGAIN`] times, because
/// the name it missed may be there now. Every file it
/// read is a dependency of the analysis, so an edit to one re-analyses the
/// file. Only a file under the root a survey walked gathers one: the `open`
/// scope and a session with no workspace read no file beyond the open
/// documents and their graphs, and keep that promise here too.
/// **Cost:** nothing for a file that reports no such name. For one that
/// does, one listing of the folder and one parse of each of its plain files,
/// and a second analysis, once per change to a file of the folder.
#[allow(clippy::too_many_arguments)]
pub(crate) fn analyse_through(
    reads: &impl Reads,
    session: &mut Session,
    trees: &mut crate::tree_cache::TreeCache,
    entry_at: Entry<'_>,
    version: i32,
    entry_text: Option<String>,
    absent: &dyn Fn(&Path) -> bool,
    checks_carried: bool,
) -> Option<Analysed> {
    analyse_through_kept(
        reads,
        session,
        trees,
        entry_at,
        version,
        entry_text,
        absent,
        checks_carried,
        None,
    )
}

/// [`analyse_through`], which also keeps the [`Resolution`] its result was
/// checked against in `keep`, where one is given. A worker's plan keeps it,
/// so the graph's parts check against it and resolve nothing.
#[allow(clippy::too_many_arguments)]
pub(crate) fn analyse_through_kept(
    reads: &impl Reads,
    session: &mut Session,
    trees: &mut crate::tree_cache::TreeCache,
    entry_at: Entry<'_>,
    version: i32,
    entry_text: Option<String>,
    absent: &dyn Fn(&Path) -> bool,
    checks_carried: bool,
    mut keep: Option<&mut Option<Resolution>>,
) -> Option<Analysed> {
    let siblings = reads.siblings();
    let mut table = siblings.and_then(|siblings| siblings.table_of(entry_at.key));
    let mut moved = 0_usize;
    loop {
        let mut analysed = analyse_lent(
            reads,
            session,
            trees,
            entry_at,
            version,
            entry_text.clone(),
            absent,
            checks_carried,
            table.as_deref().map(|table| &table.lent),
            keep.as_deref_mut(),
        )?;
        if let Some(used) = table.take() {
            let agrees = used.agrees(&analysed);
            if let Some(siblings) = siblings {
                if agrees {
                    siblings.keep(entry_at.key, &used);
                } else {
                    siblings.free(entry_at.key, &used);
                }
            }
            if agrees || moved == MOVED_AGAIN {
                return Some(analysed);
            }
            moved += 1;
            continue;
        }
        if !analysed.wants_siblings() {
            return Some(analysed);
        }
        // Only a file under the root a survey walked gathers a table. Under the
        // `open` scope, or with no workspace, nothing beyond the open documents
        // and their graphs is read, and a folder listing would read the tree.
        let root = match reads.walked() {
            Some(root) if entry_at.key.starts_with(root) => {
                nvs_hir::lenders::project_root(root, entry_at.key)
            }
            _ => return Some(analysed),
        };
        let gathered = Arc::new(SiblingTable::gather(reads, &root, entry_at.key));
        if moved < MOVED_AGAIN && !gathered.agrees(&analysed) {
            moved += 1;
            continue;
        }
        if gathered.lent.is_empty() {
            if let Some(siblings) = siblings {
                siblings.keep(entry_at.key, &gathered);
            }
            analysed.lent.extend(gathered.lent.read().iter().cloned());
            return Some(analysed);
        }
        table = Some(gathered);
    }
}

/// How many times [`analyse_through_kept`] starts again because a file changed
/// between the analysis and the table of its folder. A file that changes more
/// often is reported as it was last read, and the event of its last change
/// analyses it again.
const MOVED_AGAIN: usize = 3;

/// An entry's graph, resolved and not yet checked: everything an analysis
/// reads before its type phase. A worker's plan keeps it in an [`Arc`], and
/// each part of the graph checks its own bodies against it
/// ([`check_resolved`]) and resolves nothing (`crate::workers`). Its files
/// are named by the ids of its own map, which every part reads.
///
/// **Cost:** the module, the map, the loaded files and the `autoload` map are
/// shared, so a copy costs four reference counts, the entry's trivia and
/// syntax index, and the diagnostics of the resolution.
#[derive(Clone)]
pub(crate) struct Resolution {
    map: Arc<SourceMap>,
    entry: SourceId,
    module: Arc<Module>,
    loaded: Arc<Vec<Loaded>>,
    lent: Vec<PathBuf>,
    program: Option<PathBuf>,
    autoloads: Vec<nvs_hir::autoload::Site>,
    autoload: Arc<AutoloadMap>,
    trivia: Vec<Trivia>,
    index: SyntaxIndex,
    extensions: crate::tree_cache::Extensions,
    restricting: nvs_config::grants::Grants,
    packages: Arc<nvs_types::package::Packages>,
    manifests: Vec<PathBuf>,
    /// What the parses, the declarations and the graph reported.
    diags: Diagnostics,
    /// The files the walk parsed.
    parsed: usize,
    /// Whether the walk was lent the table of the entry's test folder.
    siblings: bool,
    /// The interner and the signatures the plan's check left, which each part
    /// starts from. `None` until the plan's check ran.
    signatures: Option<Arc<crate::graph::SharedSignatures>>,
    /// Every file the graph read under `canonical_key`, the loaded ones first
    /// and then the lent ones, with the count of the loaded ones. Each part's
    /// result shares it. `None` until the plan's check ran.
    reads: Option<crate::index::SharedReads>,
}

/// A plan's resolution is read by the parts on every worker.
const _: () = {
    const fn shared<T: Send + Sync>() {}
    shared::<Resolution>();
};

impl Resolution {
    /// A copy for one part of the graph, which parsed nothing.
    pub(crate) fn for_part(&self) -> Self {
        Self {
            parsed: 0,
            ..self.clone()
        }
    }

    /// Whether a part that checked against this resolution and reports
    /// `analysed` must analyse its entry again with the test folder's table
    /// lent, as [`analyse_through`] does.
    pub(crate) fn wants_siblings(&self, analysed: &Analysed) -> bool {
        !self.siblings && analysed.wants_siblings()
    }

    /// Keeps `signatures`, what the plan's check left, for each part.
    pub(crate) fn keep_signatures(&mut self, signatures: crate::graph::SharedSignatures) {
        self.signatures = Some(Arc::new(signatures));
    }

    /// What the plan's check left, which each part starts from.
    pub(crate) fn signatures(&self) -> Option<&crate::graph::SharedSignatures> {
        self.signatures.as_deref()
    }

    /// Keeps `reads`, every file the plan read with the count of the loaded
    /// ones, for each part's result.
    pub(crate) fn keep_reads(&mut self, reads: Arc<[PathBuf]>, loaded: usize) {
        self.reads = Some((reads, loaded));
    }

    /// What [`keep_reads`](Self::keep_reads) kept.
    pub(crate) fn reads(&self) -> Option<crate::index::SharedReads> {
        self.reads.clone()
    }
}

/// [`analyse_through`] with `siblings`, the table of the entry's test folder,
/// lent to the walk when the entry is plain. The resolution is kept in `keep`
/// where one is given.
#[allow(clippy::too_many_arguments)]
fn analyse_lent(
    reads: &impl Reads,
    session: &mut Session,
    trees: &mut crate::tree_cache::TreeCache,
    entry_at: Entry<'_>,
    version: i32,
    entry_text: Option<String>,
    absent: &dyn Fn(&Path) -> bool,
    checks_carried: bool,
    siblings: Option<&nvs_hir::lenders::Lent>,
    keep: Option<&mut Option<Resolution>>,
) -> Option<Analysed> {
    let before = nvs_diagnostics::work::so_far();
    let resolution = resolve_lent(reads, session, trees, entry_at, entry_text, siblings)?;
    if let Some(keep) = keep {
        *keep = Some(resolution.clone());
    }
    Some(check_resolved(
        reads,
        session,
        resolution,
        entry_at.key,
        version,
        absent,
        checks_carried,
        before,
    ))
}

/// The walk of [`analyse_lent`] up to its type phase: the entry's graph
/// parsed, its names resolved, and the restrictions and packages read.
fn resolve_lent(
    reads: &impl Reads,
    session: &mut Session,
    trees: &mut crate::tree_cache::TreeCache,
    entry_at: Entry<'_>,
    entry_text: Option<String>,
    siblings: Option<&nvs_hir::lenders::Lent>,
) -> Option<Resolution> {
    let Entry { path, key } = entry_at;
    let lent_siblings = siblings.is_some();
    let parses = &mut session.parses;
    let misses = parses.misses();
    // A file not marked since it was read, whose stamp did not move, is taken
    // from the text the graph kept, and the disk is not read again.
    let mut map = parses.map_known();
    reads.overlay(&mut map);
    if let Some(text) = entry_text {
        map.overlay_key(key.to_path_buf(), text);
    }
    // The entry is loaded rather than added, even though its text is right
    // here: a `require` resolves against the requiring file's own directory,
    // and a file added by name has no path to take one from. The overlay
    // registered above is what makes that read reach the buffer.
    let Ok(entry) = map.load(path) else {
        parses.keep_pins(&mut map);
        return None;
    };

    let mut diags = Diagnostics::new();
    // Every file is parsed with the lossless entry point, so a file kept from
    // one analysis has the trivia and index it needs as the entry of another:
    // same grammar, same statements and same diagnostics either way
    // (`rule:ide/one-grammar-one-tree`). Where each modifier was written is
    // dropped: `nvs fmt` is what reads it, and a server that reformats a
    // document calls that.
    let crate::parse_cache::Parsed {
        stmts,
        trivia,
        index,
    } = parses.parse_entry(map.file(entry), &mut diags);
    let core = nvs_stdlib::registry::link_targets();
    let closed = nvs_stdlib::registry::closed_interfaces();
    let sealed = nvs_stdlib::registry::sealed_classes();
    let imports = nvs_types::core_lib::importable();
    // The one place this walk is not `nvs check`'s, which is always handed the
    // file a program starts from. A file some program autoloads or requires
    // has no map of its own to resolve a name through, so it borrows that
    // program's (`rule:ide/an-open-document-is-its-own-entry-point`).
    let lender = reads.lender_for(key);
    let none = nvs_hir::lenders::Lent::default();
    let siblings = siblings.unwrap_or(&none);
    let mut lent = lender.map_or_else(Vec::new, |lender| lender.declaring().to_vec());
    lent.extend(siblings.read().iter().cloned());
    let program = lender.map(|lender| lender.entry().to_path_buf());
    let extensions = extension_set(trees, path);
    let (module, loaded, autoload) = resolve_program_linted(
        entry,
        stmts,
        &mut map,
        nvs_hir::CoreRoster::Names {
            links: &core,
            closed: &closed,
            sealed: &sealed,
            imports: &imports,
        },
        &mut diags,
        nvs_hir::Asked::default(),
        lender.map_or(&[], |lender| lender.sites()),
        siblings,
        &nvs_types::ext_lib::hir_classes(&extensions.manifests),
        Some(&mut *parses),
    );
    parses.keep_pins(&mut map);
    let parsed = parses.misses() - misses;
    let autoloads: Vec<nvs_hir::autoload::Site> = autoload
        .sites()
        .iter()
        .filter(|site| site.span.file == entry)
        .cloned()
        .collect();

    // `rule:packaging/a-restriction-limits-where-a-declaration-is-used`: the `[[restrict]]`
    // tables `nvs check` reads, from the program's `package.toml` and each loaded package's, so
    // a restricted use is an error here too. The `[grants]` keys are kept, so the grant pass
    // reports `E0658` where `nvs check` does (`rule:security/grants-are-keyed-on-a-namespace`).
    // No record key holds them: a record keeps each place a grant decides. A broken table and a
    // package file outside its namespace are `nvs check`'s to report: both point into another
    // file, which this document's diagnostics never show.
    let start = program.as_deref().unwrap_or(path);
    let mut restricting = nvs_config::grants::Grants::read(start, &mut map).unwrap_or_default();
    let packages =
        nvs_types::package::check(entry, &loaded, &autoload, &mut map, &mut Diagnostics::new());
    restricting.set_restrictions(
        packages
            .all()
            .iter()
            .flat_map(|package| package.restrictions().iter().cloned()),
    );
    let manifests: Vec<PathBuf> = restricting
        .file()
        .map(Path::to_path_buf)
        .into_iter()
        .chain(
            packages
                .all()
                .iter()
                .map(|package| package.dir().join(nvs_config::grants::FILE)),
        )
        // Canonical, as every path of the graph [`Documents::to_republish`]
        // compares a changed file with.
        .map(|manifest| canonical_key(&manifest))
        .collect();
    Some(Resolution {
        map: Arc::new(map),
        entry,
        module: Arc::new(module),
        loaded: Arc::new(loaded),
        lent,
        program,
        autoloads,
        autoload: Arc::new(autoload),
        trivia,
        index,
        extensions,
        restricting,
        packages: Arc::new(packages),
        manifests,
        diags,
        parsed,
        siblings: lent_siblings,
        signatures: None,
        reads: None,
    })
}

/// The type phase of [`analyse_lent`], over `resolution`: the bodies of every
/// file `absent` does not name are checked, by `key` for the entry, and the
/// result is the analysis. `before` is the file work counted when the
/// analysis started.
#[allow(clippy::too_many_arguments)]
pub(crate) fn check_resolved(
    reads: &impl Reads,
    session: &mut Session,
    resolution: Resolution,
    key: &Path,
    version: i32,
    absent: &dyn Fn(&Path) -> bool,
    checks_carried: bool,
    before: nvs_diagnostics::work::FileWork,
) -> Analysed {
    let Resolution {
        map,
        entry,
        module,
        loaded,
        lent,
        program,
        autoloads,
        autoload,
        trivia,
        index,
        extensions,
        restricting,
        packages,
        manifests,
        mut diags,
        parsed,
        siblings: _,
        signatures: _,
        reads: _,
    } = resolution;
    // Every diagnostic so far is a parse's, a declaration's or the graph's,
    // and the same whatever the check leaves out.
    let mut erring: rustc_hash::FxHashSet<SourceId> = diags
        .iter()
        .filter(|diag| diag.is_error())
        .filter_map(|diag| diag.primary_span().map(|span| span.file))
        .collect();
    let mut exprs = ExprTypeTable::new();
    // The editor is the one reader of a tainted value's path, so it is the
    // one caller that asks the checker to record it.
    exprs.record_provenance();
    // A file the cache held for its text was not parsed, so only the misses
    // count.
    let mut work = Work {
        parsed,
        ..Work::default()
    };
    let deprecated;
    // What the check's program read, for the warnings the graph keeps per
    // entry, set by the check below.
    let digests;
    {
        // The type phase, continued into exactly the way `nvs-cli`'s
        // `front_end_granted` continues into it: `E0301` and every
        // `E04xx` are reported here and nowhere earlier, so a walk that
        // stopped above this block published parse and declaration
        // diagnostics alone.
        //
        // No operator capabilities are passed, which is the one place this front end is
        // deliberately not `nvs check`'s: `rule:core-classes/db-compile-time-query-checking`'s
        // check-time question is asked of a `--config` the editor never
        // names, and answering it against whichever `nvs.toml` this machine
        // happens to resolve would put a diagnostic on a line for a reason
        // the person typing cannot see.
        let files: Vec<nvs_types::ProgramFile<'_>> = loaded
            .iter()
            .map(|file| nvs_types::ProgramFile {
                src: map.file(file.id),
                stmts: &file.stmts,
            })
            .collect();
        let left_out: rustc_hash::FxHashSet<SourceId> = files
            .iter()
            .map(|file| file.src)
            .filter(|src| {
                if src.id() == entry {
                    absent(key)
                } else {
                    src.path().map_or(!checks_carried, absent)
                }
            })
            .map(|src| src.id())
            .collect();
        let walked = session.checks.walked();
        let sources: Vec<&nvs_diagnostics::SourceFile> =
            files.iter().map(|file| file.src).collect();
        let front = crate::records::Front::new(
            crate::records::front(
                extensions.digest.as_bytes(),
                restricting.restrictions().digest(),
            ),
            sources.iter().map(|src| src.id()),
            Some(&*packages),
            Some(&module.features),
        );
        // A file this analysis owns and has no output of reads its record
        // from the store, which the long idle wrote. A file left out is not
        // asked for, so each file is asked for once per output it lost.
        let owned: Vec<&nvs_diagnostics::SourceFile> = sources
            .iter()
            .copied()
            .filter(|src| !left_out.contains(&src.id()))
            .collect();
        reads.seed(session, &owned, &front);
        // Each file's bodies are checked only where its key moved
        // (`crate::session`). The enum table is kept for the lowering below,
        // and the expression table for every cursor request.
        let enums = session.check(
            &sources,
            &front,
            &module.graph,
            &left_out,
            |bodies, checks, interner| {
                nvs_types::check::check_program_partial(
                    &files,
                    &module,
                    None,
                    // The editor reads no `nvs.toml`, so a backtracking
                    // pattern is silent here. `nvs check` and every run judge
                    // it.
                    nvs_types::Backtracking::Allow,
                    // The table carries the restrictions and the namespace
                    // grants, so the grant pass shows `E0658` as `nvs check`
                    // does. The operator's capabilities are `None` above.
                    &restricting,
                    Some(&*packages),
                    &extensions.manifests,
                    bodies,
                    &left_out,
                    checks,
                    interner,
                    &mut exprs,
                    &mut diags,
                    None,
                )
            },
        );
        work.checked = session.checks.walked() - walked;
        reads.checked(session, &owned, &front);
        digests = session.take_digests();
        // A file's own bodies' errors are in its output, which the check
        // stored for every file it walked or folded.
        erring.extend(files.iter().map(|file| file.src.id()).filter(|id| {
            session.checks.get(*id).is_some_and(|output| {
                output
                    .diagnostics()
                    .iter()
                    .any(nvs_diagnostics::Diagnostic::is_error)
            })
        }));
        // The copies an easy edit removes, as `nvs check` reports them. Only a
        // program with no error lowers, and only when every file's expressions
        // are in the table, which is `rule:ide/diagnostics-are-phase-gated`'s
        // gate and more.

        if erring.is_empty() && !diags.has_errors() && session.checks.left_out() == 0 {
            let interner = session.shared_interner();
            let lowered = &mut work.lowered;
            let ids: Vec<SourceId> = files.iter().map(|file| file.src.id()).collect();
            diags.extend(
                session.copy_warnings(digests.as_ref(), entry, &ids, |keys, kept| {
                    let tables = Tables {
                        module: &module,
                        exprs: &exprs,
                        interner: &interner,
                        enums: &enums,
                    };
                    let warned = copy_warnings(&files, &tables, &map, entry, keys, kept);
                    *lowered += warned.lowered;
                    (warned.warnings, warned.parts)
                }),
            );
        }
        deprecated = nvs_types::deprecated::notices(&files, &module);
    }
    let interner = session.shared_interner();
    // The entry's alone: a diagnostic is published for the document it points
    // into, and every other file of the graph is published as its own entry.
    // The graph keeps them while the entry's text and every row hold.
    diags.extend(session.unused_uses(digests.as_ref(), entry, || {
        crate::diagnostics::unused_uses(
            &map,
            loaded.iter().filter(|file| file.id == entry),
            &loaded,
            &module,
        )
    }));
    // `nvs check` adds the same note on its failed compile
    // (`rule:core-api/a-moved-name-says-where-it-went`). A diagnostic about any
    // other name is left as it is, so this costs one comparison per `E0303`
    // and `E0306`.
    nvs_types::moved::note_moves(&mut diags, &map);
    work.files = nvs_diagnostics::work::so_far() - before;
    crate::counting::analysed(work);

    Analysed {
        map,
        entry,
        version,
        module,
        loaded,
        lent,
        program,
        autoloads,
        autoload,
        trivia,
        index,
        exprs,
        interner,
        deprecated,
        diags,
        stubs: reads.stubs().cloned(),
        extensions: extensions.manifests,
        restrictions: restricting.restrictions().clone(),
        manifests,
        erring,
        work,
    }
}

/// The `W1032` and `W1033` warnings of the entry file
/// (`rule:types/a-replaced-value-is-changed-in-place`), and its `W1034` and
/// `W1035`
/// (`rule:expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named`):
/// the program is lowered as `nvs check` lowers it, and the ownership pass's,
/// the forms pass's and the rereads' tables give each one, so the editor and the compiler
/// cannot disagree.
///
/// A lowering that panics is a compiler bug that `nvs check` shows. Here it
/// costs the warnings alone and never the server.
///
/// With `keys`, one per file of `files`, and the parts `kept` of the last
/// lowering, it lowers each file whose part is not kept under its key and
/// links the kept parts, through the one lowering entry `nvs check` uses.
/// Where nothing is kept or the link gives up, it lowers every file. It gives
/// the parts of this lowering under `keys`, each stub with its
/// [`nvs_ir::Function::check_digest`], for the next analysis.
///
/// A lowering that panics is a compiler bug that `nvs check` shows. Here it
/// costs the warnings alone and never the server.
///
/// **What it spends:** one lowering and one ownership pass over the files an
/// edit reached per analysis of an error-free document, freed with the
/// result, and one formatting of each function lowered now for its digest.
/// The parts it gives are kept by the graph (`crate::session`).
fn copy_warnings(
    files: &[nvs_types::ProgramFile<'_>],
    tables: &Tables<'_>,
    map: &SourceMap,
    entry: SourceId,
    keys: Option<&[[u8; 32]]>,
    kept: Option<&nvs_ir::lower::Reusable>,
) -> Warned {
    let lowered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let layouts = nvs_types::build_class_layouts(files, &tables.module.graph);
        let lower = |reuse| {
            nvs_ir::lower::lower_program_reusing(
                nvs_ir::lower::ENTRY_SCRIPT_LABEL,
                files,
                tables.exprs,
                tables.interner,
                tables.enums,
                &layouts,
                nvs_ir::lower::Tests::Omit,
                reuse,
            )
        };
        let (program, count) = keys
            .zip(kept)
            .and_then(|reuse| lower(Some(reuse)))
            .or_else(|| lower(None))
            .expect("with nothing reusable, every file is lowered");
        let parts = keys.map(|keys| {
            let digests: FxHashMap<&str, [u8; 32]> = program
                .functions
                .iter()
                .map(|function| (&*function.name, function.check_digest()))
                .collect();
            program.reusable(keys, |name| digests.get(name).copied())
        });
        (program, count, parts)
    }));
    let Ok((program, count, parts)) = lowered else {
        return Warned {
            warnings: Vec::new(),
            parts: None,
            lowered: files.len(),
        };
    };
    let mut warnings = nvs_ir::copies::warnings(&program.copies, map);
    warnings.extend(nvs_ir::forms::warnings(&program.forms));
    warnings.extend(nvs_ir::rereads::warnings(&program.rereads));
    warnings.extend(nvs_ir::hand_cuts::warnings(&program.hand_cuts));
    let warnings = warnings
        .into_iter()
        .filter(|warning| {
            warning
                .primary_span()
                .is_some_and(|span| span.file == entry)
        })
        .collect();
    Warned {
        warnings,
        parts,
        lowered: count,
    }
}

/// The checker's tables [`copy_warnings`] lowers against.
struct Tables<'a> {
    module: &'a nvs_hir::Module,
    exprs: &'a ExprTypeTable,
    interner: &'a nvs_types::TypeInterner,
    enums: &'a nvs_types::EnumTable,
}

/// What [`copy_warnings`] gives: the entry's warnings, the parts of its
/// lowering, and how many files it lowered.
struct Warned {
    warnings: Vec<nvs_diagnostics::Diagnostic>,
    parts: Option<nvs_ir::lower::Reusable>,
    lowered: usize,
}

/// The built-in components' manifests, then the manifests of the extension set the tree beside
/// `path` resolves to, read and never instantiated
/// (`rule:packaging/extension-calls-are-statically-typed`), with the digest every file's key hashes.
/// Every program is typed against the built-in components whether or not a tree is found
/// (`rule:packaging/the-first-party-components-are-built-in`), as `nvs check` types it.
///
/// The tree is the one `nvs check` reads when it is run in the document's directory: its
/// `nvs.toml`, else the data folder's, through the same reader with no ownership check, with the
/// `[[app]]` blocks that match the document folded in. A tree that does not resolve, and an entry
/// that does not read, are no set here. `nvs check` reports both against the configuration file,
/// and a diagnostic in the open document would put the configuration's mistake on a line of code.
/// The server never writes a configuration file.
///
/// The root files are found again on every call. The store keeps the tree read from them and the
/// set per list of entries ([`crate::tree_cache`]), each with the size and modification time of
/// every file it was read from. A kept answer is used only while every one of those still matches, so an edit to
/// `nvs.toml` or a `.nvsx` reaches the next analysis with no edit to the source.
fn extension_set(
    trees: &mut crate::tree_cache::TreeCache,
    path: &Path,
) -> crate::tree_cache::Extensions {
    let data = nvs_config::data::config_file();
    trees.extensions(path, data.as_deref())
}

/// What [`program_tree`] found for a document.
pub(crate) enum Tree {
    /// No `nvs.toml` beside the document, and none in the data folder.
    None,
    /// These configuration files were found, and they do not resolve.
    Unread(Vec<PathBuf>),
    /// These configuration files were read, in order, into this tree and this snapshot.
    Read {
        files: Vec<PathBuf>,
        resolved: Box<nvs_config::Resolved>,
        snapshot: std::sync::Arc<nvs_config::Snapshot>,
    },
}

/// The configuration snapshot for `path`, as `nvs check` resolves it when run in `path`'s
/// directory, with `data` as the data folder's `nvs.toml`.
///
/// The reader behind the grants a route's hover lists
/// (`rule:ide/a-route-hover-shows-the-programs-grants`). [`extension_set`] finds and resolves its
/// tree with the same two calls, so the two never read two trees. This one reads the files again
/// on every call and caches nothing: an edit to `nvs.toml` changes the
/// next answer with no edit to the source. A document that is not on disk yet takes the host's
/// snapshot. No ownership check is made, because the server only reads.
pub(crate) fn program_tree(path: &Path, data: Option<&Path>) -> Tree {
    use nvs_config::resolve::{Unowned, resolve, roots};
    let Some(dir) = path.parent() else {
        return Tree::None;
    };
    let roots = roots(&[], dir, data, &Unowned);
    let nvs_config::Roots::Files(files) = &roots else {
        return Tree::None;
    };
    let files = files.clone();
    let Ok(resolved) = resolve(&roots, &mut SourceMap::new(), &Unowned) else {
        return Tree::Unread(files);
    };
    let snapshot = nvs_config::Snapshot::build(&resolved, path, &Unowned)
        .or_else(|_| nvs_config::Snapshot::host(&resolved, &Unowned));
    match snapshot {
        Ok(snapshot) => Tree::Read {
            files,
            resolved: Box::new(resolved),
            snapshot,
        },
        Err(_) => Tree::Unread(files),
    }
}

/// [`analyse`], unless `version` has already been superseded.
///
/// This is the whole of cancellation, and it is deliberately a check *around*
/// the walk rather than one inside it: `resolve_program` is a single call with
/// no cancellation point in it, and an analysis a keystroke overtakes is either
/// one that has not started — dropped here — or one whose answer is discarded
/// before it is sent, which is [`Documents::is_current`] asked a second time.
/// Interrupting a walk in flight would need the front end to carry a token
/// through every phase, and it buys one document's parse.
#[must_use]
pub fn analyse_current(documents: &Documents, uri: &Uri, version: i32) -> Option<Analysed> {
    if !documents.is_current(uri, version) {
        return None;
    }
    analyse(documents, uri)
}

/// Replaces the part of `text` that `range` covers with `new`, with the range
/// counted in `encoding`.
///
/// This is one `INCREMENTAL` `didChange` applied to one buffer. The store
/// applies it with [`Documents::change_range`], and `nvs lsp`'s front applies
/// it to the copy it keeps for a replacement child (`crate::front`). Both call
/// this one function, so the two texts stay equal. The offsets are
/// `nvs_diagnostics`'s (`rule:ide/positions-have-one-home`), and a position
/// past the end is clamped as that conversion clamps one.
pub(crate) fn splice(
    text: &mut String,
    range: lsp_types::Range,
    new: &str,
    encoding: nvs_diagnostics::PositionEncoding,
) {
    let at = |position: lsp_types::Position| {
        nvs_diagnostics::SourceFile::offset_in(
            text,
            usize::try_from(position.line).unwrap_or(usize::MAX),
            usize::try_from(position.character).unwrap_or(usize::MAX),
            encoding,
        )
    };
    let start = at(range.start);
    let end = at(range.end).max(start);
    text.replace_range(start..end, new);
}

/// The file a `file:` URI names, or `None` for any other scheme.
///
/// Decoded here rather than through a URI library's decoder because the whole
/// conversion is the ten lines below, and the shape it has to get right is
/// Windows's: a client writes `file:///c%3A/src/a.nvs`, whose path component
/// begins with a `/` that is not part of the path at all.
#[must_use]
pub fn path_of(uri: &Uri) -> Option<PathBuf> {
    if !uri
        .scheme()
        .is_some_and(|scheme| scheme.as_str().eq_ignore_ascii_case("file"))
    {
        return None;
    }
    let decoded = percent_decode(uri.path().as_str())?;
    Some(PathBuf::from(strip_drive_slash(&decoded)))
}

/// The `file:` URI naming `path`, which is how a document the server found on
/// disk is named back to the client.
///
/// `None` for a path this process cannot spell as UTF-8, which no editor could
/// have sent in the first place.
#[must_use]
pub fn uri_of(path: &Path) -> Option<Uri> {
    uri_text(path)?.parse().ok()
}

/// [`uri_of`] for a directory: the same URI with a `/` at its end, which is
/// how a URI says it names a directory. A client reads it to know the target
/// cannot open in an editor tab ([`crate::links`]).
#[must_use]
pub(crate) fn directory_uri_of(path: &Path) -> Option<Uri> {
    let mut uri = uri_text(path)?;
    if !uri.ends_with('/') {
        uri.push('/');
    }
    uri.parse().ok()
}

/// The `file:` URI of `path`, as text, for [`uri_of`] and [`directory_uri_of`].
fn uri_text(path: &Path) -> Option<String> {
    let path = path.to_str()?;
    // `\\?\D:\a` and `D:\a` are the same file, and no client has ever been sent
    // the first spelling — `Path::canonicalize` is where it comes from.
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let mut uri = String::from("file://");
    if !path.starts_with(['/', '\\']) {
        // A drive-letter path is absolute with no leading separator, and the
        // empty authority's own slash goes in front of it.
        uri.push('/');
    }
    for byte in path.bytes() {
        match byte {
            b'\\' | b'/' => uri.push('/'),
            b':' | b'-' | b'.' | b'_' | b'~' => uri.push(char::from(byte)),
            _ if byte.is_ascii_alphanumeric() => uri.push(char::from(byte)),
            _ => write!(uri, "%{byte:02X}").ok()?,
        }
    }
    Some(uri)
}

/// A percent-encoded string's bytes, as UTF-8.
///
/// `None` when an escape is truncated or is not hex, and when what comes out is
/// not UTF-8: a path this server cannot name is better refused than guessed at.
fn percent_decode(encoded: &str) -> Option<String> {
    let bytes = encoded.as_bytes();
    let mut decoded: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut at = 0;

    while let Some(&byte) = bytes.get(at) {
        if byte == b'%' {
            decoded.push(u8::from_str_radix(encoded.get(at + 1..at + 3)?, 16).ok()?);
            at += 3;
        } else {
            decoded.push(byte);
            at += 1;
        }
    }

    String::from_utf8(decoded).ok()
}

/// `/C:/src/a.nvs` without the slash a URI writes in front of a drive letter.
///
/// Unconditional rather than `#[cfg(windows)]`: no absolute POSIX path has a
/// `:` as its second character, so the test cannot fire where it should not,
/// and a conversion that behaves differently per host is one nobody can write a
/// case for.
fn strip_drive_slash(path: &str) -> &str {
    let mut chars = path.chars();
    let looks_like_a_drive = chars.next() == Some('/')
        && chars
            .next()
            .is_some_and(|letter| letter.is_ascii_alphabetic())
        && chars.next() == Some(':');

    if looks_like_a_drive {
        path.get(1..).unwrap_or(path)
    } else {
        path
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use nvs_diagnostics::{Code, Diagnostic, code};

    use super::*;

    /// A directory of fixtures, because a `require` graph is resolved against
    /// the filesystem and there is nowhere else to put one.
    struct TempDir {
        path: nvs_repo::Scratch,
    }

    impl TempDir {
        fn new(name: &str) -> Self {
            Self {
                path: nvs_repo::scratch(&format!("lsp-document-{name}")),
            }
        }

        fn write(&self, name: &str, contents: &str) {
            fs::write(self.path.join(name), contents).expect("write fixture");
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.path.join(name)).expect("read fixture")
        }

        /// What a client would call the fixture, which is the only name the
        /// store knows it by.
        fn uri(&self, name: &str) -> Uri {
            uri_of(&self.path.join(name)).expect("a temp path is UTF-8")
        }
    }

    /// Open every named fixture with the text on disk.
    fn open_from_disk(documents: &mut Documents, dir: &TempDir, names: &[&str]) {
        for name in names {
            documents.open(dir.uri(name), 1, dir.read(name));
        }
    }

    /// `rule:ide/an-open-document-is-its-own-entry-point`: the graph is
    /// resolved with the open buffers overlaid on disk, so a class edited in
    /// one tab is the class another tab resolves against.
    ///
    /// The required file declares `Unsaved` in the buffer and `Saved` on disk,
    /// so what the walk collected says which of the two it read — the text in
    /// the map, and the name in the resolved program, have to be the buffer's.
    #[test]
    fn an_unsaved_buffer_shadows_the_file_on_disk() {
        let dir = TempDir::new("shadow");
        dir.write("lib.nvs", "<?nvs\nclass Saved {}\n");
        dir.write(
            "main.nvs",
            "<?nvs\nrequire 'lib.nvs';\n$u = new Unsaved();\n",
        );

        let mut documents = Documents::new();
        open_from_disk(&mut documents, &dir, &["main.nvs"]);
        documents.open(
            dir.uri("lib.nvs"),
            7,
            "<?nvs\nclass Unsaved {}\n".to_owned(),
        );

        let analysed = analyse(&documents, &dir.uri("main.nvs")).expect("main.nvs is open");

        let lib = analysed
            .loaded
            .iter()
            .map(|file| analysed.map.file(file.id))
            .find(|file| file.path().is_some_and(|path| path.ends_with("lib.nvs")))
            .expect("the walk followed the require");

        assert_eq!(
            lib.text(),
            "<?nvs\nclass Unsaved {}\n",
            "the graph read the file on disk instead of the open buffer"
        );
        assert_eq!(
            dir.read("lib.nvs"),
            "<?nvs\nclass Saved {}\n",
            "the fixture stopped being a shadow: disk and buffer now agree"
        );
        let declared: Vec<&str> = analysed
            .module
            .symbols
            .iter()
            .map(|symbol| symbol.qname.short_name())
            .collect();
        assert!(
            declared.contains(&"Unsaved") && !declared.contains(&"Saved"),
            "name resolution collected the declarations on disk rather than the \
             buffer's: {declared:?}"
        );
    }

    /// A resurvey while a job shares the lenders clones the list. The heap after it is the heap
    /// after a resurvey nobody shared, so what stays at rest does not depend on when a change came.
    #[test]
    fn a_resurvey_while_a_job_shares_the_lenders_holds_the_same_bytes() {
        let dir = TempDir::new("lender-layout");
        fs::create_dir_all(dir.path.join("public")).expect("make public/");
        fs::create_dir_all(dir.path.join("src")).expect("make src/");
        let boot = "<?nvs\nautoload('../src', {prefix: 'Shop', code: true});\n\nuse Shop\\Item;\n\nnew Item();\n";
        dir.write("public/a.nvs", boot);
        dir.write("public/b.nvs", boot);
        dir.write("src/Item.nvs", "<?nvs\nnamespace Shop;\n\nclass Item {}\n");
        let root = dir.path.to_path_buf();
        let held = |shared_by_a_job: bool| {
            let before = nvs_runtime::budget::live_bytes();
            let mut documents = Documents::new();
            documents.survey(crate::CheckScope::Workspace, Some(&root));
            assert_eq!(documents.lenders.len(), 2, "both entries lend a map");
            let job = shared_by_a_job.then(|| Arc::clone(&documents.lenders));
            documents.resurvey(&root.join("public/a.nvs"));
            drop(job);
            let held = nvs_runtime::budget::live_bytes() - before;
            drop(documents);
            held
        };
        held(false);
        assert_eq!(
            held(true),
            held(false),
            "the bytes after a resurvey differ when a job shared the lenders"
        );
    }

    /// A program whose `src/Part.nvs` uses `src/Helper.nvs`, with `Part.nvs`
    /// open and `helper` on disk as `Helper.nvs`.
    fn part_and_helper(case: &str, helper: &str) -> (TempDir, Documents, Uri, PathBuf) {
        let dir = TempDir::new(case);
        fs::create_dir_all(dir.path.join("public")).expect("make public/");
        fs::create_dir_all(dir.path.join("src")).expect("make src/");
        dir.write(
            "public/index.nvs",
            "<?nvs\nautoload('../src', {prefix: 'Shop', code: true});\n\nuse Shop\\Part;\n\nnew Part();\n",
        );
        dir.write(
            "src/Part.nvs",
            "<?nvs\nnamespace Shop;\n\nclass Part\n{\n    public function helper(): Helper\n    {\n        return new Helper();\n    }\n}\n",
        );
        dir.write("src/Helper.nvs", helper);
        let mut documents = Documents::new();
        documents.survey(crate::CheckScope::Workspace, Some(&dir.path));
        open_from_disk(&mut documents, &dir, &["src/Part.nvs"]);
        let (uri, key) = (
            dir.uri("src/Part.nvs"),
            canonical_key(&dir.path.join("src/Helper.nvs")),
        );
        (dir, documents, uri, key)
    }

    const HELPER: &str = "<?nvs\nnamespace Shop;\n\nclass Helper {}\n";

    /// A save is a truncate and a write. An analysis between the two finds no
    /// class in the file and gathers the table of its folder. The next one reads
    /// the whole file, before the event of the write. It frees the table, and its
    /// result depends on the files it would depend on with no save at all.
    #[test]
    fn an_analysis_frees_a_table_that_read_another_text() {
        let (dir, documents, uri, helper) = part_and_helper("empty-helper", "");
        let part = canonical_key(&dir.path.join("src/Part.nvs"));
        let first = documents.analysed(&uri).expect("the document is open");
        assert!(
            first.wants_siblings(),
            "the empty file declares no `Helper`"
        );
        let table = documents
            .siblings
            .table_of(&part)
            .expect("the table of the folder is kept");
        assert!(table.lent.touches(&helper) && table.agrees(&first));

        dir.write("src/Helper.nvs", HELPER);
        documents.raise();
        let second = documents.analysed(&uri).expect("the document is open");
        assert!(!second.wants_siblings());
        assert!(!table.agrees(&second));
        assert!(documents.siblings.table_of(&part).is_none(), "it stayed");

        let (_dir, whole, uri, _) = part_and_helper("whole-helper", HELPER);
        let never = whole.analysed(&uri).expect("the document is open");
        assert_eq!(second.lent.len(), never.lent.len());
    }

    /// A worker that started before a change may gather a table from the files as
    /// they were. Its table comes after the change freed the older ones, and is
    /// not kept.
    #[test]
    fn a_table_gathered_before_a_change_is_not_kept_after_it() {
        let (dir, mut documents, _uri, helper) = part_and_helper("late-table", HELPER);
        let part = canonical_key(&dir.path.join("src/Part.nvs"));
        let root = canonical_key(&dir.path);
        let table = Arc::new(SiblingTable::gather(&documents, &root, &part));
        assert!(table.lent.touches(&helper));

        let before = documents.snapshot();
        documents.resurvey(&helper);
        before.siblings.keep(&part, &table);
        assert!(documents.siblings.table_of(&part).is_none());

        documents.snapshot().siblings.keep(&part, &table);
        assert!(documents.siblings.table_of(&part).is_some());
    }

    /// The rule's last paragraph: editing one document re-analyses every open
    /// document whose graph contains it, and nothing else — an open `main.nvs`
    /// that requires an edited `lib.nvs` is stale until touched otherwise,
    /// which reads as the server being wrong.
    #[test]
    fn editing_a_required_file_republishes_the_requiring_document() {
        let dir = TempDir::new("republish");
        dir.write("lib.nvs", "<?nvs\nclass User {}\n");
        dir.write("main.nvs", "<?nvs\nrequire 'lib.nvs';\n$u = new User();\n");
        dir.write("other.nvs", "<?nvs\nclass Other {}\n");

        let mut documents = Documents::new();
        open_from_disk(&mut documents, &dir, &["main.nvs", "other.nvs"]);
        for name in ["main.nvs", "other.nvs"] {
            let uri = dir.uri(name);
            let analysed = analyse(&documents, &uri).expect("both are open");
            let files: Vec<PathBuf> = analysed.files().collect();
            documents.record_graph(&uri, files);
        }

        // The edit, as a client makes one: `lib.nvs` is opened and changed.
        documents.open(dir.uri("lib.nvs"), 1, dir.read("lib.nvs"));
        assert!(documents.change(
            &dir.uri("lib.nvs"),
            2,
            "<?nvs\nclass User { public int $id; }\n".to_owned()
        ));

        let lib_path = dir.path.join("lib.nvs");
        let republished = |documents: &Documents| -> Vec<String> {
            documents
                .to_republish(&lib_path)
                .iter()
                .map(|uri| uri.as_str().to_owned())
                .collect()
        };

        let after_the_edit = republished(&documents);
        assert!(
            after_the_edit.contains(&dir.uri("main.nvs").as_str().to_owned()),
            "the document that requires the edited file was left stale: {after_the_edit:?}"
        );
        assert!(
            after_the_edit.contains(&dir.uri("lib.nvs").as_str().to_owned()),
            "the edited document itself was not republished: {after_the_edit:?}"
        );
        assert!(
            !after_the_edit.contains(&dir.uri("other.nvs").as_str().to_owned()),
            "a document whose graph never named the edited file was republished: \
             {after_the_edit:?}"
        );

        // Diagnostics are published only for open documents, so closing the
        // requirer takes it out of the answer rather than leaving a graph
        // behind for it.
        documents.close(&dir.uri("main.nvs"));
        assert!(
            !republished(&documents).contains(&dir.uri("main.nvs").as_str().to_owned()),
            "a closed document is still being published for"
        );
    }

    /// `rule:ide/the-server-is-synchronous`: the next keystroke makes the
    /// analysis under way an answer about a document nobody is looking at, and
    /// the version it was started for is the only thing that says so.
    #[test]
    fn an_analysis_for_a_superseded_version_is_cancelled() {
        let dir = TempDir::new("superseded");
        dir.write("main.nvs", "<?nvs\nclass Typed {}\n");

        let mut documents = Documents::new();
        let uri = dir.uri("main.nvs");
        open_from_disk(&mut documents, &dir, &["main.nvs"]);
        assert_eq!(
            analyse_current(&documents, &uri, 1).map(|analysed| analysed.version),
            Some(1),
            "the version the document was opened at is the one on screen"
        );

        // The keystroke that arrives while that walk is still queued.
        assert!(documents.change(&uri, 2, "<?nvs\nclass Retyped {}\n".to_owned()));
        assert!(
            analyse_current(&documents, &uri, 1).is_none(),
            "an analysis for a version the client has already replaced ran anyway"
        );

        let current = analyse_current(&documents, &uri, 2).expect("version 2 is on screen");
        assert_eq!(current.version, 2);
        assert!(
            current.map.file(current.entry).text().contains("Retyped"),
            "the walk read a buffer the change had already replaced"
        );

        // A closed document is current at no version at all: an answer still in
        // flight when the tab closed has nowhere left to go.
        documents.close(&uri);
        assert!(!documents.is_current(&uri, 2));
        assert!(analyse_current(&documents, &uri, 2).is_none());
    }

    /// A URI is the identity on the wire and a path is the one the compiler
    /// uses, and the round trip has to survive a space and a drive letter —
    /// `C:\Program Files` is where this would first be noticed.
    #[test]
    fn a_file_uri_round_trips_through_the_path_it_names() {
        let dir = TempDir::new("round trip");
        dir.write("a.nvs", "<?nvs\n");
        let path = dir.path.join("a.nvs");

        let uri = uri_of(&path).expect("a temp path is UTF-8");
        assert!(uri.as_str().starts_with("file:///"), "{}", uri.as_str());
        assert_eq!(
            path_of(&uri).map(|round_tripped| canonical_key(&round_tripped)),
            Some(canonical_key(&path))
        );
    }

    /// Only a `file:` URI has a path, and a document under any other scheme is
    /// held rather than guessed about.
    #[test]
    fn a_document_that_names_no_file_is_open_and_analysed_as_nothing() {
        let uri: Uri = "untitled:Untitled-1".parse().expect("a valid URI");
        let mut documents = Documents::new();
        documents.open(uri.clone(), 1, "<?nvs\n".to_owned());

        assert_eq!(documents.len(), 1);
        assert!(documents.get(&uri).expect("it is open").path().is_none());
        assert!(analyse(&documents, &uri).is_none());
    }

    /// The bands `rule:ide/diagnostics-are-phase-gated` holds back — name
    /// resolution's, and the type check's across all three it occupies.
    /// Spelled out here rather than read off [`crate::diagnostics`] so a test
    /// and the code it gates cannot agree by sharing one mistake.
    const READS_THE_TREE: &[&str] = &["E03", "E04", "E07", "E08"];

    /// The codes among `diagnostics` that point into the fixture named `name`.
    fn codes_in<'a>(
        diagnostics: impl IntoIterator<Item = &'a Diagnostic>,
        analysed: &Analysed,
        name: &str,
    ) -> Vec<&'static str> {
        diagnostics
            .into_iter()
            .filter(|diagnostic| {
                diagnostic.primary_span().is_some_and(|span| {
                    analysed
                        .map
                        .file(span.file)
                        .path()
                        .is_some_and(|path| path.ends_with(name))
                })
            })
            .filter_map(|diagnostic| diagnostic.code.map(Code::as_str))
            .collect()
    }

    /// Whether any of `codes` is one the gate holds back.
    fn any_reads_the_tree(codes: &[&str]) -> bool {
        codes
            .iter()
            .any(|code| READS_THE_TREE.iter().any(|band| code.starts_with(band)))
    }

    /// `rule:ide/diagnostics-are-phase-gated` in the direction that motivates
    /// it: a file whose parse failed publishes the parse error and not the
    /// cascade underneath it, and the other file in the same graph keeps every
    /// diagnostic of its own — a broken buffer in one tab is not a reason to go
    /// dark in another.
    ///
    /// The first assertion is the one that keeps this honest. Without it the
    /// test passes just as well over an analysis that never ran the type phase
    /// at all, which is exactly the state this crate was in before.
    #[test]
    fn a_parse_error_suppresses_the_type_diagnostics_of_that_file_only() {
        let dir = TempDir::new("gate");
        dir.write("lib.nvs", "<?nvs\nclass User {}\nvar $stray = $nope;\n");
        dir.write(
            "main.nvs",
            "<?nvs\nrequire 'lib.nvs';\nvar $broken = ;\nvar $other = $nope;\n",
        );

        let mut documents = Documents::new();
        open_from_disk(&mut documents, &dir, &["main.nvs"]);
        // The index's analysis checks `lib.nvs`, and the open document's
        // analysis checks its own bodies and reads that output. The index
        // names the entry by a joined path, which on Windows is not the path
        // the URI gives, and the output is read all the same.
        analyse_file(&documents, &dir.path.join("main.nvs"), 1).expect("main.nvs is analysed");
        let analysed = analyse(&documents, &dir.uri("main.nvs")).expect("main.nvs is open");

        let ungated = codes_in(analysed.diags.iter(), &analysed, "main.nvs");
        assert!(
            any_reads_the_tree(&ungated),
            "the walk reported nothing for the gate to suppress, so this case \
             would pass over an analysis that stops at name resolution: {ungated:?}"
        );

        let published = crate::diagnostics::phase_gated(&analysed.diags);
        let main = codes_in(published.iter().copied(), &analysed, "main.nvs");
        assert!(
            main.contains(&code::E_EXPECTED_EXPR.as_str()),
            "the parse error itself was not published: {main:?}"
        );
        assert!(
            !any_reads_the_tree(&main),
            "a diagnostic from below the broken parse reached the editor: {main:?}"
        );

        let lib = codes_in(published.iter().copied(), &analysed, "lib.nvs");
        assert!(
            any_reads_the_tree(&lib),
            "the gate went workspace-wide: a file that parses fine lost its own \
             diagnostics because another file in the graph did not: {lib:?}"
        );
    }

    /// The other direction, which the rule is equally explicit about: the
    /// suppression is one-directional. Resolution and the type check read the
    /// same whole tree, so neither cascades into the other the way a failed
    /// parse cascades into both, and a file with one of each publishes both.
    #[test]
    fn a_resolution_error_does_not_suppress_a_type_error() {
        let dir = TempDir::new("one way");
        dir.write(
            "main.nvs",
            "<?nvs\nclass Greeter {\n    public function count(): int {\n        \
             return \"not an int\";\n    }\n}\nvar $stray = $nope;\n",
        );

        let mut documents = Documents::new();
        open_from_disk(&mut documents, &dir, &["main.nvs"]);
        let analysed = analyse(&documents, &dir.uri("main.nvs")).expect("main.nvs is open");

        let published = crate::diagnostics::phase_gated(&analysed.diags);
        let main = codes_in(published.iter().copied(), &analysed, "main.nvs");

        assert!(
            main.iter().any(|code| code.starts_with("E03")),
            "the resolution error is the premise of this case and it is not \
             here: {main:?}"
        );
        assert!(
            main.iter().any(|code| code.starts_with("E04")
                || code.starts_with("E07")
                || code.starts_with("E08")),
            "the type error was suppressed by a resolution error, which nothing \
             asked for: {main:?}"
        );
        assert_eq!(
            main,
            codes_in(analysed.diags.iter(), &analysed, "main.nvs"),
            "the gate held something back in a file that parses"
        );
    }

    /// `rule:ide/one-grammar-one-tree`: the walk's own parse is the lossless
    /// one, so the trivia and the index come out of the same pass that produced
    /// the statements rather than out of a second one.
    ///
    /// The required file carries a comment too, and it is the control: only the
    /// entry is parsed here, so a trivium from `lib.nvs` in this list would
    /// mean the analysis had started answering about a file no cursor can be
    /// in.
    #[test]
    fn the_entry_documents_trivia_and_index_survive_the_walk() {
        let dir = TempDir::new("lossless");
        dir.write(
            "lib.nvs",
            "<?nvs\n// the required file's comment\nclass Lib {}\n",
        );
        dir.write(
            "main.nvs",
            "<?nvs\nrequire 'lib.nvs';\n// the entry's own comment\nclass Main {}\n",
        );

        let mut documents = Documents::new();
        open_from_disk(&mut documents, &dir, &["main.nvs"]);
        let analysed = analyse(&documents, &dir.uri("main.nvs")).expect("main.nvs is open");

        let text = analysed.map.file(analysed.entry).text();
        let comments: Vec<&str> = analysed
            .trivia
            .iter()
            .filter(|trivium| trivium.kind == nvs_syntax::TriviaKind::LineComment)
            .map(|trivium| &text[trivium.span.start as usize..trivium.span.end as usize])
            .collect();
        assert_eq!(
            comments,
            ["// the entry's own comment"],
            "the entry's comments are not what the walk kept"
        );
        assert!(
            analysed
                .trivia
                .iter()
                .all(|trivium| trivium.span.file == analysed.entry),
            "a trivium came from a file that is not the entry"
        );

        let class = text.find("class Main").expect("the fixture declares it");
        let path = analysed
            .index
            .at(u32::try_from(class).expect("a fixture is short"));
        assert_eq!(
            path.innermost().map(|node| node.kind),
            Some("ClassDecl"),
            "the index does not answer at the entry's own class declaration"
        );
    }

    /// `rule:ide/an-open-document-is-its-own-entry-point`: what the type phase
    /// resolved is kept rather than dropped, because the walk that resolved it
    /// is the only one an editor runs and a cursor request asks exactly that.
    ///
    /// The required file is the control the other way round from the test
    /// above: the class the entry allocates is declared over there, so an
    /// entry-scoped table could not name it. And the type the entry recorded is
    /// read back through the interner kept beside it, which is the whole reason
    /// the two travel together.
    #[test]
    fn the_entry_documents_expression_types_survive_the_walk() {
        let dir = TempDir::new("typed");
        dir.write("lib.nvs", "<?nvs\nclass Lib {}\n");
        dir.write("main.nvs", "<?nvs\nrequire 'lib.nvs';\n$l = new Lib();\n");

        let mut documents = Documents::new();
        open_from_disk(&mut documents, &dir, &["main.nvs"]);
        let analysed = analyse(&documents, &dir.uri("main.nvs")).expect("main.nvs is open");

        let text = analysed.map.file(analysed.entry).text();
        let written = "new Lib()";
        let start = text.find(written).expect("the fixture writes it");
        let span = nvs_diagnostics::Span::new(
            analysed.entry,
            u32::try_from(start).expect("a fixture is short"),
            u32::try_from(start + written.len()).expect("a fixture is short"),
        );

        let Some(nvs_types::ExprInfo::New { class, ty, .. }) = analysed.exprs.lookup(span) else {
            panic!("the walk kept no resolution for the `new` the entry writes");
        };
        assert_eq!(
            class.to_string(),
            "Lib",
            "the `new` resolved to a class the required file does not declare"
        );
        assert!(
            matches!(analysed.interner.get(*ty), nvs_types::Ty::Class(named, args)
                if named == class && args.is_empty()),
            "the type recorded for the `new` does not read back through the interner beside it"
        );
    }

    /// A second request about an unchanged document reads the analysis the
    /// first one kept. A required file written on disk is not seen until a
    /// watcher reports it. That report, an edit, and another document opening
    /// each make the next request walk the graph again.
    #[test]
    fn a_request_reads_the_kept_analysis_until_something_it_read_changes() {
        let dir = TempDir::new("kept");
        dir.write("lib.nvs", "<?nvs\nclass Before {}\n");
        dir.write("main.nvs", "<?nvs\nrequire 'lib.nvs';\n");
        dir.write("other.nvs", "<?nvs\n");
        let main = dir.uri("main.nvs");

        let mut documents = Documents::new();
        open_from_disk(&mut documents, &dir, &["main.nvs"]);

        let first = documents.analysed(&main).expect("main.nvs is open");
        let again = documents.analysed(&main).expect("main.nvs is open");
        assert!(
            Rc::ptr_eq(&first, &again),
            "an unchanged document was analysed again"
        );

        dir.write("lib.nvs", "<?nvs\nclass After {}\n");
        fs::File::options()
            .write(true)
            .open(dir.path.join("lib.nvs"))
            .and_then(|file| {
                file.set_modified(std::time::SystemTime::now() + Duration::from_secs(60))
            })
            .expect("move the required file's modification time");
        let unseen = documents.analysed(&main).expect("main.nvs is open");
        assert!(
            Rc::ptr_eq(&again, &unseen),
            "a request read the disk before a watcher reported the change"
        );

        // The watcher's event marks the file, which raises the revision.
        documents.mark(&dir.path.join("lib.nvs"));
        let rewritten = documents.analysed(&main).expect("main.nvs is open");
        assert!(
            !Rc::ptr_eq(&again, &rewritten),
            "a file written on disk was not read again"
        );
        assert!(
            rewritten
                .map
                .files()
                .any(|file| file.text().contains("class After")),
            "the new analysis did not read the file written on disk"
        );

        documents.change(&main, 2, "<?nvs\n".to_owned());
        let edited = documents.analysed(&main).expect("main.nvs is open");
        assert_eq!(edited.version, 2);

        open_from_disk(&mut documents, &dir, &["other.nvs"]);
        let reopened = documents.analysed(&main).expect("main.nvs is open");
        assert!(
            !Rc::ptr_eq(&edited, &reopened),
            "an open did not empty the kept analyses"
        );

        // An analysis of a version the client has replaced is never kept.
        let stale = analyse(&documents, &main).expect("main.nvs is open");
        documents.change(&main, 3, "<?nvs\n".to_owned());
        let returned = documents.keep(&main, stale);
        let current = documents.analysed(&main).expect("main.nvs is open");
        assert!(
            !Rc::ptr_eq(&returned, &current),
            "a superseded analysis was kept"
        );
        assert_eq!(current.version, 3);
    }
}
