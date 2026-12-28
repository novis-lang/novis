//! The walk that turns a runtime value into `rule:errors/diagnostic-record`'s
//! record nodes — one walk, reached by every producer that has a value to show.
//!
//! # Why it is here rather than in `Core\Debug`
//!
//! `rule:errors/record-producers` names five producers and none of them
//! implements a format, which only holds while they share the *walk* as well as
//! the renderings. Two of them live on opposite sides of a crate edge:
//! `Core\Debug::dump` is a `Core` member in `nvs-stdlib`, and
//! [`crate::floor::uncaught`] is the engine floor, which runs where there is no
//! script left and so may depend on no `Core` class at all. A walk in
//! `nvs-stdlib` therefore cannot be the floor's, and a second walk beside it is
//! exactly the failure `rule:errors/record-transformations` exists to prevent:
//! redaction, substitution, elision and cycle detection decided twice are
//! decided differently the first time one of them changes.
//!
//! So the walk sits in the crate both producers already depend on, beside the
//! [`crate::graph`] copy it is shaped like — one traversal, several callers,
//! and no `match` on [`Tag`] anywhere else.
//!
//! # What it decides, and what it does not
//!
//! Every one of `rule:errors/record-transformations`'s four transformations is
//! the *model*'s, not this module's: control bytes and bidi are
//! [`Rendered`]'s constructor, elision is an [`Elision`] node, and a cycle is a
//! [`Node::Cycle`]. What this walk decides is the two things only a runtime
//! value can answer — which node kind a tag denotes, and which property is
//! `secret` — and it applies the caps it was given rather than choosing them.
//!
//! It reads that node kind off a [`Tag`] and off nothing else, which fixes one
//! bound: **an enum case walks to its backing integer.** `rule:types/conversion`
//! gives an enum no tag of its own — a case *is* an `int` by the time it is a
//! [`Value`] — so one arriving through `mixed` is a `Scalar` int and shows the
//! number it is rather than the case it was written as. [`Node::EnumCase`] is
//! the model's kind for a producer that holds the static type and therefore
//! knows which enum a number came from; recovering it from a walk would want
//! the tag roster to tell an enum apart, which is the representation
//! `rule:types/conversion` declines to spend.
//!
//! A declared property is the only place this walk can *see* the qualifier:
//! [`ClassDesc::field_is_secret`] is a fact the class carries at run time, and
//! `rule:errors/record-transformations`'s redaction row turns it into a
//! [`Node::Redacted`] wherever the walk reaches it, a nested object's property
//! included. Everywhere else the bit is a **static** one, erased before a
//! [`Value`] exists — an `array<secret string>`'s element arrives here as a
//! plain string — so confidentiality outside a property is answered in front
//! of this walk and not inside it. Two rules do that, and the second is what
//! keeps the first honest: `rule:security/secret-sinks-refuse` refuses an
//! argument carrying a `secret` *anywhere* in it at every producer that takes
//! a value, and `rule:security/secret-qualifier`'s container axis refuses the
//! write that would put one into an array element or a shape field whose own
//! type does not carry the qualifier
//! (`nvs_types::expr::quals::reject_secret_into_container`), so a credential
//! cannot be laundered into a container one statement before the call.
//!
//! # What it spends
//!
//! One node per value reached, bounded by [`Caps`], plus one recursion frame
//! and one entry of [`Walk`] per level of nesting. All of it is released with the
//! record it built, so nothing here grows with records written.

use nvs_render::{Caps, Elision, Node, Rendered, Scalar};

use crate::array::NvsArray;
use crate::object::{ClassDesc, NvsObj, ObjHeader};
use crate::value::{Tag, Value};

/// One value as a node, under the default [`Caps`].
///
/// The entry point every producer uses: `Core\Debug::dump`'s one node per
/// argument, `Core\Log::write`'s `fields` bag, and the throw's own declared
/// properties in [`crate::floor::uncaught`] — so a value written as a log field
/// and the same value dumped are the same node, with the record's
/// transformations applied once and in one place.
#[must_use]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
pub fn node(value: Value) -> Node {
    let caps = Caps::default();
    node_of(value, &caps, 0, &mut Walk::new(&caps))
}

/// One node per entry of the array `values`, or `None` where it is no array:
/// the nodes of a record with several values, such as `Core\Debug::dump`'s.
///
/// The values share one [`Caps::nodes`], because they are one record. Each
/// value adds one to it, so a scalar is shown however many come before it.
#[must_use]
pub fn nodes(values: Value) -> Option<Vec<Node>> {
    let caps = Caps::default();
    let array = borrowed(values.array_ptr()?);
    let mut walk = Walk::new(&caps);
    if !walk.affords(array.count().saturating_mul(size_of::<Node>())) {
        return Some(Vec::new());
    }
    let mut nodes = Vec::with_capacity(array.count());
    let mut from = 0usize;
    while let Some(slot) = array.next_slot(from) {
        if walk.over {
            break;
        }
        from = slot + 1;
        walk.left = walk.left.saturating_add(1);
        nodes.push(node_of(
            array.value_at(slot).unwrap_or_else(Value::null),
            &caps,
            0,
            &mut walk,
        ));
    }
    Some(nodes)
}

/// What [`property`] and [`element`] read.
#[derive(Clone, Copy, Debug)]
pub enum Read {
    /// The value, borrowed from its container: it is not retained.
    Value(Value),
    /// A `secret` property, whose value is not read.
    Secret,
    /// No such property or element, or a container of another type.
    Missing,
}

/// The declared property `name` of `value`, read without running any code. A debugger's
/// breakpoint condition reads properties this way. A `secret` property is [`Read::Secret`], and
/// a callable's captures are not properties.
#[must_use]
pub fn property(value: Value, name: &str) -> Read {
    let Some(ptr) = value.obj_ptr() else {
        return Read::Missing;
    };
    #[expect(
        unsafe_code,
        reason = "the value owns a reference to a live allocation, so it is live \
                  for this borrow; the handle is never dropped, so the reference \
                  is not released twice"
    )]
    let object = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(ptr) });
    if object.class_name().contains("$fn") {
        return Read::Missing;
    }
    #[expect(
        unsafe_code,
        reason = "the descriptor is owned by the unit's class table, which \
                  outlives every instance of the class it describes"
    )]
    let desc: &ClassDesc = unsafe { &*object.class() };
    (0..object.field_count())
        .find(|&slot| desc.field_name(slot) == Some(name))
        .map_or(Read::Missing, |slot| {
            if desc.field_is_secret(slot) {
                Read::Secret
            } else {
                Read::Value(object.field(slot))
            }
        })
}

/// The key of an [`element`].
#[derive(Clone, Copy, Debug)]
pub enum Key<'a> {
    /// An `int` key.
    Index(i64),
    /// A `string` key, as its bytes.
    Name(&'a [u8]),
}

/// The element of the array `value` at `key`, read without running any code.
#[must_use]
pub fn element(value: Value, key: Key<'_>) -> Read {
    let Some(array) = value.as_array() else {
        return Read::Missing;
    };
    let found = match key {
        Key::Index(index) => array.get_index(index),
        Key::Name(name) => array.get(name),
    };
    found.map_or(Read::Missing, Read::Value)
}

/// What one walk keeps while it builds a record's nodes: the objects it is
/// inside, and how many nodes it may still make.
struct Walk {
    /// The objects this walk has already entered, so a graph that points back at
    /// one becomes a [`Node::Cycle`] rather than an infinite traversal.
    ///
    /// Keyed by the allocation's address, which is [`crate::identity`]'s own answer
    /// for an object (`rule:expressions/equality-semantics` lowers object equality
    /// to it) — so the id a `Cycle` names is an identity rather than a position,
    /// which is what lets the HTML rendering link the repeat.
    entered: Vec<usize>,
    /// How many more nodes the record takes, from [`Caps::nodes`]. An array or
    /// an object may be an entry of many others at no cost, so the depth and
    /// the entries of a value do not bound the paths through it.
    left: usize,
    /// Whether the request's memory limit refused a part of the record.
    over: bool,
}

impl Walk {
    /// A walk that has entered nothing and may make [`Caps::nodes`] nodes.
    fn new(caps: &Caps) -> Self {
        Self {
            entered: Vec::new(),
            left: caps.nodes,
            over: false,
        }
    }

    /// Whether the request can afford `bytes` for a part of the record. One
    /// text may be in many places of a value, so a record can be far larger
    /// than the value it shows.
    ///
    /// A refusal ends the walk: no node is left, so what is not read yet is
    /// [`Elision::Full`]. The breach is recorded, and the request stops at its
    /// next poll.
    fn affords(&mut self, bytes: usize) -> bool {
        if !self.over && !crate::budget::affords(bytes) {
            self.over = true;
            self.left = 0;
        }
        !self.over
    }

    /// `bytes` as the record's text, or an empty text where the request cannot
    /// afford it.
    ///
    /// Decoded lossily: text is UTF-8 by `rule:types/bytes`'s promise, so a run
    /// that is not came from outside the type system. Such a run is written up
    /// to three times as long.
    fn text(&mut self, bytes: &[u8]) -> Rendered {
        let decoded = match std::str::from_utf8(bytes) {
            Ok(text) => std::borrow::Cow::Borrowed(text),
            Err(_) if self.affords(bytes.len().saturating_mul(3)) => String::from_utf8_lossy(bytes),
            Err(_) => std::borrow::Cow::Borrowed(""),
        };
        let plan = nvs_render::text::plan(&decoded);
        if self.affords(plan.written_len()) {
            Rendered::of(&plan)
        } else {
            Rendered::new("")
        }
    }

    /// Takes `nodes` off what is left, and returns whether anything was left.
    fn spend(&mut self, nodes: usize) -> bool {
        let any = self.left > 0;
        self.left = self.left.saturating_sub(nodes);
        any
    }

    /// The record-local id of `address` if this walk is already inside it, or
    /// `None` having recorded it as entered.
    fn enter(&mut self, address: usize) -> Option<usize> {
        if let Some(index) = self.entered.iter().position(|seen| *seen == address) {
            return Some(index + 1);
        }
        self.entered.push(address);
        None
    }

    /// Leaves the object entered last — a *sibling* that repeats an object is
    /// not a cycle, only an ancestor is.
    fn leave(&mut self) {
        self.entered.pop();
    }

    /// The id the object entered last was given.
    fn depth(&self) -> usize {
        self.entered.len()
    }
}

/// One value as a node, at `depth` levels of container below the record's root.
fn node_of(value: Value, caps: &Caps, depth: usize, walk: &mut Walk) -> Node {
    if !walk.spend(1) {
        return Node::Elided(Elision::Full);
    }
    match value.tag() {
        None | Some(Tag::Null) | Some(Tag::Unset) => Node::Scalar(Scalar::Null),
        Some(Tag::Bool) => Node::Scalar(Scalar::Bool(value.as_bool() == Some(true))),
        Some(Tag::Int | Tag::EnumInt) => Node::Scalar(Scalar::Int(value.as_int().unwrap_or(0))),
        Some(Tag::Uint | Tag::EnumUint) => Node::Scalar(Scalar::Uint(value.as_uint().unwrap_or(0))),
        Some(Tag::Float) => Node::Scalar(Scalar::Float(value.as_float().unwrap_or(f64::NAN))),
        Some(Tag::Decimal) => Node::Scalar(Scalar::Decimal(
            value
                .as_decimal()
                .map_or_else(|| "0".to_owned(), |d| d.to_string()),
        )),
        Some(Tag::Str) => text_node(value.as_str_bytes().unwrap_or_default(), caps, walk),
        Some(Tag::Bytes) => bytes_node(value.as_bytes().unwrap_or_default(), caps, walk),
        // A class value is shown by the name of its class.
        Some(Tag::Class) => Node::Class {
            name: value.named_class().unwrap_or_default().to_owned(),
        },
        Some(Tag::Array) => array_node(value, caps, depth, walk),
        Some(Tag::Object) => object_node(value, caps, depth, walk),
    }
}

/// A `string`, cut at [`Caps::text`].
///
/// The bytes are decoded lossily rather than refused ([`Walk::text`]), because
/// a dump is exactly the tool a developer reaches for to see a value that is
/// not UTF-8.
fn text_node(bytes: &[u8], caps: &Caps, walk: &mut Walk) -> Node {
    if bytes.len() <= caps.text {
        return Node::Scalar(Scalar::Str {
            text: walk.text(bytes),
            bytes: bytes.len(),
        });
    }
    // Cut on a character boundary, so the kept prefix is still text.
    let end = text_end(bytes, caps.text);
    Node::Elided(Elision::Text {
        kept: walk.text(&bytes[..end]),
        cut: bytes.len() - end,
    })
}

/// The end of the longest start of `bytes` that is at most `most` bytes and
/// cuts no character.
pub(crate) fn text_end(bytes: &[u8], most: usize) -> usize {
    let mut end = most.min(bytes.len());
    while end > 0 && !is_char_boundary(bytes, end) {
        end -= 1;
    }
    end
}

/// Whether `index` starts a UTF-8 sequence in `bytes` —`str::is_char_boundary`
/// over a slice that is not yet known to be one.
fn is_char_boundary(bytes: &[u8], index: usize) -> bool {
    bytes
        .get(index)
        .is_none_or(|byte| byte & 0b1100_0000 != 0b1000_0000)
}

/// A `bytes` value, cut at [`Caps::text`]. The record's substitution does not
/// apply: it is a transformation of *text*, and these are not.
fn bytes_node(bytes: &[u8], caps: &Caps, walk: &mut Walk) -> Node {
    if bytes.len() <= caps.text {
        if !walk.affords(bytes.len()) {
            return Node::Elided(Elision::Full);
        }
        return Node::Scalar(Scalar::Bytes(bytes.to_vec()));
    }
    Node::Elided(Elision::Entries {
        total: bytes.len(),
        cut: bytes.len() - caps.text,
    })
}

/// How many entries a walk reads without showing them for the price of one node
/// of [`Caps::nodes`].
const SCANNED_PER_NODE: usize = 1024;

/// An `array`, as `rule:errors/diagnostic-record`'s Sequence or Map.
///
/// The two shapes are one runtime type, so which one this is is decided from
/// the keys: an array whose keys are `"0"`, `"1"`, … in order is the list shape
/// and renders by position, and anything else renders by key. That is the same
/// reading `Core\Json::encode` already makes of the same value, so a dump and
/// an encode do not disagree about what an array *is*.
///
/// Every key says which shape it is, so the keys past the kept entries are read
/// too, until one is no position. [`SCANNED_PER_NODE`] of them count as a node,
/// and so does each [`Caps::text`] bytes of a kept key: a record that meets one
/// large array in many places reads it a bounded number of times.
fn array_node(value: Value, caps: &Caps, depth: usize, walk: &mut Walk) -> Node {
    let Some(ptr) = value.array_ptr() else {
        return Node::Scalar(Scalar::Null);
    };
    if depth >= caps.depth {
        return Node::Elided(Elision::Depth);
    }
    let array = borrowed(ptr);
    let total = array.count();
    let packed = array.is_packed_list();
    let mut entries = Vec::new();
    let mut is_list = true;
    let mut index = 0usize;
    let mut from = 0usize;
    while let Some(slot) = array.next_slot(from) {
        from = slot + 1;
        let kept = index < caps.entries && walk.left > 0;
        if !kept && (packed || !is_list) {
            break;
        }
        let Some(key) = array.key_at(slot) else {
            continue;
        };
        if !packed && key.as_bytes() != index.to_string().as_bytes() {
            is_list = false;
        }
        index += 1;
        if !kept {
            continue;
        }
        walk.spend(key.as_bytes().len() / caps.text.max(1));
        let key = walk.text(key.as_bytes());
        if entries.len() == entries.capacity() {
            let room = entries.capacity().saturating_mul(2).max(4);
            if !walk.affords(room.saturating_mul(size_of::<(Rendered, Node)>())) {
                break;
            }
            entries.reserve_exact(room - entries.len());
        }
        let element = array
            .value_at(slot)
            .map_or(Node::Scalar(Scalar::Null), |element| {
                node_of(element, caps, depth + 1, walk)
            });
        entries.push((key, element));
    }
    walk.spend(index.saturating_sub(entries.len()) / SCANNED_PER_NODE);
    let cut = total.saturating_sub(entries.len());
    let mut node = if is_list {
        Node::Sequence(entries.into_iter().map(|(_, value)| value).collect())
    } else {
        Node::Map(entries)
    };
    if cut > 0 {
        node = append_cut(node, total, cut);
    }
    node
}

/// A borrowed handle on a live array: the value owns the reference, and
/// `ManuallyDrop` keeps this read free of refcount traffic.
///
/// `array` comes from an array value that the caller has, and the caller keeps
/// that value for as long as it uses the handle.
fn borrowed(array: *mut crate::array::ArrayHeader) -> std::mem::ManuallyDrop<NvsArray> {
    #[expect(
        unsafe_code,
        reason = "the pointer is of an array value the caller keeps while it \
                  uses the handle, and the handle is never dropped"
    )]
    std::mem::ManuallyDrop::new(unsafe { NvsArray::from_raw(array) })
}

/// Puts the [`Elision::Entries`] node after the entries that were kept, which
/// is where a reader expects to meet it.
fn append_cut(node: Node, total: usize, cut: usize) -> Node {
    let elided = Node::Elided(Elision::Entries { total, cut });
    match node {
        Node::Sequence(mut items) => {
            items.push(elided);
            Node::Sequence(items)
        }
        Node::Map(mut entries) => {
            entries.push((Rendered::new("…"), elided));
            Node::Map(entries)
        }
        other => other,
    }
}

/// A class instance, as `rule:errors/diagnostic-record`'s Object node — the
/// class name and its **declared** properties, per `rule:classes/no-debug-hook`.
///
/// Never a `toString` result and never a customization hook: a dump shows a
/// class's real declared properties and their real current values, with the
/// record's transformations and nothing else.
fn object_node(value: Value, caps: &Caps, depth: usize, walk: &mut Walk) -> Node {
    let Some(ptr) = value.obj_ptr() else {
        return Node::Scalar(Scalar::Null);
    };
    if let Some(id) = walk.enter(ptr as usize) {
        return Node::Cycle { id };
    }
    let node = object_body(value, ptr, caps, depth, walk);
    walk.leave();
    node
}

/// [`object_node`]'s body, split out so the [`Walk::leave`] above pairs with
/// its [`Walk::enter`] on every path this takes.
fn object_body(
    value: Value,
    ptr: *mut ObjHeader,
    caps: &Caps,
    depth: usize,
    walk: &mut Walk,
) -> Node {
    #[expect(
        unsafe_code,
        reason = "the value owns a reference to a live allocation, so it is live \
                  for this borrow; the handle is never dropped, so the reference \
                  is not released twice"
    )]
    let object = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(ptr) });
    let class = object.class_name().to_owned();
    let id = Some(walk.depth());

    // `rule:types/implicit-capture` gives a callable no user-visible state at
    // all — the fields are its captures, and a dump that showed them would be
    // showing an implementation. A synthesized callable class is named
    // `{owner}$fn{n}` by `nvs_types::expr::calls`, and `$` cannot appear in a
    // declared name (`rule:core-api/identifier-casing`), so the marker is
    // unambiguous.
    if class.contains("$fn") {
        let parameters = crate::callable_arity(value).unwrap_or(0);
        return Node::Callable { parameters };
    }
    if depth >= caps.depth {
        return Node::Elided(Elision::Depth);
    }

    #[expect(
        unsafe_code,
        reason = "the descriptor is owned by the unit's class table, which \
                  outlives every instance of the class it describes"
    )]
    let desc: &ClassDesc = unsafe { &*object.class() };
    // `rule:classes/revocable-objects`: a revoked object shows its class and
    // that it is revoked, and none of its properties. A dump does not throw.
    if desc.is_revocable() && crate::revoke::revoked_text(&value).is_some() {
        return Node::Object {
            class: format!("{class} (revoked)"),
            id,
            properties: Vec::new(),
        };
    }
    // A generator's slots are its parameters and local variables. They are no
    // properties, and no slot says which of them is `secret`.
    if class.ends_with("$gen") {
        return Node::Object {
            class,
            id,
            properties: Vec::new(),
        };
    }
    // A revocable class's hidden slot is not a property, so the dump starts
    // after it.
    let first = if desc.is_revocable() {
        crate::revoke::HIDDEN_SLOT + 1
    } else {
        0
    };
    Node::Object {
        class,
        id,
        properties: properties_of(value, &object, desc, caps, depth, walk, first),
    }
}

/// Every declared property from slot `first` on, as a named node — the shape an
/// [`Node::Object`] carries, and the one [`crate::floor::uncaught`] reads a
/// throw's own properties into.
///
/// `rule:errors/record-transformations`'s redaction row: the *declared* type
/// decides, so a `secret` value is never walked at all rather than walked and
/// then discarded — a `secret` object's own properties are not read, and a
/// `secret` string contributes no elision node saying how long it was.
fn properties_of(
    value: Value,
    object: &NvsObj,
    desc: &ClassDesc,
    caps: &Caps,
    depth: usize,
    walk: &mut Walk,
    first: usize,
) -> Vec<(String, Node)> {
    let room = object.field_count().saturating_sub(first);
    if !walk.affords(room.saturating_mul(size_of::<(String, Node)>())) {
        return Vec::new();
    }
    let mut properties = Vec::with_capacity(room);
    let keys_private = desc.store_keys_private(value);
    for slot in first..object.field_count() {
        // The added slot is no property, so a record does not show it.
        if desc.added_slot() == Some(slot) {
            continue;
        }
        let name = desc
            .field_name(slot)
            .map_or_else(|| slot.to_string(), ToOwned::to_owned);
        let node = if desc.field_is_secret(slot) {
            Node::Redacted
        } else if keys_private {
            store_node(object.field(slot), caps, depth + 1, walk)
        } else {
            node_of(object.field(slot), caps, depth + 1, walk)
        };
        properties.push((name, node));
    }
    properties
}

/// A slot of an instance whose store keys are the store's own
/// ([`ClassDesc::store_keys_private`]): an array is shown as the list of its
/// values, because its keys never leave it. Any other value is shown as it is.
fn store_node(value: Value, caps: &Caps, depth: usize, walk: &mut Walk) -> Node {
    let Some(ptr) = value.array_ptr() else {
        return node_of(value, caps, depth, walk);
    };
    #[expect(
        unsafe_code,
        reason = "the object holds a live reference to the array for the length \
                  of this call, and the handle is never dropped"
    )]
    let store = std::mem::ManuallyDrop::new(unsafe { crate::NvsArray::from_raw(ptr) });
    let mut listed = crate::NvsArray::new();
    let mut from = 0usize;
    while let Some(slot) = store.next_slot(from) {
        from = slot + 1;
        if let Some(entry) = store.value_at(slot) {
            #[expect(
                unsafe_code,
                reason = "the store owns the entry, so the list needs a \
                          reference of its own, which it releases when it drops"
            )]
            unsafe {
                entry.retain();
            }
            listed.append(entry);
        }
    }
    walk.spend(store.count() / SCANNED_PER_NODE);
    let listed = Value::array(listed);
    let node = node_of(listed, caps, depth, walk);
    #[expect(
        unsafe_code,
        reason = "the list was made above and is owned by this call alone"
    )]
    unsafe {
        listed.release();
    }
    node
}

/// The properties an object declares beyond its first `first` slots, walked
/// under the default caps — [`crate::floor::uncaught`]'s reader, for which the
/// first four slots are `Throwable`'s own and are the record's other parts.
#[must_use]
pub fn properties_past(value: Value, first: usize) -> Vec<(String, Node)> {
    let Some(ptr) = value.obj_ptr() else {
        return Vec::new();
    };
    #[expect(
        unsafe_code,
        reason = "the caller holds a live reference to the object for the length \
                  of this call, and the handle is never dropped"
    )]
    let object = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(ptr) });
    #[expect(
        unsafe_code,
        reason = "the descriptor is owned by the unit's class table, which \
                  outlives every instance of the class it describes"
    )]
    let desc: &ClassDesc = unsafe { &*object.class() };
    let caps = Caps::default();
    properties_of(value, &object, desc, &caps, 0, &mut Walk::new(&caps), first)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every scalar tag reaches the node kind that names its own Novis type,
    /// which is the whole reason the model tags them.
    #[test]
    fn a_scalar_becomes_its_own_node() {
        assert_eq!(node(Value::null()), Node::Scalar(Scalar::Null));
        assert_eq!(node(Value::bool(true)), Node::Scalar(Scalar::Bool(true)));
        assert_eq!(node(Value::int(-3)), Node::Scalar(Scalar::Int(-3)));
        assert_eq!(node(Value::uint(3)), Node::Scalar(Scalar::Uint(3)));
        assert_eq!(node(Value::float(0.5)), Node::Scalar(Scalar::Float(0.5)));
    }

    /// The record's substitution is the *model*'s, so a control byte in a
    /// walked string is already neutralized by the time any rendering sees it —
    /// the CWE-117 property, asserted at the walk.
    #[test]
    fn a_control_byte_is_substituted_on_the_way_into_the_record() {
        let caps = Caps::default();
        let node = text_node(b"a\rb", &caps, &mut Walk::new(&caps));
        let Node::Scalar(Scalar::Str { text, bytes }) = node else {
            panic!("a short string is a scalar node");
        };
        assert_eq!(text.as_str(), "a\u{240D}b");
        assert_eq!(bytes, 3);
    }

    /// A cut is a node, so every rendering shows the same cut — and the kept
    /// prefix stays valid text.
    #[test]
    fn an_over_long_string_is_cut_into_an_elision() {
        let caps = Caps {
            text: 4,
            ..Caps::default()
        };
        assert_eq!(
            text_node(b"abcdefg", &caps, &mut Walk::new(&caps)),
            Node::Elided(Elision::Text {
                kept: Rendered::new("abcd"),
                cut: 3
            })
        );
        // A multi-byte character straddling the cap is dropped whole rather
        // than halved.
        assert_eq!(
            text_node("abcé".as_bytes(), &caps, &mut Walk::new(&caps)),
            Node::Elided(Elision::Text {
                kept: Rendered::new("abc"),
                cut: 2
            })
        );
    }

    /// How many nodes `node` is, itself included.
    fn size(node: &Node) -> usize {
        1 + match node {
            Node::Sequence(items) => items.iter().map(size).sum(),
            Node::Map(entries) => entries.iter().map(|(_, node)| size(node)).sum(),
            Node::Object { properties, .. } => properties.iter().map(|(_, node)| size(node)).sum(),
            _ => 0,
        }
    }

    /// An array of eight levels, where each level has the one below it in a
    /// hundred places, has 100^8 paths. The record stops at its node cap, and a
    /// scalar after it in the same record is still shown.
    #[cfg_attr(miri, ignore = "it makes two records of 10,000 nodes")]
    #[test]
    fn a_value_whose_arrays_are_shared_makes_a_bounded_record() {
        let mut value = crate::OwnedValue::from(NvsArray::new());
        for _ in 0..8 {
            let mut level = NvsArray::new();
            for _ in 0..100 {
                level.append(value.clone().into_raw());
            }
            value = crate::OwnedValue::from(level);
        }
        let caps = Caps::default();
        // Each open level adds at most the node that names its cut.
        let most = caps.nodes + caps.depth + 1;
        assert!(size(&node(value.get())) <= most);

        let mut values = NvsArray::new();
        values.append(value.into_raw());
        values.append(Value::int(7));
        let values = crate::OwnedValue::from(values);
        let shown = nodes(values.get()).expect("an array has entries");
        assert!(shown.iter().map(size).sum::<usize>() <= most + 2);
        assert_eq!(shown.last(), Some(&Node::Scalar(Scalar::Int(7))));
    }

    /// The keys past the kept entries still say whether an array is a list,
    /// and a cut names the whole length in both forms.
    #[test]
    fn a_cut_array_is_a_list_only_where_every_key_is_its_position() {
        let mut list = NvsArray::new();
        for at in 0..150 {
            list.set(
                crate::NvsStr::new(at.to_string().as_bytes()),
                Value::int(at),
            );
        }
        let mut map = list.clone();
        map.set(crate::NvsStr::new(b"name"), Value::int(1));
        let cut = |total: usize| {
            Node::Elided(Elision::Entries {
                total,
                cut: total - 100,
            })
        };
        let (list, map) = (crate::OwnedValue::from(list), crate::OwnedValue::from(map));
        let Node::Sequence(items) = node(list.get()) else {
            panic!("every key is its position");
        };
        assert_eq!((items.len(), items.last()), (101, Some(&cut(150))));
        let Node::Map(entries) = node(map.get()) else {
            panic!("the last key is a name");
        };
        assert_eq!(entries.len(), 101);
        assert_eq!(entries.last().map(|(_, node)| node), Some(&cut(151)));
    }

    /// A record borrows the value it walks: every count is the same afterwards,
    /// also for the list it makes of a store whose keys are private.
    #[test]
    fn a_record_of_a_value_changes_no_reference_count() {
        let mut table = crate::object::ClassTable::new();
        let plain = table.define("Plain", &["items", "text"], &[]);
        let store = table.define("Store", &["items", "text"], &[]);
        table.set_keyed_stores(store, |_| {}, |_| true);
        for (class, private) in [(plain, false), (store, true)] {
            let text = crate::NvsStr::new(b"an entry long enough to be on the heap");
            let mut items = NvsArray::new();
            items.set(crate::NvsStr::new(b"its key"), Value::bytes(text.clone()));
            #[expect(unsafe_code, reason = "the table outlives the object")]
            // SAFETY: as the reason says.
            let object = unsafe { NvsObj::new(table.desc(class)) };
            object.set_field(0, Value::array(items.clone()));
            object.set_field(1, Value::bytes(text.clone()));
            let value = crate::OwnedValue::from(object.clone());

            let Node::Object { properties, .. } = node(value.get()) else {
                panic!("an object is an object node");
            };
            assert_eq!(
                matches!(properties[0].1, Node::Sequence(_)),
                private,
                "private keys are not shown"
            );
            assert_eq!(properties_past(value.get(), 1).len(), 1);
            assert!(matches!(property(value.get(), "items"), Read::Value(_)));
            assert!(matches!(property(value.get(), "none"), Read::Missing));

            assert_eq!(object.refcount(), 2);
            assert_eq!(items.refcount(), 2);
            assert_eq!(text.refcount(), 3);
            drop((value, object, items));
            assert_eq!(text.refcount(), 1, "each owner was freed once");
        }
    }
}
