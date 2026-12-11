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
//! - **What every file shares**: the extension set and the restrictions the
//!   caller hashed, and the whole text of each file the parse cache does not
//!   hold, which no walk leaves behind.
//! - **The file's own canonical path and text.** Its `use`, `require` and
//!   `autoload` lines are in its text.
//! - **Each name the check used**, with the rows that have it: each row's
//!   file, text and attributes. A member brings its class's header row with
//!   it. A class brings its header and cases rows. `Owner::$` is the class's
//!   property list, which a derived codec reads, so it brings the properties
//!   row.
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
//! another file only through a name it looks up, so a file checked from two
//! entries' graphs has one key, and an output stored by one is current for the
//! other. The tables over the whole graph, the routes, commands and links, are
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
//! one hash of each file's canonical path, and three maps of borrowed rows
//! that are freed with it. Recording or
//! comparing a file's reads is one hash per read, and one walk of the class
//! graph per class the file declares and per member it failed to find. A
//! comparison stops at the first read that moved. [`Reads`] keeps 32 bytes
//! per read, in the order of the names its output's uses list. The names stay
//! in the uses, so they are not kept twice.

use std::ops::ControlFlow;

use nvs_diagnostics::{SourceFile, SourceId};
use nvs_hir::{ClassGraph, QName, Uses};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::parse_cache::ParseCache;
use crate::surface::{Kind, Row};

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

/// One row and the file that declares it.
type Declared<'a> = (SourceId, &'a Row);

/// What one analysis's graph declares, row by row, for the keys of its files.
pub(crate) struct Surfaces<'a> {
    /// The part of every key that every file of the graph shares.
    shared: blake3::Hash,
    /// Every row of every file, for an output that recorded no uses.
    whole: blake3::Hash,
    /// The hash of each file's text.
    texts: FxHashMap<SourceId, [u8; 32]>,
    /// The hash of each file's canonical path, which names the file in every
    /// read in place of its id.
    names: FxHashMap<SourceId, [u8; 32]>,
    /// The classes, interfaces, enums and aliases each file declares at file
    /// scope.
    declares: FxHashMap<SourceId, Vec<&'a str>>,
    /// Every row, by its symbol.
    by_symbol: FxHashMap<&'a str, Vec<Declared<'a>>>,
    /// Every row of a class and its members, by the class.
    by_owner: FxHashMap<&'a str, Vec<Declared<'a>>>,
    /// The classes that declare a member, by the member's name, sorted.
    owners: FxHashMap<&'a str, Vec<&'a str>>,
    graph: &'a ClassGraph,
}

impl<'a> Surfaces<'a> {
    /// The rows of `files`, in graph order, as `parses` holds them. `base` is
    /// the hash of the inputs every file shares that are not a file: the
    /// extension set and the restrictions.
    pub(crate) fn new(
        parses: &'a ParseCache,
        files: impl Iterator<Item = &'a SourceFile>,
        base: &blake3::Hash,
        graph: &'a ClassGraph,
    ) -> Self {
        let mut shared = blake3::Hasher::new();
        let mut whole = blake3::Hasher::new();
        shared.update(base.as_bytes());
        let mut surfaces = Surfaces {
            shared: blake3::Hash::from_bytes([0; 32]),
            whole: blake3::Hash::from_bytes([0; 32]),
            texts: FxHashMap::default(),
            names: FxHashMap::default(),
            declares: FxHashMap::default(),
            by_symbol: FxHashMap::default(),
            by_owner: FxHashMap::default(),
            owners: FxHashMap::default(),
            graph,
        };
        for src in files {
            let id = src.id();
            let name = *blake3::hash(parses.key_of(src).as_os_str().as_encoded_bytes()).as_bytes();
            surfaces.names.insert(id, name);
            let Some((text, rows)) = parses.hashes(src) else {
                let text = *blake3::hash(src.text().as_bytes()).as_bytes();
                shared.update(&name);
                shared.update(&text);
                surfaces.texts.insert(id, text);
                continue;
            };
            surfaces.texts.insert(id, *text.as_bytes());
            whole.update(&name);
            whole.update(rows.digest().as_bytes());
            let declares = surfaces.declares.entry(id).or_default();
            for row in rows.iter().filter(|row| row.kind != Kind::Graph) {
                let symbol = row.symbol.as_str();
                surfaces
                    .by_symbol
                    .entry(symbol)
                    .or_default()
                    .push((id, row));
                match symbol.split_once("::") {
                    Some((owner, member)) => {
                        surfaces.by_owner.entry(owner).or_default().push((id, row));
                        surfaces.owners.entry(member).or_default().push(owner);
                    }
                    None => {
                        surfaces.by_owner.entry(symbol).or_default().push((id, row));
                        if row.kind == Kind::Header {
                            declares.push(symbol);
                        }
                    }
                }
            }
        }
        for owners in surfaces.owners.values_mut() {
            owners.sort_unstable();
            owners.dedup();
        }
        surfaces.shared = shared.finalize();
        whole.update(surfaces.shared.as_bytes());
        surfaces.whole = whole.finalize();
        surfaces
    }

    /// The hash of every row of every file and of what every file shares,
    /// which moves when any declaration of the program moved.
    pub(crate) const fn whole(&self) -> &blake3::Hash {
        &self.whole
    }

    /// The hash of each file's text, kept once every read is recorded.
    pub(crate) fn into_texts(self) -> FxHashMap<SourceId, [u8; 32]> {
        self.texts
    }

    /// The hash of each read of the file `id`, whose last check recorded
    /// `uses`.
    pub(crate) fn record(&self, id: SourceId, uses: &Uses) -> Reads {
        let mut hashes = Vec::new();
        self.each_read(id, uses, |_, hash| {
            hashes.push(hash);
            ControlFlow::Continue(())
        });
        Reads(hashes.into_boxed_slice())
    }

    /// The first read of the file `id` whose hash is not the one in
    /// `recorded`, or `None` when every read is as it was. `uses` is what the
    /// check that recorded them used.
    pub(crate) fn moved(&self, id: SourceId, uses: &Uses, recorded: &Reads) -> Option<Read> {
        let mut at = 0;
        let mut moved = None;
        self.each_read(id, uses, |read, hash| {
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
        for name in uses.used_sorted() {
            read!(Borrowed::Used(name), |hasher| self.used(&mut hasher, name));
        }
        for name in uses.missed_sorted() {
            read!(Borrowed::Missed(name), |hasher| self
                .missed(&mut hasher, name));
        }
        for class in self.declares.get(&id).into_iter().flatten() {
            read!(Borrowed::Above(class), |hasher| {
                for ancestor in self.ancestors(class) {
                    hasher.update(ancestor.as_bytes());
                    hasher.update(&[0]);
                    self.rows(
                        &mut hasher,
                        self.by_owner
                            .get(ancestor.as_str())
                            .into_iter()
                            .flatten()
                            .copied(),
                    );
                }
            });
        }
    }

    /// Hashes the rows a use of `name` read.
    fn used(&self, hasher: &mut blake3::Hasher, name: &str) {
        let of = |symbol: &str| self.by_symbol.get(symbol).into_iter().flatten().copied();
        match name.split_once("::") {
            Some((owner, "$")) => self.rows(
                hasher,
                of(owner).filter(|(_, row)| row.kind == Kind::Properties),
            ),
            Some((owner, _)) => {
                self.rows(hasher, of(name));
                self.rows(
                    hasher,
                    of(owner).filter(|(_, row)| row.kind == Kind::Header),
                );
            }
            None => self.rows(
                hasher,
                of(name).filter(|(_, row)| matches!(row.kind, Kind::Header | Kind::Cases)),
            ),
        }
    }

    /// Hashes whether the graph has the name a lookup failed to find.
    fn missed(&self, hasher: &mut blake3::Hasher, name: &str) {
        match name.split_once("::") {
            Some(("", member)) => {
                for owner in self.owners.get(member).into_iter().flatten() {
                    hasher.update(owner.as_bytes());
                    hasher.update(&[0]);
                }
            }
            Some((receiver, member)) => {
                let declares = |class: &str| {
                    self.owners
                        .get(member)
                        .is_some_and(|owners| owners.binary_search(&class).is_ok())
                };
                let ancestors = self.ancestors(receiver);
                let reaches = |target: &QName| {
                    let target = target.to_string();
                    target == receiver || ancestors.contains(&target)
                };
                // An `extend` block adds its members to its target, so a
                // member it adds to the receiver or a class above it is found.
                let found = declares(receiver)
                    || ancestors.iter().any(|class| declares(class))
                    || self
                        .graph
                        .blocks()
                        .any(|(block, target)| reaches(target) && declares(&block.to_string()));
                hasher.update(&[u8::from(found)]);
            }
            None => {
                hasher.update(&[u8::from(self.by_symbol.contains_key(name))]);
            }
        }
    }

    /// Hashes each of `rows`: its file's canonical path, symbol, kind, text
    /// and attributes, and then how many there were.
    fn rows<'r>(&self, hasher: &mut blake3::Hasher, rows: impl Iterator<Item = Declared<'r>>) {
        let mut count: u32 = 0;
        for (file, row) in rows {
            hasher.update(self.names.get(&file).unwrap_or(&[0; 32]));
            hasher.update(row.symbol.as_bytes());
            hasher.update(&[0, row.kind as u8]);
            hasher.update(row.text.as_bytes());
            hasher.update(row.attributes.as_bytes());
            count += 1;
        }
        hasher.update(&count.to_le_bytes());
    }

    /// Every class and interface above `class`, each once, sorted. Each
    /// ancestor's name is copied once, into the list.
    fn ancestors(&self, class: &str) -> Vec<String> {
        let mut seen: FxHashSet<&QName> = FxHashSet::default();
        let mut out = Vec::new();
        let mut queue = vec![class];
        while let Some(name) = queue.pop() {
            let Some(links) = self.graph.get_text(name) else {
                continue;
            };
            for parent in links.extends.iter().chain(&links.implements) {
                if seen.insert(parent) {
                    out.push(parent.as_str().to_owned());
                    queue.push(parent.as_str());
                }
            }
        }
        out.sort_unstable();
        out
    }
}
