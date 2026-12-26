//! Draining `rule:iteration/foreach-subjects`'s iterable shapes from native code.
//!
//! `Core\Arr::from`'s parameter is *whatever `foreach` accepts* —
//! `nvs_stdlib::registry::CoreTy::Iterated`, which owns why an `array<T>` is
//! one of them — and this is the one place such an argument is read. Each of
//! them arrives in one 16-byte [`Value`]: an `array<T>` as
//! [`Tag::Array`](crate::Tag::Array), an `Iterable<T>` or an `Iterator<T>` as
//! [`Tag::Object`](crate::Tag::Object). Nothing else can reach here, because the
//! checker already refused it.
//!
//! # Why the cursor is driven by name
//!
//! `iterate`, `advance` and `current` are bodiless declarations
//! (`nvs_types::iter_lib`), so no compiled function exists for a *call site* to
//! name — the class the member is handed decides, and it is a class this crate
//! knows nothing about. [`crate::object`]'s descriptor carries exactly the
//! table that answers it, and [`crate::call_callable`] already reaches a
//! callable's `invoke` through it. This is that same lookup, over a cursor's
//! names rather than a callable's one, and it is the same dispatch a `foreach`
//! over the same value performs — [`crate::dispatch`] is where it lives, since
//! more than one member asks an object something by name.
//!
//! An object answering [`ITERATE`] is driven through the cursor that returns,
//! and one that does not is the cursor. A class implementing both interfaces
//! therefore iterates from a *fresh* cursor, which is what `Iterable<T>` means
//! and what `foreach` does with the same value.
//!
//! # What it costs, and what bounds it
//!
//! One `Vec<Value>` plus one owned reference per element, held for the length
//! of the call and handed to the caller — so a member that materialises a
//! sequence holds it twice at the moment it builds its result. Handing back a
//! cursor the caller drives itself would buy that back only for a member that
//! can consume one element at a time, and `Core\Arr::from`'s whole job is to
//! materialise. `limit` is the *caller's* bound on that, and the published signature's
//! `{ limit?: uint }` is that argument.
//!
//! **`[limits] memory` is what bounds a sequence that never ends**, and [`drain`]
//! asks for it in front of every push through [`crate::abi::affordable`].
//! `counting_alloc` charges the `Vec` and every element to the request as they
//! are taken, but a native loop passes no statement boundary and calls no
//! member, so nothing between two pushes would otherwise read the balance:
//! the request would hold the host's memory rather than its own ceiling, which
//! `rule:programs/memory-priority` does not permit whatever the caller passed
//! for `limit`.
//!
//! **The ask is priced at what the push takes, which is the `Vec`'s growth and
//! not the element**: nothing while there is room, and the whole block the
//! `Vec` grows into where it is full. A `Vec` doubles, so the push that finds
//! it full takes as much again as the loop has taken so far. An ask of one
//! element is affordable right up to that push, and the push then carries the
//! request past its whole budget, `rule:errors/on-limit`'s reserve included —
//! the breach is found by the entry poll of the next `advance` the drive calls,
//! with the `Vec` still held, and the program's `Core\Fatal::onLimit` handler
//! is entered with nothing to run on: its first member call is stopped, so it
//! says nothing. Refused in front of the growth, the drain gives back what it
//! took and [`crate::run_helper`]'s failure arm runs the handler on a budget
//! that still has its reserve — the same two lines an array append refused in
//! compiled code reaches.
//! `tests/conformance/core/arr-from-over-a-sequence-with-no-end-runs-the-on-limit-handler.nvst`
//! pins the handler and the mark, beside
//! `tests/conformance/core/arr-from-over-a-sequence-with-no-end-is-stopped-by-the-memory-ceiling.nvst`,
//! which pins the stop.
//!
//! [`for_each`] is the entry for the member that *can* consume one element at
//! a time, such as `Core\IO::writeStream` — a stream reaching disk
//! (`rule:core-classes/io-write-stream`) must not hold the file it is writing. It is the same drive
//! with the `Vec` taken out, and [`drain`] is written over it, so there is one
//! cursor loop rather than a second one that could disagree about when
//! `iterate()` is called or who owns an element.

use std::mem::ManuallyDrop;

use crate::abi::Fault;
use crate::array::{ArrayHeader, NvsArray};
use crate::ctx::Ctx;
use crate::dispatch::{descriptor_of, row_fits};
use crate::value::Value;

/// `Iterable<T>`'s sole member (`rule:iteration/two-interfaces`) — a fresh cursor over the same
/// sequence. Must agree with `nvs_types::iter_lib`'s seeded spelling.
pub const ITERATE: &str = "iterate";

/// `Iterator<T>`'s "move to the next element, `false` once exhausted" member
/// (`rule:iteration/two-interfaces`).
pub const ADVANCE: &str = "advance";

/// `Iterator<T>`'s "the element [`ADVANCE`] just moved to" member
/// (`rule:iteration/two-interfaces`).
pub const CURRENT: &str = "current";

/// `KeyedIterable<K, V>`'s sole member (`rule:iteration/keyed-interfaces`) — a
/// fresh cursor over the same key and value pairs. Must agree with
/// `nvs_types::iter_lib`'s seeded spelling.
pub const ITERATE_KEYED: &str = "iterateKeyed";

/// `KeyedIterator<K, V>`'s "the key of the entry [`ADVANCE`] just moved to"
/// member (`rule:iteration/keyed-interfaces`).
pub const KEY: &str = "key";

/// Reads `sequence` — an `array<T>`, an `Iterable<T>` or an `Iterator<T>` —
/// into at most `limit` elements, in order, each an **owned** reference the
/// caller must store or release.
///
/// Keys are not returned, for the reason `Core\Arr::from` returns
/// none itself: a cursor has none (`rule:iteration/two-interfaces` gives `Iterator<T>` exactly
/// `advance` and `current`), so a member reading a sequence can only ever
/// answer with a list.
///
/// `what` names the member for a fault message and is never shown to a program
/// that is behaving.
///
/// # Errors
///
/// [`Fault::Pending`] when a driven `iterate`/`advance`/`current` throws,
/// carrying that call's own status so the exception reaches the request
/// unchanged. [`Fault::Fatal`] when `sequence` is neither an array nor an
/// object, or the object declares none of the members its interface owes —
/// both engine faults: the checker admits only `rule:iteration/foreach-subjects`'s shapes
/// here, and a class claiming one of the two interfaces owes its members by
/// `nvs_types::conformance`.
pub fn drain(
    ctx: &mut Ctx,
    sequence: Value,
    limit: Option<usize>,
    what: &str,
) -> Result<Vec<Value>, Fault> {
    let mut out = Vec::new();
    let mut collect = |value: Value| {
        // Asked in front of the push, for the reason `crate::abi::affordable`
        // gives: the balance already carries what this loop has taken, and this
        // is the only thing in the loop that reads it. A sequence with no end is
        // stopped here, at the ceiling, rather than where the host runs out.
        //
        // Priced at what the push takes. A full `Vec` takes the whole block it
        // grows into, on top of the one it holds until the move is done, and
        // the module doc owns why asking for one element in front of that push
        // leaves the limit handler nothing to run on. One with room takes
        // nothing, and the ask is made all the same: zero bytes is still a read
        // of the balance, which is what stops a drive whose elements are what
        // grew.
        let grown = (out.len() == out.capacity()).then(|| grown_capacity(out.capacity()));
        let ask = match grown {
            Some(capacity) => capacity.checked_mul(size_of::<Value>()),
            None => Some(0),
        };
        if let Err(fault) = crate::abi::affordable(ask, what) {
            #[expect(
                unsafe_code,
                reason = "`each` hands the sink an owned reference and releases \
                          nothing it has given away, so this element is this \
                          frame's on the call that refuses it"
            )]
            unsafe {
                value.release();
            }
            return Err(fault);
        }
        if let Some(capacity) = grown {
            // The growth that was just priced, taken here so that the push
            // below is never the one that chooses a size of its own.
            out.reserve_exact(capacity.saturating_sub(out.len()));
        }
        out.push(value);
        Ok(())
    };
    let result = each(ctx, sequence, limit, what, &mut collect);
    match result {
        Ok(()) => Ok(out),
        // A throw partway through leaves this frame owning every element
        // drained so far, and nothing else will ever see them.
        Err(fault) => {
            for value in out {
                #[expect(
                    unsafe_code,
                    reason = "each element is an owned reference this frame \
                              produced and has not handed anywhere"
                )]
                unsafe {
                    value.release();
                }
            }
            Err(fault)
        }
    }
}

/// How many elements [`drain`]'s `Vec` holds after growing from `capacity`.
///
/// Doubling, from the four a `Vec` of 16-byte elements starts at — the policy
/// `Vec::push` would have chosen, stated here because [`drain`] has to price
/// the growth before it happens and so cannot leave the choice to the push.
/// Saturating: a count that cannot double is one whose byte size
/// [`crate::abi::affordable`] refuses as unallocatable.
fn grown_capacity(capacity: usize) -> usize {
    capacity.saturating_mul(2).max(4)
}

/// Reads `sequence` — an `array<T>`, an `Iterable<T>` or an `Iterator<T>` —
/// one element at a time, handing each to `sink` and never holding two at
/// once.
///
/// [`drain`] without the `Vec`, for the member that consumes as it goes rather
/// than materialising: `Core\IO::writeStream` writes each chunk to the file
/// and keeps none of them, so what it holds is bounded by the largest single
/// element instead of by the length of the stream.
///
/// **`sink` is handed an owned reference and owns it from that moment**,
/// including on the call it fails — this function releases nothing it has
/// already given away. That is the same contract [`drain`] answers to, where
/// the sink is the `Vec` and the caller frees it.
///
/// There is no `limit` here for the reason there is one on [`drain`]: a sink
/// that wants to stop early stops by failing, and it is the sink — not this
/// function — that knows what bound it is enforcing.
///
/// # Errors
///
/// Whatever `sink` returns, or [`drain`]'s own two faults for the same two
/// reasons.
pub fn for_each(
    ctx: &mut Ctx,
    sequence: Value,
    what: &str,
    sink: &mut dyn FnMut(Value) -> Result<(), Fault>,
) -> Result<(), Fault> {
    each(ctx, sequence, None, what, sink)
}

/// The drive both entries share: `rule:iteration/foreach-subjects`'s shapes, split into the
/// two representations they arrive in.
fn each(
    ctx: &mut Ctx,
    sequence: Value,
    limit: Option<usize>,
    what: &str,
    sink: &mut dyn FnMut(Value) -> Result<(), Fault>,
) -> Result<(), Fault> {
    if let Some(array) = sequence.array_ptr() {
        return each_array(array, limit, sink);
    }
    if sequence.obj_ptr().is_some() {
        return each_cursor(ctx, sequence, limit, what, sink);
    }
    Err(Fault::fatal(format!(
        "internal error: {what} was handed tag {} where a sequence was expected",
        sequence.tag_byte()
    )))
}

/// The array half: every value in key order, each retained on the way out
/// because it belongs to the subject array rather than to this frame.
///
/// The caller keeps its reference to the array until this returns, which is
/// `Value`'s *Ownership* promise for a borrowed value. So a `sink` that runs
/// program code cannot free the array: the most that code gives up is another
/// reference, and a write through one copies the array first.
fn each_array(
    array: *mut ArrayHeader,
    limit: Option<usize>,
    sink: &mut dyn FnMut(Value) -> Result<(), Fault>,
) -> Result<(), Fault> {
    #[expect(
        unsafe_code,
        reason = "the caller keeps its reference to the array until this call \
                  returns, whatever `sink` runs, and the handle is never dropped"
    )]
    // `ManuallyDrop`, because `from_raw` hands back an *owning* handle and the
    // reference being read through here belongs to the caller's argument slot.
    let subject = ManuallyDrop::new(unsafe { NvsArray::from_raw(array) });

    let mut taken = 0usize;
    let mut from = 0usize;
    while limit.is_none_or(|limit| taken < limit) {
        let Some(slot) = subject.next_slot(from) else {
            break;
        };
        let value = subject
            .value_at(slot)
            .expect("next_slot only names live entries");
        #[expect(
            unsafe_code,
            reason = "the entry is live, because the subject array has a \
                      reference to it, and the copy given to `sink` needs a \
                      reference of its own"
        )]
        unsafe {
            value.retain();
        }
        sink(value)?;
        taken += 1;
        from = slot + 1;
    }
    Ok(())
}

/// The object half: `iterate()` where the value reaches `Iterable<T>`, then
/// the `advance()`/`current()` pair until it says it is exhausted.
fn each_cursor(
    ctx: &mut Ctx,
    sequence: Value,
    limit: Option<usize>,
    what: &str,
    sink: &mut dyn FnMut(Value) -> Result<(), Fault>,
) -> Result<(), Fault> {
    let cursor = match iterate_of(sequence, what)? {
        Some(iterate) => call_member(ctx, &iterate)?,
        // Not an `Iterable<T>`, so it is the cursor itself — retained so that
        // both branches leave this frame owning exactly one reference to it.
        None => {
            #[expect(
                unsafe_code,
                reason = "the caller owns a reference to this argument, so the \
                          allocation is live for the length of this call"
            )]
            unsafe {
                sequence.retain();
            }
            sequence
        }
    };

    let result = pump(ctx, cursor, limit, what, sink);
    #[expect(
        unsafe_code,
        reason = "this frame owns exactly the one reference the match above \
                  produced"
    )]
    unsafe {
        cursor.release();
    }
    result
}

/// Drives `cursor` into `sink`. Split out so [`each_cursor`] has one place to
/// release the cursor from, whichever step failed — what the sink has already
/// taken is the sink's, per [`for_each`]'s contract.
fn pump(
    ctx: &mut Ctx,
    cursor: Value,
    limit: Option<usize>,
    what: &str,
    sink: &mut dyn FnMut(Value) -> Result<(), Fault>,
) -> Result<(), Fault> {
    let advance = required_member(cursor, ADVANCE, what)?;
    let current = required_member(cursor, CURRENT, what)?;
    let mut taken = 0usize;
    while limit.is_none_or(|limit| taken < limit) {
        let more = call_member(ctx, &advance)?;
        match more.as_bool() {
            Some(true) => {}
            Some(false) => break,
            None => {
                return Err(Fault::fatal(format!(
                    "internal error: {what} drove an `{ADVANCE}` answering tag {} rather than \
                     a bool",
                    more.tag_byte()
                )));
            }
        }
        sink(call_member(ctx, &current)?)?;
        taken += 1;
    }
    Ok(())
}

/// The cursor a walk of `sequence` pulls from with [`pull`], one element per
/// call, for a member whose walk is driven by a loop it does not own.
///
/// [`for_each`] drives the whole sequence inside one call. A `Core` walk that
/// a `foreach` advances, such as `Core\Json::decodeEach`'s, needs the next
/// chunk only when its parse runs out, so it keeps this between calls. An
/// array answers itself, and an object answers `iterate()`'s cursor where it
/// has one and itself where it is already an iterator. Each is an owned
/// reference the caller keeps and releases.
///
/// # Errors
///
/// [`for_each`]'s, for its reasons.
pub fn start(ctx: &mut Ctx, sequence: Value, what: &str) -> Result<Value, Fault> {
    if sequence.array_ptr().is_none() && sequence.obj_ptr().is_none() {
        return Err(Fault::fatal(format!(
            "internal error: {what} was handed tag {} where a sequence was expected",
            sequence.tag_byte()
        )));
    }
    if sequence.obj_ptr().is_some()
        && let Some(iterate) = iterate_of(sequence, what)?
    {
        return call_member(ctx, &iterate);
    }
    #[expect(
        unsafe_code,
        reason = "the caller owns a reference to this argument, and the cursor \
                  handed back needs one of its own"
    )]
    unsafe {
        sequence.retain();
    }
    Ok(sequence)
}

/// The next element of a walk [`start`] began, as an owned reference, or
/// `None` once the sequence has ended. `from` is where an array's walk goes on,
/// and the caller keeps it between calls starting at `0`. A cursor ignores it.
///
/// A cursor is held for the length of the call, at one refcount pair per
/// element. Its `advance()` is program code, and it may end the very walk that
/// owns the cursor, which releases it before `current()` is called.
///
/// # Errors
///
/// [`for_each`]'s, for its reasons.
pub fn pull(
    ctx: &mut Ctx,
    cursor: Value,
    from: &mut usize,
    what: &str,
) -> Result<Option<Value>, Fault> {
    if let Some(array) = cursor.array_ptr() {
        #[expect(
            unsafe_code,
            reason = "the caller owns a reference to the array, so it is live for \
                      the length of this call"
        )]
        let subject = ManuallyDrop::new(unsafe { NvsArray::from_raw(array) });
        let Some(slot) = subject.next_slot(*from) else {
            return Ok(None);
        };
        let value = subject
            .value_at(slot)
            .expect("next_slot only names live entries");
        #[expect(
            unsafe_code,
            reason = "the entry is owned by the array, so the copy handed to the \
                      caller needs a reference of its own"
        )]
        unsafe {
            value.retain();
        }
        *from = slot + 1;
        return Ok(Some(value));
    }
    #[expect(
        unsafe_code,
        reason = "the caller owns a reference to the cursor when it calls, so it is \
                  live here"
    )]
    let held = unsafe { crate::OwnedValue::retained(cursor) };
    let cursor = held.get();
    let advance = required_member(cursor, ADVANCE, what)?;
    let more = call_member(ctx, &advance)?;
    match more.as_bool() {
        Some(true) => {}
        Some(false) => return Ok(None),
        None => {
            return Err(Fault::fatal(format!(
                "internal error: {what} drove an `{ADVANCE}` answering tag {} rather than a \
                 bool",
                more.tag_byte()
            )));
        }
    }
    let current = required_member(cursor, CURRENT, what)?;
    call_member(ctx, &current).map(Some)
}

/// A member of `receiver`'s own class that reads the receiver's slot alone.
/// [`member_of`] is the only place that builds one, after it compared the row,
/// which is what [`call_member`] relies on.
struct Member {
    receiver: Value,
    code: *const u8,
}

/// `receiver`'s member `name`, or `None` where its class has none that takes no
/// argument and is not `static`.
fn member_of(receiver: Value, name: &str, what: &str) -> Result<Option<Member>, Fault> {
    let desc = descriptor_of(receiver, what, name)?;
    #[expect(
        unsafe_code,
        reason = "`descriptor_of` answers only a non-null descriptor, which outlives \
                  every instance, and the caller holds `receiver`"
    )]
    let row = unsafe { &*desc }.method_row(name);
    Ok(row.filter(|row| row_fits(row, 0, false)).map(|row| Member {
        receiver,
        code: row.code,
    }))
}

/// The `iterate` a walk of `sequence` starts with, or `None` where the value is
/// its own cursor.
///
/// A class that implements an iterator interface and not `Iterable` may have a
/// method of this name for another purpose, which nothing compared with
/// `Iterable`. Such a class is its own cursor, and so is one whose `iterate`
/// takes an argument or is `static`.
fn iterate_of(sequence: Value, what: &str) -> Result<Option<Member>, Fault> {
    let Some(member) = member_of(sequence, ITERATE, what)? else {
        return Ok(None);
    };
    let desc = descriptor_of(sequence, what, ITERATE)?;
    #[expect(
        unsafe_code,
        reason = "`descriptor_of` answers only a non-null descriptor, which outlives \
                  every instance, and the caller holds `sequence`"
    )]
    let desc = unsafe { &*desc };
    let only_a_cursor = !desc.conforms_to_name("Iterable")
        && (desc.conforms_to_name("Iterator") || desc.conforms_to_name("KeyedIterator"));
    Ok((!only_a_cursor).then_some(member))
}

/// [`member_of`] where the member is owed rather than optional — the two
/// `Iterator<T>` halves, which `nvs_types::conformance` already made a
/// compile error to omit or to declare with a parameter.
fn required_member(receiver: Value, name: &str, what: &str) -> Result<Member, Fault> {
    member_of(receiver, name, what)?.ok_or_else(|| {
        Fault::fatal(format!(
            "internal error: {what} drove a cursor declaring no `{name}` without parameters"
        ))
    })
}

/// Calls `member` on its receiver, returning whatever it produced.
///
/// [`crate::dispatch::call_at`] with an empty argument list: every cursor
/// member `rule:iteration/two-interfaces` declares takes none, and the address is looked up once
/// and driven many times rather than re-resolved per element.
fn call_member(ctx: &mut Ctx, member: &Member) -> Result<Value, Fault> {
    #[expect(
        unsafe_code,
        reason = "`member_of` took the address off the receiver's own class and \
                  compared its row, so it reads the receiver's slot alone. The walk \
                  holds a reference to the receiver until its last call"
    )]
    unsafe {
        crate::dispatch::call_at(ctx, member.receiver, member.code, &[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abi::{NvsFn, OK, THROWN};
    use crate::object::{ClassTable, MethodRow, NvsObj};
    use crate::string::NvsStr;
    use crate::{OutputSink, OwnedValue, Tag};

    /// What a cursor of these tests has in its slots: how many elements it gave,
    /// the element, and the count at which `advance` throws.
    const GIVEN: usize = 0;
    const ELEMENT: usize = 1;
    const THROWS_AT: usize = 2;

    /// Runs `body` over the receiver of a member call, then releases it, as a
    /// compiled member does.
    #[expect(
        unsafe_code,
        reason = "`call_member` passes one live receiver, which the callee releases"
    )]
    fn on_receiver<T>(args: *const Value, body: impl FnOnce(&NvsObj) -> T) -> T {
        // SAFETY: as the reason says, and the handle is never dropped.
        unsafe {
            let receiver = *args;
            let ptr = receiver.obj_ptr().expect("a cursor is an object");
            let done = body(&ManuallyDrop::new(NvsObj::from_raw(ptr)));
            receiver.release();
            done
        }
    }

    #[expect(
        unsafe_code,
        reason = "`call_member` passes a live context, one receiver and a live result slot"
    )]
    unsafe extern "C" fn advance(ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        let (given, throws_at) = on_receiver(args, |cursor| {
            let given = cursor.field(GIVEN).as_int().expect("a count") + 1;
            cursor.set_field(GIVEN, Value::int(given));
            (given, cursor.field(THROWS_AT).as_int().expect("a count"))
        });
        // SAFETY: as the reason says.
        unsafe {
            *out = Value::bool(given <= 3);
            if given == throws_at {
                (*ctx).set_pending("the cursor failed");
                return THROWN;
            }
        }
        OK
    }

    #[expect(
        unsafe_code,
        reason = "`call_member` passes one receiver and a live result slot, and the element \
                  given back has a reference of its own"
    )]
    unsafe extern "C" fn current(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        // SAFETY: as the reason says. The slot has the element while the handle lives.
        unsafe {
            *out = on_receiver(args, |cursor| {
                let element = cursor.field(ELEMENT);
                element.retain();
                element
            });
        }
        OK
    }

    fn row(name: &str, code: NvsFn) -> MethodRow {
        MethodRow {
            name: name.into(),
            code: code as *const u8,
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

    /// An array walk gives each element a reference of its own, and a walk that
    /// its sink stops releases nothing the sink already took.
    #[test]
    fn a_walk_of_an_array_keeps_the_count_of_every_element() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let text = NvsStr::new(b"an element long enough to be on the heap");
        let mut array = NvsArray::new();
        for _ in 0..3 {
            array.append(Value::bytes(text.clone()));
        }
        let subject = OwnedValue::from(array);
        assert_eq!(text.refcount(), 4);

        let drained = drain(&mut ctx, subject.get(), None, "the test").expect("an array drains");
        assert_eq!(text.refcount(), 7, "each element has its own reference");
        for value in drained {
            #[expect(unsafe_code, reason = "`drain` gives its caller each reference")]
            // SAFETY: as the reason says.
            drop(unsafe { OwnedValue::from_raw(value) });
        }
        assert_eq!(text.refcount(), 4);

        let mut taken = 0;
        let refused = for_each(&mut ctx, subject.get(), "the test", &mut |value| {
            #[expect(unsafe_code, reason = "the sink owns each value it is given")]
            // SAFETY: as the reason says.
            drop(unsafe { OwnedValue::from_raw(value) });
            taken += 1;
            if taken == 2 {
                return Err(Fault::fatal("the sink stops"));
            }
            Ok(())
        });
        assert!(refused.is_err());
        assert_eq!(
            text.refcount(),
            4,
            "a sink that fails already took its value"
        );

        let started = start(&mut ctx, subject.get(), "the test").expect("an array starts");
        let mut from = 0;
        let pulled = pull(&mut ctx, started, &mut from, "the test")
            .expect("an array pulls")
            .expect("a first element");
        assert_eq!(text.refcount(), 5);
        #[expect(unsafe_code, reason = "`start` and `pull` each give one reference")]
        // SAFETY: as the reason says.
        unsafe {
            pulled.release();
            started.release();
        }
        assert_eq!(text.refcount(), 4);
        drop(subject);
        assert_eq!(text.refcount(), 1, "the array was freed once");
    }

    /// A walk of a cursor keeps the cursor's count, whether it ends or a member
    /// throws, and a throw gives back every element the walk kept.
    #[test]
    #[expect(
        unsafe_code,
        reason = "each value is released by the frame that has it"
    )]
    fn a_walk_of_a_cursor_gives_back_every_reference_when_a_member_throws() {
        let mut table = ClassTable::new();
        let id = table.define("Cursor", &["given", "element", "throwsAt"], &[]);
        // SAFETY: both rows are functions of this module that read one receiver.
        unsafe {
            table.set_methods(id, vec![row(ADVANCE, advance), row(CURRENT, current)]);
        }
        let mut ctx = Ctx::new(OutputSink::Sink);
        let text = NvsStr::new(b"an element long enough to be on the heap");
        for (throws_at, kept) in [(0, 3), (3, 0)] {
            // SAFETY: the table outlives the object.
            let object = unsafe { NvsObj::new(table.desc(id)) };
            object.set_field(GIVEN, Value::int(0));
            object.set_field(ELEMENT, Value::bytes(text.clone()));
            object.set_field(THROWS_AT, Value::int(throws_at));
            let cursor = Value::object(object.clone());

            let drained = drain(&mut ctx, cursor, None, "the test");
            assert_eq!(object.refcount(), 2, "the walk gave the cursor back");
            assert_eq!(text.refcount(), 2 + kept, "throws at {throws_at}");
            assert_eq!(drained.is_err(), throws_at != 0);
            for value in drained.unwrap_or_default() {
                assert_eq!(value.tag(), Some(Tag::Bytes));
                // SAFETY: `drain` gives its caller each reference.
                unsafe { value.release() };
            }

            object.set_field(GIVEN, Value::int(0));
            let started = start(&mut ctx, cursor, "the test").expect("a cursor starts");
            let mut from = 0;
            while let Ok(Some(value)) = pull(&mut ctx, started, &mut from, "the test") {
                // SAFETY: `pull` gives its caller the reference.
                unsafe { value.release() };
            }
            assert_eq!(object.refcount(), 3, "each pull gave its hold back");
            // SAFETY: `start` gave one reference, and `cursor` has its own.
            unsafe {
                started.release();
                cursor.release();
            }
            drop(object);
            assert_eq!(text.refcount(), 1, "the cursor was freed once");
        }
    }
}
