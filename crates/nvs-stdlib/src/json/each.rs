//! `Core\Json::decodeEach`: the elements of one array, or the values of a JSON
//! Lines stream, read one at a time while a `foreach` loop runs.
//!
//! `rule:core-classes/json-whole-and-stream` is the rule.
//!
//! # The walk
//!
//! The walk reads the document with [`reader::Reader`], the reader every
//! `Core\Json` decode uses, from [`Feed`], inside a coroutine with a stack of
//! its own (`nvs_host::suspendable`). The coroutine suspends in two places:
//! when [`Feed`] needs the next chunk, and when an element has been built.
//! Each `advance()` resumes it until one element is built or the document
//! ends. So the walk holds one chunk, the reader, and one element.
//!
//! A token may cross two chunks, and the reader keeps its state between them
//! only because the coroutine keeps the reader's frame alive. Every loop over
//! the reader's events is flat, so the coroutine's stack holds a few frames
//! at any depth.
//!
//! **The coroutine builds each element as `Core\Json::decode` builds a
//! document**, with [`build_open`], and calls no compiled code. A typed walk
//! then builds `T` out of that value with [`hydrate`], on the task's own stack
//! in `advance()`, which is where a constructor may run. That is the
//! tree-first path `decodeAs` takes for a class that reads its own document,
//! so every check and every message is the one `decodeAs` makes.
//!
//! **What it spends:** per walk in flight, the source's own chunk
//! (`crate::byte_source`'s cost) and the coroutine's copy of it, the
//! reader's scratch buffer, the coroutine's stack (`nvs_host::suspendable`'s
//! cost), one copy of the pointer's text and one frame per open level on its
//! path, one element as a value, and for a typed walk the same element as `T`. A typed element is
//! built twice, once as a value and once as `T`, which is time spent per
//! element in place of a second decoder that runs compiled code across
//! suspensions. Nothing grows with the document.
//!
//! # Outside the pointer
//!
//! [`toward`] walks the path `$at` names, one frame per nesting level. Every
//! value off that path, before the array or after it, is read by
//! [`reader::Reader::skip`]: its syntax and its depth are checked, and nothing
//! is built. The document after the array is read to its end, so trailing
//! text still fails.
//!
//! **A skipped string value is never copied**, at any length and across any
//! number of chunks. A skipped object's keys are read as every key is: a key
//! inside one chunk and without escapes is a slice of that chunk, and any
//! other is copied into the reader's scratch buffer. So skipping costs
//! O(longest key), counted against the request, and nothing for its values.
//!
//! # A failure in the middle
//!
//! A syntax error is found by the reader at some byte, which can be after many
//! elements were given to the program. The walk ends there, and the
//! `ParseError` names that byte's offset in the whole document. The elements
//! already given stay given.

use nvs_host::{CoroutineResult, Suspendable, Yielder};
use nvs_runtime::{Fault, OwnedValue, Tag, ThrownClass, Value};

use crate::byte_source::ByteSource;

use super::reader::{self, Code, Event};
use super::{
    Deadline, ELEMENTS, ELEMENTS_NAME, Lists, Reading, build, build_open, check_codec, hydrate,
    max_depth, scalar_of, stopped,
};

/// The member every message names.
const MEMBER: &str = "Core\\Json::decodeEach";

/// [`ELEMENTS`]' first slot: the key the walk is filed under with
/// `nvs_runtime::Ctx::hold_open_reader`, and `0` once the walk has ended.
const READER_AT: usize = 0;
/// [`ELEMENTS`]' second slot: the element the last `advance()` built, `null`
/// before the first one and after the last.
const ELEMENT_AT: usize = 1;
/// [`ELEMENTS`]' third slot: the value [`ByteSource::from_arg`] gave, which
/// every read of the source is handed. It is in a slot and not in the filed
/// state so that the request's own release frees it.
const SOURCE_AT: usize = 2;

/// What the coroutine suspends with.
enum Up {
    /// [`Feed`] has read every byte it has, and needs the next chunk.
    Need,
    /// An element, as the one reference [`build_open`] made, with the lists a
    /// typed walk's [`hydrate`] asks about.
    Element(Value, Option<Lists>),
}

/// What the coroutine is resumed with: the next chunk, or `None` at the end of
/// the source and after an element.
type Down = Option<Vec<u8>>;

/// How the coroutine ends: the whole document read, or the read's error and
/// the byte offset it was found at.
type Ended = Result<(), (String, u64)>;

/// One walk's state, filed on the request.
struct Walk {
    /// The suspended parse. It is taken out for the length of one `advance()`,
    /// because pulling a chunk needs the context the walk is filed in.
    parse: Option<Suspendable<Down, Up, Ended>>,
    /// Where the chunks come from. It is taken out for the length of one
    /// `advance()`, as the parse is.
    source: Option<ByteSource>,
    /// The class each element is built as, or `None` for `mixed`. It lives in
    /// the compiled unit's constants, which outlive the request.
    class: Option<*const nvs_runtime::ClassDesc>,
    /// An inline shape's wire contract, where the call site wrote one.
    shape: Option<*const nvs_runtime::ShapeCodec>,
    /// Whether each element is a list of `class`.
    list: bool,
}

impl std::fmt::Debug for Walk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Walk")
            .field("source", &self.source)
            .field("typed", &self.class.is_some())
            .finish_non_exhaustive()
    }
}

impl nvs_runtime::HeldReader for Walk {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

// ----------------------------------------------------------------------------
// Inside the coroutine
// ----------------------------------------------------------------------------

/// The reader's source: one chunk at a time. It suspends with [`Up::Need`]
/// when the reader has used a chunk up.
struct Feed<'y> {
    /// The chunk being read.
    chunk: Vec<u8>,
    /// The coroutine's side of the switch.
    yielder: &'y Yielder<Down, Up>,
}

impl reader::Source for Feed<'_> {
    fn chunk(&self) -> &[u8] {
        &self.chunk
    }

    fn advance(&mut self) -> bool {
        match self.yielder.suspend(Up::Need) {
            Some(next) => {
                self.chunk = next;
                true
            }
            // The last chunk stays, as the trait asks.
            None => false,
        }
    }
}

/// The reader the walk reads with.
type Reader<'y> = reader::Reader<Feed<'y>>;

/// What every step of the walk shares.
#[derive(Clone, Copy)]
struct Walker<'w, 'y> {
    /// Whether elements are built for [`hydrate`], which asks which arrays
    /// were JSON lists.
    typed: bool,
    /// The coroutine's side of the switch.
    yielder: &'y Yielder<Down, Up>,
    /// The request's deadline, counted once per value the walk builds or
    /// skips. [`Deadline`] owns how often it is read and what that costs.
    deadline: &'w Deadline,
}

impl Walker<'_, '_> {
    /// Counts one step of the deadline's poll, and fails the read where the
    /// deadline has passed.
    fn polled(self, reader: &Reader<'_>) -> Result<(), reader::Error> {
        if stopped(Some(self.deadline)) {
            return Err(reader.refuse(Code::Stopped));
        }
        Ok(())
    }

    /// Reads the next value off the pointer's path and builds nothing.
    /// `false` where the container around it ends instead.
    fn skip(self, reader: &mut Reader<'_>) -> Result<bool, reader::Error> {
        reader.skip(|| stopped(Some(self.deadline)))
    }
}

/// One container on the pointer's path that [`toward`] has open.
struct Frame {
    /// Where the pointer's step into this container starts.
    step: usize,
    /// Which container it is, and how far it is read.
    open: Container,
}

/// What a [`Frame`] is a level of.
enum Container {
    /// An array: the index of its next element, and the index the path names,
    /// if the step is an index at all.
    List { at: usize, wanted: Option<usize> },
    /// An object: whether its key on the path was read already.
    Map { taken: bool },
}

/// Reads the document, walks the array at the end of `path` and gives each of
/// its elements, and reads the rest of the document. `true` once the array
/// was found.
///
/// A loop over the reader's events. `frames` keeps the containers on the path
/// that are open, at most one per step of `path` and never more than the
/// reader's `maximumDepth`. Every value off the path is skipped. A key on the path written twice would make the walk read two
/// arrays as one, so it is refused as `decode` refuses it.
fn toward(
    reader: &mut Reader<'_>,
    path: &Pointer,
    walker: Walker<'_, '_>,
) -> Result<bool, reader::Error> {
    let mut frames: Vec<Frame> = Vec::new();
    let mut found = false;
    // Whether the next event is a value on the path, inside the last frame.
    let mut on_path = true;
    loop {
        walker.polled(reader)?;
        if !on_path {
            let Some(top) = frames.last_mut() else {
                // The reader gives `None` only at the text's end, and
                // refuses anything but whitespace after the document.
                reader.next()?;
                return Ok(found);
            };
            match &mut top.open {
                Container::List { at, wanted } => {
                    let next = *at;
                    *at += 1;
                    if Some(next) == *wanted {
                        on_path = true;
                    } else if !walker.skip(reader)? {
                        frames.pop();
                    }
                }
                Container::Map { taken } => {
                    let Some(Event::Key(key)) = reader.next()? else {
                        // The object's end.
                        frames.pop();
                        continue;
                    };
                    if !names(path.step(top.step), key) {
                        walker.skip(reader)?;
                    } else if *taken {
                        let repeated = Code::repeated(key);
                        return Err(reader.refuse(repeated));
                    } else {
                        *taken = true;
                        on_path = true;
                    }
                }
            }
            continue;
        }
        on_path = false;
        // The step into the value read next, if the path goes on.
        let step = match frames.last() {
            None => path.first(),
            Some(top) => path.after(top.step),
        };
        match (reader.next()?, step) {
            // An array that ends before the index the path names.
            (Some(Event::EndArray | Event::EndObject), _) => {
                frames.pop();
            }
            (Some(Event::StartArray), None) => {
                found = true;
                each_element(reader, walker)?;
            }
            (Some(Event::StartObject), None) => {
                return Err(reader.refuse(Code::NotAnArray));
            }
            (Some(Event::StartArray), Some(step)) => frames.push(Frame {
                step,
                open: Container::List {
                    at: 0,
                    wanted: index_of(path.step(step)),
                },
            }),
            (Some(Event::StartObject), Some(step)) => frames.push(Frame {
                step,
                open: Container::Map { taken: false },
            }),
            // A scalar, where the path ends without an array: the walk reports
            // that once the document is read. `None` is unreachable, since the
            // reader refuses a text that ends where a value belongs.
            (Some(_) | None, _) => {}
        }
    }
}

/// Gives each element of the array whose `[` the reader gave last, up to and
/// with its `]`.
fn each_element(reader: &mut Reader<'_>, walker: Walker<'_, '_>) -> Result<(), reader::Error> {
    loop {
        walker.polled(reader)?;
        let lists = walker.typed.then(Lists::default);
        let deadline = Some(walker.deadline);
        let value = match reader.next()? {
            Some(Event::EndArray) | None => return Ok(()),
            Some(Event::StartArray) => build_open(reader, true, lists.as_ref(), deadline)?,
            Some(Event::StartObject) => build_open(reader, false, lists.as_ref(), deadline)?,
            Some(scalar) => scalar_of(scalar).map_err(|code| reader.refuse(code))?,
        };
        walker.yielder.suspend(Up::Element(value, lists));
    }
}

/// A reference token as an array index: digits with no leading zero, as
/// RFC 6901 § 4 writes one. `None` for any other token, which no element has.
fn index_of(token: &str) -> Option<usize> {
    let digits = !token.is_empty() && token.bytes().all(|b| b.is_ascii_digit());
    if !digits || (token.len() > 1 && token.starts_with('0')) {
        return None;
    }
    token.parse().ok()
}

/// A JSON Pointer (RFC 6901) that [`Pointer::new`] checked: `''`, the document
/// itself, or a `/` before each step.
///
/// The steps are read from the text one at a time, and none is kept on its
/// own, so a pointer of many short steps costs its text alone. A step is named
/// by the byte its text starts at.
struct Pointer(String);

impl Pointer {
    /// The pointer `text` writes.
    ///
    /// **What it spends:** one copy of `text`, asked from the request's budget
    /// first. The parse reads it across `advance()` calls.
    ///
    /// # Errors
    ///
    /// A `LogicError` for a pointer that does not start with `/`, or that has a
    /// `~` not followed by `0` or `1`, and the memory limit's `FATAL`.
    fn new(text: &str) -> Result<Self, Fault> {
        let bad = |why: &str| {
            Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "{MEMBER}(): the pointer {:?} {why}",
                    nvs_runtime::quoted(text)
                ),
            )
        };
        if !text.is_empty() && !text.starts_with('/') {
            return Err(bad("does not start with `/`"));
        }
        if text
            .split('~')
            .skip(1)
            .any(|after| !after.starts_with(['0', '1']))
        {
            return Err(bad("has a `~` that is not `~0` or `~1`"));
        }
        nvs_runtime::affordable(Some(text.len()), MEMBER)?;
        Ok(Self(text.to_owned()))
    }

    /// Where the first step starts. `None` for `''`, which has none.
    fn first(&self) -> Option<usize> {
        (!self.0.is_empty()).then_some(1)
    }

    /// The step that starts at `from`, as the pointer writes it.
    fn step(&self, from: usize) -> &str {
        let rest = &self.0[from..];
        rest.split_once('/').map_or(rest, |(step, _)| step)
    }

    /// Where the step after the one at `from` starts. `None` after the last.
    fn after(&self, from: usize) -> Option<usize> {
        let end = from + self.step(from).len();
        (end < self.0.len()).then_some(end + 1)
    }
}

/// Whether the pointer's step `step` names the key `key`: `~1` is `/` and `~0`
/// is `~`. It stops at the first character that differs.
fn names(step: &str, key: &str) -> bool {
    let mut left = step.chars();
    let decoded = std::iter::from_fn(|| match left.next()? {
        '~' => Some(if left.next() == Some('1') { '/' } else { '~' }),
        plain => Some(plain),
    });
    decoded.eq(key.chars())
}

/// A byte offset as the message gives it.
fn offset(byte: usize) -> u64 {
    u64::try_from(byte).unwrap_or(u64::MAX)
}

/// The coroutine's body: the whole read of one source.
fn read_source(
    yielder: &Yielder<Down, Up>,
    path: &Pointer,
    lines: bool,
    max: u32,
    typed: bool,
    deadline: nvs_runtime::DeadlineBatch,
) -> Ended {
    let deadline = Deadline::new(Some(deadline));
    let feed = Feed {
        chunk: Vec::new(),
        yielder,
    };
    let mut reader = reader::Reader::new(feed, max);
    let walker = Walker {
        typed,
        yielder,
        deadline: &deadline,
    };
    let read = if lines {
        each_line(&mut reader, walker).map(|()| true)
    } else {
        toward(&mut reader, path, walker)
    };
    let found = read.map_err(|why| (why.to_string(), offset(why.byte())))?;
    if !found {
        return Err((
            "the document has no array where the pointer points".to_owned(),
            offset(reader.end().saturating_sub(1)),
        ));
    }
    Ok(())
}

/// JSON Lines: each value of the stream is an element, and a document of its
/// own.
fn each_line(reader: &mut Reader<'_>, walker: Walker<'_, '_>) -> Result<(), reader::Error> {
    while reader.another()? {
        walker.polled(reader)?;
        let lists = walker.typed.then(Lists::default);
        let value = build(reader, lists.as_ref(), Some(walker.deadline))?;
        walker.yielder.suspend(Up::Element(value, lists));
    }
    Ok(())
}

// ----------------------------------------------------------------------------
// The helpers
// ----------------------------------------------------------------------------

/// The walk filed under `key`, as this module filed it.
///
/// # Errors
///
/// A [`Fault::fatal`] where this task holds no such walk: a walk another task
/// returned, since handle keys are unique in the process.
fn walk_at(ctx: &mut nvs_runtime::Ctx, key: u64) -> Result<&mut Walk, Fault> {
    ctx.open_reader_mut(key)
        .and_then(|reader| reader.as_any_mut().downcast_mut::<Walk>())
        .ok_or_else(|| {
            Fault::fatal(format!(
                "A `{ELEMENTS_NAME}` walk was read in a task other than the one that called \
                 `{MEMBER}`. A walk works only in that task."
            ))
        })
}

/// The `ParseError` for a parse that failed at byte `at` of the source.
fn unparsed(why: &str, at: u64) -> Fault {
    crate::issue::parse_error("", format!("{MEMBER}(): {why}, at byte {at}"))
}

/// Resumes the walk filed under `key` until it builds an element, which comes
/// back as `T`, or ends, which comes back `None`.
///
/// # Errors
///
/// [`ByteSource::next_chunk`]'s, [`unparsed`]'s, and [`hydrate`]'s for an
/// element that is not a `T`.
fn next_element(
    ctx: &mut nvs_runtime::Ctx,
    key: u64,
    holder: Value,
) -> Result<Option<Value>, Fault> {
    let walk = walk_at(ctx, key)?;
    let mut parse = walk.parse.take().ok_or_else(|| {
        Fault::fatal(format!(
            "internal error: a `{ELEMENTS_NAME}` walk lost its parse"
        ))
    })?;
    let mut source = walk.source.take().ok_or_else(|| {
        Fault::fatal(format!(
            "internal error: a `{ELEMENTS_NAME}` walk lost its source"
        ))
    })?;
    let (class, shape, list) = (walk.class, walk.shape, walk.list);
    let mut input: Down = None;
    let raw = loop {
        match parse.resume(input.take()) {
            // The parse copies each chunk into its feed, since it reads the
            // chunk across `advance()` calls and the source lends it only
            // until the next read.
            // `rule:http-server/time-is-bounded-inside-a-helper`: one poll
            // per chunk, which is one relaxed load per chunk read. The parse
            // also polls once every 256 values inside the chunk.
            CoroutineResult::Yield(Up::Need) => {
                nvs_runtime::poll_deadline(ctx, MEMBER)?;
                // A chunk of the program's own may be a whole document, so
                // the copy is asked from the request's budget first.
                input = match source.next_chunk(ctx, holder)? {
                    Some(chunk) => {
                        nvs_runtime::affordable(Some(chunk.bytes().len()), MEMBER)?;
                        Some(chunk.bytes().to_vec())
                    }
                    None => None,
                };
            }
            CoroutineResult::Yield(Up::Element(value, lists)) => break Some((value, lists)),
            CoroutineResult::Return(Ok(())) => break None,
            // A parse the deadline stopped is the deadline's FATAL. The flag
            // stays set once it is set, so this poll finds it.
            CoroutineResult::Return(Err((why, at))) => {
                nvs_runtime::poll_deadline(ctx, MEMBER)?;
                return Err(unparsed(&why, at));
            }
        }
    };
    let walk = walk_at(ctx, key)?;
    walk.source = Some(source);
    let Some((value, lists)) = raw else {
        return Ok(None);
    };
    walk.parse = Some(parse);
    let Some(class) = class else {
        return Ok(Some(value));
    };
    let lists = lists.unwrap_or_default();
    #[expect(
        unsafe_code,
        reason = "the descriptor and the contract came out of the compiled unit's \
                  constants, which outlive the request, and the value is the one \
                  reference the parse made, which `hydrate` takes"
    )]
    unsafe {
        hydrate(
            ctx,
            class,
            shape,
            value,
            list,
            Reading::Wire(&lists),
            MEMBER,
        )
        .map(Some)
    }
}

/// One `advance()`: the next element parked in [`ELEMENT_AT`], and whether
/// there was one. The end of the walk and a failure both give the walk up.
///
/// # Errors
///
/// [`next_element`]'s, and a `LogicError` where the walk's own source calls
/// this ([`crate::instance::inside_its_own_step`]).
fn step(ctx: &mut nvs_runtime::Ctx, value: Value) -> Result<Value, Fault> {
    let member = nvs_runtime::sequence::ADVANCE;
    let receiver = crate::instance::receiver(value, &ELEMENTS, member)?;
    let key = crate::instance::slot(receiver, READER_AT)
        .as_uint()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{ELEMENTS_NAME}::{member} expected {:?} in its `{}` slot",
                Tag::Uint,
                ELEMENTS.slots[READER_AT]
            ))
        })?;
    if key == 0 {
        crate::instance::set_slot(receiver, ELEMENT_AT, Value::unset());
        return Ok(Value::bool(false));
    }
    // The parse is out of the filed state only while an `advance()` runs.
    // The refusal comes before any slot is written, so nothing the running
    // `advance()` borrowed from the receiver's slots is freed under it.
    if walk_at(ctx, key)?.parse.is_none() {
        return Err(crate::instance::inside_its_own_step(&ELEMENTS));
    }
    let holder = crate::instance::slot(receiver, SOURCE_AT);
    match next_element(ctx, key, holder) {
        Ok(Some(element)) => {
            crate::instance::set_slot(receiver, ELEMENT_AT, element);
            Ok(Value::bool(true))
        }
        ended => {
            // Dropping the walk frees its parse, and a parse still suspended
            // unwinds its stack here.
            drop(ctx.take_open_reader(key));
            crate::instance::set_slot(receiver, READER_AT, Value::uint(0));
            crate::instance::set_slot(receiver, ELEMENT_AT, Value::unset());
            crate::instance::set_slot(receiver, SOURCE_AT, Value::null());
            ended.map(|_| Value::bool(false))
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Json::decodeEach<T>(Core\Bytes::Source|Core\Bytes::Chunks $source,
    /// string $at = '', { lines?: bool, maximumDepth?: uint }): Iterable<T>`. The
    /// source is `bytes`, a file, a part, a body stream or chunks, read forward
    /// one chunk at a time.
    ///
    /// Slots 0 to 2 are `registry::WRITTEN_CLASS_MEMBERS`' block, as
    /// `decodeAs`'s are. A zero word in slot 0 is `mixed`: each element is
    /// built as `Core\Json::decode` builds a document.
    ///
    /// **Nothing is read here.** The arguments are checked, the walk is filed
    /// on the request, and the first read is the first `advance()`.
    fn nvs_core_json_decode_each(ctx, args: [7]) {
        let class = args[0].as_class_desc();
        let list = args[1].as_bool().unwrap_or(false);
        let shape = args[2].as_shape_codec();
        if let Some(class) = class {
            #[expect(
                unsafe_code,
                reason = "the descriptor and the contract came out of the compiled \
                          unit's constants, which outlive this call"
            )]
            unsafe {
                check_codec(class, shape, MEMBER)?;
            }
        }
        let pointer = args[4].as_text().ok_or_else(|| {
            Fault::fatal(format!("{MEMBER} expected a string for `at`, got tag {}", args[4].tag_byte()))
        })?;
        let path = Pointer::new(pointer)?;
        let lines = args[5].as_bool().ok_or_else(|| {
            Fault::fatal(format!("{MEMBER} expected a bool for `lines`, got tag {}", args[5].tag_byte()))
        })?;
        if lines && path.first().is_some() {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!("{MEMBER}(): JSON Lines has no document to point into, so `at` must be ''"),
            ));
        }
        let max = max_depth(&args[6], MEMBER)?;

        let (source, holder) = ByteSource::from_arg(ctx, args[3], MEMBER)?;
        #[expect(
            unsafe_code,
            reason = "`from_arg` took this reference for the member, and no slot owns it yet"
        )]
        let holder = unsafe { OwnedValue::from_raw(holder) };

        let typed = class.is_some();
        let deadline = nvs_runtime::DeadlineBatch::new(ctx);
        let parse = nvs_host::suspendable(move |yielder: &Yielder<Down, Up>, _: Down| {
            read_source(yielder, &path, lines, max, typed, deadline)
        });
        let parse = parse.map_err(|why| {
            Fault::thrown(format!(
                "{MEMBER}(): the walk could not reserve its stack: {why}"
            ))
        })?;
        let key = ctx.hold_open_reader(Box::new(Walk {
            parse: Some(parse),
            source: Some(source),
            class,
            shape,
            list,
        }));
        Ok(crate::instance::build(
            &ELEMENTS,
            [Value::uint(key), Value::unset(), holder.into_raw()],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterable<T>::iterate()` on a `Core\Json\Elements`: the walk itself,
    /// for `Core\Csv\Rows`' reason.
    unsafe fn nvs_core_json_elements_iterate(_ctx, args: [1]) {
        crate::instance::receiver(args[0], &ELEMENTS, nvs_runtime::sequence::ITERATE)?;
        Ok(args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<T>::advance()` on a `Core\Json\Elements`: builds the next
    /// element, and gives the walk up at the end of the document.
    unsafe fn nvs_core_json_elements_advance(ctx, args: [1]), releases receiver {
        step(ctx, args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<T>::current()` on a `Core\Json\Elements`: the element the
    /// last `advance()` built, and the only one the walk holds.
    unsafe fn nvs_core_json_elements_current(_ctx, args: [1]), releases receiver {
        // An element may be `null`, so the empty slot has a tag no element has.
        crate::instance::current_element(args[0], &ELEMENTS, ELEMENT_AT, Tag::Unset)
    }
}

#[cfg(test)]
mod tests {
    use nvs_runtime::{
        Ctx, Fault, NvsArray, NvsStr, OutputSink, OwnedValue, ThrownClass, Value, call,
    };

    /// Frees the one reference this frame owns.
    fn released(value: Value) {
        #[expect(unsafe_code, reason = "the case owns the one reference it releases")]
        drop(unsafe { OwnedValue::from_raw(value) });
    }

    /// `text` as chunks of `size` bytes, the way `bodyStream()` gives a body.
    fn chunks(text: &str, size: usize) -> Value {
        let mut array = NvsArray::new();
        for piece in text.as_bytes().chunks(size) {
            array.append(Value::bytes(NvsStr::new(piece)));
        }
        Value::array(array)
    }

    /// The walk `decodeEach<mixed>` gives over `source`, at `at`.
    fn walk(ctx: &mut Ctx, source: Value, at: &str, lines: bool) -> Result<Value, i32> {
        let args = [
            Value::null(),
            Value::bool(false),
            Value::null(),
            source,
            Value::text(at),
            Value::bool(lines),
            Value::uint(u64::from(super::super::DEFAULT_MAX_DEPTH_U32)),
        ];
        let answer = call(super::nvs_core_json_decode_each::HELPER, ctx, &args);
        for arg in args {
            released(arg);
        }
        answer
    }

    /// One `advance()` and its `current()`: the element, `None` at the end.
    fn next(ctx: &mut Ctx, elements: Value) -> Result<Option<Value>, Fault> {
        if super::step(ctx, elements)?.as_bool() != Some(true) {
            return Ok(None);
        }
        let receiver = elements.obj_ptr().expect("the walk is an object");
        let held = crate::instance::slot(receiver, super::ELEMENT_AT);
        #[expect(
            unsafe_code,
            reason = "the slot's value is live for the length of the call, and the case \
                      keeps a reference of its own"
        )]
        let held = unsafe { OwnedValue::retained(held) };
        Ok(Some(held.into_raw()))
    }

    /// Every element of a walk over `text` at `at`, as JSON integers.
    fn ints(text: &str, at: &str, lines: bool) -> Vec<i64> {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let elements = walk(&mut ctx, chunks(text, 3), at, lines).expect("the walk starts");
        let mut out = Vec::new();
        while let Some(element) = next(&mut ctx, elements).expect("the document is valid") {
            out.push(element.as_int().expect("every element is an int"));
            released(element);
        }
        released(elements);
        out
    }

    /// `rule:http-server/time-is-bounded-inside-a-helper`: the walk polls the
    /// deadline before it reads each chunk, and once every 256 values inside
    /// one chunk. After the deadline has passed, `advance()` is the deadline's
    /// FATAL within one poll gap.
    // covers: Core\Json::decodeEach
    #[test]
    #[cfg_attr(
        miri,
        ignore = "walks a thousand elements on a coroutine, which Miri runs for minutes"
    )]
    fn a_walk_stops_at_an_expired_deadline() {
        let gap = nvs_runtime::DEADLINE_POLL_BATCH;
        let text = format!("[{}0]", "0,".repeat(gap * 4));

        let mut ctx = Ctx::new(OutputSink::Sink);
        let elements = walk(&mut ctx, chunks(&text, 64), "", false).expect("the walk starts");
        ctx.expire_deadline();
        let first = next(&mut ctx, elements);
        assert!(
            matches!(first, Err(Fault::Fatal(_))),
            "the first chunk is not read"
        );
        released(elements);

        let mut ctx = Ctx::new(OutputSink::Sink);
        let elements =
            walk(&mut ctx, chunks(&text, text.len()), "", false).expect("the walk starts");
        let first = next(&mut ctx, elements)
            .expect("the document is valid")
            .expect("the list has elements");
        released(first);
        ctx.expire_deadline();
        let mut read = 0_usize;
        let ended = loop {
            match next(&mut ctx, elements) {
                Ok(Some(element)) => {
                    released(element);
                    read += 1;
                }
                ended => break ended,
            }
        };
        assert!(
            matches!(ended, Err(Fault::Fatal(_))),
            "the walk inside one chunk stops"
        );
        assert!(read < gap, "{read} elements were read after the deadline");
        released(elements);
    }

    /// The pointer's steps, the open levels on its path and the copy of a chunk
    /// are asked from the request's limit before they are made.
    // covers: Core\Json::decodeEach
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the walk's coroutine stack maps a guard page, which Miri does not emulate"
    )]
    fn a_walk_stops_at_the_memory_limit() {
        use crate::tests::limit::most_past_the_limit_in;
        let walked_in = |text: &str, at: &str, size: usize| {
            // Made before the context, so the arguments are not on its balance.
            let args = [
                Value::null(),
                Value::bool(false),
                Value::null(),
                chunks(text, size),
                Value::text(at),
                Value::bool(false),
                Value::uint(u64::from(super::super::DEFAULT_MAX_DEPTH_U32)),
            ];
            let most = most_past_the_limit_in(|ctx| {
                if let Ok(elements) = call(super::nvs_core_json_decode_each::HELPER, ctx, &args) {
                    while let Ok(Some(element)) = next(ctx, elements) {
                        released(element);
                    }
                    released(elements);
                }
            });
            for arg in args {
                released(arg);
            }
            most
        };
        let walked = |text: &str, at: &str| walked_in(text, at, text.len());
        let string = format!("[\"{}\"]", "s".repeat(12 << 20));
        let long = "k".repeat(3 << 20);
        let spaces = format!("[1]{}", " ".repeat(3 << 20));
        let past = [
            ("many steps", walked("[1]", &"/".repeat(3 << 20))),
            ("one long step", walked("[1]", &format!("/{long}"))),
            ("no pointer", walked("[1]", &long)),
            ("a bad escape", walked("[1]", &format!("/{long}~2"))),
            ("one large chunk", walked(&spaces, "")),
            (
                "a string over many chunks",
                walked_in(&string, "", 64 << 10),
            ),
        ];
        assert!(
            past.iter().all(|(_, most)| *most < 256 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// The message and class of a thrown fault.
    fn thrown(fault: Fault) -> (ThrownClass, String) {
        match fault {
            Fault::Thrown(class, message) | Fault::ThrownWithSlots(class, message, _) => {
                (class, message.into_owned())
            }
            other => panic!("expected a thrown fault, got {other:?}"),
        }
    }

    /// A document of `count` small objects at `/items`, after a `meta` value of
    /// `skipped` objects the walk does not build.
    fn document(count: usize, skipped: usize) -> String {
        let element = |at: usize| format!("{{\"id\":{at},\"name\":\"item-{at}\"}}");
        let list = |n: usize| (0..n).map(element).collect::<Vec<_>>().join(",");
        format!(
            "{{\"meta\":[{}],\"items\":[{}],\"end\":true}}",
            list(skipped),
            list(count)
        )
    }

    /// The request's peak memory while a walk over `text` at `/items` reads
    /// every element from a file and frees each one.
    ///
    /// The file is padded with trailing spaces to four read chunks. A file's
    /// read buffer is its size, at most a chunk, so without the padding a
    /// small document would pay for smaller buffers than a large one, and the
    /// comparison would measure the buffers and not what the walk holds.
    fn peak_of_walk(text: &str) -> usize {
        let dir = nvs_repo::scratch("json-each");
        let path = dir.join("document.json");
        let floor = 4 * crate::byte_source::READ_CHUNK;
        let padded = format!("{text}{}", " ".repeat(floor.saturating_sub(text.len())));
        std::fs::write(&path, padded).expect("the case writes its document");
        let mut ctx = Ctx::buffered();
        let file = std::fs::File::open(&path).expect("the case wrote this file");
        let key = ctx.hold_open_file(file);
        let handle = crate::io::file_handle(
            key,
            Value::text(&path.display().to_string()),
            nvs_runtime::capability::Access::Read,
        );
        let elements = walk(&mut ctx, handle, "/items", false).expect("the walk starts");
        let mut count = 0usize;
        while let Some(element) = next(&mut ctx, elements).expect("the document is valid") {
            released(element);
            count += 1;
        }
        assert!(count > 0, "the walk read the array");
        released(elements);
        ctx.memory_peak()
    }

    /// The walk holds one element: an element the program keeps has no other
    /// owner once the walk moves on, and memory stays flat from a small
    /// document to one sixty times its size.
    // covers: Core\Json::decodeEach
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the walk's coroutine stack maps a guard page, which Miri does not emulate"
    )]
    fn decode_each_holds_one_element_at_a_time() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let text = r#"[{"a":[1]},{"a":[2]},{"a":[3]}]"#;
        let elements = walk(&mut ctx, chunks(text, 4), "", false).expect("the walk starts");
        let first = next(&mut ctx, elements).unwrap().expect("a first element");
        let ptr = first.array_ptr().expect("an object is an array");
        let second = next(&mut ctx, elements).unwrap().expect("a second element");
        #[expect(unsafe_code, reason = "the case keeps a reference to `first`")]
        let owners = unsafe { NvsArray::refcount_of(ptr) };
        assert_eq!(owners, 1, "the walk let go of the element it moved past");
        released(first);
        released(second);
        released(next(&mut ctx, elements).unwrap().expect("a third element"));
        assert!(next(&mut ctx, elements).unwrap().is_none());
        released(elements);

        let small = peak_of_walk(&document(1_000, 0));
        let large = peak_of_walk(&document(60_000, 0));
        assert!(small > 0, "the request's memory is counted");
        assert!(
            large.saturating_sub(small) < 64 << 10,
            "the peak grew from {small} to {large} bytes with the document"
        );
    }

    /// The pointer names an array by object keys and array indexes, with
    /// `~1` and `~0` decoded, and `''` is the document itself.
    // covers: Core\Json::decodeEach
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the walk's coroutine stack maps a guard page, which Miri does not emulate"
    )]
    fn decode_each_reads_the_array_its_pointer_names() {
        let text = r#"{"a":{"items":[0]},"list":[[1],[2,3,4]],"a/b":{"~":[5,6]},"items":[]}"#;
        assert_eq!(ints(text, "/list/1", false), [2, 3, 4]);
        assert_eq!(ints(text, "/a/items", false), [0]);
        assert_eq!(ints(text, "/a~1b/~0", false), [5, 6]);
        assert_eq!(ints(text, "/items", false), Vec::<i64>::new());
        assert_eq!(ints("[7,8]", "", false), [7, 8]);

        let mut ctx = Ctx::new(OutputSink::Sink);
        for (pointer, why) in [
            ("/missing", "no array"),
            ("/a", "an object"),
            ("/list/01", "no array"),
        ] {
            let elements =
                walk(&mut ctx, chunks(text, 5), pointer, false).expect("the walk starts");
            let fault = next(&mut ctx, elements).expect_err("the pointer names no array");
            let (class, message) = thrown(fault);
            assert_eq!(class, ThrownClass::Parse, "{message}");
            assert!(message.contains(why), "{pointer}: {message}");
            released(elements);
        }
        assert!(
            walk(&mut ctx, chunks(text, 5), "items", false).is_err(),
            "a pointer starts with `/`"
        );
        assert!(
            walk(&mut ctx, chunks(text, 5), "/a~2", false).is_err(),
            "`~2` is not an escape"
        );
    }

    /// A value before the array is read and checked but never built: a walk
    /// after many skipped objects peaks where a walk with none does. A value
    /// off the path is still held to the depth bound and the syntax.
    // covers: Core\Json::decodeEach
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the walk's coroutine stack maps a guard page, which Miri does not emulate"
    )]
    fn decode_each_skips_a_value_outside_the_pointer_without_building_it() {
        let plain = peak_of_walk(&document(100, 0));
        let skipping = peak_of_walk(&document(100, 50_000));
        assert!(
            skipping.saturating_sub(plain) < 64 << 10,
            "skipping grew the peak from {plain} to {skipping} bytes"
        );

        let mut ctx = Ctx::new(OutputSink::Sink);
        let deep = format!(
            "{{\"meta\":{}1{},\"items\":[1]}}",
            "[".repeat(600),
            "]".repeat(600)
        );
        let elements = walk(&mut ctx, chunks(&deep, 64), "/items", false).expect("the walk starts");
        let (_, message) = thrown(next(&mut ctx, elements).expect_err("too deep"));
        assert!(message.contains("maximumDepth"), "{message}");
        released(elements);

        let broken = r#"{"meta":{"a" 1},"items":[1]}"#;
        let elements = walk(&mut ctx, chunks(broken, 4), "/items", false).expect("the walk starts");
        assert!(
            next(&mut ctx, elements).is_err(),
            "a skipped value is checked for syntax"
        );
        released(elements);
    }

    /// A skipped string value is not kept: a walk past an 8 MiB string peaks
    /// where a walk without it does. A string inside a skipped array is not
    /// kept either, and a broken one still fails.
    // covers: Core\Json::decodeEach
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the walk's coroutine stack maps a guard page, which Miri does not emulate"
    )]
    fn decode_each_does_not_keep_a_skipped_string() {
        let items = (0..100)
            .map(|at| at.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let huge = "x".repeat(8 << 20);
        let plain = peak_of_walk(&format!("{{\"items\":[{items}],\"end\":true}}"));
        for text in [
            format!("{{\"meta\":\"{huge}\",\"items\":[{items}],\"end\":true}}"),
            format!("{{\"meta\":[1, \"{huge}\"],\"items\":[{items}],\"end\":\"{huge}\"}}"),
        ] {
            let skipping = peak_of_walk(&text);
            assert!(
                skipping.saturating_sub(plain) < 64 << 10,
                "a skipped string grew the peak from {plain} to {skipping} bytes"
            );
        }

        let mut ctx = Ctx::new(OutputSink::Sink);
        let broken = r#"{"meta":"a\qb","items":[1]}"#;
        let elements = walk(&mut ctx, chunks(broken, 4), "/items", false).expect("the walk starts");
        assert!(
            next(&mut ctx, elements).is_err(),
            "a skipped string is checked for syntax"
        );
        released(elements);
        assert_eq!(
            ints(r#"{"a":null,"b":"s","items":[1,2]}"#, "/items", false),
            [1, 2]
        );
    }

    /// A syntax error after some elements throws where it is found: the
    /// elements before it were given, the `ParseError` names the byte, and the
    /// walk has ended. Text after the document fails the same way.
    // covers: Core\Json::decodeEach
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the walk's coroutine stack maps a guard page, which Miri does not emulate"
    )]
    fn decode_each_throws_where_a_failure_is_found_after_yielded_elements() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        for (text, given) in [("[1,2,3,}", 3), (r#"{"items":[1,2]} x"#, 2)] {
            let at = if text.starts_with('[') { "" } else { "/items" };
            let elements = walk(&mut ctx, chunks(text, 2), at, false).expect("the walk starts");
            for _ in 0..given {
                released(
                    next(&mut ctx, elements)
                        .expect("an element before the error")
                        .expect("one"),
                );
            }
            let (class, message) = thrown(next(&mut ctx, elements).expect_err("the error"));
            assert_eq!(class, ThrownClass::Parse);
            assert!(
                message.starts_with("Core\\Json::decodeEach(): "),
                "{message}"
            );
            assert!(message.contains(", at byte "), "{message}");
            assert!(
                next(&mut ctx, elements).unwrap().is_none(),
                "the walk ended"
            );
            released(elements);
        }
    }

    /// A scalar element, as text the case compares.
    fn shown(value: Value) -> String {
        if let Some(text) = value.as_text() {
            return format!("{text:?}");
        }
        if let Some(int) = value.as_int() {
            return int.to_string();
        }
        if let Some(float) = value.as_float() {
            return format!("{float:?}");
        }
        if let Some(bool) = value.as_bool() {
            return bool.to_string();
        }
        assert_eq!(
            value.tag(),
            Some(nvs_runtime::Tag::Null),
            "a scalar element"
        );
        "null".to_owned()
    }

    /// The reader keeps a token that a chunk end cuts: a string with escapes,
    /// a number, a surrogate pair and each keyword read the same at every cut,
    /// on the coroutine's own stack.
    // covers: Core\Json::decodeEach
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the walk's coroutine stack maps a guard page, which Miri does not emulate"
    )]
    fn decode_each_reads_a_token_cut_across_two_chunks() {
        let text = r#"["a\"bé c", -12345.678e-2, "😀", true, false, null, 98765]"#;
        let want = [
            "\"a\\\"bé c\"",
            "-123.45678",
            "\"😀\"",
            "true",
            "false",
            "null",
            "98765",
        ];
        let mut ctx = Ctx::new(OutputSink::Sink);
        for cut in 1..text.len() {
            let mut array = NvsArray::new();
            for piece in [&text.as_bytes()[..cut], &text.as_bytes()[cut..]] {
                array.append(Value::bytes(NvsStr::new(piece)));
            }
            let elements = walk(&mut ctx, Value::array(array), "", false).expect("the walk starts");
            let mut got = Vec::new();
            while let Some(element) = next(&mut ctx, elements).expect("the document is valid") {
                got.push(shown(element));
                released(element);
            }
            released(elements);
            assert_eq!(got, want, "cut at byte {cut}");
        }
    }

    /// JSON Lines gives one element per value, blank lines between them are
    /// allowed, and a pointer is refused.
    // covers: Core\Json::decodeEach
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the walk's coroutine stack maps a guard page, which Miri does not emulate"
    )]
    fn decode_each_reads_json_lines() {
        assert_eq!(ints("1\n2\n\n3\n", "", true), [1, 2, 3]);
        assert_eq!(ints("4", "", true), [4]);
        assert_eq!(ints("", "", true), Vec::<i64>::new());

        let mut ctx = Ctx::new(OutputSink::Sink);
        let elements =
            walk(&mut ctx, chunks("{\"a\":1}\n{\"a\":2}\n", 3), "", true).expect("starts");
        let mut count = 0;
        while let Some(element) = next(&mut ctx, elements).expect("valid lines") {
            assert!(element.array_ptr().is_some(), "each line is an object");
            released(element);
            count += 1;
        }
        assert_eq!(count, 2);
        released(elements);

        let elements = walk(&mut ctx, chunks("1\n{\n", 3), "", true).expect("starts");
        released(next(&mut ctx, elements).unwrap().expect("the first line"));
        assert!(next(&mut ctx, elements).is_err(), "a broken line throws");
        released(elements);

        assert!(
            walk(&mut ctx, chunks("1\n", 3), "/items", true).is_err(),
            "`at` must be ''"
        );
    }
}
