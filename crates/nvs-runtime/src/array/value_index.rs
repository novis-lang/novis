//! The value index `Core\Arr::contains` and `Core\Arr::keyOf` search through:
//! `rule:types/a-searched-array-keeps-a-value-index`.
//!
//! An array's header keeps a [`Search`] beside its table. The first search of
//! an array scans its entries and counts itself in [`Search::Counting`]. A
//! second search of the same unchanged array builds a [`ValueIndex`] and looks
//! the value up, and every later search until a write is one lookup. The rule
//! is deterministic: the same program with the same input does the same work.
//!
//! **Every write but an append drops it.** [`super::ArrayHeader::table_mut`] is
//! the one way to write the table, and it resets the search count through
//! [`written`]. An append adds its value to the index instead ([`appended`]),
//! so a loop that appends what it has not seen yet stays linear. A copy made by
//! copy-on-write starts with a new header, and so with no index.
//!
//! **A write-heavy array stops being indexed.** Where a write drops an index
//! that was built, the next build waits for twice as many searches as the last
//! one did: 2, 4, 8, up to [`LONGEST_WAIT`]. So a loop of one write and two
//! searches builds one index, not one per round. The wait lives in the search
//! state's spare bytes, so the header does not grow. An array that is never
//! written after a build keeps its index, and one never written at all is
//! indexed at its second search.
//!
//! **An array that has a float past 2^53 is scanned until its next write.**
//! Identity is not transitive there: the float `2^60` is identical to the
//! `int` it is and to the `decimal` it prints as, and those two are not
//! identical to each other. The index enters a value only where no earlier
//! identical value is entered, so it could skip the float and miss it for the
//! other two. [`ValueIndex::enter`] refuses such a float, and the search state
//! becomes [`Search::Scanned`]. Every other number is transitive under
//! identity, so an `int` or a `decimal` past 2^53 is indexed as any value is.
//! The check is one tag compare per entered value.
//!
//! **Only an array whose values cannot change in place is indexed.** The
//! table's tag word ([`super::Table::written`]) decides it. An array that may
//! hold an array, or that a nested write reached ([`super::WRITTEN_UNKNOWN`]),
//! is scanned: an inner array changed in place would leave the outer index
//! wrong. Objects compare by identity, and a value class's instance cannot
//! change, so both are indexed. An array under [`INDEXED_FROM`] entries is
//! scanned too, and its search state is never touched, so a small shared array
//! such as the empty singleton is only ever read.
//!
//! **The index is the same equality as the scan.** It hashes with
//! [`crate::value_hash`] and confirms with [`crate::value_identical`], so `1`
//! finds `1.0` as it does without the index. It maps each value to the first
//! slot that holds it, so `keyOf` gives the first match. A value identical to
//! nothing (`NaN`) is not entered, and a needle that is `NaN` finds nothing,
//! as the scan finds nothing. The seed is drawn once per core from
//! [`RandomState`], because a request chooses the values.
//!
//! **What it spends:** per indexed array, one hash and one slot number per
//! distinct value, about 17 bytes and the map's slack, charged to the request
//! that built it and freed with the array. Per array, two words in the header.
//! Per write, one swap of the search state. Where the request's memory ceiling
//! cannot hold the index, the search scans as it does without one, and no
//! breach is recorded.

use std::cell::{Cell, OnceCell};
use std::collections::HashMap;
use std::hash::{BuildHasher, BuildHasherDefault, RandomState};

use super::{PassDigest, Table, WRITTEN_UNKNOWN, written_bit};
use crate::value::{Tag, Value};

/// The fewest entries an array has before a second search indexes it. Under
/// it, a scan is within 2x of a lookup, which is the bar
/// `rule:expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named`
/// sets. A constant, not a setting.
pub(crate) const INDEXED_FROM: usize = 8;

/// The tag bits that keep an array from being indexed: a value that can change
/// in place, or a write whose tag was not known.
const NOT_INDEXABLE: u64 = written_bit(Tag::Array as u8) | WRITTEN_UNKNOWN;

thread_local! {
    /// This core's hash seed, drawn once.
    static SEED: OnceCell<RandomState> = const { OnceCell::new() };
}

#[cfg(test)]
thread_local! {
    /// How many entries the searches on this thread compared to a needle. The
    /// tests read it, because the proof of less work is a count.
    pub(super) static COMPARED: Cell<usize> = const { Cell::new(0) };

    /// How many indexes this thread began to fill. The tests read it, because
    /// the proof that a write-heavy array stops building is a count.
    pub(super) static BUILT: Cell<usize> = const { Cell::new(0) };
}

/// The searches an array waits for before its first index.
const FIRST_WAIT: u8 = 2;

/// The most searches an array ever waits for before it builds an index.
pub(crate) const LONGEST_WAIT: u8 = 64;

/// The magnitude past which a float can be identical to two numbers that are
/// not identical to each other: 2^53.
const EXACT_FLOATS: f64 = 9_007_199_254_740_992.0;

/// How far the searches of one array have gone since its last write. Each
/// state carries `wait`, the searches since a write that build the index.
pub(crate) enum Search {
    /// Searched `seen` times since the array was made or last written.
    Counting { seen: u8, wait: u8 },
    /// Searched `wait` times or more: the index is built.
    Indexed { index: Box<ValueIndex>, wait: u8 },
    /// The array has a float past 2^53, so every search scans until a write.
    Scanned { wait: u8 },
}

impl Default for Search {
    fn default() -> Self {
        Self::Counting {
            seen: 0,
            wait: FIRST_WAIT,
        }
    }
}

// The state is two words, the header's budget for it.
const _: () = assert!(size_of::<Search>() == 2 * size_of::<usize>());

impl Search {
    /// The searches since a write that build the index.
    fn wait(&self) -> u8 {
        match *self {
            Self::Counting { wait, .. } | Self::Indexed { wait, .. } | Self::Scanned { wait } => {
                wait
            }
        }
    }
}

/// `search` after a write to the table that was not an append. A built index
/// is dropped, and the next build waits for twice as many searches.
pub(crate) fn written(search: Search) -> Search {
    let wait = match search {
        Search::Indexed { wait, .. } => wait.saturating_mul(2).min(LONGEST_WAIT),
        other => other.wait(),
    };
    Search::Counting { seen: 0, wait }
}

/// Each distinct value of an array, by its seeded identity hash, to the first
/// slot that holds it.
pub(crate) struct ValueIndex {
    /// The first value seen with each hash.
    first: HashMap<u64, usize, BuildHasherDefault<PassDigest>>,
    /// The first slot of each value whose hash another, different value took
    /// in [`ValueIndex::first`]. Empty unless two values collide on 64 bits.
    collided: Vec<(u64, usize)>,
}

/// `value`'s identity hash under this core's seed.
fn hash_of(value: Value) -> u64 {
    SEED.with(|seed| {
        let mut hasher = seed.get_or_init(RandomState::new).build_hasher();
        crate::value_hash(value, &mut hasher);
        std::hash::Hasher::finish(&hasher)
    })
}

/// Whether the entry `value` is `needle`, counted under test.
fn compare(value: Value, needle: Value) -> bool {
    #[cfg(test)]
    COMPARED.with(|count| count.set(count.get().saturating_add(1)));
    crate::value_identical(value, needle)
}

/// Whether `table` may be indexed: enough entries, and none that can change
/// in place.
fn indexable(table: &Table) -> bool {
    table.len() >= INDEXED_FROM && table.written & NOT_INDEXABLE == 0
}

/// The first slot of `table` holding `needle`, by a walk over every entry.
fn scan(table: &Table, needle: Value) -> Option<usize> {
    let mut from = 0usize;
    while let Some(slot) = table.next_slot(from) {
        if table
            .value_at(slot)
            .is_some_and(|value| compare(value, needle))
        {
            return Some(slot);
        }
        from = slot.saturating_add(1);
    }
    None
}

/// The first slot of `table` holding `needle`, moving `search` on: the
/// searches before the wait scans, the one that reaches it builds the index,
/// and every later one looks up.
pub(crate) fn find(table: &Table, search: &Cell<Search>, needle: Value) -> Option<usize> {
    if !indexable(table) {
        return scan(table, needle);
    }
    match search.take() {
        Search::Indexed { index, wait } => {
            let found = index.lookup(table, needle);
            search.set(Search::Indexed { index, wait });
            found
        }
        scanned @ Search::Scanned { .. } => {
            search.set(scanned);
            scan(table, needle)
        }
        Search::Counting { seen, wait } => {
            let seen = seen.saturating_add(1);
            if seen < wait {
                search.set(Search::Counting { seen, wait });
                return scan(table, needle);
            }
            match ValueIndex::build(table) {
                Built::Index(index) => {
                    let found = index.lookup(table, needle);
                    search.set(Search::Indexed {
                        index: Box::new(index),
                        wait,
                    });
                    found
                }
                // The next search tries again, as this one did.
                Built::NoRoom => {
                    search.set(Search::Counting {
                        seen: wait.saturating_sub(1),
                        wait,
                    });
                    scan(table, needle)
                }
                Built::Refused => {
                    search.set(Search::Scanned { wait });
                    scan(table, needle)
                }
            }
        }
    }
}

/// The search state of `table` with its index already built: a constant
/// array's, which [`super::constants`] builds once per core when the program
/// loads, so its first search is one lookup. No request's ceiling is asked,
/// because no request owns the array. An array this module would not index
/// starts unsearched, and one with a float past 2^53 is scanned.
pub(crate) fn indexed_now(table: &Table) -> Search {
    if !indexable(table) {
        return Search::default();
    }
    match ValueIndex::fill(table) {
        Some(index) => Search::Indexed {
            index: Box::new(index),
            wait: FIRST_WAIT,
        },
        None => Search::Scanned { wait: FIRST_WAIT },
    }
}

/// `search` after an append that put its value at `table`'s last slot. The
/// search state is kept, and an index takes the new value. An append that
/// makes the array unindexable, or whose index growth the request cannot
/// afford, leaves the count one search short of a build, so the next search
/// scans. An append of a float past 2^53 leaves [`Search::Scanned`].
pub(crate) fn appended(table: &Table, search: Search) -> Search {
    let Search::Indexed { mut index, wait } = search else {
        return search;
    };
    if !indexable(table) || !index.affords_one_more() {
        return Search::Counting {
            seen: wait.saturating_sub(1),
            wait,
        };
    }
    let slot = table.slot_end().saturating_sub(1);
    if index.enter(table, slot) {
        Search::Indexed { index, wait }
    } else {
        Search::Scanned { wait }
    }
}

/// What a try to build an index gave.
enum Built {
    /// The index, built.
    Index(ValueIndex),
    /// The request's ceiling cannot hold it.
    NoRoom,
    /// The array has a float past 2^53.
    Refused,
}

/// Whether the running request's ceiling leaves `bytes`, asked without
/// recording a breach: a refused index costs a scan, never the request.
fn has_room(bytes: usize) -> bool {
    crate::budget::headroom().is_none_or(|room| room >= bytes)
}

/// What a map of `capacity` entries allocates: its buckets, a control byte
/// for each, and a group of control bytes past the end.
fn map_cost(capacity: usize) -> usize {
    let buckets = capacity
        .saturating_mul(8)
        .div_ceil(7)
        .max(4)
        .checked_next_power_of_two()
        .unwrap_or(usize::MAX);
    let bucket = size_of::<(u64, usize)>().saturating_add(1);
    buckets.saturating_mul(bucket).saturating_add(16)
}

impl ValueIndex {
    /// The index of `table`'s values, where the request can afford it and no
    /// value is a float past 2^53.
    fn build(table: &Table) -> Built {
        let len = table.len();
        if !has_room(map_cost(len).saturating_add(size_of::<Self>())) {
            return Built::NoRoom;
        }
        Self::fill(table).map_or(Built::Refused, Built::Index)
    }

    /// The index of `table`'s values, built without asking any ceiling, or
    /// `None` at the first float past 2^53.
    fn fill(table: &Table) -> Option<Self> {
        #[cfg(test)]
        BUILT.with(|count| count.set(count.get().saturating_add(1)));
        let len = table.len();
        let mut index = Self {
            first: HashMap::with_capacity_and_hasher(len, BuildHasherDefault::default()),
            collided: Vec::new(),
        };
        let mut from = 0usize;
        while let Some(slot) = table.next_slot(from) {
            if !index.enter(table, slot) {
                return None;
            }
            from = slot.saturating_add(1);
        }
        Some(index)
    }

    /// Whether one more entry fits the request's ceiling, counting the growth
    /// of the map where it is full.
    fn affords_one_more(&self) -> bool {
        self.first.len() < self.first.capacity()
            || has_room(map_cost(self.first.capacity().saturating_mul(2)))
    }

    /// Enters the value at `slot`, unless an earlier slot already holds it or
    /// it is identical to nothing. Returns `false`, and enters nothing, for a
    /// float past 2^53, where identity is not transitive.
    fn enter(&mut self, table: &Table, slot: usize) -> bool {
        let Some(value) = table.value_at(slot) else {
            return true;
        };
        if value.tag() == Some(Tag::Float)
            && value
                .as_float()
                .is_some_and(|float| float.abs() > EXACT_FLOATS)
        {
            return false;
        }
        if !crate::value_identical(value, value) {
            return true;
        }
        let hash = hash_of(value);
        let earlier = match self.first.get(&hash) {
            None => {
                self.first.insert(hash, slot);
                return true;
            }
            Some(&earlier) => earlier,
        };
        let same = |at: usize| {
            table
                .value_at(at)
                .is_some_and(|held| crate::value_identical(held, value))
        };
        if !same(earlier)
            && !self
                .collided
                .iter()
                .any(|&(other, at)| other == hash && same(at))
        {
            self.collided.push((hash, slot));
        }
        true
    }

    /// The first slot of `table` holding `needle`. Compares one entry, and
    /// more only where two values share a hash.
    fn lookup(&self, table: &Table, needle: Value) -> Option<usize> {
        let hash = hash_of(needle);
        let matches = |slot: usize| {
            table
                .value_at(slot)
                .is_some_and(|value| compare(value, needle))
        };
        let first = *self.first.get(&hash)?;
        if matches(first) {
            return Some(first);
        }
        self.collided
            .iter()
            .find(|&&(other, slot)| other == hash && matches(slot))
            .map(|&(_, slot)| slot)
    }
}

#[cfg(test)]
mod tests {
    use super::{BUILT, COMPARED, INDEXED_FROM};
    use crate::{NvsArray, Value};

    /// An array of `0`…`n−1` as `int`s.
    fn ints(n: usize) -> NvsArray {
        let mut array = NvsArray::new();
        for at in 0..n {
            array.append(Value::int(i64::try_from(at).expect("fits")));
        }
        array
    }

    /// The entries `find_value` compared for `needle`, and its answer.
    fn counted(array: &NvsArray, needle: Value) -> (usize, Option<usize>) {
        COMPARED.with(|count| count.set(0));
        let found = array.find_value(needle);
        (COMPARED.with(std::cell::Cell::get), found)
    }

    #[test]
    fn a_first_search_builds_no_index() {
        let array = ints(100);
        assert_eq!(counted(&array, Value::int(99)), (100, Some(99)));
        assert!(!array.is_indexed());
    }

    #[test]
    fn a_second_search_builds_the_index() {
        let array = ints(100);
        let _ = array.find_value(Value::int(5));
        assert_eq!(counted(&array, Value::int(99)), (1, Some(99)));
        assert!(array.is_indexed());
    }

    #[test]
    fn a_search_after_the_index_compares_one_entry() {
        let array = ints(1000);
        let _ = array.find_value(Value::int(0));
        let _ = array.find_value(Value::int(0));
        for at in [0, 500, 999] {
            assert_eq!(
                counted(&array, Value::int(at)),
                (1, Some(usize::try_from(at).expect("fits")))
            );
        }
        // The numeric domain is one: `1.0` finds `1`, as the scan does.
        assert_eq!(counted(&array, Value::float(1.0)), (1, Some(1)));
        // An absent value with no hash in the map compares nothing.
        assert_eq!(counted(&array, Value::int(5000)).1, None);
        assert_eq!(counted(&array, Value::float(f64::NAN)).1, None);
    }

    #[test]
    fn an_append_keeps_the_index() {
        let mut array = ints(20);
        let _ = array.find_value(Value::int(0));
        let _ = array.find_value(Value::int(0));
        array.append(Value::int(500));
        array.append(Value::int(3));
        assert!(array.is_indexed());
        assert_eq!(counted(&array, Value::int(500)), (1, Some(20)));
        // A repeated value keeps its first slot, as `keyOf` needs.
        assert_eq!(counted(&array, Value::int(3)), (1, Some(3)));
    }

    #[test]
    fn every_other_write_drops_the_index() {
        type Write = fn(&mut NvsArray);
        let writes: [(&str, Write); 5] = [
            ("set", |a| a.set_index(2, Value::int(77))),
            ("unset", |a| a.unset(b"2")),
            ("sort", |a| {
                let _ = a.permute(&(0..a.count()).rev().collect::<Vec<_>>(), false);
            }),
            ("window", |a| a.keep_window(1, usize::MAX, true)),
            ("nested", |a| {
                let _ = a.write_through(
                    &[crate::array::PathKey::Index(40)],
                    crate::array::PathKey::Append,
                    Value::int(1),
                );
            }),
        ];
        for (name, write) in writes {
            let mut array = ints(20);
            let _ = array.find_value(Value::int(2));
            let _ = array.find_value(Value::int(2));
            assert!(
                array.is_indexed(),
                "{name}: the second search built no index"
            );
            write(&mut array);
            assert!(!array.is_indexed(), "{name}: the write kept the index");
            let scanned = (0..array.slot_end()).find(|&slot| {
                array
                    .value_at(slot)
                    .is_some_and(|v| crate::value_identical(v, Value::int(2)))
            });
            assert_eq!(array.find_value(Value::int(2)), scanned, "{name}");
        }
    }

    #[test]
    fn a_copy_starts_with_no_index() {
        let array = ints(20);
        let _ = array.find_value(Value::int(2));
        let _ = array.find_value(Value::int(2));
        let mut copy = array.clone();
        copy.set_index(0, Value::int(9));
        assert!(array.is_indexed());
        assert!(!copy.is_indexed());
        assert_eq!(counted(&array, Value::int(2)), (1, Some(2)));
    }

    #[test]
    fn an_array_under_eight_entries_is_never_indexed() {
        let array = ints(INDEXED_FROM - 1);
        for _ in 0..3 {
            let _ = array.find_value(Value::int(6));
        }
        assert!(!array.is_indexed());
        assert_eq!(counted(&array, Value::int(6)), (7, Some(6)));
    }

    #[test]
    fn an_array_that_may_hold_an_array_is_never_indexed() {
        let mut array = ints(20);
        array.append(Value::array(ints(2)));
        for _ in 0..3 {
            let _ = array.find_value(Value::int(19));
        }
        assert!(!array.is_indexed());
        assert_eq!(counted(&array, Value::int(19)), (20, Some(19)));
    }

    #[test]
    fn an_index_the_request_cannot_afford_leaves_a_scan() {
        let mut ctx = crate::Ctx::buffered();
        ctx.set_memory_limit(24 << 10);
        let array = ints(1000);
        let _ = array.find_value(Value::int(0));
        assert_eq!(counted(&array, Value::int(999)), (1000, Some(999)));
        assert!(!array.is_indexed());
        assert!(
            ctx.memory_breach().is_none(),
            "a refused index recorded a breach"
        );
        drop(array);
    }

    /// How many indexes `round` began to fill.
    fn builds(round: impl FnOnce()) -> usize {
        BUILT.with(|count| count.set(0));
        round();
        BUILT.with(std::cell::Cell::get)
    }

    #[test]
    fn a_write_between_two_searches_stops_building_the_index() {
        // Under Miri, 500 rounds still pass every wait up to `LONGEST_WAIT`,
        // and 20000 take longer than its time limit.
        let rounds: i64 = if cfg!(miri) { 500 } else { 20_000 };
        // Most rounds scan the array, so its length is most of the test's time.
        let last: usize = if cfg!(miri) { 19 } else { 99 };
        let needle = |at: usize| Value::int(i64::try_from(at).expect("fits"));
        let mut array = ints(last + 1);
        let built = builds(|| {
            for round in 0..rounds {
                array.set_index(0, Value::int(round));
                let _ = array.find_value(needle(last / 2));
                let _ = array.find_value(needle(last));
            }
        });
        assert!(built <= 7, "{rounds} rounds built {built} indexes");
        // A longer run of searches with no write still builds, once.
        let built = builds(|| {
            for _ in 0..super::LONGEST_WAIT {
                assert_eq!(array.find_value(needle(last)), Some(last));
            }
        });
        assert_eq!(built, 1);
        assert!(array.is_indexed());
        // An array never written is indexed at its second search.
        let fresh = ints(100);
        let _ = fresh.find_value(Value::int(1));
        assert_eq!(
            builds(|| {
                let _ = fresh.find_value(Value::int(1));
            }),
            1
        );
    }

    #[test]
    fn an_array_with_a_number_past_two_to_the_53_is_scanned() {
        let big = 1_i64 << 60;
        #[expect(clippy::cast_precision_loss, reason = "2^60 is a float exactly")]
        let float = Value::float(big as f64);
        let decimal = crate::Decimal::new(false, 1_152_921_504_606_847_000, 0).expect("fits");
        let mut array = ints(7);
        array.append(Value::int(big));
        array.append(float);
        array.append(Value::decimal(decimal));
        // A scan finds the float first for both, because each is identical
        // to it. The `int` and the `decimal` are not identical to each other.
        for needle in [Value::decimal(decimal), Value::int(big)] {
            let scanned = if needle.tag() == Some(crate::value::Tag::Int) {
                7
            } else {
                8
            };
            for _ in 0..3 {
                assert_eq!(array.find_value(needle), Some(scanned));
            }
        }
        assert!(!array.is_indexed());
        // An append of such a float drops an index that was built.
        let mut appended = ints(20);
        let _ = appended.find_value(Value::int(1));
        let _ = appended.find_value(Value::int(1));
        appended.append(float);
        assert!(!appended.is_indexed());
        assert_eq!(appended.find_value(float), Some(20));
        // A whole number past 2^53 with no such float is indexed.
        let mut wholes = ints(20);
        wholes.append(Value::int(big));
        wholes.append(Value::int(big + 1));
        let _ = wholes.find_value(Value::int(big + 1));
        assert_eq!(counted(&wholes, Value::int(big + 1)), (1, Some(21)));
    }

    #[test]
    fn only_the_write_accessor_borrows_the_table_for_writing() {
        let source = include_str!("../array.rs");
        let borrow = concat!(".table", ".borrow_mut()");
        let sites: Vec<usize> = source
            .lines()
            .enumerate()
            .filter(|(_, line)| line.contains(borrow))
            .map(|(at, _)| at + 1)
            .collect();
        assert_eq!(
            sites.len(),
            1,
            "array.rs borrows the table for writing at lines {sites:?}; every writer goes \
             through `ArrayHeader::table_mut`, which drops the value index"
        );
        let accessor = source
            .find("fn table_mut(")
            .expect("array.rs has the write accessor");
        let site = source.find(borrow).expect("the accessor borrows the table");
        assert!(site > accessor, "the one borrow is not inside `table_mut`");
    }
}
