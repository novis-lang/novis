//! `rule:errors/propagation`'s calling
//! convention, and the macro that makes it impossible to write a helper
//! without it.
//!
//! ```text
//! extern "C" fn(*mut Ctx, *const Value, *mut Value) -> i32
//! //            ^ request  ^ arguments   ^ result     ^ OK | THROWN | FATAL
//! ```
//!
//! Nothing unwinds through a JIT frame, because `cranelift-jit` registers no
//! unwind tables with the OS on any platform — that rule names the canary test
//! that measures it. So a failure travels in the return value and the caller
//! branches on it, and every helper wraps its body in `catch_unwind`, which is
//! what contains a runtime panic to one request instead of the process.
//!
//! Both halves are supplied by [`nvs_helper!`] rather than left to a
//! convention, for the reason `rule:errors/helper-abi` gives: `extern "C"`
//! rather than `extern "C-unwind"` and the `catch_unwind` wrapper are each a
//! silent, per-helper correctness cliff, and a macro cannot forget either.
//!
//! A *primitive*, a bare `extern "C" fn` with no `Ctx`, has no wrapper, so a
//! panic in one aborts the process. No program may reach one: each primitive
//! denies clippy's panic lints in its own body, as `rule:errors/helper-abi`
//! says, and `tests/primitives_never_panic.rs` reads the source to hold it.
//!
//! # Containment has two boundaries, and this module holds both
//!
//! The helper wrapper is the **inner** one, and it only ever sees a fault
//! raised beneath a JIT frame.
//! `rule:http-server/containment-does-not-end-at-the-helper`
//! puts the **outer** one at the root of every task, because the code a
//! worker runs with no request beneath it — the accept loop, the HTTP reader,
//! the compiled-unit cache index — has no helper frame to be contained by.
//! [`run_task`] is that boundary and [`TaskRoot`] is the whole of what
//! distinguishes its two outcomes; its doc comment carries the two rules that
//! travel with it, which are about teardown rather than about wrapping.

use std::panic::{self, AssertUnwindSafe};

use crate::ctx::{Ctx, SafepointFlags};
use crate::value::Value;

/// Success. The result has been written through the `out` pointer.
pub const OK: i32 = 0;

/// An Novis-level exception is pending in [`Ctx`]. A `catch` may handle it.
pub const THROWN: i32 = 1;

/// Unrecoverable: a resource limit, or an internal error caught at a helper
/// boundary. Propagates to the request boundary, and Novis code cannot catch it
/// (`rule:errors/escalation-ladder`).
pub const FATAL: i32 = 2;

/// The program stopped itself: `exit` or `exit(...)` ran, and the status it
/// named is on the context ([`Ctx::exit_code`]).
///
/// It propagates exactly the way [`FATAL`] does — no `catch` sees it, and no
/// `finally` runs, which is PHP's own `exit` — but it is **not** a failure:
/// `exit(0)` is the most ordinary end a program has, so the request boundary
/// reports the code rather than an error.
/// `rule:statements/exit-stops-the-program-where-it-stands` owns why this is
/// a fourth status rather than a `FATAL` carrying a code.
pub const EXITED: i32 = 3;

/// A compiled Novis function.
///
/// `unsafe` because the three pointers carry a contract the type cannot
/// express: each must be non-null, aligned and valid for the duration of the
/// call, `args` must point at every slot the callee reads, and `out` must be
/// writable. Compiled code satisfies this by construction. A hand caller calls
/// a helper through [`call`] with the helper's [`Helper`], which checks the
/// slice's length against the helper's arity, and calls anything else through
/// [`call_unchecked`], whose caller states where the slot count comes from.
///
/// **`args` is not the argument list — it is the argument list behind an
/// implicit receiver.** A compiled *method* reads slot 0 as its receiver and
/// its first declared parameter at slot **1**, so the array is `1 + arity`
/// values long. What slot 0 holds depends on the method: `$this` for an
/// instance method, and for a `static` one the **called class descriptor**,
/// which is late static binding's whole mechanism and the reason it costs no
/// second parameter and no second calling convention (`nvs_ir::lower`, which
/// owns the numbering). A *script frame* is the one compiled function with no
/// receiver at all, so it takes an empty array.
///
/// Every compiled call site writes that leading slot. A hand caller of
/// [`call_unchecked`] that passes only the declared arguments gets no
/// diagnostic: the callee reads one `Value` past the end of the slice, which is
/// undefined behaviour. [`crate::dispatch`], [`crate::callable`]
/// and `nvs_codegen::Unit`'s named entry points — `script`, `call_static`,
/// `call_on_new_instance`, `build_fixture` — are the constructors that get it
/// right, and that type's own docs are the table of which one is which; prefer
/// one of them to building the array by hand.
pub type NvsFn = unsafe extern "C" fn(*mut Ctx, *const Value, *mut Value) -> i32;

/// A runtime helper. Identical to [`NvsFn`] — that identity is the point of
/// having one convention.
pub type HelperFn = NvsFn;

/// A runtime helper together with the number of argument slots it reads.
///
/// [`nvs_helper!`](crate::nvs_helper) emits one beside every helper, as
/// `<helper>::HELPER`, from the same arity the helper's body reads. [`call`]
/// takes it, so a safe caller cannot pass a slice shorter than the helper reads.
/// The value is two words, built at compile time, and nothing on the request
/// path reads it.
#[derive(Clone, Copy, Debug)]
pub struct Helper {
    function: NvsFn,
    arity: usize,
}

impl Helper {
    /// Pairs a helper with its arity.
    ///
    /// # Safety
    ///
    /// `function` reads at most `arity` argument slots, and otherwise meets
    /// [`NvsFn`]'s contract when `args` points at `arity` live values.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "the pairing is only sound when the arity is the helper's own, which \
                  the type cannot check"
    )]
    pub const unsafe fn new(function: NvsFn, arity: usize) -> Self {
        Self { function, arity }
    }

    /// The helper's entry point.
    #[must_use]
    pub const fn function(self) -> NvsFn {
        self.function
    }

    /// The number of argument slots the helper reads.
    #[must_use]
    pub const fn arity(self) -> usize {
        self.arity
    }
}

/// How a helper body reports a failure.
#[derive(Debug)]
#[non_exhaustive]
pub enum Fault {
    /// An Novis exception a `catch` may handle; becomes [`THROWN`].
    ///
    /// The class is which class of the `Core\Error` tree the promoted object is built
    /// from, so `Core\Json::decode("{oops}")` is caught by
    /// `catch (ParseError $e)` and not only by `catch (Throwable $e)`.
    /// [`Fault::thrown`] means [`crate::ThrownClass::Runtime`], which is what a
    /// failure with nothing more specific to say is.
    Thrown(crate::ThrownClass, Message),
    /// [`Self::Thrown`], plus one value for a property the thrown class
    /// declares beyond `Throwable`'s four — named by its slot index, so every
    /// such property reaches its slot through this one variant.
    ///
    /// [`Fault::thrown_with_slots`] alone builds one, because [`Slots`] has no
    /// other constructor. A match that takes one apart may not put its slots
    /// into a fault of another class.
    ///
    /// The classes that fill it, any further one owing a caller rather than a
    /// variant: `rule:core-classes/derive-reports-every-field`'s `issues` on
    /// `ParseError`, so a member that found *several* things wrong with one
    /// input tells a form about every bad field rather than the first, and
    /// `rule:core-classes/db-error`'s `kind` on
    /// `Core\Db\DbError`, so a `catch` branches on the condition the server
    /// named rather than on the wording of the message. A sibling variant per
    /// property was the alternative and was rejected: each one costs an arm in
    /// [`record_fault`], another in `nvs_stdlib::task`'s `call_child` and one in
    /// every reader added later, all to say the same thing with a different
    /// constant in it. The slot index is passed rather than derived from the
    /// class because deriving it would bake "one own property per class" into
    /// the ABI, which is true of those classes and stated by neither rule.
    ///
    /// This variant is the one place a [`Fault`] carries a reference at all: the
    /// values are transferred into those slots the moment the fault is recorded,
    /// and released where the class is too narrow to have one. Building it
    /// eagerly is what keeps [`Ctx`]'s pending state free of a reference it
    /// would have to release on every replacement path. A fault dropped before
    /// it is recorded releases them through [`Slots`]' drop.
    ///
    /// The pairs are boxed rather than held inline, which is
    /// `rule:core-classes/db-error`'s measurement: a
    /// `Box<[_]>` is two words where one `(slot, value)` pair is three, so this
    /// carries any number of properties in **less** width than it carried one,
    /// and every helper's `Result` is narrower for it. The allocation is paid
    /// only by a throw that fills a slot at all.
    ThrownWithSlots(crate::ThrownClass, Message, Slots),
    /// Unrecoverable; becomes [`FATAL`].
    Fatal(Message),
    /// A callee this helper invoked already failed and already recorded what
    /// failed in [`Ctx`] — return its status unchanged.
    ///
    /// The one variant carrying no message, and deliberately: a
    /// [`Self::Thrown`] built here would call [`Ctx::set_pending`] a second
    /// time and replace the exception object the callee raised with a bare
    /// string. Reached from [`crate::call_callable`], which is the one place a
    /// helper calls compiled Novis code, and from `nvs_exit`, whose *success* is
    /// [`EXITED`] and which has already recorded the status on the context.
    Pending(i32),
}

/// The `(slot, value)` pairs of a [`Fault::ThrownWithSlots`], each value one
/// reference the fault owns.
///
/// A fault is recorded by [`record_fault`], which takes the references out
/// with [`Slots::into_vec`] and moves them into the exception object. Every
/// other fault is dropped: a caller that read its message and returned another
/// error, or a test. Its drop releases each value that is still here, so no
/// path out of a helper leaves a reference behind. Iterating a `Slots` by
/// value hands each reference to the loop, which then owes its release.
///
/// **What it spends:** nothing. It is the same two words as the box it wraps.
#[derive(Debug)]
pub struct Slots(Box<[(usize, Value)]>);

impl Slots {
    /// The pairs, each value's reference now the caller's.
    #[must_use]
    pub fn into_vec(mut self) -> Vec<(usize, Value)> {
        std::mem::take(&mut self.0).into_vec()
    }
}

impl std::ops::Deref for Slots {
    type Target = [(usize, Value)];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl IntoIterator for Slots {
    type Item = (usize, Value);
    type IntoIter = std::vec::IntoIter<(usize, Value)>;

    fn into_iter(self) -> Self::IntoIter {
        self.into_vec().into_iter()
    }
}

impl Drop for Slots {
    fn drop(&mut self) {
        for &(_, value) in self.0.iter() {
            #[expect(
                unsafe_code,
                reason = "each value is one reference the fault owns, and the box \
                          is dropped right after, so none is released twice"
            )]
            unsafe {
                value.release();
            }
        }
    }
}

impl Fault {
    /// The name of the class this fault is caught as, such as `IOError`, which a trace event's
    /// [`crate::spool::Outcome::error`] records. A [`Fault::Pending`] is read off `ctx`, where the
    /// callee recorded it, and a [`Fault::Fatal`] is `fatal`.
    #[must_use]
    pub fn class_name(&self, ctx: &Ctx) -> String {
        match self {
            Self::Thrown(class, _) | Self::ThrownWithSlots(class, _, _) => class.name().to_owned(),
            Self::Fatal(_) => "fatal".to_owned(),
            Self::Pending(_) => ctx
                .pending_class()
                .unwrap_or_else(|| crate::ThrownClass::Runtime.name().to_owned()),
        }
    }

    /// The fault's message, and `None` for a [`Fault::Pending`], whose message is on the context.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Thrown(_, message)
            | Self::ThrownWithSlots(_, message, _)
            | Self::Fatal(message) => Some(message.as_str()),
            Self::Pending(_) => None,
        }
    }

    /// A [`Fault::Thrown`] with a message, as `RuntimeError`.
    #[must_use]
    #[track_caller]
    pub fn thrown(message: impl Into<std::borrow::Cow<'static, str>>) -> Self {
        Self::Thrown(crate::ThrownClass::Runtime, plain(message.into()))
    }

    /// A [`Fault::Thrown`] with a message, as a *named* class of the `Core\Error`
    /// tree — what a member whose own signature promises one throws.
    #[must_use]
    #[track_caller]
    pub fn thrown_as(
        class: crate::ThrownClass,
        message: impl Into<std::borrow::Cow<'static, str>>,
    ) -> Self {
        Self::Thrown(class, plain(message.into()))
    }

    /// A [`Fault::ThrownWithSlots`] filling each `(slot, value)` on the object
    /// the throw builds — the one route from a native member to a property
    /// below `Throwable`'s four, such as `Core\Db\DbError`'s normalised `kind`
    /// beside the raw `sqlState` the driver read it off
    /// (`rule:core-classes/db-error`).
    ///
    /// # Safety
    ///
    /// Each value is one live reference that the caller gives up here, and has
    /// the type `class` declares for its slot. `slots` names every slot of
    /// `class` that is not `?T` and that [`crate::Thrown::new_as`] does not
    /// seed. Nothing compares either one: compiled code reads a slot as its
    /// declared type.
    #[expect(
        unsafe_code,
        reason = "a signature cannot say which slots a class has and of which types"
    )]
    #[must_use]
    #[track_caller]
    pub unsafe fn thrown_with_slots(
        class: crate::ThrownClass,
        message: impl Into<std::borrow::Cow<'static, str>>,
        slots: Vec<(usize, crate::Value)>,
    ) -> Self {
        Self::ThrownWithSlots(
            class,
            plain(message.into()),
            Slots(slots.into_boxed_slice()),
        )
    }

    /// A [`Fault::Fatal`] with a message.
    #[must_use]
    #[track_caller]
    pub fn fatal(message: impl Into<std::borrow::Cow<'static, str>>) -> Self {
        Self::Fatal(plain(message.into()))
    }
}

/// Whether `message` names a rule id in its own words: `rule:`, an area, a `/`
/// and a name, the shape every id under `docs/rules/` has, such as
/// `rule:types/decimal`.
///
/// The shape and not the bare `rule:`, because English has words like "the
/// firewall rule:" that are no id at all.
///
/// Its own words are what stands before the first `"` and after the last one.
/// A message quotes a program's or a client's text between those, such as the
/// name of an archive's entry, and that text may have any shape. The outermost
/// quotes count and not each pair, because the quoted text may have a `"` of
/// its own. An id written between two quoted texts is therefore not found.
#[must_use]
pub(crate) fn names_a_rule_id(message: &str) -> bool {
    fn is_id_char(c: char) -> bool {
        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'
    }
    fn has_id(words: &str) -> bool {
        words.match_indices("rule:").any(|(at, prefix)| {
            let rest = &words[at + prefix.len()..];
            let area = rest.find(|c: char| !is_id_char(c)).unwrap_or(rest.len());
            area > 0
                && rest[area..]
                    .strip_prefix('/')
                    .is_some_and(|name| name.starts_with(is_id_char))
        })
    }
    match (message.find('"'), message.rfind('"')) {
        (Some(first), Some(last)) => has_id(&message[..first]) || has_id(&message[last..]),
        _ => has_id(message),
    }
}

/// `message` as a [`Message`], checked in a debug build to name no rule id.
/// Every [`Fault`] constructor passes the words it carries through here, and
/// nothing else can make a [`Message`].
///
/// **Why:** a [`Fault`]'s message is what a program's `catch` reads, what its
/// log prints and what the person running it sees in a `FATAL` line. That
/// reader looked a feature up and has never seen this repository, so a rule id
/// tells them nothing: the rules are internal docs. A message says what
/// happened and what to do, and the rule it follows belongs in the comment
/// beside the code that writes it.
///
/// A debug assertion and not a test over the sources, because most messages
/// are built with `format!` and only exist at run time. `#[track_caller]`
/// makes the failure name the line that built the message.
///
/// It also clips the message to [`MESSAGE_BYTES`], on a character boundary,
/// then `…`. A message is copied into the exception object, into a log line
/// and into a `FATAL` report, so its size is bounded once here, where every
/// fault is made. [`quoted`] bounds the *build* of a message, which this cannot
/// reach: the text was already formatted when it arrives.
///
/// **What it spends:** one length compare per fault in a release build. A
/// debug build also scans the message once.
#[track_caller]
fn plain(message: std::borrow::Cow<'static, str>) -> Message {
    debug_assert!(
        !names_a_rule_id(&message),
        "an error a program sees names no rule id, because the program's user reads it and \
         rule ids are internal; say what happened in plain words instead: {message}"
    );
    Message(clipped(message))
}

/// How many bytes of a [`Fault`]'s message are kept, at most, before the `…`.
///
/// 8 KiB is longer than any message the runtime writes on its own, and a long
/// `Core\Test` comparison still fits. What passes it is text a caller chose.
pub const MESSAGE_BYTES: usize = 8 * 1024;

/// `message` cut to [`MESSAGE_BYTES`] on a character boundary, then `…`.
fn clipped(message: std::borrow::Cow<'static, str>) -> std::borrow::Cow<'static, str> {
    if message.len() <= MESSAGE_BYTES {
        return message;
    }
    let mut end = MESSAGE_BYTES;
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    match message {
        std::borrow::Cow::Borrowed(text) => std::borrow::Cow::Owned(format!("{}…", &text[..end])),
        std::borrow::Cow::Owned(mut text) => {
            text.truncate(end);
            text.push('…');
            std::borrow::Cow::Owned(text)
        }
    }
}

/// The text of a [`Fault`], which only this module builds.
///
/// The field is private, so a [`Fault`] can only be made through its
/// constructors, and every message passes [`plain`]'s check and clip. A reader
/// takes the text through [`Message::as_str`], `Deref` or `Display`, and a
/// fault that is passed on keeps its message through `Into<Cow<str>>`.
#[derive(Clone, PartialEq, Eq)]
pub struct Message(std::borrow::Cow<'static, str>);

impl Message {
    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The text as an owned `String`.
    #[must_use]
    pub fn into_owned(self) -> String {
        self.0.into_owned()
    }

    /// The text as it is held.
    #[must_use]
    pub fn into_cow(self) -> std::borrow::Cow<'static, str> {
        self.0
    }
}

impl std::ops::Deref for Message {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Message {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for Message {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&*self.0, f)
    }
}

impl PartialEq<str> for Message {
    fn eq(&self, other: &str) -> bool {
        *self.0 == *other
    }
}

impl PartialEq<&str> for Message {
    fn eq(&self, other: &&str) -> bool {
        *self.0 == **other
    }
}

impl PartialEq<String> for Message {
    fn eq(&self, other: &String) -> bool {
        *self.0 == **other
    }
}

impl PartialEq<Message> for String {
    fn eq(&self, other: &Message) -> bool {
        **self == *other.0
    }
}

impl PartialEq<Message> for str {
    fn eq(&self, other: &Message) -> bool {
        *self == *other.0
    }
}

impl PartialEq<Message> for &str {
    fn eq(&self, other: &Message) -> bool {
        **self == *other.0
    }
}

impl From<Message> for std::borrow::Cow<'static, str> {
    fn from(message: Message) -> Self {
        message.0
    }
}

impl From<Message> for String {
    fn from(message: Message) -> Self {
        message.0.into_owned()
    }
}

/// How many bytes of a caller's text an error message quotes, at most.
pub const QUOTED_BYTES: usize = 64;

/// `text` as an error message quotes it: whole when it is at most
/// [`QUOTED_BYTES`] long, and otherwise its first [`QUOTED_BYTES`], cut on a
/// character boundary, then `…`.
///
/// A member that quotes its argument in a `format!` copies it into the
/// message, and the message's buffer doubles as it grows. An 8 MiB argument
/// and its message then hold 32 MiB inside one call, before anything can ask
/// the request's budget. Quoting through this bounds the message instead.
///
/// **What it spends:** nothing; it writes into the message being built.
#[must_use]
pub fn quoted(text: &str) -> Quoted<'_> {
    Quoted {
        text,
        most: QUOTED_BYTES,
    }
}

/// How many bytes of a text that a server sent an error message or a log line
/// shows, at most. It has room for the longest sentence the known servers write.
pub const SERVER_TEXT_BYTES: usize = 1024;

/// `text`, which a server sent, as an error message or a log line shows it: as
/// [`quoted`], with [`SERVER_TEXT_BYTES`] as the most.
///
/// A reply may be many megabytes long, and each layer that puts it into a
/// message of its own copies it once more.
///
/// **What it spends:** nothing; it writes into the message being built.
#[must_use]
pub fn server_text(text: &str) -> Quoted<'_> {
    Quoted {
        text,
        most: SERVER_TEXT_BYTES,
    }
}

/// The value of [`quoted`] and [`server_text`], which writes the excerpt where it is formatted.
///
/// `{}` writes the excerpt as it is, and `{:?}` writes it as a Rust string
/// literal, quotes and escapes included, so a control character in a caller's
/// text cannot reach a log line raw.
#[derive(Clone, Copy)]
pub struct Quoted<'a> {
    /// The whole text.
    text: &'a str,
    /// How many bytes of it are shown, at most.
    most: usize,
}

impl Quoted<'_> {
    /// The part of the text that is shown, and whether it was cut.
    fn excerpt(&self) -> (&str, bool) {
        if self.text.len() <= self.most {
            return (self.text, false);
        }
        let mut end = self.most;
        while !self.text.is_char_boundary(end) {
            end -= 1;
        }
        (&self.text[..end], true)
    }
}

impl std::fmt::Debug for Quoted<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (shown, cut) = self.excerpt();
        f.write_str("\"")?;
        for c in shown.chars() {
            std::fmt::Display::fmt(&c.escape_debug(), f)?;
        }
        f.write_str(if cut { "…\"" } else { "\"" })
    }
}

impl std::fmt::Display for Quoted<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (shown, cut) = self.excerpt();
        f.write_str(shown)?;
        if cut {
            f.write_str("…")?;
        }
        Ok(())
    }
}

/// A size that is about to become an allocation, refused before it is
/// attempted — **the one place every count-shaped argument is checked**.
///
/// `member` is the fully qualified name for the message, e.g.
/// `"Core\\Arr::fill"`.
///
/// # Why this is a function and not a check per call site
///
/// A guard that is written per call site is a guard the next call site
/// forgets, and the members with the largest appetite of all —
/// `Core\Arr::fill`/`padStart`/`padEnd` through `append_copies`, and
/// `Core\Str::padStart`/`padEnd` through `padding_run` — are exactly the ones
/// such a convention reaches last. That is the shape of PHP's own history
/// here: its `memory_limit` is enforced in the allocator precisely because
/// per-function checks did not hold.
///
/// # What it refuses, in two tiers
///
/// A size past `isize::MAX`, or a computation that already overflowed to
/// `None`, is an allocation **no process** could make. Nothing about the
/// request is wrong, so that is a throw.
///
/// A size the running request cannot afford is
/// `rule:errors/on-limit`'s resource `FATAL`.
/// [`crate::budget::affords`] is asked against `[limits] memory`'s remaining
/// balance, and a `false` from it has already recorded the breach: the request
/// is over from that moment whatever this caller does next, so handing it back
/// a `catch` to carry on from would put a resource limit below the tier
/// `rule:errors/escalation-ladder` gives it.
///
/// Asking *in front of* the allocation is what bounds **one** operation rather
/// than a loop of them — [`crate::budget::Accounting`] compares once the block is
/// already held, so an input-sized ask that reaches the allocator first is a
/// request holding twice its ceiling before anything polls it.
/// `rule:programs/memory-priority` settles that a per-request ceiling is
/// enforceable, and this is the seam it attaches to for every count-shaped
/// argument — one place to change rather than one per call site.
///
/// This is the fallback, not the first choice. An array asks when its backing
/// grows, and the byte writer and `StrWriter` ask when theirs do, so a member
/// that builds through them needs no call here. A site that calls this does so
/// because neither fits, and its own comment says why.
///
/// An uncapped request is refused nothing here but the unallocatable: `affords`
/// answers on its sentinel without reading a balance, which is what every
/// context with no configuration — every test's — costs.
///
/// # Errors
///
/// A [`Fault::Thrown`] for the unallocatable size, so a program can catch it.
/// The alternative is the allocator's own behaviour, which is an abort for the
/// raw paths and a panic for the `Vec` ones — contained to the request by
/// [`run_helper`], but not catchable, and a refusal of that shape is exactly
/// the kind a caller may want to handle.
///
/// A [`Fault::Fatal`] for the unaffordable one, which no `catch` sees.
/// [`run_helper`]'s failure arm re-reads
/// [`Ctx::memory_breach`](crate::Ctx::memory_breach) and reports the breach in
/// place of whatever the member said, so a refused `Core` member names the
/// ceiling and the reading; the message built here is what a direct caller
/// reads.
pub fn affordable(bytes: Option<usize>, member: &str) -> Result<usize, Fault> {
    let size = bytes
        .filter(|size| isize::try_from(*size).is_ok())
        .ok_or_else(|| {
            Fault::thrown(format!(
                "{member}: the requested allocation is larger than any this process could hold"
            ))
        })?;
    if !crate::budget::affords(size) {
        return Err(Fault::fatal(format!(
            "{member}: the request cannot afford an allocation of {size} bytes — it is past its memory limit"
        )));
    }
    Ok(size)
}

/// How many iterations of a [`bounded_loop`] pass between two deadline polls.
///
/// `rule:http-server/time-is-bounded-inside-a-helper`
/// requires the *amortised* poll to stay under the stack check's own
/// per-call cost, and this constant is the only thing that number depends on:
/// a poll is one relaxed load and a compare against a line
/// [`crate::nvs_stack_check`] has already brought in, so dividing it by 256
/// leaves it a fraction of a check that itself costs a load and a compare.
///
/// Small enough to matter in the other direction too: at 256 iterations a
/// deadline that fires is observed within a few hundred nanoseconds of work,
/// not within the whole loop.
pub const DEADLINE_POLL_BATCH: usize = 256;

/// Runs a helper's O(input) loop and polls the request's deadline *for* it.
///
/// `rule:http-server/time-is-bounded-inside-a-helper`
/// 's first constraint: **the poll is supplied by a bounded-loop
/// combinator, not remembered per helper.** The safepoint bounds Novis code
/// because it sits between calls, and a helper is one call — so a member whose
/// runtime scales with its input is exactly the shape a deadline cannot
/// otherwise reach inside. This is that shape, and it rests on the same
/// argument [`crate::nvs_helper!`] does: a member adopts the shape and the
/// obligation arrives with it, so the next member cannot omit a poll it never
/// had to know about.
///
/// The poll is amortised over [`DEADLINE_POLL_BATCH`] iterations. Per iteration
/// that is a register decrement and a not-taken branch; once per batch it is
/// the relaxed load [`Ctx::deadline_expired`] makes. `Ctx`'s module doc
/// § *The request's deadline* owns why the flag is read rather than a clock.
///
/// `body` is handed the context back, so a member that needs it inside the loop
/// does not have to choose between the poll and its own work.
///
/// **A member with no consistent point to abandon at does not reach for this.**
/// A sort cannot hand back a half-permuted array; where the operation has no
/// such point the bound belongs on the *input* instead, which is `rule:http-server/time-is-bounded-inside-a-helper`'s
/// second constraint and what
/// `rule:core-classes/regex-two-tiers` already did for
/// patterns. Between two iterations of *this* loop is such a point by
/// construction, because `body` has returned.
///
/// # Errors
///
/// Whatever `body` returns, or a [`Fault::Fatal`] naming `member` and the
/// ceiling that stopped it when the deadline has passed. Fatal rather than
/// thrown because a deadline is a cancellation, and
/// `rule:concurrency/cancellation-runs-no-user-code`
/// settles that cancellation is not a `Throwable` and runs no user code — the
/// same standing [`FATAL`] already gives a resource limit, and the same one
/// [`crate::nvs_safepoint`] gives a cancelled context.
pub fn bounded_loop<I, F>(ctx: &mut Ctx, member: &str, items: I, mut body: F) -> Result<(), Fault>
where
    I: IntoIterator,
    F: FnMut(&mut Ctx, I::Item) -> Result<(), Fault>,
{
    let mut until_poll = DEADLINE_POLL_BATCH;
    for item in items {
        until_poll -= 1;
        if until_poll == 0 {
            if ctx.deadline_expired() {
                return Err(deadline_passed(ctx, member));
            }
            until_poll = DEADLINE_POLL_BATCH;
        }
        body(ctx, item)?;
    }
    Ok(())
}

/// One deadline poll, for a native loop whose steps [`bounded_loop`] cannot
/// count: a decoder's output chunk, a regex match, a sort's comparison.
///
/// The site picks how often it polls and its doc comment says how often. Cost:
/// one relaxed load per call.
///
/// # Errors
///
/// [`bounded_loop`]'s [`Fault::Fatal`], naming `member` and the ceiling that
/// stopped it, when the deadline has passed.
pub fn poll_deadline(ctx: &Ctx, member: &str) -> Result<(), Fault> {
    if ctx.deadline_expired() {
        return Err(deadline_passed(ctx, member));
    }
    Ok(())
}

/// A deadline poll for a loop another crate drives, such as a sort library's
/// key function, which cannot return a [`Fault`] and holds no context.
///
/// [`Self::stopped`] counts one step and reads the deadline once every
/// [`DEADLINE_POLL_BATCH`] steps, as [`bounded_loop`] does. Once the deadline
/// has passed it stays `true`, so the step can give a constant answer and the
/// driving loop runs to its end quickly. [`Self::finish`] then turns a stop
/// into [`bounded_loop`]'s [`Fault::Fatal`]. The site must discard what the
/// loop made after a stop: the native sort sorts a permutation and leaves the
/// array as it was.
///
/// Cost: one reference count when it is made, one decrement per step, and one
/// relaxed load per [`DEADLINE_POLL_BATCH`] steps. No allocation.
#[derive(Debug)]
pub struct DeadlineBatch {
    /// The word [`Ctx::deadline_expired`] reads.
    word: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Steps left before the next read of `word`.
    until_poll: usize,
    /// Whether a read found the deadline passed.
    stopped: bool,
}

impl DeadlineBatch {
    /// A counter over `ctx`'s deadline, with a full batch before its first read.
    #[must_use]
    pub fn new(ctx: &Ctx) -> Self {
        Self {
            word: ctx.deadline_word(),
            until_poll: DEADLINE_POLL_BATCH,
            stopped: false,
        }
    }

    /// Counts one step, and returns whether the deadline has passed.
    #[inline]
    pub fn stopped(&mut self) -> bool {
        if self.stopped {
            return true;
        }
        self.until_poll -= 1;
        if self.until_poll == 0 {
            self.until_poll = DEADLINE_POLL_BATCH;
            self.stopped = self.word.load(std::sync::atomic::Ordering::Relaxed) != 0;
        }
        self.stopped
    }

    /// Reads the deadline now, with no step counted, and returns whether it
    /// has passed. For a site that counts its own steps in a plain integer
    /// and calls this once every [`DEADLINE_POLL_BATCH`] of them.
    #[inline]
    pub fn poll(&mut self) -> bool {
        if !self.stopped {
            self.stopped = self.word.load(std::sync::atomic::Ordering::Relaxed) != 0;
        }
        self.stopped
    }

    /// Ends the loop, and reads the deadline once more first.
    ///
    /// The last read can be up to a whole batch old, and a native pass that
    /// reads no key, such as a radix sort's after its keys are built, reads
    /// none at all. A deadline that passed in that stretch stops the call here,
    /// before the site applies what the loop made: one relaxed load per call
    /// saves an O(n) apply after the request is already over.
    ///
    /// # Errors
    ///
    /// [`bounded_loop`]'s [`Fault::Fatal`], naming `member`, when a step or
    /// this last read found the deadline passed.
    pub fn finish(mut self, ctx: &Ctx, member: &str) -> Result<(), Fault> {
        if self.poll() {
            return Err(deadline_passed(ctx, member));
        }
        Ok(())
    }
}

/// What a fired poll reports, in one place so every site says the same thing.
///
/// One word carries two ceilings into this poll: `[limits] wall_time` expires
/// the deadline, and `rule:errors/on-limit`'s CPU ceiling expires it beside
/// raising [`SafepointFlags::CPU_LIMIT`], because a member part-way through one
/// long call reaches no other poll (`nvs_host::watchdog` is the raiser, and
/// [`crate::SafepointView::expire_deadline`] owns that argument). So which
/// ceiling stopped the walk is read from the flags — on a path where the
/// request is already over, so a second relaxed load buys the right message for
/// nothing.
fn deadline_passed(ctx: &Ctx, member: &str) -> Fault {
    if ctx.safepoint_flags().contains(SafepointFlags::CPU_LIMIT) {
        return Fault::fatal(format!("{member}: {}", ctx.cpu_time_message()));
    }
    if ctx.safepoint_flags().contains(SafepointFlags::WALL_TIME) {
        return Fault::fatal(format!("{member}: {}", ctx.wall_time_message()));
    }
    Fault::fatal(format!("{member}: the request's deadline passed"))
}

/// What a helper body returns: the result value, or a [`Fault`].
///
/// A helper invoked purely for its effect — `nvs_ir::Helper::EchoStr` and its
/// carrier-aware twin `EchoValue` are the ones so far — returns
/// [`Value::null`].
pub type HelperResult = Result<Value, Fault>;

/// The body of every helper, shared so [`crate::nvs_helper!`] expands to one line.
///
/// Kept public because the macro's expansion names it, not because callers
/// should reach for it directly.
///
/// # Safety
///
/// `ctx` and `out` must be non-null, aligned and valid for the duration of the
/// call, and `out` must be writable. `args` must point at `arity` initialized
/// values, unless `arity` is zero, in which case it is ignored.
#[expect(
    unsafe_code,
    reason = "this is the one place the helper ABI's pointer contract is \
              discharged; every helper reaches it through `nvs_helper!`"
)]
pub unsafe fn run_helper<F>(
    ctx: *mut Ctx,
    args: *const Value,
    arity: usize,
    out: *mut Value,
    body: F,
) -> i32
where
    F: FnOnce(&mut Ctx, &[Value]) -> HelperResult,
{
    // The caller's contract, passed on unchanged.
    unsafe { run_member::<F, false>(ctx, args, arity, out, body) }
}

/// [`run_helper`] for the owning entry of a member (`crate::owned`).
///
/// An `Ok` from `body` means that it took its subject's reference. The caller
/// releases the subject on every status but `OK`, so an `Ok` always becomes
/// `OK` here, and a cancelled request stops at its next poll or member call.
///
/// # Safety
///
/// As [`run_helper`]'s. The caller also transfers its reference to the
/// subject, and releases it only when the status is not `OK`.
#[expect(
    unsafe_code,
    reason = "the pointer contract is `run_helper`'s, stated by the caller"
)]
pub unsafe fn run_owning_helper<F>(
    ctx: *mut Ctx,
    args: *const Value,
    arity: usize,
    out: *mut Value,
    body: F,
) -> i32
where
    F: FnOnce(&mut Ctx, &[Value]) -> HelperResult,
{
    // The caller's contract, passed on unchanged.
    unsafe { run_member::<F, true>(ctx, args, arity, out, body) }
}

/// [`run_owning_helper`] for a body with no `check` half: the element writes
/// that take an array and give it back, such as `nvs_array_write_through`.
///
/// The body itself takes the reference, so a panic anywhere in it ends the
/// process: the unwind may have freed what the caller releases again
/// (`rule:errors/helper-abi`).
///
/// # Safety
///
/// As [`run_owning_helper`]'s.
#[expect(
    unsafe_code,
    reason = "the contract is `run_owning_helper`'s, stated by the caller"
)]
pub unsafe fn run_consuming_helper<F>(
    ctx: *mut Ctx,
    args: *const Value,
    arity: usize,
    out: *mut Value,
    body: F,
) -> i32
where
    F: FnOnce(&mut Ctx, &[Value]) -> HelperResult,
{
    let taking = |ctx: &mut Ctx, args: &[Value]| crate::owned::Taken::run(|| body(ctx, args));
    // The caller's contract, passed on unchanged.
    unsafe { run_owning_helper(ctx, args, arity, out, taking) }
}

/// [`run_helper`] for a member a virtual call reaches, such as a walk's
/// `advance`. The call transferred the receiver in slot 0, and this releases it
/// after `body`, whether `body` returned a value or a fault.
///
/// A body that never ran, or that panicked, leaves the receiver unreleased. That
/// is a leak the request's end frees, and never a second release.
///
/// # Safety
///
/// As [`run_helper`]'s, and the caller transferred the reference in slot 0.
#[expect(
    unsafe_code,
    reason = "the pointer contract is `run_helper`'s, stated by the caller, and the \
              receiver's reference is the one the caller transferred"
)]
pub unsafe fn run_releasing_helper<F>(
    ctx: *mut Ctx,
    args: *const Value,
    arity: usize,
    out: *mut Value,
    body: F,
) -> i32
where
    F: FnOnce(&mut Ctx, &[Value]) -> HelperResult,
{
    let releasing = |ctx: &mut Ctx, args: &[Value]| {
        let result = body(ctx, args);
        if let Some(receiver) = args.first() {
            // SAFETY: the caller transferred this reference, and nothing else releases it.
            unsafe { receiver.release() };
        }
        result
    };
    // The caller's contract, passed on unchanged.
    unsafe { run_helper(ctx, args, arity, out, releasing) }
}

/// The one body of [`run_helper`] and [`run_owning_helper`]. `OWNS` says that an
/// `Ok` took the subject's reference.
///
/// # Safety
///
/// As [`run_helper`]'s.
#[expect(
    unsafe_code,
    reason = "this is the one place the helper ABI's pointer contract is \
              discharged; every helper reaches it through `nvs_helper!`"
)]
unsafe fn run_member<F, const OWNS: bool>(
    ctx: *mut Ctx,
    args: *const Value,
    arity: usize,
    out: *mut Value,
    body: F,
) -> i32
where
    F: FnOnce(&mut Ctx, &[Value]) -> HelperResult,
{
    // Before anything else and dropped after everything else: from here to the
    // return, a task standing on this stack is one a host may not force-unwind.
    // See [`HelperFrame`].
    let _frame = HelperFrame::enter();
    // `rule:errors/on-limit`'s memory limit, asked *before* the body: a member
    // that has already run holds a `Value` this frame would then have to
    // release on a path nothing else takes, and refusing in front of the
    // allocation is what [`affordable`]'s own doc comment says this seam is
    // for. The `Ok(Err(..))` arm below asks it a second time, on the one way
    // out of a body that leaves no such `Value` behind.
    //
    // Not the only place it is asked at all: [`crate::budget`] arms the
    // allocator with this request's ceiling, so an allocation that crosses it
    // — or is refused in front of it — raises
    // [`SafepointFlags::MEMORY_LIMIT`] and the program is stopped at its next
    // back edge. What this seam still answers alone is growth that reaches no
    // back edge, and what it answers in every case is that no member's body
    // runs past the ceiling.
    //
    // What it costs an uncapped request — every context with no configuration,
    // which is every test's — is one compare against a zero field and one
    // thread-local load: see [`Ctx::over_memory_limit`].
    //
    // The check, the collection and the limit handler run inside the same
    // `catch_unwind` as the body. Each is Rust that can panic, and an unwind
    // out of this frame into the JIT frame above would abort the process.
    // `Err` carries a status already recorded on the context.
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| -> Result<Value, i32> {
        #[expect(
            unsafe_code,
            reason = "the caller guarantees `ctx` is valid for this call; this \
                      borrow ends before the next one below is taken"
        )]
        let breach = unsafe { &*ctx }.memory_breach();
        if let Some(fault) = breach {
            #[expect(unsafe_code, reason = "same contract, and the borrow above has ended")]
            let ctx = unsafe { &mut *ctx };
            // The ceiling's second chance, and it is asked only here — on the one
            // path that was about to stop the request — so a member call under the
            // ceiling pays nothing for the collector's existence. What was asked
            // for is a walk of this context's cyclic garbage
            // (`crate::object::collect`), and the counter is read again after it:
            // bytes a dead cycle was holding are the request's again, and the
            // member's body runs. `Ctx::collect_if_asked` owns why the ask can
            // only have come from this ceiling or the collect threshold under it.
            let breach = if ctx.collect_if_asked() {
                ctx.memory_breach()
            } else {
                Some(fault)
            };
            if let Some(fault) = breach {
                return Err(report_memory_breach(ctx, fault));
            }
        }
        #[expect(
            unsafe_code,
            reason = "the caller guarantees `ctx` is valid for this call and \
                      `args` points at `arity` values; the zero-arity case is \
                      split out because `from_raw_parts` rejects a null \
                      pointer even for an empty slice"
        )]
        let (ctx, args) = unsafe {
            (
                &mut *ctx,
                if arity == 0 {
                    &[][..]
                } else {
                    std::slice::from_raw_parts(args, arity)
                },
            )
        };
        // A request whose cancellation was noticed runs no other member. A
        // member that waited and then calls program code is the way here: the
        // code's first member call ends it. What this and the question after the
        // body cost: one load each per member call.
        if ctx.cancelled() {
            return Err(stopped_by_cancellation(ctx, Err(OK)));
        }
        // Inside `catch_unwind`, so an injected fault is contained exactly the
        // way a real helper bug would be — which is the only thing this hook
        // exists to demonstrate. See `crate::ctx::FaultSite`.
        assert!(
            !ctx.take_armed_helper_panic(),
            "internal error: injected helper panic (--fault-inject=helper-panic)"
        );
        #[cfg(debug_assertions)]
        let peak_before = crate::budget::peak_bytes();
        let result = body(ctx, args);
        // A body that failed with `Fault::Pending` passes on a callee's fault,
        // and the callee was checked in its own frame.
        #[cfg(debug_assertions)]
        if !matches!(result, Err(Fault::Pending(_))) {
            if OWNS && result.is_ok() {
                crate::owned::Taken::run(|| overshoot_backstop::<F>(ctx, peak_before));
            } else {
                overshoot_backstop::<F>(ctx, peak_before);
            }
        }
        let result = result.map_err(|fault| match ctx.memory_breach() {
            // A member that failed *while* the request crossed its ceiling
            // reports the ceiling and not its own error. A refused allocation
            // is what a fallible producer reads as "no room", and one that
            // words that as a throw would otherwise hand the program a `catch`
            // to carry on from — which is the whole of what
            // `rule:errors/escalation-ladder` puts a resource limit above. The
            // question is asked on this arm and not on the `Ok` one for the
            // reason the comment ahead of the body gives: there is no result
            // `Value` to release here.
            Some(breach) => report_memory_breach(ctx, breach),
            // A member that failed past the wall deadline reports the wall
            // time and not its own error, after the memory question. Its wait
            // had no `Ctx` to end through, such as a socket read inside a
            // driver, so the park funnel ended it with an I/O error, and that
            // error is a stop and not something a `catch` may carry on from
            // (`rule:errors/on-limit`). A `Fault::Pending` was checked in the
            // callee's frame. Cost: one load, and one clock read under a
            // `wall_time`, per member call that fails.
            None if !matches!(fault, Fault::Pending(_)) && ctx.past_wall_bound() => {
                let breach = ctx.wall_time_breach();
                record_fault(ctx, breach)
            }
            None => record_fault(ctx, fault),
        });
        // The task was cancelled while the body waited, and the body may have
        // ignored it, as a wait for a blocking job must. Neither its result nor
        // its throw reaches the program
        // (`rule:concurrency/cancellation-runs-no-user-code`). An owning entry
        // asked before it took its subject, and may not fail after that.
        if ctx.cancelled() && !(OWNS && result.is_ok()) {
            return Err(stopped_by_cancellation(ctx, result));
        }
        result
    }));

    match outcome {
        Ok(Ok(value)) => {
            #[expect(
                unsafe_code,
                reason = "the caller guarantees `out` is writable for one Value"
            )]
            unsafe {
                out.write(value);
            }
            OK
        }
        Ok(Err(status)) => status,
        Err(payload) => {
            #[expect(
                unsafe_code,
                reason = "same contract as above; the borrow taken inside the Rust \
                          closure has ended, so this one cannot alias it"
            )]
            let ctx = unsafe { &mut *ctx };
            contained_panic(ctx, payload)
        }
    }
}

/// Ends a member of a cancelled request: releases the value it returned or drops
/// the error it threw, and gives the status that stops the request. A member that
/// already stopped the request, or exited, keeps its own status.
#[cold]
pub(crate) fn stopped_by_cancellation(ctx: &mut Ctx, result: Result<Value, i32>) -> i32 {
    match result {
        #[expect(
            unsafe_code,
            reason = "a member's result is one reference that its caller owns, and \
                      this frame does not pass it on"
        )]
        Ok(value) => drop(unsafe { crate::OwnedValue::from_raw(value) }),
        Err(status @ (FATAL | EXITED)) => return status,
        Err(_) => {}
    }
    let stop = ctx.cancel();
    record_fault(ctx, stop)
}

/// Runs `slow` inside `catch_unwind`, and turns a panic into the request's
/// `FATAL`.
///
/// For the primitives that take a context and return a status, outside the
/// helper ABI: `crate::nvs_safepoint`, `crate::nvs_stack_check`,
/// `crate::nvs_debug_site`, `crate::nvs_debug_throw` and
/// `crate::nvs_deprecated_use`, and the `invoke` of a native callable. Each is
/// `extern "C"`, so an unwind out of it would abort the process.
/// `rule:errors/helper-abi` is why a panic stops one request and never the
/// worker.
///
/// # Safety
///
/// `ctx` must be non-null, aligned, and valid for the duration of the call, and
/// no other reference to the context may be used until this returns: `slow` and
/// the report of a panic each get the one `&mut`.
#[expect(
    unsafe_code,
    reason = "the pointer's validity and that nothing else borrows the context are the \
              caller's obligation and cannot be expressed in the signature"
)]
pub(crate) unsafe fn contain_panic(ctx: *mut Ctx, slow: impl FnOnce(&mut Ctx) -> i32) -> i32 {
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
        #[expect(
            unsafe_code,
            reason = "the caller guarantees `ctx` is valid for this call and that nothing \
                      else borrows it"
        )]
        slow(unsafe { &mut *ctx })
    }));
    outcome.unwrap_or_else(|payload| {
        #[expect(
            unsafe_code,
            reason = "same contract; the borrow taken inside the closure has ended"
        )]
        contained_panic(unsafe { &mut *ctx }, payload)
    })
}

/// A debug build's check, after a member's body, that the call did not take
/// the request past [`Ctx::overshoot_bound`].
///
/// A member that grows without asking the budget is stopped only at the next
/// poll, and by then it may have held many times its ceiling. This panics
/// naming the member, so the first Rust test or debug-built `nvs` run that
/// calls it under a ceiling reports it. The member's name is the body's
/// closure type, which names the helper it was written in. Only a call that
/// raised the mark is checked, so a later call is never blamed for an earlier
/// one's peak. A body that returns `Fault::Pending` is not checked either: it
/// waits on a callback, so the peak may be the callee's. The panic is
/// contained by [`run_helper`]'s `catch_unwind` as
/// any helper bug is, and a result the body returned is not released on that
/// path.
///
/// What it costs: two thread-local loads per member call in a debug build,
/// and nothing in a release build, which does not compile it.
#[cfg(debug_assertions)]
fn overshoot_backstop<F>(ctx: &Ctx, peak_before: isize) {
    if crate::budget::peak_bytes() <= peak_before {
        return;
    }
    let Some(bound) = ctx.overshoot_bound() else {
        return;
    };
    let held = ctx.memory_held(crate::budget::live_bytes());
    assert!(
        held <= bound,
        "internal error: {} held {held} bytes inside one call, past {bound} bytes \
         (one and a half times the memory ceiling of {} plus 8 MiB)",
        std::any::type_name::<F>(),
        ctx.memory_limit().saturating_add(ctx.fatal_reserve()),
    );
}

/// The status a panic caught under a JIT frame becomes: the panic's message as
/// the request's pending `FATAL`.
fn contained_panic(ctx: &mut Ctx, payload: Box<dyn std::any::Any + Send>) -> i32 {
    if Teardown::in_progress() {
        // Not a helper bug: this thread is tearing a task's stack down
        // and the unwind belongs to it. A helper is on that stack
        // whenever a member *parks* — `Core\Time::sleep` through
        // [`crate::host::Host::sleep`] is one — and a cancelled
        // task is resumed into a forced unwind rather than into its
        // body, so the unwind passes through this frame on its way out.
        // Containing it here would hand `FATAL` back to the frames
        // above, which would run on during a teardown. See
        // [`Teardown`], and `run_task` below, which makes the same test
        // for the same reason.
        panic::resume_unwind(payload);
    }
    ctx.note_panic();
    ctx.set_pending(panic_message(&*payload));
    FATAL
}

/// Runs `rule:errors/on-limit`'s handler for `breach` and answers the status
/// the breach becomes.
///
/// Two seams ask the same question and owe the same answer: [`run_helper`]
/// ahead of a member's body, and the way out of a body that failed. The handler
/// is what the program gets instead of the member the call was for, and it runs
/// before the breach becomes the status the caller sees, so a fault of its own
/// is overwritten by [`record_fault`] rather than reported in place of the
/// limit. `Ctx::run_limit_handler` owns the zero-retry rule that keeps the
/// handler's own first helper call from arriving back here and calling it a
/// second time.
fn report_memory_breach(ctx: &mut Ctx, breach: Fault) -> i32 {
    ctx.run_limit_handler(crate::Limit::Memory);
    record_fault(ctx, breach)
}

/// The status a write refused by `rule:errors/on-limit`'s memory ceiling
/// becomes, for a primitive whose signature already carries one.
///
/// The same two lines [`run_helper`] takes ahead of a member's body — the
/// handler, then the breach as a `FATAL` no `catch` sees — reached from a
/// helper that holds a `ctx` and a status but has no [`Fault`] of its own to
/// hand back. `crate::array::nvs_array_append` and `nvs_array_spread` are the
/// callers: the array writes that do not have to answer a degenerate value,
/// because they can say what happened.
pub(crate) fn report_refusal(ctx: &mut Ctx) -> i32 {
    match ctx.memory_breach() {
        Some(breach) => report_memory_breach(ctx, breach),
        // The refusal has already been taken from the request — `take_refusal`'s
        // two callers are the context that ends and the handler lent a slice to
        // report with — so there is nothing left to record and the only thing
        // the caller owes is the write it did not make.
        None => OK,
    }
}

/// Records `fault` on `ctx` and answers the status it becomes.
///
/// [`run_helper`]'s own translation, extracted because a second caller reaches
/// it from outside the helper ABI: [`crate::dispatch::construct_and_call`],
/// which runs compiled code with no helper frame around it and still owes the
/// context the same record. Two copies of this match would be two answers to
/// "what did a `Fault::Fatal` leave behind".
pub(crate) fn record_fault(ctx: &mut Ctx, fault: Fault) -> i32 {
    match fault {
        Fault::Thrown(class, message) => {
            ctx.set_pending_as(class, message);
            THROWN
        }
        Fault::ThrownWithSlots(class, message, slots) => {
            #[expect(
                unsafe_code,
                reason = "`Fault::thrown_with_slots` alone builds this variant. Its \
                          caller transferred these references, gave each slot its \
                          declared type and named every slot that must be named. \
                          `raise_with_slots` moves each reference on into the \
                          exception object's slot or releases it"
            )]
            unsafe {
                ctx.raise_with_slots(class, &message, &slots.into_vec());
            }
            THROWN
        }
        Fault::Fatal(message) => {
            ctx.set_pending(message);
            FATAL
        }
        // Nothing to record: the callee that failed already did, and this
        // frame has nothing of its own to add — see `Fault::Pending`.
        Fault::Pending(status) => status,
    }
}

/// Recovers a panic's message, so a contained bug says what it was.
///
/// `pub(crate)` for [`crate::floor::install_panic_hook`], which reads the same
/// payload one moment earlier: a hook and this boundary reporting one panic
/// under two different messages is the divergence `crate::floor`'s module doc
/// exists to prevent, applied to the payload rather than to the record.
pub(crate) fn panic_message(
    payload: &(dyn std::any::Any + Send),
) -> std::borrow::Cow<'static, str> {
    if let Some(message) = payload.downcast_ref::<&'static str>() {
        std::borrow::Cow::Borrowed(*message)
    } else if let Some(message) = payload.downcast_ref::<String>() {
        std::borrow::Cow::Owned(message.clone())
    } else {
        std::borrow::Cow::Borrowed("internal error: a runtime helper panicked")
    }
}

/// Defines a runtime helper with Novis's calling convention.
///
/// The body is written against safe references — `&mut Ctx` and a `&[Value]`
/// of exactly the declared arity — and returns a [`HelperResult`]. Everything
/// else (the `extern "C"` signature, the `catch_unwind` wrapper, writing the
/// result through `out`, recording a message in [`Ctx`]) is supplied.
///
/// ```
/// use nvs_runtime::{Ctx, Fault, Value, call, nvs_helper};
///
/// nvs_helper! {
///     /// Doubles an `int`.
///     fn nvs_double(_ctx, args: [1]) {
///         let n = args[0].as_int().ok_or_else(|| Fault::fatal("not an int"))?;
///         Ok(Value::int(n * 2))
///     }
/// }
///
/// fn main() {
///     let mut ctx = Ctx::buffered();
///     assert_eq!(call(nvs_double::HELPER, &mut ctx, &[Value::int(21)]).unwrap().as_int(), Some(42));
/// }
/// ```
///
/// A helper is an item at module level: the module of its name refers to it
/// through `super::`, so a helper declared inside a function body does not
/// compile.
///
/// # A helper that releases an argument
///
/// `unsafe fn` in place of `fn` says that the body releases a reference its
/// caller gave it. Such a helper has no `HELPER`, because a second safe
/// [`call`](crate::call) with the same value would free it twice.
///
/// `unsafe fn name(ctx, args: [n]), takes on OK { … }` says more: the reference is
/// the helper's on `OK` alone, and the caller releases it on every other
/// status. [`run_consuming_helper`](crate::run_consuming_helper) then returns
/// `OK` for every finished body, also in a cancelled request.
///
/// `unsafe fn name(ctx, args: [n]), releases receiver { … }` is a member that a
/// virtual call reaches, such as a walk's `advance`. The body reads its receiver
/// borrowed, and [`run_releasing_helper`](crate::run_releasing_helper) releases it
/// afterwards.
///
/// # The owning form
///
/// A member that owns its subject (`crate::owned`'s module doc states the
/// protocol) is written as `check` and `apply`. `check` is the body after
/// `-> Plan, owns Subject`, and `apply` follows it:
///
/// ```
/// use nvs_runtime::{Ctx, Fault, NvsStr, OwnedValue, Value, call, nvs_helper};
///
/// nvs_helper! {
///     /// Returns its string unchanged.
///     fn nvs_same(_ctx, args: [1]) -> Value, owns NvsStr {
///         args[0].as_text().ok_or_else(|| Fault::fatal("not a string"))?;
///         Ok(Value::null())
///     } apply(_plan, subject) {
///         Value::str(subject)
///     }
/// }
///
/// # fn main() {
/// let mut ctx = Ctx::buffered();
/// let text = OwnedValue::text("kept");
/// let same = call(nvs_same::HELPER, &mut ctx, &[text.get()]).unwrap();
/// // SAFETY: the call returns one reference, and nothing else releases it.
/// let same = unsafe { OwnedValue::from_raw(same) };
/// assert_eq!(same.get().as_text(), Some("kept"));
/// # }
/// ```
///
/// The form puts `apply` in a module named after the helper, which reads the
/// enclosing module's names, so the macro is written at module level.
///
/// `check` reads the arguments borrowed and returns `Result<Plan, Fault>`;
/// `apply` takes the plan and the owned subject and returns a `Value`. The form
/// takes the subject from argument slot 0, and an instance member, whose
/// receiver is slot 0, writes `owns Subject, at 1`. The form
/// emits the member's own symbol, which borrows as every helper does, and a
/// module of the same name holding both halves, the owning entry `owned`
/// (exported as `<symbol>_owned`) and `entry()`, the [`crate::Entry`] its
/// stdlib module's `address` returns.
#[macro_export]
macro_rules! nvs_helper {
    (
        $(#[$meta:meta])*
        fn $name:ident($ctx:ident, $args:ident: [$arity:expr]) -> $plan:ty, owns $subject_ty:ty $(, at $slot:literal)?
        $check:block
        apply($plan_arg:ident, $subject:ident) $apply:block
    ) => {
        $(#[$meta])*
        ///
        /// # Safety
        ///
        /// `ctx`, `args` and `out` must each be non-null, aligned and valid for
        /// the duration of the call; `args` must point at as many values as
        /// this helper's arity; and `out` must be writable. Each value must be
        /// live for the call and of the type the member declares for its slot,
        /// and the caller keeps every reference. Compiled Novis code
        /// satisfies this by construction. A hand caller passes the module's
        /// `HELPER` to [`call`](crate::call), which checks the count.
        #[allow(
            unsafe_code,
            reason = "a runtime helper's signature is fixed by `rule:errors/propagation`; the \
                      pointer contract cannot be expressed in the type, so the \
                      function is honestly marked unsafe"
        )]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(
            ctx: *mut $crate::Ctx,
            args: *const $crate::Value,
            out: *mut $crate::Value,
        ) -> i32 {
            let arity: usize = $name::ARITY;
            let body = |ctx: &mut $crate::Ctx, args: &[$crate::Value]| {
                $crate::run_borrowed::<$subject_ty, $plan>(ctx, args, $name::SLOT, $name::check, $name::apply)
            };
            #[allow(
                unsafe_code,
                reason = "the caller's contract is exactly `run_helper`'s"
            )]
            unsafe {
                $crate::run_helper(ctx, args, arity, out, body)
            }
        }

        #[doc = concat!("The two halves of [`", stringify!($name), "`] and its owning entry.")]
        pub mod $name {
            #[allow(unused_imports, reason = "the halves are written in the parent's scope")]
            use super::*;

            /// The argument slot of the subject.
            pub const SLOT: usize = 0 $(+ $slot)?;

            /// The number of argument slots both entries read.
            pub const ARITY: usize = $arity;

            const _: () = assert!(SLOT < ARITY, "the subject's slot is one of the helper's arguments");

            /// The borrowing entry and its arity, for [`call`](crate::call).
            #[allow(
                unsafe_code,
                reason = "the entry reads exactly `ARITY` slots, the count it is paired with"
            )]
            pub const HELPER: $crate::Helper = unsafe { $crate::Helper::new(super::$name, ARITY) };

            /// Reads every argument borrowed and returns the plan, or the
            /// fault the subject is left with its caller on.
            ///
            /// # Errors
            ///
            /// What the member throws.
            pub fn check(
                $ctx: &mut $crate::Ctx,
                $args: &[$crate::Value],
            ) -> ::core::result::Result<$plan, $crate::Fault> $check

            /// Makes the result from the plan and the owned subject.
            #[must_use]
            pub fn apply($plan_arg: $plan, $subject: $subject_ty) -> $crate::Value $apply

            /// The entry that takes the first argument's reference.
            ///
            /// # Safety
            ///
            /// As the borrowed entry's, and the caller must have transferred
            /// the first argument's reference. It releases that reference
            /// again only when this returns a status other than `OK`.
            #[allow(
                unsafe_code,
                reason = "a runtime helper's signature is fixed by `rule:errors/propagation`, \
                          and the transferred reference is this entry's contract"
            )]
            #[unsafe(export_name = concat!(stringify!($name), "_owned"))]
            pub unsafe extern "C" fn owned(
                ctx: *mut $crate::Ctx,
                args: *const $crate::Value,
                out: *mut $crate::Value,
            ) -> i32 {
                let arity: usize = ARITY;
                #[allow(
                    unsafe_code,
                    reason = "the caller transferred the first argument's reference"
                )]
                let body = |ctx: &mut $crate::Ctx, args: &[$crate::Value]| unsafe {
                    $crate::run_owned::<$subject_ty, $plan>(ctx, args, SLOT, check, apply)
                };
                #[allow(
                    unsafe_code,
                    reason = "the caller's contract is exactly `run_owning_helper`'s"
                )]
                unsafe {
                    $crate::run_owning_helper(ctx, args, arity, out, body)
                }
            }

            /// Both entries, as the stdlib module's `address` returns them.
            #[must_use]
            pub fn entry() -> $crate::Entry {
                $crate::Entry {
                    address: (super::$name as *const ()).cast(),
                    arity: ARITY,
                    owned: Some($crate::Owned {
                        symbol: concat!(stringify!($name), "_owned"),
                        address: (owned as *const ()).cast(),
                        slot: SLOT,
                    }),
                }
            }
        }
    };
    (
        $(#[$meta:meta])*
        fn $name:ident($ctx:ident, $args:ident: [$arity:expr]) $body:block
    ) => {
        $crate::nvs_helper! {
            @entry run_helper
            $(#[$meta])*
            ///
            /// # Safety
            ///
            /// `ctx`, `args` and `out` must each be non-null, aligned and valid for
            /// the duration of the call; `args` must point at as many values as
            /// this helper's arity; and `out` must be writable. Each value must be
            /// live for the call and have the type this helper reads from its
            /// slot, and the caller keeps every reference. Compiled
            /// Novis code satisfies this by construction. A hand caller passes the
            /// module's `HELPER` to [`call`](crate::call), which checks the count.
            fn $name($ctx, $args) $body
        }

        #[doc = concat!("The arity of [`", stringify!($name), "`](fn@", stringify!($name), "), paired with it for [`call`](crate::call).")]
        pub mod $name {
            #[allow(unused_imports, reason = "the arity may name a constant of the parent's scope")]
            use super::*;

            /// The number of argument slots the helper reads.
            pub const ARITY: usize = $arity;

            /// The helper and its arity, for [`call`](crate::call).
            #[allow(
                unsafe_code,
                reason = "the helper reads exactly `ARITY` slots, the count it is paired with"
            )]
            pub const HELPER: $crate::Helper = unsafe { $crate::Helper::new(super::$name, ARITY) };

            /// The helper's address and its arity, for the table that lists its symbol.
            #[allow(dead_code, reason = "a helper of a test is in no table")]
            pub const ENTRY: $crate::Borrowed =
                $crate::Borrowed::new((super::$name as *const ()).cast(), ARITY);
        }
    };
    (
        $(#[$meta:meta])*
        unsafe fn $name:ident($ctx:ident, $args:ident: [$arity:expr]) $body:block
    ) => {
        $crate::nvs_helper! { @consuming run_helper $(#[$meta])* fn $name($ctx, $args: [$arity]) $body }
    };
    (
        $(#[$meta:meta])*
        unsafe fn $name:ident($ctx:ident, $args:ident: [$arity:expr]), takes on OK $body:block
    ) => {
        $crate::nvs_helper! {
            @consuming run_consuming_helper $(#[$meta])* fn $name($ctx, $args: [$arity]) $body
        }
    };
    (
        $(#[$meta:meta])*
        unsafe fn $name:ident($ctx:ident, $args:ident: [$arity:expr]), releases receiver $body:block
    ) => {
        $crate::nvs_helper! {
            @consuming run_releasing_helper $(#[$meta])* fn $name($ctx, $args: [$arity]) $body
        }
    };
    (
        @consuming $runner:ident
        $(#[$meta:meta])*
        fn $name:ident($ctx:ident, $args:ident: [$arity:expr]) $body:block
    ) => {
        $crate::nvs_helper! {
            @entry $runner
            $(#[$meta])*
            ///
            /// # Safety
            ///
            /// `ctx`, `args` and `out` must each be non-null, aligned and valid for
            /// the duration of the call; `args` must point at as many values as
            /// this helper's arity; and `out` must be writable. Each value must be
            /// live and have the type this helper reads from its slot. The caller
            /// must have transferred each reference this helper says it consumes,
            /// and it keeps every other one for the call. Compiled
            /// Novis code satisfies this by construction. A hand caller uses
            /// [`call_unchecked`](crate::call_unchecked).
            fn $name($ctx, $args) $body
        }

        #[doc = concat!("The arity of [`", stringify!($name), "`](fn@", stringify!($name), "). It has no `HELPER`, because the helper releases a reference its caller gives it.")]
        pub mod $name {
            #[allow(unused_imports, reason = "the arity may name a constant of the parent's scope")]
            use super::*;

            /// The number of argument slots the helper reads.
            pub const ARITY: usize = $arity;

            /// The helper's address and its arity, for the table that lists its symbol.
            #[allow(dead_code, reason = "a helper of a test is in no table")]
            pub const ENTRY: $crate::Borrowed =
                $crate::Borrowed::new((super::$name as *const ()).cast(), ARITY);
        }
    };
    (
        @entry $runner:ident
        $(#[$meta:meta])*
        fn $name:ident($ctx:ident, $args:ident) $body:block
    ) => {
        $(#[$meta])*
        #[allow(
            unsafe_code,
            reason = "a runtime helper's signature is fixed by `rule:errors/propagation`; the \
                      pointer contract cannot be expressed in the type, so the \
                      function is honestly marked unsafe"
        )]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(
            ctx: *mut $crate::Ctx,
            args: *const $crate::Value,
            out: *mut $crate::Value,
        ) -> i32 {
            // The arity and the body are bound outside the `unsafe` block, so
            // nothing a caller of this macro wrote is ever *inside* one — the
            // block covers exactly the runner's pointer contract and nothing
            // else.
            let arity: usize = $name::ARITY;
            let body = |$ctx: &mut $crate::Ctx, $args: &[$crate::Value]| $body;
            #[allow(
                unsafe_code,
                reason = "the caller's contract is exactly the runner's"
            )]
            unsafe {
                $crate::$runner(ctx, args, arity, out, body)
            }
        }
    };
}

/// Calls a runtime helper from Rust, safely.
///
/// `helper` is the `HELPER` constant [`nvs_helper!`](crate::nvs_helper) emits
/// beside every helper, as in `call(nvs_core_x::HELPER, &mut ctx, &args)`.
/// `args` is the helper's argument list, and its length must equal the
/// helper's arity. This is what makes the call sound: the helper reads exactly
/// that many slots, so it never reads past the slice.
///
/// Hand callers use it: tests, and host code that calls one helper directly.
/// It is off the request path. Compiled code calls helpers through the native
/// call the code generator writes, and the runtime calls compiled functions
/// through [`call_unchecked`]. The cost over that is one length comparison.
///
/// # Panics
///
/// When `args.len()` differs from the helper's arity. The message names both
/// counts.
///
/// # Errors
///
/// The [`THROWN`] or [`FATAL`] status, with the message left in `ctx` for the
/// caller to [`Ctx::take_pending`].
#[expect(
    unsafe_code,
    reason = "`Helper::new`'s contract is that the helper reads at most `arity` slots, \
              and the assert makes `args` exactly that long"
)]
pub fn call(helper: Helper, ctx: &mut Ctx, args: &[Value]) -> Result<Value, i32> {
    assert_eq!(
        args.len(),
        helper.arity(),
        "a helper call passed {} arguments to a helper that reads {}",
        args.len(),
        helper.arity()
    );
    // SAFETY: the helper reads `helper.arity()` slots, and `args` has that many.
    unsafe { call_unchecked(helper.function(), ctx, args) }
}

/// Calls a compiled function or a helper from Rust, with no check of the slot
/// count.
///
/// The runtime's own callers use it: [`crate::dispatch`], [`crate::callable`],
/// the object table and `nvs_codegen::Unit`'s entry points. Each one takes the
/// slot count from where the callee's arity is recorded, such as a class
/// table or a callable's arity. This is the request path's code, and it does
/// nothing beyond the native call: no check and no extra work.
///
/// `args` is passed through **exactly as given**: it is the callee's ABI slot
/// array, not its argument list, and the two differ for a compiled method by
/// the implicit receiver [`NvsFn`] describes. A helper's slots are its
/// arguments and nothing else; a method's slot 0 is its receiver and its
/// parameters start at slot 1.
///
/// # Safety
///
/// `args.len()` is at least the number of slots `function` reads. For a
/// compiled method, that count includes the receiver's slot. Each value is
/// live and has the type `function` reads from its slot. The caller has
/// transferred each reference `function` releases.
///
/// # Errors
///
/// The [`THROWN`] or [`FATAL`] status, with the message left in `ctx` for the
/// caller to [`Ctx::take_pending`].
#[expect(
    unsafe_code,
    reason = "the slot count cannot be checked here, so it is this function's contract; \
              every pointer it builds is derived from a live Rust reference"
)]
pub unsafe fn call_unchecked(function: NvsFn, ctx: &mut Ctx, args: &[Value]) -> Result<Value, i32> {
    let mut out = Value::null();
    // What the release path reaches a context through, since a decrement
    // carries none — `crate::ctx::CurrentCtx` owns the argument.
    let _current = crate::ctx::CurrentCtx::install(ctx);
    // SAFETY: the pointers come from live references, and this function's
    // contract covers the slot count.
    let status = unsafe { function(&raw mut *ctx, args.as_ptr(), &raw mut out) };
    if status == OK { Ok(out) } else { Err(status) }
}

/// What a task's root was running, and therefore who owns a panic that
/// reaches it.
///
/// `rule:http-server/containment-does-not-end-at-the-helper`
/// splits containment's two outcomes on exactly this question and on
/// nothing else, so it is the whole of what [`run_task`] has to be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskRoot {
    /// A request. Everything the fault touched belongs to that request and is
    /// released wholesale with its arena, so the request fails through
    /// `rule:errors/escalation-ladder`'s ladder
    /// as an internal panic and the worker's other in-flight requests are
    /// untouched.
    Request,
    /// Worker-owned work with no request beneath it — the accept loop, the
    /// HTTP reader, the compiled-unit cache index. There is nothing to charge
    /// the fault to and the state that faulted is shared, so the worker is
    /// **retired**: it stops accepting, its in-flight requests finish under the
    /// existing drain, and a replacement is started.
    Worker,
}

/// A panic that reached a task's root and was contained there.
#[derive(Debug, Clone)]
pub struct TaskPanic {
    message: std::borrow::Cow<'static, str>,
    root: TaskRoot,
}

impl TaskPanic {
    /// The payload's own text, or a generic message for a payload that is
    /// neither `&'static str` nor `String` — the same recovery the helper
    /// boundary makes.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// What the task's root was running.
    #[must_use]
    pub const fn root(&self) -> TaskRoot {
        self.root
    }

    /// Whether this fault retires the worker, which is `rule:http-server/containment-does-not-end-at-the-helper`'s split
    /// and the only decision a caller has to make from one of these.
    #[must_use]
    pub const fn retires_worker(&self) -> bool {
        matches!(self.root, TaskRoot::Worker)
    }
}

impl std::fmt::Display for TaskPanic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Runs a task's root under the **outer** containment boundary.
///
/// [`nvs_helper!`]'s wrapper contains a panic raised beneath a JIT frame, and
/// that stays exactly where it is: it is the inner boundary, it reports through
/// [`Ctx`] as [`FATAL`], and a fault it catches never reaches here. This one
/// exists for the code a worker runs with no helper frame under it at all —
/// `rule:http-server/containment-does-not-end-at-the-helper` — and it is applied by whatever spawns the task rather than
/// written per call site, for the same reason the macro exists: a boundary a
/// contributor can forget is not a boundary.
///
/// Two rules travel with it, and neither is discharged here because neither is
/// a wrapper:
///
/// * **Nothing on a teardown path may panic.** A panic raised while a panic is
///   unwinding calls `abort()` before any `catch_unwind` — this one included —
///   is consulted, so a `Drop` that can fail turns a contained fault into an
///   uncontained one. What holds it is that Novis's teardown runs no user code
///   and no fallible operation: [`crate::release`]'s module doc is that rule's
///   home.
/// * **Teardown is iterative, never recursive.** Held by the same worklist, and
///   pinned by `object::tests::a_deep_chain_is_freed_without_recursing` and
///   `array::tests::a_deeply_nested_array_releases_without_recursing`.
///
/// It costs nothing on the path that does not panic, and it is one wrap per
/// *task* rather than one per call.
///
/// # Errors
///
/// The contained panic, carrying its message and the [`TaskRoot`] that decides
/// whether the worker survives it.
pub fn run_task<T, F>(root: TaskRoot, body: F) -> Result<T, TaskPanic>
where
    F: FnOnce() -> T,
{
    panic::catch_unwind(AssertUnwindSafe(body)).map_err(|payload| {
        if Teardown::in_progress() {
            // Not a fault: the host is tearing this task's stack down and the
            // unwind belongs to it. See `Teardown`.
            panic::resume_unwind(payload);
        }
        TaskPanic {
            message: panic_message(&*payload),
            root,
        }
    })
}

thread_local! {
    /// How many [`Teardown`] guards this thread is inside. A counter rather
    /// than a flag because tearing down one task's stack can drop a value that
    /// tears down another's.
    static TEARDOWN_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Marks the calling thread as tearing a task's stack down, so that
/// [`run_task`] lets an unwind through instead of containing it.
///
/// **This is the one hole in the outer containment boundary, and it is not
/// optional.** A stackful coroutine that is dropped while suspended is torn
/// down by unwinding its stack, and the mechanism that does it raises a panic
/// carrying a private marker which it catches again at the coroutine's root. A
/// `catch_unwind` in the way — [`run_task`]'s, which sits under every task root
/// — would swallow that marker and report the teardown as a task panic, and the
/// code after the boundary would then run on a task that is being torn down.
/// `corosensei` takes the coroutine returning from there as the end of the
/// unwind, and throws the marker again at each suspension it reaches first, so
/// nothing stops that code: the window is what keeps a teardown to native
/// `Drop`.
///
/// It is *narrow* on purpose: the guard is held only across the drop of a
/// suspended task, by the host that is doing the dropping, on the thread doing
/// it. Nothing script-level runs inside the window —
/// `rule:concurrency/cancellation-runs-no-user-code`'s
/// "cancellation runs no user code" is untouched, because what unwinds is
/// native `Drop` code, which that section already permits and requires.
///
/// A genuine panic raised inside the window is propagated rather than
/// contained. That is the correct answer: it is a panic in teardown, which
/// [`crate::release`]'s module doc rules out by construction, and containing
/// one would hide the very thing that rule exists to prevent.
#[derive(Debug)]
pub struct Teardown(());

impl Teardown {
    /// Enters the window. It ends when the returned guard is dropped.
    #[must_use]
    pub fn enter() -> Self {
        TEARDOWN_DEPTH.with(|depth| depth.set(depth.get() + 1));
        Self(())
    }

    /// Whether this thread is inside one.
    #[must_use]
    pub fn in_progress() -> bool {
        TEARDOWN_DEPTH.with(std::cell::Cell::get) > 0
    }
}

impl Drop for Teardown {
    fn drop(&mut self) {
        TEARDOWN_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

thread_local! {
    /// How many helper frames the stack this thread is *running on* carries.
    ///
    /// Running on, not "has ever entered": [`HelperFrame::take`] moves the count
    /// off the thread at a stack switch and [`HelperFrame::restore`] puts it
    /// back, so a task suspended inside a helper does not make its neighbour
    /// look as if it were inside one.
    static HELPER_FRAMES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// A frame a forced unwind may not cross, counted for as long as the helper
/// runs.
///
/// [`Teardown`] above is how an unwind gets *through* [`run_task`]'s
/// containment boundary. This is the question that has to be asked before one
/// is started at all: **a helper's entry point is `extern "C"`**, and an unwind
/// leaving one aborts the process rather than continuing outwards — as does an
/// unwind through the compiled Novis frames underneath it, which carry no
/// unwind tables. A host that cancels a task standing on such a stack therefore
/// may not unwind it; it has to resume the task and let it die by
/// `rule:errors/propagation`'s return status at
/// its next safepoint, which is
/// `rule:concurrency/cancellation-runs-no-user-code`'s
/// rule reached the only way this stack allows. `nvs-host`'s scheduler module
/// owns that decision and is this type's only consumer.
///
/// **What it spends:** two thread-local word accesses per helper call, on a
/// `Cell<u32>` with a `const` initializer — the same cost class as
/// [`crate::ctx::CurrentCtx`]'s pair, bought for the same reason. The
/// alternative is asking the *caller* to declare what its stack looks like at
/// every park site, which is exactly the kind of invariant AGENTS.md's priority
/// ordering says not to spend.
#[derive(Debug)]
#[must_use = "the frame is counted only while this guard lives"]
pub struct HelperFrame(());

impl HelperFrame {
    /// Counts one helper frame until the guard is dropped.
    pub fn enter() -> Self {
        HELPER_FRAMES.with(|frames| frames.set(frames.get().saturating_add(1)));
        Self(())
    }

    /// Whether the stack running right now carries one.
    #[must_use]
    pub fn on_this_stack() -> bool {
        HELPER_FRAMES.with(std::cell::Cell::get) > 0
    }

    /// Takes the count off the thread, answering what it was.
    ///
    /// For a stack switch and nothing else: the count describes one stack, and
    /// the coroutine that is about to give the core back is taking its stack
    /// with it. The switch's other side owes a [`HelperFrame::restore`] of the
    /// same number — unless it never comes back, in which case the guards on
    /// that stack drop against a count that is already zero, which saturates.
    #[must_use]
    pub fn take() -> u32 {
        HELPER_FRAMES.with(|frames| frames.replace(0))
    }

    /// Puts back what [`HelperFrame::take`] answered.
    pub fn restore(frames: u32) {
        HELPER_FRAMES.with(|slot| slot.set(frames));
    }
}

impl Drop for HelperFrame {
    fn drop(&mut self) {
        HELPER_FRAMES.with(|frames| frames.set(frames.get().saturating_sub(1)));
    }
}

#[cfg(test)]
mod tests {
    // `nvs_helper!` emits `pub` entry points; inside this private test module
    // they are deliberately unreachable from outside the crate.
    #![allow(unreachable_pub)]
    // The tests call the owning entries, and never the `HELPER` beside each.
    #![allow(dead_code)]

    use super::*;
    use crate::NvsStr;
    use crate::value::Tag;

    nvs_helper! {
        /// Gives the length of its receiver, or throws where the second slot is `false`.
        unsafe fn nvs_test_releasing(_ctx, args: [2]), releases receiver {
            let bytes = args[0].as_bytes().ok_or_else(|| Fault::fatal("not `bytes`"))?;
            if args[1].as_bool() == Some(true) {
                Ok(Value::int(i64::try_from(bytes.len()).unwrap_or(0)))
            } else {
                Err(Fault::thrown("the body threw"))
            }
        }
    }

    // The body ignores that its request was cancelled while it waited, as a
    // member that waits for a blocking job does.
    nvs_helper! {
        /// Cancels its own request, then returns its bytes.
        fn nvs_test_cancelled_owner(ctx, args: [1]) -> (), owns NvsStr {
            let _ = ctx.cancel();
            let _ = args;
            Ok(())
        } apply(_plan, subject) {
            Value::bytes(subject)
        }
    }

    nvs_helper! {
        /// Panics after it took its string.
        fn nvs_test_panicking_owner(_ctx, _args: [1]) -> (), owns NvsStr {
            Ok(())
        } apply(_plan, _subject) {
            panic!("a bug after the take")
        }
    }

    /// An owning entry whose request was cancelled during `check` leaves the
    /// subject's reference with its caller, whose error path releases it.
    #[test]
    #[expect(unsafe_code, reason = "the entry is called as compiled code calls it")]
    fn a_cancelled_owning_member_leaves_its_subject_with_the_caller() {
        let mut ctx = Ctx::buffered();
        let held = NvsStr::new(b"a subject long enough to be on the heap");
        let args = [Value::bytes(held.clone())];
        let mut out = Value::null();
        let status =
            unsafe { nvs_test_cancelled_owner::owned(&raw mut ctx, args.as_ptr(), &raw mut out) };
        assert_eq!(status, FATAL);
        assert!(ctx.cancelled());
        assert_eq!(held.refcount(), 2, "the caller's reference was released");
        // The caller's error path.
        drop(unsafe { crate::OwnedValue::from_raw(args[0]) });
        assert_eq!(held.refcount(), 1);
    }

    /// A member that releases its receiver does so once, after its body, on a
    /// value and on a fault.
    #[test]
    #[expect(unsafe_code, reason = "each call gives the reference it made for it")]
    fn a_releasing_member_frees_its_receiver_once_on_a_value_and_on_a_fault() {
        let mut ctx = Ctx::buffered();
        let held = NvsStr::new(b"a receiver long enough to be on the heap");
        // SAFETY: the member reads two slots and takes the reference in the first.
        let kept = unsafe {
            call_unchecked(
                nvs_test_releasing,
                &mut ctx,
                &[Value::bytes(held.clone()), Value::bool(true)],
            )
        };
        assert_eq!(kept.expect("the body returned a value").as_int(), Some(40));
        assert_eq!(held.refcount(), 1, "a value releases the receiver");
        // SAFETY: as above, with a reference of its own.
        let thrown = unsafe {
            call_unchecked(
                nvs_test_releasing,
                &mut ctx,
                &[Value::bytes(held.clone()), Value::bool(false)],
            )
        };
        assert_eq!(thrown.unwrap_err(), THROWN);
        assert_eq!(held.refcount(), 1, "a fault releases the receiver");
    }

    /// A panic after the take returns no status, because each one would have
    /// the caller free the subject again. The child process runs the call.
    #[test]
    #[cfg_attr(miri, ignore = "it starts a process")]
    #[expect(unsafe_code, reason = "the entry is called as compiled code calls it")]
    fn a_panic_after_the_take_ends_the_process() {
        const CHILD: &str = "NVS_TEST_PANIC_AFTER_THE_TAKE";
        if std::env::var_os(CHILD).is_some() {
            let mut ctx = Ctx::buffered();
            let args = [Value::text("a subject long enough to be on the heap")];
            let mut out = Value::null();
            // A status that comes back ends this child as a passed test.
            let _ = unsafe {
                nvs_test_panicking_owner::owned(&raw mut ctx, args.as_ptr(), &raw mut out)
            };
            return;
        }
        let this = std::env::current_exe().expect("this test's path");
        let ended = nvs_repo::spawn(this, &[])
            .args([
                "--exact",
                "abi::tests::a_panic_after_the_take_ends_the_process",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .expect("the child starts");
        let printed = String::from_utf8_lossy(&ended.stdout);
        let reported = String::from_utf8_lossy(&ended.stderr);
        assert!(!ended.status.success(), "{printed}{reported}");
        assert!(reported.contains("a bug after the take"), "{reported}");
    }

    /// A short text is quoted whole, and a long one is cut to
    /// [`QUOTED_BYTES`] on a character boundary, then `…`.
    #[test]
    fn a_quoted_argument_is_cut_on_a_character_boundary() {
        assert_eq!(quoted("Europe/Paris").to_string(), "Europe/Paris");
        let long = "é".repeat(1 << 20);
        let shown = format!("`{}` is not a zone", quoted(&long));
        assert!(shown.len() < QUOTED_BYTES + 20, "{shown}");
        assert!(
            shown.starts_with("`éé") && shown.ends_with("é…` is not a zone"),
            "{shown}"
        );
        assert_eq!(
            quoted(&"a".repeat(QUOTED_BYTES)).to_string().len(),
            QUOTED_BYTES
        );
    }

    /// `{:?}` writes the excerpt as a string literal, so a control character
    /// in a caller's text arrives escaped, and a long one is still cut.
    #[test]
    fn a_debug_quote_escapes_the_excerpt() {
        assert_eq!(format!("{:?}", quoted("a\nb\"c")), "\"a\\nb\\\"c\"");
        let shown = format!("{:?}", quoted(&"\u{1}".repeat(1 << 20)));
        assert!(shown.len() < QUOTED_BYTES * 8, "{shown}");
        assert!(shown.ends_with("…\""), "{shown}");
    }

    /// The text inside every message-carrying variant.
    fn text_of(fault: &Fault) -> &str {
        match fault {
            Fault::Thrown(_, message)
            | Fault::ThrownWithSlots(_, message, _)
            | Fault::Fatal(message) => message,
            Fault::Pending(_) => panic!("a pending fault carries no message"),
        }
    }

    /// Each of the four constructors keeps a short message as it is, and cuts
    /// one past [`MESSAGE_BYTES`] to that length, then `…`.
    #[test]
    fn every_fault_constructor_clips_a_long_message() {
        let made: [fn(String) -> Fault; 4] = [
            Fault::thrown,
            |m| Fault::thrown_as(crate::ThrownClass::Logic, m),
            |m| {
                #[expect(unsafe_code, reason = "it names no slot, and nothing records it")]
                unsafe {
                    Fault::thrown_with_slots(crate::ThrownClass::Runtime, m, Vec::new())
                }
            },
            Fault::fatal,
        ];
        for make in made {
            let short = make("a short message".to_owned());
            assert_eq!(text_of(&short), "a short message");

            let exact = make("x".repeat(MESSAGE_BYTES));
            assert_eq!(text_of(&exact).len(), MESSAGE_BYTES);

            let long = make("x".repeat(MESSAGE_BYTES + 1));
            let text = text_of(&long);
            assert_eq!(text.len(), MESSAGE_BYTES + "…".len());
            assert!(text.ends_with("x…"));
        }
    }

    /// A fault that carries a slot value and is dropped, never recorded,
    /// frees that value. A caller that reads only the message, then returns
    /// another error, leaves no byte behind. A loop over the slots by value
    /// takes each reference, and the fault then frees nothing twice.
    #[test]
    fn a_dropped_fault_frees_its_slot_values() {
        use crate::counting_alloc::live_bytes;
        let text = "a value the fault owns, long enough to be on the heap";
        let carrying = |message: &'static str, slots| {
            #[expect(
                unsafe_code,
                reason = "each value is a fresh reference, and no object is built from the fault"
            )]
            unsafe {
                Fault::thrown_with_slots(crate::ThrownClass::Runtime, message, slots)
            }
        };
        let before = live_bytes();
        let fault = carrying(
            "dropped",
            vec![(0, Value::text(text)), (1, Value::text(text))],
        );
        assert!(live_bytes() > before, "the slot values are on the heap");
        drop(fault);
        assert_eq!(live_bytes(), before, "every slot value is freed");

        let fault = carrying("taken", vec![(0, Value::text(text))]);
        let Fault::ThrownWithSlots(_, _, slots) = fault else {
            panic!("a fault with slots carries them");
        };
        for (_, value) in slots {
            #[expect(unsafe_code, reason = "the loop took the slot's one reference")]
            unsafe {
                value.release();
            }
        }
        assert_eq!(live_bytes(), before, "a taken value is freed once");
    }

    /// A cut never splits a character: a message of 3-byte characters is cut
    /// at the last whole one before [`MESSAGE_BYTES`]. The message is one
    /// character more than fits, so it is cut.
    #[test]
    fn a_clipped_message_ends_on_a_character_boundary() {
        let fault = Fault::thrown("€".repeat(MESSAGE_BYTES / 3 + 1));
        let text = text_of(&fault);
        let kept = text
            .strip_suffix('…')
            .expect("a long message ends with `…`");
        assert!(kept.len() <= MESSAGE_BYTES && kept.len() > MESSAGE_BYTES - 3);
        assert!(kept.chars().all(|c| c == '€'), "the cut split a character");
    }

    /// A message in plain words passes [`plain`]'s check and is carried as it
    /// was written, and only the shape of a rule id counts as one.
    #[test]
    fn a_message_in_plain_words_is_thrown_as_it_was_written() {
        let said = "Core\\Db::inList() was given an empty list. An empty list is not allowed";
        let fault = Fault::thrown_as(crate::ThrownClass::Logic, said);
        let Fault::Thrown(class, message) = &fault else {
            panic!("`thrown_as` builds a `Fault::Thrown`: {fault:?}");
        };
        assert!(matches!(class, crate::ThrownClass::Logic), "{class:?}");
        assert_eq!(message, said);
        let Fault::Fatal(fatal) = Fault::fatal(said) else {
            panic!("`fatal` builds a `Fault::Fatal`");
        };
        assert_eq!(fatal, said);

        assert!(names_a_rule_id(
            "refused (rule:core-classes/decompression-bound)"
        ));
        assert!(names_a_rule_id("`rule:types/decimal`'s range"));
        assert!(!names_a_rule_id("the firewall rule: deny all"));
        assert!(!names_a_rule_id(
            "a rule:/ with no area, and rule:area with no name"
        ));
    }

    /// Text a message quotes is not the message's own words, also where that
    /// text has quotes in it. An id beside the quoted text is still found.
    #[test]
    fn a_quoted_text_in_the_shape_of_a_rule_id_is_no_rule_id() {
        let name = "a\"rule:types/decimal\"rule:types/conversion";
        let said = format!("the archive has no entry named \"{name}\"");
        let Fault::Thrown(_, message) = Fault::thrown(said.clone()) else {
            panic!("`thrown` builds a `Fault::Thrown`");
        };
        assert_eq!(message, said);

        assert!(names_a_rule_id("rule:types/decimal refuses \"1.5\""));
        assert!(names_a_rule_id("\"1.5\" is refused (rule:types/decimal)"));
    }

    /// A message naming a rule id stops a debug build at the line that built
    /// it, because a program's user would read it.
    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "an error a program sees names no rule id")]
    fn a_message_naming_a_rule_id_panics_in_a_debug_build() {
        let _ = Fault::thrown("refused (rule:core-classes/decompression-bound)");
    }

    nvs_helper! {
        /// Returns its one argument unchanged.
        fn nvs_test_identity(_ctx, args: [1]) {
            Ok(args[0])
        }
    }

    nvs_helper! {
        /// Reads both of its two arguments.
        fn nvs_test_reads_two(_ctx, args: [2]) {
            Ok(Value::bool(args[0].as_int() == args[1].as_int()))
        }
    }

    /// `call` checks the slice against the helper's arity before it calls,
    /// so a slice one value short stops at the check. The helper never runs,
    /// and nothing reads past the slice.
    #[test]
    #[should_panic(expected = "a helper call passed 1 arguments to a helper that reads 2")]
    fn a_call_with_too_few_arguments_panics_before_the_helper_runs() {
        let mut ctx = Ctx::buffered();
        let _ = call(nvs_test_reads_two::HELPER, &mut ctx, &[Value::int(1)]);
    }

    #[test]
    fn a_helper_carries_the_arity_its_body_reads() {
        assert_eq!(nvs_test_reads_two::HELPER.arity(), 2);
        assert_eq!(nvs_test_identity::HELPER.arity(), 1);
        assert_eq!(nvs_test_arity_zero::HELPER.arity(), 0);
    }

    nvs_helper! {
        /// Reports whether a helper frame is counted while a helper runs.
        fn nvs_test_counts_its_frame(_ctx, _args: [0]) {
            Ok(Value::bool(HelperFrame::on_this_stack()))
        }
    }

    nvs_helper! {
        /// Reports whether it was handed an empty argument slice.
        fn nvs_test_arity_zero(_ctx, args: [0]) {
            Ok(Value::bool(args.is_empty()))
        }
    }

    nvs_helper! {
        /// Always throws.
        fn nvs_test_throws(_ctx, _args: [0]) {
            Err(Fault::thrown("thrown from a helper"))
        }
    }

    nvs_helper! {
        /// Always fatal.
        fn nvs_test_fatal(_ctx, _args: [0]) {
            Err(Fault::fatal("fatal from a helper"))
        }
    }

    nvs_helper! {
        /// Panics with a `&'static str`.
        fn nvs_test_panics_static(_ctx, _args: [0]) {
            panic!("a static panic message")
        }
    }

    nvs_helper! {
        /// Panics with an owned `String`.
        fn nvs_test_panics_owned(_ctx, _args: [0]) {
            panic!("an owned panic message: {}", 7)
        }
    }

    nvs_helper! {
        /// Writes to the request's output, proving the context is reachable.
        fn nvs_test_writes(ctx, _args: [0]) {
            ctx.write_output(b"written").map_err(|e| Fault::fatal(e.to_string()))?;
            Ok(Value::null())
        }
    }

    #[test]
    fn a_helper_returns_its_result_through_out() {
        let mut ctx = Ctx::buffered();
        let value = call(nvs_test_identity::HELPER, &mut ctx, &[Value::int(5)]).unwrap();
        assert_eq!(value.as_int(), Some(5));
        assert_eq!(ctx.pending(), None);
    }

    /// One poll, two ceilings: a wall clock expires the deadline, and
    /// `rule:errors/on-limit`'s CPU ceiling expires it beside raising its flag,
    /// so what a fired poll reports is read from the flags rather than assumed.
    #[test]
    fn a_fired_poll_names_the_ceiling_that_stopped_the_walk() {
        let entries = || 0..(DEADLINE_POLL_BATCH * 2);

        let mut wall = Ctx::buffered();
        wall.expire_deadline();
        let stopped = bounded_loop(&mut wall, "Core\\Arr::map", entries(), |_, _| Ok(()));
        let Err(Fault::Fatal(message)) = stopped else {
            panic!("a walk under an expired deadline was not stopped");
        };
        assert!(
            message.contains("Core\\Arr::map") && message.contains("deadline passed"),
            "{message}"
        );

        let mut burned = Ctx::buffered();
        burned.expire_deadline();
        burned.request_safepoint(SafepointFlags::CPU_LIMIT);
        let stopped = bounded_loop(&mut burned, "Core\\Arr::map", entries(), |_, _| Ok(()));
        let Err(Fault::Fatal(message)) = stopped else {
            panic!("a walk under a raised CPU ceiling was not stopped");
        };
        assert!(
            message.contains("Core\\Arr::map") && message.contains("CPU-time limit"),
            "{message}"
        );
    }

    #[test]
    fn a_zero_arity_helper_gets_an_empty_slice_not_a_null_deref() {
        let mut ctx = Ctx::buffered();
        let value = call(nvs_test_arity_zero::HELPER, &mut ctx, &[]).unwrap();
        assert_eq!(value.as_bool(), Some(true));
    }

    #[test]
    fn a_helper_counts_its_own_frame_and_gives_it_back() {
        // The question a host asks before it force-unwinds a task: is there an
        // `extern "C"` frame on this stack? `HelperFrame`'s doc owns why the
        // answer decides between an unwind and a resume, and `nvs-host`'s
        // scheduler is what asks.
        let mut ctx = Ctx::buffered();
        assert!(
            !HelperFrame::on_this_stack(),
            "a frame was counted outside every helper"
        );
        let value = call(nvs_test_counts_its_frame::HELPER, &mut ctx, &[]).unwrap();
        assert_eq!(value.as_bool(), Some(true));
        assert!(
            !HelperFrame::on_this_stack(),
            "the frame outlived the call it was entered for"
        );
    }

    #[test]
    fn a_thrown_fault_becomes_thrown_with_its_message() {
        let mut ctx = Ctx::buffered();
        assert_eq!(
            call(nvs_test_throws::HELPER, &mut ctx, &[]).unwrap_err(),
            THROWN
        );
        assert_eq!(ctx.take_pending().as_deref(), Some("thrown from a helper"));
    }

    #[test]
    fn a_fatal_fault_becomes_fatal_with_its_message() {
        let mut ctx = Ctx::buffered();
        assert_eq!(
            call(nvs_test_fatal::HELPER, &mut ctx, &[]).unwrap_err(),
            FATAL
        );
        assert_eq!(ctx.take_pending().as_deref(), Some("fatal from a helper"));
    }

    #[test]
    fn a_panic_is_contained_as_fatal_and_keeps_its_message() {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(|_| {}));

        let mut ctx = Ctx::buffered();
        assert_eq!(
            call(nvs_test_panics_static::HELPER, &mut ctx, &[]).unwrap_err(),
            FATAL
        );
        assert_eq!(
            ctx.take_pending().as_deref(),
            Some("a static panic message")
        );

        assert_eq!(
            call(nvs_test_panics_owned::HELPER, &mut ctx, &[]).unwrap_err(),
            FATAL
        );
        assert_eq!(
            ctx.take_pending().as_deref(),
            Some("an owned panic message: 7")
        );

        panic::set_hook(previous);
    }

    #[test]
    fn a_contained_panic_leaves_the_context_usable() {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(|_| {}));

        let mut ctx = Ctx::buffered();
        assert_eq!(
            call(nvs_test_panics_static::HELPER, &mut ctx, &[]).unwrap_err(),
            FATAL
        );
        let _ = ctx.take_pending();

        panic::set_hook(previous);

        let value = call(nvs_test_identity::HELPER, &mut ctx, &[Value::bool(true)]).unwrap();
        assert_eq!(value.tag(), Some(Tag::Bool));
    }

    #[test]
    fn a_helper_reaches_the_requests_own_output() {
        let mut ctx = Ctx::buffered();
        call(nvs_test_writes::HELPER, &mut ctx, &[]).unwrap();
        assert_eq!(ctx.take_buffered_output().as_deref(), Some(&b"written"[..]));
    }

    /// Runs `body` with the panic hook silenced, so a deliberately contained
    /// panic does not print a backtrace over the test output.
    fn quietly<T>(body: impl FnOnce() -> T) -> T {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(|_| {}));
        let value = body();
        panic::set_hook(previous);
        value
    }

    #[test]
    fn a_task_that_returns_normally_is_not_a_panic() {
        let outcome = run_task(TaskRoot::Worker, || 6 * 7);
        assert_eq!(outcome.ok(), Some(42));
    }

    #[test]
    fn a_panic_with_no_helper_beneath_it_is_contained_at_the_task_root() {
        // The whole reason this boundary exists: the accept loop and the HTTP
        // reader have no `nvs_helper!` frame under them, so the inner boundary
        // never sees their faults.
        let fault = quietly(|| run_task(TaskRoot::Worker, || panic!("the accept loop faulted")))
            .expect_err("the panic must be contained here");

        assert_eq!(fault.message(), "the accept loop faulted");
        assert_eq!(fault.root(), TaskRoot::Worker);
        assert!(
            fault.retires_worker(),
            "shared state faulted, so `rule:http-server/containment-does-not-end-at-the-helper` retires the worker"
        );
    }

    #[test]
    fn a_request_owned_panic_does_not_retire_the_worker() {
        let fault =
            quietly(|| run_task(TaskRoot::Request, || panic!("a request-owned bug: {}", 7)))
                .expect_err("the panic must be contained here");

        assert_eq!(fault.message(), "a request-owned bug: 7");
        assert!(
            !fault.retires_worker(),
            "the request owns the fault, so the worker keeps its other requests"
        );
    }

    #[test]
    fn the_helper_boundary_is_still_the_inner_one() {
        // A panic under a helper is contained *there* and reported as FATAL, so
        // the outer boundary sees an ordinary return. Nesting the two must not
        // change either answer.
        let mut ctx = Ctx::buffered();
        let status = quietly(|| {
            run_task(TaskRoot::Request, || {
                call(nvs_test_panics_static::HELPER, &mut ctx, &[]).unwrap_err()
            })
        })
        .expect("the inner boundary contains it, so nothing reaches this one");

        assert_eq!(status, FATAL);
        assert_eq!(
            ctx.take_pending().as_deref(),
            Some("a static panic message")
        );
    }

    #[test]
    fn the_worker_runs_the_next_task_after_a_contained_one() {
        quietly(|| run_task(TaskRoot::Worker, || panic!("first"))).unwrap_err();
        let outcome = run_task(TaskRoot::Worker, || "second");
        assert_eq!(outcome.ok(), Some("second"));
    }

    #[test]
    fn a_bounded_loop_visits_every_item_while_the_deadline_holds() {
        let mut ctx = Ctx::buffered();
        let items = DEADLINE_POLL_BATCH * 4 + 7;
        let mut seen = 0usize;

        // Counting the *live* answers rather than the iterations also pins that
        // the context handed to the body is the request's own.
        bounded_loop(&mut ctx, "Core\\Test::sweep", 0..items, |ctx, _item| {
            seen += usize::from(!ctx.deadline_expired());
            Ok(())
        })
        .expect("no deadline was ever set, so no poll can fire");

        assert_eq!(
            seen, items,
            "a poll site must not swallow the iteration it guards"
        );
    }

    #[test]
    fn an_expired_deadline_stops_a_bounded_loop_at_the_first_batch_boundary() {
        let mut ctx = Ctx::buffered();
        ctx.expire_deadline();
        let mut seen = 0usize;

        let fault = bounded_loop(
            &mut ctx,
            "Core\\Test::sweep",
            0..DEADLINE_POLL_BATCH * 10,
            |_ctx, _item| {
                seen += 1;
                Ok(())
            },
        )
        .expect_err("the flag was already set when the loop began");

        assert_eq!(
            seen,
            DEADLINE_POLL_BATCH - 1,
            "the poll is amortised over one batch, so it fires on the first \
             boundary — not per iteration, and not only at the end"
        );
        assert!(
            matches!(&fault, Fault::Fatal(message)
                if message.contains("Core\\Test::sweep") && message.contains("deadline")),
            "a deadline is a cancellation, so `rule:concurrency/cancellation-runs-no-user-code` makes it FATAL and \
             uncatchable, and it names the member it interrupted: {fault:?}"
        );
    }

    #[test]
    fn a_run_shorter_than_one_batch_finishes_under_an_expired_deadline() {
        // The other side of the same bound, asserted deliberately: amortising
        // the poll means a loop too short to reach a batch boundary never pays
        // for one and never stops. `rule:http-server/time-is-bounded-inside-a-helper` bounds a helper's *runtime*,
        // and a run under one batch is already bounded.
        let mut ctx = Ctx::buffered();
        ctx.expire_deadline();
        let mut seen = 0usize;

        bounded_loop(
            &mut ctx,
            "Core\\Test::sweep",
            0..DEADLINE_POLL_BATCH - 1,
            |_ctx, _item| {
                seen += 1;
                Ok(())
            },
        )
        .expect("a run shorter than a batch reaches no poll site");

        assert_eq!(seen, DEADLINE_POLL_BATCH - 1);
    }

    #[test]
    fn a_fault_from_the_body_propagates_unchanged() {
        let mut ctx = Ctx::buffered();
        let mut seen = 0usize;

        let fault = bounded_loop(&mut ctx, "Core\\Test::sweep", 0..10, |_ctx, item| {
            seen += 1;
            if item == 3 {
                Err(Fault::thrown("element 3 is not an int"))
            } else {
                Ok(())
            }
        })
        .expect_err("the body refused an element");

        assert_eq!(seen, 4, "the loop stops at the element that failed");
        assert!(
            matches!(&fault, Fault::Thrown(_, message) if message == "element 3 is not an int"),
            "the combinator guards the deadline and rewrites nothing else: {fault:?}"
        );
    }

    nvs_helper! {
        /// Grows to 32 MiB without asking the budget, then gives it back.
        fn nvs_test_grows_past_its_ceiling(_ctx, _args: [0]) {
            drop(std::hint::black_box(vec![1_u8; 32 << 20]));
            Ok(Value::null())
        }
    }

    /// The `ceiling-backstop` check's second case. A member that passes one
    /// and a half times its ceiling plus 8 MiB inside one call, and frees it
    /// before it returns, is stopped by name in a debug build. The release
    /// build is left to the next poll, which [`Ctx::memory_held`] makes read
    /// the peak.
    #[test]
    #[cfg(debug_assertions)]
    fn a_member_past_its_ceiling_inside_one_call_panics_naming_it_in_a_debug_build() {
        let mut ctx = Ctx::buffered();
        ctx.set_memory_limit(1 << 20);
        assert_eq!(
            call(nvs_test_grows_past_its_ceiling::HELPER, &mut ctx, &[]).err(),
            Some(FATAL),
            "a member that held 32 times its ceiling returned as if it fitted"
        );
        let message = ctx
            .pending()
            .map(|text| text.into_owned())
            .unwrap_or_default();
        assert!(
            message.contains("nvs_test_grows_past_its_ceiling")
                && message.contains("inside one call"),
            "the FATAL does not name the member that passed its ceiling: {message}"
        );
    }

    /// The same member under no ceiling runs, so the check costs an uncapped
    /// request nothing but its two loads.
    #[test]
    fn a_member_with_no_ceiling_is_not_held_to_the_backstop() {
        let mut ctx = Ctx::buffered();
        assert!(call(nvs_test_grows_past_its_ceiling::HELPER, &mut ctx, &[]).is_ok());
    }

    /// A context whose request has `[limits] wall_time = "<wall_time>"`.
    fn timed(wall_time: &str) -> Ctx {
        let table: toml::Table = format!("[limits]\nwall_time = \"{wall_time}\"\n")
            .parse()
            .expect("the case writes valid TOML");
        let mut ctx = Ctx::buffered();
        ctx.set_config(std::sync::Arc::new(nvs_config::Snapshot {
            config: table
                .clone()
                .try_into()
                .expect("the case writes a block this tree has"),
            table,
            ..nvs_config::Snapshot::default()
        }));
        ctx
    }

    /// `rule:errors/on-limit`'s one ending for a wait the park funnel ended:
    /// the funnel claimed the wall stop, and the member's `Ctx::cancel` runs
    /// the handler and gives the wall-time `FATAL`. It records no
    /// cancellation, so a group reads a stopped child.
    #[test]
    fn a_wait_that_ended_at_the_wall_deadline_runs_the_handler_then_is_fatal() {
        let mut ctx = timed("1h");
        assert!(ctx.safepoint_view().stop_at_wall_time());

        let fault = ctx.cancel();
        assert!(matches!(fault, Fault::Pending(FATAL)), "{fault:?}");
        assert_eq!(ctx.limit_reached(), Some(crate::Limit::WallTime));
        assert!(
            !ctx.cancelled(),
            "the wall time's stop was recorded as a cancellation"
        );
        let message = ctx
            .pending()
            .expect("a FATAL carries a message")
            .into_owned();
        assert!(message.starts_with(Ctx::WALL_TIME_EXCEEDED), "{message}");

        // With no wall stop, the same call is a cancellation.
        let mut cancelled = Ctx::buffered();
        assert!(matches!(cancelled.cancel(), Fault::Pending(FATAL)));
        assert!(cancelled.cancelled());
        assert_eq!(cancelled.limit_reached(), None);
    }

    /// A member whose wait had no `Ctx` to end through fails with its own
    /// error once the funnel ended it. Past the wall deadline that error is
    /// reported as the wall-time `FATAL`, which no `catch` sees.
    #[test]
    fn a_member_that_fails_past_the_wall_deadline_reports_the_wall_time_fatal() {
        let mut ctx = timed("1ns");
        let at = ctx
            .safepoint_view()
            .wall_deadline()
            .expect("a request with a `wall_time` has a deadline");
        // One nanosecond, so this ends at once.
        while std::time::Instant::now() < at {
            std::hint::spin_loop();
        }

        assert_eq!(
            call(nvs_test_throws::HELPER, &mut ctx, &[]).err(),
            Some(FATAL)
        );
        assert_eq!(ctx.limit_reached(), Some(crate::Limit::WallTime));
        let message = ctx
            .pending()
            .expect("a FATAL carries a message")
            .into_owned();
        assert!(message.starts_with(Ctx::WALL_TIME_EXCEEDED), "{message}");

        // Inside the wall time the member's own error is what the caller sees.
        let mut early = timed("1h");
        assert_eq!(
            call(nvs_test_throws::HELPER, &mut early, &[]).err(),
            Some(THROWN)
        );
        assert_eq!(early.limit_reached(), None);
    }
}
