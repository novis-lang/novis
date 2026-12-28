//! `Core\Heap<T>` — the priority queue, which replaces `SplPriorityQueue`,
//! `SplMinHeap` and `SplMaxHeap`.
//!
//! # Decision: one array, kept as a binary heap
//!
//! A `Core` instance's slots hold only values Novis already holds
//! ([`crate::instance`]), so the heap is an `array<T>` in slot `entries`,
//! a list keyed `0`, `1`, … and read as the usual implicit tree: the children of
//! `i` are `2i+1` and `2i+2`. Nothing else is stored — the count is the
//! array's own, and there is no separate size to keep in step.
//!
//! `peek` answers the **smallest** element under the ordering in force, which
//! is `SplMinHeap`'s reading rather than `SplPriorityQueue`'s. Ascending is
//! what `Core\Arr::sort` already means by no argument at all, and a max-heap
//! is one comparator away — `fn ($a, $b) => $b->compareTo($a)` — while the
//! opposite default would leave a min-heap needing exactly the same wrapper.
//!
//! **A `foreach` over a heap yields `pop` order and consumes nothing** — see
//! [`sorted`], which drains a *copy* of the entries. That is the only order a
//! heap has anything to say about; the entries array's own order is an
//! implementation detail of the tree.
//!
//! **`peek` and `pop` throw on an empty heap.** The class has an `isEmpty`,
//! which is the question, and `rule:core-api/shape-rules`
//! R5 bans the `peekOrNull` twin that a `?T` return would otherwise invite.
//!
//! # Decision: two orderings, tried in one fixed order
//!
//! 1. the `comparator` given at construction, if there is one;
//! 2. otherwise the natural order [`crate::ordering::compare_values`] owns,
//!    which is every scalar row, `rule:classes/comparable`'s
//!    `Comparable::compareTo` for two objects, and a throw for anything else.
//!
//! A comparator wins because it is the more specific of the two and is written
//! at the call site that wanted it — the same precedence `Core\Arr::sort`'s
//! `{ comparator: … }` has over its own natural order.
//!
//! Step 2 reaches a `Core`-owned instance — a `Core\Time\Instant`, a
//! `Core\BigInt` — as readily as a class the program declared, and neither the
//! heap nor this module names either: the two carry their `compareTo` under
//! different calling conventions and `nvs_runtime::dispatch`'s
//! `call_compare_to` is the one place that knows which ([`crate::instance`]'s
//! § *Decision: a registered member the engine reaches by name gets a
//! descriptor field*).
//!
//! # What it spends, and what a comparator may not do
//!
//! One array per heap and one entry per element — no wrapper object per
//! element, and no allocation at all on the `push`/`pop` path beyond what the
//! array's own growth costs. Each sift step is O(log n) comparisons and one
//! swap, and holds nothing borrowed from the store across a comparison: the
//! two values being compared are retained for the duration of the call and
//! released after it, and the store is re-read afterwards. That is what makes
//! a comparator that reaches back into *this* heap memory-safe. It is still
//! not **meaningful** — the ordering it observes is a heap mid-sift — so a
//! comparator that mutates the heap it is ordering is unsupported, exactly as
//! `usort`'s is in PHP. One that takes elements out can leave a sift comparing
//! a position that is gone, and the member then throws a catchable
//! `RuntimeError` rather than ending the request.

use std::cmp::Ordering;

use nvs_runtime::revoke::{self, MembershipKind};
use nvs_runtime::{Ctx, Fault, NvsArray, ObjHeader, OwnedValue, Tag, Value};

use crate::identity_store as store;
use crate::ordering::{compare_values, sign_of};
use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreTy, ErrorDoc, MethodDoc, ParamDoc, TextOrigin,
};

/// The class's fully-qualified name, as [`CoreTy::Instance`] spells it.
pub(crate) const NAME: &str = r"Core\Heap";

/// The linker symbol `new Core\Heap<T>(...)` lowers to — see
/// [`crate::registry::CONSTRUCTORS`], which is the roster `nvs-ir` reads.
pub(crate) const NEW_SYMBOL: &str = "nvs_core_heap_new";

/// The symbol behind `Iterable<T>::iterate()`, reached by name through this
/// class's method table rather than as a registered member — see
/// [`crate::cursor`] and [`crate::instance`]'s dispatch roster.
pub(crate) const ITERATE_SYMBOL: &str = "nvs_core_heap_iterate";

/// `new Core\Heap<T>({comparator})` — the constructor
/// [`crate::registry::CONSTRUCTORS`] registers.
///
/// A positional optional parameter rather than an options bag: `rule:core-api/shape-rules` R2
/// puts a bag last for a member with *several* settings, and this class has
/// exactly one thing to say about itself: a comparator given at construction.
pub(crate) const NEW: CoreMethod = CoreMethod {
    name: "constructor",
    names: &["comparator"],
    params: &[CoreTy::Nullable(&CoreTy::CallableSig(
        &[CoreTy::Var("T"), CoreTy::Var("T")],
        &CoreTy::Int,
    ))],
    defaults: &[Const::Null],
    return_ty: CoreTy::Instance(NAME),
    text: TextOrigin::Unmarked,
    symbol: NEW_SYMBOL,
    doc: Some(&CONSTRUCTOR_DOC),
};

/// `Core\Heap`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "A priority queue. It always returns its smallest value first, and a comparison \
            function you give can choose a different order.",
};

/// `Core\Heap<T>`.
///
/// Five members, all of them instance members: a heap is reached through a
/// value, and the only static entry point is the constructor, which is not a
/// member at all ([`crate::registry::CONSTRUCTORS`]).
// rank: 310
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "push",
            names: &["value"],
            params: &[CoreTy::Var("T")],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_heap_push",
            doc: Some(&PUSH_DOC),
        },
        CoreMethod {
            name: "peek",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Var("T"),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_heap_peek",
            doc: Some(&PEEK_DOC),
        },
        CoreMethod {
            name: "pop",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Var("T"),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_heap_pop",
            doc: Some(&POP_DOC),
        },
        CoreMethod {
            name: "count",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_heap_count",
            doc: Some(&COUNT_DOC),
        },
        CoreMethod {
            name: "isEmpty",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_heap_is_empty",
            doc: Some(&IS_EMPTY_DOC),
        },
    ],
    slots: &["entries", "comparator", "revoked"],
    constants: &[],
};

/// `new Core\Heap`'s reference card — `rule:core-api/reference-card`.
const CONSTRUCTOR_DOC: MethodDoc = MethodDoc {
    short: "Builds an empty `Core\\Heap<T>`, a priority queue. It is ordered by `$comparator` when \
            one is given. Otherwise it uses `Comparable::compareTo`, or else the natural order of \
            scalars.",
    params: &[ParamDoc {
        name: "comparator",
        desc: "An optional `fn ($a, $b)` that returns a negative number, zero or a positive \
               number, like the comparator of `Core\\Arr::sort`. With `null`, the heap uses \
               `compareTo` or the natural order.",
        shape: &[],
    }],
    ret: "A new, empty heap. `peek` and `pop` return the *smallest* element in the heap's order. \
          For a max-heap, pass `fn ($a, $b) => $b->compareTo($a)`.",
    errors: &[],
};

/// `Core\Heap::push`'s reference card — `rule:core-api/reference-card`.
const PUSH_DOC: MethodDoc = MethodDoc {
    short: "Adds `$value` to the heap in O(log n). If you add the same value twice, the heap keeps \
            both.",
    params: &[ParamDoc {
        name: "value",
        desc: "The element to add.",
        shape: &[],
    }],
    ret: "Nothing. If the comparator throws an error, `push` throws the same error.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "`$value` and another element are objects of different classes, and the heap \
                   has no comparator. A class and its subclass are different classes.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The heap has no comparator, and `$value` cannot be compared with another \
                   element. Examples are an `int` and a `string`, or objects of a class without \
                   `Comparable`. The error is also thrown when the comparator returns `NaN`.",
        },
    ],
};

/// `Core\Heap::peek`'s reference card — `rule:core-api/reference-card`.
const PEEK_DOC: MethodDoc = MethodDoc {
    short: "Returns the element that `pop` would return, which is the smallest in the heap's \
            order. The element stays in the heap. An object leaves the heap when your program \
            calls its `revoke()` method, so `peek` never returns it.",
    params: &[],
    ret: "The first element. The heap does not change.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The heap is empty. Call `isEmpty` first to check.",
    }],
};

/// `Core\Heap::pop`'s reference card — `rule:core-api/reference-card`.
const POP_DOC: MethodDoc = MethodDoc {
    short: "Removes the smallest element in the heap's order and returns it, in O(log n). An \
            object leaves the heap when your program calls its `revoke()` method, so `pop` never \
            returns it.",
    params: &[],
    ret: "The smallest element. If the comparator throws an error, `pop` throws the same error.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "The heap has no comparator, and two of the other elements are objects of \
                   different classes. `pop` compares the other elements to find the next smallest \
                   one.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The heap is empty. The error is also thrown when two of the other elements have \
                   no order for another reason, or when the comparator returns `NaN`.",
        },
    ],
};

/// `Core\Heap::count`'s reference card — `rule:core-api/reference-card`.
const COUNT_DOC: MethodDoc = MethodDoc {
    short: "Counts the elements in the heap, duplicates included.",
    params: &[],
    ret: "The number of elements. An empty heap gives `0`.",
    errors: &[],
};

/// `Core\Heap::isEmpty`'s reference card — `rule:core-api/reference-card`.
const IS_EMPTY_DOC: MethodDoc = MethodDoc {
    short: "Checks whether the heap is empty. Call it before `peek` or `pop`, because they throw \
            an error on an empty heap.",
    params: &[],
    ret: "`true` for an empty heap, `false` otherwise.",
    errors: &[],
};

/// [`CLASS`]'s slots, by index.
pub(crate) const ENTRIES: usize = 0;
/// The `callable` given at construction, or `null`.
const COMPARATOR: usize = 1;
/// How many entries hold a revoked object, as an `int`. Such an entry stays in
/// place until it reaches the root, and `count` leaves it out
/// (`rule:core-api/collections-drop-revoked-objects`).
const REVOKED: usize = 2;

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::symbols`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        NEW_SYMBOL => nvs_core_heap_new::ENTRY,
        "nvs_core_heap_push" => nvs_core_heap_push::ENTRY,
        "nvs_core_heap_peek" => nvs_core_heap_peek::ENTRY,
        "nvs_core_heap_pop" => nvs_core_heap_pop::ENTRY,
        "nvs_core_heap_count" => nvs_core_heap_count::ENTRY,
        "nvs_core_heap_is_empty" => nvs_core_heap_is_empty::ENTRY,
        ITERATE_SYMBOL => nvs_core_heap_iterate::ENTRY,
        _ => return None,
    }))
}

/// The receiver of one of this class's instance members.
///
/// # Errors
///
/// [`crate::instance::receiver`]'s, unchanged.
fn heap_of(value: Value, member: &str) -> Result<*mut ObjHeader, Fault> {
    crate::instance::receiver(value, &CLASS, member)
}

/// The integer key of tree position `index`.
///
/// The entries array is only ever written at an existing position or at the
/// next one, and only ever loses its last one, so it stays a packed list and
/// [`NvsArray::get_index`] and [`NvsArray::set_index`] reach it with no key
/// string built at all.
fn at(index: usize) -> i64 {
    i64::try_from(index).expect("a heap position fits in an `int`")
}

/// Runs `f` over the decimal key of tree position `index`, rendered on the
/// stack — [`NvsArray::unset`] is the one write that takes a key's bytes, and
/// `pop` makes it once per call.
fn with_key<R>(index: usize, f: impl FnOnce(&[u8]) -> R) -> R {
    use std::io::Write as _;
    let mut buffer = [0u8; 20];
    let mut rest = &mut buffer[..];
    write!(rest, "{index}").expect("a `usize` renders in 20 digits");
    let written = 20 - rest.len();
    f(&buffer[..written])
}

/// The name a comparison's throw carries, as a constant: a label built per
/// comparison would be an allocation on every sift step.
fn label(member: &str) -> &'static str {
    match member {
        "push" => r"Core\Heap::push",
        "pop" => r"Core\Heap::pop",
        "peek" => r"Core\Heap::peek",
        nvs_runtime::sequence::ITERATE => r"Core\Heap::iterate",
        _ => NAME,
    }
}

/// How many entries the store holds, a revoked one included: the tree's size.
///
/// # Errors
///
/// [`store::borrow`]'s, unchanged.
fn len(receiver: *mut ObjHeader, member: &str) -> Result<usize, Fault> {
    Ok(store::borrow(receiver, ENTRIES, &CLASS, member)?.count())
}

/// How many entries hold a revoked object — see [`REVOKED`].
fn revoked_count(receiver: *mut ObjHeader) -> usize {
    crate::instance::slot(receiver, REVOKED)
        .as_int()
        .and_then(|count| usize::try_from(count).ok())
        .unwrap_or(0)
}

/// Writes [`REVOKED`].
fn set_revoked_count(receiver: *mut ObjHeader, count: usize) {
    let count = i64::try_from(count).unwrap_or(i64::MAX);
    crate::instance::set_slot(receiver, REVOKED, Value::int(count));
}

/// How many elements the heap holds: the entries that are not revoked.
///
/// # Errors
///
/// [`store::borrow`]'s, unchanged.
fn live_len(receiver: *mut ObjHeader, member: &str) -> Result<usize, Fault> {
    Ok(len(receiver, member)?.saturating_sub(revoked_count(receiver)))
}

/// Whether the entry at tree position `index` holds a revoked object.
fn revoked_at(receiver: *mut ObjHeader, member: &str, index: usize) -> bool {
    store::borrow(receiver, ENTRIES, &CLASS, member)
        .ok()
        .and_then(|entries| entries.get_index(at(index)))
        .is_some_and(revoke::is_revoked_value)
}

/// Which of two values sorts first when one is revoked, without calling the
/// ordering: a revoked one goes first, so it rises to the root and is dropped
/// there. `None` when neither is revoked, or when no revocable class exists.
fn revoked_first(left: Value, right: Value) -> Option<bool> {
    if !revoke::in_use() {
        return None;
    }
    match (
        revoke::is_revoked_value(left),
        revoke::is_revoked_value(right),
    ) {
        (false, false) => None,
        (left, right) => Some(left && !right),
    }
}

/// The comparator given at construction, borrowed — `null` when there is none.
fn comparator_of(receiver: *mut ObjHeader) -> Value {
    crate::instance::slot(receiver, COMPARATOR)
}

/// A comparison of the values at two tree positions, retained for the length
/// of the call and released after it.
///
/// Nothing borrowed from the store is held across the comparison itself: see
/// this module's docs for why that is the whole of what makes a re-entrant
/// comparator safe rather than merely unlikely.
///
/// # Errors
///
/// Whatever the ordering in force throws, plus [`store::borrow`]'s, plus a
/// [`Fault::thrown`] when a position is gone: the only way to reach that is a
/// comparator that took elements out of this heap during the previous
/// comparison, and the program that wrote one can catch what it caused.
fn precedes(
    ctx: &mut Ctx,
    receiver: *mut ObjHeader,
    member: &str,
    left: usize,
    right: usize,
) -> Result<bool, Fault> {
    #[expect(
        unsafe_code,
        reason = "both values are borrowed from the store, which a \
                  comparison may re-enter and empty, so each needs a \
                  reference of this frame's own for the call's length"
    )]
    let (a, b) = {
        let entries = store::borrow(receiver, ENTRIES, &CLASS, member)?;
        let (Some(a), Some(b)) = (entries.get_index(at(left)), entries.get_index(at(right))) else {
            return Err(Fault::thrown(format!(
                "{NAME}::{member}() lost positions it was ordering: the comparator took elements \
                 out of the heap it compares"
            )));
        };
        unsafe { (OwnedValue::retained(a), OwnedValue::retained(b)) }
    };
    let verdict = match revoked_first(a.get(), b.get()) {
        Some(first) => Ok(if first {
            Ordering::Less
        } else {
            Ordering::Greater
        }),
        None => compare(ctx, receiver, a.get(), b.get(), member),
    };
    drop(a);
    drop(b);
    Ok(verdict? == Ordering::Less)
}

/// Which of two values sorts first, by whichever of the three orderings this
/// module's docs list is in force.
///
/// # Errors
///
/// A [`Fault::Pending`] carrying whatever the comparator or `compareTo` threw,
/// or [`compare_values`]'s throw for a pair with no natural order.
fn compare(
    ctx: &mut Ctx,
    receiver: *mut ObjHeader,
    left: Value,
    right: Value,
    member: &str,
) -> Result<Ordering, Fault> {
    let member = label(member);
    let comparator = comparator_of(receiver);
    if comparator.tag() == Some(Tag::Object) {
        // The constructor's row declares the comparator's signature over `T`,
        // so the checker compared the type arguments of both values.
        let proven = nvs_runtime::TypeArguments::Proven;
        let verdict = nvs_runtime::call_callable_at(ctx, comparator, &[left, right], proven)?;
        #[expect(
            unsafe_code,
            reason = "a callable gives its caller one reference to its result"
        )]
        let verdict = unsafe { OwnedValue::from_raw(verdict) };
        return sign_of(verdict, member);
    }
    // An object pair is `compare_values`'s own row, not a branch here: two
    // domains reading one verdict differently is what a shared home prevents.
    compare_values(ctx, &left, &right, member)
}

/// Exchanges the values at two tree positions. Where the memory ceiling refuses
/// the copy of a shared store, nothing moves, so no entry is lost.
///
/// # Errors
///
/// [`store::edit`]'s, unchanged.
fn swap(receiver: *mut ObjHeader, member: &str, left: usize, right: usize) -> Result<(), Fault> {
    store::edit(receiver, ENTRIES, &CLASS, member, |entries| {
        entries.swap_index(at(left), at(right));
    })
}

/// Moves the element at `index` up until its parent precedes it — the half of
/// the invariant a `push` can break.
///
/// A revoked ancestor is passed over: the element is compared with, and swapped
/// with, the nearest ancestor that is not revoked. Such an ancestor's
/// descendants all follow it, so the swap keeps the order of every entry that
/// is not revoked.
fn sift_up(
    ctx: &mut Ctx,
    receiver: *mut ObjHeader,
    member: &str,
    index: usize,
) -> Result<(), Fault> {
    let mut index = index;
    let skips = revoked_count(receiver) > 0;
    while index > 0 {
        let mut parent = (index - 1) / 2;
        while skips && parent > 0 && revoked_at(receiver, member, parent) {
            parent = (parent - 1) / 2;
        }
        if skips && revoked_at(receiver, member, parent) {
            break;
        }
        if !precedes(ctx, receiver, member, index, parent)? {
            break;
        }
        swap(receiver, member, index, parent)?;
        index = parent;
    }
    Ok(())
}

/// Moves the element at `index` down until it precedes both its children —
/// the half a `pop` can break.
fn sift_down(
    ctx: &mut Ctx,
    receiver: *mut ObjHeader,
    member: &str,
    index: usize,
) -> Result<(), Fault> {
    let mut index = index;
    loop {
        // Re-read rather than carried: a comparison can re-enter this heap,
        // and a stale count is the one thing that would index past the store.
        let count = len(receiver, member)?;
        let left = index * 2 + 1;
        if left >= count {
            break;
        }
        let right = left + 1;
        let child = if right < count && precedes(ctx, receiver, member, right, left)? {
            right
        } else {
            left
        };
        if !precedes(ctx, receiver, member, child, index)? {
            break;
        }
        swap(receiver, member, index, child)?;
        index = child;
    }
    Ok(())
}

/// The value at the root, retained for the caller.
///
/// # Errors
///
/// A [`Fault::thrown`] naming the member when the heap is empty — see this
/// module's docs for why that is not a `?T`.
fn root(receiver: *mut ObjHeader, member: &str) -> Result<Value, Fault> {
    let entries = store::borrow(receiver, ENTRIES, &CLASS, member)?;
    let top = entries.get_index(0).ok_or_else(|| {
        Fault::thrown(format!(
            "{NAME}::{member}() on an empty heap; `isEmpty()` is the question that has an answer \
             for one"
        ))
    })?;
    #[expect(
        unsafe_code,
        reason = "the value is owned by the store, and a helper's result is a \
                  reference of its caller's own"
    )]
    let top = unsafe { OwnedValue::retained(top) };
    Ok(top.into_raw())
}

/// Every element in `pop` order, as a fresh list, without disturbing the heap
/// — the list [`nvs_core_heap_iterate`] hands its cursor, which nothing else
/// holds.
///
/// A *copy* of the entries is drained rather than the heap itself, because
/// `foreach` is a read: the copy starts as a valid binary heap (it is the
/// store's own array, in the store's own order), so draining it is the same
/// take-the-root-and-sift-down `pop` performs, one position at a time, over a
/// `Vec` this frame owns. The ordering in force is still the receiver's — see
/// [`compare`] — so a comparator that re-enters the heap sees the *heap*
/// unchanged, which is more than a live cursor could have promised.
///
/// # Errors
///
/// Whatever the ordering in force throws, plus [`store::borrow`]'s, and the
/// `FATAL` of the memory limit or the deadline. `pending` and `out` own what
/// they hold, so every element is released on that edge.
fn sorted(ctx: &mut Ctx, receiver: *mut ObjHeader) -> Result<NvsArray, Fault> {
    let member = nvs_runtime::sequence::ITERATE;
    let mut pending = {
        let entries = store::borrow(receiver, ENTRIES, &CLASS, member)?;
        // Room for `pending` and for `out` below, before either is made.
        let both = size_of::<OwnedValue>() + size_of::<Value>();
        nvs_runtime::affordable(entries.count().checked_mul(both), label(member))?;
        let mut pending = Vec::with_capacity(entries.count());
        for index in 0..entries.count() {
            let Some(value) = entries.get_index(at(index)) else {
                break;
            };
            #[expect(
                unsafe_code,
                reason = "the store owns the entry, and nothing runs between the \
                          read and the retain. A comparison below may change \
                          the store, and this reference keeps the entry alive then"
            )]
            pending.push(unsafe { OwnedValue::retained(value) });
        }
        pending
    };

    let mut out = NvsArray::with_capacity(pending.len());
    drain_into(ctx, receiver, member, &mut pending, &mut out)?;
    Ok(out)
}

/// Moves every element of `pending` into `out` in `pop` order, leaving
/// whatever it has not moved in `pending`.
///
/// It reads the deadline once per element, because a heap with no comparator
/// calls no program code that would. Cost: one relaxed load per element.
fn drain_into(
    ctx: &mut Ctx,
    receiver: *mut ObjHeader,
    member: &str,
    pending: &mut Vec<OwnedValue>,
    out: &mut NvsArray,
) -> Result<(), Fault> {
    // A revoked entry reaches the root as `pop` would see it, and is left out.
    let keep = |out: &mut NvsArray, value: OwnedValue| {
        if !revoke::is_revoked_value(value.get()) {
            out.append(value.into_raw());
        }
    };
    while let Some(last) = pending.pop() {
        nvs_runtime::poll_deadline(ctx, label(member))?;
        if pending.is_empty() {
            keep(out, last);
            break;
        }
        let root = std::mem::replace(&mut pending[0], last);
        keep(out, root);
        sift_down_copy(ctx, receiver, member, pending)?;
    }
    Ok(())
}

/// [`sift_down`]'s shape over a `Vec` this frame owns rather than over the
/// store — the root moves down until it precedes both its children.
fn sift_down_copy(
    ctx: &mut Ctx,
    receiver: *mut ObjHeader,
    member: &str,
    pending: &mut [OwnedValue],
) -> Result<(), Fault> {
    let mut index = 0usize;
    loop {
        let left = index * 2 + 1;
        if left >= pending.len() {
            return Ok(());
        }
        let right = left + 1;
        let child = if right < pending.len()
            && copy_precedes(
                ctx,
                receiver,
                member,
                pending[right].get(),
                pending[left].get(),
            )? {
            right
        } else {
            left
        };
        if !copy_precedes(
            ctx,
            receiver,
            member,
            pending[child].get(),
            pending[index].get(),
        )? {
            return Ok(());
        }
        pending.swap(index, child);
        index = child;
    }
}

/// Whether `left` sorts before `right` in [`sift_down_copy`], where a revoked
/// one goes first as in [`precedes`].
///
/// # Errors
///
/// [`compare`]'s, unchanged.
fn copy_precedes(
    ctx: &mut Ctx,
    receiver: *mut ObjHeader,
    member: &str,
    left: Value,
    right: Value,
) -> Result<bool, Fault> {
    match revoked_first(left, right) {
        Some(first) => Ok(first),
        None => Ok(compare(ctx, receiver, left, right, member)? == Ordering::Less),
    }
}

/// Takes the root out: the last entry takes its place and sifts down.
///
/// The caller holds a reference to the root, so the edit frees nothing and runs
/// no program code while it has the store borrowed. Where the memory ceiling
/// refuses the copy of a shared store, the root stays: an entry that left the
/// store without its [`revoke::unlink`] would let a later `revoke()` read this
/// heap after it is freed.
///
/// # Errors
///
/// [`store::edit`]'s, and whatever a comparison throws.
fn take_root(ctx: &mut Ctx, receiver: *mut ObjHeader, member: &str) -> Result<(), Fault> {
    store::edit(receiver, ENTRIES, &CLASS, member, |entries| {
        let Some(last) = entries.count().checked_sub(1) else {
            return;
        };
        if entries.swap_index(0, at(last)) {
            with_key(last, |key| entries.unset(key));
        }
    })?;
    sift_down(ctx, receiver, member, 0)
}

/// Drops each revoked entry that is at the root, so the root is an element
/// that is not revoked, or the heap is empty. `pop` and `peek` run it first.
///
/// This frame holds the entry until the removal is over. The heap may have the
/// last reference to it, and its release may then run a `finally` that pushes to
/// this heap or clones it. Inside [`take_root`]'s edit that would leave a hole in
/// the store, or free the array the edit has borrowed.
///
/// It reads the deadline once per entry, because the entries may be many and no
/// program code runs that would. Cost: one relaxed load per dropped entry.
///
/// # Errors
///
/// [`take_root`]'s, unchanged, and the `FATAL` of the deadline.
fn settle(ctx: &mut Ctx, receiver: *mut ObjHeader, member: &str) -> Result<(), Fault> {
    while revoked_count(receiver) > 0 && revoked_at(receiver, member, 0) {
        nvs_runtime::poll_deadline(ctx, label(member))?;
        #[expect(
            unsafe_code,
            reason = "`root` retained the value for this frame, which owns \
                      that one reference"
        )]
        let gone = unsafe { OwnedValue::from_raw(root(receiver, member)?) };
        set_revoked_count(receiver, revoked_count(receiver) - 1);
        take_root(ctx, receiver, member)?;
        drop(gone);
    }
    Ok(())
}

/// Calls `visit` with each entry `heap` holds, borrowed. A heap whose store is
/// gone, as in a heap being freed by the cycle collector, visits nothing.
fn each_entry(heap: Value, member: &str, mut visit: impl FnMut(*mut ObjHeader, Value)) {
    let Some(receiver) = heap.obj_ptr() else {
        return;
    };
    let Ok(entries) = store::borrow(receiver, ENTRIES, &CLASS, member) else {
        return;
    };
    for index in 0..entries.count() {
        if let Some(value) = entries.get_index(at(index)) {
            visit(receiver, value);
        }
    }
}

/// The heap's [`revoke::CollectionHooks`]. A revoked entry stays in place, and
/// the heap's count drops by one.
pub(crate) const HOOKS: revoke::CollectionHooks = revoke::CollectionHooks {
    drop_entry: |heap, _, _, _| {
        if let Some(receiver) = heap.obj_ptr() {
            set_revoked_count(receiver, revoked_count(receiver) + 1);
        }
    },
    unlink_all: |heap| {
        each_entry(heap, "release", |receiver, value| {
            revoke::unlink(value, receiver, MembershipKind::HeapEntry, Value::null());
        });
    },
    link_all: |heap| {
        each_entry(heap, "copy", |receiver, value| {
            #[expect(
                unsafe_code,
                reason = "the copy is live and its store holds this entry. `pop` \
                          and `unlink_all` unlink it"
            )]
            unsafe {
                revoke::link(value, receiver, MembershipKind::HeapEntry, Value::null());
            }
        });
    },
};

nvs_runtime::nvs_helper! {
    /// `new Core\Heap<T>(?callable $comparator = null)` — a fresh empty heap,
    /// ordered by `$comparator` when one is given.
    ///
    /// Reached as a symbol rather than as a registered `constructor` member:
    /// a `Core` class has no constructor a program could resolve, so `nvs-ir`
    /// lowers `new` on one straight to this helper ([`crate::instance`]'s
    /// module docs). Unlike `Core\ObjectMap`'s and `Core\ObjectSet`'s, this one
    /// takes an argument —
    /// `nvs_stdlib::registry::CONSTRUCTORS` is what gives the checker a
    /// signature to hold it to.
    fn nvs_core_heap_new(_ctx, args: [1]) {
        let comparator = args[0];
        match comparator.tag() {
            Some(Tag::Null | Tag::Object) => {}
            _ => {
                return Err(Fault::fatal(format!(
                    "{NAME}'s constructor expected a callable or nothing for `comparator`, got \
                     tag {}",
                    comparator.tag_byte()
                )));
            }
        }
        #[expect(
            unsafe_code,
            reason = "the argument is borrowed from the caller's frame, so the \
                      copy the new instance keeps needs a reference of its own"
        )]
        let comparator = unsafe { OwnedValue::retained(comparator) };
        Ok(crate::instance::build(
            &CLASS,
            [Value::array(NvsArray::new()), comparator.into_raw(), Value::int(0)],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Heap<T>::push(T $value): void` — adds `$value`, keeping the heap
    /// ordered.
    ///
    /// Appended at the end and sifted up, which is the O(log n) insert a
    /// priority queue exists for. A heap holds duplicates: it is a
    /// priority queue, not a set — `Core\ObjectSet` is the one that answers
    /// "already there".
    fn nvs_core_heap_push(ctx, args: [2]) {
        let receiver = heap_of(args[0], "push")?;
        let value = args[1];
        // `rule:core-api/collections-drop-revoked-objects`: a heap never
        // counts a revoked object, so pushing one does nothing.
        let tracked = revoke::in_use();
        if tracked && revoke::is_revoked_value(value) {
            return Ok(Value::null());
        }
        let position = store::edit(receiver, ENTRIES, &CLASS, "push", |entries| {
            let position = entries.count();
            #[expect(
                unsafe_code,
                reason = "the argument is borrowed from the caller's frame, so \
                          the copy the store keeps needs a reference of its own"
            )]
            let stored = unsafe { OwnedValue::retained(value) };
            entries.set_index(at(position), stored.into_raw());
            // A write the memory ceiling refused leaves the heap as it was,
            // so it links nothing.
            let landed = entries
                .get_index(at(position))
                .is_some_and(|held| held.bits() == value.bits());
            (position, landed)
        })?;
        let (position, landed) = position;
        if tracked && landed {
            #[expect(
                unsafe_code,
                reason = "the heap is live for the call and its store took the \
                          entry. `pop` and `HOOKS` unlink it"
            )]
            unsafe {
                revoke::link(value, receiver, MembershipKind::HeapEntry, Value::null());
            }
        }
        sift_up(ctx, receiver, "push", position)?;
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Heap<T>::peek(): T` — the element `pop` would answer with, left
    /// where it is.
    fn nvs_core_heap_peek(ctx, args: [1]) {
        let receiver = heap_of(args[0], "peek")?;
        settle(ctx, receiver, "peek")?;
        root(receiver, "peek")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Heap<T>::pop(): T` — removes and answers with the first element
    /// under the ordering in force.
    ///
    /// The last element takes the root's place and sifts down, which is the
    /// standard removal and the reason the store stays dense: every position
    /// from `0` to `count - 1` is occupied, so [`at`] is a total map onto the
    /// tree and the array never stops being a packed list.
    fn nvs_core_heap_pop(ctx, args: [1]) {
        let receiver = heap_of(args[0], "pop")?;
        settle(ctx, receiver, "pop")?;
        #[expect(
            unsafe_code,
            reason = "`root` retained the value for this frame, which owns \
                      that one reference"
        )]
        let top = unsafe { OwnedValue::from_raw(root(receiver, "pop")?) };
        revoke::unlink(top.get(), receiver, MembershipKind::HeapEntry, Value::null());
        match take_root(ctx, receiver, "pop") {
            Ok(()) => Ok(top.into_raw()),
            Err(fault) => {
                // The root is already out of the store, so a throw from
                // re-ordering what remains leaves this frame holding the only
                // reference to it.
                drop(top);
                Err(fault)
            }
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Heap<T>::count(): uint` — how many elements the heap holds.
    fn nvs_core_heap_count(_ctx, args: [1]) {
        let receiver = heap_of(args[0], "count")?;
        let count =
            u64::try_from(live_len(receiver, "count")?).expect("an entry count fits in a `uint`");
        Ok(Value::uint(count))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Heap<T>::isEmpty(): bool` — whether the heap holds nothing.
    ///
    /// The member `peek` and `pop` point at: they throw on an empty heap, and
    /// this is how a caller asks first.
    fn nvs_core_heap_is_empty(_ctx, args: [1]) {
        let receiver = heap_of(args[0], "isEmpty")?;
        Ok(Value::bool(live_len(receiver, "isEmpty")? == 0))
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterable<T>::iterate(): Iterator<T>` — a cursor over every element in
    /// `pop` order, leaving the heap itself untouched.
    ///
    /// Not a registered member: it is reached by name through this class's
    /// method table, so its receiver is **transferred** rather than borrowed —
    /// [`crate::cursor`]'s module docs own both halves of that, and why the
    /// order costs a copy of the entries.
    unsafe fn nvs_core_heap_iterate(ctx, args: [1]), releases receiver {
        heap_of(args[0], nvs_runtime::sequence::ITERATE)
            .and_then(|receiver| Ok(crate::cursor::over(sorted(ctx, receiver)?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use nvs_runtime::{ClassTable, NvsObj, budget, call};

    /// An entry never leaves the store while its object still has a membership
    /// of the heap. A later `revoke()` reads the heap through the membership,
    /// also after the heap is freed. Here the memory limit refuses the write
    /// that moves the last entry to the root.
    // covers: Core\Heap::pop, lang:classes/revocable-objects
    #[test]
    fn a_refused_write_takes_no_entry_out_of_the_heap() {
        let mut table = ClassTable::new();
        let post = table.define("Blog\\Post", &["", "title"], &[]);
        table.set_revocable(post);
        let made = || {
            #[expect(unsafe_code, reason = "the table outlives the object")]
            let object = unsafe { NvsObj::new(table.desc(post)) };
            Value::object(object)
        };
        let (first, last) = (made(), made());

        let heap = natural();
        let receiver = heap.obj_ptr().expect("a heap is an object");
        store::edit(receiver, ENTRIES, &CLASS, "push", |entries| {
            for (index, value) in [first, last].into_iter().enumerate() {
                #[expect(unsafe_code, reason = "the test holds each object")]
                let held = unsafe { OwnedValue::retained(value) };
                entries.set_index(at(index), held.into_raw());
            }
        })
        .expect("the heap has a store");
        (HOOKS.link_all)(heap);
        // A second holder of the store, as a copy of the heap is.
        let shared = NvsArray::clone(
            &*store::borrow(receiver, ENTRIES, &CLASS, "pop").expect("the heap has a store"),
        );

        let mut ctx = Ctx::buffered();
        ctx.set_config(crate::tests::granting("[limits]\nmemory = \"8M\"\n"));
        let room = budget::armed_ceiling() - budget::live_bytes();
        assert!(room > 0, "the request has a memory limit");
        let filler = vec![0_u8; usize::try_from(room - 8).expect("a small figure")];
        // The comparison that may follow cannot order two posts.
        let _ = take_root(&mut ctx, receiver, "pop");
        drop(filler);

        let mut held = Vec::new();
        each_entry(heap, "pop", |_, value| held.push(value.bits()));
        assert_eq!(held, [first.bits(), last.bits()], "no entry was lost");

        drop(ctx);
        drop(shared);
        release(heap);
        #[expect(unsafe_code, reason = "the test holds the object")]
        unsafe {
            revoke::revoke(
                last.obj_ptr().expect("a post is an object"),
                std::ptr::null(),
            );
        }
        release(first);
        release(last);
    }

    /// Runs `member` with `heap` as the receiver and `rest` past it.
    fn on(heap: Value, member: nvs_runtime::Helper, rest: &[Value]) -> Value {
        let mut ctx = Ctx::buffered();
        let mut args = vec![heap];
        args.extend_from_slice(rest);
        call(member, &mut ctx, &args).expect("a heap member over ints does not throw")
    }

    /// A fresh heap with no comparator, ordered naturally.
    fn natural() -> Value {
        let mut ctx = Ctx::buffered();
        call(nvs_core_heap_new::HELPER, &mut ctx, &[Value::null()])
            .expect("a fresh heap does not throw")
    }

    /// Releases a value this frame owns the only reference to.
    fn release(value: Value) {
        #[expect(
            unsafe_code,
            reason = "this frame owns the one reference the constructor, the \
                      build or the pop produced, and releasing it is what the \
                      compiled caller would do"
        )]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(value) });
    }

    /// A heap of the ints below `count`.
    fn heap_of(count: i64) -> Value {
        let heap = natural();
        let receiver = heap.obj_ptr().expect("a heap is an object");
        store::edit(receiver, ENTRIES, &CLASS, "push", |entries| {
            for value in 0..count {
                entries.append(Value::int(value));
            }
        })
        .expect("the heap has a store");
        heap
    }

    /// A `foreach` copies the entries into two lists, and both are counted
    /// against the memory limit before they are made.
    #[test]
    #[cfg_attr(miri, ignore = "it sorts 131,072 entries many times")]
    fn a_walk_of_a_large_heap_stops_at_the_memory_limit() {
        let heap = heap_of(1 << 17);
        let past = crate::tests::limit::most_past_the_limit_in(|ctx| {
            let _ = sorted(ctx, heap.obj_ptr().expect("a heap is an object"));
        });
        release(heap);
        assert!(past < 256 << 10, "bytes past the limit: {past}");
    }

    /// A `foreach` over a heap with no comparator calls no program code, so
    /// the sort reads the deadline itself.
    #[test]
    fn a_walk_of_a_heap_ends_at_the_deadline() {
        let heap = heap_of(64);
        let mut ctx = Ctx::buffered();
        ctx.expire_deadline();
        let walked = sorted(&mut ctx, heap.obj_ptr().expect("a heap is an object"));
        release(heap);
        assert!(matches!(walked, Err(Fault::Fatal(_))), "the walk went on");
    }

    /// `pop` and `peek` remove each revoked entry at the root first. That calls
    /// no program code, so the loop reads the deadline itself, and a stop leaves
    /// the count of the revoked entries right.
    // covers: Core\Heap::pop, Core\Heap::peek
    #[test]
    fn the_removal_of_revoked_entries_ends_at_the_deadline() {
        let mut table = ClassTable::new();
        let post = table.define("Blog\\Post", &["", "title"], &[]);
        table.set_revocable(post);
        #[expect(unsafe_code, reason = "the table outlives the object")]
        let object = Value::object(unsafe { NvsObj::new(table.desc(post)) });

        let heap = natural();
        let receiver = heap.obj_ptr().expect("a heap is an object");
        store::edit(receiver, ENTRIES, &CLASS, "push", |entries| {
            for _ in 0..64 {
                #[expect(unsafe_code, reason = "the test holds the object")]
                let held = unsafe { OwnedValue::retained(object) };
                entries.append(held.into_raw());
            }
        })
        .expect("the heap has a store");
        (HOOKS.link_all)(heap);
        #[expect(unsafe_code, reason = "the test holds the object")]
        unsafe {
            revoke::revoke(
                object.obj_ptr().expect("a post is an object"),
                std::ptr::null(),
            );
        }

        let mut ctx = Ctx::buffered();
        ctx.expire_deadline();
        let settled = settle(&mut ctx, receiver, "pop");
        let left = (len(receiver, "pop"), revoked_count(receiver));
        release(heap);
        release(object);
        assert!(
            matches!(settled, Err(Fault::Fatal(_))),
            "the removal went on"
        );
        assert_eq!(left.0.expect("the heap has a store"), 64);
        assert_eq!(left.1, 64);
    }

    /// Pushing in the worst order still pops in ascending order — the whole
    /// contract, pinned over a size that forces both sifts to move more than
    /// one level.
    // covers: Core\Heap::push, Core\Heap::pop, Core\Heap::isEmpty
    #[test]
    fn a_natural_heap_pops_in_ascending_order() {
        let heap = natural();
        for n in [8, 3, 9, 1, 7, 2, 6, 4, 5] {
            on(heap, nvs_core_heap_push::HELPER, &[Value::int(n)]);
        }
        assert_eq!(
            on(heap, nvs_core_heap_count::HELPER, &[]).as_uint(),
            Some(9)
        );

        let mut popped = Vec::new();
        while on(heap, nvs_core_heap_is_empty::HELPER, &[]).as_bool() == Some(false) {
            popped.push(on(heap, nvs_core_heap_pop::HELPER, &[]).as_int());
        }
        assert_eq!(
            popped,
            (1..=9).map(Some).collect::<Vec<Option<i64>>>(),
            "a heap ordered by `compare_values` answers smallest first"
        );
        release(heap);
    }

    /// `peek` leaves the heap alone, and both it and `pop` throw once there
    /// is nothing left rather than answering `null`.
    // covers: Core\Heap::peek
    #[test]
    fn peek_leaves_the_element_and_an_empty_heap_throws() {
        let heap = natural();
        on(heap, nvs_core_heap_push::HELPER, &[Value::int(4)]);
        assert_eq!(on(heap, nvs_core_heap_peek::HELPER, &[]).as_int(), Some(4));
        assert_eq!(
            on(heap, nvs_core_heap_count::HELPER, &[]).as_uint(),
            Some(1)
        );
        assert_eq!(on(heap, nvs_core_heap_pop::HELPER, &[]).as_int(), Some(4));

        let mut ctx = Ctx::buffered();
        assert!(
            call(nvs_core_heap_peek::HELPER, &mut ctx, &[heap]).is_err(),
            "`peek` on an empty heap throws"
        );
        release(heap);
    }

    /// A heap of `Core`-owned instances orders itself, with no comparator and
    /// no class in hand: `Core\Time\Instant` declares
    /// `rule:classes/comparable`'s member, so this module's step 2 reaches it
    /// through the descriptor exactly as it reaches a class the program
    /// declared ([`crate::instance`]'s § *Decision: a registered member the
    /// engine reaches by name gets a descriptor field*).
    ///
    /// The seconds are pushed in an order no sift can leave alone, and each
    /// instant is released after its push: a `Core` member **borrows** its
    /// arguments, so the reference the build produced is still this frame's.
    #[test]
    fn a_heap_of_core_instants_orders_by_compare_to_without_a_comparator() {
        let heap = natural();
        for second in [30, 10, 20, 40] {
            let instant = instant_at(second);
            on(heap, nvs_core_heap_push::HELPER, &[instant]);
            release(instant);
        }

        let mut popped = Vec::new();
        while on(heap, nvs_core_heap_is_empty::HELPER, &[]).as_bool() == Some(false) {
            let instant = on(heap, nvs_core_heap_pop::HELPER, &[]);
            popped.push(second_of(instant));
            release(instant);
        }
        assert_eq!(
            popped,
            vec![10, 20, 30, 40],
            "a `Core` instance orders by its own `compareTo`, smallest first"
        );
        release(heap);
    }

    /// A fresh `Core\Time\Instant` at `second` past the epoch, as the one
    /// reference a helper hands back.
    fn instant_at(second: i64) -> Value {
        crate::instance::build(&crate::time::INSTANT, [Value::int(second), Value::int(0)])
    }

    /// The epoch second `instant` holds, read the way every `Instant` member
    /// reads its receiver.
    fn second_of(instant: Value) -> i64 {
        crate::time::instant_of(&[instant], 0, "compareTo")
            .expect("a built instant reads back as the timestamp it was built at")
            .as_second()
    }

    /// A duplicate is held, not folded away: this is a priority queue, and
    /// `Core\ObjectSet` is the collection that answers "already there".
    // covers: Core\Heap::count
    #[test]
    fn a_heap_holds_duplicates() {
        let heap = natural();
        for n in [2, 1, 2, 1] {
            on(heap, nvs_core_heap_push::HELPER, &[Value::int(n)]);
        }
        assert_eq!(
            on(heap, nvs_core_heap_count::HELPER, &[]).as_uint(),
            Some(4)
        );
        assert_eq!(on(heap, nvs_core_heap_pop::HELPER, &[]).as_int(), Some(1));
        assert_eq!(on(heap, nvs_core_heap_pop::HELPER, &[]).as_int(), Some(1));
        assert_eq!(on(heap, nvs_core_heap_pop::HELPER, &[]).as_int(), Some(2));
        assert_eq!(on(heap, nvs_core_heap_pop::HELPER, &[]).as_int(), Some(2));
        release(heap);
    }
}
