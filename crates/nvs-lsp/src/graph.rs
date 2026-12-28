//! The one change graph: every parse, surface row and per-file check output a
//! process keeps, with what each output read, by hash
//! (`rule:ide/one-change-graph-answers-every-caller`).
//!
//! [`Graph`] owns three tables. `ParseCache` (`crate::parse_cache`) keeps each
//! file's parse and its surface rows, keyed by the hash of its text.
//! [`CheckCache`] keeps each file's checked output. The third table keeps each
//! output's recorded reads (`crate::file_key`): the hash of every input its
//! check read, one hash per read. [`Session`](crate::Session) is the graph's
//! handle, and its module, `crate::session`, says what the tables cost per
//! file.
//!
//! # Decision: a change marks its file, and a request does the work
//!
//! [`Graph::mark`] records that a file may have changed, and computes nothing.
//! A request is an analysis that asks for the outputs of a program's files
//! ([`Graph::check`]). It takes each marked file's parse and rows first, which
//! the walk of the program does, since the parse cache parses a file only when
//! its text hash moved. Then it compares each file's recorded reads with the
//! current hashes, in `crate::file_key`'s order. An output whose reads are
//! all as they were is kept. An output with a moved read is checked again, and
//! its new rows decide whether its own readers are touched at the next
//! comparison. That is the early cutoff: a body edit keeps every row, so it
//! moves no read of any other file.
//!
//! A mark is cleared by the first request whose program loads the file, or
//! by the file's delete ([`Graph::forget`]), since no request loads a
//! deleted file. Two
//! changes to one file before a request are one mark, so an edit that is
//! undone before the request touches no reader.
//!
//! Each request reports what it checked again and the first read that moved,
//! as [`Recomputed`]. The tests count with it, and never with a clock
//! (`rule:testing/perf-two-mechanisms`).
//!
//! # Decision: one interner, rebuilt beside the current one once it doubles
//!
//! A cached output names its types by id in the graph's one interner, so every
//! check runs against it. Once the interner has twice the types it had at its
//! first settle, `crate::session` gives the reasons, the graph rebuilds it. A
//! settle that keeps more files than the graph had at that size takes the size
//! again, so a second program compiled into the graph is not counted as growth.
//! The request that finds it doubled starts a second interner with empty
//! check outputs, and still checks against the current ones, so no request
//! waits for a rebuild. The editor checks its programs into the second tables
//! when its index settles ([`crate::Documents::rebuild`]), and the graph moves
//! to them in one step ([`Graph::move_to_next`]). The recorded reads hash
//! rows and text, never types, so both tables share them. A caller that never
//! checks into the second tables, such as `nvs serve`, moves to them empty at
//! its next settle, and its next compile checks every file once.
//!
//! # Decision: a worker's outputs are stamped with the reads they record
//!
//! A worker checks into a graph of its own, because a check output's type ids
//! belong to one interner. The server's graph keeps the reads of every file,
//! whichever thread checked it: a part's job carries the reads of its files
//! ([`Graph::carry`]), and its result returns the reads the worker recorded
//! ([`Graph::file`]). Each output is stamped with the digest of the reads it
//! recorded. An output whose file's reads another thread recorded since does
//! not match its stamp, and is checked again before it is used.
//!
//! # Decision: an entry's warnings over the whole program are kept by key
//!
//! Two of an entry's warnings are computed after its check, over the whole
//! program. Each request records what its program read ([`Digests`]): the
//! hash of every row with what every file shares, and each file's text hash.
//! The unused-`use` warnings (`crate::diagnostics::unused_uses`) read the
//! entry's text, which imports resolve, and the members each `extend` block
//! adds, so they are kept under the entry's text and every row. A body edit
//! in another file keeps them. The copy and form warnings read the lowering
//! of the whole program, so they are kept under every file's text and every
//! row: a body edit anywhere computes them once, and a request on an
//! unchanged tree computes neither. [`Graph::warning_work`] counts each.
//!
//! # Decision: the copy warnings come from each file's lowered part
//!
//! When the copy and form warnings are computed again, the program is
//! lowered through the one lowering entry `nvs check` uses, with the parts the
//! last lowering of the same entry kept. Each part is keyed by the inputs of
//! `nvs check`'s lowering keys but the store's environment: every row of the
//! program, the file's id and text, and whether it is the entry. A part also
//! carries a digest of what its functions assumed of the functions they
//! reach, so the link lowers again what a moved callee reached, and lowers
//! the whole program where it cannot tell. A body edit therefore lowers its
//! own file. The parts stay in memory and are never written.
//!
//! The parts are kept per entry, not per file across entries. The link needs
//! the program's file order and its lent bodies, which are one program's, and
//! a file's key covers every row of its program, so two entries over
//! different files share no key.
//!
//! # What it costs
//!
//! Per entry analysed: the warnings of each kind and a 32-byte key each,
//! until the entry leaves the tree. Per request: one text hash per file of
//! its program, until the analysis takes them. Per file whose output is
//! kept: its recorded reads, 32 bytes a read, which
//! is about one read per name its check used or failed to find, and a 32-byte
//! stamp. Per file a record in the store gave and no request decoded yet:
//! the record's encoded output, until a request that loads the file decodes
//! it or finds a read moved and drops it. Per file with a part of the signatures (`nvs_types`'s `partial`
//! module gives its size): the 32-byte digest of the part's reads. A part is
//! compared with its reads only where its file's output had a read that
//! moved, because the part read a subset of what the output read. Per marked file: its canonical path, until a request loads it. A
//! request keeps the list of the files it checked again, one path and one
//! read each, until the next request. A job carries one copy of its part's
//! reads. During a rebuild, two interners and two sets of outputs are kept,
//! and never more.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nvs_diagnostics::{Diagnostic, Diagnostics, SourceFile, SourceId, SourceMap, canonical_key};
use nvs_hir::ClassGraph;
use nvs_syntax::ast::Stmt;
use nvs_types::partial::{FileOutput, RecordSink};
use nvs_types::{CheckCache, ExprTypeTable, TypeInterner};
use rustc_hash::{FxHashMap, FxHashSet};

pub use crate::file_key::Read;
/// What a caller confirmed each file holds since it last looked: the hash of
/// its text, by the path a map loads it at. A server's round fills it from its
/// look at the disk, and its compile takes each kept text with that hash
/// ([`Graph::map_confirmed`]). **What it spends:** one path and 32 bytes per
/// file the round confirmed, until the compile ends. Declined: a mark per moved
/// file, since the session's kept texts may come from another program's compile,
/// and a hash compare needs no mark to be right.
pub type Confirmed = std::collections::HashMap<PathBuf, [u8; 32]>;

use crate::file_key::{Reads, Surfaces, reads_other_texts};
use crate::parse_cache::ParseCache;
use crate::records::Front;

/// The parses, the checked outputs, their recorded reads and the interner
/// one process keeps across analyses.
///
/// `nvs serve` keeps one per process under `[opcache] incremental`, through
/// the public methods below, and every program's compile asks it. So a
/// reload parses the files whose text moved and checks the bodies whose reads
/// moved, once each, however many programs read them. Its compile has no file
/// left out.
#[derive(Debug, Default)]
pub struct Graph {
    pub(crate) parses: ParseCache,
    /// The checked output of each file's bodies, by the file's pinned id.
    pub(crate) checks: CheckCache,
    /// The reads each file's last check recorded, on whichever thread it ran.
    reads: FxHashMap<SourceId, Reads>,
    /// The digest of the reads each output in [`checks`](Self::checks) was
    /// recorded with. An output is kept only while it matches the file's
    /// reads in [`reads`](Self::reads), so reads another thread recorded
    /// replace this graph's output of the file.
    stamps: FxHashMap<SourceId, blake3::Hash>,
    /// The digest of the reads each file's part of the signatures recorded,
    /// as [`Surfaces::record`] hashes them. A part is collected again when
    /// its file's reads no longer give this digest. A worker's part shares its
    /// plan's map, and copies it only to change a digest, which a part whose
    /// reads are its plan's never does.
    part_keys: Arc<FxHashMap<SourceId, blake3::Hash>>,
    /// The files whose reads the last request recorded.
    fresh: Vec<SourceId>,
    /// The canonical path of each file marked since a request loaded it.
    marks: FxHashSet<PathBuf>,
    /// What the last request checked again.
    recomputed: Vec<Recomputed>,
    /// The interner every output in [`checks`](Self::checks) names its types
    /// against.
    interner: Arc<TypeInterner>,
    /// The interner's own size at its first settle, `0` until then. A settle
    /// that keeps more parts and outputs than this one did takes the size again.
    settled_len: usize,
    /// [`known`](Self::known) when the graph took
    /// [`settled_len`](Self::settled_len).
    settled_files: usize,
    /// How many times the graph moved to a new interner for its size.
    rebuilds: usize,
    /// The tables a rebuild checks into while every request reads the
    /// current ones, from the request that found the interner doubled until
    /// [`move_to_next`](Self::move_to_next).
    next: Option<Next>,
    /// Whether the current tables are the rebuild's, swapped in by
    /// [`enter_next`](Self::enter_next).
    in_next: bool,
    /// What the last request's program read, until its caller takes it.
    digests: Option<Digests>,
    /// The warnings of each entry that are computed over the whole program
    /// after its check, with the key they were computed under.
    warnings: Warnings,
    /// Each output a record in the store gave ([`seed`](Self::seed)) that no
    /// request has decoded yet. It names no type, so a rebuild keeps it.
    stored: FxHashMap<SourceId, Stored>,
    /// How many stored outputs a request decoded since the graph was made.
    decoded: usize,
    /// The expression facts of each output in [`checks`](Self::checks) that a request
    /// decoded without them, still encoded. The output has the program rows alone until a
    /// request that wants its facts folds them in ([`check_wanting`](Self::check_wanting)).
    pending: FxHashMap<SourceId, Pending>,
    /// The encoded facts of each file the last settle freed, for the lowering of the program
    /// that was checked right before it. A compile settles between its check and its lowering,
    /// and the settle frees every file with no path, such as a built-in component's source,
    /// because its id holds for one source map alone. A lowering of the whole program still
    /// reads that file's facts ([`take_pending_facts`](Self::take_pending_facts)). The next
    /// check and the next settle clear it, so no later program reads facts under a reused id.
    ///
    /// **Cost:** the encoded facts of those files, until the next check.
    freed_facts: FxHashMap<SourceId, Pending>,
    /// How many files' expression facts were decoded since the graph was made.
    facts_decoded: usize,
    /// Whether each check encodes every file it walks into its record as the walk ends
    /// ([`keep_records`](Self::keep_records)).
    keep_records: bool,
    /// On a worker, while a plan runs: whether the next check keeps the rows it read in
    /// `surfaces`, for [`share_signatures`](Self::share_signatures) to give every part.
    keep_surfaces: bool,
    /// The rows the last check read, while `keep_surfaces` is on. On a worker, during a
    /// part: the rows its plan read, which a check over the plan's files and graph reads
    /// in place of its own ([`file_key::Surfaces::fits`]).
    surfaces: Option<Arc<Surfaces>>,
    /// The rows the last check built, with the class graph it built them over. The next check
    /// over the same files, rows and graph takes them and updates the text of each file that
    /// moved ([`Surfaces::refit`]), so a body edit takes one file's text and not every file's
    /// rows. **What it spends:** one row index of the last program, one copy of its class
    /// graph and one digest per file ([`LastSurfaces::agreed`]), per graph, replaced by the next
    /// check that builds its own.
    last_surfaces: Option<LastSurfaces>,
    /// The last clean walk of each entry, by its canonical path, until its next compile
    /// takes it ([`take_resolution`](Self::take_resolution)). **What it spends:** per entry
    /// a server compiled, the walk's result and each file's shape, which a compile builds
    /// and frees otherwise, and one path and 32 bytes per file its map read.
    resolutions: FxHashMap<PathBuf, KeptResolution>,
    /// Each entry's class layouts, by its canonical path, built again per changed file
    /// ([`class_layouts`](Self::class_layouts)). **What it spends:** per entry a server
    /// compiled, [`nvs_types::KeptLayouts`]'s rosters, class graph and table.
    layouts: FxHashMap<PathBuf, nvs_types::KeptLayouts>,
}

/// The rows the last check built ([`Graph::last_surfaces`]), with what it knew of them.
#[derive(Debug)]
struct LastSurfaces {
    surfaces: Arc<Surfaces>,
    /// The class graph the rows were built over.
    over: ClassGraph,
    /// Each file whose recorded reads give their hash over these rows, by the digest of those
    /// reads, which is its stamp. A file that reads another file's text is never in it
    /// ([`crate::file_key::reads_other_texts`]). After a refit, a file in it whose text was not
    /// taken still reads what it recorded, so its reads are not hashed again. **What it
    /// spends:** about 40 bytes per file, freed with the last surfaces. Declined: an index from
    /// each row to the files whose reads name it, which a refit never needs, since a refit
    /// moves no row.
    agreed: FxHashMap<SourceId, blake3::Hash>,
}

/// One file a kept walk's map held, as the map loaded it.
#[derive(Debug, Clone)]
pub struct KeptFile {
    /// The path the map loaded it by.
    pub path: PathBuf,
    /// Its canonical path, where the map kept one.
    pub key: Option<PathBuf>,
    /// The id the map gave it.
    pub id: SourceId,
    /// The hash of the text it read.
    pub hash: [u8; 32],
}

/// A program's last clean walk, with what the front end read beside it: the
/// grant table and the packages. The next compile of the same entry takes it
/// where the walk's inputs are the same and no file but the walk's own moved,
/// and splices each moved file ([`nvs_hir::KeptWalk::splice`]).
#[derive(Debug)]
pub struct KeptResolution {
    /// The walk.
    pub walk: nvs_hir::KeptWalk,
    /// The digest of the walk's inputs beside the files: what was asked and the
    /// extension set.
    pub inputs: [u8; 32],
    /// Every file the map held after the walk and the package check, in its order.
    pub files: Vec<KeptFile>,
    /// Every path the map looked for and found nothing at, in its order.
    pub missed: Vec<PathBuf>,
    /// Every path the map resolved through a link, in its order.
    pub links: Vec<nvs_diagnostics::Link>,
    /// The grant table as the `package.toml` files gave it, before the packages.
    pub grants: nvs_config::grants::Grants,
    /// The packages the check found.
    pub packages: nvs_types::package::Packages,
}

/// The expression facts of a kept output, as its record wrote them, with this process's id of
/// each file they name.
#[derive(Debug)]
struct Pending {
    facts: Vec<u8>,
    named: Vec<SourceId>,
}

/// Decodes the pending facts of the file `id` into its kept output in `checks`. With `give`,
/// it also returns a copy of them. `None` where it has none pending, no kept output, or they do
/// not decode.
fn fold_pending(
    pending: &mut FxHashMap<SourceId, Pending>,
    checks: &mut CheckCache,
    interner: &mut TypeInterner,
    id: SourceId,
    give: bool,
) -> Option<Option<ExprTypeTable>> {
    let Pending { facts, named } = pending.remove(&id)?;
    let output = checks.get_mut(id)?;
    let table = ExprTypeTable::decode_facts(&facts, interner, &named)?;
    let copy = give.then(|| table.clone());
    output.fold_facts(table);
    Some(copy)
}

/// A record a check kept as a file's walk ended ([`Graph::kept_record`]): the hash of each read
/// it recorded, its three parts, and this process's id of each file it names, in order.
pub type KeptRecord<'a> = (&'a [[u8; 32]], &'a nvs_types::record::Parts, &'a [SourceId]);

/// A [`KeptRecord`] the caller took ([`Graph::take_kept_record`]), so its parts are its own.
pub type TakenRecord<'a> = (&'a [[u8; 32]], nvs_types::record::Parts, &'a [SourceId]);

/// Which files' expression facts a request decodes, given the hash of every row of its
/// program: `None` for every file, which is what any caller that lowers the whole program,
/// reports every warning or answers the editor needs.
pub type WantedFacts<'a> = &'a mut dyn FnMut(&[u8; 32]) -> Option<FxHashSet<SourceId>>;

/// Where a one-shot check writes each file's record as its walk ends
/// ([`Graph::check_wanting`]): the front-end key the records are stored under, and the write
/// of one record under its key. The check keeps no record, so a check that walks every file
/// holds one file's record at a time.
///
/// **Cost:** each walked file's store key, a path and a hash, for the length of the check.
pub struct RecordWriter<'a> {
    /// The front-end key of each file of the check, which its record is stored under.
    pub front: &'a crate::records::Front,
    /// Writes one record under its key.
    pub put: &'a mut dyn FnMut([u8; 32], Vec<u8>),
}

impl std::fmt::Debug for RecordWriter<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordWriter")
            .field("front", self.front.shared())
            .finish_non_exhaustive()
    }
}

/// An output a record gave, still encoded: what its check looked up, which
/// the compare of its reads needs, and every other field and the expression
/// table's per-span facts as the record wrote them
/// (`nvs_types::FileOutput::encode_parts`).
#[derive(Debug)]
struct Stored {
    uses: nvs_hir::Uses,
    output: Vec<u8>,
    facts: Vec<u8>,
    /// This process's id of each file the output names, in the record's order.
    named: Vec<SourceId>,
    /// The digest of the reads the record gave.
    stamp: blake3::Hash,
    /// The other records the store lists for the file, newest first, each still a whole
    /// payload with the ids of the files it names. The check tries them in turn where a read
    /// of this one moved (`crate::records::put`).
    others: Vec<(Vec<u8>, Vec<SourceId>)>,
}

impl Stored {
    /// The first of `others` whose reads all hold in `surfaces`, with its reads.
    fn current(
        others: Vec<(Vec<u8>, Vec<SourceId>)>,
        surfaces: &Surfaces,
        graph: &ClassGraph,
        id: SourceId,
    ) -> Option<(Reads, Self)> {
        others.into_iter().find_map(|(payload, named)| {
            let record = crate::records::decode(&payload)?;
            let uses = FileOutput::decode_uses(record.uses)?;
            let reads = Reads::from_hashes(record.reads);
            if surfaces.moved(graph, id, &uses, &reads).is_some() {
                return None;
            }
            let stored = Self {
                uses,
                output: record.output.to_vec(),
                facts: record.facts.to_vec(),
                named,
                stamp: reads.digest(),
                others: Vec::new(),
            };
            Some((reads, stored))
        })
    }
}

/// What one request's program read: the hash of every row with what every
/// file shares, that hash with every file's text, and each file's text hash.
#[derive(Debug)]
pub(crate) struct Digests {
    whole: blake3::Hash,
    program: blake3::Hash,
    texts: Arc<FxHashMap<SourceId, [u8; 32]>>,
}

/// The unused-`use` warnings and the copy warnings of each entry, and the
/// lowered parts its copy warnings came from.
#[derive(Debug, Default)]
struct Warnings {
    uses: Kept,
    copies: Kept,
    /// The lowered part of each file of each entry's program, under the keys
    /// [`part_keys`] gives, and the program's lent bodies. A body edit lowers
    /// its own file and links the others' parts.
    parts: FxHashMap<SourceId, nvs_ir::lower::Reusable>,
}

/// The key of each file's lowered part in the editor, one per file of
/// `files` in program order: BLAKE3 over every row of the program with what
/// every file shares, the file's id, its text digest and whether it is the
/// entry. These are the inputs of `nvs check`'s lowering keys but the store's
/// environment, which one process never changes, and a file's id names it in
/// this process as its canonical path does on disk.
fn part_keys(digests: &Digests, files: &[SourceId]) -> Vec<[u8; 32]> {
    files
        .iter()
        .enumerate()
        .map(|(at, id)| {
            let mut hasher = blake3::Hasher::new();
            hasher.update(b"nvs editor lowered part\0");
            hasher.update(digests.whole.as_bytes());
            hasher.update(&id.index().to_le_bytes());
            hasher.update(digests.texts.get(id).unwrap_or(&[0; 32]));
            hasher.update(&[u8::from(at == 0)]);
            *hasher.finalize().as_bytes()
        })
        .collect()
}

/// One kind of warning per entry, each with the key it was computed under.
#[derive(Debug, Default)]
struct Kept {
    by_entry: FxHashMap<SourceId, (blake3::Hash, Vec<Diagnostic>)>,
    /// How many times a warning of this kind was computed.
    computed: usize,
}

impl Kept {
    /// The kept warnings of `entry` when `key` is the key they were computed
    /// under, else the ones `compute` gives, kept under `key`. Without a key
    /// they are computed and not kept.
    fn get_or(
        &mut self,
        entry: SourceId,
        key: Option<blake3::Hash>,
        compute: impl FnOnce() -> Vec<Diagnostic>,
    ) -> Vec<Diagnostic> {
        if let Some(key) = key
            && let Some((kept, warnings)) = self.by_entry.get(&entry)
            && *kept == key
        {
            return warnings.clone();
        }
        self.computed += 1;
        let warnings = compute();
        match key {
            Some(key) => {
                self.by_entry.insert(entry, (key, warnings.clone()));
            }
            None => {
                self.by_entry.remove(&entry);
            }
        }
        warnings
    }
}

/// The interner, the checked outputs and their stamps a rebuild fills.
#[derive(Debug, Default)]
struct Next {
    interner: Arc<TypeInterner>,
    checks: CheckCache,
    stamps: FxHashMap<SourceId, blake3::Hash>,
    pending: FxHashMap<SourceId, Pending>,
}

impl Next {
    /// Swaps these tables with the graph's own.
    fn swap(&mut self, graph: &mut Graph) {
        std::mem::swap(&mut self.interner, &mut graph.interner);
        std::mem::swap(&mut self.checks, &mut graph.checks);
        std::mem::swap(&mut self.stamps, &mut graph.stamps);
        std::mem::swap(&mut self.pending, &mut graph.pending);
    }
}

/// What a plan's graph shares with each part of it: the interner its check
/// ran with, the signature parts and the fold it left, and each part's key
/// (`crate::workers`).
///
/// **Cost:** one reference count for the interner and one per file's part,
/// one map of the parts' keys, and a copy of the class graph. The plan's rows
/// are one [`Surfaces`] for every part, about 0.9 MB on a graph of 2101 files,
/// where each part in flight built its own before. A part interns its own
/// types in a layer over the plan's interner, so it copies neither the
/// interner nor the graph's signatures.
#[derive(Debug)]
pub(crate) struct SharedSignatures {
    interner: Arc<TypeInterner>,
    signatures: nvs_types::Signatures,
    part_keys: Arc<FxHashMap<SourceId, blake3::Hash>>,
    /// The rows the plan's check read, which each part's check reads in place of
    /// its own.
    surfaces: Option<Arc<Surfaces>>,
}

/// Recorded reads by file, as a job carries them to a worker and a worker
/// returns the ones it recorded.
#[derive(Debug, Default, Clone)]
pub(crate) struct Carried(Vec<(SourceId, Reads)>);

impl Carried {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// One file a request checked again, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recomputed {
    /// The file's path as the program loaded it, or `None` for a file with no
    /// path, such as one an extension carries.
    pub path: Option<PathBuf>,
    /// The first of its recorded reads that moved, or `None` where the graph
    /// kept no output for it.
    pub why: Option<Read>,
}

impl Graph {
    /// A graph whose parses keep no trivia and no syntax index, which only an
    /// open document's analysis reads. `nvs serve` keeps one: every reload
    /// lowers every file from its statements and its checked output, so those
    /// stay, and the rest of the parse is freed as it is made.
    #[must_use]
    pub fn lean() -> Self {
        let mut graph = Self::default();
        graph.parses.make_lean();
        graph
    }

    /// How many files keep their trivia and syntax index. `0` in a lean
    /// graph.
    #[must_use]
    pub fn editing(&self) -> usize {
        self.parses.editing()
    }

    /// Records that the file at `path` may have changed. Nothing is read or
    /// computed until a request loads the file, and that load reads it from
    /// the disk.
    pub fn mark(&mut self, path: &Path) {
        let key = canonical_key(path);
        self.parses.forget_text(&key);
        self.marks.insert(key);
    }

    /// Files the parses and texts a worker made into the cache. A worker read
    /// each text it files after the file's last mark, so the mark of each is
    /// taken back, as [`unmark`](Self::unmark) does. A load compares hashes
    /// whatever the mark says, so a mark only makes the next load read the
    /// disk, and a text read after it is that read.
    pub(crate) fn file_parses(&mut self, made: crate::parse_cache::Made) {
        for key in self.parses.file(made, &self.marks) {
            self.marks.remove(&*key);
        }
    }

    /// Takes back the mark of the file at `path`, whose text on disk the
    /// caller read at `stamp`: `text` is kept, so the next request reads no
    /// file for it. A load compares hashes whatever the mark says, so a text
    /// that moved is parsed again from the kept copy.
    pub fn unmark(&mut self, path: &Path, text: &str, stamp: nvs_diagnostics::Stamp) {
        let key = canonical_key(path);
        self.parses.keep_text(&key, text, stamp);
        self.marks.remove(&key);
    }

    /// [`unmark`](Self::unmark) for a caller that already has the BLAKE3 hash of `text`,
    /// `hash`, such as a load that checked each file's digest. It hashes nothing.
    pub fn unmark_hashed(
        &mut self,
        path: &Path,
        text: &str,
        stamp: nvs_diagnostics::Stamp,
        hash: [u8; 32],
    ) {
        let key = canonical_key(path);
        self.parses.keep_hashed_text(&key, text, stamp, hash);
        self.marks.remove(&key);
    }

    /// Forgets the file at `path`, which is gone from the disk: its mark and
    /// its kept text. No request loads a deleted file, so its mark would
    /// otherwise stay until the process ends. A reader of the file sees the
    /// rows it declared go, and is checked again for that.
    pub fn forget(&mut self, path: &Path) {
        let key = canonical_key(path);
        self.parses.forget_text(&key);
        self.marks.remove(&key);
    }

    /// The canonical path of every file marked since a request loaded it,
    /// sorted.
    #[must_use]
    pub fn marked(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self.marks.iter().cloned().collect();
        out.sort_unstable();
        out
    }

    /// The files the last request checked again, in the program's order.
    #[must_use]
    pub fn recomputed(&self) -> &[Recomputed] {
        &self.recomputed
    }

    /// How many files were parsed since the graph was made.
    #[must_use]
    pub const fn parsed(&self) -> usize {
        self.parses.misses()
    }

    /// Runs `check` with the files of `files` whose recorded reads moved, the
    /// cache and the interner, and then records the reads of every file it
    /// walked. `front` and `graph` are what [`Surfaces::new`] takes. A file in
    /// `left_out` is not walked, so it keeps the reads it had, and the next
    /// analysis that owns it checks it.
    ///
    /// The interner is copied first if a kept analysis still shares it. Once
    /// it has grown to twice its size at its first settle, a rebuild starts
    /// beside it, and this check still runs against it.
    pub(crate) fn check<R>(
        &mut self,
        files: &[&SourceFile],
        front: &Front,
        graph: &ClassGraph,
        left_out: &FxHashSet<SourceId>,
        check: impl FnOnce(&FxHashSet<SourceId>, &mut CheckCache, &mut TypeInterner) -> R,
    ) -> R {
        self.check_with(
            files,
            front,
            graph,
            left_out,
            None,
            None,
            |bodies, cache, interner, _| check(bodies, cache, interner),
        )
    }

    /// [`check`](Self::check) with every file the caller owns, where only the files `wanted`
    /// names get their expression facts. Each other output a record gives is decoded without
    /// them, and keeps them encoded until a request wants them. So the table the check folds
    /// has every file's program rows and only those files' facts, which is all a caller that
    /// lowers only those files reads.
    ///
    /// With [`keep_records`](Self::keep_records) on and a `writer`, each walked file's record
    /// is written as its walk ends, and `check` passes on the sink it is given to
    /// [`nvs_types::check::check_program_partial`]. It writes the records
    /// [`crate::records::prepare`] would give, and the graph keeps none of them.
    pub fn check_wanting<R>(
        &mut self,
        files: &[&SourceFile],
        front: &Front,
        graph: &ClassGraph,
        wanted: WantedFacts<'_>,
        writer: Option<RecordWriter<'_>>,
        check: impl FnOnce(
            &FxHashSet<SourceId>,
            &mut CheckCache,
            &mut TypeInterner,
            Option<RecordSink<'_>>,
        ) -> R,
    ) -> R {
        self.check_with(
            files,
            front,
            graph,
            &FxHashSet::default(),
            Some(wanted),
            writer,
            check,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "check's inputs, and the two optional hooks a one-shot run gives it"
    )]
    fn check_with<R>(
        &mut self,
        files: &[&SourceFile],
        front: &Front,
        graph: &ClassGraph,
        left_out: &FxHashSet<SourceId>,
        wanted: Option<WantedFacts<'_>>,
        writer: Option<RecordWriter<'_>>,
        check: impl FnOnce(
            &FxHashSet<SourceId>,
            &mut CheckCache,
            &mut TypeInterner,
            Option<RecordSink<'_>>,
        ) -> R,
    ) -> R {
        self.freed_facts.clear();
        // The request that finds the interner doubled starts a rebuild and
        // still checks against the current tables, so it waits for nothing.
        // More parts and outputs than at the last take are files collected or
        // checked for the first time, not growth from edits, so the size is
        // taken again first.
        if !self.in_next && self.settled_len > 0 && self.known() > self.settled_files {
            self.take_size();
        }
        let len = self.interner.own_len();
        if !self.in_next
            && self.next.is_none()
            && self.settled_len > 0
            && len >= 2 * self.settled_len
        {
            self.next = Some(Next::default());
        }
        // An output whose reads another thread recorded since is not the
        // output those reads describe, so it is checked again.
        for src in files {
            let id = src.id();
            let stale = match (self.reads.get(&id), self.stamps.get(&id)) {
                (Some(recorded), Some(stamp)) => recorded.digest() != *stamp,
                (Some(_), None) => true,
                (None, _) => false,
            };
            if stale {
                self.checks.remove(id);
                self.stamps.remove(&id);
                self.pending.remove(&id);
            }
            if self.stored.get(&id).is_some_and(|stored| {
                self.reads
                    .get(&id)
                    .is_none_or(|recorded| recorded.digest() != stored.stamp)
            }) {
                self.stored.remove(&id);
            }
        }
        if !self.marks.is_empty() {
            for path in files.iter().filter_map(|src| src.path()) {
                self.marks.remove(&canonical_key(path));
            }
        }
        // A part of a plan's graph reads the rows its plan read, so the workers in flight
        // hold one copy of them.
        // The graph the rows this check builds or updates were built over, to keep with them.
        let mut built_over: Option<ClassGraph> = None;
        // The files whose reads agree with the rows this check reads. Where the rows were
        // refit, it starts as the last check's list less the files the refit took, and
        // `refit_rows` lets a file in it skip the compare.
        let mut agreed: FxHashMap<SourceId, blake3::Hash> = FxHashMap::default();
        let mut refit_rows = false;
        let surfaces_part = nvs_diagnostics::times::part(nvs_diagnostics::times::Part::Surfaces);
        let surfaces = match self.surfaces.take() {
            Some(shared) if !self.keep_surfaces && shared.fits(files, front, graph) => {
                self.surfaces = Some(Arc::clone(&shared));
                shared
            }
            kept => {
                self.surfaces = kept.filter(|_| !self.keep_surfaces);
                let last = self.last_surfaces.take();
                let refit = last.and_then(|mut last| {
                    if last.over != *graph {
                        return None;
                    }
                    let taken = Arc::get_mut(&mut last.surfaces)?.refit(
                        &self.parses,
                        files,
                        front,
                        graph,
                    )?;
                    Some((last, taken))
                });
                match refit {
                    Some((mut last, taken)) => {
                        nvs_diagnostics::work::count_n(
                            nvs_diagnostics::work::Kind::Surfaces,
                            taken.len(),
                        );
                        for id in &taken {
                            last.agreed.remove(id);
                        }
                        agreed = last.agreed;
                        refit_rows = true;
                        built_over = Some(last.over);
                        last.surfaces
                    }
                    None => {
                        nvs_diagnostics::work::count_n(
                            nvs_diagnostics::work::Kind::Surfaces,
                            files.len(),
                        );
                        built_over = Some(graph.clone());
                        Arc::new(Surfaces::new(
                            &self.parses,
                            files.iter().copied(),
                            front,
                            graph,
                        ))
                    }
                }
            }
        };
        drop(surfaces_part);
        let wanted = wanted.and_then(|wanted| wanted(surfaces.whole().as_bytes()));
        let moved_part = nvs_diagnostics::times::part(nvs_diagnostics::times::Part::Moved);
        let wants = |id: SourceId| wanted.as_ref().is_none_or(|wanted| wanted.contains(&id));
        let mut why: FxHashMap<SourceId, Option<Read>> = FxHashMap::default();
        for src in files {
            let id = src.id();
            // A stored output is compared by what it looked up, and decoded
            // only where no read moved, so a file checked again costs no
            // decode.
            if self.checks.get(id).is_none()
                && let Some(mut stored) = self.stored.remove(&id)
                && let Some(recorded) = self.reads.get(&id)
            {
                // Another record the store lists for the file, written by another program
                // that read it with other rows, may hold where this one's reads moved.
                nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Compared);
                if let Some(read) = surfaces.moved(graph, id, &stored.uses, recorded) {
                    let others = std::mem::take(&mut stored.others);
                    let Some((reads, other)) = Stored::current(others, &surfaces, graph, id) else {
                        why.insert(id, Some(read));
                        continue;
                    };
                    self.reads.insert(id, reads);
                    stored = other;
                }
                let other_texts = reads_other_texts(&stored.uses);
                let interner = Arc::make_mut(&mut self.interner);
                let want = wants(id);
                let decoded = if want {
                    FileOutput::decode_rest(
                        &stored.output,
                        &stored.facts,
                        stored.uses,
                        interner,
                        &stored.named,
                    )
                } else {
                    FileOutput::decode_output(&stored.output, stored.uses, interner, &stored.named)
                };
                match decoded {
                    Some(output) => {
                        self.decoded += 1;
                        if want {
                            self.facts_decoded += 1;
                        } else {
                            self.pending.insert(
                                id,
                                Pending {
                                    facts: stored.facts,
                                    named: stored.named,
                                },
                            );
                        }
                        self.checks.insert(id, output);
                        self.stamps.insert(id, stored.stamp);
                        if other_texts {
                            agreed.remove(&id);
                        } else {
                            agreed.insert(id, stored.stamp);
                        }
                    }
                    None => {
                        why.insert(id, None);
                    }
                }
                continue;
            }
            match (self.reads.get(&id), self.checks.get(id)) {
                (Some(recorded), Some(output)) => {
                    // A file whose reads agreed with the rows before a refit, and whose text
                    // the refit did not take, reads the same hashes now. Its stamp is the
                    // digest of the reads the agreement named.
                    let stamp = self.stamps.get(&id);
                    if refit_rows && stamp.is_some() && agreed.get(&id) == stamp {
                        continue;
                    }
                    nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Compared);
                    match surfaces.moved(graph, id, output.uses(), recorded) {
                        Some(read) => {
                            why.insert(id, Some(read));
                        }
                        None => match stamp {
                            Some(stamp) if !reads_other_texts(output.uses()) => {
                                agreed.insert(id, *stamp);
                            }
                            _ => {
                                agreed.remove(&id);
                            }
                        },
                    }
                }
                _ => {
                    why.insert(id, None);
                }
            }
        }
        // A file checked again gets a whole new output. A kept output whose facts are
        // wanted now takes them before the check folds it, and one whose facts do not
        // decode is checked again.
        for src in files {
            let id = src.id();
            let checked_again = why.contains_key(&id);
            if checked_again {
                self.pending.remove(&id);
                continue;
            }
            if !wants(id) || !self.pending.contains_key(&id) {
                continue;
            }
            let interner = Arc::make_mut(&mut self.interner);
            if fold_pending(&mut self.pending, &mut self.checks, interner, id, false).is_some() {
                self.facts_decoded += 1;
            } else {
                self.checks.remove(id);
                self.stamps.remove(&id);
                why.insert(id, None);
            }
        }
        drop(moved_part);
        let bodies: FxHashSet<SourceId> = why.keys().copied().collect();
        // A file's part of the signatures read a subset of what its check
        // output read, so a file whose output is kept keeps its part. Each
        // other file's part is compared with the reads it recorded.
        let part_keys = &mut self.part_keys;
        self.checks.retain_parts(|id, uses| {
            !bodies.contains(&id)
                || part_keys
                    .get(&id)
                    .is_some_and(|key| surfaces.record(graph, id, uses).digest() == *key)
        });
        // The codec passes read declarations and their own sites, so they
        // run again only when a row of the program or a site moved.
        self.checks.set_surface(*surfaces.whole().as_bytes());
        self.checks.set_keep_records(self.keep_records);
        // A run that writes its records gets each one as its file's walk ends. It names the
        // files `records::prepare` would name, and a record that names others, because a file
        // of the program has no path, is not written.
        let keys: Vec<(SourceId, PathBuf, [u8; 32])> = match &writer {
            Some(_) if self.keep_records => files
                .iter()
                .filter_map(|src| {
                    // `file_key`'s reads, of the parse cache alone, beside `part_keys`.
                    let (text, _) = self.parses.hashes(src)?;
                    Some((
                        src.id(),
                        self.parses.key_of(src).into_owned(),
                        *text.as_bytes(),
                    ))
                })
                .collect(),
            _ => Vec::new(),
        };
        let at: FxHashMap<SourceId, usize> = keys
            .iter()
            .enumerate()
            .map(|(at, (id, _, _))| (*id, at))
            .collect();
        let ids: Vec<SourceId> = keys.iter().map(|(id, _, _)| *id).collect();
        let paths: Vec<&Path> = keys.iter().map(|(_, path, _)| path.as_path()).collect();
        let mut writer = writer.filter(|_| !keys.is_empty());
        // The reads the sink hashed for each record, which the stamps below take as they are.
        let mut hashed: FxHashMap<SourceId, Reads> = FxHashMap::default();
        let out = {
            let (by_file, keys, at, ids, paths) = (&surfaces, &keys, &at, &ids, &paths);
            let hashed = &mut hashed;
            let mut sink = writer.as_mut().map(|writer| {
                move |id: SourceId,
                      uses: &nvs_hir::Uses,
                      parts: nvs_types::record::Parts,
                      named: &[SourceId]| {
                    let Some(&at) = at.get(&id) else {
                        return;
                    };
                    let reads = by_file.record(graph, id, uses);
                    let named_paths: &[&Path] = if named == [id] {
                        std::slice::from_ref(&paths[at])
                    } else if named == ids.as_slice() {
                        paths
                    } else {
                        return;
                    };
                    let (_, path, text) = &keys[at];
                    if let Some(payload) = crate::records::encode(
                        reads.hashes(),
                        named_paths,
                        &parts.uses,
                        &parts.output,
                        &parts.facts,
                    ) {
                        (writer.put)(
                            crate::records::key(path, text, &writer.front.of(id)),
                            payload,
                        );
                    }
                    hashed.insert(id, reads);
                }
            });
            check(
                &bodies,
                &mut self.checks,
                Arc::make_mut(&mut self.interner),
                sink.as_mut().map(|sink| sink as RecordSink<'_>),
            )
        };
        for src in files {
            let id = src.id();
            if (bodies.contains(&id) || !part_keys.contains_key(&id))
                && let Some(uses) = self.checks.signature_uses(id)
            {
                let digest = surfaces.record(graph, id, uses).digest();
                if part_keys.get(&id) != Some(&digest) {
                    Arc::make_mut(part_keys).insert(id, digest);
                }
            }
        }
        self.recomputed.clear();
        self.fresh.clear();
        for src in files {
            let id = src.id();
            if why.contains_key(&id) {
                agreed.remove(&id);
            }
            if left_out.contains(&id) {
                continue;
            }
            let Some(read) = why.remove(&id) else {
                continue;
            };
            match self.checks.get(id) {
                Some(output) => {
                    let reads = hashed
                        .remove(&id)
                        .unwrap_or_else(|| surfaces.record(graph, id, output.uses()));
                    let stamp = reads.digest();
                    if !reads_other_texts(output.uses()) {
                        agreed.insert(id, stamp);
                    }
                    self.stamps.insert(id, stamp);
                    self.reads.insert(id, reads);
                    self.fresh.push(id);
                }
                None => {
                    self.reads.remove(&id);
                    self.stamps.remove(&id);
                }
            }
            self.recomputed.push(Recomputed {
                path: src.path().map(Path::to_path_buf),
                why: read,
            });
        }
        let whole = *surfaces.whole();
        let texts = surfaces.texts();
        let mut program = blake3::Hasher::new();
        program.update(whole.as_bytes());
        for src in files {
            let id = src.id();
            program.update(&id.index().to_le_bytes());
            program.update(texts.get(&id).unwrap_or(&[0; 32]));
        }
        self.digests = Some(Digests {
            whole,
            program: program.finalize(),
            texts,
        });
        if let Some(over) = built_over {
            self.last_surfaces = Some(LastSurfaces {
                surfaces: Arc::clone(&surfaces),
                over,
                agreed,
            });
        }
        if self.keep_surfaces {
            self.surfaces = Some(surfaces);
        }
        out
    }

    /// What the last request's program read, for the warnings kept per entry
    /// ([`warnings`](Self::warnings)). `None` once taken, and before the
    /// first request.
    pub(crate) fn take_digests(&mut self) -> Option<Digests> {
        self.digests.take()
    }

    /// The hash of every row of the last request's program, with what every
    /// file shares, without taking it. A file's lowering reads its own text and
    /// these rows, so a compile keys each file's lowered part on both. `None`
    /// before the first request and once [`take_digests`](Self::take_digests)
    /// took it.
    #[must_use]
    pub fn rows(&self) -> Option<[u8; 32]> {
        self.digests
            .as_ref()
            .map(|digests| *digests.whole.as_bytes())
    }

    /// The `W1026` warnings of `entry`, kept while its text and every row of
    /// its program are what they were (`crate::diagnostics::unused_uses`
    /// reads nothing else), or computed by `compute` and kept.
    pub(crate) fn unused_uses(
        &mut self,
        digests: Option<&Digests>,
        entry: SourceId,
        compute: impl FnOnce() -> Vec<Diagnostic>,
    ) -> Vec<Diagnostic> {
        // An entry the request did not load has no text hash, so its
        // warnings are computed and not kept.
        let key = digests.and_then(|digests| {
            let text = digests.texts.get(&entry)?;
            let mut hasher = blake3::Hasher::new();
            hasher.update(digests.whole.as_bytes());
            hasher.update(&entry.index().to_le_bytes());
            hasher.update(text);
            Some(hasher.finalize())
        });
        self.warnings.uses.get_or(entry, key, compute)
    }

    /// The copy and form warnings of `entry`, kept while the text of every
    /// file of its program and every row are what they were. Every check
    /// output, and so the lowering, is a function of those.
    ///
    /// Where they are not kept, `compute` gives them. It takes each file's
    /// part key, one per file of `files` in program order, and the parts the
    /// last lowering of `entry`'s program kept. It gives the warnings and the
    /// parts of its own lowering, which replace the kept ones. `None` drops
    /// them, as a lowering that failed does. An entry the request did not load has no key: its
    /// warnings and parts are computed and not kept.
    pub(crate) fn copy_warnings(
        &mut self,
        digests: Option<&Digests>,
        entry: SourceId,
        files: &[SourceId],
        compute: impl FnOnce(
            Option<&[[u8; 32]]>,
            Option<&nvs_ir::lower::Reusable>,
        ) -> (Vec<Diagnostic>, Option<nvs_ir::lower::Reusable>),
    ) -> Vec<Diagnostic> {
        let digests = digests.filter(|digests| digests.texts.contains_key(&entry));
        let key = digests.map(|digests| {
            let mut hasher = blake3::Hasher::new();
            hasher.update(digests.program.as_bytes());
            hasher.update(&entry.index().to_le_bytes());
            hasher.finalize()
        });
        let keys = digests.map(|digests| part_keys(digests, files));
        let parts = &mut self.warnings.parts;
        self.warnings.copies.get_or(entry, key, || {
            let kept = keys.as_ref().and_then(|_| parts.get(&entry));
            let (warnings, now) = compute(keys.as_deref(), kept);
            match now.filter(|_| keys.is_some()) {
                Some(now) => {
                    parts.insert(entry, now);
                }
                None => {
                    parts.remove(&entry);
                }
            }
            warnings
        })
    }

    /// How many times the unused-`use` warnings and the copy warnings of an
    /// entry were computed, since the graph was made.
    #[must_use]
    pub const fn warning_work(&self) -> (usize, usize) {
        (self.warnings.uses.computed, self.warnings.copies.computed)
    }

    /// The reads this graph recorded for the files under the canonical
    /// `keys`, for a worker's job ([`adopt`](Self::adopt)).
    pub(crate) fn carry<'a>(&self, keys: impl IntoIterator<Item = &'a Path>) -> Carried {
        Carried(
            keys.into_iter()
                .filter_map(|key| self.parses.pinned(key))
                .filter_map(|id| Some((id, self.reads.get(&id)?.clone())))
                .collect(),
        )
    }

    /// On a worker: takes the reads a job carried as the only reads this
    /// graph has. Each output whose stamp is not their digest is checked
    /// again at the next request, and every file without one is checked.
    pub(crate) fn adopt(&mut self, carried: Carried) {
        self.reads.clear();
        self.reads.extend(carried.0);
    }

    /// On a worker: the reads the last request recorded, for the server to
    /// file ([`file`](Self::file)). The graph keeps no reads after it, only
    /// the stamp of each output.
    pub(crate) fn take_fresh(&mut self) -> Carried {
        let fresh = std::mem::take(&mut self.fresh);
        let out = fresh
            .into_iter()
            .filter_map(|id| Some((id, self.reads.remove(&id)?)))
            .collect();
        self.reads.clear();
        Carried(out)
    }

    /// On a worker, before a plan: copies into the graph's interner the types of
    /// the plan interner a part layered it over, so the interner the plan
    /// shares sits on the `Core` base alone. Without it a worker's plans would
    /// make a chain of interners, each keeping the plan before it alive. Every
    /// id names the same type, so no kept output changes.
    ///
    /// **Cost:** one copy of the plan's interner, once per plan on a worker
    /// that ran a part before it.
    pub(crate) fn flatten_interner(&mut self) {
        if !self.interner.is_over_shared() {
            return;
        }
        let before = self.interner.own_len();
        self.interner = Arc::new(self.interner.flattened());
        // The size the interner settled at grows by the types it took in, so
        // the copy does not read as growth.
        if self.settled_len > 0 {
            self.settled_len += self.interner.own_len() - before;
        }
    }

    /// On a worker, after a plan: the interner, the signature parts and the
    /// fold the plan's check left, with each part's key, for every part of the
    /// plan's graph to start from ([`adopt_signatures`](Self::adopt_signatures)).
    pub(crate) fn share_signatures(&mut self) -> SharedSignatures {
        self.keep_surfaces = false;
        SharedSignatures {
            interner: Arc::clone(&self.interner),
            signatures: self.checks.signatures(),
            part_keys: Arc::clone(&self.part_keys),
            surfaces: self.surfaces.take(),
        }
    }

    /// On a worker, before a plan: the next check keeps the rows it reads, which
    /// [`share_signatures`](Self::share_signatures) gives every part of the plan.
    pub(crate) fn keep_surfaces(&mut self) {
        self.keep_surfaces = true;
        self.surfaces = None;
    }

    /// On a worker, after a part: frees the rows its plan shared, so the worker holds
    /// none between jobs and no later graph is taken for the plan's.
    pub(crate) fn forget_shared_surfaces(&mut self) {
        self.keep_surfaces = false;
        self.surfaces = None;
    }

    /// On a worker, before a part: starts from the signatures a plan shared,
    /// so the part's check collects and folds none. Every output this graph
    /// kept names its types in its old interner, so it is deleted, as a move
    /// to a rebuild's tables deletes them. A graph that checks against that
    /// interner already changes nothing.
    pub(crate) fn adopt_signatures(&mut self, shared: &SharedSignatures) {
        self.surfaces.clone_from(&shared.surfaces);
        if Arc::ptr_eq(&self.interner, &shared.interner)
            || self.interner.is_bare_layer_over(&shared.interner)
        {
            return;
        }
        self.leave_next();
        self.next = None;
        // The part's own types go in a layer over the plan's interner, so the
        // part never copies it.
        self.interner = Arc::new(TypeInterner::layer_over_shared(Arc::clone(
            &shared.interner,
        )));
        self.checks.adopt(&shared.signatures);
        self.stamps.clear();
        self.pending.clear();
        self.part_keys = Arc::clone(&shared.part_keys);
        self.settled_len = 0;
    }

    /// On the server's thread: files the reads a worker recorded. An output
    /// this graph has of one of those files is checked again before it is
    /// used, because it is not the output those reads describe.
    pub(crate) fn file(&mut self, carried: Carried) {
        self.reads.extend(carried.0);
    }

    /// Whether a rebuild of the type table waits to be checked into.
    #[must_use]
    pub const fn rebuilding(&self) -> bool {
        self.next.is_some()
    }

    /// Swaps the rebuild's tables in, so the next checks fill them. Returns
    /// `false` when no rebuild waits. [`leave_next`](Self::leave_next) swaps
    /// the current tables back.
    pub(crate) fn enter_next(&mut self) -> bool {
        let Some(mut next) = self.next.take() else {
            return false;
        };
        next.swap(self);
        self.next = Some(next);
        self.in_next = true;
        true
    }

    /// Swaps the current tables back after [`enter_next`](Self::enter_next).
    pub(crate) fn leave_next(&mut self) {
        if !self.in_next {
            return;
        }
        if let Some(mut next) = self.next.take() {
            next.swap(self);
            self.next = Some(next);
        }
        self.in_next = false;
    }

    /// Moves the graph to the rebuild's tables in one step, and frees the
    /// current ones once no kept analysis shares their interner. A file the
    /// rebuild did not check has no output in them, so the next request that
    /// reads it checks it.
    pub(crate) fn move_to_next(&mut self) {
        self.leave_next();
        let Some(next) = self.next.take() else {
            return;
        };
        let Next {
            interner,
            checks,
            stamps,
            pending,
        } = next;
        self.interner = interner;
        self.checks = checks;
        self.stamps = stamps;
        self.pending = pending;
        self.settled_len = 0;
        self.rebuilds += 1;
    }

    /// The graph's interner, for an analysis to keep.
    pub fn shared_interner(&self) -> Arc<TypeInterner> {
        Arc::clone(&self.interner)
    }

    /// [`check`](Self::check) with no file left out: a compile owns every
    /// file of its program.
    pub fn check_all<R>(
        &mut self,
        files: &[&SourceFile],
        front: &Front,
        graph: &ClassGraph,
        check: impl FnOnce(&FxHashSet<SourceId>, &mut CheckCache, &mut TypeInterner) -> R,
    ) -> R {
        self.check(files, front, graph, &FxHashSet::default(), check)
    }

    /// The canonical path of `src` and the hash of its text, as the walk of
    /// the program parsed it. `None` for a file this graph did not parse.
    /// They name a file's record in the data folder's store.
    #[must_use]
    pub fn file_key(&self, src: &SourceFile) -> Option<(PathBuf, [u8; 32])> {
        let (text, _) = self.parses.hashes(src)?;
        Some((self.parses.key_of(src).into_owned(), *text.as_bytes()))
    }

    /// Whether the file `id` has a checked output, decoded or still encoded.
    #[must_use]
    pub fn has_output(&self, id: SourceId) -> bool {
        self.checks.get(id).is_some() || self.stored.contains_key(&id)
    }

    /// Keeps a record's output of the file `id`, with the reads `reads`
    /// recorded, as a record in the store kept them. `uses` is what its check
    /// looked up, and `rest` the output's other fields and its expression
    /// facts, still encoded, naming the files `named`. The next
    /// [`check`](Self::check) compares the reads as it compares any other
    /// output's, and decodes `rest` into the graph's interner only where none
    /// moved. Where one moved, it tries each of `others`, the other records
    /// the store lists for the file, each a whole payload with the ids of the
    /// files it names, and keeps the first whose reads all hold. A file whose
    /// reads moved in every record is checked again, and no output is decoded.
    pub fn seed(
        &mut self,
        id: SourceId,
        reads: Vec<[u8; 32]>,
        uses: nvs_hir::Uses,
        rest: [Vec<u8>; 2],
        named: Vec<SourceId>,
        others: Vec<(Vec<u8>, Vec<SourceId>)>,
    ) {
        let [output, facts] = rest;
        let reads = Reads::from_hashes(reads);
        let stamp = reads.digest();
        self.checks.remove(id);
        self.stamps.remove(&id);
        self.pending.remove(&id);
        self.stored.insert(
            id,
            Stored {
                uses,
                output,
                facts,
                named,
                stamp,
                others,
            },
        );
        self.reads.insert(id, reads);
    }

    /// How many outputs a record gave were decoded since the graph was made.
    /// A record whose reads moved is not decoded, so after an edit this is
    /// the files the check kept from the store. `--count`'s `records=`
    /// prints it.
    #[must_use]
    pub const fn decoded(&self) -> usize {
        self.decoded
    }

    /// How many files' expression facts were decoded since the graph was made, from a record
    /// or from facts a request kept encoded. `--count`'s `facts=` prints it.
    #[must_use]
    pub const fn facts_decoded(&self) -> usize {
        self.facts_decoded
    }

    /// Whether any file of `files` has facts that are still encoded, in a kept output or left
    /// by the settle after its check.
    #[must_use]
    pub fn facts_pending(&self, files: &[&SourceFile]) -> bool {
        files.iter().any(|src| {
            self.pending.contains_key(&src.id()) || self.freed_facts.contains_key(&src.id())
        })
    }

    /// Decodes the encoded facts of every file of `files` into its kept output, and returns
    /// a copy of each in the files' order, for a caller that lowers the whole program after
    /// a request that wanted only some files' facts. A file the settle after that request freed
    /// has no kept output, so its facts are only returned. The caller drops every other handle on
    /// [`shared_interner`](Self::shared_interner) first, or the interner is copied once.
    /// `None` where one does not decode: its output is dropped, and the next request checks
    /// that file.
    pub fn take_pending_facts(&mut self, files: &[&SourceFile]) -> Option<Vec<ExprTypeTable>> {
        let mut tables = Vec::new();
        for src in files {
            let id = src.id();
            if let Some(Pending { facts, named }) = self.freed_facts.remove(&id) {
                let interner = Arc::make_mut(&mut self.interner);
                tables.push(ExprTypeTable::decode_facts(&facts, interner, &named)?);
                self.facts_decoded += 1;
                continue;
            }
            if !self.pending.contains_key(&id) {
                continue;
            }
            let interner = Arc::make_mut(&mut self.interner);
            match fold_pending(&mut self.pending, &mut self.checks, interner, id, true) {
                Some(table) => {
                    self.facts_decoded += 1;
                    tables.extend(table);
                }
                None => {
                    self.checks.remove(id);
                    self.stamps.remove(&id);
                    return None;
                }
            }
        }
        Some(tables)
    }

    /// The files whose output the last request checked again and kept, in
    /// the program's order.
    #[must_use]
    pub fn rechecked(&self) -> &[SourceId] {
        &self.fresh
    }

    /// The output of the file `id` with the hash of each read it recorded,
    /// and the interner its types are in, while the output is the one those
    /// reads describe. A caller writes it to the store's record.
    #[must_use]
    pub fn recorded(&self, id: SourceId) -> Option<(&[[u8; 32]], &FileOutput, &TypeInterner)> {
        let reads = self.reads.get(&id)?;
        let output = self.checks.get(id)?;
        // An output without its facts would write a record with an empty third part. One a
        // record decoded has its record in the store still current, and one the check kept
        // its record of gives it through [`kept_record`](Self::kept_record) until the caller
        // takes it.
        (self.stamps.get(&id) == Some(&reads.digest())
            && !self.pending.contains_key(&id)
            && !self.checks.kept_without_facts(id))
        .then(|| (reads.hashes(), output, &*self.interner))
    }

    /// Makes each check encode every file it walks into its record as the walk ends, and keep
    /// the output without the expression facts the program's table takes
    /// ([`CheckCache::set_keep_records`]). A one-shot run that writes each record after its
    /// check turns it on. A graph that serves more requests leaves it off, because the next
    /// request that reads such an output decodes its facts again.
    pub fn keep_records(&mut self, keep: bool) {
        self.keep_records = keep;
    }

    /// Makes each check keep no copy of an output it walks and writes no record of
    /// ([`CheckCache::set_drop_walked`]). A one-shot run with no store turns it on: nothing
    /// reads its outputs after the check, so the program's table takes each one whole, with
    /// no copy. A later check in the same process walks such a file again.
    pub fn drop_walked(&mut self, drop: bool) {
        self.checks.set_drop_walked(drop);
    }

    /// On a worker, once a part's records are built: deletes the output the part's check kept
    /// of each file in `ids` without its facts ([`CheckCache::set_drop_walked`]). Such an output
    /// keeps only counts, stamps and reads, the part's records already took what they read, and
    /// a later check of the file walks it again whether or not the output is kept. Without
    /// this a worker kept one per file of every part it ran, until its next plan. A part's
    /// records take each file's stub as they read it ([`take_walked_stub`](Self::take_walked_stub)),
    /// so this frees the stubs of the files the part did not record.
    ///
    /// **Cost:** none. It frees one boxed output and its reads per file of the part.
    pub(crate) fn forget_walked_stubs(&mut self, ids: impl Iterator<Item = SourceId>) {
        for id in ids {
            drop(self.take_walked_stub(id));
        }
    }

    /// Takes the output a part's check kept of the file `id` without its facts
    /// ([`forget_walked_stubs`](Self::forget_walked_stubs)), so the caller frees it once it has
    /// read what the file looked up. `None` where the output has its facts, or there is none.
    pub(crate) fn take_walked_stub(
        &mut self,
        id: SourceId,
    ) -> Option<nvs_types::partial::FileOutput> {
        if !self.checks.kept_without_facts(id) {
            return None;
        }
        self.stamps.remove(&id);
        self.checks.remove(id)
    }

    /// Frees every record the last check kept ([`kept_record`](Self::kept_record)) with the
    /// output it belongs to, once the caller has prepared the records. Such an output has no
    /// expression facts, so the next request checks that file again or seeds it from the store.
    pub fn forget_kept_records(&mut self) {
        for id in self.checks.forget_kept_records() {
            self.stamps.remove(&id);
        }
    }

    /// The record the last check encoded for the file `id` as its walk ended, with the hash of
    /// each read it recorded and this process's id of each file the record names, in order.
    /// `None` where the check kept no record of it ([`keep_records`](Self::keep_records)), or
    /// the output is not the one those reads describe.
    #[must_use]
    pub fn kept_record(&self, id: SourceId) -> Option<KeptRecord<'_>> {
        let reads = self.reads.get(&id)?;
        let (parts, named) = self.checks.kept_record(id)?;
        (self.stamps.get(&id) == Some(&reads.digest())).then(|| (reads.hashes(), parts, named))
    }

    /// Takes the record the last check encoded for the file `id`, as
    /// [`kept_record`](Self::kept_record) gives it, so the caller frees it once it is written.
    /// The output is freed with the others at
    /// [`forget_kept_records`](Self::forget_kept_records).
    pub fn take_kept_record(&mut self, id: SourceId) -> Option<TakenRecord<'_>> {
        let reads = self.reads.get(&id)?;
        if self.stamps.get(&id) != Some(&reads.digest()) {
            return None;
        }
        let (parts, named) = self.checks.take_kept_record(id)?;
        Some((reads.hashes(), parts, named))
    }

    /// How many files' bodies were checked since the graph was made.
    #[must_use]
    pub const fn walked(&self) -> usize {
        self.checks.walked()
    }

    /// A map that loads every file at the id its last parse had, which a
    /// kept parse and a kept output are valid for.
    pub fn map(&mut self) -> SourceMap {
        self.parses.map()
    }

    /// [`map`](Self::map) that takes each unmarked file's kept text, with no
    /// `metadata` call and no read. The caller has [`mark`](Self::mark)ed
    /// every file that may have changed since its last request.
    pub fn map_marked(&mut self) -> SourceMap {
        self.parses.map_marked()
    }

    /// [`map`](Self::map) that takes each file's kept text where its hash is
    /// the one `confirmed` names, and reads and keeps every other file.
    pub fn map_confirmed(&mut self, confirmed: Arc<Confirmed>) -> SourceMap {
        self.parses.map_confirmed(confirmed)
    }

    /// Keeps the ids `map` gave the files it loaded, for the next
    /// [`map`](Self::map).
    pub fn keep_pins(&mut self, map: &mut SourceMap) {
        self.parses.keep_pins(map);
    }

    /// The parse cache, for the walk of the program's graph.
    pub fn parses(&mut self) -> &mut dyn nvs_hir::Parses {
        &mut self.parses
    }

    /// Takes the kept walk of the entry at the canonical path `entry`. The caller
    /// keeps a new one when its walk is clean ([`keep_resolution`](Self::keep_resolution)).
    pub fn take_resolution(&mut self, entry: &Path) -> Option<KeptResolution> {
        self.resolutions.remove(entry)
    }

    /// Keeps `kept` as the walk of the entry at the canonical path `entry`.
    pub fn keep_resolution(&mut self, entry: PathBuf, kept: KeptResolution) {
        self.resolutions.insert(entry, kept);
    }

    /// The class layouts of the program of the entry at the canonical path `entry`, over
    /// `files` and `graph`. Only the classes whose rosters or chain moved since this entry's
    /// last compile are laid out ([`nvs_types::KeptLayouts`]).
    pub fn class_layouts(
        &mut self,
        entry: &Path,
        files: &[nvs_types::ProgramFile<'_>],
        graph: &ClassGraph,
    ) -> Arc<nvs_types::ClassLayoutTable> {
        self.layouts
            .entry(entry.to_path_buf())
            .or_default()
            .build(files, graph)
    }

    /// The class graph's parts the last walk kept, which a splice tests a moved
    /// file against.
    #[must_use]
    pub const fn kept_links(&self) -> &nvs_hir::KeptLinks {
        &self.parses.links
    }

    /// The entry file's statements, parsed only when its text moved, with its
    /// parse and declaration diagnostics reported into `diags`. It reads the
    /// cached statements alone, so a lean cache does not parse the file again
    /// for a trivia and index this caller never reads.
    pub fn parse_entry(&mut self, src: &SourceFile, diags: &mut Diagnostics) -> Arc<Vec<Stmt>> {
        nvs_hir::Parses::parse(&mut self.parses, src, diags)
    }

    /// How many times the graph moved to a new interner for its size.
    #[must_use]
    pub const fn rebuilds(&self) -> usize {
        self.rebuilds
    }

    /// The interner's own size.
    #[must_use]
    pub fn interner_len(&self) -> usize {
        self.interner.own_len()
    }

    /// The interner's own size at its first settle, `0` before it and after a
    /// rebuild. A rebuild starts once its size reaches twice this.
    #[must_use]
    pub const fn settled_interner_len(&self) -> usize {
        self.settled_len
    }

    /// Frees the last check's lists, [`recomputed`](Self::recomputed) and
    /// [`rechecked`](Self::rechecked). Each is read right after its check,
    /// and which files they name depends on how a change on disk was split
    /// into turns. A settle frees them, and so does the server once it is at
    /// rest after a refresh that settled nothing, so the live heap at rest is
    /// the same whichever check ran last
    /// (`rule:programs/memory-comes-back-to-its-baseline`). It also frees each
    /// declared name only the parse cache's table still has
    /// (`nvs_hir::DeclaredNames::rest`).
    pub fn forget_last_check(&mut self) {
        self.recomputed = Vec::new();
        self.fresh = Vec::new();
        self.parses.names.rest();
    }

    /// Frees the parse, the checked output and the recorded reads of every
    /// file `keep` says has left the tree, and the last check's lists
    /// ([`forget_last_check`](Self::forget_last_check)). Facts of such a file that are still
    /// encoded stay for the lowering that follows the check, until the next check. The first settle after the
    /// interner was made takes its size as the settled one. A later settle
    /// takes it again only when the tables keep more signature parts and
    /// checked outputs than they did then. That happens when `nvs serve`
    /// compiles a second program into it, and while an editor's warm start
    /// collects and checks the files it opens: a warm start settles before it
    /// has checked almost anything, and a size taken then made the interner
    /// rebuild again and again while the tables filled in. Edits alone never move it: a settle that moved the size
    /// along on every compile would let the interner grow a little each time
    /// and never reach twice its size.
    ///
    /// A rebuild no caller checked into is moved to here, with tables that
    /// hold no output, so the next compile checks every file once. The editor
    /// checks into it first ([`crate::Documents::rebuild`]).
    pub fn settled(&mut self, keep: impl Fn(&Path) -> bool) {
        self.move_to_next();
        self.forget_last_check();
        self.freed_facts.clear();
        let mut freed = FxHashSet::default();
        for id in self.parses.retain(keep) {
            freed.insert(id);
            self.checks.forget(id);
            self.stored.remove(&id);
            if let Some(pending) = self.pending.remove(&id) {
                self.freed_facts.insert(id, pending);
            }
            if self.part_keys.contains_key(&id) {
                Arc::make_mut(&mut self.part_keys).remove(&id);
            }
            self.reads.remove(&id);
            self.stamps.remove(&id);
            self.warnings.uses.by_entry.remove(&id);
            self.warnings.copies.by_entry.remove(&id);
            self.warnings.parts.remove(&id);
        }
        // A freed id may be pinned to another path, so a kept walk that loaded one goes.
        self.resolutions
            .retain(|_, kept| kept.files.iter().all(|file| !freed.contains(&file.id)));
        if self.settled_len == 0 || self.known() > self.settled_files {
            self.take_size();
        }
    }

    /// How many files the graph keeps a parse of.
    #[must_use]
    pub fn files_kept(&self) -> usize {
        self.parses.len()
    }

    /// Takes the interner's size, and the count of checked files beside it,
    /// as the base a rebuild doubles from.
    fn take_size(&mut self) {
        self.settled_len = self.interner.own_len();
        self.settled_files = self.known();
    }

    /// How many signature parts and checked outputs the tables keep. Each
    /// grows only when a file is collected or checked for the first time, and
    /// an edit replaces its file's own.
    fn known(&self) -> usize {
        self.part_keys.len() + self.checks.len()
    }
}
