//! Novis's class instance: one heap allocation, a four-word header, and the
//! object's fields inline behind it — plus the [`ClassDesc`] every instance
//! points back at.
//!
//! This is the representation `nvs_ir::ty::Ty::Object` lowers to. It
//! follows [`crate::string`]'s shape deliberately: one allocation, a
//! [`Cell`]-refcounted header, and the payload behind it at a fixed offset
//! compiled code computes rather than asks for.
//!
//! # Layout
//!
//! ```text
//! offset 0     offset 8      offset 16  offset 24  offset FIELDS_OFFSET
//! +----------+ +-----------+ +--------+ +--------+ +------------------------------+
//! | refcount | | *ClassDesc| | next   | | prev   | | field_count * 16-byte Values |
//! +----------+ +-----------+ +--------+ +--------+ +------------------------------+
//! ```
//!
//! Only the first two words are compiled code's: [`OBJ_REFCOUNT_OFFSET`] and
//! [`OBJ_CLASS_OFFSET`] are unchanged by the two behind them, and the field
//! slots move because [`FIELDS_OFFSET`] is the header's size rather than a
//! literal. A **debug** build adds a fifth word behind `prev`
//! ([`ObjHeader::owner`]) for the same reason, and it costs nothing anywhere
//! else: compiled code asks `nvs-codegen`, which asks this constant, so the two
//! profiles agree with themselves rather than with each other.
//!
//! ## Decision: a field slot is a whole 16-byte [`Value`]
//!
//! Not a native-width slot sized to the field's declared type. An `int` field
//! therefore costs 16 bytes rather than 8, and writing one stores a tag byte
//! nothing reads back.
//!
//! That is memory footprint spent on simplicity and on the behaviour the rules
//! state, which is the direction [AGENTS.md](/AGENTS.md)'s ordering permits:
//!
//! * **Releasing an object needs no per-field type table.** The sweep in
//!   [`release_graph`] branches on each slot's own tag. With unboxed slots it
//!   would have to walk a parallel `Vec<Ty>` on the [`ClassDesc`] — a second
//!   structure that must agree with the layout codegen emitted, i.e. exactly
//!   the "invariant every future contributor must remember" AGENTS.md's
//!   memory section names as the wrong trade.
//! * **`mixed` and `?T` fields need no special case.** They are already a
//!   tagged value; a uniform slot is the only representation that holds one
//!   without a second, boxed layout beside the first.
//! * **The read side pays nothing.** A field's static type is known
//!   (`rule:types/declaration`), so codegen
//!   loads the payload half directly and never checks the tag on a read. Only
//!   a write pays, and it pays one extra store.
//!
//! The cost is stated as AGENTS.md requires: **8 extra bytes per declared
//! property per live object**, charged to the request that allocated it.
//!
//! ## Decision: a subclass's slots follow its parent's
//!
//! A [`ClassDesc`]'s [`field_count`](ClassDesc::field_count) is the *total*
//! across the whole inheritance chain, and a class's own properties occupy the
//! slots after its parent's. So a slot index computed against a base class is
//! valid for every subclass — which is what lets `nvs_ir::InstKind::FieldGet`
//! keep naming the *declaring* class rather than the receiver's runtime one.
//!
//! # Decision: `ClassDesc` is opaque, and its address is the class identity
//!
//! Compiled code never reads a field of one. It passes the pointer to
//! [`nvs_object_new`] and [`nvs_object_is_class`], and those are the only
//! operations that exist. So the struct is an ordinary Rust type, not a
//! `#[repr(C)]` one, and `nvs-codegen` bakes each descriptor's address into
//! the code it emits as a constant — the normal JIT move, and the reason there
//! is no registry lookup on the allocation path.
//!
//! The descriptors themselves are owned by a [`ClassTable`], one per compiled
//! unit, which the unit must keep alive for as long as its code is callable.
//!
//! # Decision: the called class travels in the receiver slot, and a descriptor
//! carries a method table
//!
//! Late static binding (`new static()` through two levels of inheritance
//! returns the *called* class) needs two things: the called class at the
//! callee, and a way to find that class's own method from it.
//!
//! **The called class travels in argument slot 0.** Every lowered method
//! already has an implicit receiver there, and a static method has no `$this`
//! to put in it, so its caller fills it with the late-static-binding class: a
//! class value, [`crate::Tag::Class`] over the [`ClassDesc`] address, the one
//! encoding every class value has (`rule:types/class-reference`, *At run
//! time*). A sweep, a retain and a release treat that tag as they treat an
//! `int`, because a descriptor is never refcounted. Compiled code reads the
//! payload without consulting the tag, exactly as it already does for every
//! other statically-typed slot. So late static binding costs **no new parameter
//! and no second calling convention** at a call site that does not use it: the
//! store was always there, and its tag is one compare and one `select` on the
//! address being zero, the price the rule's *What it spends* names. Inside an *instance*
//! method the called class is the receiver's own, one load at
//! [`OBJ_CLASS_OFFSET`], so nothing is passed at all.
//!
//! **A descriptor carries its methods by name.** [`ClassDesc::method`] binary-
//! searches a flattened, name-sorted table — every method the class declares
//! plus every one it inherits, own-first — and `nvs-codegen` fills it in after
//! `finalize_definitions`, which is the first moment a compiled function has
//! an address.
//!
//! That is a *name* lookup, not a vtable index. Three call shapes reach it:
//! `static::method()`/`new static()`, a call resolving to a declaration with
//! no body, and an instance call whose declaration something in the program
//! overrides. Every other `$obj->method()` binds to a label from the
//! receiver's declared type, so nothing on that path pays for this. A
//! compile-time slot index in place of the name, on the table this one already
//! builds, is the stated bound in `nvs_ir`'s § *A virtual call looks its method
//! up by name*.
//!
//! Cost, as [AGENTS.md](/AGENTS.md) requires: one `(String, *const u8)`
//! pair per method *reachable* on each class — so a deep hierarchy holds its
//! ancestors' entries once per descendant — charged to the compiled unit, not
//! to a request, and freed with it.
//!
//! # Decision: releasing a graph is iterative, never recursive
//!
//! [`release_graph`] drives an explicit worklist. A recursive release would
//! make the depth of a user's data structure — a linked list, a parse tree —
//! decide whether the process survives freeing it, and a stack overflow aborts
//! the process rather than failing one request. That is a security failure, so
//! the worklist's allocation is not optional.
//!
//! # Decision: a null payload *is* `null`
//!
//! A refcounted representation's null pointer means Novis's `null`, and every
//! retain/release primitive treats it as a no-op — [`nvs_object_retain`],
//! [`nvs_object_release`], and [`crate::nvs_str_retain`]/
//! [`crate::nvs_str_release`] alike.
//!
//! This is not a defensive check. It is the state a field slot is *in* between
//! [`NvsObj::new`] zeroing it and the constructor's first assignment — unless
//! the property declared a default, which [`NvsObj::new`] writes over the zero
//! before anything else runs ([`ClassDesc::defaults`]). Either way that first
//! assignment releases whatever the slot previously held
//! (`nvs_ir::lower::lower_reassignment`), and on the first write there is
//! nothing there. Compiled code reads the payload half of the slot without
//! consulting its tag — the field's static type already settled what it holds
//! — so what reaches the primitive is a null pointer, not a `Tag::Null`
//! [`Value`].
//!
//! The same rule is what a nullable `?T` will lower to, so paying one
//! perfectly-predicted branch per refcount operation buys both cases at once.
//! The alternative — teaching lowering which assignment is a property's
//! *first* — needs `nvs_types::ctor_init`'s flow analysis threaded into the
//! IR, to remove a branch that costs nothing measurable.
//!
//! # What a shape write checks
//!
//! `rule:types/erased-member-access` requires a
//! write through an erased or widened view to check the incoming value against
//! the field's *real, concrete declared type*. A class instance's property
//! types are covariant under `rule:types/shape-type`, so a class with an `int $n`
//! property satisfies a `{ n: int|string }` binding, and the object is aliased
//! rather than copied. Without the check, a write through the wider view would
//! leave a `string` in a slot the class still loads as an `int`.
//!
//! A **declared** class's slot is checked against its whole declared type, in
//! three parts, each carried on the [`ClassDesc`] once per process:
//!
//! * [`ClassLayout::field_tags`] holds the slot's one tag, where its type has
//!   one, so a payload is never loaded as the wrong machine type.
//! * [`ClassDesc::field_classes`] holds the classes a slot typed `Node`,
//!   `?Node` or `A|B` admits, because [`Tag::Object`] answers for every class.
//! * [`ClassLayout::field_checks`] holds the rest as a [`SlotCheck`]: an
//!   `array<Dog>`'s elements, a `{ pet: Dog }`'s fields, every arm of a
//!   `?int` or an `int|Dog`, an enum's case values, a single-value type's
//!   value, the marker class of `callable` or of a written signature, and a
//!   `Core` class with instances. [`write_erased_property`] walks the written
//!   value against it, so an erased write costs time in the size of that
//!   value, plus one binary search over the case values for an enum.
//!
//! `nvs_ir::lower`'s `field_slots` builds all three by joining every layout's
//! slots against the declared property types the checker recorded, since an
//! erased receiver reaches any class at all. The check tests what `$x is T`
//! tests. A type the run time cannot compare against — `mixed`, `iterable`,
//! an intersection, a class with no layout of its own that is not a `Core`
//! class with instances — is [`SlotCheck::Any`], so the check never refuses a
//! write the checker accepted. A single-value `string` is checked by its tag
//! alone.
//!
//! An **anonymous object's** slot is checked by tag alone. Its class is named
//! for its field names (`$shape{x,y}`, `nvs_ir::lower::shape_class_label`), so
//! `{ x: 1 }` and `{ x: "s" }` are one class and no single declared type belongs
//! to the slot. Two records of one shape that disagree on a slot's
//! representation leave it with no tag at all:
//! `nvs_ir::lower::Lowering::record_shape_class` degrades the tag rather than
//! picking whichever record it saw first, `nvs_ir::lower::lower_file` merges
//! the same way across frames, and `Core\Task::all`'s result is recorded at the
//! call site (`nvs_ir::lower::Lowering::record_core_result_shape`). A class
//! with no layout of its own, a callable's environment or a generator's state,
//! carries no tags either, because nothing declares its slots in source.
//!
//! A tag does not tell one class from another, or an `array<Dog>` from an
//! `array<Animal>`. The checker allows no wider *shape* view of an anonymous
//! object: `rule:types/shape-type` makes a shape value's field types invariant
//! (`nvs_types::expr::assign::shape_satisfied`). A test at run time does give
//! one: `$m is {n: string|int}` is `true` for `{n: "a"}`. So a passed test sets
//! [`crate::revoke::WIDENED`] on the object, and from then on every write to it
//! is checked as an erased one is. An erased write through
//! `object` or `mixed` checks the written value against the slot's current
//! value instead (`same_shape`), since that value is known to fit the type
//! every typed read of the slot uses. The check spends nothing per object, and
//! it refuses some writes the declared type allows, as
//! `rule:types/erased-member-access` states.
//!
//! # Decision: every object is on its context's live list
//!
//! Refcounting alone frees only what the counts say is dead, and a cycle's
//! members hold each other above zero. An object is the one shape that can
//! close one — a string is immutable and an array copies on write
//! ([`crate::graph`]'s identity decision) — so every object links into its
//! context's [`LiveList`] in [`NvsObj::alloc`] and out again in [`dismantle`],
//! and whatever the root drain leaves on that list at teardown is exactly the
//! cyclic garbage. [`sweep`] dismantles it through the same worklist, so
//! native teardown runs there too rather than the memory being abandoned.
//! `rule:security/isolate-teardown-is-a-drain-then-a-sweep`
//! is the decision; this module is the mechanism.
//!
//! What it spends, as [AGENTS.md](/AGENTS.md) requires: **two pointers
//! per live object** — 16 bytes, charged to the request that allocated it —
//! plus a thread-local read and three non-atomic stores at each object's
//! birth, and two more at its death. Nothing on the read path pays, and no
//! decrement pays: [`unlink`] reaches its neighbours through the object's own
//! links and never through the context.
//!
//! **The crossing relinks, and the relink is structural.**
//! [`crate::graph`]'s `Live` carrier is the one place in the runtime an
//! allocation changes owners — its adopt-at-refcount-1 move is what makes a
//! crossing a pointer handoff rather than a rebuild (`rule:security/isolate-values-cross-by-copy`) — so
//! [`relink_to_current`] is called from inside that one implementation and from
//! no call site, because then there is no call site to get it wrong. An object
//! left on the source list is one the source's teardown sweep may take apart
//! while the destination still holds it, which is a use-after-free and a
//! security hole. The destination is the context
//! *running* at the crossing, which is the receiving one on the way out of an
//! isolate — `nvs_host`'s `finish` copies on the child's stack while the parent
//! is current. On the way **in** there is no destination context yet, so an
//! adopted argument stays on the parent's list; that is safe for the one reason
//! the direction is asymmetric at all, that a parent outlives the child it
//! spawned.
//!
//! **A debug build makes any future drift loud.** Every header carries the list
//! it was last linked into ([`ObjHeader::owner`], `debug_assertions` only, one
//! word), and both [`dismantle`] and [`sweep`] assert that an object is linked
//! on the list it names. A second place that moves an object between lists —
//! which is the only way the relink can be got wrong, since
//! [`LiveList::link`] writes the stamp and the links together — therefore
//! panics naming the invariant in every `cargo test` run and every WSL valgrind
//! leg, both of which are debug builds, rather than corrupting a parent's heap
//! wherever the block was reused. [`assert_linked_where_it_says`] is the home
//! of what that does and does not cover.
//!
//! **The shape teardown does not reach is collected in flight instead**: a
//! long-running script that builds cycles *between* teardowns has them
//! reclaimed by [`collect`], from the poll at which its allocations came within
//! an eighth of `rule:errors/on-limit`'s memory ceiling (`crate::budget`'s
//! *collecting before the ceiling*), or crossed it. Two bounds come with that door and
//! neither is a gap. A request under **no** ceiling arms no threshold, so
//! nothing ever asks it to collect and its cycles wait for teardown as before;
//! and a request *refused* an allocation is over its ceiling by
//! [`crate::budget`]'s sticky verdict, which a collection afterwards does not
//! take back, since the bytes were never handed over for it to give back.
//!
//! # Decision: an immortal instance is on no list at all
//!
//! `rule:core-classes/html-template` folds a hole-free `` html`…` `` into a
//! `Core\Html\Markup` the compiled unit carries in its own data section,
//! exactly as [`crate::string`]'s § *An immortal string* already carries a
//! string literal. [`immortal_object_bytes`] is the header such a constant is
//! written with, and its reference count is [`crate::IMMORTAL_REFCOUNT`]:
//! [`bump`] and [`drop_one`] compare against it first and return without
//! writing.
//!
//! That compare is not an optimization either path may skip. A compiled unit
//! is the one thing requests share (`rule:concurrency/one-scheduler`), so an
//! immortal header is reachable from every core at once, and
//! what keeps the [`Cell`]s sound is the narrower sentence [`crate::string`]
//! makes one representation over: **no reference count two threads can reach
//! is ever written**. No other word of such a header is written either. The
//! `class` word is fixed while compiling — which is why a `Core` class's
//! descriptor is one address for the process rather than one per core, and
//! `nvs_stdlib::instance` is that decision's home. `next` and `prev` stay null
//! because the constant never enters a [`LiveList`], so no teardown sweep
//! reaches it and [`dismantle`] never runs on it. And a slot is only ever
//! read: the two emitters are the html literal fold and a written duration,
//! and neither class has a member that writes a slot, so an immortal instance
//! cannot come to hold — or to close — a cycle.
//!
//! **What it spends**, as [AGENTS.md](/AGENTS.md) requires: the header and its
//! slots once per literal, charged to the compiled unit rather than to a
//! request and freed with it, plus one compare and a not-taken branch on each
//! retain and release. That is the memory rule's bound met the way it asks —
//! bounded, attributable, and growing with neither traffic nor cores.

use std::alloc::{Layout, alloc, dealloc, handle_alloc_error};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::ptr::NonNull;

use crate::abi::{DeadlineBatch, Fault};
use crate::array::ArrayHeader;
use crate::ctx::Ctx;
use crate::value::{Tag, Value};

/// A door that makes or copies an object of a class it did not see built:
/// what [`ClassDesc::refusal`] is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Door {
    /// A live copy boundary: `rule:classes/graph-copy`'s walk into another
    /// heap, which copies an object that exists.
    Copy,
    /// A copy boundary through bytes: the walk that encodes, and the decoder
    /// that reads the bytes back. It refuses what [`Door::Copy`] refuses, and
    /// a `Core` class that does not state its slot types
    /// ([`ClassDesc::states_slot_types`]), because `decode` checks each slot
    /// of what it builds against its stated type
    /// (`rule:classes/serialize-is-a-closed-format`).
    Bytes,
    /// `Core\Reflect\ClassInfo::construct`, which makes an instance from a
    /// class's name (`rule:security/reflection-enforces-visibility`).
    Construct,
}

/// Why a [`Door`] refuses a class, with the sentence that says so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// What the class is decides it: a `Core` class, an anonymous object's
    /// class at [`Door::Construct`], or a class the compiler made.
    /// `Core\Reflect::forClass` answers `null` for every class `construct`
    /// refuses this way.
    Kind(String),
    /// The class is `abstract` or an interface, so it has no instances.
    NoInstances(String),
    /// The class has a `secret` property, named by the sentence. Only a copy
    /// boundary refuses it.
    Secret(String),
}

impl Refusal {
    /// The sentence that says why.
    #[must_use]
    pub fn sentence(&self) -> &str {
        match self {
            Self::Kind(sentence) | Self::NoInstances(sentence) | Self::Secret(sentence) => sentence,
        }
    }

    /// The sentence that says why, owned.
    #[must_use]
    pub fn into_sentence(self) -> String {
        match self {
            Self::Kind(sentence) | Self::NoInstances(sentence) | Self::Secret(sentence) => sentence,
        }
    }
}

/// What a copy boundary says of a generator, and what `clone` throws for one
/// (`crate::object::nvs_clone_guard`): `rule:iteration/generator-stays-in-one-isolate`
/// makes the two one refusal, so they share one message.
pub(crate) const GENERATOR_REFUSAL: &str =
    "a generator is a suspended frame, so it has no meaning on the other side of a copy boundary";

/// The sentence every door gives for an `abstract` class or an interface:
/// the checker's own words for `new`.
fn no_instances_sentence(name: &str) -> String {
    format!("`{name}` is `abstract` or an interface, so it has no instances")
}

/// The part of a class's descriptor that holds no pointer: its name, its
/// field slots and every per-slot fact the checker decided, its constants,
/// its attributes and its parent's name.
///
/// Built once per class and shared behind an [`std::sync::Arc`] by every
/// [`ClassDesc`] that has the same layout, so a compile whose class did not
/// move keeps the layout the last compile built and allocates nothing per
/// field (`nvs_codegen`'s `Classes::build`). A descriptor's pointers and rows
/// are bound to one version's code, so they stay in [`ClassDesc`] itself.
/// **Cost:** one more dependent load on each read through the layout: an
/// erased slot write, reflection and access by name, never a typed field
/// access.
#[derive(Clone, Debug)]
pub struct ClassLayout {
    /// The class's rendered name, as `nvs_ir` labels it (`Class` or
    /// `Ns\Class`). Used by diagnostics and by `Core\Reflect` later; never by
    /// dispatch, which is resolved at compile time.
    name: String,
    /// Every field slot's own name, in slot order, including every ancestor's
    /// — see this module's docs. Its length *is* the slot count, which is why
    /// there is no separate `field_count`: the two could then disagree, and a
    /// `Vec`'s length is the same load a `usize` field would have been.
    ///
    /// Compiled code never reaches these: a `$obj->prop` on a named class is
    /// resolved to a fixed offset at compile time and loads inline. What
    /// needs them is a read through an *erased* view —
    /// `rule:types/erased-member-access`'s
    /// name-keyed fetch, [`ClassDesc::field_slot`] — where the receiver's
    /// static shape is not the concrete value's own layout. **Cost:** one
    /// `String` per field per class, once per process, not per instance.
    fields: Vec<String>,
    /// The one [`Tag`] each field slot's *declared* type admits, in slot
    /// order, or `None` for a slot whose declared type admits more than one —
    /// a union, a `?T`, a `mixed`. **Empty** for a class nothing has told —
    /// one the compiler synthesized rather than laid out from a declaration,
    /// a callable's environment or a generator's state; an empty list means
    /// "unknown", never "no field admits anything". Every class an
    /// `rule:types/erased-member-access`
    /// write can name from source carries one entry per slot.
    ///
    /// This is the whole of that rule's *"a write's incoming value is checked
    /// against the field's real, concrete declared type"* — see
    /// [`nvs_object_slot_set`], which is its only reader, and this module's
    /// docs § *What a shape write checks* for what a tag does not catch and
    /// why the declared type itself is not here. Filled by
    /// [`ClassTable::set_field_tags`]. **Cost:** one byte-sized `Option<Tag>`
    /// per field per class, once per process, not per instance.
    field_tags: Vec<Option<Tag>>,
    /// Whether each field slot's *declared* type carries `rule:security/secret-qualifier`'s
    /// `secret` qualifier, in slot order. **Empty** for a class nothing has
    /// told, on [`Self::field_tags`]' own terms, and an empty list reads as
    /// "no slot is `secret`" rather than as "unknown" — see
    /// [`ClassDesc::field_is_secret`] for why that direction is the safe one.
    ///
    /// This is the property half of
    /// `rule:errors/record-transformations`'s redaction row, and it is carried rather than computed for the
    /// reason nothing below the checker could compute it: `secret` is a
    /// qualifier on a declared type, and a `secret string` is byte-identical
    /// to a `string` in every representation under it. `nvs_types` decides it,
    /// `nvs_ir::ir::Class::secret_fields` carries it, and
    /// `nvs_stdlib::debug`'s walk is its one reader. Filled by
    /// [`ClassTable::set_secret_fields`]. **Cost:** one `bool` per field per
    /// class, once per process, not per instance.
    secret_fields: Vec<bool>,
    /// The names of the methods this class answers whose declared return type
    /// carries `secret`, sorted. **Empty** for a class nothing has told, which
    /// reads as "no method returns a secret".
    ///
    /// `rule:security/secret-sinks-refuse`'s erased call reads it: a call
    /// through `mixed` or `Core\Reflect\ClassInfo::call` returns `mixed`, which
    /// drops the qualifier, so such a call throws instead
    /// ([`ClassDesc::method_returns_secret`]). `nvs_types` decides it for
    /// [`Self::secret_fields`]' reason. Filled by
    /// [`ClassTable::set_secret_returns`]. **Cost:** one `String` per such
    /// method per class, once per process, and nothing for a class without one.
    secret_returns: Vec<String>,
    /// The parameters of this type's **own** methods whose declared type
    /// carries `secret`, as the method's name and the parameter's position,
    /// sorted. **Empty** for a class nothing has told.
    ///
    /// The report of a failed `Core\Test::assertCalled` reads it
    /// ([`ClassDesc::declares_secret_param`]), because a recorded argument is a
    /// plain value with no qualifier. Filled by
    /// [`ClassTable::set_secret_params`]. **Cost:** one `String` per such
    /// parameter, once per process, and nothing for a class without one.
    secret_params: Vec<(String, u32)>,
    /// Whether each field slot is readable from outside this class, in slot
    /// order. **Empty** for a class nothing has told, and an empty list reads
    /// as "no slot is readable" rather than as "unknown" — see
    /// [`ClassDesc::field_is_public`] for why that direction is the safe one.
    ///
    /// This is the property half of
    /// `rule:security/reflection-enforces-visibility`
    /// — a reflective read faces the check ordinary code at that site
    /// faces — and it is carried rather than computed for the reason nothing
    /// below the checker could compute it: visibility is a keyword on a
    /// declaration, and a `private int $n` is byte-identical to a `public int
    /// $n` in every representation under it. `nvs_types::layout` decides it,
    /// `nvs_ir::ir::Class::public_fields` carries it, and
    /// `nvs_stdlib::reflect`'s walk is its one reader. Filled by
    /// [`ClassTable::set_public_fields`]. **Cost:** one `bool` per field per
    /// class, once per process, not per instance.
    public_fields: Vec<bool>,
    /// Whether each field slot is declared `protected`, in slot order.
    /// **Empty** for a class nothing has told, which reads as "no slot is
    /// `protected`" on [`Self::public_fields`]' terms exactly: both bits false
    /// is `private`, and refusing is the safe direction for a question
    /// `rule:security/reflection-enforces-visibility`
    /// makes a privilege check.
    ///
    /// Beside the readable bit rather than folded into it, because the rule is
    /// stated over the *level*: a `protected` member is reached from every
    /// class in the hierarchy that declares it, where a `private` one answers
    /// to the declaring class alone, and one bit cannot tell those apart.
    /// `nvs_types::layout` decides it, `nvs_ir::ir::Class::protected_fields`
    /// carries it, [`ClassTable::set_protected_fields`] fills it and
    /// [`crate::Ctx::field_is_visible_from`] is its one reader. **Cost:** one
    /// `bool` per field per class, once per process, not per instance.
    protected_fields: Vec<bool>,
    /// Whether each field slot is declared `readonly`, in slot order.
    /// **Empty** for a class with no `readonly` property, which is most of
    /// them, and an empty list reads as "no slot is `readonly`".
    ///
    /// The checker refuses every `readonly` write it can see. This bit is for
    /// the writes it cannot: a write through an erased receiver and
    /// `Core\Reflect\ClassInfo::set` both end in [`write_erased_property`],
    /// which throws when it is set. Construction does not pass through there:
    /// a compiled constructor writes its slots inline, and the graph decoder
    /// writes them with [`NvsObj::set_field`].
    ///
    /// `nvs_types::layout` decides it, `nvs_ir::ir::Class::readonly_fields`
    /// carries it and [`ClassTable::set_readonly_fields`] fills it. **Cost:**
    /// one `bool` per field per class, once per process, not per instance.
    readonly_fields: Vec<bool>,
    /// Whether each field slot is declared `lateinit` (`rule:classes/lateinit`),
    /// in [`Self::fields`]' order, and an empty list reads as "no slot is
    /// `lateinit`". `Core\Reflect\PropertyInfo::isLateInit` is the reader.
    ///
    /// A list of its own rather than the [`FieldDefault::Unset`] entries in
    /// [`Self::defaults`], because those also arm a slot a constructor may leave
    /// unset while an observer runs, and that slot is not `lateinit`.
    /// `nvs_ir::ir::Class::lateinit_fields` carries it and
    /// [`ClassTable::set_lateinit_fields`] fills it. **Cost:** one `bool` per
    /// field per class that declares or inherits a `lateinit` property, once
    /// per process, not per instance.
    lateinit_fields: Vec<bool>,
    /// Each field slot's declared type, spelled as the declaration spells it —
    /// empty for a class no declaration laid out, on [`Self::public_fields`]'
    /// terms exactly.
    ///
    /// The type fact [`Self::field_tags`] cannot carry, and the reason both
    /// exist: a tag is what compiled code checks a store against, so `?int`,
    /// `int` and a literal `7` are one tag and a class, an array and a shape
    /// are one more — while `Core\Reflect\PropertyInfo` reports what the
    /// program *wrote*. `nvs_types::layout` spells it, `nvs_ir::ir::Class`
    /// carries it, and [`ClassTable::set_field_types`] fills it. **Cost:** one
    /// `String` per field per class, once per process, not per instance.
    field_types: Vec<String>,
    /// The labels of the classes an object written into each field slot must
    /// conform to, in slot order — `None` for a slot whose declared type is
    /// not only classes and `null`, and **empty** for a class nothing told,
    /// on [`Self::field_tags`]' terms exactly.
    ///
    /// The class fact [`Self::field_tags`] cannot carry: [`Tag::Object`]
    /// answers for every class, so without this an erased write could put an
    /// `Other` into a `?Node` slot and compiled code would then read a `Node`
    /// field past the end of the smaller allocation. The labels are the
    /// checker's resolved names, not [`Self::field_types`]' spelling, so they
    /// compare against [`Self::conforms_to_name`] directly. `nvs_ir::lower`'s
    /// `admitted_classes` decides them, `nvs_ir::ir::Class::field_classes`
    /// carries them, [`ClassTable::set_field_classes`] fills them and
    /// [`write_erased_property`] is their one reader. **Cost:** one
    /// `Option<Vec<String>>` per field per class, once per process, not per
    /// instance.
    field_classes: Vec<Option<Vec<String>>>,
    /// The whole declared type of each field slot, in slot order, where
    /// [`Self::field_tags`] and [`Self::field_classes`] do not already check
    /// all of it — `None` for every other slot, and **empty** for a class
    /// nothing told.
    ///
    /// A slot typed `array<Dog>`, `{ pet: Dog }`, `?int` or `int|Dog` has a tag
    /// that answers for values the type does not admit, and compiled code
    /// trusts the type when it reads the slot back. Without this an erased
    /// write could store an `array<Animal>` there, and a typed read would load
    /// a `Dog` property past the end of an `Animal`. [`SlotCheck`] is the
    /// type in run-time terms, `nvs_ir::lower`'s `slot_check` builds it,
    /// [`ClassTable::set_field_checks`] fills it and [`write_erased_property`]
    /// is its one reader. **Cost:** one `Option<SlotCheck>` per field per
    /// class, once per process, and a walk of the written value on an erased
    /// write into such a slot.
    field_checks: Vec<Option<SlotCheck>>,
    /// Every class constant a program can name on this class, flattened over
    /// its ancestors where `nvs_types::layout` flattened it — empty for a class
    /// no declaration laid out, on [`Self::public_fields`]' terms exactly.
    ///
    /// Beside the field rosters rather than among them, because a constant
    /// claims no slot: it belongs to the class and never to an instance, which
    /// is why nothing here is indexed against [`Self::fields`] and why the
    /// roster is keyed by name alone. `nvs_types::layout` folds it,
    /// `nvs_ir::ir::Class::constants` carries it and
    /// [`ClassTable::set_class_constants`] fills it;
    /// `Core\Reflect\ClassInfo::constants` is what reads it back.
    ///
    /// **Cost:** one [`ConstantDesc`] per constant per class, once per process,
    /// not per instance and not per request.
    constants: Vec<ConstantDesc>,
    /// Every `#[...]` written on this class's own declaration or on one of its
    /// own members, in source order — empty for a class no declaration laid
    /// out, on [`Self::public_fields`]' terms exactly.
    ///
    /// Beside the constants for their reason: an attach site claims no slot
    /// either. Own-only where that roster is flattened, which
    /// `nvs_types::layout::ClassLayout::attributes` owns:
    /// an attribute is a fact about where it was written, so a base class's
    /// site is never this class's. `nvs_ir::ir::Class::attributes` carries it,
    /// [`ClassTable::set_class_attributes`] fills it, and
    /// `Core\Reflect\ClassInfo::attributes` is what reads it back.
    ///
    /// **Cost:** one [`AttributeDesc`] per attach site per class, plus one
    /// [`ConstantValue`] per payload field, once per process, not per instance
    /// and not per request.
    attributes: Vec<AttributeDesc>,
    /// The full name of the class this one extends, or `None` for a class
    /// that extends none, for an interface and for every class the compiler
    /// or a native test makes. `nvs_ir::ir::Class::parent` carries it down,
    /// [`ClassTable::set_parent`] writes it, and `Core\Reflect\ClassInfo::parent`
    /// is the reader. **Cost:** one `String` per class that extends one, once
    /// per layout, not per instance.
    parent: Option<String>,
}

/// What every instance of one class shares: its [`ClassLayout`], and which
/// other classes and interfaces it is a subtype of, and the rows and pointers
/// bound to its own unit's code.
///
/// Opaque to compiled code — see this module's docs. Never constructed
/// directly: a [`ClassTable`] owns every descriptor, so the `conforms`
/// pointers below always refer to descriptors that outlive this one.
pub struct ClassDesc {
    /// Everything about the class that holds no pointer, shared with every
    /// other descriptor built from the same layout.
    layout: std::sync::Arc<ClassLayout>,
    /// Every *other* class and interface an instance of this one also is,
    /// flattened at definition time so a class test is one linear scan of a
    /// short slice rather than a chain walk plus a per-level interface search.
    /// Does not include this descriptor itself; [`ClassDesc::conforms_to`]
    /// checks identity first.
    conforms: Vec<*const ClassDesc>,
    /// Every method callable on an instance of this class — its own plus
    /// every inherited one — as a [`MethodRow`], sorted by name so
    /// [`ClassDesc::method`] is a binary search. Empty until
    /// [`ClassTable::set_methods`] fills it, which `nvs-codegen` does after
    /// the unit is finalized: see this module's docs for why a name and not a
    /// slot index.
    methods: Vec<MethodRow>,
    /// Every property hook an instance of this class answers — its own plus
    /// every inherited one — as a [`HookRow`], sorted by property name and
    /// then by accessor so [`ClassDesc::hook_row`] is a binary search. Empty
    /// until [`ClassTable::set_hooks`] fills it, on
    /// [`ClassTable::set_methods`]' terms exactly.
    ///
    /// Beside the method table rather than in it: `rule:classes/property-hooks`
    /// makes a hook an accessor of a property and not a method, so it is
    /// unreachable by `Class::name()` and invisible to
    /// `Core\Reflect\ClassInfo::methods`. What reaches it is an access through
    /// an *erased* receiver, where the site that wrote `$obj->prop` had no
    /// class to resolve the hook against — the same read
    /// [`ClassDesc::field_slot`] answers, which is why the roster rides here.
    hooks: Vec<HookRow>,
    /// `rule:core-classes/derive-attribute`'s derived JSON
    /// field list, in declaration order — empty for every class not carrying
    /// `#[Json\Derive]`, which is the default and costs one empty `Vec` per
    /// descriptor.
    ///
    /// Compiled in rather than reflected: `nvs_types::derive` reads the
    /// attribute, `nvs-codegen` copies the answer here, and
    /// `nvs_stdlib::json`'s encoder and decoder walk it. Filled by
    /// [`ClassTable::set_codec`].
    codec: Vec<CodecField>,
    /// One entry per [`Self::codec`] field: the descriptor a
    /// [`CodecTy::Class`] field decodes into, and a null pointer for every
    /// other wire type.
    ///
    /// A parallel vector rather than a pointer inside [`CodecField`] because
    /// that struct crosses the front-end crates, which have no descriptor to
    /// put there — the label they *can* write is [`CodecField::class`], and
    /// this is the resolved half, filled by the same
    /// [`ClassTable::set_codec`] call and on exactly [`Self::conforms`]'
    /// terms.
    codec_classes: Vec<*const ClassDesc>,
    /// One entry per [`Self::codec`] field: the contract a [`CodecTy::Shape`]
    /// field decodes against, and a null pointer for every other wire type.
    ///
    /// [`Self::codec_classes`]' terms exactly, for the half a class label
    /// cannot carry. There is no row twin: `rule:core-classes/db-column-types`
    /// maps no column to an object, so `nvs_types::derive` refuses an inline
    /// shape at the declaration of a `#[Db\Derive]` field.
    codec_shapes: Vec<*const ShapeCodec>,
    /// `rule:core-classes/derive-attribute`'s derived **row**
    /// field list — [`Self::codec`]'s twin for `#[Db\Derive]`, and empty for
    /// every class not carrying it.
    ///
    /// A second list rather than a second reading of the first, because the
    /// two formats are only usually the same: `#[Json\Field(name: "userId")]`
    /// and `#[Db\Field(name: "user_id")]` are both legal on one property, and
    /// `rule:core-classes/derive-property-list`'s `skip` is per format too. A class carrying one attribute pays one
    /// empty `Vec` for the other, which is the footprint `rule:programs/memory-priority`'s ordering
    /// spends to keep the two mappings from having to agree.
    db_codec: Vec<CodecField>,
    /// One entry per [`Self::db_codec`] field, on [`Self::codec_classes`]'
    /// exact terms and filled by [`ClassTable::set_db_codec`].
    db_codec_classes: Vec<*const ClassDesc>,
    /// How many parameters this class's `constructor` declares — what a
    /// derived *decoder* has to fill before it can run one, and zero for
    /// every class with no codec.
    ///
    /// Carried beside [`Self::codec`] rather than derived from it because a
    /// skipped field (`rule:core-classes/derive-property-list`) leaves a parameter no field names, and a decoder that silently
    /// shortened its argument list would call the constructor with the wrong
    /// arity.
    ctor_arity: usize,
    /// Each field slot this class arms at construction, as `(slot, recipe)`
    /// in slot order — empty for a class that arms none, which is most of
    /// them. Filled by [`ClassTable::set_defaults`].
    ///
    /// Two kinds of entry, and [`FieldDefault::Unset`] says why they share
    /// one list: a declared `= expr` default, and the never-written marker
    /// `rule:classes/an-unwritten-property-read-throws` owes a `lateinit` slot.
    ///
    /// This is the whole of what a property initializer *is* at run time:
    /// [`NvsObj::new`] writes these slots straight after nulling them, so a
    /// default reaches an instance however it was built — a compiled `new`,
    /// [`construct`] from native code, or `rule:core-classes/derive-attribute`'s derived decoder. Compiled
    /// code emits no initializer at all; `nvs_types::defaults` owns why.
    defaults: Vec<(usize, FieldDefault)>,
    /// The address of the **native** function that renders an instance of this
    /// class as a `string`, or null for every class that has none — which is
    /// every class a program declares, and every `Core` class the registry gives
    /// no `toString`.
    ///
    /// Not a [`Self::methods`] row, and the difference is the calling
    /// convention rather than the lookup: that table holds *compiled* Novis
    /// functions, which release their parameters, while a native `Core` member
    /// is an `rule:errors/propagation` helper and **borrows** its arguments. One table cannot
    /// hold both without a caller having to know which it drew — so the
    /// convention is encoded in which field the address came out of. Filled by
    /// [`ClassTable::set_render`], which only `nvs-stdlib` calls; read by
    /// [`crate::dispatch::call_render`], which [`crate::stringify`] asks
    /// before the method table. **Cost:** one pointer per class, once per
    /// process, not per instance.
    render: *const u8,
    /// The address of the **native** function that orders two instances of
    /// this class — `rule:classes/comparable`'s `compareTo` — or null for
    /// every class that carries none, which is every class a program declares
    /// and every `Core` class the registry gives no such member.
    ///
    /// [`Self::render`]'s field, one member along, and for its reason exactly:
    /// the address is a native helper that **borrows** both operands, while a
    /// [`Self::methods`] row is a compiled function that releases its
    /// parameters, so which field the address came out of is what tells a
    /// caller the convention to call it under. A program's own `Comparable`
    /// class is on the method table and answers through
    /// [`crate::dispatch::call_method`]; a `Core` one is here. Filled by
    /// [`ClassTable::set_compare`], which only `nvs-stdlib` calls; read by
    /// [`crate::dispatch::call_compare_to`], which asks it before the method
    /// table. **Cost:** one pointer per class, once per process, not per
    /// instance.
    compare: *const u8,
    /// The address of the **native** function that writes an instance of this
    /// class as the text `Parses::parse` reads back — `Parses`'s [`FORMAT`] —
    /// or null for every class that carries none, which is every class a
    /// program declares and every `Core` class the registry does not count as
    /// a `Parses`.
    ///
    /// [`Self::compare`]'s field, one member along, and for its reason
    /// exactly. Its reader is [`nvs_core_format`], the floor a call of
    /// `Parses::format` reaches when the receiver's method table has no row,
    /// which is what every `Core` receiver's has. Filled by
    /// [`ClassTable::set_format`], which only `nvs-stdlib` calls. **Cost:** one
    /// pointer per class, once per process, not per instance.
    format: *const u8,
    /// The address of this class's [`GENERATOR_UNWIND_METHOD`] entry point, or
    /// null for every class that answers no such name — which is every class
    /// but a generator's synthesized state class.
    ///
    /// A cached copy of one [`Self::method`] row rather than a second lookup,
    /// because its reader is [`dismantle`]: every dying object would otherwise
    /// pay a binary search over its whole method table to learn that it is not
    /// a generator, which is latency spent on a question
    /// answered once per class at [`ClassTable::set_methods`] time. **Cost:**
    /// one pointer per class, once per process, not per instance.
    unwind: *const u8,
    /// Whether an instance of this class is a
    /// `rule:types/callable-values` callable — its
    /// [`crate::callable::CALLABLE_INVOKE`] the compiled body of an anonymous
    /// function and its fields that function's captures — rather than an object
    /// of a class a program declared.
    ///
    /// Carried rather than asked of the method table, because the structural
    /// test is "does this class declare an `invoke`" and a program is free to
    /// declare one: that name decides whether
    /// [`crate::callable::call_callable`] jumps into a value's code at all, and
    /// whether `rule:classes/graph-copy`'s walk refuses the value as a
    /// callable, so a user class spelling it would be both called through and
    /// refused. `nvs_ir::lower` mints a callable's environment class,
    /// `nvs_ir::ir::Class::is_callable` carries the bit down and `nvs-codegen`
    /// hands it to [`ClassTable::set_callable`] — which is also what native
    /// code building a callable for a `Core` member to call answers. **Cost:**
    /// one `bool` per class, once per process, not per instance.
    is_callable: bool,
    /// Whether the class implements `Core\Router\Responder`, so that
    /// `Core\Router::dispatch` hands it a route method's returned value.
    ///
    /// Carried for [`Self::is_callable`]'s reason: a class may declare a
    /// `respond` method without implementing the interface, and the name alone
    /// never decides that `dispatch` calls it. And a `Core` contract has no
    /// descriptor for [`ClassDesc::conforms_to_name`] to find, so the walk
    /// cannot answer either. `nvs_ir::ir::Class::is_responder` carries the bit
    /// down and `nvs-codegen` hands it to [`ClassTable::set_responder`].
    /// **Cost:** one `bool` per class, once per process, not per instance.
    is_responder: bool,
    /// Whether an instance of this class holds a **host handle** — a key into
    /// one [`Ctx`]'s own table of the open files, sockets, readers, database
    /// connections and children that request opened, which is what
    /// `rule:security/isolate-values-cross-by-copy` refuses at a copy boundary.
    ///
    /// Carried for [`Self::is_callable`]'s reason and one of its own: a key is a
    /// `uint` slot like every other, so nothing about the value says it
    /// addresses a table, and the table it addresses belongs to the side that
    /// opened it. `nvs_stdlib::instance` writes it through
    /// [`ClassTable::set_host_handle`] for every `Core` class whose slot
    /// carries one, and it is `false` for every class a program declares:
    /// `rule:types/grammar`'s "there is no `resource` type" leaves a handle
    /// reachable only as one of those `Core` instances. **Cost:** one `bool`
    /// per class, once per process, not per instance.
    holds_host_handle: bool,
    /// Whether the compiler made this class for its own use: a `$` in the
    /// name, and not an anonymous object's `$shape{…}` class.
    ///
    /// A generator's state class, a function value's class and every class a
    /// later lowering mints carry a `$` label, and no declared class can hold
    /// one. So a new compiler-made class is refused by
    /// `rule:classes/graph-copy`'s walk and by the decoder until somebody
    /// names it as data, which is what [`Self::is_shape`] does for a shape.
    /// Set once, in [`ClassTable::push_class`], from the name.
    /// **Cost:** one byte scan of the name per class defined, and one `bool`
    /// per class, once per process, not per instance.
    compiler_made: bool,
    /// Whether `nvs_stdlib::instance` defined this class: a `Core` class,
    /// whose slots are that crate's layout and whose instances only a `Core`
    /// member makes. The six classes of the error tree with a `Core\` name
    /// are rows of the program's own table and do not carry it.
    /// [`ClassTable::set_core`] writes it. **Cost:** one `bool` per class,
    /// once per process, not per instance.
    is_core: bool,
    /// Whether the class has type arguments, such as the `int` of a
    /// `Core\ObjectMap<Tag, int>`. [`ClassTable::set_generic`] writes it.
    /// **Cost:** one `bool` per class, once per process, not per instance.
    is_generic: bool,
    /// The field slots `==` compares on an instance of this class, in place of
    /// the object's address, and the hash that agrees with it reads. Empty for
    /// every class but the value classes, the six `Core\Time` ones and
    /// `Core\Queue\Id`, which
    /// `nvs_stdlib::instance` gives theirs through
    /// [`ClassTable::set_value_slots`]; [`crate::identity`] owns what it means.
    /// **Cost:** one slice (two words) per class, once per process.
    value_slots: &'static [usize],
    /// This class's `Core\Reflect\ClassInfo`, an immortal object owned by
    /// the table's [`crate::descriptions::Descriptions`], or `null` before
    /// [`ClassTable::set_descriptions`] ran. `forObject` returns it, so a
    /// description reached from an instance needs no lookup. **Cost:** one
    /// [`Value`] per class, once per compiled unit.
    description: Value,
    /// Whether the class can have no instances: an `abstract` class or an
    /// interface. `nvs_ir::ir::Class::no_instances` carries `new`'s own answer
    /// down, and [`ClassTable::set_no_instances`] writes it. A class a native
    /// test defines by hand has instances. **Cost:** one `bool` per class,
    /// once per compiled unit, not per instance.
    no_instances: bool,
    /// Whether the class implements `Revocable` (`rule:classes/revocable-objects`).
    /// Such a class's slot 0 is the hidden slot [`crate::revoke`] owns, and
    /// its count word may carry [`crate::revoke::REVOKED`].
    /// `nvs_ir::ir::Class` carries the answer down and
    /// [`ClassTable::set_revocable`] writes it. **Cost:** one `bool` per
    /// class, once per compiled unit, not per instance.
    revocable: bool,
    /// The index of the added slot ([`ADDED_SLOT_NAME`]), or `None` for a
    /// class that has none. [`ClassTable::define`] finds it by name.
    /// **Cost:** one `Option<usize>` per class, once per compiled unit, not
    /// per instance.
    added_slot: Option<usize>,
    /// Whether a `Core` class stated the type of each of its slots, in the
    /// three tables [`Self::check_slot`] reads. [`ClassTable::set_slot_types`]
    /// writes it, and a class a program declares has its tables from the
    /// checker and never reads it. [`Door::Bytes`] refuses a `Core` class
    /// without it, so `decode` builds no `Core` instance whose slots it cannot
    /// check. **Cost:** one `bool` per class, once per process.
    states_slot_types: bool,
    /// Why a `Core` class with slots is not written to bytes or read from
    /// them, where `nvs_stdlib::instance`'s roster gives a reason instead of
    /// slot types: its readers rely on more than each slot's type.
    /// [`ClassTable::set_bytes_refusal`] writes it. **Cost:** one pointer and
    /// length per class, once per process.
    bytes_refusal: Option<&'static str>,
    /// What frees the state an instance of this class keeps in its context's
    /// tables, run by [`dismantle`] when the instance dies; `None` for every
    /// class but the `Core` ones whose state is native and filed on the
    /// request, such as `Core\Markdown\Live`'s.
    ///
    /// Without it, such state lives until the request ends however early the
    /// program dropped the object, so a loop that abandons objects grows the
    /// request by one state each. `nvs_stdlib::instance` writes it through
    /// [`ClassTable::set_free`]. **Cost:** one word per class, once per
    /// process, and one load and branch per object freed.
    free: Option<FreeState>,
    /// What re-keys an instance of this class after a graph copy, for a class
    /// whose array slots are stores keyed by the identity of the objects they
    /// hold: `Core\ObjectMap` and `Core\ObjectSet`. `None` for every other
    /// class.
    ///
    /// A copy that makes new objects leaves the stores keyed by the old
    /// objects, so [`crate::graph`]'s live carrier calls it once the copy of
    /// the instance is complete. An identity or chain key never leaves its
    /// store, so the record walk ([`crate::record`]) shows each array slot of
    /// such an instance by its values alone, where `keys_private` says so.
    /// `nvs_stdlib::instance` writes it through
    /// [`ClassTable::set_keyed_stores`]. **Cost:** one word per class, once per
    /// process, and one load and branch per object a live copy makes.
    keyed_stores: Option<Rekey>,
    /// Whether an instance's store keys are the store's own, so the record
    /// walk shows each array slot by its values alone. A store keyed by the
    /// program's own `string` or `int` keys shows them. Set with
    /// [`ClassDesc::keyed_stores`], and `None` for every other class.
    keys_private: Option<KeysPrivate>,
    /// What [`crate::revoke`] asks of a collection that may hold a revocable
    /// object: `Core\ObjectMap`, `Core\ObjectSet` and `Core\Heap`. `None` for
    /// every other class. [`dismantle`] and the cycle collector unlink a
    /// collection's members through it, and `clone` and a graph copy link a
    /// copy's. `nvs_stdlib::instance` writes it through
    /// [`ClassTable::set_collection_hooks`]. **Cost:** three words per class,
    /// once per process, and one load and branch per object freed or copied.
    collection: Option<crate::revoke::CollectionHooks>,
    /// [`DESCRIPTOR_MARK`] in a debug build. A class value's tag also carries
    /// a shape codec's and a source constant's address, and this word is what
    /// [`ClassDesc::is_descriptor`] reads to tell them apart. **Cost:** one
    /// word per class in a debug build, and nothing in a release build.
    #[cfg(debug_assertions)]
    mark: u64,
}

/// The word every descriptor carries in [`ClassDesc`]'s debug-only `mark`.
#[cfg(debug_assertions)]
const DESCRIPTOR_MARK: u64 = 0x4E56_535F_4445_5343;

/// A [`ClassDesc::free`] hook. It is handed the dying object, borrowed at
/// count zero, and frees what a key in one of its slots names in the context's
/// tables. It must not retain or release the object, and must not reach
/// compiled code: it runs inside a release.
pub type FreeState = fn(&mut Ctx, Value);

/// A [`ClassDesc::keyed_stores`] hook. It is handed the copied object,
/// borrowed, and rebuilds its stores under the keys of the objects they now
/// hold. It must not retain or release the object, and must not reach
/// compiled code.
pub type Rekey = fn(Value);

/// A [`ClassDesc::keyed_stores`] class's second hook. It is handed the
/// instance, borrowed, and says whether its store keys are the store's own
/// and must not be shown. It must not retain or release the object, and must
/// not reach compiled code.
pub type KeysPrivate = fn(Value) -> bool;

/// One row of a [`ClassDesc`]'s method table: a name, the compiled address it
/// answers with, and the **declared shape** a caller holding only tagged
/// values needs in order to fill that callee's slots safely.
///
/// Nothing has to be marshalled between a tagged site and a compiled callee —
/// `rule:errors/propagation` makes one calling convention normative, so `nvs-codegen` already
/// writes every argument and every return *with* its tag and a typed callee
/// reads only the payload half. What is missing at a site that knows no class
/// is the callee's own shape, without which slot *i* is reinterpreted at the
/// callee's representation and an `int` handed to a `string` parameter is an
/// arbitrary dereference rather than a fault — the identical hole
/// [`crate::callable`]'s module docs describe for `callable`, arrived at from
/// the other side. So the row carries what a callable object already carries in
/// `nvs_ir::lower`'s `FN_ARITY` and `FN_PARAM_TAGS` slots, in the same
/// encoding, and [`crate::callable`]'s `check_param_tags` is the one
/// implementation both paths share rather than a second copy of `rule:types/conversion`'s
/// `int`-into-`float` widening. `rule:types/erased-member-access` owns why
/// this rides on the descriptor rather than on a per-method thunk.
///
/// **Cost:** the two words, the `bool`s and five shared headers are about 112
/// bytes per method per class, once per process and not per instance, where a
/// per-method thunk would spend a compiled function each. The name and the four
/// lists are shared (`Arc`) with the class layout and the unit's shape map, so a
/// row, and every inheriting class's copy of it, copies no string.
#[derive(Clone, Debug)]
pub struct MethodRow {
    /// The method name, as written. The table is sorted on this.
    pub name: std::sync::Arc<str>,
    /// The compiled function's address — what [`ClassDesc::method`] answers
    /// and what every caller through this table jumps to.
    pub code: *const u8,
    /// How many parameters the callee declares, **not** counting the implicit
    /// receiver in slot 0: the count a site that wrote the argument list is
    /// judged against, exactly as a callable's `FN_ARITY` is.
    pub arity: u32,
    /// Which runtime [`Tag`] each declared parameter requires, one nibble per
    /// parameter and the receiver excluded, parameter 0 in the least
    /// significant nibble — `nvs_ir::lower`'s `FN_PARAM_TAGS` encoding
    /// verbatim, `nvs_ir::lower::FN_PARAM_TAG_ANY` for a parameter whose
    /// representation is itself a tag. Sixteen parameters fit; a callee
    /// declaring more is refused rather than passed an argument nothing
    /// checked, which is [`crate::callable`]'s own rule.
    pub param_tags: u64,
    /// What each declared parameter is *called*, in the same order and with
    /// the receiver excluded the same way — the `$` sigil not included.
    ///
    /// Either [`Self::arity`] names long or **empty**, on
    /// `nvs_types::layout::ClassLayout::methods`' terms exactly, where empty
    /// reads as "no declaration was read for this row" rather than "the method
    /// takes nothing": a synthesized member and a native row are the rows
    /// nothing spelled. It is carried because it is the one parameter fact
    /// with no source below the front end — [`Self::arity`] counts parameters
    /// and [`Self::param_tags`] types them, and neither can name one — and
    /// `Core\Reflect\MethodInfo::parameters` is what asks for it.
    pub param_names: std::sync::Arc<[String]>,
    /// What each declared parameter's type is *spelled* as, in
    /// [`Self::param_names`]' order and on its terms exactly: either
    /// [`Self::arity`] names long or **empty**, the receiver excluded, and the
    /// **empty string** for a parameter that wrote no type at all, which on a
    /// method is source the front end has already refused.
    /// The text is the declaration's own, whitespace collapsed — `?int`,
    /// `array<User>`, `uint` — which is
    /// `nvs_types::layout::ClassLayout::field_types`' currency for a property.
    ///
    /// Beside [`Self::param_tags`] rather than derived from it, because a tag
    /// is a representation and a declaration is a type: one nibble cannot tell
    /// `int` from `uint`, cannot name an enum and cannot separate two classes.
    /// `Core\Command`'s help page is what asks — a page that knows a command's
    /// handler is `Class::method` reaches this table for the row and has no
    /// other source for the word a flag's type is written with
    /// (`rule:tooling/commands-are-compiled`).
    ///
    /// **Cost:** one `String` per declared parameter per declared method, shared
    /// by every class that inherits the row, once per process and never per
    /// instance — the same figure [`Self::param_names`] beside it spends.
    pub param_types: std::sync::Arc<[String]>,
    /// The class that declares the method, in this row's own table, or `None`
    /// for the class whose descriptor holds the row.
    ///
    /// A descriptor's table lists every inherited method beside the class's
    /// own, so the row alone cannot say where a method was written.
    /// `Core\Reflect\MethodInfo::declaringClass` is what asks. `nvs-codegen`
    /// sets it for every compiled row, and a native row, which no class
    /// inherits, leaves it `None`.
    ///
    /// **Cost:** one word and its tag per method per class, once per process
    /// and never per instance.
    pub declaring: Option<ClassId>,
    /// Whether the member is `public` — the one visibility question a receiver
    /// that names no class can ask, since such a site is outside every class
    /// by construction. Answered at the declaration by `nvs_types::layout` and
    /// carried down; a row nothing told is public, which is what keeps a
    /// synthesized method (an exception constructor, a generator's state
    /// machine, an `rule:classes/delegation-by-property` forward) callable.
    pub public: bool,
    /// Whether the member is `protected` — [`Self::public`]'s neighbour, and
    /// the bit that makes the level readable rather than just the
    /// readable/not pair: a `protected` method is called from every class in
    /// the hierarchy that declares it, where a `private` one answers to the
    /// declaring class alone. Both bits false is `private`, and a row nothing
    /// told is `public`, so a synthesized method stays callable on
    /// [`Self::public`]'s terms exactly.
    /// [`crate::Ctx::method_is_visible_from`] is what reads the pair.
    pub protected: bool,
    /// Whether [`Self::code`] is a **native** `rule:errors/propagation` helper rather than a
    /// compiled Novis function — true for exactly the `Core`-owned members
    /// `nvs_stdlib::instance` puts in this table.
    ///
    /// Such a member keeps the convention of a compiled method: the call
    /// transfers the receiver's reference, and the member releases it on every
    /// exit. It takes no argument past the receiver, so [`Self::arity`] is 0
    /// and the parameter lists are empty. A call through `mixed` and an
    /// isolate's entry both refuse such a row. A `Core` member that borrows its
    /// receiver is never a row here. It has a field of its own, such as
    /// [`ClassDesc::renderer`].
    pub native: bool,
    /// The labels of the classes an object argument must conform to, per
    /// declared parameter, or `None` where the type is not only classes and
    /// `null`. [`ClassDesc::field_classes`]' twin for a parameter.
    ///
    /// Either [`Self::arity`] long or **empty**, where empty means nothing
    /// told this row, so a call by name checks the tags alone.
    pub param_classes: std::sync::Arc<[Option<Vec<String>>]>,
    /// The rest of each declared parameter's type, or `None` where the tag and
    /// [`Self::param_classes`] already check all of it — on
    /// [`Self::param_classes`]' terms, and [`ClassLayout::field_checks`]' twin.
    ///
    /// **Cost:** with [`Self::param_classes`], two lists per declared method,
    /// shared by every class that inherits the row, once per process. A call by
    /// name pays one class walk per class-typed argument and one element walk
    /// per typed-array argument.
    pub param_checks: std::sync::Arc<[Option<SlotCheck>]>,
    /// Whether the method is `static`. A call by name on an object refuses a
    /// static row, and an isolate's entry refuses a row that is not static.
    pub is_static: bool,
    /// Whether a parameter is declared `inout`. A call by name has no variable
    /// to write back to, so it refuses such a row.
    pub by_reference: bool,
}

/// One property hook's compiled address, [`MethodRow`]'s twin for
/// `rule:classes/property-hooks`' accessors.
///
/// It carries no parameter check. A `set` hook's parameter accepts the
/// property's type or the hook does not compile, and every hooked property has
/// a slot. So a write by name runs [`ClassDesc::check_slot`] before the hook,
/// and a value that passed it is one the hook reads correctly.
///
/// Its own row type rather than a [`MethodRow`] under a mangled name, because
/// the two are looked up by different keys and answer different questions: a
/// method is found by the name a call site wrote, while a hook is found by the
/// *property* an access named plus which of the two accessors that access is.
/// A name that carried both would have to be parsed back apart at every
/// lookup, and `nvs_types::signatures::hook_label`'s spelling is a compile-time
/// fact this crate has no business re-reading.
///
/// **Cost:** the string, the pointer and the flag per hook per class,
/// once per process and not per instance — and nothing at all for a class
/// declaring no hook, which is most of them.
#[derive(Clone, Debug)]
pub struct HookRow {
    /// The hooked property's name, without the `$` sigil — the name an access
    /// through an erased receiver wrote, and what this table is sorted on
    /// first.
    pub property: String,
    /// Whether this row is the property's `set` hook; `false` is its `get`.
    /// The second half of the key, and what the table is sorted on after
    /// [`Self::property`].
    pub set: bool,
    /// The compiled hook body's address — an ordinary Novis function taking
    /// the receiver in parameter slot 0, exactly as a method does
    /// (`nvs_ir::lower::lower_property_hook`).
    ///
    /// No arity rides beside it, unlike a method's, because the language fixes
    /// one: `get` declares no parameter and `set` declares exactly the value
    /// (`rule:classes/property-hooks`), so a caller knows how many arguments it
    /// is passing before it reads the row.
    pub code: *const u8,
}

/// The name of the resume-to-unwind entry point on a generator's state class,
/// which is the whole of what [`dismantle`] knows about
/// `nvs_ir::lower::generator`'s transform — that module's `GEN_UNWIND_METHOD`
/// is the same string, and its doc comment owns why the name is unspellable.
///
/// Restated here rather than shared: this crate depends on neither `nvs-ir`
/// nor `nvs-codegen`, and the class label and field names of that transform
/// are restated in the same direction for the same reason.
pub const GENERATOR_UNWIND_METHOD: &str = "gen#unwind";

/// The name of the added slot (`rule:classes/an-added-property-lives-in-one-hidden-slot`):
/// the one slot where an object keeps the stored properties `extend` blocks
/// add to its class. No property can have this name, so no lookup by a
/// property's name finds it.
///
/// The slot holds `null` until the first write of an added property, and
/// then an array of the class's added values in the order the compiler gave
/// them. It is an ordinary array value, so the sweep in [`dismantle`] frees it
/// with the object's other slots and no free path runs anything new. Every
/// walk of properties skips it ([`ClassDesc::is_hidden_slot`]), and `clone`
/// and the graph copy start it empty.
///
/// A program class has the slot only when a loaded block adds a stored
/// property to it (`nvs_types::layout`), and a `Core` class after its declared
/// slots when `nvs_stdlib::added_slot` reserves it. [`ClassTable::define`]
/// finds it by this name, so the slot and [`ClassDesc::added_slot`] cannot
/// disagree.
///
/// **What it spends:** one 16-byte slot per instance of a class that has it,
/// and nothing per instance of any other class.
pub const ADDED_SLOT_NAME: &str = "#added";

/// One property default's already-evaluated value — the closed set
/// `nvs_types::defaults::ConstArg` can reach from a *written* property
/// declaration, which is that enum minus the shapes only `Core`'s own
/// signature table produces.
///
/// Deliberately a recipe rather than a ready-made [`Value`]: a `Value` holding
/// a string would make the descriptor a refcount owner, and every instance
/// would then have to be careful to retain it — an invariant paid for on every
/// allocation, in exchange for saving one `strlen`-sized copy on a class that
/// declares a string default. AGENTS.md's ordering puts that the other way
/// round. **Cost:** one [`crate::NvsStr`] allocation per instance per
/// string-defaulted property, and one empty [`crate::NvsArray`] per instance
/// per array-defaulted one — the same allocation the constructor assignment it
/// replaces was already making.
#[derive(Clone, Debug)]
pub enum FieldDefault {
    /// `bool`
    Bool(bool),
    /// `int`
    Int(i64),
    /// `uint`
    Uint(u64),
    /// A case of an `int`-backed enum, as its backing value. It materializes
    /// under [`crate::Tag::EnumInt`] (`rule:enums/representation`), so a slot
    /// that kept its default reads back as the case through a `mixed` too.
    EnumInt(i64),
    /// A case of a `uint`-backed enum: [`Self::EnumInt`] under
    /// [`crate::Tag::EnumUint`].
    EnumUint(u64),
    /// `float`
    Float(f64),
    /// `decimal`, made by [`Self::decimal`] from the literal's parts, so a
    /// recipe never holds a value outside the type's range.
    Decimal(crate::Decimal),
    /// `string`, already cooked — the octets the slot's fresh
    /// [`crate::NvsStr`] holds.
    Str(String),
    /// `[]` — a fresh empty array (`nvs_types::defaults::ConstArg::EmptyArray`).
    EmptyArray,
    /// A folded array constant, such as a table of enum cases: each entry's
    /// key and its own recipe, in the order they were written
    /// (`nvs_types::defaults::ConstArg::Array`). **Cost:** one array and one
    /// allocation per string entry for each fresh instance, the same work the
    /// array literal in a constructor does.
    Array(Vec<(String, FieldDefault)>),
    /// `null`, written `= null` where the declared type admits one. A slot
    /// already starts out `null`, so on a property it only stops an
    /// ancestor's default winning the slot; its reader is a decoder, which
    /// fills an absent `?T $x = null` key from it
    /// (`rule:core-api/required-optional-and-nullable`).
    Null,
    /// **Not a default at all**: the "never written" marker
    /// `rule:classes/an-unwritten-property-read-throws` owes a slot no constructor is obliged to fill — today a `lateinit`
    /// property's (`rule:classes/lateinit`), which is the one declaration `rule:classes/definite-property-initialization`
    /// exempts.
    ///
    /// It rides in this list rather than in a second one beside it because it
    /// is the same pass: [`NvsObj::new`] already walks one `(slot, recipe)`
    /// list and stores one value per entry, and a class that declares neither
    /// a default nor a `lateinit` property still walks an empty list. What it
    /// materializes is [`Value::unset`], which owns nothing.
    Unset,
    /// A class reference, written `class<Animal> $kind = Dog::class;`
    /// (`rule:types/class-reference`): the descriptor of the class the default
    /// names.
    ///
    /// Only `nvs-codegen` makes one, in the pass that links a unit's classes,
    /// because only that pass has every descriptor's address. **Cost:** one
    /// word per class-defaulted property per class, once per process. An
    /// instance pays one slot write and allocates nothing, because a
    /// descriptor is not counted.
    Class(ClassAddr),
    /// One `Core\Program\FoundClass` row of a class query
    /// (`rule:programs/classes`), an entry of the query's constant array.
    ///
    /// `nvs-ir` writes it with the class's full name alone, and
    /// `nvs-codegen` links it to the row it builds once per unit, as it links
    /// [`Self::Class`]. **Cost:** nothing per read. The row is immortal, so
    /// putting it in each core's array writes no count.
    Found(FoundRow),
}

/// [`FieldDefault::Found`]'s row: the listed class's full name, and the row
/// built for it once the unit's classes are linked.
#[derive(Clone, Debug)]
pub struct FoundRow {
    /// The full name of the listed class, which is also its label.
    pub name: String,
    /// The immortal row, or `None` before `nvs-codegen` linked it. A recipe's
    /// key is taken before the link, so it never prints an address.
    pub built: Option<std::sync::Arc<crate::descriptions::ImmortalRow>>,
}

/// A class descriptor's address, carried as plain data so a
/// [`FieldDefault`] still crosses a core boundary with no `unsafe impl`.
///
/// The descriptor belongs to the same unit as the default that names it, so
/// it lives as long as every instance and every static slot that reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ClassAddr(usize);

impl ClassAddr {
    /// The address of `desc`, a descriptor of the unit whose default this is.
    ///
    /// # Safety
    ///
    /// `desc` is a class descriptor that outlives every value made from this
    /// address, as [`Value::class_desc`] requires.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "a signature cannot say that a descriptor outlives the values that name it"
    )]
    pub unsafe fn of(desc: *const ClassDesc) -> Self {
        Self(desc.expose_provenance())
    }
}

/// Hashes a [`Self::Float`] by its bits, so `0.0` and `-0.0` hash apart, and a
/// [`FoundRow`]'s built row by its address. The hash is for a digest of a class's
/// facts (`nvs-codegen`'s `class_digest`), where the two zeros are two defaults.
impl std::hash::Hash for FieldDefault {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::EmptyArray | Self::Null | Self::Unset => {}
            Self::Bool(value) => value.hash(state),
            Self::Int(value) | Self::EnumInt(value) => value.hash(state),
            Self::Uint(value) | Self::EnumUint(value) => value.hash(state),
            Self::Float(value) => value.to_bits().hash(state),
            Self::Decimal(value) => value.hash(state),
            Self::Str(text) => text.hash(state),
            Self::Array(entries) => entries.hash(state),
            Self::Class(class) => class.hash(state),
            Self::Found(row) => {
                row.name.hash(state);
                row.built
                    .as_ref()
                    .map(|built| std::sync::Arc::as_ptr(built).addr())
                    .hash(state);
            }
        }
    }
}

impl FieldDefault {
    /// A `decimal` default from its sign, mantissa and scale, or `None` when
    /// the parts are no `decimal` (`crate::Decimal::new`'s bounds).
    #[must_use]
    pub fn decimal(negative: bool, mantissa: u128, scale: u8) -> Option<Self> {
        crate::Decimal::new(negative, mantissa, scale).map(Self::Decimal)
    }

    /// A fresh [`Value`] for this default, owning one reference to whatever it
    /// allocated.
    ///
    /// Reachable outside this crate because a decoder is the second reader:
    /// [`CodecField::default`] is this same recipe carried to a door with no
    /// call site to emit the constant at, and `nvs_stdlib::json` materializes
    /// it there.
    #[must_use]
    pub fn materialize(&self) -> Value {
        match self {
            Self::Bool(v) => Value::bool(*v),
            Self::Int(v) => Value::int(*v),
            Self::Uint(v) => Value::uint(*v),
            Self::EnumInt(v) => Value::enum_int(*v),
            Self::EnumUint(v) => Value::enum_uint(*v),
            Self::Float(v) => Value::float(*v),
            Self::Decimal(v) => Value::decimal(*v),
            Self::Str(s) => Value::text(s),
            Self::EmptyArray => Value::array(crate::NvsArray::new()),
            Self::Array(entries) => {
                let mut array = crate::NvsArray::with_capacity(entries.len());
                for (key, value) in entries {
                    array.set(crate::NvsStr::new(key.as_bytes()), value.materialize());
                }
                Value::array(array)
            }
            Self::Null => Value::null(),
            Self::Unset => Value::unset(),
            #[expect(
                unsafe_code,
                reason = "`ClassAddr::of` requires a descriptor that outlives every value \
                          made from its address"
            )]
            Self::Class(addr) => unsafe {
                Value::class_desc(std::ptr::with_exposed_provenance::<ClassDesc>(addr.0))
            },
            // An immortal row owns no count, so the value is handed out as it
            // is. A row not linked yet is never materialized.
            Self::Found(row) => row
                .built
                .as_ref()
                .map_or_else(Value::null, |built| built.value()),
        }
    }
}

/// What one [`CodecField`] decodes to: the closed set of runtime
/// representations `rule:core-classes/derive-property-list`'s
/// codec-reachable types collapse to once the checker's qualifiers and
/// nominal identity are erased.
///
/// Deliberately not `Tag`: a wire type is a *decode target* rather than a
/// value's current shape, so `Mixed` and `Opaque` have no tag and `Tag::Str`
/// would answer for both `string` and `bytes`, only one of which JSON can
/// carry.
///
/// Deliberately **not** `#[non_exhaustive]`: a variant added here is a wire
/// type gained, and every decoder in the workspace should stop compiling until
/// it has a case for it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum CodecTy {
    /// `bool`.
    Bool,
    /// `int`.
    Int,
    /// `uint` — the same JSON number as [`Self::Int`], range-checked.
    Uint,
    /// `float`; a JSON integer widens into one.
    Float,
    /// `decimal` — `rule:types/decimal`'s exact scalar, and never [`Self::Float`]:
    /// the two are not assignable to each other in the language, and a decoder
    /// that reached one through the other would round away the digits the type
    /// exists to keep.
    Decimal,
    /// `string`.
    Str,
    /// `bytes` — `rule:types/bytes`'s octet string. A column type and not a JSON
    /// one, which is why this is a wire type of its own rather than
    /// [`Self::Str`]: `rule:core-classes/db-column-types` maps the binary
    /// families to it, and `nvs_types::derive`'s JSON half never produces it.
    Bytes,
    /// A `Core` value type that crosses a JSON document as one string —
    /// `Core\Time`'s `Date`, `TimeOfDay`, `Instant`, `DateTime`, `Duration` and
    /// `Zone`, and `Core\Uuid`. It is carried as a value rather than as a nested
    /// object, so it is not [`Self::Class`]: it declares no codec for a decoder
    /// to run. Which class, and so which text, rides on [`CodecField::class`].
    /// A row reads it as it reads a [`Self::Class`]: a driver builds the
    /// instance out of the column's own components before hydration reads it,
    /// and the decode asks whether that is the class the field declared.
    ValueText,
    /// `mixed` — whatever the document held, unchecked
    /// (`rule:types/declaration`).
    Mixed,
    /// Another class that carries a codec of its own — `rule:core-classes/derive-property-list`'s "another
    /// class that itself has a codec", decoded by running that class's own
    /// field list over the nested JSON object.
    ///
    /// *Which* class is not in this enum, because a wire type is `Copy` and a
    /// class identity is a pointer somebody has to resolve: the label rides on
    /// [`CodecField::class`] and the descriptor it resolves to on
    /// [`ClassDesc::codec_class`].
    Class,
    /// An `array<T>` of one of the wire types above — `rule:core-classes/derive-property-list`'s list
    /// field, decoded by running the *element's* wire type once per position.
    ///
    /// The element rides on [`CodecField::element`] rather than inside this
    /// variant for the same reason a class identity does not: this enum is
    /// `Copy` and a recursive variant is not. What nests instead is
    /// [`CodecElement`], so an `array<array<T>>` describes every level of
    /// itself and a list element is itself a `List` as often as the
    /// declaration says.
    List,
    /// An enum — `rule:core-classes/derive-property-list`'s enum field, decoded as a membership test
    /// rather than as a construction: a case at run time is the integer behind
    /// it under the enum tag (`rule:enums/representation`), so what a decode
    /// produces is that integer, written with [`Value::enum_int`] or
    /// [`Value::enum_uint`] by the enum's backing type.
    ///
    /// The roster of accepted values rides on [`CodecField::cases`] for
    /// [`Self::Class`]'s reason: this enum is `Copy` and a case list is not.
    Enum,
    /// An inline shape reached as a field — `rule:types/shape-type`'s
    /// `{ name: T }` written as a property's declared type, decoded by running
    /// that shape's own contract over the nested JSON object.
    ///
    /// **Two resolved pointers, where every other wire type needs at most
    /// one**, which is why this is not [`Self::Class`]: a shape class is keyed
    /// on its field *names* alone (`nvs_ir::lower::shape_class_label`), so the
    /// descriptor a decode constructs rides on [`CodecField::class`] exactly as
    /// a nested class's does, and the per-field wire types the class cannot
    /// carry ride beside it on [`CodecField::shape`], as the key of the
    /// [`ShapeCodec`] a `decodeAs<{ n: int }>` call site is handed.
    Shape,
    /// A declared type no wire type describes — a `callable`, an `object`, a
    /// union of two non-`null` arms.
    ///
    /// `rule:core-classes/derive-property-list`'s reachable test refuses such a
    /// field at the declaration that wrote it, so this is what the erasure
    /// answers *while* that refusal is still being collected rather than a
    /// decoder's missing case: nothing the reachable set admits erases here,
    /// every depth of `array<…>` and every inline shape included. A decoder
    /// that meets one faults naming the field rather than guessing a value.
    Opaque,
}

/// The closed set of backing values a [`CodecTy::Enum`] accepts, and which of
/// `rule:enums/one-backing-type`'s two integer types they are.
///
/// A decode is a membership test against this and nothing else. There is no
/// object to construct and no case name to look up, because a case is
/// indistinguishable from its backing integer by the time it is a [`Value`];
/// a document holding an integer no case declares is a bad document, reported
/// as one of `rule:core-classes/derive-reports-every-field`'s issues rather than as a fault.
#[derive(Clone, Debug, Hash)]
pub struct EnumCases {
    /// Whether the enum is `uint`-backed, which is the whole of what decides
    /// between a [`Value::int`] and a [`Value::uint`] on a hit.
    pub unsigned: bool,
    /// Every declared case's value, ascending, so a lookup is a binary search.
    ///
    /// Widened to `i128` so one field answers for both backings without a
    /// lossy cast — `nvs_ir::lower::convert` normalizes an enum's cases the
    /// same way, for the same reason.
    pub values: Vec<i128>,
}

/// `rule:types/single-value-types`'s set of allowed values, as a derived codec
/// field carries it: the closed list a decoded `string` or `int` must be one
/// of.
///
/// The field's [`CodecTy`] is the base type, [`CodecTy::Str`] or
/// [`CodecTy::Int`], so a decoder reads the value exactly as it reads that type
/// and asks this one more question after. Encode asks nothing: the static type
/// already holds the value to the set.
///
/// The values are in the order the interned union lists them, which is the
/// order the checked conversion's message names them in. A lookup is a linear scan, since
/// a set of allowed values is a handful of literals written in a type.
///
/// **What it spends**, per `rule:programs/memory-priority`: one list per field
/// in the unit's own descriptor, O(declarations), and one membership test per
/// decoded field. Nothing per object.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AllowedValues {
    /// A set of single-value `string` types, each as its cooked text.
    Str(Vec<String>),
    /// A set of single-value `int` types.
    Int(Vec<i64>),
}

impl AllowedValues {
    /// Whether `value` is one of the set. A value of the wrong representation
    /// is not, which a decoder never meets: it reads the base type first.
    #[must_use]
    pub fn admits(&self, value: Value) -> bool {
        match self {
            Self::Str(texts) => value
                .as_str_bytes()
                .is_some_and(|bytes| texts.iter().any(|text| text.as_bytes() == bytes)),
            Self::Int(numbers) => value.as_int().is_some_and(|n| numbers.contains(&n)),
        }
    }

    /// The issue a decode reports for `value` when [`Self::admits`] is
    /// `false`, worded as the checked conversion's run-time message is:
    /// `` a `string` of 1 byte is not one of `"a"`, `"b"` ``. The operand is
    /// named by its length alone (`rule:types/conversion`).
    #[must_use]
    pub fn miss(&self, value: Value) -> String {
        format!(
            "{} is not one of {}",
            crate::helpers::rendered_operand(value),
            self.rendered()
        )
    }

    /// The set as the message names it, each value in backticks.
    #[must_use]
    pub fn rendered(&self) -> String {
        match self {
            Self::Str(texts) => texts
                .iter()
                .map(|text| format!("`{text:?}`"))
                .collect::<Vec<_>>()
                .join(", "),
            Self::Int(numbers) => numbers
                .iter()
                .map(|n| format!("`{n}`"))
                .collect::<Vec<_>>()
                .join(", "),
        }
    }
}

/// One declared `enum`'s whole shape — its rendered name, which of
/// `rule:enums/one-backing-type`'s two integer types its cases are constants
/// of, and every case by name.
///
/// [`ClassDesc`]'s counterpart for the one type that has no descriptor:
/// `rule:enums/representation` makes an enum case its backing integer at run
/// time, under an enum tag that names no enum, so nothing about a running value
/// can be asked what enum it came from and there is no class to hang the answer
/// on. `rule:enums/reflection` is
/// the one reader — `Core\Reflect\EnumInfo::of` reports a name and a closed
/// case list as ordinary structural metadata — and the shape is carried here
/// because the front end is the only place it exists: `nvs_types::enums`
/// resolves it, `nvs_ir::ir::Program::enums` carries it down, and
/// [`ClassTable::define_enum`] is what fills this.
///
/// It grants an enum nothing: no dispatch, no identity, nothing that acts on a
/// value. Everything here is what the declaration already published to the
/// checker.
///
/// **Cost:** one `String` per case plus the value, per declared enum, once per
/// process and never per instance — an enum has none.
#[derive(Clone, Debug)]
pub struct EnumDesc {
    /// The enum's rendered name, spelled as `Name::class` renders it and as
    /// `nvs_ir` labels a class — `Enum` or `Ns\Enum`.
    name: String,
    /// Whether the backing type is `uint`, which is the whole of what decides
    /// whether a case's value reads back as a [`Value::int`] or a
    /// [`Value::uint`].
    unsigned: bool,
    /// Every declared case as `(name, value)`, ascending by value and then by
    /// name. Ordered rather than hashed because it is answered as a list: the
    /// declaration's own order is not carried by anything below the parser, and
    /// a total order the runtime can state is worth more to a caller than one
    /// it would have to sort itself.
    ///
    /// Widened to `i128` for [`EnumCases::values`]' reason exactly — one field
    /// answers for both backings with no lossy cast.
    cases: Vec<(String, i128)>,
}

impl EnumDesc {
    /// The enum's rendered name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether the cases are constants of `uint` rather than of `int`.
    #[must_use]
    pub const fn unsigned(&self) -> bool {
        self.unsigned
    }

    /// Every declared case as `(name, value)`, in [`Self::cases`]' stated
    /// order.
    #[must_use]
    pub fn cases(&self) -> &[(String, i128)] {
        &self.cases
    }

    /// The value of the case named `case`, or `None` if this enum declares
    /// none.
    #[must_use]
    pub fn value_of(&self, case: &str) -> Option<i128> {
        self.cases
            .iter()
            .find(|(name, _)| name == case)
            .map(|(_, value)| *value)
    }
}

/// One class constant on a [`ClassDesc`] — everything
/// `Core\Reflect\ClassInfo`'s two constant members answer from, and nothing a
/// running program's `Foo::BAR` reads: an ordinary use of a constant is folded
/// at compile time and never reaches a descriptor.
///
/// It grants a class nothing on [`EnumDesc`]'s terms exactly. Every field is
/// what the declaration already published to the checker, and the value is the
/// one the checker folded it to in the declaring class's scope.
#[derive(Clone, Debug)]
pub struct ConstantDesc {
    /// The constant's name, as its declaration writes it.
    pub name: String,
    /// Whether code outside the declaring class may name it.
    pub public: bool,
    /// Whether it is declared `protected` — the second bit, on
    /// [`ClassLayout::protected_fields`]' terms, so a reflective read from a
    /// subclass's body reaches what an ordinary one there reaches.
    pub protected: bool,
    /// Whether the declaration's annotation carries `secret`, which is what
    /// makes a reflective read of the value refuse rather than launder:
    /// `nvs_types::layout::ClassConstant::secret` owns why the bit travels.
    pub secret: bool,
    /// The folded value, or [`ConstantValue::Opaque`] where the declaration's
    /// right-hand side has no compile-time value.
    pub value: ConstantValue,
}

/// A class constant's or an attribute payload field's compile-time value: one
/// variant for each value `nvs_types::defaults::ConstArg` folds a payload or a
/// constant to, plus the absence of one.
///
/// The runtime's own currency rather than `ConstArg`, which this crate cannot
/// see: `nvs-codegen` converts once per declared constant and payload field per
/// compiled unit, with no wildcard arm, so a value the folder gains is a compile
/// error there until it has a variant here.
///
/// **What it spends:** an array or an object is one `Vec` per nesting level,
/// held in the descriptor once per compiled unit, O(declarations). Nothing is
/// allocated per request until a reflective read builds the value.
#[derive(Clone, Debug, PartialEq)]
pub enum ConstantValue {
    /// `null`.
    Null,
    /// A `string` constant, already cooked — the bytes a `Value::str` holds.
    Str(String),
    /// An `int` constant, in `int`'s own range.
    Int(i64),
    /// A `uint` constant, such as an integer literal above `int`'s range.
    Uint(u64),
    /// A `bool` constant.
    Bool(bool),
    /// A `float` constant.
    Float(f64),
    /// A `decimal` constant.
    Decimal(crate::Decimal),
    /// A case of an `int`-backed enum, as its backing value. It is read back
    /// under the enum tag, as [`FieldDefault::EnumInt`] is, so `===` against
    /// the written case is `true`.
    EnumInt(i64),
    /// A case of a `uint`-backed enum, as its backing value.
    EnumUint(u64),
    /// An array: each key and value in written order, each value a
    /// `ConstantValue` again, so a list of lists and a map of arrays nest. A
    /// key is spelled as the folder spells it, as [`FieldDefault::Array`]'s is.
    Array(Vec<(String, ConstantValue)>),
    /// An anonymous object: the descriptor of its class, which `nvs-codegen`
    /// links as it links [`Self::Class`], and each field name and value in
    /// written order. `nvs-ir` registers the class for every anonymous object
    /// a payload or a constant holds, so the class exists with no literal of
    /// those field names in the program.
    Object(ClassAddr, Vec<(String, ConstantValue)>),
    /// A class reference: the descriptor of the class it names, which
    /// `nvs-codegen` links once every descriptor of the unit exists, as it
    /// links a [`FieldDefault::Class`].
    Class(ClassAddr),
    /// Declared, with no compile-time value: a constant whose right-hand side
    /// the checker's folder does not fold, such as one that reads another
    /// constant with no value of its own.
    ///
    /// **A stated bound, not a lost value.** Novis runs no second
    /// constant-expression evaluator, so a reflective read of one of these
    /// reports that it has no compile-time value rather than guessing at one.
    Opaque,
}

impl ConstantValue {
    /// A fresh [`Value`] for this constant, owning one reference to whatever
    /// it allocated, or `None` for [`Self::Opaque`]. An array and an anonymous
    /// object are built entry by entry, as [`FieldDefault::materialize`] builds
    /// an array, with the tags the call site of `Core\Attributes::get` lowers
    /// the same constant to.
    ///
    /// `nvs-codegen` gives a value with an [`Self::Opaque`] inside it no
    /// variant but [`Self::Opaque`], so a `None` is never partway through a
    /// build.
    ///
    /// **What it spends:** one allocation per string, array and object in the
    /// value, per call. `Core\Reflect` keeps what it builds for the rest of the
    /// request where the value holds no object.
    #[must_use]
    pub fn materialize(&self) -> Option<Value> {
        Some(match self {
            Self::Array(entries) => {
                let mut array = crate::NvsArray::with_capacity(entries.len());
                for (key, value) in entries {
                    array.set(crate::NvsStr::new(key.as_bytes()), value.materialize()?);
                }
                Value::array(array)
            }
            Self::Object(addr, fields) => {
                let class = std::ptr::with_exposed_provenance::<ClassDesc>(addr.0);
                #[expect(
                    unsafe_code,
                    reason = "`nvs-codegen` linked the address to a descriptor of the unit that \
                              holds this constant, and the unit outlives every read of it"
                )]
                let desc = unsafe { &*class };
                #[expect(
                    unsafe_code,
                    reason = "the same live descriptor, which outlives every instance of it"
                )]
                let object = unsafe { crate::NvsObj::new(class) };
                for slot in 0..object.field_count() {
                    object.set_field(slot, Value::unset());
                }
                for (name, value) in fields {
                    let value = value.materialize()?;
                    match desc.field_slot(name, 0) {
                        Some(slot) => object.set_field(slot, value),
                        None => {
                            #[expect(
                                unsafe_code,
                                reason = "`value` was built just now, and this is its one reference"
                            )]
                            unsafe {
                                value.release();
                            }
                        }
                    }
                }
                Value::object(object)
            }
            other => return other.scalar(),
        })
    }

    /// Whether the value holds an anonymous object at any depth. An object is
    /// a reference a program can write through, so `Core\Reflect` builds such
    /// a value at every read, as `Core\Attributes::get` does.
    #[must_use]
    pub fn holds_object(&self) -> bool {
        match self {
            Self::Object(..) => true,
            Self::Array(entries) => entries.iter().any(|(_, value)| value.holds_object()),
            _ => false,
        }
    }

    /// The value as a [`Value`], for every variant that is one word and needs
    /// no array or object built: `None` for [`Self::Array`], [`Self::Object`]
    /// and [`Self::Opaque`]. A string allocates its text, as
    /// [`FieldDefault::materialize`] does.
    fn scalar(&self) -> Option<Value> {
        Some(match self {
            Self::Null => Value::null(),
            Self::Str(text) => Value::text(text),
            Self::Int(value) => Value::int(*value),
            Self::Uint(value) => Value::uint(*value),
            Self::Bool(value) => Value::bool(*value),
            Self::Float(value) => Value::float(*value),
            Self::Decimal(value) => Value::decimal(*value),
            Self::EnumInt(value) => Value::enum_int(*value),
            Self::EnumUint(value) => Value::enum_uint(*value),
            #[expect(
                unsafe_code,
                reason = "`ClassAddr::of` requires a descriptor that outlives every value \
                          made from its address"
            )]
            Self::Class(addr) => unsafe {
                Value::class_desc(std::ptr::with_exposed_provenance::<ClassDesc>(addr.0))
            },
            Self::Array(_) | Self::Object(..) | Self::Opaque => return None,
        })
    }
}

/// One attached attribute on a [`ClassDesc`] — which declaration it is written
/// on, the name the named form gave it, and its payload folded field by field.
///
/// [`ConstantDesc`]'s shape one declaration out, and the visibility bits are
/// what it does not need: an attribute is written where the declaration is and
/// carries no modifier of its own, and a `secret` value cannot reach a payload
/// at all — `rule:attributes/payload-is-a-compile-time-constant` refuses one
/// where it is written, so there is no qualifier for a reflective read to
/// launder away. `nvs_types::layout::ClassAttribute` is the row this is
/// converted from, and owns the rest of why.
#[derive(Clone, Debug)]
pub struct AttributeDesc {
    /// The member the attribute is written on — the empty string for the class
    /// or interface declaration itself, a property's or method's name
    /// otherwise.
    pub member: String,
    /// The parameter of [`Self::member`] it is written on, or the empty string
    /// for every other attach site.
    pub parameter: String,
    /// The `type` alias the named form names, or the empty string for the bare
    /// form.
    pub name: String,
    /// The payload's fields in source order, each folded to the same currency
    /// a class constant travels in.
    ///
    /// [`ConstantValue::Opaque`] is a value's absence and not a field's, on
    /// [`ConstantDesc::value`]'s terms exactly: the field keeps its row, and
    /// `Core\Reflect\AttributeInfo::field` reports the bound rather than a name
    /// it does not know.
    pub fields: Vec<(String, ConstantValue)>,
}

/// What one position of a [`CodecTy::List`] field holds — the element's own
/// wire type, and, where that is another list, its element in turn.
///
/// The recursion is the whole point: an `array<array<Tag>>` is two of these
/// and a `Tag` at the bottom, so a decoder walks down the chain it was handed
/// instead of stopping one level in.
///
/// **The labels a wire type loses stay on the field**, not here. A chain of
/// lists bottoms out in exactly one node that is not a `List`, and that
/// terminal node is the only one that can name a class, a case roster or a
/// contract — so [`CodecField::class`], [`CodecField::cases`] and
/// [`CodecField::shape`] answer for it, and `nvs-codegen` resolves the two
/// pointers once per field at the depth it already resolves them at.
///
/// **What it spends**, per `rule:programs/memory-priority`: one allocation per
/// nesting level of a list field, in the compiled unit's own descriptor —
/// O(declarations in the program), never per request and never per document.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CodecElement {
    /// The element's wire type.
    pub ty: CodecTy,
    /// The element's own element, where [`Self::ty`] is [`CodecTy::List`], and
    /// `None` for every other one.
    pub element: Option<Box<CodecElement>>,
    /// Whether this position may be `null` — the element of an `array<?T>`.
    ///
    /// An encode writes `null` for a `null` here, and a decode keeps a `null`
    /// here and reports one anywhere else, under the element's path. **What it
    /// spends:** one flag check per element, and no allocation.
    pub nullable: bool,
}

impl CodecElement {
    /// A leaf: an element that is not itself a list, and not nullable.
    #[must_use]
    pub const fn leaf(ty: CodecTy) -> Self {
        Self {
            ty,
            element: None,
            nullable: false,
        }
    }

    /// A nullable leaf: the element of an `array<?T>` whose `T` is not a list.
    #[must_use]
    pub const fn nullable_leaf(ty: CodecTy) -> Self {
        Self {
            ty,
            element: None,
            nullable: true,
        }
    }

    /// The wire type at the bottom of this chain — the one node that is not a
    /// [`CodecTy::List`], which is the node [`CodecField::class`] and its two
    /// siblings carry the labels of.
    #[must_use]
    pub fn terminal(&self) -> CodecTy {
        let mut at = self;
        while let Some(inner) = &at.element {
            at = inner;
        }
        at.ty
    }

    /// Whether any node of this chain satisfies `test` — how a decoder asks
    /// its "do I have a case for every level of this" question once rather
    /// than per level.
    #[must_use]
    pub fn any(&self, test: impl Fn(CodecTy) -> bool) -> bool {
        let mut at = self;
        loop {
            if test(at.ty) {
                return true;
            }
            match &at.element {
                Some(inner) => at = inner,
                None => return false,
            }
        }
    }
}

/// One field of a class's derived JSON codec: the wire key, the slot it is
/// read from, the constructor position it is written to, and what a decode
/// must produce for it.
///
/// One struct shared by every crate that touches it — `nvs_types::derive`
/// produces the declaration half, `nvs_ir::lower::lower_file` joins the slot
/// and constructor indices in, `nvs-codegen` copies it here — so a field
/// added to the wire contract cannot reach the runtime under a different
/// shape than it left the checker.
#[derive(Clone, Debug, Hash)]
pub struct CodecField {
    /// The JSON key: the property's own name, or `#[Json\Field(name: "…")]`.
    pub key: String,
    /// The field slot an encode reads and a decode's `new` ends up writing.
    pub slot: usize,
    /// This field's position in the constructor's parameter list — `rule:core-classes/derive-property-list`'s "every field is a same-named constructor parameter", resolved to
    /// an index so a decoder needs no name lookup. `None` for a field of a
    /// class that writes its own `fromJson`: no generated decode runs for it,
    /// so the field needs no constructor parameter. An `Option` and not a
    /// sentinel index, because a sentinel is an invariant every reader would
    /// have to remember; every generated decoder reads this through a bounds
    /// check that already ends in an internal error.
    pub param: Option<usize>,
    /// What a decode has to produce for this field.
    pub ty: CodecTy,
    /// What each position holds when [`Self::ty`] is [`CodecTy::List`], and
    /// `None` for every other one.
    ///
    /// Itself a [`CodecTy::List`] as often as the declaration nests one, which
    /// is what [`CodecElement`] exists for.
    pub element: Option<CodecElement>,
    /// The class's label when a class identity is what the erasure above
    /// dropped: the field's own class for a [`CodecTy::Class`] or a
    /// [`CodecTy::ValueText`], the *terminal element's* for a
    /// [`CodecTy::List`] at any depth, and `None` for every other wire type.
    ///
    /// The *declaration* half of a nested field, which is all a front-end
    /// crate can say: a descriptor does not exist until `nvs-codegen` has
    /// defined every class of the unit, and a class may hold a field of its
    /// own type. [`ClassTable::set_codec`] takes the resolved pointers beside
    /// this list, and [`ClassDesc::codec_class`] reads one back.
    pub class: Option<String>,
    /// The accepted backing values where [`Self::ty`] is [`CodecTy::Enum`],
    /// or where [`Self::element`]'s terminal is — the *element's* roster in
    /// that second case, exactly as [`Self::class`] holds the element's label.
    /// `None` for every other wire type.
    pub cases: Option<EnumCases>,
    /// The set of allowed values where the declared type is one — `"a"|"b"`
    /// or `1|2`, with [`Self::ty`] its base type — or where [`Self::element`]'s
    /// terminal is, on [`Self::cases`]' terms. `None` for every other type.
    pub allowed: Option<AllowedValues>,
    /// The wire contract's key when [`Self::ty`] is [`CodecTy::Shape`] — or
    /// when [`Self::element`]'s terminal is, an `array<{ n: int }>` naming its
    /// element's contract here exactly as it names that element's class on
    /// [`Self::class`]. `None` for every other wire type —
    /// `nvs_ir::lower::shape_codec_key`'s
    /// rendering of the nested shape, which `nvs-codegen` resolves to a
    /// [`ShapeCodec`] address in the second pass [`Self::class`] is resolved in.
    ///
    /// A second label beside [`Self::class`] rather than one label answering
    /// for both, because the two sharings are not the same sharing: `{ n: int }`
    /// and `{ n: string }` are one class and two contracts, so a shape field
    /// names its class *and* this.
    pub shape: Option<String>,
    /// Whether the declared type admits `null` — `rule:core-api/required-optional-and-nullable`'s second
    /// column, which is a property of the *type* and says nothing about
    /// whether the key may be absent.
    pub nullable: bool,
    /// Whether a document must carry [`Self::key`] at all —
    /// `rule:core-api/required-optional-and-nullable`'s first column, and the
    /// independent question [`Self::nullable`] deliberately does not answer.
    ///
    /// A derived field is required exactly when its constructor parameter
    /// declares no default, which is that rule's "optionality belongs to the
    /// default" read off the one declaration that carries it. A shape field is
    /// required exactly when it was written without `?`
    /// (`rule:types/shape-type`), so the two spellings reach one decoder
    /// through one column rather than through a branch on which of them built
    /// the descriptor.
    pub required: bool,
    /// The constant the constructor parameter's own `= <literal>` default
    /// evaluates to, which is what fills [`Self::key`] when a document does not
    /// carry it — `rule:core-api/required-optional-and-nullable`'s
    /// default-bearing rows, answered at a door that is not a call site.
    ///
    /// `Some` exactly where a derived field's parameter declares a default, so
    /// it is `None` for every required field, for every shape field — a shape
    /// declares no constructor, and an absent optional key of one is the
    /// never-written marker rather than a value — and for a field whose
    /// declaration named no parameter at all, which `nvs_types::derive` has
    /// already refused.
    ///
    /// **What it spends**, per `rule:programs/memory-priority`: one
    /// [`FieldDefault`] per defaulted field in the unit's own descriptor —
    /// O(declarations in the program), never per request — plus, where the
    /// constant is a string, the one allocation per decode the omitted
    /// argument would itself have made.
    pub default: Option<FieldDefault>,
}

/// The wire contract of one **inline shape** written as a type argument —
/// `rule:types/shape-type`'s `{ name: T }` read as a codec, which is what a
/// member hydrating into a shape decodes against.
///
/// The same list [`ClassDesc::codec`] holds for a class, carried *beside* a
/// descriptor instead of on one, because a shape class is keyed on its field
/// names alone (`nvs_ir::lower::shape_class_label`): `{ n: int }` and
/// `{ n: string }` are one class and one [`ClassDesc`], so the per-field wire
/// types have nowhere on the descriptor to live. `nvs-ir`'s module docs own
/// that choice, the one it was taken against, and what it costs.
///
/// One of these per distinct shape *type*, not per call site — whoever defines
/// them decides that sharing, since this table has no way to compare two field
/// lists for the same meaning.
#[derive(Debug)]
pub struct ShapeCodec {
    /// Every field of the shape, in the sorted field-name order the shape
    /// class lays its slots out in — so a field's index is its slot and its
    /// [`CodecField::param`] alike, and nothing has to join two orders.
    fields: Vec<CodecField>,
    /// One entry per [`Self::fields`] entry, null except where the field names
    /// a class — [`ClassDesc::codec_class`]'s convention, resolved in the same
    /// second pass and for the same reason.
    classes: Vec<*const ClassDesc>,
    /// One entry per [`Self::fields`] entry, null except where the field is
    /// itself an inline shape — [`ClassDesc::codec_shapes`]' convention, which
    /// is what makes `{ outer: { inner: int } }` decode rather than stop one level
    /// down.
    shapes: Vec<*const ShapeCodec>,
}

impl ShapeCodec {
    /// Every field this shape decodes, in slot order.
    #[must_use]
    pub fn fields(&self) -> &[CodecField] {
        &self.fields
    }

    /// The descriptor the `index`th field decodes into, or `None` where that
    /// field names no class — [`ClassDesc::codec_class`], indexed the same way
    /// and for its reason.
    #[must_use]
    pub fn class(&self, index: usize) -> Option<*const ClassDesc> {
        match self.classes.get(index) {
            Some(desc) if !desc.is_null() => Some(*desc),
            _ => None,
        }
    }

    /// The contract the `index`th field decodes against, or `None` where that
    /// field is not itself an inline shape — [`Self::class`]'s twin, on
    /// [`ClassDesc::codec_shape`]'s terms.
    #[must_use]
    pub fn shape(&self, index: usize) -> Option<*const ShapeCodec> {
        match self.shapes.get(index) {
            Some(codec) if !codec.is_null() => Some(*codec),
            _ => None,
        }
    }
}

impl ClassLayout {
    /// A layout with `name` and `fields` and nothing else told: every per-slot
    /// list empty, no constant, no attribute and no parent.
    fn new(name: String, fields: Vec<String>) -> Self {
        Self {
            name,
            fields,
            field_tags: Vec::new(),
            secret_fields: Vec::new(),
            secret_returns: Vec::new(),
            secret_params: Vec::new(),
            public_fields: Vec::new(),
            protected_fields: Vec::new(),
            readonly_fields: Vec::new(),
            lateinit_fields: Vec::new(),
            field_types: Vec::new(),
            field_classes: Vec::new(),
            field_checks: Vec::new(),
            constants: Vec::new(),
            attributes: Vec::new(),
            parent: None,
        }
    }
}

/// A descriptor reads its layout's facts as its own: `desc.fields` is the
/// shared layout's. A write goes through [`ClassTable`], which copies a
/// shared layout before it writes.
impl std::ops::Deref for ClassDesc {
    type Target = ClassLayout;

    fn deref(&self) -> &ClassLayout {
        &self.layout
    }
}

impl ClassDesc {
    /// The class's rendered name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether this address really is a descriptor a [`ClassTable`] built,
    /// for a debug assertion where a class value's word is read as one.
    #[cfg(debug_assertions)]
    #[must_use]
    pub fn is_descriptor(&self) -> bool {
        self.mark == DESCRIPTOR_MARK
    }

    /// Every other class and interface an instance of this one also is, as the
    /// addresses [`ClassDesc::conforms_to`] compares against. Reading the slice
    /// dereferences none of them.
    #[must_use]
    pub fn conforms(&self) -> &[*const ClassDesc] {
        &self.conforms
    }

    /// Whether this class is the one an
    /// `rule:types/anonymous-object` anonymous object
    /// constructs, rather than one a `class` declaration named.
    ///
    /// Read off the label `nvs_ir::lower::shape_class_label` mints —
    /// `$shape{x,y}` — because that label is the only mark a shape class
    /// carries. Every structural test that would answer the same question
    /// ("no methods, no codec, no constructor") is also true of an ordinary
    /// class a program wrote and did not opt into a wire format, and
    /// `rule:core-classes/derive-generates-what-is-missing` requires
    /// those to stay refused. `$` cannot start an Novis identifier, so no
    /// declared class collides with the prefix — the guarantee the label
    /// itself already relies on.
    ///
    /// The one reader is `nvs_stdlib::json`'s encoder, which spells a shape as
    /// a JSON object; `tests/conformance/core/json-encodes-a-shape-as-an-object.nvst`
    /// is what holds this spelling and the label's together, since the two
    /// crates cannot see each other. A shape a `Core` member builds carries the
    /// same label (`nvs_stdlib::instance`'s shape roster), so it is a shape here too.
    #[must_use]
    pub fn is_shape(&self) -> bool {
        self.name.starts_with("$shape{")
    }

    /// Whether this is a generator's synthesized state class, which
    /// `nvs_ir::lower::generator` labels `{name}$gen`. The label is the one
    /// mark every state class carries: [`Self::unwind_entry`] is only there
    /// when the body owes a `finally`. `$` cannot appear in an Novis
    /// identifier, so no declared class collides with the suffix.
    ///
    /// The reader is `rule:classes/graph-copy`'s walk, which refuses a
    /// generator; `tests/conformance/core/cache-an-entry-is-a-copy-that-shares-nothing-with-the-request.nvst`
    /// is what holds this spelling and the lowering's together.
    #[must_use]
    pub fn is_generator(&self) -> bool {
        self.name.ends_with("$gen")
    }

    /// Whether an instance of this class is a callable rather than an object of
    /// a declared class — the bit [`ClassTable::set_callable`] writes, and the
    /// one answer [`crate::callable::call_callable`] and
    /// `rule:classes/graph-copy`'s walk both ask.
    ///
    /// Not a question about the method table: the field's own docs say why a
    /// declared `invoke` is the wrong test, and a class carrying this bit is
    /// the only kind either reader treats as callable.
    #[must_use]
    pub fn is_callable(&self) -> bool {
        self.is_callable
    }

    /// Whether the class implements `Core\Router\Responder` — the bit
    /// [`ClassTable::set_responder`] writes, and the one answer
    /// `Core\Router::dispatch` asks before it hands a returned value on.
    #[must_use]
    pub fn is_responder(&self) -> bool {
        self.is_responder
    }

    /// The hook that re-keys a copy of an instance of this class, where its
    /// array slots are identity-keyed stores — see the field.
    #[must_use]
    pub fn keyed_stores(&self) -> Option<Rekey> {
        self.keyed_stores
    }

    /// The hooks a collection class gives [`crate::revoke`] — see the field.
    #[must_use]
    pub fn collection_hooks(&self) -> Option<crate::revoke::CollectionHooks> {
        self.collection
    }

    /// Whether `object`, an instance of this class, keeps keys in its array
    /// slots that the record walk must not show — see the field.
    #[must_use]
    pub fn store_keys_private(&self, object: Value) -> bool {
        self.keys_private.is_some_and(|private| private(object))
    }

    /// Whether an instance of this class holds a host handle — the bit
    /// [`ClassTable::set_host_handle`] writes, and the second of the two marks
    /// `rule:classes/graph-copy`'s walk refuses a value on.
    #[must_use]
    pub fn holds_host_handle(&self) -> bool {
        self.holds_host_handle
    }

    /// Whether the compiler made this class for its own use — see the field.
    /// An anonymous object's class is data, so it answers `false`.
    #[must_use]
    pub fn is_compiler_made(&self) -> bool {
        self.compiler_made
    }

    /// Whether `nvs_stdlib::instance` defined this class — see the field.
    #[must_use]
    pub fn is_core(&self) -> bool {
        self.is_core
    }

    /// Whether two instances of this class can have different types that the
    /// class does not show. That is a class with type arguments, a generator,
    /// and a function. One `yield` or one `fn` in an `extend` block on
    /// `Core\ObjectMap<K, V>` is one class for every `V`.
    fn hides_types(&self) -> bool {
        self.is_generic || self.is_callable || self.is_generator()
    }

    /// The slots `==` compares on an instance of this class, empty for a class
    /// compared by identity — see the field.
    #[must_use]
    pub fn value_slots(&self) -> &'static [usize] {
        self.value_slots
    }

    /// This class's `Core\Reflect\ClassInfo`, built once when the unit was
    /// finished, or `None` for a descriptor no unit table described: a `Core`
    /// class's, and one a native test built by hand.
    #[must_use]
    pub fn description(&self) -> Option<Value> {
        (self.description.tag() == Some(Tag::Object)).then_some(self.description)
    }

    /// Whether the class can have no instances — see the field.
    #[must_use]
    pub fn has_no_instances(&self) -> bool {
        self.no_instances
    }

    /// Whether the class implements `Revocable` — see the field.
    #[must_use]
    pub fn is_revocable(&self) -> bool {
        self.revocable
    }

    /// The full name of the class this one extends — see the field.
    #[must_use]
    pub fn parent(&self) -> Option<&str> {
        self.parent.as_deref()
    }

    /// Whether a `Core` class stated the type of each slot — see the field.
    #[must_use]
    pub fn states_slot_types(&self) -> bool {
        self.states_slot_types
    }

    /// Whether `door` may make or copy an instance of this class by name, and
    /// the reason when it may not. It is the one question every such door
    /// asks, so the doors cannot come to disagree about a class.
    ///
    /// | Class | [`Door::Bytes`] | [`Door::Copy`] | [`Door::Construct`] |
    /// |---|---|---|---|
    /// | declared by the program | crosses | crosses | made |
    /// | the same with a `secret` property | refused | refused | made |
    /// | `abstract`, or an interface | refused | refused | refused |
    /// | an anonymous object's `$shape{…}` class | crosses | crosses | refused |
    /// | a callable's or a generator's class | refused | refused | refused |
    /// | every other class the compiler made | refused | refused | refused |
    /// | a `Core` class that holds a host handle | refused | refused | refused |
    /// | a `Core` class that states its slot types | crosses | crosses | refused |
    /// | every other `Core` class | refused | crosses | refused |
    ///
    /// A copy boundary refuses a callable, a generator, a host handle and a
    /// compiler-made class because their slots mean nothing on the other side.
    /// It refuses a class with no instances because no instance of it was ever
    /// encoded, so bytes that name one are forged. The bytes carrier also
    /// refuses a `Core` class that does not state its slot types, because
    /// `decode` checks every slot it fills against a stated type. The live
    /// carrier copies an object a `Core` member made, so it needs no check.
    ///
    /// `construct` makes what `new` makes in a program that declares the
    /// class. A `Core` instance is made by a `Core` member and no constructor
    /// of one reaches the runtime, and an anonymous object has no name a
    /// program writes.
    ///
    /// **What it spends:** a few flag reads, and at a copy boundary one scan of
    /// the `secret` flags. The sentence is built only on a refusal.
    #[must_use]
    pub fn refusal(&self, door: Door) -> Option<Refusal> {
        let name = self.name();
        let kind = if self.is_callable() {
            Some(
                "a callable captures variables from the code that created it, so it has no \
                 meaning on the other side of a copy boundary"
                    .to_owned(),
            )
        } else if self.is_generator() {
            Some(GENERATOR_REFUSAL.to_owned())
        } else if self.holds_host_handle() {
            Some(format!(
                "a {name} holds a handle onto something this side of the boundary opened, so it \
                 has no meaning on the other side of a copy boundary — pass what identifies the \
                 resource and open it there"
            ))
        } else if self.is_compiler_made() {
            Some(format!(
                "`{name}` is a class the compiler made for its own use, so it has no meaning on \
                 the other side of a copy boundary"
            ))
        } else {
            None
        };
        match door {
            Door::Copy | Door::Bytes => {
                if let Some(sentence) = kind {
                    return Some(Refusal::Kind(sentence));
                }
                if door == Door::Bytes && self.is_core && !self.states_slot_types {
                    let refused = format!("`{name}` cannot be written to bytes or read from bytes");
                    return Some(Refusal::Kind(match self.bytes_refusal {
                        Some(reason) => format!("{refused}. {reason}"),
                        None => refused,
                    }));
                }
                if self.no_instances {
                    return Some(Refusal::NoInstances(no_instances_sentence(name)));
                }
                (0..self.field_count())
                    .find(|&index| self.field_is_secret(index))
                    .map(|index| {
                        Refusal::Secret(format!(
                            "{name}::${} is `secret` and does not cross a copy boundary unless it \
                             is revealed",
                            self.field_name(index).unwrap_or("?")
                        ))
                    })
            }
            Door::Construct => {
                if kind.is_some() || self.is_core || self.is_shape() {
                    return Some(Refusal::Kind(format!(
                        "`{name}` is not a class this program declares"
                    )));
                }
                self.no_instances
                    .then(|| Refusal::NoInstances(no_instances_sentence(name)))
            }
        }
    }

    /// How many [`Value`] slots an instance of this class has, including every
    /// ancestor's.
    #[must_use]
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    pub fn field_count(&self) -> usize {
        self.fields.len()
    }

    /// The first slot that holds a property: 1 for a revocable class, whose
    /// slot 0 is the hidden slot ([`crate::revoke`]), and 0 for every other
    /// class. A walk over a class's properties starts here.
    #[must_use]
    pub fn first_property_slot(&self) -> usize {
        usize::from(self.revocable)
    }

    /// Whether slot `index` is a hidden slot, which no walk of properties
    /// reads, copies or names: a revocable class's slot 0, or the added slot
    /// ([`ADDED_SLOT_NAME`]).
    #[must_use]
    pub fn is_hidden_slot(&self, index: usize) -> bool {
        (self.revocable && index == crate::revoke::HIDDEN_SLOT) || self.added_slot == Some(index)
    }

    /// The index of the added slot ([`ADDED_SLOT_NAME`]), or `None` for a
    /// class with no such slot.
    #[must_use]
    pub fn added_slot(&self) -> Option<usize> {
        self.added_slot
    }

    /// The slot `name` occupies on an instance of this class, or `None` if
    /// this class has no such field —
    /// `rule:types/erased-member-access`'s
    /// name-keyed fetch, which is what a read through an erased or widened
    /// view resolves through.
    ///
    /// `hint` is the slot the *static* type said the field was at, tried
    /// first: where the receiver's shape is the value's own shape — an
    /// anonymous object read straight back — that is one length-and-bytes comparison and the
    /// scan never runs. Where it is a widened view it is simply wrong, and the
    /// scan below is the answer. A linear scan and not a sorted index because
    /// a class's slot count is small and the hint carries the common case;
    /// [`ClassDesc::method`]'s binary search exists because a dispatch has no
    /// equivalent hint.
    #[must_use]
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    pub fn field_slot(&self, name: &str, hint: usize) -> Option<usize> {
        // A revocable class's hidden slot is no property, and a name a program
        // passes to reflection must never reach it.
        if (self.revocable && name == crate::revoke::HIDDEN_SLOT_NAME) || name == ADDED_SLOT_NAME {
            return None;
        }
        if self.fields.get(hint).is_some_and(|field| field == name) {
            return Some(hint);
        }
        self.fields.iter().position(|field| field == name)
    }

    /// The name of the field at slot `index`, or `None` past the last slot.
    ///
    /// The inverse of [`Self::field_slot`], and it exists for the one reader
    /// that walks *every* slot rather than resolving one name: `rule:errors/diagnostic-record`'s
    /// Object node carries a class's declared properties in slot order, which
    /// is what `nvs_stdlib::debug` builds. Compiled code still never reaches
    /// here — a `$obj->prop` on a named class is a fixed offset.
    #[must_use]
    pub fn field_name(&self, index: usize) -> Option<&str> {
        // A revocable class's hidden slot is no property, so it has no name a
        // reader could print or look up.
        if self.is_hidden_slot(index) {
            return None;
        }
        self.fields.get(index).map(String::as_str)
    }

    /// The one [`Tag`] slot `index`'s declared type admits, or `None` where
    /// it admits several or where nothing told this class its field types —
    /// see [`ClassLayout::field_tags`], which owns both readings of `None`.
    #[must_use]
    pub fn field_tag(&self, index: usize) -> Option<Tag> {
        self.field_tags.get(index).copied().flatten()
    }

    /// Whether slot `index`'s declared type carries `rule:security/secret-qualifier`'s `secret`
    /// qualifier — `rule:errors/record-transformations`'s redaction row, asked of an instance because
    /// that is all a dump has.
    ///
    /// `false` for a slot nothing told this class about, and for every slot of
    /// a class the compiler synthesized rather than laid out from a
    /// declaration. That is the safe direction here only because a *declared*
    /// `secret` property always reaches the join that fills this — see
    /// [`ClassLayout::secret_fields`]. It is deliberately not
    /// [`Self::field_tag`]'s `Option`, which distinguishes "unknown" from
    /// "admits several": there is no third answer to whether a type carries a
    /// qualifier.
    #[must_use]
    pub fn field_is_secret(&self, index: usize) -> bool {
        self.secret_fields.get(index).copied().unwrap_or(false)
    }

    /// Whether any slot of this class is `secret`: [`Self::field_is_secret`] asked of every
    /// slot at once.
    #[must_use]
    pub fn has_secret_field(&self) -> bool {
        self.secret_fields.contains(&true)
    }

    /// Whether the method `name` of this class declares a return type that
    /// carries `secret` — [`ClassLayout::secret_returns`] asked of one name.
    #[must_use]
    pub fn method_returns_secret(&self, name: &str) -> bool {
        self.secret_returns
            .binary_search_by(|held| held.as_str().cmp(name))
            .is_ok()
    }

    /// The method that gives a secret value to a reader of this class as the
    /// iteration interface `interface` with `mixed` for each argument, such as
    /// `Iterable<mixed>`. `None` for a class whose values carry no `secret`,
    /// and for any other interface.
    ///
    /// It says nothing about whether the class implements `interface`, so a
    /// caller tests that too. **Cost:** one test of an empty list for a class
    /// with no method that returns a secret.
    #[must_use]
    pub fn secret_walk(&self, interface: &str) -> Option<&'static str> {
        if self.secret_returns.is_empty() {
            return None;
        }
        let read: &[&'static str] = match interface {
            "Iterable" => &["iterate"],
            "Iterator" => &["current"],
            "KeyedIterable" => &["iterateKeyed"],
            "KeyedIterator" => &["key", "current"],
            _ => &[],
        };
        read.iter()
            .copied()
            .find(|name| self.method_returns_secret(name))
    }

    /// Whether an object of this class is a value of the class or interface
    /// `label`, for a check of a value nothing else compared. With
    /// [`TypeArguments::Unknown`], a class whose iteration gives secret values
    /// is no `Iterable<mixed>` ([`Self::secret_walk`]).
    fn fits_label(&self, label: &str, arguments: TypeArguments) -> bool {
        self.conforms_to_name(label)
            && (arguments == TypeArguments::Proven || self.secret_walk(label).is_none())
    }

    /// Whether this type itself declares the method `name` with a parameter at
    /// `position` whose type carries `secret`. It answers for no supertype, so
    /// a caller asks each descriptor of [`Self::conforms`] too.
    #[must_use]
    pub fn declares_secret_param(&self, name: &str, position: u32) -> bool {
        self.secret_params
            .binary_search_by(|(held, at)| held.as_str().cmp(name).then(at.cmp(&position)))
            .is_ok()
    }

    /// Whether slot `index` is readable from outside this class — `rule:security/reflection-enforces-visibility`
    /// 's visibility check, asked of an instance because that is all a
    /// reflective walk has.
    ///
    /// `false` for a slot nothing told this class about, which is the opposite
    /// direction from [`Self::field_is_secret`] and the safe one in both cases:
    /// a class with no answer here is one no declaration laid out — a callable's
    /// environment, a generator's state, a `Core` class's own slots — and none
    /// of those has a property a program is entitled to read. A *declared*
    /// property always reaches the join that fills this, so the fallback is
    /// never the answer for a class a program wrote.
    #[must_use]
    pub fn field_is_public(&self, index: usize) -> bool {
        self.public_fields.get(index).copied().unwrap_or(false)
    }

    /// Whether slot `index` is declared `protected` — the bit that tells a
    /// member a subclass's own bodies reach from one only the declaring class
    /// does, which is the difference
    /// `rule:security/reflection-enforces-visibility`
    /// rests on and [`Self::field_is_public`] alone cannot carry.
    ///
    /// `false` for a slot nothing told this class, in [`Self::field_is_public`]'s
    /// direction and for its reason: the pair both bits are false for is
    /// `private`, so an unanswered slot is the one that refuses.
    /// [`crate::Ctx::field_is_visible_from`] is what asks.
    #[must_use]
    pub fn field_is_protected(&self, index: usize) -> bool {
        self.protected_fields.get(index).copied().unwrap_or(false)
    }

    /// Whether slot `index` is declared `readonly` — see
    /// [`ClassLayout::readonly_fields`]. `false` for a slot nothing told this class.
    #[must_use]
    pub fn field_is_readonly(&self, index: usize) -> bool {
        self.readonly_fields.get(index).copied().unwrap_or(false)
    }

    /// Whether slot `index` is declared `lateinit`, by this class or by the
    /// ancestor that declares it — see [`ClassLayout::lateinit_fields`]. `false` for
    /// a slot nothing told this class.
    #[must_use]
    pub fn field_is_lateinit(&self, index: usize) -> bool {
        self.lateinit_fields.get(index).copied().unwrap_or(false)
    }

    /// Every class constant this class answers, in declaration order with each
    /// ancestor's after its own — see [`Self::constants`].
    #[must_use]
    pub fn constants(&self) -> &[ConstantDesc] {
        &self.constants
    }

    /// Every attach site this class's own declaration carries, in source order
    /// — see [`Self::attributes`].
    #[must_use]
    pub fn attributes(&self) -> &[AttributeDesc] {
        &self.attributes
    }

    /// The constant named `name`, or `None` where this class declares and
    /// inherits none.
    ///
    /// By name rather than by index, because a constant claims no slot: there
    /// is no ordinal for a caller to have and nothing for one to be aligned
    /// against. The scan is over a roster of the size a declaration wrote, and
    /// it is reached only from a reflective member.
    #[must_use]
    pub fn constant(&self, name: &str) -> Option<&ConstantDesc> {
        self.constants.iter().find(|c| c.name == name)
    }

    /// The type slot `index` is declared with, as its declaration spells it —
    /// `"?int"`, `"array<string>"`, `"App\\User"`.
    ///
    /// `None` where no declaration named one: a slot of a class the compiler
    /// synthesized, and a slot of the exception tree `nvs_hir::errors` names,
    /// whose types `nvs_types::error_lib` seeds as interned ids rather than as
    /// text. That is an absence a caller reports as such — unlike
    /// [`Self::field_is_public`], where the unknown case is a privilege
    /// question and so answers `false` rather than "unknown".
    #[must_use]
    pub fn field_type(&self, index: usize) -> Option<&str> {
        self.field_types
            .get(index)
            .map(String::as_str)
            .filter(|ty| !ty.is_empty())
    }

    /// The labels of the classes an object written into slot `index` must
    /// conform to, or `None` where the slot's declared type is not only
    /// classes and `null`, or nothing told this class — see
    /// [`Self::field_classes`].
    #[must_use]
    pub fn field_classes(&self, index: usize) -> Option<&[String]> {
        self.field_classes.get(index)?.as_deref()
    }

    /// The declared type of slot `index` as a [`SlotCheck`], or `None` where
    /// the slot's tag and admitted classes already check all of it, or
    /// nothing told this class — see [`ClassLayout::field_checks`].
    #[must_use]
    pub fn field_check(&self, index: usize) -> Option<&SlotCheck> {
        self.field_checks.get(index)?.as_ref()
    }

    /// `Ok` when `value` fits slot `index`'s declared type: its one tag
    /// ([`Self::field_tag`]), the classes it admits ([`Self::field_classes`])
    /// and the rest of the type ([`Self::field_check`]). Otherwise the error is
    /// the sentence that refuses the value, naming this class and the property
    /// `name`.
    ///
    /// The check every store a typed read did not see makes, so that read can
    /// trust the type: [`write_erased_property`]'s, and [`crate::graph`]'s
    /// decoder's through [`NvsObj::check_fields`].
    ///
    /// # Errors
    ///
    /// The sentence above, when `value` does not fit.
    pub fn check_slot(&self, index: usize, name: &str, value: Value) -> Result<(), String> {
        let classes = self.field_classes(index);
        let refused = match check_declared(
            self.field_tag(index),
            classes,
            self.field_check(index),
            value,
            TypeArguments::Unknown,
        ) {
            Ok(()) => return Ok(()),
            Err(refused) => refused,
        };
        // The declared type as the source wrote it, where the class recorded
        // it. Otherwise the tag or the admitted classes say what they can.
        let (declared, written) = match refused {
            Mismatch::Tag { declared } => (
                self.field_type(index).map_or_else(
                    || format!("`{}`", declared.describe()),
                    |ty| format!("`{ty}`"),
                ),
                describe_value(value),
            ),
            Mismatch::Class(written) => (
                format!(
                    "`{}`",
                    self.field_type(index)
                        .map_or_else(|| classes.unwrap_or_default().join("|"), str::to_owned)
                ),
                written,
            ),
            Mismatch::Rest(written) => (
                self.field_type(index)
                    .map_or_else(|| "its declared type".to_owned(), |ty| format!("`{ty}`")),
                written,
            ),
        };
        // An anonymous object's class name is internal, and its members are
        // fields (`rule:types/erased-member-access`).
        Err(if self.is_shape() {
            format!(
                "field `{name}` of an anonymous object has the type {declared}, so {written} \
                 cannot be written to it"
            )
        } else {
            format!(
                "`{}` declares property `{name}` as {declared}, so {written} cannot be written \
                 to it",
                self.name()
            )
        })
    }

    /// Whether an ancestor that declares slot `index` takes `value`, which
    /// this class's own type of the slot did not. That is true only when this
    /// class or one between declares the property `covariant`
    /// (`rule:classes/a-covariant-type-is-checked-where-a-value-enters`).
    ///
    /// It compares the types themselves, not their spellings, so `?Animal`
    /// under `Animal|null` is not narrowed. A write that fits never asks: the
    /// walk runs only after [`Self::check_slot`] refused the value.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "a `conforms` entry belongs to the same table as this \
                  descriptor and outlives it — this type's own invariant, \
                  stated at the field"
    )]
    pub fn ancestor_admits(&self, index: usize, name: &str, value: Value) -> bool {
        self.conforms.iter().any(|&other| {
            let other = unsafe { &*other };
            other.fields.get(index).map(String::as_str) == Some(name)
                && other.check_slot(index, name, value).is_ok()
        })
    }

    /// Whether an instance of this class is also an instance of `other` —
    /// the whole of `$x is C`, and of a typed `catch`'s dispatch.
    ///
    /// # Safety
    ///
    /// `other` must refer to a descriptor that is still live, which every
    /// descriptor a live [`ClassTable`] owns is.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "comparing addresses reads nothing, but the caller still owes \
                  the liveness of the descriptor it names"
    )]
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    pub unsafe fn conforms_to(&self, other: *const ClassDesc) -> bool {
        if std::ptr::eq(self, other) || self.conforms.contains(&other) {
            return true;
        }
        if !self.is_core || other.is_null() {
            return false;
        }
        #[expect(unsafe_code, reason = "the caller guarantees `other` is live")]
        let other = unsafe { &*other };
        self.answers_natively(&other.name)
    }

    /// Whether this `Core` class is the interface `name` through a native
    /// member: `Comparable` when it carries [`Self::comparer`], and `Parses`
    /// when it carries [`Self::formatter`].
    ///
    /// A `Core` class satisfies those two interfaces with a native member,
    /// never a method row, so its descriptor names neither in
    /// [`Self::conforms`]: the interfaces are the program's descriptors, and a
    /// `Core` descriptor is the process's. The checker lets a program pass a
    /// `Core\Uuid` as a `Parses` on the same two fields, so `$x is Parses` and
    /// the checked build's parameter test give the checker's answer. **Cost:**
    /// one string compare, only for a `Core` instance whose class test missed.
    fn answers_natively(&self, name: &str) -> bool {
        match name {
            NATIVE_COMPARABLE => !self.compare.is_null(),
            NATIVE_PARSES => !self.format.is_null(),
            _ => false,
        }
    }

    /// [`Self::conforms_to`] asked **by name** — the same flattened set, read
    /// as the strings a written class name compares against rather than as the
    /// addresses only a holder of the table has.
    ///
    /// Safe where its twin is `unsafe` because it names no descriptor of its
    /// own: every pointer it follows is a [`Self::conforms`] entry, which
    /// belongs to the same [`ClassTable`] as this descriptor and so outlives
    /// it by that field's own invariant.
    ///
    /// Its caller is [`crate::Ctx::pending_conforms_to`], and through it
    /// `rule:testing/assertions-are-typed`'s `Core\Test::assertThrows`, whose expectation arrives as
    /// `ParseError::class`'s folded `string` constant — the same spelling this
    /// table names a class with.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "a `conforms` entry belongs to the same table as this \
                  descriptor and outlives it — this type's own invariant, \
                  stated at the field"
    )]
    pub fn conforms_to_name(&self, name: &str) -> bool {
        self.name == name
            || (self.is_core && self.answers_natively(name))
            || self
                .conforms
                .iter()
                .any(|&other| unsafe { (&*other).name == name })
    }

    /// Whether some other class or interface an instance of this one also is
    /// passes `test`. This descriptor itself is not asked.
    ///
    /// `crate::Ctx`'s visibility check asks it whether a `private` member a
    /// class has came down from an ancestor, which is the one case where the
    /// class has the member and did not declare it.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "a `conforms` entry belongs to the same table as this \
                  descriptor and outlives it — this type's own invariant, \
                  stated at the field"
    )]
    pub fn any_supertype(&self, test: impl Fn(&ClassDesc) -> bool) -> bool {
        self.conforms.iter().any(|&other| test(unsafe { &*other }))
    }

    /// The compiled address of the method this class answers `name` with —
    /// its own override if it declares one, otherwise the nearest ancestor's
    /// — or `None` if nothing in the chain declares a *body* for it.
    ///
    /// `None` is an ordinary answer, not a failure: an interface method with
    /// no default body has no code, and [`nvs_class_method`]'s caller supplies
    /// the statically resolved target as the fallback.
    #[must_use]
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    pub fn method(&self, name: &str) -> Option<*const u8> {
        self.method_row(name).map(|row| row.code)
    }

    /// The whole [`MethodRow`] `name` names — the address *and* the declared
    /// shape a caller holding only tagged values has to check its arguments
    /// against before it jumps.
    ///
    /// The same binary search [`ClassDesc::method`] makes, which is why that
    /// one is written over this rather than beside it: two searches over one
    /// table are two places for the precedence order to be read differently.
    #[must_use]
    pub fn method_row(&self, name: &str) -> Option<&MethodRow> {
        self.methods
            .binary_search_by(|row| (*row.name).cmp(name))
            .ok()
            .map(|index| &self.methods[index])
    }

    /// The [`HookRow`] for `property`'s `set` hook when `set`, its `get` hook
    /// otherwise — or `None` when the property declares that accessor nowhere
    /// in the chain, which is the ordinary answer for every unhooked property.
    ///
    /// `None` means "write the slot" rather than "the write fails": a property
    /// with no hook is its own storage, and
    /// `rule:types/erased-member-access`'s slot access is what a caller falls
    /// back to.
    #[must_use]
    pub fn hook_row(&self, property: &str, set: bool) -> Option<&HookRow> {
        self.hooks
            .binary_search_by(|row| row.property.as_str().cmp(property).then(row.set.cmp(&set)))
            .ok()
            .map(|index| &self.hooks[index])
    }

    /// How many methods this descriptor answers for — its own plus every
    /// inherited one.
    #[must_use]
    pub fn method_count(&self) -> usize {
        self.methods.len()
    }

    /// The method at `index` in name order, or `None` past the last one.
    ///
    /// [`Self::field_name`]'s twin, and it exists for the same single reader:
    /// the walk that wants *every* row rather than the one a dispatch names.
    /// `Core\Reflect\ClassInfo::methods` is that walk, and the order it
    /// inherits is the sort [`Self::methods`] is already kept in for
    /// [`Self::method_row`]'s binary search — which is what makes a reflective
    /// roster the same list on every run and every machine.
    #[must_use]
    pub fn method_at(&self, index: usize) -> Option<&MethodRow> {
        self.methods.get(index)
    }

    /// `rule:core-classes/derive-attribute`'s derived JSON field list, in declaration order — empty for a
    /// class carrying no `#[Json\Derive]`.
    ///
    /// Declaration order is the encode order, which is what makes an encoded
    /// document byte-deterministic across runs and machines
    /// (`rule:core-classes/derive-property-list`).
    #[must_use]
    pub fn codec(&self) -> &[CodecField] {
        &self.codec
    }

    /// The descriptor the `index`th codec field decodes into, or `None` where
    /// that field names no class — see [`Self::codec_classes`].
    ///
    /// Indexed by position in [`Self::codec`] rather than reached through the
    /// [`CodecField`] itself, because the field is shared with front-end
    /// crates that hold no descriptor to put in it.
    #[must_use]
    pub fn codec_class(&self, index: usize) -> Option<*const ClassDesc> {
        match self.codec_classes.get(index) {
            Some(desc) if !desc.is_null() => Some(*desc),
            _ => None,
        }
    }

    /// The contract the `index`th codec field decodes against, or `None` where
    /// that field names no inline shape — [`Self::codec_class`]'s twin, indexed
    /// the same way and for its reason.
    #[must_use]
    pub fn codec_shape(&self, index: usize) -> Option<*const ShapeCodec> {
        match self.codec_shapes.get(index) {
            Some(codec) if !codec.is_null() => Some(*codec),
            _ => None,
        }
    }

    /// `rule:core-classes/derive-attribute`'s derived **row** field list, in declaration order — empty for
    /// a class carrying no `#[Db\Derive]`.
    ///
    /// Unlike [`Self::codec`] the order is not an output order: there is no
    /// encoding half at all (`Core\Db\Codec` declares `fromRow`
    /// and nothing else), so this is read to *fill* a constructor and the
    /// order it is read in is the constructor's.
    #[must_use]
    pub fn db_codec(&self) -> &[CodecField] {
        &self.db_codec
    }

    /// The descriptor the `index`th [`Self::db_codec`] field decodes into, or
    /// `None` where that field names no class — [`Self::codec_class`]'s twin.
    #[must_use]
    pub fn db_codec_class(&self, index: usize) -> Option<*const ClassDesc> {
        match self.db_codec_classes.get(index) {
            Some(desc) if !desc.is_null() => Some(*desc),
            _ => None,
        }
    }

    /// How many parameters this class's `constructor` declares — see
    /// [`Self::codec`]'s companion field.
    #[must_use]
    pub fn ctor_arity(&self) -> usize {
        self.ctor_arity
    }

    /// The address of this class's native renderer, or `None` for a class
    /// carrying none — see [`Self::render`] for why it is not a method row.
    #[must_use]
    pub fn renderer(&self) -> Option<*const u8> {
        if self.render.is_null() {
            None
        } else {
            Some(self.render)
        }
    }

    /// The address of this class's native `compareTo`, or `None` for a class
    /// carrying none — see [`Self::compare`] for why it is not a method row.
    #[must_use]
    pub fn comparer(&self) -> Option<*const u8> {
        if self.compare.is_null() {
            None
        } else {
            Some(self.compare)
        }
    }

    /// The address of this class's native `format`, or `None` for a class
    /// carrying none — see [`Self::format`] for why it is not a method row.
    #[must_use]
    pub fn formatter(&self) -> Option<*const u8> {
        if self.format.is_null() {
            None
        } else {
            Some(self.format)
        }
    }

    /// The address of this class's [`GENERATOR_UNWIND_METHOD`] entry point, or
    /// `None` for a class that answers no such name — see [`Self::unwind`].
    #[must_use]
    pub fn unwind_entry(&self) -> Option<*const u8> {
        if self.unwind.is_null() {
            None
        } else {
            Some(self.unwind)
        }
    }
}

impl fmt::Debug for ClassDesc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClassDesc")
            .field("name", &self.name)
            .field("field_count", &self.fields.len())
            .field("conforms", &self.conforms.len())
            .field("methods", &self.methods.len())
            .finish()
    }
}

/// An index into a [`ClassTable`] — how Rust-side code names a class before it
/// has a raw descriptor pointer to bake into compiled code.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct ClassId(usize);

impl ClassId {
    /// The class's index in its table, which [`ClassTable::class_handle`] takes.
    #[must_use]
    pub const fn index(self) -> usize {
        self.0
    }
}

/// Every class one compiled unit declares, and the owner of their
/// [`ClassDesc`]s.
///
/// Each descriptor is boxed, so its address is stable for the table's whole
/// life even as later classes are defined — which is what lets
/// [`ClassTable::desc`] hand out a pointer `nvs-codegen` embeds in machine
/// code.
///
/// The table must outlive every instance of every class it defines, and every
/// compiled function that can allocate one. `nvs-codegen`'s compiled unit is
/// the natural owner.
#[derive(Debug, Default)]
pub struct ClassTable {
    /// Each allocated on its own, and deliberately so: `ClassTable::desc` hands
    /// out a raw pointer that `nvs-codegen` bakes into machine code, and a
    /// `Vec<ClassDesc>` would move every descriptor the next `define` reallocs.
    /// An `Arc`, so a later table of the same program can hold an unchanged
    /// descriptor at the same address ([`Self::share_class`]).
    ///
    /// **Memory:** one reference count per class, beside the descriptor.
    classes: Vec<std::sync::Arc<ClassDesc>>,
    /// Every inline shape's wire contract this unit's call sites wrote —
    /// boxed for the field above's reason, since `nvs-codegen` bakes one of
    /// these addresses too. Owned here rather than beside the descriptors
    /// because a shape's contract belongs to no class: see [`ShapeCodec`].
    #[expect(
        clippy::vec_box,
        reason = "each contract's address must survive later definitions;                   see `classes` above"
    )]
    shape_codecs: Vec<Box<ShapeCodec>>,
    /// Every `enum` the unit's files declare, plus every `Core` enum the
    /// checker seeded its table with — see [`EnumDesc`].
    ///
    /// Unboxed, unlike the two above, and that is the whole difference between
    /// them: no address of one is ever baked into machine code, because an enum
    /// case at run time is its backing integer under an enum tag that names no
    /// enum, so compiled code never reaches this at all. The one reader is `Core\Reflect\EnumInfo::of`,
    /// which arrives by name.
    enums: Vec<EnumDesc>,
    /// Every class's and enum's `Core\Reflect` description, written once by
    /// [`Self::set_descriptions`] before the table is shared. `None` for a
    /// table a native test built by hand.
    descriptions: Option<crate::descriptions::Descriptions>,
    /// Whatever keeps the code every [`MethodRow::code`] address points into
    /// mapped, handed over by [`Self::keep_code`]. The pages go when the last
    /// handle to this table goes, so they live exactly as long as the
    /// descriptors, which every instance and every frame already needs.
    code: Option<CodeOwner>,
}

/// The owner of a unit's executable pages, held for its `Drop` alone.
struct CodeOwner(
    #[expect(
        dead_code,
        reason = "held for its `Drop`: the method rows point into the pages it owns"
    )]
    std::sync::Arc<dyn std::any::Any + Send + Sync>,
);

impl fmt::Debug for CodeOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CodeOwner")
    }
}

/// A table is `Send` and `Sync` because a compiled unit is read by every core.
///
/// `rule:security/isolate-shares-nothing` lets exactly one thing cross an
/// isolate boundary — immutable compiled code — and this table is the runtime
/// half of it: `nvs_codegen::Unit` owns one behind a `std::sync::Arc`, and every
/// core resolving a request against that unit reads the same descriptors through
/// the same pointers. Without these two impls the `Arc` cannot leave the core
/// that compiled it, and the unit cache would have to be one per core.
///
/// The claim these make, and each half of why it holds:
///
/// - **Nothing here is interiorly mutable.** Every field of a [`ClassDesc`], a
///   [`MethodRow`], a [`ShapeCodec`] and an [`EnumDesc`] is a plain owned value
///   or a raw pointer;
///   the `Cell`s in this module are all in [`ObjHeader`] and [`LiveList`], which
///   are per-instance and per-request and reach nothing a table owns. So two
///   cores holding `&ClassTable` are two readers of frozen memory.
/// - **Mutation needs exclusive access, and the compiler is done before the
///   sharing starts.** Every method on this table that writes a descriptor takes
///   `&mut self` — an `Arc` hands that out only through `Arc::get_mut`, and only
///   while it is the sole handle. `nvs-codegen` runs all of them before it wraps
///   the table, so no core ever observes a half-filled descriptor.
/// - **The `*const ClassDesc` pointers cannot dangle on another thread.** Most
///   point at a descriptor this table holds in an `Arc` of its own, a shared one
///   included, because [`Self::share_class`]'s caller shares each class the
///   descriptor names too. The others are the parents
///   [`Self::define_conforming`] was given, whose caller keeps them alive
///   whenever the class they are parents of is used. Those belong to another
///   `ClassTable`, so what this doc says of a descriptor holds for them as well.
/// - **A description is never written after it is built.** Each
///   [`crate::descriptions::Descriptions`] object and string is immortal, so a
///   retain and a release compare its count and write nothing, and no member
///   writes one of its slots. Its `Cell`s are read-only memory in practice,
///   for `crate::object`'s § *An immortal instance is on no list at all*.
/// - **A [`MethodRow::code`] address is in executable pages this table keeps
///   mapped** through the `Send + Sync` owner [`Self::keep_code`] took, and
///   moving the address between threads is not the operation that needs a
///   contract — calling through it is, and every caller already carries that
///   `unsafe` itself.
///
/// What this does **not** say is that a `ClassDesc` may cross on its own: a bare
/// `*const ClassDesc` is still `!Send`, and the table is the unit of sharing
/// precisely because it is the thing that owns what the pointers point at.
#[expect(
    unsafe_code,
    reason = "the table is frozen before it is shared, and everything its raw \
              pointers address outlives it; the paragraphs above are the argument"
)]
// SAFETY: see the doc comment above. Nothing writes through a shared table,
// every mutator takes `&mut self` and runs before the table is wrapped, and
// every pointer addresses memory this table holds or that the caller of
// `define_conforming` keeps alive whenever its class is used.
unsafe impl Send for ClassTable {}

#[expect(
    unsafe_code,
    reason = "shared reads of a frozen table, on `Send`'s argument above"
)]
// SAFETY: as `Send` above. `&ClassTable` exposes reads only, so N concurrent
// readers see the same immutable descriptors.
unsafe impl Sync for ClassTable {}

impl ClassTable {
    /// An empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Keeps `owner` alive for as long as this table, so the pages it owns stay
    /// mapped while any handle to the table can still reach a method address.
    /// `nvs-codegen` gives it the unit's code before the table is shared.
    pub fn keep_code(&mut self, owner: std::sync::Arc<dyn std::any::Any + Send + Sync>) {
        self.code = Some(CodeOwner(owner));
    }

    /// Defines a class or interface.
    ///
    /// `fields` names every slot in slot order, *including* every ancestor's
    /// (see this module's docs), so its length is the total slot count; an
    /// interface's is empty, since nothing instantiates one. `parents` names
    /// the direct superclass and every directly implemented interface — each
    /// must already be defined in this same table, which the checker's own
    /// hierarchy pass already orders.
    ///
    /// The names are taken here rather than filled in afterwards the way
    /// [`ClassTable::set_codec`] and [`ClassTable::set_methods`] are: those
    /// two carry facts from a different table, or an address that does not
    /// exist yet, whereas a slot's name is the same fact as its existence.
    ///
    /// # Panics
    ///
    /// If a `parents` entry does not belong to this table.
    pub fn define(
        &mut self,
        name: impl Into<String>,
        fields: &[impl AsRef<str>],
        parents: &[ClassId],
    ) -> ClassId {
        let layout = ClassLayout::new(
            name.into(),
            fields.iter().map(|f| f.as_ref().to_owned()).collect(),
        );
        self.define_layout(std::sync::Arc::new(layout), parents)
    }

    /// [`ClassTable::define`] with the layout another descriptor already
    /// has, which [`ClassTable::layout`] gave. The new descriptor shares
    /// it, so the layout is not built again. Its rows, codecs, defaults and
    /// flags are this table's own and start empty, as after
    /// [`ClassTable::define`].
    ///
    /// # Panics
    ///
    /// If a `parents` entry does not belong to this table.
    pub fn define_layout(
        &mut self,
        layout: std::sync::Arc<ClassLayout>,
        parents: &[ClassId],
    ) -> ClassId {
        let mut conforms: Vec<*const ClassDesc> = Vec::new();
        for parent in parents {
            let desc = self
                .classes
                .get(parent.0)
                .expect("a parent class id always belongs to the table defining its child");
            let ptr = std::sync::Arc::as_ptr(desc);
            if !conforms.contains(&ptr) {
                conforms.push(ptr);
            }
            for inherited in &desc.conforms {
                if !conforms.contains(inherited) {
                    conforms.push(*inherited);
                }
            }
        }
        self.push_class(layout, conforms)
    }

    /// The layout of `id`, to keep for a later [`ClassTable::define_layout`].
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    #[must_use]
    pub fn layout(&self, id: ClassId) -> std::sync::Arc<ClassLayout> {
        let desc = self
            .classes
            .get(id.0)
            .expect("a class id always belongs to the table that handed it out");
        std::sync::Arc::clone(&desc.layout)
    }

    /// The layout of `id`, to write. A layout another descriptor shares is
    /// copied first, so no other descriptor sees the write.
    fn layout_mut(&mut self, id: ClassId) -> &mut ClassLayout {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        std::sync::Arc::make_mut(&mut desc.layout)
    }

    /// [`ClassTable::define`], with the classes an instance also is named by
    /// **address** instead of by an id of this table.
    ///
    /// A program's hierarchy is defined into one table in an order its checker
    /// already settled, which is what lets [`ClassTable::define`] take an id
    /// and refuse anything else. A descriptor built for a value that stands in
    /// for a class declared *elsewhere* cannot say that: `nvs_stdlib::test`'s
    /// double conforms to an interface belonging to the compiled unit under
    /// test, and no id of the table holding the double's own class names it.
    /// So the parents arrive as the pointers they already are, and each one's
    /// flattened set is carried over exactly as a local parent's is — a class
    /// test stays one linear scan either way.
    ///
    /// # Safety
    ///
    /// Every `parents` entry must be non-null and live for this call, and so
    /// must each class it conforms to. All of them must also be live whenever
    /// the returned class is used: while an instance of it exists, and when a
    /// later class names it as a parent. That is [`NvsObj::new`]'s own
    /// obligation one level up: a descriptor in [`ClassDesc::conforms`] is
    /// dereferenced on a class test, long after the call that named it.
    ///
    /// This table may outlive a parent. It never reads one on its own, and
    /// dropping it reads none.
    #[expect(
        unsafe_code,
        reason = "the caller's obligation is stated above and cannot be \
                  expressed in the type: a descriptor's lifetime is the \
                  table's, and this names one from another table"
    )]
    pub unsafe fn define_conforming(
        &mut self,
        name: impl Into<String>,
        fields: &[impl AsRef<str>],
        parents: &[*const ClassDesc],
    ) -> ClassId {
        let mut conforms: Vec<*const ClassDesc> = Vec::new();
        for parent in parents {
            if !conforms.contains(parent) {
                conforms.push(*parent);
            }
            // SAFETY: the caller's obligation above: every parent is live for
            // this call, which reads its flattened set and nothing behind it.
            for inherited in &unsafe { &**parent }.conforms {
                if !conforms.contains(inherited) {
                    conforms.push(*inherited);
                }
            }
        }
        let layout = ClassLayout::new(
            name.into(),
            fields.iter().map(|f| f.as_ref().to_owned()).collect(),
        );
        self.push_class(std::sync::Arc::new(layout), conforms)
    }

    /// The descriptor at `index`, to write. A descriptor is written only while this table alone
    /// holds it, before the table is shared and before a later table shares the descriptor
    /// ([`Self::share_class`]).
    ///
    /// # Panics
    ///
    /// If another table holds the descriptor too. That is a compiler bug: a shared descriptor
    /// is never written again.
    fn written(&mut self, index: usize) -> Option<&mut ClassDesc> {
        self.classes.get_mut(index).map(|desc| {
            std::sync::Arc::get_mut(desc)
                .expect("a descriptor is written only while one table holds it")
        })
    }

    /// Adds `desc`, a descriptor of an earlier table, to this one as the next class, unchanged
    /// and at the same address. Both tables hold it, so it lives until the last of them ends.
    ///
    /// # Safety
    ///
    /// By the time this table is shared or an instance of the class is made, and for as long as
    /// this table lives, three things must be true:
    ///
    /// - Every descriptor and wire contract `desc` points at is in this table too, at the same
    ///   address, or outlives this table.
    /// - Every code address it has is in code this table keeps ([`Self::keep_code`]).
    /// - Its index here is its index in the earlier table, since a method row names its
    ///   declaring class by index.
    #[expect(
        unsafe_code,
        reason = "what the shared descriptor points at has to live as long as this table, \
                  which the signature cannot express"
    )]
    pub unsafe fn share_class(&mut self, desc: &std::sync::Arc<ClassDesc>) -> ClassId {
        let id = ClassId(self.classes.len());
        self.classes.push(std::sync::Arc::clone(desc));
        id
    }

    /// The descriptor at `index` as this table holds it, so the next table can share it
    /// ([`Self::share_class`]).
    #[must_use]
    pub fn class_handle(&self, index: usize) -> Option<&std::sync::Arc<ClassDesc>> {
        self.classes.get(index)
    }

    /// Whether the descriptor at `index` is held by another table too, so it was shared
    /// ([`Self::share_class`]) and is never written. A descriptor this table built is held by
    /// it alone until the table is shared.
    #[must_use]
    pub fn is_shared(&self, index: usize) -> bool {
        self.classes
            .get(index)
            .is_some_and(|desc| std::sync::Arc::strong_count(desc) > 1)
    }

    /// The descriptor itself, once its flattened class set is in hand — the
    /// one place a [`ClassDesc`] is built, so the entry points above cannot
    /// come to disagree about what an empty one holds.
    fn push_class(
        &mut self,
        layout: std::sync::Arc<ClassLayout>,
        conforms: Vec<*const ClassDesc>,
    ) -> ClassId {
        let id = ClassId(self.classes.len());
        let compiler_made = layout.name.contains('$') && !layout.name.starts_with("$shape{");
        let added_slot = layout
            .fields
            .iter()
            .position(|field| field == ADDED_SLOT_NAME);
        #[expect(
            clippy::arc_with_non_send_sync,
            reason = "a descriptor crosses threads only inside a `ClassTable`, whose `Send` and \
                      `Sync` say why that holds"
        )]
        let desc = std::sync::Arc::new(ClassDesc {
            layout,
            conforms,
            methods: Vec::new(),
            hooks: Vec::new(),
            codec: Vec::new(),
            codec_classes: Vec::new(),
            codec_shapes: Vec::new(),
            db_codec: Vec::new(),
            db_codec_classes: Vec::new(),
            ctor_arity: 0,
            defaults: Vec::new(),
            render: std::ptr::null(),
            compare: std::ptr::null(),
            format: std::ptr::null(),
            unwind: std::ptr::null(),
            is_callable: false,
            is_responder: false,
            holds_host_handle: false,
            compiler_made,
            is_core: false,
            is_generic: false,
            description: Value::null(),
            no_instances: false,
            revocable: false,
            added_slot,
            states_slot_types: false,
            bytes_refusal: None,
            free: None,
            keyed_stores: None,
            keys_private: None,
            collection: None,
            value_slots: &[],
            #[cfg(debug_assertions)]
            mark: DESCRIPTOR_MARK,
        });
        self.classes.push(desc);
        id
    }

    /// Marks `id` as a callable's environment class — see
    /// [`ClassDesc::is_callable()`].
    ///
    /// A setter rather than a [`ClassTable::define`] parameter because the
    /// answer is `false` for every class a program declares and every `Core`
    /// class, and a parameter would make each of those call sites say so. What
    /// calls this is `nvs-codegen`, for a class `nvs_ir::lower` minted from an
    /// anonymous function, and native code hand-building a callable for a `Core`
    /// member to call back into.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    pub fn set_callable(&mut self, id: ClassId) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        desc.is_callable = true;
    }

    /// Marks `id` as a class that implements `Core\Router\Responder` — see
    /// [`ClassDesc::is_responder()`]. A setter on [`ClassTable::set_callable`]'s
    /// terms, called by `nvs-codegen` and by a test building a gate by hand.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    pub fn set_responder(&mut self, id: ClassId) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        desc.is_responder = true;
    }

    /// Marks `id` as a class whose instances hold a host handle — see
    /// [`ClassDesc::holds_host_handle()`].
    ///
    /// A setter on [`ClassTable::set_callable`]'s exact terms, and the one
    /// caller is `nvs_stdlib::instance`: it builds the process's `Core`
    /// descriptors, and its crate is the only one that knows which slot of
    /// which class carries a key filed by [`Ctx::hold_open_file`] and its
    /// siblings.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    pub fn set_host_handle(&mut self, id: ClassId) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        desc.holds_host_handle = true;
    }

    /// Marks `id` as a `Core` class — see [`ClassDesc::is_core()`]. A setter
    /// on [`ClassTable::set_host_handle`]'s terms, and the one caller is
    /// `nvs_stdlib::instance`, which defines every `Core` descriptor.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    pub fn set_core(&mut self, id: ClassId) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        desc.is_core = true;
    }

    /// Marks `id` as a class with type arguments. A setter on
    /// [`ClassTable::set_core`]'s terms, called for each class of
    /// `nvs_stdlib::registry::GENERIC_CLASSES`.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    pub fn set_generic(&mut self, id: ClassId) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        desc.is_generic = true;
    }

    /// Gives `id` the slots `==` compares on its instances — see
    /// [`ClassDesc::value_slots`]. A setter on [`ClassTable::set_core`]'s terms.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    pub fn set_value_slots(&mut self, id: ClassId, slots: &'static [usize]) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        desc.value_slots = slots;
    }

    /// States the type of each of `id`'s slots, for a `Core` class: fills the
    /// three tables [`ClassDesc::check_slot`] reads and the spelling its
    /// sentence prints, and sets [`ClassDesc::states_slot_types`]. So
    /// `decode` checks a `Core` class's slots with the check it makes for a
    /// program's properties. The one caller is `nvs_stdlib::instance`.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table, or if `types` is not one entry
    /// per slot, on [`Self::set_field_classes`]' terms. The added slot
    /// ([`ADDED_SLOT_NAME`]) is no declared slot, so `types` has no entry for
    /// it, and it takes [`SlotCheck::Any`].
    pub fn set_slot_types(&mut self, id: ClassId, mut types: Vec<SlotType>) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        let declared = desc.fields.len() - usize::from(desc.added_slot.is_some());
        assert!(
            types.len() == declared,
            "`{}` has {} declared field slots but {} stated slot types",
            desc.name,
            declared,
            types.len()
        );
        if let Some(added) = desc.added_slot {
            types.insert(
                added,
                SlotType {
                    tag: None,
                    classes: None,
                    check: Some(SlotCheck::Any),
                    spelled: String::new(),
                },
            );
        }
        let mut tags = Vec::with_capacity(types.len());
        let mut classes = Vec::with_capacity(types.len());
        let mut checks = Vec::with_capacity(types.len());
        let mut spelled = Vec::with_capacity(types.len());
        for slot in types {
            tags.push(slot.tag);
            classes.push(slot.classes);
            checks.push(slot.check);
            spelled.push(slot.spelled);
        }
        desc.states_slot_types = true;
        let layout = std::sync::Arc::make_mut(&mut desc.layout);
        layout.field_tags = tags;
        layout.field_classes = classes;
        layout.field_checks = checks;
        layout.field_types = spelled;
    }

    /// Records why `id`, a `Core` class, is not written to bytes or read from
    /// them — see [`ClassDesc::bytes_refusal`]. The sentence ends the
    /// refusal [`Door::Bytes`] gives.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    pub fn set_bytes_refusal(&mut self, id: ClassId, reason: &'static str) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        desc.bytes_refusal = Some(reason);
    }

    /// Marks `id` as a class with no instances — see
    /// [`ClassDesc::has_no_instances()`]. A setter on
    /// [`ClassTable::set_callable`]'s terms, called by `nvs-codegen` for an
    /// `abstract` class and an interface.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    pub fn set_no_instances(&mut self, id: ClassId) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        desc.no_instances = true;
    }

    /// Marks `id` as a class that implements `Revocable` — see
    /// [`ClassDesc::is_revocable`]. A setter on
    /// [`ClassTable::set_no_instances`]'s terms.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table, or the class has no slot for
    /// [`crate::revoke`] to keep its hidden word in.
    pub fn set_revocable(&mut self, id: ClassId) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        assert!(
            !desc.fields.is_empty(),
            "a revocable class has its hidden slot first"
        );
        desc.revocable = true;
        crate::revoke::mark_in_use();
    }

    /// Fills in `id`'s [`ClassDesc::free`] hook, on
    /// [`ClassTable::set_host_handle`]'s terms: `nvs_stdlib::instance` is the
    /// one caller.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    pub fn set_free(&mut self, id: ClassId, free: FreeState) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        desc.free = Some(free);
    }

    /// Marks `id` as a class whose array slots are identity-keyed stores, and
    /// gives the hook that re-keys a copy of one and the hook that says whether
    /// an instance's store keys may be shown — see
    /// [`ClassDesc::keyed_stores`]. A setter on [`ClassTable::set_free`]'s
    /// terms.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    pub fn set_keyed_stores(&mut self, id: ClassId, rekey: Rekey, keys_private: KeysPrivate) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        desc.keyed_stores = Some(rekey);
        desc.keys_private = Some(keys_private);
    }

    /// Gives `id` the hooks [`crate::revoke`] asks of a collection class — see
    /// [`ClassDesc::collection_hooks`]. A setter on [`ClassTable::set_free`]'s
    /// terms.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    pub fn set_collection_hooks(&mut self, id: ClassId, hooks: crate::revoke::CollectionHooks) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        desc.collection = Some(hooks);
    }

    /// Fills in `id`'s per-slot declared tags — see [`ClassLayout::field_tags`].
    ///
    /// Separate from [`ClassTable::define`] on [`ClassTable::set_defaults`]'
    /// terms exactly: a slot's *name* is the same fact as its existence, while
    /// what its declared type admits is a second table's answer that
    /// `nvs-codegen` maps out of `nvs_ir::Ty` on the way here.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table, or if `tags` is not one entry
    /// per slot — a length disagreement would silently check one field against
    /// another's type, which is worse than checking nothing.
    pub fn set_field_tags(&mut self, id: ClassId, tags: Vec<Option<Tag>>) {
        let desc = self.layout_mut(id);
        assert!(
            tags.len() == desc.fields.len(),
            "`{}` has {} field slots but {} declared tags",
            desc.name,
            desc.fields.len(),
            tags.len()
        );
        desc.field_tags = tags;
    }

    /// Fills in `id`'s per-slot `secret` bits — see
    /// [`ClassLayout::secret_fields`].
    ///
    /// Separate from [`ClassTable::set_field_tags`] rather than folded into it
    /// because the two answer different questions of the same declaration and
    /// a class may carry one without the other: a synthesized class has slot
    /// representations and no declared qualifier at all.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table, or if `secret` is not one entry
    /// per slot — a length disagreement would redact one property in place of
    /// another, which discloses the value it was meant to hide.
    pub fn set_secret_fields(&mut self, id: ClassId, secret: Vec<bool>) {
        let desc = self.layout_mut(id);
        assert!(
            secret.len() == desc.fields.len(),
            "`{}` has {} field slots but {} declared `secret` bits",
            desc.name,
            desc.fields.len(),
            secret.len()
        );
        desc.secret_fields = secret;
    }

    /// Fills in the names of `id`'s methods whose declared return carries
    /// `secret` — see [`ClassLayout::secret_returns`]. The list is sorted here,
    /// so a caller hands it over in any order.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    pub fn set_secret_returns(&mut self, id: ClassId, mut names: Vec<String>) {
        let desc = self.layout_mut(id);
        names.sort_unstable();
        names.dedup();
        desc.secret_returns = names;
    }

    /// Fills in the parameters of `id`'s own methods whose declared type
    /// carries `secret` — see [`ClassLayout::secret_params`]. The list is
    /// sorted here, so a caller hands it over in any order.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    pub fn set_secret_params(&mut self, id: ClassId, mut params: Vec<(String, u32)>) {
        let desc = self.layout_mut(id);
        params.sort_unstable();
        desc.secret_params = params;
    }

    /// Fills in `id`'s per-slot visibility bits — see
    /// [`ClassLayout::public_fields`].
    ///
    /// Separate from [`ClassTable::set_secret_fields`] on that method's own
    /// terms: the two are different questions of the same declaration, and a
    /// class may carry one without the other.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table, or if `public` is not one entry
    /// per slot — a length disagreement would answer one property's visibility
    /// with another's, which opens the member `rule:security/reflection-enforces-visibility` exists to keep shut.
    pub fn set_public_fields(&mut self, id: ClassId, public: Vec<bool>) {
        let desc = self.layout_mut(id);
        assert!(
            public.len() == desc.fields.len(),
            "`{}` has {} field slots but {} declared visibility bits",
            desc.name,
            desc.fields.len(),
            public.len()
        );
        desc.public_fields = public;
    }

    /// Fills in `id`'s per-slot `protected` bits — see
    /// [`ClassLayout::protected_fields`].
    ///
    /// Separate from [`ClassTable::set_public_fields`] for that method's own
    /// reason: the two are different readings of one declaration, and a class
    /// may carry the first without the second — which is exactly what a class
    /// with no `protected` property is.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table, or if `protected` is not one
    /// entry per slot — a length disagreement would answer one property's
    /// level with another's, which opens the member
    /// `rule:security/reflection-enforces-visibility` exists to keep shut.
    pub fn set_protected_fields(&mut self, id: ClassId, protected: Vec<bool>) {
        let desc = self.layout_mut(id);
        assert!(
            protected.len() == desc.fields.len(),
            "`{}` has {} field slots but {} declared `protected` bits",
            desc.name,
            desc.fields.len(),
            protected.len()
        );
        desc.protected_fields = protected;
    }

    /// Fills in `id`'s per-slot `readonly` bits — see
    /// [`ClassLayout::readonly_fields`].
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table, or if `readonly` is not one
    /// entry per slot — a length disagreement would let an erased write reach
    /// a `readonly` slot.
    pub fn set_readonly_fields(&mut self, id: ClassId, readonly: Vec<bool>) {
        let desc = self.layout_mut(id);
        assert!(
            readonly.len() == desc.fields.len(),
            "`{}` has {} field slots but {} declared `readonly` bits",
            desc.name,
            desc.fields.len(),
            readonly.len()
        );
        desc.readonly_fields = readonly;
    }

    /// Fills in `id`'s per-slot `lateinit` bits — see
    /// [`ClassLayout::lateinit_fields`].
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table, or if `lateinit` is not one
    /// entry per slot, which would describe another class's slots.
    pub fn set_lateinit_fields(&mut self, id: ClassId, lateinit: Vec<bool>) {
        let desc = self.layout_mut(id);
        assert!(
            lateinit.len() == desc.fields.len(),
            "`{}` has {} field slots but {} declared `lateinit` bits",
            desc.name,
            desc.fields.len(),
            lateinit.len()
        );
        desc.lateinit_fields = lateinit;
    }

    /// Fills in `id`'s class constants — see [`ClassDesc::constants`].
    ///
    /// No length assertion, where the three setters around it each make one:
    /// this roster is keyed by name and aligned to nothing, so there is no
    /// count it could disagree with and no way for a short list to answer one
    /// constant's value under another's name. A class that never reaches this
    /// setter declares none, which is the same answer an empty list gives.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    pub fn set_class_constants(&mut self, id: ClassId, constants: Vec<ConstantDesc>) {
        let desc = self.layout_mut(id);
        desc.constants = constants;
    }

    /// Fills in `id`'s attach sites — see [`ClassDesc::attributes`].
    ///
    /// No length assertion, on [`ClassTable::set_class_constants`]' terms: this
    /// roster is aligned to nothing either, each row naming the declaration it
    /// was written on rather than occupying a position that stands for one.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    pub fn set_class_attributes(&mut self, id: ClassId, attributes: Vec<AttributeDesc>) {
        let desc = self.layout_mut(id);
        desc.attributes = attributes;
    }

    /// Fills in the class `id` extends — see [`ClassDesc::parent()`]. A setter
    /// on [`ClassTable::set_class_attributes`]' terms, called by `nvs-codegen`
    /// for a class whose declaration names one.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    pub fn set_parent(&mut self, id: ClassId, parent: String) {
        let desc = self.layout_mut(id);
        desc.parent = Some(parent);
    }

    /// Fills in `id`'s per-slot declared type names — see
    /// [`ClassLayout::field_types`].
    ///
    /// Separate from [`ClassTable::set_public_fields`] on that method's own
    /// terms: a synthesized class carries a visibility bit for no slot and a
    /// type name for no slot either, but the two are different readings of the
    /// declaration and a class may reach this table with one and not the
    /// other.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table, or if `types` is not one entry
    /// per slot — a length disagreement would answer one property's type with
    /// another's, which is the same misreport a name-keyed roster exists to
    /// prevent.
    pub fn set_field_types(&mut self, id: ClassId, types: Vec<String>) {
        let desc = self.layout_mut(id);
        assert!(
            types.len() == desc.fields.len(),
            "`{}` has {} field slots but {} declared type names",
            desc.name,
            desc.fields.len(),
            types.len()
        );
        desc.field_types = types;
    }

    /// Fills in `id`'s per-slot admitted classes — see
    /// [`ClassDesc::field_classes`].
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table, or if `classes` is not one entry
    /// per slot — a length disagreement would check one field against another
    /// field's classes, which refuses a legal write and admits an unsafe one.
    pub fn set_field_classes(&mut self, id: ClassId, classes: Vec<Option<Vec<String>>>) {
        let desc = self.layout_mut(id);
        assert!(
            classes.len() == desc.fields.len(),
            "`{}` has {} field slots but {} admitted-class entries",
            desc.name,
            desc.fields.len(),
            classes.len()
        );
        desc.field_classes = classes;
    }

    /// Fills in `id`'s per-slot declared types — see
    /// [`ClassLayout::field_checks`].
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table, or if `checks` is not one entry
    /// per slot, on [`Self::set_field_classes`]' terms.
    pub fn set_field_checks(&mut self, id: ClassId, checks: Vec<Option<SlotCheck>>) {
        let desc = self.layout_mut(id);
        assert!(
            checks.len() == desc.fields.len(),
            "`{}` has {} field slots but {} declared-type entries",
            desc.name,
            desc.fields.len(),
            checks.len()
        );
        desc.field_checks = checks;
    }

    /// Fills in `id`'s declared property defaults — see [`ClassDesc::defaults`].
    ///
    /// Separate from [`ClassTable::define`] on exactly [`ClassTable::set_codec`]'s
    /// terms: the fact comes from a different `nvs-ir` table, and there is no
    /// compiled address to wait for.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table, or if a slot index is out of
    /// range for the class — which would mean `nvs-ir` joined a default
    /// against the wrong layout, and writing past the allocation is not a
    /// failure to discover at run time.
    pub fn set_defaults(&mut self, id: ClassId, defaults: Vec<(usize, FieldDefault)>) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        assert!(
            defaults.iter().all(|(slot, _)| *slot < desc.fields.len()),
            "a property default names a slot `{}` does not have",
            desc.name
        );
        desc.defaults = defaults;
    }

    /// Fills in `id`'s `rule:core-classes/derive-attribute` derived-codec field list — see
    /// [`ClassDesc::codec`].
    ///
    /// Separate from [`ClassTable::define`] because the two facts come from
    /// two different `nvs-ir` tables, and — unlike [`ClassTable::set_defaults`]
    /// — because `classes` names descriptors this table may not have defined
    /// yet: `rule:core-classes/derive-property-list`'s nested field admits a class of the unit's own
    /// making, its own type included, so `nvs-codegen` calls this in a second
    /// pass over classes it has all defined rather than while defining one.
    ///
    /// `classes` is one entry per `codec` field, null except where the field's
    /// [`CodecField::ty`] is [`CodecTy::Class`] — see
    /// [`ClassDesc::codec_class`] — and `shapes` is one entry per field on the
    /// same terms, null except where that wire type is [`CodecTy::Shape`].
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table, or if either resolved list is not
    /// one entry per field — a length disagreement would decode one field
    /// against another field's contract, which builds an object out of the
    /// wrong constructor.
    pub fn set_codec(
        &mut self,
        id: ClassId,
        codec: Vec<CodecField>,
        ctor_arity: usize,
        classes: Vec<*const ClassDesc>,
        shapes: Vec<*const ShapeCodec>,
    ) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        assert!(
            classes.len() == codec.len(),
            "`{}` has {} codec field(s) but {} resolved nested class(es)",
            desc.name,
            codec.len(),
            classes.len()
        );
        assert!(
            shapes.len() == codec.len(),
            "`{}` has {} codec field(s) but {} resolved nested contract(s)",
            desc.name,
            codec.len(),
            shapes.len()
        );
        desc.codec = codec;
        desc.codec_classes = classes;
        desc.codec_shapes = shapes;
        desc.ctor_arity = ctor_arity;
    }

    /// Fills in `id`'s `rule:core-classes/derive-attribute` derived **row** field list — [`set_codec`]'s
    /// twin for `#[Db\Derive]`, on the same terms and called from the same
    /// second pass.
    ///
    /// `ctor_arity` is written by whichever of the two runs, and both carry
    /// the same number: it is a property of the class's `constructor` and not
    /// of either mapping, and a class carrying only one attribute would
    /// otherwise leave the decoder an arity of zero.
    ///
    /// # Panics
    ///
    /// On [`set_codec`]'s two conditions, for its reasons.
    ///
    /// [`set_codec`]: ClassTable::set_codec
    pub fn set_db_codec(
        &mut self,
        id: ClassId,
        codec: Vec<CodecField>,
        ctor_arity: usize,
        classes: Vec<*const ClassDesc>,
    ) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        assert!(
            classes.len() == codec.len(),
            "`{}` has {} row codec field(s) but {} resolved nested class(es)",
            desc.name,
            codec.len(),
            classes.len()
        );
        desc.db_codec = codec;
        desc.db_codec_classes = classes;
        desc.ctor_arity = ctor_arity;
    }

    /// Takes ownership of one inline shape's wire contract and hands back its
    /// address, for `nvs-codegen` to bake into the call site that wrote the
    /// shape — [`ShapeCodec`]'s own docs say why a shape's contract cannot ride
    /// on a [`ClassDesc`] the way a class's does.
    ///
    /// Boxed for [`ClassTable::desc`]'s reason, unchanged: the address is
    /// handed to compiled code, so it has to survive every later definition
    /// this table takes. It is filled in the same second pass
    /// [`ClassTable::set_codec`] is, and for the same reason — a nested field
    /// names a class that may not be defined yet.
    ///
    /// # Panics
    ///
    /// If either resolved list is not one entry per field, which would decode
    /// one field against another field's class or contract.
    pub fn define_shape_codec(
        &mut self,
        fields: Vec<CodecField>,
        classes: Vec<*const ClassDesc>,
        shapes: Vec<*const ShapeCodec>,
    ) -> *const ShapeCodec {
        assert!(
            classes.len() == fields.len(),
            "a shape codec has {} field(s) but {} resolved nested class(es)",
            fields.len(),
            classes.len()
        );
        assert!(
            shapes.len() == fields.len(),
            "a shape codec has {} field(s) but {} resolved nested contract(s)",
            fields.len(),
            shapes.len()
        );
        self.shape_codecs.push(Box::new(ShapeCodec {
            fields,
            classes,
            shapes,
        }));
        let codec: &ShapeCodec = self
            .shape_codecs
            .last()
            .expect("the entry just pushed is the last one");
        std::ptr::from_ref(codec)
    }

    /// Fills in `id`'s method table — one [`MethodRow`] per name, which this
    /// sorts by name so [`ClassDesc::method`] can binary-search them.
    ///
    /// Separate from [`ClassTable::define`] because a compiled function has no
    /// address until its module is finalized, which is long after every class
    /// is defined. `nvs-codegen` calls this in its own `finish`.
    ///
    /// # Safety
    ///
    /// Each row's `code` is a function that reads the receiver and then the
    /// `arity` slots the row declares, of the types its tags, classes and checks
    /// name, and that owns its arguments unless the row is `native`.
    /// The code outlives every instance of the class and every call that
    /// reaches the row.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    #[expect(
        unsafe_code,
        reason = "a signature cannot say what the code at an address reads"
    )]
    pub unsafe fn set_methods(&mut self, id: ClassId, methods: Vec<MethodRow>) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        desc.methods = methods;
        desc.methods.sort_by(|a, b| a.name.cmp(&b.name));
        desc.methods.dedup_by(|a, b| a.name == b.name);
        // Resolved once per class here rather than once per dying instance in
        // `dismantle` — see `ClassDesc::unwind`.
        desc.unwind = desc
            .method(GENERATOR_UNWIND_METHOD)
            .unwrap_or(std::ptr::null());
    }

    /// Fills in `id`'s hook table — one [`HookRow`] per `(property,
    /// accessor)`, which this sorts on that pair so [`ClassDesc::hook_row`]
    /// can binary-search them.
    ///
    /// Separate from [`ClassTable::define`] for [`ClassTable::set_methods`]'
    /// reason exactly, and separate from *it* because a hook is not a method:
    /// the two tables are keyed differently and a `Class::name()` call must
    /// never find an accessor.
    ///
    /// # Safety
    ///
    /// Each row's `code` is a function that reads the receiver and, for a `set`
    /// row, one value of the property's declared type.
    /// The code outlives every instance of the class and every call that
    /// reaches the row.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    #[expect(
        unsafe_code,
        reason = "a signature cannot say what the code at an address reads"
    )]
    pub unsafe fn set_hooks(&mut self, id: ClassId, hooks: Vec<HookRow>) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        desc.hooks = hooks;
        desc.hooks
            .sort_by(|a, b| a.property.cmp(&b.property).then(a.set.cmp(&b.set)));
        desc.hooks
            .dedup_by(|a, b| a.property == b.property && a.set == b.set);
    }

    /// Fills in `id`'s native renderer — see [`ClassDesc::renderer`].
    ///
    /// `address` is an `rule:errors/propagation` helper that takes the instance as its one
    /// argument and **borrows** it, which is what separates this from
    /// [`ClassTable::set_methods`]; `nvs_stdlib::instance` is its only caller,
    /// because a class whose renderer is native is a `Core` class by
    /// definition and that crate is where the registry saying so lives.
    ///
    /// # Safety
    ///
    /// `address` is a helper that reads one instance of this class and borrows it.
    /// The code outlives every instance of the class and every call that
    /// reaches the row.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    #[expect(
        unsafe_code,
        reason = "a signature cannot say what the code at an address reads"
    )]
    pub unsafe fn set_render(&mut self, id: ClassId, address: *const u8) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        desc.render = address;
    }

    /// Fills in `id`'s native `compareTo` — see [`ClassDesc::comparer`].
    ///
    /// `address` is an `rule:errors/propagation` helper taking the two
    /// instances to order and **borrowing** both, which is what separates this
    /// from [`ClassTable::set_methods`]; `nvs_stdlib::instance` is its only
    /// caller, for [`ClassTable::set_render`]'s reason.
    ///
    /// # Safety
    ///
    /// `address` is a helper that reads two instances of this class and borrows both.
    /// The code outlives every instance of the class and every call that
    /// reaches the row.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    #[expect(
        unsafe_code,
        reason = "a signature cannot say what the code at an address reads"
    )]
    pub unsafe fn set_compare(&mut self, id: ClassId, address: *const u8) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        desc.compare = address;
    }

    /// Fills in `id`'s native `format` — see [`ClassDesc::formatter`].
    ///
    /// `address` is an `rule:errors/propagation` helper taking the instance as
    /// its one argument and **borrowing** it, for [`ClassTable::set_compare`]'s
    /// reason; `nvs_stdlib::instance` is its only caller.
    ///
    /// # Safety
    ///
    /// `address` is a helper that reads one instance of this class and borrows it.
    /// The code outlives every instance of the class and every call that
    /// reaches the row.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    #[expect(
        unsafe_code,
        reason = "a signature cannot say what the code at an address reads"
    )]
    pub unsafe fn set_format(&mut self, id: ClassId, address: *const u8) {
        let desc = self
            .written(id.0)
            .expect("a class id always belongs to the table that handed it out");
        desc.format = address;
    }

    /// The descriptor `name` names, **borrowed** — the same one
    /// [`ClassTable::desc`] hands out as a raw pointer, read by a caller that
    /// is not compiled code.
    ///
    /// A borrow rather than a pointer because the two callers want opposite
    /// things: machine code needs an address that outlives every frame, while
    /// a crate reading a class's tables — a test, a tool, `nvs-codegen`
    /// itself — needs an answer it can reach without writing `unsafe`, which
    /// `#![deny(unsafe_code)]` puts out of its reach entirely. The lifetime is
    /// this table's, which is exactly the guarantee the pointer already
    /// carried informally.
    #[must_use]
    pub fn desc_of(&self, name: &str) -> Option<&ClassDesc> {
        let id = self.id_of(name)?;
        self.classes.get(id.0).map(std::sync::Arc::as_ref)
    }

    /// The descriptor for `id`, as a borrow — [`Self::desc_of`] without the
    /// name lookup. `None` when `id` belongs to another table.
    #[must_use]
    pub fn desc_by_id(&self, id: ClassId) -> Option<&ClassDesc> {
        self.classes.get(id.0).map(std::sync::Arc::as_ref)
    }

    /// The descriptor pointer for `id` — the token compiled code holds.
    ///
    /// Stays valid for as long as this table is alive and not dropped, across every setter too.
    /// `Arc::as_ptr` is what makes that so: a setter writes through `Arc::get_mut`, and that
    /// write ends every pointer made from a `&ClassDesc`, but not one made from the `Arc`.
    ///
    /// # Panics
    ///
    /// If `id` does not belong to this table.
    #[must_use]
    pub fn desc(&self, id: ClassId) -> *const ClassDesc {
        let desc = self
            .classes
            .get(id.0)
            .expect("a class id always belongs to the table that handed it out");
        std::sync::Arc::as_ptr(desc)
    }

    /// Records one declared `enum`'s shape — [`EnumDesc`]'s whole write path.
    ///
    /// `cases` arrives as the declaration resolved it and is sorted here, by
    /// value and then by name, so [`EnumDesc::cases`]' stated order is a
    /// property of the table rather than of whichever pass filled it.
    ///
    /// Hands back no token, unlike [`ClassTable::define`]: there is nothing to
    /// fill in a second pass, because an enum names no other type.
    pub fn define_enum(
        &mut self,
        name: impl Into<String>,
        unsigned: bool,
        cases: Vec<(String, i128)>,
    ) {
        let mut cases = cases;
        cases.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        self.enums.push(EnumDesc {
            name: name.into(),
            unsigned,
            cases,
        });
    }

    /// Writes every description, and points each class's descriptor at its
    /// own — `nvs_stdlib::reflect::build_descriptions` is the one caller, and
    /// it runs before the table is shared.
    ///
    /// # Panics
    ///
    /// If `descriptions` has not one class per class in this table, or if a
    /// descriptor shared with an earlier table ([`Self::share_class`]) is given
    /// a description other than the one it already points at. The shared
    /// descriptor cannot be written, and the earlier description may be freed
    /// with the earlier table.
    pub fn set_descriptions(&mut self, descriptions: crate::descriptions::Descriptions) {
        for (index, desc) in self.classes.iter_mut().enumerate() {
            let info = descriptions
                .class(index)
                .expect("one description per class")
                .rows()
                .info;
            match std::sync::Arc::get_mut(desc) {
                Some(desc) => desc.description = info,
                None => assert_eq!(
                    desc.description.bits(),
                    info.bits(),
                    "a shared descriptor shares its description"
                ),
            }
        }
        self.descriptions = Some(descriptions);
    }

    /// Every description of this unit, or `None` before
    /// [`Self::set_descriptions`] ran.
    #[must_use]
    pub const fn descriptions(&self) -> Option<&crate::descriptions::Descriptions> {
        self.descriptions.as_ref()
    }

    /// The class at `index`, or `None` past the last one. The description
    /// builder walks the table with it, and a description finds its class by it.
    #[must_use]
    pub fn class_at(&self, index: usize) -> Option<&ClassDesc> {
        self.classes.get(index).map(|desc| &**desc)
    }

    /// Every enum this unit carries, in the order [`Self::enum_index`] counts.
    #[must_use]
    pub fn enums(&self) -> &[EnumDesc] {
        &self.enums
    }

    /// The index of the enum named `name`, for [`Self::enum_desc`]'s scan.
    #[must_use]
    pub fn enum_index(&self, name: &str) -> Option<usize> {
        self.enums.iter().position(|desc| desc.name == name)
    }

    /// The enum named `name`, or `None` if this unit declares none.
    ///
    /// A linear scan over the unit's enums, `Core`'s included. Two callers:
    /// `Core\Reflect\EnumInfo::of`, which describes a type, and
    /// `Core\Router\Match::accessAs`, which runs once per request a dispatcher
    /// serves and searches only after the route's decision has named the enum
    /// it is looking for. A program declares tens of enums, not thousands, so
    /// the scan is a few dozen short string comparisons and an index would cost
    /// every unit memory to save less than that.
    #[must_use]
    pub fn enum_desc(&self, name: &str) -> Option<&EnumDesc> {
        self.enums.iter().find(|desc| desc.name == name)
    }

    /// How many classes are defined.
    #[must_use]
    pub fn len(&self) -> usize {
        self.classes.len()
    }

    /// The id of the class named `name`, or `None` if this table defines none.
    ///
    /// A linear scan: the one caller is `nvs-codegen` looking up a single
    /// compiler-owned class once per compiled unit, which is not a place a
    /// second index would pay for itself.
    #[must_use]
    pub fn id_of(&self, name: &str) -> Option<ClassId> {
        self.classes
            .iter()
            .position(|desc| desc.name == name)
            .map(ClassId)
    }

    /// Whether no class is defined.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.classes.is_empty()
    }
}

/// The header sitting in front of every Novis object's field slots.
///
/// `#[repr(C)]` because compiled code reads these fields at fixed offsets.
/// Never construct one by value — it is only ever the first
/// `size_of::<ObjHeader>()` bytes of a larger allocation made by
/// [`NvsObj::new`], and moving it would leave the fields behind.
#[repr(C)]
#[derive(Debug)]
pub struct ObjHeader {
    /// How many owners hold this allocation. Reaching `0` frees it.
    refcount: Cell<usize>,
    /// The class this is an instance of. Immutable for the allocation's life.
    class: *const ClassDesc,
    /// The next object on the owning context's [`LiveList`], or null at its
    /// end — see this module's *Decision: every object is on its context's
    /// live list*.
    next: Cell<*mut ObjHeader>,
    /// The link that points *at* this object: either the [`LiveList`]'s own
    /// head cell or the predecessor's [`next`](Self::next). Null while the
    /// object is on no list, which is what an object allocated with no context
    /// current stays for its whole life.
    ///
    /// A pointer to the *link* rather than to the predecessor, so that
    /// unlinking needs no access to the head and therefore no way back to the
    /// context — a decrement carries none, which is
    /// [`crate::ctx::CurrentCtx`]'s own decision.
    prev: Cell<*const Cell<*mut ObjHeader>>,
    /// Debug builds only: the list this object was last linked into, which is
    /// the context that owns it — see this module's *Decision* section.
    ///
    /// Written by [`LiveList::link`] alone, so that the stamp and the links are
    /// made in one place and a relink cannot move one without the other, and
    /// **not cleared by [`unlink`]**: an object that outlives its context still
    /// says which one it came from, which is what makes a foreign dismantle
    /// detectable at all. Null for an object allocated with no context current,
    /// which is every object a Rust test builds by hand.
    ///
    /// The pointer is compared and never dereferenced — the list it names may
    /// be gone, which is exactly the case the assertion exists to catch.
    #[cfg(debug_assertions)]
    owner: Cell<*const LiveList>,
}

/// Every object one [`Ctx`] has allocated and not yet dismantled, as the
/// intrusive doubly-linked list
/// `rule:security/isolate-teardown-is-a-drain-then-a-sweep`
/// 's teardown sweep walks.
///
/// **Its own allocation, held by the context through an `Rc`**, rather than a
/// field of [`Ctx`]: an object links itself in from [`nvs_object_new`] while a
/// helper above it may be holding `&mut Ctx`, and reaching into that
/// reference's allocation behind its back is exactly the aliasing a `&mut`
/// promises does not happen. A second allocation per context is the cheapest
/// thing that makes the write land somewhere no `&mut Ctx` claims.
#[derive(Debug, Default)]
pub struct LiveList {
    /// The most recently allocated object, or null when nothing is live.
    head: Cell<*mut ObjHeader>,
    /// Whether [`reclaim`] is walking this list right now, so that a walk
    /// reached from inside one is refused rather than entered.
    ///
    /// The re-entry is reachable in flight and unreachable at teardown, and
    /// what makes it reachable is the dismantling itself: an abandoned
    /// generator's unwind entry point is Novis code, and that code's own back
    /// edges poll the safepoint that asks for a collection. A second walk
    /// would be *sound* — every member the outer one condemned holds the
    /// outer walk's own reference, so the inner tally reads it as held from
    /// outside — but it is unbounded, since the inner walk dismantles too.
    /// One word, written by a walk and read by nothing else.
    walking: Cell<bool>,
}

impl LiveList {
    /// Puts `object` at the front of the list.
    ///
    /// # Safety
    ///
    /// `object` must refer to a live allocation that is on no list, and must
    /// leave through [`unlink`] before it is freed. `self` must stay at this
    /// address, and alive, while an object is on it, because the first
    /// object's `prev` points at the list's own `head`. A context keeps its
    /// list in an `Rc`, so moving the context does not move the list.
    #[expect(
        unsafe_code,
        reason = "the allocation's liveness and its absence from any other \
                  list are the caller's obligations to state"
    )]
    unsafe fn link(&self, object: *mut ObjHeader) {
        let head = self.head.get();
        #[expect(
            unsafe_code,
            reason = "`object` is a live allocation the caller just made, and \
                      `head` was linked by this same routine and has not been \
                      unlinked, since unlinking is what takes it off this list"
        )]
        unsafe {
            (*object).next.set(head);
            (*object).prev.set(&self.head);
            if !head.is_null() {
                (*head).prev.set(&(*object).next);
            }
            // The stamp is written here and nowhere else, so an object's idea
            // of its owner and the list it is actually on are made by one
            // statement — see [`ObjHeader::owner`].
            #[cfg(debug_assertions)]
            (*object).owner.set(std::ptr::from_ref(self));
        }
        self.head.set(object);
    }

    /// How many objects are on the list, counted without allocating — what
    /// [`reclaim`] sizes its scratch by before it takes any.
    fn len(&self) -> usize {
        let mut count = 0;
        let mut member = self.head.get();
        while !member.is_null() {
            count += 1;
            #[expect(
                unsafe_code,
                reason = "every member was linked from a live allocation and \
                          leaves the list in `unlink` before it is freed"
            )]
            unsafe {
                member = (*member).next.get();
            }
        }
        count
    }

    /// Every object on the list, head first — [`sweep`]'s snapshot, taken
    /// before anything it does can free one. `len` is [`Self::len`], so the
    /// snapshot is allocated once at its exact size.
    fn members(&self, len: usize) -> Vec<*mut ObjHeader> {
        let mut members = Vec::with_capacity(len);
        let mut member = self.head.get();
        while !member.is_null() {
            members.push(member);
            #[expect(
                unsafe_code,
                reason = "every member was linked from a live allocation and \
                          leaves the list in `unlink` before it is freed"
            )]
            unsafe {
                member = (*member).next.get();
            }
        }
        members
    }

    /// How many objects are on the list — what [`sweep`] would have to
    /// consider if the context ended now.
    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.len()
    }
}

/// Takes `object` off whatever [`LiveList`] holds it, if any.
///
/// Idempotent, and a no-op for an object that was never linked — which is
/// every object allocated with no context current, the shape a Rust test that
/// builds one by hand takes.
///
/// # Safety
///
/// `object` must refer to a live allocation, as must the neighbours its own
/// links name.
#[expect(
    unsafe_code,
    reason = "the allocation's liveness is the caller's obligation to state"
)]
unsafe fn unlink(object: *mut ObjHeader) {
    #[expect(
        unsafe_code,
        reason = "`object` is live by the caller's contract, and its links name \
                  either the list head or a neighbour that has not been freed, \
                  because freeing one is what runs this routine on it"
    )]
    unsafe {
        let prev = (*object).prev.get();
        if prev.is_null() {
            return;
        }
        let next = (*object).next.get();
        (*prev).set(next);
        if !next.is_null() {
            (*next).prev.set(prev);
        }
        (*object).prev.set(std::ptr::null());
        (*object).next.set(std::ptr::null_mut());
    }
}

/// Moves `object` onto the live list of the context running now, because a
/// crossing just handed that context the allocation itself — see this module's
/// *Decision* section, which owns why this lives inside
/// [`crate::graph`]'s adopt and is called from nowhere else.
///
/// A no-op when no context is running: the destination has no list to join, and
/// taking the object off the one it is on would hide it from the only sweep
/// that can reclaim it.
///
/// # Safety
///
/// `object` must refer to a live allocation whose one reference the caller
/// holds, as must the neighbours its own links name.
#[expect(
    unsafe_code,
    reason = "the allocation's liveness and unique ownership are the caller's \
              obligations to state"
)]
pub(crate) unsafe fn relink_to_current(object: *mut ObjHeader) {
    let list = crate::ctx::current_live_list();
    if list.is_null() {
        return;
    }
    #[expect(
        unsafe_code,
        reason = "`object` is live by the caller's contract, and `list` names \
                  the `LiveList` allocation the current context holds an `Rc` \
                  to, which outlives this call"
    )]
    unsafe {
        unlink(object);
        (*list).link(object);
    }
}

/// Debug builds only: `object` is linked on the list it says owns it.
///
/// # What this catches, and what it deliberately does not
///
/// The stamp and the links are written by one statement in [`LiveList::link`],
/// so they can only disagree if some *other* code moves an object between
/// lists — a second relink site, or a splice. That is the drift
/// [`relink_to_current`] exists to stop anyone writing, and it is a
/// use-after-free waiting to happen: a context's sweep takes apart what its own
/// list holds, so an object linked on a list that is not its owner's is one a
/// foreign teardown may dismantle under its holder.
///
/// It is **not** a check that the context releasing an object is the one that
/// allocated it. That is routinely false and legitimately so: `nvs_host`'s
/// `finish` drops a child's exception object and copies its answer out while
/// the *parent* is the installed context, and a value that outlives its whole
/// context — [`sweep`]'s own docs name the ways one does — is released later
/// still.
///
/// # Safety
///
/// `object` must refer to a live allocation, as must the neighbour its `prev`
/// link names.
#[cfg(debug_assertions)]
#[expect(
    unsafe_code,
    reason = "the allocation's liveness is the caller's obligation to state"
)]
unsafe fn assert_linked_where_it_says(object: *mut ObjHeader) {
    #[expect(
        unsafe_code,
        reason = "`object` is live by the caller's contract, and the link it \
                  names is either a live list's head cell or a live \
                  neighbour's `next`"
    )]
    unsafe {
        let prev = (*object).prev.get();
        if prev.is_null() {
            // On no list: never linked, or detached by [`Detach`] when the
            // context that held it went down.
            return;
        }
        let owner = (*object).owner.get();
        assert!(
            !owner.is_null(),
            "an object is on a live list with no owner stamped — \
             `LiveList::link` writes both, so this is a second linking site"
        );
        // Its neighbour, which is a live member of whatever list this object is
        // really on. The stamp is not dereferenced anywhere here: a wrong one
        // is the thing being asserted about, so it may name a list that is
        // already gone.
        let next = (*object).next.get();
        if !next.is_null() {
            assert!(
                std::ptr::eq((*next).owner.get(), owner),
                "an object is linked on one context's live list and stamped \
                 with another's: `crate::graph`'s adopt is the one place \
                 ownership changes, and it relinks — see this module's docs"
            );
        }
        // The last member of a list has no neighbour to agree with, and
        // reaching its predecessor would mean trusting the stamp to say
        // whether `prev` is a head cell or a `next` — which is the thing in
        // doubt. It is left unchecked here and checked by [`sweep`] instead,
        // where the list itself is in hand.
    }
}

/// Dismantles what the root drain left on `list` and could not free —
/// `rule:security/isolate-teardown-is-a-drain-then-a-sweep`
/// 's cyclic garbage — and empties the list of whatever survived that.
///
/// The teardown half of [`reclaim`], whose docs own the walk the two halves
/// share. The [`Detach`] guard is the whole of what makes it the teardown
/// half: a survivor is taken off a list that is about to be freed with the
/// context, which is exactly what a context still running must not do to its
/// own.
pub(crate) fn sweep(list: &LiveList) {
    // Survivors are detached before this returns, whichever way it leaves.
    let _detach = Detach(list);
    reclaim(list, None);
}

/// Reclaims the cyclic garbage on `list` **while its context is still
/// running**, and answers how many objects that was.
///
/// The in-flight half of [`reclaim`], and the whole of the difference is that
/// nothing is detached: a survivor stays linked where it is, because the list
/// it sits on belongs to a context that goes on allocating into it.
///
/// **Reached only near the memory ceiling**, which is the decision this
/// collector is built under. [`crate::budget`]'s collect threshold raises
/// [`SafepointFlags::COLLECT`](crate::SafepointFlags) at the allocation that
/// passed an eighth of the limit below the ceiling, its ceiling at the
/// allocation that crossed it, and `Ctx::collect_if_asked` — the one door
/// in — runs this from the next poll. A request that stays under seven
/// eighths of its ceiling walks no list, and a request under no ceiling
/// arms no threshold and therefore never asks, which is what the normal
/// request path pays for a collector: nothing.
///
/// **Why a *running* context may be walked at all**, given that the walk frees
/// what no member's field slot accounts for: every reference a compiled frame
/// holds is a counted one, so an object some frame is standing on reads as
/// held from outside the list and is marked live along with everything under
/// it. A borrow reaches its value through a root that some frame counts, so
/// keeping the root is what keeps what the borrow names.
///
/// **`room` is what the walk's scratch may take**: `bun nv proofs
/// --overshoot`'s bound less what the request already held, or `None` under no
/// ceiling. Where the scratch does not fit, nothing is walked and the request
/// ends on its breach, as it would with no collector. The walk would otherwise
/// carry a request past the bound that the collector exists to keep it under.
pub(crate) fn collect(list: &LiveList, room: Option<usize>) -> usize {
    reclaim(list, room)
}

/// Dismantles the members of `list` that nothing outside it can reach, and
/// answers how many that was — [`sweep`]'s walk and [`collect`]'s, which are
/// one walk because they are one question asked at two moments.
///
/// # Why this is not simply "everything still on the list"
///
/// That reading is the obvious one, and it frees memory
/// somebody is still holding. A `Value` **does** leave a context: `crate::abi`'s
/// `call` answers one to its Rust caller, and a `Core` member that builds an
/// instance answers one to the helper that asked for it. Neither has released
/// it by the time the context goes down. Freeing those would be a
/// use-after-free, and security is never traded, so the sweep frees only what it can *show* is unreachable and
/// leaves anything it cannot.
///
/// # The five walks
///
/// 1. **Snapshot the list and sort it by address**, so the tallies below are
///    indexed by a member's position, found by binary search.
/// 2. **Tally, per member and per shared array, how many of its references
///    come from a member's field slot or from an element of an array the walk
///    reached.** A member or an array whose count that tally does not
///    *exactly* account for is reachable from something outside the list — or
///    is held in a way this walk does not model, which is the same answer. So is
///    a member with a count of zero: this walk may run in a `finally` that a
///    release runs, and that release still has the member to free.
/// 3. **Mark** those members and arrays live, and everything reachable from
///    them: an object a live member points at is live however its own tally
///    reads.
/// 4. **Every unmarked member gains one reference**, the sweep's own, so that
///    walk 5's decrements cannot free a member out from under the walk
///    standing on it — and then drops every reference it holds, through
///    [`crate::release`]'s one worklist. An array or a string a cycle was
///    keeping alive is freed there, by the ordinary path, rather than
///    abandoned.
/// 5. **Every unmarked member is released once**, which is now its last
///    reference. Its slots are already null, so each dismantle is the header
///    alone — but it is a dismantle, so a member's own teardown runs.
///
/// **A reference held through an array is tallied too.** An array at a count
/// of one has the slot or the element the walk found it in as its only owner,
/// so its elements are read there and nothing is recorded for it. An array at
/// a higher count is *shared*, and gets a tally of its own ([`SharedArray`]).
/// Its elements are read once, however many owners the walk finds. Where the
/// tally equals its count, every owner is inside the walk. Where it does not, a
/// Rust caller, a frame or another context has the array too, so walk 3 starts
/// from its elements as it starts from a live member.
///
/// A tally may only come out at or below the count it is compared with, and a
/// `debug_assertions` assertion pins that for both. A tally above it would be
/// claiming holds that are not there and would free something somebody still
/// has.
///
/// Both walks read the same edges: an object reachable from a *live* member
/// only through that member's array is marked live by walk 3, or the tally
/// would have turned a survivor into garbage.
///
/// **At teardown no user code runs**, which is what makes the order within a
/// dead cycle unobservable there: a suspended generator's
/// unwind entry point reaches its context through
/// [`crate::ctx::with_current`], and at a context's own teardown there is
/// none. In flight there is, and walk 5 runs it — the same entry point the
/// ordinary release of an abandoned generator already runs between two
/// statements, on the same terms. What that code must not do is re-enter this
/// walk, and [`LiveList::walking`] is what stops it.
///
/// **What it spends:** [`SCRATCH_PER_MEMBER`] bytes per live object at its
/// peak, and O(n log n) for the sort and the lookups, spent only where the
/// request was about to stop anyway. At teardown, which is already O(live
/// values) by `rule:security/isolate-teardown-is-a-drain-then-a-sweep`; and in
/// flight at a poll whose ceiling the allocator had already crossed, where the
/// alternative was a `FATAL`. A request inside its ceiling pays nothing, per
/// `rule:programs/memory-priority`. A `HashMap` from address to position cost
/// about twice the bytes per object, and at a million live objects that put a
/// 64 MiB request at 1.78 times its ceiling. Each shared array that may name an
/// object costs up to [`SCRATCH_PER_SHARED_ARRAY`] bytes more. `room` is
/// [`collect`]'s, and it bounds both: an array past it gets no tally and its
/// elements are not read, so what they name counts as held from outside.
fn reclaim(list: &LiveList, room: Option<usize>) -> usize {
    if list.walking.replace(true) {
        // Reached from inside walk 5's own dismantling — see
        // [`LiveList::walking`]. The outer walk owns every member it condemned
        // and is about to free them; there is nothing here for a second one.
        return 0;
    }
    let _walking = Walking(list);
    let len = list.len();
    if len == 0 {
        return 0;
    }
    let most_shared = match room {
        None => usize::MAX,
        Some(room) => match room.checked_sub(len.saturating_mul(SCRATCH_PER_MEMBER)) {
            None => return 0,
            Some(left) => left / SCRATCH_PER_SHARED_ARRAY,
        },
    };
    let mut members = list.members(len);
    #[cfg(debug_assertions)]
    for &member in &members {
        // The other half of the stamp, and the exact one: every member of this
        // list says this list is where it belongs. A member that says
        // otherwise was moved between lists by something other than
        // `relink_to_current`, and this sweep is about to decide the fate of an
        // object another context believes is its own.
        #[cfg(debug_assertions)]
        #[expect(unsafe_code, reason = "every member of the list is a live allocation")]
        unsafe {
            assert!(
                std::ptr::eq((*member).owner.get(), std::ptr::from_ref(list)),
                "an object on one context's live list is stamped with another's \
                 — see `crates/nvs-runtime/src/object.rs`'s module docs"
            );
        }
    }
    members.sort_unstable();
    let seat = |target: *mut ObjHeader| members.binary_search(&target).ok();

    let mut held = vec![0_usize; members.len()];
    let mut shared: HashMap<*mut ArrayHeader, SharedArray> = HashMap::new();
    let mut arrays = Vec::new();
    let mut tally = |value: Value, arrays: &mut Vec<*mut ArrayHeader>| match edge(value) {
        Some(Edge::Object(target)) => {
            if let Some(at) = seat(target) {
                held[at] += 1;
            }
        }
        Some(Edge::Sole(array)) => arrays.push(array),
        Some(Edge::Shared(array)) => {
            if let Some(known) = shared.get_mut(&array) {
                known.held += 1;
            } else if shared.len() < most_shared {
                let first = SharedArray {
                    held: 1,
                    live: false,
                };
                shared.insert(array, first);
                arrays.push(array);
            }
        }
        None => {}
    };
    for &member in &members {
        each_slot(member, |value| tally(value, &mut arrays));
        while let Some(array) = arrays.pop() {
            each_element(array, |value| tally(value, &mut arrays));
        }
    }

    // The tally's one bound, per this function's docs: every reference it
    // counts is a reference that is really there, so it can only ever come out
    // at or below the count it is compared against. A tally above it would be
    // double-counting an edge, and what it overshot would read as fully
    // internal while something outside the list still held it.
    #[cfg(debug_assertions)]
    {
        for (at, &member) in members.iter().enumerate() {
            assert!(
                held[at] <= refcount(member),
                "the walk's tally counted more references to an object than it \
                 has — see `reclaim`'s docs in `crates/nvs-runtime/src/object.rs`"
            );
        }
        for (&array, known) in &shared {
            assert!(
                known.held <= array_refcount(array),
                "the walk's tally counted more references to an array than it \
                 has — see `reclaim`'s docs in `crates/nvs-runtime/src/object.rs`"
            );
        }
    }

    // A member is marked as it is pushed, so each is pushed at most once and
    // the stack never outgrows the tally it replaces. So is a shared array.
    let mut live: Vec<bool> = (0..members.len())
        .map(|at| {
            let count = refcount(members[at]);
            // A count of zero is a member some release has queued on its
            // worklist and has not taken apart yet. That release frees it.
            count == 0 || count != held[at]
        })
        .collect();
    drop(held);
    let mut reachable = Vec::with_capacity(members.len());
    reachable.extend((0..members.len()).filter(|&at| live[at]));
    for (&array, known) in &mut shared {
        if array_refcount(array) != known.held {
            known.live = true;
            arrays.push(array);
        }
    }
    let mut mark = |value: Value,
                    reachable: &mut Vec<usize>,
                    arrays: &mut Vec<*mut ArrayHeader>| match edge(value) {
        Some(Edge::Object(target)) => {
            if let Some(next) = seat(target)
                && !std::mem::replace(&mut live[next], true)
            {
                reachable.push(next);
            }
        }
        Some(Edge::Sole(array)) => arrays.push(array),
        // An array with no tally had no room for one. The references its
        // elements have were not counted, so what they name is marked already.
        Some(Edge::Shared(array)) => {
            if let Some(known) = shared.get_mut(&array)
                && !std::mem::replace(&mut known.live, true)
            {
                arrays.push(array);
            }
        }
        None => {}
    };
    loop {
        if let Some(array) = arrays.pop() {
            each_element(array, |value| mark(value, &mut reachable, &mut arrays));
        } else if let Some(at) = reachable.pop() {
            each_slot(members[at], |value| {
                mark(value, &mut reachable, &mut arrays);
            });
        } else {
            break;
        }
    }
    drop((reachable, arrays, shared));

    // Taken in list order, not address order: walk 5 runs Novis code in
    // flight, so the order it dismantles in is observable.
    let dead = live.iter().filter(|&&live| !live).count();
    if dead == 0 {
        return 0;
    }
    let mut garbage = Vec::with_capacity(dead);
    for member in list.members(len) {
        if seat(member).is_some_and(|at| !live[at]) {
            garbage.push(member);
        }
    }
    drop(live);
    drop(members);
    let reclaimed = garbage.len();
    for &member in &garbage {
        bump(member);
    }
    // Every collection in the cycle leaves its members' lists before any
    // object of the cycle is freed, so the order of freeing never matters.
    // Its slots are `null` by the time it is dismantled, so the unlink there
    // finds nothing.
    for &member in &garbage {
        #[expect(unsafe_code, reason = "every member of `garbage` is live here")]
        let hooks = unsafe { (*NvsObj::class_of(member)).collection };
        if let Some(hooks) = hooks {
            (hooks.unlink_all)(Value::from_obj_ptr(member));
        }
    }
    for &member in &garbage {
        #[expect(
            unsafe_code,
            reason = "the walk above holds one reference to every member of \
                      `garbage`, so none can be freed here; each slot was \
                      initialized by `new` and holds exactly the one reference \
                      being dropped"
        )]
        unsafe {
            for index in 0..field_count(member) {
                crate::release::release_value(field_ptr(member, index).replace(Value::null()));
            }
        }
    }
    for member in garbage {
        #[expect(
            unsafe_code,
            reason = "nothing outside `garbage` referred to this member, and \
                      every reference from inside it was dropped above, so the \
                      walk's own reference is the last one"
        )]
        unsafe {
            crate::release::release_value(Value::from_obj_ptr(member));
        }
    }
    reclaimed
}

/// The most [`reclaim`]'s scratch holds per live object: the sorted snapshot,
/// and then either the tally or the mark stack beside it, plus one mark byte.
/// The list of garbage is taken after the tally and the stack are freed, and
/// is never larger than either.
const SCRATCH_PER_MEMBER: usize = 2 * size_of::<usize>() + size_of::<bool>();

/// The most [`reclaim`]'s scratch holds per shared array: an entry of its map,
/// which has two buckets per entry just after it grew and the old half beside
/// them while it grows, and a place on the stack of arrays to read, which grows
/// the same way.
const SCRATCH_PER_SHARED_ARRAY: usize =
    4 * (size_of::<(*mut ArrayHeader, SharedArray)>() + 1) + 3 * size_of::<usize>();

/// What [`reclaim`] knows of one array that has more than one owner.
struct SharedArray {
    /// How many of its owners the walk found.
    held: usize,
    /// Whether something outside the walk can reach it.
    live: bool,
}

/// Lowers [`LiveList::walking`] however the walk it brackets leaves, so that a
/// panic out of a dismantle does not leave a context unable to collect again.
struct Walking<'list>(&'list LiveList);

impl Drop for Walking<'_> {
    fn drop(&mut self) {
        self.0.walking.set(false);
    }
}

/// Empties `list` of whatever [`sweep`] did not free, taking each survivor off
/// it rather than leaving it pointing at a list that is about to go.
///
/// **This is not tidying — it is the whole of why an object may outlive its
/// context at all.** A member's `prev` names the link that points *at* it,
/// which for the first member is the [`LiveList`]'s own head cell; that cell
/// lives in the `Rc` the context holds and dies with the context. A survivor
/// left linked would write eight bytes into that freed allocation the next time
/// its reference count reached zero, which is a heap corruption whose symptom
/// surfaces in whatever allocation the block was reused for.
///
/// A guard rather than a call at the end, so that it also runs on the panicking
/// path out of a sweep — a detached survivor is freed by its own refcount, so
/// the worst this leaves is what the ordinary rules already leave.
struct Detach<'list>(&'list LiveList);

impl Drop for Detach<'_> {
    fn drop(&mut self) {
        let mut member = self.0.head.get();
        while !member.is_null() {
            #[expect(
                unsafe_code,
                reason = "every member of the list is a live allocation: it \
                          leaves the list in `unlink` before it is freed"
            )]
            unsafe {
                let next = (*member).next.get();
                (*member).prev.set(std::ptr::null());
                (*member).next.set(std::ptr::null_mut());
                member = next;
            }
        }
        self.0.head.set(std::ptr::null_mut());
    }
}

/// How many field slots the object at `ptr` has.
///
/// Not `unsafe` to call from this module for [`bump`]'s reason: every caller
/// here already holds a live handle.
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
fn field_count(ptr: *mut ObjHeader) -> usize {
    #[expect(
        unsafe_code,
        reason = "every caller in this module holds a live reference to `ptr`, \
                  so its descriptor is live too"
    )]
    unsafe {
        (&*NvsObj::class_of(ptr)).fields.len()
    }
}

/// This object's current reference count, for [`reclaim`]'s tally and for
/// [`crate::revoke::revoke`]. The revoked flag is masked off.
pub(crate) fn refcount(ptr: *mut ObjHeader) -> usize {
    #[expect(
        unsafe_code,
        reason = "every caller in this module holds a live reference to `ptr`"
    )]
    unsafe {
        crate::revoke::count_of((*ptr).refcount.get())
    }
}

/// This array's current reference count.
fn array_refcount(ptr: *mut ArrayHeader) -> usize {
    #[expect(
        unsafe_code,
        reason = "every caller read `ptr` out of a live object's slot or a live \
                  array's element, and nothing was released since"
    )]
    unsafe {
        crate::array::NvsArray::refcount_of(ptr)
    }
}

/// What one value says about who holds what, as [`reclaim`] reads it.
enum Edge {
    /// One reference to an object.
    Object(*mut ObjHeader),
    /// An array with no owner but the place the value was read from. It cannot
    /// contain itself, since being its own element would be a second reference.
    Sole(*mut ArrayHeader),
    /// One of the several references to an array.
    Shared(*mut ArrayHeader),
}

/// The edge `value` is, read out of a live object's slot or a live array's
/// element. It is the one reader of the graph, so [`reclaim`]'s tally and its
/// mark walk agree on what an edge is. An array that never had an object or an
/// array written into it is no edge, and neither is an immortal one, whose
/// elements are constants.
fn edge(value: Value) -> Option<Edge> {
    const HOLDERS: u64 = crate::array::written_bit(Tag::Object as u8)
        | crate::array::written_bit(Tag::Array as u8)
        | crate::array::WRITTEN_UNKNOWN;
    match value.tag()? {
        Tag::Object => (value.obj_ptr())
            .filter(|target| !target.is_null())
            .map(Edge::Object),
        Tag::Array => {
            let array = value.array_ptr().filter(|array| !array.is_null())?;
            let count = array_refcount(array);
            if count == crate::IMMORTAL_REFCOUNT
                || borrowed_array(array).written_tags() & HOLDERS == 0
            {
                return None;
            }
            Some(if count == 1 {
                Edge::Sole(array)
            } else {
                Edge::Shared(array)
            })
        }
        _ => None,
    }
}

/// The array at `ptr` with no reference of its own, for a read.
fn borrowed_array(ptr: *mut ArrayHeader) -> std::mem::ManuallyDrop<crate::array::NvsArray> {
    #[expect(
        unsafe_code,
        reason = "every caller read `ptr` out of a live object's slot or a live \
                  array's element, and the handle is never dropped, so it \
                  releases nothing"
    )]
    std::mem::ManuallyDrop::new(unsafe { crate::array::NvsArray::from_raw(ptr) })
}

/// Gives `read` every field slot of the object at `ptr`, borrowed.
fn each_slot(ptr: *mut ObjHeader, mut read: impl FnMut(Value)) {
    for index in 0..field_count(ptr) {
        #[expect(
            unsafe_code,
            reason = "every caller in this module holds a live reference to \
                      `ptr`, and every slot was initialized by `new`"
        )]
        read(unsafe { *field_ptr(ptr, index) });
    }
}

/// Gives `read` every element of the array at `ptr`, borrowed.
fn each_element(ptr: *mut ArrayHeader, mut read: impl FnMut(Value)) {
    borrowed_array(ptr).every_value(|value| {
        read(value);
        true
    });
}

/// Byte offset of the reference count within [`ObjHeader`].
pub const OBJ_REFCOUNT_OFFSET: usize = std::mem::offset_of!(ObjHeader, refcount);

/// Byte offset of the class-descriptor pointer within [`ObjHeader`].
pub const OBJ_CLASS_OFFSET: usize = std::mem::offset_of!(ObjHeader, class);

/// Byte offset of field slot zero, relative to the [`ObjHeader`] pointer.
pub const FIELDS_OFFSET: usize = std::mem::size_of::<ObjHeader>();

/// Byte stride between consecutive field slots — one whole [`Value`].
pub const FIELD_STRIDE: usize = std::mem::size_of::<Value>();

/// Byte offset of field slot `index`, relative to the [`ObjHeader`] pointer.
///
/// This is the one place the arithmetic lives, so `nvs-codegen` queries the
/// layout rather than restating it.
///
/// # Panics
///
/// If the offset overflows a `usize`, which no real class reaches.
#[must_use]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
#[expect(
    clippy::panic,
    reason = "no program reaches this: every index is a slot of a compiled \
              class, and a class's property count is far below the bound"
)]
pub const fn field_offset(index: usize) -> usize {
    match index.checked_mul(FIELD_STRIDE) {
        Some(scaled) => match FIELDS_OFFSET.checked_add(scaled) {
            Some(offset) => offset,
            None => panic!("an object's field offset overflows the address space"),
        },
        None => panic!("an object's field offset overflows the address space"),
    }
}

/// The alignment an [`ObjHeader`] must be written at.
///
/// Published for `nvs-codegen`, which places one in a data section rather than
/// in an allocation and so has to state the alignment [`obj_layout`] would
/// otherwise have handed to `alloc` — [`crate::HEADER_ALIGN`]'s twin one
/// representation over.
pub const OBJ_ALIGN: usize = std::mem::align_of::<ObjHeader>();

/// The bytes a compiled unit writes for an instance that must never be freed —
/// [`crate::immortal_header_bytes`]'s twin one representation over, and this
/// module's § *Decision: an immortal instance is on no list at all* for why it
/// is sound to share one.
///
/// `slots` is one runtime [`Tag`] per field, in slot order. Each slot's tag
/// byte is written and its payload left zero, and so is the `class` word: a
/// payload that is an address is a **relocation** the emitting side fills in,
/// not a number this side could know, since the unit is a relocatable object
/// before it is a loaded one
/// (`rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header`).
/// The list links stay zero, which is the state "on no list" is spelled in.
///
/// Host byte order, for [`crate::immortal_header_bytes`]'s reason exactly: this
/// JIT compiles for the machine it runs on.
#[must_use]
pub fn immortal_object_bytes(slots: &[Tag]) -> Vec<u8> {
    let mut bytes = vec![0_u8; field_offset(slots.len())];
    bytes[OBJ_REFCOUNT_OFFSET..OBJ_REFCOUNT_OFFSET + std::mem::size_of::<usize>()]
        .copy_from_slice(&crate::IMMORTAL_REFCOUNT.to_ne_bytes());
    for (index, tag) in slots.iter().enumerate() {
        bytes[field_offset(index) + Value::TAG_OFFSET] = *tag as u8;
    }
    bytes
}

/// The allocation shape for an instance with `field_count` slots.
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
fn obj_layout(field_count: usize) -> Layout {
    let size = field_offset(field_count);
    #[expect(
        clippy::expect_used,
        reason = "no program reaches this: the alignment is a power of two, and \
                  `field_count` is the declared property count of a compiled \
                  class, so the size is far below `isize::MAX`"
    )]
    Layout::from_size_align(size, std::mem::align_of::<ObjHeader>())
        .expect("an object layout is always valid: alignment is a power of two")
}

/// The bytes one instance with `field_count` slots takes, for a builder whose
/// count of objects is the input's choice. [`NvsObj::new`] does not ask the
/// memory ceiling, so such a builder asks for this first.
pub(crate) fn instance_bytes(field_count: usize) -> usize {
    obj_layout(field_count).size()
}

const _: () = assert!(std::mem::align_of::<Value>() <= std::mem::align_of::<ObjHeader>());

/// An owning handle to one reference of an Novis object.
///
/// Cloning retains, dropping releases — so Rust-side code (helpers, tests, and
/// eventually `nvs-stdlib`) manipulates objects without writing a refcount
/// operation by hand, exactly the way [`crate::NvsStr`] already works.
/// Compiled code instead calls the
/// [`nvs_object_new`]/[`nvs_object_retain`]/[`nvs_object_release`] primitives.
///
/// Neither `Send` nor `Sync`, by construction — see [`crate::string`]'s own
/// docs for the reasoning, which is identical here.
#[repr(transparent)]
pub struct NvsObj {
    ptr: NonNull<ObjHeader>,
}

impl NvsObj {
    /// Allocates a fresh instance of `class` with a reference count of one and
    /// every field slot `null`.
    ///
    /// The slots start `null` rather than uninitialized so that an object
    /// released *before* its constructor finished — a `throw` partway through
    /// one — sweeps well-formed values.
    /// `rule:classes/definite-property-initialization`
    /// makes that state unobservable to Novis code; this only makes it safe to
    /// free.
    ///
    /// # Safety
    ///
    /// `class` must refer to a descriptor that stays live for at least as long
    /// as the object.
    ///
    /// Everything a [`ClassTable`] setter wrote into it must be what that
    /// setter's own doc asks for: each code address a function of the stated
    /// signature, and each descriptor and wire contract live for as long. The
    /// setters are safe because a table only stores those addresses. The
    /// object is what reaches them, first when it is released.
    ///
    /// # Panics
    ///
    /// Aborts the process through [`handle_alloc_error`] if the allocator
    /// fails — see [`crate::NvsStr::new`] for why that is the honest behaviour
    /// until a per-request arena exists.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "the descriptor's liveness is the caller's obligation to state"
    )]
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    pub unsafe fn new(class: *const ClassDesc) -> Self {
        #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
        let object = unsafe { Self::alloc(class) };
        #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
        let desc = unsafe { &*class };
        // Every armed slot — a declared `= expr` default, or `rule:classes/an-unwritten-property-read-throws`'s
        // never-written marker — written over the null the slot was just
        // given; see [`ClassDesc::defaults`]. `set_field` releases what it
        // overwrites, which is a `null` here and therefore free.
        for (slot, default) in &desc.defaults {
            object.set_field(*slot, default.materialize());
        }
        object
    }

    /// The allocation half of [`NvsObj::new`]: a fresh instance with every
    /// slot `null` and **no** default applied.
    ///
    /// Its own entry point for exactly one caller — [`nvs_object_clone`],
    /// which overwrites every slot with the source's value and would otherwise
    /// allocate a default string only to release it one line later.
    ///
    /// # Safety
    ///
    /// As [`NvsObj::new`].
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "the descriptor's liveness is the caller's obligation to state"
    )]
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    unsafe fn alloc(class: *const ClassDesc) -> Self {
        #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
        let field_count = unsafe { (&*class).fields.len() };
        let layout = obj_layout(field_count);
        #[expect(
            unsafe_code,
            reason = "a flexible-array-member allocation cannot be expressed in \
                      safe Rust; `layout` is non-zero-sized because \
                      FIELDS_OFFSET > 0, which is `alloc`'s one precondition"
        )]
        let raw = unsafe { alloc(layout) };
        let Some(ptr) = NonNull::new(raw.cast::<ObjHeader>()) else {
            handle_alloc_error(layout)
        };
        // The `owner` stamp is a debug build's alone, so its bytes are not
        // counted, and a counted run prints what a release build prints.
        #[cfg(debug_assertions)]
        crate::budget::uncount_debug_bytes(size_of::<Cell<*const LiveList>>());
        #[expect(
            unsafe_code,
            reason = "`ptr` is a fresh, uninitialized, correctly aligned \
                      allocation of exactly `layout`, so writing the header and \
                      then `field_count` Values behind it stays inside it; \
                      `Value` is no more aligned than `ObjHeader`, asserted above"
        )]
        unsafe {
            ptr.as_ptr().write(ObjHeader {
                refcount: Cell::new(1),
                class,
                next: Cell::new(std::ptr::null_mut()),
                prev: Cell::new(std::ptr::null()),
                #[cfg(debug_assertions)]
                owner: Cell::new(std::ptr::null()),
            });
            let slots = raw.add(FIELDS_OFFSET).cast::<Value>();
            for index in 0..field_count {
                slots.add(index).write(Value::null());
            }
        }
        // The live list this object belongs to, if a context is running at all
        // — see this module's *Decision: every object is on its context's live
        // list*. A Rust caller with none stays unlinked and is freed by its
        // refcount alone.
        let list = crate::ctx::current_live_list();
        if !list.is_null() {
            #[expect(
                unsafe_code,
                reason = "the pointer names the `LiveList` allocation the \
                          current context holds an `Rc` to, and that context \
                          outlives this call; the object is fresh, so it is on \
                          no other list"
            )]
            unsafe {
                (*list).link(ptr.as_ptr());
            }
        }
        Self { ptr }
    }

    /// The class this is an instance of.
    #[must_use]
    pub fn class(&self) -> *const ClassDesc {
        self.header().class
    }

    /// The slots `==` compares on this object — [`ClassDesc::value_slots`] of
    /// its class, empty for an object compared by identity.
    #[must_use]
    pub fn value_slots(&self) -> &'static [usize] {
        #[expect(
            unsafe_code,
            reason = "an object's descriptor outlives it by `NvsObj::new`'s own                       safety contract"
        )]
        unsafe {
            (*self.class()).value_slots
        }
    }

    /// How many field slots this instance has.
    #[must_use]
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    pub fn field_count(&self) -> usize {
        #[expect(
            unsafe_code,
            reason = "an object's descriptor outlives it by `NvsObj::new`'s own \
                      safety contract"
        )]
        unsafe {
            (&*self.class()).fields.len()
        }
    }

    /// `Ok` when every field slot holds a value its declared type admits, by
    /// [`ClassDesc::check_slot`]; otherwise that check's sentence for the
    /// first slot that does not.
    ///
    /// [`crate::graph`]'s decoder asks this of every object it built, once the
    /// whole graph is built, because a back-reference reaches an object whose
    /// later fields are not filled yet.
    ///
    /// # Errors
    ///
    /// The sentence above.
    pub fn check_fields(&self) -> Result<(), String> {
        #[expect(
            unsafe_code,
            reason = "an object's descriptor outlives it by `NvsObj::new`'s own \
                      safety contract"
        )]
        let class = unsafe { &*self.class() };
        for (index, name) in class.fields.iter().enumerate() {
            class.check_slot(index, name, self.field(index))?;
        }
        Ok(())
    }

    /// Reads field slot `index` **without** taking a reference to whatever it
    /// holds — the borrow-shaped read `nvs_ir::InstKind::FieldGet` performs.
    ///
    /// # Panics
    ///
    /// If `index` is out of range for this object's class.
    #[must_use]
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    pub fn field(&self, index: usize) -> Value {
        assert!(
            index < self.field_count(),
            "field slot {index} is out of range for {}",
            self.class_name()
        );
        #[expect(
            unsafe_code,
            reason = "the bound was just checked. `new` gives every slot a value \
                      and each later write replaces it with another, so the slot \
                      is initialized. This handle is a live reference to the object"
        )]
        unsafe {
            *field_ptr(self.ptr.as_ptr(), index)
        }
    }

    /// Reads field slot `index` and leaves `null` there, **transferring** the
    /// reference the slot held to the caller.
    ///
    /// The one operation [`Self::field`] (a borrow) and [`Self::set_field`] (a
    /// release-then-store) cannot compose into: `crate::throwable`'s backtrace
    /// append needs the array's *only* reference in hand so copy-on-write does
    /// not separate it, and retaining first would do exactly that.
    ///
    /// # Panics
    ///
    /// If `index` is out of range for this object's class.
    #[must_use]
    pub(crate) fn take_field(&self, index: usize) -> Value {
        assert!(
            index < self.field_count(),
            "field slot {index} is out of range for {}",
            self.class_name()
        );
        #[expect(
            unsafe_code,
            reason = "the bound was just checked; the slot held a well-formed \
                      Value whose single reference is moved to the caller, and \
                      `null` needs none"
        )]
        unsafe {
            let slot = field_ptr(self.ptr.as_ptr(), index);
            let held = *slot;
            slot.write(Value::null());
            held
        }
    }

    /// Overwrites field slot `index` with `value`, releasing whatever it held.
    ///
    /// Takes over `value`'s reference: the object owns it afterwards, exactly
    /// the way `nvs_ir::InstKind::FieldSet`'s caller-side retain arranges.
    ///
    /// # Panics
    ///
    /// If `index` is out of range for this object's class.
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    pub fn set_field(&self, index: usize, value: Value) {
        assert!(
            index < self.field_count(),
            "field slot {index} is out of range for {}",
            self.class_name()
        );
        #[expect(
            unsafe_code,
            reason = "the bound was just checked; the slot held a well-formed \
                      Value whose reference this object owned, so releasing it \
                      once it is out of the slot is exactly one release"
        )]
        unsafe {
            // Store, then release: a `finally` the release runs reads the new
            // value, never a freed one.
            field_ptr(self.ptr.as_ptr(), index).replace(value).release();
        }
    }

    /// How many owners currently hold this allocation. The revoked flag is
    /// masked off.
    #[must_use]
    pub fn refcount(&self) -> usize {
        crate::revoke::count_of(self.header().refcount.get())
    }

    /// The class's rendered name.
    #[must_use]
    pub fn class_name(&self) -> &str {
        #[expect(
            unsafe_code,
            reason = "an object's descriptor outlives it by `NvsObj::new`'s own \
                      safety contract"
        )]
        unsafe {
            (*self.class()).name()
        }
    }

    /// Whether this object is an instance of `class` — `$x is C`.
    ///
    /// # Safety
    ///
    /// `class` must refer to a live descriptor.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "the named descriptor's liveness is the caller's obligation"
    )]
    pub unsafe fn is_instance_of(&self, class: *const ClassDesc) -> bool {
        #[expect(
            unsafe_code,
            reason = "this object's own descriptor is live by `new`'s contract, \
                      and the caller guarantees the named one is"
        )]
        unsafe {
            (*self.class()).conforms_to(class)
        }
    }

    fn header(&self) -> &ObjHeader {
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
    /// pointer to [`nvs_object_release`] or [`NvsObj::from_raw`].
    #[must_use]
    pub fn into_raw(self) -> *mut ObjHeader {
        let ptr = self.ptr.as_ptr();
        std::mem::forget(self);
        ptr
    }

    /// Reclaims a reference previously given up by [`NvsObj::into_raw`].
    ///
    /// # Safety
    ///
    /// `ptr` must refer to a live object allocation, and the caller must own
    /// the one reference the handle takes over, which the handle's drop
    /// releases. [`NvsObj::into_raw`] and [`nvs_object_new`] give such a
    /// pointer.
    ///
    /// A caller that only borrows the object may build a handle too, when it
    /// never drops the handle and never gives it away, as with a
    /// `ManuallyDrop`. The object must then stay live for the handle's use.
    ///
    /// # Panics
    ///
    /// If `ptr` is null, which no Novis object pointer ever is.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "reclaiming a reference is the caller's obligation to state"
    )]
    pub unsafe fn from_raw(ptr: *mut ObjHeader) -> Self {
        Self {
            ptr: NonNull::new(ptr).expect("an Novis object pointer is never null"),
        }
    }

    /// How many owners hold the object `ptr` refers to.
    ///
    /// # Safety
    ///
    /// `ptr` must refer to a live Novis object allocation.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "the pointee's liveness is the caller's obligation to state"
    )]
    pub unsafe fn refcount_of(ptr: *const ObjHeader) -> usize {
        #[expect(unsafe_code, reason = "the caller guarantees the allocation is live")]
        unsafe {
            crate::revoke::count_of((*ptr).refcount.get())
        }
    }

    /// The count word of the object `ptr` refers to: its reference count, with
    /// [`crate::revoke::REVOKED`] set once it is revoked. Only
    /// [`crate::revoke`] reads and writes the flag through it.
    ///
    /// # Safety
    ///
    /// `ptr` must refer to a live Novis object allocation, and the returned
    /// reference must not outlive it.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "the pointee's liveness is the caller's obligation to state"
    )]
    pub(crate) unsafe fn count_word<'a>(ptr: *const ObjHeader) -> &'a Cell<usize> {
        #[expect(unsafe_code, reason = "the caller guarantees the allocation is live")]
        unsafe {
            &(*ptr).refcount
        }
    }

    /// The class of the object `ptr` refers to.
    ///
    /// # Safety
    ///
    /// `ptr` must refer to a live Novis object allocation.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "the pointee's liveness is the caller's obligation to state"
    )]
    #[deny(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )]
    pub unsafe fn class_of(ptr: *const ObjHeader) -> *const ClassDesc {
        #[expect(unsafe_code, reason = "the caller guarantees the allocation is live")]
        unsafe {
            (*ptr).class
        }
    }
}

impl Clone for NvsObj {
    fn clone(&self) -> Self {
        bump(self.ptr.as_ptr());
        Self { ptr: self.ptr }
    }
}

impl Drop for NvsObj {
    fn drop(&mut self) {
        #[expect(
            unsafe_code,
            reason = "this handle owns exactly the reference being dropped"
        )]
        unsafe {
            release_graph(self.ptr.as_ptr());
        }
    }
}

impl fmt::Debug for NvsObj {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NvsObj")
            .field("class", &self.class_name())
            .field("refcount", &self.refcount())
            .field("fields", &self.field_count())
            .finish()
    }
}

/// The address of field slot `index` within the object at `ptr`.
///
/// # Safety
///
/// `ptr` must refer to a live Novis object allocation with more than `index`
/// field slots.
#[expect(
    unsafe_code,
    reason = "the pointee's liveness and the slot's existence are the caller's \
              obligation to state"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
unsafe fn field_ptr(ptr: *mut ObjHeader, index: usize) -> *mut Value {
    // A debug-only bound, and deliberately not a release one. `nvs-codegen`
    // resolves the slot at compile time from the same `ir::Class::fields` list
    // that built this object's descriptor (`Classes::define`), so the two
    // cannot disagree about a *count*; what this catches is the narrower case
    // where a static class label names a layout the receiver does not have —
    // a subclass whose slots stopped being a prefix of its ancestor's, or a
    // receiver type the checker got wrong. Carrying it into release would put
    // a load and a compare on every field access, which buys too little for
    // the price when the conformance suite and the fuzz targets run debug.
    // The erased path does not need this: `nvs_object_slot_get` reads the
    // slot off the receiver's own descriptor by name.
    #[cfg(debug_assertions)]
    {
        #[expect(
            unsafe_code,
            reason = "the caller guarantees the allocation is live, so its \
                      descriptor is too"
        )]
        let count = unsafe { (*NvsObj::class_of(ptr)).field_count() };
        assert!(
            index < count,
            "field slot {index} is out of range for a class with {count} slots"
        );
    }
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the slot is inside the allocation, and \
                  `NvsObj::new` initialized every one of them"
    )]
    unsafe {
        ptr.cast::<u8>().add(field_offset(index)).cast::<Value>()
    }
}

/// Adds one reference to the object at `ptr`.
///
/// Not itself `unsafe` to *call* from this module because every caller here
/// already holds a live handle; the pointer dereference is the usual "a live
/// allocation" obligation stated at each call site.
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
fn bump(ptr: *mut ObjHeader) {
    #[expect(
        unsafe_code,
        reason = "every caller in this module holds a live reference to `ptr`"
    )]
    let header = unsafe { &*ptr };
    let count = header.refcount.get();
    // A constant in a compiled unit's data section is reachable from every
    // core, so its count is read and never written — see this module's
    // § *Decision: an immortal instance is on no list at all*. A revoked
    // object's flag is the top bit, and adding one leaves it in place: no
    // count reaches the bit below it.
    if count == crate::IMMORTAL_REFCOUNT {
        return;
    }
    #[expect(
        clippy::expect_used,
        reason = "no program reaches this: every reference is a stored pointer, \
                  and the address space cannot hold `usize::MAX` of them"
    )]
    header.refcount.set(
        count
            .checked_add(1)
            .expect("an Novis object's reference count cannot overflow a usize"),
    );
}

/// Drops one reference to the object at `ptr`, reporting whether that was the
/// last.
///
/// Does **not** free: [`crate::release`] owns that step, so a nested field's
/// release never recurses.
///
/// # Safety
///
/// `ptr` must refer to a live Novis object allocation whose reference the caller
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
pub(crate) unsafe fn drop_one(ptr: *mut ObjHeader) -> bool {
    #[expect(unsafe_code, reason = "the caller guarantees the allocation is live")]
    let header = unsafe { &*ptr };
    let count = header.refcount.get();
    // [`bump`]'s compare, and the same sentence: an immortal constant is never
    // the last reference because it is never a reference this side owns.
    if count == crate::IMMORTAL_REFCOUNT {
        return false;
    }
    #[expect(
        clippy::expect_used,
        reason = "no program reaches this: the caller owns a reference, so the \
                  count is at least one"
    )]
    let remaining = count
        .checked_sub(1)
        .expect("a released object holds the caller's reference");
    header.refcount.set(remaining);
    // The revoked flag is not a reference: a revoked object is freed with its
    // last one.
    crate::revoke::count_of(remaining) == 0
}

/// Drops one reference to `root`, freeing it and everything it solely owns.
///
/// Iterative by construction — [`crate::release`] owns the worklist, and its
/// own docs are the one home for why the depth of a user's data structure must
/// not decide whether the process survives freeing it.
///
/// # Safety
///
/// `root` must refer to a live Novis object allocation whose reference the
/// caller owns, and must not be released twice.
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
pub unsafe fn release_graph(root: *mut ObjHeader) {
    if root.is_null() {
        return;
    }
    #[expect(
        unsafe_code,
        reason = "the caller guarantees it owns `root`'s reference"
    )]
    unsafe {
        crate::release::release_value(Value::from_obj_ptr(root));
    }
}

/// Frees an object allocation whose count reached zero, handing every field
/// slot's value to `work` rather than releasing it here — see
/// [`crate::release`].
///
/// # An abandoned generator runs its `finally` first
///
/// A class that answers [`GENERATOR_UNWIND_METHOD`] is a generator's state
/// class, and one reaching this while still suspended has `finally` bodies the
/// program entered and never left. They run **before** the field sweep below,
/// because that is where their parked locals still are: the unwind entry point
/// resumes `advance()`, which reloads those very slots.
///
/// Two things make calling compiled code from a release path safe, and neither
/// is optional:
///
/// - **The count is resurrected to one first.** `gen#unwind` borrows argument
///   0 (`nvs_ir::lower::generator::lower_generator_unwind` owns why), so it
///   retains and `advance()` releases on its way out — a pair that would cross
///   zero, and re-enter the release path on the allocation already being
///   dismantled, if it started from the zero this function is handed.
/// - **The context is taken from the thread rather than passed.** A decrement
///   carries none — [`crate::ctx::CurrentCtx`] is that decision's home. With
///   no compiled frame running there is no context, no unwind runs, and the
///   sweep proceeds; that is the shape a Rust test dropping a handle takes.
///
/// # A `finally` may keep the generator it runs in
///
/// The unwind is user code, and user code can store `$this`, or a property
/// that still points at the generator, somewhere that outlives the release.
/// So the count is read again once the unwind returns. Above the one the
/// resurrection made, somebody kept the object: that one reference is dropped,
/// the object stays on its context's live list, and nothing is swept or freed.
/// The generator is finished by then, so a later `advance()` returns `false`,
/// and the release that next brings it to zero dismantles it again with no
/// `finally` left to run. The object is unlinked only after that read, which
/// is why the list never loses a member something still holds.
///
/// # A write that took a slot's own reference holds the `finally` back
///
/// An element write into a property's array may own the property's one
/// reference (`rule:types/a-replaced-value-is-changed-in-place`). Until the
/// store, the slot then names an array it does not own, and a `finally` that
/// replaces the slot would free that array while the write uses it. So
/// compiled code turns a hold on before such a write
/// (`nvs_ir::ir::InstKind::ReleaseHold`), and [`hold_back`] keeps the
/// generator until the slot has its new array. Its `finally` then runs where
/// the release of a separate old array would have run it.
///
/// # A `Core` object frees the state filed for it
///
/// A class with a [`ClassDesc::free`] hook runs it before the field sweep,
/// while the slot that holds its key is still there. It reaches the context
/// the way the unwind does, so with no compiled frame running it does not
/// run, and the state goes with the context.
///
/// # Safety
///
/// `ptr` must refer to an Novis object allocation whose reference count reached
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
pub(crate) unsafe fn dismantle(ptr: *mut ObjHeader, work: &mut crate::release::Worklist) {
    #[expect(
        unsafe_code,
        reason = "the count reached zero, and an unwind that kept the object \
                  returns before the sweep, so nothing else can observe the \
                  allocation once it is swept; every slot was initialized by \
                  `new`, and the layout is recomputed from the same field \
                  count `new` allocated with, before the header is freed"
    )]
    unsafe {
        let class = NvsObj::class_of(ptr);
        if let Some(target) = (*class).unwind_entry()
            && (hold_back(ptr) || unwind_abandoned(ptr, target))
        {
            return;
        }
        // The other end of the pair `NvsObj::alloc` opened: an object leaves
        // its context's live list exactly when it stops existing, so what the
        // list still holds at teardown is what nothing freed. Asserted before
        // the links go, because the stamp is what says whose list this was.
        #[cfg(debug_assertions)]
        assert_linked_where_it_says(ptr);
        if let Some(free) = (*class).free {
            let object = Value::from_obj_ptr(ptr);
            crate::ctx::with_current(|ctx| free(ctx, object));
        }
        // A collection takes itself off its revocable members' lists while
        // its stores still hold them (`rule:core-api/collections-drop-revoked-objects`).
        if let Some(hooks) = (*class).collection {
            (hooks.unlink_all)(Value::from_obj_ptr(ptr));
        }
        unlink(ptr);
        let field_count = (&*class).fields.len();
        for index in 0..field_count {
            if let Some(dying) = crate::release::step_field(*field_ptr(ptr, index)) {
                work.push(dying);
            }
        }
        dealloc(ptr.cast::<u8>(), obj_layout(field_count));
    }
}

/// Keeps the dying generator at `ptr` for the end of the hold, and returns
/// whether a hold was on. The generator gets back the one reference it lost,
/// and [`crate::Ctx`]'s list owns it. With no compiled frame running there is
/// no hold.
fn hold_back(ptr: *mut ObjHeader) -> bool {
    crate::ctx::with_current(|ctx| {
        if ctx.release_hold == 0 {
            return false;
        }
        bump(ptr);
        ctx.held_generators.push(ptr);
        ctx.release_hold = 2;
        true
    })
    .unwrap_or(false)
}

/// Ends the hold on `ctx` and releases each generator it kept, in the order
/// the write released them. With no hold on it does nothing.
///
/// The hold is off and the list is empty before the first release, because a
/// `finally` is program code and may write an element with a hold of its own.
pub(crate) fn end_release_hold(ctx: &mut crate::Ctx) {
    ctx.release_hold = 0;
    for ptr in std::mem::take(&mut ctx.held_generators) {
        #[expect(
            unsafe_code,
            reason = "`hold_back` gave the list one reference to each entry, and the \
                      list was taken, so each is released exactly once"
        )]
        unsafe {
            crate::release::release_value(Value::from_obj_ptr(ptr));
        }
    }
}

/// The cold call at the end of a hold that kept a generator: compiled code
/// makes it only where the word it cleared was two
/// (`nvs_ir::ir::InstKind::ReleaseHold`).
///
/// # Safety
///
/// `ctx` must point to the running context, with no other live reference to it.
#[expect(
    unsafe_code,
    reason = "compiled code passes the context pointer it was called with"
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
pub unsafe extern "C" fn nvs_release_held(ctx: *mut crate::Ctx) {
    #[expect(unsafe_code, reason = "the caller guarantees the context is live")]
    end_release_hold(unsafe { &mut *ctx });
}

/// Runs the unwind entry point at `target` on the dying generator at `ptr` —
/// [`dismantle`]'s first half, whose doc comment owns both of the rules below —
/// and returns whether the unwind kept the object.
///
/// When it did, the resurrection's reference is dropped here and the object
/// is left alive with the references the unwind gave it.
///
/// # Safety
///
/// `ptr` must refer to an Novis object allocation whose reference count reached
/// zero, whose class carries `target` as its [`GENERATOR_UNWIND_METHOD`] row.
#[expect(
    unsafe_code,
    reason = "reaching zero, and the address being this class's own, are both \
              the caller's obligations to state"
)]
unsafe fn unwind_abandoned(ptr: *mut ObjHeader, target: *const u8) -> bool {
    crate::ctx::with_current(|ctx| {
        // The resurrection: `gen#unwind` retains and `advance()` releases, and
        // that pair must not cross zero.
        bump(ptr);
        ctx.while_unwinding(|ctx| {
            ctx.with_pending_set_aside(|ctx| {
                // The reference the resurrection just made is the one this
                // borrows for the length of the call.
                #[expect(
                    unsafe_code,
                    reason = "the reference above keeps the generator live, and the \
                              caller guarantees that `target` is its class's own entry"
                )]
                let _ =
                    unsafe { crate::dispatch::call_unwind(ctx, Value::from_obj_ptr(ptr), target) };
            });
        });
        // Above one, a `finally` stored the object somewhere. Dropping the
        // resurrection's reference cannot reach zero then, so this is a plain
        // decrement and never a second release.
        let kept = refcount(ptr) > 1;
        if kept {
            #[expect(
                unsafe_code,
                reason = "the resurrection's reference is this function's own, \
                          and the count is above one, so this is not the last"
            )]
            unsafe {
                drop_one(ptr);
            }
        }
        kept
    })
    .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// The primitives compiled code calls
// ---------------------------------------------------------------------------
//
// The same split `crate::string`'s own primitives are on, for the same reason:
// none of these can fail, so none of them wears `rule:errors/propagation`'s checked-return
// shape. Every one is `extern "C"` and never `extern "C-unwind"`.

/// Allocates a fresh instance of `class` with a reference count of one, every
/// field slot `null`, and then every slot that declares one holding its
/// default ([`ClassDesc::defaults`]) — `nvs_ir::InstKind::New`'s allocation
/// half.
///
/// # Safety
///
/// `class` must refer to a descriptor that stays live for at least as long as
/// the object.
#[expect(
    unsafe_code,
    reason = "compiled code passes a descriptor pointer whose liveness the \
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
pub unsafe extern "C" fn nvs_object_new(class: *const ClassDesc) -> *mut ObjHeader {
    #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
    unsafe {
        NvsObj::new(class).into_raw()
    }
}

/// [`nvs_object_new`] for a `new` whose class is known only at run time:
/// `new $c()` over a `class<T>`, and `new static()`. It returns null and
/// allocates nothing when the class has no instances, an `abstract` class or
/// an interface. Compiled code branches on the null to
/// [`nvs_object_new_refused()`], which throws (`rule:types/class-reference-sites`).
///
/// A `new` of a class written by name keeps [`nvs_object_new`], because the
/// checker already refused such a class there.
///
/// **What it spends:** one byte load and one branch per such `new`.
///
/// # Safety
///
/// `class` must refer to a descriptor that stays live for at least as long as
/// the object.
#[expect(
    unsafe_code,
    reason = "compiled code passes a descriptor pointer whose liveness the \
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
pub unsafe extern "C" fn nvs_object_new_dynamic(class: *const ClassDesc) -> *mut ObjHeader {
    #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
    if unsafe { &*class }.has_no_instances() {
        return std::ptr::null_mut();
    }
    #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
    unsafe {
        NvsObj::new(class).into_raw()
    }
}

crate::nvs_helper! {
    /// The throw of a `new` whose class is known only at run time and has no
    /// instances, reached when [`nvs_object_new_dynamic`] returns null.
    /// `args[0]` is the descriptor, and this always returns an error: a
    /// `LogicError` with `construct`'s sentence for such a class.
    fn nvs_object_new_refused(_ctx, args: [1]) {
        let name = match args[0].as_class_desc().filter(|desc| !desc.is_null()) {
            #[expect(unsafe_code, reason = "a descriptor compiled code holds is live")]
            Some(desc) => unsafe { &*desc }.name().to_owned(),
            None => "?".to_owned(),
        };
        Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!("{}, so it cannot be constructed", no_instances_sentence(&name)),
        ))
    }
}

/// `rule:classes/clone-is-shallow`'s `clone`: a fresh instance of the *same* class whose every slot holds
/// what the original's held, with a reference count of one.
///
/// **Shallow, same-heap, single-level** — PHP's own rule, kept exactly. A slot
/// holding an object ends up pointing at that same object from both copies,
/// with one more reference taken, so mutating `$copy->child->name` is visible
/// through the original. That is the whole of what `clone` means; deep copying
/// is `serialize`/`unserialize`'s recursive graph copy, a different operation.
///
/// No hook runs. `rule:classes/two-copy-depths` makes `__clone` one of the magic methods Novis does
/// not have, so this is the entire operation — nothing here can throw, which
/// is why it wears no checked-return shape. A generator, which does not
/// `clone`, is refused in front of this call by [`nvs_clone_guard()`].
///
/// # Safety
///
/// `ptr` must refer to a live Novis object allocation the caller holds a
/// reference to for the duration of the call.
#[expect(
    unsafe_code,
    reason = "compiled code passes a raw object pointer whose liveness the \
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
pub unsafe extern "C" fn nvs_object_clone(ptr: *mut ObjHeader) -> *mut ObjHeader {
    if ptr.is_null() {
        return std::ptr::null_mut();
    }
    #[expect(
        unsafe_code,
        reason = "the caller guarantees `ptr` is a live allocation it holds a \
                  reference to, so borrowing it for this copy is sound"
    )]
    let (source, copy) = unsafe {
        let source = NvsObj::from_raw(ptr);
        let copy = NvsObj::alloc(source.class());
        (source, copy)
    };
    // A copy is in no collection and is not revoked, so a revocable class's
    // hidden slot stays the `null` the allocation wrote. Copying it would give
    // two objects one memberships list, freed twice. The added slot stays
    // `null` too: a copy starts with no added values.
    #[expect(unsafe_code, reason = "a live object's descriptor outlives it")]
    let class = unsafe { &*source.class() };
    for index in (0..source.field_count()).filter(|index| !class.is_hidden_slot(*index)) {
        let value = source.field(index);
        #[expect(
            unsafe_code,
            reason = "the source slot's payload is live because the source is, \
                      and the copy's slot becomes a second owner of it"
        )]
        unsafe {
            value.retain();
        }
        copy.set_field(index, value);
    }
    // A copy of a collection holds what the source holds, so each revocable
    // member gets a membership for the copy too.
    #[expect(unsafe_code, reason = "a live object's descriptor outlives it")]
    let hooks = unsafe { &*source.class() }.collection_hooks();
    // The borrow ends here: `from_raw` adopted the caller's reference, which
    // the caller still owns, so it must not be dropped with `source`.
    std::mem::forget(source);
    let copy = copy.into_raw();
    if let Some(hooks) = hooks {
        (hooks.link_all)(Value::from_obj_ptr(copy));
    }
    copy
}

crate::nvs_helper! {
    /// `nvs_ir::Helper::CloneOperandNotAnObject` — a `clone` whose operand
    /// reached run time as a tag, carrying something [`nvs_object_clone`] has no
    /// instance to copy.
    ///
    /// **Never returns `Ok`.** The tag test in front of it already decided the
    /// answer; this exists to carry PHP's own wording, whose type name is the
    /// tag the operand arrived with and therefore not a compile-time fact — see
    /// that `nvs_ir::ir::Helper` variant. The name is [`Tag::describe`]'s, which
    /// is the Novis type a program would have written rather than PHP's
    /// spelling of it, so a `uint` or a `decimal` is named as itself.
    ///
    /// **It releases `args[0]`**, the one argument in this file a helper owns
    /// rather than borrows. A helper that never returns leaves its caller no
    /// reachable point to release one at, so `nvs_ir::lower` retains a borrowed
    /// operand in front of the call and hands the reference over here.
    unsafe fn nvs_clone_not_an_object(_ctx, args: [1]) {
        let given = args[0].tag().map_or("null", Tag::describe);
        let message =
            format!("clone(): Argument #1 ($object) must be of type object, {given} given");
        #[expect(
            unsafe_code,
            reason = "the operand's reference is this call's, retained by the \
                      lowering when the frame did not already hold a fresh one, \
                      and no reachable instruction follows a helper that never \
                      returns"
        )]
        unsafe {
            args[0].release();
        }
        Err(Fault::thrown_as(crate::ThrownClass::Logic, message))
    }
}

crate::nvs_helper! {
    /// `nvs_ir::Helper::CloneGuard` — the run-time half of
    /// `rule:iteration/generator-stays-in-one-isolate`'s `clone` refusal, asked in
    /// front of every [`nvs_object_clone`]. The checker refuses a `clone` of a
    /// call to a generator, and this throws for one reached any other way: a
    /// `mixed`, an `object` or an `Iterator<T>`.
    ///
    /// The message is the copy walk's ([`GENERATOR_REFUSAL`]),
    /// because the rule makes `clone` and every copy boundary one refusal.
    /// `args[0]` is an object the caller still owns, and `Ok` is `null`.
    ///
    /// **What it spends** (`rule:programs/memory-priority`): one helper call and
    /// one load of the class per `clone`, and no allocation unless it throws.
    fn nvs_clone_guard(_ctx, args: [1]) {
        let Some(ptr) = args[0].obj_ptr().filter(|ptr| !ptr.is_null()) else {
            return Ok(Value::null());
        };
        #[expect(
            unsafe_code,
            reason = "the caller owns a reference to this object, so it is live \
                      and its descriptor is too"
        )]
        let class = unsafe { &*NvsObj::class_of(ptr) };
        if class.is_generator() {
            let message = format!("clone(): {GENERATOR_REFUSAL}");
            return Err(Fault::thrown_as(crate::ThrownClass::Logic, message));
        }
        // `rule:classes/revocable-objects`: `clone` of a revoked object throws,
        // through every static type, so the test is here and not compiled.
        crate::revoke::revoked_use(&args[0])?;
        Ok(Value::null())
    }
}

/// The iteration interfaces by the number `nvs_ir::Helper::RefuseSecretWalk`
/// passes for each.
const WALKS: [&str; 4] = ["Iterable", "Iterator", "KeyedIterable", "KeyedIterator"];

crate::nvs_helper! {
    /// `nvs_ir::Helper::RefuseSecretWalk` — `rule:security/secret-sinks-refuse`
    /// for a value that becomes an `Iterable<mixed>`, or another iteration
    /// interface with `mixed` for each argument. The reader of such a view gets
    /// each value as `mixed`, which carries no `secret`. So a class whose
    /// iteration gives secret values throws here, as its erased call does.
    ///
    /// `args[0]` is the value, or the class value of a `class<Iterable<mixed>>`,
    /// and the caller still owns it. `args[1]` is the interface's place in
    /// [`WALKS`]. A value that does not implement the interface passes, because
    /// the class test beside this call answers for it. `Ok` is `null`.
    ///
    /// **What it spends** (`rule:programs/memory-priority`): one helper call and
    /// one load of the class per such test, and no allocation unless it throws.
    fn nvs_refuse_secret_walk(_ctx, args: [2]) {
        let class = match args[0].as_class_desc() {
            Some(desc) => desc,
            None => match args[0].obj_ptr().filter(|ptr| !ptr.is_null()) {
                #[expect(
                    unsafe_code,
                    reason = "the caller owns a reference to this object, so it is live"
                )]
                Some(ptr) => unsafe { NvsObj::class_of(ptr) },
                None => return Ok(Value::null()),
            },
        };
        #[expect(
            unsafe_code,
            reason = "a class value names a descriptor of the running unit's table, and an \
                      object's descriptor outlives every instance of it"
        )]
        let class = unsafe { &*class };
        let interface = args[1]
            .as_uint()
            .and_then(|at| usize::try_from(at).ok())
            .and_then(|at| WALKS.get(at))
            .ok_or_else(|| Fault::fatal("an iteration interface with no number"))?;
        match class.secret_walk(interface) {
            Some(method) if class.conforms_to_name(interface) => {
                let written = if interface.starts_with("Keyed") {
                    "mixed, mixed"
                } else {
                    "mixed"
                };
                Err(Fault::thrown_as(
                    crate::ThrownClass::Logic,
                    format!(
                        "`{name}::{method}` returns a secret value, so `{name}` cannot be used as \
                         `{interface}<{written}>`. Use it through a variable of its class.",
                        name = class.name(),
                    ),
                ))
            }
            _ => Ok(Value::null()),
        }
    }
}

crate::nvs_helper! {
    /// `nvs_ir::Helper::WidenShape`: flags the anonymous object `args[0]`
    /// ([`Value::widen`]), which passed a test for a shape that may be wider
    /// than its own types. Any other value is left as it is.
    ///
    /// **What it spends:** one call, one load of the class and one store per
    /// passed test, and no memory.
    fn nvs_widen_shape(_ctx, args: [1]) {
        args[0].widen();
        Ok(Value::null())
    }
}

impl Value {
    /// Sets [`crate::revoke::WIDENED`] on an anonymous object: the caller is
    /// about to give out a view of it whose field types may be wider than the
    /// types it was written with. Any other value is left as it is, and so is
    /// an immortal object, whose header may be read-only.
    ///
    /// Like every reader of a `Value`'s object, it needs a live one: the
    /// caller owns a reference to it.
    pub(crate) fn widen(self) {
        if with_class(self, ClassDesc::is_shape) != Some(true) {
            return;
        }
        let Some(ptr) = self.obj_ptr() else {
            return;
        };
        #[expect(
            unsafe_code,
            reason = "the caller owns a reference to this value, so the object is \
                      live, and `with_class` found that it is not null"
        )]
        let word = unsafe { NvsObj::count_word(ptr) };
        if word.get() != crate::IMMORTAL_REFCOUNT {
            word.set(word.get() | crate::revoke::WIDENED);
        }
    }

    /// Whether [`Self::widen`] flagged this object. `false` for any other
    /// value and for an immortal object. The caller owns a reference to it.
    pub(crate) fn is_widened(self) -> bool {
        self.obj_ptr()
            .filter(|ptr| !ptr.is_null())
            .is_some_and(|ptr| {
                #[expect(
                    unsafe_code,
                    reason = "the caller owns a reference to this value, so the object \
                          is live, and the filter above refused a null pointer"
                )]
                let word = unsafe { NvsObj::count_word(ptr) }.get();
                word != crate::IMMORTAL_REFCOUNT && word & crate::revoke::WIDENED != 0
            })
    }
}

/// The object `args[0]` and the index `args[1]` of one stored added property
/// (`rule:classes/an-added-property-lives-in-one-hidden-slot`), and the
/// object's added slot. A receiver with no added slot is a compiler bug: the
/// checker refuses a stored added property on every class that has none.
fn added_place(helper: &str, args: &[Value]) -> Result<(*mut ObjHeader, i64, usize), Fault> {
    let ptr = args
        .first()
        .and_then(|value| value.obj_ptr())
        .filter(|ptr| !ptr.is_null())
        .ok_or_else(|| Fault::fatal(format!("{helper}: the receiver is not an object")))?;
    let index = args
        .get(1)
        .and_then(|value| value.as_int())
        .ok_or_else(|| Fault::fatal(format!("{helper}: the index is not an `int`")))?;
    #[expect(
        unsafe_code,
        reason = "the caller owns a reference to this object, so it is live \
                  and its descriptor is too"
    )]
    let class = unsafe { &*NvsObj::class_of(ptr) };
    let slot = class.added_slot().ok_or_else(|| {
        Fault::fatal(format!(
            "{helper}: `{}` has no slot for added properties",
            class.name()
        ))
    })?;
    Ok((ptr, index, slot))
}

/// The value the added property at `index` has on the object at `ptr`,
/// borrowed, or `None` when it was never written. The slot holds `null` until
/// the first write of any added property, and an array of the written ones
/// after it.
fn added_entry(ptr: *mut ObjHeader, index: i64, slot: usize) -> Option<Value> {
    #[expect(
        unsafe_code,
        reason = "the caller owns a reference to the object, and the handle is \
                  never dropped"
    )]
    let object = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(ptr) });
    let held = object.field(slot);
    let array = held.array_ptr()?;
    #[expect(
        unsafe_code,
        reason = "the slot owns a reference to the array, and the handle is \
                  never dropped"
    )]
    let array = std::mem::ManuallyDrop::new(unsafe { crate::array::NvsArray::from_raw(array) });
    array.get_index(index)
}

crate::nvs_helper! {
    /// `nvs_ir::Helper::AddedHas`: whether the stored added property at
    /// `args[1]` was written on the object `args[0]`. The result is a `bool`.
    ///
    /// **What it spends:** one load of the slot and one indexed lookup.
    fn nvs_added_has(_ctx, args: [2]) {
        let (ptr, index, slot) = added_place("nvs_added_has", args)?;
        Ok(Value::bool(added_entry(ptr, index, slot).is_some()))
    }
}

crate::nvs_helper! {
    /// `nvs_ir::Helper::AddedGet`: the value of the stored added property at
    /// `args[1]` on the object `args[0]`, with a reference the caller owns.
    ///
    /// A property that was never written gives `null` when `args[2]` is
    /// `null`. When `args[2]` is the property's name, it is a `lateinit`
    /// property, and the read throws the `LogicError` of
    /// `rule:classes/an-unwritten-property-read-throws`.
    fn nvs_added_get(_ctx, args: [3]) {
        let (ptr, index, slot) = added_place("nvs_added_get", args)?;
        if let Some(value) = added_entry(ptr, index, slot) {
            #[expect(
                unsafe_code,
                reason = "the entry is live because the object's array holds it, \
                          and the result is a second owner of it"
            )]
            unsafe {
                value.retain();
            }
            return Ok(value);
        }
        match args.get(2).and_then(|name| name.as_text()) {
            Some(name) => {
                #[expect(unsafe_code, reason = "a live object's descriptor outlives it")]
                let class = unsafe { &*NvsObj::class_of(ptr) };
                Err(Fault::thrown_as(
                    crate::ThrownClass::Logic,
                    format!(
                        "`{}`'s property `${name}` is read before it is initialized",
                        class.name()
                    ),
                ))
            }
            None => Ok(Value::null()),
        }
    }
}

crate::nvs_helper! {
    /// `nvs_ir::Helper::AddedSet`: writes `args[2]` as the stored added
    /// property at `args[1]` on the object `args[0]`. The value stays the
    /// caller's, and the object takes a reference of its own.
    ///
    /// The first write makes the array the slot holds. An entry that was
    /// never written has no key in it, so a read finds it absent.
    ///
    /// The replaced value is freed last, once the slot has the array again. Its
    /// release may run a `finally`, which then reads every added property and
    /// may write one.
    ///
    /// **What it spends** (`rule:programs/memory-priority`): one array per
    /// object that has an added value, charged to the request and freed with
    /// the object by the sweep that frees its other slots. A write over an
    /// earlier value costs one lookup, one retain and one release more.
    fn nvs_added_set(_ctx, args: [3]) {
        let (ptr, index, slot) = added_place("nvs_added_set", args)?;
        let value = args
            .get(2)
            .copied()
            .ok_or_else(|| Fault::fatal("nvs_added_set: no value"))?;
        #[expect(
            unsafe_code,
            reason = "the caller owns a reference to the object, and the handle is \
                      never dropped"
        )]
        let object = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(ptr) });
        let held = object.take_field(slot);
        let mut array = match held.array_ptr() {
            #[expect(
                unsafe_code,
                reason = "`take_field` moved the slot's one reference to the array \
                          into this frame"
            )]
            Some(array) => unsafe { crate::array::NvsArray::from_raw(array) },
            None => crate::array::NvsArray::new(),
        };
        #[expect(
            unsafe_code,
            reason = "the value is live because the caller owns it, and the array \
                      becomes a second owner of it"
        )]
        unsafe {
            value.retain();
        }
        let replaced = array.get_index(index);
        if let Some(old) = replaced {
            #[expect(
                unsafe_code,
                reason = "the entry is live because `array` holds it, and the release \
                          below pairs with this retain"
            )]
            unsafe {
                old.retain();
            }
        }
        array.set_index(index, value);
        object.set_field(slot, Value::array(array));
        if let Some(old) = replaced {
            #[expect(
                unsafe_code,
                reason = "this frame retained the old value above, and nothing reads it \
                          after this"
            )]
            unsafe {
                old.release();
            }
        }
        Ok(Value::null())
    }
}

/// Adds a reference — `nvs_ir::InstKind::Retain` for a `Ty::Object` operand.
///
/// Compiled code does not call this: `nvs-codegen`'s `emit_refcount` repeats
/// its work inline on the count word at [`OBJ_REFCOUNT_OFFSET`], and skips the store at [`crate::IMMORTAL_REFCOUNT`]. A change to
/// what a retain does here changes that function and its `const` block with it.
///
/// # Safety
///
/// `ptr` must refer to a live Novis object allocation.
#[expect(
    unsafe_code,
    reason = "compiled code passes a raw object pointer whose liveness the \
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
pub unsafe extern "C" fn nvs_object_retain(ptr: *mut ObjHeader) {
    crate::budget::count_refcount_call(true);
    if ptr.is_null() {
        return;
    }
    bump(ptr);
}

/// Drops a reference, freeing the object and everything it solely owns if it
/// was the last — `nvs_ir::InstKind::Release` for a `Ty::Object` operand.
///
/// Compiled code calls this for every release of this kind. `nvs-codegen`'s
/// `emit_refcount` emits the matching retain inline, so the count word's
/// layout at [`OBJ_REFCOUNT_OFFSET`] is shared with it.
///
/// # Safety
///
/// `ptr` must refer to a live Novis object allocation whose reference this
/// caller owns, and must not be released twice.
#[expect(
    unsafe_code,
    reason = "compiled code passes a raw object pointer whose ownership the \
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
pub unsafe extern "C" fn nvs_object_release(ptr: *mut ObjHeader) {
    crate::budget::count_refcount_call(false);
    #[expect(unsafe_code, reason = "the caller guarantees it owns the reference")]
    unsafe {
        release_graph(ptr);
    }
}

/// `$obj is Class`, and the type test a typed `catch` clause performs.
///
/// A null `ptr` answers `false`, the same "a null payload *is* `null`"
/// treatment every retain/release primitive here already gives one — and the
/// reason a `catch` dispatch stays safe when `nvs_take_thrown` hands back
/// nothing (see `crate::throwable`).
///
/// # Safety
///
/// `ptr` must be null or refer to a live Novis object allocation, and `class`
/// to a live descriptor.
#[expect(
    unsafe_code,
    reason = "compiled code passes an object pointer and a descriptor pointer \
              whose liveness the signature cannot express"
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
pub unsafe extern "C" fn nvs_object_is_class(
    ptr: *const ObjHeader,
    class: *const ClassDesc,
) -> bool {
    if ptr.is_null() {
        return false;
    }
    #[expect(unsafe_code, reason = "the caller guarantees both pointees are live")]
    unsafe {
        (*NvsObj::class_of(ptr)).conforms_to(class)
    }
}

/// [`nvs_object_is_class`] over a subject whose tag nothing proved — a
/// `mixed`, or a `?Box` no test narrowed, which is the shape `$x is Box`
/// exists to interrogate.
///
/// The subject arrives as a whole [`Value`] by address, the same shape
/// [`nvs_object_slot_get`]'s receiver takes and for the same reason: an
/// unchecked untag in compiled code would dereference an `int` payload. Unlike
/// that fetch there is nothing to throw about — a tag that is not an object
/// simply answers `false`, and a subject whose *declared* type can hold no
/// object was folded to a constant at check time.
///
/// # Safety
///
/// `subject` must point at one initialized [`Value`] its caller still owns,
/// and `class` to a live descriptor.
#[expect(
    unsafe_code,
    reason = "compiled code passes a value by address and a descriptor pointer, \
              neither of whose liveness the signature can express"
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
pub unsafe extern "C" fn nvs_value_is_class(
    subject: *const Value,
    class: *const ClassDesc,
) -> bool {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees this points at one initialized value"
    )]
    let subject = unsafe { *subject };
    let Some(ptr) = subject.obj_ptr() else {
        return false;
    };
    #[expect(unsafe_code, reason = "the caller guarantees both pointees are live")]
    unsafe {
        nvs_object_is_class(ptr, class)
    }
}

/// The code address `class` answers the method `name` with, or `fallback` if
/// it answers none — the whole of `static::method(...)`'s dispatch, and of
/// `new static(...)`'s constructor lookup.
///
/// `name` is a UTF-8 byte range in the compiled unit's own data section, so it
/// is neither owned nor freed here. A null `class` answers `fallback`, the
/// same "a null payload *is* `null`" treatment every primitive in this module
/// gives one.
///
/// `fallback` is what the compiler statically resolved for the same call site.
/// A subclass can override a method but never remove one, so the fallback is
/// unreachable for any class the unit compiled a table for — it is what keeps
/// a descriptor the unit never filled in (an interface, a class from another
/// unit) a correct call rather than a jump through null.
///
/// # Safety
///
/// `class` must be null or refer to a live descriptor, and `name`/`len` must
/// describe a live, initialized byte range.
#[must_use]
#[expect(
    unsafe_code,
    reason = "compiled code passes a descriptor pointer and a data-section \
              byte range whose liveness the signature cannot express"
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
pub unsafe extern "C" fn nvs_class_method(
    class: *const ClassDesc,
    name: *const u8,
    len: usize,
    fallback: *const u8,
) -> *const u8 {
    if class.is_null() {
        return fallback;
    }
    #[expect(unsafe_code, reason = "the caller guarantees both pointees are live")]
    let (desc, bytes) = unsafe { (&*class, std::slice::from_raw_parts(name, len)) };
    let Ok(name) = std::str::from_utf8(bytes) else {
        return fallback;
    };
    desc.method(name).unwrap_or(fallback)
}

/// The one method [`construct`] runs — `rule:classes/no-leading-underscore-identifiers` fixes the spelling.
pub const CONSTRUCTOR: &str = "constructor";

/// `rule:classes/comparable`'s one member, which a class opts into by
/// implementing the interface.
///
/// The spelling's one home: `nvs_types::iter_lib` seeds the declaration,
/// [`ClassDesc::comparer`] carries a `Core` class's native address under it,
/// and `nvs_stdlib::registry::implements_comparable` reads a member roster for
/// it. A second copy is how the three come to disagree about one string.
pub const COMPARE_TO: &str = "compareTo";

/// `Parses`'s instance member, which writes the text `parse` reads back.
///
/// [`ClassDesc::formatter`] carries a `Core` class's native address under it,
/// and [`bodiless_floor`] names the floor a call of it reaches.
pub const FORMAT: &str = "format";

/// The interface [`ClassDesc::comparer`] makes a `Core` class: the name
/// `nvs_hir::interfaces::COMPARABLE` gives it, which this crate cannot import.
const NATIVE_COMPARABLE: &str = "Comparable";

/// The interface [`ClassDesc::formatter`] makes a `Core` class: the name
/// `nvs_hir::interfaces::PARSES` gives it, which this crate cannot import.
const NATIVE_PARSES: &str = "Parses";

/// Builds an instance of `class` by running its own `constructor` — what a
/// native member does where compiled code would emit
/// `nvs_ir::ir::InstKind::New`.
///
/// **Every argument's reference is transferred**, exactly as an ordinary Novis
/// call's is: the callee releases each of its parameters at scope exit, so the
/// caller hands over values it owns and never releases them again. That holds
/// on the error paths too — an argument is consumed whether or not the
/// constructor ran. The returned value is one fresh reference the caller owns.
///
/// This is the second half of the mismatch [`crate::callable::call_callable`]
/// exists for, in the other direction: a helper *borrows* its own arguments
/// and a compiled method *owns* its parameters, so the reconciliation lives
/// here once rather than in each `Core` member that builds an object.
///
/// # Errors
///
/// [`Fault::Pending`] carrying the callee's status when the constructor
/// throws, so the exception it recorded in `ctx` reaches the request
/// unchanged. [`Fault::Fatal`] when `class` declares no [`CONSTRUCTOR`], or
/// when the argument count is not its declared arity — both engine faults:
/// `rule:classes/definite-property-initialization`
/// gives every class exactly one nameable constructor, and the caller reads
/// its arity off the same descriptor.
///
/// # Safety
///
/// `class` must refer to a live descriptor whose method table `nvs-codegen`
/// has already filled, and `args` must have at least one value per parameter
/// its constructor declares. Each value must own the reference it transfers
/// and fit its parameter's declared type, because the constructor reads the
/// payload by that type and checks no tag.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
pub unsafe fn construct(
    ctx: &mut Ctx,
    class: *const ClassDesc,
    args: &[Value],
) -> Result<Value, Fault> {
    #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
    let constructor = match unsafe { constructor_of(class) } {
        Ok(constructor) => constructor,
        Err(fault) => {
            release_all(args);
            return Err(fault);
        }
    };
    let mut slots = Vec::with_capacity(args.len() + 1);
    slots.push(Value::null());
    slots.extend_from_slice(args);
    #[expect(
        unsafe_code,
        reason = "the caller's live descriptor, and the constructor found on it"
    )]
    unsafe {
        construct_found(ctx, class, constructor, &mut slots)
    }
}

/// A class's [`CONSTRUCTOR`], found once by [`constructor_of`] and handed to
/// [`construct_found`] for every instance a caller builds of that class.
#[derive(Clone, Copy, Debug)]
pub struct Constructor(crate::abi::NvsFn);

/// The [`CONSTRUCTOR`] of `class`, looked up by name once.
///
/// # Errors
///
/// [`Fault::Fatal`] when `class` declares none, which is an engine fault, as
/// [`construct`] says.
///
/// # Safety
///
/// As [`construct`]'s.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
pub unsafe fn constructor_of(class: *const ClassDesc) -> Result<Constructor, Fault> {
    #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
    let desc = unsafe { &*class };
    let Some(target) = desc.method(CONSTRUCTOR) else {
        return Err(Fault::fatal(format!(
            "internal error: `{}` was constructed from native code and declares no \
             `{CONSTRUCTOR}`",
            desc.name()
        )));
    };
    #[expect(
        unsafe_code,
        reason = "the address came out of a live descriptor's method table, which \
                  `nvs-codegen` fills only with compiled functions of exactly this \
                  signature"
    )]
    Ok(Constructor(unsafe {
        std::mem::transmute::<*const u8, crate::abi::NvsFn>(target)
    }))
}

/// [`construct`] with the constructor already found, over `slots`: the
/// receiver's place first, then one argument per parameter. The receiver's
/// place is overwritten with the new instance, so the caller builds no second
/// vector.
///
/// Every reference in `slots` after the first is transferred, as
/// [`construct`]'s arguments are, and the slice is left holding values the
/// caller must not release again.
///
/// # Errors
///
/// As [`construct`]'s, past the lookup.
///
/// # Safety
///
/// As [`construct`]'s, and `constructor` must be [`constructor_of`]'s answer
/// for `class`. `slots` must be the receiver's place and at least one value
/// per parameter the constructor declares, since the constructor reads that
/// many slots. The receiver's place owns nothing, because it is overwritten
/// and not released.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
pub unsafe fn construct_found(
    ctx: &mut Ctx,
    class: *const ClassDesc,
    constructor: Constructor,
    slots: &mut [Value],
) -> Result<Value, Fault> {
    #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
    let object = unsafe { NvsObj::new(class) };
    let value = Value::object(object);
    #[expect(
        unsafe_code,
        reason = "the allocation is one line old and this frame holds its only \
                  reference; the second is the one the callee will release"
    )]
    unsafe {
        value.retain();
    }
    let Some(receiver) = slots.first_mut() else {
        // Unreachable: every caller gives the receiver's place.
        #[expect(unsafe_code, reason = "both references are this frame's own")]
        unsafe {
            value.release();
            value.release();
        }
        return Err(Fault::fatal(
            "internal error: a constructor was called with no receiver's place".to_owned(),
        ));
    };
    *receiver = value;
    #[expect(
        unsafe_code,
        reason = "the caller's contract covers every slot the constructor reads"
    )]
    // SAFETY: this function's caller passes the receiver's place and one value
    // per parameter the constructor declares.
    let result = unsafe { crate::abi::call_unchecked(constructor.0, ctx, slots) };
    match result {
        Ok(_) => Ok(value),
        Err(status) => {
            #[expect(
                unsafe_code,
                reason = "the callee released the reference it was given; this is the \
                          other one, which nothing will ever read now"
            )]
            unsafe {
                value.release();
            }
            Err(Fault::Pending(status))
        }
    }
}

/// Releases every reference in `values` — [`construct`]'s "an argument is
/// consumed whether or not the constructor ran".
fn release_all(values: &[Value]) {
    for value in values {
        #[expect(
            unsafe_code,
            reason = "each value's reference was transferred to this frame by the \
                      caller, so this frame owes exactly one release for it"
        )]
        unsafe {
            value.release();
        }
    }
}

crate::nvs_helper! {
    /// The floor under [`nvs_class_method`]: what a call to a method with no
    /// body reaches when the receiver's own class declares no override either.
    ///
    /// An `abstract` method and a bodiless interface method name no compiled
    /// function, so a call resolving to one has no static target to fall back
    /// to — `nvs_ir::ir::InstKind::CallVirtual` passes this instead of a null
    /// pointer, which would turn a compiler bug into a jump to address zero.
    /// Reaching it is an engine fault, never user error: the checker refuses a
    /// concrete class that leaves an interface method unimplemented.
    ///
    /// Takes no arguments *by declaration* — it is called with whatever the
    /// original call site passed, and reads none of them.
    fn nvs_abstract_method(_ctx, _args: [0]) {
        Err(abstract_method_fault())
    }
}

/// The `FATAL` a call of a method with no body reports when nothing in the
/// receiver's chain answers it — [`nvs_abstract_method`]'s, and the
/// interface floors' in [`crate::dispatch`] when the receiver carries no
/// native member either.
pub(crate) fn abstract_method_fault() -> Fault {
    Fault::fatal(
        "internal error: a method with no body was called, and no class in the \
         receiver's chain declared one"
            .to_owned(),
    )
}

/// The floor `nvs-codegen` passes to [`nvs_class_method`] for a call of the
/// bodiless method `method`: the symbol a call reaches when the receiver's
/// method table has no row for it.
///
/// A `Core` class satisfies `Comparable` and `Parses` with a native member,
/// and a native member is never a method row, because it borrows its
/// arguments where a row transfers them ([`ClassDesc::comparer`] says why).
/// So a call through either interface on a `Core` receiver finds no row, and
/// its floor is the one that calls the native member and releases what the
/// call transferred: `nvs_core_compare_to` for [`COMPARE_TO`] and
/// `nvs_core_format` for [`FORMAT`]. Every other bodiless method floors at
/// [`nvs_abstract_method()`].
///
/// **Cost:** nothing on any call that finds a row. The floor is a constant
/// address chosen while compiling, and the lookup is the one every late-bound
/// call already makes.
#[must_use]
pub fn bodiless_floor(method: &str) -> &'static str {
    match method {
        COMPARE_TO => "nvs_core_compare_to",
        FORMAT => "nvs_core_format",
        _ => "nvs_abstract_method",
    }
}

/// The class name of the object at `ptr`, as a fresh Novis string —
/// `Core\Reflect`'s eventual `nameOf`, and what a diagnostic renders.
///
/// # Safety
///
/// `ptr` must refer to a live Novis object allocation.
#[expect(
    unsafe_code,
    reason = "compiled code passes a raw object pointer whose liveness the \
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
pub unsafe extern "C" fn nvs_object_class_name(
    ptr: *const ObjHeader,
) -> *mut crate::string::StrHeader {
    #[expect(unsafe_code, reason = "the caller guarantees the allocation is live")]
    let name = unsafe { (*NvsObj::class_of(ptr)).name() };
    crate::string::NvsStr::new(name.as_bytes()).into_raw()
}

/// Reads field slot `index` off the object at `ptr`, **without** retaining
/// what it holds — `nvs_ir::InstKind::FieldGet`'s out-of-line form.
///
/// Compiled code loads the slot inline using [`field_offset`] once
/// `nvs-codegen` emits the arithmetic; this exists so the layout is exercised
/// from Rust and so a `mixed`-typed read has a single entry point.
///
/// # Safety
///
/// `ptr` must refer to a live Novis object allocation whose class has more than
/// `index` field slots.
#[expect(
    unsafe_code,
    reason = "compiled code passes a raw object pointer and a slot index that \
              the signature cannot bound"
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
pub unsafe extern "C" fn nvs_object_field_get(ptr: *mut ObjHeader, index: usize) -> Value {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the allocation is live and the slot is \
                  in range; `NvsObj::new` initialized every slot"
    )]
    unsafe {
        *field_ptr(ptr, index)
    }
}

/// Reads the field *named* `name` off the object at `ptr`, writing what the
/// slot holds to `out` — `rule:types/erased-member-access`'s name-keyed fetch, and `nvs_ir::InstKind::SlotGet`'s whole emission.
///
/// The name arrives as static bytes `nvs-codegen` put in the unit's data
/// section rather than as an [`crate::NvsStr`]: a read through a shape must not
/// cost an allocation, and the name is a compile-time constant on every path
/// that reaches here.
///
/// **Owned.** `out` receives a reference the caller owns, whether the slot or
/// a `get` hook gave the value. The slot's value is retained, and a hook's
/// return is already a fresh reference. See `nvs_ir::InstKind::SlotGet`.
///
/// `hint` is the slot the static type said the field was at; see
/// [`ClassDesc::field_slot`] for what it buys and when it is wrong.
///
/// The receiver arrives as a whole [`Value`] by address rather than as a bare
/// pointer, because `rule:types/erased-member-access`'s erased half includes a `mixed` — `rule:types/conversion`'s
/// one unchecked position, whose tag nothing before this proved. The tag is
/// therefore checked here, where the *name* is already checked, and an
/// unchecked untag in compiled code (which would dereference an `int` payload)
/// is what that buys.
///
/// # Errors
///
/// A [`Fault::Thrown`] naming the field and the concrete class when that class
/// has no such field — `rule:types/erased-member-access`'s "checked, catchable throw; never a
/// silent value, never PHP's warning-plus-`null`". Reached only through a
/// widened or erased view, since a field the receiver's own shape lists is
/// proven present.
///
/// A second [`Fault::Thrown`] when the receiver is not an object at all, in
/// PHP's own wording — a `mixed` is the only receiver that reaches it, every
/// other non-object being `E0495` at check time (`rule:types/a-declared-type-answers-before-the-program-runs`).
///
/// A third when the slot was never written — `rule:classes/an-unwritten-property-read-throws`, whose storage
/// state is [`Tag::Unset`] and whose only reachable declaration is a
/// `lateinit` property (`rule:classes/lateinit`).
///
/// # Safety
///
/// `ctx` and `out` must satisfy [`crate::run_helper`]'s contract, `receiver`
/// must point at one initialized [`Value`] its caller still owns, and
/// `name`/`len` must describe initialized bytes that live for the call.
#[expect(
    unsafe_code,
    reason = "compiled code passes a value by address and a static byte \
              range, neither of which the signature can bound"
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
pub unsafe extern "C" fn nvs_object_slot_get(
    ctx: *mut Ctx,
    receiver: *const Value,
    name: *const u8,
    len: usize,
    hint: usize,
    out: *mut Value,
) -> i32 {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the byte range is initialized and outlives \
                  this call"
    )]
    let name = unsafe { std::slice::from_raw_parts(name, len) };
    let body = move |ctx: &mut Ctx, _args: &[Value]| -> crate::HelperResult {
        let name = std::str::from_utf8(name)
            .map_err(|_| Fault::fatal("internal error: a field name that is not UTF-8"))?;
        #[expect(
            unsafe_code,
            reason = "the caller guarantees this points at one initialized value"
        )]
        let receiver = unsafe { *receiver };
        read_erased_property_hinted(
            ctx,
            receiver,
            name,
            hint,
            AbsentField::Throws,
            Reach::Public,
        )
    };
    #[expect(
        unsafe_code,
        reason = "the caller's contract is exactly `run_helper`'s"
    )]
    unsafe {
        crate::run_helper(ctx, std::ptr::null(), 0, out, body)
    }
}

/// [`nvs_object_slot_get`] with exactly one of its refusals replaced: a name
/// the receiver's concrete class does not carry answers `null` instead of
/// throwing. That is the read `rule:types/shape-type`'s optional field needs
/// when it is reached under a guard — `??`, `isset` or `empty`, the spellings
/// that ask whether a key is there without wanting the throw absence
/// otherwise raises. Which of the two a site wants is
/// `nvs_ir::InstKind::SlotGet`'s to carry; nothing decides it here.
///
/// **Only that one refusal moves.** A receiver that is not an object, and a
/// slot that was never written (`rule:classes/an-unwritten-property-read-throws`), throw exactly as they do
/// on the throwing path: neither is a question about whether the key is
/// present, so answering `null` for either would swallow a fault the guard
/// never asked about.
///
/// **Borrows**, the `hint`, and the receiver arriving as a whole [`Value`] by
/// address are all [`nvs_object_slot_get`]'s, for its reasons.
///
/// # Errors
///
/// [`nvs_object_slot_get`]'s non-object-receiver and [`Tag::Unset`] throws.
/// Its missing-field throw is this function's `null`.
///
/// # Safety
///
/// [`nvs_object_slot_get`]'s contract, unchanged.
#[expect(
    unsafe_code,
    reason = "compiled code passes a value by address and a static byte \
              range, neither of which the signature can bound"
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
pub unsafe extern "C" fn nvs_object_slot_optional_get(
    ctx: *mut Ctx,
    receiver: *const Value,
    name: *const u8,
    len: usize,
    hint: usize,
    out: *mut Value,
) -> i32 {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the byte range is initialized and outlives \
                  this call"
    )]
    let name = unsafe { std::slice::from_raw_parts(name, len) };
    let body = move |ctx: &mut Ctx, _args: &[Value]| -> crate::HelperResult {
        let name = std::str::from_utf8(name)
            .map_err(|_| Fault::fatal("internal error: a field name that is not UTF-8"))?;
        #[expect(
            unsafe_code,
            reason = "the caller guarantees this points at one initialized value"
        )]
        let receiver = unsafe { *receiver };
        read_erased_property_hinted(ctx, receiver, name, hint, AbsentField::Null, Reach::Public)
    };
    #[expect(
        unsafe_code,
        reason = "the caller's contract is exactly `run_helper`'s"
    )]
    unsafe {
        crate::run_helper(ctx, std::ptr::null(), 0, out, body)
    }
}

/// `$x is { path: string }`'s presence question: **is `name` readable off this
/// receiver right now**, answered as a `bool` and never as a throw.
///
/// True exactly when [`nvs_object_slot_get`] over the same receiver and the
/// same name would answer a value. The four states that make it false are the
/// four that function throws on — a receiver holding no object, a concrete
/// class carrying no field of that name, a field that is not `public`, and a
/// slot that was never written ([`Tag::Unset`]) — and they collapse into one answer because the caller is
/// `rule:types/type-test`'s shape walk, which declines on all three alike. Both
/// read their answer off [`slot_state`], so the read and the presence question
/// cannot disagree about where a field is. An object tag over a null pointer
/// answers `false` as well, where the read raises the engine's own fatal: a
/// total operator has nowhere to report one, and any read of that receiver
/// still does.
///
/// **No `ctx`, no `out` and no status.** `is` is total, so this raises nothing,
/// allocates nothing, reaches no safepoint and borrows its receiver — the shape
/// walk pays one call and, on the common case, one name comparison per field,
/// which is `rule:types/type-test`'s stated O(n).
///
/// `hint` is [`nvs_object_slot_get`]'s slot hint, for its reason.
///
/// # Safety
///
/// `receiver` must point at one initialized [`Value`] its caller still owns,
/// and `name`/`len` must describe initialized bytes that live for the call.
#[expect(
    unsafe_code,
    reason = "compiled code passes a value by address and a static byte \
              range, neither of which the signature can bound"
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
pub unsafe extern "C" fn nvs_object_slot_probe(
    receiver: *const Value,
    name: *const u8,
    len: usize,
    hint: usize,
) -> bool {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the byte range is initialized and outlives \
                  this call"
    )]
    let name = unsafe { std::slice::from_raw_parts(name, len) };
    let Ok(name) = std::str::from_utf8(name) else {
        return false;
    };
    #[expect(
        unsafe_code,
        reason = "the caller guarantees this points at one initialized value"
    )]
    let receiver = unsafe { *receiver };
    let Some(ptr) = receiver.obj_ptr() else {
        return false;
    };
    if ptr.is_null() {
        return false;
    }
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the allocation is live, so its descriptor \
                  is too"
    )]
    let desc = unsafe { &*NvsObj::class_of(ptr) };
    let slot = desc.field_slot(name, hint);
    if hidden(desc, slot, Reach::Public) {
        return false;
    }
    #[expect(
        unsafe_code,
        reason = "the slot came out of this object's own descriptor, which is \
                  `slot_state`'s whole contract"
    )]
    let state = unsafe { slot_state(ptr, slot) };
    matches!(state, SlotState::Present(_))
}

/// `$issue->path = "x";` — [`nvs_object_slot_get`]'s write half, and
/// `rule:types/erased-member-access`'s whole
/// write rule: the slot is found by **name** on the receiver's own descriptor,
/// the incoming value is checked against what that class declares the field to
/// hold, and **no field is ever created** — a name the concrete class does not
/// carry is the same catchable throw a read raises, never a new slot.
///
/// **Borrows.** Unlike [`nvs_object_field_set`], which takes over its caller's
/// reference, this retains what it stores and leaves the caller's own alone:
/// the write can throw *after* its operands are in hand, and a transferred
/// reference on that edge has no owner left to release it. `nvs_ir::lower`
/// stages a freshly-built value as an ordinary temporary instead, which both
/// exits already sweep — see `nvs_ir::InstKind::SlotSet`.
///
/// What the slot held is released, so the caller emits no read-back-and-drop
/// pair the way an inline `FieldSet` needs one.
///
/// `hint` is the slot the static type said the field was at, exactly as in
/// [`nvs_object_slot_get`]; `out` receives a null and exists only because
/// [`crate::run_helper`] writes one.
///
/// # Errors
///
/// A [`Fault::Thrown`] when the concrete class has no such field, and a second
/// when it has one whose declared type does not admit this value's tag — the
/// case a *widened* view creates, since `rule:types/shape-type` checks a shape's field
/// types by ordinary assignability and a shape value is aliased rather than
/// copied. See [`ClassLayout::field_tags`] for the granularity of that check and
/// this module's docs for what it does not catch.
///
/// A third when the receiver is not an object at all, in PHP's own wording —
/// [`nvs_object_slot_get`]'s own third, and reachable for the same one reason.
///
/// A fourth when the field is declared `readonly`
/// ([`ClassDesc::field_is_readonly`]): a constructor writes its own slots
/// inline, so an erased write is never the one that initializes the field.
///
/// # Safety
///
/// `ctx` and `out` must satisfy [`crate::run_helper`]'s contract, `name`/`len`
/// must describe initialized bytes that live for the call, and `receiver` and
/// `value` must each point at one initialized [`Value`] its caller still owns.
#[expect(
    unsafe_code,
    reason = "compiled code passes a static byte range and two values by \
              address, neither of which the signature can bound"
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
pub unsafe extern "C" fn nvs_object_slot_set(
    ctx: *mut Ctx,
    receiver: *const Value,
    name: *const u8,
    len: usize,
    hint: usize,
    erased: bool,
    value: *const Value,
    out: *mut Value,
) -> i32 {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the byte range is initialized and outlives \
                  this call"
    )]
    let name = unsafe { std::slice::from_raw_parts(name, len) };
    let body = move |ctx: &mut Ctx, _args: &[Value]| -> crate::HelperResult {
        let name = std::str::from_utf8(name)
            .map_err(|_| Fault::fatal("internal error: a field name that is not UTF-8"))?;
        #[expect(
            unsafe_code,
            reason = "the caller guarantees each points at one initialized value"
        )]
        let (receiver, value) = unsafe { (*receiver, *value) };
        write_property(ctx, receiver, name, hint, erased, Reach::Public, value)
    };
    #[expect(
        unsafe_code,
        reason = "the caller's contract is exactly `run_helper`'s"
    )]
    unsafe {
        crate::run_helper(ctx, std::ptr::null(), 0, out, body)
    }
}

/// `$obj->$key` —
/// `rule:types/property-key-access`'s keyed read, which is [`nvs_object_slot_get`] with the field name
/// arriving as a **value** rather than as a static byte range.
///
/// `rule:types/property-key-access` makes these one lookup and not two: a key *is* a name, so
/// what the access needs is exactly the by-name search on the receiver's own
/// descriptor that `rule:types/erased-member-access` already performs, and every rule that read
/// states holds here unchanged — the same catchable throw for a name the
/// concrete class does not carry, the same `rule:classes/an-unwritten-property-read-throws` refusal for a slot
/// never written, the same borrow. There is no `hint`: the caller has no static
/// name to have taken a slot position from, which is the whole of what makes
/// this access keyed.
///
/// **A hooked property is read through its `get` hook**, as the write side
/// reaches its `set`: the accessor is found on the descriptor
/// ([`ClassDesc::hook_row`]) and run with the `Ctx` this helper is already
/// handed. It is owned by [`read_erased_property_hinted`] rather than here, so
/// every spelling of an erased read answers the hook at once — this, the
/// statically named one, and the optional form — which is the reason `rule:types/property-key-access` routes
/// a key through that path rather than answering it in a way of its own.
///
/// # Errors
///
/// [`nvs_object_slot_get`]'s, which are its own documentation's, plus a
/// [`Fault::fatal`] where the key is not a string at all — unreachable from
/// compiled code, since `property<T>` erases to `nvs_ir`'s `Ty::Str`.
///
/// # Safety
///
/// [`nvs_object_slot_get`]'s, with `key` in place of `name`/`len`: it must
/// point at one initialized [`Value`] its caller still owns.
#[expect(
    unsafe_code,
    reason = "compiled code passes three values by address, none of which the \
              signature can bound"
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
pub unsafe extern "C" fn nvs_object_key_get(
    ctx: *mut Ctx,
    receiver: *const Value,
    key: *const Value,
    out: *mut Value,
) -> i32 {
    let body = move |ctx: &mut Ctx, _args: &[Value]| -> crate::HelperResult {
        #[expect(
            unsafe_code,
            reason = "the caller guarantees each points at one initialized value"
        )]
        let (receiver, key) = unsafe { (*receiver, *key) };
        with_key_name(key, |name| {
            read_erased_property(ctx, receiver, name, Reach::Public)
        })
    };
    #[expect(
        unsafe_code,
        reason = "the caller's contract is exactly `run_helper`'s"
    )]
    unsafe {
        crate::run_helper(ctx, std::ptr::null(), 0, out, body)
    }
}

/// `$obj->$key = v;` — [`nvs_object_key_get`]'s write half, and `rule:types/property-key-access`'s
/// checked erased store: [`nvs_object_slot_set`] with the field name arriving
/// as a value, over the same [`write_erased_property`] a reflective write
/// reaches.
///
/// # Errors
///
/// [`nvs_object_slot_set`]'s, plus [`nvs_object_key_get`]'s fatal for a key
/// that is not a string.
///
/// # Safety
///
/// [`nvs_object_slot_set`]'s, with `key` in place of `name`/`len`.
#[expect(
    unsafe_code,
    reason = "compiled code passes four values by address, none of which the \
              signature can bound"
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
pub unsafe extern "C" fn nvs_object_key_set(
    ctx: *mut Ctx,
    receiver: *const Value,
    key: *const Value,
    value: *const Value,
    out: *mut Value,
) -> i32 {
    let body = move |ctx: &mut Ctx, _args: &[Value]| -> crate::HelperResult {
        #[expect(
            unsafe_code,
            reason = "the caller guarantees each points at one initialized value"
        )]
        let (receiver, key, value) = unsafe { (*receiver, *key, *value) };
        with_key_name(key, |name| {
            write_property(ctx, receiver, name, 0, true, Reach::Public, value)
        })
    };
    #[expect(
        unsafe_code,
        reason = "the caller's contract is exactly `run_helper`'s"
    )]
    unsafe {
        crate::run_helper(ctx, std::ptr::null(), 0, out, body)
    }
}

/// Runs `access` with the member name an `rule:types/property-key-access` key
/// holds, as the `&str` both halves of the access are keyed on.
///
/// The caller may borrow the key from a property, and the access can run a
/// hook, a guard, an observer or `initProperty`, which may replace that
/// property. So this holds the key until the access is over. **What it
/// spends:** one retain and one release per keyed access, and no memory.
///
/// A key erases to a `string` and nothing else can be written where one is
/// expected, so a non-string here is a miscompilation rather than a program
/// error — [`Fault::fatal`], which no `catch` sees, and not the throw a missing
/// field raises.
fn with_key_name(
    key: Value,
    access: impl FnOnce(&str) -> crate::HelperResult,
) -> crate::HelperResult {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the key is live here, and the `OwnedValue` \
                  gives this reference back once the access is over"
    )]
    let key = unsafe { crate::OwnedValue::retained(key) };
    let held = key.get();
    let name = held
        .as_text()
        .ok_or_else(|| Fault::fatal("internal error: a property key that is not a string"))?;
    access(name)
}

/// `rule:types/erased-member-access`'s erased *read*, factored out of [`nvs_object_slot_get`] so
/// that `rule:types/property-key-access`'s keyed read is the same lookup and not a second copy of
/// its rules — the shape [`write_erased_property`] already has on the write
/// side, and for its reason.
///
/// `hint` is the caller's, and a keyed access passes `0` because it has none.
///
/// # Errors
///
/// [`nvs_object_slot_get`]'s, which its own documentation owns.
fn read_erased_property(
    ctx: &mut Ctx,
    receiver: Value,
    name: &str,
    reach: Reach,
) -> crate::HelperResult {
    read_erased_property_hinted(ctx, receiver, name, 0, AbsentField::Throws, reach)
}

/// [`read_erased_property`] answering a reference the caller owns, whichever
/// route the read took — the form a native member needs to hand the value on,
/// and [`write_erased_property`]'s counterpart for `nvs_stdlib::reflect`'s
/// `Core\Reflect\ClassInfo::get`, for that function's reason: a reflective read
/// is the ordinary erased read, so a `get` hook runs and a slot never written
/// throws, rather than a second copy of those rules reading the slot itself.
///
/// Both routes give a reference the caller owns, as every erased read does
/// ([`read_erased_property_hinted`]).
///
/// **The caller has already asked visibility from its own call site**
/// ([`Ctx::field_is_visible_from`]), so this reaches a `private` or
/// `protected` slot that a read compiled through `object` or `mixed` does not.
///
/// # Errors
///
/// [`read_erased_property`]'s.
pub fn read_erased_property_owned(
    ctx: &mut Ctx,
    receiver: Value,
    name: &str,
) -> crate::HelperResult {
    read_erased_property(ctx, receiver, name, Reach::Checked)
}

/// A slot's value as a reference the caller owns: the slot keeps its own, and
/// this adds one for the reader.
fn owned_slot_value(held: Value) -> Value {
    #[expect(
        unsafe_code,
        reason = "the slot's reference belongs to the receiver, which the caller \
                  keeps live for this call, and the value is being handed on, \
                  which is exactly `Value::retain`'s obligation"
    )]
    unsafe {
        held.retain();
    }
    held
}

/// What a read answers for a name the receiver's concrete class does not
/// carry, which is the one thing [`nvs_object_slot_get`] and
/// [`nvs_object_slot_optional_get`] disagree about.
///
/// It is a presence question and nothing else: every other way a read can
/// fail throws under both, so this decides one `else` arm rather than a mode
/// the whole lookup runs in.
#[derive(Clone, Copy)]
enum AbsentField {
    /// `rule:types/erased-member-access`'s throw naming the field and the concrete class.
    Throws,
    /// `null`, for a read a `??`, `isset` or `empty` guard already covers.
    Null,
}

/// Which properties an erased access may reach.
///
/// `rule:types/erased-member-access`: an access through `object`, `mixed` or
/// a shape is outside every class, as a call through `mixed` is, so it reaches
/// a `public` property and nothing else. That holds even where the access is
/// written inside the property's own class: the checker knows nothing about
/// the receiver there, and the class's own code reaches the property through
/// a variable of its type.
#[derive(Clone, Copy)]
enum Reach {
    /// Compiled code's erased access: only a `public` property.
    Public,
    /// `Core\Reflect\ClassInfo`'s, whose caller asked
    /// [`Ctx::field_is_visible_from`] from its own call site first.
    Checked,
}

/// Whether `slot` of `desc` is a property `reach` does not reach. A name the
/// class does not carry is not hidden: the caller's missing-field answer is
/// the one it owes.
///
/// A shape's fields are never hidden. A shape has no visibility keyword to
/// write, and a shape class a `Core` member mints natively is never told its
/// public bits, so [`ClassDesc::field_is_public`]'s safe `false` is the wrong
/// answer for it.
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
fn hidden(desc: &ClassDesc, slot: Option<usize>, reach: Reach) -> bool {
    matches!(reach, Reach::Public)
        && !desc.is_shape()
        && slot.is_some_and(|slot| !desc.field_is_public(slot))
}

/// The throw for a property [`hidden`] refused, where `verb` is `"read"` or
/// `"written"`.
fn hidden_property(desc: &ClassDesc, slot: Option<usize>, name: &str, verb: &str) -> Fault {
    let level = if slot.is_some_and(|slot| desc.field_is_protected(slot)) {
        "protected"
    } else {
        "private"
    };
    Fault::thrown(format!(
        "`{}::${name}` is {level}. Only a public property can be {verb} through `object`, \
         `mixed` or a shape type.",
        desc.name()
    ))
}

/// [`read_erased_property`] with the caller's slot hint — see
/// [`ClassDesc::field_slot`] for what one buys — and its answer for a name
/// the class does not carry.
///
/// **The result is a reference the caller owns** on both routes. A slot's
/// value is retained, and a `get` hook's return is already fresh, so the
/// compiled consumer is the same whichever route gave the value.
///
/// **A hooked property is read through its `get` hook**, found on the
/// descriptor exactly as [`write_erased_property`] finds the `set` one and
/// called with the same receiver-in-slot-0 convention a compiled site uses.
/// That is what makes `rule:types/erased-member-access`'s "hooks behave here
/// exactly as they do anywhere" true of the read as well: an access spelling
/// that reached storage past a `get` would let anything holding a `mixed` see
/// a backing slot the class publishes nothing about.
///
/// # Errors
///
/// [`read_erased_property`]'s, less the missing-field throw under
/// [`AbsentField::Null`], plus [`Fault::Pending`] where a `get` hook throws.
fn read_erased_property_hinted(
    ctx: &mut Ctx,
    receiver: Value,
    name: &str,
    hint: usize,
    absent: AbsentField,
    reach: Reach,
) -> crate::HelperResult {
    let Some(ptr) = receiver.obj_ptr() else {
        return Err(Fault::thrown(format!(
            "attempt to read property `{}` on {}",
            crate::quoted(name),
            receiver.tag().map_or("a malformed value", Tag::describe)
        )));
    };
    if ptr.is_null() {
        return Err(Fault::fatal(format!(
            "internal error: `->{name}` reached a null receiver"
        )));
    }
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the allocation is live, so its descriptor \
                  is too"
    )]
    let desc = unsafe { &*NvsObj::class_of(ptr) };
    // `rule:classes/revocable-objects`: a read of a revoked object throws,
    // before any other question about the name.
    if desc.is_revocable() {
        crate::revoke::revoked_use(&receiver)?;
    }
    let slot = desc.field_slot(name, hint);
    // Before the hook, since a hooked property has a visibility of its own.
    if hidden(desc, slot, reach) {
        return Err(hidden_property(desc, slot, name, "read"));
    }
    // `rule:security/secret-sinks-refuse`'s erased read: the read answers
    // `mixed`, which carries no `secret`, so a `secret` slot throws here, the
    // hook included. The message names the property and never its value.
    if slot.is_some_and(|slot| desc.field_is_secret(slot)) {
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!(
                "`{}::${name}` is secret. A secret property cannot be read through `mixed`, \
                 `object`, a shape type or `Core\\Reflect`. Read it through a variable of its \
                 class.",
                desc.name()
            ),
        ));
    }
    // Before the slot, and for [`write_erased_property`]'s reason in the other
    // direction: where a property declares a `get`, the slot is that hook's to
    // read and the value it answers is the property's.
    if let Some(row) = desc.hook_row(name, false) {
        #[expect(
            unsafe_code,
            reason = "the row is a `get` hook of the receiver's own class, which reads \
                      the receiver's slot alone, and the caller keeps the receiver live"
        )]
        return unsafe { crate::dispatch::call_at(ctx, receiver, row.code, &[]) };
    }
    #[expect(
        unsafe_code,
        reason = "the slot came out of this object's own descriptor, which is \
                  `slot_state`'s whole contract"
    )]
    match unsafe { slot_state(ptr, slot) } {
        SlotState::Present(held) => Ok(owned_slot_value(held)),
        SlotState::Absent => match absent {
            AbsentField::Null => Ok(Value::null()),
            AbsentField::Throws => Err(Fault::thrown(format!(
                "`{}` has no field `{}`",
                desc.name(),
                crate::quoted(name)
            ))),
        },
        // `rule:classes/an-unwritten-property-read-throws`: a slot that was
        // never written reads as a throw, never as a value standing in for one,
        // unless its class implements `LateInit`, and then [`initialize_late`]
        // runs `initProperty` and the slot is read again. A `lateinit` property
        // (`rule:classes/lateinit`) and an absent optional field of a shape are
        // the two declarations that reach the state. The compiled read tests
        // the tag inline and comes here only when the slot is unset,
        // `nvs_ir::lower`'s `emit_never_written_guard` owning that half.
        //
        // On a shape class the state means something the `lateinit` one does
        // not: the key was absent from the subject a hydration read, which is
        // exactly the presence question `??`, `isset` and `empty` ask
        // (`rule:types/shape-type`). So a guarded read of one answers `null`
        // where the same read of a `lateinit` slot still throws — the two are
        // told apart by [`ClassDesc::is_shape`], since no `lateinit` property
        // can be declared on a class only a shape hydration mints.
        SlotState::Unwritten => {
            if matches!(absent, AbsentField::Null) && desc.is_shape() {
                return Ok(Value::null());
            }
            // `initProperty`, or another task while this read is parked, may
            // replace the property the receiver was borrowed from.
            #[expect(
                unsafe_code,
                reason = "the caller guarantees the receiver is live here, and the \
                          release below pairs with this retain"
            )]
            unsafe {
                receiver.retain();
            }
            let read = initialize_late(ctx, receiver, desc, ptr, name, hint).and_then(|()| {
                #[expect(
                    unsafe_code,
                    reason = "this frame holds a reference to the receiver, and `desc` \
                              is still its own descriptor"
                )]
                match unsafe { slot_state(ptr, slot) } {
                    SlotState::Present(held) => Ok(owned_slot_value(held)),
                    SlotState::Absent | SlotState::Unwritten => Err(Fault::thrown_as(
                        crate::ThrownClass::Logic,
                        format!("`initProperty` returned, but `${name}` is still not initialized."),
                    )),
                }
            });
            #[expect(
                unsafe_code,
                reason = "this frame retained the receiver above, and the value read \
                          has a reference of its own"
            )]
            unsafe {
                receiver.release();
            }
            read
        }
    }
}

/// `rule:classes/late-init-initializes-on-the-first-read`'s call: a read found
/// `object`'s `lateinit` property `$name` unset, so this runs `initProperty`
/// once and returns. The caller reads the slot again.
///
/// **The in-flight tables are [`Ctx::begin_late_init`]'s**, keyed by the
/// object's address and the slot; `crate::ctx::late_init` owns them. A call
/// already running in this task means the read is inside its own
/// `initProperty`. A call running in another task of the request makes this
/// read park until it ends: after a return the caller reads again, and after a
/// throw or a cancellation this read looks again and may call `initProperty`
/// itself.
///
/// # Errors
///
/// A `LogicError` when the class does not implement `LateInit`, or when the
/// read is inside the same property's `initProperty`. [`Fault::Pending`] when
/// `initProperty` throws, which leaves the property unset for the next read.
/// [`Ctx::cancel`]'s fault when the task is cancelled while it is parked.
fn initialize_late(
    ctx: &mut Ctx,
    receiver: Value,
    desc: &ClassDesc,
    object: *mut ObjHeader,
    name: &str,
    hint: usize,
) -> Result<(), Fault> {
    // `LateInit` is spelled as a literal because its one home,
    // `nvs_hir::interfaces::LATE_INIT`, is above this crate.
    if !desc.conforms_to_name("LateInit") {
        return Err(Fault::thrown_as(
            crate::ThrownClass::Logic,
            format!(
                "`{}`'s property `${name}` is read before it is initialized",
                desc.name()
            ),
        ));
    }
    let key = (
        object as usize,
        desc.field_slot(name, hint).unwrap_or(usize::MAX),
    );
    let call = loop {
        match ctx.begin_late_init(key) {
            crate::LateInit::Started(call) => break call,
            crate::LateInit::Recursive => {
                return Err(Fault::thrown_as(
                    crate::ThrownClass::Logic,
                    format!("`${name}` is read while `initProperty` initializes it."),
                ));
            }
            crate::LateInit::Running => {
                if ctx.wait_late_init(key)? == Some(crate::Settled::Returned) {
                    return Ok(());
                }
            }
        }
    };
    let told = Value::text(name);
    let answered = crate::dispatch::call_erased_method(ctx, receiver, "initProperty", &[told]);
    let settled = if answered.is_ok() {
        crate::Settled::Returned
    } else {
        crate::Settled::Failed
    };
    ctx.end_late_init(call, settled);
    #[expect(
        unsafe_code,
        reason = "this frame made that string and still owns it, as \
                  `write_erased_property`'s observer call does"
    )]
    unsafe {
        told.release();
    }
    #[expect(
        unsafe_code,
        reason = "`initProperty`'s return is a fresh reference this frame owns, \
                  and it returns `void`"
    )]
    unsafe {
        answered?.release();
    }
    Ok(())
}

/// What the name a reader is keyed on currently is on the receiver's
/// *concrete* class — [`nvs_object_slot_get`], its guarded twin and
/// [`nvs_object_slot_probe`] all read their answers off this one lookup, so a
/// read and the presence question that guards it cannot disagree about where a
/// field is or whether it holds anything.
#[derive(Clone, Copy)]
enum SlotState {
    /// The class carries no field of that name. `rule:types/shape-type`'s width
    /// subtyping is why a static shape does not settle this: the value's own
    /// class need not be the one the receiver was typed as.
    Absent,
    /// It carries one, and the slot was never written — [`Tag::Unset`], the
    /// storage state [`Tag`]'s own docs keep off the roster of values.
    Unwritten,
    /// What the slot holds, borrowed exactly as the slot holds it: no retain,
    /// so a consumer outliving the receiver owes it one.
    Present(Value),
}

/// [`SlotState`] of `slot` on the object at `ptr`, where `slot` is what
/// [`ClassDesc::field_slot`] found for the name, and `None` is a name the
/// class does not carry.
///
/// # Safety
///
/// `ptr` must point at one live object, and `slot` must come from that
/// object's own descriptor.
#[expect(
    unsafe_code,
    reason = "the object and its descriptor are a pairing only the caller can \
              establish"
)]
#[deny(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
unsafe fn slot_state(ptr: *mut ObjHeader, slot: Option<usize>) -> SlotState {
    let Some(slot) = slot else {
        return SlotState::Absent;
    };
    #[expect(
        unsafe_code,
        reason = "the slot came out of this object's own descriptor, so it is \
                  inside the allocation and was initialized by `new`"
    )]
    let held = unsafe { *field_ptr(ptr, slot) };
    if held.tag() == Some(Tag::Unset) {
        return SlotState::Unwritten;
    }
    SlotState::Present(held)
}

/// `rule:types/erased-member-access`'s erased write and
/// `rule:classes/property-observer-pipeline`'s observer step
/// over it — the whole of what [`nvs_object_slot_set`] does, written here so
/// that a *reflective* write reaches the same code rather than a second copy of
/// its rules. `nvs_stdlib::reflect`'s `Core\Reflect\ClassInfo::set` is the
/// other caller, and `rule:security/reflection-enforces-visibility`'s "fails the same way an ordinary write
/// would" is why it is a caller rather than a reimplementation — the same
/// reading `crate::dispatch::call_erased_method` already carries for the call
/// half.
///
/// **The observer step is here rather than at the call site**, unlike every
/// other property write in the language. `rule:classes/property-observer-costs-nothing-when-unused` answers "does this class
/// implement `PropertyObserver`" from the *declaration*, so where the
/// receiver's class is known `nvs_ir::lower` emits `onPropertySet` beside the
/// `FieldSet` itself and nothing reaches this function. An erased receiver has
/// no such answer to emit from, and `rule:classes/property-observer` says the observer sees **every** write
/// — so the question is simply asked later, of the descriptor the value
/// arrived with, once the store has committed. A class that implements nothing
/// pays one name comparison against a conformance list `new` already built.
///
/// **A hooked property is written through its `set` hook here too.** Where the
/// receiver's class is known, such a write lowers to a call to the hook and
/// never reaches a slot store at all; an erased receiver has no class to lower
/// against, so the hook is found on the descriptor instead
/// ([`ClassDesc::hook_row`]) and called with the same receiver-in-slot-0
/// convention a compiled site uses. `rule:classes/property-hooks` makes every
/// write of a hooked property a call to its `set` *at every access spelling
/// alike*, and writing past one would make a class's own invariant advisory
/// for anything holding a `mixed` — the hole this closes, and the reason the
/// value is judged against the hook's declared parameter rather than against
/// the field's declared tag.
///
/// The hook's body commits the value, and its store to the backing slot is an
/// access inside the property's own hook, which carries no observer. So once
/// the hook returns, the observer is told what the backing slot now holds, as
/// the compiled hooked write in `nvs_ir::lower::stmt` reads it back. Where no
/// hook is declared the value written is exactly the value committed, and it
/// is the one the observer is told about.
///
/// **`onPropertyChanged` runs last**, where the class implements
/// `PropertyChangeObserver` and the slot's value differs from the one before
/// the write ([`slot_changed`]). A hooked write compares what the hook stored.
///
/// **`PropertyGuard` runs first**, before the `set` hook or the store, with the
/// caller's value and `$keys` `[]`, exactly as a compiled write calls it. A
/// plain write during `initProperty` skips it, as it skips the observer.
///
/// # Errors
///
/// [`nvs_object_slot_set`]'s throws, which are its own documentation's, plus
/// [`Fault::Pending`] when the guard throws, which stops the write, or when
/// the observer throws, which fails the overall write
/// (`rule:classes/property-observer-pipeline`) even though the store has already happened.
///
/// **The caller has already asked visibility from its own call site**
/// ([`Ctx::field_is_visible_from`]), as [`read_erased_property_owned`]'s has,
/// so this reaches a `private` or `protected` slot. Compiled code's own write
/// is [`nvs_object_slot_set`], which reaches a `public` one only.
pub fn write_erased_property(
    ctx: &mut Ctx,
    receiver: Value,
    name: &str,
    hint: usize,
    erased: bool,
    value: Value,
) -> Result<Value, Fault> {
    write_property(ctx, receiver, name, hint, erased, Reach::Checked, value)
}

/// Refuses a value the slot's declared type does not admit. A `covariant`
/// property an ancestor would admit the value for gets that rule's sentence.
fn refuse_unfit(desc: &ClassDesc, slot: usize, name: &str, value: Value) -> Result<(), Fault> {
    let Err(refused) = desc.check_slot(slot, name, value) else {
        return Ok(());
    };
    if desc.ancestor_admits(slot, name, value) {
        return Err(covariant_rejected(desc, slot, name, value));
    }
    Err(Fault::thrown(refused))
}

/// [`write_erased_property`]'s body, with what the write may reach.
///
/// The caller may borrow the receiver and the value from a property. The
/// guard, the hook, the observers and the `finally` of a replaced generator
/// are program code and may replace that property, so this holds both until
/// the write is over. `name` is only borrowed: the caller keeps the string it
/// comes from until this returns, because the write reads it after the hook.
/// **What it spends:** two retains and two releases per write by name, and no
/// memory.
fn write_property(
    ctx: &mut Ctx,
    receiver: Value,
    name: &str,
    hint: usize,
    erased: bool,
    reach: Reach,
    value: Value,
) -> Result<Value, Fault> {
    if receiver.obj_ptr().is_some_and(<*mut ObjHeader>::is_null) {
        return Err(Fault::fatal(format!(
            "internal error: `->{name} =` reached a null receiver"
        )));
    }
    #[expect(
        unsafe_code,
        reason = "the caller guarantees both values are live here, and the releases \
                  below pair with these retains"
    )]
    unsafe {
        receiver.retain();
        value.retain();
    }
    let written = write_held_property(ctx, receiver, name, hint, erased, reach, value);
    #[expect(
        unsafe_code,
        reason = "this frame retained both above, and nothing reads them after this"
    )]
    unsafe {
        value.release();
        receiver.release();
    }
    written
}

/// [`write_property`] once it holds a reference to `receiver` and to `value`.
fn write_held_property(
    ctx: &mut Ctx,
    receiver: Value,
    name: &str,
    hint: usize,
    erased: bool,
    reach: Reach,
    value: Value,
) -> Result<Value, Fault> {
    let Some(ptr) = receiver.obj_ptr() else {
        return Err(Fault::thrown(format!(
            "attempt to assign property `{}` on {}",
            crate::quoted(name),
            receiver.tag().map_or("a malformed value", Tag::describe)
        )));
    };
    #[expect(
        unsafe_code,
        reason = "`write_property` holds a reference to this object, so the \
                  allocation is live and its descriptor is too"
    )]
    let desc = unsafe { &*NvsObj::class_of(ptr) };
    // `rule:classes/revocable-objects`: a write to a revoked object throws.
    if desc.is_revocable() {
        crate::revoke::revoked_use(&receiver)?;
    }
    let found = desc.field_slot(name, hint);
    if hidden(desc, found, reach) {
        return Err(hidden_property(desc, found, name, "written"));
    }
    // Before the slot, because for a hooked property the slot is the hook's
    // to write: this door is the access spelling that had no class to lower
    // against, not a second way of storing.
    if let Some(row) = desc.hook_row(name, true) {
        // Every hooked property has a slot (`rule:classes/property-hooks`).
        let Some(slot) = found else {
            return Err(Fault::fatal(format!(
                "internal error: hooked property `{}::${name}` has no slot",
                desc.name()
            )));
        };
        // The value is checked against the property's declared type before
        // the guard and the hook run, with the unhooked write's sentences.
        refuse_unfit(desc, slot, name, value)?;
        guard_erased_write(ctx, desc, receiver, name, value)?;
        let observed = desc.conforms_to_name("PropertyObserver");
        // The hook replaces this value, so this frame holds it until the
        // comparison below.
        let before = desc.conforms_to_name("PropertyChangeObserver").then(|| {
            #[expect(
                unsafe_code,
                reason = "the slot came out of this object's own descriptor, so it \
                          is inside the allocation and was initialized by `new`; \
                          the release after the hook pairs with this retain"
            )]
            unsafe {
                let before = *field_ptr(ptr, slot);
                before.retain();
                before
            }
        });
        #[expect(
            unsafe_code,
            reason = "the row is a `set` hook of the receiver's own class, which reads \
                      the receiver and one value, and `refuse_unfit` compared that \
                      value with the property's declared type"
        )]
        let answered = unsafe { crate::dispatch::call_at(ctx, receiver, row.code, &[value]) };
        #[expect(
            unsafe_code,
            reason = "the slot came out of this object's own descriptor, so it is \
                      inside the allocation and was initialized by `new`; the \
                      release after the observers pairs with this retain, because \
                      releasing the old value may run code that replaces this one"
        )]
        let committed = unsafe {
            let committed = *field_ptr(ptr, slot);
            committed.retain();
            committed
        };
        let changed = before.is_some_and(|before| {
            let changed = answered.is_ok() && slot_changed(desc, slot, before, committed);
            #[expect(
                unsafe_code,
                reason = "this frame retained the old value before the hook, and \
                          nothing reads it after the comparison"
            )]
            unsafe {
                before.release();
            }
            changed
        });
        let told = answered.and_then(|answered| {
            #[expect(
                unsafe_code,
                reason = "the hook's return is a fresh reference this frame owns, \
                          and a `set` hook returns nothing for anyone to read"
            )]
            unsafe {
                answered.release();
            }
            tell_erased_write(ctx, receiver, name, committed, observed, changed)
        });
        #[expect(
            unsafe_code,
            reason = "this frame retained the stored value after the hook, and \
                      nothing reads it after the observers"
        )]
        unsafe {
            committed.release();
        }
        return told;
    }
    let Some(slot) = found else {
        return Err(Fault::thrown(format!(
            "`{}` has no field `{}`",
            desc.name(),
            crate::quoted(name)
        )));
    };
    // `rule:classes/readonly-is-written-once`: the property is written once,
    // during construction. A constructor writes its own slots inline and the graph
    // decoder through `NvsObj::set_field`, so neither comes here, and a
    // `readonly` slot reached here is refused whoever writes it. The checker
    // refuses every such write it can see; this is the receiver it cannot.
    if desc.field_is_readonly(slot) {
        return Err(Fault::thrown(format!(
            "cannot modify `readonly` property `{}::${name}`",
            desc.name()
        )));
    }
    refuse_unfit(desc, slot, name, value)?;
    // An anonymous object's class is named for its field names alone, so no
    // declared type belongs to its slots. The value the slot has now is the one
    // thing known to fit the type every typed read of it uses, so the written
    // value must have that value's shape. A write through a shape view that
    // lists the field needs no check, because a shape's field types are
    // invariant (`rule:types/shape-type`), until a test at run time gives a
    // view that may be wider and flags the object ([`Value::widen`]).
    if (erased || receiver.is_widened()) && desc.is_shape() {
        #[expect(
            unsafe_code,
            reason = "the slot came out of this object's own descriptor, so it is \
                      inside the allocation and was initialized by `new`"
        )]
        let current = unsafe { *field_ptr(ptr, slot) };
        if let Err(written) = same_shape(ctx, current, value)? {
            let held = if current.tag() == Some(Tag::Unset) {
                "is not set".to_owned()
            } else {
                format!("is {}", describe_value(current))
            };
            return Err(Fault::thrown(format!(
                "field `{name}` of an anonymous object {held}, so {written} cannot be written to it"
            )));
        }
    }
    #[expect(
        unsafe_code,
        reason = "the slot came out of this object's own descriptor, so it is \
                  inside the allocation and was initialized by `new`"
    )]
    let unset_before = unsafe { (*field_ptr(ptr, slot)).tag() == Some(Tag::Unset) };
    if !(unset_before && ctx.late_init_running()) {
        guard_erased_write(ctx, desc, receiver, name, value)?;
    }
    // Read before the store, so nothing borrows the descriptor across the calls
    // below. Both names are spelled as literals because their one home,
    // `nvs_hir::interfaces`, is above this crate.
    let observed = desc.conforms_to_name("PropertyObserver");
    let change_observed = desc.conforms_to_name("PropertyChangeObserver");
    #[expect(
        unsafe_code,
        reason = "the slot came out of this object's own descriptor, so it is \
                  inside the allocation and was initialized by `new`; the \
                  retain pairs with the reference the slot now owns"
    )]
    let (was_unset, changed) = unsafe {
        value.retain();
        let held = field_ptr(ptr, slot);
        let was_unset = (*held).tag() == Some(Tag::Unset);
        let changed = change_observed && slot_changed(desc, slot, *held, value);
        // Store, then release, for `NvsObj::set_field`'s reason.
        held.replace(value).release();
        (was_unset, changed)
    };
    // `rule:classes/late-init-initializes-on-the-first-read`'s plain write: it
    // initializes a `lateinit` property while an `initProperty` call runs in
    // this context, so no observer is told.
    if was_unset && ctx.late_init_running() {
        return Ok(Value::null());
    }
    tell_erased_write(ctx, receiver, name, value, observed, changed)
}

/// Whether a write that replaced `before` with `after` in the slot `slot` of
/// `desc` changed it, by the language's own `==`
/// (`rule:expressions/equality-semantics`). A slot with no value after the write
/// did not change, and one with none before it did. The values of a `secret`
/// property compare in constant time, as the compiled write compares them.
fn slot_changed(desc: &ClassDesc, slot: usize, before: Value, after: Value) -> bool {
    if after.tag() == Some(Tag::Unset) {
        return false;
    }
    if before.tag() == Some(Tag::Unset) {
        return true;
    }
    if desc.field_is_secret(slot) {
        return !crate::identity::secret_identical(before, after);
    }
    !crate::identity::value_identical(before, after)
}

/// The steps after an erased write: `onPropertySet` where the class implements
/// `PropertyObserver` (`observed`), then `onPropertyChanged` where `changed`. A
/// throw from the first is returned and the second does not run.
///
/// `onPropertySet` may write the property again, which releases the slot's
/// reference, so this frame holds the value across it where both calls run.
fn tell_erased_write(
    ctx: &mut Ctx,
    receiver: Value,
    name: &str,
    value: Value,
    observed: bool,
    changed: bool,
) -> Result<Value, Fault> {
    if !(observed && changed) {
        return match (observed, changed) {
            (true, _) => call_write_step(ctx, receiver, "onPropertySet", name, value),
            (_, true) => call_write_step(ctx, receiver, "onPropertyChanged", name, value),
            _ => Ok(Value::null()),
        };
    }
    #[expect(
        unsafe_code,
        reason = "the caller of the write holds a reference to the value until the \
                  write returns, so it is live here even where the slot has another \
                  value by now. The release below pairs with this retain"
    )]
    unsafe {
        value.retain();
    }
    let told = call_write_step(ctx, receiver, "onPropertySet", name, value)
        .and_then(|_| call_write_step(ctx, receiver, "onPropertyChanged", name, value));
    #[expect(
        unsafe_code,
        reason = "this frame retained the value above, and nothing reads it after \
                  the two calls"
    )]
    unsafe {
        value.release();
    }
    told
}

/// Calls `$receiver->method($name, $value)`, one of the two calls
/// [`tell_erased_write`] makes. A throw from it is returned.
fn call_write_step(
    ctx: &mut Ctx,
    receiver: Value,
    method: &str,
    name: &str,
    value: Value,
) -> Result<Value, Fault> {
    let told = Value::text(name);
    let answered = crate::dispatch::call_erased_method(ctx, receiver, method, &[told, value]);
    #[expect(
        unsafe_code,
        reason = "this frame made that string and still owns it — the call \
                  retained what it passed on and the callee's exit sweep \
                  released that reference, not this one"
    )]
    unsafe {
        told.release();
    }
    #[expect(
        unsafe_code,
        reason = "the observer's return is a fresh reference this frame owns, \
                  and an observer returns a `void` nothing reads"
    )]
    unsafe {
        answered?.release();
    }
    Ok(Value::null())
}

/// Calls `beforePropertySet($name, $value, [])` on `receiver` when its class
/// implements `PropertyGuard`, and does nothing otherwise. A throw from the
/// guard is returned, so the caller stores nothing.
fn guard_erased_write(
    ctx: &mut Ctx,
    desc: &ClassDesc,
    receiver: Value,
    name: &str,
    value: Value,
) -> Result<(), Fault> {
    // Spelled as a literal for the reason `PropertyObserver` is below: its
    // home, `nvs_hir::interfaces::PROPERTY_GUARD`, is above this crate.
    if !desc.conforms_to_name("PropertyGuard") {
        return Ok(());
    }
    let told = Value::text(name);
    let keys = Value::array(crate::array::NvsArray::new());
    let answered = crate::dispatch::call_erased_method(
        ctx,
        receiver,
        "beforePropertySet",
        &[told, value, keys],
    );
    #[expect(
        unsafe_code,
        reason = "this frame made both values and still owns them — the call \
                  retained what it passed on — and the guard's return is a \
                  fresh `void` reference this frame owns"
    )]
    unsafe {
        told.release();
        keys.release();
        answered?.release();
    }
    Ok(())
}

/// Which step of [`check_declared`] refused a value, and what to say about it.
#[derive(Debug)]
pub(crate) enum Mismatch {
    /// The value's tag, or a byte that denotes no representation, is not the
    /// declared one.
    Tag { declared: Tag },
    /// The value is neither `null` nor an object of an admitted class. The
    /// text describes the value.
    Class(String),
    /// The rest of the type refused the value. The text describes the part of
    /// the value that does not pass.
    Rest(String),
}

/// `Ok` when `value` fits a declared type given as its one tag, the classes
/// it admits and the rest of the type: a property slot's
/// ([`ClassDesc::check_slot`]) or a parameter's ([`MethodRow::param_classes`]).
/// A `None` step checks nothing.
///
/// The steps run in that order. The class step passes `null`, because a type
/// that does not admit it has the single tag [`Tag::Object`]. Each refusal is
/// described here and worded by the caller, so a value that passes allocates
/// nothing.
///
/// # Errors
///
/// The step that refused the value, as a [`Mismatch`].
pub(crate) fn check_declared(
    tag: Option<Tag>,
    classes: Option<&[String]>,
    check: Option<&SlotCheck>,
    value: Value,
    arguments: TypeArguments,
) -> Result<(), Mismatch> {
    if let Some(declared) = tag
        && !value.fits_tag(declared)
    {
        return Err(Mismatch::Tag { declared });
    }
    // The tag cannot tell one class from another, so a type declared as
    // classes also checks the object's own class. Anything else that is not
    // `null` is refused here too: a `?Node` has no single tag to check.
    if let Some(admitted) = classes
        && value.tag() != Some(Tag::Null)
    {
        match with_class(value, |class| {
            admitted
                .iter()
                .any(|label| class.fits_label(label, arguments))
                .then_some(())
                .ok_or_else(|| describe_misfit(class, admitted))
        }) {
            Some(Ok(())) => {}
            Some(Err(written)) => return Err(Mismatch::Class(written)),
            None => return Err(Mismatch::Class(describe_value(value))),
        }
    }
    // An array's elements, a shape's fields and a union's arms are not in the
    // tag at all, and a typed read trusts every one of them.
    if let Some(check) = check {
        check.admits_at(value, arguments).map_err(Mismatch::Rest)?;
    }
    Ok(())
}

/// One slot's stated type, for [`ClassTable::set_slot_types`]: the three
/// parts [`ClassDesc::check_slot`] reads, and the type as a sentence spells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotType {
    /// The one tag a value must have, or `None` where the type has several.
    pub tag: Option<Tag>,
    /// The classes an object must conform to, where the type is only classes
    /// and `null`.
    pub classes: Option<Vec<String>>,
    /// The rest of the type, where the tag and the classes do not say it all.
    pub check: Option<SlotCheck>,
    /// The type as a refusal prints it, such as `?string`.
    pub spelled: String,
}

/// Whether the caller of a check knows the type arguments of the objects in
/// the value, such as the `int` of an `Iterator<int>`. An object carries its
/// class alone, so only the checker can know them (`rule:types/type-test`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeArguments {
    /// Nothing compared them: a write or a call by name, a decoded field, or a
    /// call through a bare `callable`. A [`SlotCheck::Generic`] admits no value.
    Unknown,
    /// The checker compared them where the callback was written, against the
    /// signature the `Core` member declares for it. A [`SlotCheck::Generic`]
    /// tests the class.
    Proven,
}

/// A field slot's declared type in run-time terms — [`ClassLayout::field_checks`].
///
/// Each arm is what a value must be to pass. The tree has the declared type's
/// depth, so a check walks the written value no deeper than the type names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotCheck {
    /// Any value: `mixed`, or a type with no run-time form to compare against.
    Any,
    /// A value with exactly this tag ([`Value::exact_tag`]).
    Tag(Tag),
    /// A value with exactly this tag whose payload is one of these, sorted
    /// and without duplicates: an enum's case values, or the one value of an
    /// enum case or a single-value type (`rule:enums/representation`). A
    /// `bool`'s payload is read as `0` or `1`.
    Values(Tag, Vec<u64>),
    /// An object whose class conforms to this label
    /// ([`ClassDesc::conforms_to_name`]).
    Class(String),
    /// A class value ([`Value::as_class_desc`]) whose class conforms to this
    /// label: a `class<T>` slot. The slot's tag admits any class value, so
    /// this is what keeps a `class<Rock>` out of a `class<Shape>` property
    /// that a later `new $cls()` reads. It does not admit `null`; a
    /// `?class<T>` adds a `null` arm. **Cost:** one walk of the descriptor's
    /// conformance list per checked write.
    ClassRef(String),
    /// A class with type arguments, such as `Iterator<int>`, or a `class<T>`
    /// of one. The inner check tests the class, and no check at run time can
    /// test the arguments. So a value passes only where the caller says that
    /// they are [`TypeArguments::Proven`].
    Generic(Box<Self>),
    /// An array whose every value passes the inner check. Keys are not checked,
    /// because every key is an `int` or a `string` already.
    Array(Box<Self>),
    /// An object that has each named field, whose value passes that field's
    /// check. A field that is not required may also be missing or unset.
    Shape(Vec<ShapeCheck>),
    /// A value that passes at least one of the checks: a union, or a `?T`.
    AnyOf(Vec<Self>),
}

/// One field of a [`SlotCheck::Shape`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeCheck {
    /// The field's name.
    pub name: String,
    /// Whether the value must have the field. A written `?` clears it.
    pub required: bool,
    /// What the field's value must be.
    pub check: SlotCheck,
}

impl SlotCheck {
    /// Whether a value that passes proves the type of the slot it is in, so
    /// that every other value this check admits fits the slot too. A scalar
    /// and an enum do. A union, a class and an array do not, as
    /// `nvs_ir::lower`'s `TestShape::proves_the_type` says of a written test.
    const fn proves_the_type(&self) -> bool {
        match self {
            Self::Tag(tag) => !matches!(tag, Tag::Object | Tag::Array | Tag::Class),
            Self::Values(..) => true,
            _ => false,
        }
    }

    /// The tags this check admits, as [`crate::array::written_bit`]'s bits,
    /// where a value's tag alone decides it. `None` where some value needs a
    /// look past its tag: an enum's case values, a class, a shape, or an
    /// array's own elements. `mixed` admits every bit.
    fn tags_alone(&self) -> Option<u64> {
        match self {
            Self::Any => Some(u64::MAX),
            Self::Values(..)
            | Self::Class(_)
            | Self::ClassRef(_)
            | Self::Generic(_)
            | Self::Shape(_)
            | Self::Array(_) => None,
            Self::Tag(tag) => Some(crate::array::written_bit(*tag as u8)),
            Self::AnyOf(arms) => arms
                .iter()
                .try_fold(0, |union, arm| Some(union | arm.tags_alone()?)),
        }
    }

    /// `Ok` when `value` is what this check describes. Otherwise the error is
    /// a description of the part of `value` that does not pass, worded to
    /// follow "so" in [`write_erased_property`]'s message. The type arguments
    /// of an object are [`TypeArguments::Unknown`].
    ///
    /// # Errors
    ///
    /// The description above, when `value` does not pass.
    pub fn admits(&self, value: Value) -> Result<(), String> {
        self.admits_at(value, TypeArguments::Unknown)
    }

    /// [`Self::admits`], where the caller says what is known of the type
    /// arguments of the objects in `value`.
    ///
    /// An anonymous object that passes a shape is widened ([`Value::widen`]):
    /// the slot or the parameter it goes to is a new view of it. One whose
    /// fields each prove their type is not, and neither is one whose types the
    /// checker compared.
    ///
    /// # Errors
    ///
    /// As [`Self::admits`].
    pub fn admits_at(&self, value: Value, arguments: TypeArguments) -> Result<(), String> {
        match self {
            Self::Generic(class) => {
                class.admits_at(value, arguments)?;
                match arguments {
                    TypeArguments::Proven => Ok(()),
                    TypeArguments::Unknown => Err(format!(
                        "{}, whose types in `<...>` are not known while the program runs,",
                        describe_value(value)
                    )),
                }
            }
            Self::Any => Ok(()),
            Self::Tag(tag) => {
                if value.fits_tag(*tag) {
                    Ok(())
                } else {
                    Err(describe_value(value))
                }
            }
            Self::Values(tag, values) => {
                let bits = if *tag == Tag::Bool {
                    u64::from(value.bits() != 0)
                } else {
                    value.bits()
                };
                if value.exact_tag() == Some(*tag) && values.binary_search(&bits).is_ok() {
                    Ok(())
                } else {
                    Err(describe_value(value))
                }
            }
            Self::Class(label) => with_class(value, |class| {
                if class.fits_label(label, arguments) {
                    Ok(())
                } else {
                    Err(describe_misfit(class, std::slice::from_ref(label)))
                }
            })
            .unwrap_or_else(|| Err(describe_value(value))),
            Self::ClassRef(label) => {
                #[expect(
                    unsafe_code,
                    reason = "a class value's payload is a descriptor of the running \
                              unit's table, which outlives every value that names it"
                )]
                let conforms = value
                    .as_class_desc()
                    .is_some_and(|desc| unsafe { (*desc).fits_label(label, arguments) });
                if conforms {
                    Ok(())
                } else {
                    Err(describe_value(value))
                }
            }
            Self::Array(element) => {
                let Some(array) = value.as_array() else {
                    return Err(describe_value(value));
                };
                // The array's tag word answers in one step when every tag
                // ever written is one the element type admits by its tag alone.
                if let Some(admitted) = element.tags_alone()
                    && array.written_tags() & !admitted == 0
                {
                    return Ok(());
                }
                let mut from = 0;
                while let Some(slot) = array.next_slot(from) {
                    if let Some(item) = array.value_at(slot) {
                        element
                            .admits_at(item, arguments)
                            .map_err(|inner| format!("an array holding {inner}"))?;
                    }
                    from = slot + 1;
                }
                Ok(())
            }
            Self::Shape(fields) => {
                let Some(ptr) = value.obj_ptr().filter(|ptr| !ptr.is_null()) else {
                    return Err(describe_value(value));
                };
                for field in fields {
                    let slot = with_class(value, |class| class.field_slot(&field.name, 0));
                    let held = slot.flatten().map(|slot| {
                        #[expect(
                            unsafe_code,
                            reason = "the slot came out of this object's own descriptor, \
                                      so it is inside the allocation, which is live \
                                      because somebody holds `value` for this call. \
                                      The checks run no program code, so the slot \
                                      still has this value while `item` is read"
                        )]
                        unsafe {
                            *field_ptr(ptr, slot)
                        }
                    });
                    match held {
                        Some(item) if item.exact_tag() != Some(Tag::Unset) => {
                            field.check.admits_at(item, arguments).map_err(|inner| {
                                format!("an object whose `{}` is {inner}", field.name)
                            })?
                        }
                        _ if field.required => {
                            return Err(format!("an object with no field `{}`", field.name));
                        }
                        _ => {}
                    }
                }
                if arguments == TypeArguments::Unknown
                    && !fields
                        .iter()
                        .all(|field| field.required && field.check.proves_the_type())
                {
                    value.widen();
                }
                Ok(())
            }
            Self::AnyOf(arms) => {
                // An arm that fails may have flagged a part of the value as
                // widened. The flag only refuses more writes, so it stays.
                //
                // The error is the first arm's that is not `null`, so a
                // `?array<Dog>` names the element. It is kept from the one run
                // of that arm: a second run would double the work at each
                // level of a union inside a union.
                let mut reason = None;
                for arm in arms {
                    match arm.admits_at(value, arguments) {
                        Ok(()) => return Ok(()),
                        Err(why) if !matches!(arm, Self::Tag(Tag::Null)) => {
                            reason.get_or_insert(why);
                        }
                        Err(_) => {}
                    }
                }
                Err(reason.unwrap_or_else(|| describe_value(value)))
            }
        }
    }
}

/// `read` run over the class of `value`, when it is a live object.
fn with_class<R>(value: Value, read: impl FnOnce(&ClassDesc) -> R) -> Option<R> {
    let ptr = value.obj_ptr().filter(|ptr| !ptr.is_null())?;
    #[expect(
        unsafe_code,
        reason = "the caller owns a reference to this value, so the object is \
                  live, and its descriptor outlives every instance of it"
    )]
    Some(read(unsafe { &*NvsObj::class_of(ptr) }))
}

/// `Ok(Ok(()))` when `value` has `current`'s shape, which is
/// [`write_erased_property`]'s check for an anonymous object's slot. The inner
/// error describes the part of `value` that differs, worded as
/// [`SlotCheck::admits`]' is.
///
/// The two have one exact tag, and an unset `current` admits nothing. An
/// object's class conforms to `current`'s class, and when that class is an
/// anonymous object's, each of its fields has the shape of `current`'s field
/// of that name. Each element of an array has the shape of some element of
/// `current`, so an empty `current` admits only an empty array. A class value
/// names `current`'s class or a subclass of it.
///
/// A class that hides types ([`ClassDesc::hides_types`]) admits only the
/// object `current` itself, because nothing compares the types of two of its
/// instances. A class value of one admits nothing.
///
/// An anonymous object that passes is widened ([`Value::widen`]), because the
/// slot it goes to may have wider field types than its own.
///
/// **The levels are on the heap and not on the stack.** Both values may come
/// from a decoded text, and a program may nest an array without end, so a call
/// per level would overflow the stack and end the process. An element that is
/// an array or an object is compared with each element of `current` in turn,
/// and a shared array once per place it is in, so the work can grow faster than
/// the values. Every comparison is therefore a step of a [`DeadlineBatch`].
///
/// **What it spends:** nothing for a scalar. For an array or an anonymous
/// object, one [`Level`] per level that is open and one entry per pair of
/// objects, both freed when this returns. Each asks the memory limit before
/// it grows, because the pairs can be as many as the product of the objects
/// of the two values.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], once it has passed, and one where the
/// request cannot afford the levels or the pairs.
fn same_shape(ctx: &Ctx, current: Value, value: Value) -> Result<Result<(), String>, Fault> {
    let mut seen = SeenPairs::default();
    let outer = match entered(current, value, &mut seen) {
        Ok(Some(level)) => level,
        Ok(None) => return Ok(Ok(())),
        Err(written) => return Ok(Err(written)),
    };
    let mut steps = DeadlineBatch::new(ctx);
    let compared = compare_levels(outer, &mut seen, &mut steps);
    steps.finish(ctx, "a write to a field of an anonymous object")?;
    if seen.refused {
        return Err(Fault::fatal(
            "a write to a field of an anonymous object: the request cannot afford the comparison \
             of the two values, because it is past its memory limit",
        ));
    }
    Ok(compared)
}

/// The pairs of objects [`same_shape`] is comparing or found to match, so a
/// cycle through anonymous objects ends. A pair is assumed to match while its
/// own comparison runs, and a failed attempt at one array element takes back
/// what it added.
#[derive(Default)]
struct SeenPairs {
    order: Vec<(usize, usize)>,
    pairs: HashSet<(usize, usize)>,
    /// Whether the memory limit refused a growth of the pairs or of the open
    /// levels. The comparison then ends, and its result means nothing.
    refused: bool,
}

impl SeenPairs {
    /// Adds `pair`, which is not there yet, or sets [`Self::refused`].
    fn add(&mut self, pair: (usize, usize)) {
        const PAIR: usize = size_of::<(usize, usize)>();
        let table = crate::budget::table_growth(self.pairs.len(), self.pairs.capacity(), PAIR);
        if !crate::budget::affords(table)
            || !crate::budget::affords_growth(self.order.len(), self.order.capacity(), 1, PAIR)
        {
            self.refused = true;
            return;
        }
        self.pairs.insert(pair);
        self.order.push(pair);
    }

    /// Takes back every pair added after the first `len`.
    fn take_back(&mut self, len: usize) {
        for pair in self.order.drain(len..) {
            self.pairs.remove(&pair);
        }
    }
}

/// Two arrays or two anonymous objects that [`same_shape`] is part-way
/// through: `held` is the model and `written` the value compared with it.
enum Level {
    Array {
        held: Value,
        written: Value,
        /// The slot of the element of `written` being compared.
        item: usize,
        /// The slot of the element of `held` it is compared with.
        model: usize,
        /// How many pairs were seen before this attempt.
        known: usize,
        /// One bit per tag of a scalar element of `held`, once one was needed.
        scalars: Option<u64>,
    },
    Object {
        held: Value,
        written: Value,
        /// The index of the next field of `held`.
        next: usize,
    },
}

/// What a [`Level`] needs next.
enum Step {
    /// The second value is to be compared with the first.
    Compare(Value, Value),
    /// The level is done, with this result.
    Close(Result<(), String>),
}

/// The walk of [`same_shape`] from `outer` on. Its result means nothing once
/// `steps` has stopped or `seen` was refused a growth.
fn compare_levels(
    outer: Level,
    seen: &mut SeenPairs,
    steps: &mut DeadlineBatch,
) -> Result<(), String> {
    let mut levels = vec![outer];
    // The result of the comparison the innermost level asked for last.
    let mut answer = None;
    while let Some(level) = levels.last_mut() {
        if seen.refused || steps.stopped() {
            return Ok(());
        }
        match level.step(answer.take(), seen, steps) {
            Step::Compare(model, item) => match entered(model, item, seen) {
                Ok(Some(inner)) => {
                    if crate::budget::affords_growth(
                        levels.len(),
                        levels.capacity(),
                        1,
                        size_of::<Level>(),
                    ) {
                        levels.push(inner);
                    } else {
                        seen.refused = true;
                    }
                }
                Ok(None) => answer = Some(Ok(())),
                Err(written) => answer = Some(Err(written)),
            },
            Step::Close(result) => {
                levels.pop();
                answer = Some(result);
            }
        }
    }
    answer.unwrap_or(Ok(()))
}

impl Level {
    /// Goes on with this level, given the `answer` to the comparison it asked
    /// for last.
    fn step(
        &mut self,
        answer: Option<Result<(), String>>,
        seen: &mut SeenPairs,
        steps: &mut DeadlineBatch,
    ) -> Step {
        match self {
            Self::Array {
                held,
                written,
                item,
                model,
                known,
                scalars,
            } => {
                let (Some(held), Some(written)) = (held.as_array(), written.as_array()) else {
                    return Step::Close(Ok(()));
                };
                let mut refused = None;
                match answer {
                    Some(Ok(())) => {
                        *item += 1;
                        *model = 0;
                    }
                    Some(Err(inner)) => {
                        seen.take_back(*known);
                        *model += 1;
                        refused = Some(inner);
                    }
                    None => {}
                }
                *known = seen.order.len();
                while let Some(slot) = written.next_slot(*item) {
                    *item = slot;
                    let Some(value) = written.value_at(slot) else {
                        *item += 1;
                        continue;
                    };
                    let Some(bit) = scalar_bit(value) else {
                        if let Some(other) = held.next_slot(*model)
                            && let Some(like) = held.value_at(other)
                        {
                            *model = other;
                            return Step::Compare(like, value);
                        }
                        let inner = refused.unwrap_or_else(|| describe_value(value));
                        return Step::Close(Err(inside("an array holding ", inner)));
                    };
                    // A scalar fits where some scalar of `held` has its tag, so
                    // one pass over `held` answers for every one of them.
                    let tags = *scalars.get_or_insert_with(|| {
                        let mut tags = 0;
                        let mut from = 0;
                        while let Some(slot) = held.next_slot(from) {
                            if steps.stopped() {
                                break;
                            }
                            tags |= held.value_at(slot).and_then(scalar_bit).unwrap_or(0);
                            from = slot + 1;
                        }
                        tags
                    });
                    if tags & bit == 0 || steps.stopped() {
                        return Step::Close(Err(inside(
                            "an array holding ",
                            describe_value(value),
                        )));
                    }
                    *item += 1;
                }
                Step::Close(Ok(()))
            }
            Self::Object {
                held,
                written,
                next,
            } => {
                let (Some(held), Some(object)) = (held.obj_ptr(), written.obj_ptr()) else {
                    return Step::Close(Ok(()));
                };
                #[expect(
                    unsafe_code,
                    reason = "`entered` made this level from two objects that are not null. \
                              The slot owns a reference to the first and the caller one to \
                              the second, and no program code runs in this walk, so both are \
                              live, and a descriptor outlives every instance of it"
                )]
                let (held_class, class) =
                    unsafe { (&*NvsObj::class_of(held), &*NvsObj::class_of(object)) };
                if let Some(Err(inner)) = answer {
                    let name = held_class.field_name(*next - 1).unwrap_or_default();
                    return Step::Close(Err(inside(
                        &format!("an object whose `{name}` is "),
                        inner,
                    )));
                }
                while *next < held_class.field_count() {
                    let index = *next;
                    *next += 1;
                    let Some(name) = held_class.field_name(index) else {
                        continue;
                    };
                    let Some(other) = class.field_slot(name, index) else {
                        return Step::Close(Err(format!("an object with no field `{name}`")));
                    };
                    #[expect(
                        unsafe_code,
                        reason = "each slot came out of its own object's descriptor, so it is \
                                  inside that live allocation and was initialized by `new`"
                    )]
                    let (model, item) =
                        unsafe { (*field_ptr(held, index), *field_ptr(object, other)) };
                    if item.tag() == Some(Tag::Unset) {
                        return Step::Close(Err(format!("an object with no field `{name}`")));
                    }
                    return Step::Compare(model, item);
                }
                written.widen();
                Step::Close(Ok(()))
            }
        }
    }
}

/// The bit of `value`'s tag where the tag alone decides whether it fits
/// ([`same_shape`]), and `None` for an array, an object and a class value.
fn scalar_bit(value: Value) -> Option<u64> {
    match value.exact_tag()? {
        Tag::Array | Tag::Object | Tag::Class | Tag::Unset => None,
        tag => Some(1 << tag as u8),
    }
}

/// `inner` with `outer` in front of it. A long `inner` stays as it is, because
/// a refusal inside thousands of arrays would name each one of them.
fn inside(outer: &str, inner: String) -> String {
    if inner.len() > 200 {
        return inner;
    }
    format!("{outer}{inner}")
}

/// Compares `value` with `current` as far as neither has elements or fields to
/// compare: `None` when it fits, and the level to go on with when they decide.
fn entered(current: Value, value: Value, seen: &mut SeenPairs) -> Result<Option<Level>, String> {
    let tag = current.exact_tag();
    if tag != value.exact_tag() || tag == Some(Tag::Unset) {
        return Err(describe_value(value));
    }
    if tag == Some(Tag::Array) {
        return Ok(Some(Level::Array {
            held: current,
            written: value,
            item: 0,
            model: 0,
            known: 0,
            scalars: None,
        }));
    }
    if let (Some(held), Some(written)) = (current.as_class_desc(), value.as_class_desc()) {
        #[expect(
            unsafe_code,
            reason = "a class value's payload is a descriptor of the running unit's \
                      table or of `Core`'s, which outlives every value that names it"
        )]
        let (held, written) = unsafe { (&*held, &*written) };
        if !written.conforms_to_name(held.name()) {
            return Err(describe_value(value));
        }
        if held.hides_types() {
            return Err(unknown_types(value));
        }
        return Ok(None);
    }
    let held = current.obj_ptr().filter(|ptr| !ptr.is_null());
    let written = value.obj_ptr().filter(|ptr| !ptr.is_null());
    let (Some(held), Some(written)) = (held, written) else {
        return Ok(None);
    };
    let pair = (held as usize, written as usize);
    if held == written || seen.pairs.contains(&pair) {
        return Ok(None);
    }
    #[expect(
        unsafe_code,
        reason = "the slot owns a reference to `current` and the caller one to \
                  `value`, so both objects are live, and a descriptor outlives \
                  every instance of it"
    )]
    let (held_class, written_class) =
        unsafe { (&*NvsObj::class_of(held), &*NvsObj::class_of(written)) };
    if !written_class.conforms_to_name(held_class.name()) {
        return Err(describe_value(value));
    }
    if held_class.hides_types() {
        return Err(unknown_types(value));
    }
    if !held_class.is_shape() {
        return Ok(None);
    }
    seen.add(pair);
    Ok(Some(Level::Object {
        held: current,
        written: value,
        next: 0,
    }))
}

/// `value` in the words of a refusal, where its types cannot be compared.
fn unknown_types(value: Value) -> String {
    format!(
        "{}, whose types are not known while the program runs,",
        describe_value(value)
    )
}

/// "an object of class `Animal`", "a function" for an anonymous function or a
/// method reference, or "an anonymous object". A program never wrote the class
/// name of the last two.
pub(crate) fn describe_object(class: &ClassDesc) -> String {
    if class.is_callable() {
        "a function".to_owned()
    } else if class.is_shape() {
        "an anonymous object".to_owned()
    } else {
        format!("an object of class `{}`", class.name())
    }
}

/// [`describe_object`] for an object no label in `admitted` takes. Where one of
/// them is an interface the class implements, the reason is that its iteration
/// gives secret values ([`ClassDesc::fits_label`]), so the sentence says that.
fn describe_misfit(class: &ClassDesc, admitted: &[String]) -> String {
    let secret = admitted
        .iter()
        .filter(|label| class.conforms_to_name(label))
        .find_map(|label| class.secret_walk(label));
    match secret {
        Some(method) => format!(
            "{}, whose method `{method}` returns a secret value,",
            describe_object(class)
        ),
        None => describe_object(class),
    }
}

/// What `value` is, in the words every error a program can catch uses:
/// "an object of class `Animal`", "`null`", "a string", "a `bytes` value" or
/// "a `class<Shape>` value". "expected a string, got a class" is the shape.
///
/// It is the one function that names a value's kind in a message, so every
/// crate that builds an error text calls it. The words are [`Tag::describe`]'s,
/// which are the type names a program writes. A fatal error that only a
/// compiler bug reaches names the tag number instead, because that is what the
/// person debugging the compiler needs.
#[must_use]
pub fn describe_value(value: Value) -> String {
    with_class(value, describe_object).unwrap_or_else(|| {
        if value.tag() == Some(Tag::Null) {
            return "`null`".to_owned();
        }
        // A class value is described by the class it names.
        if let Some(name) = value.named_class() {
            return format!("a `class<{name}>` value");
        }
        // `bytes` is a plural word, so it takes a noun of its own.
        if value.tag() == Some(Tag::Bytes) {
            return "a `bytes` value".to_owned();
        }
        let tag = value.tag().map_or("malformed value", Tag::describe);
        if tag.starts_with("an ") {
            tag.to_owned()
        } else if tag.starts_with(['a', 'e', 'i', 'o', 'u']) {
            format!("an {tag}")
        } else {
            format!("a {tag}")
        }
    })
}

/// Tests `value`, about to be written to `receiver`'s property in slot
/// `index`, against the type `receiver`'s own class gives that property
/// (`rule:classes/a-covariant-type-is-checked-where-a-value-enters`).
///
/// A subclass that declares the property `covariant` has its narrower type
/// in its own descriptor, so this is [`ClassDesc::check_slot`] asked of the
/// run-time class. A subclass's slots follow its parent's, so the index
/// codegen took from the declaring class is the receiver's too. Costs one
/// tag or class test, on each write the compiler could not prove.
///
/// # Errors
///
/// A `LogicError` naming the class, the property, its type and what the
/// value is, when the value does not fit.
pub(crate) fn check_covariant_write(
    receiver: Value,
    index: usize,
    value: Value,
) -> Result<(), Fault> {
    let Some(ptr) = receiver.obj_ptr().filter(|ptr| !ptr.is_null()) else {
        return Err(Fault::fatal(
            "internal error: a `covariant` test reached a value that is not an object".to_owned(),
        ));
    };
    #[expect(
        unsafe_code,
        reason = "the caller owns a reference to this object, so the allocation \
                  is live and its descriptor is too"
    )]
    let desc = unsafe { &*NvsObj::class_of(ptr) };
    let Some(name) = desc.field_name(index) else {
        return Err(Fault::fatal(format!(
            "internal error: `{}` has no slot {index} for a `covariant` property",
            desc.name()
        )));
    };
    if desc.check_slot(index, name, value).is_ok() {
        return Ok(());
    }
    Err(covariant_rejected(desc, index, name, value))
}

/// The `LogicError` a value the narrowed slot `index` of `desc` does not take
/// throws, on every write path: the typed write's
/// [`check_covariant_write`] and [`write_property`]'s erased, keyed and
/// reflected ones.
fn covariant_rejected(desc: &ClassDesc, index: usize, name: &str, value: Value) -> Fault {
    let declared = desc.field_type(index).unwrap_or("its declared type");
    Fault::thrown_as(
        crate::ThrownClass::Logic,
        format!(
            "The property `${name}` of `{}` has the type `{declared}`. The value is {}.",
            desc.name(),
            describe_value(value)
        ),
    )
}

/// Overwrites field slot `index` on the object at `ptr`, releasing whatever it
/// held and taking over `value`'s reference —
/// `nvs_ir::InstKind::FieldSet`'s out-of-line form.
///
/// # Safety
///
/// `ptr` must refer to a live Novis object allocation whose class has more than
/// `index` field slots, and `value` must own the reference it transfers. It
/// must also fit the slot's declared type, because a read of the slot takes the
/// payload by that type and checks no tag.
#[expect(
    unsafe_code,
    reason = "compiled code passes a raw object pointer, a slot index the \
              signature cannot bound, and a value whose ownership it cannot \
              express"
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
pub unsafe extern "C" fn nvs_object_field_set(ptr: *mut ObjHeader, index: usize, value: Value) {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the allocation is live and the slot is \
                  in range; the slot held a well-formed Value this object owned"
    )]
    unsafe {
        // Store, then release, for `NvsObj::set_field`'s reason.
        field_ptr(ptr, index).replace(value).release();
    }
}

const _: () = assert!(Tag::Object as u8 == 7);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::array::NvsArray;
    use crate::counting_alloc;
    use crate::string::NvsStr;

    /// One method row of a shape nothing here is testing: a public, nullary
    /// method. The tests that are about the shape write it out.
    fn row(name: &str, code: *const u8) -> MethodRow {
        MethodRow {
            name: name.into(),
            code,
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
        }
    }

    /// A table with `Animal`, `Dog extends Animal`, and a `Greets` interface
    /// `Dog` implements — the shape `examples/objects.nvs` needs.
    fn hierarchy() -> (ClassTable, ClassId, ClassId, ClassId) {
        let mut table = ClassTable::new();
        let greets = table.define("Greets", &[] as &[&str], &[]);
        let animal = table.define("Animal", &["name"], &[]);
        let dog = table.define("Dog", &["name", "breed"], &[animal, greets]);
        (table, animal, dog, greets)
    }

    /// A descriptor's address is taken before the setters run: a subclass's
    /// class set has it, and so does compiled code. Each setter writes through a
    /// `&mut ClassDesc`, and both copies of the address stay valid to read. Only
    /// Miri can fail the reads; the values are the same either way.
    #[test]
    fn a_descriptor_pointer_stays_readable_after_a_setter_writes_the_descriptor() {
        let (mut table, animal, dog, _) = hierarchy();
        let taken = table.desc(animal);
        table.set_core(animal);
        table.set_parent(animal, "Being".to_owned());

        #[expect(unsafe_code, reason = "the table owns the descriptor and is live")]
        let read = unsafe { &*taken };
        assert!(read.is_core);
        assert_eq!(read.parent.as_deref(), Some("Being"));
        let dog = table.desc_by_id(dog).expect("the table defines it");
        assert!(dog.conforms_to_name("Animal"));
    }

    /// One field of a shape's wire contract: the `index`th slot, read under
    /// its own name, holding whatever `ty` says.
    fn shape_field(index: usize, name: &str, ty: CodecTy) -> CodecField {
        CodecField {
            key: name.to_owned(),
            // A shape lays its slots out in the sorted field order its codec
            // is built in, so one index answers for both — `ShapeCodec`.
            slot: index,
            param: Some(index),
            ty,
            element: None,
            class: None,
            cases: None,
            allowed: None,
            shape: None,
            nullable: false,
            required: true,
            default: None,
        }
    }

    /// The bytes `nvs-codegen` puts in a unit's data section for one folded
    /// literal, in a `Vec<u64>` so the header lands at the alignment it has
    /// there, with the relocated words filled in by hand — this is the only
    /// way this crate's own tests can hold an immortal instance, since nothing
    /// here constructs one. `crate::string`'s `immortal_unit` is the same
    /// helper one representation over.
    fn immortal_unit(class: *const ClassDesc, text: *mut crate::StrHeader) -> Vec<u64> {
        assert!(OBJ_ALIGN <= std::mem::size_of::<u64>());
        let bytes = immortal_object_bytes(&[Tag::Str]);
        let mut words = vec![0_u64; bytes.len().div_ceil(std::mem::size_of::<u64>())];
        #[expect(
            unsafe_code,
            reason = "`words` owns `bytes.len()` bytes at a u64's alignment, \
                      which is the whole point of allocating it as one; the \
                      view ends with this function"
        )]
        let view =
            unsafe { std::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), bytes.len()) };
        view.copy_from_slice(&bytes);
        // The two relocations `emit` writes: the class word, and the one
        // slot's payload. The tag byte `immortal_object_bytes` already wrote is
        // what says which representation that payload is.
        view[OBJ_CLASS_OFFSET..OBJ_CLASS_OFFSET + std::mem::size_of::<usize>()]
            .copy_from_slice(&class.expose_provenance().to_ne_bytes());
        view[field_offset(0) + Value::BITS_OFFSET
            ..field_offset(0) + Value::BITS_OFFSET + std::mem::size_of::<u64>()]
            .copy_from_slice(&text.expose_provenance().to_ne_bytes());
        words
    }

    /// `rule:core-classes/html-template`'s folded html template, from the side this
    /// crate owns: an immortal instance costs nothing to retain or release, is
    /// never freed however many times it is released, and — the half that keeps
    /// the plain `Cell` sound — is never *written*.
    ///
    /// It is also on no list, which is what this module's § *Decision: an
    /// immortal instance is on no list at all* promises a teardown sweep: the
    /// links `immortal_object_bytes` leaves null are the state `unlink` reads
    /// as "on no list", and nothing here ever links it into one.
    #[test]
    fn an_immortal_instance_is_never_written_freed_or_allocated_for() {
        let (table, animal, _dog, _greets) = hierarchy();
        let text = NvsStr::new(b"<b>hi</b>").into_raw();
        let mut unit = immortal_unit(table.desc(animal), text);
        let ptr = unit.as_mut_ptr().cast::<ObjHeader>();

        #[expect(unsafe_code, reason = "exercising the compiled-code entry point")]
        unsafe {
            assert_eq!(NvsObj::refcount_of(ptr), crate::IMMORTAL_REFCOUNT);
            assert_eq!((*ptr).next.get(), std::ptr::null_mut());

            let before = counting_alloc::allocated_bytes();
            nvs_object_retain(ptr);
            nvs_object_release(ptr);
            nvs_object_release(ptr);
            // One more release than there were references: an immortal cannot
            // be over-released, which is what lets compiled code transfer one
            // into an array or a `Value` with no special case.
            nvs_object_release(ptr);
            assert_eq!(counting_alloc::allocated_bytes() - before, 0);
            assert_eq!(NvsObj::refcount_of(ptr), crate::IMMORTAL_REFCOUNT);

            // The slot survives every one of those, because nothing reached
            // the field sweep that would have released it.
            assert_eq!(NvsStr::bytes_of(text), b"<b>hi</b>");
            crate::nvs_str_release(text);
        }
    }

    #[test]
    fn a_shape_codec_keeps_its_address_and_answers_its_nested_class() {
        let (mut table, animal, _dog, _greets) = hierarchy();
        let first = table.define_shape_codec(
            vec![shape_field(0, "n", CodecTy::Int)],
            vec![std::ptr::null()],
            vec![std::ptr::null()],
        );
        let nested = table.desc(animal);
        let second = table.define_shape_codec(
            vec![
                shape_field(0, "pet", CodecTy::Class),
                shape_field(1, "seen", CodecTy::Bool),
            ],
            vec![nested, std::ptr::null()],
            vec![std::ptr::null(), std::ptr::null()],
        );
        // A field that is itself a shape decodes against the contract beside
        // it, which is the pointer a class label cannot carry.
        let third = table.define_shape_codec(
            vec![shape_field(0, "inner", CodecTy::Shape)],
            vec![std::ptr::null()],
            vec![first],
        );
        // Every later definition — of a class or of another contract — leaves
        // all three addresses where compiled code was told they are.
        table.define("Later", &["x"], &[]);
        table.define_shape_codec(Vec::new(), Vec::new(), Vec::new());
        #[expect(
            unsafe_code,
            reason = "both pointers came from this table, which owns its contracts for its whole life"
        )]
        let (first, second, third) = unsafe { (&*first, &*second, &*third) };
        assert_eq!(first.fields().len(), 1);
        assert_eq!(first.fields()[0].key, "n");
        assert!(first.class(0).is_none());
        assert_eq!(second.class(0), Some(nested));
        assert!(second.class(1).is_none(), "a `bool` field names no class");
        assert!(
            second.class(2).is_none(),
            "and neither does no field at all"
        );
        assert_eq!(third.shape(0), Some(std::ptr::from_ref(first)));
        assert!(
            second.shape(0).is_none(),
            "a class field names a descriptor, not a contract"
        );
    }

    #[test]
    fn a_shape_codec_rides_an_argument_slot_the_way_a_descriptor_does() {
        let mut table = ClassTable::new();
        let codec = table.define_shape_codec(
            vec![shape_field(0, "n", CodecTy::Int)],
            vec![std::ptr::null()],
            vec![std::ptr::null()],
        );
        #[expect(
            unsafe_code,
            reason = "the table that owns the codec outlives the slot"
        )]
        let slot = unsafe { Value::shape_codec(codec) };
        assert_eq!(slot.as_shape_codec(), Some(codec));
        // The convention is one `Tag::Null` byte over an address, so nothing
        // sweeping this slot can mistake it for a heap reference.
        assert!(!slot.tag().is_some_and(Tag::is_refcounted));
        assert_eq!(Value::null().as_shape_codec(), None);
    }

    #[test]
    fn the_layout_constants_describe_the_real_header() {
        assert_eq!(OBJ_REFCOUNT_OFFSET, 0);
        assert_eq!(OBJ_CLASS_OFFSET, std::mem::size_of::<usize>());
        // Four words: the two compiled code reads, and the two the live list
        // threads through — plus the debug build's owner stamp, which is the
        // one thing about this layout the two profiles disagree on. See this
        // module's *Layout*.
        let words = if cfg!(debug_assertions) { 5 } else { 4 };
        assert_eq!(FIELDS_OFFSET, words * std::mem::size_of::<usize>());
        assert_eq!(FIELD_STRIDE, 16);
        assert_eq!(field_offset(0), FIELDS_OFFSET);
        assert_eq!(field_offset(3), FIELDS_OFFSET + 48);
    }

    #[test]
    fn a_fresh_object_has_one_reference_and_null_fields() {
        let (table, _animal, dog, _greets) = hierarchy();
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let object = unsafe { NvsObj::new(table.desc(dog)) };
        assert_eq!(object.refcount(), 1);
        assert_eq!(object.class_name(), "Dog");
        assert_eq!(object.field_count(), 2);
        assert_eq!(object.field(0).tag(), Some(Tag::Null));
        assert_eq!(object.field(1).tag(), Some(Tag::Null));
    }

    #[test]
    fn a_descriptors_method_table_answers_by_name_and_falls_back() {
        // The dispatch `static::method(...)` and `new static(...)` run on.
        // Two distinct addresses stand in for two compiled functions; what is
        // under test is that a name reaches the right one, that an unknown
        // name reaches the caller's fallback rather than null, and that a
        // descriptor nobody filled in is a fallback rather than a crash.
        let (mut table, animal, dog, _greets) = hierarchy();
        let base: *const u8 = (nvs_object_new as *const ()).cast();
        let over: *const u8 = (nvs_object_retain as *const ()).cast();
        let miss: *const u8 = (nvs_object_release as *const ()).cast();
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(animal, vec![row("describe", base)]);
        }
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(dog, vec![row("describe", over), row("bark", base)]);
        }

        #[expect(unsafe_code, reason = "the table outlives every borrow here")]
        unsafe {
            assert_eq!((*table.desc(animal)).method("describe"), Some(base));
            assert_eq!((*table.desc(dog)).method("describe"), Some(over));
            assert_eq!((*table.desc(dog)).method_count(), 2);
            assert_eq!((*table.desc(animal)).method("bark"), None);

            let name = "describe";
            assert_eq!(
                nvs_class_method(table.desc(dog), name.as_ptr(), name.len(), miss),
                over
            );
            let absent = "bark";
            assert_eq!(
                nvs_class_method(table.desc(animal), absent.as_ptr(), absent.len(), miss),
                miss
            );
            assert_eq!(
                nvs_class_method(std::ptr::null(), name.as_ptr(), name.len(), miss),
                miss
            );
        }
    }

    #[test]
    fn a_method_row_carries_the_callees_declared_shape_past_the_sort() {
        // The row is what a caller holding only tagged values reads before it
        // fills the callee's slots — `MethodRow` owns why. What is under test
        // is that the shape survives the name sort and the override dedup:
        // both are written over the name alone, so a row that lost its arity
        // or its `public` bit there would still answer the right address.
        let mut table = ClassTable::new();
        let id = table.define("Greeter", &[] as &[&str], &[]);
        let own: *const u8 = (nvs_object_new as *const ()).cast();
        let inherited: *const u8 = (nvs_object_retain as *const ()).cast();
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(
                id,
                vec![
                    MethodRow {
                        name: "greet".into(),
                        code: own,
                        arity: 2,
                        // `string` then `int`, parameter 0 in the low nibble.
                        param_tags: 0x25,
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
                    },
                    // The superclass's own `greet`, appended after it exactly as
                    // `nvs_types::layout` flattens a chain — the override wins.
                    MethodRow {
                        name: "greet".into(),
                        code: inherited,
                        arity: 0,
                        param_tags: 0,
                        param_names: Default::default(),
                        param_types: Default::default(),
                        public: false,
                        protected: false,
                        native: false,
                        param_classes: Default::default(),
                        param_checks: Default::default(),
                        is_static: false,
                        by_reference: false,
                        declaring: None,
                    },
                    MethodRow {
                        name: "hidden".into(),
                        code: inherited,
                        arity: 0,
                        param_tags: 0,
                        param_names: Default::default(),
                        param_types: Default::default(),
                        public: false,
                        protected: false,
                        native: false,
                        param_classes: Default::default(),
                        param_checks: Default::default(),
                        is_static: false,
                        by_reference: false,
                        declaring: None,
                    },
                ],
            );
        }

        #[expect(unsafe_code, reason = "the table outlives every borrow here")]
        unsafe {
            let desc = &*table.desc(id);
            let greet = desc.method_row("greet").expect("the class declares it");
            assert_eq!(greet.code, own);
            assert_eq!(greet.arity, 2);
            assert_eq!(greet.param_tags, 0x25);
            assert!(greet.public);
            assert!(!desc.method_row("hidden").expect("declared").public);
            assert!(desc.method_row("absent").is_none());
        }
    }

    #[test]
    fn a_class_with_no_fields_is_still_a_real_allocation() {
        let mut table = ClassTable::new();
        let marker = table.define("Marker", &[] as &[&str], &[]);
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let object = unsafe { NvsObj::new(table.desc(marker)) };
        assert_eq!(object.field_count(), 0);
        assert_eq!(object.refcount(), 1);
    }

    #[test]
    fn cloning_retains_and_dropping_releases() {
        let (table, animal, _dog, _greets) = hierarchy();
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let object = unsafe { NvsObj::new(table.desc(animal)) };
        let second = object.clone();
        assert_eq!(object.refcount(), 2);
        drop(second);
        assert_eq!(object.refcount(), 1);
    }

    /// `rule:enums/representation`: an enum slot's check is the enum tag and
    /// one of the enum's own case values.
    #[test]
    fn an_enum_slot_admits_its_own_cases_alone() {
        let check = SlotCheck::Values(Tag::EnumInt, vec![1, 2, 7]);
        assert!(check.admits(Value::enum_int(2)).is_ok());
        assert!(check.admits(Value::enum_int(7)).is_ok());
        assert!(check.admits(Value::enum_int(3)).is_err(), "no case has 3");
        assert!(check.admits(Value::int(2)).is_err(), "an int is not a case");
        assert!(
            check.admits(Value::enum_uint(2)).is_err(),
            "another backing"
        );

        let negative = SlotCheck::Values(Tag::EnumInt, vec![(-1_i64).cast_unsigned()]);
        assert!(negative.admits(Value::enum_int(-1)).is_ok());

        let yes = SlotCheck::Values(Tag::Bool, vec![1]);
        assert!(yes.admits(Value::bool(true)).is_ok());
        assert!(yes.admits(Value::bool(false)).is_err());
    }

    /// A check of `?array<?array<...>>` runs each arm once. With two runs of a
    /// failed arm, these 40 levels would take 2^40 steps.
    #[test]
    fn a_failed_union_runs_each_arm_once_and_names_the_element() {
        let mut check = SlotCheck::Tag(Tag::Int);
        let mut value = Value::bool(true);
        let mut reason = check.admits(value).expect_err("a bool is no int");
        for _ in 0..40 {
            check = SlotCheck::AnyOf(vec![
                SlotCheck::Tag(Tag::Null),
                SlotCheck::Array(Box::new(check)),
            ]);
            let mut array = NvsArray::new();
            array.append(value);
            value = Value::array(array);
            reason = format!("an array holding {reason}");
        }
        assert_eq!(check.admits(value), Err(reason));
        #[expect(
            unsafe_code,
            reason = "the outer array was made here and has one reference"
        )]
        drop(unsafe { crate::OwnedValue::from_raw(value) });
    }

    #[test]
    fn a_class_test_sees_the_parent_and_the_interface() {
        let (table, animal, dog, greets) = hierarchy();
        #[expect(unsafe_code, reason = "the table outlives the objects")]
        unsafe {
            let pet = NvsObj::new(table.desc(dog));
            assert!(pet.is_instance_of(table.desc(dog)));
            assert!(pet.is_instance_of(table.desc(animal)));
            assert!(pet.is_instance_of(table.desc(greets)));

            let plain = NvsObj::new(table.desc(animal));
            assert!(plain.is_instance_of(table.desc(animal)));
            assert!(!plain.is_instance_of(table.desc(dog)));
            assert!(!plain.is_instance_of(table.desc(greets)));
        }
    }

    #[test]
    fn a_class_defined_against_a_foreign_descriptor_is_every_class_that_one_is() {
        let (program, animal, dog, greets) = hierarchy();
        let mut elsewhere = ClassTable::new();
        let unrelated = elsewhere.define("Unrelated", &[] as &[&str], &[]);
        #[expect(
            unsafe_code,
            reason = "both tables live to the end of this test, which is the \
                      whole of `define_conforming`'s obligation"
        )]
        unsafe {
            let stand_in =
                elsewhere.define_conforming("$double{Greets}", &["$calls"], &[program.desc(dog)]);
            let double = NvsObj::new(elsewhere.desc(stand_in));
            // The parent's own flattened set comes with it, so a class test is
            // still one linear scan at the interface two levels up.
            assert!(double.is_instance_of(program.desc(dog)));
            assert!(double.is_instance_of(program.desc(animal)));
            assert!(double.is_instance_of(program.desc(greets)));
            assert!(!double.is_instance_of(elsewhere.desc(unrelated)));
        }
    }

    #[test]
    fn a_grandchild_conforms_to_every_ancestor_and_their_interfaces() {
        let mut table = ClassTable::new();
        let named = table.define("Named", &[] as &[&str], &[]);
        let base = table.define("Base", &[] as &[&str], &[named]);
        let mid = table.define("Mid", &[] as &[&str], &[base]);
        let leaf = table.define("Leaf", &[] as &[&str], &[mid]);
        #[expect(unsafe_code, reason = "the table outlives the object")]
        unsafe {
            let object = NvsObj::new(table.desc(leaf));
            for ancestor in [leaf, mid, base, named] {
                assert!(object.is_instance_of(table.desc(ancestor)));
            }
        }
    }

    #[test]
    fn setting_a_field_releases_what_it_replaced() {
        let (table, animal, _dog, _greets) = hierarchy();
        let name = NvsStr::new(b"rex");
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let object = unsafe { NvsObj::new(table.desc(animal)) };

        #[expect(
            clippy::disallowed_methods,
            reason = "the handle is built from an ASCII literal, and the test counts its references"
        )]
        object.set_field(0, Value::str(name.clone()));
        assert_eq!(name.refcount(), 2);
        assert_eq!(object.field(0).as_str_bytes(), Some(&b"rex"[..]));

        object.set_field(0, Value::int(4));
        assert_eq!(name.refcount(), 1);
        assert_eq!(object.field(0).as_int(), Some(4));
    }

    #[test]
    fn dropping_an_object_releases_every_field_it_owns() {
        let (table, animal, _dog, _greets) = hierarchy();
        let name = NvsStr::new(b"cat");
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let object = unsafe { NvsObj::new(table.desc(animal)) };
        #[expect(
            clippy::disallowed_methods,
            reason = "the handle is built from an ASCII literal, and the test counts its references"
        )]
        object.set_field(0, Value::str(name.clone()));
        assert_eq!(name.refcount(), 2);
        drop(object);
        assert_eq!(name.refcount(), 1);
    }

    /// `rule:classes/an-added-property-lives-in-one-hidden-slot`: the added
    /// slot is no property, a `clone` starts it empty, and the values in it
    /// are freed with their object.
    #[test]
    fn added_slot_values_are_freed_with_their_object() {
        let mut table = ClassTable::new();
        let tagged = table.define("Tagged", &["a", ADDED_SLOT_NAME], &[]);
        let desc = table.desc(tagged);
        #[expect(unsafe_code, reason = "the table outlives every borrow below")]
        let class = unsafe { &*desc };
        assert_eq!(class.added_slot(), Some(1));
        assert!(class.is_hidden_slot(1) && !class.is_hidden_slot(0));
        assert_eq!(class.field_slot(ADDED_SLOT_NAME, 1), None);
        assert_eq!(class.field_name(1), None);
        let plain = table.define("Plain", &["a"], &[]);
        #[expect(unsafe_code, reason = "the table outlives the borrow")]
        let plain = unsafe { &*table.desc(plain) };
        assert_eq!(plain.added_slot(), None);

        let name = NvsStr::new(b"tag");
        #[expect(unsafe_code, reason = "the table outlives every object below")]
        unsafe {
            let object = NvsObj::new(desc);
            let mut values = NvsArray::new();
            #[expect(
                clippy::disallowed_methods,
                reason = "the handle is built from an ASCII literal, and the test counts its references"
            )]
            values.append(Value::str(name.clone()));
            object.set_field(1, Value::array(values));
            assert_eq!(name.refcount(), 2);

            let object_ptr = object.into_raw();
            let copy = NvsObj::from_raw(nvs_object_clone(object_ptr));
            let object = NvsObj::from_raw(object_ptr);
            assert_eq!(
                copy.field(1).tag(),
                Some(Tag::Null),
                "a copy starts with no added values"
            );
            assert_eq!(name.refcount(), 2);
            drop(copy);

            drop(object);
        }
        assert_eq!(name.refcount(), 1);
    }

    #[test]
    fn the_raw_primitives_move_the_same_count() {
        let (table, animal, _dog, _greets) = hierarchy();
        #[expect(unsafe_code, reason = "exercising the compiled-code entry points")]
        unsafe {
            let raw = nvs_object_new(table.desc(animal));
            nvs_object_retain(raw);
            assert_eq!(NvsObj::refcount_of(raw), 2);
            assert!(nvs_object_is_class(raw, table.desc(animal)));

            nvs_object_field_set(raw, 0, Value::int(7));
            assert_eq!(nvs_object_field_get(raw, 0).as_int(), Some(7));

            let class_name = NvsStr::from_raw(nvs_object_class_name(raw));
            assert_eq!(class_name.as_bytes(), b"Animal");

            nvs_object_release(raw);
            assert_eq!(NvsObj::refcount_of(raw), 1);
            nvs_object_release(raw);
        }
    }

    #[test]
    fn a_field_holding_another_object_keeps_it_alive() {
        let (table, animal, dog, _greets) = hierarchy();
        #[expect(unsafe_code, reason = "the table outlives the objects")]
        unsafe {
            let inner = NvsObj::new(table.desc(animal));
            let outer = NvsObj::new(table.desc(dog));
            outer.set_field(0, Value::object(inner.clone()));
            assert_eq!(inner.refcount(), 2);
            drop(outer);
            assert_eq!(inner.refcount(), 1);
        }
    }

    /// `rule:classes/clone-is-shallow`: `clone` is shallow, same-heap and single-level. The two
    /// halves that matter are that the copy is a *different* allocation and
    /// that a slot holding an object ends up shared, with one more reference,
    /// rather than copied — mutating through one is visible through the other,
    /// which is exactly PHP's rule.
    #[test]
    fn clone_copies_the_slots_and_shares_what_they_point_at() {
        let (table, animal, dog, _greets) = hierarchy();
        #[expect(unsafe_code, reason = "the table outlives every object below")]
        unsafe {
            let shared = NvsObj::new(table.desc(animal));
            let original = NvsObj::new(table.desc(dog));
            original.set_field(0, Value::object(shared.clone()));
            original.set_field(1, Value::text("name"));
            assert_eq!(shared.refcount(), 2);

            // Through raw pointers rather than `NvsObj::clone`, which would
            // bump the very counts this is measuring.
            let original_ptr = original.into_raw();
            let copy_ptr = nvs_object_clone(original_ptr);
            assert_ne!(
                copy_ptr.cast_const(),
                original_ptr.cast_const(),
                "`clone` must be a second allocation"
            );
            let original = NvsObj::from_raw(original_ptr);
            let copy = NvsObj::from_raw(copy_ptr);
            assert_eq!(copy.class_name(), original.class_name());
            assert_eq!(copy.refcount(), 1);
            // The slot is shared, not copied — a third owner of `shared`.
            assert_eq!(shared.refcount(), 3);
            assert_eq!(copy.field(0).obj_ptr(), original.field(0).obj_ptr());
            assert_eq!(copy.field(1).as_str_bytes(), Some(b"name".as_slice()));

            // Overwriting a slot on the copy leaves the original's alone —
            // "single-level" is the other half of the rule.
            copy.set_field(1, Value::text("copy"));
            assert_eq!(original.field(1).as_str_bytes(), Some(b"name".as_slice()));
        }
    }

    /// The leak guard's sibling: `clone` takes a reference to everything it
    /// copies, so a cloned graph must release exactly as cleanly as the
    /// original one does.
    #[test]
    fn a_cloned_object_graph_releases_every_allocation() {
        let (table, animal, dog, _greets) = hierarchy();
        let before = counting_alloc::live_bytes();
        {
            #[expect(unsafe_code, reason = "the table outlives every object below")]
            unsafe {
                let shared = NvsObj::new(table.desc(animal));
                shared.set_field(0, Value::text("shared"));
                let original = NvsObj::new(table.desc(dog));
                original.set_field(0, Value::object(shared.clone()));
                original.set_field(1, Value::text("name"));
                drop(shared);

                let raw = original.into_raw();
                let copy = NvsObj::from_raw(nvs_object_clone(raw));
                drop(copy);
                drop(NvsObj::from_raw(raw));
            }
        }
        assert_eq!(
            counting_alloc::live_bytes(),
            before,
            "a cloned object graph left allocations behind"
        );
    }

    #[test]
    fn an_acyclic_object_graph_releases_every_allocation() {
        // The runtime's leak guard. A refcount protocol
        // written by hand is exactly where a leak hides, so this measures the
        // allocator rather than trusting a refcount to have reached zero: the
        // process's live byte count must return to what it was before the
        // graph existed.
        let (table, animal, dog, _greets) = hierarchy();

        let before = counting_alloc::live_bytes();
        {
            #[expect(unsafe_code, reason = "the table outlives every object below")]
            unsafe {
                // A chain 512 deep, each node also owning a string, plus one
                // node referenced twice so a shared subgraph is covered too.
                let shared = NvsObj::new(table.desc(animal));
                shared.set_field(0, Value::text("shared"));

                let mut head = NvsObj::new(table.desc(dog));
                head.set_field(0, Value::object(shared.clone()));
                head.set_field(1, Value::text("node 0"));
                for depth in 1..512 {
                    let next = NvsObj::new(table.desc(dog));
                    next.set_field(0, Value::object(head));
                    next.set_field(1, Value::text(&format!("node {depth}")));
                    head = next;
                }
                drop(shared);
                drop(head);
            }
        }
        assert_eq!(
            counting_alloc::live_bytes(),
            before,
            "the object graph left allocations behind"
        );
    }

    #[test]
    fn a_deep_chain_is_freed_without_recursing() {
        // 200_000 links: deep enough that a recursive release would overflow
        // the stack on every platform CI runs on. Passing is the whole claim.
        // Miri has no real stack to overflow and checks the release loop's
        // memory accesses instead. Three links reach every step of that loop:
        // the head is taken apart from a local, the second link's push
        // allocates the worklist, and the third is pushed into the room a pop
        // left.
        let links = if cfg!(miri) { 3 } else { 200_000 };
        let mut table = ClassTable::new();
        let link = table.define("Link", &["next"], &[]);
        #[expect(unsafe_code, reason = "the table outlives every object below")]
        unsafe {
            let mut head = NvsObj::new(table.desc(link));
            for _ in 1..links {
                let next = NvsObj::new(table.desc(link));
                next.set_field(0, Value::object(head));
                head = next;
            }
            drop(head);
        }
    }

    /// An object whose slots hold no refcounted value costs exactly one
    /// allocation to create and free. [`crate::release`]'s worklist is a `Vec`
    /// that allocates on its first push, and such an object never pushes — the
    /// shape every class whose properties are scalars has, which is why the
    /// count is measured rather than argued.
    // covers: lang:classes/declaring-a-class
    #[test]
    fn creating_and_freeing_a_leaf_object_allocates_once() {
        let mut table = ClassTable::new();
        let point = table.define("Point", &["x", "y"], &[]);

        let before = counting_alloc::allocated_bytes();
        #[expect(unsafe_code, reason = "the table outlives the object below")]
        unsafe {
            let object = NvsObj::new(table.desc(point));
            object.set_field(0, Value::int(1));
            object.set_field(1, Value::int(2));
            drop(object);
        }
        assert_eq!(
            counting_alloc::allocated_bytes() - before,
            obj_layout(2).size(),
            "creating and freeing a leaf object allocated more than the object"
        );
    }

    #[test]
    fn a_debug_rendering_names_the_class() {
        let (table, animal, _dog, _greets) = hierarchy();
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let object = unsafe { NvsObj::new(table.desc(animal)) };
        let rendered = format!("{object:?}");
        assert!(rendered.contains("Animal"), "{rendered}");
        assert!(rendered.contains("refcount: 1"), "{rendered}");
    }

    /// `rule:types/erased-member-access`'s name-keyed fetch: the hint is tried first and is right
    /// where the receiver's shape is the value's own, wrong through a widened
    /// view — and a name the class does not carry answers `None`, which is
    /// what `nvs_object_slot_get` turns into a catchable throw.
    #[test]
    fn a_field_is_found_by_name_whether_or_not_the_hint_is_right() {
        let mut table = ClassTable::new();
        let id = table.define("Shape", &["x", "y"], &[]);
        #[expect(unsafe_code, reason = "the table outlives this borrow")]
        let desc = unsafe { &*table.desc(id) };

        assert_eq!(desc.field_slot("y", 1), Some(1));
        // A `{ y: int }` view puts `y` at slot 0; the scan corrects it.
        assert_eq!(desc.field_slot("y", 0), Some(1));
        // A hint past the end is not an index error.
        assert_eq!(desc.field_slot("x", 9), Some(0));
        assert_eq!(desc.field_slot("z", 0), None);
    }

    /// `nvs_object_slot_probe` answers `true` in exactly the cases the
    /// throwing read hands a value back, which is what lets
    /// `rule:types/type-test`'s shape walk guard a read it then knows cannot
    /// throw. Asserted as an **agreement** over every state a name can be in
    /// rather than case by case, so a probe that grew a rule of its own fails
    /// here while still looking right on each line.
    #[test]
    fn the_slot_probe_answers_true_in_exactly_the_cases_the_read_does_not_throw() {
        let mut table = ClassTable::new();
        let id = table.define("Point", &["x", "y", "z"], &[]);
        // `z` is private, which an erased read does not reach.
        table.set_public_fields(id, vec![true, true, false]);
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let object = unsafe { NvsObj::new(table.desc(id)) };
        object.set_field(0, Value::int(3));
        object.set_field(2, Value::int(4));
        // The state an absent optional shape field and an unwritten `lateinit`
        // property both reach, and the one a fresh object's `null` is not.
        object.set_field(1, Value::unset());
        let receiver = Value::object(object.clone());
        // The read takes one so that a hooked property can run its `get`; no
        // class here declares a hook, so it is never the context a call is made
        // on.
        let mut ctx = Ctx::new(crate::OutputSink::Buffer(Vec::new()));

        // Present, present through a hint that misses, unwritten, private, a
        // name the class does not carry, and a receiver holding no object at all.
        let subjects = [
            (receiver, "x", 0_usize),
            (receiver, "x", 9),
            (receiver, "y", 1),
            (receiver, "z", 2),
            (receiver, "nope", 0),
            (Value::int(7), "x", 0),
        ];
        for (subject, name, hint) in subjects {
            #[expect(
                unsafe_code,
                reason = "the receiver and the name both outlive the call, which \
                          is the probe's whole contract"
            )]
            let probed = unsafe {
                nvs_object_slot_probe(&raw const subject, name.as_ptr(), name.len(), hint)
            };
            let read = read_erased_property_hinted(
                &mut ctx,
                subject,
                name,
                hint,
                AbsentField::Throws,
                Reach::Public,
            );
            assert_eq!(
                probed,
                read.is_ok(),
                "the probe and the read disagree about `{name}` at hint {hint}"
            );
            if let Ok(read) = read {
                #[expect(unsafe_code, reason = "an erased read gives an owned reference")]
                unsafe {
                    read.release();
                }
            }
        }
        #[expect(unsafe_code, reason = "this frame made the receiver's reference")]
        unsafe {
            receiver.release();
        }
    }

    #[test]
    fn an_object_that_dies_by_refcount_leaves_the_live_list() {
        // Item 36's whole claim: the list is maintained at *both* ends, so an
        // object that the refcounts already freed is not still on it waiting
        // for a sweep to free it a second time.
        let (table, animal, _dog, _greets) = hierarchy();
        let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        assert_eq!(ctx.live_objects(), 0);
        {
            #[expect(unsafe_code, reason = "the table outlives the object")]
            let object = unsafe { NvsObj::new(table.desc(animal)) };
            assert_eq!(ctx.live_objects(), 1);
            drop(object);
        }
        assert_eq!(ctx.live_objects(), 0);
        drop(current);
    }

    #[test]
    fn an_adopted_object_moves_to_the_destinations_live_list() {
        // Item 36's crossing: the walk adopts at refcount 1, and adopting is
        // the allocation changing owners — so the object leaves the source's
        // list and joins the destination's. Left behind, the source's teardown
        // sweep would meet an object the destination is holding.
        let (table, animal, _dog, _greets) = hierarchy();
        let mut source = Ctx::new(crate::ctx::OutputSink::Sink);
        let mut destination = Ctx::new(crate::ctx::OutputSink::Sink);

        let inside = crate::ctx::CurrentCtx::install(&mut source);
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let object = unsafe { NvsObj::new(table.desc(animal)) };
        let value = Value::object(object);
        assert_eq!(source.live_objects(), 1);
        drop(inside);

        // The shape `nvs_host`'s `finish` is in: the copy runs while the
        // *receiving* context is the one installed.
        let across = crate::ctx::CurrentCtx::install(&mut destination);
        let into = crate::graph::Receiving::over(Some(&table), None);
        let crossed = crate::graph::copy_graph_to(value, &into).expect("an `Animal` crosses");
        assert_eq!(
            source.live_objects(),
            0,
            "the adopted object stayed on the source's list"
        );
        assert_eq!(destination.live_objects(), 1);
        // The same allocation, which is what makes this a move rather than a
        // copy that happens to be on the right list.
        assert_eq!(crossed.obj_ptr(), value.obj_ptr());
        #[expect(
            unsafe_code,
            reason = "the crossing answered the one reference to this \
                      allocation, and this is it being given up"
        )]
        unsafe {
            crate::release::release_value(crossed);
        }
        drop(across);
    }

    #[test]
    #[cfg(debug_assertions)]
    fn dismantling_through_a_foreign_context_panics_in_debug() {
        // The stamp from the other side: an object linked on one context's
        // list while claiming to belong to another is one that a second relink
        // site moved half-way, and the foreign context's sweep is then free to
        // dismantle it under its holder. The drift is written by hand here
        // because no code in the crate can produce it — `LiveList::link`
        // writes the stamp and the links in one statement, which is the whole
        // design — and a release build would take the corruption silently, so
        // the guard is debug-only, as every `cargo test` run and the WSL
        // valgrind leg are.
        // Two lists and no context, so that the unwind out of the panic below
        // meets nothing that would assert a second time — a panic during a
        // panic aborts, and the abort would say none of this.
        //
        // The panic leaves `object` at a count of zero, still linked and not
        // freed, so the test catches it, puts the stamp back, gives the object
        // its reference again and releases it. LeakSanitizer reports the
        // allocation otherwise.
        let (table, animal, _dog, _greets) = hierarchy();
        let owner = LiveList::default();
        let elsewhere = LiveList::default();
        #[expect(unsafe_code, reason = "the table outlives the objects")]
        let (behind, object) = unsafe {
            (
                NvsObj::new(table.desc(animal)),
                NvsObj::new(table.desc(animal)),
            )
        };
        #[expect(
            unsafe_code,
            reason = "both objects are fresh and on no list, and the stamp \
                      written last is the drift this guard exists for: moved \
                      while the links stay where they are"
        )]
        unsafe {
            owner.link(behind.ptr.as_ptr());
            owner.link(object.ptr.as_ptr());
            (*object.ptr.as_ptr())
                .owner
                .set(std::ptr::from_ref(&elsewhere));
        }
        let ptr = object.ptr.as_ptr();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(object)))
            .expect_err("dismantling an object stamped with another list panics");
        let message = caught
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| caught.downcast_ref::<&str>().copied())
            .unwrap_or_default();
        assert!(message.contains("stamped with"), "{message}");
        #[expect(
            unsafe_code,
            reason = "the panic left the allocation linked and unfreed at a count \
                      of zero, and this is the one reference to it"
        )]
        unsafe {
            (*ptr).owner.set(std::ptr::from_ref(&owner));
            bump(ptr);
            release_graph(ptr);
        }
        drop(behind);
    }

    #[test]
    fn a_cyclic_object_graph_is_reclaimed_when_its_context_drops() {
        // Measured by the allocator, the way `crate::array`'s acyclic guard
        // is, and for a sharper reason: here no reference count ever reaches
        // zero, so agreeing with itself is exactly what the bookkeeping does
        // while the memory stays out.
        let (table, animal, dog, _greets) = hierarchy();
        // A context built and dropped before the baseline is taken, because
        // the first one on a thread warms per-thread state the counter sees
        // and nothing frees — measuring from a cold thread would charge that
        // to the sweep.
        drop(Ctx::new(crate::ctx::OutputSink::Sink));
        let before = counting_alloc::live_bytes();
        {
            let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
            let current = crate::ctx::CurrentCtx::install(&mut ctx);
            for _ in 0..64 {
                #[expect(unsafe_code, reason = "the table outlives the objects")]
                unsafe {
                    let left = NvsObj::new(table.desc(animal));
                    let right = NvsObj::new(table.desc(dog));
                    left.set_field(0, Value::object(right.clone()));
                    right.set_field(0, Value::object(left.clone()));
                }
            }
            // Nothing was freed on the way: both handles went out of scope
            // holding each other at one.
            assert_eq!(ctx.live_objects(), 128);
            drop(current);
        }
        assert_eq!(counting_alloc::live_bytes(), before);
    }

    #[test]
    fn a_swept_cycles_native_teardown_runs() {
        // The difference between dismantling a cycle and abandoning the pages
        // it sat on: a swept member's own fields go through `crate::release`,
        // so what it was holding is released rather than leaked with it. The
        // string is named from outside the cycle so that the assertion is
        // about the member's teardown rather than about the header's bytes.
        let (table, animal, dog, _greets) = hierarchy();
        let held = NvsStr::new(b"a string only the cycle holds");
        let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        #[expect(unsafe_code, reason = "the table outlives the objects")]
        unsafe {
            let left = NvsObj::new(table.desc(animal));
            let right = NvsObj::new(table.desc(dog));
            left.set_field(0, Value::object(right.clone()));
            right.set_field(0, Value::object(left.clone()));
            #[expect(
                clippy::disallowed_methods,
                reason = "the handle is built from an ASCII literal, and the test counts its references"
            )]
            right.set_field(1, Value::str(held.clone()));
        }
        assert_eq!(held.refcount(), 2);
        drop(current);
        drop(ctx);
        assert_eq!(held.refcount(), 1);
    }

    #[test]
    fn a_cycle_closed_through_an_array_element_is_swept_at_teardown() {
        // The only edge closing this ring is an *element* of `left`'s array,
        // so a tally reading field slots alone would account for neither
        // object's reference and would leave the pair — and the array under
        // them — out for the life of the process. Measured by the allocator,
        // like its acyclic sibling above, because no reference count here
        // ever reaches zero on its own.
        let (table, animal, dog, _greets) = hierarchy();
        drop(Ctx::new(crate::ctx::OutputSink::Sink));
        let before = counting_alloc::live_bytes();
        {
            let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
            let current = crate::ctx::CurrentCtx::install(&mut ctx);
            #[expect(unsafe_code, reason = "the table outlives the objects")]
            unsafe {
                let left = NvsObj::new(table.desc(animal));
                let right = NvsObj::new(table.desc(dog));
                let mut ring = NvsArray::new();
                ring.append(Value::object(right.clone()));
                left.set_field(0, Value::array(ring));
                right.set_field(0, Value::object(left.clone()));
            }
            assert_eq!(ctx.live_objects(), 2);
            drop(current);
        }
        assert_eq!(counting_alloc::live_bytes(), before);
    }

    #[test]
    fn a_cycle_closed_through_a_nested_array_is_swept_too() {
        // One level further down, which is the case the goal's standing
        // decision listed as the one a walk might not be able to prove. It
        // can: the outer array is `left`'s alone and the inner is the outer's
        // alone, so each reference on the way down is accounted for and the
        // descent is a tree rather than something needing its own cycle check.
        let (table, animal, dog, _greets) = hierarchy();
        drop(Ctx::new(crate::ctx::OutputSink::Sink));
        let before = counting_alloc::live_bytes();
        {
            let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
            let current = crate::ctx::CurrentCtx::install(&mut ctx);
            #[expect(unsafe_code, reason = "the table outlives the objects")]
            unsafe {
                let left = NvsObj::new(table.desc(animal));
                let right = NvsObj::new(table.desc(dog));
                let mut inner = NvsArray::new();
                inner.append(Value::object(right.clone()));
                let mut outer = NvsArray::new();
                outer.append(Value::array(inner));
                left.set_field(0, Value::array(outer));
                right.set_field(0, Value::object(left.clone()));
            }
            assert_eq!(ctx.live_objects(), 2);
            drop(current);
        }
        assert_eq!(counting_alloc::live_bytes(), before);
    }

    #[test]
    fn a_cycle_closed_through_an_array_two_slots_share_is_swept_too() {
        // Every owner of `ring` is inside the cycle: a slot of each object, and
        // an element of the array in another slot.
        let (table, animal, dog, _greets) = hierarchy();
        drop(Ctx::new(crate::ctx::OutputSink::Sink));
        let before = counting_alloc::live_bytes();
        {
            let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
            let current = crate::ctx::CurrentCtx::install(&mut ctx);
            #[expect(unsafe_code, reason = "the table outlives the objects")]
            unsafe {
                let left = NvsObj::new(table.desc(animal));
                let right = NvsObj::new(table.desc(dog));
                let mut ring = NvsArray::new();
                ring.append(Value::object(left.clone()));
                ring.append(Value::object(right.clone()));
                let mut outer = NvsArray::new();
                outer.append(Value::array(ring.clone()));
                right.set_field(0, Value::array(outer));
                right.set_field(1, Value::array(ring.clone()));
                left.set_field(0, Value::array(ring));
            }
            assert_eq!(ctx.live_objects(), 2);
            drop(current);
        }
        assert_eq!(counting_alloc::live_bytes(), before);
    }

    #[test]
    fn a_shared_array_somebody_else_holds_keeps_what_it_names() {
        // The direction that would be a use after free: every owner of the
        // array but one is inside the cycle, and that one is a Rust caller.
        let (table, animal, dog, _greets) = hierarchy();
        let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        #[expect(unsafe_code, reason = "the table outlives the objects")]
        let kept = unsafe {
            let left = NvsObj::new(table.desc(animal));
            let right = NvsObj::new(table.desc(dog));
            let mut ring = NvsArray::new();
            ring.append(Value::object(right.clone()));
            left.set_field(0, Value::array(ring.clone()));
            right.set_field(0, Value::object(left.clone()));
            right.set_field(1, Value::array(ring.clone()));
            ring
        };
        #[expect(unsafe_code, reason = "the context outlives every read of its list")]
        let list = unsafe { &*crate::ctx::current_live_list() };
        assert_eq!(super::collect(list, None), 0);
        assert_eq!(ctx.live_objects(), 2);
        drop(kept);
        // With room for the members and for no array, the walk cannot count
        // the owners of `ring`, and frees nothing.
        let members_only = Some(2 * super::SCRATCH_PER_MEMBER);
        assert_eq!(super::collect(list, members_only), 0);
        assert_eq!(super::collect(list, None), 2);
        assert_eq!(ctx.live_objects(), 0);
        drop(current);
    }

    #[test]
    fn an_object_held_only_by_a_live_members_array_survives_the_sweep() {
        // The direction the widening is not allowed to move anything. Nothing
        // outside the list refers to `kept` — its one reference is an element
        // of `holder`'s array — so the tally now accounts for it exactly, and
        // only the mark walk following the same edge keeps it. `holder` itself
        // is a survivor of the kind `sweep`'s docs name: a handle a Rust
        // caller still holds when the context goes down.
        //
        // The string is what the assertion reads, for
        // `a_swept_cycles_native_teardown_runs`' reason: it is named from
        // outside, so its count says whether `kept`'s own teardown ran without
        // this test reading a header the sweep may have freed.
        let (table, animal, dog, _greets) = hierarchy();
        let named = NvsStr::new(b"a string only the array's object holds");
        let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
        #[expect(unsafe_code, reason = "the table outlives the objects")]
        let holder = unsafe {
            let current = crate::ctx::CurrentCtx::install(&mut ctx);
            let holder = NvsObj::new(table.desc(animal));
            let kept = NvsObj::new(table.desc(dog));
            #[expect(
                clippy::disallowed_methods,
                reason = "the handle is built from an ASCII literal, and the test counts its references"
            )]
            kept.set_field(1, Value::str(named.clone()));
            let mut element = NvsArray::new();
            // Moved, not cloned: the array takes the handle's one reference,
            // so nothing but the element refers to `kept` from here on.
            element.append(Value::object(kept));
            holder.set_field(0, Value::array(element));
            drop(current);
            holder
        };
        assert_eq!(named.refcount(), 2);
        drop(ctx);
        assert_eq!(named.refcount(), 2);
        // And the graph is still a graph: releasing the survivor releases the
        // array, the array releases `kept`, and `kept`'s teardown runs then.
        drop(holder);
        assert_eq!(named.refcount(), 1);
    }

    #[test]
    fn a_cycle_is_reclaimed_near_the_memory_ceiling_while_the_request_runs() {
        // The collector's whole reason to exist, end to end: the allocation
        // that crossed `rule:errors/on-limit`'s ceiling raises the poll and the
        // collection together, and the poll reclaims what the refcounts could
        // not before it reads the counter — so a request whose ceiling a dead
        // cycle was holding carries on instead of stopping.
        let (table, animal, dog, _greets) = hierarchy();
        // Named from outside the ring, for `a_swept_cycles_native_teardown_runs`'
        // reason: its count is what says the members' own teardown ran, without
        // this test reading a header the walk has freed. Allocated before the
        // ceiling is armed, so the one allocation here that asks
        // `crate::budget::affords` cannot be the one refused — a refusal is
        // sticky and no collection takes it back.
        let held = NvsStr::new(b"a string only the abandoned cycle holds");
        let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
        // Just above what the request already holds, so the pair below is what
        // crosses it. Two headers and their slots are more than this slack.
        ctx.set_memory_limit(ctx.memory_used() + 64);
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        #[expect(unsafe_code, reason = "the table outlives the objects")]
        unsafe {
            let left = NvsObj::new(table.desc(animal));
            let right = NvsObj::new(table.desc(dog));
            left.set_field(0, Value::object(right.clone()));
            right.set_field(0, Value::object(left.clone()));
            #[expect(
                clippy::disallowed_methods,
                reason = "the handle is built from an ASCII literal, and the test counts its references"
            )]
            right.set_field(1, Value::str(held.clone()));
        }
        drop(current);
        // Both handles went out of scope holding each other at one, so nothing
        // outside the ring refers to either and no reference count says so.
        assert_eq!(ctx.live_objects(), 2);
        assert_eq!(held.refcount(), 2);
        assert!(
            ctx.safepoint_flags()
                .contains(crate::SafepointFlags::COLLECT),
            "the allocator asks for the collection where it crosses the ceiling"
        );
        assert!(
            ctx.memory_breach().is_some(),
            "the request is over its ceiling"
        );

        #[expect(unsafe_code, reason = "exercising the compiled-code entry point")]
        let status = unsafe { crate::nvs_safepoint(&raw mut ctx) };

        assert_eq!(
            status,
            crate::OK,
            "the collection is what leaves it running"
        );
        assert_eq!(ctx.live_objects(), 0);
        assert_eq!(held.refcount(), 1);
        assert!(ctx.pending().is_none());
        assert!(
            ctx.safepoint_flags().is_empty(),
            "a request back inside its ceiling leaves the poll with nothing standing"
        );
    }

    #[test]
    fn an_in_flight_collection_leaves_a_survivor_on_its_live_list() {
        // The one difference between the two walks, and the direction that
        // corrupts a heap if it is got wrong: `sweep` detaches what it did not
        // free because the list dies with the context, and a collection must
        // not, because the context goes on allocating into it. A survivor left
        // detached would reach its own dismantle with nothing to unlink from.
        let (table, animal, dog, _greets) = hierarchy();
        let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        #[expect(unsafe_code, reason = "the table outlives the objects")]
        let survivor = unsafe {
            let survivor = NvsObj::new(table.desc(animal));
            let left = NvsObj::new(table.desc(dog));
            let right = NvsObj::new(table.desc(dog));
            left.set_field(0, Value::object(right.clone()));
            right.set_field(0, Value::object(left.clone()));
            survivor
        };
        drop(current);
        assert_eq!(ctx.live_objects(), 3);

        ctx.request_safepoint(crate::SafepointFlags::COLLECT);
        assert!(ctx.collect_if_asked(), "the ring is reclaimed");
        assert_eq!(
            ctx.live_objects(),
            1,
            "and the survivor is still on the list"
        );

        // Which is what lets it leave by the ordinary door: the last reference
        // goes, `dismantle` unlinks it, and the list is empty without the
        // context having ended.
        drop(survivor);
        assert_eq!(ctx.live_objects(), 0);
    }

    #[test]
    fn a_table_reports_what_it_holds() {
        let mut table = ClassTable::new();
        assert!(table.is_empty());
        table.define("One", &[] as &[&str], &[]);
        assert_eq!(table.len(), 1);
        assert!(!table.is_empty());
    }

    /// The one thing `rule:security/isolate-shares-nothing` lets cross has to
    /// be able to: a compiled unit's descriptors are shared by every core, so
    /// an `Arc<ClassTable>` is what a second core resolves a request through.
    ///
    /// A compile-time assertion rather than a runtime one, because what it
    /// pins is a trait bound — if either `unsafe impl` above is removed, this
    /// stops building rather than staying green while the cache quietly
    /// becomes one per core.
    #[test]
    fn a_class_table_crosses_a_core_boundary_behind_an_arc() {
        const fn crosses<T: Send + Sync>() {}
        crosses::<ClassTable>();
        crosses::<std::sync::Arc<ClassTable>>();
        // The recipes travel with it, and are plain data — no `unsafe impl`
        // buys this one, so a `FieldDefault` growing a pointer fails here.
        crosses::<std::sync::Arc<[Option<FieldDefault>]>>();
    }

    /// The two `unsafe impl`s of [`ClassTable`] hide from the compiler what
    /// each field is. This names every field, so a new one does not compile
    /// here until its line says what it is: something that crosses threads on
    /// its own, or an address whose owner the impls' comment names. A `Cell`
    /// is neither.
    #[test]
    fn every_field_of_a_class_table_crosses_threads() {
        const fn crosses<T: Send + Sync>(_: &T) {}
        const fn classes_at(_: &[*const ClassDesc]) {}
        const fn shapes_at(_: &[*const ShapeCodec]) {}
        const fn code_at(_: *const u8) {}

        let _: fn(&ClassTable) = |table| {
            let ClassTable {
                classes,
                shape_codecs,
                enums,
                descriptions,
                code,
            } = table;
            let _: &Vec<std::sync::Arc<ClassDesc>> = classes;
            let _: &Vec<Box<ShapeCodec>> = shape_codecs;
            crosses(enums);
            // `every_field_of_a_description_crosses_threads` has its fields.
            let _: &Option<crate::descriptions::Descriptions> = descriptions;
            crosses(code);
        };
        let _: fn(&ShapeCodec) = |codec| {
            let ShapeCodec {
                fields,
                classes,
                shapes,
            } = codec;
            crosses(fields);
            classes_at(classes);
            shapes_at(shapes);
        };
        let _: fn(&MethodRow) = |row| {
            let MethodRow {
                name,
                code,
                arity,
                param_tags,
                param_names,
                param_types,
                declaring,
                public,
                protected,
                native,
                param_classes,
                param_checks,
                is_static,
                by_reference,
            } = row;
            code_at(*code);
            crosses(&(name, arity, param_tags, param_names, param_types));
            crosses(&(declaring, public, protected, native));
            crosses(&(param_classes, param_checks, is_static, by_reference));
        };
        let _: fn(&HookRow) = |row| {
            let HookRow {
                property,
                set,
                code,
            } = row;
            code_at(*code);
            crosses(&(property, set));
        };
        let _: fn(&ClassDesc) = |desc| {
            let ClassDesc {
                layout,
                conforms,
                methods,
                hooks,
                codec,
                codec_classes,
                codec_shapes,
                db_codec,
                db_codec_classes,
                ctor_arity,
                defaults,
                render,
                compare,
                format,
                unwind,
                is_callable,
                is_responder,
                holds_host_handle,
                compiler_made,
                is_core,
                is_generic,
                value_slots,
                description,
                no_instances,
                revocable,
                added_slot,
                states_slot_types,
                bytes_refusal,
                free,
                keyed_stores,
                keys_private,
                collection,
                #[cfg(debug_assertions)]
                mark,
            } = desc;
            classes_at(conforms);
            classes_at(codec_classes);
            classes_at(db_codec_classes);
            shapes_at(codec_shapes);
            for address in [render, compare, format, unwind] {
                code_at(*address);
            }
            let _: &Vec<MethodRow> = methods;
            let _: &Vec<HookRow> = hooks;
            // The class's own description, which `descriptions` keeps.
            let _: &Value = description;
            crosses(&(layout, codec, db_codec, ctor_arity, defaults));
            crosses(&(is_callable, is_responder, holds_host_handle, compiler_made));
            crosses(&(is_core, is_generic, value_slots, no_instances, revocable));
            crosses(&(added_slot, states_slot_types, bytes_refusal));
            crosses(&(free, keyed_stores, keys_private, collection));
            #[cfg(debug_assertions)]
            crosses(mark);
        };
    }

    /// `rule:enums/representation`: an enum default materializes under the
    /// enum tag, so a new object, a static slot and a decoder's absent field
    /// all start as the case. A plain `int` default keeps `Tag::Int`.
    #[test]
    fn an_enum_default_materializes_under_the_enum_tag() {
        assert_eq!(
            FieldDefault::EnumInt(0).materialize().exact_tag(),
            Some(Tag::EnumInt)
        );
        assert_eq!(
            FieldDefault::EnumUint(0).materialize().exact_tag(),
            Some(Tag::EnumUint)
        );
        assert_eq!(FieldDefault::EnumInt(-3).materialize().as_int(), Some(-3));
        assert_eq!(
            FieldDefault::Int(0).materialize().exact_tag(),
            Some(Tag::Int)
        );
    }

    // A stand-in for a compiled generator's `gen#unwind`, on the protocol
    // `nvs_ir::lower::generator::lower_generator_unwind` emits: slot 0 is the
    // state, `SUSPENDED` is a state that owes a `finally`, and running that
    // `finally` leaves the generator finished.
    const SUSPENDED: i64 = 2;
    const FINISHED: i64 = -1;

    thread_local! {
        /// Whether the fake `finally` stores its generator somewhere.
        static KEEP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        /// Where the fake `finally` stored it.
        static KEPT: std::cell::Cell<*mut ObjHeader> =
            const { std::cell::Cell::new(std::ptr::null_mut()) };
        /// How many times the fake `finally` ran.
        static FINALLY_RUNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// What slot 1, the parked local, held each time the unwind was entered.
        static LOCAL_SEEN: std::cell::RefCell<Vec<Option<Tag>>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }

    #[expect(
        unsafe_code,
        reason = "the release path hands this a live generator in argument 0"
    )]
    unsafe extern "C" fn fake_unwind(_ctx: *mut Ctx, args: *const Value, _out: *mut Value) -> i32 {
        #[expect(
            unsafe_code,
            reason = "argument 0 is the dying generator, resurrected for this call"
        )]
        unsafe {
            let generator = (*args).obj_ptr().expect("argument 0 is the generator");
            LOCAL_SEEN.with_borrow_mut(|seen| seen.push((*field_ptr(generator, 1)).tag()));
            if (*field_ptr(generator, 0)).as_int() != Some(SUSPENDED) {
                return crate::abi::OK;
            }
            FINALLY_RUNS.set(FINALLY_RUNS.get() + 1);
            field_ptr(generator, 0).replace(Value::int(FINISHED));
            if KEEP.get() {
                bump(generator);
                KEPT.set(generator);
            }
        }
        crate::abi::OK
    }

    fn generator_table() -> (ClassTable, ClassId) {
        let mut table = ClassTable::new();
        let generator = table.define("Gen", &["state", "local"], &[]);
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(
                generator,
                vec![row(
                    GENERATOR_UNWIND_METHOD,
                    (fake_unwind as *const ()).cast(),
                )],
            );
        }
        (table, generator)
    }

    #[test]
    fn a_dying_generator_its_unwind_keeps_stays_alive_and_is_freed_once() {
        let (table, generator) = generator_table();
        let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        KEEP.set(true);
        {
            #[expect(unsafe_code, reason = "the table outlives the object")]
            let dying = unsafe { NvsObj::new(table.desc(generator)) };
            dying.set_field(0, Value::int(SUSPENDED));
            // The last reference: the unwind runs and stores the generator.
            drop(dying);
        }
        KEEP.set(false);
        assert_eq!(FINALLY_RUNS.get(), 1, "the `finally` ran once");
        let kept = KEPT.replace(std::ptr::null_mut());
        assert!(!kept.is_null(), "the unwind kept the generator");
        assert_eq!(refcount(kept), 1, "the resurrection's reference is gone");
        assert_eq!(
            ctx.live_objects(),
            1,
            "the kept object is still on its list"
        );
        #[expect(unsafe_code, reason = "the unwind kept a live reference")]
        let kept = unsafe { NvsObj::from_raw(kept) };
        assert_eq!(kept.field(0).as_int(), Some(FINISHED), "it is finished");
        // The keeper's reference was the last one: no `finally` runs again.
        drop(kept);
        assert_eq!(
            FINALLY_RUNS.get(),
            1,
            "a finished generator runs no `finally`"
        );
        assert_eq!(ctx.live_objects(), 0, "and the second release freed it");
        drop(current);
    }

    #[test]
    fn a_generator_a_child_context_left_runs_no_finally_on_its_parent() {
        let (table, generator) = generator_table();
        let mut parent = Ctx::new(crate::ctx::OutputSink::Sink);
        let _running = crate::ctx::CurrentCtx::install(&mut parent);
        let mut child = Ctx::new(crate::ctx::OutputSink::Sink);
        let left = child.enter(|| {
            #[expect(unsafe_code, reason = "the table outlives the object")]
            let left = unsafe { NvsObj::new(table.desc(generator)) };
            left.set_field(0, Value::int(SUSPENDED));
            left
        });
        child.set_isolate_argument(Value::from_obj_ptr(left.into_raw()));
        drop(child);
        assert_eq!(FINALLY_RUNS.get(), 0, "no program code ran on the parent");
        assert!(
            !crate::ctx::current_live_list().is_null(),
            "the parent is current again"
        );
    }

    /// `Core\Html::later` keeps its callable on the context, and a slot that
    /// never ran is released with it.
    #[test]
    fn a_generator_in_an_unrun_later_slot_runs_no_finally_on_the_parent() {
        let (table, generator) = generator_table();
        let mut parent = Ctx::new(crate::ctx::OutputSink::Sink);
        let _running = crate::ctx::CurrentCtx::install(&mut parent);
        let mut child = Ctx::new(crate::ctx::OutputSink::Sink);
        let left = child.enter(|| {
            #[expect(unsafe_code, reason = "the table outlives the object")]
            let left = unsafe { NvsObj::new(table.desc(generator)) };
            left.set_field(0, Value::int(SUSPENDED));
            left
        });
        let _marker = child.register_later(Value::from_obj_ptr(left.into_raw()), b"", b"", None);
        drop(child);
        assert_eq!(FINALLY_RUNS.get(), 0, "no program code ran on the parent");
    }

    #[test]
    fn collecting_a_suspended_generator_in_a_cycle_runs_no_finally_against_a_nulled_local() {
        let (mut table, generator) = generator_table();
        let holder = table.define("Holder", &["gen"], &[]);
        let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        {
            #[expect(unsafe_code, reason = "the table outlives both objects")]
            let (suspended, boxed) = unsafe {
                (
                    NvsObj::new(table.desc(generator)),
                    NvsObj::new(table.desc(holder)),
                )
            };
            suspended.set_field(0, Value::int(SUSPENDED));
            // The parked local holds the holder, and the holder holds the
            // generator: a cycle no release reaches.
            boxed.set_field(0, Value::object(suspended.clone()));
            suspended.set_field(1, Value::object(boxed));
        }
        assert_eq!(ctx.live_objects(), 2);
        #[expect(unsafe_code, reason = "the installed context's list is live")]
        let freed = collect(unsafe { &*crate::ctx::current_live_list() }, None);
        assert_eq!(freed, 2, "the cycle is garbage");
        assert_eq!(
            FINALLY_RUNS.get(),
            0,
            "the walk nulls the state slot before the dismantle, so no `finally` runs"
        );
        assert_eq!(
            LOCAL_SEEN.take(),
            vec![Some(Tag::Null)],
            "the unwind was entered once, and found no freed local"
        );
        assert_eq!(ctx.live_objects(), 0);
        drop(current);
    }

    thread_local! {
        /// How many objects the walk inside [`collecting_unwind`] freed.
        static FREED_INSIDE: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
    }

    /// A `finally` that reaches a poll which collects.
    #[expect(
        unsafe_code,
        reason = "the release path runs this with the context installed, whose list is live"
    )]
    unsafe extern "C" fn collecting_unwind(
        _ctx: *mut Ctx,
        _args: *const Value,
        _out: *mut Value,
    ) -> i32 {
        #[expect(unsafe_code, reason = "the installed context's list is live")]
        FREED_INSIDE.set(collect(unsafe { &*crate::ctx::current_live_list() }, None));
        crate::abi::OK
    }

    thread_local! {
        /// The number of each generator [`numbered_unwind`] ran for, in order.
        static UNWOUND: std::cell::RefCell<Vec<i64>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// A `finally` that writes down the number in its generator's first slot.
    #[expect(
        unsafe_code,
        reason = "the release path passes the generator in argument 0, and it is live"
    )]
    unsafe extern "C" fn numbered_unwind(
        _ctx: *mut Ctx,
        args: *const Value,
        _out: *mut Value,
    ) -> i32 {
        #[expect(unsafe_code, reason = "argument 0 is a live generator of one slot")]
        let number = unsafe {
            (*args)
                .obj_ptr()
                .and_then(|ptr| (*field_ptr(ptr, 0)).as_int())
        };
        UNWOUND.with_borrow_mut(|seen| seen.push(number.unwrap_or(-1)));
        crate::abi::OK
    }

    /// An array of any length frees the objects it was the last owner of from
    /// its last entry to its first. An object with two entries is freed at the
    /// place of the later one.
    #[test]
    fn an_array_frees_its_objects_from_the_last_to_the_first() {
        let mut table = ClassTable::new();
        let generator = table.define("Gen", &["number"], &[]);
        #[expect(
            unsafe_code,
            reason = "the row's address is a function of this test that reads the slots \
                      the row declares"
        )]
        unsafe {
            table.set_methods(
                generator,
                vec![row(
                    GENERATOR_UNWIND_METHOD,
                    (numbered_unwind as *const ()).cast(),
                )],
            );
        }
        for (count, named) in [(3, false), (3, true), (40, false), (40, true)] {
            let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
            let current = crate::ctx::CurrentCtx::install(&mut ctx);
            let mut array = NvsArray::new();
            let mut first = None;
            for number in 0..count {
                #[expect(unsafe_code, reason = "the table outlives the objects")]
                let object = unsafe { NvsObj::new(table.desc(generator)) };
                object.set_field(0, Value::int(number));
                if number == 0 {
                    first = Some(object.clone());
                }
                if named {
                    let key = NvsStr::new(format!("k{number}").as_bytes());
                    array.set(key, Value::object(object));
                } else {
                    array.append(Value::object(object));
                }
            }
            array.set(
                NvsStr::new(count.to_string().as_bytes()),
                Value::object(first.expect("the loop made one")),
            );
            drop(array);
            let mut expected = vec![0];
            expected.extend((1..count).rev());
            assert_eq!(UNWOUND.take(), expected, "{count} entries, named: {named}");
            assert_eq!(ctx.live_objects(), 0);
            drop(current);
        }
    }

    /// An object waiting on the release worklist has a count of zero and is
    /// still on the live list. A collection in a `finally` that the same
    /// release runs leaves it to the worklist, with everything it reaches.
    #[test]
    fn a_collection_inside_a_release_leaves_the_objects_the_release_will_free() {
        let mut table = ClassTable::new();
        let generator = table.define("Gen", &["state"], &[]);
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(
                generator,
                vec![row(
                    GENERATOR_UNWIND_METHOD,
                    (collecting_unwind as *const ()).cast(),
                )],
            );
        }
        let holder = table.define("Holder", &["waiting", "gen"], &[]);
        let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        {
            #[expect(unsafe_code, reason = "the table outlives the objects")]
            let [outer, waiting, inner, suspended] = unsafe {
                [
                    NvsObj::new(table.desc(holder)),
                    NvsObj::new(table.desc(holder)),
                    NvsObj::new(table.desc(holder)),
                    NvsObj::new(table.desc(generator)),
                ]
            };
            waiting.set_field(0, Value::object(inner));
            // The worklist is last in, first out, so the generator is taken
            // apart while `waiting` is still queued.
            outer.set_field(0, Value::object(waiting));
            outer.set_field(1, Value::object(suspended));
            drop(outer);
        }
        assert_eq!(FREED_INSIDE.get(), 0, "the release owns the queued objects");
        assert_eq!(ctx.live_objects(), 0, "and it freed each of them");
        drop(current);
    }

    // -----------------------------------------------------------------------
    // A call by name checks each argument (`rule:types/erased-member-access`)
    // -----------------------------------------------------------------------

    /// A compiled method that takes its one parameter and returns `null`. It
    /// releases the receiver and the parameter, which the call retained for it.
    #[expect(
        unsafe_code,
        reason = "the dispatch hands this the receiver in argument 0 and the \
                  parameter in argument 1, each retained"
    )]
    unsafe extern "C" fn takes_anything(
        _ctx: *mut Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        #[expect(unsafe_code, reason = "arguments 0 and 1 and `out` are the caller's")]
        unsafe {
            (*args).release();
            (*args.add(1)).release();
            out.write(Value::null());
        }
        crate::abi::OK
    }

    /// One row of `takes_anything`, one parameter, whose tag step admits
    /// anything, so what refuses is the class or the rest of the type.
    fn typed_row(
        name: &str,
        classes: Option<Vec<String>>,
        check: Option<SlotCheck>,
        declared: &str,
    ) -> MethodRow {
        MethodRow {
            arity: 1,
            param_tags: u64::from(crate::callable::CALLABLE_PARAM_TAG_ANY),
            param_names: vec!["value".to_owned()].into(),
            param_types: vec![declared.to_owned()].into(),
            param_classes: vec![classes].into(),
            param_checks: vec![check].into(),
            ..row(name, (takes_anything as crate::NvsFn) as *const u8)
        }
    }

    /// `Spot`, `Other` and `Holder`, whose methods each take one typed
    /// parameter, installed on a fresh context the way a compiled unit is.
    fn typed_ctx() -> Ctx {
        let spot = || Some(vec!["Spot".to_owned()]);
        let mut table = ClassTable::new();
        let id = table.define("Spot", &[] as &[&str], &[]);
        table.define("Other", &[] as &[&str], &[]);
        let holder = table.define("Holder", &[] as &[&str], &[]);
        let ints = Some(SlotCheck::Array(Box::new(SlotCheck::Tag(Tag::Int))));
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(
                holder,
                vec![
                    typed_row("put", spot(), None, "Spot"),
                    typed_row("maybe", spot(), None, "?Spot"),
                    typed_row(
                        "spots",
                        None,
                        Some(SlotCheck::Array(Box::new(SlotCheck::Class(
                            "Spot".to_owned(),
                        )))),
                        "array<Spot>",
                    ),
                    typed_row("rest", None, ints, "int"),
                    typed_row(
                        "rank",
                        None,
                        Some(SlotCheck::Values(Tag::EnumInt, vec![1, 7])),
                        "Rank",
                    ),
                    MethodRow {
                        is_static: true,
                        ..typed_row("make", spot(), None, "Spot")
                    },
                    MethodRow {
                        by_reference: true,
                        ..typed_row("swap", None, None, "int")
                    },
                    typed_row(CONSTRUCTOR, spot(), None, "Spot"),
                ],
            );
        }
        let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
        ctx.set_runtime_error_class(crate::ErrorClass::new(std::sync::Arc::new(table), id));
        ctx
    }

    /// A new instance of `class`, which `ctx` holds.
    fn instance_of(ctx: &Ctx, class: &str) -> Value {
        let desc = ctx.class_desc(class).expect("the fixture declares it");
        #[expect(unsafe_code, reason = "the context keeps the table alive")]
        Value::object(unsafe { NvsObj::new(desc) })
    }

    /// An array holding `items`.
    fn array_of(items: &[Value]) -> Value {
        let mut array = NvsArray::new();
        for &item in items {
            array.append(item);
        }
        Value::array(array)
    }

    /// The message of a `LogicError`, or a panic naming what came instead.
    fn logic_message(result: Result<Value, crate::abi::Fault>) -> String {
        match result {
            Err(crate::abi::Fault::Thrown(crate::ThrownClass::Logic, message)) => {
                message.into_owned()
            }
            Err(other) => panic!("expected a `LogicError`, got {other:?}"),
            Ok(_) => panic!("expected a `LogicError`, and the call ran"),
        }
    }

    #[test]
    fn a_call_by_name_refuses_an_argument_its_parameter_does_not_admit() {
        let mut ctx = typed_ctx();
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        let ctx = &mut ctx;
        let holder = instance_of(ctx, "Holder");
        let other = instance_of(ctx, "Other");
        let spot = instance_of(ctx, "Spot");
        let wrong_element = array_of(&[Value::int(1)]);
        let wrong_rest = array_of(&[Value::int(1), Value::null()]);
        let cases = [
            (
                "put",
                other,
                "argument 1 to `Holder::put` must be of type `Spot`, an object of class `Other` given",
            ),
            (
                "maybe",
                other,
                "must be of type `?Spot`, an object of class `Other` given",
            ),
            (
                "spots",
                wrong_element,
                "must be of type `array<Spot>`, an array holding",
            ),
            (
                "rest",
                wrong_rest,
                "must be of type `int`, an array holding",
            ),
            ("rank", Value::enum_int(3), "must be of type `Rank`"),
        ];
        for (method, argument, expected) in cases {
            let message = logic_message(crate::dispatch::call_erased_method(
                ctx,
                holder,
                method,
                &[argument],
            ));
            assert!(message.contains(expected), "`{method}`: {message}");
        }
        // What the parameter admits still reaches the method.
        for (method, argument) in [
            ("put", spot),
            ("maybe", Value::null()),
            ("rest", array_of(&[Value::int(1), Value::int(2)])),
            ("rank", Value::enum_int(7)),
        ] {
            let answer = crate::dispatch::call_erased_method(ctx, holder, method, &[argument]);
            assert!(
                answer.is_ok(),
                "`{method}` refused what it admits: {answer:?}"
            );
            if method == "rest" {
                #[expect(unsafe_code, reason = "this frame made the array")]
                unsafe {
                    argument.release();
                }
            }
        }
        #[expect(unsafe_code, reason = "this frame made each of these")]
        unsafe {
            for value in [holder, other, spot, wrong_element, wrong_rest] {
                value.release();
            }
        }
        drop(current);
    }

    #[test]
    fn a_static_method_is_refused_by_name() {
        let mut ctx = typed_ctx();
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        let ctx = &mut ctx;
        let holder = instance_of(ctx, "Holder");
        let spot = instance_of(ctx, "Spot");
        let message = logic_message(crate::dispatch::call_erased_method(
            ctx,
            holder,
            "make",
            &[spot],
        ));
        assert!(message.contains("is a `static` method"), "{message}");
        #[expect(unsafe_code, reason = "this frame made both")]
        unsafe {
            holder.release();
            spot.release();
        }
        drop(current);
    }

    #[test]
    fn a_by_reference_parameter_is_refused_by_name() {
        let mut ctx = typed_ctx();
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        let ctx = &mut ctx;
        let holder = instance_of(ctx, "Holder");
        let message = logic_message(crate::dispatch::call_erased_method(
            ctx,
            holder,
            "swap",
            &[Value::int(1)],
        ));
        assert!(message.contains("takes an `inout` parameter"), "{message}");
        #[expect(unsafe_code, reason = "this frame made it")]
        unsafe {
            holder.release();
        }
        drop(current);
    }

    #[test]
    fn an_isolate_entry_refuses_an_argument_its_parameter_does_not_admit() {
        let mut ctx = typed_ctx();
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        let ctx = &mut ctx;
        let other = instance_of(ctx, "Other");
        let entry = crate::dispatch::call_static_bound(ctx, "Holder::make", &mut [other])
            .map(|answer| answer.unwrap_or_else(Value::null));
        let message = logic_message(entry);
        assert!(
            message.contains("an object of class `Other` given"),
            "{message}"
        );
        // A method that is not `static` is no entry at all.
        let entry = crate::dispatch::call_static_bound(ctx, "Holder::put", &mut [other])
            .map(|answer| answer.unwrap_or_else(Value::null));
        let message = logic_message(entry);
        assert!(message.contains("is not a `static` method"), "{message}");
        #[expect(unsafe_code, reason = "this frame made it")]
        unsafe {
            other.release();
        }
        drop(current);
    }

    #[test]
    fn a_method_chosen_by_name_is_compared_before_it_is_called() {
        let mut ctx = typed_ctx();
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        let ctx = &mut ctx;
        let holder = instance_of(ctx, "Holder");
        let other = instance_of(ctx, "Other");
        let spot = instance_of(ctx, "Spot");
        let cases: [(&str, &[Value], &str); 5] = [
            ("put", &[other], "an object of class `Other` given"),
            ("put", &[], "an instance method with 0 parameter(s)"),
            (
                "put",
                &[spot, spot],
                "an instance method with 2 parameter(s)",
            ),
            ("make", &[spot], "an instance method with 1 parameter(s)"),
            ("swap", &[Value::int(1)], "none of them may be `inout`"),
        ];
        for (method, args, expected) in cases {
            let answer = crate::dispatch::call_method(ctx, holder, method, args, "a test")
                .map(|answer| answer.unwrap_or_else(Value::null));
            let message = logic_message(answer);
            assert!(message.contains(expected), "`{method}`: {message}");
        }
        let answer = crate::dispatch::call_method(ctx, holder, "put", &[spot], "a test");
        assert!(matches!(answer, Ok(Some(_))), "{answer:?}");
        let answer = crate::dispatch::call_method(ctx, holder, "none", &[spot], "a test");
        assert!(matches!(answer, Ok(None)), "{answer:?}");
        #[expect(unsafe_code, reason = "this frame made each of these")]
        unsafe {
            for value in [holder, other, spot] {
                value.release();
            }
        }
        drop(current);
    }

    #[test]
    fn a_static_method_chosen_by_name_is_compared_before_it_is_called() {
        let mut ctx = typed_ctx();
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        let ctx = &mut ctx;
        let other = instance_of(ctx, "Other");
        let spot = instance_of(ctx, "Spot");
        let holder = ctx.class_desc("Holder").expect("the fixture declares it");
        let cases: [(&str, &[Value], &str); 3] = [
            ("make", &[other], "an object of class `Other` given"),
            ("make", &[], "a `static` method with 0 parameter(s)"),
            ("put", &[spot], "a `static` method with 1 parameter(s)"),
        ];
        for (method, args, expected) in cases {
            #[expect(unsafe_code, reason = "the context keeps the table alive")]
            let answer = unsafe { crate::dispatch::call_static_on(ctx, holder, method, args) }
                .map(|answer| answer.unwrap_or_else(Value::null));
            let message = logic_message(answer);
            assert!(message.contains(expected), "`{method}`: {message}");
        }
        #[expect(unsafe_code, reason = "the context keeps the table alive")]
        let answer = unsafe { crate::dispatch::call_static_on(ctx, holder, "make", &[spot]) };
        assert!(matches!(answer, Ok(Some(_))), "{answer:?}");
        #[expect(unsafe_code, reason = "this frame made both")]
        unsafe {
            other.release();
            spot.release();
        }
        drop(current);
    }

    #[test]
    fn construct_checks_its_arguments_as_call_does() {
        let mut ctx = typed_ctx();
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        let ctx = &mut ctx;
        let other = instance_of(ctx, "Other");
        let holder = ctx.class_desc("Holder").expect("the fixture declares it");
        #[expect(unsafe_code, reason = "the context keeps the table alive")]
        let built = unsafe { crate::dispatch::construct_erased_from(ctx, holder, &[other], None) };
        let message = logic_message(built);
        assert!(
            message.contains("argument 1 to `Holder::constructor` must be of type `Spot`"),
            "{message}"
        );
        #[expect(unsafe_code, reason = "this frame made it")]
        unsafe {
            other.release();
        }
        // The refused construction released the instance it allocated.
        assert_eq!(ctx.live_objects(), 0);
        drop(current);
    }

    thread_local! {
        /// How many times [`counting_hook`] ran on this thread.
        static HOOK_RUNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// A compiled `set` hook that counts its runs and releases the receiver
    /// and the value the call retained for it.
    #[expect(
        unsafe_code,
        reason = "the call hands this the receiver and the value, each retained"
    )]
    unsafe extern "C" fn counting_hook(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        HOOK_RUNS.set(HOOK_RUNS.get() + 1);
        #[expect(unsafe_code, reason = "arguments 0 and 1 and `out` are the caller's")]
        unsafe {
            (*args).release();
            (*args.add(1)).release();
            out.write(Value::null());
        }
        crate::abi::OK
    }

    /// `Spot`, `Other` and `Gate`, whose public `spot` property of type `Spot`
    /// has a `set` hook, installed on a fresh context.
    fn hooked_ctx() -> Ctx {
        let mut table = ClassTable::new();
        let id = table.define("Spot", &[] as &[&str], &[]);
        table.define("Other", &[] as &[&str], &[]);
        let gate = table.define("Gate", &["spot"], &[]);
        table.set_public_fields(gate, vec![true]);
        table.set_field_types(gate, vec!["Spot".to_owned()]);
        table.set_field_tags(gate, vec![Some(Tag::Object)]);
        table.set_field_classes(gate, vec![Some(vec!["Spot".to_owned()])]);
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_hooks(
                gate,
                vec![HookRow {
                    property: "spot".to_owned(),
                    set: true,
                    code: (counting_hook as crate::NvsFn) as *const u8,
                }],
            );
        }
        let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
        ctx.set_runtime_error_class(crate::ErrorClass::new(std::sync::Arc::new(table), id));
        ctx
    }

    /// `leaf` inside `levels` arrays, each with `copies` references to the one
    /// inside it.
    fn nested(levels: usize, copies: usize, leaf: Value) -> Value {
        let mut value = leaf;
        for _ in 0..levels {
            let mut outer = crate::NvsArray::new();
            for key in 0..copies {
                if key > 0 {
                    #[expect(unsafe_code, reason = "each entry owns one reference")]
                    unsafe {
                        value.retain();
                    }
                }
                outer.set(crate::NvsStr::new(key.to_string().as_bytes()), value);
            }
            value = Value::array(outer);
        }
        value
    }

    /// Releases each of `values`, which the test made.
    fn release_each(values: &[Value]) {
        for value in values {
            #[expect(
                unsafe_code,
                reason = "the test made each of these and gives it up once"
            )]
            unsafe {
                value.release();
            }
        }
    }

    /// Two arrays nested far past what a stack has room for are compared to
    /// their last level, and the message for a difference there stays short.
    #[test]
    #[cfg_attr(miri, ignore = "compares 100,000 levels")]
    fn a_shape_nested_without_end_is_compared_on_a_small_stack() {
        std::thread::Builder::new()
            .stack_size(256 << 10)
            .spawn(|| {
                let ctx = Ctx::new(crate::ctx::OutputSink::Sink);
                let held = nested(100_000, 1, Value::int(1));
                let same = nested(100_000, 1, Value::int(2));
                let other = nested(100_000, 1, Value::null());
                assert_eq!(same_shape(&ctx, held, same).expect("no deadline"), Ok(()));
                let refused = same_shape(&ctx, held, other).expect("no deadline");
                let message = refused.expect_err("`null` is no `int`");
                assert!(message.starts_with("an array holding "), "{message}");
                assert!(message.len() < 300, "{message}");
                release_each(&[held, same, other]);
            })
            .expect("a thread")
            .join()
            .expect("no stack overflow");
    }

    /// An array held twice at each of 60 levels has 2^60 paths, so only the
    /// deadline ends the comparison.
    #[test]
    fn a_shape_comparison_stops_at_an_expired_deadline() {
        let ctx = Ctx::new(crate::ctx::OutputSink::Sink);
        ctx.expire_deadline();
        let held = nested(60, 2, Value::int(1));
        let same = nested(60, 2, Value::int(2));
        assert!(same_shape(&ctx, held, same).is_err());
        release_each(&[held, same]);
    }

    /// The most bytes a comparison of `held` with `written` takes past its
    /// memory limit, over limits from 64 KiB to 2 MiB. The two values are the
    /// test's own and count against no limit.
    fn most_a_comparison_takes_past_the_limit(held: Value, written: Value) -> usize {
        let mut most = 0;
        for limit in (0..6).map(|step| (64 << 10) << step) {
            let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
            ctx.set_memory_limit(limit);
            let compared = same_shape(&ctx, held, written);
            assert!(
                matches!(compared, Err(Fault::Fatal(_))),
                "a limit of {limit} bytes refused nothing"
            );
            most = most.max(ctx.memory_peak().saturating_sub(limit));
        }
        most
    }

    /// Each object of a list is one pair more in the table of the comparison.
    #[test]
    #[cfg_attr(miri, ignore = "compares 100,000 objects")]
    fn the_pairs_of_a_shape_comparison_stop_at_the_memory_limit() {
        let mut table = ClassTable::new();
        let id = table.define("$shape{n}", &["n"], &[]);
        let list = |count: usize| {
            let mut array = crate::NvsArray::new();
            for _ in 0..count {
                #[expect(unsafe_code, reason = "the table outlives the objects")]
                let object = unsafe { NvsObj::new(table.desc(id)) };
                object.set_field(0, Value::int(1));
                array.append(Value::object(object));
            }
            Value::array(array)
        };
        let (held, written) = (list(1), list(100_000));
        let most = most_a_comparison_takes_past_the_limit(held, written);
        release_each(&[held, written]);
        assert!(most < 16 << 10, "{most} bytes past the limit");
    }

    /// Each array inside an array is one open level more.
    #[test]
    #[cfg_attr(miri, ignore = "compares 100,000 levels")]
    fn the_levels_of_a_shape_comparison_stop_at_the_memory_limit() {
        let held = nested(100_000, 1, Value::int(1));
        let written = nested(100_000, 1, Value::int(2));
        let most = most_a_comparison_takes_past_the_limit(held, written);
        release_each(&[held, written]);
        assert!(most < 16 << 10, "{most} bytes past the limit");
    }

    /// An element fits where a later element of the current value has its
    /// shape, and a refused element is named.
    #[test]
    fn an_element_fits_any_element_of_the_current_value() {
        let ctx = Ctx::new(crate::ctx::OutputSink::Sink);
        let list = |items: &[Value]| {
            let mut array = crate::NvsArray::new();
            for (key, item) in items.iter().enumerate() {
                array.set(crate::NvsStr::new(key.to_string().as_bytes()), *item);
            }
            Value::array(array)
        };
        let held = list(&[
            Value::null(),
            list(&[Value::null()]),
            list(&[Value::int(1)]),
        ]);
        let fits = list(&[list(&[Value::int(2), Value::int(3)]), Value::null()]);
        let mixed = list(&[list(&[Value::int(2), Value::null()])]);
        assert_eq!(same_shape(&ctx, held, fits).expect("no deadline"), Ok(()));
        assert!(same_shape(&ctx, held, mixed).expect("no deadline").is_err());
        release_each(&[held, fits, mixed]);
    }

    #[test]
    fn a_hooked_property_write_is_checked_before_its_hook_runs() {
        let mut ctx = hooked_ctx();
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        let ctx = &mut ctx;
        HOOK_RUNS.set(0);
        let gate = instance_of(ctx, "Gate");
        let other = instance_of(ctx, "Other");
        let spot = instance_of(ctx, "Spot");
        for wrong in [other, Value::int(42), Value::null()] {
            let written = write_erased_property(ctx, gate, "spot", 0, true, wrong);
            assert!(written.is_err(), "the hook took {wrong:?}");
        }
        assert_eq!(HOOK_RUNS.get(), 0, "no refused value reached the hook");
        let written = write_erased_property(ctx, gate, "spot", 0, true, spot);
        assert!(written.is_ok(), "the hook refused a `Spot`: {written:?}");
        assert_eq!(HOOK_RUNS.get(), 1, "the admitted value reached the hook");
        #[expect(unsafe_code, reason = "this frame made each of these")]
        unsafe {
            for value in [gate, other, spot] {
                value.release();
            }
        }
        drop(current);
    }

    #[test]
    fn a_bare_callable_call_checks_what_its_parameter_declares() {
        let mut table = ClassTable::new();
        let id = table.define("Spot", &[] as &[&str], &[]);
        table.define("Other", &[] as &[&str], &[]);
        let callable = table.define("{fn}", &["arity", "params"], &[]);
        table.set_callable(callable);
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(
                callable,
                vec![typed_row(
                    crate::callable::CALLABLE_INVOKE,
                    Some(vec!["Spot".to_owned()]),
                    None,
                    "Spot",
                )],
            );
        }
        let mut ctx = Ctx::new(crate::ctx::OutputSink::Sink);
        ctx.set_runtime_error_class(crate::ErrorClass::new(std::sync::Arc::new(table), id));
        let current = crate::ctx::CurrentCtx::install(&mut ctx);
        let ctx = &mut ctx;
        let function = instance_of(ctx, "{fn}");
        let ptr = function.obj_ptr().expect("an object");
        #[expect(
            unsafe_code,
            reason = "this frame made the object, and both slots exist"
        )]
        unsafe {
            field_ptr(ptr, crate::callable::CALLABLE_ARITY_SLOT).write(Value::int(1));
            field_ptr(ptr, crate::callable::CALLABLE_PARAM_TAGS_SLOT).write(Value::int(i64::from(
                crate::callable::CALLABLE_PARAM_TAG_ANY,
            )));
        }
        let other = instance_of(ctx, "Other");
        let spot = instance_of(ctx, "Spot");
        let message = logic_message(crate::call_callable(ctx, function, &[other]));
        assert!(
            message.contains("must be of type `Spot`, an object of class `Other` given"),
            "{message}"
        );
        let answer = crate::call_callable(ctx, function, &[spot]);
        assert!(answer.is_ok(), "the callable refused a `Spot`: {answer:?}");
        #[expect(unsafe_code, reason = "this frame made each of these")]
        unsafe {
            for value in [function, other, spot] {
                value.release();
            }
        }
        drop(current);
    }

    /// How one door answers a class: made or crossed, refused because of
    /// what the class is, or refused for another reason.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Answer {
        Yes,
        Kind,
        NoInstances,
        Secret,
    }

    fn answer(refusal: Option<Refusal>) -> Answer {
        match refusal {
            None => Answer::Yes,
            Some(Refusal::Kind(_)) => Answer::Kind,
            Some(Refusal::NoInstances(_)) => Answer::NoInstances,
            Some(Refusal::Secret(_)) => Answer::Secret,
        }
    }

    #[test]
    fn every_class_kind_gets_the_tables_answer_at_each_door() {
        use Answer::{Kind, NoInstances, Secret, Yes};
        let mut table = ClassTable::new();
        table.define("Plain", &["x"], &[]);
        table.define(r"Core\Db\DbError", &["x"], &[]);
        let wallet = table.define("Wallet", &["x"], &[]);
        table.set_secret_fields(wallet, vec![true]);
        let shape = table.define("Shape", &[] as &[&str], &[]);
        table.set_no_instances(shape);
        table.define("$shape{n}", &["n"], &[]);
        let callable = table.define("Script$fn0", &["x"], &[]);
        table.set_callable(callable);
        table.define("Task$gen", &["x"], &[]);
        table.define("$callable", &[] as &[&str], &[]);
        let file = table.define(r"Core\IO\File", &["x"], &[]);
        table.set_host_handle(file);
        table.set_core(file);
        let uri = table.define(r"Core\Uri", &["x"], &[]);
        table.set_core(uri);
        table.set_slot_types(
            uri,
            vec![SlotType {
                tag: Some(Tag::Str),
                classes: None,
                check: None,
                spelled: "string".to_owned(),
            }],
        );
        let rows_class = table.define(r"Core\Db\Rows", &["x"], &[]);
        table.set_core(rows_class);
        // The class, then the answer at `decode`, at a live crossing and at
        // `construct`. `forClass` answers `null` exactly where `construct`
        // answers `Kind`.
        let rows = [
            ("Plain", Yes, Yes, Yes),
            (r"Core\Db\DbError", Yes, Yes, Yes),
            ("Wallet", Secret, Secret, Yes),
            ("Shape", NoInstances, NoInstances, NoInstances),
            ("$shape{n}", Yes, Yes, Kind),
            ("Script$fn0", Kind, Kind, Kind),
            ("Task$gen", Kind, Kind, Kind),
            ("$callable", Kind, Kind, Kind),
            (r"Core\IO\File", Kind, Kind, Kind),
            (r"Core\Uri", Yes, Yes, Kind),
            (r"Core\Db\Rows", Kind, Yes, Kind),
        ];
        for (name, bytes, live, construct) in rows {
            let id = table.id_of(name).expect("the table defines every row");
            #[expect(unsafe_code, reason = "the table outlives this loop")]
            let desc = unsafe { &*table.desc(id) };
            assert_eq!(answer(desc.refusal(Door::Bytes)), bytes, "{name} at decode");
            assert_eq!(
                answer(desc.refusal(Door::Copy)),
                live,
                "{name} at a live crossing"
            );
            assert_eq!(
                answer(desc.refusal(Door::Construct)),
                construct,
                "{name} at construct"
            );
            // The copy walk asks the same function and says the same sentence.
            for door in [Door::Bytes, Door::Copy] {
                assert_eq!(
                    crate::graph::refusable(desc, door)
                        .err()
                        .map(|why| why.message().to_owned()),
                    desc.refusal(door).map(Refusal::into_sentence),
                    "{name} at {door:?}"
                );
            }
        }
    }
}
