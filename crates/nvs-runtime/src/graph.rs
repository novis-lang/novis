//! `rule:classes/graph-copy`'s graph copy: one walk, reached by two carriers.
//!
//! A recursive, cycle-safe traversal of a value's reachable structure that
//! produces a result sharing no mutable heap state with its source. The rule
//! names two carriers for it — live, arena-to-arena at the `spawn` boundary, and
//! externalized to bytes as `Core\Serialize::encode`/`decode` — and the whole
//! point of the item is that they are **one** operation. Two implementations
//! that agree today is the failure this module exists to prevent.
//!
//! # Decision: the carrier is a trait over the walk, not a second walk
//!
//! [`walk`] is the only traversal. It decides what is shared, what is refused
//! and what recurses; a [`Carrier`] decides only what a node *becomes*.
//! [`Live`] builds values into the destination and [`Encode`] appends bytes, and
//! neither of them contains a `match` on [`Tag`] — so a rule added to the walk
//! (a new refusal, a new shared shape) reaches both carriers or neither, and
//! there is no third place to forget.
//!
//! # Decision: identity is *object* identity, and nothing else
//!
//! `rule:classes/graph-copy` asks for shared substructure to stay shared and for a cycle to
//! terminate, and it states both in terms of objects — "two properties pointing
//! at the same nested object". That is not an omission:
//!
//! * A **string** is immutable, so two references to one and two equal copies
//!   are indistinguishable to every program.
//! * An **array** is a value with copy-on-write storage
//!   ([`crate::array`]), so sharing is unobservable there too, and a cycle
//!   cannot be built at all: `$a[] = $a` appends a copy.
//! * An **object** is the one heap shape with reference semantics, so it is the
//!   one shape whose sharing a program can see and the one that can close a
//!   cycle.
//!
//! So [`walk`] keeps an identity map of objects only, and the byte format has
//! back-references for objects only. Giving strings and arrays identity too
//! would cost a hash lookup per node on the request path to preserve a
//! distinction nothing can observe.
//!
//! # Decision: a move at refcount 1 is the semantics, not an optimisation
//!
//! The walk *consumes* one reference to every value it is handed, and asks the
//! carrier whether it may [adopt](Carrier::adopt) the allocation instead of
//! building a new one. [`Live`] adopts exactly when that reference is the only
//! one, which is what makes the reuse sound rather than lucky: a node nothing
//! else reaches cannot be observed to be shared after the crossing. It is
//! decided **per node** rather than at the root, because a uniquely-owned root
//! can hold a child something else still holds — copying the root and adopting
//! that child is the bug this rule's shape avoids. An array with an immortal
//! key is never adopted, because no reference to that key keeps it alive
//! ([`Live::key`]).
//!
//! [`Encode`] never adopts: bytes are always built.
//!
//! # Decision: a refusal is a bit on the class, never a shape it happens to have
//!
//! `rule:classes/graph-copy`'s refusals are about what a value *is*, and the two an object can still
//! carry into the walk are both marks on its [`ClassDesc`]:
//! [`ClassDesc::is_callable()`] and [`ClassDesc::holds_host_handle()`]. Neither
//! is inferred from the instance in front of [`refusable`] — a declared
//! `invoke` is a method name a program may use, and the slot holding a host
//! handle is a `uint` like every other — so the crate that knows is the one
//! that says so: `nvs_stdlib::instance` marks every `Core` class whose slot
//! carries a key into a request's own table, and a class a program declares
//! carries neither mark. The third refusal, an `inout` binding, reaches no
//! value here at all: it is a frame alias the checker refuses at the copy site.
//!
//! # What it spends
//!
//! One [`HashMap`] entry per distinct object reached, for the length of one
//! copy, plus one entry per open level of nesting in a list on the heap. Both
//! are O(the graph being copied) and are released when it ends, so nothing here
//! grows with requests served (`rule:programs/memory-priority`).
//!
//! An enum case keeps its tag through both carriers (`rule:enums/representation`).
//! [`Live`] copies the value whole, and [`Encode`] writes the case as a node kind
//! of its own over the same eight payload bytes an `int` or a `uint` writes, so
//! a case costs no byte beyond the node byte every scalar already writes.
//!
//! A decoded `Core` instance is a `mixed` a program gets back by naming its
//! class. Only a `Core` class that states its slot types is written or read as
//! bytes ([`Door::Bytes`]), and each slot is checked against them. The value is
//! rebuilt under its own descriptor — a `Core\Uri` arrives back as one, slots
//! intact, because [`crate::Ctx::class_desc`] asks the `Core` resolver after
//! the program's table — and both spellings that read a descriptor answer for
//! it: `$v is Core\Uri` and `$v as Core\Uri`, the second throwing where the
//! first answers `false`. The address they test against is the one
//! `nvs_stdlib::class_descriptors` publishes for the process.

use std::borrow::Cow;
use std::collections::HashMap;

use crate::array::{NvsArray, SlotKey};
use crate::budget::{ByteWriter, Stopped, affords, affords_growth, table_growth};
use crate::decimal::Decimal;
use crate::object::{ClassDesc, ClassTable, Door, NvsObj, ObjHeader, instance_bytes};
use crate::string::NvsStr;
use crate::value::{Tag, Value};

/// Novis's own format marker — `rule:classes/serialize-is-a-closed-format`'s "does not carry Novis's format
/// marker and version is refused outright".
const MAGIC: &[u8; 4] = b"NVS\x1b";

/// The format version. A payload carrying any other value is refused whole.
///
/// It changes only when an existing node's bytes change meaning. A new node
/// kind is added under the same version: a reader that meets a kind it does not
/// know refuses the payload anyway, and a record a cache or a session store
/// kept from an earlier build still decodes.
const VERSION: u8 = 1;

/// How deep a graph may nest before it is refused.
///
/// [`walk`] and [`Reader::graph`] are loops, so this bounds their list of open
/// levels and the depth of every value a payload can make —
/// `rule:http-server/no-path-reaches-abort`'s "every depth a request drives is
/// bounded".
const MAX_DEPTH: u32 = 256;

/// The node tags of the byte carrier's grammar.
///
/// A number here is never reused or renumbered. A new node kind takes the next
/// free number, so a payload an earlier build wrote reads exactly as it did.
mod node {
    pub(super) const NULL: u8 = 0;
    pub(super) const BOOL: u8 = 1;
    pub(super) const INT: u8 = 2;
    pub(super) const UINT: u8 = 3;
    pub(super) const FLOAT: u8 = 4;
    pub(super) const DECIMAL: u8 = 5;
    pub(super) const STR: u8 = 6;
    pub(super) const BYTES: u8 = 7;
    pub(super) const ARRAY: u8 = 8;
    pub(super) const OBJECT: u8 = 9;
    pub(super) const BACKREF: u8 = 10;
    /// An `int`-backed enum case: [`INT`]'s eight payload bytes, decoded with
    /// [`super::Tag::EnumInt`].
    pub(super) const ENUM_INT: u8 = 11;
    /// A `uint`-backed enum case: [`UINT`]'s eight payload bytes, decoded with
    /// [`super::Tag::EnumUint`].
    pub(super) const ENUM_UINT: u8 = 12;
}

/// Why a graph did not cross.
///
/// One shape rather than a refused/malformed pair: every caller classifies it
/// into a `Throwable` of its own choosing — `Core\Serialize::decode` answers
/// `ParseError` for all of them, and the live boundary answers a
/// diagnostic — so a second axis here would be one nothing reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphError(String);

impl GraphError {
    /// The refusal's message, which names the offending value or class.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for GraphError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The receiving side of a crossing, as the one question both carriers ask of
/// it: which class does this name spell there, and at what address?
///
/// `rule:security/isolate-values-cross-by-copy`'s receiving side resolves its
/// own classes and every `Core` class, in that order — the order
/// [`crate::Ctx::class_desc`] asks in, because that method is
/// [`crate::Ctx::receiving`] asked once. Every door that lands a value in a
/// program takes one of these, [`copy_graph_to`] and [`decode`] alike, so no
/// call site writes its own resolver and none can leave `Core` out.
///
/// A side with no program table declares no program class: an object of one is
/// refused there, and a `Core` object still arrives. The `Core` table is one
/// leaked for the process, so a `Core\Uri` on either side is one descriptor and
/// the live carrier's identity test admits it.
///
/// **What it spends:** two words, and at a live crossing one more name lookup
/// per object whose class the program's table does not hold.
#[derive(Clone, Copy, Debug)]
pub struct Receiving<'a> {
    table: Option<&'a ClassTable>,
    core: Option<crate::ctx::CoreClasses>,
}

impl<'a> Receiving<'a> {
    /// The receiving side of the program whose class table is `classes`, with
    /// `core` the process's `Core` resolver. Either may be absent: a program
    /// nobody compiled has no table, and a context nobody wired has no `Core`.
    #[must_use]
    pub fn of(
        classes: Option<&'a crate::ErrorClass>,
        core: Option<crate::ctx::CoreClasses>,
    ) -> Self {
        Self::over(classes.map(crate::ErrorClass::table), core)
    }

    /// [`Self::of`] over a table borrowed directly, which is how a test that
    /// defines its classes by hand names them.
    #[must_use]
    pub fn over(table: Option<&'a ClassTable>, core: Option<crate::ctx::CoreClasses>) -> Self {
        Self { table, core }
    }

    /// A side that resolves no class at all, so every object is refused there.
    #[must_use]
    pub fn nothing() -> Self {
        Self {
            table: None,
            core: None,
        }
    }

    /// The descriptor `name` spells on this side: the program's table first,
    /// then `Core`.
    #[must_use]
    pub fn resolve(&self, name: &str) -> Option<*const ClassDesc> {
        self.table
            .and_then(|table| table.desc_of(name))
            .map(std::ptr::from_ref)
            .or_else(|| (self.core?)(name))
    }
}

/// What one node of a walked graph becomes.
///
/// Implemented twice and no more — the module docs' decision that the carrier
/// is a trait over the walk rather than a second walk.
trait Carrier {
    /// What this carrier produces per node. [`Live`] produces a [`Value`];
    /// [`Encode`] produces the node's index, which is what a back-reference
    /// names.
    type Node: Clone;

    /// The door [`refusable`] asks for this carrier: [`Door::Copy`] for the
    /// live carrier and [`Door::Bytes`] for the encoder, which refuses a
    /// `Core` class that `decode` could not check slot by slot.
    const DOOR: Door;

    /// Whether the walk leaves out a revocable class's hidden slot. The
    /// encoder does: a payload names no node for it, and `decode` gives it its
    /// fresh value, because no value from outside is a valid memberships
    /// pointer. The live carrier walks the slot as `null`.
    const SKIPS_HIDDEN: bool = false;

    /// May this allocation be reused rather than rebuilt? See the module docs
    /// on a move at refcount 1 being the semantics rather than an optimisation.
    fn adopt(&mut self, value: Value) -> bool;

    /// A node with no reachable structure: `null`, a `bool`, an `int`, a
    /// `uint`, a `float` or a `decimal`.
    fn scalar(&mut self, value: Value) -> Self::Node;

    /// A `string` or a `bytes`, whose contents are `text`.
    fn text(&mut self, tag: Tag, text: &[u8], adopted: Option<Value>) -> Self::Node;

    /// The second and later encounter of an object already walked.
    fn backref(&mut self, seen: &Self::Node) -> Self::Node;

    /// An array of `keys.len()` entries, before any of them is walked.
    fn open_array(&mut self, keys: &[SlotKey], adopted: Option<Value>) -> Self::Node;

    /// An instance of `class`, before any of its fields is walked. Registered
    /// in the identity map immediately, which is what lets a cycle terminate.
    fn open_object(&mut self, class: &ClassDesc, adopted: Option<Value>) -> Self::Node;

    /// `rule:classes/graph-copy`'s *unresolvable class*: may an instance of `class` exist on the
    /// receiving side at all?
    ///
    /// A carrier question rather than one of [`refusable`]'s, because the two
    /// carriers have different receiving sides — [`Encode`] writes the class
    /// name into the payload and the answer is `decode`'s to give, once it
    /// knows the table it is decoding *into*, while [`Live`] has that table in
    /// hand at the crossing. The default is therefore "yes", and only `Live`
    /// overrides it.
    ///
    /// # Errors
    ///
    /// [`GraphError`] naming the class, per that rule's "never stubbed".
    fn admit(&self, _class: &ClassDesc) -> Result<(), GraphError> {
        Ok(())
    }

    /// A class value (`rule:types/class-reference`). Only [`Live`] overrides
    /// it, because the walk refuses a class value at [`Door::Bytes`] before it
    /// asks: the default copies the word as a scalar.
    ///
    /// # Errors
    ///
    /// [`GraphError`] when the receiving side does not declare the class.
    fn class_value(&mut self, value: Value) -> Result<Self::Node, GraphError> {
        Ok(self.scalar(value))
    }

    /// Entry or field `index` of `holder`, now that it has been walked. `key`
    /// is the array key it goes under, and `None` for an object's field slot.
    fn close_entry(
        &mut self,
        holder: &Self::Node,
        index: usize,
        key: Option<&SlotKey>,
        child: Self::Node,
    );

    /// An object's holder, now that every field of it has been walked.
    /// `widened` says that the source had [`crate::revoke::WIDENED`].
    fn close_object(&mut self, _holder: &Self::Node, _class: &ClassDesc, _widened: bool) {}

    /// Give up a half-built holder, because a node beneath it was refused.
    fn discard(&mut self, node: Self::Node);

    /// The walk met a node at `depth`.
    fn reach(&mut self, _depth: u32) {}

    /// Whether the walk may leave out `array`, met at `depth`, because it was
    /// walked before and a second walk could neither add to the copy nor find
    /// a refusal. Only [`Encode`] says so, past its limit.
    fn leaves_out(&mut self, _array: *mut crate::ArrayHeader, _depth: u32) -> bool {
        false
    }

    /// An array at `depth`, before any of its entries is walked. The result is
    /// the `outer` of its [`Carrier::close_array`].
    fn enter_array(&mut self, _depth: u32) -> u32 {
        0
    }

    /// `array`, met at `depth`, now that every entry of it has been walked.
    fn close_array(&mut self, _array: *mut crate::ArrayHeader, _depth: u32, _outer: u32) {}

    /// Whether the request's memory ceiling refused a growth this carrier
    /// made. The walk then returns at once, so a graph that shares one array
    /// many times costs no further visits once nothing more can be built.
    fn stopped(&self) -> bool;
}

/// What the walk returns once its carrier has [stopped](Carrier::stopped).
/// The breach is already recorded, and the request's next poll ends it, so no
/// partial copy reaches another request.
fn refused_growth() -> GraphError {
    GraphError("the copy passed the request's memory limit".to_owned())
}

/// The identity map: one entry per distinct object reached.
type Seen<N> = HashMap<*mut ObjHeader, N>;

/// Whether the request can afford the table that the next insert into `map`
/// makes, which is no new table while the map has room.
fn affords_insert<K, V>(map: &HashMap<K, V>) -> bool {
    affords(table_growth(map.len(), map.capacity(), size_of::<(K, V)>()))
}

/// An array or an object whose entries are not all walked yet.
struct Holder<'c, N> {
    /// The source, with the reference the walk consumes. An adopted source is
    /// the copy too, and its reference is then `node`'s.
    source: Value,
    adopted: bool,
    node: N,
    /// The entry or the slot to walk next. The one being walked is the one
    /// before it.
    next: usize,
    kind: HolderKind<'c>,
}

/// What a [`Holder`] still needs of its source.
enum HolderKind<'c> {
    Array {
        keys: Vec<SlotKey>,
        values: Vec<Value>,
        /// What [`Carrier::enter_array`] returned.
        outer: u32,
    },
    Object {
        class: &'c ClassDesc,
        /// Whether the source had [`crate::revoke::WIDENED`].
        widened: bool,
    },
}

impl<N> Holder<'_, N> {
    /// The next entry to walk, with a reference of its own, or `None` where
    /// every entry was walked.
    fn next_entry<C: Carrier<Node = N>>(&mut self) -> Option<Value> {
        let entry = match &self.kind {
            HolderKind::Array { values, .. } => *values.get(self.next)?,
            HolderKind::Object { class, .. } => {
                let object = borrow_object(self.source);
                if C::SKIPS_HIDDEN {
                    while self.next < object.field_count() && class.is_hidden_slot(self.next) {
                        self.next += 1;
                    }
                }
                if self.next >= object.field_count() {
                    return None;
                }
                // A revocable class's hidden slot is copied as `null`: the
                // copy is in no collection, and a shared memberships list
                // would be freed twice.
                if class.is_hidden_slot(self.next) {
                    Value::null()
                } else {
                    object.field(self.next)
                }
            }
        };
        self.next += 1;
        retain(entry);
        Some(entry)
    }

    /// Gives the holder the copy of the entry [`Self::next_entry`] returned last.
    fn close_entry<C: Carrier<Node = N>>(&self, carrier: &mut C, child: N) {
        let index = self.next - 1;
        let key = match &self.kind {
            HolderKind::Array { keys, .. } => Some(&keys[index]),
            HolderKind::Object { .. } => None,
        };
        carrier.close_entry(&self.node, index, key, child);
    }

    /// The finished node of a holder at `depth`, whose every entry was walked.
    fn close<C: Carrier<Node = N>>(self, carrier: &mut C, depth: u32) -> N {
        match self.kind {
            HolderKind::Array { outer, .. } => {
                let array = self
                    .source
                    .array_ptr()
                    .expect("an `Array` value carries an array header");
                carrier.close_array(array, depth, outer);
            }
            HolderKind::Object { class, widened } => {
                carrier.close_object(&self.node, class, widened);
            }
        }
        if !self.adopted {
            release(self.source);
        }
        self.node
    }

    /// Gives up the half-built holder and the walk's reference to its source.
    fn abandon<C: Carrier<Node = N>>(self, carrier: &mut C) {
        carrier.discard(self.node);
        if !self.adopted {
            release(self.source);
        }
    }
}

/// What [`enter`] made of one value.
enum Entered<'c, N> {
    /// A finished node: the value has no entries, or its object was met before.
    Leaf(N),
    /// An array or an object, with its entries still to walk.
    Holder(Holder<'c, N>),
}

/// The one traversal. **Consumes one reference to `value`.**
///
/// Every caller arranges that reference: [`copy_graph_to`] is handed one, and a
/// child slot is retained before it is walked, so an adopted holder and
/// a freshly built one take the same path through here.
///
/// The open holders are in a list on the heap and not in one native frame per
/// level. A task may call with little of its stack left, and a graph of
/// [`MAX_DEPTH`] levels has to fit there too. **What it spends:** one
/// [`Holder`] per open level, at most [`MAX_DEPTH`] and one more, until the
/// walk ends. A value with no entries allocates none.
fn walk<C: Carrier>(
    carrier: &mut C,
    value: Value,
    seen: &mut Seen<C::Node>,
) -> Result<C::Node, GraphError> {
    let mut open: Vec<Holder<'_, C::Node>> = Vec::new();
    let mut next = value;
    loop {
        let mut done = match enter(carrier, next, seen, level(open.len())) {
            Ok(Entered::Leaf(node)) => Some(node),
            Ok(Entered::Holder(holder)) => {
                open.push(holder);
                None
            }
            Err(why) => return Err(abandon_all(carrier, open, why)),
        };
        // Up to the nearest holder that has an entry left.
        next = loop {
            let Some(holder) = open.last_mut() else {
                return Ok(done.expect("a walk with no open holder has finished its root"));
            };
            if let Some(child) = done.take() {
                holder.close_entry(carrier, child);
                if carrier.stopped() {
                    return Err(abandon_all(carrier, open, refused_growth()));
                }
            }
            if let Some(entry) = holder.next_entry::<C>() {
                break entry;
            }
            let depth = level(open.len() - 1);
            done = open.pop().map(|holder| holder.close(carrier, depth));
        };
    }
}

/// The depth of a node below `open` holders.
fn level(open: usize) -> u32 {
    u32::try_from(open).unwrap_or(u32::MAX)
}

/// Gives up every open holder, the innermost first, and returns `why`.
fn abandon_all<C: Carrier>(
    carrier: &mut C,
    mut open: Vec<Holder<'_, C::Node>>,
    why: GraphError,
) -> GraphError {
    while let Some(holder) = open.pop() {
        holder.abandon(carrier);
    }
    why
}

/// One node of the walk, without the entries of an array or an object.
/// **Consumes one reference to `value`**, which a [`Holder`] then has.
fn enter<'c, C: Carrier>(
    carrier: &mut C,
    value: Value,
    seen: &mut Seen<C::Node>,
    depth: u32,
) -> Result<Entered<'c, C::Node>, GraphError> {
    if depth > MAX_DEPTH {
        release(value);
        return Err(GraphError(format!(
            "the graph nests deeper than the limit of {MAX_DEPTH}"
        )));
    }
    carrier.reach(depth);
    let tag = value.tag().ok_or_else(|| {
        GraphError(
            "a value of an unknown type has no meaning on the other side of a copy boundary"
                .to_owned(),
        )
    })?;
    match tag {
        // A class value is the address of its descriptor, which is valid only
        // inside the compiled unit that wrote it, so bytes read back later or
        // by another program cannot carry it (`rule:types/class-reference`).
        Tag::Class if C::DOOR == Door::Bytes => Err(GraphError(
            "cannot store a class. Convert it with `as string`".to_owned(),
        )),
        Tag::Null
        | Tag::Bool
        | Tag::Int
        | Tag::Uint
        | Tag::EnumInt
        | Tag::EnumUint
        | Tag::Float
        | Tag::Decimal => Ok(Entered::Leaf(carrier.scalar(value))),
        // A class value's descriptor is never refcounted, so nothing is
        // released here. The carrier says which descriptor the copy names.
        Tag::Class => carrier.class_value(value).map(Entered::Leaf),
        Tag::Str | Tag::Bytes => {
            let adopt = carrier.adopt(value);
            // The carrier reads the bytes in place. The walk's reference keeps
            // the allocation alive across the call, and an adopted value keeps
            // it alive in the copy, so the borrow ends before any release. A
            // copy here would cost a second string's bytes under the request's
            // memory ceiling, for a payload the carrier may never write.
            let node = {
                let held =
                    borrow_str(value).expect("a `Str` or `Bytes` value carries a string header");
                carrier.text(tag, held.as_bytes(), adopt.then_some(value))
            };
            if !adopt {
                release(value);
            }
            if carrier.stopped() {
                carrier.discard(node);
                return Err(refused_growth());
            }
            Ok(Entered::Leaf(node))
        }
        Tag::Array => {
            let ptr = value
                .array_ptr()
                .expect("an `Array` value carries an array header");
            if carrier.leaves_out(ptr, depth) {
                release(value);
                return Ok(Entered::Leaf(carrier.scalar(Value::null())));
            }
            // The two lists of the holder. They take as much as the array itself,
            // or twice that for a list.
            let array = borrow_array(value);
            let lists = array
                .count()
                .saturating_mul(size_of::<SlotKey>() + size_of::<Value>());
            if !affords(lists) {
                release(value);
                return Err(refused_growth());
            }
            let outer = carrier.enter_array(depth);
            let adopted = carrier.adopt(value);
            let mut keys = Vec::with_capacity(array.count());
            let mut values = Vec::with_capacity(array.count());
            let mut slot = 0;
            while let Some(live) = array.next_slot(slot) {
                keys.push(
                    array
                        .slot_key(live)
                        .expect("a live slot has a key beside its value"),
                );
                values.push(
                    array
                        .value_at(live)
                        .expect("a live slot has a value beside its key"),
                );
                slot = live + 1;
            }
            let node = carrier.open_array(&keys, adopted.then_some(value));
            Ok(Entered::Holder(Holder {
                source: value,
                adopted,
                node,
                next: 0,
                kind: HolderKind::Array {
                    keys,
                    values,
                    outer,
                },
            }))
        }
        Tag::Object => {
            let ptr = value
                .obj_ptr()
                .expect("an `Object` value carries an object header");
            if let Some(node) = seen.get(&ptr) {
                let node = carrier.backref(node);
                release(value);
                return Ok(Entered::Leaf(node));
            }
            // The walk's reference keeps the descriptor alive: an instance's
            // class outlives every instance of it (`crate::object`).
            #[expect(
                unsafe_code,
                reason = "the descriptor came from a live instance, whose class \
                          table outlives it by `ClassTable`'s own contract, and \
                          the walk keeps that instance or its copy until it is \
                          done with the class"
            )]
            let class: &'c ClassDesc = unsafe { &*borrow_object(value).class() };
            // A refused object is released like every other refused node, so
            // the walk consumes its reference on this path as well.
            if let Err(why) = refusable(class, C::DOOR).and_then(|()| carrier.admit(class)) {
                release(value);
                return Err(why);
            }
            // `rule:classes/revocable-objects`: a revoked object is refused
            // before its properties are read, with `RevokedObjectError`'s
            // message. The door that called the copy picks the error's class.
            if class.is_revocable()
                && let Some(message) = crate::revoke::revoked_text(&value)
            {
                release(value);
                return Err(GraphError(message));
            }
            if !affords_insert(seen) {
                release(value);
                return Err(refused_growth());
            }
            let adopted = carrier.adopt(value);
            let widened = value.is_widened();
            let node = carrier.open_object(class, adopted.then_some(value));
            seen.insert(ptr, node.clone());
            Ok(Entered::Holder(Holder {
                source: value,
                adopted,
                node,
                next: 0,
                kind: HolderKind::Object { class, widened },
            }))
        }
        // A callable is refused as the object it is ([`refusable`]), so the one
        // tag left here is the never-written storage state, whose own name is
        // what the message has to say rather than a type spelling.
        Tag::Unset => Err(GraphError(
            "a never-written property has no meaning on the other side of a \
             copy boundary"
                .to_owned(),
        )),
    }
}

/// `rule:classes/graph-copy`'s "refuses what has no meaning on the other side", for the shapes that
/// arrive wearing [`Tag::Object`]. It is the one answer to "may this class
/// cross", and both directions ask it: [`walk`] for every object it copies or
/// encodes, and [`Reader::object`] for every class a payload names, before it
/// compares a property or makes an object. So `decode` refuses every class
/// `encode` refuses, with the same sentence.
///
/// Every refusal is a fact about the class and nothing structural. A
/// callable is [`ClassDesc::is_callable()`] and not a declared `invoke`, which is
/// a method name a program may use and refusing on it would make a user class
/// uncopyable for spelling it. A generator is [`ClassDesc::is_generator()`],
/// its synthesized state class: its slots are a suspended frame and its
/// resume point, which
/// `rule:concurrency/a-cached-value-is-copied-across-the-boundary` refuses at
/// every copy boundary. A host handle is
/// [`ClassDesc::holds_host_handle()`] and not the shape of the slot, which is a
/// `uint` like every other: the key indexes the table of the [`crate::Ctx`]
/// that opened it ([`crate::Ctx::hold_open_socket`]), so a copy that crossed
/// would address the *receiving* side's table at that index and read whatever
/// that side has open there. A class the compiler made is
/// [`ClassDesc::is_compiler_made()`]: its slots are the compiler's own state,
/// and only an anonymous object's class is data. A class with a `secret`
/// property is refused naming the first one
/// (`rule:security/secret-crosses-no-boundary`). A class with no instances, an
/// `abstract` class or an interface, is refused too: no instance of one was
/// ever encoded, so bytes that name one are forged.
///
/// The answer is [`ClassDesc::refusal`]'s for `door`, so the copy doors and
/// `Core\Reflect\ClassInfo::construct` ask one function. `door` is
/// [`Door::Copy`] for the live carrier and [`Door::Bytes`] for the encoder and
/// the decoder, which also refuse a `Core` class that states no slot types.
///
/// **What it spends:** a few flag reads and one scan of the class's `secret`
/// flags per object copied, encoded or decoded. No allocation.
pub(crate) fn refusable(class: &ClassDesc, door: Door) -> Result<(), GraphError> {
    class
        .refusal(door)
        .map_or(Ok(()), |refusal| Err(GraphError(refusal.into_sentence())))
}

// ============================================================================
// The live carrier
// ============================================================================

/// The graph copy's first carrier: arena-to-arena, with no intervening byte
/// representation.
///
/// `receiving` is the class table the copy lands in — every live crossing's,
/// in both directions. `None` asks nothing of the receiving side, and only this
/// module's tests of the walk's own refusals build one.
struct Live<'a> {
    receiving: Option<&'a Receiving<'a>>,
    /// The copy of each immortal key met so far, by the address of its bytes
    /// ([`Live::key`]).
    keys: HashMap<*const u8, NvsStr>,
}

impl<'a> Live<'a> {
    /// A carrier into `receiving`, with no key copied yet.
    fn into_side(receiving: Option<&'a Receiving<'a>>) -> Self {
        Self {
            receiving,
            keys: HashMap::new(),
        }
    }

    /// `name` as a key of the copy, or `None` where the request's memory
    /// ceiling refused it.
    ///
    /// An immortal key has no count that keeps it alive. A literal's is in the
    /// data section of the unit that wrote it, and that unit may be freed while
    /// the receiving side still has the copy. So its bytes are copied. A key
    /// with a count is shared, because the count keeps it alive.
    ///
    /// **What it spends:** one string per distinct immortal key of the graph,
    /// and one entry in [`Live::keys`] until the copy ends. A thousand rows
    /// with the same literal keys copy each key once.
    fn key(&mut self, name: &NvsStr) -> Option<NvsStr> {
        if !name.is_immortal() {
            return Some(name.clone());
        }
        let bytes = name.as_bytes();
        if let Some(copied) = self.keys.get(&bytes.as_ptr()) {
            return Some(copied.clone());
        }
        if !affords(bytes.len()) || !affords_insert(&self.keys) {
            return None;
        }
        let copied = NvsStr::new(bytes);
        self.keys.insert(bytes.as_ptr(), copied.clone());
        Some(copied)
    }
}

impl Carrier for Live<'_> {
    type Node = Value;

    const DOOR: Door = Door::Copy;

    /// `rule:classes/graph-copy`'s unresolvable-class refusal, at the live
    /// carrier: **the same class, not a class
    /// of the same name.**
    ///
    /// Identity is the descriptor's address, which is stricter than resolving
    /// the name and is deliberately so. A copy keeps the descriptor it was
    /// built with — that is what makes an adopted allocation a pointer handoff
    /// rather than a rebuild (`rule:security/isolate-values-cross-by-copy`) — so admitting a same-named class
    /// from another compiled unit would hand the receiving side an object
    /// whose field indices are the *sender's* layout and whose methods are the
    /// sender's compiled code. That is a hole in the isolation the boundary
    /// exists for, and the priority ordering does not trade rule 1 for the
    /// convenience of rule 4.
    ///
    /// What it costs is worth stating plainly: `nvs-cli`'s resolver compiles
    /// one unit per written path, so today a class declared in both files is
    /// two descriptors and an instance of it does not cross. Making it cross
    /// is a question about *sharing a class table between units*, not about
    /// this walk.
    fn admit(&self, class: &ClassDesc) -> Result<(), GraphError> {
        let Some(receiving) = self.receiving else {
            return Ok(());
        };
        let name = class.name();
        if std::ptr::eq(declared(receiving, name)?, std::ptr::from_ref(class)) {
            Ok(())
        } else {
            Err(GraphError(format!(
                "`{name}` on the receiving side is a different class, so an \
                 instance of this one has no meaning there"
            )))
        }
    }

    /// A class value lands as the receiving side's own class of that name.
    ///
    /// A class value is only a name with a descriptor's address. The address
    /// is valid in the compiled unit that wrote it, and a child of another
    /// file is another unit. So the copy never keeps the sender's address: it
    /// writes the descriptor the receiving side declares under the same name.
    /// That is the same address when both sides are one unit. Unlike an
    /// object, a class value carries no layout, so a same-named class of
    /// another unit is the right answer here, not a refusal.
    ///
    /// **What it spends:** one name lookup per class value copied, the lookup
    /// [`Self::admit`] makes per object. A copy with no class value pays nothing.
    fn class_value(&mut self, value: Value) -> Result<Value, GraphError> {
        let Some(receiving) = self.receiving else {
            return Ok(value);
        };
        let Some(name) = value.named_class() else {
            return Ok(value);
        };
        let class = declared(receiving, name)?;
        #[expect(
            unsafe_code,
            reason = "`declared` answers a descriptor of the receiving side's own table, \
                      which outlives every value that side holds"
        )]
        Ok(unsafe { Value::class_desc(class) })
    }

    /// The live carrier's move at refcount 1, and **the one place in the runtime an allocation changes
    /// owners** — so an object's live-list membership changes here too, inside
    /// this implementation rather than at any call site.
    ///
    /// `crate::object`'s *Decision: every object is on its context's live list*
    /// owns the reasoning; the short of it is that an adopted object left on
    /// the source context's list is one that context's teardown sweep may
    /// dismantle while the destination is still holding it. Only an object
    /// needs this: a string and an array are on no list, because neither can
    /// close a cycle (this module's decision that identity is object identity).
    ///
    /// A moved collection takes itself off the lists of its revocable objects
    /// while its stores still hold them, which [`crate::revoke::link`] asks
    /// for. The walk puts copies into the stores, and [`Self::close_object`]
    /// links those. An object that the sending side keeps would otherwise name
    /// a collection that no longer holds it.
    fn adopt(&mut self, value: Value) -> bool {
        // The walk holds one reference; if it is the only one, nothing else
        // can observe that this allocation was reused.
        match value.tag() {
            Some(Tag::Str | Tag::Bytes) => {
                borrow_str(value).is_some_and(|held| held.refcount() == 1)
            }
            // The entries of an adopted array keep their keys, so an array
            // with a key of the sending unit is built again ([`Live::key`]).
            Some(Tag::Array) => {
                let array = borrow_array(value);
                array.refcount() == 1 && !array.has_immortal_key()
            }
            Some(Tag::Object) => {
                if borrow_object(value).refcount() != 1 {
                    return false;
                }
                let ptr = value
                    .obj_ptr()
                    .expect("an `Object` value carries an object header");
                #[expect(
                    unsafe_code,
                    reason = "the walk has the allocation's only reference, \
                              which this arm just established. Its neighbours \
                              are live, because an object leaves its list \
                              before it is freed. Only this thread uses the \
                              list, because a crossing to another core is bytes"
                )]
                unsafe {
                    crate::object::relink_to_current(ptr);
                }
                #[expect(
                    unsafe_code,
                    reason = "the walk's reference keeps the object alive, and \
                              its class outlives it, `NvsObj::new`'s contract"
                )]
                let hooks = unsafe { &*borrow_object(value).class() }.collection_hooks();
                if let Some(hooks) = hooks.filter(|_| crate::revoke::in_use()) {
                    (hooks.unlink_all)(value);
                }
                true
            }
            _ => false,
        }
    }

    fn scalar(&mut self, value: Value) -> Value {
        value
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "a `Tag::Str` node's bytes are copied from a Novis `string`"
    )]
    fn text(&mut self, tag: Tag, text: &[u8], adopted: Option<Value>) -> Value {
        if let Some(value) = adopted {
            return value;
        }
        // One string held in many slots is copied once per slot, so each copy
        // asks first. A refused copy is `null`, and the walk then stops.
        if !crate::budget::affords(text.len()) {
            return Value::null();
        }
        let held = NvsStr::new(text);
        if tag == Tag::Bytes {
            Value::bytes(held)
        } else {
            Value::str(held)
        }
    }

    fn backref(&mut self, seen: &Value) -> Value {
        retain(*seen);
        *seen
    }

    fn open_array(&mut self, _keys: &[SlotKey], adopted: Option<Value>) -> Value {
        adopted.unwrap_or_else(|| Value::array(NvsArray::new()))
    }

    fn open_object(&mut self, class: &ClassDesc, adopted: Option<Value>) -> Value {
        adopted.unwrap_or_else(|| {
            #[expect(
                unsafe_code,
                reason = "the descriptor belongs to a live instance's class \
                          table, which outlives every instance made from it"
            )]
            let object = unsafe { NvsObj::new(std::ptr::from_ref(class)) };
            Value::object(object)
        })
    }

    fn close_entry(&mut self, holder: &Value, index: usize, key: Option<&SlotKey>, child: Value) {
        match key {
            // A `Live` holder is always uniquely owned here — freshly built, or
            // adopted at refcount 1 — so an array write never separates the
            // handle from the value registered beside it.
            Some(SlotKey::Index(at)) => borrow_array(*holder).set_index(*at, child),
            Some(SlotKey::Str(name)) => match self.key(name) {
                Some(name) => borrow_array(*holder).set(name, child),
                // The refusal is recorded, so the walk stops after this entry.
                None => release(child),
            },
            None => borrow_object(*holder).set_field(index, child),
        }
    }

    /// A collection whose stores are keyed by its objects' identity is
    /// re-keyed here: the copy may have made new objects of what it holds
    /// ([`ClassDesc::keyed_stores`]). A widened object's copy is widened too:
    /// the copied graph may have both views of it.
    fn close_object(&mut self, holder: &Value, class: &ClassDesc, widened: bool) {
        if widened {
            holder.widen();
        }
        if let Some(rekey) = class.keyed_stores() {
            rekey(*holder);
        }
        // The copy's revocable members get memberships of the copy's own.
        if let Some(hooks) = class.collection_hooks() {
            (hooks.link_all)(*holder);
        }
    }

    fn discard(&mut self, node: Value) {
        release(node);
    }

    /// Any refusal the request has recorded: a copied string asks in
    /// [`Self::text`], and an array asks whenever it grows.
    fn stopped(&self) -> bool {
        crate::budget::refused()
    }
}

/// The descriptor `name` spells on the receiving side, or
/// `rule:classes/graph-copy`'s unresolvable-class error. One lookup for an
/// object ([`Live::admit`]) and for a class value ([`Live::class_value`]), so a
/// class the receiving side does not declare gives the same error for both.
fn declared(receiving: &Receiving<'_>, name: &str) -> Result<*const ClassDesc, GraphError> {
    receiving.resolve(name).ok_or_else(|| {
        GraphError(format!(
            "`{name}` is not a class the receiving side declares"
        ))
    })
}

/// The graph copy's live carrier, as one call, *into* the program `receiving`
/// stands for. **Consumes one reference to `value`** and returns one, which is
/// the same allocation wherever a move at refcount 1 let it be adopted.
///
/// Every live crossing is this call: `spawn` in and out on one core, both
/// `upgrade` members and the test fixtures.
///
/// # Errors
///
/// [`GraphError`] naming the value that has no meaning on the other side, the
/// `secret` property that may not cross unrevealed, or an object whose class
/// the receiving side does not have — `rule:classes/graph-copy`'s
/// unresolvable class, which [`Live::admit`] owns the reading of.
pub fn copy_graph_to(value: Value, receiving: &Receiving<'_>) -> Result<Value, GraphError> {
    let mut seen = Seen::new();
    walk(&mut Live::into_side(Some(receiving)), value, &mut seen)
}

// ============================================================================
// The byte carrier
// ============================================================================

/// The graph copy's second carrier: the same walk, appending `rule:classes/serialize-is-a-closed-format`'s closed format.
struct Encode {
    /// The payload so far, magic and version first. It asks the request's
    /// budget in front of every growth and stops at the caller's limit.
    out: ByteWriter,
    /// How many objects have been opened — the index a back-reference names.
    objects: usize,
    /// Each array walked to its end past the limit, by address, with how many
    /// levels are below it. The walk goes on there only to find a refusal, and
    /// an array may be an entry of many others: `$a = [$a, $a]` repeated is few
    /// arrays and very many paths. Every object below a walked array has been
    /// met, so a second walk of it can only meet the depth limit, and no array
    /// is walked a third time. The graph keeps each array for the whole walk,
    /// so no address is used again. **What it spends:** one entry per array of
    /// a value too large to keep, until the encode ends.
    walked: HashMap<*mut crate::ArrayHeader, u32>,
    /// Whether the memory ceiling refused the growth of [`Encode::walked`].
    refused: bool,
    /// The deepest level met since the last [`Carrier::enter_array`].
    deepest: u32,
}

impl Encode {
    /// Appends `bytes`, as [`ByteWriter::put`] does.
    fn put(&mut self, bytes: &[u8]) {
        self.out.put(bytes);
    }

    /// Appends one byte, as [`ByteWriter::put`] does.
    fn put_byte(&mut self, byte: u8) {
        self.out.put_byte(byte);
    }

    /// A length or an index, LEB128.
    fn varint(&mut self, mut value: u64) {
        loop {
            let byte = u8::try_from(value & 0x7f).expect("seven bits fit in a byte");
            value >>= 7;
            if value == 0 {
                self.put_byte(byte);
                return;
            }
            self.put_byte(byte | 0x80);
        }
    }

    /// A length-prefixed byte run.
    fn blob(&mut self, bytes: &[u8]) {
        self.varint(length(bytes.len()));
        self.put(bytes);
    }

    /// One array key, tagged by which of [`SlotKey`]'s shapes it is so a
    /// list's integer keys survive the round trip as integers.
    fn key(&mut self, key: &SlotKey) {
        match key {
            SlotKey::Index(at) => {
                self.put_byte(0);
                self.put(&at.to_le_bytes());
            }
            SlotKey::Str(name) => {
                self.put_byte(1);
                self.blob(name.as_bytes());
            }
        }
    }
}

impl Carrier for Encode {
    /// The node's own index, which is only ever read for an object.
    type Node = usize;

    const DOOR: Door = Door::Bytes;

    const SKIPS_HIDDEN: bool = true;

    fn adopt(&mut self, _value: Value) -> bool {
        false
    }

    fn scalar(&mut self, value: Value) -> usize {
        match value.exact_tag() {
            Some(Tag::Bool) => {
                self.put_byte(node::BOOL);
                self.put_byte(u8::from(value.as_bool().expect("a `Bool` carries one")));
            }
            // An enum case writes a node of its own over the same payload, so
            // it decodes as a case (`rule:enums/representation`).
            Some(tag @ (Tag::Int | Tag::EnumInt)) => {
                self.put_byte(if tag == Tag::EnumInt {
                    node::ENUM_INT
                } else {
                    node::INT
                });
                let held = value.as_int().expect("an `Int` payload carries one");
                self.put(&held.to_le_bytes());
            }
            Some(tag @ (Tag::Uint | Tag::EnumUint)) => {
                self.put_byte(if tag == Tag::EnumUint {
                    node::ENUM_UINT
                } else {
                    node::UINT
                });
                let held = value.as_uint().expect("a `Uint` payload carries one");
                self.put(&held.to_le_bytes());
            }
            Some(Tag::Float) => {
                self.put_byte(node::FLOAT);
                let held = value.as_float().expect("a `Float` carries one");
                self.put(&held.to_bits().to_le_bytes());
            }
            Some(Tag::Decimal) => {
                self.put_byte(node::DECIMAL);
                let held = value.as_decimal().expect("a `Decimal` carries one");
                self.put(&held.to_bits().to_le_bytes());
            }
            _ => self.put_byte(node::NULL),
        }
        0
    }

    fn text(&mut self, tag: Tag, text: &[u8], _adopted: Option<Value>) -> usize {
        self.put_byte(if tag == Tag::Bytes {
            node::BYTES
        } else {
            node::STR
        });
        self.blob(text);
        0
    }

    fn backref(&mut self, seen: &usize) -> usize {
        self.put_byte(node::BACKREF);
        self.varint(length(*seen));
        *seen
    }

    fn open_array(&mut self, keys: &[SlotKey], _adopted: Option<Value>) -> usize {
        self.put_byte(node::ARRAY);
        self.varint(length(keys.len()));
        for key in keys {
            self.key(key);
        }
        0
    }

    fn open_object(&mut self, class: &ClassDesc, _adopted: Option<Value>) -> usize {
        self.put_byte(node::OBJECT);
        self.blob(class.name().as_bytes());
        let written = written_slots(class);
        self.varint(length(written.clone().count()));
        // Every declared property's name, *before* any of their values — which
        // is what lets a decode check `rule:classes/serialize-is-a-closed-format`'s
        // "recorded property set does not
        // exactly match the target class's current declarations" before
        // it builds anything at all. A revocable class's hidden slot is not a
        // property, so it has no name here and no node below.
        for index in written {
            self.blob(class.field_name(index).unwrap_or_default().as_bytes());
        }
        let id = self.objects;
        self.objects += 1;
        id
    }

    fn close_entry(
        &mut self,
        _holder: &usize,
        _index: usize,
        _key: Option<&SlotKey>,
        _child: usize,
    ) {
        // The child appended itself in walk order, so there is nothing to join.
    }

    fn reach(&mut self, depth: u32) {
        self.deepest = self.deepest.max(depth);
    }

    fn leaves_out(&mut self, array: *mut crate::ArrayHeader, depth: u32) -> bool {
        let Some(below) = self.walked.get(&array) else {
            return false;
        };
        let deepest = depth.saturating_add(*below);
        if deepest > MAX_DEPTH {
            return false;
        }
        self.reach(deepest);
        true
    }

    fn enter_array(&mut self, depth: u32) -> u32 {
        std::mem::replace(&mut self.deepest, depth)
    }

    fn close_array(&mut self, array: *mut crate::ArrayHeader, depth: u32, outer: u32) {
        if self.out.stopped() == Some(Stopped::Over) {
            if affords_insert(&self.walked) {
                self.walked
                    .insert(array, self.deepest.saturating_sub(depth));
            } else {
                self.refused = true;
            }
        }
        self.reach(outer);
    }

    fn discard(&mut self, _node: usize) {
        // A refusal throws the whole buffer away, so a half-written node in it
        // is never read.
    }

    /// Only a refused growth. A payload past the caller's limit still walks to
    /// its end, so a graph [`encode`] refuses is refused there too.
    fn stopped(&self) -> bool {
        self.refused || self.out.stopped() == Some(Stopped::Refused)
    }
}

/// The graph copy's externalizing carrier — `Core\Serialize::encode`'s whole body.
/// **Consumes one reference to `value`.**
///
/// # Errors
///
/// [`GraphError`], exactly as [`copy_graph_to`] does: the two carriers refuse the
/// same graphs because they share the walk that decides.
///
/// Also where the request's memory ceiling refused the buffer's growth. The
/// breach is recorded, so a `Core` member that fails with this error ends with
/// the memory limit's `FATAL` ([`crate::run_helper`]). It is an error and no
/// empty payload, because a caller may give the payload to another connection
/// or store it before the request's next poll.
pub fn encode(value: Value) -> Result<Vec<u8>, GraphError> {
    encode_within(value, usize::MAX)?.map_err(|_| refused_growth())
}

/// [`encode`], for a caller that keeps a payload of at most `limit` bytes.
/// **Consumes one reference to `value`.**
///
/// [`Stopped::Over`] is a payload longer than `limit`. The walk still runs to
/// its end, so a graph [`encode`] refuses is refused here too. Nothing past the
/// limit is written, and an array met again there is not walked again. The memory cache passes its size limit,
/// so a value it could never keep costs no copy of its bytes.
///
/// [`Stopped::Refused`] is a growth the request's memory ceiling refused. The
/// walk returned at that refusal, and the breach is recorded.
///
/// # Errors
///
/// [`GraphError`], exactly as [`encode`].
pub fn encode_within(value: Value, limit: usize) -> Result<Result<Vec<u8>, Stopped>, GraphError> {
    let mut carrier = Encode {
        out: ByteWriter::within(limit),
        objects: 0,
        walked: HashMap::new(),
        refused: false,
        deepest: 0,
    };
    carrier.out.put(MAGIC);
    carrier.out.put_byte(VERSION);
    let mut seen = Seen::new();
    if let Err(why) = walk(&mut carrier, value, &mut seen) {
        // The walk asks for its own lists and records, which the writer does not see.
        if carrier.stopped() || crate::budget::refused() {
            return Ok(Err(Stopped::Refused));
        }
        return Err(why);
    }
    Ok(carrier.out.finish())
}

// ============================================================================
// Reading the bytes back
// ============================================================================

/// The decoder: the byte carrier run backwards.
///
/// Not a [`Carrier`] — there is nothing to walk on the way in, since the
/// structure is the payload's rather than a live value's. What it *shares* with
/// the walk is the grammar above and the identity rule: objects have indices,
/// and an object is registered before its fields are read, which is what makes
/// a cycle decode rather than recurse.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    /// Every object built so far, by the index [`Encode::open_object`] gave it.
    objects: Vec<Value>,
    /// The receiving side, asked by name.
    receiving: &'a Receiving<'a>,
}

/// Every object the reader registered still holds the reference it was built
/// with, and the graph holds whatever it needs, so those references are
/// surplus. They are given up here, so a decode refused partway frees the
/// objects it built just as an accepted one does.
impl Drop for Reader<'_> {
    fn drop(&mut self) {
        for held in std::mem::take(&mut self.objects) {
            release(held);
        }
    }
}

/// The refusal every short read makes, one place rather than at each `?`.
fn truncated() -> GraphError {
    GraphError("the payload ends in the middle of a value".to_owned())
}

/// The fewest bytes an array's entry takes in a payload: an empty string key is
/// two, and a `null` is one.
const SMALLEST_ENTRY: usize = 3;

/// How many characters of a name that the payload chose an error quotes.
const QUOTED: usize = 200;

/// `name` for an error's text, cut after [`QUOTED`] characters, because the
/// payload chooses its length.
fn quoted(name: &str) -> Cow<'_, str> {
    match name.char_indices().nth(QUOTED) {
        Some((end, _)) => Cow::Owned(format!("{}…", &name[..end])),
        None => Cow::Borrowed(name),
    }
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u8, GraphError> {
        let byte = *self.bytes.get(self.at).ok_or_else(truncated)?;
        self.at += 1;
        Ok(byte)
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N], GraphError> {
        let end = self.at.checked_add(N).ok_or_else(truncated)?;
        let slice = self.bytes.get(self.at..end).ok_or_else(truncated)?;
        self.at = end;
        Ok(slice.try_into().expect("the slice is exactly N bytes long"))
    }

    fn varint(&mut self) -> Result<u64, GraphError> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(GraphError("a length runs past 64 bits".to_owned()))
    }

    /// The next length and its bytes, borrowed from the payload.
    fn blob(&mut self) -> Result<&'a [u8], GraphError> {
        let len = usize::try_from(self.varint()?).map_err(|_| truncated())?;
        let end = self.at.checked_add(len).ok_or_else(truncated)?;
        let slice = self.bytes.get(self.at..end).ok_or_else(truncated)?;
        self.at = end;
        Ok(slice)
    }

    /// A [`Self::blob`] that must be UTF-8. `what` names it in the refusal.
    fn utf8(&mut self, what: &str) -> Result<&'a str, GraphError> {
        std::str::from_utf8(self.blob()?).map_err(|_| GraphError(format!("{what} is not UTF-8")))
    }

    /// A `string`'s bytes, which must be UTF-8 because every typed read of a
    /// `string` takes them as text. A `bytes` node is read with [`Self::blob`].
    fn text(&mut self, what: &str) -> Result<NvsStr, GraphError> {
        Ok(NvsStr::new(self.utf8(what)?.as_bytes()))
    }

    fn key(&mut self) -> Result<SlotKey, GraphError> {
        match self.byte()? {
            0 => Ok(SlotKey::Index(i64::from_le_bytes(self.fixed::<8>()?))),
            1 => Ok(SlotKey::Str(self.text("an array key")?)),
            other => Err(GraphError(format!("{other} is not an array key shape"))),
        }
    }

    /// The payload's one value, and everything beneath it.
    ///
    /// The open arrays and objects are in a list on the heap and not in one
    /// native frame per level, for [`walk`]'s reason. **What it spends:** one
    /// [`Filling`] per open level, at most [`MAX_DEPTH`] and one more, until
    /// the decode ends.
    fn graph(&mut self) -> Result<Value, GraphError> {
        let mut open: Vec<Filling<'_>> = Vec::new();
        loop {
            let mut done = match self.node(level(open.len()))? {
                Node::Leaf(value) => Some(value),
                Node::Holder(holder) => {
                    open.push(holder);
                    None
                }
            };
            // Up to the nearest holder that has an entry left.
            loop {
                let Some(holder) = open.last_mut() else {
                    return Ok(done.expect("a decode with no open holder has finished its root"));
                };
                if let Some(child) = done.take() {
                    holder.put(child);
                }
                if !holder.is_full() {
                    break;
                }
                done = open.pop().map(Filling::close);
            }
        }
    }

    /// One node, without the entries of an array or an object.
    fn node<'c>(&mut self, depth: u32) -> Result<Node<'c>, GraphError> {
        if depth > MAX_DEPTH {
            return Err(GraphError(format!(
                "the payload nests deeper than the limit of {MAX_DEPTH}"
            )));
        }
        let leaf = match self.byte()? {
            node::NULL => Value::null(),
            node::BOOL => Value::bool(self.byte()? != 0),
            node::INT => Value::int(i64::from_le_bytes(self.fixed::<8>()?)),
            node::UINT => Value::uint(u64::from_le_bytes(self.fixed::<8>()?)),
            node::ENUM_INT => Value::enum_int(i64::from_le_bytes(self.fixed::<8>()?)),
            node::ENUM_UINT => Value::enum_uint(u64::from_le_bytes(self.fixed::<8>()?)),
            node::FLOAT => Value::float(f64::from_le_bytes(self.fixed::<8>()?)),
            node::DECIMAL => {
                let bits = u128::from_le_bytes(self.fixed::<16>()?);
                let held = Decimal::from_bits(bits)
                    .ok_or_else(|| GraphError("a `decimal` node is malformed".to_owned()))?;
                Value::decimal(held)
            }
            node::STR => {
                #[expect(
                    clippy::disallowed_methods,
                    reason = "`Reader::text` checks that the bytes are UTF-8"
                )]
                let text = Value::str(self.text("a `string` node")?);
                text
            }
            node::BYTES => Value::bytes(NvsStr::new(self.blob()?)),
            node::ARRAY => {
                let count = usize::try_from(self.varint()?).map_err(|_| truncated())?;
                // A larger count cannot be true, so no list is made for it.
                if count > (self.bytes.len() - self.at) / SMALLEST_ENTRY {
                    return Err(truncated());
                }
                if !affords(count.saturating_mul(size_of::<SlotKey>())) {
                    return Err(refused_growth());
                }
                let mut keys = Vec::with_capacity(count);
                for _ in 0..count {
                    keys.push(self.key()?);
                }
                return Ok(Node::Holder(Filling::Array {
                    array: NvsArray::try_new().ok_or_else(refused_growth)?,
                    keys: keys.into_iter(),
                }));
            }
            node::OBJECT => return self.object().map(Node::Holder),
            node::BACKREF => {
                let id = usize::try_from(self.varint()?).map_err(|_| truncated())?;
                let held = *self
                    .objects
                    .get(id)
                    .ok_or_else(|| GraphError("a back-reference names no object".to_owned()))?;
                retain(held);
                held
            }
            other => return Err(GraphError(format!("{other} is not a node shape"))),
        };
        Ok(Node::Leaf(leaf))
    }

    /// One object node, before its fields — `rule:classes/serialize-is-a-closed-format`'s refusals, every
    /// one of them made *before* a single field is read.
    ///
    /// The class is resolved and its property count compared before the
    /// recorded names are read, and each name is compared as it is read. So a
    /// payload that records many names is refused with none of them kept.
    fn object<'c>(&mut self) -> Result<Filling<'c>, GraphError> {
        let name = self.utf8("a class name")?;
        let count = self.varint()?;
        let desc = self.receiving.resolve(name).ok_or_else(|| {
            GraphError(format!(
                "`{}` is not a class this program declares or `Core` owns",
                quoted(name)
            ))
        })?;
        #[expect(
            unsafe_code,
            reason = "the resolver answers with a descriptor from the compiled \
                      unit's class table or from the process's leaked `Core` \
                      one, and both outlive this decode"
        )]
        let class: &'c ClassDesc = unsafe { &*desc };
        // Asked before the property comparison, so a refused class's layout is
        // never printed and nothing of it is built.
        refusable(class, Door::Bytes)?;
        let written = written_slots(class);
        let declares = written.clone().count();
        if length(declares) != count {
            return Err(GraphError(format!(
                "`{name}` declares {declares} properties and the payload records {count}"
            )));
        }
        for index in written {
            let held = self.utf8("a property name")?;
            let declared = class.field_name(index).unwrap_or_default();
            if declared != held {
                return Err(GraphError(format!(
                    "`{name}` declares `${declared}` where the payload records `${}`",
                    quoted(held)
                )));
            }
        }
        if !affords(instance_bytes(class.field_count()))
            || !affords_growth(
                self.objects.len(),
                self.objects.capacity(),
                1,
                size_of::<Value>(),
            )
        {
            return Err(refused_growth());
        }
        // Registered before its fields are read: that is what a cycle's
        // back-reference finds, and `rule:classes/graph-copy`'s "a cycle
        // terminates instead of recursing" on this side.
        #[expect(
            unsafe_code,
            reason = "the descriptor came from a class table that outlives every \
                      instance made from it — the unit's, or the leaked `Core` one"
        )]
        let object = unsafe { NvsObj::new(desc) };
        let value = Value::object(object);
        self.objects.push(value);
        Ok(Filling::Object {
            value,
            slot: written_from(class, 0),
            class,
        })
    }
}

/// What [`Reader::node`] read.
enum Node<'c> {
    /// A finished value, with a reference of its own.
    Leaf(Value),
    /// An array or an object, with its entries still to read.
    Holder(Filling<'c>),
}

/// An array or an object whose entries are not all read yet. One that a refusal
/// drops frees its array, and the reader's list frees each object.
enum Filling<'c> {
    Array {
        array: NvsArray,
        /// The keys of the entries still to read.
        keys: std::vec::IntoIter<SlotKey>,
    },
    Object {
        /// The object, borrowed from [`Reader::objects`].
        value: Value,
        class: &'c ClassDesc,
        /// The slot to read next. A revocable class's hidden slot keeps the
        /// `null` the object was made with: the payload has no node for it.
        slot: Option<usize>,
    },
}

impl Filling<'_> {
    fn is_full(&self) -> bool {
        match self {
            Self::Array { keys, .. } => keys.as_slice().is_empty(),
            Self::Object { slot, .. } => slot.is_none(),
        }
    }

    /// Writes `child`, whose reference it takes, as the next entry. A full
    /// holder is never given one, and would free it.
    fn put(&mut self, child: Value) {
        match self {
            Self::Array { array, keys } => match keys.next() {
                Some(SlotKey::Index(at)) => array.set_index(at, child),
                Some(SlotKey::Str(name)) => array.set(name, child),
                None => release(child),
            },
            Self::Object { value, class, slot } => match *slot {
                Some(index) => {
                    borrow_object(*value).set_field(index, child);
                    *slot = written_from(class, index + 1);
                }
                None => release(child),
            },
        }
    }

    /// The finished value, with a reference of its own.
    fn close(self) -> Value {
        match self {
            Self::Array { array, .. } => Value::array(array),
            Self::Object { value, .. } => {
                retain(value);
                value
            }
        }
    }
}

/// The first slot of `class` from `index` on that a payload writes.
fn written_from(class: &ClassDesc, index: usize) -> Option<usize> {
    (index..class.field_count()).find(|slot| !class.is_hidden_slot(*slot))
}

/// The slots of `class` a payload writes, in slot order: every slot but a
/// revocable class's hidden one.
fn written_slots(class: &ClassDesc) -> impl Iterator<Item = usize> + Clone + '_ {
    (0..class.field_count()).filter(|index| !class.is_hidden_slot(*index))
}

/// `rule:classes/serialize-is-a-closed-format`'s `Core\Serialize::decode`: the closed format read back, or a refusal.
///
/// `receiving` answers with the descriptor for a class name: the receiving
/// program's own classes first and the `Core` library's second. A context's is
/// [`crate::Ctx::receiving`].
///
/// # Errors
///
/// [`GraphError`] for a payload that is not this format, that nests past
/// [`MAX_DEPTH`], that names a class this program cannot resolve, whose
/// recorded property set is not the class's current one, whose `string` node
/// or array key is not UTF-8, or whose field value does not fit the field's
/// declared type. Nothing partially built is ever handed back.
///
/// Also where the request's memory ceiling refused a block of the graph. The
/// breach is recorded, as in [`encode`].
pub fn decode(bytes: &[u8], receiving: &Receiving<'_>) -> Result<Value, GraphError> {
    if bytes.len() < MAGIC.len() + 1 || &bytes[..MAGIC.len()] != MAGIC {
        return Err(GraphError(
            "the payload does not carry Novis's serialization marker".to_owned(),
        ));
    }
    let version = bytes[MAGIC.len()];
    if version != VERSION {
        return Err(GraphError(format!(
            "the payload is format version {version}, and this build reads {VERSION}"
        )));
    }
    let mut reader = Reader {
        bytes,
        at: MAGIC.len() + 1,
        objects: Vec::new(),
        receiving,
    };
    let value = reader.graph()?;
    // Each field is checked against its declared type once the whole graph is
    // built, because a back-reference can reach an object still being filled.
    // The check is the one an erased write makes, so a typed read never sees a
    // value of the wrong kind.
    let fields = reader
        .objects
        .iter()
        .try_for_each(|held| borrow_object(*held).check_fields());
    if let Err(refused) = fields {
        release(value);
        return Err(GraphError(refused));
    }
    if reader.at != bytes.len() {
        release(value);
        return Err(GraphError(
            "the payload carries bytes past the end of its value".to_owned(),
        ));
    }
    Ok(value)
}

// ============================================================================
// Borrowing, without taking the caller's reference
// ============================================================================

/// One more owner of `value`'s allocation, for the walk's own use.
fn retain(value: Value) {
    #[expect(
        unsafe_code,
        reason = "the caller holds a live reference for the length of the call, \
                  which is exactly `Value::retain`'s obligation"
    )]
    unsafe {
        value.retain();
    }
}

/// One fewer owner.
fn release(value: Value) {
    #[expect(
        unsafe_code,
        reason = "the walk consumed one reference to every value it is handed, \
                  and this is where that reference is given up"
    )]
    unsafe {
        value.release();
    }
}

/// `value`'s object, borrowed rather than adopted — the handle is forgotten on
/// the way out, so the caller's reference is untouched.
fn borrow_object(value: Value) -> std::mem::ManuallyDrop<NvsObj> {
    let ptr = value
        .obj_ptr()
        .expect("an `Object` value carries an object header");
    #[expect(
        unsafe_code,
        reason = "the caller holds a live reference to this allocation, and the \
                  handle is never dropped"
    )]
    let object = unsafe { NvsObj::from_raw(ptr) };
    std::mem::ManuallyDrop::new(object)
}

/// `value`'s array, borrowed the same way.
fn borrow_array(value: Value) -> std::mem::ManuallyDrop<NvsArray> {
    let ptr = value
        .array_ptr()
        .expect("an `Array` value carries an array header");
    #[expect(
        unsafe_code,
        reason = "the caller holds a live reference to this allocation, and the \
                  handle is forgotten rather than dropped"
    )]
    let array = unsafe { NvsArray::from_raw(ptr) };
    std::mem::ManuallyDrop::new(array)
}

/// A `usize` as the format's own width. Every one is a length or an index into
/// a payload already held in memory, so none can exceed `u64`.
fn length(value: usize) -> u64 {
    u64::try_from(value).expect("a length of a payload held in memory fits in `u64`")
}

/// `value`'s string, borrowed the same way.
fn borrow_str(value: Value) -> Option<std::mem::ManuallyDrop<NvsStr>> {
    let ptr = value.buffer_ptr()?;
    #[expect(
        unsafe_code,
        reason = "the caller holds a live reference to this allocation, and the \
                  handle is never dropped"
    )]
    let held = unsafe { NvsStr::from_raw(ptr) };
    Some(std::mem::ManuallyDrop::new(held))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::{ClassTable, MethodRow, SlotCheck};

    /// A table with one two-field class, `Node { value, next }` — enough to
    /// build sharing and a cycle, which are the two properties `rule:classes/graph-copy` states.
    fn table() -> ClassTable {
        let mut table = ClassTable::new();
        table.define("Node", &["value", "next"], &[]);
        table
    }

    /// A fresh `Node` with `value` set and `next` left null.
    fn node(table: &ClassTable, value: Value) -> Value {
        let id = table.id_of("Node").expect("the table defines `Node`");
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let object = unsafe { NvsObj::new(table.desc(id)) };
        object.set_field(0, value);
        Value::object(object)
    }

    /// The receiving side a decode is handed in these tests.
    fn resolver(table: &ClassTable) -> Receiving<'_> {
        Receiving::over(Some(table), None)
    }

    /// A live copy into a side that asks nothing, for the tests that are about
    /// the walk's refusals and not about the receiving side.
    fn copy_graph(value: Value) -> Result<Value, GraphError> {
        let mut seen = Seen::new();
        walk(&mut Live::into_side(None), value, &mut seen)
    }

    /// A payload naming `class` with `fields` recorded and each one `null`,
    /// written byte by byte, because `encode` writes no payload for a class it
    /// refuses.
    fn payload_naming(class: &str, fields: &[&str]) -> Vec<u8> {
        fn blob(out: &mut Vec<u8>, bytes: &[u8]) {
            out.push(u8::try_from(bytes.len()).expect("a test name is short"));
            out.extend_from_slice(bytes);
        }
        let mut out = MAGIC.to_vec();
        out.push(VERSION);
        out.push(node::OBJECT);
        blob(&mut out, class.as_bytes());
        out.push(u8::try_from(fields.len()).expect("a test class is small"));
        for field in fields {
            blob(&mut out, field.as_bytes());
        }
        out.extend(std::iter::repeat_n(node::NULL, fields.len()));
        out
    }

    thread_local! {
        /// One class of every kind [`refusable`] refuses, and one plain class,
        /// each with one property `x`. It is built once per thread and freed
        /// when the thread ends.
        static EVERY_KIND: Box<ClassTable> = {
            let mut table = ClassTable::new();
            let callable = table.define("{callable}", &["x"], &[]);
            table.set_callable(callable);
            table.define("Task$gen", &["x"], &[]);
            let handle = table.define(r"Core\IO\File", &["x"], &[]);
            table.set_host_handle(handle);
            table.define("main$fn0", &["x"], &[]);
            let wallet = table.define("Wallet", &["x"], &[]);
            table.set_secret_fields(wallet, vec![true]);
            table.define("Plain", &["x"], &[]);
            Box::new(table)
        };
    }

    /// This thread's [`EVERY_KIND`] table.
    #[expect(
        unsafe_code,
        reason = "the table lives until the thread ends, and every value made \
                  from it is released before the test returns"
    )]
    fn every_kind() -> &'static ClassTable {
        EVERY_KIND.with(|table| {
            let table: *const ClassTable = &raw const **table;
            unsafe { &*table }
        })
    }

    /// This thread's [`CORE`] table.
    #[expect(
        unsafe_code,
        reason = "the table lives until the thread ends, and every value made \
                  from it is released before the test returns"
    )]
    fn core_table() -> &'static ClassTable {
        CORE.with(|table| {
            let table: *const ClassTable = &raw const **table;
            unsafe { &*table }
        })
    }

    /// Decodes `bytes` with a reader this test can look into afterwards, and
    /// answers the refusal and how many objects the reader made.
    fn decode_counting(bytes: &[u8], table: &ClassTable) -> (Result<Value, GraphError>, usize) {
        let resolve = resolver(table);
        let mut reader = Reader {
            bytes,
            at: MAGIC.len() + 1,
            objects: Vec::new(),
            receiving: &resolve,
        };
        let result = reader.graph();
        let made = reader.objects.len();
        for held in reader.objects.drain(..) {
            release(held);
        }
        (result, made)
    }

    /// A class value lands as the receiving unit's own class of that name,
    /// and a class it does not declare gives the error an object of it gives.
    #[test]
    fn a_class_value_lands_as_the_receivers_class_of_that_name() {
        let mut sender = ClassTable::new();
        sender.define("Node", &["value", "next"], &[]);
        sender.define("Only", &["value"], &[]);
        let receiver = table();
        let into = Receiving::over(Some(&receiver), None);
        let node_id = sender.id_of("Node").expect("the sender defines `Node`");
        #[expect(unsafe_code, reason = "both tables outlive every value of this test")]
        let class_value = |desc: *const ClassDesc| unsafe { Value::class_desc(desc) };
        let mapped = copy_graph_to(class_value(sender.desc(node_id)), &into)
            .expect("a class both units declare crosses");
        let own = receiver.id_of("Node").expect("the receiver defines `Node`");
        assert_eq!(mapped.as_class_desc(), Some(receiver.desc(own)));

        let mut array = NvsArray::new();
        array.append(class_value(sender.desc(node_id)));
        let crossed =
            copy_graph_to(Value::array(array), &into).expect("an array of class values crosses");
        let entry = borrow_array(crossed).value_at(0).expect("one entry");
        assert_eq!(entry.as_class_desc(), Some(receiver.desc(own)));
        release(crossed);

        let only = sender.id_of("Only").expect("the sender defines `Only`");
        let refused = copy_graph_to(class_value(sender.desc(only)), &into)
            .expect_err("a class the receiver does not declare is refused");
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let object = Value::object(unsafe { NvsObj::new(sender.desc(only)) });
        let refused_object = copy_graph_to(object, &into).expect_err("so is an object of it");
        assert_eq!(refused.0, refused_object.0);
    }

    #[test]
    fn decode_refuses_every_class_encode_refuses() {
        let table = every_kind();
        for name in [
            "{callable}",
            "Task$gen",
            r"Core\IO\File",
            "main$fn0",
            "Wallet",
            "Plain",
        ] {
            let id = table.id_of(name).expect("the table defines it");
            #[expect(unsafe_code, reason = "the table outlives the object")]
            let instance = Value::object(unsafe { NvsObj::new(table.desc(id)) });
            let encoded = encode(instance).err().map(|why| why.0);
            let (decoded, made) = decode_counting(&payload_naming(name, &["x"]), table);
            let decoded = match decoded {
                Ok(value) => {
                    release(value);
                    None
                }
                Err(why) => Some(why.0),
            };
            assert_eq!(encoded, decoded, "{name}: the two directions disagree");
            if name == "Plain" {
                assert!(encoded.is_none(), "a plain class crosses");
            } else {
                assert!(encoded.is_some(), "{name} is refused");
                assert_eq!(made, 0, "{name}: a refused decode built an object");
            }
        }
    }

    /// A fresh instance of `name` in `table`, its one property left `null`.
    fn instance_of(table: &'static ClassTable, name: &str) -> Value {
        let id = table.id_of(name).expect("the table defines it");
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let object = unsafe { NvsObj::new(table.desc(id)) };
        Value::object(object)
    }

    /// What one door answers for an instance of `name`: the refusal's message,
    /// or `None` where the value crossed.
    type Driver = fn(&'static ClassTable, &str) -> Option<String>;

    /// The answer of a door that returns a value, which is released.
    fn answered(result: Result<Value, GraphError>) -> Option<String> {
        result.map(release).err().map(|why| why.0)
    }

    /// One driver for each public function of this module's shipped half.
    const DRIVERS: &[(&str, Driver)] = &[
        ("copy_graph_to", |table, name| {
            answered(copy_graph_to(instance_of(table, name), &resolver(table)))
        }),
        ("encode", |table, name| {
            encode(instance_of(table, name)).err().map(|why| why.0)
        }),
        ("encode_within", |table, name| {
            encode_within(instance_of(table, name), 1 << 20)
                .err()
                .map(|why| why.0)
        }),
        ("decode", |table, name| {
            answered(decode(&payload_naming(name, &["x"]), &resolver(table)))
        }),
    ];

    #[test]
    fn every_door_of_the_graph_module_refuses_the_same_classes() {
        let source = include_str!("graph.rs");
        let shipped = source
            .split("#[cfg(test)]\nmod tests")
            .next()
            .expect("the file has a shipped half");
        let doors: Vec<&str> = shipped
            .lines()
            .filter_map(|line| line.strip_prefix("pub fn "))
            .map(|rest| rest.split(['(', '<']).next().unwrap_or(rest))
            .collect();
        assert!(
            doors.contains(&"decode"),
            "the scan found the doors: {doors:?}"
        );
        for door in &doors {
            assert!(
                DRIVERS.iter().any(|(name, _)| name == door),
                "`graph::{door}` is a public door with no driver here, so nothing proves it \
                 refuses what the others refuse"
            );
        }
        let table = every_kind();
        for name in [
            "{callable}",
            "Task$gen",
            r"Core\IO\File",
            "main$fn0",
            "Wallet",
            "Plain",
        ] {
            let expected = encode(instance_of(table, name)).err().map(|why| why.0);
            assert_eq!(
                expected.is_none(),
                name == "Plain",
                "{name}: encode's answer"
            );
            for (door, drive) in DRIVERS {
                assert_eq!(
                    drive(table, name),
                    expected,
                    "`{door}` disagrees about {name}"
                );
            }
        }
    }

    thread_local! {
        /// This thread's stand-in for the process's `Core` table: one class
        /// marked `Core`. It is freed when the thread ends.
        static CORE: Box<ClassTable> = {
            let mut table = ClassTable::new();
            let id = table.define(r"Core\Sample", &["x"], &[]);
            table.set_core(id);
            Box::new(table)
        };
    }

    /// The `Core` resolver a context is wired with, over [`CORE`].
    fn core_lookup(name: &str) -> Option<*const ClassDesc> {
        CORE.with(|table| table.desc_of(name).map(std::ptr::from_ref))
    }

    #[test]
    fn a_core_value_crosses_a_live_boundary_into_any_program() {
        let core = core_table();
        let program = table();
        let elsewhere = table();
        for (what, into) in [
            (
                "a program's side",
                Receiving::over(Some(&program), Some(core_lookup)),
            ),
            (
                "a side with no program table",
                Receiving::over(None, Some(core_lookup)),
            ),
        ] {
            let value = instance_of(core, r"Core\Sample");
            borrow_object(value).set_field(0, Value::int(7));
            let crossed = copy_graph_to(value, &into).expect("a `Core` value crosses");
            let class = borrow_object(crossed).class();
            assert!(
                std::ptr::eq(class, core.desc_of(r"Core\Sample").expect("defined")),
                "{what}: the copy keeps the one `Core` descriptor"
            );
            assert_eq!(borrow_object(crossed).field(0).as_int(), Some(7), "{what}");
            release(crossed);

            let other = node(&elsewhere, Value::int(1));
            let Err(GraphError(why)) = copy_graph_to(other, &into) else {
                panic!("{what}: another program's `Node` crossed");
            };
            assert!(why.contains("`Node`"), "{what}: {why}");
        }
    }

    #[test]
    fn a_refused_class_is_refused_before_its_properties_are_compared() {
        let table = every_kind();
        let wrong = payload_naming(r"Core\IO\File", &["key", "mode", "extra"]);
        let Err(GraphError(why)) = decode(&wrong, &resolver(table)) else {
            panic!("a host-handle class decoded");
        };
        assert!(why.contains("holds a handle"), "{why}");
        assert!(
            !why.contains("declares"),
            "the class's layout is not printed: {why}"
        );
    }

    #[test]
    fn a_class_the_compiler_made_does_not_cross_and_a_shape_does() {
        let mut table = ClassTable::new();
        for name in ["Task$gen", "main$fn0", "main$fcc0", "$shape{n}"] {
            table.define(name, &["n"], &[]);
        }
        let table = &table;
        for name in ["Task$gen", "main$fn0", "main$fcc0"] {
            let id = table.id_of(name).expect("defined");
            #[expect(unsafe_code, reason = "the table outlives the object")]
            let instance = Value::object(unsafe { NvsObj::new(table.desc(id)) });
            retain(instance);
            assert!(
                copy_graph(instance).is_err(),
                "{name} crossed the live carrier"
            );
            assert!(encode(instance).is_err(), "{name} was encoded");
            assert!(
                decode(&payload_naming(name, &["n"]), &resolver(table)).is_err(),
                "{name} was decoded"
            );
        }
        let id = table.id_of("$shape{n}").expect("defined");
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let shape = Value::object(unsafe { NvsObj::new(table.desc(id)) });
        borrow_object(shape).set_field(0, Value::int(3));
        let bytes = encode(shape).expect("a shape is data");
        let back = decode(&bytes, &resolver(table)).expect("a shape decodes");
        assert_eq!(borrow_object(back).field(0).as_int(), Some(3));
        release(back);
    }

    /// `rule:classes/graph-copy`'s "one operation, two carriers", asserted where a second
    /// implementation would show: both carriers are asked the same questions
    /// over the same graphs and must **agree**, rather than each being right on
    /// its own line.
    #[test]
    fn the_boundary_copy_and_serialize_share_one_walk() {
        // A callable, built the way `refusable` recognizes one: the bit, not
        // the `invoke`.
        let mut callables = ClassTable::new();
        let id = callables.define("{callable}", &["arity"], &[]);
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            callables.set_methods(
                id,
                vec![MethodRow {
                    name: crate::callable::CALLABLE_INVOKE.into(),
                    code: std::ptr::dangling(),
                    arity: 0,
                    param_tags: 0,
                    param_names: Default::default(),
                    param_types: Default::default(),
                    public: true,
                    protected: false,
                    native: false,
                    param_classes: Default::default(),
                    param_checks: Default::default(),
                    is_static: false,
                    by_reference: false,
                    declaring: None,
                }],
            );
        }
        callables.set_callable(id);
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let callable = Value::object(unsafe { NvsObj::new(callables.desc(id)) });

        // A `secret` property, which the graph copy's walk refuses on the same pass.
        let mut wallets = ClassTable::new();
        let id = wallets.define("Wallet", &["key"], &[]);
        wallets.set_secret_fields(id, vec![true]);
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let wallet = Value::object(unsafe { NvsObj::new(wallets.desc(id)) });

        // A host handle, spelled the way `refusable` recognizes one: the bit,
        // not the `uint` slot the key sits in.
        let mut sockets = ClassTable::new();
        let id = sockets.define(r"Core\Http\Socket", &["held"], &[]);
        sockets.set_host_handle(id);
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let socket = Value::object(unsafe { NvsObj::new(sockets.desc(id)) });
        borrow_object(socket).set_field(0, Value::uint(3));

        for (what, subject, refused) in [
            ("a callable", callable, true),
            ("a secret property", wallet, true),
            ("a host handle", socket, true),
            ("an int", Value::int(7), false),
        ] {
            retain(subject);
            let live = copy_graph(subject).err().map(|why| why.0);
            retain(subject);
            let bytes = encode(subject).err().map(|why| why.0);
            assert_eq!(live.is_some(), refused, "{what} surprised the live carrier");
            assert_eq!(
                live, bytes,
                "{what} was refused differently by the two carriers, so they are \
                 not one walk"
            );
            release(subject);
        }
    }

    /// `rule:classes/graph-copy`'s refusal is about what a value *is*, so a class a program declared
    /// crosses both carriers however it spelled its method names — the
    /// [`ClassDesc::is_callable()`] bit is the whole test, and `invoke` is a
    /// name a program may use.
    #[test]
    fn a_class_declaring_invoke_is_not_a_callable() {
        let mut table = ClassTable::new();
        let id = table.define("Command", &["code"], &[]);
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(
                id,
                vec![MethodRow {
                    name: crate::callable::CALLABLE_INVOKE.into(),
                    code: std::ptr::dangling(),
                    arity: 0,
                    param_tags: 0,
                    param_names: Default::default(),
                    param_types: Default::default(),
                    public: true,
                    protected: false,
                    native: false,
                    param_classes: Default::default(),
                    param_checks: Default::default(),
                    is_static: false,
                    by_reference: false,
                    declaring: None,
                }],
            );
        }
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let command = Value::object(unsafe { NvsObj::new(table.desc(id)) });
        borrow_object(command).set_field(0, Value::int(7));

        retain(command);
        let copied = copy_graph(command).expect("a declared `invoke` is not a callable");
        assert_eq!(borrow_object(copied).field(0).as_int(), Some(7));
        release(copied);

        retain(command);
        let bytes = encode(command).expect("both carriers answer the same question");
        let back = decode(&bytes, &resolver(&table)).expect("and it decodes back");
        assert_eq!(borrow_object(back).field(0).as_int(), Some(7));
        release(back);
        release(command);
    }

    /// `rule:classes/graph-copy`'s third refusal, `rule:security/isolate-values-cross-by-copy`'s "an
    /// object holding a host handle is owned by this process": the mark is the
    /// class's bit, so the refusal names the class, and a `uint` slot on a
    /// class carrying no bit is an ordinary number that crosses.
    #[test]
    fn an_object_holding_a_host_handle_is_refused_by_name() {
        let mut table = ClassTable::new();
        let opened = table.define(r"Core\Db\Connection", &["handle", "name"], &[]);
        table.set_host_handle(opened);
        let counter = table.define("Counter", &["ticks"], &[]);

        #[expect(unsafe_code, reason = "the table outlives the object")]
        let connection = Value::object(unsafe { NvsObj::new(table.desc(opened)) });
        borrow_object(connection).set_field(0, Value::uint(1));
        retain(connection);
        let why = copy_graph(connection).expect_err("a held connection does not cross");
        assert!(
            why.0.contains(r"Core\Db\Connection"),
            "the refusal names the offending value's class: {}",
            why.0
        );
        release(connection);

        // The bit and nothing else: the same slot on a class nothing marked is
        // a number, and the walk has no reason to look at it twice.
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let ticks = Value::object(unsafe { NvsObj::new(table.desc(counter)) });
        borrow_object(ticks).set_field(0, Value::uint(1));
        retain(ticks);
        let copied = copy_graph(ticks).expect("an unmarked class crosses with its `uint` intact");
        assert_eq!(borrow_object(copied).field(0).as_uint(), Some(1));
        release(copied);
        release(ticks);
    }

    /// The live carrier's move: at refcount 1 the allocation is *reused*, which is the
    /// semantics rather than an optimisation — asserted by pointer, because
    /// nothing about the copy's contents could tell the two apart.
    #[test]
    fn a_refcount_one_value_moves_rather_than_copying() {
        let table = table();
        let unique = node(&table, Value::int(1));
        let before = unique.obj_ptr();
        let moved = copy_graph(unique).expect("an `int` field crosses");
        assert_eq!(moved.obj_ptr(), before, "a uniquely-owned node was rebuilt");

        // The other half of the bound: one more owner, and it is copied.
        retain(moved);
        let copied = copy_graph(moved).expect("an `int` field crosses");
        assert_ne!(copied.obj_ptr(), before, "a shared node was reused");
        assert_eq!(borrow_object(copied).field(0).as_int(), Some(1));
        release(copied);
        release(moved);
    }

    /// An array key that a compiled unit owns is copied, whether the array has
    /// one holder or two. A unit's string has no count, so a kept pointer would
    /// name freed memory once the sending unit is gone. A key with a count of
    /// its own keeps the move.
    #[test]
    fn a_key_of_the_sending_unit_never_crosses_by_its_address() {
        let mut unit = crate::descriptions::ImmortalArena::new();
        let literal = |unit: &mut crate::descriptions::ImmortalArena| {
            let held = borrow_str(unit.string("name")).expect("the arena answers a string");
            NvsStr::clone(&held)
        };
        let key_of = |array: Value| match borrow_array(array).slot_key(0) {
            Some(SlotKey::Str(key)) => key,
            other => panic!("the entry has a string key, not {other:?}"),
        };
        for shared in [false, true] {
            let mut array = NvsArray::new();
            array.set(literal(&mut unit), Value::int(1));
            let array = Value::array(array);
            assert_eq!(key_of(array).refcount(), crate::string::IMMORTAL_REFCOUNT);
            if shared {
                retain(array);
            }
            let copied = copy_graph(array).expect("an array of an `int` crosses");
            let key = key_of(copied);
            assert_ne!(
                key.refcount(),
                crate::string::IMMORTAL_REFCOUNT,
                "the copy names the sender's own key (shared: {shared})"
            );
            assert_eq!(key.as_bytes(), b"name");
            assert_eq!(
                borrow_array(copied)
                    .get(b"name")
                    .and_then(|held| held.as_int()),
                Some(1)
            );
            drop(key);
            release(copied);
            if shared {
                release(array);
            }
        }

        let mut array = NvsArray::new();
        array.set(NvsStr::new(b"name"), Value::int(1));
        let array = Value::array(array);
        let before = array.array_ptr();
        let moved = copy_graph(array).expect("an array of an `int` crosses");
        assert_eq!(moved.array_ptr(), before, "a sole array was rebuilt");
        release(moved);
    }

    /// `rule:classes/graph-copy`'s cycle rule, from both carriers: the walk terminates, and what
    /// comes back is cyclic in the same place rather than unrolled or cut.
    #[test]
    fn a_cyclic_value_crosses_without_hanging() {
        let table = table();
        let ring = node(&table, Value::int(1));
        // `$ring->next = $ring`, which is where a naive walk never returns.
        retain(ring);
        borrow_object(ring).set_field(1, ring);

        retain(ring);
        let copy = copy_graph(ring).expect("a cycle crosses");
        assert_ne!(copy.obj_ptr(), ring.obj_ptr(), "refcount 2 is not a move");
        assert_eq!(
            borrow_object(copy).field(1).obj_ptr(),
            copy.obj_ptr(),
            "the copy's cycle closes somewhere else"
        );

        retain(ring);
        let bytes = encode(ring).expect("a cycle encodes");
        let back = decode(&bytes, &resolver(&table)).expect("a cycle decodes");
        assert_eq!(
            borrow_object(back).field(1).obj_ptr(),
            back.obj_ptr(),
            "the decoded cycle closes somewhere else"
        );
        assert_eq!(borrow_object(back).field(0).as_int(), Some(1));

        // Each ring holds itself, which is the leak a refcount cannot see; the
        // field is cleared so these fixtures do not become one.
        for held in [back, copy, ring] {
            borrow_object(held).set_field(1, Value::null());
            release(held);
        }
    }

    /// The encoder asks the request's ceiling before its buffer grows, so a
    /// payload past the ceiling is never written. One string held many times
    /// costs its bytes once in the graph and once per copy in the payload,
    /// which is how a small program asked for ten gigabytes.
    #[test]
    fn an_encode_past_the_ceiling_writes_nothing_and_reports_the_breach() {
        let table = table();
        let text = Value::text(&"x".repeat(64 << 10));
        let mut head = Value::null();
        for _ in 0..64 {
            retain(text);
            let link = node(&table, text);
            borrow_object(link).set_field(1, head);
            head = link;
        }
        release(text);

        let mut ctx = crate::Ctx::new(crate::OutputSink::Buffer(Vec::new()));
        ctx.set_memory_limit(1 << 20);
        assert_eq!(
            encode(head).map(|bytes| bytes.len()),
            Err(refused_growth()),
            "a payload of four times the ceiling was written"
        );
        assert!(
            ctx.over_memory_limit(),
            "the refused growth recorded no breach"
        );
    }

    /// Each block whose size or count the payload chooses is asked of the
    /// request's ceiling before it is made: the key list of an array, each array
    /// and each object, and the list of the objects. A class name and the
    /// property names of a payload are compared where they are, with no copy.
    #[cfg_attr(miri, ignore = "it decodes megabytes under many limits")]
    #[test]
    fn a_decode_stops_at_the_memory_limit() {
        fn varint(out: &mut Vec<u8>, mut value: usize) {
            while value >= 0x80 {
                out.push(u8::try_from(value & 0x7f).expect("seven bits fit") | 0x80);
                value >>= 7;
            }
            out.push(u8::try_from(value).expect("seven bits fit"));
        }
        // A list of `count` copies of `entry`.
        fn list(count: usize, entry: &[u8]) -> Vec<u8> {
            let mut out = vec![node::ARRAY];
            varint(&mut out, count);
            for index in 0..count {
                out.push(0);
                out.extend_from_slice(&i64::try_from(index).expect("small").to_le_bytes());
            }
            for _ in 0..count {
                out.extend_from_slice(entry);
            }
            out
        }
        let headed = |body: &[u8]| [&MAGIC[..], &[VERSION], body].concat();

        let mut table = table();
        table.define("E", &[] as &[&str], &[]);
        let resolve = resolver(&table);

        // Lists of 1,024 entries keep the store that an array moves out of
        // small, because a growing array does not ask for its old store.
        let objects = list(128, &list(1 << 10, &[node::OBJECT, 1, b'E', 0]));
        let arrays = list(128, &list(1 << 10, &[node::ARRAY, 0]));
        let mut names = vec![node::OBJECT, 4];
        names.extend_from_slice(b"Node");
        varint(&mut names, 1 << 20);
        names.resize(names.len() + (1 << 20), 0);
        let mut class = vec![node::OBJECT];
        varint(&mut class, 3 << 20);
        class.resize(class.len() + (3 << 20), b'x');
        let mut keys = vec![node::ARRAY];
        varint(&mut keys, 1 << 20);
        keys.extend(std::iter::repeat_n([1, 0], 1 << 20).flatten());
        keys.resize(keys.len() + (1 << 20), node::NULL);

        let past = [
            ("objects", objects),
            ("arrays", arrays),
            ("property names", names),
            ("a class name", class),
            ("keys", keys),
        ]
        .map(|(what, body)| {
            let payload = headed(&body);
            let mut most = 0;
            for limit in (1..=16).map(|step: usize| step << 20) {
                let mut ctx = crate::Ctx::new(crate::OutputSink::Buffer(Vec::new()));
                ctx.set_memory_limit(limit);
                if let Ok(value) = decode(&payload, &resolve) {
                    release(value);
                }
                most = most.max(ctx.memory_peak().saturating_sub(limit));
            }
            (what, most)
        });
        assert!(
            past.iter().all(|(_, most)| *most < 256 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// The walk keeps the entries of each open array and one record per object,
    /// and an encode past its limit one per array. Each is asked for before it
    /// is made, and so is the copy of a key.
    #[test]
    #[cfg_attr(miri, ignore = "it copies many megabytes")]
    fn a_copy_and_an_encode_stop_at_the_memory_limit() {
        let mut table = table();
        table.define("E", &[] as &[&str], &[]);
        let id = table.id_of("E").expect("the table defines `E`");
        let object = || {
            #[expect(unsafe_code, reason = "the table outlives the object")]
            let object = unsafe { NvsObj::new(table.desc(id)) };
            Value::object(object)
        };
        let list = |count: usize, item: &dyn Fn() -> Value| {
            let mut list = NvsArray::new();
            for _ in 0..count {
                list.append(item());
            }
            Value::array(list)
        };
        let mut keyed = NvsArray::new();
        keyed.set(NvsStr::new("k".repeat(6 << 20).as_bytes()), Value::null());
        let graphs = [
            ("one long list", list(1 << 20, &|| Value::int(1))),
            // Lists of 1,024 entries keep the store that an array moves out of small.
            ("objects", list(256, &|| list(1 << 10, &object))),
            (
                "arrays",
                list(256, &|| list(1 << 10, &|| Value::array(NvsArray::new()))),
            ),
            ("a long key", Value::array(keyed)),
        ];
        type Crossing = (&'static str, fn(Value));
        let doors: [Crossing; 3] = [
            ("copy", |value| {
                if let Ok(copied) = copy_graph(value) {
                    release(copied);
                }
            }),
            ("encode", |value| drop(encode(value))),
            ("encode past its limit", |value| {
                drop(encode_within(value, 1 << 10));
            }),
        ];
        let mut past = Vec::new();
        for (what, value) in graphs {
            for (door, cross) in doors {
                let mut most = 0;
                for limit in (1..=16).step_by(3).map(|step: usize| step << 20) {
                    let mut ctx = crate::Ctx::new(crate::OutputSink::Buffer(Vec::new()));
                    ctx.set_memory_limit(limit);
                    retain(value);
                    cross(value);
                    most = most.max(ctx.memory_peak().saturating_sub(limit));
                }
                past.push((what, door, most));
            }
            release(value);
        }
        assert!(
            past.iter().all(|(_, _, most)| *most < 256 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// An error quotes the start of a name that the payload chose, and a short
    /// name whole.
    #[test]
    fn a_refused_payload_quotes_only_the_start_of_a_long_name() {
        assert_eq!(quoted("Node"), "Node");
        let long = "é".repeat(QUOTED + 1);
        assert_eq!(quoted(&long), format!("{}…", "é".repeat(QUOTED)));
    }

    /// An array holding one array twice, forty levels deep, is 2^40 strings
    /// to either carrier. The walk returns at the first refusal, so both
    /// copies end at the ceiling in a few visits past it, and this test ends.
    /// The ceiling is sixteen strings, so each walk is refused within its
    /// first few dozen of the 2^40 visits.
    #[test]
    fn a_doubling_graph_stops_both_carriers_at_the_first_refusal() {
        let piece = 1 << 12;
        let ceiling = 16 * piece;
        let mut top = Value::text(&"x".repeat(piece));
        for _ in 0..40 {
            let mut pair = NvsArray::new();
            retain(top);
            pair.append(top);
            pair.append(top);
            top = Value::array(pair);
        }

        // A context each, so the copy does not start with the encoding's
        // refusal already recorded.
        {
            let mut ctx = crate::Ctx::new(crate::OutputSink::Buffer(Vec::new()));
            ctx.set_memory_limit(ceiling);
            retain(top);
            assert!(
                matches!(encode_within(top, usize::MAX), Ok(Err(Stopped::Refused))),
                "the encoding of 2^40 strings was not refused"
            );
            assert!(ctx.over_memory_limit(), "the encoding recorded no breach");
        }
        {
            let mut ctx = crate::Ctx::new(crate::OutputSink::Buffer(Vec::new()));
            ctx.set_memory_limit(ceiling);
            assert!(!ctx.over_memory_limit(), "the copy began over its ceiling");
            retain(top);
            assert!(
                copy_graph(top).is_err(),
                "the copy of 2^40 strings was not refused"
            );
            assert!(ctx.over_memory_limit(), "the copy recorded no breach");
        }
        release(top);
    }

    /// A payload longer than the caller's limit is never written: the buffer
    /// stops at the limit, the result is `Stopped::Over`, and no breach is recorded,
    /// because the bytes past the limit were never asked for.
    #[test]
    fn an_encode_past_its_limit_gives_none_and_allocates_nothing_past_it() {
        let text = Value::text(&"x".repeat(4 << 20));
        retain(text);
        let mut ctx = crate::Ctx::new(crate::OutputSink::Buffer(Vec::new()));
        ctx.set_memory_limit(64 << 20);
        assert_eq!(
            encode_within(text, 64 << 10).expect("a string crosses any boundary"),
            Err(Stopped::Over),
            "a payload of 4 MiB fit a limit of 64 KiB"
        );
        assert!(
            !ctx.over_memory_limit(),
            "a payload stopped at its limit recorded a breach"
        );
        let short = Value::text("short");
        let kept = encode_within(short, 64 << 10)
            .expect("a string crosses any boundary")
            .expect("five bytes fit a limit of 64 KiB");
        assert_eq!(
            kept,
            encode(Value::text("short")).expect("a string crosses")
        );
        release(text);
    }

    /// Past its limit an encode still looks for a refusal, and it walks each
    /// array once for that. Sixty levels with the level below in two places
    /// have 2^60 paths. A graph that nests too deep only through its second
    /// place is still refused.
    #[test]
    fn an_encode_past_its_limit_walks_a_shared_array_once() {
        let doubled = |levels: u32| {
            let mut value = crate::OwnedValue::from(NvsArray::new());
            for _ in 0..levels {
                let mut level = NvsArray::new();
                level.append(value.clone().into_raw());
                level.append(value.into_raw());
                value = crate::OwnedValue::from(level);
            }
            value
        };
        assert_eq!(
            encode_within(doubled(60).into_raw(), 1 << 10).expect("arrays cross any boundary"),
            Err(Stopped::Over),
        );

        let shared = doubled(60);
        let mut deep = shared.clone();
        for _ in 0..200 {
            let mut level = NvsArray::new();
            level.append(deep.into_raw());
            deep = crate::OwnedValue::from(level);
        }
        let mut both = NvsArray::new();
        both.append(shared.into_raw());
        both.append(deep.into_raw());
        let why = encode_within(crate::OwnedValue::from(both).into_raw(), 1 << 10)
            .expect_err("the second place is past the depth limit");
        assert!(why.0.contains("nests deeper"), "{}", why.0);
    }

    /// A graph at the depth limit goes through both carriers and the decoder on
    /// a stack with room for no frame per level, because a task may call with
    /// little of its stack left. One level more is an error there and leaves
    /// nothing behind.
    #[test]
    fn the_deepest_graph_is_copied_and_decoded_on_a_small_stack() {
        std::thread::Builder::new()
            .stack_size(96 << 10)
            .spawn(|| {
                let table = table();
                let resolve = resolver(&table);
                let mut ctx = crate::Ctx::new(crate::ctx::OutputSink::Sink);
                let current = crate::ctx::CurrentCtx::install(&mut ctx);
                // Objects and arrays in turn, with an `int` at `levels`.
                let nested = |levels: u32| {
                    let mut value = Value::int(7);
                    for level in 0..levels {
                        value = if level % 2 == 0 {
                            let object = node(&table, Value::null());
                            borrow_object(object).set_field(1, value);
                            object
                        } else {
                            let mut array = NvsArray::new();
                            array.append(value);
                            Value::array(array)
                        };
                    }
                    value
                };
                let depth_of = |value: Value| {
                    let (mut at, mut levels) = (value, 0);
                    loop {
                        at = match at.tag() {
                            Some(Tag::Object) => borrow_object(at).field(1),
                            Some(Tag::Array) => {
                                borrow_array(at).value_at(0).expect("one entry per level")
                            }
                            _ => return (levels, at.as_int()),
                        };
                        levels += 1;
                    }
                };

                let source = nested(MAX_DEPTH);
                retain(source);
                let copy = copy_graph(source).expect("the limit itself crosses");
                assert_eq!(depth_of(copy), (MAX_DEPTH, Some(7)));
                let bytes = encode(source).expect("the limit itself encodes");
                let back = decode(&bytes, &resolve).expect("the limit itself decodes");
                assert_eq!(depth_of(back), (MAX_DEPTH, Some(7)));
                release(copy);
                release(back);

                for refused in [
                    copy_graph(nested(MAX_DEPTH + 1)).err(),
                    encode(nested(MAX_DEPTH + 1)).err(),
                ] {
                    let why = refused.expect("one level past the limit");
                    assert!(why.0.contains("nests deeper"), "{}", why.0);
                }
                // One array node with one entry at index 0, over and over.
                let mut deep = MAGIC.to_vec();
                deep.push(VERSION);
                for _ in 0..=MAX_DEPTH {
                    deep.extend_from_slice(&[node::ARRAY, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
                }
                deep.push(node::NULL);
                let why = decode(&deep, &resolve).expect_err("one level past the limit");
                assert!(why.0.contains("nests deeper"), "{}", why.0);
                assert_eq!(ctx.live_objects(), 0, "an object was left behind");
                drop(current);
            })
            .expect("a thread")
            .join()
            .expect("no stack overflow");
    }

    /// `rule:classes/serialize-is-a-closed-format`: a payload that does not carry Novis's marker and
    /// version is refused outright — never best-effort parsed, never partially
    /// accepted.
    #[test]
    fn bytes_that_are_not_our_format_are_refused_whole() {
        let table = table();
        let resolve = resolver(&table);
        let good = encode(node(&table, Value::int(3))).expect("an `int` field crosses");
        let accepted = decode(&good, &resolve).expect("the fixture is our format");
        release(accepted);

        for (what, payload) in [
            ("an empty", Vec::new()),
            ("a PHP-format", b"a:1:{i:0;i:1;}".to_vec()),
            ("a truncated-magic", good[..3].to_vec()),
            ("a wrong-version", {
                let mut bent = good.clone();
                bent[MAGIC.len()] = VERSION + 1;
                bent
            }),
            ("a truncated-body", good[..good.len() - 1].to_vec()),
            ("a trailing-bytes", {
                let mut extra = good.clone();
                extra.push(node::NULL);
                extra
            }),
        ] {
            assert!(
                decode(&payload, &resolve).is_err(),
                "the {what} payload was accepted"
            );
        }
    }

    /// `rule:enums/representation`: a case keeps its enum tag through both
    /// carriers, so a case backed by `0` is still a case on the other side.
    #[test]
    fn an_enum_case_keeps_its_tag_through_both_carriers() {
        let resolve = Receiving::nothing();
        for (case, plain) in [
            (Value::enum_int(0), Value::int(0)),
            (Value::enum_int(-3), Value::int(-3)),
            (Value::enum_uint(0), Value::uint(0)),
            (Value::enum_uint(u64::MAX), Value::uint(u64::MAX)),
        ] {
            let copied = copy_graph(case).expect("a case crosses");
            assert_eq!(copied.exact_tag(), case.exact_tag(), "the live copy");
            assert_eq!(copied.bits(), case.bits(), "the live copy");

            let bytes = encode(case).expect("a case encodes");
            let back = decode(&bytes, &resolve).expect("a case decodes");
            assert_eq!(back.exact_tag(), case.exact_tag(), "the byte copy");
            assert_eq!(back.bits(), case.bits(), "the byte copy");

            let bytes = encode(plain).expect("an integer encodes");
            let back = decode(&bytes, &resolve).expect("an integer decodes");
            assert_eq!(back.exact_tag(), plain.exact_tag(), "a plain integer");
        }
    }

    /// A record a cache or a session store kept from a build before the enum
    /// node kinds existed still decodes, each integer as a plain integer. The
    /// bytes are written out by hand, so renumbering a node fails here.
    #[test]
    fn a_record_written_before_the_enum_nodes_decodes_as_before() {
        let resolve = Receiving::nothing();
        let mut int = b"NVS\x1b\x01\x02".to_vec();
        int.extend_from_slice(&(-3_i64).to_le_bytes());
        let back = decode(&int, &resolve).expect("an old `int` record decodes");
        assert_eq!(back.exact_tag(), Some(Tag::Int));
        assert_eq!(back.as_int(), Some(-3));

        let mut uint = b"NVS\x1b\x01\x03".to_vec();
        uint.extend_from_slice(&7_u64.to_le_bytes());
        let back = decode(&uint, &resolve).expect("an old `uint` record decodes");
        assert_eq!(back.exact_tag(), Some(Tag::Uint));
        assert_eq!(back.as_uint(), Some(7));

        // The new kinds, pinned the same way.
        let mut case = b"NVS\x1b\x01\x0b".to_vec();
        case.extend_from_slice(&0_i64.to_le_bytes());
        let back = decode(&case, &resolve).expect("an `int` case decodes");
        assert_eq!(back.exact_tag(), Some(Tag::EnumInt));
        let mut case = b"NVS\x1b\x01\x0c".to_vec();
        case.extend_from_slice(&0_u64.to_le_bytes());
        let back = decode(&case, &resolve).expect("a `uint` case decodes");
        assert_eq!(back.exact_tag(), Some(Tag::EnumUint));
    }

    /// `rule:classes/serialize-is-a-closed-format`: a recorded property set that is not the class's
    /// **current** one is refused naming the mismatch — never coerced, never
    /// filled with a type default, and refused before the object is built.
    #[test]
    fn a_class_whose_declared_properties_no_longer_match_is_refused_whole() {
        let written = {
            let table = table();
            encode(node(&table, Value::int(5))).expect("an `int` field crosses")
        };

        // The same class name, one property fewer — a build where `next` was
        // removed since the payload was written.
        let mut narrowed = ClassTable::new();
        narrowed.define("Node", &["value"], &[]);
        let why = decode(&written, &resolver(&narrowed)).expect_err("the shape changed");
        assert!(
            why.message().contains("declares 1 properties"),
            "the refusal did not name the mismatch: {why}"
        );

        // The same count, one property renamed — the case a length check alone
        // would accept.
        let mut renamed = ClassTable::new();
        renamed.define("Node", &["value", "tail"], &[]);
        let why = decode(&written, &resolver(&renamed)).expect_err("the shape changed");
        assert!(
            why.message().contains("`$tail`"),
            "the refusal did not name the mismatch: {why}"
        );

        // And the same rule's unresolvable class, on the same payload: a class the receiving
        // side cannot resolve at all.
        let empty = ClassTable::new();
        let why = decode(&written, &resolver(&empty)).expect_err("the class is gone");
        assert!(
            why.message().contains("`Node`"),
            "the refusal did not name the class: {why}"
        );
    }

    /// `rule:classes/serialize-is-a-closed-format`: a field value that does not
    /// fit the field's declared type is refused, whatever the bytes say. Each
    /// payload is written against a table that declares no types, which is
    /// what a forged payload looks like to the side that reads it.
    #[test]
    fn a_field_value_that_does_not_fit_its_declared_type_is_refused() {
        fn owners(typed: bool) -> ClassTable {
            let mut table = ClassTable::new();
            table.define("Dog", &["name"], &[]);
            table.define("Cat", &["name"], &[]);
            let id = table.define("Owner", &["count", "pet", "pets"], &[]);
            if typed {
                table.set_field_tags(
                    id,
                    vec![Some(Tag::Int), Some(Tag::Object), Some(Tag::Array)],
                );
                table.set_field_types(id, vec!["int".into(), "Dog".into(), "array<Dog>".into()]);
                table.set_field_classes(id, vec![None, Some(vec!["Dog".into()]), None]);
                table.set_field_checks(
                    id,
                    vec![
                        None,
                        None,
                        Some(SlotCheck::Array(Box::new(SlotCheck::Class("Dog".into())))),
                    ],
                );
            }
            table
        }
        let untyped = owners(false);
        let typed = owners(true);
        let make = |class: &str| {
            let id = untyped.id_of(class).expect("the table defines the class");
            #[expect(unsafe_code, reason = "the table outlives the object")]
            let object = unsafe { NvsObj::new(untyped.desc(id)) };
            Value::object(object)
        };
        let owner = |count: Value, pet: &str, element: &str| {
            let held = make("Owner");
            let mut pets = NvsArray::new();
            pets.set_index(0, make(element));
            borrow_object(held).set_field(0, count);
            borrow_object(held).set_field(1, make(pet));
            borrow_object(held).set_field(2, Value::array(pets));
            encode(held).expect("a class with no declared types encodes any value")
        };

        let fits = owner(Value::int(2), "Dog", "Dog");
        let back = decode(&fits, &resolver(&typed)).expect("every field fits its type");
        release(back);

        for (what, payload, named) in [
            (
                "a wrong scalar",
                owner(Value::text("two"), "Dog", "Dog"),
                "property `count` as `int`",
            ),
            (
                "an object of the wrong class",
                owner(Value::int(2), "Cat", "Dog"),
                "class `Cat`",
            ),
            (
                "an array with a wrong element",
                owner(Value::int(2), "Dog", "Cat"),
                "an array holding",
            ),
        ] {
            let why = decode(&payload, &resolver(&typed)).expect_err(what);
            assert!(
                why.message().contains(named),
                "{what} was refused as: {why}"
            );
        }
    }

    /// A property whose type is an enum takes only the enum's own case values, so bytes that
    /// somebody else wrote never become a case the program does not have.
    #[test]
    fn a_number_outside_the_enum_of_a_property_is_refused() {
        let ticket = |typed: bool| {
            let mut table = ClassTable::new();
            let id = table.define("Ticket", &["state"], &[]);
            if typed {
                table.set_field_tags(id, vec![Some(Tag::EnumUint)]);
                table.set_field_types(id, vec!["State".into()]);
                table.set_field_classes(id, vec![None]);
                table
                    .set_field_checks(id, vec![Some(SlotCheck::Values(Tag::EnumUint, vec![0, 1]))]);
            }
            (table, id)
        };
        let ((untyped, id), (typed, _)) = (ticket(false), ticket(true));
        let payload = |state: Value| {
            #[expect(unsafe_code, reason = "the table outlives the object")]
            let held = Value::object(unsafe { NvsObj::new(untyped.desc(id)) });
            borrow_object(held).set_field(0, state);
            encode(held).expect("a class with no declared types encodes any value")
        };

        let back = decode(&payload(Value::enum_uint(1)), &resolver(&typed)).expect("a case");
        release(back);
        for (what, state) in [
            ("a number no case has", Value::enum_uint(2)),
            ("a plain number", Value::uint(1)),
        ] {
            let why = decode(&payload(state), &resolver(&typed)).expect_err(what);
            assert!(
                why.message().contains("`state`"),
                "{what} was refused as: {why}"
            );
        }
    }

    /// A `string` node and a string array key must be UTF-8, because a typed
    /// read takes them as text. A `bytes` node with the same bytes decodes.
    #[test]
    fn a_string_that_is_not_utf8_is_refused_and_bytes_are_not() {
        let resolve = Receiving::nothing();
        let payload = |body: &[u8]| {
            let mut bytes = MAGIC.to_vec();
            bytes.push(VERSION);
            bytes.extend_from_slice(body);
            bytes
        };

        let why = decode(&payload(&[node::STR, 2, 0xff, 0xfe]), &resolve)
            .expect_err("a `string` node that is not UTF-8");
        assert!(why.message().contains("not UTF-8"), "refused as: {why}");

        let why = decode(
            &payload(&[node::ARRAY, 1, 1, 1, 0xff, node::NULL]),
            &resolve,
        )
        .expect_err("an array key that is not UTF-8");
        assert!(why.message().contains("an array key"), "refused as: {why}");

        let back = decode(&payload(&[node::BYTES, 2, 0xff, 0xfe]), &resolve)
            .expect("a `bytes` node is not text");
        assert_eq!(back.exact_tag(), Some(Tag::Bytes));
        release(back);
    }

    /// A payload refused while an object's fields are still being read frees
    /// every object the reader built before it stopped. The first payload is
    /// the fuzzer's: an array whose `Dog` ends before its `name`.
    #[test]
    fn a_payload_refused_partway_frees_every_object_it_built() {
        let mut table = ClassTable::new();
        table.define("Dog", &["name"], &[]);
        let resolve = resolver(&table);
        let mut ctx = crate::Ctx::new(crate::ctx::OutputSink::Sink);
        let current = crate::ctx::CurrentCtx::install(&mut ctx);

        let fuzzed: &[u8] = &[
            78, 86, 83, 27, 1, 8, 5, 1, 0, 0, 58, 0, 0, 2, 78, 0, 183, 86, 1, 0, 0, 0, 0, 0, 0, 4,
            0, 0, 0, 0, 0, 0, 0, 90, 90, 83, 27, 1, 9, 3, 68, 111, 103, 1, 4, 110, 97, 109, 101,
        ];
        // A `Dog` node whose one field, `name`, is not written yet.
        let dog = [&[node::OBJECT][..], b"\x03Dog\x01\x04name"].concat();
        let mut cut = MAGIC.to_vec();
        cut.push(VERSION);
        cut.extend_from_slice(&dog);
        let mut misshapen = cut.clone();
        misshapen.push(0xff);
        let mut nested = MAGIC.to_vec();
        nested.push(VERSION);
        nested.extend_from_slice(&dog);
        nested.extend_from_slice(&dog);

        for (what, payload) in [
            ("the fuzzer's", fuzzed),
            ("a cut-off object's", &cut[..]),
            ("a field of no node shape's", &misshapen[..]),
            ("a cut-off nested object's", &nested[..]),
        ] {
            assert!(
                decode(payload, &resolve).is_err(),
                "{what} payload was accepted"
            );
            assert_eq!(
                ctx.live_objects(),
                0,
                "{what} payload left an object behind"
            );
        }
        drop(current);
    }
}
