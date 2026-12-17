//! What one file's check looked up: each declaration it found, and each name
//! it looked for and did not find.
//!
//! The language server reads these two sets to decide which files an edit
//! can reach (`rule:ide/the-index-is-incremental-and-persistent`). A file
//! whose sets name nothing an edit changed keeps its checked output.
//!
//! # The names
//!
//! A name is written the way the server's index writes a symbol: `App\User`
//! for a class, interface, enum or alias, `App\User::greet` for a method,
//! `App\User::$name` for a property, `App\User::LIMIT` for a constant and
//! `App\Status::Draft` for an enum case. Nine names are reads no declaration
//! has: `App\User::@` is the package and the features of the class's file
//! ([`Uses::file_of`]), `App\User::~` the whole text of that file
//! ([`Uses::text_of`]), `App\User::$` is the class's list of properties, `App\User::*` its
//! list of members ([`Uses::members`]), `App\User::<` every class at or below
//! `App\User` ([`Uses::below`]), `App\User::<greet` which of those classes
//! declare `greet` ([`Uses::below_member`]), `::<` every class the
//! program declares ([`Uses::every_class`]), `App::\<` every class
//! declared in the namespace `App` or one below it ([`Uses::namespace`]),
//! and `::#` the attributes on every method ([`Uses::method_attributes`]).
//!
//! - **A use** names the declaration a lookup found. A member found on a
//!   parent is the parent's member, `App\Base::greet`.
//! - **A miss** names what a lookup looked for. A member is missed on the
//!   class it was looked up on, `App\User::greet`, and on no other class: a
//!   member added to any class above it reaches the miss through the class
//!   graph. A member found on a parent of the class it was looked up on is
//!   also a miss on that class, because a member added between the two would
//!   be found first. A member looked up on a value of unknown type is
//!   `::greet`, and a class name that resolves to nothing is the name the
//!   lookup resolved it to.
//!
//! # Who records
//!
//! The tables record their own reads. While the walk of one file records
//! ([`start_recording`]), every public read of the [`crate::ClassGraph`], of
//! the [`crate::SymbolTable`], of the [`crate::aliases::AliasTable`] and of
//! `nvs_types`' signature, enum, test code, deprecation and attribute tables
//! that answers about a declaration adds it to the file's set
//! ([`record_read`]): a lookup of
//! one name records its header ([`Uses::class`]), and a view of the whole table
//! records [`Uses::every_class`]. So a checker that reads a table directly
//! records what it read, and no caller has to remember to. The walks in
//! [`crate::hierarchy`] read the graph's own map, so a walk does not record
//! every class it passes: its caller records the read its answer depends on.
//! The test `every_public_read_of_a_table_records` below, and its sibling in
//! `nvs_types` over that crate's tables, fail on a read that does not record
//! and has no reason not to.
//!
//! # What it costs
//!
//! Nothing for a check that does not record: [`Uses::off`] stores nothing,
//! and every caller checks [`Uses::is_on`] before it builds a name. `nvs check`
//! and every compile record nothing. A read of a table that records its reads
//! costs one thread-local read and one compare all the same ([`record_read`]). A recording check keeps one string per
//! distinct name per file, for as long as the check's output is kept. Each
//! name is an `Arc<str>`, so a copy of a set shares its names. **What it
//! spends:** a 16-byte reference-count header per name.
//!
//! A file's check fills its two sets in its thread's spare tables
//! ([`Uses::recording_in_spare`]) and keeps one exact copy of each
//! ([`Uses::settle`]), so a set grows in place and the output allocates once
//! per set. **What it spends:** per thread that checks, two tables of at most
//! [`SPARE_NAMES`] names each, until the thread ends or a language server's
//! long idle frees them ([`free_spares`]).
//!
//! A joined name, `Owner::member`, is made once per thread and shared by
//! every file that thread checks and records it ([`SHARED_NAMES`]), so a name
//! a hundred files read is one allocation, not a hundred. **What it spends:**
//! per thread that checks, one table of at most [`SHARED_NAMES`] names, which
//! starts again when full, and is freed with the spare tables.

use std::cell::RefCell;
use std::sync::Arc;

use nvs_diagnostics::SourceId;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::QName;

/// The most names a spare table keeps room for. A file that names more
/// gives its room back to the allocator, not to the thread.
pub const SPARE_NAMES: usize = 4096;

/// One set's table of names.
type Names = FxHashSet<Arc<str>>;

/// The most joined names a thread shares between the files it checks. A
/// thread that has made more starts its table again.
pub const SHARED_NAMES: usize = 16_384;

thread_local! {
    /// The emptied `used` and `missed` tables the last settled set gave back.
    static SPARE: RefCell<(Names, Names)> = RefCell::new((Names::default(), Names::default()));
    /// Every `Owner::member` name this thread's checks joined, so the next
    /// file that records the same name shares its text ([`insert_member`]).
    static SHARED: RefCell<Names> = RefCell::new(Names::default());
}

/// The names one file's check found and failed to find.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Uses {
    on: bool,
    used: FxHashSet<Arc<str>>,
    missed: FxHashSet<Arc<str>>,
}

impl Uses {
    /// A set that records nothing. Every `record` call on it returns at once.
    #[must_use]
    pub fn off() -> Self {
        Self::default()
    }

    /// An empty set that records.
    #[must_use]
    pub fn recording() -> Self {
        Self {
            on: true,
            ..Self::default()
        }
    }

    /// An empty set that records into its thread's spare tables. Call
    /// [`settle`](Self::settle) once it is filled, to keep exact copies and
    /// give the room back.
    #[must_use]
    pub fn recording_in_spare() -> Self {
        let (used, missed) = SPARE.with(|spare| std::mem::take(&mut *spare.borrow_mut()));
        Self {
            on: true,
            used,
            missed,
        }
    }

    /// Moves each set's names into a table of exactly their room, and gives
    /// the old tables to the thread's spare, emptied. A set with no name
    /// allocates nothing.
    pub fn settle(&mut self) {
        let used = exact_copy(&mut self.used);
        let missed = exact_copy(&mut self.missed);
        let room_used = std::mem::replace(&mut self.used, used);
        let room_missed = std::mem::replace(&mut self.missed, missed);
        SPARE.with(|spare| {
            let (spare_used, spare_missed) = &mut *spare.borrow_mut();
            for (room, slot) in [(room_used, spare_used), (room_missed, spare_missed)] {
                if room.capacity() <= SPARE_NAMES && room.capacity() > slot.capacity() {
                    *slot = room;
                }
            }
        });
    }

    /// Whether the set has no name, found or missed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.used.is_empty() && self.missed.is_empty()
    }

    /// Whether this set records.
    #[must_use]
    pub const fn is_on(&self) -> bool {
        self.on
    }

    /// Whether it records, the names it found and the names it failed to
    /// find: every field, which a record of a check output writes
    /// (`nvs_types::record`).
    #[must_use]
    pub const fn parts(&self) -> (bool, &FxHashSet<Arc<str>>, &FxHashSet<Arc<str>>) {
        let Self { on, used, missed } = self;
        (*on, used, missed)
    }

    /// The set [`parts`](Self::parts) gave.
    #[must_use]
    pub const fn from_parts(
        on: bool,
        used: FxHashSet<Arc<str>>,
        missed: FxHashSet<Arc<str>>,
    ) -> Self {
        Self { on, used, missed }
    }

    /// Records a use of the class, interface, enum or alias `name`. The set
    /// shares the name's own text, so a use copies nothing.
    pub fn class(&mut self, name: &QName) {
        if self.on && !self.used.contains(name.as_str()) {
            self.used.insert(name.shared());
        }
    }

    /// [`Self::class`] for the text of a name. A name another file on this
    /// thread recorded is shared from [`SHARED`], as a member's is, so the text
    /// is copied once per thread, not once per file that reads it.
    pub fn class_text(&mut self, name: &str) {
        if self.on && !self.used.contains(name) {
            self.used.insert(shared_name(name));
        }
    }

    /// Records a use of `owner`'s member `member`, written as its source
    /// writes it: `greet`, `$name`, `LIMIT` or `Draft`.
    pub fn member(&mut self, owner: &QName, member: &str) {
        if self.on {
            insert_member(&mut self.used, owner.as_str(), member);
        }
    }

    /// Records a use of the member `symbol`, already written as `Owner::name`.
    /// The set shares the symbol, so a use copies nothing.
    pub fn member_symbol(&mut self, symbol: &Arc<str>) {
        if self.on && !self.used.contains(symbol) {
            self.used.insert(Arc::clone(symbol));
        }
    }

    /// Records a use of `owner`'s list of properties, in order, as a derived
    /// codec reads it. Its name is `Owner::$`, which no property has.
    pub fn properties(&mut self, owner: &QName) {
        self.member(owner, "$");
    }

    /// Records a read of every class at or below `owner`: which classes
    /// extend or implement it at any depth, and the header of each of them
    /// and of each class above them. A check that answers "which classes are
    /// there" from classes `owner` cannot name records it. Its name is
    /// `Owner::<`, which no member has.
    pub fn below(&mut self, owner: &QName) {
        self.member(owner, "<");
    }

    /// Records a read of which classes at or below `owner`, or above one of
    /// them, declare the method or constant `member`, and whether each
    /// declaration has a body. A check that answers "which body runs" for
    /// `member` records it beside [`below`](Self::below). Its name is
    /// `Owner::<member`, which no member has.
    pub fn below_member(&mut self, owner: &QName, member: &str) {
        if self.on {
            crate::qname::with_joined(["<", member].into_iter(), |read| {
                insert_member(&mut self.used, owner.as_str(), read);
            });
        }
    }

    /// Records a read of `owner`'s own list of members: the name and kind
    /// of each. Its name is `Owner::*`, which no member has.
    pub fn members(&mut self, owner: &QName) {
        self.member(owner, "*");
    }

    /// Records a read of every class the program declares, as a query for
    /// every class reads it. Its name is `::<`, which no member has.
    pub fn every_class(&mut self) {
        if self.on {
            insert_member(&mut self.used, "", "<");
        }
    }

    /// Records a read of the package and the features of the file that
    /// declares `owner`, which another file's `autoload` line and the
    /// package layout decide, and its text never says. Its name is
    /// `Owner::@`, which no member has.
    pub fn file_of(&mut self, owner: &QName) {
        self.member(owner, "@");
    }

    /// Records a read of the whole text of the file that declares `owner`.
    /// A check output that keeps a position in that file records it: no row
    /// has a position, so an edit that moves only whitespace moves no row,
    /// and still moves the position. Its name is `Owner::~`, which no member
    /// has.
    pub fn text_of(&mut self, owner: &QName) {
        self.member(owner, "~");
    }

    /// Records a read of the attributes written on every method the program
    /// declares, and of the `use` lines of each file that has such a method,
    /// under which those attributes are named. A check that answers "which
    /// methods carry this attribute" records it. Its name is `::#`, which no
    /// member has.
    pub fn method_attributes(&mut self) {
        if self.on {
            insert_member(&mut self.used, "", "#");
        }
    }

    /// Records a read of the attributes written on `owner` and on each of its
    /// own members, and of the `use` lines they are named under. A check that
    /// answers "which members of this class carry an attribute" records it,
    /// because a member that has none yet is a name it never looked up. Its
    /// name is `Owner::#`, which no member has.
    pub fn attributes(&mut self, owner: &QName) {
        self.member(owner, "#");
    }

    /// Records a read of which classes are declared in the namespace
    /// `namespace` or in one below it, and the header of each. A check that
    /// answers "which classes does this namespace have" records it. Its name
    /// is `Namespace::\<`, which no member has.
    pub fn namespace(&mut self, namespace: &str) {
        if self.on {
            insert_member(&mut self.used, namespace, "\\<");
        }
    }

    /// Records a member found on `owner` and looked up on `receiver`. When
    /// the two differ, the lookup also missed the member on `receiver`.
    pub fn member_through(&mut self, receiver: &QName, owner: &QName, member: &str) {
        if self.on {
            self.member(owner, member);
            if receiver != owner {
                self.missed_member(Some(receiver), member);
            }
        }
    }

    /// Records a class name that resolved to `name` and to nothing declared.
    pub fn missed_class(&mut self, name: &QName) {
        if self.on && !self.missed.contains(name.as_str()) {
            self.missed.insert(name.shared());
        }
    }

    /// Records a member looked up on `receiver` and not found, or on a value
    /// of unknown type when `receiver` is `None`.
    pub fn missed_member(&mut self, receiver: Option<&QName>, member: &str) {
        if self.on {
            let owner = receiver.map_or("", QName::as_str);
            insert_member(&mut self.missed, owner, member);
        }
    }

    /// Adds every name of `other` to this set, whether or not this set records.
    pub fn absorb(&mut self, other: Self) {
        self.used.extend(other.used);
        self.missed.extend(other.missed);
    }

    /// Adds every name of `other` to this set. A name is shared, never
    /// copied, and an empty side takes a copy of `other`'s table whole.
    pub fn absorb_from(&mut self, other: &Self) {
        for (mine, theirs) in [
            (&mut self.used, &other.used),
            (&mut self.missed, &other.missed),
        ] {
            // A clone makes a table of `theirs`' own room, so an empty side
            // with room enough keeps its room and inserts each name instead.
            if mine.is_empty() && mine.capacity() < theirs.len() {
                mine.clone_from(theirs);
                continue;
            }
            for name in theirs {
                if !mine.contains(name) {
                    mine.insert(name.clone());
                }
            }
        }
    }

    /// Every name a lookup found, in no order.
    pub fn used(&self) -> impl Iterator<Item = &str> {
        self.used.iter().map(AsRef::as_ref)
    }

    /// Every name a lookup looked for and did not find, in no order.
    pub fn missed(&self) -> impl Iterator<Item = &str> {
        self.missed.iter().map(AsRef::as_ref)
    }

    /// The names a lookup found, sorted, for a test or a key.
    #[must_use]
    pub fn used_sorted(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self.used().collect();
        out.sort_unstable();
        out
    }

    /// The names a lookup did not find, sorted, for a test or a key.
    #[must_use]
    pub fn missed_sorted(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self.missed().collect();
        out.sort_unstable();
        out
    }
}

/// A table a file's check reads, each of which records its own reads while
/// the walk of one file records ([`start_recording`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Table {
    /// `nvs_types`' table of every declaration's signatures.
    Signatures,
    /// The [`crate::ClassGraph`], each class's `extends` and `implements`.
    Graph,
    /// The [`crate::SymbolTable`], each declared name and its kind.
    Symbols,
    /// The [`crate::aliases::AliasTable`], each `type` alias and `attribute`
    /// declaration.
    Aliases,
    /// `nvs_types`' table of every enum's backing type and case values.
    Enums,
    /// `nvs_types`' table of every method that is test code and every
    /// `#[TestOnly]` type.
    TestCode,
    /// `nvs_types`' table of every declaration that carries
    /// `#[Core\Deprecated]`.
    Deprecations,
    /// `nvs_types`' table of every attribute written on a class and on its
    /// members, which `Core\Attributes` retrievals read.
    Attributes,
}

/// How many kinds of [`Table`] record.
const TABLES: usize = 8;

/// The reads of the file whose walk records on this thread, and the address
/// of each [`Table`] they are recorded for, `0` where none is.
///
/// It lives with the thread and not in a table, because the language
/// server's workers read one set of tables at once, and each records the
/// reads of its own walk. A read of another instance of a table on the same
/// thread records nothing, as a read of a table no walk reads.
struct Recorder {
    tables: std::cell::Cell<[usize; TABLES]>,
    uses: RefCell<Option<Uses>>,
}

thread_local! {
    static RECORDER: Recorder = const {
        Recorder {
            tables: std::cell::Cell::new([0; TABLES]),
            uses: RefCell::new(None),
        }
    };
}

/// The address that names `table` to the recorder.
#[must_use]
pub fn address<T>(table: &T) -> usize {
    std::ptr::from_ref(table).addr()
}

/// Starts recording, on this thread, every read of `module`'s class graph,
/// symbol table and alias table, and of each of `nvs_types`' tables at the
/// address `tables` gives it, for the walk of one file. `tables` names the
/// signature table, which [`stop_recording`] is asked with, and a kind it
/// does not name records nothing. A recording already started on this
/// thread is dropped.
pub fn start_recording(module: &crate::Module, tables: impl IntoIterator<Item = (Table, usize)>) {
    let mut armed = [0; TABLES];
    armed[Table::Graph as usize] = address(&module.graph);
    armed[Table::Symbols as usize] = address(&module.symbols);
    armed[Table::Aliases as usize] = address(&module.aliases);
    for (kind, at) in tables {
        armed[kind as usize] = at;
    }
    RECORDER.with(|recorder| {
        recorder.tables.set(armed);
        *recorder.uses.borrow_mut() = Some(Uses::recording());
    });
}

/// Stops recording, and returns what was read since [`start_recording`], or
/// `None` when this thread records for no signature table at `signatures`.
pub fn stop_recording(signatures: usize) -> Option<Uses> {
    RECORDER.with(|recorder| {
        if recorder.tables.get()[Table::Signatures as usize] != signatures {
            return None;
        }
        recorder.tables.set([0; TABLES]);
        recorder.uses.borrow_mut().take()
    })
}

/// Runs `record` on the reads this thread records, when `table` is the
/// instance of `kind` they are recorded for, and returns `None` otherwise.
/// `record` must not read a recording table itself.
///
/// **Cost:** one thread-local read and one compare per read of a table,
/// recording or not, and nothing kept where nothing records.
pub fn record_read<T, R>(kind: Table, table: &T, record: impl FnOnce(&mut Uses) -> R) -> Option<R> {
    let me = address(table);
    RECORDER.with(|recorder| {
        if recorder.tables.get()[kind as usize] != me {
            return None;
        }
        recorder.uses.borrow_mut().as_mut().map(record)
    })
}

/// Runs `build` with this thread's recording paused, and starts it again
/// after. A cache that one file's walk builds and every file reads records
/// what it read at each read, so its build records nothing into the file
/// that happened to build it.
pub fn unrecorded<R>(build: impl FnOnce() -> R) -> R {
    /// Starts the paused recording again, also when `build` panics.
    struct Resume([usize; TABLES]);
    impl Drop for Resume {
        fn drop(&mut self) {
            RECORDER.with(|recorder| recorder.tables.set(self.0));
        }
    }
    let _resume = Resume(RECORDER.with(|recorder| recorder.tables.replace([0; TABLES])));
    build()
}

/// Frees this thread's spare `used` and `missed` tables. A language server
/// calls it at its long idle, through `nvs_types::free_thread_spares`, so its
/// live heap at rest does not depend on which files it checked last.
pub fn free_spares() {
    SPARE.with(|spare| *spare.borrow_mut() = (Names::default(), Names::default()));
    SHARED.with(|shared| *shared.borrow_mut() = Names::default());
}

/// A table of exactly `set`'s names, which leaves `set` empty with its room.
fn exact_copy(set: &mut FxHashSet<Arc<str>>) -> FxHashSet<Arc<str>> {
    let mut exact = FxHashSet::with_capacity_and_hasher(set.len(), Default::default());
    exact.extend(set.drain());
    exact
}

/// Adds `owner::member` to `set` unless it is there. The key is joined on the
/// stack, so a name already recorded allocates nothing. A name another file
/// on this thread recorded is shared from [`SHARED`], so each name is
/// allocated once per thread, not once per file that reads it.
fn insert_member(set: &mut FxHashSet<Arc<str>>, owner: &str, member: &str) {
    crate::qname::with_joined([owner, "::", member].into_iter(), |key| {
        if !set.contains(key) {
            set.insert(shared_name(key));
        }
    });
}

/// `key` as a string [`SHARED`] shares, made and kept there on its first use.
/// The index's member names go through it too, so a name the check recorded
/// and the index posts is one allocation.
pub fn shared_name(key: &str) -> Arc<str> {
    SHARED.with(|shared| {
        let mut shared = shared.borrow_mut();
        if let Some(name) = shared.get(key) {
            return Arc::clone(name);
        }
        if shared.len() >= SHARED_NAMES {
            shared.clear();
        }
        let name: Arc<str> = key.into();
        shared.insert(Arc::clone(&name));
        name
    })
}

/// One [`Uses`] per file, for a pass that checks several files at once, such
/// as the class graph's `extends` and `implements` links. A record goes to the
/// file whose code made the lookup.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileUses {
    on: bool,
    files: FxHashMap<SourceId, Uses>,
    /// The set [`Self::at`] gives when nothing records. It stays empty.
    off: Uses,
}

impl FileUses {
    /// A map that records nothing.
    #[must_use]
    pub fn off() -> Self {
        Self::default()
    }

    /// An empty map that records.
    #[must_use]
    pub fn recording() -> Self {
        Self {
            on: true,
            ..Self::default()
        }
    }

    /// Whether this map records.
    #[must_use]
    pub const fn is_on(&self) -> bool {
        self.on
    }

    /// The set of `file`, made on first use. When nothing records, a set that
    /// records nothing.
    pub fn at(&mut self, file: SourceId) -> &mut Uses {
        if !self.on {
            return &mut self.off;
        }
        self.files.entry(file).or_insert_with(Uses::recording)
    }

    /// The set of `file`, if a lookup in it recorded anything.
    #[must_use]
    pub fn get(&self, file: SourceId) -> Option<&Uses> {
        self.files.get(&file)
    }

    /// Makes `uses` the set of `file`, in place of what it recorded. A map
    /// that records nothing stays empty.
    pub fn replace(&mut self, file: SourceId, uses: Uses) {
        if self.on {
            self.files.insert(file, uses);
        }
    }

    /// Adds every set of `other` to this map's set of the same file.
    pub fn absorb(&mut self, other: Self) {
        for (file, uses) in other.files {
            self.files
                .entry(file)
                .or_insert_with(Uses::recording)
                .absorb(uses);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_that_is_off_records_nothing() {
        let mut uses = Uses::off();
        uses.class(&QName::parse("App\\User"));
        uses.missed_member(None, "greet");
        assert!(uses.used_sorted().is_empty());
        assert!(uses.missed_sorted().is_empty());
    }

    #[test]
    fn a_member_found_on_a_parent_is_a_miss_on_the_receiver() {
        let mut uses = Uses::recording();
        let (child, base) = (QName::parse("App\\Child"), QName::parse("App\\Base"));
        uses.member_through(&child, &base, "greet");
        uses.member_through(&base, &base, "$name");
        uses.missed_member(None, "LIMIT");
        assert_eq!(uses.used_sorted(), ["App\\Base::$name", "App\\Base::greet"]);
        assert_eq!(uses.missed_sorted(), ["::LIMIT", "App\\Child::greet"]);
    }

    /// A module whose graph has `Shop\Child extends Shop\Base`.
    fn module() -> crate::Module {
        let mut module = crate::Module::default();
        let links = |extends: &[&str]| crate::ClassLinks {
            extends: extends.iter().map(|name| QName::parse(name)).collect(),
            implements: Vec::new(),
            concrete: true,
        };
        module
            .graph
            .insert(QName::parse("Shop\\Child"), links(&["Shop\\Base"]));
        module.graph.insert(QName::parse("Shop\\Base"), links(&[]));
        module
    }

    #[test]
    fn a_read_of_an_armed_table_records_and_a_walk_records_nothing() {
        let module = module();
        let other = crate::Module::default();
        let signatures = 1;
        start_recording(
            &module,
            [(Table::Signatures, signatures), (Table::Enums, 2)],
        );
        let child = QName::parse("Shop\\Child");
        assert!(module.graph.get(&child).is_some());
        assert!(module.symbols.get_text("Shop\\Missing").is_none());
        let _ = module.symbols.get(&QName::parse("Core\\Str"));
        let _ = module.aliases.get_member(&child, "Money");
        // Another instance of the table, the walks and the name of a text record nothing.
        let _ = other.graph.get(&QName::parse("Blog\\Post"));
        assert!(crate::hierarchy::implements_interface_named(
            &child,
            "Shop\\Base",
            &module.graph
        ));
        let _ = module.symbols.name_of("Blog\\Page");
        let paused = unrecorded(|| module.graph.get(&QName::parse("Blog\\Draft")).is_none());
        assert!(paused);
        let uses = stop_recording(signatures).expect("this thread records");
        assert_eq!(
            uses.used_sorted(),
            ["Shop\\Child", "Shop\\Child::Money", "Shop\\Missing"]
        );
        assert!(stop_recording(signatures).is_none(), "it stopped");
    }

    use crate::read_guard::{Guarded, failures, reads};

    /// The tables whose public reads record, by file.
    const TABLES_READ: [Guarded; 3] = [
        Guarded {
            file: "hierarchy.rs",
            table: "ClassGraph",
            heads: &["impl ClassGraph {"],
            every_method: false,
        },
        Guarded {
            file: "symbol.rs",
            table: "SymbolTable",
            heads: &["impl SymbolTable {"],
            every_method: false,
        },
        Guarded {
            file: "aliases.rs",
            table: "AliasTable",
            heads: &["impl AliasTable {"],
            every_method: false,
        },
    ];

    /// The public methods of a table that record no read, each with its
    /// reason.
    const UNRECORDED: [(&str, &str, &str); 15] = [
        ("ClassGraph", "insert", "a write, which no walk makes"),
        (
            "SymbolTable",
            "set_decl_span",
            "a write, which no walk makes",
        ),
        ("SymbolTable", "new", "makes an empty table"),
        ("SymbolTable", "declare", "a write, which no walk makes"),
        (
            "SymbolTable",
            "name_of",
            "the name has the same text whether or not it is declared",
        ),
        (
            "SymbolTable",
            "joined_name",
            "the name has the same text whether or not it is declared",
        ),
        (
            "SymbolTable",
            "declared_name",
            "the name has the same text whether or not it is declared",
        ),
        (
            "SymbolTable",
            "declare_extension",
            "a write, which no walk makes",
        ),
        (
            "SymbolTable",
            "is_extension",
            "the loaded extension set is part of every file's key",
        ),
        (
            "SymbolTable",
            "is_extension_text",
            "the loaded extension set is part of every file's key",
        ),
        (
            "SymbolTable",
            "note_unresolved_import",
            "a write, which no walk makes",
        ),
        ("SymbolTable", "note_added", "a write, which no walk makes"),
        (
            "SymbolTable",
            "named_in",
            "its caller records the read of the file's whole text it names",
        ),
        ("AliasTable", "new", "makes an empty table"),
        (
            "AliasTable",
            "site",
            "its span is a node of an expansion a recorded lookup returned",
        ),
    ];

    /// A checker that reads a table without recording it keeps a stale
    /// answer in a stored output. So every public read of a table records,
    /// or is on [`UNRECORDED`] with its reason.
    #[test]
    fn every_public_read_of_a_table_records() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let found = failures(&root, &TABLES_READ, &[], &UNRECORDED);
        assert!(
            found.is_empty(),
            "record each read with `record_read`, or list the method with its reason:\n{}",
            found.join("\n")
        );
    }

    #[test]
    fn a_read_that_records_is_found_through_a_helper_and_one_that_does_not_is_not() {
        let text = "\
impl Table {
    pub fn get(&self, q: &QName) -> Option<&Row> {
        self.note(q);
        self.rows.get(q)
    }

    pub fn find(&self, q: &QName) -> Option<&Row> {
        self.rows.get(q) // self.note(q)
    }

    pub fn first(&self) -> Option<&Row> {
        self.get(&FIRST)
    }

    fn note(&self, q: &QName) {
        record_read(Table::Graph, self, |uses| uses.class(q));
    }
}
";
        let read = reads(text, &["impl Table {"], &[]);
        let records = |name: &str| {
            read.iter()
                .find(|(found, _, _)| found == name)
                .map(|(_, _, records)| *records)
        };
        assert_eq!(records("get"), Some(true), "through a helper");
        assert_eq!(records("first"), Some(true), "through a recording read");
        assert_eq!(records("find"), Some(false), "a comment is not a call");
        assert_eq!(records("note"), Some(true));
    }

    #[test]
    fn a_crate_visible_read_in_a_second_impl_block_is_found_and_a_named_call_records() {
        let text = "\
impl Table {
    pub fn get(&self, q: &QName) -> Option<&Row> {
        self.rows.get(q)
    }
}

impl Table {
    pub(crate) fn find(&self, q: &QName) -> Option<&Row> {
        self.rows.get(q)
    }

    fn walk(&self, q: &QName) -> Option<&Row> {
        signatures.note_lookup(q, None, \"\", \"m\");
        self.rows.get(q)
    }
}
";
        let read = reads(text, &["impl Table {"], &[".note_lookup("]);
        assert_eq!(
            read,
            [
                ("get".to_owned(), true, false),
                ("find".to_owned(), true, false),
                ("walk".to_owned(), false, true),
            ]
        );
    }
}
