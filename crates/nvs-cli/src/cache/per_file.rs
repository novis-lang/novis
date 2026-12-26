//! The per-file store: machine code kept one file per source file under a small program list, and
//! placed again function by function (`rule:packaging/an-artifact-is-one-immutable-content-addressed-file`).
//!
//! Seven payloads share the store's header, its verify and its eviction, and each opens with a
//! magic of its own so no one of them decodes as another. A source file's record of what its
//! last check proved, the list of those records under its key (`NVSK`), and its lowered part
//! with its copy and form warnings, are [`record`]'s,
//! and a program's manifest of every read is [`manifest`]'s. The other four are these:
//!
//! ```text
//! entry  "NVSE" | pieces: u32 | piece* | literals: u32 | literal*
//! list   "NVSL" | entries: u32 | entry key: [u8; 32]*
//! hint   "NVSH" | list key: [u8; 32]
//! code records "NVSC" | count: u32 | (name: str | ir: [u8; 32] | key: [u8; 32] | reads: u32 | read*)*
//! read   = 0 class: str | field: str | 0 or 1 slot: u64   (a property's slot)
//!        | 1 class: str | declared: u8                    (a descriptor)
//!        | 2 key: str | defined: u8                       (a wire contract)
//!        | 3 base: str | classes: u32 | class: str*       (the conforming classes)
//!        | 4 class: str | name: str | 0 or 1 slot: u32    (a static property's slot)
//!        | 5 name: str | declared: u8                     (a function)
//! piece   = name: str | key: [u8; 32] | align: u64 | bytes | relocs
//! literal = digest: [u8; 32] | align: u64 | bytes | relocs
//! relocs  = count: u32 | (offset: u32 | kind: u8 | addend: i64 | target)*
//! target  = 0 name: str (a function) | 1 digest: [u8; 32] (a literal) | 2 name: str (a symbol)
//! str, bytes = len: u32 | the bytes
//! ```
//!
//! Every integer is little-endian, for the header's reason: the target triple is in `env_hash`.
//!
//! **A source file's entry** holds the [`nvs_codegen::pieces::Piece`] of every function whose
//! first statement is in that file, in program order, and every literal those pieces reach. Its
//! key is [`entry_key`]: the keys it holds and the environment, so two programs that share a file
//! whose functions compile alike share the entry. **The program list** is each entry's key in
//! program order, under [`super::unit_key`] as the whole-program artifact was. **The hint** names
//! the last list written for one program, under [`hint_key`]. It is the one file the store
//! replaces, and it exists so a process with nothing in memory reuses functions after an edit. A
//! stale or missing hint costs reuse and never correctness: every piece reused is found under its
//! own key in an entry that passed the checksum.
//!
//! **The code records** are each function's [`nvs_codegen::pieces::Record`], beside the list
//! under [`records_key`], so a process with nothing in memory emits only the functions whose
//! lowered IR or read declarations moved, as a compile with code kept does. A function lowered
//! from a stored part has no instructions, so without its record the compile fails and the
//! program is lowered whole. A stale record costs nothing: its IR digest, its key and each read
//! are checked again before it is used. **Cost on disk:** 64 bytes and the reads per function,
//! once per program list.
//!
//! **A warm hit emits nothing.** The list under the unit key names every entry, and their pieces
//! are placed as stored. A miss reads the hint's list and its entries, gives their keys to
//! [`nvs_codegen::compile_pieces`] as the functions it need not compile, places every function,
//! and only then prepares each entry whose key is new, the list and the hint as a [`Pending`]. A
//! placement that fails prepares nothing, so the writer never publishes code its own loader
//! refuses. A server makes the writes once the new unit serves, so a swap waits on no disk write;
//! `nvs run` makes them before it runs the unit. A compile with code kept knows the store's entries
//! ([`Kept`]) and asks the disk about none of them.
//!
//! **The placer** maps one private region, copies every function and each literal into it once,
//! writes every relocation, and makes the region executable. A call to a runtime symbol goes
//! through a stub beside the code, so its distance never matters. An unresolved name or a field
//! too narrow for its value is a miss, never a truncated address.
//!
//! **Cost of a hit:** one read per source file and one for the list, the decode, and one copy of
//! the program's code into the mapping. **Cost on disk after an edit:** the entry of the file
//! that changed, a new list and the hint.
//!
//! **Under `[opcache] incremental`, code is placed per source file and shared between
//! versions** ([`place_files`]). Each source file's functions and the literals they reach go into
//! a mapping of their own. The code reaches every function, class descriptor and base number
//! through the version's call table, which compiled code loads from the request's context
//! ([`nvs_codegen::compile_pieces_placed`]). So an unchanged file's bytes are the same in every
//! version, and a reload places only the files whose code moved. A mapping is counted by the
//! versions that use it and freed when the last one ends.
//!
//! **What it spends**, in development alone: per process, one table per program version with one
//! word per slot, and one mapping per source file, rounded up to a page. On Windows a mapping
//! reserves 64 KiB of address space, so 1,400 files reserve about 90 MB of it, of which only the
//! pages written are committed. On the request path, two loads and an add per call, descriptor
//! and base number, and every call between the program's functions is indirect. The store keys
//! this code apart from production's ([`super::unit_for_kept`]), and production keeps one
//! mapping and direct calls.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use memmap2::{Mmap, MmapOptions};
use nvs_codegen::pieces::{LiteralPiece, Piece, PieceReloc, RelocKind, Target};
use nvs_config::cache::{Digest, EnvHash, artifact_key, content_hash};
use rustc_hash::{FxHashMap, FxHashSet};

use super::{
    Cache, Code, HOST_ARCH, LANDING_LEN, Loaded, Provenance, Unloadable, stub_body, this_process,
    write_branch26, write_le,
};

/// The magic a source file's entry opens with.
const ENTRY_MAGIC: [u8; 4] = *b"NVSE";
/// The magic a program list opens with.
const LIST_MAGIC: [u8; 4] = *b"NVSL";
/// The magic a hint opens with.
const HINT_MAGIC: [u8; 4] = *b"NVSH";
/// The magic a program's code records open with.
const CODE_RECORDS_MAGIC: [u8; 4] = *b"NVSC";
/// The magic a source file's record opens with (`nvs_lsp::records`).
const RECORD_MAGIC: [u8; 4] = nvs_lsp::records::MAGIC;
/// The magic of the list a source file's record key holds (`nvs_lsp::records::put`).
const RECORD_LIST_MAGIC: [u8; 4] = nvs_lsp::records::LIST_MAGIC;

pub(crate) mod manifest;
pub(crate) mod record;

/// What one call of [`super::unit_for_kept`] did: functions emitted, compiled and reused, bytes
/// placed, and source-file entries written to the store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Work {
    /// Functions whose Cranelift IR this call built, to compile it or to key it. A warm hit
    /// emits none.
    pub(crate) emitted: usize,
    /// Functions Cranelift compiled in this call.
    pub(crate) compiled: usize,
    /// Functions placed without a compile, from the store or from the last version. Code placed
    /// per source file counts only the files placed anew: a kept file's mapping is shared whole,
    /// and none of its functions is placed.
    pub(crate) reused: usize,
    /// Class descriptors this call built: one per class the program declares, once per compile.
    pub(crate) descriptors: usize,
    /// Bytes of code, literals and stubs this call mapped. `0` for a whole-program compile,
    /// whose pages the JIT maps and does not count.
    pub(crate) placed: usize,
    /// Source files whose code this call mapped: every file with a function for one mapping, and
    /// the files placed anew for code placed per source file. `0` for a whole-program compile,
    /// as [`Self::placed`] is.
    pub(crate) placed_files: usize,
    /// Bytes of code, literals and stubs the unit this call built runs: [`Self::placed`] and
    /// [`Self::shared`]. `0` for a whole-program compile.
    pub(crate) code: usize,
    /// Bytes of [`Self::code`] the unit shares with the last version of the program, which this
    /// call did not place. Only code placed per source file is shared.
    pub(crate) shared: usize,
    /// Source-file entries this call publishes: one per file whose functions' keys moved. An
    /// entry the store already has is not written again, and neither is the list or the hint
    /// counted here. A deferred write ([`Pending`]) publishes them after the swap.
    pub(crate) written: usize,
    /// Store entries this call asked the disk about, to learn whether each exists. A compile
    /// with code kept from the last one knows its entries and asks about none.
    pub(crate) probed: usize,
}

/// The store writes of one compile, made after the unit it built serves: each new source-file
/// entry, the list under the unit's key and the hint. Built before the swap, so the swap waits
/// on no disk write and no `stat`.
///
/// **Memory:** the encoded payload of each new entry and the list, from the compile until the
/// write, which runs once the unit is swapped in. One edit's entries, never per request.
pub(crate) struct Pending {
    cache: Cache,
    entries: Vec<(Digest, Vec<u8>)>,
    key: Digest,
    list: Vec<u8>,
    /// The code records of the program's functions, or `None` where they do not encode.
    records: Option<Vec<u8>>,
    hint: Digest,
}

impl std::fmt::Debug for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pending")
            .field("entries", &self.entries.len())
            .finish_non_exhaustive()
    }
}

impl Pending {
    /// The store this compile's code is written to.
    pub(crate) fn cache(&self) -> &Cache {
        &self.cache
    }

    /// Publishes each entry, the list and the hint, and returns how many entries it published.
    /// A write that fails is a cache that stays cold, and nothing else: it stops here, and the
    /// list is not written over a missing entry. It does not roll for eviction: its caller ends
    /// the compile's writes and rolls once ([`Cache::roll`]).
    pub(crate) fn write(self) -> usize {
        let mut written = 0;
        for (entry, payload) in &self.entries {
            if self.cache.publish(*entry, payload).is_err() {
                return written;
            }
            written += 1;
        }
        if self.cache.publish(self.key, &self.list).is_err() {
            return written;
        }
        if let Some(records) = &self.records {
            drop(
                self.cache
                    .publish(records_key(self.key, self.cache.env()), records),
            );
        }
        drop(self.cache.replace(self.hint, &encode_hint(self.key)));
        written
    }
}

/// Each function's relocatable code for one program's unit in force, by its name: what a serving
/// process keeps between two compiles of the program under `[opcache] incremental`.
///
/// The next compile of the program reuses every piece whose key it emits again, before it reads
/// the disk at all, and replaces this with the pieces of the unit it built. A reused piece is
/// correct for the same reason a stored one is: its key covers everything its code reads. A
/// piece is shared (`Arc`) with the next compile's list when its name and key are the same, so a
/// body edit copies no reused piece. A key kept under another name is copied with this name.
///
/// **Memory:** one copy of the program's machine code, its relocations and one name per function,
/// per loaded program, and never per request or per edit. The pieces are found by the name each
/// piece already has ([`ByName`]), so keeping them copies no name. Freed when the program's next
/// compile replaces it, or when `incremental` is `false`.
///
/// **The pieces are a shared base and an overlay** ([`KeptPieces`]). A compile shares the last
/// base and adds to a copy of the last overlay only the pieces it did not find under their name:
/// the ones it built, copied under a new name, or found by key. So a body edit inserts its own
/// file's pieces, not one per function. A name is looked up in the overlay first. A base entry
/// the program no longer has is never found under a key it does not have, so it is harmless.
/// The base is built again from every piece once the overlay is a quarter of it, and 64 more.
/// **Memory:** the overlay, at most a quarter of the base and 64 entries, and the pieces of
/// functions removed since the base was built, which the base still holds. O(the program),
/// never O(edits).
///
/// **A stopped compile leaves this as it was.** Only a compile that ran to its end replaces it, so
/// the pieces a stopped compile built are freed with its half-built unit, and none of its code
/// stays mapped. The next compile reuses what the last finished one
/// kept, and the check results the stopped one finished, which the program's front-end session
/// keeps. A burst of stopped compiles therefore holds one copy, never one per stop.
///
/// **It knows the store's entries too:** the key of each entry the last compiles read or wrote,
/// as a base shared between versions and the entries added since ([`KnownEntries`]). The next
/// compile writes an entry it does not know and asks the disk about none. An entry whose write
/// failed is known all the same, which costs reuse at the next process start, never
/// correctness. **Memory:** 32 bytes per source file, and the added entries, at most a quarter
/// of the base and 64. A rebuilt base is the program's list alone, so an entry an older version
/// wrote is written again if an edit goes back to it. O(the program), never O(edits).
///
/// **And what decides each function's key:** its [`nvs_codegen::pieces::Record`], so the next
/// compile emits only the functions whose lowered IR or read declarations moved. **Memory:** 64
/// bytes and the emit's reads per function, per loaded program. The literals the code reaches,
/// which a function that is not emitted does not write again, are each placed file's
/// ([`FileCode::literals`]), so keeping them builds nothing.
///
/// **And what each file lowers to:** its stubs ([`nvs_ir::lower::Reusable`]) under the key its
/// lowering read, so the next compile lowers only the files whose key moved. A stub is its
/// function's record with no IR. **Memory:** one stub per function, and the classes each file's
/// lowering synthesized, per loaded program.
///
/// **And each class's layout** under the digest of the IR it was built from
/// ([`nvs_codegen::pieces::Layouts`]), so the next compile builds a layout only for a class that
/// moved, and its descriptor shares every other one. **Memory:** 32 bytes and a pointer per
/// class, per loaded program; the layout itself is the unit's.
///
/// **And the placement of the unit in force** ([`Placement`]): the slot of each name in the
/// call table, and each source file's code by its content, so the next compile shares every
/// file whose code did not move. **Memory:** one string and one word per slot, and one handle
/// per source file, per loaded program.
///
/// **And the unit's class table**, with each class's digest and the placed files its method
/// and hook rows reach, by class index, so the next compile shares each class descriptor that
/// did not change ([`nvs_codegen::Sharing`]). The table has each class's `Core\Reflect`
/// description too, so the next unit shares every description that did not change
/// ([`nvs_codegen::Descriptors::into_unit_sharing`]). **Memory:** 32 bytes and one list of file
/// addresses per class, per loaded program; the table and its descriptions are the unit's, and
/// only the replaced unit's unchanged descriptions outlive it, inside the unit that shares them.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    pieces: KeptPieces,
    entries: KnownEntries,
    records: nvs_codegen::pieces::Records,
    reusable: nvs_ir::lower::Reusable,
    layouts: nvs_codegen::pieces::Layouts,
    placement: Placement,
    classes: Option<Arc<nvs_runtime::ClassTable>>,
    class_digests: Vec<[u8; 32]>,
    class_files: Vec<Arc<[usize]>>,
    symbols: nvs_codegen::KeptSymbols,
}

/// What a compile under [`nvs_codegen::Sharing`] gives [`Kept::of`] about its classes: each
/// class's digest, and each class's placed files ([`Kept::class_files`]).
#[derive(Default)]
struct KeptClasses {
    digests: Vec<[u8; 32]>,
    files: Vec<Arc<[usize]>>,
    symbols: nvs_codegen::KeptSymbols,
}

impl KeptClasses {
    /// The classes of a unit with `count` classes, placed as `placement` says. A class in
    /// `shared` has its files from `prior`, and each class in `rows` has the files of the
    /// functions it names.
    fn of(
        program: &nvs_ir::Program,
        digests: Vec<[u8; 32]>,
        count: usize,
        shared: &[usize],
        rows: nvs_codegen::ClassRows,
        placement: Option<&Placement>,
        prior: Option<&Kept>,
    ) -> Self {
        let Some(placement) = placement.filter(|_| digests.len() == count) else {
            return Self::default();
        };
        let none: Arc<[usize]> = Arc::from(Vec::new());
        let mut files = vec![none; count];
        for at in shared {
            if let Some(kept) = prior.and_then(|prior| prior.class_files.get(*at)) {
                files[*at] = Arc::clone(kept);
            }
        }
        for (at, functions) in rows {
            let mut reached: Vec<usize> = functions
                .iter()
                .filter_map(|index| placement.by_source.get(&file_of(program, *index)).copied())
                .collect();
            reached.sort_unstable();
            reached.dedup();
            if let Some(slot) = files.get_mut(at) {
                *slot = Arc::from(reached);
            }
        }
        Self {
            digests,
            files,
            symbols: nvs_codegen::KeptSymbols::default(),
        }
    }
}

impl Kept {
    /// The pieces `pieces` gives, by name, in the store's entries `entries`, with each function's
    /// record, each class's layout, the unit's placement, which has the literals the pieces
    /// reach, and `unit`'s class table.
    fn of(
        pieces: KeptPieces,
        entries: KnownEntries,
        records: nvs_codegen::pieces::Records,
        layouts: nvs_codegen::pieces::Layouts,
        placement: Placement,
        unit: &nvs_codegen::Unit,
        classes: KeptClasses,
    ) -> Self {
        let _kept = crate::steps::start(crate::steps::Step::Kept);
        Self {
            pieces,
            entries,
            records,
            reusable: nvs_ir::lower::Reusable::default(),
            layouts,
            placement,
            classes: Some(Arc::clone(unit.class_table())),
            class_digests: classes.digests,
            class_files: classes.files,
            symbols: classes.symbols,
        }
    }

    /// Whether every class the next unit shares with this one ([`nvs_codegen::Sharing`]) has
    /// its rows in files `placement` keeps: each file address it reached is a file of that
    /// placement. A file placed anew has an address no file of this placement has, since
    /// this placement keeps each of its own alive.
    fn shared_still_placed(&self, shared: &[usize], placement: &Placement) -> bool {
        if shared.is_empty() {
            return true;
        }
        let live: FxHashSet<usize> = placement.by_source.values().copied().collect();
        shared.iter().all(|at| {
            self.class_files
                .get(*at)
                .is_some_and(|files| files.iter().all(|file| live.contains(file)))
        })
    }

    /// Keeps what a later compile can take of `program`'s lowering in place of lowering a file
    /// again: each file's stubs under its key in `keys`, one per file in file order. A function
    /// with no record keeps its file out.
    pub(crate) fn keep_lowering(&mut self, program: &nvs_ir::Program, keys: &[[u8; 32]]) {
        let _lowered = crate::steps::start(crate::steps::Step::Lowered);
        let records = &self.records;
        self.reusable = program.reusable(keys, |name| records.get(name).map(|record| record.ir));
    }

    /// What the last compile's lowering left to reuse ([`Self::keep_lowering`]).
    pub(crate) const fn reusable(&self) -> &nvs_ir::lower::Reusable {
        &self.reusable
    }

    /// Whether this keeps any file's lowering. A unit loaded from a manifest keeps none, so the
    /// next compile reads each file's lowered part from the store.
    pub(crate) fn holds_lowering(&self) -> bool {
        !self.reusable.is_empty()
    }

    /// How many functions this holds the code of.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.pieces.base.len()
            + self
                .pieces
                .overlay
                .iter()
                .filter(|piece| !self.pieces.base.contains(piece.0.name.as_str()))
                .count()
    }

    /// Every literal the kept code reaches, by file: a literal two files reach comes twice.
    fn literals(&self) -> impl Iterator<Item = &LiteralPiece> {
        self.placement
            .files
            .values()
            .flat_map(|code| code.literals.iter())
    }

    /// The piece kept under `name`.
    fn piece(&self, name: &str) -> Option<&Arc<Piece>> {
        self.pieces
            .overlay
            .get(name)
            .or_else(|| self.pieces.base.get(name))
            .map(|kept| &kept.0)
    }
}

/// The kept pieces by name: a base shared between versions, and an overlay of the pieces each
/// version added since that base was built ([`Kept`]'s *The pieces are a shared base and an
/// overlay*). An overlay entry replaces a base entry of the same name.
#[derive(Debug, Default)]
struct KeptPieces {
    base: Arc<FxHashSet<ByName>>,
    overlay: FxHashSet<ByName>,
}

impl KeptPieces {
    /// The pieces of the next version: `prior`'s base, and its overlay with `added` in it,
    /// each `added` piece replacing the entry of its name. Where nothing is kept, or the overlay
    /// would pass a quarter of the base and 64, a new base of `all` and an empty overlay.
    fn next(prior: Option<&Self>, added: Vec<Arc<Piece>>, all: Vec<Arc<Piece>>) -> Self {
        match prior {
            Some(prior) if (prior.overlay.len() + added.len()) * 4 <= prior.base.len() + 256 => {
                let mut overlay = FxHashSet::default();
                overlay.reserve(prior.overlay.len() + added.len());
                overlay.extend(added.into_iter().map(ByName));
                for piece in &prior.overlay {
                    if !overlay.contains(piece.0.name.as_str()) {
                        overlay.insert(ByName(Arc::clone(&piece.0)));
                    }
                }
                Self {
                    base: Arc::clone(&prior.base),
                    overlay,
                }
            }
            _ => Self {
                base: Arc::new(all.into_iter().map(ByName).collect()),
                overlay: FxHashSet::default(),
            },
        }
    }

    /// Every piece, base and overlay, a name in both coming twice.
    fn iter(&self) -> impl Iterator<Item = &Arc<Piece>> {
        self.overlay
            .iter()
            .chain(self.base.iter())
            .map(|piece| &piece.0)
    }
}

/// A kept piece, hashed and compared by its name, so a set of them is found by a name and
/// keeps no second copy of it.
#[derive(Debug)]
struct ByName(Arc<Piece>);

impl std::hash::Hash for ByName {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.name.as_str().hash(state);
    }
}

impl PartialEq for ByName {
    fn eq(&self, other: &Self) -> bool {
        self.0.name == other.0.name
    }
}

impl Eq for ByName {}

impl std::borrow::Borrow<str> for ByName {
    fn borrow(&self) -> &str {
        &self.0.name
    }
}

/// The store's entries a compile knows ([`Kept`]'s *It knows the store's entries too*): a base
/// shared between versions, and the entries added since that base was built.
#[derive(Debug, Default)]
struct KnownEntries {
    base: Arc<FxHashSet<Digest>>,
    added: FxHashSet<Digest>,
}

impl KnownEntries {
    /// The entries `entries` names, as a base with nothing added.
    fn of(entries: impl IntoIterator<Item = Digest>) -> Self {
        Self {
            base: Arc::new(entries.into_iter().collect()),
            added: FxHashSet::default(),
        }
    }

    /// A copy for the next compile: it shares the base and copies the added entries.
    fn share(&self) -> Self {
        Self {
            base: Arc::clone(&self.base),
            added: self.added.clone(),
        }
    }

    /// Whether the base or the added entries name `entry`.
    fn contains(&self, entry: &Digest) -> bool {
        self.base.contains(entry) || self.added.contains(entry)
    }

    /// Adds `entry` where the base does not name it.
    fn insert(&mut self, entry: Digest) {
        if !self.base.contains(&entry) {
            self.added.insert(entry);
        }
    }

    /// Once the added entries pass a quarter of the base and 64, the base is built again from
    /// `list`, the entries of the program this compile placed, and nothing is added.
    fn settle(&mut self, list: &[Digest]) {
        if self.added.len() * 4 > self.base.len() + 256 {
            *self = Self::of(list.iter().copied());
        }
    }
}

/// Where a miss stores what it compiled: the cache, the program's unit key and its hint.
#[derive(Clone, Copy)]
pub(crate) struct Store<'a> {
    pub(crate) cache: &'a Cache,
    pub(crate) key: Digest,
    pub(crate) hint: Digest,
}

/// What a compile's key and its hint are taken over: the program's content digest, and the name
/// of the program that stays the same across an edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    /// The whole program's content digest ([`super::program_digest`]).
    pub(crate) digest: Digest,
    /// The program's name: its kind, its entry file's name and folder.
    pub(crate) name: Digest,
}

impl From<Digest> for Source {
    /// A source with no name of its own: the digest names it, so an edit finds no hint.
    fn from(digest: Digest) -> Self {
        Self {
            digest,
            name: digest,
        }
    }
}

/// The name of the program `files` makes, for a unit of `kind`: its entry file's name and folder.
pub(crate) fn program_name(kind: &str, files: &[nvs_types::ProgramFile<'_>]) -> Digest {
    let mut bytes = b"nvs program\0".to_vec();
    bytes.extend_from_slice(kind.as_bytes());
    if let Some(entry) = files.first() {
        let folder = nvs_types::paths::base_folder(entry.src).unwrap_or_default();
        for part in [entry.src.name(), folder.as_str()] {
            bytes.extend_from_slice(&u64::try_from(part.len()).unwrap_or(u64::MAX).to_le_bytes());
            bytes.extend_from_slice(part.as_bytes());
        }
    }
    content_hash(&bytes)
}

/// The key one program's hint is stored under.
pub(crate) fn hint_key(name: Digest, env: EnvHash, level: nvs_codegen::OptLevel) -> Digest {
    let mut keyed = b"nvs latest\0".to_vec();
    keyed.extend_from_slice(name.as_bytes());
    keyed.extend_from_slice(level.name().as_bytes());
    artifact_key(content_hash(&keyed), env)
}

/// The key of the entry that holds the functions with `keys`, in that order.
pub(crate) fn entry_key<'a>(keys: impl IntoIterator<Item = &'a [u8; 32]>, env: EnvHash) -> Digest {
    let mut keyed = b"nvs file entry".to_vec();
    for key in keys {
        keyed.extend_from_slice(key);
    }
    artifact_key(content_hash(&keyed), env)
}

/// What a stored payload is, by its magic. `None` for any other payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A source file's entry.
    Entry,
    /// A program list.
    List,
    /// A hint.
    Hint,
    /// A source file's record.
    Record,
    /// The list of a source file's records, under the record's key.
    RecordList,
    /// A program's manifest ([`manifest`]).
    Manifest,
}

impl Kind {
    /// The kind of `payload`, or `None` for a payload this module did not write.
    pub(crate) fn of(payload: &[u8]) -> Option<Self> {
        match payload.get(..4)? {
            magic if magic == ENTRY_MAGIC => Some(Self::Entry),
            magic if magic == LIST_MAGIC => Some(Self::List),
            magic if magic == HINT_MAGIC => Some(Self::Hint),
            magic if magic == RECORD_MAGIC => Some(Self::Record),
            magic if magic == RECORD_LIST_MAGIC => Some(Self::RecordList),
            magic if magic == manifest::MAGIC => Some(Self::Manifest),
            _ => None,
        }
    }
}

/// A source file's entry, decoded.
#[derive(Debug, Default)]
pub(crate) struct FileEntry {
    /// The functions' pieces, in program order.
    pub(crate) pieces: Vec<Piece>,
    /// The literals they reach.
    pub(crate) literals: Vec<LiteralPiece>,
}

/// The bytes of a payload being written.
struct Writer(Vec<u8>);

impl Writer {
    fn u32(&mut self, value: usize) -> Option<()> {
        self.0
            .extend_from_slice(&u32::try_from(value).ok()?.to_le_bytes());
        Some(())
    }

    fn bytes(&mut self, bytes: &[u8]) -> Option<()> {
        self.u32(bytes.len())?;
        self.0.extend_from_slice(bytes);
        Some(())
    }

    fn relocs(&mut self, relocs: &[PieceReloc]) -> Option<()> {
        self.u32(relocs.len())?;
        for reloc in relocs {
            if reloc.kind == RelocKind::Other {
                return None;
            }
            self.0.extend_from_slice(&reloc.offset.to_le_bytes());
            self.0.push(reloc.kind.code());
            self.0.extend_from_slice(&reloc.addend.to_le_bytes());
            match &reloc.target {
                Target::Function(name) => {
                    self.0.push(0);
                    self.bytes(name.as_bytes())?;
                }
                Target::Literal(digest) => {
                    self.0.push(1);
                    self.0.extend_from_slice(digest);
                }
                Target::Symbol(name) => {
                    self.0.push(2);
                    self.bytes(name.as_bytes())?;
                }
            }
        }
        Some(())
    }
}

/// The bytes of a payload being read. Every read past the end is `None`.
struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        if len > self.bytes.len() {
            return None;
        }
        let (head, rest) = self.bytes.split_at(len);
        self.bytes = rest;
        Some(head)
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn len(&mut self) -> Option<usize> {
        usize::try_from(self.u32()?).ok()
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn i64(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn digest(&mut self) -> Option<[u8; 32]> {
        self.take(32)?.try_into().ok()
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let len = self.len()?;
        self.take(len)
    }

    fn string(&mut self) -> Option<String> {
        String::from_utf8(self.bytes()?.to_vec()).ok()
    }

    /// A count of items, each at least `least` bytes long, that the rest of the payload can hold:
    /// a forged count never reserves more memory than the file has bytes.
    fn count(&mut self, least: usize) -> Option<usize> {
        let count = self.len()?;
        (count.checked_mul(least)? <= self.bytes.len()).then_some(count)
    }

    fn relocs(&mut self) -> Option<Vec<PieceReloc>> {
        let count = self.count(4 + 1 + 8 + 1)?;
        let mut relocs = Vec::with_capacity(count);
        for _ in 0..count {
            let offset = self.u32()?;
            let kind = RelocKind::from_code(self.u8()?).filter(|kind| *kind != RelocKind::Other)?;
            let addend = self.i64()?;
            let target = match self.u8()? {
                0 => Target::Function(self.string()?),
                1 => Target::Literal(self.digest()?),
                2 => Target::Symbol(self.string()?),
                _ => return None,
            };
            relocs.push(PieceReloc {
                offset,
                kind,
                addend,
                target,
            });
        }
        Some(relocs)
    }

    fn end(&self) -> Option<()> {
        self.bytes.is_empty().then_some(())
    }
}

/// The entry payload for `pieces` and `literals`, or `None` when a piece has a relocation no
/// loader places ([`RelocKind::Other`]) or a length past `u32`. Such an entry is never stored.
pub(crate) fn encode_entry(pieces: &[&Piece], literals: &[&LiteralPiece]) -> Option<Vec<u8>> {
    let mut out = Writer(ENTRY_MAGIC.to_vec());
    out.u32(pieces.len())?;
    for piece in pieces {
        out.bytes(piece.name.as_bytes())?;
        out.0.extend_from_slice(&piece.key);
        out.0.extend_from_slice(&piece.align.to_le_bytes());
        out.bytes(&piece.bytes)?;
        out.relocs(&piece.relocs)?;
    }
    out.u32(literals.len())?;
    for literal in literals {
        out.0.extend_from_slice(&literal.digest);
        out.0.extend_from_slice(&literal.align.to_le_bytes());
        out.bytes(&literal.bytes)?;
        out.relocs(&literal.relocs)?;
    }
    Some(out.0)
}

/// The entry [`encode_entry`] wrote, or `None` for any other payload.
pub(crate) fn decode_entry(payload: &[u8]) -> Option<FileEntry> {
    let mut input = Reader { bytes: payload };
    (input.take(4)? == ENTRY_MAGIC).then_some(())?;
    let count = input.count(4 + 32 + 8 + 4 + 4)?;
    let mut pieces = Vec::with_capacity(count);
    for _ in 0..count {
        let name = input.string()?;
        let key = input.digest()?;
        let align = input.u64()?;
        let bytes = input.bytes()?.into();
        let relocs = input.relocs()?.into();
        pieces.push(Piece {
            name,
            key,
            align,
            bytes,
            relocs,
        });
    }
    let count = input.count(32 + 8 + 4 + 4)?;
    let mut literals = Vec::with_capacity(count);
    for _ in 0..count {
        let digest = input.digest()?;
        let align = input.u64()?;
        let bytes = input.bytes()?.into();
        let relocs = input.relocs()?.into();
        literals.push(LiteralPiece {
            digest,
            align,
            bytes,
            relocs,
        });
    }
    input.end()?;
    Some(FileEntry { pieces, literals })
}

/// The list payload naming `entries`, in order.
pub(crate) fn encode_list(entries: &[Digest]) -> Option<Vec<u8>> {
    let mut out = Writer(LIST_MAGIC.to_vec());
    out.u32(entries.len())?;
    for entry in entries {
        out.0.extend_from_slice(entry.as_bytes());
    }
    Some(out.0)
}

/// The entry keys [`encode_list`] wrote, or `None` for any other payload.
pub(crate) fn decode_list(payload: &[u8]) -> Option<Vec<Digest>> {
    let mut input = Reader { bytes: payload };
    (input.take(4)? == LIST_MAGIC).then_some(())?;
    let count = input.count(32)?;
    let entries = (0..count)
        .map(|_| input.digest().map(Digest::from_bytes))
        .collect::<Option<Vec<_>>>()?;
    input.end()?;
    Some(entries)
}

/// The hint payload naming the list under `list`.
pub(crate) fn encode_hint(list: Digest) -> Vec<u8> {
    let mut out = HINT_MAGIC.to_vec();
    out.extend_from_slice(list.as_bytes());
    out
}

/// The list key [`encode_hint`] wrote, or `None` for any other payload.
pub(crate) fn decode_hint(payload: &[u8]) -> Option<Digest> {
    let mut input = Reader { bytes: payload };
    (input.take(4)? == HINT_MAGIC).then_some(())?;
    let list = input.digest()?;
    input.end()?;
    Some(Digest::from_bytes(list))
}

/// The key the code records of the program whose list is under `list` are stored under.
pub(crate) fn records_key(list: Digest, env: EnvHash) -> Digest {
    let mut keyed = b"nvs code records\0".to_vec();
    keyed.extend_from_slice(list.as_bytes());
    artifact_key(content_hash(&keyed), env)
}

/// The code records payload for `records`, sorted by name, or `None` when a length is past
/// `u32`.
pub(crate) fn encode_records(records: &nvs_codegen::pieces::Records) -> Option<Vec<u8>> {
    use nvs_codegen::pieces::Read;
    let mut out = Writer(CODE_RECORDS_MAGIC.to_vec());
    let mut sorted: Vec<_> = records.iter().collect();
    sorted.sort_unstable_by_key(|(name, _)| *name);
    out.u32(sorted.len())?;
    for (name, record) in sorted {
        out.bytes(name.as_bytes())?;
        out.0.extend_from_slice(&record.ir);
        out.0.extend_from_slice(&record.key);
        out.u32(record.reads.len())?;
        for read in record.reads.iter() {
            match read {
                Read::Slot { class, field, slot } => {
                    out.0.push(0);
                    out.bytes(class.as_bytes())?;
                    out.bytes(field.as_bytes())?;
                    match slot {
                        Some(slot) => {
                            out.0.push(1);
                            out.0.extend_from_slice(&(*slot as u64).to_le_bytes());
                        }
                        None => out.0.push(0),
                    }
                }
                Read::Desc { class, declared } => {
                    out.0.push(1);
                    out.bytes(class.as_bytes())?;
                    out.0.push(u8::from(*declared));
                }
                Read::ShapeCodec { key, defined } => {
                    out.0.push(2);
                    out.bytes(key.as_bytes())?;
                    out.0.push(u8::from(*defined));
                }
                Read::Conforming { base, classes } => {
                    out.0.push(3);
                    out.bytes(base.as_bytes())?;
                    out.u32(classes.len())?;
                    for class in classes {
                        out.bytes(class.as_bytes())?;
                    }
                }
                Read::Static { class, name, slot } => {
                    out.0.push(4);
                    out.bytes(class.as_bytes())?;
                    out.bytes(name.as_bytes())?;
                    match slot {
                        Some(slot) => {
                            out.0.push(1);
                            out.0.extend_from_slice(&slot.to_le_bytes());
                        }
                        None => out.0.push(0),
                    }
                }
                Read::ConstArray { key, slot } => {
                    out.0.push(6);
                    out.bytes(key.as_bytes())?;
                    match slot {
                        Some(slot) => {
                            out.0.push(1);
                            out.0.extend_from_slice(&slot.to_le_bytes());
                        }
                        None => out.0.push(0),
                    }
                }
                Read::Function { name, declared } => {
                    out.0.push(5);
                    out.bytes(name.as_bytes())?;
                    out.0.push(u8::from(*declared));
                }
            }
        }
    }
    Some(out.0)
}

/// The code records [`encode_records`] wrote, or `None` for any other payload.
pub(crate) fn decode_records(payload: &[u8]) -> Option<nvs_codegen::pieces::Records> {
    use nvs_codegen::pieces::{Read, Record};
    let mut input = Reader { bytes: payload };
    (input.take(4)? == CODE_RECORDS_MAGIC).then_some(())?;
    let flag = |input: &mut Reader<'_>| match input.u8()? {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    let count = input.count(4 + 32 + 32 + 4)?;
    let mut records = FxHashMap::default();
    records.reserve(count);
    for _ in 0..count {
        let name = input.string()?;
        let ir = input.digest()?;
        let key = input.digest()?;
        let reads = input.count(1 + 4)?;
        let mut list = Vec::with_capacity(reads);
        for _ in 0..reads {
            let read = match input.u8()? {
                0 => {
                    let class = input.string()?;
                    let field = input.string()?;
                    let slot = if flag(&mut input)? {
                        Some(usize::try_from(input.u64()?).ok()?)
                    } else {
                        None
                    };
                    Read::Slot { class, field, slot }
                }
                1 => Read::Desc {
                    class: input.string()?,
                    declared: flag(&mut input)?,
                },
                2 => Read::ShapeCodec {
                    key: input.string()?,
                    defined: flag(&mut input)?,
                },
                3 => {
                    let base = input.string()?;
                    let classes = input.count(4)?;
                    let classes = (0..classes)
                        .map(|_| input.string())
                        .collect::<Option<Vec<_>>>()?;
                    Read::Conforming { base, classes }
                }
                4 => {
                    let class = input.string()?;
                    let name = input.string()?;
                    let slot = if flag(&mut input)? {
                        Some(input.u32()?)
                    } else {
                        None
                    };
                    Read::Static { class, name, slot }
                }
                5 => Read::Function {
                    name: input.string()?,
                    declared: flag(&mut input)?,
                },
                6 => {
                    let key = input.string()?;
                    let slot = if flag(&mut input)? {
                        Some(input.u32()?)
                    } else {
                        None
                    };
                    Read::ConstArray { key, slot }
                }
                _ => return None,
            };
            list.push(read);
        }
        records.insert(
            name.into(),
            Record {
                ir,
                key,
                reads: list.into(),
            },
        );
    }
    input.end()?;
    Some(records)
}

/// Every entry the list under `key` names, each loaded and decoded, beside the entries' keys, or
/// `None` when the list or one of its entries is missing or bad.
///
/// A long list is read on up to [`ENTRY_READERS`] threads at once, in contiguous runs. The
/// first request after the idle unload waits on this read: one thread spent about 170 ms on
/// the 1,090 entries (117 MB) of a 16-copy program on Linux, a third of it reading and
/// verifying and the rest decoding. So the threads buy latency on the request path.
///
/// A server's load runs on a pool thread of a pinned core, and on Linux that thread and every
/// thread it starts share the core's one CPU. So each reader pins itself to its own CPU of
/// [`nvs_host::process_cpus`], the set the process started with.
///
/// **Cost:** a scoped thread's stack per reader, for the read alone, and the same entries in
/// memory as one thread holds. A reader runs beside the worker of the CPU it takes, for the
/// read alone. Each reader opens the `Detached` bracket, so its bytes are the process's, as
/// the caller's are, and its work counts join the caller's.
///
/// Declined: a pool kept for the read, which holds threads across the idle the unload empties.
/// The decode still copies every piece's bytes and every reloc's target name; decoding into
/// views of the loaded buffer is the next lever.
fn entries_of(cache: &Cache, key: Digest) -> Option<(Vec<Digest>, Vec<FileEntry>)> {
    let _entries = crate::steps::start(crate::steps::Step::Entries);
    let list = decode_list(cache.load(key)?.payload())?;
    let read = |keys: &[Digest]| -> Option<Vec<FileEntry>> {
        keys.iter()
            .map(|entry| decode_entry(cache.load(*entry)?.payload()))
            .collect()
    };
    let cpus = nvs_host::process_cpus();
    let readers = cpus
        .len()
        .min(ENTRY_READERS)
        .min(list.len() / ENTRIES_PER_READER);
    if readers <= 1 {
        let entries = read(&list)?;
        return Some((list, entries));
    }
    let run = list.len().div_ceil(readers);
    let runs: Vec<(nvs_diagnostics::work::FileWork, Option<Vec<FileEntry>>)> =
        std::thread::scope(|scope| {
            let workers: Vec<_> = list
                .chunks(run)
                .zip(cpus)
                .map(|(keys, cpu)| {
                    scope.spawn(move || {
                        // A refusal leaves the reader on the caller's CPUs, which is slower and
                        // as correct.
                        let _ = nvs_host::pin_current_thread(*cpu);
                        let _process = nvs_runtime::budget::Detached::begin();
                        let before = nvs_diagnostics::work::so_far();
                        let entries = read(keys);
                        (nvs_diagnostics::work::so_far() - before, entries)
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| worker.join().expect("an entry reader does not panic"))
                .collect()
        });
    let mut entries = Vec::with_capacity(list.len());
    let mut whole = true;
    for (work, run) in runs {
        nvs_diagnostics::work::add(work);
        match run {
            Some(run) => entries.extend(run),
            None => whole = false,
        }
    }
    whole.then_some((list, entries))
}

/// The most threads [`entries_of`] reads a list on.
const ENTRY_READERS: usize = 8;

/// The fewest entries [`entries_of`] gives one reader, below which a thread costs more than its
/// share of the read.
const ENTRIES_PER_READER: usize = 32;

/// Whether a relocation of `kind` against a runtime symbol goes through a stub: a call, whose
/// four-byte or 26-bit field cannot reach every address.
fn through_stub(reloc: &PieceReloc) -> bool {
    matches!(reloc.target, Target::Symbol(_))
        && matches!(reloc.kind, RelocKind::X86CallPcRel4 | RelocKind::Arm64Call)
}

/// Places `functions` (each with its program index and its name in this program) and `literals`
/// in one private mapping, writes every relocation against them and `resolve`, and makes the
/// mapping executable.
///
/// # Errors
///
/// Every [`Unloadable`] is a miss: a name nothing resolves, a value too wide for its field, or a
/// mapping the platform refuses. Code that reaches a call table is one too: only
/// [`place_files`] builds a table.
pub(crate) fn place(
    program: &nvs_ir::Program,
    functions: &[(usize, &str, &Piece)],
    literals: &[&LiteralPiece],
    resolve: &dyn Fn(&str) -> Option<*const u8>,
) -> Result<Loaded, Unloadable> {
    let _place = crate::steps::start(crate::steps::Step::Place);
    let pieces: Vec<(&str, &Piece)> = functions
        .iter()
        .map(|(_, name, piece)| (*name, *piece))
        .collect();
    let mut symbol = |name: &str| {
        if name.starts_with(nvs_codegen::TABLE_SLOT_PREFIX) {
            return None;
        }
        resolve(name).map(<*const u8>::expose_provenance)
    };
    let (pages, starts) = map_code(&pieces, literals, &mut symbol)?;
    let mut placed = vec![None; program.functions.len()];
    let mut entry = None;
    for ((index, name, _), start) in functions.iter().zip(&starts) {
        if *name == nvs_ir::lower::ENTRY_SCRIPT_LABEL {
            entry = Some(*start);
        }
        if let Some(at) = placed.get_mut(*index) {
            *at = Some(*start);
        }
    }
    entry.ok_or(Unloadable::NoEntry)?;
    let files: FxHashSet<_> = functions
        .iter()
        .map(|(index, _, _)| file_of(program, *index))
        .collect();
    Ok(Loaded {
        placed: pages.len(),
        placed_files: files.len(),
        reused: functions.len(),
        code: Code::One(pages),
        functions: super::Addresses::ByIndex(placed.into_boxed_slice()),
        calls: None,
    })
}

/// Maps `functions` (each by its name in this program) and `literals` into one private
/// mapping, writes every relocation, and makes the mapping executable. A function target is
/// one of `functions`; every other name is `symbol`'s, which gives the value its field takes.
/// Returns the mapping and where each function starts in it.
fn map_code(
    functions: &[(&str, &Piece)],
    literals: &[&LiteralPiece],
    symbol: &mut dyn FnMut(&str) -> Option<usize>,
) -> Result<(Mmap, Vec<usize>), Unloadable> {
    /// The start of the next `size` bytes. A mapping starts at a page, so an alignment above the
    /// smallest page of any platform is one it cannot give.
    fn reserve(len: &mut usize, size: usize, align: u64) -> Result<usize, Unloadable> {
        let align = usize::try_from(align)
            .ok()
            .filter(|align| align.is_power_of_two() && *align <= 4096)
            .ok_or(Unloadable::Unreadable)?;
        let start = len
            .checked_next_multiple_of(align)
            .ok_or(Unloadable::Unreadable)?;
        *len = start.checked_add(size).ok_or(Unloadable::Unreadable)?;
        Ok(start)
    }
    let mut len = 0;
    let mut by_name: FxHashMap<&str, usize> = FxHashMap::default();
    let mut starts = Vec::with_capacity(functions.len());
    for (name, piece) in functions {
        let start = reserve(&mut len, piece.bytes.len(), piece.align)?;
        by_name.insert(name, start);
        starts.push(start);
    }
    let mut by_digest: FxHashMap<[u8; 32], usize> = FxHashMap::default();
    let mut literal_starts = Vec::with_capacity(literals.len());
    for literal in literals {
        let start = reserve(&mut len, literal.bytes.len(), literal.align)?;
        by_digest.insert(literal.digest, start);
        literal_starts.push(start);
    }
    let mut stubs: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, piece) in functions {
        for reloc in piece.relocs.iter().filter(|reloc| through_stub(reloc)) {
            if let Target::Symbol(name) = &reloc.target
                && !stubs.contains_key(name.as_str())
            {
                let start = reserve(&mut len, LANDING_LEN, LANDING_LEN as u64)?;
                stubs.insert(name, start);
            }
        }
    }
    if len == 0 {
        return Err(Unloadable::Unreadable);
    }

    let mut pages = MmapOptions::new()
        .len(len)
        .map_anon()
        .map_err(|source| Unloadable::Mapping(source.to_string()))?;
    for ((_, piece), start) in functions.iter().zip(&starts) {
        pages[*start..*start + piece.bytes.len()].copy_from_slice(&piece.bytes);
    }
    for (literal, start) in literals.iter().zip(&literal_starts) {
        pages[*start..*start + literal.bytes.len()].copy_from_slice(&literal.bytes);
    }
    // `expose_provenance`, as `nvs-codegen` uses it when it publishes a descriptor: these bytes
    // are about to run, and what they reach through has to stay reachable.
    let base = pages.as_ptr().expose_provenance();
    for (name, start) in &stubs {
        let address = symbol(name).ok_or_else(|| Unloadable::Unresolved((*name).to_owned()))?;
        let body = stub_body(HOST_ARCH)?;
        pages[*start..*start + body.len()].copy_from_slice(body);
        let at = *start + body.len();
        let address = u64::try_from(address).map_err(|_| Unloadable::Unreadable)?;
        pages[at..at + 8].copy_from_slice(&address.to_le_bytes());
    }

    let mut target_of = |reloc: &PieceReloc| -> Result<usize, Unloadable> {
        match &reloc.target {
            Target::Function(name) => by_name
                .get(name.as_str())
                .map(|start| base + start)
                .ok_or_else(|| Unloadable::Unresolved(name.clone())),
            Target::Literal(digest) => by_digest
                .get(digest)
                .map(|start| base + start)
                .ok_or(Unloadable::Unreadable),
            Target::Symbol(name) if through_stub(reloc) => stubs
                .get(name.as_str())
                .map(|start| base + start)
                .ok_or(Unloadable::Unreadable),
            Target::Symbol(name) => {
                symbol(name).ok_or_else(|| Unloadable::Unresolved(name.clone()))
            }
        }
    };
    let relocated = functions
        .iter()
        .map(|(_, piece)| &*piece.relocs)
        .zip(&starts)
        .chain(
            literals
                .iter()
                .map(|literal| &*literal.relocs)
                .zip(&literal_starts),
        );
    for (relocs, start) in relocated {
        for reloc in relocs {
            let at = usize::try_from(reloc.offset)
                .ok()
                .and_then(|offset| start.checked_add(offset))
                .ok_or(Unloadable::Unreadable)?;
            let target = i64::try_from(target_of(reloc)?)
                .map_err(|_| Unloadable::Unreadable)?
                .checked_add(reloc.addend)
                .ok_or(Unloadable::Unreadable)?;
            let place = i64::try_from(base + at).map_err(|_| Unloadable::Unreadable)?;
            let displacement = || target.checked_sub(place).ok_or(Unloadable::Unreadable);
            let width = match reloc.kind {
                RelocKind::Abs8 => 8,
                _ => 4,
            };
            let field = pages
                .get_mut(at..at + width)
                .ok_or(Unloadable::Unreadable)?;
            match reloc.kind {
                RelocKind::Abs8 | RelocKind::Abs4 => write_le(field, target)?,
                RelocKind::X86PcRel4 | RelocKind::X86CallPcRel4 => {
                    write_le(field, displacement()?)?;
                }
                RelocKind::Arm64Call => write_branch26(field, displacement()?)?,
                RelocKind::Other => {
                    return Err(Unloadable::Unrepresentable(
                        "a relocation kind no loader places".to_owned(),
                    ));
                }
            }
        }
    }

    let pages = nvs_codegen::make_executable(pages)
        .map_err(|source| Unloadable::Mapping(source.to_string()))?;
    Ok((pages, starts))
}

/// The code mappings [`FileCode`] holds in this process, every program's: what the record's
/// `mappings` reads.
static MAPPINGS: AtomicUsize = AtomicUsize::new(0);

/// The code mappings placed per source file that this process holds now, every program's and
/// every version's. One relaxed load.
pub(crate) fn mappings() -> usize {
    MAPPINGS.load(Ordering::Relaxed)
}

/// The generation the next fresh [`Placement`] takes, so two placements never share a slot
/// numbering by accident.
static GENERATIONS: AtomicU64 = AtomicU64::new(1);

/// One source file's code under `[opcache] incremental`: its functions and the literals they
/// reach, in a mapping of its own, shared by every version of the program whose code of the file
/// is the same. Freed when the last version that uses it ends.
///
/// Its bytes are the same in every such version, because the code reaches every function,
/// class descriptor and base number through the version's call table
/// ([`nvs_codegen::compile_pieces_placed`]). Every other address it holds is the process's own.
/// A runtime helper's never moves, and each other one is checked again before the mapping is
/// shared ([`moving`]).
#[derive(Debug)]
pub(crate) struct FileCode {
    pages: Mmap,
    /// Where each function starts, in the file's order.
    starts: Box<[usize]>,
    /// The table slot of each name the code reaches through the call table, each once.
    slots: Box<[usize]>,
    /// The table slot of each of its functions, in the file's order: the row that holds the
    /// function's address. **Memory:** one word per function, freed with the mapping.
    own: Box<[usize]>,
    /// The [`Placement`] whose slot numbering the code was relocated against.
    generation: u64,
    /// [`moving`] when the file was placed: each address the code holds that a later version may
    /// give another value, with the value it was placed with. `None` for code that is never
    /// shared. **Memory:** one name and one word per such symbol, about one per function (its
    /// base line), freed with the mapping.
    moving: Option<Box<[(String, usize)]>>,
    /// Each of its functions' base line when the file was placed, in the file's order
    /// (`nvs_ir::ir::Function::first_line`). A later version shares the code only where every
    /// line is the same, so a kept file builds no [`nvs_codegen::line_symbol`].
    /// **Memory:** one `u32` per function, freed with the mapping.
    lines: Box<[Option<u32>]>,
    /// The pieces the file was placed from, in the file's order. A later version whose pieces
    /// for the file are these same objects has the same content, so it hashes nothing and walks
    /// none of their literals. **Memory:** one pointer per function. The pieces are the kept
    /// code's, so they are shared with it while the program is loaded.
    pieces: Box<[Arc<Piece>]>,
    /// The literals its functions reach, each once, in the order they are placed. The next
    /// compile takes a function it does not emit with these, so a kept file's literals are
    /// found without a walk of its relocations. **Memory:** one record per literal, whose bytes
    /// are shared, freed with the mapping.
    literals: Box<[LiteralPiece]>,
    /// [`content_of`] the file, its key in [`Placement::files`].
    content: [u8; 32],
}

impl FileCode {
    /// The bytes of the mapping.
    pub(crate) fn len(&self) -> usize {
        self.pages.len()
    }
}

impl Drop for FileCode {
    fn drop(&mut self) {
        MAPPINGS.fetch_sub(1, Ordering::Relaxed);
    }
}

/// What one program's placement under `incremental` keeps for the next version: the slot each
/// name has in the call table, and each source file's code by its content.
///
/// **A slot keeps its number for every version of the program**, so code that reads it is the
/// same in all of them. A name the program no longer uses keeps its slot. When the slots are
/// more than twice the ones in use, and 64 more, the next placement starts a fresh numbering and
/// places every file again. So the table stays O(the program), whatever the edits.
///
/// **The table is kept with the numbering and updated per changed file.** Each function has a
/// slot, which its file's code fills ([`FileCode::own`]). A version writes the rows of the files
/// it placed anew and empties those of the last version's files it does not run. A kept file's
/// rows already hold its addresses. Only the rows of a descriptor, a wire contract or a base
/// number are looked up again in every version, since this process builds those per compile.
///
/// **Memory:** one string, one word and one slot's row and count per slot, and one handle per
/// source file, per loaded program. The names are shared with the next version until it numbers
/// a new one. The code it shares is the unit's.
#[derive(Debug, Default)]
pub(crate) struct Placement {
    generation: u64,
    slots: Arc<FxHashMap<String, usize>>,
    names: Arc<Vec<String>>,
    files: FxHashMap<[u8; 32], Arc<FileCode>>,
    /// Each file's content by the address of its first piece ([`FileCode::pieces`]). The file
    /// holds that piece, so no other piece has the address while this placement lives.
    /// **Memory:** two words and a key per source file.
    by_first: FxHashMap<usize, [u8; 32]>,
    /// The slots some file of this version reads or fills.
    used: usize,
    /// The call table of this version, by slot. `None` for a name this version does not have.
    rows: Vec<Option<usize>>,
    /// How many of this version's files read or fill each slot.
    refs: Vec<u32>,
    /// The slots that are not a function's. A version whose compile names the symbols that
    /// moved ([`nvs_codegen::Descriptors::moved_symbols`]) looks up only those again, and
    /// every other version looks up each of these.
    symbols: Vec<usize>,
    /// The slots of [`Self::symbols`] this version numbered, each looked up in this version.
    /// **Memory:** one word per symbol new to this version, for one placement.
    added: Vec<usize>,
    /// Each source file's placed code, by the address of its [`FileCode`], which this
    /// placement keeps alive. **Memory:** two words per source file.
    by_source: FxHashMap<Option<nvs_diagnostics::SourceId>, usize>,
}

impl Placement {
    /// A fresh numbering, which shares no code with any placement before it.
    fn fresh() -> Self {
        Self {
            generation: GENERATIONS.fetch_add(1, Ordering::Relaxed),
            ..Self::default()
        }
    }

    /// The numbering the next version of the program is placed with: `prior`'s, or a fresh
    /// one when it has none or its unused slots outnumber the ones in use.
    fn after(prior: Option<&Self>) -> Self {
        match prior {
            Some(prior) if prior.names.len() <= 2 * prior.used + 64 => Self {
                generation: prior.generation,
                slots: Arc::clone(&prior.slots),
                names: Arc::clone(&prior.names),
                files: FxHashMap::default(),
                by_first: FxHashMap::default(),
                used: prior.used,
                rows: prior.rows.clone(),
                refs: prior.refs.clone(),
                symbols: prior.symbols.clone(),
                added: Vec::new(),
                by_source: FxHashMap::default(),
            },
            _ => Self::fresh(),
        }
    }

    /// The slot of `name`, numbered now if it has none.
    fn slot(&mut self, name: &str) -> usize {
        if let Some(slot) = self.slots.get(name) {
            return *slot;
        }
        let slot = self.names.len();
        Arc::make_mut(&mut self.names).push(name.to_owned());
        Arc::make_mut(&mut self.slots).insert(name.to_owned(), slot);
        self.rows.push(None);
        self.refs.push(0);
        if !name.starts_with(nvs_codegen::TABLE_FUNCTION_PREFIX) {
            self.symbols.push(slot);
            self.added.push(slot);
        }
        slot
    }

    /// One more file of this version reads or fills `slot`.
    fn take(&mut self, slot: usize) {
        if self.refs[slot] == 0 {
            self.used += 1;
        }
        self.refs[slot] += 1;
    }

    /// One file fewer reads or fills `slot`.
    fn give_back(&mut self, slot: usize) {
        self.refs[slot] -= 1;
        if self.refs[slot] == 0 {
            self.used -= 1;
        }
    }
}

/// BLAKE3 over what a source file's code is: each function's name and key, and each literal's
/// digest, in order. Two files with the same digest place to the same bytes before relocation.
fn content_of(functions: &[(usize, &str, &Piece)], literals: &[&LiteralPiece]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new_derive_key("nvs file code");
    for (_, name, piece) in functions {
        hasher.update(&u64::try_from(name.len()).unwrap_or(u64::MAX).to_le_bytes());
        hasher.update(name.as_bytes());
        hasher.update(&piece.key);
    }
    for literal in literals {
        hasher.update(&literal.digest);
    }
    *hasher.finalize().as_bytes()
}

/// Every address a source file's code holds that is not its own, not a table slot, not a
/// `fixed` helper's and not one of `own_lines`, each once, with the address it has now: a
/// descriptor the code names directly, and the base line of a function of another file. `None`
/// when the code names a function directly, whose address is the version's, or a name nothing
/// resolves. Code whose content is the same, whose every such symbol resolves to the same
/// address, and whose own functions' lines are the same ([`FileCode::lines`]), may be shared. A
/// kept file checks only these, so a version that shares it walks none of its relocations.
fn moving(
    functions: &[(usize, &str, &Piece)],
    literals: &[&LiteralPiece],
    resolve: &dyn Fn(&str) -> Option<*const u8>,
    fixed: &dyn Fn(&str) -> bool,
    own_lines: &FxHashMap<String, u32>,
) -> Option<Box<[(String, usize)]>> {
    let relocs = functions
        .iter()
        .flat_map(|(_, _, piece)| piece.relocs.iter())
        .chain(literals.iter().flat_map(|literal| literal.relocs.iter()));
    let mut seen: FxHashSet<&str> = FxHashSet::default();
    let mut out = Vec::new();
    for reloc in relocs {
        match &reloc.target {
            Target::Function(_) => return None,
            Target::Literal(_) => {}
            Target::Symbol(name) if name.starts_with(nvs_codegen::TABLE_SLOT_PREFIX) => {}
            Target::Symbol(name) if fixed(name) => {}
            Target::Symbol(name) if own_lines.contains_key(name.as_str()) => {}
            Target::Symbol(name) => {
                let address = resolve(name)?.expose_provenance();
                if seen.insert(name) {
                    out.push((name.clone(), address));
                }
            }
        }
    }
    Some(out.into_boxed_slice())
}

/// Whether every symbol in `moving` resolves to the address the code was placed with.
fn still_placed(moving: &[(String, usize)], resolve: &dyn Fn(&str) -> Option<*const u8>) -> bool {
    moving
        .iter()
        .all(|(name, address)| resolve(name).map(<*const u8>::expose_provenance) == Some(*address))
}

/// The literals `functions` reach, directly or through another literal, each once, out of
/// `all`.
fn literals_reached<'a>(
    functions: &[(usize, &str, &Piece)],
    all: &'a FxHashMap<[u8; 32], LiteralPiece>,
) -> Vec<&'a LiteralPiece> {
    let mut seen = FxHashSet::default();
    let mut out = Vec::new();
    let mut queue: Vec<&[u8; 32]> = functions
        .iter()
        .flat_map(|(_, _, piece)| piece.relocs.iter())
        .filter_map(|reloc| match &reloc.target {
            Target::Literal(digest) => Some(digest),
            _ => None,
        })
        .collect();
    queue.reverse();
    while let Some(digest) = queue.pop() {
        if !seen.insert(*digest) {
            continue;
        }
        let Some(literal) = all.get(digest) else {
            continue;
        };
        out.push(literal);
        for reloc in literal.relocs.iter().rev() {
            if let Target::Literal(next) = &reloc.target {
                queue.push(next);
            }
        }
    }
    out
}

/// `functions` (each with its program index and its name in this program) by the source file
/// whose first statement they hold, in program order.
fn by_file<'a, P>(
    program: &nvs_ir::Program,
    functions: Vec<(usize, &'a str, P)>,
) -> Vec<Vec<(usize, &'a str, P)>> {
    let mut files: Vec<Vec<(usize, &str, P)>> = Vec::new();
    let mut at_file = FxHashMap::default();
    for function in functions {
        let file = file_of(program, function.0);
        let at = *at_file.entry(file).or_insert_with(|| {
            files.push(Vec::new());
            files.len() - 1
        });
        files[at].push(function);
    }
    files
}

/// The source file the function at `index` belongs to: the file of its first statement, and
/// `None` for a function with none.
fn file_of(program: &nvs_ir::Program, index: usize) -> Option<nvs_diagnostics::SourceId> {
    program
        .functions
        .get(index)
        .and_then(|f| f.stmt_spans.first())
        .map(|span| span.file)
}

/// Places `functions` (each with its program index and its name in this program) under
/// `[opcache] incremental`: one mapping per source file, and a call table for this version.
/// A file whose code is the same as in `prior`'s version, under the same slot numbering and
/// with the same runtime addresses, shares that version's mapping and is not placed again.
/// Returns the placement to hand the next version.
///
/// Each function's base line is the value of its [`nvs_codegen::line_symbol`]
/// (`nvs_ir::ir::Function::first_line`). It is one of the values [`moving`] names, so a
/// file whose functions moved down is placed again, and none of its functions is emitted again.
///
/// **What it spends,** per process: one table per program version, one word per slot, and one
/// mapping per source file, rounded up to a page. On Windows a mapping reserves 64 KiB of
/// address space, of which only the pages written are committed. Per placement, one name and
/// one line per function with a site, freed when the placement ends.
///
/// `built` names the pieces this compile built. Every other piece of a file placed anew is
/// counted as reused ([`Loaded::reused`]), and a kept file's pieces are not counted.
///
/// # Errors
///
/// [`place`]'s, and a slot this version cannot fill, which a whole-program compile answers.
pub(crate) fn place_files(
    program: &nvs_ir::Program,
    functions: Vec<(usize, &str, &Arc<Piece>)>,
    every_literal: &FxHashMap<[u8; 32], LiteralPiece>,
    resolve: &dyn Fn(&str) -> Option<*const u8>,
    fixed: &dyn Fn(&str) -> bool,
    built: &dyn Fn(&Piece) -> bool,
    (prior, moved): (Option<&Placement>, Option<&[String]>),
) -> Result<(Loaded, Placement), Unloadable> {
    let _place = crate::steps::start(crate::steps::Step::Place);
    let line_of = |index: usize| {
        program
            .functions
            .get(index)
            .and_then(nvs_ir::ir::Function::first_line)
    };
    // Every function's base line by its symbol, built only when code names the line of a
    // function outside its own file, which no emitted code does today.
    let all_lines: std::cell::OnceCell<FxHashMap<String, u32>> = std::cell::OnceCell::new();
    let every_line = || {
        all_lines.get_or_init(|| {
            let lines: FxHashMap<String, u32> = program
                .functions
                .iter()
                .filter_map(|function| {
                    Some((
                        nvs_codegen::line_symbol(&function.name),
                        function.first_line()?,
                    ))
                })
                .collect();
            nvs_diagnostics::work::count_n(nvs_diagnostics::work::Kind::Rows, lines.len());
            lines
        })
    };
    let line_value = |line: u32| Some(std::ptr::without_provenance(usize::try_from(line).ok()?));
    let with_lines = |name: &str| {
        if name.starts_with(nvs_codegen::LINE_SYMBOL_PREFIX) {
            return line_value(*every_line().get(name)?);
        }
        resolve(name)
    };
    let resolve: &dyn Fn(&str) -> Option<*const u8> = &with_lines;
    let mut placement = Placement::after(prior);
    let shareable = prior.filter(|prior| prior.generation == placement.generation);
    let generation = placement.generation;
    let mut files = Vec::new();
    let mut placed = 0;
    let mut placed_files = 0;
    let mut reused = 0;
    let mut entry = false;
    // The files this version places anew, by their place in `files`.
    let mut fresh = Vec::new();
    // Whether `code` may serve this version for `arcs`: placed under this numbering, with the
    // same base lines, and every address it holds still the one it was placed with.
    let shares = |code: &FileCode, arcs: &[(usize, &str, &Arc<Piece>)]| {
        code.generation == generation
            && code
                .lines
                .iter()
                .copied()
                .eq(arcs.iter().map(|(index, _, _)| line_of(*index)))
            && code
                .moving
                .as_deref()
                .is_some_and(|moving| still_placed(moving, resolve))
    };
    for arcs in by_file(program, functions) {
        // A file whose pieces are the very ones the last version placed has the same content,
        // so it is found by its first piece and hashes nothing.
        let same = shareable
            .zip(arcs.first())
            .and_then(|(prior, (_, _, first))| {
                let content = prior.by_first.get(&Arc::as_ptr(first).addr())?;
                prior.files.get(content)
            })
            .filter(|code| {
                code.pieces.len() == arcs.len()
                    && code
                        .pieces
                        .iter()
                        .zip(&arcs)
                        .all(|(was, (_, _, now))| Arc::ptr_eq(was, now))
            });
        let file: Vec<(usize, &str, &Piece)>;
        let literals: Vec<&LiteralPiece>;
        let (content, kept) = if let Some(code) = same {
            file = Vec::new();
            literals = Vec::new();
            (code.content, shares(code, &arcs).then(|| Arc::clone(code)))
        } else {
            file = arcs
                .iter()
                .map(|(index, name, piece)| (*index, *name, &***piece))
                .collect();
            literals = literals_reached(&file, every_literal);
            let content = content_of(&file, &literals);
            let kept = shareable
                .and_then(|prior| prior.files.get(&content))
                .filter(|code| shares(code, &arcs))
                .cloned();
            (content, kept)
        };
        let code = if let Some(code) = kept {
            code
        } else {
            // Kept the same pieces and still not shareable: the walk the fast path skipped.
            let (file, literals) = if file.is_empty() {
                let file: Vec<(usize, &str, &Piece)> = arcs
                    .iter()
                    .map(|(index, name, piece)| (*index, *name, &***piece))
                    .collect();
                let reached = literals_reached(&file, every_literal);
                (file, reached)
            } else {
                (file, literals)
            };
            let lines: Box<[Option<u32>]> =
                file.iter().map(|(index, _, _)| line_of(*index)).collect();
            let own_lines: FxHashMap<String, u32> = file
                .iter()
                .zip(&lines)
                .filter_map(|((_, name, _), line)| Some((nvs_codegen::line_symbol(name), (*line)?)))
                .collect();
            nvs_diagnostics::work::count_n(nvs_diagnostics::work::Kind::Rows, own_lines.len());
            let file_resolve = |name: &str| match own_lines.get(name) {
                Some(line) => line_value(*line),
                None => resolve(name),
            };
            let moving = moving(&file, &literals, &file_resolve, fixed, &own_lines);
            let mut slots = Vec::new();
            let mut symbol = |name: &str| {
                if name.starts_with(nvs_codegen::TABLE_SLOT_PREFIX) {
                    let slot = placement.slot(name);
                    slots.push(slot);
                    return slot.checked_mul(size_of::<usize>());
                }
                file_resolve(name).map(<*const u8>::expose_provenance)
            };
            let pieces: Vec<(&str, &Piece)> = file
                .iter()
                .map(|(_, name, piece)| (*name, *piece))
                .collect();
            let (pages, starts) = map_code(&pieces, &literals, &mut symbol)?;
            slots.sort_unstable();
            slots.dedup();
            let own = file
                .iter()
                .map(|(_, name, _)| placement.slot(&nvs_codegen::table_function_symbol(name)))
                .collect();
            MAPPINGS.fetch_add(1, Ordering::Relaxed);
            placed += pages.len();
            placed_files += 1;
            reused += file.iter().filter(|(_, _, piece)| !built(piece)).count();
            fresh.push(files.len());
            Arc::new(FileCode {
                pages,
                starts: starts.into_boxed_slice(),
                slots: slots.into_boxed_slice(),
                own,
                generation: placement.generation,
                moving,
                lines,
                pieces: arcs.iter().map(|(_, _, piece)| Arc::clone(piece)).collect(),
                literals: literals.iter().map(|literal| (*literal).clone()).collect(),
                content,
            })
        };
        entry |= arcs
            .iter()
            .any(|(_, name, _)| *name == nvs_ir::lower::ENTRY_SCRIPT_LABEL);
        if let Some(first) = code.pieces.first() {
            placement
                .by_first
                .insert(Arc::as_ptr(first).addr(), content);
        }
        placement.files.insert(content, Arc::clone(&code));
        if let Some((index, _, _)) = arcs.first() {
            placement
                .by_source
                .insert(file_of(program, *index), Arc::as_ptr(&code).addr());
        }
        files.push(code);
    }
    if !entry {
        return Err(Unloadable::NoEntry);
    }
    let emptied = calls_table(&mut placement, shareable, &files, &fresh, resolve, moved);
    // A slot a file reads and this version leaves empty is a name it does not have. A kept file's
    // slots were all filled in the last version, so only a fresh file's and an emptied row can be.
    let fresh_slots = fresh.iter().flat_map(|at| files[*at].slots.iter());
    for slot in fresh_slots.chain(&emptied) {
        if placement.rows[*slot].is_none() && placement.refs[*slot] > 0 {
            let name = placement.names.get(*slot).cloned().unwrap_or_default();
            return Err(Unloadable::Unresolved(name));
        }
    }
    let table: Arc<[usize]> = placement
        .rows
        .iter()
        .map(|word| word.unwrap_or(0))
        .collect();

    let loaded = Loaded {
        code: Code::Files(files.into_boxed_slice()),
        functions: super::Addresses::Table(Arc::clone(&placement.slots)),
        calls: Some(table),
        placed,
        placed_files,
        reused,
    };
    Ok((loaded, placement))
}

/// Brings `placement`'s call table from the last version's (`prior`, when it has the same
/// numbering) to this one's, whose files are `files` and of which `fresh` were placed anew. At
/// each slot it puts the address of the function or the value of the symbol its name gives, or
/// `None` for a name this version does not have. A base number may be `0`, so `0` is not the
/// empty slot. Returns each slot it left empty.
///
/// The rows of a file the last version ran and this one does not are emptied first, then each
/// fresh file's are written, so a function that moved to another file has its new address.
///
/// With `moved` and `prior`, a symbol's row is looked up again only where `moved` names it or
/// this version numbered it, and every other symbol keeps the value the last version gave it.
/// `moved` names every symbol whose value may differ ([`nvs_codegen::Descriptors::moved_symbols`]).
fn calls_table(
    placement: &mut Placement,
    prior: Option<&Placement>,
    files: &[Arc<FileCode>],
    fresh: &[usize],
    resolve: &dyn Fn(&str) -> Option<*const u8>,
    moved: Option<&[String]>,
) -> Vec<usize> {
    let mut emptied = Vec::new();
    for (content, code) in prior.map(|prior| &prior.files).into_iter().flatten() {
        let kept = placement
            .files
            .get(content)
            .is_some_and(|now| Arc::ptr_eq(now, code));
        if kept {
            continue;
        }
        for slot in code.slots.iter().chain(&code.own) {
            placement.give_back(*slot);
        }
        for slot in &code.own {
            placement.rows[*slot] = None;
            emptied.push(*slot);
        }
    }
    let symbols: Vec<usize> = match (moved, prior) {
        (Some(moved), Some(_)) => {
            let mut symbols: Vec<usize> = moved
                .iter()
                .filter_map(|name| {
                    placement
                        .slots
                        .get(&nvs_codegen::table_slot_symbol(name))
                        .copied()
                })
                .chain(placement.added.iter().copied())
                .collect();
            symbols.sort_unstable();
            symbols.dedup();
            symbols
        }
        _ => placement.symbols.clone(),
    };
    let mut written = emptied.len() + symbols.len();
    for code in fresh.iter().map(|at| &files[*at]) {
        for slot in code.slots.iter().chain(&code.own) {
            placement.take(*slot);
        }
        for (slot, start) in code.own.iter().zip(&code.starts) {
            let address = code.pages.as_ptr().wrapping_add(*start);
            placement.rows[*slot] = Some(address.expose_provenance());
        }
        written += code.own.len();
    }
    nvs_diagnostics::work::count_n(nvs_diagnostics::work::Kind::Rows, written);
    for slot in symbols {
        let value = placement.names[slot]
            .strip_prefix(nvs_codegen::TABLE_SLOT_PREFIX)
            .and_then(resolve)
            .map(<*const u8>::expose_provenance);
        placement.rows[slot] = value;
        if value.is_none() {
            emptied.push(slot);
        }
    }
    emptied
}

/// The program's functions out of `pieces` by name, in program order, each with its index; `None`
/// when one is missing.
fn in_program_order<'a, P: Copy>(
    program: &'a nvs_ir::Program,
    pieces: &FxHashMap<&str, P>,
) -> Option<Vec<(usize, &'a str, P)>> {
    program
        .functions
        .iter()
        .enumerate()
        .map(|(index, function)| {
            let piece = pieces.get(&*function.name)?;
            Some((index, &*function.name, *piece))
        })
        .collect()
}

/// The read path for a program list: every entry it names, placed and bound into the unit, and
/// the work: the functions it placed and their bytes. With `keep`, the pieces it placed come back too. `None` at the
/// first step that misses.
pub(crate) fn warm_list(
    program: &nvs_ir::Program,
    cache: &Cache,
    key: Digest,
    keep: bool,
) -> Option<(nvs_codegen::Unit, Work, Option<Kept>)> {
    let (keys, mut entries) = entries_of(cache, key)?;
    // With `keep`, the pieces are moved out of their entries and shared with the kept code, so
    // the next placement finds each file by its pieces. Only their literals are read after this.
    let arcs: Vec<Arc<Piece>> = if keep {
        entries
            .iter_mut()
            .flat_map(|entry| std::mem::take(&mut entry.pieces))
            .map(Arc::new)
            .collect()
    } else {
        Vec::new()
    };
    let mut seen = FxHashSet::default();
    let literals: Vec<&LiteralPiece> = entries
        .iter()
        .flat_map(|entry| &entry.literals)
        .filter(|literal| seen.insert(literal.digest))
        .collect();
    // Built from the IR the front end has just lowered, for the reason `warm_hit` always gave:
    // no payload carries a descriptor (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
    let mut descriptors = nvs_codegen::Descriptors::of(program);
    let (loaded, placement) = if keep {
        let pieces: FxHashMap<&str, &Arc<Piece>> = arcs
            .iter()
            .map(|piece| (piece.name.as_str(), piece))
            .collect();
        let functions = in_program_order(program, &pieces)?;
        let process = this_process(&descriptors);
        let by_digest: FxHashMap<[u8; 32], LiteralPiece> = literals
            .iter()
            .map(|literal| (literal.digest, (*literal).clone()))
            .collect();
        let (loaded, placement) = place_files(
            program,
            functions,
            &by_digest,
            &|name| process.resolve(name),
            &|name| process.fixed(name),
            &|_| false,
            (None, None),
        )
        .ok()?;
        (loaded, Some(placement))
    } else {
        let pieces: FxHashMap<&str, &Piece> = entries
            .iter()
            .flat_map(|entry| &entry.pieces)
            .map(|piece| (piece.name.as_str(), piece))
            .collect();
        let functions = in_program_order(program, &pieces)?;
        let process = this_process(&descriptors);
        let loaded = place(program, &functions, &literals, &|name| {
            process.resolve(name)
        })
        .ok()?;
        (loaded, None)
    };
    let work = Work {
        reused: loaded.reused(),
        descriptors: descriptors.built(),
        placed: loaded.placed(),
        placed_files: loaded.placed_files(),
        code: loaded.code(),
        shared: loaded.code() - loaded.placed(),
        ..Work::default()
    };
    let layouts = keep.then(|| descriptors.take_layouts());
    let symbols = if keep {
        descriptors.kept_symbols(program)
    } else {
        nvs_codegen::KeptSymbols::default()
    };
    let unit = crate::steps::timed(crate::steps::Step::Bind, || {
        descriptors.into_unit(Box::new(loaded))
    });
    // A warm hit emitted nothing, so it keeps the code records stored beside the list, and the
    // next compile emits only the functions whose IR or reads moved. Records that are missing or
    // do not decode cost the emit of each function once, never correctness.
    let kept = if let Some(layouts) = layouts {
        let records = cache
            .load(records_key(key, cache.env()))
            .and_then(|found| decode_records(found.payload()))
            .unwrap_or_default();
        drop(entries);
        Some(Kept::of(
            KeptPieces::next(None, Vec::new(), arcs),
            KnownEntries::of(keys),
            records,
            layouts,
            placement.unwrap_or_default(),
            &unit,
            KeptClasses {
                symbols,
                ..KeptClasses::default()
            },
        ))
    } else {
        None
    };
    Some((unit, work, kept))
}

/// The miss path: reuse every function `kept` holds, or with nothing kept every function the
/// hint's entries hold, compile the rest, and place the whole program. With a `store`, the writes
/// of each new entry, the list under its key and the hint come back as a [`Pending`], for the
/// caller to make once the unit serves. With `keep`, the program's pieces come back for the
/// caller to hold until its next compile. `Err` when the pieces could not be compiled or placed,
/// which the caller answers with a whole-program compile; the count is the functions this call
/// compiled before that.
pub(crate) fn compile_and_store(
    program: &nvs_ir::Program,
    store_in: Option<Store<'_>>,
    kept: Option<&Kept>,
    keep: bool,
) -> Result<Built, usize> {
    if let Some(built) = compile_and_store_with(program, store_in, kept, keep, true)? {
        return Ok(built);
    }
    // A shared class reached a file this round placed anew, which the guess before the
    // compile did not see: the table is built again with no class shared.
    nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Retried);
    compile_and_store_with(program, store_in, kept, keep, false)?.ok_or(0)
}

/// [`compile_and_store`], sharing each unchanged class descriptor with `kept`'s unit where
/// `share` is set. `Ok(None)` when a shared class's rows reach a file placed anew.
fn compile_and_store_with(
    program: &nvs_ir::Program,
    store_in: Option<Store<'_>>,
    kept: Option<&Kept>,
    keep: bool,
    share: bool,
) -> Result<Option<Built>, usize> {
    // Kept code is read before the disk: with it, the hint and its entries are not opened.
    // Without it, the hint's code records decide which functions are not emitted again. Records
    // that are missing or do not decode cost the emit of each function, never correctness.
    type Hinted = (Vec<Digest>, Vec<FileEntry>, nvs_codegen::pieces::Records);
    let (hinted, mut held, stored): Hinted = match (kept, store_in) {
        (None, Some(Store { cache, hint, .. })) => cache
            .load(hint)
            .and_then(|hint| decode_hint(hint.payload()))
            .and_then(|key| {
                let list = decode_list(cache.load(key)?.payload())?;
                let (hinted, held) = list
                    .into_iter()
                    .filter_map(|entry| Some((entry, decode_entry(cache.load(entry)?.payload())?)))
                    .unzip();
                let records = cache
                    .load(records_key(key, cache.env()))
                    .and_then(|found| decode_records(found.payload()))
                    .unwrap_or_default();
                Some((hinted, held, records))
            })
            .unwrap_or_default(),
        _ => Hinted::default(),
    };
    let pieces = crate::steps::start(crate::steps::Step::Pieces);
    let mut known = match kept {
        Some(kept) => kept.entries.share(),
        None => KnownEntries::of(hinted),
    };
    // The hint's pieces are moved out of their entries, which only their literals are read from
    // after this. With code kept, the hint was not read and this is empty.
    let stored_pieces: Vec<Arc<Piece>> = held
        .iter_mut()
        .flat_map(|entry| std::mem::take(&mut entry.pieces))
        .map(Arc::new)
        .collect();
    // A function is found first by its name among the kept pieces, which an edit leaves every
    // reused function under. Only a name that misses, as after a rename or with nothing kept,
    // builds the index of every kept and stored piece by key, once per compile.
    let index: std::cell::OnceCell<FxHashMap<[u8; 32], &Arc<Piece>>> = std::cell::OnceCell::new();
    // The flag says the piece was found under its name among the kept ones, so the next kept
    // set already has it ([`KeptPieces::next`]).
    let find = |name: &str, key: &[u8; 32]| -> Option<(&Arc<Piece>, bool)> {
        kept.and_then(|kept| kept.piece(name))
            .filter(|piece| piece.key == *key)
            .map(|piece| (piece, true))
            .or_else(|| {
                index
                    .get_or_init(|| {
                        stored_pieces
                            .iter()
                            .chain(kept.into_iter().flat_map(|kept| kept.pieces.iter()))
                            .map(|piece| (piece.key, piece))
                            .collect()
                    })
                    .get(key)
                    .map(|piece| (*piece, false))
            })
    };
    let prior = kept.map_or(&stored, |kept| &kept.records);
    let no_layouts = nvs_codegen::pieces::Layouts::default();
    let layouts = kept.map_or(&no_layouts, |kept| &kept.layouts);
    // The source files this round lowered again, by the address of their last placed code: a
    // class whose rows reach one of them is built anew. One check per function, and a lookup
    // per function lowered now. The functions of no source file, the synthesized constructors
    // and the script frame, are lowered every round and left out: most of a program's classes
    // reach one of them, and their code rarely moves. Where it does, the check after placement
    // finds their file placed anew and the compile runs again with nothing shared.
    let lowered: FxHashSet<usize> = kept
        .filter(|_| share)
        .map(|kept| {
            program
                .functions
                .iter()
                .enumerate()
                .filter(|(_, function)| function.stub.is_none())
                .filter_map(|(index, _)| {
                    let file = file_of(program, index)?;
                    kept.placement.by_source.get(&Some(file)).copied()
                })
                .collect()
        })
        .unwrap_or_default();
    let stale = |at: usize| {
        kept.and_then(|kept| kept.class_files.get(at))
            .is_none_or(|files| files.iter().any(|file| lowered.contains(file)))
    };
    let sharing = keep.then(|| nvs_codegen::Sharing {
        table: kept
            .filter(|_| share)
            .and_then(|kept| kept.classes.as_deref()),
        digests: kept.map_or(&[][..], |kept| &kept.class_digests),
        stale: &stale,
    });
    drop(pieces);
    // A unit this process keeps is placed per source file, so its code reaches the program's
    // functions through the version's call table.
    let mut compiled = crate::steps::timed(crate::steps::Step::Codegen, || {
        nvs_codegen::compile_pieces_placed(
            program,
            &|name, key| find(name, key).is_some(),
            prior,
            layouts,
            keep,
            sharing.as_ref(),
        )
    })
    .map_err(|_| 0_usize)?;
    let pieces = crate::steps::start(crate::steps::Step::Pieces);
    // A function that was not emitted wrote none of its literals, so they come from the last
    // compile's: each file of the code kept, or the store's entries the hint named.
    let last: Vec<&LiteralPiece> = kept.map_or_else(
        || held.iter().flat_map(|entry| &entry.literals).collect(),
        |kept| kept.literals().collect(),
    );
    for literal in last {
        compiled
            .literals
            .entry(literal.digest)
            .or_insert_with(|| literal.clone());
    }
    let records = std::mem::take(&mut compiled.records);
    let done = compiled.compiled.len();
    // The descriptors the emit declared against: this compile builds each class once.
    let mut descriptors = compiled.descriptors.take().ok_or(done)?;
    if compiled.keys.len() != program.functions.len() {
        return Err(done);
    }
    // Each fresh piece is moved into the unit's list, never copied. Only its literals are read
    // from `compiled` after this.
    let mut fresh: Vec<Option<Piece>> = std::mem::take(&mut compiled.compiled)
        .into_iter()
        .map(Some)
        .collect();
    let slots: Vec<Option<usize>> = {
        let by_name: FxHashMap<&str, usize> = fresh
            .iter()
            .enumerate()
            .filter_map(|(at, piece)| Some((piece.as_ref()?.name.as_str(), at)))
            .collect();
        compiled
            .keys
            .iter()
            .map(|(name, _)| by_name.get(&**name).copied())
            .collect()
    };
    // Each function of this program by its name here, from this compile or from the store. A
    // reused piece kept under this name is shared. One kept or stored under another name is
    // copied under this program's name: its key is the same, and only the name moves.
    let mut owned: Vec<Arc<Piece>> = Vec::with_capacity(compiled.keys.len());
    // The address of each piece this compile built, so placement counts the others as reused.
    let mut built: FxHashSet<usize> = FxHashSet::default();
    // Each piece the kept set does not have under its name: the next kept set adds these alone.
    let mut added: Vec<Arc<Piece>> = Vec::new();
    for ((name, key), slot) in compiled.keys.iter().zip(slots) {
        let piece = match slot.and_then(|at| fresh.get_mut(at).and_then(Option::take)) {
            Some(piece) => {
                let piece = Arc::new(piece);
                built.insert(Arc::as_ptr(&piece).addr());
                if keep {
                    added.push(Arc::clone(&piece));
                }
                piece
            }
            None => {
                let (found, named) = find(name, key).ok_or(done)?;
                if named {
                    Arc::clone(found)
                } else if *found.name == **name {
                    if keep {
                        added.push(Arc::clone(found));
                    }
                    Arc::clone(found)
                } else {
                    nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Copied);
                    let piece = Arc::new(Piece {
                        name: name.to_string(),
                        key: found.key,
                        align: found.align,
                        bytes: Arc::clone(&found.bytes),
                        relocs: Arc::clone(&found.relocs),
                    });
                    if keep {
                        added.push(Arc::clone(&piece));
                    }
                    piece
                }
            }
        };
        owned.push(piece);
    }
    let functions: Vec<(usize, &str, &Arc<Piece>)> = program
        .functions
        .iter()
        .zip(&owned)
        .enumerate()
        .map(|(index, (function, piece))| (index, &*function.name, piece))
        .collect();
    let all: Vec<&Piece> = owned.iter().map(|piece| &**piece).collect();
    // Code placed per source file finds each file's literals as it places it, and a kept file
    // has its own, so only one mapping walks every function's relocations for them.
    let literals = if keep {
        Vec::new()
    } else {
        compiled.literals_for(&all)
    };
    let process = this_process(&descriptors);
    let resolve = |name: &str| process.resolve(name);
    drop(pieces);
    let (loaded, placement) = if keep {
        let prior = kept.map(|kept| &kept.placement);
        let moved = descriptors.moved_symbols(program, kept.map(|kept| &kept.symbols));
        let fixed = |name: &str| process.fixed(name);
        let is_built = |piece: &Piece| built.contains(&std::ptr::from_ref(piece).addr());
        let (loaded, placement) = place_files(
            program,
            functions,
            &compiled.literals,
            &resolve,
            &fixed,
            &is_built,
            (prior, moved.as_deref()),
        )
        .map_err(|_| done)?;
        (loaded, Some(placement))
    } else {
        let functions: Vec<(usize, &str, &Piece)> = functions
            .into_iter()
            .map(|(index, name, piece)| (index, name, &**piece))
            .collect();
        let loaded = place(program, &functions, &literals, &resolve).map_err(|_| done)?;
        (loaded, None)
    };
    drop(process);
    if let (Some(kept), Some(placement)) = (kept, &placement)
        && !kept.shared_still_placed(descriptors.shared_classes(), placement)
    {
        return Ok(None);
    }
    let placed = loaded.placed();
    let placed_files = loaded.placed_files();
    let code = loaded.code();
    // One mapping places every function, and code placed per source file places only the files
    // whose code moved, so a kept file's functions are not reused one by one.
    let reused = if keep {
        loaded.reused()
    } else {
        owned.len() - done
    };

    // Only placed code is stored, so the store never holds an entry this loader refuses.
    let ask = kept.is_none();
    let (pending, probed) = store_in.map_or((None, 0), |store| {
        let _pending = crate::steps::start(crate::steps::Step::Pending);
        prepare(store, program, &compiled, &records, &all, &mut known, ask)
    });
    let work = Work {
        emitted: compiled.emitted,
        compiled: done,
        reused,
        descriptors: descriptors.built(),
        placed,
        placed_files,
        code,
        shared: code - placed,
        written: pending.as_ref().map_or(0, |pending| pending.entries.len()),
        probed,
    };
    let provenance = if done == 0 {
        Provenance::Loaded
    } else {
        Provenance::Compiled
    };
    let copies = crate::steps::start(crate::steps::Step::Kept);
    let layouts = keep.then(|| descriptors.take_layouts());
    let digests = descriptors.take_class_digests();
    let shared = descriptors.shared_classes().to_vec();
    let symbols = if keep {
        descriptors.kept_symbols(program)
    } else {
        nvs_codegen::KeptSymbols::default()
    };
    drop(copies);
    let (unit, rows) = crate::steps::timed(crate::steps::Step::Bind, || {
        let prior = kept
            .and_then(|kept| kept.classes.as_deref())
            .and_then(nvs_runtime::ClassTable::descriptions)
            .map_or(&[][..], nvs_runtime::descriptions::Descriptions::classes);
        descriptors.into_unit_sharing(Box::new(loaded), prior)
    });
    let kept = layouts.map(|layouts| {
        let _kept = crate::steps::start(crate::steps::Step::Kept);
        let mut classes = KeptClasses::of(
            program,
            digests,
            unit.class_table().len(),
            &shared,
            rows,
            placement.as_ref(),
            kept,
        );
        classes.symbols = symbols;
        Kept::of(
            KeptPieces::next(kept.map(|kept| &kept.pieces), added, owned),
            known,
            records,
            layouts,
            placement.unwrap_or_default(),
            &unit,
            classes,
        )
    });
    // Freed here and not at the return, so the step times name what freeing costs.
    let free = crate::steps::start(crate::steps::Step::Free);
    drop(literals);
    drop(compiled);
    drop(index);
    drop(held);
    drop(free);
    Ok(Some(Built {
        unit,
        provenance,
        work,
        kept,
        pending,
    }))
}

/// What [`compile_and_store`] built: the unit, where its code came from, the work, the code to
/// keep, and the store writes it owes.
pub(crate) struct Built {
    pub(crate) unit: nvs_codegen::Unit,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "only the tests tell a loaded unit from a compiled one"
        )
    )]
    pub(crate) provenance: Provenance,
    pub(crate) work: Work,
    pub(crate) kept: Option<Kept>,
    pub(crate) pending: Option<Pending>,
}

/// The writes of each source file's entry this compile does not know, the list under the store's
/// key, and the hint, with how many entries it asked the disk about. Each entry it will write
/// joins `known`. With `ask`, an entry `known` lacks is first looked for on the disk, because a
/// process with no code kept knows only the hint's entries. `None` when an entry or the list
/// cannot be encoded, which writes nothing.
fn prepare(
    Store { cache, key, hint }: Store<'_>,
    program: &nvs_ir::Program,
    compiled: &nvs_codegen::pieces::Pieces,
    records: &nvs_codegen::pieces::Records,
    pieces: &[&Piece],
    known: &mut KnownEntries,
    ask: bool,
) -> (Option<Pending>, usize) {
    let mut files: Vec<Vec<&Piece>> = Vec::new();
    let mut by_file = FxHashMap::default();
    for (function, piece) in program.functions.iter().zip(pieces) {
        let file = function.stmt_spans.first().map(|span| span.file);
        let at = *by_file.entry(file).or_insert_with(|| {
            files.push(Vec::new());
            files.len() - 1
        });
        files[at].push(*piece);
    }
    let mut list = Vec::with_capacity(files.len());
    let mut entries = Vec::new();
    let mut probed = 0;
    for file in &files {
        let entry = entry_key(file.iter().map(|piece| &piece.key), cache.env());
        list.push(entry);
        if known.contains(&entry) {
            continue;
        }
        if ask {
            probed += 1;
            if nvs_diagnostics::work::stat(&cache.path(entry)).is_ok() {
                known.insert(entry);
                continue;
            }
        }
        let Some(payload) = encode_entry(file, &compiled.literals_for(file)) else {
            return (None, probed);
        };
        entries.push((entry, payload));
    }
    let Some(payload) = encode_list(&list) else {
        return (None, probed);
    };
    for (entry, _) in &entries {
        known.insert(*entry);
    }
    known.settle(&list);
    let pending = Pending {
        cache: cache.clone(),
        entries,
        key,
        list: payload,
        records: encode_records(records),
        hint,
    };
    (Some(pending), probed)
}

/// Every entry key a list among `payloads` names: what eviction keeps.
pub(crate) fn named_entries<'a>(payloads: impl IntoIterator<Item = &'a [u8]>) -> FxHashSet<Digest> {
    payloads
        .into_iter()
        .filter_map(decode_list)
        .flatten()
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    const A: &str = "<?nvs\nclass A {\n    public static function one(): string {\n        return \"uno\";\n    }\n}\n";
    const B: &str =
        "<?nvs\nclass B {\n    public static function two(): int {\n        return 2;\n    }\n}\n";
    const APP: &str = "<?nvs\nrequire './a.nvs';\nrequire './b.nvs';\necho A::one() . B::two();\n";

    /// A program's code records decode to what was encoded, with every kind of read, and a
    /// payload cut short decodes to nothing.
    #[test]
    fn code_records_round_trip() {
        use nvs_codegen::pieces::{Read, Record};
        let reads = vec![
            Read::Slot {
                class: "A".into(),
                field: "name".into(),
                slot: Some(2),
            },
            Read::Slot {
                class: "A".into(),
                field: "gone".into(),
                slot: None,
            },
            Read::Desc {
                class: "A".into(),
                declared: true,
            },
            Read::ShapeCodec {
                key: "shape".into(),
                defined: false,
            },
            Read::Conforming {
                base: "Base".into(),
                classes: vec!["A".into(), "B".into()],
            },
            Read::Static {
                class: "A".into(),
                name: "count".into(),
                slot: Some(7),
            },
            Read::ConstArray {
                key: "ab12".into(),
                slot: Some(3),
            },
            Read::Function {
                name: "A::one".into(),
                declared: true,
            },
        ];
        let mut records = nvs_codegen::pieces::Records::default();
        records.insert(
            "A::one".into(),
            Record {
                ir: [1; 32],
                key: [2; 32],
                reads: reads.into(),
            },
        );
        records.insert(
            "B::two".into(),
            Record {
                ir: [3; 32],
                key: [4; 32],
                reads: std::sync::Arc::new([]),
            },
        );
        let payload = encode_records(&records).expect("small records encode");
        assert_eq!(decode_records(&payload), Some(records));
        assert_eq!(decode_records(&payload[..payload.len() - 1]), None);
    }

    /// The program whose entry is `entry`, lowered whole.
    fn lowered(entry: &Path) -> nvs_ir::Program {
        let checked = crate::front_end(entry).expect("a program with no error diagnostics");
        nvs_ir::lower::lower_program_reusing(
            nvs_ir::lower::ENTRY_SCRIPT_LABEL,
            &checked.program_files(),
            &checked.exprs,
            &checked.interner,
            &checked.enums,
            &checked.layouts,
            nvs_ir::lower::Tests::Omit,
            None,
        )
        .expect("with nothing reusable, every file is lowered")
        .0
    }

    /// A function named `name` whose code is `bytes`, aligned to `align`.
    fn piece(name: &str, align: u64, relocs: Vec<PieceReloc>) -> Piece {
        Piece {
            name: name.to_owned(),
            key: [0; 32],
            align,
            bytes: vec![0; 16].into(),
            relocs: relocs.into(),
        }
    }

    /// `rule:http-server/a-jit-page-is-never-writable-and-executable-at-once` for placed code, read
    /// back from the OS: every function's page is executable and not writable, in one mapping and
    /// in one mapping per source file. `crates/nvs-codegen/tests/code_pages.rs` has the JIT's half.
    #[test]
    fn a_placed_page_is_executable_and_never_writable() {
        use region::Protection;
        let dir = nvs_repo::scratch_private("placed-page-protection");
        for (name, text) in [("a.nvs", A), ("b.nvs", B), ("app.nvs", APP)] {
            fs::write(dir.join(name), text).expect("a scratch directory of this test's own");
        }
        let program = lowered(&dir.join("app.nvs"));
        for per_file in [false, true] {
            let built = compile_and_store(&program, None, None, per_file)
                .unwrap_or_else(|done| panic!("the program placed, after {done} compiled"));
            for name in [nvs_ir::lower::ENTRY_SCRIPT_LABEL, "A::one", "B::two"] {
                let code = built
                    .unit
                    .raw_function(name)
                    .expect("the program defines the function");
                let page = region::query(code as *const u8)
                    .expect("the address is inside a mapping of this process");
                let protection = page.protection();
                assert!(
                    protection.contains(Protection::EXECUTE)
                        && !protection.contains(Protection::WRITE),
                    "`{name}`, per file {per_file}: {protection:?}"
                );
            }
        }
    }

    /// An alignment or an addend no compile writes is a miss, and never a panic:
    /// `rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`.
    #[test]
    fn a_stored_number_the_placer_cannot_use_is_a_miss() {
        let place = |second: Piece| {
            let first = piece("first", 16, Vec::new());
            map_code(&[("first", &first), ("second", &second)], &[], &mut |_| {
                Some(usize::MAX / 2)
            })
            .map(|_| ())
        };
        place(piece("second", 16, Vec::new())).expect("a plain function is placed");
        for align in [0, 3, 1 << 20, 1 << 63, u64::MAX] {
            assert_eq!(
                place(piece("second", align, Vec::new())),
                Err(Unloadable::Unreadable),
                "alignment {align}"
            );
        }
        for (addend, target) in [
            (i64::MIN, Target::Function("first".to_owned())),
            (i64::MAX, Target::Function("first".to_owned())),
            (i64::MIN, Target::Symbol("far".to_owned())),
            (i64::MAX, Target::Symbol("far".to_owned())),
        ] {
            let reloc = PieceReloc {
                offset: 0,
                kind: RelocKind::X86PcRel4,
                addend,
                target,
            };
            assert!(
                place(piece("second", 16, vec![reloc.clone()])).is_err(),
                "{reloc:?}"
            );
        }
    }

    /// Two versions of a program placed under `incremental`, one file edited between them: the
    /// second places that file alone and shares every other group's mapping with the first,
    /// while the first is still alive.
    #[test]
    fn place_files_shares_every_unchanged_files_mapping_between_two_versions() {
        let dir = nvs_repo::scratch_private("place-files-shared");
        for (name, text) in [("a.nvs", A), ("b.nvs", B), ("app.nvs", APP)] {
            fs::write(dir.join(name), text).expect("a scratch directory of this test's own");
        }
        let entry = dir.join("app.nvs");
        let first = compile_and_store(&lowered(&entry), None, None, true)
            .unwrap_or_else(|done| panic!("the first version placed, after {done} compiled"));
        let first_kept = first.kept.as_ref().expect("a kept compile keeps its code");
        assert_eq!(first.work.shared, 0, "nothing before it to share");

        fs::write(dir.join("a.nvs"), A.replace("uno", "une")).expect("the same file again");
        let second = compile_and_store(&lowered(&entry), None, Some(first_kept), true)
            .unwrap_or_else(|done| panic!("the second version placed, after {done} compiled"));
        let second_kept = second.kept.as_ref().expect("a kept compile keeps its code");

        let before: Vec<&Arc<FileCode>> = first_kept.placement.files.values().collect();
        let (shared, placed): (Vec<_>, Vec<_>) = second_kept
            .placement
            .files
            .values()
            .partition(|code| before.iter().any(|old| Arc::ptr_eq(old, code)));
        // The code the compiler adds with no source file of its own is a group too.
        assert_eq!(placed.len(), 1, "`a.nvs` alone is placed again");
        assert!(
            shared.len() >= 2,
            "`b.nvs` and `app.nvs` are shared with the first version"
        );
        // A class whose file was not placed again shares its descriptor with the first version.
        let desc = |unit: &nvs_codegen::Unit, class: &str| {
            let table = unit.class_table();
            let id = table.id_of(class).expect("the program declares the class");
            Arc::clone(
                table
                    .class_handle(id.index())
                    .expect("the id is the table's"),
            )
        };
        assert!(
            !Arc::ptr_eq(&desc(&first.unit, "A"), &desc(&second.unit, "A")),
            "`A`'s file was lowered again, so its descriptor is built anew"
        );
        let shared_bytes: usize = shared.iter().map(|code| code.len()).sum();
        assert_eq!(second.work.shared, shared_bytes, "{:?}", second.work);
        assert_eq!(
            second.work.shared + second.work.placed,
            second.work.code,
            "{:?}",
            second.work
        );
    }

    /// A body edit of `a.nvs`, with every other file's functions reused from the first
    /// version as the lowering reuses them: `B`'s descriptor is the first version's, at the
    /// same address, and `A`'s is built anew. The second unit still runs `B::two`.
    #[test]
    fn a_class_whose_files_were_not_placed_again_shares_its_descriptor() {
        let dir = nvs_repo::scratch_private("share-class-descriptor");
        for (name, text) in [("a.nvs", A), ("b.nvs", B), ("app.nvs", APP)] {
            fs::write(dir.join(name), text).expect("a scratch directory of this test's own");
        }
        let entry = dir.join("app.nvs");
        let first = compile_and_store(&lowered(&entry), None, None, true)
            .unwrap_or_else(|done| panic!("the first version placed, after {done} compiled"));
        let first_kept = first.kept.as_ref().expect("a kept compile keeps its code");

        fs::write(dir.join("a.nvs"), A.replace("uno", "une")).expect("the same file again");
        let mut program = lowered(&entry);
        let edited = (0..program.functions.len())
            .find(|at| &*program.functions[*at].name == "A::one")
            .and_then(|at| file_of(&program, at));
        for at in 0..program.functions.len() {
            if file_of(&program, at) == edited {
                continue;
            }
            let ir = first_kept
                .records
                .get(&*program.functions[at].name)
                .map(|record| record.ir);
            if let Some(stub) = ir.and_then(|ir| program.stub(at, ir)) {
                program.functions[at] = stub;
            }
        }
        let second = compile_and_store(&program, None, Some(first_kept), true)
            .unwrap_or_else(|done| panic!("the second version placed, after {done} compiled"));

        let desc = |unit: &nvs_codegen::Unit, class: &str| {
            let table = unit.class_table();
            let id = table.id_of(class).expect("the program declares the class");
            Arc::clone(
                table
                    .class_handle(id.index())
                    .expect("the id is the table's"),
            )
        };
        assert!(
            Arc::ptr_eq(&desc(&first.unit, "B"), &desc(&second.unit, "B")),
            "`B`'s file was not placed again, so its descriptor is shared"
        );
        assert!(
            !Arc::ptr_eq(&desc(&first.unit, "A"), &desc(&second.unit, "A")),
            "`A`'s file was placed again, so its descriptor is built anew"
        );
        let two = desc(&second.unit, "B").method("two");
        let runs = second
            .unit
            .raw_function("B::two")
            .map(|code| code as *const u8);
        assert_eq!(
            two, runs,
            "the shared row is the address the second unit runs"
        );
    }
}
