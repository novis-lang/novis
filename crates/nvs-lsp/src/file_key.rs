//! The reads a file's checked output recorded: its own text and the surface
//! rows of what its check used.
//!
//! [`crate::graph`] checks a file's bodies again when one of its recorded
//! reads moved (`rule:ide/one-change-graph-answers-every-caller`).
//! [`Surfaces`] is what one analysis's graph declares, cut into the rows
//! `crate::surface` writes. [`Surfaces::record`] hashes each read of one file
//! apart, and [`Surfaces::moved`] gives the first read whose hash is not the
//! one recorded. The reads are, in this order:
//!
//! - **What every file shares**: the extension set and the restrictions, as
//!   [`crate::records::front`] hashes them for every caller, and the whole text of each file the parse cache does not
//!   hold, which no walk leaves behind.
//! - **The file's own canonical path and text.** Its `use`, `require` and
//!   `autoload` lines are in its text.
//! - **Each name the check used**, with the rows that have it: each row's
//!   file, text and attributes, and the graph row of its file, whose
//!   `namespace` and `use` lines decide which class each name in the row
//!   is. A member brings its class's header row with
//!   it. A class brings its header and cases rows. `Owner::$` is the class's
//!   property list, which a derived codec reads, so it brings the properties
//!   row, and `Owner::*` is its list of members, which a class query's
//!   attribute filter reads, so it brings the symbol and kind of each member
//!   row. `Owner::<` is every class at or below `Owner`, which a direct call,
//!   an inlined `static::NAME`, a class query and every other answer about
//!   the classes a class cannot name read. It brings the header rows of
//!   `Owner`, of each class whose ancestors include it, and of each class
//!   above any of those. `Owner::<m` is which of those classes declare the
//!   method or constant `m`, and with a body or without, which a direct call
//!   of `m` and an inlined `static::m` read beside `Owner::<`. It brings the
//!   kind of each of their rows for `m`, without its text. `Owner::<$p` is
//!   the same for the property `$p`, which a write reads to know whether a
//!   class below declares `$p` again `covariant`, and brings each row whole,
//!   because the property's type decides that. So a method added
//!   to a class moves only the reads of its own name, and an edit of one
//!   subclass's signature moves only the reads that name that member. `::<`
//!   is every class the program declares, which a class query with no type
//!   reads, and brings each one's header rows. `Ns::\<` is every class
//!   declared in the namespace `Ns` or one below it, which the list of acts a
//!   `[[restrict]]` entry on that namespace holds reads, and brings each
//!   one's header rows. `::#` is the attributes on every method, which
//!   `Match::attribute<T>()` folds from each routed method, and brings the
//!   attribute hash of each method that has one and the graph row of its
//!   file. `Owner::#` is the attributes on `Owner` and on each of its own
//!   members, which the attribute table's list of the members that carry
//!   one reads, and brings the attribute hash of each of `Owner`'s rows and
//!   the graph row of its file. `Owner::@` is the front-end key of the file that declares
//!   `Owner` ([`Front::of`]), which folds its package and its features: the
//!   class query's `discoverable` filter and an `extend` block's own-type
//!   check read it. `Owner::~` is the canonical path and the whole text of
//!   the file that declares `Owner`, which a check reads where one of its
//!   diagnostics points into that file (`nvs_types::check`): no row holds a
//!   position, so a whitespace edit there moves no row and still moves the
//!   position.
//! - **Each name the check failed to find**, and whether the graph has it
//!   now. A member `R::m` is found when R or any class above it declares `m`,
//!   or an `extend` block whose target is one of them does. A block's members
//!   are rows under the block's own name (`crate::surface`), and a caller of
//!   one records the block's name, so a rename in the block moves its read.
//!   A member looked up on an unknown type, `::m`, hashes every class that
//!   declares `m`.
//! - **Every row of every class above a class the file declares.** The
//!   override, abstract, interface, finality and constructor checks of a
//!   subclass read its parents' members, private ones included.
//!
//! Which other files are in the graph is not in the key. A file's check reads
//! another file only through a name it looks up, or through `Owner::<`,
//! `::<` and `Ns::\<`, which name the classes below a class, every class and
//! the classes of a namespace. So a file
//! checked from two entries' graphs has one key where the two graphs give
//! every read one hash, and an output stored by one is current for the
//! other. A graph that adds a class below a class the check read through has
//! another hash for that read, and the file is checked again. The tables over
//! the whole graph, the routes, commands and links, are
//! folded again on every analysis from each file's own rows. The route and
//! command tables' passes run only when a file's rows moved, and a file's
//! links are resolved only when what they read moved (`nvs_types::partial`).
//!
//! **A read names a file by its canonical path, never by its id.** An id
//! belongs to one process, and a path names the same file in the next one.
//! So the reads one process recorded are compared in another, and the data
//! folder's store keeps them in each file's record
//! (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
//!
//! An output that recorded nothing, which only a check outside the server
//! makes, has one read of every row of the graph in place of the last three,
//! so any surface edit moves it.
//!
//! The reads are compared in that order, and the first one that moved decides.
//! So a file whose own text moved is reported for its text, and a reader is
//! reported for the first name whose rows moved.
//!
//! # What it costs
//!
//! [`Surfaces::new`] is one pass over every row of the graph per analysis,
//! one hash of each file's canonical path, a reference count on each file's
//! rows, and three sorted lists of each row's place: 8 bytes per row, and one
//! allocation per list growth. Each is sorted once and searched by halves. A
//! map of small lists would make one allocation per symbol and per member
//! name: on a graph of 2101 files, 2.25 MB per check against 0.93 MB. An index
//! plan builds one, and every part of the plan reads it on whichever worker it
//! runs, so the workers in flight hold one copy. Recording or
//! comparing a file's reads is one hash per read, and one walk of the class
//! graph per class the file declares and per member it failed to find. A
//! comparison stops at the first read that moved. [`Reads`] keeps 32 bytes
//! per read, in the order of the names its output's uses list. The names stay
//! in the uses, so they are not kept twice.
//!
//! [`Surfaces::new`] also walks up the class graph once from each declared
//! class, for the index of the classes below each class. **What it spends:**
//! per analysis, one entry per class with a class below it (a shared name, a
//! 32-byte hash, and once read, one shared name per class of its lineage), 8
//! bytes per pair of a class and a class below it, and one more 32-byte hash
//! for `::<`. A lineage and its hash are made at their first read and kept
//! for the analysis, so `Owner::<` costs one walk over the classes at or
//! below `Owner` per analysis, however many files read it, and `Owner::<m`
//! one lookup of `m` per class of the lineage. A class with no class below
//! it walks its own ancestors at each read.
//!
//! The graph keeps the last [`Surfaces`] with the class graph it was built
//! over, and the next analysis whose files, keys, rows and class graph are the
//! same takes it and updates only the text hash of each file that moved
//! ([`Surfaces::refit`]). A lineage made against the old class graph holds,
//! since the two graphs are equal. So a body edit builds nothing here.

use std::ops::ControlFlow;
use std::sync::{Arc, OnceLock};

use crate::records::Front;

use nvs_diagnostics::{SourceFile, SourceId};
use nvs_hir::{ClassGraph, QName, Uses};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::parse_cache::ParseCache;
use crate::surface::{Kind, Row, Rows};

/// The hash of each read one file's check made, in the order
/// [`Surfaces::record`] gives them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reads(Box<[[u8; 32]]>);

impl Reads {
    /// Reads with the hashes `hashes`, in [`Surfaces::record`]'s order, as a
    /// record in the store kept them.
    pub(crate) fn from_hashes(hashes: Vec<[u8; 32]>) -> Self {
        Self(hashes.into_boxed_slice())
    }

    /// The hash of each read, in [`Surfaces::record`]'s order.
    pub(crate) fn hashes(&self) -> &[[u8; 32]] {
        &self.0
    }

    /// One hash of every read, which names the inputs an output was checked
    /// with: two outputs with one digest read the same inputs.
    pub(crate) fn digest(&self) -> blake3::Hash {
        let mut hasher = blake3::Hasher::new();
        for hash in &self.0 {
            hasher.update(hash);
        }
        hasher.finalize()
    }
}

/// One read a file's check made, as the change graph names the first one that
/// moved ([`crate::graph::Recomputed`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    /// The extension set, the restrictions and the files the parse cache does
    /// not hold, which every file reads.
    Shared,
    /// The file's own text.
    Text,
    /// Every row of the graph, read by an output that recorded no uses.
    Every,
    /// The rows of a name the check used, such as `App\User::greet`.
    Used(String),
    /// Whether the graph has a name the check failed to find.
    Missed(String),
    /// The rows of every class above a class the file declares, by that class.
    Above(String),
}

/// A [`Read`] that borrows its name, while the reads are compared.
#[derive(Clone, Copy)]
enum Borrowed<'r> {
    Shared,
    Text,
    Every,
    Used(&'r str),
    Missed(&'r str),
    Above(&'r str),
}

impl Borrowed<'_> {
    fn owned(self) -> Read {
        match self {
            Self::Shared => Read::Shared,
            Self::Text => Read::Text,
            Self::Every => Read::Every,
            Self::Used(name) => Read::Used(name.to_owned()),
            Self::Missed(name) => Read::Missed(name.to_owned()),
            Self::Above(class) => Read::Above(class.to_owned()),
        }
    }
}

/// Whether a check that recorded `uses` read the whole text of a class's file, `Owner::~`.
/// That is the one read of another file's text, so a file without it reads only its own text
/// and rows ([`Surfaces::refit`]).
pub(crate) fn reads_other_texts(uses: &Uses) -> bool {
    let (on, used, _) = uses.parts();
    on && used.iter().any(|name| name.ends_with("::~"))
}

/// Where the symbols under `owner::` are in `sorted`, a list sorted by
/// `symbol`. They are one run, but the rows of `owner` itself may be apart
/// from it: `A1` sorts between `A` and `A::m`.
fn members_of<'v, T>(
    sorted: &[T],
    symbol: impl Fn(&T) -> &'v str,
    owner: &str,
) -> std::ops::Range<usize> {
    // A symbol sorts before `owner::` when it starts with `owner` and the
    // rest sorts before `::`, or when it does not and sorts before `owner`.
    let start = sorted.partition_point(|item| {
        let symbol = symbol(item);
        symbol
            .strip_prefix(owner)
            .map_or(symbol < owner, |rest| rest < "::")
    });
    let len = sorted[start..].partition_point(|item| {
        symbol(item)
            .strip_prefix(owner)
            .is_some_and(|rest| rest.starts_with("::"))
    });
    start..start + len
}

/// One row of one file of a [`Surfaces`]: the file's place in its list and
/// the row's place in that file's rows.
#[derive(Clone, Copy, Debug)]
struct At {
    file: u32,
    row: u32,
}

/// A class some declared class is below, and the hash of the classes at or
/// below it ([`Surfaces::below_digest`]).
#[derive(Debug)]
struct Below {
    class: QName,
    /// The classes of [`Surfaces::with_lineage`], sorted.
    lineage: OnceLock<Box<[Arc<str>]>>,
    /// The hash of their headers.
    digest: OnceLock<[u8; 32]>,
}

/// What one analysis's graph declares, row by row, for the keys of its files.
/// It owns what it reads, so a plan builds it once and every part of the plan
/// reads the same one ([`Surfaces::fits`]).
#[derive(Debug)]
pub(crate) struct Surfaces {
    /// The part of every key that every file of the graph shares.
    shared: blake3::Hash,
    /// Every row of every file, for an output that recorded no uses.
    whole: blake3::Hash,
    /// The hash of each file's text.
    texts: Arc<FxHashMap<SourceId, [u8; 32]>>,
    /// The hash of each file's canonical path, which names the file in every
    /// read in place of its id.
    names: FxHashMap<SourceId, [u8; 32]>,
    /// Each file the parse cache holds, with its rows, in graph order.
    files: Vec<(SourceId, Arc<Rows>)>,
    /// The hash of each file's graph row, in the order of `files`: its
    /// `namespace`, `use`, `autoload` and `require` text. A row's names are
    /// resolved through it, so a read of any row reads it too ([`Self::rows`]).
    /// **What it spends:** 32 bytes per file.
    graph_rows: Vec<[u8; 32]>,
    /// The classes, interfaces, enums and aliases each file declares at file
    /// scope, by the file, sorted by the file's id and then in row order.
    declares: Vec<At>,
    /// Every row, sorted by its symbol, and the rows of one symbol in graph
    /// order. A class's rows are its symbol's, then those of each symbol
    /// under `Class::`.
    by_symbol: Vec<At>,
    /// A row of each member name and class that declares it, sorted by the
    /// member's name and then the class, each pair once.
    owners: Vec<At>,
    /// Each class that a declared class extends or implements at any depth,
    /// sorted by name, with the hash of what is at or below it, made at its
    /// first read ([`Self::below_digest`]).
    below: Vec<Below>,
    /// Each pair of a class in `below` and a class below it: the class's
    /// place in `below` and the place of the lower class's header in
    /// `declares`, sorted.
    pairs: Vec<(u32, u32)>,
    /// The hash of every declared class's shape, made at its first read
    /// ([`Self::every_digest`]).
    every: OnceLock<[u8; 32]>,
    /// The hash of the attributes on every method, made at its first read
    /// ([`Self::method_attributes_digest`]).
    attributed: OnceLock<[u8; 32]>,
    /// What it was built from: the front-end keys, every file's id in order,
    /// and the address of the class graph. A read of `Owner::@` hashes the
    /// key of the file that declares `Owner` ([`Self::file_front`]).
    front: Front,
    ids: Box<[SourceId]>,
    graph: usize,
}

impl Surfaces {
    /// The rows of `files`, in graph order, as `parses` holds them. `front`
    /// is every file's front-end key: the hash of the inputs every file shares
    /// that are not a file, the extension set and the restrictions, as every
    /// record's key holds them ([`Front::shared`]), and for a file in a
    /// package or with fewer than every feature, that hash folded with its own.
    pub(crate) fn new<'a>(
        parses: &ParseCache,
        files: impl Iterator<Item = &'a SourceFile>,
        front: &Front,
        graph: &ClassGraph,
    ) -> Self {
        let mut shared = blake3::Hasher::new();
        let mut whole = blake3::Hasher::new();
        shared.update(front.shared());
        let mut texts = FxHashMap::default();
        let mut surfaces = Self {
            shared: blake3::Hash::from_bytes([0; 32]),
            whole: blake3::Hash::from_bytes([0; 32]),
            texts: Arc::default(),
            names: FxHashMap::default(),
            files: Vec::new(),
            graph_rows: Vec::new(),
            declares: Vec::new(),
            by_symbol: Vec::new(),
            owners: Vec::new(),
            below: Vec::new(),
            pairs: Vec::new(),
            every: OnceLock::new(),
            attributed: OnceLock::new(),
            front: front.clone(),
            ids: Box::default(),
            graph: std::ptr::from_ref(graph).addr(),
        };
        let mut ids = Vec::new();
        for src in files {
            let id = src.id();
            ids.push(id);
            let name = *blake3::hash(parses.key_of(src).as_os_str().as_encoded_bytes()).as_bytes();
            surfaces.names.insert(id, name);
            let Some((text, rows)) = parses.shared_rows(src) else {
                let text = src.text_hash();
                shared.update(&name);
                shared.update(&text);
                // Its classes have no rows, so no read of `Owner::@` finds its key.
                shared.update(&front.of(id));
                texts.insert(id, text);
                continue;
            };
            texts.insert(id, *text.as_bytes());
            whole.update(&name);
            whole.update(rows.digest().as_bytes());
            let file = u32::try_from(surfaces.files.len()).unwrap_or(u32::MAX);
            let mut graph_row = blake3::Hasher::new();
            for (row, item) in rows.as_slice().iter().enumerate() {
                if item.kind == Kind::Graph {
                    graph_row.update(item.text.as_bytes());
                    graph_row.update(&[0]);
                    continue;
                }
                let at = At {
                    file,
                    row: u32::try_from(row).unwrap_or(u32::MAX),
                };
                surfaces.by_symbol.push(at);
                match item.symbol.split_once("::") {
                    Some(_) => surfaces.owners.push(at),
                    None if item.kind == Kind::Header => surfaces.declares.push(at),
                    None => {}
                }
            }
            surfaces.files.push((id, Arc::clone(rows)));
            surfaces.graph_rows.push(*graph_row.finalize().as_bytes());
        }
        surfaces.ids = ids.into_boxed_slice();
        surfaces.texts = Arc::new(texts);
        // Stable, so the rows of one symbol and the declarations of one file
        // keep graph order.
        let mut by_symbol = std::mem::take(&mut surfaces.by_symbol);
        by_symbol.sort_by(|a, b| surfaces.symbol(*a).cmp(surfaces.symbol(*b)));
        let mut declares = std::mem::take(&mut surfaces.declares);
        declares.sort_by_key(|at| surfaces.files[at.file as usize].0);
        let mut owners = std::mem::take(&mut surfaces.owners);
        owners.sort_unstable_by(|a, b| surfaces.owner_pair(*a).cmp(&surfaces.owner_pair(*b)));
        owners.dedup_by(|a, b| surfaces.owner_pair(*a) == surfaces.owner_pair(*b));
        surfaces.by_symbol = by_symbol;
        surfaces.declares = declares;
        surfaces.owners = owners;
        surfaces.index_below(graph);
        surfaces.shared = shared.finalize();
        whole.update(surfaces.shared.as_bytes());
        surfaces.whole = whole.finalize();
        surfaces
    }

    /// Whether this is what [`new`](Self::new) would build for `files`,
    /// `front` and `graph`. A part of a plan's graph reads the plan's rows.
    /// The caller keeps the graph alive while it keeps this, so an address
    /// names one graph.
    pub(crate) fn fits(&self, files: &[&SourceFile], front: &Front, graph: &ClassGraph) -> bool {
        self.front == *front
            && self.graph == std::ptr::from_ref(graph).addr()
            && self.ids.len() == files.len()
            && self.ids.iter().zip(files).all(|(id, src)| *id == src.id())
    }

    /// Makes this what [`new`](Self::new) would build for `files`, `front` and
    /// `graph`, where that changes only the text hash of some files, and gives
    /// the files whose texts it took. It changes nothing and gives `None`
    /// otherwise. The caller has compared `graph` with the graph this was built
    /// over, and found them equal.
    ///
    /// It holds when the files are the same, in the same order, with the same
    /// front-end keys, and each file the parse cache holds has rows with the
    /// digest this has for it. Every index and every hash built from the rows
    /// is then the same, and so is each hash a read made from them and from
    /// the graph. A file the parse cache does not hold is in the shared hash
    /// by its text, so a move of its text gives `None`.
    ///
    /// So after a refit, only two reads give another hash: a taken file's own
    /// text, and a read of `Owner::~` where a taken file declares `Owner`
    /// ([`reads_other_texts`]).
    ///
    /// Cost: one parse cache lookup and one compare per file. A body edit
    /// takes one text and one row list.
    pub(crate) fn refit(
        &mut self,
        parses: &ParseCache,
        files: &[&SourceFile],
        front: &Front,
        graph: &ClassGraph,
    ) -> Option<Vec<SourceId>> {
        if self.front != *front
            || self.ids.len() != files.len()
            || !self.ids.iter().zip(files).all(|(id, src)| *id == src.id())
        {
            return None;
        }
        let mut taken: Vec<(usize, SourceId, [u8; 32], Arc<Rows>)> = Vec::new();
        let mut at = 0;
        for src in files {
            let id = src.id();
            let kept = *self.texts.get(&id)?;
            let kept_rows = self.files.get(at).filter(|(file, _)| *file == id);
            match (parses.shared_rows(src), kept_rows) {
                (Some((text, rows)), Some((_, kept_rows))) => {
                    if rows.digest() != kept_rows.digest() {
                        return None;
                    }
                    if *text.as_bytes() != kept {
                        taken.push((at, id, *text.as_bytes(), Arc::clone(rows)));
                    }
                    at += 1;
                }
                (None, None) if src.text_hash() == kept => {}
                _ => return None,
            }
        }
        if at != self.files.len() {
            return None;
        }
        let mut ids = Vec::with_capacity(taken.len());
        if !taken.is_empty() {
            let texts = Arc::make_mut(&mut self.texts);
            for (place, id, text, rows) in taken {
                texts.insert(id, text);
                // The rows are equal. The new list is the one the parse cache keeps, so the
                // old one is freed.
                self.files[place].1 = rows;
                ids.push(id);
            }
        }
        self.graph = std::ptr::from_ref(graph).addr();
        Some(ids)
    }

    /// Fills `below` and `pairs` from `declares`: one walk up `graph` from
    /// each declared class.
    fn index_below(&mut self, graph: &ClassGraph) {
        let mut named: Vec<(QName, u32)> = Vec::new();
        let mut above = Vec::new();
        for (place, &at) in self.declares.iter().enumerate() {
            above.clear();
            ancestors(graph, self.symbol(at), &mut above);
            let place = u32::try_from(place).unwrap_or(u32::MAX);
            named.extend(above.drain(..).map(|class| (class, place)));
        }
        named.sort_unstable_by(|a, b| a.0.as_str().cmp(b.0.as_str()).then(a.1.cmp(&b.1)));
        named.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
        let mut below: Vec<Below> = Vec::new();
        let mut pairs = Vec::with_capacity(named.len());
        for (class, place) in named {
            if below.last().is_none_or(|last| last.class != class) {
                below.push(Below {
                    class,
                    lineage: OnceLock::new(),
                    digest: OnceLock::new(),
                });
            }
            let entry = u32::try_from(below.len() - 1).unwrap_or(u32::MAX);
            pairs.push((entry, place));
        }
        self.below = below;
        self.pairs = pairs;
    }

    /// The hash of the classes at or below `owner`: what a read of
    /// `Owner::<` reads. It covers each class of [`Self::with_lineage`], by
    /// its name and its header rows. The hash of a class with a class below
    /// it is kept for the rest of the analysis.
    fn below_digest(&self, graph: &ClassGraph, owner: &str) -> [u8; 32] {
        let hash = || {
            let mut hasher = blake3::Hasher::new();
            self.with_lineage(graph, owner, |name| self.header(&mut hasher, name));
            *hasher.finalize().as_bytes()
        };
        match self.below_entry(owner) {
            Some(entry) => *self.below[entry].digest.get_or_init(hash),
            None => hash(),
        }
    }

    /// The hash of which classes at or below `owner`, or above one of them,
    /// declare the method or constant `member`: what a read of
    /// `Owner::<member` reads. It covers each class of
    /// [`Self::with_lineage`], by the symbol and kind of each of its rows
    /// for `member`. A row's text is left out, so an edit of one
    /// signature moves only the reads that name it. A property, `$name`, is
    /// read for its type, which a `covariant` declaration below narrows, so
    /// each of its rows is hashed whole ([`Self::rows`]).
    fn below_member_digest(&self, graph: &ClassGraph, owner: &str, member: &str) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        let property = member.starts_with('$');
        self.with_lineage(graph, owner, |name| {
            hasher.update(name.as_bytes());
            hasher.update(&[0]);
            let mut count: u32 = 0;
            nvs_hir::qname::with_joined([name, "::", member].into_iter(), |symbol| {
                if property {
                    self.rows(&mut hasher, self.of(symbol).iter().copied());
                    return;
                }
                for &at in self.of(symbol) {
                    let row = self.row(at);
                    if matches!(
                        row.kind,
                        Kind::Method | Kind::AbstractMethod | Kind::Constant
                    ) {
                        hasher.update(&[row.kind as u8]);
                        count += 1;
                    }
                }
            });
            hasher.update(&count.to_le_bytes());
        });
        *hasher.finalize().as_bytes()
    }

    /// `owner`'s place in `below`, or `None` for a class with no class below it.
    fn below_entry(&self, owner: &str) -> Option<usize> {
        self.below
            .binary_search_by(|entry| entry.class.as_str().cmp(owner))
            .ok()
    }

    /// Calls `f` with `owner`, every class whose ancestors include it, and
    /// every class above any of those, each once and sorted by name. The list
    /// of a class with a class below it is made once per analysis, and a call
    /// allocates nothing after that.
    fn with_lineage(&self, graph: &ClassGraph, owner: &str, mut each: impl FnMut(&str)) {
        let Some(entry) = self.below_entry(owner) else {
            // `above` is sorted and may or may not hold `owner`: merge it in.
            with_ancestors(graph, owner, |above| {
                let mut owner_left = true;
                for name in above.iter().map(QName::as_str) {
                    if owner_left && owner <= name {
                        owner_left = false;
                        if owner < name {
                            each(owner);
                        }
                    }
                    each(name);
                }
                if owner_left {
                    each(owner);
                }
            });
            return;
        };
        let kept = self.below[entry].lineage.get_or_init(|| {
            let index = u32::try_from(entry).unwrap_or(u32::MAX);
            let start = self.pairs.partition_point(|pair| pair.0 < index);
            let len = self.pairs[start..].partition_point(|pair| pair.0 == index);
            let lower = self.pairs[start..start + len]
                .iter()
                .map(|&(_, place)| self.symbol(self.declares[place as usize]));
            let mut names: Vec<Arc<str>> = Vec::new();
            let mut walk = Vec::new();
            for class in std::iter::once(owner).chain(lower) {
                names.push(Arc::from(class));
                walk.clear();
                ancestors(graph, class, &mut walk);
                names.extend(walk.iter().map(QName::shared));
            }
            names.sort_unstable();
            names.dedup();
            names.into_boxed_slice()
        });
        for name in kept.iter() {
            each(name);
        }
    }

    /// The hash of every declared class's header: what a read of `::<`
    /// reads. It is made once per analysis.
    fn every_digest(&self) -> [u8; 32] {
        *self.every.get_or_init(|| {
            let mut names: Vec<&str> = self.declares.iter().map(|at| self.symbol(*at)).collect();
            names.sort_unstable();
            names.dedup();
            let mut hasher = blake3::Hasher::new();
            for name in names {
                self.header(&mut hasher, name);
            }
            *hasher.finalize().as_bytes()
        })
    }

    /// The hash of the attributes on every method of the graph: what a read
    /// of `::#` reads. It covers each file with a method that has an
    /// attribute, by its canonical path, its graph row, whose `use` lines
    /// name the attributes, and the symbol and attribute hash of each such
    /// method, in the order of the files' paths. It is made once per
    /// analysis.
    fn method_attributes_digest(&self) -> [u8; 32] {
        *self.attributed.get_or_init(|| {
            let none = nvs_config::cache::content_hash(&[]);
            let mut files: Vec<([u8; 32], [u8; 32])> = Vec::new();
            for (id, rows) in &self.files {
                let mut hasher = blake3::Hasher::new();
                let mut count: u32 = 0;
                for row in rows.as_slice() {
                    match row.kind {
                        Kind::Graph => {
                            hasher.update(row.text.as_bytes());
                        }
                        Kind::Method | Kind::AbstractMethod if row.attributes != none => {
                            hasher.update(row.symbol.as_bytes());
                            hasher.update(&[0]);
                            hasher.update(row.attributes.as_bytes());
                            count += 1;
                        }
                        _ => {}
                    }
                }
                if count > 0 {
                    hasher.update(&count.to_le_bytes());
                    let name = self.names.get(id).copied().unwrap_or_default();
                    files.push((name, *hasher.finalize().as_bytes()));
                }
            }
            files.sort_unstable();
            let mut hasher = blake3::Hasher::new();
            for (name, digest) in files {
                hasher.update(&name);
                hasher.update(&digest);
            }
            *hasher.finalize().as_bytes()
        })
    }

    /// Hashes every class declared in the namespace `namespace` or in one
    /// below it, by its name and its header rows: what a read of
    /// `Namespace::\<` reads. Their rows are one run of `by_symbol`, which
    /// is sorted by symbol, so it is found by halves.
    fn namespace(&self, hasher: &mut blake3::Hasher, namespace: &str) {
        let prefix = format!("{namespace}\\");
        let start = self
            .by_symbol
            .partition_point(|at| self.symbol(*at) < prefix.as_str());
        let len =
            self.by_symbol[start..].partition_point(|at| self.symbol(*at).starts_with(&prefix));
        let mut count: u32 = 0;
        for &at in &self.by_symbol[start..start + len] {
            let row = self.row(at);
            if row.kind == Kind::Header && !row.symbol.contains("::") {
                hasher.update(row.symbol.as_bytes());
                hasher.update(&[0]);
                self.rows(hasher, std::iter::once(at));
                count += 1;
            }
        }
        hasher.update(&count.to_le_bytes());
    }

    /// Hashes the front-end key of each file that declares `owner`, which
    /// folds the file's package and its features ([`Front::of`]): what a read
    /// of `Owner::@` reads. A class no file declares hashes nothing.
    fn file_front(&self, hasher: &mut blake3::Hasher, owner: &str) {
        for &at in self.of(owner) {
            if self.row(at).kind == Kind::Header {
                let id = self.files[at.file as usize].0;
                hasher.update(&self.front.of(id));
            }
        }
    }

    /// Hashes the canonical path and the whole text of each file that
    /// declares `owner`: what a read of `Owner::~` reads. A class no file the
    /// parse cache holds declares hashes nothing, and a file it does not hold
    /// is in the shared read by its text.
    fn file_text(&self, hasher: &mut blake3::Hasher, owner: &str) {
        for &at in self.of(owner) {
            if self.row(at).kind == Kind::Header {
                let id = self.files[at.file as usize].0;
                hasher.update(self.names.get(&id).unwrap_or(&[0; 32]));
                hasher.update(self.texts.get(&id).unwrap_or(&[0; 32]));
            }
        }
    }

    /// Hashes the class `class` by its name and its header rows.
    fn header(&self, hasher: &mut blake3::Hasher, class: &str) {
        hasher.update(class.as_bytes());
        hasher.update(&[0]);
        self.rows(
            hasher,
            self.of(class)
                .iter()
                .copied()
                .filter(|at| self.row(*at).kind == Kind::Header),
        );
    }

    /// Hashes the list of the class `owner`'s own members, as a read of
    /// `Owner::*` reads it: the symbol and kind of each member row, without
    /// its text.
    fn member_list(&self, hasher: &mut blake3::Hasher, owner: &str) {
        let members = members_of(&self.by_symbol, |at| self.symbol(*at), owner);
        let mut count: u32 = 0;
        for &at in &self.by_symbol[members] {
            let row = self.row(at);
            hasher.update(row.symbol.as_bytes());
            hasher.update(&[0, row.kind as u8]);
            count += 1;
        }
        hasher.update(&count.to_le_bytes());
    }

    /// Hashes the attributes written on the class `owner` and on each of its
    /// own members, as a read of `Owner::#` reads them: the file, symbol,
    /// kind and attribute hash of each of its rows, and the graph row of the
    /// file, whose `use` lines name the attributes. The rows' text is not in
    /// it, so an edit of a body or a type leaves the read where it was.
    fn attributes_of(&self, hasher: &mut blake3::Hasher, owner: &str) {
        let mut count: u32 = 0;
        for at in self.owned_by(owner) {
            let file = self.files[at.file as usize].0;
            let row = self.row(at);
            hasher.update(self.names.get(&file).unwrap_or(&[0; 32]));
            hasher.update(&self.graph_rows[at.file as usize]);
            hasher.update(row.symbol.as_bytes());
            hasher.update(&[0, row.kind as u8]);
            hasher.update(row.attributes.as_bytes());
            count += 1;
        }
        hasher.update(&count.to_le_bytes());
    }

    /// The row at `at`.
    fn row(&self, at: At) -> &Row {
        &self.files[at.file as usize].1.as_slice()[at.row as usize]
    }

    /// The symbol of the row at `at`.
    fn symbol(&self, at: At) -> &str {
        self.row(at).symbol.as_str()
    }

    /// The member's name and its class, of a row under `Class::`.
    fn owner_pair(&self, at: At) -> (&str, &str) {
        let (owner, member) = self.symbol(at).split_once("::").unwrap_or_default();
        (member, owner)
    }

    /// The hash of every row of every file and of what every file shares,
    /// which moves when any declaration of the program moved.
    pub(crate) const fn whole(&self) -> &blake3::Hash {
        &self.whole
    }

    /// The hash of each file's text, kept once every read is recorded.
    pub(crate) fn texts(&self) -> Arc<FxHashMap<SourceId, [u8; 32]>> {
        Arc::clone(&self.texts)
    }

    /// The hash of each read of the file `id`, whose last check recorded
    /// `uses`, in `graph`.
    pub(crate) fn record(&self, graph: &ClassGraph, id: SourceId, uses: &Uses) -> Reads {
        // `each_read` gives the shared read, the text, and then either the
        // whole program or every use, miss and declared class, so the list
        // takes exactly its room and the box below copies nothing.
        let (on, used, missed) = uses.parts();
        let count = 2 + if on {
            used.len() + missed.len() + self.declared_by(id).len()
        } else {
            1
        };
        let mut hashes = Vec::with_capacity(count);
        self.each_read(graph, id, uses, |_, hash| {
            hashes.push(hash);
            ControlFlow::Continue(())
        });
        Reads(hashes.into_boxed_slice())
    }

    /// The first read of the file `id` whose hash is not the one in
    /// `recorded`, or `None` when every read is as it was. `uses` is what the
    /// check that recorded them used.
    pub(crate) fn moved(
        &self,
        graph: &ClassGraph,
        id: SourceId,
        uses: &Uses,
        recorded: &Reads,
    ) -> Option<Read> {
        let mut at = 0;
        let mut moved = None;
        self.each_read(graph, id, uses, |read, hash| {
            let same = recorded.0.get(at) == Some(&hash);
            at += 1;
            if same {
                ControlFlow::Continue(())
            } else {
                moved = Some(read.owned());
                ControlFlow::Break(())
            }
        });
        // A file that declares fewer classes than it did has fewer reads. Its
        // text moved too, so this is reached only where the text is the same
        // and the class graph is not.
        moved.or_else(|| (at != recorded.0.len()).then_some(Read::Text))
    }

    /// Calls `each` with every read of the file `id`, in the module's order,
    /// until it breaks.
    fn each_read(
        &self,
        graph: &ClassGraph,
        id: SourceId,
        uses: &Uses,
        mut each: impl FnMut(Borrowed<'_>, [u8; 32]) -> ControlFlow<()>,
    ) {
        macro_rules! read {
            ($read:expr, |$hasher:ident| $body:expr) => {{
                let mut $hasher = blake3::Hasher::new();
                $body;
                if each($read, *$hasher.finalize().as_bytes()).is_break() {
                    return;
                }
            }};
        }
        read!(Borrowed::Shared, |hasher| hasher
            .update(self.shared.as_bytes()));
        read!(Borrowed::Text, |hasher| {
            hasher.update(self.names.get(&id).unwrap_or(&[0; 32]));
            hasher.update(self.texts.get(&id).unwrap_or(&[0; 32]))
        });
        if !uses.is_on() {
            read!(Borrowed::Every, |hasher| hasher
                .update(self.whole.as_bytes()));
            return;
        }
        // The thread's one list sorts the used names and then the missed ones.
        let (_, used, missed) = uses.parts();
        let mut sorted = Sorted::take();
        for &name in sorted.fill(used) {
            read!(Borrowed::Used(name), |hasher| self.used(
                graph,
                &mut hasher,
                name
            ));
        }
        for &name in sorted.fill(missed) {
            read!(Borrowed::Missed(name), |hasher| self.missed(
                graph,
                &mut hasher,
                name
            ));
        }
        for &at in self.declared_by(id) {
            let class = self.symbol(at);
            read!(Borrowed::Above(class), |hasher| {
                with_ancestors(graph, class, |ancestors| {
                    for ancestor in ancestors {
                        hasher.update(ancestor.as_str().as_bytes());
                        hasher.update(&[0]);
                        self.rows(&mut hasher, self.owned_by(ancestor.as_str()));
                    }
                });
            });
        }
    }

    /// What the file `id` declares at file scope, in row order.
    fn declared_by(&self, id: SourceId) -> &[At] {
        let file = |at: &At| self.files[at.file as usize].0;
        let start = self.declares.partition_point(|at| file(at) < id);
        let len = self.declares[start..].partition_point(|at| file(at) == id);
        &self.declares[start..start + len]
    }

    /// The rows whose symbol is `symbol`, in graph order.
    fn of(&self, symbol: &str) -> &[At] {
        let start = self
            .by_symbol
            .partition_point(|at| self.symbol(*at) < symbol);
        let len = self.by_symbol[start..].partition_point(|at| self.symbol(*at) == symbol);
        &self.by_symbol[start..start + len]
    }

    /// The rows of the class `owner` and of its members: its own symbol's
    /// rows, then those of each symbol under `owner::`, by symbol.
    fn owned_by<'s>(&'s self, owner: &'s str) -> impl Iterator<Item = At> + 's {
        let members = members_of(&self.by_symbol, |at| self.symbol(*at), owner);
        self.of(owner)
            .iter()
            .copied()
            .chain(self.by_symbol[members].iter().copied())
    }

    /// The classes that declare a member named `member`, sorted.
    fn owners_of<'s>(&'s self, member: &'s str) -> impl Iterator<Item = &'s str> + 's {
        let start = self
            .owners
            .partition_point(|at| self.owner_pair(*at).0 < member);
        let len = self.owners[start..].partition_point(|at| self.owner_pair(*at).0 == member);
        self.owners[start..start + len]
            .iter()
            .map(|at| self.owner_pair(*at).1)
    }

    /// Hashes the rows a use of `name` read.
    fn used(&self, graph: &ClassGraph, hasher: &mut blake3::Hasher, name: &str) {
        let of = |symbol: &str| self.of(symbol).iter().copied();
        let kind = |at: &At| self.row(*at).kind;
        match name.split_once("::") {
            Some(("", "<")) => {
                hasher.update(&self.every_digest());
            }
            Some(("", "#")) => {
                hasher.update(&self.method_attributes_digest());
            }
            Some((owner, "#")) => self.attributes_of(hasher, owner),
            Some((owner, "<")) => {
                hasher.update(&self.below_digest(graph, owner));
            }
            Some((owner, "*")) => self.member_list(hasher, owner),
            Some((namespace, "\\<")) => self.namespace(hasher, namespace),
            Some((owner, "@")) => self.file_front(hasher, owner),
            Some((owner, "~")) => self.file_text(hasher, owner),
            Some((owner, read)) if read.starts_with('<') => {
                hasher.update(&self.below_member_digest(graph, owner, &read[1..]));
            }
            Some((owner, "$")) => {
                self.rows(hasher, of(owner).filter(|at| kind(at) == Kind::Properties))
            }
            Some((owner, _)) => {
                self.rows(hasher, of(name));
                self.rows(hasher, of(owner).filter(|at| kind(at) == Kind::Header));
            }
            None => self.rows(
                hasher,
                of(name).filter(|at| matches!(kind(at), Kind::Header | Kind::Cases)),
            ),
        }
    }

    /// Hashes whether `graph` has the name a lookup failed to find.
    fn missed(&self, graph: &ClassGraph, hasher: &mut blake3::Hasher, name: &str) {
        match name.split_once("::") {
            Some(("", member)) => {
                for owner in self.owners_of(member) {
                    hasher.update(owner.as_bytes());
                    hasher.update(&[0]);
                }
            }
            Some((receiver, member)) => {
                let declares = |class: &str| {
                    self.owners
                        .binary_search_by(|at| self.owner_pair(*at).cmp(&(member, class)))
                        .is_ok()
                };
                // An `extend` block adds its members to its target, so a
                // member it adds to the receiver or a class above it is found.
                let found = declares(receiver)
                    || with_ancestors(graph, receiver, |ancestors| {
                        let reaches = |target: &QName| {
                            target.as_str() == receiver || ancestors.contains(target)
                        };
                        ancestors.iter().any(|class| declares(class.as_str()))
                            || graph
                                .blocks()
                                .any(|(block, target)| reaches(target) && declares(block.as_str()))
                    });
                hasher.update(&[u8::from(found)]);
            }
            None => {
                hasher.update(&[u8::from(!self.of(name).is_empty())]);
            }
        }
    }

    /// Hashes each of `rows`: its file's canonical path and graph row, and its
    /// symbol, kind, text and attributes, and then how many there were. The
    /// graph row is in because a row's text names classes as written, and the
    /// file's `namespace` and `use` lines decide which class each name is: a
    /// changed `use` line changes what `extends Base` means, and no row of
    /// the class says so.
    fn rows(&self, hasher: &mut blake3::Hasher, rows: impl Iterator<Item = At>) {
        let mut count: u32 = 0;
        for at in rows {
            let file = self.files[at.file as usize].0;
            let row = self.row(at);
            hasher.update(self.names.get(&file).unwrap_or(&[0; 32]));
            hasher.update(&self.graph_rows[at.file as usize]);
            hasher.update(row.symbol.as_bytes());
            hasher.update(&[0, row.kind as u8]);
            hasher.update(row.text.as_bytes());
            hasher.update(row.attributes.as_bytes());
            count += 1;
        }
        hasher.update(&count.to_le_bytes());
    }
}

/// The most ancestors of room a thread keeps for its next [`with_ancestors`].
const ANCESTORS_KEPT: usize = 256;

thread_local! {
    /// The list [`with_ancestors`] fills, kept emptied between calls, so a
    /// call after the first allocates nothing. **What it spends:** per thread
    /// that hashes reads, up to [`ANCESTORS_KEPT`] names of room (2 KiB), for
    /// as long as the thread lives.
    static ANCESTORS: std::cell::Cell<Vec<QName>> = const { std::cell::Cell::new(Vec::new()) };
}

/// The most names of room a thread keeps for its next [`Sorted`] list.
const SORTED_KEPT: usize = 1024;

thread_local! {
    /// The list a [`Sorted`] fills, kept emptied between reads, so a file's
    /// read hashes allocate no list once the thread's list has room. **What it
    /// spends:** per thread that hashes reads, up to [`SORTED_KEPT`] names of
    /// room (16 KiB), for as long as the thread lives.
    static SORTED: std::cell::Cell<Vec<&'static str>> = const { std::cell::Cell::new(Vec::new()) };
}

/// Frees the thread's ancestor and sorted name lists.
pub(crate) fn free_spares() {
    ANCESTORS.take();
    SORTED.take();
}

/// A file's used or missed names in sorted order, in the thread's own list.
/// The list is given back emptied when this is dropped, on every way out of
/// a read, so a later file's reads reuse its room.
struct Sorted<'a>(Vec<&'a str>);

impl<'a> Sorted<'a> {
    /// The thread's list, or a new one inside another `Sorted`.
    fn take() -> Self {
        Self(SORTED.take())
    }

    /// Fills the list with `names` alone, sorted.
    fn fill(&mut self, names: &'a FxHashSet<Arc<str>>) -> &[&'a str] {
        self.0.clear();
        self.0.extend(names.iter().map(AsRef::as_ref));
        self.0.sort_unstable();
        &self.0
    }
}

impl Drop for Sorted<'_> {
    fn drop(&mut self) {
        let mut list = std::mem::take(&mut self.0);
        list.clear();
        if list.capacity() > SORTED_KEPT {
            return;
        }
        // The list is empty, so it borrows nothing. Collecting it into a list
        // of `'static` names reuses its room in place, with no allocation:
        // the two element types have one size.
        let kept: Vec<&'static str> = list.into_iter().map(|_| "").collect();
        SORTED.set(kept);
    }
}

/// Calls `f` with every class and interface above `class` in `graph`, each
/// once, sorted by name. The list is the thread's own and is emptied after,
/// so a call allocates nothing once the thread's list has room. A call
/// inside `f` takes a fresh list.
fn with_ancestors<R>(graph: &ClassGraph, class: &str, f: impl FnOnce(&[QName]) -> R) -> R {
    let mut out = ANCESTORS.take();
    ancestors(graph, class, &mut out);
    let result = f(&out);
    out.clear();
    if out.capacity() <= ANCESTORS_KEPT {
        ANCESTORS.set(out);
    }
    result
}

/// Fills the empty `out` with every class and interface above `class` in
/// `graph`, each once, sorted by name. Each is a shared name, so a class
/// with no parent adds none. The list is also the walk's queue and its
/// visited set: a hierarchy has few ancestors, so a scan finds a repeat.
fn ancestors(graph: &ClassGraph, class: &str, out: &mut Vec<QName>) {
    let mut next = 0;
    let add_parents = |out: &mut Vec<QName>, name: &str| {
        let Some(links) = graph.get_text(name) else {
            return;
        };
        for parent in links.extends.iter().chain(&links.implements) {
            if !out.contains(parent) {
                out.push(parent.clone());
            }
        }
    };
    add_parents(out, class);
    while let Some(name) = out.get(next).cloned() {
        next += 1;
        add_parents(out, name.as_str());
    }
    out.sort_unstable_by(|a, b| a.as_str().cmp(b.as_str()));
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rustc_hash::FxHashSet;

    use super::{Sorted, members_of};

    #[test]
    fn a_sorted_list_reuses_its_threads_room() {
        let names: FxHashSet<Arc<str>> = ["b", "c", "a"].into_iter().map(Arc::from).collect();
        let first = {
            let mut sorted = Sorted::take();
            assert_eq!(sorted.fill(&names), ["a", "b", "c"]);
            sorted.0.as_ptr().addr()
        };
        let mut again = Sorted::take();
        assert_eq!(again.0.as_ptr().addr(), first);
        assert!(again.0.is_empty());
        assert_eq!(again.fill(&names), ["a", "b", "c"]);
    }

    #[test]
    fn a_class_members_are_found_past_a_class_whose_name_extends_it() {
        let sorted = [
            "A", "A1", "A1::m", "A::m", "A::n", "A\\B", "A\\B::m", "Ab", "B::m",
        ];
        let of = |owner| {
            let at = members_of(&sorted, |symbol| symbol, owner);
            sorted[at].to_vec()
        };
        assert_eq!(of("A"), ["A::m", "A::n"]);
        assert_eq!(of("A1"), ["A1::m"]);
        assert_eq!(of("A\\B"), ["A\\B::m"]);
        assert!(of("Ab").is_empty());
        assert!(of("C").is_empty());
    }
}
