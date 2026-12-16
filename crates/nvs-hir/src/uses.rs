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
//! `App\Status::Draft` for an enum case. Eight names are reads no declaration
//! has: `App\User::@` is the package and the features of the class's file
//! ([`Uses::file_of`]), `App\User::$` is the class's list of properties, `App\User::*` its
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
//! # What it costs
//!
//! Nothing for a check that does not record: [`Uses::off`] stores nothing,
//! and every caller checks [`Uses::is_on`] before it builds a name. `nvs check`
//! and every compile record nothing. A recording check keeps one string per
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
#[derive(Clone, Debug, Default)]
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
}
