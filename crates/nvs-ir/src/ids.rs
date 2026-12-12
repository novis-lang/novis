//! Stable per-statement and per-conditional-edge identifiers.
//!
//! `rule:testing/debug-probes`
//! needs every lowered statement and every conditional CFG edge to carry an id
//! a coverage/branch probe can address, so the ids are reserved here rather
//! than by the code that consumes them: codegen builds probe sites on top of
//! ids the IR already carries, so adding a probe never re-numbers (or
//! re-validates) a lowered program.
//!
//! # Stability
//!
//! An id is stable across recompiles of the *same* source: [`lower`](crate::lower)
//! assigns [`StmtId`]s and [`EdgeId`]s in one deterministic pre-order walk of
//! the checked AST, so lowering an unchanged file always reproduces the same
//! numbering. That is the property a probe site needs — `rule:testing/debug-probes` attaches
//! "line N was hit" state to an id captured once when tracing starts, and
//! that id must still mean the same statement the next time the file is
//! compiled unchanged.
//!
//! Ids are scoped to one [`crate::ir::Function`], not process-wide: two
//! different functions each start counting from zero, so an edit in one
//! function never renumbers another. The coverage probe needs one number per
//! statement in the whole program, and codegen makes it by adding a
//! per-function base when it emits the probe
//! ([`Program::stmt_spans`](crate::Program::stmt_spans)), which leaves these
//! ids as they are.

use nvs_diagnostics::Span;

macro_rules! id_newtype {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        pub struct $name(u32);

        impl $name {
            /// This id's raw index — the position it was assigned in the
            /// deterministic lowering walk.
            #[must_use]
            pub const fn index(self) -> u32 {
                self.0
            }
        }
    };
}

id_newtype!(
    /// One lowered statement — `rule:testing/debug-probes`'s coverage-probe unit.
    StmtId
);
id_newtype!(
    /// One conditional CFG edge — `rule:testing/debug-probes`'s branch-probe unit. Constructed
    /// by [`lower`](crate::lower) for each outgoing edge of an `if`/`while`'s
    /// [`crate::ir::Terminator::Branch`]; `for`/`switch`/`try` will add more
    /// once they land, with no renumbering of ids already handed out.
    EdgeId
);
id_newtype!(
    /// One basic block within a [`crate::ir::Function`].
    BlockId
);
id_newtype!(
    /// One SSA value within a [`crate::ir::Function`].
    ValueId
);

/// A block is written as its index, so a stub's entry block is read back as it was.
impl nvs_types::record::Codec for BlockId {
    fn put(&self, w: &mut nvs_types::record::Writer<'_>) {
        nvs_types::record::Codec::put(&self.0, w);
    }
    fn take(r: &mut nvs_types::record::Reader<'_>) -> Option<Self> {
        <u32 as nvs_types::record::Codec>::take(r).map(Self)
    }
}

/// Hands out [`StmtId`]/[`EdgeId`]/[`BlockId`]/[`ValueId`]s in lowering
/// order, and records the [`Span`] each [`StmtId`]/[`EdgeId`] carries for
/// provenance — the same span a diagnostic about that statement would
/// already point at.
#[derive(Debug, Default)]
pub struct IdGen {
    stmt_spans: Vec<Span>,
    edge_spans: Vec<Span>,
    next_block: u32,
    next_value: u32,
}

impl IdGen {
    /// A fresh generator for one function, numbering from zero. Its span tables start from
    /// lists an earlier function gave back ([`Self::into_spans`]).
    #[must_use]
    pub fn new() -> Self {
        Self {
            stmt_spans: pooled_spans(),
            edge_spans: pooled_spans(),
            ..Self::default()
        }
    }

    /// Allocates the next statement id, recording `span` for later lookup via
    /// [`Self::into_spans`].
    ///
    /// # Panics
    ///
    /// Panics if a single function has lowered more than [`u32::MAX`]
    /// statements — not a real limit, the same "this would already have
    /// failed a saner earlier check" class of bound `nvs-types` documents
    /// elsewhere for its own counters.
    pub fn next_stmt(&mut self, span: Span) -> StmtId {
        let id = StmtId(
            u32::try_from(self.stmt_spans.len())
                .expect("more statements in one function than fit a stable id"),
        );
        self.stmt_spans.push(span);
        id
    }

    /// The statement id allocated last, or `None` before the first.
    #[must_use]
    pub fn last_stmt(&self) -> Option<StmtId> {
        let count = u32::try_from(self.stmt_spans.len()).ok()?;
        count.checked_sub(1).map(StmtId)
    }

    /// Allocates the next conditional-edge id, recording `span`.
    ///
    /// # Panics
    ///
    /// See [`Self::next_stmt`].
    pub fn next_edge(&mut self, span: Span) -> EdgeId {
        let id = EdgeId(
            u32::try_from(self.edge_spans.len())
                .expect("more conditional edges in one function than fit a stable id"),
        );
        self.edge_spans.push(span);
        id
    }

    /// Allocates the next basic-block id.
    pub fn next_block(&mut self) -> BlockId {
        let id = BlockId(self.next_block);
        self.next_block += 1;
        id
    }

    /// A generator whose next value id is `next`, for a pass that adds values
    /// to a function already lowered.
    pub(crate) fn values_from(next: u32) -> Self {
        Self {
            next_value: next,
            ..Self::default()
        }
    }

    /// Allocates the next SSA value id.
    pub fn next_value(&mut self) -> ValueId {
        let id = ValueId(self.next_value);
        self.next_value += 1;
        id
    }

    /// Consumes the generator, returning every recorded statement span and
    /// every recorded edge span, indexed by the id's own
    /// [`StmtId::index`]/[`EdgeId::index`] — the tables [`crate::ir::Function`]
    /// keeps as `stmt_spans`/`edge_spans`.
    /// Each table is a list of exactly its length, or a table a freed function gave back with
    /// the least room that fits. A list [`Self::new`] took from the pool goes back to it.
    #[must_use]
    pub fn into_spans(self) -> (Vec<Span>, Vec<Span>) {
        (exact_spans(self.stmt_spans), exact_spans(self.edge_spans))
    }
}

thread_local! {
    /// Empty span lists that earlier functions recorded in, with their room kept, so a new
    /// function's tables do not grow from nothing again.
    ///
    /// **What it spends:** at most [`POOL_LISTS`] lists of at most [`POOL_LIST_ROOM`] spans
    /// each, per thread that lowers: about 25 KB at most.
    static SPAN_LISTS: std::cell::RefCell<Vec<Vec<Span>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The most empty lists [`SPAN_LISTS`] keeps.
const POOL_LISTS: usize = 8;
/// The most room a list [`SPAN_LISTS`] keeps may have, in spans.
const POOL_LIST_ROOM: usize = 256;

/// An empty span list: one an earlier function gave back, or a new one with no room.
fn pooled_spans() -> Vec<Span> {
    SPAN_LISTS
        .with(|lists| lists.borrow_mut().pop())
        .unwrap_or_default()
}

thread_local! {
    /// The span tables of functions a pass of the check freed (`give_back_spans`), emptied
    /// with their room kept. A finished function's table takes the one with the least room
    /// that fits, in place of a new list.
    ///
    /// **What it spends:** at most [`POOL_LISTS`] lists of at most [`POOL_LIST_ROOM`] spans
    /// each, per thread that lowers: about 25 KB at most.
    static FREED_SPANS: std::cell::RefCell<Vec<Vec<Span>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Frees the thread's spare span lists.
pub(crate) fn free_spares() {
    SPAN_LISTS.take();
    FREED_SPANS.take();
}

/// Gives a freed function's span table back to `FREED_SPANS`, if it has room and is not too
/// large to keep.
pub(crate) fn give_back_spans(mut list: Vec<Span>) {
    if !(1..=POOL_LIST_ROOM).contains(&list.capacity()) {
        return;
    }
    list.clear();
    FREED_SPANS.with(|lists| {
        let mut lists = lists.borrow_mut();
        if lists.len() < POOL_LISTS {
            lists.push(list);
        }
    });
}

/// `building`'s spans in a list of exactly their number, or in the freed table with the least
/// room that fits them. `building` goes back to [`SPAN_LISTS`], unless it is already exact.
fn exact_spans(mut building: Vec<Span>) -> Vec<Span> {
    if building.len() == building.capacity() {
        return building;
    }
    let needed = building.len();
    let freed = FREED_SPANS.with(|lists| {
        let mut lists = lists.borrow_mut();
        let at = lists
            .iter()
            .enumerate()
            .filter(|(_, list)| list.capacity() >= needed)
            .min_by_key(|(_, list)| list.capacity())
            .map(|(at, _)| at)?;
        Some(lists.swap_remove(at))
    });
    let mut exact = freed.unwrap_or_else(|| Vec::with_capacity(needed));
    exact.append(&mut building);
    if building.capacity() <= POOL_LIST_ROOM {
        SPAN_LISTS.with(|lists| {
            let mut lists = lists.borrow_mut();
            if lists.len() < POOL_LISTS {
                lists.push(building);
            }
        });
    }
    exact
}

/// How many values an [`Args`] keeps with no allocation.
const INLINE_ARGS: usize = 7;

/// The values one instruction passes, in order: a call's arguments.
///
/// Up to seven values are kept inside the list itself, so a call with seven
/// arguments or fewer allocates nothing for them. A longer list moves to the
/// heap at its eighth value. The list reads as a `[ValueId]` slice.
///
/// **Cost:** 32 bytes, against a `Vec`'s 24. [`crate::ir::InstKind`]'s largest
/// variant is wider, so an [`crate::ir::Inst`] keeps its size.
#[derive(Clone)]
pub struct Args(ArgsRepr);

#[derive(Clone)]
enum ArgsRepr {
    Inline {
        len: u8,
        items: [ValueId; INLINE_ARGS],
    },
    Heap(Vec<ValueId>),
}

impl Args {
    /// An empty list.
    #[must_use]
    pub const fn new() -> Self {
        Self(ArgsRepr::Inline {
            len: 0,
            items: [ValueId(0); INLINE_ARGS],
        })
    }

    /// An empty list with room for `room` values. Room for seven or fewer
    /// allocates nothing.
    #[must_use]
    pub fn with_capacity(room: usize) -> Self {
        if room <= INLINE_ARGS {
            Self::new()
        } else {
            Self(ArgsRepr::Heap(Vec::with_capacity(room)))
        }
    }

    /// Adds `value` at the end.
    pub fn push(&mut self, value: ValueId) {
        match &mut self.0 {
            ArgsRepr::Inline { len, items } => {
                let at = usize::from(*len);
                if at < INLINE_ARGS {
                    items[at] = value;
                    *len += 1;
                } else {
                    let mut heap = Vec::with_capacity(INLINE_ARGS * 2);
                    heap.extend_from_slice(items);
                    heap.push(value);
                    self.0 = ArgsRepr::Heap(heap);
                }
            }
            ArgsRepr::Heap(heap) => heap.push(value),
        }
    }

    /// Keeps the first `len` values and drops the rest.
    pub fn truncate(&mut self, keep: usize) {
        match &mut self.0 {
            ArgsRepr::Inline { len, .. } => {
                if keep < usize::from(*len) {
                    *len = u8::try_from(keep).expect("an inline length fits u8");
                }
            }
            ArgsRepr::Heap(heap) => heap.truncate(keep),
        }
    }

    /// Inserts `value` at `index`, moving the values after it up by one.
    pub fn insert(&mut self, index: usize, value: ValueId) {
        assert!(
            index <= self.len(),
            "an argument is inserted inside the list"
        );
        self.push(value);
        self[index..].rotate_right(1);
    }

    /// The values as a slice.
    #[must_use]
    pub fn as_slice(&self) -> &[ValueId] {
        self
    }
}

impl Default for Args {
    fn default() -> Self {
        Self::new()
    }
}

impl std::ops::Deref for Args {
    type Target = [ValueId];
    fn deref(&self) -> &[ValueId] {
        match &self.0 {
            ArgsRepr::Inline { len, items } => &items[..usize::from(*len)],
            ArgsRepr::Heap(heap) => heap,
        }
    }
}

impl std::ops::DerefMut for Args {
    fn deref_mut(&mut self) -> &mut [ValueId] {
        match &mut self.0 {
            ArgsRepr::Inline { len, items } => &mut items[..usize::from(*len)],
            ArgsRepr::Heap(heap) => heap,
        }
    }
}

impl std::fmt::Debug for Args {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl PartialEq for Args {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl Eq for Args {}

impl PartialEq<Vec<ValueId>> for Args {
    fn eq(&self, other: &Vec<ValueId>) -> bool {
        **self == **other
    }
}

impl PartialEq<[ValueId]> for Args {
    fn eq(&self, other: &[ValueId]) -> bool {
        **self == *other
    }
}

impl std::hash::Hash for Args {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (**self).hash(state);
    }
}

impl Extend<ValueId> for Args {
    fn extend<I: IntoIterator<Item = ValueId>>(&mut self, values: I) {
        for value in values {
            self.push(value);
        }
    }
}

impl FromIterator<ValueId> for Args {
    fn from_iter<I: IntoIterator<Item = ValueId>>(values: I) -> Self {
        let values = values.into_iter();
        let mut args = Self::with_capacity(values.size_hint().0);
        args.extend(values);
        args
    }
}

impl From<Vec<ValueId>> for Args {
    fn from(values: Vec<ValueId>) -> Self {
        if values.len() <= INLINE_ARGS {
            values.into_iter().collect()
        } else {
            Self(ArgsRepr::Heap(values))
        }
    }
}

impl From<&[ValueId]> for Args {
    fn from(values: &[ValueId]) -> Self {
        values.iter().copied().collect()
    }
}

impl<const N: usize> From<[ValueId; N]> for Args {
    fn from(values: [ValueId; N]) -> Self {
        values.into_iter().collect()
    }
}

impl<'a> IntoIterator for &'a Args {
    type Item = &'a ValueId;
    type IntoIter = std::slice::Iter<'a, ValueId>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a mut Args {
    type Item = &'a mut ValueId;
    type IntoIter = std::slice::IterMut<'a, ValueId>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl IntoIterator for Args {
    type Item = ValueId;
    type IntoIter = ArgsIntoIter;
    fn into_iter(self) -> ArgsIntoIter {
        ArgsIntoIter {
            args: self,
            next: 0,
        }
    }
}

/// The values of an [`Args`], taken by value in order.
#[derive(Debug)]
pub struct ArgsIntoIter {
    args: Args,
    next: usize,
}

impl Iterator for ArgsIntoIter {
    type Item = ValueId;
    fn next(&mut self) -> Option<ValueId> {
        let value = self.args.get(self.next).copied()?;
        self.next += 1;
        Some(value)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.args.len() - self.next;
        (left, Some(left))
    }
}

impl ExactSizeIterator for ArgsIntoIter {}
