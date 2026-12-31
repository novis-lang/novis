//! Novis's array: `rule:types/arrays`'s insertion-ordered, string-keyed hash, refcounted and copy-on-write.
//!
//! This is what `nvs_ir::ty::Ty::Array` lowers to, and `Core\Arr`'s whole
//! contract rests on it.
//!
//! # Decision: the representation is opaque to compiled code
//!
//! [`crate::NvsStr`] and [`crate::NvsObj`] both publish byte offsets so
//! `nvs-codegen` can load a field or a payload byte inline. An array
//! publishes exactly one, [`ARRAY_REFCOUNT_OFFSET`], and nothing else:
//! every operation on it — a read, a write, an append, an iteration step — is
//! an out-of-line call to one of the primitives at the bottom of this file.
//!
//! That is what lets the container itself be ordinary safe Rust rather than a
//! hand-rolled open-addressed table over a flexible-array-member allocation.
//! An entry lookup already costs a hash and a probe, so the call is not on the
//! margin the way an object field load is; buying the whole table's
//! memory-safety for it spends a few instructions of latency on security, and
//! on a simpler module besides, which [AGENTS.md](/AGENTS.md)'s ordering
//! permits.
//! The cost, stated as AGENTS.md requires: **three allocations per array**
//! (the header, the entry vector, the index map) rather than one, and one call
//! per element access. A list-shaped array pays two of the three — see the
//! packed decision below.
//!
//! # Decision: the index map hashes with std's `RandomState`, not a fast hasher
//!
//! Array keys are the single most likely place attacker-controlled bytes
//! become hash inputs — a form field, a JSON object, a query string. PHP's own
//! hashtable produced a real remote-DoS CVE that way, and a fast non-keyed
//! hasher (`FxHash`, the one `nvs-codegen` uses for its compiler-internal
//! tables) is trivially floodable. So this map keeps std's per-process-seeded
//! SipHash: security over latency, the one direction the ordering allows.
//! It also means this module adds no dependency at all.
//!
//! The digest is computed once per string, not once per lookup:
//! [`crate::string`]'s § *The cached digest* keeps it in the key's header, and
//! the index's hasher passes that word through. A lookup by bare bytes, such
//! as [`NvsArray::get`], hashes them on every call.
//!
//! # Decision: a list-shaped array is packed, and hashes nothing
//!
//! An array whose keys are exactly `"0"`…`"n−1"` in insertion order stores a
//! `Vec<Value>` and nothing else — no index map, no key strings. The first
//! operation that breaks that invariant — a `"08"`, a gap, a non-numeric key,
//! an `unset` anywhere but the end — converts it to the hash form above, which
//! is PHP's own arrangement. [`key_at`](NvsArray::key_at) synthesizes the
//! decimal on demand, so `foreach ($a as $v)`, which never asks for a key,
//! never pays for one.
//!
//! **`rule:types/arrays` is
//! unchanged by this.** Every key is still a `string`, `"08"` is still a
//! distinct key from `"8"` (it is what forces the degrade), insertion order is
//! still the iteration order, and `Core\Arr::keys` still answers
//! `array<string>`. This is representation, not semantics.
//!
//! It is not an optimisation to schedule later: without the packed form,
//! `$a[] = $v` and `$a[$i]` pay for a key the packed form never builds, and
//! those are the two operations a list exists for. `$a['name']` and
//! `foreach ($a as $v)` cost the same either way.
//!
//! Nearly all of an unpacked append is the key the packed form does not build:
//! rendering the index to its decimal, allocating the [`NvsStr`] for it,
//! hashing and probing it, and behind those the index-map insert and its
//! growth. A `Vec<Value>` push and an index into one are a small fraction of
//! any of them. The assoc and iteration rows are healthy and this changes
//! neither.
//!
//! **The ABI is what shapes this.** [`nvs_array_get`] and [`nvs_array_set`]
//! take a `*const StrHeader`, so compiled code calling *those* must build a key
//! string first and a packed form would have to parse the decimal back out —
//! pointless. So [`nvs_array_get_index`] and [`nvs_array_set_index`] sit beside
//! them, taking the `i64` the subscript already was and answering from the
//! packed form with nothing rendered and nothing allocated; they degrade to a
//! synthesized key only where the shape is already `Hashed`, which is exactly
//! the case that would be building one anyway. They are a **compatible
//! addition** — the key-taking pair stands as it is and is still the only path
//! for a `string` subscript — so an artifact
//! (`rule:packaging/an-artifact-is-one-immutable-content-addressed-file`)
//! compiled against the key-taking pair alone still links.
//!
//! **What still calls the key-taking pair for an integer subscript is
//! `nvs-codegen`.** `nvs_ir::lower::Lowering::lower_array_key` normalizes an
//! `int`/`uint` subscript to its decimal string through `Helper::IntToString`
//! before `InstKind::ArrayGet`/`ArraySet` ever reaches codegen, so the key's
//! representation at the emit site is already `Ty::Str` and the allocation has
//! already happened. Routing `$a[$i]` here is therefore an `nvs-ir` change —
//! letting those two instructions carry a `Ty::Int`/`Ty::Uint` key and
//! dispatching on it in `nvs_codegen::emit` — not a codegen-local one.
//!
//! What it spends, as `rule:programs/memory-priority`
//! requires: **nothing — it saves.** A list drops two of its three allocations
//! and every key string. It also takes list data out of the SipHash path the
//! decision above exists to justify, which leaves that decision protecting the
//! case it was actually written for: attacker-controlled *names*.
//!
//! # Decision: an empty array is a per-thread singleton, not an allocation
//!
//! [`nvs_array_new`] hands every caller on a thread the *same* header, and the
//! thread-local holding it owns a reference of its own — so that count never
//! reaches zero while the slot holds it, and `retain`, `release` and the whole
//! teardown path are unchanged. **No hot path needs a pointer comparison**, which is what makes
//! this cheaper here than the equivalent for the other refcounted container
//! ([`crate::string`]'s § *An immortal string*, where every release compares
//! against a sentinel). `[]` is a `Cell<usize>` bump and a return where it
//! would otherwise be a `Box` per evaluation — and userland produces empty
//! arrays constantly that are never written into: an early return, a `filter`
//! that matched nothing, a lookup that missed, a collector on a branch not
//! taken.
//!
//! What lets the sharing be invisible is what an array already is. Every
//! mutator goes through `make_unique`, which separates whenever the count is
//! not 1, and the singleton's count is never 1 while a caller holds it — so a
//! singleton cannot be written through, by the ordinary copy-on-write path
//! rather than by a special case. `nvs_array_eq` compares by content, so
//! sharing is unobservable to
//! `rule:expressions/one-equality-operator`'s
//! identity row. And an array is neither `Send` nor `Sync`, so per-thread is
//! per-owner and the count stays non-atomic.
//!
//! Deliberately *not* the immortal-header-in-the-data-section arrangement a
//! string literal gets, and the reason is the [`RefCell`]: a read takes
//! `borrow()`, which **writes** the borrow flag, so a header two threads could
//! reach would race on every `count()`. Thread-local is what keeps that flag
//! sound.
//!
//! **Only [`nvs_array_new`] hands the singleton out.** [`NvsArray::new`]
//! allocates, because its Rust-side callers — `make_unique` first among them —
//! take a handle they are about to write through.
//!
//! What it spends, as `rule:programs/memory-priority` requires: **nothing per request — it saves.**
//! One header per thread that ran a `[]`, against one per empty array that
//! stays empty. An empty array that *is* later written pays one `make_unique`
//! separation, allocating exactly the header the old path allocated eagerly,
//! plus a failed `== 1` branch — a wash plus a branch, not a regression. The
//! slot gives its reference up when the thread ends and at each
//! [`crate::budget::release_pooled_blocks`], so a quiet core and an ended
//! thread keep no header (`rule:programs/memory-comes-back-to-its-baseline`).
//! The next `[]` after a release allocates the header again.
//!
//! # Decision: deletion tombstones, with amortized compaction
//!
//! The entry vector is insertion order with a `None` where a key was
//! removed, exactly PHP's own arrangement. `unset()` is therefore O(1) and
//! leaves every surviving key's position — and so `foreach`'s order —
//! untouched, where an order-preserving vector removal would be O(n) and turn
//! the ordinary "unset in a loop" shape quadratic. The holes are swept when
//! they outnumber the live entries, so the vector stays O(live) amortized.
//!
//! # Decision: a list has room at both ends, and a map knows its first entry
//!
//! A packed list is a ring buffer, so its head is a front offset. Dropping
//! the first k entries releases them and moves the head, and a prepend writes
//! into the room in front, growing by doubling where there is none. A map
//! keeps the slot of its first live entry, so `firstKey`, `first` and the
//! start of a `foreach` skip the front holes in one step. Its last live slot
//! is found by a walk backward past the holes at its end, and the slot of a
//! position in one step where every hole is in front. The front holes are
//! swept with the others, and a list frees its room once it is more than
//! three times its entries. These are what the in-place operations a sole
//! array offers `Core\Arr` stand on (`rule:types/a-replaced-value-is-changed-in-place`).
//! **What it spends:** a word per list for the head and one per map for the
//! first slot. A list that was prepended to holds up to twice its entries, and
//! one that was cut down holds up to four times. A list never prepended to or
//! cut holds what a `Vec` would.
//!
//! # Decision: a mutation consumes one reference and returns one
//!
//! `rule:types/arrays` gives arrays copy-on-write **value semantics**, so
//! `$b = $a; $b["k"] = 1;` must not be visible through `$a`. The separation
//! that guarantees it produces a *different allocation*, which the writer must
//! then be holding — and compiled code keeps a local in an SSA register, not
//! in a memory slot a callee could write back through.
//!
//! So every mutating primitive here takes the array by value and gives it
//! back: it consumes one reference to its `array` argument and returns one
//! reference to the array that now holds the change. When the refcount was
//! already `1` that is the same pointer and the same reference, mutated in
//! place with no copy at all — the fast path `rule:core-api/shape-rules`
//! R3's "nothing mutates" API shape rests on, measured by
//! `a_refcount_one_array_member_mutates_in_place` in `benches/abi-probe`.
//! When it was higher, the entry storage is copied, every key and value in it
//! retained, the caller's reference dropped, and the fresh copy returned.
//!
//! [`NvsArray`] expresses the same protocol safely: its mutators take
//! `&mut self` and re-point the handle, which is why nothing outside this
//! module writes a separation by hand.
//!
//! # Decision: the append is the one array write with a fault channel
//!
//! `$a[] = v` has an outcome no other write has: PHP 8.5 refuses it with
//! *"Cannot add element to the array as the next element is already
//! occupied"* once the append counter names a live key, which
//! [`Table::note_index`]'s saturation at `i64::MAX` is the only way to reach.
//! Novis matches that refusal rather than PHP's older silent overwrite, so
//! [`nvs_array_append`] needs somewhere to put a failure — and the
//! pointer-in, pointer-out shape every other primitive here has does not have
//! one.
//!
//! It therefore takes `rule:errors/propagation`'s
//! shape instead — `(ctx, array, value, out) -> status`, the array it yields
//! travelling through a caller-owned pointer-wide slot the way
//! `nvs_object_slot_set`'s result does — and it is the **only** array
//! primitive that does. `nvs_ir::ir::InstKind::ArrayAppend` carries an
//! `Inst::on_error` edge to match, and `nvs-codegen` gives `nvs_array_unset` a
//! signature of its own rather than borrowing this one.
//!
//! What the refusal costs is stated here because the section above promises
//! the opposite: **the occupancy test runs before the copy-on-write
//! separation** ([`NvsArray::try_append`]), so a refused append leaves the
//! caller's pointer live and still owning the reference it was handed, and
//! compiled code has nothing to re-point on the error path. One comparison on
//! every append pays for it — an unsaturated counter is strictly greater than
//! every integer key in use, so only a counter *at* `i64::MAX` ever reaches
//! the lookup behind it.
//!
//! [`NvsArray::append`] keeps the infallible signature every `Core` producer's
//! `out.append(…)` calls, because an array a call is building from index 0
//! cannot reach that state; it panics rather than overwriting where one
//! somehow does, which `nvs_helper!`'s `catch_unwind` contains to a single
//! request. A `debug_assert` there would leave a release build silently
//! overwriting a live entry — the one place an array could lose a value.
//!
//! # Decision: freeing is iterative, and shared with objects
//!
//! An array can hold an object that holds an array, to any depth, so freeing
//! one is the same "the depth of a user's data structure must not decide
//! whether the process survives freeing it" problem [`crate::object`] already
//! solved for a linked list — and solving it separately per kind would only
//! move the recursion to the boundary between them. [`crate::release`] owns
//! the one worklist both kinds drain into.
//!
//! # Decision: the element type is checked at the write, not remembered
//!
//! `rule:types/arrays` gives an array header a pointer to an interned,
//! immutable descriptor of its element type exactly where something reads one
//! back, and [`ArrayHeader`] carries none: every array here is built by
//! compiled code the checker proved well-typed, and the two runtime checks that
//! exist ask the *target* type rather than the array. A write through `mixed`
//! is checked against the element type of the array being written to, and
//! `as array<U>` restamps at O(n) against `U` ([`crate::helpers`]'s
//! `nvs_to_array_of`) — neither has anything to ask an array what it holds.
//!
//! The one reader that would take a coarser answer takes it knowingly:
//! [`crate::object`]'s tag list records that [`crate::value::Tag::Array`]
//! answers for every `array<T>`, so a shape slot declared `array<Dog>` admits
//! an `array<Animal>`. Closing *that* is what puts the first real reader on the
//! descriptor, and it is a widening of [`ArrayHeader`] rather than a redesign:
//! **one pointer per header**, interned process-wide, so a process pays
//! O(distinct array types in the program) and an array pays a word.

use std::borrow::Borrow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::ptr::NonNull;

use crate::string::{KeyRef, NvsStr, StrHeader};
use crate::value::{Tag, Value};

mod constants;
mod value_index;

pub use constants::{ConstantArrays, nvs_array_constant};

/// What a core's constant set's one reference to an array adds to its count,
/// at every depth of the array ([`constants`]).
///
/// So a constant array's count is never 1 or 2 while the set holds it, and
/// every writer that writes in place only at those counts copies it instead:
/// `rule:types/arrays`' copy-on-write, and the `inout` loop's fast path in
/// [`nvs_array_inout_write`]. Nothing a request does can write into an array
/// the next request reads, in a debug or a release build, even where a
/// lowering bug hands a writer a reference it does not own.
///
/// **What it spends:** nothing per array and nothing per write. The count is
/// the word every retain and release already touches, and a bias of 2^62 on
/// a 64-bit count cannot be reached by references held in memory.
///
/// **What the shared-array guards leave behind.** [`nvs_array_inout_write`]
/// stops the program where its subject is the array the loop walks and fewer
/// than two holders other than the set hold it: the variable's reference is
/// missing, so the lowering handed it a reference it does not own. It returns
/// before anything is written, so the subject keeps its table, its search
/// state and its count, and the value is released. [`nvs_array_sole`], behind
/// `nvs_ir::InstKind::ArraySole`, copies any array whose count is not 1, a
/// constant always among them. Where the memory ceiling refuses that copy it
/// changes nothing and records the breach, so the lending `Core` call stops
/// before it runs and [`NvsArray::set_lent`] is never reached with a shared
/// array. `set_lent` checks that in every build, and aborts the process
/// before it writes a shared array.
pub(crate) const CONSTANT_OWNER: usize = 1 << (usize::BITS - 2);

/// One key/value pair, owning one reference to each.
pub(crate) struct Entry {
    pub(crate) key: NvsStr,
    pub(crate) value: Value,
}

/// One array's storage: PHP's append counter, and whichever of the two shapes
/// the keys used so far allow — see this module's packed decision.
pub(crate) struct Table {
    /// PHP's "highest integer key used so far, plus one", which `$a[]` appends
    /// under. Survives removals, exactly as PHP's does.
    ///
    /// It is carried by *both* shapes because it is the one thing a packed
    /// array cannot re-derive from its own length: `[1,2,3]` with its last
    /// entry unset holds the keys `"0"` and `"1"` and still appends at `3`.
    ///
    /// `None` is PHP's `ZEND_LONG_MIN` marker for "no integer key has ever
    /// been used", which is why `[-5 => 1]` then `$a[] = 2` appends at `-4`
    /// while `[3 => 1]` then `$a[] = 2` appends at `4`: the first integer key
    /// sets the counter outright, and every later one may only raise it. PHP
    /// 8.3 introduced that marker, and PHP 8.5 is the differential oracle.
    next_index: Option<i64>,
    /// The tags of every value ever written into this table, one bit per tag
    /// ([`written_bit`]). A removal never clears a bit, so the word may name a
    /// tag no live value has, and never misses one a live value has. A
    /// typed-array check reads it and walks the entries only when it names a
    /// tag the element type does not admit — see
    /// [`NvsArray::written_tags`].
    written: u64,
    /// How the entries themselves are held.
    shape: Shape,
}

/// The bit [`Table::written`] keeps for a value with tag byte `byte`. A byte
/// past the word's range shares [`WRITTEN_UNKNOWN`], which no element type
/// admits.
#[must_use]
pub(crate) const fn written_bit(byte: u8) -> u64 {
    if byte < 63 {
        1 << byte
    } else {
        WRITTEN_UNKNOWN
    }
}

/// The bit [`Table::written`] gets where a writer holds a slot by reference
/// and its tag is not known here. No element type but `mixed` admits it, so
/// such an array is checked by a walk.
pub(crate) const WRITTEN_UNKNOWN: u64 = 1 << 63;

/// The tag union of `values`, for a table that takes them all.
fn written_of(values: &[Value]) -> u64 {
    values
        .iter()
        .fold(0, |union, value| union | written_bit(value.tag_byte()))
}

/// The two representations of one array's entries.
///
/// Every operation on a [`Table`] either answers from the packed form directly
/// or converts to the hash form first, so nothing outside this module can tell
/// which one it is holding: `rule:types/arrays`
/// is a statement about keys, not about storage.
enum Shape {
    /// The packed form: the keys are exactly `"0"`…`"n−1"` in order, so they
    /// are not stored at all and there is no index map to hash into.
    /// [`Table::key_at`] renders one on demand.
    ///
    /// A ring buffer, so the list has room at both ends: its head is the
    /// front offset `rule:types/arrays`'s list keeps. Dropping the first k
    /// entries releases them and moves the head, and a prepend writes into
    /// the room in front. A prepend with no room grows the buffer by
    /// doubling, as an append does. **What it spends:** one word per list for
    /// the head, and a list that was prepended to holds up to twice its
    /// entries. A list that is never prepended to holds what a `Vec` would.
    /// Position `i` costs one add and one compare more than a `Vec` index.
    Packed(VecDeque<Value>),
    /// The general form, which every array that is not a list degrades into.
    Hashed(Hashed),
}

/// The ordered hash itself: insertion order in [`Hashed::entries`], key lookup
/// through [`Hashed::index`].
#[derive(Default)]
struct Hashed {
    /// Every entry ever inserted and not since removed, in insertion order,
    /// with a `None` where a removal left a hole — see this module's docs.
    entries: Vec<Option<Entry>>,
    /// Key to position in [`Hashed::entries`]. Holds its own reference to each
    /// key, which is the same allocation the entry holds: a key is stored
    /// twice as a pointer, never twice as bytes.
    index: Index,
    /// How many of [`Hashed::entries`] are `Some` — the array's `count()`.
    live: usize,
    /// The slot of the first live entry, or [`Hashed::entries`]' length when
    /// there is none. Every hole below it is skipped without a look, so
    /// `firstKey`, `first` and the start of a `foreach` take one step however
    /// many entries were removed from the front. A removal of the first entry
    /// moves it past the holes behind, each passed once, and compaction resets
    /// it to `0`. **What it spends:** one word per map.
    first: usize,
}

impl Default for Table {
    /// A fresh array is packed and empty, which is the shape every list is
    /// built by appending into.
    fn default() -> Self {
        Self {
            next_index: None,
            written: 0,
            shape: Shape::Packed(VecDeque::new()),
        }
    }
}

/// Key to position, hashed by the digest each key's string caches.
type Index = HashMap<Filed, usize, BuildHasherDefault<PassDigest>>;

/// A key as [`Index`] stores it. It hashes as its string's cached digest, so
/// growing the index re-files every key without hashing its bytes again.
struct Filed(NvsStr);

/// What [`Index`] is looked up by: a stored key, or a [`KeyRef`] from a
/// lookup. Both hash as [`KeyRef::digest`] and compare by bytes, which is
/// what lets one map take either.
trait Lookup {
    fn key(&self) -> KeyRef<'_>;
}

impl Lookup for Filed {
    fn key(&self) -> KeyRef<'_> {
        KeyRef::of(&self.0)
    }
}

impl Lookup for KeyRef<'_> {
    fn key(&self) -> KeyRef<'_> {
        *self
    }
}

impl Hash for dyn Lookup + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.key().digest());
    }
}

impl PartialEq for dyn Lookup + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.key().bytes() == other.key().bytes()
    }
}

impl Eq for dyn Lookup + '_ {}

/// The same hash as `dyn Lookup`'s, which `Borrow` requires.
impl Hash for Filed {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.key().digest());
    }
}

impl PartialEq for Filed {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_bytes() == other.0.as_bytes()
    }
}

impl Eq for Filed {}

impl<'a> Borrow<dyn Lookup + 'a> for Filed {
    fn borrow(&self) -> &(dyn Lookup + 'a) {
        self
    }
}

/// [`Index`]'s hasher. Every key it sees is already a SipHash digest, so it
/// passes that word through and computes nothing.
#[derive(Default)]
pub(crate) struct PassDigest(u64);

impl Hasher for PassDigest {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, _: &[u8]) {
        unreachable!("an index key hashes as its digest alone")
    }

    fn write_u64(&mut self, digest: u64) {
        self.0 = digest;
    }
}

/// One bucket of a key index, its control byte included — what a `HashMap`
/// holds per entry, and so the stride that prices the index's growth.
const INDEX_BUCKET: usize = size_of::<Filed>() + size_of::<usize>() + 1;

/// The bytes a key index with room for `room` keys takes. The index allocates a
/// power of two of buckets, so this is up to twice what its room alone names.
fn index_bytes(room: usize) -> usize {
    // `table_bytes` counts the control byte itself.
    crate::budget::table_bytes(room, INDEX_BUCKET - 1)
}

/// What a key index of `capacity` holding `len` keys adds to the balance when
/// it takes `additional` more: nothing while there is room, and otherwise the
/// grown table less the old one.
fn index_growth(len: usize, capacity: usize, additional: usize) -> usize {
    let needed = len.saturating_add(additional);
    if needed <= capacity {
        return 0;
    }
    let old = if capacity == 0 {
        0
    } else {
        index_bytes(capacity)
    };
    index_bytes(needed.max(capacity.saturating_add(1))).saturating_sub(old)
}

/// The slots a store's first allocation takes, however few are asked of it.
const FIRST_SLOTS: usize = 4;

/// What a store of `capacity` slots holding `len` of them, each `stride` bytes
/// wide, asks the allocator for when one more entry goes in: nothing at all
/// while there is room, and its own size again where the amortized growth
/// doubles it. An empty store asks for the floor its first allocation takes
/// rather than a double of nothing.
fn amortized(len: usize, capacity: usize, stride: usize) -> usize {
    if len < capacity {
        return 0;
    }
    capacity.max(FIRST_SLOTS).saturating_mul(stride)
}

/// What a store of `capacity` slots holding `len` of them, each `stride` bytes
/// wide, adds to the balance when it reserves room for `additional` more:
/// nothing while there is room, and otherwise the grown store less the old
/// one. A reservation grows to at least double, as [`Vec::try_reserve`] does.
fn reserved(len: usize, capacity: usize, additional: usize, stride: usize) -> usize {
    let needed = len.saturating_add(additional);
    if needed <= capacity {
        return 0;
    }
    needed
        .max(capacity.saturating_mul(2))
        .max(FIRST_SLOTS)
        .saturating_sub(capacity)
        .saturating_mul(stride)
}

#[cfg(debug_assertions)]
thread_local! {
    /// Monotonic: how many keys this thread has read as an integer — see
    /// [`key_parses`].
    static KEY_PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many keys this thread has read as an integer key, never decreasing.
/// A walk over an array's keys reads each one, so a guard that an operation
/// walks nothing reads this around it, as it reads
/// [`crate::budget::allocations`]. It exists only under `debug_assertions`,
/// so a release build pays nothing for it.
#[cfg(debug_assertions)]
#[must_use]
pub fn key_parses() -> usize {
    KEY_PARSES.with(std::cell::Cell::get)
}

/// The `i64` a canonical decimal key denotes, or `None` if the key is not one.
///
/// Canonical means what PHP means by it: an optional `-`, then either `0` or a
/// digit run with no leading zero, and the whole thing in range. `"08"` and
/// `"-0"` are therefore ordinary string keys that collide with nothing, which
/// is `rule:types/arrays`'s "which subscripts collide does not change".
fn integer_key(bytes: &[u8]) -> Option<i64> {
    #[cfg(debug_assertions)]
    KEY_PARSES.with(|c| c.set(c.get().wrapping_add(1)));
    let (negative, digits) = match bytes.split_first() {
        Some((b'-', rest)) => (true, rest),
        _ => (false, bytes),
    };
    match digits {
        [] => return None,
        [b'0'] if !negative => {}
        [b'0', ..] => return None,
        _ => {}
    }
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    text.parse::<i64>().ok()
}

/// `index`'s decimal key, written into `buf` on the stack. A lookup borrows the
/// answer and allocates nothing; a write copies it into the one [`NvsStr`] the
/// table keeps. `crate::helpers::write_decimal` writes it, so a key and
/// `$i as string` are always the same text.
fn int_key_bytes(index: i64, buf: &mut [u8; crate::helpers::DECIMAL_MAX]) -> &[u8] {
    crate::helpers::write_decimal(index < 0, index.unsigned_abs(), buf)
}

/// [`int_key_bytes`] for a position, which is never negative.
fn slot_key_bytes(slot: usize, buf: &mut [u8; crate::helpers::DECIMAL_MAX]) -> &[u8] {
    crate::helpers::write_decimal(false, slot as u64, buf)
}

/// The position a canonical decimal key names in the packed form, whatever the
/// array's length — `None` for every key that is not one, a negative one
/// included.
fn packed_index(key: &[u8]) -> Option<usize> {
    usize::try_from(integer_key(key)?).ok()
}

/// The `deny` set reaches every method here, because the array primitives
/// call them: `rule:errors/helper-abi` says no program may reach a panic in a
/// primitive.
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
impl Table {
    /// Records that `key` was used, so a later `$a[]` append does not collide
    /// with it — PHP 8.3's rule, which counts a negative key too.
    fn note_key(&mut self, key: &[u8]) {
        if let Some(number) = integer_key(key) {
            self.note_index(number);
        }
    }

    /// The same, for a key that arrived as an integer and was never rendered —
    /// [`Table::set_index`]'s half of [`Table::note_key`].
    fn note_index(&mut self, number: i64) {
        let after = number.saturating_add(1);
        self.next_index = Some(match self.next_index {
            None => after,
            Some(current) => current.max(after),
        });
    }

    /// How many entries the array holds — the array's `count()`.
    fn len(&self) -> usize {
        match &self.shape {
            Shape::Packed(values) => values.len(),
            Shape::Hashed(hashed) => hashed.live,
        }
    }

    /// Converts the packed form to the hash form and answers the hash, or
    /// answers the hash the table already held.
    ///
    /// This is the **only** place the packed invariant is given up, so every
    /// operation that cannot hold it — a gap, a non-numeric key, a `"08"`, a
    /// removal from the middle — is one call to this and then the ordinary
    /// hash-form path. Materializing the keys here is what makes it O(n): the
    /// bet the module docs state is that a list is written as a list.
    ///
    /// The hash form reserves what the packed vector had reserved, so an
    /// array built with [`NvsArray::with_capacity`] keeps its room when its
    /// first key is not `"0"`. **What it spends:** an index sized to the
    /// vector's capacity, which is at most twice its length.
    ///
    /// That room is asked of the request's memory ceiling first, so a builder
    /// that reserved a long list and then writes string keys is stopped at the
    /// ceiling and not at several times it. A refusal ends the request, and
    /// the map then has the last value alone, under the empty key: a map of
    /// the right type that costs one entry. Every other value is released
    /// here, also where only a key's own string was refused.
    fn hashed_mut(&mut self) -> &mut Hashed {
        if let Shape::Packed(values) = &mut self.shape {
            let packed = std::mem::take(values);
            let index = index_bytes(packed.capacity());
            let entries = packed.capacity().saturating_mul(size_of::<Option<Entry>>());
            let fits = crate::budget::affords(entries.saturating_add(index));
            let reserve = if fits { packed.capacity() } else { 0 };
            let mut hashed = Hashed {
                entries: Vec::with_capacity(reserve),
                index: Index::with_capacity_and_hasher(reserve, Default::default()),
                live: 0,
                first: 0,
            };
            for (index, value) in packed.into_iter().enumerate() {
                let mut buf = [0; crate::helpers::DECIMAL_MAX];
                let rendered = if fits {
                    slot_key_bytes(index, &mut buf)
                } else {
                    &[]
                };
                if let Some(displaced) = hashed.set(NvsStr::new(rendered), value) {
                    release_taken(displaced);
                }
            }
            self.shape = Shape::Hashed(hashed);
        }
        #[expect(
            clippy::unreachable,
            reason = "no program reaches this: the packed form was converted just above"
        )]
        let Shape::Hashed(hashed) = &mut self.shape else {
            unreachable!("the packed form was converted just above")
        };
        hashed
    }

    /// The value at `key`, borrowed: no reference is added, the same way
    /// `nvs_ir::ir::InstKind::FieldGet` reads a property.
    fn get(&self, key: KeyRef<'_>) -> Option<Value> {
        match &self.shape {
            Shape::Packed(values) => values.get(packed_index(key.bytes())?).copied(),
            Shape::Hashed(hashed) => hashed.get(key),
        }
    }

    /// Inserts or overwrites, taking over `key`'s and `value`'s references and
    /// handing back whatever it displaced for the caller to release.
    ///
    /// An overwrite keeps the existing entry's position and its existing key
    /// allocation, so `$a["k"] = 1; $a["k"] = 2;` does not move `"k"` to the
    /// end — PHP's own behaviour, and what `rule:types/arrays`'s "iteration order is
    /// insertion order, always" means for a repeated write.
    ///
    /// The packed form holds for a write at an existing position or at exactly
    /// the next one; anything else degrades first. The `key` it was handed is
    /// dropped rather than stored in that case — the packed form has no use for
    /// it, which is the whole saving.
    fn set(&mut self, key: NvsStr, value: Value) -> Option<Value> {
        self.written |= written_bit(value.tag_byte());
        self.note_key(key.as_bytes());
        if let Shape::Packed(values) = &mut self.shape
            && let Some(slot) = packed_index(key.as_bytes()).filter(|slot| *slot <= values.len())
        {
            return replace_or_push(values, slot, value);
        }
        self.hashed_mut().set(key, value)
    }

    /// [`Table::set`] for a key that is already live, borrowed rather than
    /// owned: the entry keeps its key and its position, so nothing is built.
    /// Hands `value` back where `key` is absent. The append counter needs no
    /// note, since it saw `key` when the entry was inserted.
    fn overwrite(&mut self, key: KeyRef<'_>, value: Value) -> Result<Value, Value> {
        // A bit for a write that finds no key is harmless: the word may name
        // more than the table has.
        self.written |= written_bit(value.tag_byte());
        match &mut self.shape {
            Shape::Packed(values) => {
                match packed_index(key.bytes()).and_then(|slot| values.get_mut(slot)) {
                    Some(held) => Ok(std::mem::replace(held, value)),
                    None => Err(value),
                }
            }
            Shape::Hashed(hashed) => hashed.overwrite(key, value),
        }
    }

    /// [`Table::get`] reached by the integer the subscript already was, with
    /// **no decimal rendered and nothing allocated** while the shape is packed
    /// — `$a[$i]`'s whole point.
    ///
    /// A negative index answers `None` from the packed form directly, because
    /// `"−1"` is a key the packed invariant forbids. The hash form renders the
    /// decimal into a stack buffer with [`int_key_bytes`], so it allocates
    /// nothing either.
    fn get_index(&self, index: i64) -> Option<Value> {
        match &self.shape {
            Shape::Packed(values) => values.get(usize::try_from(index).ok()?).copied(),
            Shape::Hashed(hashed) => {
                let mut buf = [0; crate::helpers::DECIMAL_MAX];
                hashed.get(KeyRef::bare(int_key_bytes(index, &mut buf)))
            }
        }
    }

    /// [`Table::set`] reached the same way, allocating no key while the shape
    /// is packed and the write lands at an existing position or exactly the
    /// next one. The counter is advanced from the integer itself, so a write
    /// that *does* degrade still leaves `$a[]` appending where PHP's would.
    fn set_index(&mut self, index: i64, value: Value) -> Option<Value> {
        self.written |= written_bit(value.tag_byte());
        self.note_index(index);
        if let Shape::Packed(values) = &mut self.shape
            && let Some(slot) = usize::try_from(index)
                .ok()
                .filter(|slot| *slot <= values.len())
        {
            return replace_or_push(values, slot, value);
        }
        let mut buf = [0; crate::helpers::DECIMAL_MAX];
        let key = NvsStr::new(int_key_bytes(index, &mut buf));
        self.hashed_mut().set(key, value)
    }

    /// Whether the key `$a[]` would append under is already live — PHP 8.5's
    /// *"Cannot add element to the array as the next element is already
    /// occupied"*, and the one state [`Table::append`] cannot serve.
    ///
    /// Only a saturated counter can name a live key: [`Table::note_index`]
    /// leaves every other counter strictly greater than the key that moved it.
    /// So the comparison short-circuits on every ordinary append, and the
    /// lookup behind it runs only for a program that has actually used
    /// `i64::MAX` as a key — which is what keeps the refusal off the hot path.
    fn next_is_occupied(&self) -> bool {
        self.next_index == Some(i64::MAX) && self.get_index(i64::MAX).is_some()
    }

    /// The value one step of a nested write names, borrowed. An append names
    /// no entry, because it always starts a fresh row.
    fn row_at(&self, step: PathKey<'_>) -> Option<Value> {
        match step {
            PathKey::Str(key) => self.get(KeyRef::of(key)),
            PathKey::Index(index) => self.get_index(index),
            PathKey::Append => None,
        }
    }

    /// Removes the entry one step of a nested `unset` names, as
    /// [`Table::remove`] does. An append names no entry.
    fn remove_at(&mut self, step: PathKey<'_>) -> Option<Value> {
        match step {
            PathKey::Str(key) => self.remove(KeyRef::of(key)),
            PathKey::Index(index) => {
                let mut buf = [0; crate::helpers::DECIMAL_MAX];
                self.remove(KeyRef::bare(int_key_bytes(index, &mut buf)))
            }
            PathKey::Append => None,
        }
    }

    /// The slot of the entry one step of a nested write names, so the walk
    /// can write the row it holds without taking it out of the table. The
    /// writer may store any tag there, so the table's tag word learns
    /// [`WRITTEN_UNKNOWN`] and a typed check of this array walks it.
    fn row_slot(&mut self, step: PathKey<'_>) -> Option<&mut Value> {
        self.written |= WRITTEN_UNKNOWN;
        match &mut self.shape {
            Shape::Packed(values) => {
                let slot = match step {
                    PathKey::Str(key) => packed_index(key.as_bytes())?,
                    PathKey::Index(index) => usize::try_from(index).ok()?,
                    PathKey::Append => return None,
                };
                values.get_mut(slot)
            }
            Shape::Hashed(hashed) => {
                let at = match step {
                    PathKey::Str(key) => hashed.find(KeyRef::of(key))?,
                    PathKey::Index(index) => {
                        let mut buf = [0; crate::helpers::DECIMAL_MAX];
                        hashed.find(KeyRef::bare(int_key_bytes(index, &mut buf)))?
                    }
                    PathKey::Append => return None,
                };
                Some(&mut hashed.indexed_mut(at).value)
            }
        }
    }

    /// Stores `value` where one step of a nested write names, taking over its
    /// reference and handing back what it displaced. A `string` key is
    /// retained, because the table keeps it. An append hands `value` back where
    /// [`Table::next_is_occupied`].
    fn store(&mut self, step: PathKey<'_>, value: Value) -> Result<Option<Value>, Value> {
        match step {
            PathKey::Str(key) => Ok(self.set(key.clone(), value)),
            PathKey::Index(index) => Ok(self.set_index(index, value)),
            PathKey::Append => self.append(value),
        }
    }

    /// Appends under the next integer key, or hands `value` back untouched
    /// where [`Table::next_is_occupied`] says there is no next key to use.
    ///
    /// A packed array whose counter is its own length — every list that has
    /// not had an entry removed — pushes, and that is the path with no key
    /// rendering, no allocation and no hashing at all.
    ///
    /// `Ok(Some(value))` is an append whose key string the memory limit
    /// refused. The table is unchanged, the request is over, and the caller
    /// releases the value once the table is no longer borrowed.
    fn append(&mut self, value: Value) -> Result<Option<Value>, Value> {
        if self.next_is_occupied() {
            return Err(value);
        }
        self.written |= written_bit(value.tag_byte());
        let counter = self.next_index.unwrap_or(0);
        if let Shape::Packed(values) = &mut self.shape
            && usize::try_from(counter).is_ok_and(|next| next == values.len())
        {
            values.push_back(value);
            self.next_index = Some(counter.saturating_add(1));
            return Ok(None);
        }
        let mut buf = [0; crate::helpers::DECIMAL_MAX];
        let key = NvsStr::new(int_key_bytes(counter, &mut buf));
        // An integer key has at least one digit, so an empty one was refused.
        if key.as_bytes().is_empty() {
            return Ok(Some(value));
        }
        self.note_key(key.as_bytes());
        let displaced = self.hashed_mut().set(key, value);
        debug_assert!(
            displaced.is_none(),
            "the append counter never names a live key"
        );
        Ok(displaced)
    }

    /// Room for `additional` more entries in whichever form is held, or
    /// `false` — [`NvsArray::try_reserve`] owns what the answer promises.
    fn try_reserve(&mut self, additional: usize) -> bool {
        match &mut self.shape {
            Shape::Packed(values) => values.try_reserve(additional).is_ok(),
            Shape::Hashed(hashed) => hashed.try_reserve(additional),
        }
    }

    /// The bytes one more entry asks the allocator for — the ask
    /// [`crate::budget::affords`] is given in front of a write, and `0` while
    /// the storage it lands in already has room for it.
    ///
    /// Both stores an insert grows are counted, because the hash form grows
    /// the order and the index together. Each doubles, so one that is full
    /// moves the balance by what it already holds while one with room moves it
    /// by nothing. The old store is there too until the entries have moved. It
    /// is not asked for, so an array that fits after the move is not refused.
    ///
    /// A write landing on a key already present is priced as the insert it
    /// might be. Telling the two apart costs the lookup the write is about to
    /// make anyway, and the whole difference between the two answers is one
    /// growth.
    fn growth_cost(&self) -> usize {
        match &self.shape {
            Shape::Packed(values) => amortized(values.len(), values.capacity(), size_of::<Value>()),
            Shape::Hashed(hashed) => amortized(
                hashed.entries.len(),
                hashed.entries.capacity(),
                size_of::<Option<Entry>>(),
            )
            .saturating_add(index_growth(
                hashed.index.len(),
                hashed.index.capacity(),
                1,
            )),
        }
    }

    /// The bytes [`Table::try_reserve`] adds to the balance for `additional`
    /// more entries, priced the way [`Table::growth_cost`] prices one: the
    /// difference between the grown store and the one it replaces, and `0`
    /// while there is room.
    fn reserve_cost(&self, additional: usize) -> usize {
        match &self.shape {
            Shape::Packed(values) => reserved(
                values.len(),
                values.capacity(),
                additional,
                size_of::<Value>(),
            ),
            Shape::Hashed(hashed) => reserved(
                hashed.entries.len(),
                hashed.entries.capacity(),
                additional,
                size_of::<Option<Entry>>(),
            )
            .saturating_add(index_growth(
                hashed.index.len(),
                hashed.index.capacity(),
                additional,
            )),
        }
    }

    /// The bytes a change that ends as a list of `additional` more entries
    /// asks for: a list's own growth, and on a map the list [`Table::renumber`]
    /// builds and that list's growth. The map's store is freed after, and is
    /// not asked for. A map that is asked its own growth here asks about a
    /// store that is never allocated.
    fn list_cost(&self, additional: usize) -> usize {
        match &self.shape {
            Shape::Packed(_) => self.reserve_cost(additional),
            Shape::Hashed(hashed) => hashed
                .live
                .saturating_mul(size_of::<Value>())
                .saturating_add(reserved(
                    hashed.live,
                    hashed.live,
                    additional,
                    size_of::<Value>(),
                )),
        }
    }

    /// The bytes a copy-on-write separation of this table asks for: the
    /// entries with their holes, an index of the live ones, and no room past
    /// them, which is what [`Table::separate`] reserves.
    fn separation_cost(&self) -> usize {
        match &self.shape {
            Shape::Packed(values) => values.len().saturating_mul(size_of::<Value>()),
            Shape::Hashed(hashed) => hashed
                .entries
                .len()
                .saturating_mul(size_of::<Option<Entry>>())
                .saturating_add(index_bytes(hashed.live)),
        }
    }

    /// [`Table::separation_cost`] and the growth of the copy for one more
    /// entry, which doubles the full stores the copy has.
    fn separated_write_cost(&self) -> usize {
        match &self.shape {
            Shape::Packed(_) => self.separation_cost().saturating_mul(2),
            Shape::Hashed(hashed) => hashed
                .entries
                .len()
                .saturating_mul(2)
                .saturating_mul(size_of::<Option<Entry>>())
                .saturating_add(index_bytes(hashed.live.saturating_add(1))),
        }
    }

    /// Removes `key`, handing back the value for the caller to release.
    ///
    /// A packed array stays packed when the key removed is the last one, and
    /// degrades for any other position — a hole is exactly what the invariant
    /// forbids. The counter is untouched either way, so
    /// `$a = [1,2,3]; unset($a[2]); $a[] = 9;` appends at `3` in both shapes,
    /// which is what PHP 8.5 does.
    fn remove(&mut self, key: KeyRef<'_>) -> Option<Value> {
        if let Shape::Packed(values) = &mut self.shape {
            match packed_index(key.bytes()).filter(|slot| *slot < values.len()) {
                None => return None,
                Some(slot) if Some(slot) == values.len().checked_sub(1) => {
                    return values.pop_back();
                }
                Some(_) => {}
            }
        }
        self.hashed_mut().remove(key)
    }

    /// One past the last slot, holes included — the range [`Table::next_slot`]
    /// walks.
    fn slot_end(&self) -> usize {
        match &self.shape {
            Shape::Packed(values) => values.len(),
            Shape::Hashed(hashed) => hashed.entries.len(),
        }
    }

    /// The position of the first live entry at or after `from`, or `None` when
    /// there is none — one `foreach` step.
    fn next_slot(&self, from: usize) -> Option<usize> {
        match &self.shape {
            Shape::Packed(values) => (from < values.len()).then_some(from),
            Shape::Hashed(hashed) => hashed.next_slot(from),
        }
    }

    /// The key at `slot`, as a fresh reference the caller owns — synthesized
    /// from the position itself in the packed form, so `foreach ($a as $v)`,
    /// which never asks, never pays for one.
    fn key_at(&self, slot: usize) -> Option<NvsStr> {
        match &self.shape {
            Shape::Packed(values) => {
                let mut buf = [0; crate::helpers::DECIMAL_MAX];
                (slot < values.len()).then(|| NvsStr::new(slot_key_bytes(slot, &mut buf)))
            }
            Shape::Hashed(hashed) => hashed.at(slot).map(|entry| entry.key.clone()),
        }
    }

    /// The key at `slot` in whichever form the shape already holds it, so
    /// **nothing is rendered and nothing is allocated** while the array is
    /// packed — [`SlotKey`] says which callers that is for.
    fn slot_key(&self, slot: usize) -> Option<SlotKey> {
        match &self.shape {
            // A vector holds at most `isize::MAX` entries, so every position
            // fits an `i64`.
            Shape::Packed(values) => (slot < values.len())
                .then(|| i64::try_from(slot).ok())
                .flatten()
                .map(SlotKey::Index),
            Shape::Hashed(hashed) => hashed.at(slot).map(|entry| SlotKey::Str(entry.key.clone())),
        }
    }

    /// The value at `slot`, borrowed rather than retained.
    fn value_at(&self, slot: usize) -> Option<Value> {
        match &self.shape {
            Shape::Packed(values) => values.get(slot).copied(),
            Shape::Hashed(hashed) => hashed.at(slot).map(|entry| entry.value),
        }
    }

    /// Puts `value` at the live `slot` in place of the value there, and gives
    /// back the value it replaced for the caller to release. The key, the
    /// order and the shape do not change.
    fn replace_at(&mut self, slot: usize, value: Value) -> Value {
        self.written |= written_bit(value.tag_byte());
        let stored = match &mut self.shape {
            Shape::Packed(values) => values.get_mut(slot),
            Shape::Hashed(hashed) => hashed
                .entries
                .get_mut(slot)
                .and_then(Option::as_mut)
                .map(|entry| &mut entry.value),
        };
        #[expect(
            clippy::expect_used,
            reason = "no program reaches this: `NvsArray::map_values` gives it a \
                      slot `next_slot` named in a copy nothing else can name"
        )]
        let stored = stored.expect("replace_at is only given a live slot");
        std::mem::replace(stored, value)
    }

    /// A separated copy: the same entries in the same shape and the same
    /// order, each key and value retained.
    fn separate(&self) -> Self {
        let shape = match &self.shape {
            Shape::Packed(values) => {
                for value in values {
                    #[expect(
                        unsafe_code,
                        reason = "every stored value is well-formed and kept alive by \
                                  the reference this table already owns, so adding one \
                                  more is exactly what the copy needs to own"
                    )]
                    unsafe {
                        value.retain();
                    }
                }
                Shape::Packed(values.clone())
            }
            Shape::Hashed(hashed) => Shape::Hashed(hashed.separate()),
        };
        Self {
            next_index: self.next_index,
            written: self.written,
            shape,
        }
    }

    /// Empties the table, handing back every value it held for the caller to
    /// store again or release, as [`Table::rekey`] does. Each key is an
    /// ordinary string owning no Novis value, so dropping the storage frees the
    /// keys directly.
    fn take_values(&mut self) -> Vec<Value> {
        match &mut self.shape {
            Shape::Packed(values) => Vec::from(std::mem::take(values)),
            Shape::Hashed(hashed) => {
                // Sized to the live count once: the entries have holes, so
                // collecting them would grow the result from nothing.
                let mut values = Vec::with_capacity(hashed.live);
                values.extend(
                    std::mem::take(&mut hashed.entries)
                        .into_iter()
                        .flatten()
                        .map(|entry| entry.value),
                );
                hashed.index.clear();
                hashed.live = 0;
                hashed.first = 0;
                values
            }
        }
    }

    /// The slot of the last live entry: one step on a list, and on a map a
    /// walk backward past the holes at its end.
    fn last_slot(&self) -> Option<usize> {
        match &self.shape {
            Shape::Packed(values) => values.len().checked_sub(1),
            Shape::Hashed(hashed) => hashed.last_slot(),
        }
    }

    /// The slot of the live entry at `position` in iteration order: one step
    /// on a list and on a map whose holes are all in front, a walk otherwise.
    fn slot_of_position(&self, position: usize) -> Option<usize> {
        match &self.shape {
            Shape::Packed(values) => (position < values.len()).then_some(position),
            Shape::Hashed(hashed) => hashed.slot_of_position(position),
        }
    }

    /// Makes the table the list of its values in order: every key is
    /// discarded, and the next append writes the list's length.
    fn renumber(&mut self) {
        if let Shape::Hashed(hashed) = &mut self.shape {
            let mut values = VecDeque::with_capacity(hashed.live);
            values.extend(
                std::mem::take(&mut hashed.entries)
                    .into_iter()
                    .flatten()
                    .map(|entry| entry.value),
            );
            self.shape = Shape::Packed(values);
        }
        self.next_index = list_counter(self.len());
    }

    /// Keeps the live entries at positions `start..end` and releases every
    /// other one. O(k) for the k entries released on a list, and on a map
    /// whose window keeps its keys. A renumbered window of a map rebuilds the
    /// list of what it keeps.
    fn keep_window(&mut self, start: usize, end: usize, renumber: bool) {
        let count = self.len();
        let end = end.min(count);
        let start = start.min(end);
        if let Shape::Packed(values) = &mut self.shape
            && (renumber || start == 0)
        {
            for _ in end..count {
                if let Some(value) = values.pop_back() {
                    release_taken(value);
                }
            }
            for _ in 0..start {
                if let Some(value) = values.pop_front() {
                    release_taken(value);
                }
            }
            free_room(values);
            self.next_index = list_counter(values.len());
            return;
        }
        self.hashed_mut().keep_window(start, end);
        if renumber {
            self.renumber();
        }
    }

    /// Puts `front` before the first entry and renumbers the whole table, so
    /// the result is a list. A list with room in front writes into it and
    /// moves nothing; one without grows by doubling. The caller has reserved
    /// the room.
    fn prepend(&mut self, front: Vec<Value>) {
        self.written |= written_of(&front);
        self.renumber();
        if let Shape::Packed(values) = &mut self.shape {
            values.reserve(front.len());
            for value in front.into_iter().rev() {
                values.push_front(value);
            }
        }
        self.next_index = list_counter(self.len());
    }

    /// Releases the live entries at positions `start..end`, puts `new` in
    /// their place and renumbers the whole table, so the result is a list. A
    /// window at the front is [`Table::keep_window`] then [`Table::prepend`],
    /// and moves no entry after it. Elsewhere the entries before the window
    /// stay where they are and the ones after it move once. The caller has
    /// reserved the room. O(the entries released, added and after the
    /// window), and a map is renumbered first, in O(n).
    fn replace_window(&mut self, start: usize, end: usize, new: Vec<Value>) {
        let end = end.min(self.len());
        let start = start.min(end);
        if start == 0 {
            self.keep_window(end, usize::MAX, true);
            self.prepend(new);
            return;
        }
        self.written |= written_of(&new);
        self.renumber();
        if let Shape::Packed(values) = &mut self.shape {
            for value in values.drain(start..end) {
                release_taken(value);
            }
            let added = new.len();
            values.extend(new);
            if let Some(tail) = values.make_contiguous().get_mut(start..) {
                tail.rotate_right(added);
            }
            free_room(values);
        }
        self.next_index = list_counter(self.len());
    }

    /// Reorders the live entries so position `i` holds the entry that was at
    /// position `plan[i]`. `false`, and nothing changed, where `plan` is not
    /// a permutation of the positions. O(n).
    ///
    /// Up to [`WORD_PLAN`] entries follow the plan's cycles with swaps in their
    /// own storage, and allocate nothing ([`swap_into_order`]).
    ///
    /// More entries are gathered in the plan's order into a second table and
    /// copied back, so the array keeps its storage. Nothing here polls the
    /// request's deadline, because a reorder cannot stop half way, so it has to
    /// be short. Each read of a gather stands alone, and the processor runs many
    /// at once, while each swap waits for the one before it. With a million
    /// numbers on a busy machine the swaps took over 50 ms, which is longer than
    /// a poll may take.
    fn permute(&mut self, plan: &[usize], renumber: bool) -> bool {
        let count = self.len();
        if !is_permutation(plan, count) {
            return false;
        }
        let identity = plan.iter().enumerate().all(|(at, from)| at == *from);
        match &mut self.shape {
            Shape::Packed(values) if renumber || identity => {
                if !identity && count <= WORD_PLAN {
                    swap_into_order(values.make_contiguous(), plan);
                } else if !identity {
                    let items = values.make_contiguous();
                    let mut moved = Vec::with_capacity(count);
                    moved.extend(plan.iter().filter_map(|from| items.get(*from).copied()));
                    items.copy_from_slice(&moved);
                }
                if renumber {
                    self.next_index = list_counter(values.len());
                }
                return true;
            }
            _ => {}
        }
        let hashed = self.hashed_mut();
        let gathered = count.saturating_mul(size_of::<Option<Entry>>());
        if hashed.live != count || (count > WORD_PLAN && !crate::budget::affords(gathered)) {
            // The memory limit refused the keys or the second table, so the
            // request is over and the order no longer matters.
            return true;
        }
        hashed.entries.retain(Option::is_some);
        if !identity && count <= WORD_PLAN {
            swap_into_order(hashed.entries.as_mut_slice(), plan);
        } else if !identity {
            let items = &mut hashed.entries;
            let mut moved = Vec::with_capacity(count);
            moved.extend(
                plan.iter()
                    .map(|from| items.get_mut(*from).and_then(Option::take)),
            );
            for (slot, entry) in items.iter_mut().zip(moved) {
                *slot = entry;
            }
        }
        hashed.reindex();
        if renumber {
            self.renumber();
        }
        true
    }

    /// Keeps the live entry at position `i` where `mask[i]` is `true` and
    /// releases the rest. `false`, and nothing changed, where the mask's
    /// length is not the count. O(n).
    fn keep_by_mask(&mut self, mask: &[bool], renumber: bool) -> bool {
        if mask.len() != self.len() {
            return false;
        }
        let only_the_end = mask.iter().skip_while(|keep| **keep).all(|keep| !*keep);
        if let Shape::Packed(values) = &mut self.shape
            && (renumber || only_the_end)
        {
            let mut kept = 0usize;
            for (at, keep) in mask.iter().enumerate() {
                let Some(value) = values.get(at).copied() else {
                    break;
                };
                if !*keep {
                    release_taken(value);
                } else if let Some(stored) = values.get_mut(kept) {
                    *stored = value;
                    kept = kept.saturating_add(1);
                }
            }
            values.truncate(kept);
            free_room(values);
            self.next_index = list_counter(kept);
            return true;
        }
        self.hashed_mut().keep_by_mask(mask);
        if renumber {
            self.renumber();
        }
        true
    }

    /// Puts `new[i]` in place of the value at position `i`, and releases the
    /// value it replaces. Keys, order and shape do not change. Hands `new`
    /// back where its length is not the count. O(n).
    fn rewrite_values(&mut self, new: Vec<Value>) -> Result<(), Vec<Value>> {
        if new.len() != self.len() {
            return Err(new);
        }
        self.written |= written_of(&new);
        match &mut self.shape {
            Shape::Packed(values) => {
                for (stored, value) in values.iter_mut().zip(new) {
                    release_taken(std::mem::replace(stored, value));
                }
            }
            Shape::Hashed(hashed) => {
                for (entry, value) in hashed.entries.iter_mut().flatten().zip(new) {
                    release_taken(std::mem::replace(&mut entry.value, value));
                }
            }
        }
        Ok(())
    }

    /// The bytes [`Table::rekey`] asks for to make a list of these keys: the
    /// values of a map, and a second list where a key repeats. Keys that make a
    /// map cost nothing here, because [`Table::hashed_mut`] asks for itself.
    fn rekey_cost(&self, keys: &[NvsStr]) -> usize {
        let Some(length) = list_length(keys) else {
            return 0;
        };
        let taken = match &self.shape {
            Shape::Packed(_) => 0,
            Shape::Hashed(hashed) => hashed.live,
        };
        let repeats = if length == self.len() { 0 } else { length };
        taken
            .saturating_add(repeats)
            .saturating_mul(size_of::<Value>())
    }

    /// Gives the live entry at position `i` the key `keys[i]`, rebuilding
    /// the index in the same table. A key that repeats an earlier one writes
    /// its value into the earlier entry, as `$a[$k] = $v` would, and leaves a
    /// hole. The append counter is the one these keys give. Hands `keys` back
    /// where its length is not the count. O(n).
    ///
    /// The result has the shape a build from these keys has: keys a list
    /// would take one by one ([`list_length`]) make a list, and any other
    /// keys a map. So a later cut appends where it does on a built array.
    fn rekey(&mut self, keys: Vec<NvsStr>) -> Result<(), Vec<NvsStr>> {
        if keys.len() != self.len() {
            return Err(keys);
        }
        if let Some(length) = list_length(&keys) {
            let values = self.take_values();
            let list = if length == values.len() {
                // Every key is new and in order, so the values are the list.
                VecDeque::from(values)
            } else {
                let mut list = VecDeque::with_capacity(length);
                for (key, value) in keys.iter().zip(values) {
                    let slot = packed_index(key.as_bytes()).unwrap_or(usize::MAX);
                    if let Some(old) = replace_or_push(&mut list, slot, value) {
                        release_taken(old);
                    }
                }
                list
            };
            self.shape = Shape::Packed(list);
            self.next_index = list_counter(length);
            return Ok(());
        }
        self.next_index = None;
        for key in &keys {
            self.note_key(key.as_bytes());
        }
        self.hashed_mut().rekey(keys);
        Ok(())
    }
}

/// The length of the list a build that writes `keys` one by one ends with,
/// where every write keeps it a list: each key is a position already written
/// or the next one. `None` where one key would make it a map. O(n).
fn list_length(keys: &[NvsStr]) -> Option<usize> {
    let mut length = 0usize;
    for key in keys {
        let slot = packed_index(key.as_bytes())?;
        if slot > length {
            return None;
        }
        if slot == length {
            length = length.saturating_add(1);
        }
    }
    Some(length)
}

/// The append counter of a list of `len` entries: the next append writes
/// `len`, and an empty list has used no key, as a fresh array has not.
fn list_counter(len: usize) -> Option<i64> {
    (len > 0).then(|| i64::try_from(len).unwrap_or(i64::MAX))
}

/// Frees a list's room once it is more than three times what the list holds,
/// keeping room for as many entries again. A list cut down a step at a time
/// reallocates O(log n) times, and holds at most four times its entries.
fn free_room(values: &mut VecDeque<Value>) {
    if values.capacity() > FIRST_SLOTS && values.len().saturating_mul(4) < values.capacity() {
        values.shrink_to(values.len().saturating_mul(2));
    }
}

/// Releases the reference a table held for `value`, which it has just taken
/// out or is about to write over.
///
/// The release may run the `finally` of a generator, which is program code,
/// while the table is borrowed for writing. That code cannot reach this table.
/// The array has one owner, the running member, and a member is lent the array
/// of a slot the program can still name only where no element is or holds an
/// object (`nvs_ir`'s `callbacks_are_quiet`). A table reached all the same
/// stops at its `RefCell`, and reads no freed value.
fn release_taken(value: Value) {
    #[expect(
        unsafe_code,
        reason = "the table owned exactly one reference to the value, and \
                  nothing reads the table's copy of it after this"
    )]
    unsafe {
        crate::release::release_value(value);
    }
}

/// The longest reorder plan whose positions fit the bits of one word.
const WORD_PLAN: usize = 64;

/// Whether `plan` names every position under `count` once. A plan longer than
/// [`WORD_PLAN`] allocates `count` bytes.
fn is_permutation(plan: &[usize], count: usize) -> bool {
    if plan.len() != count {
        return false;
    }
    if count <= WORD_PLAN {
        let mut seen = 0u64;
        return plan.iter().all(|from| {
            let bit = 1u64 << (from % WORD_PLAN);
            let fresh = *from < count && seen & bit == 0;
            seen |= bit;
            fresh
        });
    }
    let mut seen = vec![false; count];
    plan.iter().all(|from| {
        seen.get_mut(*from)
            .is_some_and(|mark| !std::mem::replace(mark, true))
    })
}

/// Reorders `items` so `items[i]` is what was at `plan[i]`, by following each
/// cycle of the plan with swaps. `plan` is a checked permutation of at most
/// [`WORD_PLAN`] positions, so one word says which of them are done.
fn swap_into_order<T>(items: &mut [T], plan: &[usize]) {
    let mut done = 0u64;
    for start in 0..items.len() {
        let mut target = start;
        while done & (1u64 << (target % WORD_PLAN)) == 0 {
            done |= 1u64 << (target % WORD_PLAN);
            let Some(source) = plan.get(target).copied().filter(|from| *from != start) else {
                break;
            };
            items.swap(target, source);
            target = source;
        }
    }
}

/// Writes `value` at `slot` of a packed vector and gives back the value it
/// replaced, or appends it where `slot` is one past the end. The caller has
/// already checked that `slot` is at most the length.
fn replace_or_push(values: &mut VecDeque<Value>, slot: usize, value: Value) -> Option<Value> {
    if let Some(held) = values.get_mut(slot) {
        return Some(std::mem::replace(held, value));
    }
    values.push_back(value);
    None
}

/// The `deny` set reaches every method here for [`Table`]'s reason.
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
impl Hashed {
    /// The value at `key`, borrowed: no reference is added, the same way
    /// `nvs_ir::ir::InstKind::FieldGet` reads a property.
    fn get(&self, key: KeyRef<'_>) -> Option<Value> {
        let slot = self.find(key)?;
        self.at(slot).map(|entry| entry.value)
    }

    /// The live entry the index files at `slot`.
    fn indexed_mut(&mut self, slot: usize) -> &mut Entry {
        #[expect(
            clippy::expect_used,
            reason = "no program reaches this: the index files a slot only while \
                      its entry is live, and `remove` and `compact` keep the two in step"
        )]
        let entry = self
            .entries
            .get_mut(slot)
            .and_then(Option::as_mut)
            .expect("an indexed slot is always live");
        entry
    }

    /// The position `key` is indexed at, hashing it only if its digest is not
    /// cached yet.
    fn find(&self, key: KeyRef<'_>) -> Option<usize> {
        self.index.get(&key as &dyn Lookup).copied()
    }

    /// Inserts or overwrites, taking over `key`'s and `value`'s references and
    /// handing back whatever it displaced for the caller to release. The
    /// append counter is [`Table`]'s, and is already up to date by here.
    ///
    /// One index probe serves both outcomes, so even a key that caches no
    /// digest, a literal, is hashed once.
    fn set(&mut self, key: NvsStr, value: Value) -> Option<Value> {
        let slot = self.entries.len();
        match self.index.entry(Filed(key.clone())) {
            std::collections::hash_map::Entry::Occupied(found) => {
                let at = *found.get();
                let entry = self.indexed_mut(at);
                Some(std::mem::replace(&mut entry.value, value))
            }
            std::collections::hash_map::Entry::Vacant(room) => {
                room.insert(slot);
                self.entries.push(Some(Entry { key, value }));
                // `live` counts entries of a vector, so it stays far below `usize::MAX`.
                self.live = self.live.saturating_add(1);
                None
            }
        }
    }

    /// Replaces the value of the live entry at `key`, handing back the one it
    /// displaced, or hands `value` back where `key` is absent.
    fn overwrite(&mut self, key: KeyRef<'_>, value: Value) -> Result<Value, Value> {
        let Some(slot) = self.find(key) else {
            return Err(value);
        };
        let entry = self.indexed_mut(slot);
        Ok(std::mem::replace(&mut entry.value, value))
    }

    /// Room for `additional` more entries in both of the vectors an insertion
    /// grows — the order and the index — or `false` from whichever refused.
    fn try_reserve(&mut self, additional: usize) -> bool {
        self.entries.try_reserve(additional).is_ok() && self.index.try_reserve(additional).is_ok()
    }

    /// Removes `key`, handing back the value for the caller to release.
    ///
    /// Leaves a hole rather than shifting, then sweeps when the holes
    /// outnumber the live entries — see this module's docs.
    fn remove(&mut self, key: KeyRef<'_>) -> Option<Value> {
        let slot = self.index.remove(&key as &dyn Lookup)?;
        #[expect(
            clippy::expect_used,
            reason = "no program reaches this: the index files a slot only while \
                      its entry is live, and this removes the two together"
        )]
        let entry = self
            .entries
            .get_mut(slot)
            .and_then(Option::take)
            .expect("an indexed slot is always live");
        self.live = self.live.saturating_sub(1);
        if slot == self.first {
            self.first = self.next_slot(slot).unwrap_or(self.entries.len());
        }
        let value = entry.value;
        drop(entry.key);
        self.compact_if_sparse();
        Some(value)
    }

    /// Compacts once the holes are as many as the live entries, the front
    /// holes included. O(1) amortized for each removal that made a hole.
    fn compact_if_sparse(&mut self) {
        if self.entries.len() > 8 && self.entries.len() >= self.live.saturating_mul(2) {
            self.compact();
        }
    }

    /// Gives the entry at `from` the key `to`, at the same position, and
    /// answers whether it did. `to` must not be present already.
    fn rename(&mut self, from: KeyRef<'_>, to: NvsStr) -> bool {
        let Some(slot) = self.index.remove(&from as &dyn Lookup) else {
            return false;
        };
        self.index.insert(Filed(to.clone()), slot);
        let entry = self.indexed_mut(slot);
        drop(std::mem::replace(&mut entry.key, to));
        true
    }

    /// Drops every hole, then reindexes. O(entries), run only when at least
    /// half of them are holes, so removal stays O(1) amortized.
    fn compact(&mut self) {
        self.entries.retain(Option::is_some);
        self.first = 0;
        self.index.clear();
        // The holes are gone, so the n-th live entry is at position n.
        for (slot, entry) in self.entries.iter().flatten().enumerate() {
            self.index.insert(Filed(entry.key.clone()), slot);
        }
    }

    /// The position of the first live entry at or after `from`, or `None` when
    /// there is none — one `foreach` step. It starts at [`Hashed::first`], so
    /// the holes in front of the first live entry cost nothing.
    fn next_slot(&self, from: usize) -> Option<usize> {
        let from = from.max(self.first);
        self.entries
            .get(from..)?
            .iter()
            .position(Option::is_some)
            .map(|offset| from.saturating_add(offset))
    }

    /// The slot of the last live entry. It walks backward past the holes at
    /// the end, which compaction keeps to at most one per live entry.
    fn last_slot(&self) -> Option<usize> {
        self.entries
            .get(self.first..)?
            .iter()
            .rposition(Option::is_some)
            .map(|offset| self.first.saturating_add(offset))
    }

    /// The slot of the live entry at `position` in iteration order. One step
    /// when every hole is in front of [`Hashed::first`], and a walk over the
    /// slots from there otherwise.
    fn slot_of_position(&self, position: usize) -> Option<usize> {
        if position >= self.live {
            return None;
        }
        if self.entries.len().saturating_sub(self.first) == self.live {
            return Some(self.first.saturating_add(position));
        }
        self.entries
            .iter()
            .enumerate()
            .skip(self.first)
            .filter(|(_, entry)| entry.is_some())
            .nth(position)
            .map(|(slot, _)| slot)
    }

    /// Files every live entry under its slot again, after the entries moved.
    /// The index keeps its storage. O(n).
    fn reindex(&mut self) {
        self.index.clear();
        for (slot, entry) in self.entries.iter().enumerate() {
            if let Some(entry) = entry {
                self.index.insert(Filed(entry.key.clone()), slot);
            }
        }
        self.first = self.next_from(0);
    }

    /// The first live slot at or after `from`, or the end of the entries.
    fn next_from(&self, from: usize) -> usize {
        self.entries
            .get(from..)
            .and_then(|rest| rest.iter().position(Option::is_some))
            .map_or(self.entries.len(), |offset| from.saturating_add(offset))
    }

    /// Takes the live entry at `slot` out, unfiles its key and releases its
    /// value. The caller moves [`Hashed::first`] and compacts.
    fn release_slot(&mut self, slot: usize) {
        let Some(entry) = self.entries.get_mut(slot).and_then(Option::take) else {
            return;
        };
        self.index.remove(&KeyRef::of(&entry.key) as &dyn Lookup);
        self.live = self.live.saturating_sub(1);
        release_taken(entry.value);
    }

    /// Keeps the live entries at positions `start..end`, each under its own
    /// key. The entries after the window are popped off the end, and the
    /// ones before it leave holes that [`Hashed::first`] steps over. O(k) for
    /// the k entries released, plus the holes passed.
    fn keep_window(&mut self, start: usize, end: usize) {
        let mut behind = self.live.saturating_sub(end);
        while behind > 0 {
            let Some(cell) = self.entries.pop() else {
                break;
            };
            if let Some(entry) = cell {
                self.index.remove(&KeyRef::of(&entry.key) as &dyn Lookup);
                self.live = self.live.saturating_sub(1);
                release_taken(entry.value);
                behind = behind.saturating_sub(1);
            }
        }
        let mut slot = self.first;
        for _ in 0..start {
            slot = self.next_from(slot);
            self.release_slot(slot);
        }
        self.first = self.next_from(self.first.min(self.entries.len()));
        self.compact_if_sparse();
    }

    /// Keeps the live entry at position `i` where `mask[i]` is `true`, each
    /// under its own key, and releases the rest. O(slots).
    fn keep_by_mask(&mut self, mask: &[bool]) {
        let mut slot = self.first;
        for keep in mask {
            slot = self.next_from(slot);
            if !*keep {
                self.release_slot(slot);
            }
            slot = slot.saturating_add(1);
        }
        self.first = self.next_from(self.first);
        self.compact_if_sparse();
    }

    /// Gives the live entry at position `i` the key `keys[i]` and rebuilds
    /// the index in the same storage. A repeated key writes its value into
    /// the entry that took the key first, and leaves a hole. O(n).
    fn rekey(&mut self, keys: Vec<NvsStr>) {
        self.index.clear();
        let mut slot = self.first;
        for key in keys {
            slot = self.next_from(slot);
            let Some(mut entry) = self.entries.get_mut(slot).and_then(Option::take) else {
                break;
            };
            match self.index.entry(Filed(key.clone())) {
                std::collections::hash_map::Entry::Occupied(found) => {
                    let earlier = *found.get();
                    let held = &mut self.indexed_mut(earlier).value;
                    release_taken(std::mem::replace(held, entry.value));
                    self.live = self.live.saturating_sub(1);
                }
                std::collections::hash_map::Entry::Vacant(room) => {
                    room.insert(slot);
                    entry.key = key;
                    if let Some(cell) = self.entries.get_mut(slot) {
                        *cell = Some(entry);
                    }
                }
            }
            slot = slot.saturating_add(1);
        }
        self.first = self.next_from(self.first);
        self.compact_if_sparse();
    }

    /// The live entry at `slot`, if there is one.
    fn at(&self, slot: usize) -> Option<&Entry> {
        self.entries.get(slot)?.as_ref()
    }

    /// A separated copy: the same entries in the same order, each key and
    /// value retained.
    ///
    /// Shallow by construction, and correctly so — a nested array is itself
    /// copy-on-write, so retaining it shares its storage until whichever
    /// holder writes first separates it in turn.
    ///
    /// The copy keeps every hole where it was, so each entry has the same
    /// position in the copy. A by-value `foreach` whose body writes only the
    /// entry it is on walks its variable's current array by position
    /// (`nvs_ir::ownership`), and the first write may separate that array
    /// under the walk. **What it spends:** the copy carries the holes, which
    /// compaction keeps to at most one per live entry.
    fn separate(&self) -> Self {
        let mut copy = Self {
            entries: Vec::with_capacity(self.entries.len()),
            index: Index::with_capacity_and_hasher(self.live, Default::default()),
            live: self.live,
            first: self.first,
        };
        for entry in &self.entries {
            let Some(entry) = entry else {
                copy.entries.push(None);
                continue;
            };
            #[expect(
                unsafe_code,
                reason = "every stored value is well-formed and kept alive by \
                          the reference this table already owns, so adding one \
                          more is exactly what the copy needs to own"
            )]
            unsafe {
                entry.value.retain();
            }
            copy.index
                .insert(Filed(entry.key.clone()), copy.entries.len());
            copy.entries.push(Some(Entry {
                key: entry.key.clone(),
                value: entry.value,
            }));
        }
        copy
    }
}

/// The header every array pointer refers to.
///
/// `#[repr(C)]` with the reference count first so that the one field compiled
/// code may ever read inline sits at a fixed offset; everything behind it is
/// this module's business — see the module docs.
#[repr(C)]
pub struct ArrayHeader {
    /// How many owners hold this allocation. Reaching `0` frees it.
    refcount: Cell<usize>,
    /// The ordered hash. Behind a [`RefCell`] rather than reached through
    /// `&mut *ptr`, so the "only a uniquely owned array is mutated" rule is
    /// checked at runtime instead of remembered — the direction
    /// [AGENTS.md](/AGENTS.md)'s memory section asks for. Every
    /// mutator below drops the borrow before releasing anything, so no
    /// release can re-enter one. [`ArrayHeader::table_mut`] is the one way
    /// to borrow it for writing.
    table: RefCell<Table>,
    /// How far the searches of this array have gone since its last write,
    /// and the value index once a second search built it
    /// ([`value_index`]). **What it spends:** two words per array.
    search: Cell<value_index::Search>,
}

impl ArrayHeader {
    /// A header with one owner and `table`, never searched.
    fn with_table(table: Table) -> Self {
        Self {
            refcount: Cell::new(1),
            table: RefCell::new(table),
            search: Cell::new(value_index::Search::default()),
        }
    }

    /// The table, borrowed for writing. This is the one way any writer of
    /// this module reaches it, and it drops the value index, so no write can
    /// leave an index that names a value the table no longer holds. A dropped
    /// index makes the next build wait longer ([`value_index::written`]). An
    /// append keeps the index through [`ArrayHeader::append`]. **What it
    /// spends:** one swap of the search state per write.
    fn table_mut(&self) -> std::cell::RefMut<'_, Table> {
        self.search.set(value_index::written(self.search.take()));
        self.table.borrow_mut()
    }

    /// Appends `value` as [`Table::append`] does, and keeps the search state:
    /// an index takes the new value ([`value_index::appended`]).
    fn append(&self, value: Value) -> Result<Option<Value>, Value> {
        let search = self.search.take();
        let appended = self.table_mut().append(value);
        let search = match appended {
            Ok(None) => value_index::appended(&self.table.borrow(), search),
            Ok(Some(_)) | Err(_) => search,
        };
        self.search.set(search);
        appended
    }
}

/// Byte offset of the reference count within [`ArrayHeader`].
pub const ARRAY_REFCOUNT_OFFSET: usize = std::mem::offset_of!(ArrayHeader, refcount);

impl fmt::Debug for ArrayHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ArrayHeader")
            .field("refcount", &self.refcount.get())
            .field("count", &self.table.borrow().len())
            .finish()
    }
}

/// A key as the array's own shape holds it — [`NvsArray::slot_key`]'s answer.
///
/// [`NvsArray::key_at`] answers every key as an [`NvsStr`], which means a
/// packed list renders a decimal and allocates one per entry. A caller that
/// only means to *store* the entry under the same key, or to pass the key on
/// to a callback that may not want it, does not need that string built: the
/// `Index` arm carries the position itself, and [`NvsArray::set_index`] takes
/// it without rendering anything. `Core\Arr`'s `map`/`filter`/`reduce` are
/// the callers.
///
/// The `Str` arm carries a reference the receiver owns, exactly as `key_at`
/// does — dropping it releases.
#[derive(Debug, Clone)]
pub enum SlotKey {
    /// A packed array's key *is* its position; nothing was allocated to
    /// answer, and nothing has to be freed.
    Index(i64),
    /// A hashed array already holds its key as a string, so this is a
    /// reference to the one it holds and not a fresh rendering.
    Str(NvsStr),
}

impl SlotKey {
    /// The key as a string, rendering the decimal a packed array does not
    /// hold — the allocation this type exists to avoid making where nothing asks
    /// for one, paid here where something does.
    #[must_use]
    pub fn to_str(&self) -> NvsStr {
        match self {
            Self::Index(index) => {
                let mut buf = [0; crate::helpers::DECIMAL_MAX];
                NvsStr::new(int_key_bytes(*index, &mut buf))
            }
            Self::Str(key) => key.clone(),
        }
    }

    /// The key as a case of an enum whose cases have `tag`, or `None` when the
    /// key is not that enum's integer written in decimal (`rule:types/arrays`).
    ///
    /// The case's own value is not checked against the enum's cases here. A
    /// callback's parameter check does that, so a key that is no case throws
    /// there. A packed array's position is read with no string, and a map's
    /// key must be the decimal exactly, so `"08"` and `"+8"` give `None`.
    #[must_use]
    pub fn as_case(&self, tag: Tag) -> Option<Value> {
        let bits = match (self, tag) {
            (Self::Index(index), Tag::EnumInt) => index.cast_unsigned(),
            (Self::Index(index), Tag::EnumUint) => u64::try_from(*index).ok()?,
            (Self::Str(key), _) => return decimal_case(key.as_bytes(), tag),
            _ => return None,
        };
        Some(Value::enum_case(tag, bits))
    }
}

/// `key` as a case of an enum whose cases have `tag`, or `None` when `key` is
/// not exactly the decimal of an integer of the enum's backing type. A sign
/// other than a leading `-`, a leading zero and `-0` give `None`.
pub(crate) fn decimal_case(key: &[u8], tag: Tag) -> Option<Value> {
    let text = std::str::from_utf8(key).ok()?;
    let digits = text.strip_prefix('-').unwrap_or(text);
    let canonical = !digits.is_empty()
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && (digits == "0" || !digits.starts_with('0'))
        && text != "-0";
    if !canonical {
        return None;
    }
    let bits = match tag {
        Tag::EnumInt => text.parse::<i64>().ok()?.cast_unsigned(),
        Tag::EnumUint => text.parse::<u64>().ok()?,
        _ => return None,
    };
    Some(Value::enum_case(tag, bits))
}

/// One step of a nested write's key chain — [`NvsArray::write_through`]'s
/// argument. A key is lent by the caller, and an append names the next
/// integer key.
#[derive(Debug, Clone, Copy)]
pub enum PathKey<'a> {
    /// A `string` key.
    Str(&'a NvsStr),
    /// An `int` key, which a packed array reaches with no string built.
    Index(i64),
    /// `[]`: the next integer key. An inner append always starts a new row.
    Append,
}

/// Why [`NvsArray::write_through`] stored nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteThroughFault {
    /// An append found its next integer key already live.
    Occupied,
    /// The request's memory limit refused a level's write. The breach is
    /// already recorded.
    Refused,
    /// A level on the path is not an array. A checked program never reaches
    /// this, because the element type is declared.
    NotAnArray,
}

/// Why [`NvsArray::str_append_through`] appended nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppendThroughFault {
    /// The key at this position of the chain names no entry.
    Absent(usize),
    /// The request's memory limit refused a level's write. The breach is
    /// already recorded.
    Refused,
    /// A level is not an array, or the end of the chain is not a string. A
    /// checked program never reaches this, because the element type is
    /// declared.
    NotAString,
}

/// Why [`NvsArray::unset_through`] removed nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsetThroughFault {
    /// The inner key at this position of the chain names no entry.
    Absent(usize),
    /// The request's memory limit refused the copy of a shared level. The
    /// breach is already recorded.
    Refused,
    /// A level on the path is not an array. A checked program never reaches
    /// this, because the element type is declared.
    NotAnArray,
}

/// An owning handle to one reference of an Novis array.
///
/// Cloning retains, dropping releases, and a mutator separates first when the
/// handle is not the only owner — so Rust-side code (helpers, tests, and
/// `nvs-stdlib`'s `Core\Arr`) never writes the copy-on-write protocol by hand.
/// Compiled code instead calls the primitives at the bottom of this file,
/// which are the same operations with the ownership left implicit.
///
/// Neither `Send` nor `Sync`, by construction — see [`crate::string`]'s own
/// docs for the reasoning, which is identical here.
#[repr(transparent)]
pub struct NvsArray {
    ptr: NonNull<ArrayHeader>,
}

/// The `deny` set reaches every method here for [`Table`]'s reason.
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
impl NvsArray {
    /// A fresh empty array with a reference count of one.
    #[must_use]
    pub fn new() -> Self {
        let boxed = Box::new(ArrayHeader::with_table(Table::default()));
        let ptr = NonNull::from(Box::leak(boxed));
        Self { ptr }
    }

    /// [`Self::new`], or `None` where the running request cannot afford one
    /// more header.
    ///
    /// For a builder whose count of arrays is the **input's** choice, such as
    /// a query string's bracket names, where every `[]` opens another array.
    /// `rule:errors/an-allocation-past-the-ceiling-is-refused-in-front-of-itself`
    /// asks the ceiling in front of the header. An empty table allocates
    /// nothing, so the header is the whole ask. A `None` has already recorded
    /// the breach, and the caller stops building. [`Self::new`] stays for
    /// arrays whose count the runtime chooses.
    #[must_use]
    pub fn try_new() -> Option<Self> {
        crate::budget::affords(size_of::<ArrayHeader>()).then(Self::new)
    }

    /// A fresh empty array with room for `capacity` entries, so a builder that
    /// knows its result's size appends with no growth. The room survives a
    /// first key that is not `"0"`, since the hash form takes it over.
    ///
    /// **What it spends:** a builder that passes an upper bound, such as
    /// `Core\Arr::filter`, holds room for entries it never writes until the
    /// result is freed. Each caller passes a count no larger than an array it
    /// already holds, so the reserve is bounded by memory the request has
    /// already been charged for.
    ///
    /// The room is asked of the request's memory ceiling, as every growth is.
    /// A refused ask starts the array with no room, and the breach is already
    /// recorded, so the appends that follow store nothing.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        let capacity = if crate::budget::affords(capacity.saturating_mul(size_of::<Value>())) {
            capacity
        } else {
            0
        };
        let boxed = Box::new(ArrayHeader::with_table(Table {
            next_index: None,
            written: 0,
            shape: Shape::Packed(VecDeque::with_capacity(capacity)),
        }));
        let ptr = NonNull::from(Box::leak(boxed));
        Self { ptr }
    }

    /// How many entries the array holds — `Core\Arr::count`.
    #[must_use]
    pub fn count(&self) -> usize {
        self.header().table.borrow().len()
    }

    /// Whether the array holds no entries — `Helper::ArrayTruthy`'s falsy
    /// case.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.count() == 0
    }

    /// How many owners other than a constant set hold this allocation: the
    /// count less [`CONSTANT_OWNER`] where the array is constant.
    #[must_use]
    pub(crate) fn holders(&self) -> usize {
        let count = self.refcount();
        count.checked_sub(CONSTANT_OWNER).unwrap_or(count)
    }

    /// How many owners currently hold this allocation.
    #[must_use]
    pub fn refcount(&self) -> usize {
        self.header().refcount.get()
    }

    /// Whether the array is in the packed form — the representation invariant
    /// this module's own tests assert, and the one thing about the storage
    /// nothing else is allowed to ask.
    #[cfg(test)]
    fn is_packed(&self) -> bool {
        matches!(self.header().table.borrow().shape, Shape::Packed(_))
    }

    /// Whether the keys are exactly `"0"`…`"n−1"` in order and the next
    /// append writes `n`. A spread into an empty array gives such an array
    /// back unchanged, because renumbering keeps every one of its keys.
    fn is_list(&self) -> bool {
        let table = self.header().table.borrow();
        matches!(table.shape, Shape::Packed(_))
            && usize::try_from(table.next_index.unwrap_or(0)).is_ok_and(|next| next == table.len())
    }

    /// Converts to the hash form without changing a single answer — how the
    /// equivalence test produces the same content in the other shape, and the
    /// only caller of [`Table::hashed_mut`] that is not a broken invariant.
    #[cfg(test)]
    fn degrade(&mut self) {
        self.make_unique();
        self.header().table_mut().hashed_mut();
    }

    /// The value stored at `key`, borrowed rather than retained.
    #[must_use]
    pub fn get(&self, key: &[u8]) -> Option<Value> {
        self.header().table.borrow().get(KeyRef::bare(key))
    }

    /// Whether `key` is present — `Core\Arr::hasKey`.
    #[must_use]
    pub fn has_key(&self, key: &[u8]) -> bool {
        self.get(key).is_some()
    }

    /// The first slot holding `needle` by strict identity
    /// ([`crate::value_identical`]), or `None`: `Core\Arr::contains` and
    /// `Core\Arr::keyOf`. The first search of an unchanged array scans it, a
    /// second builds its value index, and every later one compares one entry
    /// ([`value_index`]).
    #[must_use]
    pub fn find_value(&self, needle: Value) -> Option<usize> {
        let header = self.header();
        value_index::find(&header.table.borrow(), &header.search, needle)
    }

    /// Builds this array's value index now. A constant array's
    /// ([`constants`]), so its first search is one lookup. An array that
    /// would never be indexed is left unsearched.
    fn index_now(&self) {
        let header = self.header();
        let search = value_index::indexed_now(&header.table.borrow());
        header.search.set(search);
    }

    /// Whether a second search built this array's value index, and no write
    /// but an append has come since.
    #[cfg(test)]
    fn is_indexed(&self) -> bool {
        let search = self.header().search.take();
        let indexed = matches!(search, value_index::Search::Indexed { .. });
        self.header().search.set(search);
        indexed
    }

    /// Whether the two handles share one allocation.
    #[cfg(test)]
    fn same(&self, other: &Self) -> bool {
        self.ptr == other.ptr
    }

    /// Whether the running request can afford one write here — the copy this
    /// handle separates into where it shares its storage, and the growth that
    /// storage takes where it is full.
    ///
    /// `rule:errors/on-limit`'s memory ceiling asked in front of the write
    /// rather than behind it: [`crate::budget::Accounting`] compares once the block is
    /// already held, which bounds a *loop* of writes and cannot bound one of
    /// them. A `false` has already recorded the breach and asked for the poll
    /// that reports it, so what the caller owes is an operation that allocates
    /// nothing and an answer that costs nothing — for [`nvs_array_set`] and
    /// [`nvs_array_set_index`], the array unchanged. A `Core` member that
    /// appends in a loop over its input asks it in front of every append, and
    /// stops with a fatal fault on the first `false`.
    ///
    /// A shared handle is priced at the copy **and** one growth of it, because
    /// [`Table::separate`] reserves room for the live entries exactly, so the
    /// write that follows grows what the separation just made. An unshared one
    /// is priced at the growth alone, which is the whole of what the common
    /// write allocates.
    ///
    /// The ask is made whatever it costs, zero included: a balance already
    /// past the ceiling is a request that is over, and a write it makes after
    /// that is one it is not entitled to however little it would take. For the
    /// same reason a request that was refused once grows no array
    /// ([`crate::budget::affords_store`]).
    #[must_use]
    pub fn affords_write(&self) -> bool {
        let table = self.header().table.borrow();
        let ask = if self.refcount() == 1 {
            table.growth_cost()
        } else {
            size_of::<ArrayHeader>().saturating_add(table.separated_write_cost())
        };
        crate::budget::affords_store(ask)
    }

    /// [`Self::affords_write`] for a write of `value` from Rust. A write that
    /// allocates, into a handle that shares its storage or into full storage,
    /// asks for that room. A write of an object or an array into room this
    /// handle owns asks whether the balance is inside the ceiling, because
    /// neither asked for its own header: without this, every object built
    /// between two growths could land past the ceiling. A string asked for its
    /// own bytes and a scalar has none, so their writes ask nothing there.
    ///
    /// This is what bounds every `Core` member that builds an array, with no
    /// check at the member (`rule:programs/memory-priority`'s one place that
    /// asks). What it spends: the growth arithmetic on every write, and one
    /// comparison against the ceiling per reallocation and per object or array
    /// written.
    fn may_write(&self, value: Value) -> bool {
        if self.refcount() == 1 && self.header().table.borrow().growth_cost() == 0 {
            return !matches!(value.tag(), Some(Tag::Object | Tag::Array))
                || crate::budget::affords(0);
        }
        self.affords_write()
    }

    /// Writes `value` at `key`, taking over both references and separating
    /// first if this handle is not the only owner.
    pub fn set(&mut self, key: NvsStr, value: Value) {
        self.replace(key, value);
    }

    /// [`set`](Self::set), returning whether `key` was already there. The
    /// write's own lookup gives the answer, so a decoder that refuses a
    /// repeated key asks nothing twice.
    ///
    /// Where the request's memory ceiling refuses the write, the
    /// array is unchanged, `key` and `value` are released, and the answer is
    /// `false`. The breach is already recorded, so the request ends at its
    /// next poll.
    pub fn replace(&mut self, key: NvsStr, value: Value) -> bool {
        if !self.may_write(value) {
            drop(key);
            #[expect(
                unsafe_code,
                reason = "the write took over `value`'s one reference and stores nothing"
            )]
            unsafe {
                crate::release::release_value(value);
            }
            return false;
        }
        self.make_unique();
        let displaced = self.header().table_mut().set(key, value);
        let was_there = displaced.is_some();
        if let Some(old) = displaced {
            #[expect(
                unsafe_code,
                reason = "the table owned exactly one reference to the value                           this write displaced, and no longer holds it"
            )]
            unsafe {
                crate::release::release_value(old);
            }
        }
        was_there
    }

    /// Replaces the value at `key`, which is borrowed, where `key` is already
    /// there, taking over `value`'s reference and separating first if this
    /// handle is not the only owner. Where `key` is absent, or the memory
    /// ceiling refuses that copy ([`Self::sole`]), the array is unchanged and
    /// `value` is handed back with its reference. A [`Self::set`] of a value
    /// handed back by a refusal is refused too, and releases it.
    ///
    /// The overwrite [`set`](Self::set) would make, minus the key: a caller
    /// that holds its key on the stack writes an existing entry with no
    /// allocation at all.
    pub fn overwrite(&mut self, key: &[u8], value: Value) -> Result<(), Value> {
        self.sole();
        if self.refcount() != 1 {
            return Err(value);
        }
        let old = self
            .header()
            .table_mut()
            .overwrite(KeyRef::bare(key), value)?;
        #[expect(
            unsafe_code,
            reason = "the table owned exactly one reference to the value \
                      this write displaced, and no longer holds it"
        )]
        unsafe {
            crate::release::release_value(old);
        }
        Ok(())
    }

    /// The value stored at the integer key `index`, borrowed rather than
    /// retained, and reached with no key string built at all while the array
    /// is a list — [`nvs_array_get_index`].
    #[must_use]
    pub fn get_index(&self, index: i64) -> Option<Value> {
        self.header().table.borrow().get_index(index)
    }

    /// Writes `value` at the integer key `index`, taking over its reference,
    /// separating first if this handle is not the only owner, and building no
    /// key string while the array is a list — [`nvs_array_set_index`].
    ///
    /// A write the memory ceiling refuses leaves the array unchanged and
    /// releases `value`, as [`Self::replace`] does.
    pub fn set_index(&mut self, index: i64, value: Value) {
        if !self.may_write(value) {
            #[expect(
                unsafe_code,
                reason = "the write took over `value`'s one reference and stores nothing"
            )]
            unsafe {
                crate::release::release_value(value);
            }
            return;
        }
        self.make_unique();
        let displaced = self.header().table_mut().set_index(index, value);
        if let Some(old) = displaced {
            #[expect(
                unsafe_code,
                reason = "the table owned exactly one reference to the value \
                          this write displaced, and no longer holds it"
            )]
            unsafe {
                crate::release::release_value(old);
            }
        }
    }

    /// Makes this handle the sole owner where the request can afford the copy,
    /// for [`nvs_array_sole`] and [`Self::unset`]. A refused copy changes nothing: the breach is
    /// recorded, so the next `Core` member the request calls stops it.
    pub fn sole(&mut self) {
        if self.refcount() == 1 {
            return;
        }
        let ask =
            size_of::<ArrayHeader>().saturating_add(self.header().table.borrow().separation_cost());
        if crate::budget::affords(ask) {
            self.make_unique();
        }
    }

    /// Writes `value` over the entry at `key` without releasing what the
    /// entry had, for [`nvs_array_set_lent`]. The caller already took that
    /// reference: it lent the entry to an owning `Core` member, and `value`
    /// is what the member returned.
    ///
    /// The array is the sole owner and `key` is there, because the entry was
    /// read from this array after [`Self::sole`]. The member may run a callback
    /// between, and the ownership pass lends only where that callback cannot
    /// read or write the array's holder (`nvs_ir`'s ownership pass, § *The
    /// lend*). So the write allocates nothing, and the memory ceiling is not
    /// asked: a refused write would leave the entry naming a value it no longer
    /// owns. [`Self::swap_index`] uses it for two values of one array.
    ///
    /// The sole owner is checked in every build, before the write. A shared
    /// array here means a constant array every request reads could be written
    /// in place, and the member has already taken the entry's reference, so no
    /// request-level stop can undo it cleanly. It costs one load and one
    /// compare per lent write, on a header the write reads anyway.
    ///
    /// # Panics
    ///
    /// Where another holder shares the array. Compiled code reaches this
    /// through an `extern "C"` entry, so the panic aborts the process.
    pub fn set_lent(&mut self, key: Lent, value: Value) {
        assert!(
            self.refcount() == 1,
            "internal error: a lent entry's array is shared"
        );
        let displaced = match key {
            Lent::Key(key) => self.header().table_mut().set(key, value),
            Lent::Index(index) => self.header().table_mut().set_index(index, value),
        };
        debug_assert!(displaced.is_some(), "a lent entry's key is absent");
    }

    /// Exchanges the values at the integer keys `left` and `right`, separating
    /// first if this handle is not the only owner. Answers `false` and changes
    /// nothing where a key is absent, or where the memory ceiling refuses the
    /// separation.
    ///
    /// Two writes with [`Self::set_index`] are asked one by one, so the second
    /// can be refused after the first took a value out. This asks once, and
    /// then moves both references without a retain or a release.
    pub fn swap_index(&mut self, left: i64, right: i64) -> bool {
        self.sole();
        if self.refcount() != 1 {
            return false;
        }
        let (Some(a), Some(b)) = (self.get_index(left), self.get_index(right)) else {
            return false;
        };
        if left != right {
            self.set_lent(Lent::Index(left), b);
            self.set_lent(Lent::Index(right), a);
        }
        true
    }

    /// Appends `value` under the next integer key, taking over its reference
    /// and separating first if this handle is not the only owner, or hands the
    /// reference back where the next integer key is already live.
    ///
    /// The occupancy test runs **before** the copy-on-write separation, so a
    /// refusal leaves this handle's allocation — and therefore the raw pointer
    /// its caller holds — exactly as it was. That is what lets
    /// [`nvs_array_append`] report PHP's refusal without its caller having to
    /// re-point anything: the reference the call was given is still the one the
    /// caller's slot names. See this module's *the append is the one array
    /// write with a fault channel*.
    ///
    /// **It does not ask the memory ceiling for the copy or the growth.** The
    /// caller asks [`Self::affords_write`] first, because a refusal there and
    /// a taken key here are two different errors. Where the ceiling refuses
    /// the string of the new key, nothing is appended, `value` is released and
    /// the answer is `Ok`, as for a refused [`Self::append`].
    ///
    /// # Errors
    ///
    /// `value`, unappended and with its reference still owed to the caller,
    /// where [`Table::next_is_occupied`].
    pub fn try_append(&mut self, value: Value) -> Result<(), Value> {
        if self.header().table.borrow().next_is_occupied() {
            return Err(value);
        }
        self.make_unique();
        if let Some(refused) = self.header().append(value)? {
            #[expect(
                unsafe_code,
                reason = "the append took over `value`'s one reference and stored nothing"
            )]
            unsafe {
                crate::release::release_value(refused);
            }
        }
        Ok(())
    }

    /// Whether [`Self::append`] has a key to write under: the next integer key is
    /// not live. A caller whose array came from a program asks this first.
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    pub(crate) fn has_next_key(&self) -> bool {
        !self.header().table.borrow().next_is_occupied()
    }

    /// Appends `value` under the next integer key, for an array **this call is
    /// building** — every `Core` producer's `out.append(…)`.
    ///
    /// # Panics
    ///
    /// Where the next integer key is already live, which an array filled from
    /// index 0 by the caller cannot reach. Compiled `$a[] = …` runs over an
    /// array the *program* supplied and can, so it goes through
    /// [`Self::try_append`] and reports PHP's refusal instead.
    ///
    /// Where the request's memory ceiling refuses the write, the array is
    /// unchanged and `value` is released. The breach is already recorded, so
    /// a producer may keep appending: each refused append allocates nothing.
    pub fn append(&mut self, value: Value) {
        if !self.may_write(value) {
            #[expect(
                unsafe_code,
                reason = "the append took over `value`'s one reference and stores nothing"
            )]
            unsafe {
                crate::release::release_value(value);
            }
            return;
        }
        assert!(
            self.try_append(value).is_ok(),
            "an array a producer built from index 0 cannot have its next integer key occupied"
        );
    }

    /// Writes `value` at the end of a key chain: `$grid[$i][$j] = $v` is
    /// `inner` `[$i]` and `last` `$j`. Takes over `value`'s reference.
    ///
    /// The walk holds each level's table borrowed while it writes the level
    /// below, so a row is written where it is stored. Each level is copied
    /// only when its count is above one, which means another variable, a
    /// `foreach` or a closure also has it (`rule:types/arrays`). An absent row,
    /// or one that is `null`, is built and inserted. An inner append always
    /// builds a new row.
    ///
    /// The whole chain is checked before anything is written. So a failure
    /// leaves every level as it was, and releases `value`.
    ///
    /// **What it spends:** nothing per request. A write of depth two that made
    /// three calls and copied its row now makes one call and copies nothing
    /// that is not shared.
    ///
    /// Declined: the lowering taking an unshared row out of its outer array
    /// and storing it back. The outer array would have an empty slot between
    /// two instructions, and an append that throws would lose the row unless
    /// the lowering put it back on the error edge. Here one function owns the
    /// whole decision.
    ///
    /// # Errors
    ///
    /// [`WriteThroughFault::Occupied`] where an append, inner or last, finds its
    /// next key live, [`WriteThroughFault::Refused`] where the memory limit refuses
    /// a level, and [`WriteThroughFault::NotAnArray`] where a level is not an
    /// array.
    pub fn write_through(
        &mut self,
        inner: &[PathKey<'_>],
        last: PathKey<'_>,
        value: Value,
    ) -> Result<(), WriteThroughFault> {
        if let Err(fault) = self.check_write_through(inner, last) {
            #[expect(
                unsafe_code,
                reason = "the write took over `value`'s one reference and stores nothing"
            )]
            unsafe {
                crate::release::release_value(value);
            }
            return Err(fault);
        }
        if let Some(replaced) = self.write_checked_path(inner, last, value) {
            #[expect(
                unsafe_code,
                reason = "the table no longer holds this value, and owned its one reference"
            )]
            unsafe {
                crate::release::release_value(replaced);
            }
        }
        Ok(())
    }

    /// Whether [`Self::write_through`] can write the whole chain. Reads only,
    /// and asks the memory limit for each level the write touches.
    fn check_write_through(
        &self,
        inner: &[PathKey<'_>],
        last: PathKey<'_>,
    ) -> Result<(), WriteThroughFault> {
        if !self.affords_write() {
            return Err(WriteThroughFault::Refused);
        }
        let table = self.header().table.borrow();
        let here = inner.first().copied().unwrap_or(last);
        if matches!(here, PathKey::Append) && table.next_is_occupied() {
            return Err(WriteThroughFault::Occupied);
        }
        let Some((step, rest)) = inner.split_first() else {
            return Ok(());
        };
        let row = table
            .row_at(*step)
            .filter(|row| row.tag() != Some(Tag::Null));
        match row {
            Some(row) => match row.as_array() {
                Some(row) => row.check_write_through(rest, last),
                None => Err(WriteThroughFault::NotAnArray),
            },
            // Every level below is a new row: one header each, and the
            // entry the write stores.
            None => {
                let headers = size_of::<ArrayHeader>().saturating_mul(inner.len());
                if crate::budget::affords(headers) {
                    Ok(())
                } else {
                    Err(WriteThroughFault::Refused)
                }
            }
        }
    }

    /// The write [`Self::check_write_through`] has already approved. Gives
    /// back the value it replaced, so it is released once no level's table is
    /// borrowed: a release can run a generator's `finally`, which may read or
    /// write any of these arrays.
    fn write_checked_path(
        &mut self,
        inner: &[PathKey<'_>],
        last: PathKey<'_>,
        value: Value,
    ) -> Option<Value> {
        self.make_unique();
        let mut table = self.header().table_mut();
        let stored = match inner.split_first() {
            None => table.store(last, value),
            Some((step, rest)) => {
                if let Some(slot) = table.row_slot(*step)
                    && let Some(ptr) = slot.array_ptr()
                {
                    #[expect(
                        unsafe_code,
                        reason = "the slot owns one reference to the row, and this \
                                  handle takes it over until it is stored back below"
                    )]
                    let mut row = unsafe { Self::from_raw(ptr) };
                    let replaced = row.write_checked_path(rest, last, value);
                    *slot = Value::from_array_ptr(row.into_raw());
                    return replaced;
                }
                // A new row has no entry to replace.
                let mut row = Self::new();
                let _none = row.write_checked_path(rest, last, value);
                table.store(*step, Value::array(row))
            }
        };
        // The check ruled out a refused append, and a displaced value is the
        // table's reference to an entry this write replaced.
        match stored {
            Ok(replaced) => replaced,
            Err(refused) => Some(refused),
        }
    }

    /// Appends `suffix` to the string at the end of a key chain:
    /// `$rows[$i]["html"] .= $piece` is `inner` `[$i]` and `last` `"html"`.
    /// Borrows `suffix`.
    ///
    /// The walk is [`Self::write_through`]'s. Each level, and the string at
    /// the end, is copied only when its count is above one
    /// (`rule:types/arrays`). So the string grows in place when nothing else
    /// has it. The walk builds no row: every key on the chain must already
    /// name an entry, as a read needs (`rule:types/absent-storage-is-never-a-zero-value`).
    ///
    /// The whole chain is checked before anything is written, so a failure
    /// leaves every level as it was.
    ///
    /// **What it spends:** nothing per request. An append to an element that
    /// read the element, appended a copy and wrote the copy back now makes
    /// one call and copies nothing that is not shared.
    ///
    /// # Errors
    ///
    /// [`AppendThroughFault::Absent`] with the position of the first key that
    /// names no entry, [`AppendThroughFault::Refused`] where the memory limit
    /// refuses a level, and [`AppendThroughFault::NotAString`] where a level
    /// or the end of the chain has the wrong type.
    pub fn str_append_through(
        &mut self,
        inner: &[PathKey<'_>],
        last: PathKey<'_>,
        suffix: &NvsStr,
    ) -> Result<(), AppendThroughFault> {
        self.check_str_append_through(inner, last, 0)?;
        self.str_append_checked_path(inner, last, suffix);
        Ok(())
    }

    /// Whether [`Self::str_append_through`] can write the whole chain, where
    /// `depth` is the position of `inner`'s first key in the whole chain.
    /// Reads only, and asks the memory limit for each level the write
    /// touches.
    fn check_str_append_through(
        &self,
        inner: &[PathKey<'_>],
        last: PathKey<'_>,
        depth: usize,
    ) -> Result<(), AppendThroughFault> {
        if !self.affords_write() {
            return Err(AppendThroughFault::Refused);
        }
        let table = self.header().table.borrow();
        let Some((step, rest)) = inner.split_first() else {
            return match table.row_at(last) {
                None => Err(AppendThroughFault::Absent(depth)),
                Some(value) if value.str_ptr().is_some() => Ok(()),
                Some(_) => Err(AppendThroughFault::NotAString),
            };
        };
        match table.row_at(*step) {
            None => Err(AppendThroughFault::Absent(depth)),
            Some(row) => match row.as_array() {
                Some(row) => row.check_str_append_through(rest, last, depth.saturating_add(1)),
                None => Err(AppendThroughFault::NotAString),
            },
        }
    }

    /// The append [`Self::check_str_append_through`] has already approved.
    fn str_append_checked_path(
        &mut self,
        inner: &[PathKey<'_>],
        last: PathKey<'_>,
        suffix: &NvsStr,
    ) {
        self.make_unique();
        let mut table = self.header().table_mut();
        let step = inner.first().copied().unwrap_or(last);
        let Some(slot) = table.row_slot(step) else {
            return;
        };
        match inner.split_first() {
            Some((_, rest)) => {
                let Some(ptr) = slot.array_ptr() else {
                    return;
                };
                #[expect(
                    unsafe_code,
                    reason = "the slot owns one reference to the row, and this \
                              handle takes it over until it is stored back below"
                )]
                let mut row = unsafe { Self::from_raw(ptr) };
                row.str_append_checked_path(rest, last, suffix);
                *slot = Value::from_array_ptr(row.into_raw());
            }
            None => {
                let Some(ptr) = slot.str_ptr() else {
                    return;
                };
                #[expect(
                    unsafe_code,
                    reason = "the slot owns one reference to the string, and this \
                              handle takes it over until the result is stored back \
                              below; `suffix` is a separate live handle, and an append \
                              reads a suffix that is the same allocation before it moves"
                )]
                let target = unsafe { NvsStr::from_raw(ptr) };
                #[expect(
                    clippy::disallowed_methods,
                    reason = "the slot is a `string` and the suffix is one, so their join \
                              is UTF-8 too"
                )]
                let appended = Value::str(target.append(suffix.as_bytes()));
                *slot = appended;
            }
        }
    }

    /// Removes the entry at the end of a key chain: `unset($grid[$i][$j])` is
    /// `inner` `[$i]` and `last` `$j`.
    ///
    /// The walk is [`Self::write_through`]'s: each level is copied only when
    /// its count is above one (`rule:types/arrays`), so a row nothing else has
    /// loses its entry where it is stored. The walk builds no row. A `last`
    /// that names no entry removes nothing and copies nothing.
    ///
    /// The whole chain is checked before anything is removed, so a failure
    /// leaves every level as it was.
    ///
    /// **What it spends:** nothing per request. A removal that copied its row
    /// each time now copies nothing that is not shared.
    ///
    /// # Errors
    ///
    /// [`UnsetThroughFault::Absent`] with the position of the first inner key
    /// that names no entry, [`UnsetThroughFault::Refused`] where the memory
    /// limit refuses to copy a shared level, and
    /// [`UnsetThroughFault::NotAnArray`] where a level is not an array.
    pub fn unset_through(
        &mut self,
        inner: &[PathKey<'_>],
        last: PathKey<'_>,
    ) -> Result<(), UnsetThroughFault> {
        if !self.check_unset_through(inner, last, 0)? {
            return Ok(());
        }
        if let Some(removed) = self.unset_checked_path(inner, last) {
            #[expect(
                unsafe_code,
                reason = "the table owned exactly one reference to the value this \
                          removal took out, and no longer holds it"
            )]
            unsafe {
                crate::release::release_value(removed);
            }
        }
        Ok(())
    }

    /// Whether [`Self::unset_through`] has an entry to remove, where `depth`
    /// is the position of `inner`'s first key in the whole chain. Reads only,
    /// and asks the memory limit for each shared level the removal copies.
    fn check_unset_through(
        &self,
        inner: &[PathKey<'_>],
        last: PathKey<'_>,
        depth: usize,
    ) -> Result<bool, UnsetThroughFault> {
        let table = self.header().table.borrow();
        let present = match inner.split_first() {
            None => table.row_at(last).is_some(),
            Some((step, rest)) => {
                let row = table
                    .row_at(*step)
                    .ok_or(UnsetThroughFault::Absent(depth))?;
                let row = row.as_array().ok_or(UnsetThroughFault::NotAnArray)?;
                row.check_unset_through(rest, last, depth.saturating_add(1))?
            }
        };
        if present && self.refcount() != 1 && !self.affords_write() {
            return Err(UnsetThroughFault::Refused);
        }
        Ok(present)
    }

    /// The removal [`Self::check_unset_through`] has already approved. Gives
    /// back the value it took out, so it is released once no level's table is
    /// borrowed.
    fn unset_checked_path(&mut self, inner: &[PathKey<'_>], last: PathKey<'_>) -> Option<Value> {
        self.make_unique();
        let mut table = self.header().table_mut();
        let Some((step, rest)) = inner.split_first() else {
            return table.remove_at(last);
        };
        // The slot gets back a row, so the tags this table was written with
        // stay exact.
        let written = table.written;
        let slot = table.row_slot(*step)?;
        let ptr = slot.array_ptr()?;
        #[expect(
            unsafe_code,
            reason = "the slot owns one reference to the row, and this handle \
                      takes it over until it is stored back below"
        )]
        let mut row = unsafe { Self::from_raw(ptr) };
        let removed = row.unset_checked_path(rest, last);
        *slot = Value::from_array_ptr(row.into_raw());
        table.written = written;
        removed
    }

    /// Room for `additional` more entries, answering `false` where the
    /// allocator refuses rather than aborting.
    ///
    /// The fallible seam for a producer whose entry count is a **count off a
    /// call site** — `Core\Arr::fill`'s is the whole of its first argument.
    /// [`crate::affordable`] refuses a size past `isize::MAX` and one past the
    /// running request's remaining budget, so what still reaches the allocator
    /// is an uncapped request's every count between those and what the machine
    /// can actually serve — and an allocator that refuses inside [`Vec::push`]
    /// is an abort: the process and every in-flight request with it, for a
    /// refusal the caller may well want to handle. This is
    /// [`NvsStr::try_build`](crate::NvsStr::try_build)'s bargain over the entry
    /// storage instead of over a payload.
    ///
    /// **What it makes infallible is the entry storage's growth and nothing
    /// else.** A packed array's append allocates nothing but that, so
    /// `additional` appends into a reserved list cannot abort; the hash form's
    /// append also renders and allocates a key string, which this does not
    /// cover, so a caller that needs the guarantee appends into a list.
    #[must_use]
    pub fn try_reserve(&mut self, additional: usize) -> bool {
        self.make_unique();
        self.header().table_mut().try_reserve(additional)
    }

    /// [`NvsArray::try_reserve`] asked of the running request's budget first,
    /// the way [`NvsArray::affords_write`] asks for one write. `false` where
    /// the budget refuses, and [`crate::budget::affords`] has then recorded the
    /// refusal. Otherwise it reserves, and whether the allocator gave the room
    /// is not this answer: a write that follows still grows the store itself.
    #[must_use]
    pub fn reserve_within_budget(&mut self, additional: usize) -> bool {
        let ask = {
            let table = self.header().table.borrow();
            let reserve = table.reserve_cost(additional);
            if self.refcount() == 1 {
                reserve
            } else {
                size_of::<ArrayHeader>()
                    .saturating_add(table.separation_cost())
                    .saturating_add(reserve)
            }
        };
        if !crate::budget::affords(ask) {
            return false;
        }
        let _reserved = self.try_reserve(additional);
        true
    }

    /// [`NvsArray::reserve_within_budget`] for a change whose result is a
    /// list: the ask is the list it allocates ([`Table::list_cost`]), and
    /// only a list reserves its room here. A map's room is reserved when it
    /// is renumbered.
    #[must_use]
    fn reserve_list_within_budget(&mut self, additional: usize) -> bool {
        let ask = {
            let table = self.header().table.borrow();
            let list = table.list_cost(additional);
            if self.refcount() == 1 {
                list
            } else {
                size_of::<ArrayHeader>()
                    .saturating_add(table.separation_cost())
                    .saturating_add(list)
            }
        };
        if !crate::budget::affords(ask) {
            return false;
        }
        self.make_unique();
        let mut table = self.header().table_mut();
        if let Shape::Packed(values) = &mut table.shape {
            let _reserved = values.try_reserve(additional);
        }
        true
    }

    /// Removes `key` if present, separating first if this handle is not the
    /// only owner — `unset($a[$k])`.
    ///
    /// The copy is asked of the request's memory ceiling first ([`Self::sole`]).
    /// A refusal ends the request, and the entry then stays.
    pub fn unset(&mut self, key: &[u8]) {
        if !self.has_key(key) {
            return;
        }
        self.sole();
        if self.refcount() != 1 {
            return;
        }
        let removed = self.header().table_mut().remove(KeyRef::bare(key));
        if let Some(value) = removed {
            #[expect(
                unsafe_code,
                reason = "the table owned exactly one reference to the value                           this removal took out, and no longer holds it"
            )]
            unsafe {
                crate::release::release_value(value);
            }
        }
    }

    /// Gives the entry at `from` the key `to` and keeps its position in the
    /// order, separating first if this handle is not the only owner. Answers
    /// `false` and changes nothing where `from` is absent or `to` is present.
    ///
    /// A list-shaped array converts to the hash form first, the same as any
    /// write that cannot keep its keys `0`…`n−1`.
    pub fn rename(&mut self, from: &[u8], to: NvsStr) -> bool {
        if !self.has_key(from) || self.has_key(to.as_bytes()) {
            return false;
        }
        self.make_unique();
        let mut table = self.header().table_mut();
        table.note_key(to.as_bytes());
        table.hashed_mut().rename(KeyRef::bare(from), to)
    }

    /// One past the last slot, holes included. Once it passes eight, at least
    /// half of the slots below it are live — the compaction this module's docs
    /// describe — so a uniform draw over `0..slot_end()` that draws again on a
    /// hole takes two tries on average and never walks the array.
    #[must_use]
    pub fn slot_end(&self) -> usize {
        self.header().table.borrow().slot_end()
    }

    /// The integer key the next append writes, without appending.
    #[must_use]
    pub fn next_append_index(&self) -> i64 {
        self.header().table.borrow().next_index.unwrap_or(0)
    }

    /// The position of the first live entry at or after `from` — the cursor
    /// `foreach` advances.
    #[must_use]
    pub fn next_slot(&self, from: usize) -> Option<usize> {
        self.header().table.borrow().next_slot(from)
    }

    /// The key at `slot`, as a fresh reference the caller owns.
    #[must_use]
    pub fn key_at(&self, slot: usize) -> Option<NvsStr> {
        self.header().table.borrow().key_at(slot)
    }

    /// The key at `slot` in whichever form the array already holds it,
    /// allocating nothing while the array is a list — [`SlotKey`].
    #[must_use]
    pub fn slot_key(&self, slot: usize) -> Option<SlotKey> {
        self.header().table.borrow().slot_key(slot)
    }

    /// Whether an entry's key is an immortal string, which may be in the data
    /// section of the unit that wrote it. `false` for a list, which stores no
    /// key. **Cost:** one read of a key's header per entry of a map.
    pub(crate) fn has_immortal_key(&self) -> bool {
        match &self.header().table.borrow().shape {
            Shape::Packed(_) => false,
            Shape::Hashed(hashed) => hashed
                .entries
                .iter()
                .flatten()
                .any(|entry| entry.key.is_immortal()),
        }
    }

    /// The value at `slot`, borrowed rather than retained.
    #[must_use]
    pub fn value_at(&self, slot: usize) -> Option<Value> {
        self.header().table.borrow().value_at(slot)
    }

    /// The slot of the last live entry, or `None` for an empty array. One
    /// step on a list. On a map it walks backward past the holes at the end,
    /// which compaction keeps to at most one per live entry. `last`,
    /// `lastKey` and `withoutLast` start here.
    #[must_use]
    pub fn last_slot(&self) -> Option<usize> {
        self.header().table.borrow().last_slot()
    }

    /// The slot of the live entry at `position` in iteration order, or `None`
    /// past the end. One step on a list, and on a map whose holes are all in
    /// front of its first entry. Otherwise it walks the slots from the first
    /// live one. The start of a `slice` window is found here.
    #[must_use]
    pub fn slot_of_position(&self, position: usize) -> Option<usize> {
        self.header().table.borrow().slot_of_position(position)
    }

    /// Raises the append counter to `other`'s, so an array built from some
    /// of `other`'s entries appends where `other` cut in place would. Every
    /// key here is one of `other`'s, so the counter stays above each of
    /// them. O(1).
    pub fn keep_append_index_of(&mut self, other: &Self) {
        let Some(counter) = other.header().table.borrow().next_index else {
            return;
        };
        self.make_unique();
        self.header()
            .table_mut()
            .note_index(counter.saturating_sub(1));
    }

    /// Whether the array is in the packed form, whose keys are `"0"` to
    /// `"n−1"` in order. A `Core\Arr` member that cuts a list only at its end
    /// reads it, because that cut keeps the list a list.
    #[must_use]
    pub fn is_packed_list(&self) -> bool {
        matches!(self.header().table.borrow().shape, Shape::Packed(_))
    }

    /// Keeps the entries at positions `start..end` and releases the rest.
    /// `renumber` makes the result a list. Without it each entry keeps its
    /// key, and a list cut anywhere but its end becomes a map once.
    ///
    /// For a sole array, which every caller is: on a shared one it separates
    /// first. **Cost:** O(k) for the k entries released on a list, and on a
    /// map that keeps its keys. A list's room is freed once it is more than
    /// three times the entries left. A renumbered map rebuilds its list.
    ///
    /// That list is asked of the request's memory ceiling first. A refusal
    /// ends the request, and the entries of the window then keep their keys.
    pub fn keep_window(&mut self, start: usize, end: usize, renumber: bool) {
        self.make_unique();
        let mut table = self.header().table_mut();
        if renumber && matches!(table.shape, Shape::Hashed(_)) {
            table.keep_window(start, end, false);
            if crate::budget::affords_store(table.list_cost(0)) {
                table.renumber();
            }
            return;
        }
        table.keep_window(start, end, renumber);
    }

    /// Releases the first `count` entries: [`Self::keep_window`] from
    /// `count`. O(count) on a list and on a map that keeps its keys.
    pub fn drop_first(&mut self, count: usize, renumber: bool) {
        self.keep_window(count, usize::MAX, renumber);
    }

    /// Releases the last `count` entries, keeping every other key. O(count),
    /// plus the holes at a map's end.
    pub fn drop_last(&mut self, count: usize) {
        let end = self.count().saturating_sub(count);
        self.keep_window(0, end, false);
    }

    /// Puts `values` before the first entry, taking over each reference, and
    /// makes the result a list renumbered from `"0"`. A list with room in
    /// front writes into it and moves no entry. Without room it grows by
    /// doubling, so both ends of a list grow in O(1) amortized for each
    /// entry. A map is renumbered into a list first, in O(n).
    ///
    /// The list it ends as is asked of the request's memory ceiling first.
    /// A refusal hands `values` back and changes nothing.
    pub fn prepend(&mut self, values: Vec<Value>) -> Result<(), Vec<Value>> {
        if !self.reserve_list_within_budget(values.len()) {
            return Err(values);
        }
        self.header().table_mut().prepend(values);
        Ok(())
    }

    /// Puts `values` in place of the entries at positions `start..end`,
    /// taking over each reference and releasing each entry replaced, and
    /// makes the result a list renumbered from `"0"`. This is
    /// `Core\Arr::replaceRange` on a sole array. The entries before the
    /// window do not move, and a window at the front moves no entry at all.
    /// **Cost:** O(the entries replaced, added and after the window) on a
    /// list, and O(n) on a map, which is renumbered first.
    ///
    /// The list it ends as is asked of the request's memory ceiling first.
    /// A refusal hands `values` back and changes nothing.
    pub fn replace_window(
        &mut self,
        start: usize,
        end: usize,
        values: Vec<Value>,
    ) -> Result<(), Vec<Value>> {
        if !self.reserve_list_within_budget(values.len()) {
            return Err(values);
        }
        self.make_unique();
        self.header().table_mut().replace_window(start, end, values);
        Ok(())
    }

    /// Reorders the entries so position `i` holds the entry that was at
    /// position `plan[i]`. Each keeps its key unless `renumber` makes the
    /// result a list, and a list reordered with its keys becomes a map.
    /// `false`, and nothing changed, where `plan` is not a permutation of the
    /// positions. **Cost:** O(n) moves, and the storage stays the same. Up to
    /// [`WORD_PLAN`] entries allocate nothing. While more are reordered there is
    /// a second table of the entries, 16 bytes for each entry of a list, and n
    /// bytes to check the plan.
    pub fn permute(&mut self, plan: &[usize], renumber: bool) -> bool {
        self.make_unique();
        self.header().table_mut().permute(plan, renumber)
    }

    /// Keeps the entry at position `i` where `mask[i]` is `true`, and
    /// releases the rest. Each kept entry keeps its key unless `renumber`
    /// makes the result a list. `false`, and nothing changed, where the
    /// mask's length is not the count. **Cost:** O(n) in the same storage.
    pub fn keep_by_mask(&mut self, mask: &[bool], renumber: bool) -> bool {
        self.make_unique();
        self.header().table_mut().keep_by_mask(mask, renumber)
    }

    /// Puts `values[i]` in place of the value at position `i`, taking over
    /// each reference and releasing each value it replaces. The keys and the
    /// order do not change. Hands `values` back where its length is not the
    /// count. **Cost:** O(n) in the same storage.
    pub fn rewrite_values(&mut self, values: Vec<Value>) -> Result<(), Vec<Value>> {
        self.make_unique();
        self.header().table_mut().rewrite_values(values)
    }

    /// Gives the entry at position `i` the key `keys[i]`, taking over each
    /// reference. A key that repeats an earlier one writes its value into
    /// the earlier entry, as `$a[$k] = $v` would. The next append follows
    /// the new keys. Hands `keys` back where its length is not the count, and
    /// where the request's memory ceiling refuses the lists it makes.
    /// **Cost:** O(n). Keys that a build would keep as a list make a list,
    /// with no index. Other keys make a map: a map rebuilds its index in the
    /// same storage, and a list becomes a map once.
    pub fn rekey(&mut self, keys: Vec<NvsStr>) -> Result<(), Vec<NvsStr>> {
        self.make_unique();
        let mut table = self.header().table_mut();
        if !crate::budget::affords_store(table.rekey_cost(&keys)) {
            return Err(keys);
        }
        table.rekey(keys)
    }

    /// One bit for each tag of a value ever written into this array
    /// ([`written_bit`]). A removal clears no bit, so a set bit may name a
    /// tag no live value has, and every live value's tag is set. A typed
    /// check of the elements is answered here, in one step, whenever every set
    /// bit is a tag the element type admits. It walks the entries otherwise.
    /// **What it spends:** one word per array, and one OR per write.
    #[must_use]
    pub(crate) fn written_tags(&self) -> u64 {
        self.header().table.borrow().written
    }

    /// Whether `test` is true for every value, in insertion order. Each value
    /// is borrowed, and the walk stops at the first `false`. The table is
    /// borrowed once for the whole walk, so `test` must not write to this
    /// array.
    pub(crate) fn every_value(&self, mut test: impl FnMut(Value) -> bool) -> bool {
        let table = self.header().table.borrow();
        let mut slot = 0;
        while let Some(live) = table.next_slot(slot) {
            if table.value_at(live).is_some_and(|value| !test(value)) {
                return false;
            }
            slot = live.saturating_add(1);
        }
        true
    }

    /// A new array with the same keys in the same order, whose values are
    /// what `convert` gives for each value of this one. This is the copy
    /// `array<int> as array<float>` makes, and it costs one array of this
    /// one's size.
    ///
    /// `convert` is given each value borrowed. `Ok(Some(v))` stores `v`, whose
    /// reference the copy takes over, and `Ok(None)` keeps the value as it is.
    /// An `Err` stops the walk, frees the copy and is returned.
    ///
    /// `Ok(None)` from this method means the running request cannot afford
    /// the copy. [`crate::budget::affords`] has already recorded that, so the
    /// caller allocates nothing more.
    pub(crate) fn map_values<E>(
        &self,
        mut convert: impl FnMut(Value) -> Result<Option<Value>, E>,
    ) -> Result<Option<Self>, E> {
        let cost = {
            let table = self.header().table.borrow();
            size_of::<ArrayHeader>().saturating_add(table.separation_cost())
        };
        if !crate::budget::affords(cost) {
            return Ok(None);
        }
        let copy = Self::new();
        *copy.header().table_mut() = self.header().table.borrow().separate();
        let mut from = 0;
        while let Some(slot) = copy.next_slot(from) {
            #[expect(
                clippy::expect_used,
                reason = "no program reaches this: the copy is this call's own, \
                          so nothing removes the entry `next_slot` named"
            )]
            let value = copy
                .value_at(slot)
                .expect("next_slot only names live entries");
            if let Some(converted) = convert(value)? {
                let old = copy.header().table_mut().replace_at(slot, converted);
                #[expect(
                    unsafe_code,
                    reason = "the copy owned exactly one reference to the value it \
                              replaced, and no longer holds it"
                )]
                unsafe {
                    crate::release::release_value(old);
                }
            }
            from = slot.saturating_add(1);
        }
        Ok(Some(copy))
    }

    /// A copy of every key in insertion order, which a test reads to assert
    /// `rule:types/arrays`'s ordering. It asks no memory limit, so a member
    /// walks [`Self::next_slot`] and [`Self::slot_key`] instead.
    #[must_use]
    pub fn keys(&self) -> Vec<Vec<u8>> {
        let table = self.header().table.borrow();
        let mut keys = Vec::with_capacity(table.len());
        let mut slot = 0;
        while let Some(live) = table.next_slot(slot) {
            if let Some(key) = table.key_at(live) {
                keys.push(key.as_bytes().to_vec());
            }
            slot = live.saturating_add(1);
        }
        keys
    }

    /// Makes this handle the sole owner, copying the entry storage if it was
    /// not — the copy-on-write separation, and the one place it happens.
    ///
    /// A no-op at a reference count of one, which is the fast path every
    /// mutator above is written to take.
    fn make_unique(&mut self) {
        if self.refcount() == 1 {
            return;
        }
        let copy = Self::new();
        *copy.header().table_mut() = self.header().table.borrow().separate();
        let old = std::mem::replace(&mut self.ptr, copy.ptr);
        std::mem::forget(copy);
        #[expect(
            unsafe_code,
            reason = "this handle owned exactly the reference being given up, \
                      and has already been re-pointed at the copy"
        )]
        unsafe {
            nvs_array_release(old.as_ptr());
        }
    }

    fn header(&self) -> &ArrayHeader {
        #[expect(
            unsafe_code,
            reason = "`self.ptr` is live for `&self`'s borrow: this handle owns \
                      one of the references keeping it alive"
        )]
        unsafe {
            self.ptr.as_ref()
        }
    }

    /// Gives up ownership of this handle's reference, yielding the raw pointer
    /// compiled code holds.
    ///
    /// The caller now owns exactly one reference and must eventually pass the
    /// pointer to [`nvs_array_release`] or [`NvsArray::from_raw`].
    #[must_use]
    pub fn into_raw(self) -> *mut ArrayHeader {
        let ptr = self.ptr.as_ptr();
        std::mem::forget(self);
        ptr
    }

    /// Reclaims a reference previously given up by [`NvsArray::into_raw`].
    ///
    /// # Safety
    ///
    /// `ptr` must be a pointer produced by [`NvsArray::into_raw`] (or by
    /// [`nvs_array_new`]) whose reference has not already been released, and
    /// it must not be reclaimed twice.
    ///
    /// # Panics
    ///
    /// If `ptr` is null, which no Novis array pointer ever is.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "reclaiming a reference is the caller's obligation to state"
    )]
    pub unsafe fn from_raw(ptr: *mut ArrayHeader) -> Self {
        #[expect(
            clippy::expect_used,
            reason = "no program reaches this: compiled code never holds a null \
                      array pointer, and a nullable array is a tagged value"
        )]
        let ptr = NonNull::new(ptr).expect("an Novis array pointer is never null");
        Self { ptr }
    }

    /// How many owners hold the array `ptr` refers to.
    ///
    /// # Safety
    ///
    /// `ptr` must refer to a live Novis array allocation.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "the pointee's liveness is the caller's obligation to state"
    )]
    pub unsafe fn refcount_of(ptr: *const ArrayHeader) -> usize {
        #[expect(unsafe_code, reason = "the caller guarantees the allocation is live")]
        unsafe {
            (*ptr).refcount.get()
        }
    }
}

impl Default for NvsArray {
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for NvsArray {
    fn clone(&self) -> Self {
        bump(self.ptr.as_ptr());
        Self { ptr: self.ptr }
    }
}

impl Drop for NvsArray {
    fn drop(&mut self) {
        #[expect(
            unsafe_code,
            reason = "this handle owns exactly the reference being dropped"
        )]
        unsafe {
            nvs_array_release(self.ptr.as_ptr());
        }
    }
}

impl fmt::Debug for NvsArray {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NvsArray")
            .field("refcount", &self.refcount())
            .field("count", &self.count())
            .finish()
    }
}

/// An array a [`Value`] holds, borrowed for as long as the value is: what
/// [`Value::as_array`] returns.
///
/// Read-only by construction, because it derefs to `&NvsArray` and never to
/// `&mut`: the reference belongs to whoever owns the value, so a borrower that
/// could write would change an array it does not own. Cloning the [`NvsArray`]
/// it derefs to takes a reference of the borrower's own.
pub struct ArrayRef<'a> {
    array: std::mem::ManuallyDrop<NvsArray>,
    value: std::marker::PhantomData<&'a Value>,
}

impl<'a> ArrayRef<'a> {
    /// The array `ptr` names, borrowed for `'a`.
    ///
    /// # Safety
    ///
    /// `ptr` must be the payload of a value that owns a reference to it and
    /// lives for `'a`.
    #[expect(
        unsafe_code,
        reason = "the liveness of the borrowed reference is the caller's obligation to state"
    )]
    pub(crate) unsafe fn borrowed(ptr: *mut ArrayHeader) -> Self {
        #[expect(
            unsafe_code,
            reason = "the caller's value owns this reference for `'a`, and the handle is never dropped"
        )]
        let array = unsafe { NvsArray::from_raw(ptr) };
        Self {
            array: std::mem::ManuallyDrop::new(array),
            value: std::marker::PhantomData,
        }
    }
}

impl std::ops::Deref for ArrayRef<'_> {
    type Target = NvsArray;

    fn deref(&self) -> &NvsArray {
        &self.array
    }
}

impl fmt::Debug for ArrayRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.array, f)
    }
}

/// Adds one reference to the array at `ptr`.
///
/// Not itself `unsafe` to *call* from this module because every caller here
/// already holds a live handle.
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
fn bump(ptr: *mut ArrayHeader) {
    #[expect(
        unsafe_code,
        reason = "every caller in this module holds a live reference to `ptr`"
    )]
    let header = unsafe { &*ptr };
    #[expect(
        clippy::expect_used,
        reason = "no program reaches this: each reference is a pointer stored in \
                  memory, and memory cannot hold `usize::MAX` of them"
    )]
    let count = header
        .refcount
        .get()
        .checked_add(1)
        .expect("an Novis array's reference count cannot overflow a usize");
    header.refcount.set(count);
}

/// Drops one reference to the array at `ptr`, reporting whether that was the
/// last.
///
/// Does **not** free: [`crate::release`] owns that step, so a nested array's
/// or object's release never recurses.
///
/// # Safety
///
/// `ptr` must refer to a live Novis array allocation whose reference the caller
/// owns.
#[expect(
    unsafe_code,
    reason = "owning the reference is the caller's obligation to state"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
pub(crate) unsafe fn drop_one(ptr: *mut ArrayHeader) -> bool {
    #[expect(unsafe_code, reason = "the caller guarantees the allocation is live")]
    let header = unsafe { &*ptr };
    #[expect(
        clippy::expect_used,
        reason = "no program reaches this: the caller owns a reference, so the \
                  count is at least one"
    )]
    let remaining = header
        .refcount
        .get()
        .checked_sub(1)
        .expect("a released array holds the caller's reference");
    header.refcount.set(remaining);
    remaining == 0
}

/// Frees an array allocation whose count reached zero, handing every value it
/// held to `work` rather than releasing it here — see [`crate::release`].
///
/// Each entry's *key* is an ordinary string, which owns no Novis value, so
/// dropping the entry frees the key directly.
///
/// The values are read out of the store itself, so freeing an array allocates
/// nothing for them. A copy beside the store would be 16 bytes for each entry
/// of a map, taken at the moment a request at its memory limit gives memory
/// back. An array of more than [`crate::release::INLINE`] slots also keeps the
/// containers that wait in its store ([`keep_dying`]).
///
/// # Safety
///
/// `ptr` must refer to an Novis array allocation whose reference count reached
/// zero in [`drop_one`], and must be dismantled exactly once.
#[expect(
    unsafe_code,
    reason = "reaching zero exactly once is the caller's obligation to state"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
pub(crate) unsafe fn dismantle(ptr: *mut ArrayHeader, work: &mut crate::release::Worklist) {
    #[expect(
        unsafe_code,
        reason = "the count reached zero, so nothing else can observe the \
                  allocation; it was produced by `Box::leak` in `NvsArray::new`"
    )]
    let boxed = unsafe { Box::from_raw(ptr) };
    let slots = boxed.table_mut().slot_end();
    if slots > crate::release::INLINE {
        let waiting = keep_dying(&mut boxed.table_mut().shape);
        if waiting {
            work.push(crate::release::Dying::Rest(Box::into_raw(boxed)));
        }
        return;
    }
    let shape = std::mem::replace(&mut boxed.table_mut().shape, Shape::Packed(VecDeque::new()));
    let mut step = |value: Value| {
        #[expect(
            unsafe_code,
            reason = "the array owned exactly one reference to each value it \
                      held, and it no longer exists"
        )]
        if let Some(dying) = unsafe { crate::release::step_field(value) } {
            work.push(dying);
        }
    };
    match shape {
        Shape::Packed(values) => values.into_iter().for_each(&mut step),
        Shape::Hashed(hashed) => {
            for entry in hashed.entries.into_iter().flatten() {
                step(entry.value);
            }
        }
    }
}

/// Drops the reference a dying array owned to each of its values, and keeps in
/// its store only the containers whose last reference that was, in their order.
/// Returns whether there is one. The store does not grow. O(n).
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
fn keep_dying(shape: &mut Shape) -> bool {
    let reached_zero = |value: Value| {
        #[expect(
            unsafe_code,
            reason = "the array owned exactly one reference to each value it \
                      held, it is dying, and each value is passed here once"
        )]
        let dying = unsafe { crate::release::step_field(value) };
        dying.is_some()
    };
    match shape {
        Shape::Packed(values) => {
            let stored = values.make_contiguous();
            let mut kept = 0usize;
            for at in 0..stored.len() {
                let Some(value) = stored.get(at).copied() else {
                    break;
                };
                if reached_zero(value)
                    && let Some(slot) = stored.get_mut(kept)
                {
                    *slot = value;
                    kept = kept.saturating_add(1);
                }
            }
            values.truncate(kept);
            !values.is_empty()
        }
        Shape::Hashed(hashed) => {
            // The index has a reference to each key, and no key is read again.
            hashed.index = Index::default();
            hashed
                .entries
                .retain(|cell| cell.as_ref().is_some_and(|entry| reached_zero(entry.value)));
            !hashed.entries.is_empty()
        }
    }
}

/// Takes the last waiting container out of an array [`dismantle`] left as
/// [`crate::release::Dying::Rest`]. The array goes back onto `work` while it has
/// more, and is freed otherwise.
///
/// # Safety
///
/// `ptr` must be the array of a [`crate::release::Dying::Rest`] that was just
/// taken off its worklist, and must not be used after this call.
#[expect(
    unsafe_code,
    reason = "that the pointer came off the worklist is the caller's obligation to state"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
pub(crate) unsafe fn take_dying(
    ptr: *mut ArrayHeader,
    work: &mut crate::release::Worklist,
) -> Option<crate::release::Dying> {
    #[expect(
        unsafe_code,
        reason = "`Box::into_raw` made the pointer, and the worklist was its one owner \
                  until it gave it to this call"
    )]
    let boxed = unsafe { Box::from_raw(ptr) };
    let (value, more) = match &mut boxed.table_mut().shape {
        Shape::Packed(values) => (values.pop_back(), !values.is_empty()),
        Shape::Hashed(hashed) => {
            let last = hashed.entries.pop().flatten();
            (last.map(|entry| entry.value), !hashed.entries.is_empty())
        }
    };
    if more {
        work.push(crate::release::Dying::Rest(Box::into_raw(boxed)));
    }
    let value = value?;
    // Its count is zero already, so it is taken apart and not released again.
    let object = value.obj_ptr().map(crate::release::Dying::Object);
    object.or_else(|| value.array_ptr().map(crate::release::Dying::Array))
}

// ---------------------------------------------------------------------------
// The primitives compiled code calls
// ---------------------------------------------------------------------------
//
// The same split [`crate::string`]'s own primitives are on, for the same
// reason: none of these can fail, so none of them wears `rule:errors/propagation`'s
// checked-return shape. Every one is `extern "C"` and never
// `extern "C-unwind"`.
//
// **A `Value` crosses this boundary through a pointer, never by value.** A
// 16-byte struct is classified differently by the SysV and Windows x64 ABIs —
// two integer registers on one, a hidden pointer on the other — and
// `nvs-codegen` would have to encode that difference to call these at all.
// Every site that needs one therefore passes the address of a 16-byte slot the
// caller owns, which is exactly what `rule:errors/propagation`'s own `(ctx, args, out)` helper
// shape already does, so codegen reuses `store_value`/`load_value` unchanged.
//
// Every mutator consumes one reference to its `array` argument and returns
// one — see this module's copy-on-write decision, which is the whole reason
// the signatures are shaped that way rather than returning nothing.

thread_local! {
    /// This thread's empty array — the module docs § *an empty array is a
    /// per-thread singleton*. Null until the thread's first [`nvs_array_new`].
    /// The slot owns one reference, which [`release_empty_array`] and the
    /// thread's end give up.
    ///
    /// `const`-initialized, so its first read allocates nothing. Its
    /// destructor is registered at the first [`nvs_array_new`], which is never
    /// inside the allocator, so [`crate::alloc`]'s § *The one trap* does not
    /// apply: no allocation path reads this slot.
    static EMPTY: EmptySlot = const { EmptySlot(Cell::new(std::ptr::null_mut())) };
}

/// [`EMPTY`]'s cell, which releases the singleton's reference when its thread
/// ends. Without that, every thread that ran a `[]` and ended kept one header
/// until the process ended, so the heap grew with the threads a process ever
/// ended.
struct EmptySlot(Cell<*mut ArrayHeader>);

impl EmptySlot {
    /// Gives up the slot's reference, and leaves the slot empty, so the next
    /// [`nvs_array_new`] allocates a new singleton.
    fn release(&self) {
        let ptr = self.0.replace(std::ptr::null_mut());
        if !ptr.is_null() {
            #[expect(
                unsafe_code,
                reason = "the slot owned exactly this one reference, and it is \
                          cleared before the release"
            )]
            unsafe {
                nvs_array_release(ptr);
            }
        }
    }
}

impl Drop for EmptySlot {
    fn drop(&mut self) {
        self.release();
    }
}

/// Frees this thread's empty-array singleton, unless a value still holds it.
/// [`crate::budget::release_pooled_blocks`] calls it before it empties the
/// allocator cache, so the header goes back to the heap and not into a cache
/// the thread no longer uses. The next `[]` on the thread allocates a new one.
pub(crate) fn release_empty_array() {
    // A thread whose slot was already destroyed has nothing left to free.
    let _ = EMPTY.try_with(EmptySlot::release);
}

/// An empty array with one more reference than it had —
/// `nvs_ir::InstKind::ArrayNew`'s allocation half, which allocates only the
/// first time a thread asks.
///
/// The array is the thread's singleton, so this is a refcount bump rather than
/// a `Box`; the module docs § *an empty array is a per-thread singleton* own
/// why nothing can observe the sharing. It is also the **only** producer that
/// hands the singleton out — [`NvsArray::new`] still allocates, for the callers
/// that mean to write through the handle they get.
///
/// The one primitive here that is safe to call: it reads no pointer the caller
/// supplied, because it takes none.
#[expect(
    unsafe_code,
    reason = "exporting an unmangled symbol is what makes compiled code able \
              to call this at all"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub extern "C" fn nvs_array_new() -> *mut ArrayHeader {
    EMPTY
        .try_with(|slot| {
            let mut ptr = slot.0.get();
            if ptr.is_null() {
                // The slot's own reference, which outlives every caller's.
                ptr = NvsArray::new().into_raw();
                slot.0.set(ptr);
            }
            bump(ptr);
            ptr
        })
        // The thread is ending and its slot is gone: the caller gets an
        // array of its own, with the one reference it owns.
        .unwrap_or_else(|_| NvsArray::new().into_raw())
}

/// Allocates this thread's empty-array singleton if nothing has yet, so a test
/// measuring an allocation balance can open its window after it.
///
/// One header per thread is neither a leak nor a frame's local, but a
/// [`crate::budget::live_bytes`] balance taken across the thread's *first* `[]`
/// cannot tell it from one — the module docs § *an empty array is a per-thread
/// singleton* own why it is there. Every later `[]` on that thread allocates
/// nothing at all, which is what makes one call at the top of a measured run
/// enough.
pub fn prime_empty_array() {
    #[expect(
        unsafe_code,
        reason = "this line owns exactly the reference it gives back"
    )]
    unsafe {
        nvs_array_release(nvs_array_new());
    }
}

/// Adds a reference — `nvs_ir::InstKind::Retain` for a `Ty::Array` operand.
///
/// Compiled code does not call this: `nvs-codegen`'s `emit_refcount` repeats
/// its work inline on the count word at [`ARRAY_REFCOUNT_OFFSET`]. A change to
/// what a retain does here changes that function and its `const` block with it.
///
/// # Safety
///
/// `ptr` must refer to a live Novis array allocation.
#[expect(
    unsafe_code,
    reason = "compiled code passes a raw array pointer whose liveness the \
              signature cannot express"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_retain(ptr: *mut ArrayHeader) {
    crate::budget::count_refcount_call(true);
    if ptr.is_null() {
        return;
    }
    bump(ptr);
}

/// Drops a reference, freeing the array and everything it solely owns if it
/// was the last — `nvs_ir::InstKind::Release` for a `Ty::Array` operand.
///
/// Compiled code calls this for every release of this kind. `nvs-codegen`'s
/// `emit_refcount` emits the matching retain inline, so the count word's
/// layout at [`ARRAY_REFCOUNT_OFFSET`] is shared with it.
///
/// # Safety
///
/// `ptr` must refer to a live Novis array allocation whose reference this caller
/// owns, and must not be released twice.
#[expect(
    unsafe_code,
    reason = "compiled code passes a raw array pointer whose ownership the \
              signature cannot express"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_release(ptr: *mut ArrayHeader) {
    crate::budget::count_refcount_call(false);
    if ptr.is_null() {
        return;
    }
    #[expect(unsafe_code, reason = "the caller guarantees it owns the reference")]
    unsafe {
        crate::release::release_value(Value::from_array_ptr(ptr));
    }
}

/// The entry at `key`, or `None` when the key is absent — the one lookup
/// every read in this module is built out of, and the only one that tells an
/// absent key from a stored `null`. `key`'s digest is cached in its header,
/// so a second lookup with the same string hashes nothing.
///
/// # Safety
///
/// `array` must refer to a live Novis array allocation and `key` to a live
/// Novis string allocation.
#[expect(
    unsafe_code,
    reason = "the pointees' liveness is the caller's obligation to state"
)]
pub(crate) unsafe fn entry(array: *mut ArrayHeader, key: *const StrHeader) -> Option<Value> {
    #[expect(unsafe_code, reason = "the caller guarantees both pointees are live")]
    unsafe {
        (*array).table.borrow().get(KeyRef::of_raw(key))
    }
}

/// [`entry`] for an integer key, answered straight out of a list-shaped
/// array's `Vec<Value>` — see [`nvs_array_get_index`] for why that path
/// exists.
///
/// # Safety
///
/// `array` must refer to a live Novis array allocation.
#[expect(
    unsafe_code,
    reason = "the pointee's liveness is the caller's obligation to state"
)]
pub(crate) unsafe fn entry_at_index(array: *mut ArrayHeader, index: i64) -> Option<Value> {
    #[expect(unsafe_code, reason = "the caller guarantees the array is live")]
    unsafe {
        (*array).table.borrow().get_index(index)
    }
}

/// Reads the entry at `key` **without** retaining what it holds, answering a
/// missing key with `null`.
///
/// A read written in source goes through `nvs_array_required_get` instead,
/// which throws on an absent key (`nvs_ir::InstKind::ArrayGet`). Neither the
/// array nor the key is consumed,
/// and the value written to `out` is *borrowed*: the array keeps its
/// reference, so a caller that stores the result retains it itself.
///
/// # Safety
///
/// `array` must refer to a live Novis array allocation, `key` to a live Novis
/// string allocation, and `out` to a writable, aligned 16-byte slot.
#[expect(
    unsafe_code,
    reason = "compiled code passes two raw pointers whose liveness the \
              signature cannot express"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_get(
    array: *mut ArrayHeader,
    key: *const StrHeader,
    out: *mut Value,
) {
    #[expect(unsafe_code, reason = "the caller guarantees every pointee is live")]
    unsafe {
        out.write(entry(array, key).unwrap_or_default());
    }
}

/// Reads the entry at the integer key `index`, **without** retaining what it
/// holds and **without rendering a key** — the `int`/`uint` half of
/// `nvs_ir::InstKind::ArrayGet`.
///
/// Semantically identical to [`nvs_array_get`] called with `index`'s decimal
/// form: `$a[8]` is `$a["8"]` (`rule:types/arrays`), and a negative index names the
/// key `"-1"` exactly as its decimal form does. What differs is that a list-shaped
/// array answers straight out of its `Vec<Value>` — no decimal, no `NvsStr`,
/// no hash — which is the saving this module's packed decision exists for.
/// Neither the array nor the index is consumed, and the value written to `out`
/// is *borrowed*.
///
/// # Safety
///
/// `array` must refer to a live Novis array allocation and `out` to a writable,
/// aligned 16-byte slot.
#[expect(
    unsafe_code,
    reason = "compiled code passes two raw pointers whose liveness the \
              signature cannot express"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_get_index(array: *mut ArrayHeader, index: i64, out: *mut Value) {
    #[expect(unsafe_code, reason = "the caller guarantees every pointee is live")]
    unsafe {
        out.write(entry_at_index(array, index).unwrap_or_default());
    }
}

/// Whether `key` is present — `Core\Arr::hasKey`'s entry point. Consumes
/// nothing.
///
/// # Safety
///
/// `array` must refer to a live Novis array allocation and `key` to a live Novis
/// string allocation.
#[expect(
    unsafe_code,
    reason = "compiled code passes two raw pointers whose liveness the \
              signature cannot express"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_has_key(array: *mut ArrayHeader, key: *const StrHeader) -> bool {
    #[expect(unsafe_code, reason = "the caller guarantees both pointees are live")]
    unsafe {
        entry(array, key).is_some()
    }
}

/// Writes `value` at `key` — `nvs_ir::InstKind::ArraySet`.
///
/// Consumes one reference to `array`, one to `key` and one to `value`, and
/// returns the one reference to the array that now holds the entry: the same
/// pointer when `array` was uniquely owned, a separated copy otherwise.
///
/// Where [`NvsArray::affords_write`] refuses, `array` comes back exactly as it
/// arrived and the other two references are released — the degenerate answer a
/// primitive with no status channel has in place of one. The refusal is a
/// **complete no-op**, the separation included: a copy that was made but not
/// written, or a write into the original a `foreach` is still walking, is the
/// one way a refused write reaches [`nvs_array_value_at`]'s live-entry
/// expectation.
///
/// # Safety
///
/// `array` must refer to a live Novis array allocation whose reference the
/// caller owns, `key` to a live Novis string allocation whose reference the
/// caller owns, and `value` must point at a readable `Value` that owns the
/// reference it transfers.
#[expect(
    unsafe_code,
    reason = "compiled code passes raw pointers whose ownership the signature \
              cannot express"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_set(
    array: *mut ArrayHeader,
    key: *mut StrHeader,
    value: *const Value,
) -> *mut ArrayHeader {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees it owns one reference to each argument \
                  and that `value` points at a readable 16-byte slot"
    )]
    unsafe {
        let mut handle = NvsArray::from_raw(array);
        if !handle.affords_write() {
            drop(NvsStr::from_raw(key));
            crate::release::release_value(value.read());
            return handle.into_raw();
        }
        handle.set(NvsStr::from_raw(key), value.read());
        handle.into_raw()
    }
}

/// Writes `value` at the integer key `index` — the `int`/`uint` half of
/// `nvs_ir::InstKind::ArraySet`, building no key string while the array is a
/// list.
///
/// Semantically identical to [`nvs_array_set`] called with `index`'s decimal
/// form, the append counter included: a write at `8` still makes the next
/// `$a[]` land at `9`. Consumes one reference to `array` and one to `value`,
/// and returns the one reference to the array that now holds the entry — see
/// [`nvs_array_set`]. The index owns nothing, so nothing about it is consumed.
///
/// A refused write answers the same way [`nvs_array_set`]'s does — the array
/// unchanged, `value`'s reference released, and neither a growth nor a
/// separation taken.
///
/// # Safety
///
/// `array` must refer to a live Novis array allocation whose reference the
/// caller owns, and `value` must point at a readable `Value` that owns the
/// reference it transfers.
#[expect(
    unsafe_code,
    reason = "compiled code passes raw pointers whose ownership the signature \
              cannot express"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_set_index(
    array: *mut ArrayHeader,
    index: i64,
    value: *const Value,
) -> *mut ArrayHeader {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees it owns one reference to `array` and \
                  that `value` points at a readable 16-byte slot"
    )]
    unsafe {
        let mut handle = NvsArray::from_raw(array);
        if !handle.affords_write() {
            crate::release::release_value(value.read());
            return handle.into_raw();
        }
        handle.set_index(index, value.read());
        handle.into_raw()
    }
}

/// The key of a lent write, [`NvsArray::set_lent`].
#[derive(Debug)]
pub enum Lent {
    /// A string key, whose reference the write takes over.
    Key(NvsStr),
    /// An integer key.
    Index(i64),
}

/// Makes `array` the only owner of its storage, copying it where another
/// holder shares it — `nvs_ir::InstKind::ArraySole`. Consumes one reference
/// and returns the one reference to the sole array.
///
/// The ownership pass puts this before an element's read when it lends the
/// element to an owning `Core` member, so the member's reference is the
/// entry's only one. A copy the memory ceiling refuses returns `array`
/// unchanged. The breach is then recorded, so the member refuses to run and
/// never takes the entry.
///
/// # Safety
///
/// `array` must refer to a live Novis array allocation whose reference the
/// caller owns.
#[expect(
    unsafe_code,
    reason = "compiled code passes raw pointers whose ownership the signature \
              cannot express"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_sole(array: *mut ArrayHeader) -> *mut ArrayHeader {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees it owns one reference to `array`"
    )]
    let mut handle = unsafe { NvsArray::from_raw(array) };
    handle.sole();
    handle.into_raw()
}

/// [`nvs_array_set`] for an entry that was lent to an owning `Core` member:
/// it writes `value` at `key` and does not release the entry's old value,
/// because the member took that reference ([`NvsArray::set_lent`]).
/// Consumes one reference to `array`, `key` and `value`, and returns the one
/// reference to `array`.
///
/// # Safety
///
/// As [`nvs_array_set`], and `array` is solely owned and has `key`.
#[expect(
    unsafe_code,
    reason = "compiled code passes raw pointers whose ownership the signature \
              cannot express"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_set_lent(
    array: *mut ArrayHeader,
    key: *mut StrHeader,
    value: *const Value,
) -> *mut ArrayHeader {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees it owns one reference to each argument \
                  and that `value` points at a readable 16-byte slot"
    )]
    unsafe {
        let mut handle = NvsArray::from_raw(array);
        handle.set_lent(Lent::Key(NvsStr::from_raw(key)), value.read());
        handle.into_raw()
    }
}

/// [`nvs_array_set_lent`] at the integer key `index`, as
/// [`nvs_array_set_index`] is to [`nvs_array_set`].
///
/// # Safety
///
/// As [`nvs_array_set_index`], and `array` is solely owned and has `index`.
#[expect(
    unsafe_code,
    reason = "compiled code passes raw pointers whose ownership the signature \
              cannot express"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_set_index_lent(
    array: *mut ArrayHeader,
    index: i64,
    value: *const Value,
) -> *mut ArrayHeader {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees it owns one reference to `array` and \
                  that `value` points at a readable 16-byte slot"
    )]
    unsafe {
        let mut handle = NvsArray::from_raw(array);
        handle.set_lent(Lent::Index(index), value.read());
        handle.into_raw()
    }
}

/// Appends `value` under the next integer key —
/// `nvs_ir::InstKind::ArrayAppend`, `$a[] = expr`.
///
/// Consumes one reference to `array` and one to `value`, and writes into `out`
/// the one reference to the array that now holds the entry — see
/// [`nvs_array_set`], whose protocol this shares apart from where the array
/// comes back.
///
/// Answers [`crate::OK`], or [`crate::THROWN`] where the next integer key is
/// already live: PHP 8.5's *"Cannot add element to the array as the next
/// element is already occupied"*, raised as
/// [`ThrownClass::Logic`](crate::ThrownClass::Logic) because that is the
/// `Core\Error` tree's class for a program that asked for something its own state forbids.
/// **On that refusal `array` is written to `out` unchanged and `value`'s
/// reference is released**, so the pointer the caller already holds stays live
/// and stays owned and there is nothing for the error path to re-point — see
/// this module's *the append is the one array write with a fault channel* for
/// why the signature is this shape at all.
///
/// Or [`crate::FATAL`] where [`NvsArray::affords_write`] refuses the entry: the
/// same unchanged array and the same released reference, reported through the
/// status this signature already carries rather than as a degenerate value.
/// That is what [`nvs_array_set`] cannot do and why the two answer a ceiling
/// differently.
///
/// # Safety
///
/// `ctx` must refer to the live [`Ctx`](crate::Ctx) of the request this call
/// runs inside, `array` to a live Novis array allocation whose reference the
/// caller owns, `value` must point at a readable `Value` that owns the
/// reference it transfers, and `out` must point at a writable pointer-wide
/// slot.
#[expect(
    unsafe_code,
    reason = "compiled code passes a raw pointer and a value whose ownership \
              the signature cannot express"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_append(
    ctx: *mut crate::Ctx,
    array: *mut ArrayHeader,
    value: *const Value,
    out: *mut *mut ArrayHeader,
) -> i32 {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees it owns one reference to each argument, \
                  that `value` points at a readable 16-byte slot, and that \
                  `ctx` and `out` are live and writable"
    )]
    unsafe {
        let mut handle = NvsArray::from_raw(array);
        if !handle.affords_write() {
            crate::release::release_value(value.read());
            out.write(handle.into_raw());
            return crate::abi::report_refusal(&mut *ctx);
        }
        let outcome = handle.try_append(value.read());
        out.write(handle.into_raw());
        match outcome {
            Ok(()) => crate::OK,
            Err(refused) => {
                crate::release::release_value(refused);
                (*ctx).set_pending_as(
                    crate::ThrownClass::Logic,
                    "Cannot add element to the array as the next element is already occupied",
                );
                crate::THROWN
            }
        }
    }
}

/// Copies every entry of `subject` into `array` — `nvs_ir::InstKind::ArraySpread`,
/// the `[...$a]` array-literal element.
///
/// Consumes one reference to `array` and **borrows** `subject`, writing into
/// `out` the one reference to the array that now holds the entries. Every
/// value copied is **retained** before it is stored, because the entry is now
/// held by two arrays; the caller emits no retain of its own beside this.
///
/// **Which key survives is `rule:types/arrays`'s rule, not a representation question.** A key that reads as a
/// canonical decimal integer is *renumbered* — appended under this array's own
/// counter — and every other key is preserved, overwriting an entry already
/// there in place. That is PHP's own spread, expressed in the two writes Novis
/// already has, and [`Table::note_key`] is where the identical predicate
/// already decides where a later `$a[]` lands. [`SlotKey::Index`] is therefore
/// not the test: it says the subject is *packed*, which every list is and no
/// hashed array is, so a hashed `"5"` takes the same renumbering by way of
/// [`integer_key`].
///
/// Answers [`crate::OK`], or [`crate::THROWN`] where an append is refused as
/// [`nvs_array_append`]'s is. See this module's *the append is the one array
/// write with a fault channel*.
///
/// **On a failure the caller still owns its reference to `array`**, and `out`
/// is `array`. A shared `array` is unchanged, and the copy this made is freed.
/// One with no other holder has the entries copied so far. The compiled error
/// path releases `array`, which is the thread's shared empty array where a
/// literal opens with a spread. **What it spends:** one retain and one release
/// where `array` is shared.
///
/// Or [`crate::FATAL`] where [`NvsArray::affords_write`] refuses an entry, which
/// is asked per entry rather than for the spread as a whole: a subject large
/// enough to cross a ceiling crosses it partway through, and stopping there is
/// what bounds the copy instead of the loop around it.
///
/// # Safety
///
/// `ctx` must refer to the live [`Ctx`](crate::Ctx) of the request this call
/// runs inside, `array` and `subject` to live Novis array allocations, the
/// caller owning `array`'s reference and holding `subject` live for the call,
/// and `out` must point at a writable pointer-wide slot.
#[expect(
    unsafe_code,
    reason = "compiled code passes raw pointers whose ownership the signature \
              cannot express"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_spread(
    ctx: *mut crate::Ctx,
    array: *mut ArrayHeader,
    subject: *mut ArrayHeader,
    out: *mut *mut ArrayHeader,
) -> i32 {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees one owned reference to `array`, a live \
                  `subject`, and that `ctx` and `out` are live and writable"
    )]
    unsafe {
        let mut handle = NvsArray::from_raw(array);
        // The first write copies a shared target and gives up its reference.
        // The caller releases `array` itself when this fails, so a second
        // reference is kept for it. A sole owner is written in place.
        let kept = (handle.refcount() > 1).then(|| handle.clone());
        // The subject's reference belongs to whoever lowered it — the
        // literal's element list borrows it, exactly as a call argument
        // borrows a receiver — so this handle must not run its own drop.
        let source = std::mem::ManuallyDrop::new(NvsArray::from_raw(subject));
        // Every read below takes its own scoped borrow of the subject's
        // table, so a write into `handle` never overlaps one. `set` releases
        // the value it replaces, and that release may run a `finally`. That
        // code reaches neither array. The destination is the literal under
        // construction, which nothing else can name yet. The subject has the
        // caller's reference beside the one of the property it was read from,
        // so a write through that property copies it first
        // (`nvs_ir`'s `Lowering::stage_spread_subject`).
        let mut refused = None;
        // Room for every entry is reserved once, so the loop below grows the
        // destination's store at most once. A spread whose entries do not fit
        // the request's budget stops here, with the same fault as below.
        let mut over_ceiling = !handle.reserve_within_budget(source.count());
        let mut from = 0;
        while let Some(slot) = source.next_slot(from).filter(|_| !over_ceiling) {
            from = slot.saturating_add(1);
            // Asked once per entry and ahead of the retain, so a spread of a
            // large subject is bounded entry by entry rather than as the one
            // operation a program wrote.
            if !handle.affords_write() {
                over_ceiling = true;
                break;
            }
            // The subject is held live for the call and no program code
            // changes it, so the entry `next_slot` named is still there.
            let (Some(value), Some(key)) = (source.value_at(slot), source.slot_key(slot)) else {
                continue;
            };
            value.retain();
            match key {
                SlotKey::Str(key) if integer_key(key.as_bytes()).is_none() => {
                    handle.set(key, value)
                }
                SlotKey::Index(_) | SlotKey::Str(_) => {
                    if let Err(value) = handle.try_append(value) {
                        refused = Some(value);
                        break;
                    }
                }
            }
        }
        let left = match kept {
            Some(kept) if over_ceiling || refused.is_some() => kept,
            _ => handle,
        };
        out.write(left.into_raw());
        if over_ceiling {
            return crate::abi::report_refusal(&mut *ctx);
        }
        match refused {
            None => crate::OK,
            Some(value) => {
                crate::release::release_value(value);
                (*ctx).set_pending_as(
                    crate::ThrownClass::Logic,
                    "Cannot add element to the array as the next element is already occupied",
                );
                crate::THROWN
            }
        }
    }
}

/// [`nvs_array_spread`] for a literal that opens with a spread, `[...$a, …]`,
/// where the ownership pass gave the literal `subject`'s reference
/// (`rule:types/a-replaced-value-is-changed-in-place`). `array` is the
/// literal's empty array.
///
/// A `subject` that is a list and has no other holder is the literal itself:
/// its keys are the ones a spread would give it, so `array` is released and
/// `subject` is written to `out`. Any other `subject` is spread into `array`
/// as [`nvs_array_spread`] does, and its reference is released when that
/// succeeds. On a failure the reference stays with the caller, exactly as a
/// refused [`nvs_array_append`] leaves its array. **What it spends:** one
/// shape test per call.
///
/// # Safety
///
/// As [`nvs_array_spread`], and the caller owns one reference to `subject`
/// as well, which this takes only where it returns [`crate::OK`].
#[expect(
    unsafe_code,
    reason = "compiled code passes raw pointers whose ownership the signature \
              cannot express"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_spread_owned(
    ctx: *mut crate::Ctx,
    array: *mut ArrayHeader,
    subject: *mut ArrayHeader,
    out: *mut *mut ArrayHeader,
) -> i32 {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees one owned reference to `array` and one to \
                  `subject`, and that `ctx` and `out` are live and writable"
    )]
    unsafe {
        let source = std::mem::ManuallyDrop::new(NvsArray::from_raw(subject));
        let empty = std::mem::ManuallyDrop::new(NvsArray::from_raw(array));
        if source.refcount() == 1 && source.is_list() && empty.is_empty() {
            nvs_array_release(array);
            out.write(subject);
            return crate::OK;
        }
        let status = nvs_array_spread(ctx, array, subject, out);
        if status == crate::OK {
            nvs_array_release(subject);
        }
        status
    }
}

/// Removes `key` if present — `unset($a[$k])`.
///
/// Consumes one reference to `array` and returns the one reference to the
/// array without the entry — see [`nvs_array_set`]. `key` is borrowed, not
/// consumed: nothing is stored, so nothing needs to be owned. A removal whose
/// copy the memory ceiling refuses returns `array` unchanged.
///
/// # Safety
///
/// `array` must refer to a live Novis array allocation whose reference the
/// caller owns, and `key` to a live Novis string allocation.
#[expect(
    unsafe_code,
    reason = "compiled code passes raw pointers whose ownership the signature \
              cannot express"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_unset(
    array: *mut ArrayHeader,
    key: *const StrHeader,
) -> *mut ArrayHeader {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees it owns `array`'s reference and that \
                  `key` is live"
    )]
    unsafe {
        let mut handle = NvsArray::from_raw(array);
        let bytes = NvsStr::bytes_of(key).to_vec();
        handle.unset(&bytes);
        handle.into_raw()
    }
}

/// How many entries the array holds — `Core\Arr::count`'s entry point.
/// Consumes nothing.
///
/// # Safety
///
/// `array` must refer to a live Novis array allocation.
#[expect(
    unsafe_code,
    reason = "compiled code passes a raw array pointer whose liveness the \
              signature cannot express"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_count(array: *const ArrayHeader) -> i64 {
    #[expect(unsafe_code, reason = "the caller guarantees the allocation is live")]
    let live = unsafe { (*array).table.borrow().len() };
    // A vector holds at most `isize::MAX` entries, so the count always fits.
    i64::try_from(live).unwrap_or(i64::MAX)
}

/// The position of the first live entry at or after `from`, or `-1` when there
/// is none — one `foreach` step over `rule:types/arrays`'s insertion order. Consumes
/// nothing.
///
/// A cursor and no borrowed iterator, because the loop body runs compiled code
/// between two steps. Most loops hold a reference to the array of their own, so
/// a write inside the body separates and the cursor walks the array the loop
/// started on, as PHP's by-value `foreach` does. A loop whose body writes only
/// its own entry holds none (`nvs_ir`'s ownership pass). The variable it walks
/// then keeps the array alive, and such a write moves no entry.
///
/// # Safety
///
/// `array` must refer to a live Novis array allocation.
#[expect(
    unsafe_code,
    reason = "compiled code passes a raw array pointer whose liveness the \
              signature cannot express"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_next_slot(array: *const ArrayHeader, from: usize) -> i64 {
    #[expect(unsafe_code, reason = "the caller guarantees the allocation is live")]
    let slot = unsafe { (*array).table.borrow().next_slot(from) };
    // A vector holds at most `isize::MAX` entries, so every position fits.
    slot.and_then(|slot| i64::try_from(slot).ok()).unwrap_or(-1)
}

/// The key at `slot`, as a fresh reference the caller owns — `foreach`'s
/// `$k` binding. Consumes nothing.
///
/// # Safety
///
/// `array` must refer to a live Novis array allocation, and `slot` must be a
/// position [`nvs_array_next_slot`] returned and nothing has removed since.
#[expect(
    unsafe_code,
    reason = "compiled code passes a raw array pointer and a slot the \
              signature cannot bound"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_key_at(
    array: *const ArrayHeader,
    slot: usize,
) -> *mut StrHeader {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the allocation is live and the slot is \
                  a live entry's"
    )]
    #[expect(
        clippy::expect_used,
        reason = "no program reaches this: a `foreach` retains the array it walks, \
                  or the ownership pass proved that its body writes only the entry \
                  the cursor is on, so nothing removes that entry"
    )]
    let key = unsafe {
        (*array)
            .table
            .borrow()
            .key_at(slot)
            .expect("a foreach cursor only names live entries")
    };
    key.into_raw()
}

/// Writes the value at `slot` into `out`, borrowed rather than retained —
/// `foreach`'s `$v` binding. Consumes nothing.
///
/// # Safety
///
/// `array` must refer to a live Novis array allocation, `slot` must be a
/// position [`nvs_array_next_slot`] returned and nothing has removed since,
/// and `out` must be a writable, aligned 16-byte slot.
#[expect(
    unsafe_code,
    reason = "compiled code passes raw pointers and a slot the signature \
              cannot bound"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nvs_array_value_at(
    array: *const ArrayHeader,
    slot: usize,
    out: *mut Value,
) {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the allocation is live, that the slot \
                  is a live entry's, and that `out` is a writable 16-byte slot"
    )]
    #[expect(
        clippy::expect_used,
        reason = "no program reaches this: a `foreach` retains the array it walks, \
                  or the ownership pass proved that its body writes only the entry \
                  the cursor is on. The walk of an `is array<T>` test runs no \
                  program code. So nothing removes the entry the cursor is on"
    )]
    unsafe {
        let value = (*array)
            .table
            .borrow()
            .value_at(slot)
            .expect("a foreach cursor only names live entries");
        out.write(value);
    }
}

crate::nvs_helper! {
    /// `nvs_ir::Helper::ArrayInoutWrite`: one write to a `foreach (… as inout
    /// $v)` binding, `rule:iteration/an-inout-loop-walks-the-array-it-began-with`.
    ///
    /// `args[0]` is the subject variable's array, whose reference the write
    /// consumes and gives back as the result. `args[1]` is the array the loop
    /// walks, borrowed. `args[2]` is the position the cursor is on, and
    /// `args[3]` the value, whose reference this body consumes whether it
    /// returns or throws. A limit check that ends the call before the body
    /// leaves it as it was.
    ///
    /// Where the subject is still the walked array and only the variable and
    /// the loop hold it, the value replaces the entry at the position, with no
    /// key and no lookup. Otherwise the subject's entry with the walked
    /// entry's key is written, separating a shared subject once. A subject
    /// with no such entry throws a `LogicError`, and the subject is not
    /// consumed: the variable still holds it.
    ///
    /// A write the request's memory ceiling refuses leaves the subject as it
    /// was and releases the value, as [`nvs_array_set`] does.
    ///
    /// A subject that is the walked array with fewer than two holders stops
    /// the program, in every build: [`CONSTANT_OWNER`] says why. **What it
    /// spends:** one compare per write.
    unsafe fn nvs_array_inout_write(_ctx, args: [4]), takes on OK {
        let value = args[3];
        let release_value = || {
            #[expect(
                unsafe_code,
                reason = "the write took over the value's one reference and stores nothing"
            )]
            unsafe {
                crate::release::release_value(value);
            }
        };
        let (Some(subject), Some(walked), Some(slot)) =
            (args[0].array_ptr(), args[1].array_ptr(), args[2].as_int())
        else {
            release_value();
            return Err(crate::helpers::wrong_tag(
                "nvs_array_inout_write",
                crate::value::Tag::Array,
                args[0],
            ));
        };
        let Ok(slot) = usize::try_from(slot) else {
            release_value();
            return Err(crate::helpers::wrong_tag(
                "nvs_array_inout_write",
                crate::value::Tag::Int,
                args[2],
            ));
        };
        #[expect(
            unsafe_code,
            reason = "the subject argument owns a reference to a live allocation, \
                      which this handle takes over and gives back as the result \
                      or with `into_raw` on the throwing path"
        )]
        let mut handle = unsafe { NvsArray::from_raw(subject) };
        // A subject that is the walked array is held by the variable and by
        // the loop. Fewer holders means the caller's reference is not one it
        // owns, and the write would land in an array another owner reads:
        // `CONSTANT_OWNER`'s guard. One compare, on the count the fast path
        // below reads anyway.
        if std::ptr::eq(subject, walked) && handle.holders() < 2 {
            release_value();
            let _ = handle.into_raw();
            return Err(crate::abi::Fault::fatal(
                "internal error: a `foreach (… as inout $v)` loop wrote through an \
                 array its variable no longer holds",
            ));
        }
        // The loop holds one reference to the walked array, so a subject that
        // is that array at a count of two is shared with nothing else, and
        // nothing has moved its positions.
        if std::ptr::eq(subject, walked) && handle.refcount() == 2 {
            let old = handle.header().table_mut().replace_at(slot, value);
            #[expect(
                unsafe_code,
                reason = "the table owned exactly one reference to the value this \
                          write displaced, and no longer holds it"
            )]
            unsafe {
                crate::release::release_value(old);
            }
            return Ok(Value::from_array_ptr(handle.into_raw()));
        }
        #[expect(
            unsafe_code,
            reason = "the walked argument is borrowed from the loop, which owns a \
                      reference to it for the call's whole duration"
        )]
        let walked = unsafe { ArrayRef::borrowed(walked) };
        // No program reaches this panic: the loop retains the walked array, so
        // nothing removes the entry its cursor is on.
        let key = walked
            .slot_key(slot)
            .expect("a foreach cursor only names live entries");
        let present = match &key {
            SlotKey::Index(index) => handle.get_index(*index).is_some(),
            SlotKey::Str(text) => handle.has_key(text.as_bytes()),
        };
        if !present {
            release_value();
            let _ = handle.into_raw();
            return Err(crate::abi::Fault::thrown_as(
                crate::ThrownClass::Logic,
                format!(
                    "array key `{}` was removed during the loop, so the `inout` value \
                     cannot be written to it",
                    match &key {
                        SlotKey::Index(index) => index.to_string(),
                        SlotKey::Str(text) => crate::helpers::quoted_bytes(text.as_bytes()),
                    }
                ),
            ));
        }
        if handle.refcount() > 1 && !handle.affords_write() {
            release_value();
            return Ok(Value::from_array_ptr(handle.into_raw()));
        }
        match key {
            SlotKey::Index(index) => handle.set_index(index, value),
            SlotKey::Str(text) => handle.set(text, value),
        }
        Ok(Value::from_array_ptr(handle.into_raw()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key is a case only when it is the enum's integer, as a list's position
    /// or as its exact decimal, and a key of any other form is not.
    #[test]
    fn a_key_is_a_case_only_as_its_exact_decimal() {
        let case = |key: SlotKey, tag| key.as_case(tag).map(|case| (case.tag_byte(), case.bits()));
        let int = Value::enum_int(0).tag_byte();
        let uint = Value::enum_uint(0).tag_byte();
        assert_eq!(case(SlotKey::Index(3), Tag::EnumInt), Some((int, 3)));
        assert_eq!(case(SlotKey::Index(3), Tag::EnumUint), Some((uint, 3)));
        let text = |key: &str| SlotKey::Str(NvsStr::new(key.as_bytes()));
        assert_eq!(
            case(text("-12"), Tag::EnumInt),
            Some((int, (-12i64).cast_unsigned()))
        );
        assert_eq!(case(text("0"), Tag::EnumUint), Some((uint, 0)));
        assert_eq!(
            case(text("18446744073709551615"), Tag::EnumUint),
            Some((uint, u64::MAX))
        );
        for key in ["08", "+8", "-0", "", "8 ", "low", "-1"] {
            assert_eq!(case(text(key), Tag::EnumUint), None, "{key:?}");
        }
        assert_eq!(case(text("1"), Tag::Int), None);
    }

    /// A map that has room asks nothing for its own growth, yet a prepend
    /// renumbers it into a list it allocates whole. The ask is that list.
    #[test]
    fn a_change_that_ends_as_a_list_asks_for_the_list() {
        let mut map = NvsArray::with_capacity(64);
        for n in 0..8i64 {
            map.set(NvsStr::new(format!("k{n}").as_bytes()), Value::int(n));
        }
        let table = map.header().table.borrow();
        assert_eq!(table.reserve_cost(1), 0, "the map's own store has room");
        assert!(
            table.list_cost(1) >= 9 * size_of::<Value>(),
            "the list the prepend allocates is asked for"
        );
    }
    use crate::counting_alloc::{allocated_bytes, live_bytes};

    fn key(text: &str) -> NvsStr {
        NvsStr::new(text.as_bytes())
    }

    fn keys_of(array: &NvsArray) -> Vec<String> {
        array
            .keys()
            .into_iter()
            .map(|k| String::from_utf8(k).expect("test keys are ASCII"))
            .collect()
    }

    /// One named mutation, and whether the packed handle is still packed once
    /// it has been applied.
    type Mutation = (&'static str, fn(&mut NvsArray), bool);

    /// A list of `count` values, built the way every list is: by appending.
    fn list_of(count: i64) -> NvsArray {
        let mut array = NvsArray::new();
        for value in 0..count {
            array.append(Value::int(value * 10));
        }
        array
    }

    /// Everything one `foreach` cursor can see, in a form two arrays' can be
    /// compared with — `Value` carries no `PartialEq`, so the ints stand in.
    fn readout(array: &NvsArray) -> Vec<(String, Option<i64>)> {
        let mut seen = Vec::new();
        let mut cursor = 0;
        while let Some(slot) = array.next_slot(cursor) {
            let key = array.key_at(slot).expect("the cursor names a live entry");
            seen.push((
                String::from_utf8(key.as_bytes().to_vec()).expect("test keys are ASCII"),
                array.value_at(slot).and_then(Value::as_int),
            ));
            cursor = slot + 1;
        }
        seen
    }

    /// The same walk through the `extern "C"` trio compiled code actually
    /// calls, rather than through the safe handle they share a table with.
    fn raw_readout(array: &NvsArray) -> Vec<(String, Option<i64>)> {
        let ptr: *const ArrayHeader = array.header();
        let mut seen = Vec::new();
        let mut cursor = 0;
        loop {
            #[expect(
                unsafe_code,
                reason = "the handle in `array` keeps the allocation live for \
                          this whole walk, and every slot came from \
                          `nvs_array_next_slot` itself"
            )]
            unsafe {
                let slot = nvs_array_next_slot(ptr, cursor);
                let Ok(slot) = usize::try_from(slot) else {
                    return seen;
                };
                let key = NvsStr::from_raw(nvs_array_key_at(ptr, slot));
                let mut value = Value::default();
                nvs_array_value_at(ptr, slot, &raw mut value);
                seen.push((
                    String::from_utf8(key.as_bytes().to_vec()).expect("test keys are ASCII"),
                    value.as_int(),
                ));
                cursor = slot + 1;
            }
        }
    }

    /// Asserts that two arrays holding the same content answer every primitive
    /// alike, whatever shape each is in.
    fn agree(packed: &NvsArray, hashed: &NvsArray, step: &str) {
        assert_eq!(packed.count(), hashed.count(), "count, after {step}");
        assert_eq!(keys_of(packed), keys_of(hashed), "keys, after {step}");
        assert_eq!(readout(packed), readout(hashed), "cursor, after {step}");
        assert_eq!(
            raw_readout(packed),
            raw_readout(hashed),
            "the raw cursor, after {step}"
        );
        for probe in [
            b"0".as_slice(),
            b"1",
            b"2",
            b"5",
            b"6",
            b"08",
            b"-1",
            b"name",
            b"",
        ] {
            let named = String::from_utf8_lossy(probe).into_owned();
            assert_eq!(
                packed.get(probe).and_then(Value::as_int),
                hashed.get(probe).and_then(Value::as_int),
                "`{named}`, after {step}"
            );
            assert_eq!(
                packed.has_key(probe),
                hashed.has_key(probe),
                "`{named}` presence, after {step}"
            );
        }
        // The integer-subscript pair answers whatever the key-taking pair
        // answers for the same key, in both shapes — the whole of its contract.
        for index in [-1_i64, 0, 1, 2, 5, 6, 8] {
            let rendered = index.to_string();
            assert_eq!(
                packed.get_index(index).and_then(Value::as_int),
                packed.get(rendered.as_bytes()).and_then(Value::as_int),
                "index {index} against key `{rendered}`, after {step}"
            );
            assert_eq!(
                packed.get_index(index).and_then(Value::as_int),
                hashed.get_index(index).and_then(Value::as_int),
                "index {index}, after {step}"
            );
        }
    }

    /// A renamed entry keeps its place in the order, the old key stops
    /// answering, and a copy that shared the storage still has the old key.
    #[test]
    fn a_renamed_entry_keeps_its_position() {
        let mut array = NvsArray::new();
        for (name, value) in [("a", 1), ("b", 2), ("c", 3)] {
            array.set(key(name), Value::int(value));
        }
        let before = array.clone();
        assert!(array.rename(b"b", key("z")));
        assert_eq!(
            readout(&array),
            vec![
                ("a".to_owned(), Some(1)),
                ("z".to_owned(), Some(2)),
                ("c".to_owned(), Some(3)),
            ]
        );
        assert!(array.get(b"b").is_none());
        assert_eq!(keys_of(&before), vec!["a", "b", "c"]);
        assert!(!array.rename(b"missing", key("y")), "an absent key");
        assert!(!array.rename(b"a", key("c")), "a key that is taken");
        assert_eq!(keys_of(&array), vec!["a", "z", "c"]);
    }

    /// An overwrite through a borrowed key replaces the value where it is and
    /// allocates nothing, an absent key gives the value back and changes
    /// nothing, and a copy that shared the storage keeps the old value.
    #[test]
    fn an_overwrite_by_a_borrowed_key_allocates_nothing() {
        let mut array = NvsArray::new();
        for (name, value) in [("a", 1), ("b", 2), ("c", 3)] {
            array.set(key(name), Value::int(value));
        }
        let before = allocated_bytes();
        assert!(array.overwrite(b"b", Value::int(20)).is_ok());
        assert_eq!(allocated_bytes() - before, 0, "an overwrite built a key");
        let shared = array.clone();
        assert!(array.overwrite(b"a", Value::int(10)).is_ok());
        assert_eq!(
            readout(&array),
            vec![
                ("a".to_owned(), Some(10)),
                ("b".to_owned(), Some(20)),
                ("c".to_owned(), Some(3)),
            ]
        );
        assert_eq!(shared.get(b"a").and_then(Value::as_int), Some(1));
        let refused = array.overwrite(b"missing", Value::int(4));
        assert_eq!(refused.err().and_then(Value::as_int), Some(4));
        assert_eq!(keys_of(&array), vec!["a", "b", "c"]);

        let mut list = list_of(3);
        assert!(list.overwrite(b"1", Value::int(7)).is_ok());
        assert!(list.is_packed(), "a packed overwrite stays packed");
        assert_eq!(list.get_index(1).and_then(Value::as_int), Some(7));
        assert!(
            list.overwrite(b"3", Value::int(8)).is_err(),
            "the next index is not live"
        );
    }

    /// How many payloads `f` hashed on this thread.
    fn digests_taken_by(f: impl FnOnce()) -> usize {
        let taken = || crate::string::DIGESTS_TAKEN.with(Cell::get);
        let before = taken();
        f();
        taken() - before
    }

    /// A string caches its digest on the first lookup, so a second lookup
    /// with it hashes nothing, and a key the array already stores is never
    /// hashed again: not by a lookup, and not by the index growing.
    #[test]
    fn a_second_lookup_with_the_same_string_hashes_nothing() {
        let mut array = NvsArray::new();
        let names: Vec<String> = (0..100).map(|n| format!("k{n}")).collect();
        let inserted = digests_taken_by(|| {
            for name in &names {
                array.set(key(name), Value::int(1));
            }
        });
        assert_eq!(
            inserted,
            names.len(),
            "the index re-hashed a key as it grew"
        );

        let probe = key("k7");
        let lookup = || array.header().table.borrow().get(KeyRef::of(&probe));
        assert_eq!(digests_taken_by(|| assert!(lookup().is_some())), 1);
        assert_eq!(digests_taken_by(|| assert!(lookup().is_some())), 0);

        let stored = array.key_at(3).expect("slot 3 is live");
        let other = NvsArray::new();
        let by_stored = digests_taken_by(|| {
            assert!(
                array
                    .header()
                    .table
                    .borrow()
                    .get(KeyRef::of(&stored))
                    .is_some()
            );
            assert!(
                other
                    .header()
                    .table
                    .borrow()
                    .get(KeyRef::of(&stored))
                    .is_none()
            );
        });
        assert_eq!(by_stored, 0, "a stored key was hashed again");

        let bare = digests_taken_by(|| {
            assert!(array.get(b"k7").is_some());
            assert!(array.get(b"k7").is_some());
        });
        assert_eq!(bare, 2, "bare bytes cache nothing");
    }

    /// A list renamed at one position converts to the hash form and keeps
    /// every other key, so a later append still goes after the largest one.
    #[test]
    fn renaming_inside_a_list_keeps_the_append_counter() {
        let mut array = list_of(3);
        assert!(array.rename(b"1", key("7")));
        array.append(Value::int(99));
        assert_eq!(keys_of(&array), vec!["0", "7", "2", "8"]);
    }

    #[test]
    fn a_fresh_array_is_empty_and_solely_owned() {
        let array = NvsArray::new();
        assert_eq!(array.count(), 0);
        assert!(array.is_empty());
        assert_eq!(array.refcount(), 1);
    }

    #[test]
    fn a_list_shaped_array_holds_no_index_map() {
        // The invariant, measured rather than asserted about: a list of `RUN`
        // values costs the header and one `Vec<Value>`. An index map would add
        // its own allocation and a key string would add `RUN` more, so the
        // ceiling below is the whole claim — see this module's packed
        // decision.
        const RUN: usize = 32;

        let before = live_bytes();
        let mut list = NvsArray::new();
        for value in 0..RUN {
            list.append(Value::int(i64::try_from(value).expect("a small count")));
        }
        let held = live_bytes() - before;

        assert!(list.is_packed(), "an appended-into array is a list");
        let ceiling = isize::try_from(
            std::mem::size_of::<ArrayHeader>() + RUN * std::mem::size_of::<Value>(),
        )
        .expect("a small size");
        assert!(
            held <= ceiling,
            "a packed array of {RUN} holds {held} bytes, over the {ceiling} \
             its header and values cost: something is storing keys"
        );

        // Every key is still `string`-shaped and still there to be asked for,
        // which is what makes this representation and not semantics.
        assert_eq!(list.count(), RUN);
        assert_eq!(
            keys_of(&list),
            (0..RUN).map(|n| n.to_string()).collect::<Vec<_>>()
        );
        assert_eq!(list.get(b"0").and_then(Value::as_int), Some(0));
        assert_eq!(list.get(b"31").and_then(Value::as_int), Some(31));
        assert!(list.has_key(b"31"));

        // And the keys that are not there are the same ones a hash would miss:
        // one past the end, a negative, and `"08"`, which `rule:types/arrays` keeps
        // distinct from `"8"`.
        assert!(list.get(b"32").is_none());
        assert!(list.get(b"-1").is_none());
        assert!(list.get(b"08").is_none());
        assert!(list.get(b"x").is_none());
        assert!(!list.has_key(b"32"));
    }

    #[test]
    fn an_empty_array_allocates_nothing() {
        // The module docs § *an empty array is a per-thread singleton*. Bytes
        // *ever* allocated is the only reading that shows it: a `live_bytes`
        // balance reads zero for a header allocated and freed inside the loop
        // just as happily as for one that was never built.
        const RUN: usize = 16;

        // Neither the thread's first `[]` nor the vector holding the handles
        // belongs inside the window: the singleton is one allocation per
        // thread and this is the thread that makes it.
        let primed = nvs_array_new();
        let mut held: Vec<*mut ArrayHeader> = Vec::with_capacity(RUN);

        let before = allocated_bytes();
        for _ in 0..RUN {
            held.push(nvs_array_new());
        }
        assert_eq!(
            allocated_bytes() - before,
            0,
            "{RUN} empty arrays allocated something, and a header is the only \
             thing `nvs_array_new` could have built"
        );

        // Held all at once, so this is sharing rather than one cached header
        // the next call happens to reuse.
        assert!(
            held.iter().all(|ptr| *ptr == primed),
            "every empty array a thread produces is the same header"
        );
        for ptr in &held {
            #[expect(unsafe_code, reason = "this test owns each reference it drops")]
            unsafe {
                assert_eq!(nvs_array_count(*ptr), 0, "the singleton stays empty");
                nvs_array_release(*ptr);
            }
        }
        #[expect(unsafe_code, reason = "this test owns the reference it drops")]
        unsafe {
            nvs_array_release(primed);
        }

        // The slot's own reference stays until the slot gives it up, so
        // releasing every handed-out one leaves the header alive.
        #[expect(unsafe_code, reason = "the slot keeps this allocation live")]
        let remaining = unsafe { NvsArray::refcount_of(primed) };
        assert_eq!(remaining, 1, "the thread-local slot still holds one");
    }

    /// The empty-array singleton is freed when its thread gives up its pooled
    /// blocks, and the next `[]` makes a new one. A thread that ended keeps no
    /// header behind.
    #[test]
    fn releasing_pooled_blocks_frees_the_empty_array() {
        prime_empty_array();
        let primed = live_bytes();
        release_empty_array();
        let header = primed - live_bytes();
        assert!(header > 0, "the singleton's header was freed");

        prime_empty_array();
        assert_eq!(live_bytes(), primed, "the next `[]` makes one header again");

        let ended = std::thread::spawn(|| {
            prime_empty_array();
            let primed = live_bytes();
            crate::budget::release_pooled_blocks();
            primed - live_bytes()
        })
        .join()
        .expect("the thread ran");
        assert_eq!(ended, header, "a thread's release frees its header");
    }

    #[test]
    fn writing_into_an_empty_array_allocates() {
        // The control for `an_empty_array_allocates_nothing`: a measurement
        // that only ever reads zero passes just as well when it is broken. It
        // is also what makes the singleton sound — a handle from
        // `nvs_array_new` shares the thread's header, so its count is never 1
        // and `make_unique` separates before the first write lands.
        #[expect(unsafe_code, reason = "this test owns the reference it reclaims")]
        let mut written = unsafe { NvsArray::from_raw(nvs_array_new()) };
        #[expect(unsafe_code, reason = "this test owns the reference it reclaims")]
        let untouched = unsafe { NvsArray::from_raw(nvs_array_new()) };

        let before = allocated_bytes();
        written.append(Value::int(7));
        assert!(
            allocated_bytes() > before,
            "the first write into an empty array is what buys it a header of \
             its own"
        );

        assert_eq!(written.count(), 1);
        assert_eq!(
            untouched.count(),
            0,
            "the shared empty array was separated from, never written through"
        );

        // And a later `[]` on the same thread is still the empty array, not
        // the one the write left behind.
        #[expect(unsafe_code, reason = "this test owns the reference it reclaims")]
        let later = unsafe { NvsArray::from_raw(nvs_array_new()) };
        assert_eq!(later.count(), 0);
    }

    #[test]
    fn an_integer_subscript_allocates_no_key() {
        // The ABI claim, measured rather than asserted about. A `live_bytes`
        // delta cannot see this one: `nvs_array_set` builds an `NvsStr` key,
        // hands it to the packed arm, which has no use for it, and drops it
        // again before the call returns — so the *live* delta of the key-taking
        // path is zero too. Bytes ever allocated is the only reading that tells
        // a transient allocation from none at all.
        const RUN: i64 = 16;

        let mut list = list_of(RUN);
        assert!(list.is_packed(), "an appended-into array is a list");

        let before = allocated_bytes();
        for index in 0..RUN {
            assert_eq!(
                list.get_index(index).and_then(Value::as_int),
                Some(index * 10)
            );
            list.set_index(index, Value::int(index * 10));
        }
        assert_eq!(
            allocated_bytes() - before,
            0,
            "{RUN} integer subscripts over a list allocated something: only a \
             key can be what it rendered"
        );

        // The same accesses spelled the way compiled code still spells them,
        // for contrast — one key allocation per call, which is the cost the
        // pair above exists to remove.
        let before = allocated_bytes();
        for index in 0..RUN {
            let rendered = index.to_string();
            assert_eq!(
                list.get(rendered.as_bytes()).and_then(Value::as_int),
                Some(index * 10)
            );
            list.set(key(&rendered), Value::int(index * 10));
        }
        assert!(
            allocated_bytes() > before,
            "the key-taking pair is supposed to build a key"
        );

        // Still a list, and still answering exactly what the hash form would.
        assert!(list.is_packed(), "an in-range write keeps the packed form");
        let mut hashed = list_of(RUN);
        hashed.degrade();
        agree(&list, &hashed, "a run of integer subscripts");

        // A write one past the end extends the packed form; a write beyond
        // that, or at a negative index, is a gap and degrades — the same
        // invariant `Table::set` holds, reached without a key string.
        let mut extended = list_of(3);
        extended.set_index(3, Value::int(30));
        assert!(extended.is_packed(), "the next position extends a list");
        assert_eq!(extended.count(), 4);

        let mut gapped = list_of(3);
        gapped.set_index(5, Value::int(50));
        assert!(!gapped.is_packed(), "a gap degrades");
        assert_eq!(keys_of(&gapped), ["0", "1", "2", "5"]);
        gapped.append(Value::int(60));
        assert_eq!(
            keys_of(&gapped),
            ["0", "1", "2", "5", "6"],
            "an integer-subscript write advances PHP's append counter"
        );

        let mut negative = list_of(2);
        negative.set_index(-1, Value::int(-10));
        assert!(!negative.is_packed(), "a negative key degrades");
        assert_eq!(negative.get(b"-1").and_then(Value::as_int), Some(-10));
        assert_eq!(negative.get_index(-1).and_then(Value::as_int), Some(-10));
    }

    #[test]
    fn an_integer_key_on_a_hashed_array_allocates_no_text() {
        // A hashed array keeps every key as a string, so `$a[$i]` on one has
        // to name `$i` in decimal. The decimal is written on the stack: a read
        // allocates nothing, and a new key allocates the string the array keeps.
        const RUN: i64 = 16;

        let mut array = NvsArray::new();
        array.set(key("name"), Value::int(-1));
        for index in 0..RUN {
            array.set_index(index, Value::int(index));
        }

        let before = allocated_bytes();
        for index in 0..RUN {
            assert_eq!(
                array.get_index(index).and_then(|value| value.as_int()),
                Some(index)
            );
        }
        assert!(array.get_index(-RUN).is_none());
        assert_eq!(
            allocated_bytes() - before,
            0,
            "{RUN} integer reads on a hashed array allocated something"
        );

        // The bytes of the one string a new key is stored as.
        let mut buf = [0; crate::helpers::DECIMAL_MAX];
        let before = allocated_bytes();
        drop(NvsStr::new(int_key_bytes(RUN, &mut buf)));
        let one_key = allocated_bytes() - before;
        assert!(one_key > 0);

        // Room for the entry is reserved first, so the write's own storage
        // does not grow and the key is all that is left to allocate.
        assert!(array.try_reserve(1));
        let before = allocated_bytes();
        array.set_index(RUN, Value::int(RUN));
        assert_eq!(
            allocated_bytes() - before,
            one_key,
            "a new integer key on a hashed array allocated more than its string"
        );
        assert_eq!(
            array
                .get(RUN.to_string().as_bytes())
                .and_then(|value| value.as_int()),
            Some(RUN)
        );
    }

    #[test]
    fn a_callback_that_does_not_want_a_key_synthesizes_none() {
        // `nvs_stdlib`'s `arr` module doc's guard, at the level where the
        // allocation either happens or does not: `Core\Arr::map` over a list
        // reads one key per entry and stores under it, and a one-parameter
        // callback never asks for the string. What that member walks is
        // exactly this pair, so measuring it here needs no compiled callable.
        const RUN: i64 = 16;

        let list = list_of(RUN);
        let walk = |out: &mut NvsArray| {
            let mut from = 0;
            while let Some(slot) = list.next_slot(from) {
                from = slot + 1;
                let value = list.value_at(slot).expect("a live entry");
                match list.slot_key(slot).expect("a live entry") {
                    SlotKey::Index(index) => out.set_index(index, value),
                    SlotKey::Str(key) => out.set(key, value),
                }
            }
        };

        // The first pass grows the result's own storage, which is the array
        // being built and not a key; the second writes at positions that
        // already exist, so a rendered decimal is the only thing left that
        // could allocate.
        let mut out = NvsArray::new();
        walk(&mut out);
        let before = allocated_bytes();
        walk(&mut out);
        assert_eq!(
            allocated_bytes() - before,
            0,
            "{RUN} key-preserving stores over a list allocated something: a \
             rendered decimal is the only thing they could have built"
        );
        assert_eq!(keys_of(&out), keys_of(&list));

        // And the string is there for the callback that does declare a second
        // parameter — the same walk, one `to_str` heavier.
        let before = allocated_bytes();
        assert_eq!(
            list.slot_key(0).expect("a live entry").to_str().as_bytes(),
            b"0"
        );
        assert!(
            allocated_bytes() > before,
            "asking for the key as a string is what renders it"
        );

        // A hashed array holds its keys already, so the same walk hands back a
        // reference to the one it holds rather than a second rendering.
        let mut hashed = list_of(RUN);
        hashed.degrade();
        let before = allocated_bytes();
        let key = hashed.slot_key(0).expect("a live entry");
        assert!(matches!(key, SlotKey::Str(_)));
        assert_eq!(key.to_str().as_bytes(), b"0");
        assert_eq!(
            allocated_bytes() - before,
            0,
            "a hashed key is retained, never rebuilt"
        );
    }

    #[test]
    fn a_non_sequential_key_degrades_the_packed_array() {
        // One block per way to break "the keys are exactly `0`…`n−1`, in
        // order". Each asserts both that the shape gave way and that the
        // answer is the one the hash form would have given all along.

        // A gap, and then an append that follows the counter over it.
        let mut gapped = list_of(3);
        gapped.set(key("5"), Value::int(50));
        assert!(!gapped.is_packed());
        assert_eq!(keys_of(&gapped), ["0", "1", "2", "5"]);
        gapped.append(Value::int(60));
        assert_eq!(keys_of(&gapped), ["0", "1", "2", "5", "6"]);
        assert_eq!(gapped.get(b"1").and_then(Value::as_int), Some(10));

        // A non-numeric key.
        let mut named = list_of(3);
        named.set(key("name"), Value::int(1));
        assert!(!named.is_packed());
        assert_eq!(keys_of(&named), ["0", "1", "2", "name"]);

        // A non-canonical decimal, which `rule:types/arrays` keeps distinct from
        // `"8"` — the degrade is what preserves that.
        let mut padded = list_of(3);
        padded.set(key("08"), Value::int(1));
        assert!(!padded.is_packed());
        assert_eq!(keys_of(&padded), ["0", "1", "2", "08"]);

        // A negative key, which the packed form has no position for.
        let mut negative = list_of(3);
        negative.set(key("-1"), Value::int(1));
        assert!(!negative.is_packed());
        assert_eq!(keys_of(&negative), ["0", "1", "2", "-1"]);

        // A removal from the middle leaves a hole, which is exactly what the
        // invariant forbids.
        let mut middle = list_of(3);
        middle.unset(b"1");
        assert!(!middle.is_packed());
        assert_eq!(keys_of(&middle), ["0", "2"]);

        // A removal from the end does not, and the counter survives it: `$a =
        // [1,2,3]; unset($a[2]); $a[] = 9;` writes key `3` in PHP 8.5, so the
        // append that follows is where this one gives way.
        let mut tail = list_of(3);
        tail.unset(b"2");
        assert!(tail.is_packed());
        assert_eq!(keys_of(&tail), ["0", "1"]);
        tail.append(Value::int(9));
        assert!(!tail.is_packed());
        assert_eq!(keys_of(&tail), ["0", "1", "3"]);

        // Unsetting a key that is not there touches nothing at all.
        let mut absent = list_of(3);
        absent.unset(b"9");
        absent.unset(b"name");
        assert!(absent.is_packed());
        assert_eq!(keys_of(&absent), ["0", "1", "2"]);

        // The two integer writes that hold the invariant: exactly the next
        // position, and any position already there.
        let mut extended = list_of(3);
        extended.set(key("3"), Value::int(30));
        extended.set(key("0"), Value::int(99));
        assert!(extended.is_packed());
        assert_eq!(keys_of(&extended), ["0", "1", "2", "3"]);
        assert_eq!(extended.get(b"0").and_then(Value::as_int), Some(99));
        extended.append(Value::int(40));
        assert!(extended.is_packed());
        assert_eq!(keys_of(&extended), ["0", "1", "2", "3", "4"]);
    }

    #[test]
    fn both_representations_answer_every_primitive_alike() {
        // The same content in both shapes, so any difference the assertions
        // find is a difference in the representation and nothing else.
        let packed = list_of(6);
        let mut hashed = list_of(6);
        hashed.degrade();
        assert!(packed.is_packed());
        assert!(!hashed.is_packed());
        agree(&packed, &hashed, "the build");

        // Then the same mutation applied to both, compared after each one.
        // The packed handle degrades of its own accord partway through, which
        // is the point: after that the two are the same shape and must still
        // agree with what the first half recorded.
        let mut packed = packed;
        for (step, mutate, still_packed) in mutations() {
            mutate(&mut packed);
            mutate(&mut hashed);
            assert_eq!(
                packed.is_packed(),
                still_packed,
                "the shape after {step} is not the one this test is comparing"
            );
            assert!(!hashed.is_packed(), "the hash form never packs itself");
            agree(&packed, &hashed, step);
        }

        // Freeing is the last primitive, and the counting allocator is the
        // only witness that says so.
        let before = live_bytes();
        {
            let mut packed = list_of(4);
            let mut hashed = list_of(4);
            hashed.degrade();
            packed.set(key("k"), Value::text("a stored string"));
            hashed.set(key("k"), Value::text("a stored string"));
            let alias = packed.clone();
            packed.append(Value::int(1));
            drop(alias);
        }
        assert_eq!(live_bytes(), before);
    }

    /// Every mutating primitive, in an order that holds the packed invariant
    /// through the writes a list allows and breaks it after — the third field
    /// is which, so the test pins where the shape gives way rather than only
    /// that the answers match.
    fn mutations() -> Vec<Mutation> {
        vec![
            ("an append", |array| array.append(Value::int(60)), true),
            (
                "an overwrite",
                |array| {
                    array.set(key("2"), Value::int(99));
                },
                true,
            ),
            (
                "a write at exactly the next position",
                |array| {
                    array.set(key("7"), Value::int(70));
                },
                true,
            ),
            ("a removal from the end", |array| array.unset(b"7"), true),
            (
                "a gap",
                |array| {
                    array.set(key("9"), Value::int(90));
                },
                false,
            ),
            (
                "a named key",
                |array| {
                    array.set(key("name"), Value::int(1));
                },
                false,
            ),
            (
                "a removal from the middle",
                |array| array.unset(b"1"),
                false,
            ),
            (
                "an append after all of it",
                |array| {
                    array.append(Value::int(100));
                },
                false,
            ),
            (
                "a removal of what is not there",
                |array| array.unset(b"zzz"),
                false,
            ),
        ]
    }

    #[test]
    fn iteration_order_is_insertion_order() {
        let mut array = NvsArray::new();
        array.set(key("alpha"), Value::int(1));
        array.set(key("beta"), Value::int(2));
        array.set(key("gamma"), Value::int(3));
        assert_eq!(keys_of(&array), ["alpha", "beta", "gamma"]);
    }

    #[test]
    fn overwriting_keeps_a_keys_position() {
        let mut array = NvsArray::new();
        array.set(key("alpha"), Value::int(1));
        array.set(key("beta"), Value::int(2));
        array.set(key("alpha"), Value::int(9));
        assert_eq!(keys_of(&array), ["alpha", "beta"]);
        assert_eq!(array.get(b"alpha").and_then(Value::as_int), Some(9));
        assert_eq!(array.count(), 2);
    }

    #[test]
    fn removing_and_reinserting_moves_a_key_to_the_end() {
        // `examples/arrays.nvs`'s frozen output depends on exactly this.
        let mut array = NvsArray::new();
        for (name, number) in [("alpha", 1), ("beta", 2), ("gamma", 3)] {
            array.set(key(name), Value::int(number));
        }
        array.unset(b"beta");
        assert_eq!(keys_of(&array), ["alpha", "gamma"]);
        array.set(key("beta"), Value::int(20));
        assert_eq!(keys_of(&array), ["alpha", "gamma", "beta"]);
    }

    #[test]
    fn appending_follows_the_highest_integer_key_used() {
        let mut array = NvsArray::new();
        array.append(Value::int(10));
        array.append(Value::int(11));
        assert_eq!(keys_of(&array), ["0", "1"]);
        array.set(key("7"), Value::int(12));
        array.append(Value::int(13));
        assert_eq!(keys_of(&array), ["0", "1", "7", "8"]);
        // The counter survives a removal, exactly as PHP's does.
        array.unset(b"8");
        array.append(Value::int(14));
        assert_eq!(keys_of(&array), ["0", "1", "7", "9"]);
    }

    /// A reserved array is the same array: packed while its keys are a list,
    /// hashed with its room once they are not, and the same keys either way.
    #[test]
    fn a_reserved_array_keeps_its_room_through_either_shape() {
        let mut list = NvsArray::with_capacity(4);
        list.append(Value::int(1));
        list.append(Value::int(2));
        assert!(list.is_packed());
        assert_eq!(keys_of(&list), ["0", "1"]);

        let mut named = NvsArray::with_capacity(4);
        named.set(key("name"), Value::int(1));
        assert!(!named.is_packed());
        {
            let table = named.header().table.borrow();
            let Shape::Hashed(hashed) = &table.shape else {
                unreachable!("a non-numeric key degrades the table")
            };
            assert!(hashed.entries.capacity() >= 4);
        }
        named.append(Value::int(2));
        assert_eq!(keys_of(&named), ["name", "0"]);
    }

    #[test]
    fn an_append_onto_the_saturated_counter_is_refused_and_changes_nothing() {
        // Every assertion below is `php -r` output from the 8.5.9 oracle, and
        // `tests/conformance/array/` pins the same bound from Novis source.
        let mut array = NvsArray::new();
        array.set(key("9223372036854775806"), Value::int(1));
        // The last accepted side: the counter still has one key left to give.
        assert!(array.try_append(Value::int(2)).is_ok());
        assert_eq!(
            keys_of(&array),
            ["9223372036854775806", "9223372036854775807"]
        );

        // The first refused side. The value comes back unappended, so the
        // caller still owes its reference and nothing was overwritten.
        assert_eq!(
            array.try_append(Value::int(3)).unwrap_err().as_int(),
            Some(3)
        );
        assert_eq!(array.count(), 2);
        assert_eq!(
            array.get(b"9223372036854775807").and_then(Value::as_int),
            Some(2)
        );

        // `unset` frees the key without moving the counter, so the very next
        // append lands on it a second time.
        array.unset(b"9223372036854775807");
        assert!(array.try_append(Value::int(4)).is_ok());
        assert_eq!(
            keys_of(&array),
            ["9223372036854775806", "9223372036854775807"]
        );
        assert_eq!(
            array.get(b"9223372036854775807").and_then(Value::as_int),
            Some(4)
        );
    }

    #[test]
    fn a_negative_integer_key_advances_the_counter() {
        // Every assertion below is `php -r` output from the 8.5.9 oracle.
        let mut array = NvsArray::new();
        array.set(key("-5"), Value::int(1));
        array.append(Value::int(2));
        assert_eq!(keys_of(&array), ["-5", "-4"]);

        // A negative key may only *raise* the counter once something has set
        // it, so it is ignored here.
        let mut after_positive = NvsArray::new();
        after_positive.set(key("3"), Value::int(1));
        after_positive.set(key("-5"), Value::int(1));
        after_positive.append(Value::int(2));
        assert_eq!(keys_of(&after_positive), ["3", "-5", "4"]);

        // An append is itself what sets the counter on an empty array.
        let mut appended_first = NvsArray::new();
        appended_first.append(Value::int(1));
        appended_first.set(key("-9"), Value::int(1));
        appended_first.append(Value::int(2));
        assert_eq!(keys_of(&appended_first), ["0", "-9", "1"]);
    }

    #[test]
    fn a_non_canonical_numeric_key_stays_a_string_key() {
        assert_eq!(integer_key(b"8"), Some(8));
        assert_eq!(integer_key(b"0"), Some(0));
        assert_eq!(integer_key(b"-1"), Some(-1));
        assert_eq!(integer_key(b"08"), None);
        assert_eq!(integer_key(b"-0"), None);
        assert_eq!(integer_key(b""), None);
        assert_eq!(integer_key(b"1x"), None);
        assert_eq!(integer_key(b" 1"), None);
        assert_eq!(integer_key(b"9223372036854775808"), None);

        let mut array = NvsArray::new();
        array.set(key("08"), Value::int(1));
        array.append(Value::int(2));
        assert_eq!(keys_of(&array), ["08", "0"]);
    }

    #[test]
    fn a_write_through_a_second_handle_separates() {
        let mut original = NvsArray::new();
        original.set(key("alpha"), Value::int(1));
        let mut copy = original.clone();
        assert_eq!(original.refcount(), 2);

        copy.set(key("alpha"), Value::int(99));

        assert_eq!(original.get(b"alpha").and_then(Value::as_int), Some(1));
        assert_eq!(copy.get(b"alpha").and_then(Value::as_int), Some(99));
        assert_eq!(original.refcount(), 1);
        assert_eq!(copy.refcount(), 1);
    }

    #[test]
    fn a_solely_owned_write_never_separates() {
        let mut array = NvsArray::new();
        let before = array.header() as *const ArrayHeader;
        for index in 0..64 {
            array.set(key(&index.to_string()), Value::int(index));
        }
        assert!(std::ptr::eq(before, array.header()));
        assert_eq!(array.count(), 64);
    }

    #[test]
    fn separation_shares_a_nested_arrays_storage_until_it_is_written() {
        let inner = NvsArray::new();
        let mut outer = NvsArray::new();
        outer.set(key("cells"), Value::array(inner.clone()));
        assert_eq!(inner.refcount(), 2);

        let mut copy = outer.clone();
        copy.set(key("other"), Value::int(1));
        // Both arrays now name the same inner one: separation is shallow, and
        // the inner array is copy-on-write in its own right.
        assert_eq!(inner.refcount(), 3);
    }

    #[test]
    fn separation_retains_every_stored_string() {
        let text = NvsStr::new(b"shared");
        let mut original = NvsArray::new();
        #[expect(
            clippy::disallowed_methods,
            reason = "the handle is built from an ASCII literal, and the test counts its references"
        )]
        original.set(key("k"), Value::str(text.clone()));
        assert_eq!(text.refcount(), 2);

        let mut copy = original.clone();
        copy.set(key("other"), Value::int(1));
        assert_eq!(text.refcount(), 3);

        drop(copy);
        assert_eq!(text.refcount(), 2);
        drop(original);
        assert_eq!(text.refcount(), 1);
    }

    /// `slot_end` counts holes until compaction sweeps them, and at least half
    /// of the slots below it are live either way — the bound `Core\Random::pick`
    /// draws inside.
    #[test]
    fn slot_end_counts_holes_and_stays_under_twice_the_live_entries() {
        let mut array = NvsArray::new();
        for index in 0..20 {
            array.append(Value::int(index));
        }
        assert_eq!(array.slot_end(), 20);
        for index in 0..9 {
            array.unset(index.to_string().as_bytes());
        }
        assert_eq!((array.count(), array.slot_end()), (11, 20));
        assert!(array.value_at(0).is_none());
        array.unset(b"9");
        assert_eq!((array.count(), array.slot_end()), (10, 10));
    }

    #[test]
    fn compaction_preserves_order_and_the_append_counter() {
        let mut array = NvsArray::new();
        for index in 0..32 {
            array.append(Value::int(index));
        }
        for index in 0..30 {
            array.unset(index.to_string().as_bytes());
        }
        assert_eq!(keys_of(&array), ["30", "31"]);
        array.append(Value::int(99));
        assert_eq!(keys_of(&array), ["30", "31", "32"]);
        assert_eq!(array.get(b"31").and_then(Value::as_int), Some(31));
    }

    /// A map of `count` entries keyed `"k0"`, `"k1"`, … with the values of
    /// [`list_of`].
    fn map_of(count: i64) -> NvsArray {
        let mut array = NvsArray::new();
        for value in 0..count {
            array.set(key(&format!("k{value}")), Value::int(value * 10));
        }
        array
    }

    /// The address of the value at `position` of a list, and the room its
    /// storage has: what shows whether an operation moved the entries.
    fn list_storage(array: &NvsArray, position: usize) -> (*const Value, usize) {
        let table = array.header().table.borrow();
        let Shape::Packed(values) = &table.shape else {
            panic!("the array is a list");
        };
        let at = values.get(position).expect("the position is live");
        (std::ptr::from_ref(at), values.capacity())
    }

    /// The slot a map's first live entry is at, as the map keeps it.
    fn first_of_map(array: &NvsArray) -> (usize, usize) {
        let table = array.header().table.borrow();
        let Shape::Hashed(hashed) = &table.shape else {
            panic!("the array is a map");
        };
        (hashed.first, hashed.entries.len())
    }

    fn pairs(entries: &[(&str, i64)]) -> Vec<(String, Option<i64>)> {
        entries
            .iter()
            .map(|(k, v)| ((*k).to_owned(), Some(*v)))
            .collect()
    }

    #[test]
    fn a_list_drops_its_first_entries_without_moving_the_rest() {
        let mut array = list_of(10);
        let (before, room) = list_storage(&array, 3);
        array.drop_first(3, true);
        assert!(array.is_packed());
        assert_eq!(list_storage(&array, 0), (before, room));
        assert_eq!(
            readout(&array),
            pairs(&[
                ("0", 30),
                ("1", 40),
                ("2", 50),
                ("3", 60),
                ("4", 70),
                ("5", 80),
                ("6", 90)
            ])
        );
        array.append(Value::int(1));
        assert!(array.is_packed());
        assert_eq!(keys_of(&array).last().map(String::as_str), Some("7"));

        // A drop that keeps the keys makes the list a map once. Every later
        // drop moves the map's first slot and nothing else.
        let mut kept = list_of(4);
        kept.drop_first(1, false);
        assert_eq!(keys_of(&kept), ["1", "2", "3"]);
        kept.drop_first(1, false);
        assert_eq!(first_of_map(&kept), (2, 4));
        assert_eq!(readout(&kept), pairs(&[("2", 20), ("3", 30)]));
    }

    #[test]
    fn a_list_prepends_into_its_front_room() {
        let mut array = list_of(8);
        array.drop_first(4, true);
        let (first, room) = list_storage(&array, 0);
        let front = (1..=4).map(Value::int).collect();
        assert!(array.prepend(front).is_ok());
        assert!(array.is_packed());
        assert_eq!(list_storage(&array, 4), (first, room));
        assert_eq!(
            readout(&array),
            pairs(&[
                ("0", 1),
                ("1", 2),
                ("2", 3),
                ("3", 4),
                ("4", 40),
                ("5", 50),
                ("6", 60),
                ("7", 70)
            ])
        );

        // With no room in front, the list grows by doubling and keeps its order.
        let mut full = list_of(4);
        let (_, room) = list_storage(&full, 0);
        assert!(full.prepend(vec![Value::int(-1), Value::int(-2)]).is_ok());
        assert!(list_storage(&full, 0).1 >= room * 2);
        assert_eq!(
            readout(&full),
            pairs(&[
                ("0", -1),
                ("1", -2),
                ("2", 0),
                ("3", 10),
                ("4", 20),
                ("5", 30)
            ])
        );
        full.append(Value::int(7));
        assert_eq!(keys_of(&full).last().map(String::as_str), Some("6"));

        // A map is renumbered into a list.
        let mut map = map_of(2);
        assert!(map.prepend(vec![Value::int(5)]).is_ok());
        assert!(map.is_packed());
        assert_eq!(readout(&map), pairs(&[("0", 5), ("1", 0), ("2", 10)]));
    }

    #[test]
    fn a_map_finds_its_first_entry_past_front_holes_in_one_step() {
        let mut array = map_of(100);
        for index in 0..40 {
            array.unset(format!("k{index}").as_bytes());
        }
        assert_eq!(first_of_map(&array), (40, 100));
        assert_eq!(array.next_slot(0), Some(40));
        assert_eq!(
            array.key_at(40).map(|k| k.as_bytes().to_vec()),
            Some(b"k40".to_vec())
        );

        // Removing an entry behind the first one leaves the first where it is,
        // and removing the first steps over the hole behind it.
        array.unset(b"k41");
        assert_eq!(first_of_map(&array).0, 40);
        array.unset(b"k40");
        assert_eq!(first_of_map(&array).0, 42);
        assert_eq!(array.next_slot(0), Some(42));

        // A window that keeps its keys moves the first slot the same way.
        array.drop_first(3, false);
        assert_eq!(first_of_map(&array).0, 45);
        assert_eq!(keys_of(&array).first().map(String::as_str), Some("k45"));
    }

    #[test]
    fn front_room_and_holes_are_freed_by_compaction() {
        let mut array = map_of(100);
        for index in 0..50 {
            array.unset(format!("k{index}").as_bytes());
        }
        assert_eq!(first_of_map(&array), (0, 50));
        assert_eq!(keys_of(&array).first().map(String::as_str), Some("k50"));

        let mut cut = map_of(100);
        cut.drop_first(60, false);
        let (first, slots) = first_of_map(&cut);
        assert!(
            slots <= 2 * cut.count(),
            "{slots} slots hold {} entries",
            cut.count()
        );
        assert_eq!(
            cut.key_at(first).map(|k| k.as_bytes().to_vec()),
            Some(b"k60".to_vec())
        );

        // A list cut a step at a time frees its room as it goes.
        let mut list = list_of(64);
        let (_, room) = list_storage(&list, 0);
        for _ in 0..60 {
            list.drop_first(1, true);
        }
        assert!(list_storage(&list, 0).1 < room / 4);
        assert_eq!(
            readout(&list),
            pairs(&[("0", 600), ("1", 610), ("2", 620), ("3", 630)])
        );
    }

    #[test]
    fn an_array_names_its_last_live_entry_without_walking_from_the_front() {
        assert_eq!(NvsArray::new().last_slot(), None);
        let list = list_of(5);
        assert_eq!(list.last_slot(), Some(4));

        let mut map = map_of(10);
        map.unset(b"k9");
        map.unset(b"k8");
        map.unset(b"k0");
        assert_eq!(map.last_slot(), Some(7));
        assert_eq!(
            map.key_at(7).map(|k| k.as_bytes().to_vec()),
            Some(b"k7".to_vec())
        );

        // `withoutLast` on a list keeps it a list, and the next append follows it.
        let mut stack = list_of(5);
        stack.drop_last(2);
        assert!(stack.is_packed());
        assert_eq!(stack.last_slot(), Some(2));
        stack.append(Value::int(1));
        assert_eq!(keys_of(&stack), ["0", "1", "2", "3"]);
        map.drop_last(1);
        assert_eq!(map.last_slot(), Some(6));
        assert_eq!(map.count(), 6);
    }

    /// `check` over `array`, which keeps its own reference.
    fn admits(check: &crate::object::SlotCheck, array: NvsArray) -> Result<(), String> {
        let ptr = array.into_raw();
        let answer = check.admits(Value::from_array_ptr(ptr));
        #[expect(
            unsafe_code,
            reason = "`ptr` is the reference `into_raw` gave up just above"
        )]
        drop(unsafe { NvsArray::from_raw(ptr) });
        answer
    }

    #[test]
    fn a_typed_check_reads_the_tags_an_array_was_written_with() {
        use crate::object::SlotCheck;
        let ints = SlotCheck::Array(Box::new(SlotCheck::Tag(Tag::Int)));

        let list = list_of(1000);
        assert_eq!(list.written_tags(), written_bit(Tag::Int as u8));
        assert_eq!(admits(&ints, list), Ok(()));

        // A string still in the array fails the check, by the walk.
        let mut mixed = list_of(3);
        mixed.append(Value::text("x"));
        assert!(admits(&ints, mixed).is_err());

        // A string written and then removed sets its bit for good, so the
        // check walks, and the walk finds every live value an `int`.
        let mut was_mixed = list_of(3);
        was_mixed.append(Value::text("x"));
        was_mixed.unset(b"3");
        assert_ne!(was_mixed.written_tags() & written_bit(Tag::Str as u8), 0);
        assert_eq!(admits(&ints, was_mixed), Ok(()));

        // A separated copy keeps the word, and a write through a row's slot
        // makes it unknown.
        let mut rows = NvsArray::new();
        rows.append(Value::array(list_of(2)));
        let mut separated = rows.clone();
        separated.set_index(5, Value::int(1));
        assert_eq!(
            separated.written_tags(),
            written_bit(Tag::Array as u8) | written_bit(Tag::Int as u8)
        );
        assert_eq!(rows.written_tags(), written_bit(Tag::Array as u8));
        drop(separated);
        assert_eq!(
            rows.write_through(&[PathKey::Index(0)], PathKey::Append, Value::int(7)),
            Ok(())
        );
        assert_ne!(rows.written_tags() & WRITTEN_UNKNOWN, 0);
    }

    #[test]
    fn a_list_finds_an_entry_by_its_position_in_one_step() {
        let list = list_of(5);
        assert_eq!(list.slot_of_position(3), Some(3));
        assert_eq!(list.slot_of_position(5), None);

        let mut map = map_of(10);
        map.unset(b"k0");
        map.unset(b"k1");
        assert_eq!(map.slot_of_position(0), Some(2));
        assert_eq!(map.slot_of_position(3), Some(5));
        assert_eq!(map.slot_of_position(8), None);

        // A hole after the first entry makes it walk, with the same answer.
        map.unset(b"k5");
        assert_eq!(map.slot_of_position(3), Some(6));
        assert_eq!(map.slot_of_position(6), Some(9));
        assert_eq!(map.slot_of_position(7), None);
    }

    /// A plan that fits one word is followed with swaps and a longer one is
    /// gathered. Both give the same order, and both refuse a plan that is not
    /// a permutation.
    #[test]
    fn a_reorder_gives_the_plans_order_on_both_sides_of_one_word() {
        for count in [1usize, 2, 7, 63, 64, 65, 130] {
            let rotated = (0..count).map(|at| (at + 1) % count).collect::<Vec<_>>();
            let reversed = (0..count).rev().collect::<Vec<_>>();
            // 11 shares no factor with a count here, so each step reaches a new position.
            let spread = (0..count).map(|at| at * 11 % count).collect::<Vec<_>>();
            for plan in [rotated, reversed, spread] {
                let value = |from: usize| i64::try_from(from).expect("a small count") * 10;
                let entries = i64::try_from(count).expect("a small count");
                let mut list = list_of(entries);
                assert!(list.permute(&plan, true));
                let mut keyed = list_of(entries);
                assert!(keyed.permute(&plan, false));
                for (at, from) in plan.iter().enumerate() {
                    let read = |array: &NvsArray, key: usize| {
                        array
                            .get(key.to_string().as_bytes())
                            .and_then(Value::as_int)
                    };
                    assert_eq!(read(&list, at), Some(value(*from)), "{count}: {plan:?}");
                    assert_eq!(read(&keyed, *from), Some(value(*from)), "{count}: {plan:?}");
                }
                let order = readout(&keyed).into_iter().map(|(key, _)| key);
                assert!(
                    order.eq(plan.iter().map(ToString::to_string)),
                    "{count}: {plan:?}"
                );

                let before = readout(&list);
                let mut past = plan.clone();
                past[0] = count;
                assert!(
                    !list.permute(&past, true),
                    "{count}: a position past the end"
                );
                past[0] = count + 64;
                assert!(
                    !list.permute(&past, true),
                    "{count}: a position one word on"
                );
                if count > 1 {
                    past[0] = plan[1];
                    assert!(!list.permute(&past, true), "{count}: a position twice");
                }
                assert_eq!(
                    readout(&list),
                    before,
                    "{count}: a refused plan moved entries"
                );
            }
        }
    }

    #[test]
    fn the_in_place_operations_give_what_a_rebuilt_array_would() {
        let mut list = list_of(4);
        assert!(list.permute(&[3, 1, 0, 2], true));
        assert!(list.is_packed());
        assert_eq!(
            readout(&list),
            pairs(&[("0", 30), ("1", 10), ("2", 0), ("3", 20)])
        );
        assert!(!list.permute(&[0, 0, 1, 2], true));
        assert!(!list.permute(&[0, 1, 2], true));

        let mut keyed = list_of(4);
        assert!(keyed.permute(&[3, 1, 0, 2], false));
        assert_eq!(
            readout(&keyed),
            pairs(&[("3", 30), ("1", 10), ("0", 0), ("2", 20)])
        );
        assert_eq!(keyed.get(b"0").and_then(Value::as_int), Some(0));

        let mut map = map_of(5);
        map.unset(b"k1");
        assert!(map.keep_by_mask(&[true, false, true, true], false));
        assert_eq!(readout(&map), pairs(&[("k0", 0), ("k3", 30), ("k4", 40)]));
        assert!(map.get(b"k2").is_none());
        assert!(map.keep_by_mask(&[false, true, true], true));
        assert!(map.is_packed());
        assert_eq!(readout(&map), pairs(&[("0", 30), ("1", 40)]));

        let mut trimmed = list_of(4);
        assert!(trimmed.keep_by_mask(&[true, true, false, false], false));
        assert!(trimmed.is_packed());
        assert!(trimmed.keep_by_mask(&[false, true], false));
        assert_eq!(readout(&trimmed), pairs(&[("1", 10)]));

        let mut values = map_of(3);
        let new = vec![Value::int(7), Value::int(8), Value::int(9)];
        assert!(values.rewrite_values(new).is_ok());
        assert_eq!(readout(&values), pairs(&[("k0", 7), ("k1", 8), ("k2", 9)]));
        assert!(values.rewrite_values(vec![Value::int(1)]).is_err());

        let mut rekeyed = list_of(3);
        assert!(rekeyed.rekey(vec![key("a"), key("5"), key("a")]).is_ok());
        assert_eq!(readout(&rekeyed), pairs(&[("a", 20), ("5", 10)]));
        assert_eq!(rekeyed.get(b"a").and_then(Value::as_int), Some(20));
        rekeyed.append(Value::int(1));
        assert_eq!(keys_of(&rekeyed), ["a", "5", "6"]);

        let mut window = map_of(6);
        window.keep_window(1, 4, false);
        assert_eq!(keys_of(&window), ["k1", "k2", "k3"]);
        window.keep_window(1, 2, true);
        assert!(window.is_packed());
        assert_eq!(readout(&window), pairs(&[("0", 20)]));
    }

    #[test]
    fn a_cursor_walks_every_live_entry_in_order() {
        let mut array = NvsArray::new();
        for name in ["a", "b", "c", "d"] {
            array.set(key(name), Value::int(1));
        }
        array.unset(b"b");

        let mut seen = Vec::new();
        let mut cursor = 0;
        while let Some(slot) = array.next_slot(cursor) {
            let found = array.key_at(slot).expect("the cursor names a live entry");
            seen.push(String::from_utf8(found.as_bytes().to_vec()).expect("ASCII"));
            cursor = slot + 1;
        }
        assert_eq!(seen, ["a", "c", "d"]);
    }

    #[test]
    fn an_acyclic_array_graph_releases_every_allocation() {
        // The allocator is measured rather than the refcount: a refcount
        // reaching zero says the bookkeeping agreed with itself, not that the
        // memory came back. `crate::object` guards objects the same way.
        let before = live_bytes();
        {
            let mut outer = NvsArray::new();
            for index in 0..16 {
                let mut inner = NvsArray::new();
                inner.set(key("name"), Value::text("a stored string"));
                inner.append(Value::text("another"));
                outer.set(key(&index.to_string()), Value::array(inner));
            }
            let alias = outer.clone();
            outer.set(key("written-after-aliasing"), Value::int(1));
            drop(alias);
        }
        assert_eq!(live_bytes(), before);
    }

    /// A list that becomes a map renders one key per entry, and the memory
    /// limit may refuse them. A refused key is the empty string, so each entry
    /// replaces the one before it. Each replaced value must be released, or the
    /// request's memory stays with the process after the request.
    #[test]
    fn a_list_the_memory_limit_stops_from_becoming_a_map_frees_its_values() {
        // The rooms are fewer under Miri, and the first one, with no room at all, still refuses.
        const STEP: usize = if cfg!(miri) { 16 << 10 } else { 1 << 10 };
        let mut before = 0;
        let mut refused = 0;
        // The first pass makes what a thread keeps for its later contexts.
        for (pass, entries, room) in
            [(0, 40), (1, 40), (1, 256)]
                .into_iter()
                .flat_map(|(pass, entries)| {
                    (0..32 << 10)
                        .step_by(STEP)
                        .map(move |room| (pass, entries, room))
                })
        {
            if pass == 0 {
                before = live_bytes();
            }
            for reorder in [false, true] {
                let mut ctx = crate::Ctx::buffered();
                let current = crate::ctx::CurrentCtx::install(&mut ctx);
                let mut list = NvsArray::new();
                for at in 0..entries {
                    list.append(Value::text(&format!("a stored string {at}")));
                }
                ctx.set_memory_limit(ctx.memory_used().saturating_add(room));
                if reorder {
                    let plan: Vec<usize> = (0..entries).rev().collect();
                    assert!(list.permute(&plan, false), "the plan is a permutation");
                } else {
                    list.set(key("name"), Value::int(1));
                }
                refused += usize::from(list.count() < entries);
                drop(list);
                drop(current);
            }
            if pass == 0 {
                before = live_bytes();
            }
        }
        assert!(refused > 0, "some limits refused the keys");
        assert_eq!(live_bytes(), before, "every value was freed");
    }

    #[test]
    fn a_refused_append_neither_separates_nor_re_points() {
        // The order of `try_append`'s two steps is what compiled code rests
        // on, and it is reachable from source: `$b = $a; $a[] = 1;` over an
        // array already holding `i64::MAX`. `nvs_codegen`'s `emit_array_append`
        // loads the yielded pointer **only** on the continuation edge, so a
        // refusal that had already separated would leave the frame releasing a
        // reference the call consumed and the clone with nobody to release it.
        // Measured rather than asserted about: a refcount agreeing with itself
        // is not the memory coming back.
        let mut ctx = crate::Ctx::buffered();
        let before = live_bytes();
        {
            let mut full = NvsArray::new();
            full.set_index(i64::MAX, Value::int(1));
            let alias = full.clone();
            let given = full.into_raw();

            let value = Value::int(2);
            let mut out: *mut ArrayHeader = std::ptr::null_mut();
            #[expect(unsafe_code, reason = "this test owns every reference it hands over")]
            let status =
                unsafe { nvs_array_append(&raw mut ctx, given, &raw const value, &raw mut out) };

            assert_eq!(status, crate::THROWN, "the next integer key is occupied");
            assert_eq!(
                out, given,
                "the occupancy test runs before the separation, so a refusal \
                 leaves the caller's own pointer to hand back"
            );
            #[expect(unsafe_code, reason = "this test owns the reference it releases")]
            unsafe {
                nvs_array_release(out);
            }
            drop(alias);
        }
        drop(ctx.take_pending());
        assert_eq!(live_bytes(), before);
    }

    #[test]
    fn a_refused_spread_frees_its_copy_and_leaves_the_caller_its_reference() {
        // The first write copies the shared target, and a later append is
        // refused. No program reaches this state (a literal under construction
        // is solely owned unless it is still the empty singleton, which has no
        // next index to occupy), so the state is built here directly.
        let mut ctx = crate::Ctx::buffered();
        let before = live_bytes();
        {
            // Shared, so the first write separates; already at `i64::MAX`, so a
            // renumbered entry is refused.
            let mut dest = NvsArray::new();
            dest.set_index(i64::MAX, Value::int(1));
            let alias = dest.clone();
            let given = dest.into_raw();

            // A string key first — copied under its own name, and the write
            // that separates — then an integer key, which is renumbered and
            // refused.
            let mut subject = NvsArray::new();
            subject.set(key("name"), Value::int(2));
            subject.set_index(0, Value::int(3));
            let borrowed = subject.into_raw();

            let mut out: *mut ArrayHeader = std::ptr::null_mut();
            #[expect(unsafe_code, reason = "this test owns every reference it hands over")]
            let status = unsafe { nvs_array_spread(&raw mut ctx, given, borrowed, &raw mut out) };

            assert_eq!(status, crate::THROWN, "the next integer key is occupied");
            assert_eq!(out, given, "the caller has the array it gave");
            assert_eq!(alias.count(), 1, "which is unchanged");
            #[expect(unsafe_code, reason = "this test owns every reference it releases")]
            unsafe {
                assert_eq!(
                    NvsArray::refcount_of(given),
                    2,
                    "the caller's and the alias's"
                );
                nvs_array_release(given);
                nvs_array_release(borrowed);
            }
            drop(alias);
        }
        drop(ctx.take_pending());
        assert_eq!(live_bytes(), before);
    }

    /// The memory limit may stop a spread after its first write copied the
    /// shared target. The caller releases its own array on that path, so the
    /// reference it gave must still be there at every limit.
    #[test]
    fn a_spread_the_memory_limit_stops_leaves_the_caller_its_reference() {
        // Fewer limits under Miri, which takes minutes for all of them.
        const STEP: usize = if cfg!(miri) { 256 } else { 16 };
        let mut refused = 0;
        for room in (0..8192).step_by(STEP) {
            let mut ctx = crate::Ctx::buffered();
            let current = crate::ctx::CurrentCtx::install(&mut ctx);
            let alias = NvsArray::new();
            let given = alias.clone().into_raw();
            let mut subject = NvsArray::new();
            for at in 0..20 {
                subject.set(key(&format!("name{at}")), Value::int(at));
            }
            let borrowed = subject.into_raw();
            ctx.set_memory_limit(ctx.memory_used().saturating_add(room));

            let mut out: *mut ArrayHeader = std::ptr::null_mut();
            #[expect(unsafe_code, reason = "this test owns every reference it hands over")]
            let status = unsafe { nvs_array_spread(&raw mut ctx, given, borrowed, &raw mut out) };

            #[expect(unsafe_code, reason = "this test owns every reference it releases")]
            unsafe {
                if status == crate::OK {
                    assert_eq!(alias.refcount(), 1, "the spread took the reference");
                    nvs_array_release(out);
                } else {
                    refused += 1;
                    assert_eq!(out, given, "the caller has the array it gave");
                    assert_eq!(alias.refcount(), 2, "and still owns a reference to it");
                    nvs_array_release(given);
                }
                nvs_array_release(borrowed);
            }
            drop(alias);
            drop(current);
        }
        assert!(refused > 1, "some limits stopped the spread");
    }

    /// Freeing a map or a list makes no second store for its values, so an
    /// array freed at the memory limit does not pass it.
    #[test]
    fn freeing_an_array_allocates_nothing() {
        let mut map = NvsArray::new();
        let mut list = NvsArray::new();
        for at in 0..100 {
            map.set(key(&format!("name{at}")), Value::text("a stored string"));
            list.append(Value::text("a stored string"));
        }
        let before = allocated_bytes();
        drop(map);
        drop(list);
        assert_eq!(allocated_bytes(), before);
    }

    /// The containers an array was the last owner of wait in the array's own
    /// store, so freeing many of them makes no list beside it.
    #[test]
    fn freeing_an_array_of_arrays_allocates_nothing() {
        let live = live_bytes();
        let shared = list_of(3);
        let mut list = NvsArray::new();
        let mut map = NvsArray::new();
        for at in 0..100 {
            list.append(Value::array(list_of(2)));
            list.append(Value::array(shared.clone()));
            list.append(Value::int(at));
            let mut inner = NvsArray::new();
            inner.append(Value::array(list_of(2)));
            inner.append(Value::text("a stored string"));
            map.set(key(&format!("name{at}")), Value::array(inner));
            map.set(key(&format!("text{at}")), Value::text("a stored string"));
        }
        let before = allocated_bytes();
        drop(map);
        drop(list);
        assert_eq!(allocated_bytes(), before);
        assert_eq!(shared.refcount(), 1);
        drop(shared);
        assert_eq!(live_bytes(), live);
    }

    /// After a refusal an array takes a write into room it has and never grows,
    /// however small the growth is. A report and a store of the process still
    /// grow theirs, because neither is the request's to be refused.
    #[test]
    fn an_array_of_a_refused_request_grows_only_for_a_report_or_a_store() {
        let mut ctx = crate::Ctx::buffered();
        ctx.set_memory_limit(1 << 20);
        let mut roomy = NvsArray::with_capacity(4);
        let mut refused = NvsArray::with_capacity(1 << 20);
        assert!(crate::budget::refused(), "the room is past the limit");

        roomy.append(Value::int(1));
        refused.append(Value::int(1));
        assert_eq!((roomy.count(), refused.count()), (1, 0));

        {
            let _report = crate::budget::Reporting::begin();
            refused.append(Value::int(1));
        }
        assert_eq!(refused.count(), 1, "a report grows its array");

        let mut stored = NvsArray::new();
        {
            let _process = crate::budget::Detached::begin();
            stored.append(Value::int(1));
            assert_eq!(stored.count(), 1, "a store grows its array");
            drop(stored);
        }
    }

    /// `$a = [...$a, 9]`: an owned spread of a list with no other holder is
    /// the literal itself, so the append that follows writes into it. A list
    /// another holder shares is spread into the literal, and the holder keeps
    /// its own array unchanged.
    #[test]
    fn a_literal_that_spreads_its_target_appends_in_place_on_a_list() {
        let mut ctx = crate::Ctx::buffered();
        let before = live_bytes();
        {
            let mut list = NvsArray::new();
            list.append(Value::int(1));
            list.append(Value::int(2));
            let subject = list.into_raw();
            let mut out: *mut ArrayHeader = std::ptr::null_mut();
            #[expect(unsafe_code, reason = "this test owns every reference it hands over")]
            let status = unsafe {
                nvs_array_spread_owned(
                    &raw mut ctx,
                    NvsArray::new().into_raw(),
                    subject,
                    &raw mut out,
                )
            };
            assert_eq!(status, crate::OK);
            assert_eq!(out, subject, "a sole list is the literal itself");
            #[expect(unsafe_code, reason = "this test owns the one reference to `out`")]
            let mut literal = unsafe { NvsArray::from_raw(out) };
            literal.append(Value::int(9));
            assert_eq!(
                literal.keys(),
                [b"0".to_vec(), b"1".to_vec(), b"2".to_vec()]
            );
            assert_eq!(literal.next_append_index(), 3);

            let shared = literal.clone();
            let subject = literal.into_raw();
            #[expect(unsafe_code, reason = "this test owns every reference it hands over")]
            let status = unsafe {
                nvs_array_spread_owned(
                    &raw mut ctx,
                    NvsArray::new().into_raw(),
                    subject,
                    &raw mut out,
                )
            };
            assert_eq!(status, crate::OK);
            assert_ne!(out, subject, "a shared list is copied into the literal");
            assert_eq!(
                shared.refcount(),
                1,
                "the spread released the reference it took"
            );
            #[expect(unsafe_code, reason = "this test owns the one reference to `out`")]
            let copy = unsafe { NvsArray::from_raw(out) };
            assert_eq!(copy.count(), 3);
            drop((copy, shared));
        }
        assert_eq!(live_bytes(), before);
    }

    /// An owned spread renumbers a number key and keeps every other key, as a
    /// borrowed one does, so a map is never the literal itself. A list whose
    /// next append is past its length is not a list for this purpose either.
    #[test]
    fn a_literal_that_spreads_a_map_with_number_keys_still_renumbers() {
        let mut ctx = crate::Ctx::buffered();
        let before = live_bytes();
        {
            let mut map = NvsArray::new();
            map.set(key("5"), Value::int(1));
            map.set(key("name"), Value::int(2));
            map.set(key("7"), Value::int(3));
            let subject = map.into_raw();
            let mut out: *mut ArrayHeader = std::ptr::null_mut();
            #[expect(unsafe_code, reason = "this test owns every reference it hands over")]
            let status = unsafe {
                nvs_array_spread_owned(
                    &raw mut ctx,
                    NvsArray::new().into_raw(),
                    subject,
                    &raw mut out,
                )
            };
            assert_eq!(status, crate::OK);
            assert_ne!(out, subject);
            #[expect(unsafe_code, reason = "this test owns the one reference to `out`")]
            let literal = unsafe { NvsArray::from_raw(out) };
            assert_eq!(
                literal.keys(),
                [b"0".to_vec(), b"name".to_vec(), b"1".to_vec()]
            );
            drop(literal);

            let mut cut = NvsArray::new();
            cut.append(Value::int(1));
            cut.append(Value::int(2));
            cut.unset(b"1");
            let subject = cut.into_raw();
            #[expect(unsafe_code, reason = "this test owns every reference it hands over")]
            let status = unsafe {
                nvs_array_spread_owned(
                    &raw mut ctx,
                    NvsArray::new().into_raw(),
                    subject,
                    &raw mut out,
                )
            };
            assert_eq!(status, crate::OK);
            assert_ne!(out, subject, "the next append is past the length");
            #[expect(unsafe_code, reason = "this test owns the one reference to `out`")]
            let literal = unsafe { NvsArray::from_raw(out) };
            assert_eq!(literal.next_append_index(), 1);
            drop(literal);
        }
        assert_eq!(live_bytes(), before);
    }

    #[test]
    fn a_deeply_nested_array_releases_without_recursing() {
        // Natively, the depth that would overflow a recursive release. See this
        // module's "freeing is iterative" decision. Miri has no real stack to
        // overflow and checks the release loop's memory accesses instead. Two
        // levels above the empty innermost array reach every step of that loop:
        // the outermost is taken apart from a local, its child's push allocates
        // the worklist, and the innermost is pushed into the room a pop left.
        let depth = if cfg!(miri) { 2 } else { 200_000 };
        let before = live_bytes();
        {
            let mut nest = NvsArray::new();
            for _ in 0..depth {
                let mut outer = NvsArray::new();
                outer.set(key("inner"), Value::array(nest));
                nest = outer;
            }
        }
        assert_eq!(live_bytes(), before);
    }

    /// The allocation the row at `index` of `root` is stored in.
    fn row_ptr(root: &NvsArray, index: i64) -> *mut ArrayHeader {
        root.get_index(index)
            .and_then(Value::array_ptr)
            .expect("the row is an array")
    }

    fn int_at(root: &NvsArray, row: i64, index: i64) -> Option<i64> {
        let row = root.get_index(row)?;
        row.as_array()?.get_index(index)?.as_int()
    }

    /// `[[0, 10]]`, a root of one row.
    fn grid() -> NvsArray {
        let mut root = NvsArray::new();
        root.append(Value::array(list_of(2)));
        root
    }

    #[test]
    fn an_unset_through_copies_only_a_level_that_is_shared() {
        let before = live_bytes();
        for (share_root, share_row) in [(false, false), (true, false), (false, true), (true, true)]
        {
            let mut root = grid();
            let other_root = share_root.then(|| root.clone());
            let other_row = share_row.then(|| {
                root.get_index(0)
                    .and_then(|row| row.as_array().map(|row| (*row).clone()))
                    .expect("the row is an array")
            });
            let root_before = root.ptr.as_ptr();
            let row_before = row_ptr(&root, 0);

            // A key that names no entry removes nothing, and copies nothing.
            let absent = root.unset_through(&[PathKey::Index(0)], PathKey::Index(9));
            assert_eq!(absent, Ok(()));
            // An inner key that names no entry is the caller's to throw for.
            let missing = root.unset_through(&[PathKey::Index(4)], PathKey::Index(0));
            assert_eq!(missing, Err(UnsetThroughFault::Absent(0)));
            let deep = [PathKey::Index(0), PathKey::Index(9)];
            let missing = root.unset_through(&deep, PathKey::Index(0));
            assert_eq!(missing, Err(UnsetThroughFault::Absent(1)));
            assert_eq!(root.ptr.as_ptr(), root_before);
            assert_eq!(row_ptr(&root, 0), row_before);

            let written = root.header().table.borrow().written;
            root.unset_through(&[PathKey::Index(0)], PathKey::Index(1))
                .expect("the removal is allowed");
            assert_eq!(int_at(&root, 0, 1), None);
            assert_eq!(root.header().table.borrow().written, written);
            assert_eq!(
                root.ptr.as_ptr() == root_before,
                !share_root,
                "{share_root} {share_row}"
            );
            assert_eq!(
                row_ptr(&root, 0) == row_before,
                !(share_root || share_row),
                "{share_root} {share_row}"
            );
            if let Some(other) = &other_root {
                assert_eq!(int_at(other, 0, 1), Some(10));
            }
            if let Some(row) = &other_row {
                assert_eq!(row.get_index(1).and_then(Value::as_int), Some(10));
            }
        }
        assert_eq!(live_bytes(), before, "every row was freed");
    }

    /// A lent write into an array another holder shares stops before it
    /// writes, and the other holder still reads the old value.
    #[test]
    fn a_lent_write_into_a_shared_array_stops_before_it_writes() {
        let mut array = NvsArray::with_capacity(1);
        array.set(key("k"), Value::int(1));
        let other = array.clone();
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            array.set_lent(Lent::Key(key("k")), Value::int(2));
        }));
        assert!(stopped.is_err(), "a shared array is not written");
        assert_eq!(other.get(b"k").and_then(Value::as_int), Some(1));
        assert_eq!(array.get(b"k").and_then(Value::as_int), Some(1));
    }

    #[test]
    fn a_write_through_copies_only_a_level_that_is_shared() {
        let before = live_bytes();
        // Every mix of a shared and an unshared root and row. A level another
        // holder has is copied, and that holder still reads what it had.
        for (share_root, share_row) in [(false, false), (true, false), (false, true), (true, true)]
        {
            let mut root = grid();
            let other_root = share_root.then(|| root.clone());
            // The clone retains the row the root holds.
            let other_row = share_row.then(|| {
                root.get_index(0)
                    .and_then(|row| row.as_array().map(|row| (*row).clone()))
                    .expect("the row is an array")
            });
            let root_before = root.ptr.as_ptr();
            let row_before = row_ptr(&root, 0);
            root.write_through(&[PathKey::Index(0)], PathKey::Index(1), Value::int(99))
                .expect("the write is allowed");
            assert_eq!(int_at(&root, 0, 1), Some(99));
            assert_eq!(
                root.ptr.as_ptr() == root_before,
                !share_root,
                "{share_root} {share_row}"
            );
            // The root's copy shares the row, so a copied root copies it too.
            let row_copied = share_root || share_row;
            assert_eq!(
                row_ptr(&root, 0) == row_before,
                !row_copied,
                "{share_root} {share_row}"
            );
            if let Some(other) = &other_root {
                assert_eq!(int_at(other, 0, 1), Some(10));
            }
            if let Some(row) = &other_row {
                assert_eq!(row.get_index(1).and_then(Value::as_int), Some(10));
            }
        }

        // An absent row is built and inserted, under a string key and an int.
        // An inner append starts a new row.
        {
            let mut root = grid();
            let name = key("k");
            root.write_through(&[PathKey::Str(&name)], PathKey::Index(0), Value::int(7))
                .expect("the write is allowed");
            let row = root.get(b"k").expect("the row was inserted");
            let row = row.as_array().expect("the row is an array");
            assert_eq!(row.get_index(0).and_then(Value::as_int), Some(7));
            root.write_through(&[PathKey::Index(5)], PathKey::Append, Value::int(8))
                .expect("the write is allowed");
            assert_eq!(int_at(&root, 5, 0), Some(8));
            root.write_through(&[PathKey::Append], PathKey::Str(&name), Value::int(3))
                .expect("the write is allowed");
            assert_eq!(root.count(), 4);
            let row = root.get(b"6").expect("the append used the next index");
            let row = row.as_array().expect("the row is an array");
            assert_eq!(row.get(b"k").and_then(Value::as_int), Some(3));
        }

        // A refused append changes nothing at any level, and copies nothing.
        {
            let mut full = NvsArray::new();
            full.set_index(i64::MAX, Value::int(1));
            let mut root = NvsArray::new();
            root.append(Value::array(full));
            let other = root.clone();
            let root_before = root.ptr.as_ptr();
            let row_before = row_ptr(&root, 0);
            #[expect(
                clippy::disallowed_methods,
                reason = "the value is an ASCII literal, and the test checks it is freed"
            )]
            let refused =
                root.write_through(&[PathKey::Index(0)], PathKey::Append, Value::str(key("x")));
            assert_eq!(refused, Err(WriteThroughFault::Occupied));
            assert_eq!(root.ptr.as_ptr(), root_before);
            assert_eq!(row_ptr(&root, 0), row_before);
            assert_eq!(other.refcount(), 2);
        }

        // An inner append whose next key is live is refused too.
        {
            let mut root = NvsArray::new();
            root.set_index(i64::MAX, Value::int(1));
            let refused = root.write_through(&[PathKey::Append], PathKey::Index(0), Value::int(2));
            assert_eq!(refused, Err(WriteThroughFault::Occupied));
            assert_eq!(root.count(), 1);
        }

        // A level that is not an array is refused before anything is written.
        {
            let mut root = NvsArray::new();
            root.append(Value::int(1));
            let refused =
                root.write_through(&[PathKey::Index(0)], PathKey::Index(0), Value::int(2));
            assert_eq!(refused, Err(WriteThroughFault::NotAnArray));
            assert_eq!(root.get_index(0).and_then(Value::as_int), Some(1));
        }

        assert_eq!(
            live_bytes(),
            before,
            "every row and the refused value were freed"
        );
    }
}
